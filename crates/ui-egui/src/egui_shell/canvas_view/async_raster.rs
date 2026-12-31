//! Async background scene rasterizer worker, viewport-clipped rendering, frame reprojection,
//! pure-pan pixel reuse, sync fast-path for light scenes, gallery thumbnails, and vector preview.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use curvebook_chart::ChartScene;
use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_platform::sync::RwLock;
use curvebook_render::{RasterWords, RenderTargetSpec, SceneRenderer, recommended_render_threads, render_viewport_words};
use egui::{Color32, Id, Pos2, Rect, pos2};

use crate::UiApp;

use super::CanvasViewEguiState;
use super::spatial_hover::{ColorbarRegion, PlottedPointSpatialIndex};

pub(super) mod drag_preview;
mod gallery_thumb;
mod pan_reuse;
mod partial_patch;
mod scene_cache;

use drag_preview::DragPreviewMode;
pub(in crate::egui_shell) use gallery_thumb::{paint_chart_scene_vector_preview, render_gallery_scene_thumbnail};
pub(super) use pan_reuse::{KeptViewportFrame, ViewportPanRenderReq, render_viewport_with_pan_reuse};
#[cfg(test)]
pub(super) use pan_reuse::{exposed_pan_strips, whole_pixel_pan_delta};
pub(in crate::egui_shell) use scene_cache::resolve_cached_scene;
use scene_cache::{CompiledSceneLruCache, compiled_scene_lru_id};
pub(super) use scene_cache::{resolve_cached_scene_entry, resolve_sheet_content_rev};

/// Maximum primitive count eligible for the synchronous fast-path during edits/drag overlays.
pub(super) const SYNC_FAST_PATH_MAX_PRIMITIVES: usize = 256;

/// Maximum viewport pixel count eligible for the synchronous fast-path (`1024 x 1024`).
pub(super) const SYNC_FAST_PATH_MAX_PIXELS: u64 = 1_048_576;

/// Maximum number of full-viewport RGBA framebuffers retained by the background raster worker.
pub(super) const MAX_KEPT_SLOTS: usize = 8;

/// Bounded capacity for messages queued to the background `"cb-canvas-raster"` worker thread.
pub(super) const MAX_RASTER_CHANNEL_CAPACITY: usize = 64;

/// Message sent to the background `"cb-canvas-raster"` worker thread.
pub(super) enum RasterWorkerMsg {
    Job(Box<RasterJobRequest>),
    Prune,
}

/// Quantization step for scale coefficients in [`RasterRequestKey`] (`1 / 16384`).
const VIEW_SCALE_QUANT: f64 = 16_384.0;

#[derive(Clone)]
pub(super) struct CachedCompiledScene {
    pub(super) scene: Arc<ChartScene>,
    pub(super) point_index: Option<Arc<PlottedPointSpatialIndex>>,
    pub(super) cell_point_map: Arc<HashMap<curvebook_doc::SourceCellId, Vec<usize>>>,
    pub(super) colorbar_region: Option<ColorbarRegion>,
    pub(super) equation_hit_bounds: Arc<Vec<Option<curvebook_chart::RectPt>>>,
}

/// Diagnostic snapshot of the single long-lived async canvas raster worker (`R15-GUI-04`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CanvasAsyncWorkerStats {
    pub worker_spawn_count: u64,
    pub submitted_count: u64,
    pub rendered_count: u64,
    pub last_render_ms: f64,
}

/// Inspect runtime statistics for the per-context async canvas raster worker, if initialized.
#[must_use]
pub fn canvas_async_worker_stats(ctx: &egui::Context) -> Option<CanvasAsyncWorkerStats> {
    let worker_id = Id::unique("egui_shell.canvas_async_worker");
    let handle: AsyncRasterWorkerHandle = ctx.data(|d| d.get_temp(worker_id))?;
    let guard = handle.owner.results.read_or_recover().ok()?;
    Some(CanvasAsyncWorkerStats {
        worker_spawn_count: guard.worker_spawn_count,
        submitted_count: guard.submitted_count,
        rendered_count: guard.rendered_count,
        last_render_ms: guard.last_render_ms,
    })
}

/// Return whether the per-context async canvas raster worker has any queued, rendering, or
/// post-render repaint-wakeup job still in flight.
#[must_use]
pub fn canvas_async_worker_busy(ctx: &egui::Context) -> bool {
    AsyncRasterWorkerHandle::try_get(ctx).is_some_and(|handle| handle.owner.pending_jobs.load(Ordering::Acquire) > 0)
}

pub(super) struct PendingJobGuard(Arc<AtomicUsize>);

impl PendingJobGuard {
    fn acquire(counter: &Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(counter))
    }
}

impl Drop for PendingJobGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

pub(super) struct RasterJobRequest {
    pub(super) slot_key: (String, SheetId),
    pub(super) req_key: RasterRequestKey,
    pub(super) scene: Arc<ChartScene>,
    pub(super) filter: CanvasPreviewFilter,
    pub(super) view_affine: Option<[f64; 6]>,
    pub(super) may_copy: bool,
    pub(super) ctx_wake: egui::Context,
    pub(super) job_guard: PendingJobGuard,
}

pub(super) type CompletedRasterEntry = ((String, SheetId), RasterRequestKey, Option<egui::ColorImage>, f64);

#[derive(Default)]
pub(super) struct RasterWorkerResults {
    pub(super) completed: Vec<CompletedRasterEntry>,
    pub(super) last_submitted: Vec<((String, SheetId), RasterRequestKey)>,
    pub(super) retained_sheets: HashSet<SheetId>,
    pub(super) prune_generation: u64,
    pub(super) worker_applied_prune_gen: u64,
    pub(super) worker_kept_slots_len: usize,
    pub(super) submitted_count: u64,
    pub(super) rendered_count: u64,
    pub(super) worker_spawn_count: u64,
    pub(super) last_render_ms: f64,
}

impl RasterWorkerResults {
    fn store_completed(&mut self, slot_key: (String, SheetId), req_key: RasterRequestKey, rendered: Option<egui::ColorImage>, render_ms: f64) {
        if let Some(pos) = self.completed.iter().position(|(sk, _, _, _)| *sk == slot_key) {
            let _ = self.completed.try_remove(pos);
        }
        self.completed.push((slot_key, req_key, rendered, render_ms));
        if self.completed.len() > MAX_WORKER_RESULTS
            && let Some((slot, request, _, _)) = self.completed.try_remove(0)
        {
            self.last_submitted.retain(|(sk, rk)| *sk != slot || *rk != request);
        }
    }
}

pub(super) struct AsyncRasterWorkerOwner {
    pub(super) tx: RwLock<Option<mpsc::SyncSender<RasterWorkerMsg>>>,
    pub(super) results: Arc<RwLock<RasterWorkerResults>>,
    pub(super) pending_jobs: Arc<AtomicUsize>,
    pub(super) join: RwLock<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for AsyncRasterWorkerOwner {
    fn drop(&mut self) {
        // Close the request channel first so the worker exits its `recv()` loop cleanly.
        if let Ok(mut tx_guard) = self.tx.write_or_recover() {
            let _ = tx_guard.take();
        }
        let handle = self.join.write_or_recover().ok().and_then(|mut guard| guard.take());
        if let Some(join_handle) = handle {
            // An in-flight job holds an `egui::Context` clone, and the context owns this worker
            // handle. When the worker drops the last context reference, this `Drop` runs on the
            // worker thread itself; joining there fails with `EDEADLK` and `JoinHandle::join`
            // panics. The closed channel already makes the worker return, so detach instead.
            if join_handle.thread().id() != std::thread::current().id() {
                let _ = join_handle.join();
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct AsyncRasterWorkerHandle {
    pub(super) owner: Arc<AsyncRasterWorkerOwner>,
}

pub(super) enum AsyncRasterPoll {
    Ready(Option<egui::ColorImage>, f64),
    InFlight,
    Unavailable,
}

struct SubmitJobSpec<'a> {
    slot_key: (String, SheetId),
    req_key: RasterRequestKey,
    scene: &'a Arc<ChartScene>,
    filter: CanvasPreviewFilter,
    view_affine: Option<[f64; 6]>,
    may_copy: bool,
    ctx_wake: &'a egui::Context,
}

impl AsyncRasterWorkerHandle {
    pub(super) fn try_get(ctx: &egui::Context) -> Option<Self> {
        let worker_id = Id::unique("egui_shell.canvas_async_worker");
        ctx.data(|d| d.get_temp::<Self>(worker_id))
    }

    pub(super) fn prune_deleted_sheets(&self, doc: &ProjectDocument) {
        let live: HashSet<SheetId> = doc.graph_sheets.iter().map(|g| g.id.clone()).chain(doc.layout_sheets.iter().map(|l| l.id.clone())).collect();
        let mut wake_worker = false;
        if let Ok(mut guard) = self.owner.results.write_or_recover() {
            guard.completed.retain(|((_, sid), _, _, _)| live.contains(sid));
            guard.last_submitted.retain(|((_, sid), _)| live.contains(sid));
            if guard.retained_sheets != live {
                guard.retained_sheets = live;
                guard.prune_generation = guard.prune_generation.wrapping_add(1);
                wake_worker = true;
            }
        }
        if wake_worker
            && let Ok(tx_guard) = self.owner.tx.read_or_recover()
            && let Some(tx) = tx_guard.as_ref()
        {
            // Wake an idle worker immediately so deleted sheets' `kept_by_slot` RGBA buffers are
            // freed even when no new raster job arrives. If the bounded channel is already full,
            // pending jobs will observe the bumped `prune_generation` before rendering.
            let _ = tx.try_send(RasterWorkerMsg::Prune);
        }
    }

    pub(super) fn get_or_spawn(ctx: &egui::Context) -> Option<Self> {
        let worker_id = Id::unique("egui_shell.canvas_async_worker");
        if let Some(existing) = ctx.data(|d| d.get_temp::<Self>(worker_id)) {
            return Some(existing);
        }
        let (tx, rx) = mpsc::sync_channel::<RasterWorkerMsg>(MAX_RASTER_CHANNEL_CAPACITY);
        let results = Arc::new(RwLock::named(
            "egui_shell.canvas_raster_results",
            RasterWorkerResults { worker_spawn_count: 1, ..RasterWorkerResults::default() },
        ));
        let results_bg = Arc::clone(&results);
        let join_handle =
            std::thread::Builder::new().name(String::from("cb-canvas-raster")).spawn(move || raster_worker_loop(&rx, &results_bg)).ok()?;
        let handle = Self {
            owner: Arc::new(AsyncRasterWorkerOwner {
                tx: RwLock::named("egui_shell.canvas_raster_tx", Some(tx)),
                results,
                pending_jobs: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                join: RwLock::named("egui_shell.canvas_raster_join", Some(join_handle)),
            }),
        };
        ctx.data_mut(|d| d.insert_temp(worker_id, handle.clone()));
        Some(handle)
    }

    fn poll_or_submit(&self, spec: SubmitJobSpec<'_>) -> AsyncRasterPoll {
        let SubmitJobSpec { slot_key, req_key, scene, filter, view_affine, may_copy, ctx_wake } = spec;
        let Ok(mut guard) = self.owner.results.write_or_recover() else {
            return AsyncRasterPoll::Unavailable;
        };
        if let Some(pos) = guard.completed.iter().position(|(sk, rk, _, _)| *sk == slot_key && *rk == req_key)
            && let Some((_, _, img, render_ms)) = guard.completed.try_remove(pos)
        {
            guard.last_submitted.retain(|(sk, rk)| !(*sk == slot_key && *rk == req_key));
            return AsyncRasterPoll::Ready(img, render_ms);
        }
        let already_submitted = guard.last_submitted.iter().any(|(sk, rk)| *sk == slot_key && *rk == req_key);
        if already_submitted {
            return AsyncRasterPoll::InFlight;
        }
        if let Ok(tx_guard) = self.owner.tx.read_or_recover()
            && let Some(tx) = tx_guard.as_ref()
        {
            let request = RasterJobRequest {
                slot_key: slot_key.clone(),
                req_key: req_key.clone(),
                scene: Arc::clone(scene),
                filter,
                view_affine,
                may_copy,
                ctx_wake: ctx_wake.clone(),
                job_guard: PendingJobGuard::acquire(&self.owner.pending_jobs),
            };
            match tx.try_send(RasterWorkerMsg::Job(Box::new(request))) {
                Ok(()) => {
                    if let Some(pos) = guard.last_submitted.iter().position(|(sk, _)| *sk == slot_key) {
                        let _ = guard.last_submitted.try_remove(pos);
                    }
                    guard.last_submitted.push((slot_key, req_key));
                    while guard.last_submitted.len() > MAX_WORKER_RESULTS {
                        let _ = guard.last_submitted.try_remove(0);
                    }
                    guard.submitted_count = guard.submitted_count.saturating_add(1);
                    return AsyncRasterPoll::InFlight;
                }
                Err(mpsc::TrySendError::Full(_)) => {
                    // Worker is actively draining queued jobs and will wake `ctx_wake` on completion.
                    return AsyncRasterPoll::InFlight;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {}
            }
        }
        AsyncRasterPoll::Unavailable
    }
}

pub(super) fn coalesce_pending_raster_jobs(rx: &mpsc::Receiver<RasterWorkerMsg>, pending: &mut Vec<RasterJobRequest>) -> bool {
    let mut saw_prune = false;
    while let Ok(msg) = rx.try_recv() {
        match msg {
            RasterWorkerMsg::Job(next) => {
                let next = *next;
                if let Some(existing) = pending.iter_mut().find(|job| job.slot_key == next.slot_key) {
                    // Supersede any unstarted request for the same slot before rendering begins.
                    *existing = next;
                } else {
                    pending.push(next);
                }
            }
            RasterWorkerMsg::Prune => {
                saw_prune = true;
            }
        }
    }
    saw_prune
}

pub(super) fn touch_kept_slot<'a>(
    kept_by_slot: &'a mut Vec<((String, SheetId), Option<KeptViewportFrame>)>,
    slot_key: &(String, SheetId),
    cap: usize,
) -> Option<&'a mut Option<KeptViewportFrame>> {
    if cap == 0 {
        kept_by_slot.clear();
        return None;
    }
    if let Some(pos) = kept_by_slot.iter().position(|(sk, _)| sk == slot_key) {
        if let Some(entry) = kept_by_slot.try_remove(pos) {
            kept_by_slot.push(entry);
        }
    } else {
        while kept_by_slot.len() >= cap {
            let _ = kept_by_slot.try_remove(0);
        }
        kept_by_slot.push((slot_key.clone(), None));
    }
    kept_by_slot.last_mut().map(|(_, slot)| slot)
}

pub(super) fn prune_kept_slots(kept_by_slot: &mut Vec<((String, SheetId), Option<KeptViewportFrame>)>, retained: &HashSet<SheetId>) {
    kept_by_slot.retain(|((_, sid), _)| retained.contains(sid));
}

pub(super) fn raster_worker_loop(rx: &mpsc::Receiver<RasterWorkerMsg>, results: &RwLock<RasterWorkerResults>) {
    let mut pending: Vec<RasterJobRequest> = Vec::new();
    let mut pending_prune = false;
    let mut kept_by_slot: Vec<((String, SheetId), Option<KeptViewportFrame>)> = Vec::new();
    let mut local_prune_gen: u64 = 0;
    let mut local_retained: Option<HashSet<SheetId>> = None;
    let render_threads = std::thread::available_parallelism().map_or(0, |n| recommended_render_threads(n.get()));
    let mut renderer = SceneRenderer::with_threads(render_threads);

    loop {
        if pending.is_empty() && !pending_prune {
            let Ok(first) = rx.recv() else {
                return;
            };
            match first {
                RasterWorkerMsg::Job(job) => pending.push(*job),
                RasterWorkerMsg::Prune => pending_prune = true,
            }
        }
        pending_prune |= coalesce_pending_raster_jobs(rx, &mut pending);
        if pending_prune || !pending.is_empty() {
            let updated = results.read_or_recover().ok().and_then(|guard| {
                if guard.prune_generation != local_prune_gen {
                    prune_kept_slots(&mut kept_by_slot, &guard.retained_sheets);
                    Some((guard.prune_generation, guard.retained_sheets.clone()))
                } else {
                    None
                }
            });
            pending_prune = false;
            if let Some((new_gen, retained)) = updated {
                local_prune_gen = new_gen;
                local_retained = Some(retained);
                if let Ok(mut wguard) = results.write_or_recover() {
                    wguard.worker_applied_prune_gen = local_prune_gen;
                    wguard.worker_kept_slots_len = kept_by_slot.len();
                }
            }
        }
        let Some(job) = pending.try_remove(0) else {
            continue;
        };
        let _job_guard = job.job_guard;
        let wake_guard = std::mem::DropGuard::new(job.ctx_wake.clone(), |ctx| ctx.request_repaint());
        let sheet_still_live = local_retained.as_ref().is_none_or(|live| live.contains(&job.req_key.sheet_id));

        let started_at = std::time::Instant::now();
        let rendered = if let Some(view_affine) = job.view_affine {
            let kept_slot = if sheet_still_live { touch_kept_slot(&mut kept_by_slot, &job.slot_key, MAX_KEPT_SLOTS) } else { None };
            let req = ViewportPanRenderReq {
                sheet_id: &job.req_key.sheet_id,
                mutation_seq: job.req_key.mutation_seq,
                scene: &job.scene,
                width_px: job.req_key.width_px,
                height_px: job.req_key.height_px,
                view_affine,
                filter: job.filter,
                may_copy: job.may_copy && sheet_still_live,
            };
            match kept_slot {
                Some(slot) => render_viewport_with_pan_reuse(&mut renderer, slot, &req).map(|(img, _)| raster_words_arc_to_color_image(img)),
                None => renderer
                    .render_viewport_words(&job.scene, job.req_key.width_px, job.req_key.height_px, view_affine, job.filter)
                    .ok()
                    .map(raster_words_to_color_image),
            }
        } else {
            renderer
                .render_scene_words(
                    &job.scene,
                    RenderTargetSpec { width_px: job.req_key.width_px, height_px: job.req_key.height_px, dpi: job.req_key.dpi },
                    job.filter,
                )
                .ok()
                .map(raster_words_to_color_image)
        };

        let elapsed_ms = started_at.elapsed().as_secs_f64() * 1_000.0;
        pending_prune |= coalesce_pending_raster_jobs(rx, &mut pending);
        let superseded = pending.iter().any(|p| p.slot_key == job.slot_key);
        if superseded {
            let _ = std::mem::DropGuard::dismiss(wake_guard);
        }
        if let Ok(mut guard) = results.write_or_recover() {
            guard.last_render_ms = elapsed_ms;
            guard.rendered_count = guard.rendered_count.saturating_add(1);
            guard.worker_kept_slots_len = kept_by_slot.len();
            let still_live_now = sheet_still_live && (guard.prune_generation == 0 || guard.retained_sheets.contains(&job.req_key.sheet_id));
            if !superseded && still_live_now {
                guard.store_completed(job.slot_key, job.req_key, rendered, elapsed_ms);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RasterRequestKey {
    sheet_id: SheetId,
    mutation_seq: u64,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    filter_slug: String,
    view_affine_bits: [u64; 6],
}

/// Quantize a viewport affine into canonical bit keys (1/16384 scale quantization, whole-pixel
/// translation) so tiny floating-point jitter does not trigger redundant re-rasters.
pub(super) fn quantize_view_affine_bits(view_affine: [f64; 6]) -> [u64; 6] {
    let q_scale = |v: f64| -> u64 {
        if v.is_finite() {
            let q = (v * VIEW_SCALE_QUANT).round() / VIEW_SCALE_QUANT;
            if q == 0.0 { 0.0_f64.to_bits() } else { q.to_bits() }
        } else {
            0
        }
    };
    let q_trans = |v: f64| -> u64 {
        if v.is_finite() {
            let q = v.round();
            if q == 0.0 { 0.0_f64.to_bits() } else { q.to_bits() }
        } else {
            0
        }
    };
    [
        q_scale(view_affine[0]),
        q_scale(view_affine[1]),
        q_scale(view_affine[2]),
        q_scale(view_affine[3]),
        q_trans(view_affine[4]),
        q_trans(view_affine[5]),
    ]
}

/// True when `scene` and viewport pixel dimensions fit within the synchronous fast-path budget.
#[must_use]
pub(super) fn is_light_scene(scene: &ChartScene, width_px: u32, height_px: u32) -> bool {
    let pixels = u64::from(width_px).saturating_mul(u64::from(height_px));
    scene.primitives.len() <= SYNC_FAST_PATH_MAX_PRIMITIVES && pixels <= SYNC_FAST_PATH_MAX_PIXELS
}

/// Reproject a previously rendered frame's document-space bounds (`[doc_x0, doc_y0, doc_x1, doc_y1]`)
/// into the current screen-space `paper_rect` so pan/zoom never flashes blank while the background
/// worker rasterizes the new frame.
#[must_use]
pub(super) fn reproject_frame_rect(prev_doc_rect: [f64; 4], paper_rect: Rect, scene_w_pt: f64, scene_h_pt: f64) -> Option<Rect> {
    if !scene_w_pt.is_finite() || !scene_h_pt.is_finite() || scene_w_pt <= 0.0 || scene_h_pt <= 0.0 || !paper_rect.is_positive() {
        return None;
    }
    if prev_doc_rect.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let sx = f64::from(paper_rect.width()) / scene_w_pt;
    let sy = f64::from(paper_rect.height()) / scene_h_pt;
    let x0 = f64::from(paper_rect.left()) + prev_doc_rect[0] * sx;
    let y0 = f64::from(paper_rect.top()) + prev_doc_rect[1] * sy;
    let x1 = f64::from(paper_rect.left()) + prev_doc_rect[2] * sx;
    let y1 = f64::from(paper_rect.top()) + prev_doc_rect[3] * sy;
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() || x1 <= x0 || y1 <= y0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(Rect::from_min_max(pos2(x0 as f32, y0 as f32), pos2(x1 as f32, y1 as f32)))
}

struct ViewportGeometry {
    visible_rect: Rect,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    view_affine: [f64; 6],
    doc_rect: [f64; 4],
}

fn compute_viewport_geometry(scene: &ChartScene, paper_rect: Rect, viewport_rect: Rect, ppp: f32, max_side: f32) -> Option<ViewportGeometry> {
    let visible_rect = paper_rect.intersect(viewport_rect);
    if !visible_rect.is_positive() || !paper_rect.is_positive() {
        return None;
    }
    let raw_w = (visible_rect.width() * ppp).max(32.0);
    let raw_h = (visible_rect.height() * ppp).max(32.0);
    let downscale = (max_side / raw_w.max(raw_h)).min(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (raw_w * downscale).round().clamp_or_lo(32.0, max_side) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (raw_h * downscale).round().clamp_or_lo(32.0, max_side) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let dpi = (f64::from(ppp) * 96.0).round().clamp_or_lo(72.0, 600.0) as u16;

    let scene_w = scene.width_pt.max(1.0);
    let scene_h = scene.height_pt.max(1.0);
    let px_per_screen_x = f64::from(width_px) / f64::from(visible_rect.width());
    let px_per_screen_y = f64::from(height_px) / f64::from(visible_rect.height());
    let screen_per_doc_x = f64::from(paper_rect.width()) / scene_w;
    let screen_per_doc_y = f64::from(paper_rect.height()) / scene_h;

    let sx = screen_per_doc_x * px_per_screen_x;
    let sy = screen_per_doc_y * px_per_screen_y;
    let tx = (f64::from(paper_rect.left()) - f64::from(visible_rect.left())) * px_per_screen_x;
    let ty = (f64::from(paper_rect.top()) - f64::from(visible_rect.top())) * px_per_screen_y;

    let doc_x0 = (f64::from(visible_rect.left()) - f64::from(paper_rect.left())) / screen_per_doc_x;
    let doc_y0 = (f64::from(visible_rect.top()) - f64::from(paper_rect.top())) / screen_per_doc_y;
    let doc_x1 = (f64::from(visible_rect.right()) - f64::from(paper_rect.left())) / screen_per_doc_x;
    let doc_y1 = (f64::from(visible_rect.bottom()) - f64::from(paper_rect.top())) / screen_per_doc_y;

    Some(ViewportGeometry {
        visible_rect,
        width_px,
        height_px,
        dpi,
        view_affine: [sx, 0.0, 0.0, sy, tx, ty],
        doc_rect: [doc_x0, doc_y0, doc_x1, doc_y1],
    })
}

const MAX_WORKER_RESULTS: usize = 32;

/// Convert 4-byte-aligned premultiplied [`RasterWords`] into an [`egui::ColorImage`] without
/// reallocating or copying pixels when the buffer matches `width_px * height_px` (`CB-1578`).
pub(super) fn raster_words_to_color_image(words: RasterWords) -> egui::ColorImage {
    let size = [words.width_px as usize, words.height_px as usize];
    let Some(expected) = size[0].checked_mul(size[1]) else {
        return egui::ColorImage::filled([0, 0], Color32::TRANSPARENT);
    };
    if words.pixels.len() == expected {
        let pixels: Vec<Color32> = bytemuck::allocation::try_cast_vec(words.pixels).unwrap_or_else(|(_, v)| bytemuck::cast_slice(&v).to_vec());
        egui::ColorImage::new(size, pixels)
    } else {
        egui::ColorImage::filled(size, Color32::TRANSPARENT)
    }
}

fn raster_words_arc_to_color_image(words: Arc<RasterWords>) -> egui::ColorImage {
    match Arc::try_unwrap(words) {
        Ok(owned) => raster_words_to_color_image(owned),
        Err(shared) => {
            let size = [shared.width_px as usize, shared.height_px as usize];
            let Some(expected) = size[0].checked_mul(size[1]) else {
                return egui::ColorImage::filled([0, 0], Color32::TRANSPARENT);
            };
            if shared.pixels.len() == expected {
                let pixels: Vec<Color32> = bytemuck::cast_slice(&shared.pixels).to_vec();
                egui::ColorImage::new(size, pixels)
            } else {
                egui::ColorImage::filled(size, Color32::TRANSPARENT)
            }
        }
    }
}

pub(super) struct CompositeSceneSpec<'a> {
    pub(super) scene: &'a Arc<ChartScene>,
    pub(super) sheet_id: &'a SheetId,
    pub(super) paper_rect: Rect,
    pub(super) viewport_rect: Rect,
    pub(super) slot_tag: &'a str,
    pub(super) painter: &'a egui::Painter,
}

fn commit_rendered_slot(
    ui: &egui::Ui,
    spec: &CompositeSceneSpec<'_>,
    geom: &ViewportGeometry,
    req_key: &RasterRequestKey,
    rendered: Option<egui::ColorImage>,
    full_render_ms: Option<f64>,
    state: &mut CanvasViewEguiState,
) {
    state.slot.rendering_in_flight = false;
    drag_preview::retire_drag_preview_if_superseded(ui.ctx(), req_key.mutation_seq, state);
    state.slot.last_sheet_id = Some(spec.sheet_id.clone());
    state.slot.last_mutation_seq = req_key.mutation_seq;
    state.slot.last_width_px = geom.width_px;
    state.slot.last_height_px = geom.height_px;
    state.slot.last_dpi = geom.dpi;
    state.slot.last_filter_slug = req_key.filter_slug.clone();
    state.slot.last_view_affine_bits = req_key.view_affine_bits;
    if let Some(color_img) = rendered {
        let tex_id = upload_canvas_texture(ui.ctx(), spec.slot_tag, color_img);
        state.slot.cached_texture = Some(tex_id);
        state.slot.last_rendered_doc_rect = Some(geom.doc_rect);
        state.slot.last_raster_failed = false;
        partial_patch::record_committed_scene(ui.ctx(), spec.slot_tag, spec.sheet_id, req_key.mutation_seq, spec.scene, full_render_ms);
        spec.painter.image(tex_id, geom.visible_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    } else {
        state.slot.cached_texture = None;
        state.slot.last_rendered_doc_rect = None;
        state.slot.last_raster_failed = true;
        ui.ctx().data_mut(|d| {
            d.remove::<egui::TextureHandle>(canvas_texture_slot_id(spec.slot_tag));
        });
        partial_patch::clear_committed_scene(ui.ctx(), spec.slot_tag);
        paint_chart_scene_vector_preview(spec.painter, spec.scene, spec.paper_rect);
    }
}

pub(super) fn composite_async_scene_texture(ui: &egui::Ui, app: &UiApp, spec: CompositeSceneSpec<'_>, state: &mut CanvasViewEguiState) {
    let tex_slot_id = canvas_texture_slot_id(spec.slot_tag);
    if let Some(tex_id) = state.slot.cached_texture {
        let still_live = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(tex_slot_id).is_some_and(|h| h.id() == tex_id));
        if still_live {
            crate::egui_shell::keep_alive_temp::<egui::TextureHandle>(ui.ctx(), tex_slot_id);
            partial_patch::keep_alive_committed_scene(ui.ctx(), spec.slot_tag);
        } else {
            state.slot.cached_texture = None;
            state.slot.last_rendered_doc_rect = None;
        }
    }
    let ppp = ui.ctx().pixels_per_point().clamp_or_lo(1.0, 4.0);
    #[allow(clippy::cast_precision_loss)]
    let max_side = ui.ctx().input(|i| i.max_texture_side).clamp_or_lo(32, 4096) as f32;
    let Some(geom) = compute_viewport_geometry(spec.scene, spec.paper_rect, spec.viewport_rect, ppp, max_side) else {
        return;
    };
    let filter_slug = app.preview_filter.as_str().to_owned();
    let view_affine_bits = quantize_view_affine_bits(geom.view_affine);
    let content_rev = resolve_sheet_content_rev(ui.ctx(), app, spec.sheet_id);
    let req_key = RasterRequestKey {
        sheet_id: spec.sheet_id.clone(),
        mutation_seq: content_rev,
        width_px: geom.width_px,
        height_px: geom.height_px,
        dpi: geom.dpi,
        filter_slug,
        view_affine_bits,
    };

    let preview_mode = drag_preview::update_drag_preview(ui.ctx(), req_key.mutation_seq, &spec, state);
    if preview_mode == DragPreviewMode::Dragging && drag_preview::paint_drag_preview(ui, app, &spec, &geom, &req_key, state) {
        return;
    }

    let slot_matches = state.slot.last_sheet_id.as_ref() == Some(spec.sheet_id)
        && state.slot.last_mutation_seq == req_key.mutation_seq
        && state.slot.last_width_px == geom.width_px
        && state.slot.last_height_px == geom.height_px
        && state.slot.last_dpi == geom.dpi
        && state.slot.last_filter_slug == req_key.filter_slug
        && state.slot.last_view_affine_bits == view_affine_bits
        && (state.slot.cached_texture.is_some() || state.slot.last_raster_failed);

    if slot_matches {
        state.slot.rendering_in_flight = false;
        drag_preview::retire_drag_preview_if_superseded(ui.ctx(), req_key.mutation_seq, state);
        if let Some(tex_id) = state.slot.cached_texture {
            spec.painter.image(tex_id, geom.visible_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        } else {
            paint_chart_scene_vector_preview(spec.painter, spec.scene, spec.paper_rect);
        }
        return;
    }

    if partial_patch::try_apply_dirty_rect_patch(ui, app, &spec, &geom, &req_key, state) {
        return;
    }

    let active_overlay_gesture = state.image_gesture.is_some() || state.layout_drag.is_some() || state.editing_textbox.is_some();
    let same_viewport_content_edit = state.slot.cached_texture.is_some()
        && state.slot.last_sheet_id.as_ref() == Some(spec.sheet_id)
        && state.slot.last_width_px == geom.width_px
        && state.slot.last_height_px == geom.height_px
        && state.slot.last_mutation_seq != req_key.mutation_seq;
    let use_sync_fast_path = !state.synchronous_raster
        && is_light_scene(spec.scene, geom.width_px, geom.height_px)
        && (active_overlay_gesture || same_viewport_content_edit);

    let worker = (!state.synchronous_raster && !use_sync_fast_path).then(|| AsyncRasterWorkerHandle::get_or_spawn(ui.ctx())).flatten();
    if state.synchronous_raster || use_sync_fast_path || worker.is_none() {
        if state.synchronous_raster && (state.defer_synchronous_raster || ui.ctx().will_discard()) {
            ui.ctx().request_repaint();
            return;
        }
        let started = std::time::Instant::now();
        let rendered = render_viewport_words(spec.scene, geom.width_px, geom.height_px, geom.view_affine, app.preview_filter)
            .ok()
            .map(raster_words_to_color_image);
        let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
        commit_rendered_slot(ui, &spec, &geom, &req_key, rendered, Some(elapsed_ms), state);
        return;
    }

    if let Some(worker) = worker {
        let slot_key = (spec.slot_tag.to_owned(), spec.sheet_id.clone());
        let submit_spec = SubmitJobSpec {
            slot_key,
            req_key: req_key.clone(),
            scene: spec.scene,
            filter: app.preview_filter,
            view_affine: Some(geom.view_affine),
            may_copy: true,
            ctx_wake: ui.ctx(),
        };
        match worker.poll_or_submit(submit_spec) {
            AsyncRasterPoll::Ready(maybe_img, elapsed_ms) => {
                commit_rendered_slot(ui, &spec, &geom, &req_key, maybe_img, Some(elapsed_ms), state);
                return;
            }
            AsyncRasterPoll::InFlight => {
                // Worker thread wakes `job.ctx_wake.request_repaint()` directly when done;
                // avoid polling the main thread on a 16 ms timer while rasterization runs.
                state.slot.rendering_in_flight = true;
            }
            AsyncRasterPoll::Unavailable => {
                commit_rendered_slot(ui, &spec, &geom, &req_key, None, None, state);
                return;
            }
        }
    }

    // A committed annotation move keeps its drag preview until the new figure raster lands, so
    // the annotation does not jump back to its old place while the worker renders.
    if preview_mode == DragPreviewMode::AwaitingCommit && drag_preview::paint_drag_preview(ui, app, &spec, &geom, &req_key, state) {
        return;
    }

    // While the background worker renders a heavy scene during pan/zoom, reproject the previous
    // frame into the current paper transform so there is zero blank flash or flicker.
    if let Some(prev_tex) = state.slot.cached_texture
        && state.slot.last_sheet_id.as_ref() == Some(spec.sheet_id)
    {
        let draw_rect = state
            .slot
            .last_rendered_doc_rect
            .and_then(|doc_rect| reproject_frame_rect(doc_rect, spec.paper_rect, spec.scene.width_pt, spec.scene.height_pt))
            .unwrap_or(spec.paper_rect);
        spec.painter.image(prev_tex, draw_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    } else {
        paint_chart_scene_vector_preview(spec.painter, spec.scene, spec.paper_rect);
    }
}

fn canvas_texture_slot_id(slot_tag: &str) -> Id {
    Id::unique(("egui_shell.canvas_tex", slot_tag))
}

fn upload_canvas_texture(ctx: &egui::Context, slot_tag: &str, color_img: egui::ColorImage) -> egui::TextureId {
    let tex_slot_id = canvas_texture_slot_id(slot_tag);
    let mut handle: Option<egui::TextureHandle> = ctx.data(|d| d.get_temp(tex_slot_id));
    match handle.as_mut() {
        Some(tex) => {
            tex.set(color_img, egui::TextureOptions::LINEAR);
            let id = tex.id();
            crate::egui_shell::insert_temp_gc(ctx, tex_slot_id, tex.clone());
            id
        }
        None => {
            let tex = ctx.load_texture(format!("canvas_scene_{slot_tag}"), color_img, egui::TextureOptions::LINEAR);
            let id = tex.id();
            crate::egui_shell::insert_temp_gc(ctx, tex_slot_id, tex);
            id
        }
    }
}

#[cfg(test)]
#[path = "async_raster_tests.rs"]
mod tests;

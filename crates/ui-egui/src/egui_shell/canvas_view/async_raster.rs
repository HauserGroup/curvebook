//! Async background scene rasterizer worker, viewport-clipped rendering, frame reprojection,
//! pure-pan pixel reuse, sync fast-path for light scenes, gallery thumbnails, and vector preview.

use std::collections::{HashMap, HashSet};
use std::io::Write;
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
use super::spatial_hover::{ColorbarRegion, PlottedPointSpatialIndex, detect_colorbar_region};

pub(super) mod drag_preview;
mod gallery_thumb;
mod pan_reuse;
mod partial_patch;

use drag_preview::DragPreviewMode;
use gallery_thumb::{GalleryThumbLruCache, gallery_thumb_lru_id};
pub(in crate::egui_shell) use gallery_thumb::{paint_chart_scene_vector_preview, render_gallery_scene_thumbnail};
pub(super) use pan_reuse::{KeptViewportFrame, ViewportPanRenderReq, render_viewport_with_pan_reuse};
#[cfg(test)]
pub(super) use pan_reuse::{exposed_pan_strips, whole_pixel_pan_delta};

/// Maximum primitive count eligible for the synchronous fast-path during edits/drag overlays.
pub(super) const SYNC_FAST_PATH_MAX_PRIMITIVES: usize = 256;

/// Maximum viewport pixel count eligible for the synchronous fast-path (`1024 x 1024`).
pub(super) const SYNC_FAST_PATH_MAX_PIXELS: u64 = 1_048_576;

/// Maximum number of full-viewport RGBA framebuffers retained by the background raster worker.
pub(super) const MAX_KEPT_SLOTS: usize = 8;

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
    pub(super) submitted_count: u64,
    pub(super) rendered_count: u64,
    pub(super) worker_spawn_count: u64,
    pub(super) last_render_ms: f64,
}

impl RasterWorkerResults {
    fn store_completed(&mut self, slot_key: (String, SheetId), req_key: RasterRequestKey, rendered: Option<egui::ColorImage>, render_ms: f64) {
        if let Some(pos) = self.completed.iter().position(|(sk, _, _, _)| *sk == slot_key) {
            self.completed.remove(pos);
        }
        self.completed.push((slot_key, req_key, rendered, render_ms));
        if self.completed.len() > MAX_WORKER_RESULTS {
            let (slot, request, _, _) = self.completed.remove(0);
            self.last_submitted.retain(|(sk, rk)| *sk != slot || *rk != request);
        }
    }
}

pub(super) struct AsyncRasterWorkerOwner {
    pub(super) tx: RwLock<Option<mpsc::Sender<RasterJobRequest>>>,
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
        if let Ok(mut guard) = self.owner.results.write_or_recover() {
            guard.completed.retain(|((_, sid), _, _, _)| live.contains(sid));
            guard.last_submitted.retain(|((_, sid), _)| live.contains(sid));
            if guard.retained_sheets != live {
                guard.retained_sheets = live;
                guard.prune_generation = guard.prune_generation.wrapping_add(1);
            }
        }
    }

    pub(super) fn get_or_spawn(ctx: &egui::Context) -> Option<Self> {
        let worker_id = Id::unique("egui_shell.canvas_async_worker");
        if let Some(existing) = ctx.data(|d| d.get_temp::<Self>(worker_id)) {
            return Some(existing);
        }
        let (tx, rx) = mpsc::channel();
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
        if let Some(pos) = guard.completed.iter().position(|(sk, rk, _, _)| *sk == slot_key && *rk == req_key) {
            let (_, _, img, render_ms) = guard.completed.remove(pos);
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
            if tx.send(request).is_ok() {
                if let Some(pos) = guard.last_submitted.iter().position(|(sk, _)| *sk == slot_key) {
                    guard.last_submitted.remove(pos);
                }
                guard.last_submitted.push((slot_key, req_key));
                while guard.last_submitted.len() > MAX_WORKER_RESULTS {
                    guard.last_submitted.remove(0);
                }
                guard.submitted_count = guard.submitted_count.saturating_add(1);
                return AsyncRasterPoll::InFlight;
            }
        }
        AsyncRasterPoll::Unavailable
    }
}

pub(super) fn coalesce_pending_raster_jobs(rx: &mpsc::Receiver<RasterJobRequest>, pending: &mut Vec<RasterJobRequest>) {
    while let Ok(next) = rx.try_recv() {
        if let Some(existing) = pending.iter_mut().find(|job| job.slot_key == next.slot_key) {
            // Supersede any unstarted request for the same slot before rendering begins.
            *existing = next;
        } else {
            pending.push(next);
        }
    }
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
        let entry = kept_by_slot.remove(pos);
        kept_by_slot.push(entry);
    } else {
        while kept_by_slot.len() >= cap {
            kept_by_slot.remove(0);
        }
        kept_by_slot.push((slot_key.clone(), None));
    }
    kept_by_slot.last_mut().map(|(_, slot)| slot)
}

pub(super) fn prune_kept_slots(kept_by_slot: &mut Vec<((String, SheetId), Option<KeptViewportFrame>)>, retained: &HashSet<SheetId>) {
    kept_by_slot.retain(|((_, sid), _)| retained.contains(sid));
}

pub(super) fn raster_worker_loop(rx: &mpsc::Receiver<RasterJobRequest>, results: &RwLock<RasterWorkerResults>) {
    struct WakeGuard {
        ctx: Option<egui::Context>,
        _job_guard: PendingJobGuard,
    }
    impl Drop for WakeGuard {
        fn drop(&mut self) {
            if let Some(ctx) = self.ctx.take() {
                ctx.request_repaint();
            }
        }
    }

    let mut pending: Vec<RasterJobRequest> = Vec::new();
    let mut kept_by_slot: Vec<((String, SheetId), Option<KeptViewportFrame>)> = Vec::new();
    let mut local_prune_gen: u64 = 0;
    let render_threads = std::thread::available_parallelism().map_or(0, |n| recommended_render_threads(n.get()));
    let mut renderer = SceneRenderer::with_threads(render_threads);

    loop {
        if pending.is_empty() {
            let Ok(first) = rx.recv() else {
                return;
            };
            pending.push(first);
        }
        coalesce_pending_raster_jobs(rx, &mut pending);
        let job = pending.remove(0);
        let mut wake_guard = WakeGuard { ctx: Some(job.ctx_wake.clone()), _job_guard: job.job_guard };
        if let Ok(guard) = results.read_or_recover()
            && guard.prune_generation != local_prune_gen
        {
            prune_kept_slots(&mut kept_by_slot, &guard.retained_sheets);
            local_prune_gen = guard.prune_generation;
        }

        let started_at = std::time::Instant::now();
        let rendered = if let Some(view_affine) = job.view_affine {
            let kept_slot = touch_kept_slot(&mut kept_by_slot, &job.slot_key, MAX_KEPT_SLOTS);
            let req = ViewportPanRenderReq {
                sheet_id: &job.req_key.sheet_id,
                mutation_seq: job.req_key.mutation_seq,
                scene: &job.scene,
                width_px: job.req_key.width_px,
                height_px: job.req_key.height_px,
                view_affine,
                filter: job.filter,
                may_copy: job.may_copy,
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
        coalesce_pending_raster_jobs(rx, &mut pending);
        let superseded = pending.iter().any(|p| p.slot_key == job.slot_key);
        if superseded {
            let _ = wake_guard.ctx.take();
        }
        if let Ok(mut guard) = results.write_or_recover() {
            guard.last_render_ms = elapsed_ms;
            guard.rendered_count = guard.rendered_count.saturating_add(1);
            if !superseded {
                guard.store_completed(job.slot_key, job.req_key, rendered, elapsed_ms);
            }
        }
        if !superseded && let Some(ctx) = wake_guard.ctx.take() {
            ctx.request_repaint();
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
const MAX_COMPILED_SCENE_CACHE: usize = 32;
const MAX_COMPILED_SCENE_CACHE_BYTES: usize = 256 << 20;

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

struct FnvWriter(u64);

impl FnvWriter {
    const fn new() -> Self {
        Self(FNV1A_OFFSET_BASIS)
    }

    fn write_u64(&mut self, val: u64) {
        let _ = self.write_all(&val.to_le_bytes());
    }

    fn write_tag(&mut self, tag: u8) {
        let _ = self.write_all(&[tag]);
    }
}

impl Write for FnvWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut h = self.0;
        for &b in buf {
            h ^= u64::from(b);
            h = h.wrapping_mul(FNV1A_PRIME);
        }
        self.0 = h;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Default)]
struct SheetContentRevCache {
    mutation_seq: u64,
    /// Project file the cached scenes were compiled for (`{{file:name}}` hooks read it).
    file_path: Option<std::path::PathBuf>,
    global_hash: u64,
    revs: HashMap<SheetId, u64>,
}

fn sheet_content_rev_cache_id() -> Id {
    Id::unique("egui_shell.sheet_content_rev_cache")
}

fn hash_global_scene_context(doc: &ProjectDocument) -> u64 {
    let mut w = FnvWriter::new();
    let _ = serde_json::to_writer(&mut w, &doc.figure_style);
    w.write_tag(0xff);
    let _ = serde_json::to_writer(&mut w, &doc.axis_link_groups);
    w.write_tag(0xfe);
    w.write_u64(doc.image_assets.len() as u64);
    for asset in &doc.image_assets {
        let _ = w.write_all(asset.asset_id.as_bytes());
        w.write_u64(asset.bytes.len() as u64);
    }
    w.0
}

fn hash_single_sheet_payload(doc: &ProjectDocument, sheet_id: &SheetId) -> u64 {
    let mut w = FnvWriter::new();
    if let Some(ds) = doc.data_sheet(sheet_id) {
        w.write_tag(1);
        let _ = w.write_all(ds.title.as_bytes());
        w.write_tag(u8::from(ds.frozen));
        let _ = serde_json::to_writer(&mut w, &ds.archetype);
    } else if let Some(info) = doc.info_sheet(sheet_id) {
        w.write_tag(2);
        let _ = w.write_all(info.title.as_bytes());
        let _ = serde_json::to_writer(&mut w, &info.constants);
    } else if let Some(rs) = doc.result_sheet(sheet_id) {
        w.write_tag(3);
        let _ = w.write_all(rs.title().as_bytes());
        let _ = serde_json::to_writer(&mut w, &rs.status);
        let _ = serde_json::to_writer(&mut w, &rs.tabs);
        let _ = serde_json::to_writer(&mut w, &rs.fitted_curves);
        let _ = serde_json::to_writer(&mut w, &rs.pairwise_comparisons);
        let _ = serde_json::to_writer(&mut w, &rs.comparison_cells);
        let _ = serde_json::to_writer(&mut w, &rs.analyzable_data);
    } else if let Some(gs) = doc.graph_sheet(sheet_id) {
        w.write_tag(4);
        let _ = w.write_all(gs.title.as_bytes());
        let _ = serde_json::to_writer(&mut w, &gs.spec);
    } else if let Some(ls) = doc.layout_sheet(sheet_id) {
        w.write_tag(5);
        let _ = w.write_all(ls.title.as_bytes());
        let _ = serde_json::to_writer(&mut w, &ls.spec);
    } else {
        w.write_tag(0);
    }
    w.0
}

fn compute_sheet_content_rev_recursive(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    cache: &mut SheetContentRevCache,
    visiting: &mut HashSet<SheetId>,
) -> u64 {
    if let Some(&cached) = cache.revs.get(sheet_id) {
        return cached;
    }
    if !visiting.insert(sheet_id.clone()) {
        return 0;
    }
    let mut w = FnvWriter::new();
    w.write_u64(cache.global_hash);
    let _ = w.write_all(sheet_id.as_str().as_bytes());
    w.write_u64(hash_single_sheet_payload(doc, sheet_id));

    let mut deps = doc.upstream_dependencies(sheet_id);
    // Include peer graphs in any shared axis link group so linked-axis rescales invalidate this graph,
    // and include ResultSheets sourced from this graph's data table(s) so editing or deleting a
    // survival/volcano/diagnostic analysis invalidates the cached figure (`CB-1840`).
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        for group in &doc.axis_link_groups {
            if group.members.iter().any(|gid| gid == sheet_id) {
                for peer in &group.members {
                    if peer != sheet_id {
                        deps.push(peer.clone());
                    }
                }
            }
        }
        let mut source_data_ids: HashSet<&SheetId> = HashSet::new();
        if doc.data_sheet(&gs.spec.primary_source_sheet_id).is_some() {
            source_data_ids.insert(&gs.spec.primary_source_sheet_id);
        }
        for dep in &deps {
            if doc.data_sheet(dep).is_some() {
                source_data_ids.insert(dep);
            }
        }
        let matching_results: Vec<SheetId> = doc
            .result_sheets
            .iter()
            .filter(|rs| rs.analysis.source_sheet_id.as_ref().is_some_and(|sid| source_data_ids.contains(sid)))
            .map(|rs| rs.id.clone())
            .collect();
        deps.extend(matching_results);
    }
    deps.sort();
    deps.dedup();
    w.write_u64(deps.len() as u64);
    for dep in deps {
        let _ = w.write_all(dep.as_str().as_bytes());
        let dep_rev = compute_sheet_content_rev_recursive(doc, &dep, cache, visiting);
        w.write_u64(dep_rev);
    }
    visiting.remove(sheet_id);
    let rev = w.0;
    cache.revs.insert(sheet_id.clone(), rev);
    rev
}

pub(super) fn resolve_sheet_content_rev(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId) -> u64 {
    let seq = app.mutation_seq();
    let doc = app.document();
    let file_path = app.session().file_path();
    let cache_id = sheet_content_rev_cache_id();
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<SheetContentRevCache>(cache_id);
        if cache.mutation_seq != seq || cache.revs.is_empty() || cache.file_path.as_deref() != file_path {
            cache.mutation_seq = seq;
            cache.file_path = file_path.map(std::path::Path::to_path_buf);
            let mut w = FnvWriter::new();
            w.write_u64(hash_global_scene_context(doc));
            if let Some(path) = file_path {
                let _ = w.write_all(path.to_string_lossy().as_bytes());
            }
            cache.global_hash = w.0;
            cache.revs.clear();
        }
        if let Some(&rev) = cache.revs.get(sheet_id) {
            return rev;
        }
        let mut visiting = HashSet::new();
        compute_sheet_content_rev_recursive(doc, sheet_id, cache, &mut visiting)
    })
}

fn estimate_scene_bytes(scene: &ChartScene) -> usize {
    4096usize.saturating_add(scene.primitives.len().saturating_mul(256)).saturating_add(scene.plotted_points.len().saturating_mul(320))
}

#[derive(Clone)]
enum CachedSceneValue {
    Ok(CachedCompiledScene),
    Failed(#[allow(dead_code)] Arc<str>),
}

#[derive(Clone)]
struct CachedSceneSlot {
    content_rev: u64,
    estimated_bytes: usize,
    gallery_only: bool,
    value: CachedSceneValue,
}

#[derive(Clone, Default)]
struct CompiledSceneLruCache {
    entries: Vec<(SheetId, CachedSceneSlot)>,
    total_bytes: usize,
}

impl CompiledSceneLruCache {
    fn get_and_touch(&mut self, sheet_id: &SheetId, content_rev: u64, promote_non_gallery: bool) -> Option<CachedSceneValue> {
        let pos = self.entries.iter().position(|(sid, _)| sid == sheet_id)?;
        if self.entries[pos].1.content_rev != content_rev {
            return None;
        }
        let mut item = self.entries.remove(pos);
        if promote_non_gallery {
            item.1.gallery_only = false;
        }
        let value = item.1.value.clone();
        self.entries.push(item);
        Some(value)
    }

    fn insert(&mut self, sheet_id: SheetId, slot: CachedSceneSlot) {
        if let Some(pos) = self.entries.iter().position(|(sid, _)| *sid == sheet_id) {
            let old = self.entries.remove(pos);
            self.total_bytes = self.total_bytes.saturating_sub(old.1.estimated_bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(slot.estimated_bytes);
        self.entries.push((sheet_id, slot));
        self.evict_to_budget();
    }

    fn evict_gallery_only(&mut self, sheet_id: &SheetId) {
        if let Some(pos) = self.entries.iter().position(|(sid, slot)| sid == sheet_id && slot.gallery_only) {
            let old = self.entries.remove(pos);
            self.total_bytes = self.total_bytes.saturating_sub(old.1.estimated_bytes);
        }
    }

    fn evict_to_budget(&mut self) {
        while self.entries.len() > MAX_COMPILED_SCENE_CACHE || (self.total_bytes > MAX_COMPILED_SCENE_CACHE_BYTES && self.entries.len() > 1) {
            // Prefer evicting gallery-only entries before active canvas scenes (`CB-1207`).
            let evict_idx = self.entries.iter().take(self.entries.len().saturating_sub(1)).position(|(_, slot)| slot.gallery_only).unwrap_or(0);
            let old = self.entries.remove(evict_idx);
            self.total_bytes = self.total_bytes.saturating_sub(old.1.estimated_bytes);
        }
    }

    fn retain_live(&mut self, live: impl Fn(&SheetId) -> bool) {
        self.entries.retain(|(sid, _)| live(sid));
        self.total_bytes = self.entries.iter().map(|(_, slot)| slot.estimated_bytes).sum();
    }
}

fn compiled_scene_lru_id() -> Id {
    Id::unique("egui_shell.compiled_scene_lru")
}

/// On a scene-cache miss (document mutation), drop cached scenes and gallery thumbnails (with
/// their GPU textures) for sheets that no longer exist, so deleted sheets do not pin LRU slots.
fn prune_stale_sheet_caches(ctx: &egui::Context, app: &UiApp) {
    let doc = app.document();
    let live = |sid: &SheetId| doc.graph_sheet(sid).is_some() || doc.layout_sheet(sid).is_some();
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<CompiledSceneLruCache>(compiled_scene_lru_id()).retain_live(live);
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_thumb_lru_id()).retain_live(live);
    });
}

fn build_cell_point_map(scene: &ChartScene) -> Arc<HashMap<curvebook_doc::SourceCellId, Vec<usize>>> {
    let mut map: HashMap<curvebook_doc::SourceCellId, Vec<usize>> = HashMap::with_capacity(scene.plotted_points.len());
    for (idx, pt) in scene.plotted_points.iter().enumerate() {
        map.entry(pt.source_cell.clone()).or_default().push(idx);
    }
    Arc::new(map)
}

fn build_equation_hit_bounds(doc: &ProjectDocument, sheet_id: &SheetId, scene: &ChartScene) -> Arc<Vec<Option<curvebook_chart::RectPt>>> {
    let Some(gs) = doc.graph_sheet(sheet_id) else {
        return Arc::new(Vec::new());
    };
    let bounds = gs
        .spec
        .annotations
        .iter()
        .map(|ann| match ann {
            curvebook_doc::GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, bordered, .. } => {
                curvebook_chart::equation_box::resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered)
            }
            _ => None,
        })
        .collect();
    Arc::new(bounds)
}

fn resolve_cached_scene_entry_inner(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, gallery_only: bool) -> Option<CachedCompiledScene> {
    let content_rev = resolve_sheet_content_rev(ctx, app, sheet_id);
    let cache_id = compiled_scene_lru_id();
    let hit = ctx.data_mut(|d| d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).get_and_touch(sheet_id, content_rev, !gallery_only));
    if let Some(value) = hit {
        return match value {
            CachedSceneValue::Ok(entry) => {
                // If promoted from gallery-only to active canvas, populate HUD indexes lazily once.
                if !gallery_only && entry.point_index.is_none() && !entry.scene.plotted_points.is_empty() {
                    let point_index = PlottedPointSpatialIndex::build(&entry.scene.plotted_points);
                    let cell_point_map = build_cell_point_map(&entry.scene);
                    let colorbar_region = detect_colorbar_region(&entry.scene, &app.locale_preset);
                    let equation_hit_bounds = build_equation_hit_bounds(app.document(), sheet_id, &entry.scene);
                    let estimated_bytes = estimate_scene_bytes(&entry.scene);
                    let upgraded = CachedCompiledScene { scene: entry.scene, point_index, cell_point_map, colorbar_region, equation_hit_bounds };
                    let slot = CachedSceneSlot { content_rev, estimated_bytes, gallery_only: false, value: CachedSceneValue::Ok(upgraded.clone()) };
                    ctx.data_mut(|d| {
                        d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
                    });
                    return Some(upgraded);
                }
                Some(entry)
            }
            CachedSceneValue::Failed(_) => None,
        };
    }

    prune_stale_sheet_caches(ctx, app);
    match app.session().render_sheet_scene(sheet_id) {
        Ok(scene) => {
            let compiled = Arc::new(scene);
            let estimated_bytes = estimate_scene_bytes(&compiled);
            let (point_index, cell_point_map, colorbar_region, equation_hit_bounds) = if gallery_only {
                (None, Arc::new(HashMap::new()), None, Arc::new(Vec::new()))
            } else {
                (
                    PlottedPointSpatialIndex::build(&compiled.plotted_points),
                    build_cell_point_map(&compiled),
                    detect_colorbar_region(&compiled, &app.locale_preset),
                    build_equation_hit_bounds(app.document(), sheet_id, &compiled),
                )
            };
            let entry = CachedCompiledScene { scene: compiled, point_index, cell_point_map, colorbar_region, equation_hit_bounds };
            let slot = CachedSceneSlot { content_rev, estimated_bytes, gallery_only, value: CachedSceneValue::Ok(entry.clone()) };
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
            });
            Some(entry)
        }
        Err(err) => {
            // Cache failed compiles so over-budget layouts / invalid graphs are not recompiled every frame (`CB-1201`).
            let slot =
                CachedSceneSlot { content_rev, estimated_bytes: 256, gallery_only, value: CachedSceneValue::Failed(Arc::from(err.to_string())) };
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
            });
            None
        }
    }
}

pub(super) fn resolve_cached_scene_entry(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId) -> Option<CachedCompiledScene> {
    resolve_cached_scene_entry_inner(ctx, app, sheet_id, false)
}

pub(in crate::egui_shell) fn resolve_cached_scene(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, slot_tag: &str) -> Option<Arc<ChartScene>> {
    resolve_cached_scene_entry_inner(ctx, app, sheet_id, slot_tag == "gallery_thumb").map(|entry| entry.scene)
}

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
        partial_patch::clear_committed_scene(ui.ctx(), spec.slot_tag);
        paint_chart_scene_vector_preview(spec.painter, spec.scene, spec.paper_rect);
    }
}

pub(super) fn composite_async_scene_texture(ui: &egui::Ui, app: &UiApp, spec: CompositeSceneSpec<'_>, state: &mut CanvasViewEguiState) {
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
            ctx.data_mut(|d| d.insert_temp(tex_slot_id, tex.clone()));
            id
        }
        None => {
            let tex = ctx.load_texture(format!("canvas_scene_{slot_tag}"), color_img, egui::TextureOptions::LINEAR);
            let id = tex.id();
            ctx.data_mut(|d| d.insert_temp(tex_slot_id, tex));
            id
        }
    }
}

#[cfg(test)]
#[path = "async_raster_tests.rs"]
mod tests;

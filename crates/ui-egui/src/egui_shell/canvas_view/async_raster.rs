//! Async background scene rasterizer worker, viewport-clipped rendering, frame reprojection,
//! pure-pan pixel reuse, sync fast-path for light scenes, gallery thumbnails, and vector preview.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use curvebook_chart::{ChartScene, PathCmd, PointPt, ScenePrimitive};
use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_platform::sync::RwLock;
use curvebook_render::{RasterImage, RenderTargetSpec, apply_canvas_preview_filter, render_scene, render_scene_viewport};
use egui::{Color32, CornerRadius, Id, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

use crate::UiApp;
use crate::egui_shell::{Tokens, rgba8_to_color32};

use super::CanvasViewEguiState;
use super::spatial_hover::{ColorbarRegion, PlottedPointSpatialIndex, detect_colorbar_region};

pub(super) mod drag_preview;

use drag_preview::DragPreviewMode;

/// Maximum primitive count eligible for the synchronous fast-path during edits/drag overlays.
pub(super) const SYNC_FAST_PATH_MAX_PRIMITIVES: usize = 256;

/// Maximum viewport pixel count eligible for the synchronous fast-path (`1024 x 1024`).
pub(super) const SYNC_FAST_PATH_MAX_PIXELS: u64 = 1_048_576;

/// Maximum pixel buffer bytes kept per slot on the background worker for pure-pan pixel reuse.
const MAX_KEPT_FRAME_BYTES: usize = 64 << 20;

/// Tolerance in device pixels for classifying a translation delta as a whole-pixel pan.
const WHOLE_PIXEL_TOL: f64 = 1e-6;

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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanvasAsyncWorkerStats {
    pub worker_spawn_count: u64,
    pub submitted_count: u64,
    pub rendered_count: u64,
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

#[derive(Default)]
pub(super) struct RasterWorkerResults {
    pub(super) completed: Vec<((String, SheetId), RasterRequestKey, Option<egui::ColorImage>)>,
    pub(super) last_submitted: Vec<((String, SheetId), RasterRequestKey)>,
    pub(super) submitted_count: u64,
    pub(super) rendered_count: u64,
    pub(super) worker_spawn_count: u64,
}

impl RasterWorkerResults {
    fn store_completed(&mut self, slot_key: (String, SheetId), req_key: RasterRequestKey, rendered: Option<egui::ColorImage>) {
        if let Some(pos) = self.completed.iter().position(|(sk, _, _)| *sk == slot_key) {
            self.completed.remove(pos);
        }
        self.completed.push((slot_key, req_key, rendered));
        if self.completed.len() > MAX_WORKER_RESULTS {
            let (slot, request, _) = self.completed.remove(0);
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
    Ready(Option<egui::ColorImage>),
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
        let exists = |id: &SheetId| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some();
        if let Ok(mut guard) = self.owner.results.write_or_recover() {
            guard.completed.retain(|((_, sid), _, _)| exists(sid));
            guard.last_submitted.retain(|((_, sid), _)| exists(sid));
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
        if let Some(pos) = guard.completed.iter().position(|(sk, rk, _)| *sk == slot_key && *rk == req_key) {
            let (_, _, img) = guard.completed.remove(pos);
            guard.last_submitted.retain(|(sk, rk)| !(*sk == slot_key && *rk == req_key));
            return AsyncRasterPoll::Ready(img);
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

/// Last rendered viewport frame held by the background worker for pure-pan pixel reuse.
pub(super) struct KeptViewportFrame {
    pub(super) sheet_id: SheetId,
    pub(super) mutation_seq: u64,
    pub(super) filter: CanvasPreviewFilter,
    pub(super) width_px: u32,
    pub(super) height_px: u32,
    pub(super) view_affine: [f64; 6],
    pub(super) image: Arc<RasterImage>,
}

/// Parameters for [`render_viewport_with_pan_reuse`].
pub(super) struct ViewportPanRenderReq<'a> {
    pub(super) sheet_id: &'a SheetId,
    pub(super) mutation_seq: u64,
    pub(super) scene: &'a ChartScene,
    pub(super) width_px: u32,
    pub(super) height_px: u32,
    pub(super) view_affine: [f64; 6],
    pub(super) filter: CanvasPreviewFilter,
    pub(super) may_copy: bool,
}

/// Return whole-pixel translation delta `(dx, dy)` when `prev_affine` and `next_affine` share
/// identical linear terms (`[0..4]`) and differ only by whole device pixels.
pub(super) fn whole_pixel_pan_delta(prev_affine: [f64; 6], next_affine: [f64; 6]) -> Option<(i64, i64)> {
    if prev_affine[0] != next_affine[0] || prev_affine[1] != next_affine[1] || prev_affine[2] != next_affine[2] || prev_affine[3] != next_affine[3] {
        return None;
    }
    let dx = next_affine[4] - prev_affine[4];
    let dy = next_affine[5] - prev_affine[5];
    let to_whole = |d: f64| -> Option<i64> {
        if !d.is_finite() || (d - d.round()).abs() > WHOLE_PIXEL_TOL || d.abs() >= f64::from(u16::MAX) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(d.round() as i64)
    };
    let (ix, iy) = (to_whole(dx)?, to_whole(dy)?);
    if ix == 0 && iy == 0 { None } else { Some((ix, iy)) }
}

/// Compute newly exposed `[x0, y0, x1, y1]` strips for a viewport of size `(w, h)` shifted by
/// `(dx, dy)` device pixels. Returns `None` when exposed area exceeds half the viewport.
pub(super) fn exposed_pan_strips(w: u32, h: u32, (dx, dy): (i64, i64)) -> Option<Vec<[u32; 4]>> {
    if w == 0 || h == 0 {
        return None;
    }
    let span = |d: i64, n: u32| -> Option<(u32, u32)> {
        let len = u32::try_from(d.unsigned_abs()).ok()?.min(n);
        if len == 0 {
            return None;
        }
        Some(if d > 0 { (0, len) } else { (n.saturating_sub(len), n) })
    };
    let mut parts = Vec::with_capacity(2);
    if dx != 0 {
        let (x0, x1) = span(dx, w)?;
        parts.push([x0, 0, x1, h]);
    }
    if dy != 0 {
        let (y0, y1) = span(dy, h)?;
        parts.push([0, y0, w, y1]);
    }
    if parts.is_empty() {
        return None;
    }
    let exposed_area: u64 =
        parts.iter().map(|[x0, y0, x1, y1]| u64::from(x1.saturating_sub(*x0)).saturating_mul(u64::from(y1.saturating_sub(*y0)))).sum();
    let total_area = u64::from(w).saturating_mul(u64::from(h));
    (exposed_area.saturating_mul(2) <= total_area).then_some(parts)
}

/// Shift straight-alpha RGBA8 pixels of a `w x h` buffer in place by `(dx, dy)` device pixels
/// using `copy_within` (`CB-1206`). Newly exposed regions are zeroed (`[0, 0, 0, 0]`).
pub(super) fn shift_rgba_pixels_in_place(rgba: &mut [u8], w: u32, h: u32, (dx, dy): (i64, i64)) {
    let total_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if rgba.len() != total_bytes || w == 0 || h == 0 {
        rgba.fill(0);
        return;
    }
    let wi = i64::from(w);
    let hi = i64::from(h);
    let x0 = dx.max(0);
    let x1 = (wi + dx).min(wi);
    let y0 = dy.max(0);
    let y1 = (hi + dy).min(hi);
    if x1 <= x0 || y1 <= y0 {
        rgba.fill(0);
        return;
    }
    let stride = (w as usize).saturating_mul(4);
    let copy_bytes = ((x1 - x0) as usize).saturating_mul(4);
    let shift_row = |buf: &mut [u8], y: i64| {
        let src_y = (y - dy) as usize;
        let src_x = (x0 - dx) as usize;
        let dst_y = y as usize;
        let dst_x = x0 as usize;
        let src_off = src_y.saturating_mul(stride).saturating_add(src_x.saturating_mul(4));
        let dst_off = dst_y.saturating_mul(stride).saturating_add(dst_x.saturating_mul(4));
        if src_off.saturating_add(copy_bytes) <= buf.len() && dst_off.saturating_add(copy_bytes) <= buf.len() {
            buf.copy_within(src_off..src_off + copy_bytes, dst_off);
        }
        // Zero exposed left/right margin on this row.
        let row_start = dst_y.saturating_mul(stride);
        if dst_x > 0
            && let Some(left) = buf.get_mut(row_start..row_start.saturating_add(dst_x.saturating_mul(4)))
        {
            left.fill(0);
        }
        let right_start = dst_off.saturating_add(copy_bytes);
        let row_end = row_start.saturating_add(stride);
        if right_start < row_end
            && let Some(right) = buf.get_mut(right_start..row_end)
        {
            right.fill(0);
        }
    };
    if dy > 0 {
        for y in (y0..y1).rev() {
            shift_row(rgba, y);
        }
    } else {
        for y in y0..y1 {
            shift_row(rgba, y);
        }
    }
    // Zero exposed top/bottom rows.
    if y0 > 0
        && let Some(top) = rgba.get_mut(0..(y0 as usize).saturating_mul(stride))
    {
        top.fill(0);
    }
    if y1 < hi
        && let Some(bottom) = rgba.get_mut((y1 as usize).saturating_mul(stride)..total_bytes)
    {
        bottom.fill(0);
    }
}

/// Render a viewport frame, reusing overlapping pixels from `kept` in place when `req.may_copy` is
/// enabled and only a whole-pixel pan occurred with identical scale, scene revision, and filter.
///
/// Returns `Some((image, reused_pixels))` on success (`CB-1206`: zero full-frame clones).
pub(super) fn render_viewport_with_pan_reuse(kept: &mut Option<KeptViewportFrame>, req: &ViewportPanRenderReq<'_>) -> Option<(Arc<RasterImage>, bool)> {
    let pan_plan = if req.may_copy
        && let Some(prev) = kept.as_ref()
        && prev.sheet_id == *req.sheet_id
        && prev.mutation_seq == req.mutation_seq
        && prev.filter == req.filter
        && prev.width_px == req.width_px
        && prev.height_px == req.height_px
        && let Some(pan) = whole_pixel_pan_delta(prev.view_affine, req.view_affine)
        && let Some(strips) = exposed_pan_strips(req.width_px, req.height_px, pan)
    {
        Some((pan, strips))
    } else {
        None
    };

    let try_reuse = if let Some((pan, strips)) = pan_plan
        && let Some(prev) = kept.take()
    {
        let mut img = Arc::try_unwrap(prev.image).unwrap_or_else(|arc| (*arc).clone());
        shift_rgba_pixels_in_place(&mut img.rgba, req.width_px, req.height_px, pan);
        let stride = (req.width_px as usize).saturating_mul(4);
        let mut ok = true;
        let mut dpi = img.dpi;
        for [x0, y0, x1, y1] in strips {
            let sw = x1.saturating_sub(x0);
            let sh = y1.saturating_sub(y0);
            if sw == 0 || sh == 0 {
                continue;
            }
            let strip_affine = [
                req.view_affine[0],
                req.view_affine[1],
                req.view_affine[2],
                req.view_affine[3],
                req.view_affine[4] - f64::from(x0),
                req.view_affine[5] - f64::from(y0),
            ];
            match render_scene_viewport(req.scene, sw, sh, strip_affine, req.filter) {
                Ok(strip_img) => {
                    dpi = strip_img.dpi;
                    let row_bytes = (sw as usize).saturating_mul(4);
                    for row in 0..(sh as usize) {
                        let src_off = row.saturating_mul(row_bytes);
                        let dst_off = (y0 as usize).saturating_add(row).saturating_mul(stride).saturating_add((x0 as usize).saturating_mul(4));
                        if let (Some(src_row), Some(dst_row)) =
                            (strip_img.rgba.get(src_off..src_off + row_bytes), img.rgba.get_mut(dst_off..dst_off + row_bytes))
                        {
                            dst_row.copy_from_slice(src_row);
                        }
                    }
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        img.dpi = dpi;
        ok.then_some(img)
    } else {
        None
    };

    let (img, reused) = match try_reuse {
        Some(reused_img) => (Arc::new(reused_img), true),
        None => (Arc::new(render_scene_viewport(req.scene, req.width_px, req.height_px, req.view_affine, req.filter).ok()?), false),
    };

    if img.rgba.len() <= MAX_KEPT_FRAME_BYTES {
        *kept = Some(KeptViewportFrame {
            sheet_id: req.sheet_id.clone(),
            mutation_seq: req.mutation_seq,
            filter: req.filter,
            width_px: img.width_px,
            height_px: img.height_px,
            view_affine: req.view_affine,
            image: Arc::clone(&img),
        });
    } else {
        *kept = None;
    }

    Some((img, reused))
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

        let rendered = if let Some(view_affine) = job.view_affine {
            let kept_slot = if let Some(pos) = kept_by_slot.iter().position(|(sk, _)| *sk == job.slot_key) {
                kept_by_slot.get_mut(pos)
            } else {
                kept_by_slot.push((job.slot_key.clone(), None));
                kept_by_slot.last_mut()
            };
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
                Some((_, slot)) => render_viewport_with_pan_reuse(slot, &req).map(|(img, _)| raster_to_color_image(&job.scene, &img)),
                None => render_scene_viewport(&job.scene, job.req_key.width_px, job.req_key.height_px, view_affine, job.filter)
                    .ok()
                    .map(|img| raster_to_color_image(&job.scene, &img)),
            }
        } else {
            render_scene(&job.scene, RenderTargetSpec { width_px: job.req_key.width_px, height_px: job.req_key.height_px, dpi: job.req_key.dpi })
                .ok()
                .map(|mut img| {
                    if job.filter != CanvasPreviewFilter::Normal {
                        apply_canvas_preview_filter(&mut img, job.filter);
                    }
                    raster_to_color_image(&job.scene, &img)
                })
        };

        coalesce_pending_raster_jobs(rx, &mut pending);
        let superseded = pending.iter().any(|p| p.slot_key == job.slot_key);
        if superseded {
            let _ = wake_guard.ctx.take();
        }
        if let Ok(mut guard) = results.write_or_recover() {
            guard.rendered_count = guard.rendered_count.saturating_add(1);
            if !superseded {
                guard.store_completed(job.slot_key, job.req_key, rendered);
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
const MAX_GALLERY_THUMB_CACHE: usize = 48;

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
    // Include peer graphs in any shared axis link group so linked-axis rescales invalidate this graph.
    if doc.graph_sheet(sheet_id).is_some() {
        for group in &doc.axis_link_groups {
            if group.members.iter().any(|gid| gid == sheet_id) {
                for peer in &group.members {
                    if peer != sheet_id {
                        deps.push(peer.clone());
                    }
                }
            }
        }
    }
    deps.sort();
    deps.dedup();
    for dep in deps {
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
    let cache_id = sheet_content_rev_cache_id();
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<SheetContentRevCache>(cache_id);
        if cache.mutation_seq != seq || cache.revs.is_empty() {
            cache.mutation_seq = seq;
            cache.global_hash = hash_global_scene_context(doc);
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
    4096usize
        .saturating_add(scene.primitives.len().saturating_mul(256))
        .saturating_add(scene.plotted_points.len().saturating_mul(320))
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
        while self.entries.len() > MAX_COMPILED_SCENE_CACHE
            || (self.total_bytes > MAX_COMPILED_SCENE_CACHE_BYTES && self.entries.len() > 1)
        {
            // Prefer evicting gallery-only entries before active canvas scenes (`CB-1207`).
            let evict_idx = self
                .entries
                .iter()
                .take(self.entries.len().saturating_sub(1))
                .position(|(_, slot)| slot.gallery_only)
                .unwrap_or(0);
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

fn gallery_thumb_lru_id() -> Id {
    Id::unique("egui_shell.gallery_thumb_lru")
}

/// On a scene-cache miss (document mutation), drop cached scenes and gallery thumbnails (with
/// their GPU textures) for sheets that no longer exist, so deleted sheets do not pin LRU slots.
fn prune_stale_sheet_caches(ctx: &egui::Context, app: &UiApp) {
    let doc = app.document();
    let live = |sid: &SheetId| doc.graph_sheet(sid).is_some() || doc.layout_sheet(sid).is_some();
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<CompiledSceneLruCache>(compiled_scene_lru_id()).retain_live(live);
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_thumb_lru_id()).entries.retain(|(sid, _, _)| live(sid));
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
                    let upgraded = CachedCompiledScene {
                        scene: entry.scene,
                        point_index,
                        cell_point_map,
                        colorbar_region,
                        equation_hit_bounds,
                    };
                    let slot = CachedSceneSlot {
                        content_rev,
                        estimated_bytes,
                        gallery_only: false,
                        value: CachedSceneValue::Ok(upgraded.clone()),
                    };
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
            let entry = CachedCompiledScene {
                scene: compiled,
                point_index,
                cell_point_map,
                colorbar_region,
                equation_hit_bounds,
            };
            let slot = CachedSceneSlot { content_rev, estimated_bytes, gallery_only, value: CachedSceneValue::Ok(entry.clone()) };
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
            });
            Some(entry)
        }
        Err(err) => {
            // Cache failed compiles so over-budget layouts / invalid graphs are not recompiled every frame (`CB-1201`).
            let slot = CachedSceneSlot {
                content_rev,
                estimated_bytes: 256,
                gallery_only,
                value: CachedSceneValue::Failed(Arc::from(err.to_string())),
            };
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

fn raster_to_color_image(scene: &ChartScene, raster: &RasterImage) -> egui::ColorImage {
    let size = [raster.width_px as usize, raster.height_px as usize];
    if scene.background.is_none_or(|bg| bg.a == u8::MAX) {
        egui::ColorImage::from_rgba_premultiplied(size, &raster.rgba)
    } else {
        egui::ColorImage::from_rgba_unmultiplied(size, &raster.rgba)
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
        spec.painter.image(tex_id, geom.visible_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    } else {
        state.slot.cached_texture = None;
        state.slot.last_rendered_doc_rect = None;
        state.slot.last_raster_failed = true;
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
        let rendered = render_scene_viewport(spec.scene, geom.width_px, geom.height_px, geom.view_affine, app.preview_filter)
            .ok()
            .map(|img| raster_to_color_image(spec.scene, &img));
        commit_rendered_slot(ui, &spec, &geom, &req_key, rendered, state);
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
            AsyncRasterPoll::Ready(maybe_img) => {
                commit_rendered_slot(ui, &spec, &geom, &req_key, maybe_img, state);
                return;
            }
            AsyncRasterPoll::InFlight => {
                // Worker thread wakes `job.ctx_wake.request_repaint()` directly when done;
                // avoid polling the main thread on a 16 ms timer while rasterization runs.
                state.slot.rendering_in_flight = true;
            }
            AsyncRasterPoll::Unavailable => {
                commit_rendered_slot(ui, &spec, &geom, &req_key, None, state);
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

#[derive(Clone)]
struct GalleryThumbSlotMeta {
    content_rev: u64,
    width_px: u32,
    height_px: u32,
    filter_slug: String,
    tex_id: egui::TextureId,
    has_warnings: bool,
    scene_size_pt: (f64, f64),
    failed: bool,
}

#[derive(Clone, Default)]
struct GalleryThumbLruCache {
    entries: Vec<(SheetId, GalleryThumbSlotMeta, Option<egui::TextureHandle>)>,
}

impl GalleryThumbLruCache {
    fn get_and_touch_for_bounds(&mut self, sheet_id: &SheetId, content_rev: u64, bounds: Rect, ppp: f32, filter_slug: &str) -> Option<GalleryThumbSlotMeta> {
        let pos = self.entries.iter().position(|(sid, _, _)| sid == sheet_id)?;
        let meta = &self.entries[pos].1;
        if meta.content_rev != content_rev || meta.filter_slug != filter_slug {
            return None;
        }
        let paper_rect = fit_scene_into_thumb_rect(bounds, meta.scene_size_pt.0, meta.scene_size_pt.1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let width_px = (paper_rect.width() * ppp).round().clamp_or_lo(96.0, 520.0) as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let height_px = (paper_rect.height() * ppp).round().clamp_or_lo(64.0, 360.0) as u32;
        if meta.width_px != width_px || meta.height_px != height_px {
            return None;
        }
        let item = self.entries.remove(pos);
        let out = item.1.clone();
        self.entries.push(item);
        Some(out)
    }

    fn get_stale_texture(&self, sheet_id: &SheetId) -> Option<egui::TextureId> {
        self.entries
            .iter()
            .find(|(sid, meta, handle)| sid == sheet_id && !meta.failed && handle.is_some())
            .map(|(_, meta, _)| meta.tex_id)
    }

    fn take_existing_handle(&mut self, sheet_id: &SheetId) -> Option<egui::TextureHandle> {
        self.entries.iter().position(|(sid, _, _)| sid == sheet_id).and_then(|pos| self.entries.remove(pos).2)
    }

    fn insert_handle(&mut self, sheet_id: SheetId, meta: GalleryThumbSlotMeta, tex: egui::TextureHandle) {
        if let Some(pos) = self.entries.iter().position(|(sid, _, _)| sid == &sheet_id) {
            self.entries.remove(pos);
        }
        self.entries.push((sheet_id, meta, Some(tex)));
        while self.entries.len() > MAX_GALLERY_THUMB_CACHE {
            self.entries.remove(0);
        }
    }

    fn mark_failed(&mut self, req_key: &RasterRequestKey, has_warnings: bool, scene_size_pt: (f64, f64)) {
        let sheet_id = &req_key.sheet_id;
        let existing = self.entries.iter().position(|(sid, _, _)| sid == sheet_id).map(|pos| self.entries.remove(pos));
        let (prev_tex_id, prev_handle) = existing.map_or((egui::TextureId::default(), None), |(_, m, h)| (m.tex_id, h));
        let meta = GalleryThumbSlotMeta {
            content_rev: req_key.mutation_seq,
            width_px: req_key.width_px,
            height_px: req_key.height_px,
            filter_slug: req_key.filter_slug.clone(),
            tex_id: prev_tex_id,
            has_warnings,
            scene_size_pt,
            failed: true,
        };
        self.entries.push((sheet_id.clone(), meta, prev_handle));
        while self.entries.len() > MAX_GALLERY_THUMB_CACHE {
            self.entries.remove(0);
        }
    }
}

fn upload_gallery_thumb_lru(
    ctx: &egui::Context,
    cache_id: Id,
    req_key: &RasterRequestKey,
    color_img: egui::ColorImage,
    has_warnings: bool,
    scene_size_pt: (f64, f64),
) -> egui::TextureId {
    let sheet_id = &req_key.sheet_id;
    let existing = ctx.data_mut(|d| d.get_temp_mut_or_default::<GalleryThumbLruCache>(cache_id).take_existing_handle(sheet_id));
    let tex = match existing {
        Some(mut handle) => {
            handle.set(color_img, egui::TextureOptions::LINEAR);
            handle
        }
        None => ctx.load_texture(format!("canvas_scene_gallery_thumb_{}", sheet_id.as_str()), color_img, egui::TextureOptions::LINEAR),
    };
    let tex_id = tex.id();
    let meta = GalleryThumbSlotMeta {
        content_rev: req_key.mutation_seq,
        width_px: req_key.width_px,
        height_px: req_key.height_px,
        filter_slug: req_key.filter_slug.clone(),
        tex_id,
        has_warnings,
        scene_size_pt,
        failed: false,
    };
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(cache_id).insert_handle(sheet_id.clone(), meta, tex);
        // Once the gallery thumbnail texture is uploaded, release any gallery-only full scene (`CB-1207`).
        d.get_temp_mut_or_default::<CompiledSceneLruCache>(compiled_scene_lru_id()).evict_gallery_only(sheet_id);
    });
    tex_id
}

fn fit_scene_into_thumb_rect(bounds: Rect, scene_w: f64, scene_h: f64) -> Rect {
    let w = (scene_w.max(1.0)) as f32;
    let h = (scene_h.max(1.0)) as f32;
    let scale = (bounds.width() / w).min(bounds.height() / h).max(0.01);
    let fit_w = (w * scale).min(bounds.width()).max(4.0);
    let fit_h = (h * scale).min(bounds.height()).max(4.0);
    Rect::from_center_size(bounds.center(), vec2(fit_w, fit_h))
}

/// Render a live cached raster thumbnail for a `GraphSheet` or `LayoutSheet` card inside Portfolio
/// Gallery, reusing the previous texture on mutation while `cb-canvas-raster` completes and
/// falling back to a capped vector preview on Frame 1 (`R10.35`, `CB-1202`, `CB-1203`, `CB-1207`).
/// Returns `true` when the compiled `ChartScene` emits rendering warnings.
pub(in crate::egui_shell) fn render_gallery_scene_thumbnail(
    ui: &egui::Ui,
    app: &UiApp,
    sheet_id: &SheetId,
    rect: Rect,
    tokens: &Tokens,
    synchronous_raster: bool,
) -> bool {
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let content_rev = resolve_sheet_content_rev(ui.ctx(), app, sheet_id);
    let filter_slug = app.preview_filter.as_str().to_owned();
    let gallery_cache_id = gallery_thumb_lru_id();

    // Fast path: if the gallery texture is already valid for `content_rev`, paint it directly
    // without compiling or pinning a full `ChartScene` (`CB-1202`, `CB-1207`).
    let cached_hit = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id)
            .get_and_touch_for_bounds(sheet_id, content_rev, rect, ppp, &filter_slug)
    });
    if let Some(ref entry) = cached_hit
        && !entry.failed
    {
        let paper_rect = fit_scene_into_thumb_rect(rect, entry.scene_size_pt.0, entry.scene_size_pt.1);
        let painter = ui.painter_at(paper_rect);
        painter.rect_filled(paper_rect, CornerRadius::same(2), tokens.paper_white);
        painter.image(entry.tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return entry.has_warnings;
    }

    let Some(scene) = resolve_cached_scene(ui.ctx(), app, sheet_id, "gallery_thumb") else {
        return false;
    };
    let has_warnings = !scene.warnings.is_empty();
    let scene_size_pt = (scene.width_pt, scene.height_pt);
    let paper_rect = fit_scene_into_thumb_rect(rect, scene.width_pt, scene.height_pt);
    let painter = ui.painter_at(paper_rect);
    painter.rect_filled(paper_rect, CornerRadius::same(2), tokens.paper_white);

    if let Some(ref entry) = cached_hit
        && entry.failed
    {
        paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (paper_rect.width() * ppp).round().clamp_or_lo(96.0, 520.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (paper_rect.height() * ppp).round().clamp_or_lo(64.0, 360.0) as u32;
    let dpi = 96u16;

    let req_key = RasterRequestKey {
        sheet_id: sheet_id.clone(),
        mutation_seq: content_rev,
        width_px,
        height_px,
        dpi,
        filter_slug: filter_slug.clone(),
        view_affine_bits: [0; 6],
    };
    let worker = (!synchronous_raster).then(|| AsyncRasterWorkerHandle::get_or_spawn(ui.ctx())).flatten();
    if synchronous_raster || worker.is_none() {
        let mut rendered = render_scene(&scene, RenderTargetSpec { width_px, height_px, dpi }).ok();
        if let Some(ref mut img) = rendered
            && app.preview_filter != CanvasPreviewFilter::Normal
        {
            apply_canvas_preview_filter(img, app.preview_filter);
        }
        if let Some(raster) = rendered {
            let color_img = raster_to_color_image(&scene, &raster);
            let tex_id = upload_gallery_thumb_lru(ui.ctx(), gallery_cache_id, &req_key, color_img, has_warnings, scene_size_pt);
            painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        } else {
            ui.ctx().data_mut(|d| {
                d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).mark_failed(&req_key, has_warnings, scene_size_pt);
            });
            paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        }
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    if let Some(worker) = worker {
        let slot_key = (String::from("gallery_thumb"), sheet_id.clone());
        let submit_spec = SubmitJobSpec {
            slot_key,
            req_key: req_key.clone(),
            scene: &scene,
            filter: app.preview_filter,
            view_affine: None,
            may_copy: false,
            ctx_wake: ui.ctx(),
        };
        match worker.poll_or_submit(submit_spec) {
            AsyncRasterPoll::Ready(maybe_img) => {
                if let Some(color_img) = maybe_img {
                    let tex_id = upload_gallery_thumb_lru(ui.ctx(), gallery_cache_id, &req_key, color_img, has_warnings, scene_size_pt);
                    painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
                } else {
                    ui.ctx().data_mut(|d| {
                        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).mark_failed(&req_key, has_warnings, scene_size_pt);
                    });
                    paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
                }
                painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
                return has_warnings;
            }
            AsyncRasterPoll::InFlight | AsyncRasterPoll::Unavailable => {}
        }
    }

    // Reuse the previous texture for this `sheet_id` while the background worker renders (`CB-1203`).
    let stale_tex_id = ui.ctx().data(|d| d.get_temp::<GalleryThumbLruCache>(gallery_cache_id).and_then(|c| c.get_stale_texture(sheet_id)));
    if let Some(stale_tex_id) = stale_tex_id {
        painter.image(stale_tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
    } else {
        paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
    }
    painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
    has_warnings
}

pub(in crate::egui_shell) fn paint_chart_scene_vector_preview(painter: &egui::Painter, scene: &ChartScene, paper_rect: Rect) {
    // Cap vector preview fallback to light scenes so heavy graphs never re-tessellate tens of
    // thousands of paths on the UI thread while the raster worker catches up (`CB-1203`).
    if scene.primitives.len() > SYNC_FAST_PATH_MAX_PRIMITIVES {
        let inset = paper_rect.shrink((paper_rect.width().min(paper_rect.height()) * 0.14).clamp_or_lo(4.0, 24.0));
        if inset.is_positive() {
            let axis_stroke = Stroke::new(1.0, Color32::from_gray(205));
            painter.line_segment([pos2(inset.left(), inset.top()), pos2(inset.left(), inset.bottom())], axis_stroke);
            painter.line_segment([pos2(inset.left(), inset.bottom()), pos2(inset.right(), inset.bottom())], axis_stroke);
        }
        return;
    }

    let sx = paper_rect.width() / (scene.width_pt.max(1.0) as f32);
    let sy = paper_rect.height() / (scene.height_pt.max(1.0) as f32);
    let map_pt = |pt: PointPt| pos2(paper_rect.left() + (pt.x as f32) * sx, paper_rect.top() + (pt.y as f32) * sy);

    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill, stroke, .. } = prim {
            let mut pts = Vec::new();
            let mut closed = false;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(p) => {
                        if pts.len() >= 2 {
                            paint_polyline(painter, &pts, closed, fill.as_ref(), stroke.as_ref(), sx);
                        }
                        pts.clear();
                        closed = false;
                        pts.push(map_pt(p));
                    }
                    PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => {
                        pts.push(map_pt(p));
                    }
                    PathCmd::Close => closed = true,
                }
            }
            if pts.len() >= 2 {
                paint_polyline(painter, &pts, closed, fill.as_ref(), stroke.as_ref(), sx);
            }
        }
    }
}

fn paint_polyline(
    painter: &egui::Painter,
    pts: &[Pos2],
    closed: bool,
    fill: Option<&curvebook_chart::FillPaint>,
    stroke: Option<&curvebook_chart::StrokePaint>,
    scale: f32,
) {
    if closed && let Some(f) = fill {
        painter.add(egui::Shape::convex_polygon(pts.to_vec(), rgba8_to_color32(f.color), Stroke::NONE));
    }
    if let Some(s) = stroke {
        let st = Stroke::new((s.width_pt as f32 * scale).max(0.75), rgba8_to_color32(s.color));
        if closed {
            painter.add(egui::Shape::closed_line(pts.to_vec(), st));
        } else {
            painter.add(egui::Shape::line(pts.to_vec(), st));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicted_raster_can_be_resubmitted_without_forgetting_newer_work() {
        for newer_pending in [false, true] {
            let sheet_id = SheetId::new("graph");
            let slot_key = (String::from("canvas"), sheet_id.clone());
            let request = RasterRequestKey {
                sheet_id,
                mutation_seq: 0,
                width_px: 100,
                height_px: 100,
                dpi: 96,
                filter_slug: String::from("normal"),
                view_affine_bits: [0; 6],
            };
            let pending = RasterRequestKey { mutation_seq: u64::from(newer_pending), ..request.clone() };
            let mut results = RasterWorkerResults::default();
            results.last_submitted.push((slot_key.clone(), pending.clone()));
            results.store_completed(slot_key.clone(), request, None);
            // Other jobs can complete later despite being submitted earlier after coalescing.
            for idx in 0..MAX_WORKER_RESULTS {
                let sheet_id = SheetId::new(format!("other-{idx}"));
                results.store_completed((String::from("canvas"), sheet_id.clone()), RasterRequestKey { sheet_id, ..pending.clone() }, None);
            }
            let (tx, rx) = mpsc::channel();
            let handle = AsyncRasterWorkerHandle {
                owner: Arc::new(AsyncRasterWorkerOwner {
                    tx: RwLock::named("test.raster_tx", Some(tx)),
                    results: Arc::new(RwLock::named("test.raster_results", results)),
                    pending_jobs: Arc::new(AtomicUsize::new(0)),
                    join: RwLock::named("test.raster_join", None),
                }),
            };
            let scene = Arc::new(ChartScene::new("graph", "Graph", 100.0, 100.0, None));
            assert!(matches!(
                handle.poll_or_submit(SubmitJobSpec {
                    slot_key: slot_key.clone(),
                    req_key: pending.clone(),
                    scene: &scene,
                    filter: CanvasPreviewFilter::Normal,
                    view_affine: None,
                    may_copy: false,
                    ctx_wake: &egui::Context::default(),
                }),
                AsyncRasterPoll::InFlight
            ));
            if newer_pending {
                assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)), "a newer pending request must stay pending");
            } else {
                let retried = rx.try_recv().expect("evicted raster request must be resubmitted");
                assert_eq!((retried.slot_key, retried.req_key), (slot_key, pending));
            }
        }
    }
}

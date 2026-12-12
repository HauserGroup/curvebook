//! Async background scene rasterizer worker, texture caching, gallery thumbnails, and vector preview.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use curvebook_chart::{ChartScene, PathCmd, PointPt, ScenePrimitive};
use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_platform::sync::RwLock;
use curvebook_render::{RasterImage, RenderTargetSpec, apply_canvas_preview_filter, render_scene};
use egui::{Color32, CornerRadius, Id, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

use crate::UiApp;
use crate::egui_shell::{Tokens, rgba8_to_color32};

use super::CanvasViewEguiState;
use super::spatial_hover::PlottedPointSpatialIndex;

#[derive(Clone)]
pub(super) struct CachedCompiledScene {
    pub(super) mutation_seq: u64,
    pub(super) scene: Arc<ChartScene>,
    pub(super) point_index: Option<Arc<PlottedPointSpatialIndex>>,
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
    pub(super) ctx_wake: egui::Context,
    pub(super) job_guard: PendingJobGuard,
}

#[derive(Default)]
pub(super) struct RasterWorkerResults {
    pub(super) completed: Vec<((String, SheetId), RasterRequestKey, Option<RasterImage>)>,
    pub(super) last_submitted: Vec<((String, SheetId), RasterRequestKey)>,
    pub(super) submitted_count: u64,
    pub(super) rendered_count: u64,
    pub(super) worker_spawn_count: u64,
}

impl RasterWorkerResults {
    fn store_completed(&mut self, slot_key: (String, SheetId), req_key: RasterRequestKey, rendered: Option<RasterImage>) {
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
    Ready(Option<RasterImage>),
    InFlight,
    Unavailable,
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

    fn poll_or_submit(
        &self,
        slot_key: (String, SheetId),
        req_key: RasterRequestKey,
        scene: &Arc<ChartScene>,
        filter: CanvasPreviewFilter,
        ctx_wake: &egui::Context,
    ) -> AsyncRasterPoll {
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

        let rendered =
            render_scene(&job.scene, RenderTargetSpec { width_px: job.req_key.width_px, height_px: job.req_key.height_px, dpi: job.req_key.dpi })
                .ok()
                .map(|mut img| {
                    if job.filter != CanvasPreviewFilter::Normal {
                        apply_canvas_preview_filter(&mut img, job.filter);
                    }
                    img
                });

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
}

const MAX_WORKER_RESULTS: usize = 32;
const MAX_COMPILED_SCENE_CACHE: usize = 32;
const MAX_GALLERY_THUMB_CACHE: usize = 48;

#[derive(Clone, Default)]
struct CompiledSceneLruCache {
    entries: Vec<(SheetId, CachedCompiledScene)>,
}

impl CompiledSceneLruCache {
    fn get_and_touch(&mut self, sheet_id: &SheetId, seq: u64) -> Option<CachedCompiledScene> {
        let pos = self.entries.iter().position(|(sid, _)| sid == sheet_id)?;
        if self.entries[pos].1.mutation_seq != seq {
            return None;
        }
        let item = self.entries.remove(pos);
        let entry = item.1.clone();
        self.entries.push(item);
        Some(entry)
    }

    fn insert(&mut self, sheet_id: SheetId, entry: CachedCompiledScene) {
        if let Some(pos) = self.entries.iter().position(|(sid, _)| *sid == sheet_id) {
            self.entries.remove(pos);
        }
        self.entries.push((sheet_id, entry));
        while self.entries.len() > MAX_COMPILED_SCENE_CACHE {
            self.entries.remove(0);
        }
    }
}

pub(super) fn resolve_cached_scene_entry(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId) -> Option<CachedCompiledScene> {
    let seq = app.mutation_seq();
    let cache_id = Id::unique("egui_shell.compiled_scene_lru");
    let hit = ctx.data_mut(|d| d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).get_and_touch(sheet_id, seq));
    if let Some(entry) = hit {
        return Some(entry);
    }

    let compiled = app.session().render_sheet_scene(sheet_id).ok().map(Arc::new)?;
    let point_index = PlottedPointSpatialIndex::build(&compiled.plotted_points);
    let entry = CachedCompiledScene { mutation_seq: seq, scene: compiled, point_index };
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), entry.clone());
    });
    Some(entry)
}

pub(in crate::egui_shell) fn resolve_cached_scene(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, _slot_tag: &str) -> Option<Arc<ChartScene>> {
    resolve_cached_scene_entry(ctx, app, sheet_id).map(|entry| entry.scene)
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
    pub(super) slot_tag: &'a str,
    pub(super) painter: &'a egui::Painter,
}

pub(super) fn composite_async_scene_texture(ui: &egui::Ui, app: &UiApp, spec: CompositeSceneSpec<'_>, state: &mut CanvasViewEguiState) {
    let CompositeSceneSpec { scene, sheet_id, paper_rect, slot_tag, painter } = spec;
    let ppp = ui.ctx().pixels_per_point().clamp_or_lo(1.0, 4.0);
    #[allow(clippy::cast_precision_loss)]
    let max_side = ui.ctx().input(|i| i.max_texture_side).clamp_or_lo(32, 4096) as f32;
    let raw_w = (paper_rect.width() * ppp).max(32.0);
    let raw_h = (paper_rect.height() * ppp).max(32.0);
    let downscale = (max_side / raw_w.max(raw_h)).min(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (raw_w * downscale).round().clamp_or_lo(32.0, max_side) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (raw_h * downscale).round().clamp_or_lo(32.0, max_side) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let dpi = (f64::from(ppp) * 96.0).round().clamp_or_lo(72.0, 600.0) as u16;
    let filter_slug = app.preview_filter.as_str().to_owned();
    let req_key =
        RasterRequestKey { sheet_id: sheet_id.clone(), mutation_seq: app.mutation_seq(), width_px, height_px, dpi, filter_slug: filter_slug.clone() };

    let slot_matches = state.slot.last_sheet_id.as_ref() == Some(sheet_id)
        && state.slot.last_mutation_seq == req_key.mutation_seq
        && state.slot.last_width_px == width_px
        && state.slot.last_height_px == height_px
        && state.slot.last_dpi == dpi
        && state.slot.last_filter_slug == filter_slug
        && (state.slot.cached_texture.is_some() || state.slot.last_raster_failed);

    if slot_matches {
        state.slot.rendering_in_flight = false;
        if let Some(tex_id) = state.slot.cached_texture {
            painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        } else {
            paint_chart_scene_vector_preview(painter, scene, paper_rect);
        }
        return;
    }

    let worker = (!state.synchronous_raster).then(|| AsyncRasterWorkerHandle::get_or_spawn(ui.ctx())).flatten();
    if state.synchronous_raster || worker.is_none() {
        if state.synchronous_raster && (state.defer_synchronous_raster || ui.ctx().will_discard()) {
            ui.ctx().request_repaint();
            return;
        }
        let mut rendered = render_scene(scene, RenderTargetSpec { width_px, height_px, dpi }).ok();
        if let Some(ref mut img) = rendered
            && app.preview_filter != CanvasPreviewFilter::Normal
        {
            apply_canvas_preview_filter(img, app.preview_filter);
        }
        state.slot.rendering_in_flight = false;
        state.slot.last_sheet_id = Some(sheet_id.clone());
        state.slot.last_mutation_seq = req_key.mutation_seq;
        state.slot.last_width_px = width_px;
        state.slot.last_height_px = height_px;
        state.slot.last_dpi = dpi;
        state.slot.last_filter_slug = filter_slug.clone();
        if let Some(raster) = rendered {
            let color_img = raster_to_color_image(scene, &raster);
            let tex_id = upload_canvas_texture(ui.ctx(), slot_tag, color_img);
            state.slot.cached_texture = Some(tex_id);
            state.slot.last_raster_failed = false;
            painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        } else {
            state.slot.cached_texture = None;
            state.slot.last_raster_failed = true;
            paint_chart_scene_vector_preview(painter, scene, paper_rect);
        }
        return;
    }

    if let Some(worker) = worker {
        let slot_key = (slot_tag.to_owned(), sheet_id.clone());
        match worker.poll_or_submit(slot_key, req_key.clone(), scene, app.preview_filter, ui.ctx()) {
            AsyncRasterPoll::Ready(maybe_img) => {
                state.slot.rendering_in_flight = false;
                state.slot.last_sheet_id = Some(sheet_id.clone());
                state.slot.last_mutation_seq = req_key.mutation_seq;
                state.slot.last_width_px = width_px;
                state.slot.last_height_px = height_px;
                state.slot.last_dpi = dpi;
                state.slot.last_filter_slug = filter_slug;
                if let Some(raster) = maybe_img {
                    let color_img = raster_to_color_image(scene, &raster);
                    let tex_id = upload_canvas_texture(ui.ctx(), slot_tag, color_img);
                    state.slot.cached_texture = Some(tex_id);
                    state.slot.last_raster_failed = false;
                    painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                } else {
                    state.slot.cached_texture = None;
                    state.slot.last_raster_failed = true;
                    paint_chart_scene_vector_preview(painter, scene, paper_rect);
                }
                return;
            }
            AsyncRasterPoll::InFlight => {
                // Worker thread wakes `job.ctx_wake.request_repaint()` directly when done;
                // avoid polling the main thread on a 16 ms timer while rasterization runs.
                state.slot.rendering_in_flight = true;
            }
            AsyncRasterPoll::Unavailable => {
                state.slot.rendering_in_flight = false;
                state.slot.last_sheet_id = Some(sheet_id.clone());
                state.slot.last_mutation_seq = req_key.mutation_seq;
                state.slot.last_width_px = width_px;
                state.slot.last_height_px = height_px;
                state.slot.last_dpi = dpi;
                state.slot.last_filter_slug = filter_slug;
                state.slot.cached_texture = None;
                state.slot.last_raster_failed = true;
            }
        }
    }

    // While async worker finishes on frame 1, show previous cached texture or crisp vector scene preview
    if let Some(prev_tex) = state.slot.cached_texture
        && state.slot.last_sheet_id.as_ref() == Some(sheet_id)
    {
        painter.image(prev_tex, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    } else {
        paint_chart_scene_vector_preview(painter, scene, paper_rect);
    }
}

fn upload_canvas_texture(ctx: &egui::Context, slot_tag: &str, color_img: egui::ColorImage) -> egui::TextureId {
    let tex_slot_id = Id::unique(("egui_shell.canvas_tex", slot_tag));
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
    mutation_seq: u64,
    width_px: u32,
    height_px: u32,
    filter_slug: String,
    tex_id: egui::TextureId,
    failed: bool,
}

#[derive(Clone, Default)]
struct GalleryThumbLruCache {
    entries: Vec<(SheetId, GalleryThumbSlotMeta, Option<egui::TextureHandle>)>,
}

impl GalleryThumbLruCache {
    fn get_and_touch(&mut self, sheet_id: &SheetId, seq: u64, width_px: u32, height_px: u32, filter_slug: &str) -> Option<GalleryThumbSlotMeta> {
        let pos = self.entries.iter().position(|(sid, _, _)| sid == sheet_id)?;
        let meta = &self.entries[pos].1;
        if meta.mutation_seq != seq || meta.width_px != width_px || meta.height_px != height_px || meta.filter_slug != filter_slug {
            return None;
        }
        let item = self.entries.remove(pos);
        let out = item.1.clone();
        self.entries.push(item);
        Some(out)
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

    fn mark_failed(&mut self, sheet_id: &SheetId, seq: u64, width_px: u32, height_px: u32, filter_slug: String) {
        let existing = self.entries.iter().position(|(sid, _, _)| sid == sheet_id).map(|pos| self.entries.remove(pos));
        let (prev_tex_id, prev_handle) = existing.map_or((egui::TextureId::default(), None), |(_, m, h)| (m.tex_id, h));
        let meta = GalleryThumbSlotMeta { mutation_seq: seq, width_px, height_px, filter_slug, tex_id: prev_tex_id, failed: true };
        self.entries.push((sheet_id.clone(), meta, prev_handle));
        while self.entries.len() > MAX_GALLERY_THUMB_CACHE {
            self.entries.remove(0);
        }
    }
}

fn upload_gallery_thumb_lru(ctx: &egui::Context, cache_id: Id, req_key: &RasterRequestKey, color_img: egui::ColorImage) -> egui::TextureId {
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
        mutation_seq: req_key.mutation_seq,
        width_px: req_key.width_px,
        height_px: req_key.height_px,
        filter_slug: req_key.filter_slug.clone(),
        tex_id,
        failed: false,
    };
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(cache_id).insert_handle(sheet_id.clone(), meta, tex);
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
/// Gallery, falling back to instant vector preview on Frame 1 while `cb-canvas-raster` completes
/// (`R10.35`, zero idle repaints per `R17.3`). Returns `true` when the compiled `ChartScene` emits
/// rendering warnings.
pub(in crate::egui_shell) fn render_gallery_scene_thumbnail(
    ui: &egui::Ui,
    app: &UiApp,
    sheet_id: &SheetId,
    rect: Rect,
    tokens: &Tokens,
    synchronous_raster: bool,
) -> bool {
    let Some(scene) = resolve_cached_scene(ui.ctx(), app, sheet_id, "gallery_thumb") else {
        return false;
    };
    let has_warnings = !scene.warnings.is_empty();
    let paper_rect = fit_scene_into_thumb_rect(rect, scene.width_pt, scene.height_pt);
    let painter = ui.painter_at(paper_rect);
    painter.rect_filled(paper_rect, CornerRadius::same(2), tokens.paper_white);

    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let width_px = (paper_rect.width() * ppp).round().clamp_or_lo(96.0, 520.0) as u32;
    let height_px = (paper_rect.height() * ppp).round().clamp_or_lo(64.0, 360.0) as u32;
    let dpi = 96u16;
    let seq = app.mutation_seq();
    let filter_slug = app.preview_filter.as_str().to_owned();
    let gallery_cache_id = Id::unique("egui_shell.gallery_thumb_lru");

    let cached = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).get_and_touch(sheet_id, seq, width_px, height_px, &filter_slug)
    });
    if let Some(ref entry) = cached {
        if !entry.failed {
            painter.image(entry.tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        } else {
            paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        }
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    let req_key = RasterRequestKey { sheet_id: sheet_id.clone(), mutation_seq: seq, width_px, height_px, dpi, filter_slug: filter_slug.clone() };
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
            let tex_id = upload_gallery_thumb_lru(ui.ctx(), gallery_cache_id, &req_key, color_img);
            painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        } else {
            paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        }
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    if let Some(worker) = worker {
        let slot_key = (String::from("gallery_thumb"), sheet_id.clone());
        match worker.poll_or_submit(slot_key, req_key.clone(), &scene, app.preview_filter, ui.ctx()) {
            AsyncRasterPoll::Ready(maybe_img) => {
                if let Some(raster) = maybe_img {
                    let color_img = raster_to_color_image(&scene, &raster);
                    let tex_id = upload_gallery_thumb_lru(ui.ctx(), gallery_cache_id, &req_key, color_img);
                    painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
                } else {
                    ui.ctx().data_mut(|d| {
                        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).mark_failed(
                            sheet_id,
                            seq,
                            width_px,
                            height_px,
                            filter_slug,
                        );
                    });
                    paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
                }
                painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
                return has_warnings;
            }
            AsyncRasterPoll::InFlight => {
                // Worker thread wakes `ctx` once rasterization completes; render instant vector fallback on Frame 1.
            }
            AsyncRasterPoll::Unavailable => {}
        }
    }

    if let Some(ref prev) = cached
        && !prev.failed
    {
        painter.image(prev.tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
    } else {
        paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
    }
    painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
    has_warnings
}

pub(in crate::egui_shell) fn paint_chart_scene_vector_preview(painter: &egui::Painter, scene: &ChartScene, paper_rect: Rect) {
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
            let request = RasterRequestKey { sheet_id, mutation_seq: 0, width_px: 100, height_px: 100, dpi: 96, filter_slug: String::from("normal") };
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
                handle.poll_or_submit(slot_key.clone(), pending.clone(), &scene, CanvasPreviewFilter::Normal, &egui::Context::default()),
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

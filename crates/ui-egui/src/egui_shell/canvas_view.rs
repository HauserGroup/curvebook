//! Native `egui` async `ChartScene` / `LayoutScene` viewport (`docs/planning/gui-layout-spec.md`
//! §8.11A & §8.12, `R15.3`).

use curvebook_math::SafeClamp;
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use curvebook_chart::equation_box::resolve_model_equation_hit_bounds;
use curvebook_chart::{ChartScene, PathCmd, PointPt, RectPt, ScenePrimitive};
use curvebook_doc::{
    AnalysisKind, EquationDisplayMode, GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject, LayoutItem, LayoutSheet, ProjectDocument,
    RectPt as DocRectPt, ResultSheet, SheetId, TableArchetype,
};
use curvebook_fit::tex_format::{
    format_linear_regression_equation_tex, format_model_equation_tex_for_dataset, format_number_sig_figs, format_polynomial_equation_tex,
};
use curvebook_palette::{CanvasPreviewFilter, Rgba8};
use curvebook_platform::sync::RwLock;
use curvebook_render::{RasterImage, RenderTargetSpec, apply_canvas_preview_filter, render_scene};
use curvebook_tools::GridCellCoord;
use curvebook_tools::canvas::{MAX_ZOOM, MIN_ZOOM, PhysicalUnit, SnapGuide, SnapOrientation, SnapSource};
use egui::{Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{
    ActionMenuEntry, ActionMenuItem, ActionMenuSpec, LinkButtonSpec, TooltipSpec, action_menu_popup, link_button, show_floating_tooltip,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, rgba8_to_color32};
use crate::i18n::tr;
use crate::inspect::ZLayer;

const RULER_THICKNESS_PT: f32 = 24.0;
const BREADCRUMB_HEIGHT_PT: f32 = 28.0;

/// Active gesture kind on an embedded canvas image or annotation (`R13.4` / `R13.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageGestureKind {
    Move,
    ResizeCorner { left: bool, top: bool },
    Rotate,
    MoveLineEndpoint { is_end: bool },
}

/// Interactive drag/resize/rotate state for embedded images, tables, shapes & lines on `GraphSheet` and `LayoutSheet`.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageTransformGestureState {
    pub sheet_id: SheetId,
    pub is_layout: bool,
    pub target_index: usize,
    pub kind: ImageGestureKind,
    pub start_scene_pt: [f64; 2],
    pub start_screen_pt: [f32; 2],
    pub initial_bounds_pt: DocRectPt,
    pub current_bounds_pt: DocRectPt,
    pub initial_rotation_deg: f64,
    pub current_rotation_deg: f64,
    pub initial_lock_aspect: bool,
    pub shift_unlocked: bool,
    pub initial_line_pts: Option<[(f64, f64); 2]>,
    pub current_line_pts: Option<[(f64, f64); 2]>,
}

/// Active inline text editor state for a double-clicked `GraphAnnotation::TextBox` on `GraphSheet`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTextBoxEditState {
    pub sheet_id: SheetId,
    pub annotation_index: usize,
    pub original_markdown: String,
    pub draft_markdown: String,
    pub needs_focus: bool,
}

/// Live plotted-point / heatmap / colorbar hover readout rendered in the canvas overlay and footer.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasHoverReadout {
    pub source_sheet_id: Option<SheetId>,
    pub point_index: Option<usize>,
    pub row: Option<usize>,
    pub col: Option<usize>,
    pub label: String,
    pub value_summary: String,
}

/// Active interactive layout panel drag/resize gesture on `LayoutSheet`.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPanelDragState {
    pub sheet_id: SheetId,
    pub item_index: usize,
    pub start_scene_pt: [f64; 2],
    pub initial_bounds_pt: DocRectPt,
    pub current_bounds_pt: DocRectPt,
    pub resizing_corner: bool,
}

/// Cached scene raster/async status slot inside [`CanvasViewEguiState`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CanvasSceneRenderSlot {
    pub cached_texture: Option<egui::TextureId>,
    pub last_raster_failed: bool,
    pub last_sheet_id: Option<SheetId>,
    pub last_mutation_seq: u64,
    pub last_width_px: u32,
    pub last_height_px: u32,
    pub last_dpi: u16,
    pub last_filter_slug: String,
    pub rendering_in_flight: bool,
    pub layout_return_breadcrumb: Option<SheetId>,
}

/// Per-sheet persistent viewport pan, Fit zoom, & selection state (`FA-SEC16-10`, `R20.4`, `R29.1`).
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasPerSheetViewportState {
    pub pan_pt: [f32; 2],
    pub selected_panel_index: Option<usize>,
    pub selected_graph_annotation: Option<usize>,
    pub fit_zoom_active: bool,
    pub last_fit_scale: f32,
    pub manual_zoom: f64,
    pub user_zoomed_in_session: bool,
}

impl Default for CanvasPerSheetViewportState {
    fn default() -> Self {
        Self {
            pan_pt: [0.0, 0.0],
            selected_panel_index: None,
            selected_graph_annotation: None,
            fit_zoom_active: true,
            last_fit_scale: 1.0,
            manual_zoom: 1.0,
            user_zoomed_in_session: false,
        }
    }
}

/// Persistent `egui_shell` viewport state for `GraphSheet` and `LayoutSheet` scenes (`R15.3`, `R20.4`).
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasViewEguiState {
    pub slot: CanvasSceneRenderSlot,
    pub hover_readout: Option<CanvasHoverReadout>,
    pub pan_pt: [f32; 2],
    pub selected_panel_index: Option<usize>,
    pub active_snap_guides: Vec<SnapGuide>,
    pub layout_drag: Option<LayoutPanelDragState>,
    pub last_snap_readout: Option<String>,
    pub km_at_risk_rows: usize,
    pub tex_equation_count: usize,
    /// Render uncached scenes inline synchronously (used by software screenshot capture).
    pub synchronous_raster: bool,
    /// Defer synchronous rasterization on warmup layout passes (`pass == 0`) so offscreen capture
    /// does not rasterize transient pre-settlement canvas sizes twice.
    pub defer_synchronous_raster: bool,
    /// Active layout panel or canvas right-click context menu `(layout_sheet_id, opt_item_index, anchor_pos_pt)`.
    pub layout_context_menu: Option<(SheetId, Option<usize>, Pos2)>,
    /// Selected annotation index on the active `GraphSheet` (`EmbeddedResultTable` or `EmbeddedImage`).
    pub selected_graph_annotation: Option<usize>,
    /// Active `GraphSheet` right-click context menu `(graph_sheet_id, opt_ann_index, screen_anchor, scene_pt)`.
    pub graph_context_menu: Option<(SheetId, Option<usize>, Pos2, [f64; 2])>,
    /// Active move / corner-resize / rotation / endpoint gesture on a graph or layout embedded object.
    pub image_gesture: Option<ImageTransformGestureState>,
    /// Active inline text editor for a double-clicked `GraphAnnotation::TextBox`.
    pub editing_textbox: Option<InlineTextBoxEditState>,
    /// Last rendered active canvas sheet and paper rect/scene dimensions (for accurate footer cursor coords).
    pub last_active_paper_sheet_id: Option<SheetId>,
    pub last_paper_rect_pt: Option<Rect>,
    pub last_scene_size_pt: Option<[f64; 2]>,
    /// Sheet whose pan & selection are currently materialized in `pan_pt` / `selected_*`.
    pub active_viewport_sheet: Option<SheetId>,
    /// Saved pan & selection state keyed per [`SheetId`].
    pub sheet_viewports: BTreeMap<SheetId, CanvasPerSheetViewportState>,
    /// Whether `Fit` zoom is currently active on this viewport (`true` on open; recalculates on resize/split-drag;
    /// manual zoom overrides exit `Fit` and persist until `Fit` is re-selected; `R20.4`).
    pub fit_zoom_active: bool,
    /// Cached `fit_scale` from the most recent `Fit` calculation, anchored when manual zoom takes over.
    pub last_fit_scale: f32,
    /// Per-pane manual zoom multiplier applied relative to `last_fit_scale` when `!fit_zoom_active`.
    pub manual_zoom: f64,
    /// Whether the user explicitly zoomed the active sheet in this session (`R29.1`).
    pub user_zoomed_in_session: bool,
    /// Most recent effective scene-to-viewport scale (`eff_scale`) rendered in this pane (`R29.1`).
    pub last_effective_scale: f32,
    /// Active hover dwell target `(sheet_id, Some(point_index) | None for colorbar)` (`R20.21`).
    pub hover_dwell_key: Option<(SheetId, Option<usize>)>,
    /// Timestamp (`ui.time`) when the current hover dwell target started (`R20.21`).
    pub hover_dwell_started_sec: Option<f64>,
    /// Whether the `450 ms` canvas point/colorbar hover card is currently open (`R20.21`).
    pub hover_dwell_card_open: bool,
}

impl Default for CanvasViewEguiState {
    fn default() -> Self {
        Self {
            slot: CanvasSceneRenderSlot::default(),
            hover_readout: None,
            pan_pt: [0.0, 0.0],
            selected_panel_index: None,
            active_snap_guides: Vec::new(),
            layout_drag: None,
            last_snap_readout: None,
            km_at_risk_rows: 0,
            tex_equation_count: 0,
            synchronous_raster: false,
            defer_synchronous_raster: false,
            layout_context_menu: None,
            selected_graph_annotation: None,
            graph_context_menu: None,
            image_gesture: None,
            editing_textbox: None,
            last_active_paper_sheet_id: None,
            last_paper_rect_pt: None,
            last_scene_size_pt: None,
            active_viewport_sheet: None,
            sheet_viewports: BTreeMap::new(),
            fit_zoom_active: true,
            last_fit_scale: 1.0,
            manual_zoom: 1.0,
            user_zoomed_in_session: false,
            last_effective_scale: 1.0,
            hover_dwell_key: None,
            hover_dwell_started_sec: None,
            hover_dwell_card_open: false,
        }
    }
}

impl CanvasViewEguiState {
    /// Return `(selected_panel_index, selected_graph_annotation)` scoped to `sheet_id` (`GAP-07-01`).
    ///
    /// Reads the live fields when `sheet_id` matches [`Self::active_viewport_sheet`] (or before the
    /// first viewport sync), and falls back to saved per-sheet state in [`Self::sheet_viewports`]
    /// so stale selections from a previously viewed sheet never leak into another sheet's inspector.
    #[must_use]
    pub fn selection_for_sheet(&self, sheet_id: Option<&SheetId>) -> (Option<usize>, Option<usize>) {
        let Some(target) = sheet_id else {
            return (self.selected_panel_index, self.selected_graph_annotation);
        };
        if self.active_viewport_sheet.as_ref() == Some(target) || self.active_viewport_sheet.is_none() {
            (self.selected_panel_index, self.selected_graph_annotation)
        } else if let Some(saved) = self.sheet_viewports.get(target) {
            (saved.selected_panel_index, saved.selected_graph_annotation)
        } else {
            (None, None)
        }
    }

    /// Exit `Fit` and apply manual `zoom` to this pane's active sheet (`R29.1`).
    pub fn apply_manual_zoom(&mut self, sheet_id: Option<&SheetId>, zoom: f64) {
        let clamped = if zoom.is_finite() { zoom.clamp_or_lo(0.1, 8.0) } else { 1.0 };
        self.manual_zoom = clamped;
        self.fit_zoom_active = false;
        self.user_zoomed_in_session = true;
        if let Some(sid) = sheet_id.or(self.active_viewport_sheet.as_ref()).cloned() {
            self.active_viewport_sheet.get_or_insert_with(|| sid.clone());
            let entry = self.sheet_viewports.entry(sid).or_default();
            entry.fit_zoom_active = false;
            entry.manual_zoom = clamped;
            entry.user_zoomed_in_session = true;
        }
    }

    /// Restore `Fit` zoom and center pan for this pane (`R29.1`).
    pub fn reset_to_fit(&mut self, sheet_id: Option<&SheetId>) {
        self.fit_zoom_active = true;
        self.manual_zoom = 1.0;
        self.user_zoomed_in_session = false;
        self.pan_pt = [0.0, 0.0];
        if let Some(sid) = sheet_id.or(self.active_viewport_sheet.as_ref())
            && let Some(vp) = self.sheet_viewports.get_mut(sid)
        {
            vp.pan_pt = [0.0, 0.0];
            vp.fit_zoom_active = true;
            vp.manual_zoom = 1.0;
            vp.user_zoomed_in_session = false;
        }
    }
}

/// Resolve `(focused_sheet_id, is_secondary_split)` for the currently focused center pane (`R29.1`).
pub(crate) fn focused_pane_sheet_and_slot(app: &UiApp) -> (Option<SheetId>, bool) {
    let doc = app.document();
    let is_secondary = app.split.enabled && app.egui_views.center_stage.focused_split_pane == super::center_stage::SplitPaneSlot::Secondary;
    (app.split.focused_pane_sheet(doc, is_secondary), is_secondary)
}

/// Return the [`CanvasViewEguiState`] belonging to the currently focused pane (`R29.1`).
#[must_use]
pub(crate) fn focused_canvas_view<'a>(app: &UiApp, views: &'a super::EguiShellViewState) -> &'a CanvasViewEguiState {
    if app.split.enabled && views.center_stage.focused_split_pane == super::center_stage::SplitPaneSlot::Secondary {
        &views.center_stage.secondary_canvas_view
    } else {
        &views.canvas_view
    }
}

/// Apply an explicit manual zoom multiplier to ONLY the focused pane and its sheet (`R29.1`).
pub(crate) fn apply_focused_manual_zoom(app: &mut UiApp, zoom: f64) -> f64 {
    let clamped = if zoom.is_finite() { zoom.clamp_or_lo(0.1, 8.0) } else { 1.0 };
    let (target_sid, is_secondary) = focused_pane_sheet_and_slot(app);
    app.canvas_dialogs.canvas.zoom = clamped;
    app.canvas_dialogs.pan_zoom.zoom = clamped;
    if let Some(ref sid) = target_sid {
        app.canvas_dialogs.mark_sheet_zoomed_in_session(sid);
    }
    let view = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    view.apply_manual_zoom(target_sid.as_ref(), clamped);
    clamped
}

/// Multiply the focused pane's manual zoom by `factor` (`R29.1`).
pub(crate) fn step_focused_manual_zoom(app: &mut UiApp, factor: f64) -> f64 {
    let (target_sid, is_secondary) = focused_pane_sheet_and_slot(app);
    let cur_view = if is_secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
    let cur = if cur_view.fit_zoom_active { f64::from(cur_view.last_effective_scale.max(0.1)) } else { cur_view.manual_zoom };
    let next = (cur * factor).clamp_or_lo(0.1, 8.0);
    app.canvas_dialogs.canvas.zoom = next;
    app.canvas_dialogs.pan_zoom.zoom = next;
    if let Some(ref sid) = target_sid {
        app.canvas_dialogs.mark_sheet_zoomed_in_session(sid);
    }
    let view = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    view.apply_manual_zoom(target_sid.as_ref(), next);
    next
}

/// Apply a pinch/wheel zoom to the pane that supplied the pointer anchor (`R29.1`).
pub(crate) fn apply_pane_pinch_zoom(app: &mut UiApp, secondary: bool, scale_delta: f64, anchor_pt: [f64; 2]) {
    if app.split.enabled {
        let target = app.split.focused_pane_sheet(app.document(), secondary);
        let view = if secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
        let Some(sheet_id) = target.filter(|id| view.active_viewport_sheet.as_ref() == Some(id)) else { return };
        if !scale_delta.is_finite() || scale_delta <= 0.0 || !anchor_pt.iter().all(|v| v.is_finite()) {
            return;
        }
        let old_scale = if view.fit_zoom_active { f64::from(view.last_effective_scale.max(0.1)) } else { view.manual_zoom.clamp_or_lo(0.1, 8.0) };
        let next = (old_scale * scale_delta).clamp_or_lo(0.1, 8.0);
        let new_scale = next;
        let mut camera = curvebook_tools::PanZoomInertiaState { zoom: old_scale, pan_pt: view.pan_pt.map(f64::from), ..Default::default() };
        camera.apply_pinch_zoom(new_scale / old_scale, anchor_pt);
        #[allow(clippy::cast_possible_truncation)]
        let pan = camera.pan_pt.map(|value| value as f32);
        if !pan.iter().all(|v| v.is_finite()) {
            return;
        }
        view.pan_pt = pan;
        view.apply_manual_zoom(Some(&sheet_id), next);
        app.canvas_dialogs.mark_sheet_zoomed_in_session(&sheet_id);
        return;
    }

    let (target_sid, is_secondary) = focused_pane_sheet_and_slot(app);
    let cur_view = if is_secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
    let cur = if cur_view.fit_zoom_active { f64::from(cur_view.last_effective_scale.max(0.1)) } else { cur_view.manual_zoom };
    app.canvas_dialogs.pan_zoom.zoom = cur;
    app.canvas_dialogs.pan_zoom.apply_pinch_zoom(scale_delta, anchor_pt);
    let next = app.canvas_dialogs.pan_zoom.zoom.clamp_or_lo(0.1, 8.0);
    app.canvas_dialogs.canvas.zoom = next;
    app.canvas_dialogs.canvas.pan_pt = curvebook_chart::PointPt::new(app.canvas_dialogs.pan_zoom.pan_pt[0], app.canvas_dialogs.pan_zoom.pan_pt[1]);
    if let Some(ref sid) = target_sid {
        app.canvas_dialogs.mark_sheet_zoomed_in_session(sid);
    }
    let view = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    view.apply_manual_zoom(target_sid.as_ref(), next);
}

/// Apply a legacy viewport event to the focused pane.
pub(crate) fn apply_focused_pinch_zoom(app: &mut UiApp, scale_delta: f64, mut anchor_pt: [f64; 2]) {
    let (_, secondary) = focused_pane_sheet_and_slot(app);
    if app.split.enabled {
        let view = focused_canvas_view(app, &app.egui_views);
        if let Some(paper) = view.last_paper_rect_pt {
            anchor_pt[0] -= f64::from(paper.center().x - view.pan_pt[0]);
            anchor_pt[1] -= f64::from(paper.center().y - view.pan_pt[1]);
        }
    }
    apply_pane_pinch_zoom(app, secondary, scale_delta, anchor_pt);
}

/// Reset ONLY the focused pane to `Fit` (`R29.1`).
pub(crate) fn reset_focused_zoom_to_fit(app: &mut UiApp) {
    let (target_sid, is_secondary) = focused_pane_sheet_and_slot(app);
    if app.split.enabled {
        app.canvas_dialogs.reset_zoom_to_fit();
    } else {
        app.canvas_dialogs.reset_sheet_zoom_to_fit(target_sid.as_ref());
    }
    let view = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    view.reset_to_fit(target_sid.as_ref());
}

/// Input bundle passed to [`render_canvas_view`] (keeping argument count within `<= 7`).
#[derive(Debug, Clone, Copy)]
pub struct CanvasViewContext<'a> {
    pub tokens: &'a Tokens,
    pub enabled: bool,
    pub is_secondary_split: bool,
}

/// Per-frame viewport report returned by [`render_canvas_view`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CanvasViewFrameReport {
    pub canvas_rect_pt: Option<Rect>,
    pub canvas_widget_id: Option<egui::Id>,
    pub hover_readout: Option<CanvasHoverReadout>,
    pub layout_breadcrumb_shown: bool,
    pub paper_rect_pt: Option<Rect>,
    pub km_track_rect_pt: Option<Rect>,
    pub snap_guide_count: usize,
    pub tex_equation_rects_pt: Vec<Rect>,
    pub colorbar_hovered: bool,
    pub async_rendering_in_flight: bool,
    pub grid_overlay_shown: bool,
}

const PLOTTED_POINT_SPATIAL_INDEX_THRESHOLD: usize = 256;

#[derive(Clone)]
struct PlottedPointSpatialIndex {
    /// `(center_pt.x, original_index)` sorted by `x` (`f64::total_cmp`), then `original_index`.
    x_sorted: Vec<(f64, usize)>,
    /// Maximum finite `radius_pt` across all `plotted_points`.
    max_radius_pt: f64,
}

impl PlottedPointSpatialIndex {
    fn build(points: &[curvebook_chart::PlottedPointMeta]) -> Option<Arc<Self>> {
        if points.len() <= PLOTTED_POINT_SPATIAL_INDEX_THRESHOLD {
            return None;
        }
        let mut x_sorted = Vec::with_capacity(points.len());
        let mut max_radius_pt = 0.0_f64;
        for (idx, meta) in points.iter().enumerate() {
            if !meta.radius_pt.is_finite() {
                return None;
            }
            if meta.center_pt.x.is_finite() && meta.center_pt.y.is_finite() {
                x_sorted.push((meta.center_pt.x, idx));
                if meta.radius_pt > max_radius_pt {
                    max_radius_pt = meta.radius_pt;
                }
            }
        }
        x_sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        Some(Arc::new(Self { x_sorted, max_radius_pt }))
    }
}

#[derive(Clone)]
struct CachedCompiledScene {
    mutation_seq: u64,
    scene: Arc<ChartScene>,
    point_index: Option<Arc<PlottedPointSpatialIndex>>,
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

struct PendingJobGuard(Arc<AtomicUsize>);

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

struct RasterJobRequest {
    slot_key: (String, SheetId),
    req_key: RasterRequestKey,
    scene: Arc<ChartScene>,
    filter: CanvasPreviewFilter,
    ctx_wake: egui::Context,
    job_guard: PendingJobGuard,
}

#[derive(Default)]
struct RasterWorkerResults {
    completed: Vec<((String, SheetId), RasterRequestKey, Option<RasterImage>)>,
    last_submitted: Vec<((String, SheetId), RasterRequestKey)>,
    submitted_count: u64,
    rendered_count: u64,
    worker_spawn_count: u64,
}

struct AsyncRasterWorkerOwner {
    tx: RwLock<Option<mpsc::Sender<RasterJobRequest>>>,
    results: Arc<RwLock<RasterWorkerResults>>,
    pending_jobs: Arc<AtomicUsize>,
    join: RwLock<Option<std::thread::JoinHandle<()>>>,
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
struct AsyncRasterWorkerHandle {
    owner: Arc<AsyncRasterWorkerOwner>,
}

enum AsyncRasterPoll {
    Ready(Option<RasterImage>),
    InFlight,
    Unavailable,
}

impl AsyncRasterWorkerHandle {
    fn try_get(ctx: &egui::Context) -> Option<Self> {
        let worker_id = Id::unique("egui_shell.canvas_async_worker");
        ctx.data(|d| d.get_temp::<Self>(worker_id))
    }

    fn prune_deleted_sheets(&self, doc: &ProjectDocument) {
        let exists = |id: &SheetId| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some();
        if let Ok(mut guard) = self.owner.results.write_or_recover() {
            guard.completed.retain(|((_, sid), _, _)| exists(sid));
            guard.last_submitted.retain(|((_, sid), _)| exists(sid));
        }
    }

    fn get_or_spawn(ctx: &egui::Context) -> Option<Self> {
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
                if let Some(entry) = guard.last_submitted.iter_mut().find(|(sk, _)| *sk == slot_key) {
                    entry.1 = req_key;
                } else {
                    guard.last_submitted.push((slot_key, req_key));
                }
                guard.submitted_count = guard.submitted_count.saturating_add(1);
                return AsyncRasterPoll::InFlight;
            }
        }
        AsyncRasterPoll::Unavailable
    }
}

fn coalesce_pending_raster_jobs(rx: &mpsc::Receiver<RasterJobRequest>, pending: &mut Vec<RasterJobRequest>) {
    while let Ok(next) = rx.try_recv() {
        if let Some(existing) = pending.iter_mut().find(|job| job.slot_key == next.slot_key) {
            // Supersede any unstarted request for the same slot before rendering begins.
            *existing = next;
        } else {
            pending.push(next);
        }
    }
}

fn raster_worker_loop(rx: &mpsc::Receiver<RasterJobRequest>, results: &RwLock<RasterWorkerResults>) {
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
                if let Some(slot) = guard.completed.iter_mut().find(|(sk, _, _)| *sk == job.slot_key) {
                    *slot = (job.slot_key, job.req_key, rendered);
                } else {
                    guard.completed.push((job.slot_key, job.req_key, rendered));
                }
            }
        }
        if !superseded && let Some(ctx) = wake_guard.ctx.take() {
            ctx.request_repaint();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RasterRequestKey {
    sheet_id: SheetId,
    mutation_seq: u64,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    filter_slug: String,
}

#[derive(Debug, Clone)]
struct ColorbarRegion {
    rect_pt: RectPt,
    steps: Vec<(RectPt, Rgba8)>,
    min_val: f64,
    max_val: f64,
}

/// Render the active `GraphSheet` or `LayoutSheet` inside `CenterStage` (`§8.11A` / `§8.12`).
pub fn render_canvas_view(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut CanvasViewEguiState,
    ctx_in: CanvasViewContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> CanvasViewFrameReport {
    let active_id = app.document().active_sheet_id.clone();
    render_canvas_view_for_sheet(ui, app, active_id.as_ref(), state, ctx_in, meta, intents)
}

/// Render a specific `GraphSheet` or `LayoutSheet` inside `ui` (`§8.11A` / `§8.12`).
pub fn render_canvas_view_for_sheet(
    ui: &mut egui::Ui,
    app: &UiApp,
    sheet_id: Option<&SheetId>,
    state: &mut CanvasViewEguiState,
    ctx_in: CanvasViewContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> CanvasViewFrameReport {
    let mut report = CanvasViewFrameReport::default();
    let full_rect = ui.available_rect_before_wrap();
    if !full_rect.is_positive() {
        return report;
    }

    let tokens = ctx_in.tokens;
    let doc = app.document();
    let Some(target_id) = sheet_id else {
        return report;
    };

    let gs_opt = doc.graph_sheet(target_id);
    let ls_opt = doc.layout_sheet(target_id);
    if gs_opt.is_none() && ls_opt.is_none() {
        return report;
    }

    sync_canvas_sheet_viewport_state(state, doc, &app.canvas_dialogs, target_id);
    if let Some(worker) = AsyncRasterWorkerHandle::try_get(ui.ctx()) {
        worker.prune_deleted_sheets(doc);
    }

    // Clear stale layout drill-down breadcrumb when target layout no longer exists or user returned to layout.
    if ls_opt.is_some() && state.slot.layout_return_breadcrumb.as_ref() == Some(target_id) {
        state.slot.layout_return_breadcrumb = None;
    } else if let Some(bc_id) = state.slot.layout_return_breadcrumb.as_ref()
        && doc.layout_sheet(bc_id).is_none()
    {
        state.slot.layout_return_breadcrumb = None;
    }

    let mut content_rect = full_rect;
    if gs_opt.is_some()
        && let Some(layout_id) = state.slot.layout_return_breadcrumb.clone()
        && let Some(ls) = doc.layout_sheet(&layout_id)
        && content_rect.height() >= BREADCRUMB_HEIGHT_PT + 40.0
    {
        let bc_rect = Rect::from_min_size(content_rect.min, vec2(content_rect.width(), BREADCRUMB_HEIGHT_PT));
        content_rect = Rect::from_min_max(pos2(content_rect.left(), bc_rect.bottom()), content_rect.max);
        render_layout_breadcrumb_bar(ui, bc_rect, (ls, gs_opt), state, &ctx_in, meta, intents);
        report.layout_breadcrumb_shown = true;
    }

    let mut mat_rect = content_rect;
    let show_rulers = app.canvas_dialogs.rulers_visible && mat_rect.width() > 96.0 && mat_rect.height() > 96.0;
    let (top_ruler_rect, left_ruler_rect) = if show_rulers {
        let top_r = Rect::from_min_size(
            pos2(mat_rect.left() + RULER_THICKNESS_PT, mat_rect.top()),
            vec2((mat_rect.width() - RULER_THICKNESS_PT).max(1.0), RULER_THICKNESS_PT),
        );
        let left_r = Rect::from_min_size(
            pos2(mat_rect.left(), mat_rect.top() + RULER_THICKNESS_PT),
            vec2(RULER_THICKNESS_PT, (mat_rect.height() - RULER_THICKNESS_PT).max(1.0)),
        );
        mat_rect = Rect::from_min_max(pos2(mat_rect.left() + RULER_THICKNESS_PT, mat_rect.top() + RULER_THICKNESS_PT), mat_rect.max);
        (Some(top_r), Some(left_r))
    } else {
        (None, None)
    };

    report.canvas_rect_pt = Some(mat_rect);
    let slot_tag = if ctx_in.is_secondary_split { "split" } else { "main" };
    let wid = if ctx_in.is_secondary_split { "canvas.split.viewport" } else { "canvas.viewport" };
    ui.advance_cursor_after_rect(mat_rect);
    let resp = ui.interact(
        mat_rect,
        Id::unique(("egui_shell.canvas_viewport", slot_tag)),
        if ctx_in.enabled { Sense::click_and_drag() } else { Sense::hover() },
    );
    let canvas_enabled = ctx_in.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Canvas, canvas_enabled, String::from("Graph / Layout Canvas")));
    report.canvas_widget_id = Some(resp.id);
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: wid,
            role: "canvas",
            label: "Graph / Layout Canvas",
            command_id: None,
            value: None,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );

    ui.painter().rect_filled(mat_rect, CornerRadius::ZERO, tokens.canvas_mat);

    let cached_scene = resolve_cached_scene_entry(ui.ctx(), app, target_id);
    let scene = cached_scene.as_ref().map(|entry| entry.scene.clone());
    let point_index = cached_scene.as_ref().and_then(|entry| entry.point_index.as_deref());
    let (scene_w_pt, scene_h_pt) = scene.as_ref().map_or((480.0_f32, 340.0_f32), |s| (s.width_pt.max(60.0) as f32, s.height_pt.max(60.0) as f32));

    // Reserve space below paper for KM Number-at-Risk alignment track when Survival graph enables it
    let km_reserve_h = if gs_opt.is_some_and(should_show_km_track) { 64.0 } else { 0.0 };
    #[allow(clippy::cast_possible_truncation)]
    let zoom = (state.manual_zoom as f32).clamp_or_lo(MIN_ZOOM as f32, MAX_ZOOM as f32);
    let fit_scale = ((mat_rect.width() - 28.0).max(40.0) / scene_w_pt)
        .min((mat_rect.height() - 28.0 - km_reserve_h).max(40.0) / scene_h_pt)
        .clamp_or_lo(0.2, 4.0);
    if state.fit_zoom_active {
        state.last_fit_scale = fit_scale;
    }
    let eff_scale = if state.fit_zoom_active { fit_scale } else { zoom.clamp_or_lo(0.1, 8.0) };
    if (state.last_effective_scale - eff_scale).abs() > 1e-4 {
        ui.ctx().request_repaint();
    }
    state.last_effective_scale = eff_scale;
    let paper_size = vec2(scene_w_pt * eff_scale, scene_h_pt * eff_scale);
    let mut pan = vec2(state.pan_pt[0], state.pan_pt[1]);
    if !app.split.enabled {
        pan += vec2(app.canvas_dialogs.canvas.pan_pt.x as f32, app.canvas_dialogs.canvas.pan_pt.y as f32);
    }
    let unpanned_paper_center = mat_rect.center() + vec2(0.0, -km_reserve_h * 0.4);
    let paper_center = unpanned_paper_center + pan;
    let paper_rect = Rect::from_center_size(paper_center, paper_size);
    report.paper_rect_pt = Some(paper_rect);
    state.last_active_paper_sheet_id = Some(target_id.clone());
    state.last_paper_rect_pt = Some(paper_rect);
    state.last_scene_size_pt = Some([f64::from(scene_w_pt), f64::from(scene_h_pt)]);

    if let (Some(tr_r), Some(lr_r)) = (top_ruler_rect, left_ruler_rect) {
        render_canvas_rulers(
            ui,
            CanvasRulersSpec { mat_rect, top_r: tr_r, left_r: lr_r, paper_rect, eff_scale, unit: app.canvas_dialogs.ruler_unit, tokens },
        );
    }

    // Paint paper card (`paper_white`, `card_edge`, two-layer `elevation_card`) inside clipped mat_rect.
    let clipped_painter = ui.painter().with_clip_rect(mat_rect);
    let snapped_paper = super::ui_kit::snap_rect_px(paper_rect, clipped_painter.pixels_per_point());
    super::ui_kit::paint_elevation_shadows(&clipped_painter, snapped_paper, CornerRadius::ZERO, tokens.elevation_card);
    let edge_col = super::ui_kit::card_edge_color(tokens);
    super::ui_kit::paint_rect_snapped(
        &clipped_painter,
        snapped_paper,
        CornerRadius::ZERO,
        tokens.paper_white,
        Stroke::new(tokens.metrics.stroke_thin_pt, edge_col),
        StrokeKind::Inside,
    );

    if let Some(ref sc) = scene {
        composite_async_scene_texture(
            ui,
            app,
            CompositeSceneSpec { scene: sc, sheet_id: target_id, paper_rect: snapped_paper, slot_tag, painter: &clipped_painter },
            state,
        );
    }
    report.async_rendering_in_flight = state.slot.rendering_in_flight;

    if app.canvas_dialogs.grid_overlay_visible {
        paint_canvas_grid_overlay(&clipped_painter, mat_rect, paper_rect, scene_w_pt, scene_h_pt, app.canvas_dialogs.grid_overlay_spacing_pt, tokens);
        report.grid_overlay_shown = true;
    }

    if let Some(gs) = gs_opt
        && let Some(ref sc) = scene
    {
        render_graph_hud_overlays(
            ui,
            GraphHudInput { painter: &clipped_painter, app, gs, scene: sc, point_index, mat_rect, paper_rect, canvas_resp: &resp, ctx_in: &ctx_in },
            state,
            meta,
            intents,
            &mut report,
        );
    } else if let Some(ls) = ls_opt {
        render_layout_hud_overlays(
            ui,
            LayoutHudInput {
                painter: &clipped_painter,
                app,
                ls,
                scene: scene.as_deref(),
                mat_rect,
                paper_rect,
                eff_scale,
                canvas_resp: &resp,
                ctx_in: &ctx_in,
            },
            state,
            meta,
            intents,
            &mut report,
        );
    }

    // Pan gesture when dragging empty canvas with middle-mouse or Pan tool
    if ctx_in.enabled && resp.dragged_by(egui::PointerButton::Middle) {
        let drag_delta = resp.drag_delta();
        if drag_delta != egui::Vec2::ZERO {
            intents.push(UiIntent::CanvasPanDelta { secondary: ctx_in.is_secondary_split, delta_x: drag_delta.x, delta_y: drag_delta.y });
        }
    }

    // Wheel pan / Ctrl+Meta wheel zoom / trackpad pinch zoom over canvas viewport
    if ctx_in.enabled {
        let pointer_pos = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()));
        let over_canvas = pointer_pos.is_some_and(|p| mat_rect.contains(p)) || resp.hovered();
        if over_canvas {
            let anchor = pointer_pos.unwrap_or(unpanned_paper_center);
            let anchor_pt = [f64::from(anchor.x - unpanned_paper_center.x), f64::from(anchor.y - unpanned_paper_center.y)];
            let zoom_delta = ui.input(|i| i.zoom_delta());
            if zoom_delta.is_finite() && (zoom_delta - 1.0).abs() > 1e-4 {
                intents.push(UiIntent::CanvasPinchZoom { secondary: ctx_in.is_secondary_split, scale_delta: f64::from(zoom_delta), anchor_pt });
            }
            let (scroll_delta, mods) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers));
            if scroll_delta != egui::Vec2::ZERO {
                if mods.ctrl || mods.command || mods.mac_cmd {
                    let scale_delta = (f64::from(-scroll_delta.y) * 0.002).exp().clamp_or_lo(0.5, 2.0);
                    intents.push(UiIntent::CanvasPinchZoom { secondary: ctx_in.is_secondary_split, scale_delta, anchor_pt });
                } else {
                    intents.push(UiIntent::CanvasPanDelta { secondary: ctx_in.is_secondary_split, delta_x: scroll_delta.x, delta_y: scroll_delta.y });
                }
                ui.input_mut(|i| {
                    i.smooth_scroll_delta = egui::Vec2::ZERO;
                });
            }
        }
    }

    state.sheet_viewports.insert(
        target_id.clone(),
        CanvasPerSheetViewportState {
            pan_pt: state.pan_pt,
            selected_panel_index: state.selected_panel_index,
            selected_graph_annotation: state.selected_graph_annotation,
            fit_zoom_active: state.fit_zoom_active,
            last_fit_scale: state.last_fit_scale,
            manual_zoom: state.manual_zoom,
            user_zoomed_in_session: state.user_zoomed_in_session,
        },
    );

    report.hover_readout = state.hover_readout.clone();
    report
}

fn sync_canvas_sheet_viewport_state(
    state: &mut CanvasViewEguiState,
    doc: &ProjectDocument,
    canvas_dialogs: &crate::dialogs_canvas::CanvasDialogState,
    target_id: &SheetId,
) {
    state.sheet_viewports.retain(|sid, _| doc.graph_sheet(sid).is_some() || doc.layout_sheet(sid).is_some());
    if state.active_viewport_sheet.as_ref() == Some(target_id) {
        return;
    }
    if let Some(prev_id) = state.active_viewport_sheet.as_ref() {
        state.sheet_viewports.insert(
            prev_id.clone(),
            CanvasPerSheetViewportState {
                pan_pt: state.pan_pt,
                selected_panel_index: state.selected_panel_index,
                selected_graph_annotation: state.selected_graph_annotation,
                fit_zoom_active: state.fit_zoom_active,
                last_fit_scale: state.last_fit_scale,
                manual_zoom: state.manual_zoom,
                user_zoomed_in_session: state.user_zoomed_in_session,
            },
        );
    }
    if let Some(saved) = state.sheet_viewports.get(target_id).cloned() {
        state.pan_pt = saved.pan_pt;
        state.selected_panel_index = saved.selected_panel_index;
        state.selected_graph_annotation = saved.selected_graph_annotation;
        state.last_fit_scale = saved.last_fit_scale;
        // Do not restore a saved `fit = false` unless the user explicitly zoomed this sheet in this session (`R29.1`).
        let zoomed_in_session = saved.user_zoomed_in_session && canvas_dialogs.is_sheet_zoomed_in_session(target_id);
        if zoomed_in_session {
            state.fit_zoom_active = saved.fit_zoom_active;
            state.manual_zoom = saved.manual_zoom;
            state.user_zoomed_in_session = true;
        } else {
            state.fit_zoom_active = true;
            state.manual_zoom = 1.0;
            state.user_zoomed_in_session = false;
        }
    } else if state.active_viewport_sheet.is_some() {
        state.pan_pt = [0.0, 0.0];
        state.selected_panel_index = None;
        state.selected_graph_annotation = None;
        state.fit_zoom_active = true;
        state.last_fit_scale = 1.0;
        state.manual_zoom = 1.0;
        state.user_zoomed_in_session = false;
    } else if !state.user_zoomed_in_session {
        state.fit_zoom_active = true;
        state.last_fit_scale = 1.0;
        state.manual_zoom = 1.0;
    }
    state.editing_textbox = None;
    state.image_gesture = None;
    state.active_viewport_sheet = Some(target_id.clone());
}

fn render_layout_breadcrumb_bar(
    ui: &mut egui::Ui,
    bc_rect: Rect,
    (ls, gs_opt): (&LayoutSheet, Option<&GraphSheet>),
    state: &mut CanvasViewEguiState,
    ctx_in: &CanvasViewContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    ui.painter().rect_filled(bc_rect, CornerRadius::ZERO, tokens.header_bg);
    ui.painter().line_segment([bc_rect.left_bottom(), bc_rect.right_bottom()], Stroke::new(1.0, tokens.divider));

    ui.scope_builder(egui::UiBuilder::new().max_rect(bc_rect.shrink2(vec2(8.0, 2.0))), |ui| {
        ui.set_clip_rect(bc_rect);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let ret_lbl = "← Return to Layout";
            let ret_btn = crate::egui_shell::ui_kit::egui_button(
                ui,
                egui::RichText::new(ret_lbl).strong().color(tokens.text_strong),
                crate::egui_shell::ui_kit::ButtonRole::Secondary,
                false,
            )
            .fill(tokens.active_bg);
            let ret_resp = ui.add_enabled(enabled, ret_btn);
            meta.record_response(
                ui,
                &ret_resp,
                FrameInspectEntryInput {
                    widget_id: "canvas.return_to_layout",
                    role: "button",
                    label: ret_lbl,
                    command_id: Some("sheet.select"),
                    value: Some(json!({ "layout_sheet_id": ls.id.as_str() })),
                    enabled,
                    disabled_reason: (!enabled).then_some("modal dialog is active"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if ret_resp.clicked() && enabled {
                let target_layout = ls.id.clone();
                state.slot.layout_return_breadcrumb = None;
                intents.push_engine("sheet.select", json!({ "sheet_id": target_layout.as_str() }));
            }

            let graph_title = gs_opt.map_or("Graph", |g| g.title.as_str());
            ui.colored_label(tokens.text_muted, format!("{}  ›  {}", ls.title, graph_title));
        });
    });
}

fn resolve_cached_scene_entry(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId) -> Option<CachedCompiledScene> {
    let seq = app.mutation_seq();
    let cache_id = Id::unique(("egui_shell.compiled_scene", sheet_id.as_str()));
    let cached: Option<CachedCompiledScene> = ctx.data(|d| d.get_temp(cache_id));
    if let Some(entry) = cached
        && entry.mutation_seq == seq
    {
        return Some(entry);
    }

    let compiled = app.session().render_sheet_scene(sheet_id).ok().map(Arc::new)?;
    let point_index = PlottedPointSpatialIndex::build(&compiled.plotted_points);
    let entry = CachedCompiledScene { mutation_seq: seq, scene: compiled, point_index };
    ctx.data_mut(|d| {
        d.insert_temp(cache_id, entry.clone());
    });
    Some(entry)
}

pub(super) fn resolve_cached_scene(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, _slot_tag: &str) -> Option<Arc<ChartScene>> {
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

struct CompositeSceneSpec<'a> {
    scene: &'a Arc<ChartScene>,
    sheet_id: &'a SheetId,
    paper_rect: Rect,
    slot_tag: &'a str,
    painter: &'a egui::Painter,
}

fn composite_async_scene_texture(ui: &egui::Ui, app: &UiApp, spec: CompositeSceneSpec<'_>, state: &mut CanvasViewEguiState) {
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
pub(super) fn render_gallery_scene_thumbnail(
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
    let meta_id = Id::unique(("egui_shell.gallery_thumb_meta", sheet_id.as_str()));
    let tex_slot_tag = format!("gallery_thumb_{}", sheet_id.as_str());

    let cached: Option<GalleryThumbSlotMeta> = ui.ctx().data(|d| d.get_temp(meta_id));
    if let Some(ref entry) = cached
        && entry.mutation_seq == seq
        && entry.width_px == width_px
        && entry.height_px == height_px
        && entry.filter_slug == filter_slug
    {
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
            let tex_id = upload_canvas_texture(ui.ctx(), &tex_slot_tag, color_img);
            ui.ctx().data_mut(|d| {
                d.insert_temp(meta_id, GalleryThumbSlotMeta { mutation_seq: seq, width_px, height_px, filter_slug, tex_id, failed: false });
            });
            painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        } else {
            paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        }
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    if let Some(worker) = worker {
        let slot_key = (String::from("gallery_thumb"), sheet_id.clone());
        match worker.poll_or_submit(slot_key, req_key, &scene, app.preview_filter, ui.ctx()) {
            AsyncRasterPoll::Ready(maybe_img) => {
                if let Some(raster) = maybe_img {
                    let color_img = raster_to_color_image(&scene, &raster);
                    let tex_id = upload_canvas_texture(ui.ctx(), &tex_slot_tag, color_img);
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(meta_id, GalleryThumbSlotMeta { mutation_seq: seq, width_px, height_px, filter_slug, tex_id, failed: false });
                    });
                    painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
                } else {
                    let dummy = cached.as_ref().map(|e| e.tex_id).unwrap_or_default();
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            meta_id,
                            GalleryThumbSlotMeta { mutation_seq: seq, width_px, height_px, filter_slug, tex_id: dummy, failed: true },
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

pub(super) fn paint_chart_scene_vector_preview(painter: &egui::Painter, scene: &ChartScene, paper_rect: Rect) {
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

struct GraphHudInput<'a> {
    painter: &'a egui::Painter,
    app: &'a UiApp,
    gs: &'a GraphSheet,
    scene: &'a ChartScene,
    point_index: Option<&'a PlottedPointSpatialIndex>,
    mat_rect: Rect,
    paper_rect: Rect,
    canvas_resp: &'a egui::Response,
    ctx_in: &'a CanvasViewContext<'a>,
}

struct GraphOverlayCtx<'a> {
    painter: &'a egui::Painter,
    gs: &'a GraphSheet,
    doc: &'a ProjectDocument,
    scene: &'a ChartScene,
    paper_rect: Rect,
    tokens: &'a Tokens,
}

fn render_graph_hud_overlays(
    ui: &mut egui::Ui,
    input: GraphHudInput<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    report: &mut CanvasViewFrameReport,
) {
    let GraphHudInput { painter, app, gs, scene, point_index, mat_rect, paper_rect, canvas_resp, ctx_in } = input;
    let doc = app.document();
    let tokens = ctx_in.tokens;
    let sx = paper_rect.width() / (scene.width_pt.max(1.0) as f32);
    let sy = paper_rect.height() / (scene.height_pt.max(1.0) as f32);
    let scene_to_screen = |pt: PointPt| pos2(paper_rect.left() + (pt.x as f32) * sx, paper_rect.top() + (pt.y as f32) * sy);
    let screen_to_scene =
        |pos: Pos2| PointPt::new(f64::from((pos.x - paper_rect.left()) / sx.max(1e-4)), f64::from((pos.y - paper_rect.top()) / sy.max(1e-4)));

    let canvas_ov = CanvasOverlayCtx {
        app,
        painter,
        mat_rect,
        paper_rect,
        sx,
        sy,
        tokens,
        enabled: ctx_in.enabled,
        is_secondary_split: ctx_in.is_secondary_split,
    };
    let (ann_claimed_click, ann_opened_ctx_menu) = render_graph_embedded_objects(ui, &canvas_ov, gs, scene, state, meta, intents);
    if ctx_in.enabled && !ann_claimed_click && canvas_resp.clicked() {
        state.selected_graph_annotation = None;
    }

    if ctx_in.enabled && !ann_opened_ctx_menu && canvas_resp.secondary_clicked() {
        let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(paper_rect.center());
        let sc_pt = screen_to_scene(anchor);
        let max_x = (scene.width_pt - 40.0).max(4.0);
        let max_y = (scene.height_pt - 40.0).max(4.0);
        state.graph_context_menu = Some((gs.id.clone(), None, anchor, [sc_pt.x.clamp_or_lo(4.0, max_x), sc_pt.y.clamp_or_lo(4.0, max_y)]));
    }

    // 1. Highlight any active brushed points (`UiApp::brushed_points`)
    if !app.brushed_points.is_empty() {
        let brushed_set: HashSet<&curvebook_doc::SourceCellId> = app.brushed_points.iter().collect();
        for pt in &scene.plotted_points {
            if brushed_set.contains(&pt.source_cell) {
                let center = scene_to_screen(pt.center_pt);
                let r = ((pt.radius_pt as f32) * sx + 4.0).clamp_or_lo(6.0, 16.0);
                painter.circle_stroke(center, r, Stroke::new(2.0, tokens.focus_ring));
            }
        }
    }

    // 2. Hover Point & Colorbar Value Readout (`450 ms` dwell + immediate dismissal on click/scroll/drag) + Click Point Brushing
    let dismiss_hover_card = canvas_resp.dragged()
        || ui.input(|i| {
            i.pointer.any_down()
                || i.pointer.any_pressed()
                || i.smooth_scroll_delta.length_sq() > 0.25
                || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))
                || i.pointer.is_decidedly_dragging()
        });
    let pointer_pos = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())).filter(|p| paper_rect.contains(*p));
    let colorbar_opt = detect_colorbar_region(scene);

    let mut dwell_target: Option<(SheetId, Option<usize>)> = None;
    let mut floating_tip: Option<(Pos2, String, String)> = None;

    if let Some(pos) = pointer_pos {
        let scene_pt = screen_to_scene(pos);
        if let Some(cb) = &colorbar_opt
            && rect_pt_contains(cb.rect_pt, scene_pt)
        {
            report.colorbar_hovered = true;
            let readout = sample_colorbar_readout(cb, scene_pt);
            state.hover_readout = Some(readout.clone());
            dwell_target = Some((gs.id.clone(), None));
            let offset_x = tokens.metrics.space_md;
            let offset_y = tokens.metrics.space_xl;
            floating_tip = Some((pos + vec2(offset_x, -offset_y), String::from("Colorbar"), readout.value_summary));
        } else if let Some((idx, hit)) = hit_test_point_indexed(scene, point_index, scene_pt, 10.0 / f64::from(sx.max(0.25))) {
            let ds_opt = doc.data_sheet(&hit.source_cell.sheet_id);
            let sheet_title = ds_opt.map_or(hit.source_cell.sheet_id.as_str(), |d| d.title.as_str());
            let row_num = hit.source_cell.row + 1;
            let row_title_opt = ds_opt.and_then(|d| hover_row_title(&d.archetype, hit.source_cell.row)).filter(|t| !t.trim().is_empty());
            let is_spaghetti = gs.spec.series.iter().any(|s| {
                matches!(
                    s.gdo,
                    GraphicalDataObject::ScatterAndLine { replicate_lines: curvebook_doc::ReplicateLineMode::IndividualReplicateTrajectories, .. }
                )
            });
            let (label, summary) = if is_spaghetti {
                let row_lbl = row_title_opt.map_or_else(|| format!("Row {row_num}"), str::to_owned);
                let rep_idx = hit.source_cell.subcol + 1;
                (
                    format!("{} (Rep {rep_idx})", hit.series_label),
                    format!("{sheet_title} · {} · Rep {rep_idx} · {row_lbl} · {}", hit.series_label, hit.value_summary),
                )
            } else {
                (hit.series_label.clone(), format!("{sheet_title} · {} · Row {row_num} · {}", hit.series_label, hit.value_summary))
            };
            let readout = CanvasHoverReadout {
                source_sheet_id: Some(hit.source_cell.sheet_id.clone()),
                point_index: Some(idx),
                row: Some(hit.source_cell.row),
                col: Some(hit.source_cell.col),
                label: label.clone(),
                value_summary: summary,
            };
            state.hover_readout = Some(readout);
            let center = scene_to_screen(hit.center_pt);
            painter.circle_stroke(center, 7.0, Stroke::new(2.0, tokens.accent));

            let xy_part = format_canvas_point_xy(ds_opt.map(|d| &d.archetype), hit, row_title_opt);
            let row_desc = match row_title_opt {
                Some(rt) => format!("Row {row_num} ({rt})"),
                None => format!("Row {row_num}"),
            };
            let tip_body = format!("{xy_part} • {row_desc} • {sheet_title}");
            let offset_x = tokens.metrics.space_md;
            let offset_y = tokens.metrics.space_xl;
            dwell_target = Some((gs.id.clone(), Some(idx)));
            floating_tip = Some((center + vec2(offset_x, -offset_y), label, tip_body));

            if ctx_in.enabled && !ann_claimed_click && canvas_resp.clicked() && !canvas_resp.double_clicked() && !canvas_resp.triple_clicked() {
                let coord = GridCellCoord::new(hit.source_cell.row, hit.source_cell.col, hit.source_cell.subcol);
                let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl || i.modifiers.mac_cmd);
                if additive {
                    intents.push(UiIntent::AddBrushedPoint { sheet_id: hit.source_cell.sheet_id.clone(), coord });
                } else {
                    intents.push(UiIntent::BrushPoint { sheet_id: hit.source_cell.sheet_id.clone(), coord });
                    intents.push(UiIntent::SelectGridCell { sheet_id: Some(hit.source_cell.sheet_id.clone()), coord });
                }
            }
        } else {
            // Raw page cursor coordinates are shown by `status_footer` only when Rulers are enabled,
            // so keep `hover_readout` reserved for actual plotted data points and colorbar values.
            state.hover_readout = None;
        }

        // Include spillover triple-clicks when the user double-clicks the canvas < 0.3s after an unrelated UI click.
        let primary_dbl = canvas_resp.double_clicked() || canvas_resp.triple_clicked();
        if ctx_in.enabled
            && !ann_claimed_click
            && primary_dbl
            && let Some(dbl_intent) = resolve_graph_canvas_double_click(scene, point_index, gs, scene_pt, sx)
        {
            intents.push(dbl_intent);
        }
    }

    if update_canvas_hover_dwell(ui, state, dwell_target, dismiss_hover_card)
        && let Some((raw_pos, tip_title, tip_body)) = floating_tip
    {
        let screen = ui.ctx().content_rect();
        let pad = tokens.metrics.space_sm;
        let max_x = (screen.right() - pad).max(screen.left() + pad);
        let max_y = (screen.bottom() - pad).max(screen.top() + pad);
        let clamped_pos = pos2(raw_pos.x.clamp_or_lo(screen.left() + pad, max_x), raw_pos.y.clamp_or_lo(screen.top() + pad, max_y));
        show_floating_tooltip(
            ui.ctx(),
            ui.layer_id(),
            Id::unique(("canvas_hover_card", gs.id.as_str())),
            egui::PopupAnchor::Position(clamped_pos),
            tokens,
            TooltipSpec::new(&tip_title).with_summary(&tip_body),
        );
    }

    let ov = GraphOverlayCtx { painter, gs, doc, scene, paper_rect, tokens };

    // 3. Pairwise Significance Brackets & Compact Letter Display (CLD) HUD
    let has_pairwise_results = doc.result_sheets.iter().any(|r| !r.pairwise_comparisons.is_empty());
    if !gs.spec.comparisons.is_empty() || gs.spec.compact_letter_display.is_some() || has_pairwise_results {
        render_pairwise_cld_hud(ui, &ov, ctx_in.enabled, meta, intents);
    }

    // 4. Axis-Synchronized Kaplan-Meier `Number at risk` Alignment Track
    if should_show_km_track(gs) {
        let track_rect = render_km_number_at_risk_track(ui, &ov, state, meta);
        report.km_track_rect_pt = track_rect;
    } else {
        state.km_at_risk_rows = 0;
    }

    // 5. Live TeX Curve/Fit Equations via `curvebook-text` layout helpers
    let eq_rects = render_live_tex_equations(ui, &ov, (sx, sy), state, meta);
    report.tex_equation_rects_pt = eq_rects;

    render_graph_context_menu(ui, &canvas_ov, gs, state, meta, intents);
}

fn format_canvas_point_xy(arch_opt: Option<&TableArchetype>, hit: &curvebook_chart::PlottedPointMeta, row_title: Option<&str>) -> String {
    if hit.value_summary.contains("X=") {
        return hit.value_summary.clone();
    }
    let x_cat = match arch_opt {
        Some(TableArchetype::Grouped(_)) => row_title.map(str::to_owned).unwrap_or_else(|| format!("Group {}", hit.source_cell.row + 1)),
        _ => hit.series_label.clone(),
    };
    format!("X={x_cat}, Y={}", hit.value_summary)
}

fn update_canvas_hover_dwell(ui: &egui::Ui, state: &mut CanvasViewEguiState, key: Option<(SheetId, Option<usize>)>, dismiss: bool) -> bool {
    if dismiss {
        state.hover_dwell_key = None;
        state.hover_dwell_started_sec = None;
        state.hover_dwell_card_open = false;
        return false;
    }
    let delay_sec = f64::from(ui.style().interaction.tooltip_delay).clamp_or_lo(0.05, 5.0);
    let now = ui.ctx().input(|i| i.time);
    match key {
        Some(k) => {
            if state.hover_dwell_key.as_ref() == Some(&k) {
                let start = state.hover_dwell_started_sec.unwrap_or(now);
                let elapsed = (now - start).max(0.0);
                if elapsed >= delay_sec {
                    state.hover_dwell_card_open = true;
                    true
                } else {
                    state.hover_dwell_card_open = false;
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((delay_sec - elapsed).max(0.016)));
                    false
                }
            } else {
                state.hover_dwell_key = Some(k);
                state.hover_dwell_started_sec = Some(now);
                state.hover_dwell_card_open = false;
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(delay_sec));
                false
            }
        }
        None => {
            state.hover_dwell_key = None;
            state.hover_dwell_started_sec = None;
            state.hover_dwell_card_open = false;
            false
        }
    }
}

fn hit_test_point_indexed<'a>(
    scene: &'a ChartScene,
    point_index: Option<&PlottedPointSpatialIndex>,
    pt: PointPt,
    tol_pt: f64,
) -> Option<(usize, &'a curvebook_chart::PlottedPointMeta)> {
    let mut best: Option<(usize, f64, &'a curvebook_chart::PlottedPointMeta)> = None;
    if let Some(index) = point_index
        && pt.x.is_finite()
        && pt.y.is_finite()
        && tol_pt.is_finite()
    {
        let search_r = index.max_radius_pt.max(tol_pt);
        if search_r < 0.0 {
            return None;
        }
        let lo_x = pt.x - search_r;
        let hi_x = pt.x + search_r;
        let start = index.x_sorted.partition_point(|&(x, _)| x < lo_x);
        for &(x, idx) in index.x_sorted.get(start..).unwrap_or(&[]) {
            if x > hi_x {
                break;
            }
            let Some(meta) = scene.plotted_points.get(idx) else {
                continue;
            };
            let max_r = meta.radius_pt.max(tol_pt);
            let dx = (meta.center_pt.x - pt.x).abs();
            if dx > max_r {
                continue;
            }
            let dy = (meta.center_pt.y - pt.y).abs();
            if dy > max_r {
                continue;
            }
            let d2 = dx * dx + dy * dy;
            if d2 <= max_r * max_r && best.is_none_or(|(bidx, bd2, _)| d2 < bd2 || (d2 == bd2 && idx < bidx)) {
                best = Some((idx, d2, meta));
            }
        }
        return best.map(|(i, _, m)| (i, m));
    }

    for (idx, meta) in scene.plotted_points.iter().enumerate() {
        let max_r = meta.radius_pt.max(tol_pt);
        let dx = (meta.center_pt.x - pt.x).abs();
        if dx > max_r {
            continue;
        }
        let dy = (meta.center_pt.y - pt.y).abs();
        if dy > max_r {
            continue;
        }
        let d2 = dx * dx + dy * dy;
        if d2 <= max_r * max_r && best.is_none_or(|(_, bd2, _)| d2 < bd2) {
            best = Some((idx, d2, meta));
        }
    }
    best.map(|(i, _, m)| (i, m))
}

fn series_index_for_color(gs: &GraphSheet, color: Rgba8) -> usize {
    for (idx, series) in gs.spec.series.iter().enumerate() {
        let c = crate::egui_shell::trailing_studio::graph_inspector_series_color(series);
        if c.r == color.r && c.g == color.g && c.b == color.b {
            return idx;
        }
    }
    0
}

fn point_to_segment_dist_pt(p: PointPt, a: PointPt, b: PointPt) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-12 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp_or_lo(0.0, 1.0);
    let proj_x = a.x + t * dx;
    let proj_y = a.y + t * dy;
    (p.x - proj_x).hypot(p.y - proj_y)
}

fn point_in_polygon_pt(pt: PointPt, poly: &[PointPt]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let pi = poly[i];
        let pj = poly[j];
        let intersects = ((pi.y > pt.y) != (pj.y > pt.y)) && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y) + pi.x);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn hit_test_interior_series_primitive(scene: &ChartScene, gs: &GraphSheet, pt: PointPt, tol_pt: f64) -> Option<usize> {
    let plot = scene.plot_rect_pt;
    let inset = 4.0_f64.min(plot.width * 0.1).min(plot.height * 0.1);
    let inner = RectPt::new(plot.x + inset, plot.y + inset, (plot.width - 2.0 * inset).max(0.0), (plot.height - 2.0 * inset).max(0.0));
    if !rect_pt_contains(inner, pt) {
        return None;
    }
    for prim in scene.primitives.iter().rev() {
        let ScenePrimitive::Path { path, fill, stroke, .. } = prim else {
            continue;
        };
        let mut pts: Vec<PointPt> = Vec::new();
        let mut closed = false;
        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => pts.push(p),
                PathCmd::Close => closed = true,
            }
        }
        if pts.len() < 2 {
            continue;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for p in &pts {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
        let bw = max_x - min_x;
        let bh = max_y - min_y;
        // Skip background/paper/plot-frame rectangles that span almost the full plot or page.
        if bw >= plot.width * 0.94 && bh >= plot.height * 0.94 {
            continue;
        }
        if let Some(fill_paint) = fill
            && (closed || pts.len() >= 3)
            && pt.x >= min_x - 1.0
            && pt.x <= max_x + 1.0
            && pt.y >= min_y - 1.0
            && pt.y <= max_y + 1.0
            && point_in_polygon_pt(pt, &pts)
        {
            return Some(series_index_for_color(gs, fill_paint.color));
        }
        if let Some(stroke_paint) = stroke {
            for win in pts.windows(2) {
                let mid = PointPt::new((win[0].x + win[1].x) * 0.5, (win[0].y + win[1].y) * 0.5);
                if rect_pt_contains(inner, mid) && point_to_segment_dist_pt(pt, win[0], win[1]) <= tol_pt {
                    return Some(series_index_for_color(gs, stroke_paint.color));
                }
            }
        }
    }
    None
}

fn resolve_graph_canvas_double_click(
    scene: &ChartScene,
    point_index: Option<&PlottedPointSpatialIndex>,
    gs: &GraphSheet,
    scene_pt: PointPt,
    sx: f32,
) -> Option<UiIntent> {
    use crate::egui_shell::trailing_studio::GraphStudioTab;

    let inv_scale = 1.0 / f64::from(sx.max(0.25));
    // 1. Direct hit on a plotted data point -> open Graph Inspector to Data tab with that series selected.
    if let Some((_, hit)) = hit_test_point_indexed(scene, point_index, scene_pt, 12.0 * inv_scale) {
        let series_idx = gs
            .spec
            .series
            .iter()
            .position(|s| s.data_set_index == hit.source_cell.col)
            .unwrap_or_else(|| hit.source_cell.col.min(gs.spec.series.len().saturating_sub(1)));
        return Some(UiIntent::OpenGraphInspector {
            sheet_id: Some(gs.id.clone()),
            tab: Some(GraphStudioTab::Data),
            axis: None,
            series_index: Some(series_idx),
        });
    }

    // 2. Direct hit on an interior plotted series primitive (bar, box, violin, connecting line/curve).
    if let Some(series_idx) = hit_test_interior_series_primitive(scene, gs, scene_pt, 8.0 * inv_scale) {
        return Some(UiIntent::OpenGraphInspector {
            sheet_id: Some(gs.id.clone()),
            tab: Some(GraphStudioTab::Data),
            axis: None,
            series_index: Some(series_idx),
        });
    }

    // 3. Axis strip hit zones around `scene.plot_rect_pt` (X bottom, Y left, Y2 right when enabled).
    let plot = scene.plot_rect_pt;
    let spine_pad = 8.0 * inv_scale;
    let y2_active = gs.spec.y2_axis.is_some()
        || gs.spec.frame_preset == curvebook_doc::FramePreset::DualYSecondaryRight
        || gs.spec.series.iter().any(|s| s.bind_to_right_y2);

    let in_x = scene_pt.y >= plot.bottom() - spine_pad
        && scene_pt.y <= scene.height_pt
        && scene_pt.x >= plot.x - spine_pad
        && scene_pt.x <= plot.right() + spine_pad;
    let in_y = scene_pt.x >= 0.0 && scene_pt.x <= plot.x + spine_pad && scene_pt.y >= plot.y - spine_pad && scene_pt.y <= plot.bottom() + spine_pad;
    let in_y2 = y2_active
        && scene_pt.x >= plot.right() - spine_pad
        && scene_pt.x <= scene.width_pt
        && scene_pt.y >= plot.y - spine_pad
        && scene_pt.y <= plot.bottom() + spine_pad;

    let axis_target = match (in_x, in_y, in_y2) {
        (true, false, false) => Some(0u8),
        (false, true, false) => Some(1u8),
        (false, false, true) => Some(2u8),
        (true, true, _) => {
            if (scene_pt.y - plot.bottom()) >= (plot.x - scene_pt.x) {
                Some(0u8)
            } else {
                Some(1u8)
            }
        }
        (true, false, true) => {
            if (scene_pt.y - plot.bottom()) >= (scene_pt.x - plot.right()) {
                Some(0u8)
            } else {
                Some(2u8)
            }
        }
        _ => None,
    };

    axis_target.map(|axis| UiIntent::OpenGraphInspector {
        sheet_id: Some(gs.id.clone()),
        tab: Some(GraphStudioTab::Axes),
        axis: Some(axis),
        series_index: None,
    })
}

fn hover_row_title(arch: &curvebook_doc::TableArchetype, row: usize) -> Option<&str> {
    match arch {
        curvebook_doc::TableArchetype::Xy(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Column(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Grouped(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Contingency(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Survival(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::MultipleVariables(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Nested(t) => t.row_titles.get(row).map(String::as_str),
    }
}

fn rect_pt_contains(r: RectPt, pt: PointPt) -> bool {
    pt.x >= r.x && pt.x <= r.right() && pt.y >= r.y && pt.y <= r.bottom()
}

fn detect_colorbar_region(scene: &ChartScene) -> Option<ColorbarRegion> {
    let mut bar_rects: Vec<(RectPt, Rgba8)> = Vec::new();
    for prim in &scene.primitives {
        let ScenePrimitive::Path { path, fill: Some(fill), stroke: None, .. } = prim else {
            continue;
        };
        if let Some(r) = extract_axis_aligned_rect(path)
            && r.x >= scene.plot_rect_pt.right() - 1.0
            && (6.0..=28.0).contains(&r.width)
            && r.height > 0.5
            && r.height <= 30.0
        {
            bar_rects.push((r, fill.color));
        }
    }
    if bar_rects.len() < 8 {
        return None;
    }
    let min_x = bar_rects.iter().map(|(r, _)| r.x).fold(f64::INFINITY, f64::min);
    let max_r = bar_rects.iter().map(|(r, _)| r.right()).fold(f64::NEG_INFINITY, f64::max);
    let min_y = bar_rects.iter().map(|(r, _)| r.y).fold(f64::INFINITY, f64::min);
    let max_b = bar_rects.iter().map(|(r, _)| r.bottom()).fold(f64::NEG_INFINITY, f64::max);
    let bar_rect = RectPt::new(min_x, min_y, (max_r - min_x).max(1.0), (max_b - min_y).max(1.0));

    let mut nums = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && t.anchor_pt.x >= bar_rect.right() - 2.0
            && t.anchor_pt.y >= bar_rect.y - 8.0
            && t.anchor_pt.y <= bar_rect.bottom() + 8.0
            && let Ok(v) = t.rich.plain_text().trim().parse::<f64>()
            && v.is_finite()
        {
            nums.push((t.anchor_pt.y, v));
        }
    }
    let (min_val, max_val) = if nums.len() >= 2 {
        let lo = nums.iter().map(|(_, v)| *v).fold(f64::INFINITY, f64::min);
        let hi = nums.iter().map(|(_, v)| *v).fold(f64::NEG_INFINITY, f64::max);
        (lo, hi)
    } else {
        (0.0, 1.0)
    };

    Some(ColorbarRegion { rect_pt: bar_rect, steps: bar_rects, min_val, max_val })
}

fn extract_axis_aligned_rect(path: &curvebook_chart::Path2D) -> Option<RectPt> {
    if path.commands.len() < 4 {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
            PathCmd::Close => {}
            _ => return None,
        }
    }
    (min_x.is_finite() && min_y.is_finite() && max_x > min_x && max_y > min_y).then(|| RectPt::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

fn sample_colorbar_readout(cb: &ColorbarRegion, scene_pt: PointPt) -> CanvasHoverReadout {
    let t = (1.0 - (scene_pt.y - cb.rect_pt.y) / cb.rect_pt.height.max(1e-6)).clamp_or_lo(0.0, 1.0);
    let val = cb.min_val + t * (cb.max_val - cb.min_val);
    let color =
        cb.steps.iter().find(|(r, _)| scene_pt.y >= r.y && scene_pt.y <= r.bottom()).or_else(|| cb.steps.first()).map_or(Rgba8::BLACK, |(_, c)| *c);
    let summary = format!("Colorbar: {val:.3} (#{:02X}{:02X}{:02X})", color.r, color.g, color.b);
    CanvasHoverReadout { source_sheet_id: None, point_index: None, row: None, col: None, label: String::from("Colorbar"), value_summary: summary }
}

fn paint_hover_hud_card(painter: &egui::Painter, anchor: Pos2, text: &str, tokens: &Tokens) {
    let font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let galley = painter.layout_no_wrap(text.to_owned(), font, tokens.text_strong);
    let card_rect = Rect::from_min_size(anchor, galley.size() + vec2(12.0, 8.0));
    painter.rect_filled(card_rect, CornerRadius::same(4), tokens.panel_bg);
    painter.rect_stroke(card_rect, CornerRadius::same(4), Stroke::new(1.0, tokens.accent), StrokeKind::Inside);
    painter.galley(card_rect.min + vec2(6.0, 4.0), galley, tokens.text_strong);
}

fn render_pairwise_cld_hud(ui: &mut egui::Ui, ov: &GraphOverlayCtx<'_>, enabled: bool, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let GraphOverlayCtx { gs, doc, paper_rect, tokens, .. } = *ov;
    let mode_lbl = match (gs.spec.comparisons.is_empty(), gs.spec.compact_letter_display.is_some()) {
        (false, true) => format!("Brackets ({}) + CLD", gs.spec.comparisons.len()),
        (true, true) => String::from("CLD Active"),
        (false, false) => format!("Brackets ({})", gs.spec.comparisons.len()),
        (true, false) => String::from("Pairwise / CLD"),
    };
    let hud_w = (paper_rect.width() - 12.0).clamp_or_lo(160.0, 268.0);
    let hud_rect =
        Rect::from_min_size(pos2((paper_rect.right() - hud_w - 6.0).max(paper_rect.left() + 6.0), paper_rect.top() + 6.0), vec2(hud_w, 26.0));
    if hud_rect.width() < 80.0 {
        return;
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(hud_rect), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let btn = ui.add_enabled(
                enabled,
                crate::egui_shell::ui_kit::egui_button(
                    ui,
                    egui::RichText::new(&mode_lbl).size(tokens.metrics.font_ui_body_pt),
                    crate::egui_shell::ui_kit::ButtonRole::Ghost,
                    false,
                ),
            );
            meta.record_response(
                ui,
                &btn,
                FrameInspectEntryInput {
                    widget_id: "canvas.pairwise_hud",
                    role: "button",
                    label: &mode_lbl,
                    command_id: Some("ui.graph.pairwise.open"),
                    value: None,
                    enabled,
                    disabled_reason: (!enabled).then_some("modal dialog is active"),
                    z_layer: ZLayer::FloatingOverlay,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if btn.clicked() && enabled {
                intents.push_ui("ui.graph.pairwise.open", json!({ "sheet_id": gs.id.as_str() }));
            }

            if gs.spec.comparisons.len() > 6 && gs.spec.compact_letter_display.is_none() {
                let cld_btn = link_button(
                    ui,
                    tokens,
                    meta,
                    LinkButtonSpec {
                        font_size: tokens.metrics.font_ui_body_pt,
                        command_id: Some("graph.setCompactLetterDisplay"),
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        tooltip: Some(
                            TooltipSpec::new("Switch to Compact Letter Display")
                                .with_summary("Hide crowded comparison brackets and show CLD letters"),
                        ),
                        pad_x: 4.0,
                        ..LinkButtonSpec::new("canvas.pairwise_cld_recommend", "Switch to CLD", ZLayer::FloatingOverlay)
                    },
                );
                if cld_btn.clicked()
                    && enabled
                    && let Some(rs_id) = doc.result_sheets.iter().find(|r| !r.pairwise_comparisons.is_empty()).map(|r| &r.id)
                {
                    intents.push_engine(
                        "graph.setCompactLetterDisplay",
                        json!({ "sheet_id": gs.id.as_str(), "result_sheet_id": rs_id.as_str(), "enabled": true }),
                    );
                }
            }
        });
    });
}

fn should_show_km_track(gs: &GraphSheet) -> bool {
    gs.spec.kind == GraphKind::Survival && gs.spec.survival_number_at_risk
}

#[derive(Debug, Clone)]
struct KmCohortRiskRow {
    label: String,
    color: Color32,
    counts: Vec<usize>,
}

fn render_km_number_at_risk_track(
    ui: &mut egui::Ui,
    ov: &GraphOverlayCtx<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
) -> Option<Rect> {
    let GraphOverlayCtx { painter, gs, doc, scene, paper_rect, tokens } = *ov;
    let ticks = extract_x_axis_ticks_pt(gs, scene);
    if ticks.is_empty() {
        state.km_at_risk_rows = 0;
        return None;
    }
    let rows = build_km_risk_rows(gs, doc, &ticks, tokens);
    state.km_at_risk_rows = rows.len();
    if rows.is_empty() {
        return None;
    }

    let row_h = 15.0_f32;
    let track_h = 20.0 + (rows.len() as f32) * row_h;
    let track_rect = Rect::from_min_size(pos2(paper_rect.left(), paper_rect.bottom() + 4.0), vec2(paper_rect.width(), track_h));
    painter.rect_filled(track_rect, CornerRadius::same(2), tokens.panel_bg);
    painter.rect_stroke(track_rect, CornerRadius::same(2), Stroke::new(1.0, tokens.divider), StrokeKind::Inside);

    let sx = paper_rect.width() / (scene.width_pt.max(1.0) as f32);
    let label_right = paper_rect.left() + (scene.plot_rect_pt.x as f32) * sx - 6.0;
    painter.text(
        pos2(label_right.max(track_rect.left() + 82.0), track_rect.top() + 10.0),
        egui::Align2::RIGHT_CENTER,
        "Number at risk",
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_strong,
    );

    // Paint tick headers synchronized directly to X-axis tick screen X coordinates
    for &(t_val, x_pt) in &ticks {
        let tx = paper_rect.left() + (x_pt as f32) * sx;
        painter.text(
            pos2(tx, track_rect.top() + 10.0),
            egui::Align2::CENTER_CENTER,
            format!("{t_val:.4}").trim_end_matches('0').trim_end_matches('.'),
            FontId::monospace(tokens.metrics.font_ui_small_pt),
            tokens.text_muted,
        );
    }

    for (r_idx, row) in rows.iter().enumerate() {
        let ry = track_rect.top() + 24.0 + (r_idx as f32) * row_h;
        painter.text(
            pos2(label_right.max(track_rect.left() + 82.0), ry),
            egui::Align2::RIGHT_CENTER,
            &row.label,
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            row.color,
        );
        for (&(_, x_pt), &count) in ticks.iter().zip(row.counts.iter()) {
            let tx = paper_rect.left() + (x_pt as f32) * sx;
            painter.text(
                pos2(tx, ry),
                egui::Align2::CENTER_CENTER,
                format!("{count}"),
                FontId::monospace(tokens.metrics.font_ui_small_pt),
                tokens.text_primary,
            );
        }
    }

    let track_vis = track_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
    if track_vis.width() >= 2.0 && track_vis.height() >= 2.0 {
        let track_resp = ui.allocate_rect(track_vis, Sense::hover());
        track_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, String::from("Kaplan-Meier Number at Risk")));
        meta.record_response(
            ui,
            &track_resp,
            FrameInspectEntryInput {
                widget_id: "canvas.km_number_at_risk",
                role: "label",
                label: "Kaplan-Meier Number at Risk",
                command_id: None,
                value: Some(json!({ "cohorts": rows.len(), "ticks": ticks.len() })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::FloatingOverlay,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    Some(track_rect)
}

fn extract_x_axis_ticks_pt(gs: &GraphSheet, scene: &ChartScene) -> Vec<(f64, f64)> {
    let plot_r = scene.plot_rect_pt;
    let mut ticks = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && (t.anchor_pt.y - (plot_r.bottom() + 10.0)).abs() <= 14.0
            && t.anchor_pt.x >= plot_r.x - 4.0
            && t.anchor_pt.x <= plot_r.right() + 4.0
            && let Ok(val) = t.rich.plain_text().trim().parse::<f64>()
            && val.is_finite()
        {
            ticks.push((val, t.anchor_pt.x));
        }
    }
    ticks.sort_by(|a, b| a.1.total_cmp(&b.1));
    ticks.dedup_by(|a, b| (a.1 - b.1).abs() < 2.0);
    if !ticks.is_empty() {
        return ticks;
    }

    let first_seg = gs.spec.x_axis.segments.first();
    let lo = first_seg.and_then(|s| s.min).unwrap_or(0.0);
    let hi = first_seg.and_then(|s| s.max).unwrap_or(10.0).max(lo + 1.0);
    let step = first_seg.and_then(|s| s.major_tick_interval).filter(|s| s.is_finite() && *s > 0.0).unwrap_or((hi - lo) / 4.0);
    let mut out = Vec::new();
    let mut cur = lo;
    let mut guard = 0usize;
    while cur <= hi + 1e-9 && guard < 12 {
        let frac = (cur - lo) / (hi - lo);
        out.push((cur, plot_r.x + frac * plot_r.width));
        cur += step;
        guard += 1;
    }
    out
}

fn gdo_primary_color(gdo: &GraphicalDataObject) -> Option<Rgba8> {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
            marker.as_ref().map(|m| m.fill_color).or_else(|| line.as_ref().map(|l| l.color)).or_else(|| area_fill.as_ref().map(|a| a.fill_color))
        }
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => Some(*fill_color),
        GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(marker.fill_color),
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => Some(*line_color),
        GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

fn build_km_risk_rows(gs: &GraphSheet, doc: &ProjectDocument, ticks: &[(f64, f64)], tokens: &Tokens) -> Vec<KmCohortRiskRow> {
    let mut out = Vec::new();
    let palette = crate::egui_shell::OKABE_ITO_SERIES_PALETTE;
    let ds_opt = doc.data_sheet(&gs.spec.primary_source_sheet_id);
    let Some(ds) = ds_opt else {
        return out;
    };
    if let curvebook_doc::TableArchetype::Survival(surv) = &ds.archetype {
        for (c_idx, cohort) in surv.cohorts.iter().enumerate() {
            let times: Vec<f64> = match surv.cohort_observations(c_idx) {
                Ok(obs) => obs.into_iter().map(|o| o.time).filter(|v| v.is_finite()).collect(),
                Err(_) => (0..surv.row_count())
                    .filter_map(|row| {
                        let time_cell = surv.times.get(row)?;
                        if time_cell.excluded || time_cell.is_empty() {
                            return None;
                        }
                        let t = time_cell.active_number().filter(|&v| v.is_finite() && v >= 0.0)?;
                        let status_cell = cohort.cells.get(row).and_then(|subs| subs.first())?;
                        if status_cell.excluded || status_cell.is_empty() {
                            return None;
                        }
                        let code_f = status_cell.active_number()?;
                        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                        let valid_code = code_f.fract() == 0.0 && code_f >= (i64::MIN as f64) && code_f <= (i64::MAX as f64) && {
                            let code = code_f as i64;
                            code == surv.event_code || code == surv.censored_code
                        };
                        valid_code.then_some(t)
                    })
                    .collect(),
            };
            let counts = ticks.iter().map(|&(t_val, _)| times.iter().filter(|&&t| t >= t_val - 1e-9).count()).collect();
            let col = gs
                .spec
                .series
                .get(c_idx)
                .and_then(|s| gdo_primary_color(&s.gdo))
                .map(rgba8_to_color32)
                .unwrap_or_else(|| palette[c_idx % palette.len()]);
            let label = if cohort.title.trim().is_empty() { format!("Cohort {}", c_idx + 1) } else { cohort.title.clone() };
            out.push(KmCohortRiskRow { label, color: col, counts });
        }
    }
    let _ = tokens;
    out
}

fn render_live_tex_equations(
    ui: &mut egui::Ui,
    ov: &GraphOverlayCtx<'_>,
    scale_xy: (f32, f32),
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
) -> Vec<Rect> {
    let GraphOverlayCtx { gs, doc, scene, paper_rect, .. } = *ov;
    let (sx, sy) = scale_xy;
    let mut rects = Vec::new();
    let mut eq_idx = 0usize;

    for ann in &gs.spec.annotations {
        let GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, mode, bounds_pt, font_size_pt, bordered } = ann else {
            continue;
        };
        let Some(tex) = resolve_live_equation_tex(doc, result_sheet_id, *data_set_index, *mode) else {
            continue;
        };
        if tex.trim().is_empty() {
            continue;
        }
        let eff_bounds = resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered).unwrap_or_else(|| RectPt::from(*bounds_pt));
        let box_rect = Rect::from_min_size(
            pos2(paper_rect.left() + (eff_bounds.x as f32) * sx, paper_rect.top() + (eff_bounds.y as f32) * sy),
            vec2((eff_bounds.width as f32 * sx).max(16.0), (eff_bounds.height as f32 * sy).max(12.0)),
        );
        let wid = format!("canvas.tex_equation.{eq_idx}");
        let box_vis = box_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
        if box_vis.width() >= 2.0 && box_vis.height() >= 2.0 {
            let resp = ui.allocate_rect(box_vis, Sense::hover());
            let ak_tex = tex.clone();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_tex.clone()));
            meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "label",
                    label: &tex,
                    command_id: None,
                    value: Some(json!({ "tex": tex })),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::FloatingOverlay,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
        rects.push(box_rect);
        eq_idx += 1;
    }

    state.tex_equation_count = eq_idx;
    rects
}

fn is_live_equation_gof_scalar(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "r2" | "r^2"
            | "adjusted r2"
            | "adjusted r^2"
            | "pseudo r2"
            | "rss"
            | "rsdr"
            | "sy.x"
            | "residual sd (sy.x)"
            | "rmse"
            | "aic"
            | "aicc"
            | "bic"
            | "auc"
            | "roc auc"
            | "dof"
    ) || lower.starts_with("auc (")
        || lower.starts_with("residual sd")
}

fn normalize_live_scalar_key(key: &str) -> String {
    key.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

fn collect_live_equation_params(rs: &ResultSheet, data_set_index: usize) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    for s in &rs.scalars {
        if s.data_set_index == Some(data_set_index) && s.value.is_finite() && !is_live_equation_gof_scalar(&s.key) {
            let lower = s.key.trim().to_ascii_lowercase();
            if !seen.iter().any(|k| k == &lower) {
                seen.push(lower);
                out.push((s.key.clone(), s.value));
            }
        }
    }
    let has_other_scoped = rs
        .scalars
        .iter()
        .any(|s| s.data_set_index.is_some_and(|idx| idx != data_set_index) && s.value.is_finite() && !is_live_equation_gof_scalar(&s.key));
    let has_converged_overlay_for_ds =
        rs.fitted_curves.iter().any(|c| c.data_set_index == data_set_index && c.converged && !c.equation_id.eq_ignore_ascii_case("ROC"));
    if !out.is_empty() || !has_other_scoped || has_converged_overlay_for_ds {
        for s in &rs.scalars {
            if s.data_set_index.is_none() && s.value.is_finite() && !is_live_equation_gof_scalar(&s.key) {
                let lower = s.key.trim().to_ascii_lowercase();
                if !seen.iter().any(|k| k == &lower) {
                    seen.push(lower);
                    out.push((s.key.clone(), s.value));
                }
            }
        }
    }
    out
}

/// Resolve the live TeX equation markup for a `ModelEquation` overlay box (`AUD-13-16` / `AUD-13-18`).
#[must_use]
pub fn resolve_live_equation_tex(
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    data_set_index: usize,
    mode: EquationDisplayMode,
) -> Option<String> {
    let rs = doc.result_sheet(result_sheet_id)?;
    if !rs.has_displayable_output() {
        return None;
    }
    let substituted = matches!(mode, EquationDisplayMode::Substituted);
    let params = collect_live_equation_params(rs, data_set_index);
    let non_roc_curves: Vec<&curvebook_doc::FittedCurveOverlay> =
        rs.fitted_curves.iter().filter(|c| !c.equation_id.eq_ignore_ascii_case("ROC")).collect();
    let overlay_for_dataset = if non_roc_curves.is_empty() {
        None
    } else {
        let ov = non_roc_curves.into_iter().find(|c| c.data_set_index == data_set_index)?;
        if !ov.converged {
            return None;
        }
        Some(ov)
    };

    match &rs.analysis.kind {
        AnalysisKind::NonlinearRegression(nl) => {
            let eq_id = overlay_for_dataset.map(|c| c.equation_id.as_str()).filter(|id| !id.trim().is_empty()).unwrap_or(nl.equation_id.as_str());
            if eq_id.trim().is_empty() {
                return None;
            }
            let custom_dsl = if overlay_for_dataset.is_none() || eq_id == nl.equation_id { nl.custom_dsl.as_deref() } else { None };
            Some(format_model_equation_tex_for_dataset(eq_id, custom_dsl, &params, Some(data_set_index), substituted, 4))
        }
        AnalysisKind::LinearRegression(lin) => Some(format_linear_regression_equation_tex(lin, &params, substituted, 4)),
        AnalysisKind::PassingBablok(_) => Some(format_polynomial_equation_tex(1, false, &params, substituted, 4)),
        AnalysisKind::SimpleLogisticRegression(_) => {
            if !substituted {
                return Some(String::from("P(Y=1) = \\frac{1}{1 + e^{-(\\beta_0 + \\beta_1 X)}}"));
            }
            let b0 = params.iter().find(|(k, _)| matches!(normalize_live_scalar_key(k).as_str(), "beta0" | "b0" | "b_0")).map(|(_, v)| *v)?;
            let b1 = params.iter().find(|(k, _)| matches!(normalize_live_scalar_key(k).as_str(), "beta1" | "b1" | "b_1")).map(|(_, v)| *v)?;
            if !b0.is_finite() || !b1.is_finite() {
                return None;
            }
            let sign = if b1 < 0.0 { "-" } else { "+" };
            let b0_str = format_number_sig_figs(b0, 4);
            let b1_str = format_number_sig_figs(b1.abs(), 4);
            Some(format!("P(Y=1) = \\frac{{1}}{{1 + e^{{-({b0_str} {sign} {b1_str} X)}}}}"))
        }
        _ => None,
    }
}

struct LayoutHudInput<'a> {
    painter: &'a egui::Painter,
    app: &'a UiApp,
    ls: &'a LayoutSheet,
    scene: Option<&'a ChartScene>,
    mat_rect: Rect,
    paper_rect: Rect,
    eff_scale: f32,
    canvas_resp: &'a egui::Response,
    ctx_in: &'a CanvasViewContext<'a>,
}

fn collect_layout_snap_plot_origins(ctx: &egui::Context, app: &UiApp, ls: &LayoutSheet, state: &CanvasViewEguiState) -> Vec<(usize, PointPt)> {
    if state.layout_drag.is_none() || !super::trailing_studio::studio_snap_enabled(ctx) {
        return Vec::new();
    }
    ls.spec
        .items
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            if let LayoutItem::LiveGraph { graph_sheet_id, .. } = item {
                let gs_scene = resolve_cached_scene(ctx, app, graph_sheet_id, "layout_hud")?;
                Some((idx, PointPt::new(gs_scene.plot_rect_pt.x, gs_scene.plot_rect_pt.y)))
            } else {
                None
            }
        })
        .collect()
}

fn resolve_layout_panel_bounds_with_preview(
    state: &CanvasViewEguiState,
    sheet_id: &SheetId,
    idx: usize,
    item: &LayoutItem,
    studio_size_preview: Option<&(SheetId, usize, f64, f64)>,
) -> DocRectPt {
    let mut bounds = layout_item_bounds_doc(item);
    if let Some(drag) = &state.layout_drag
        && drag.sheet_id == *sheet_id
        && drag.item_index == idx
    {
        return drag.current_bounds_pt;
    }
    if let Some((preview_sheet, preview_idx, preview_w, preview_h)) = studio_size_preview
        && preview_sheet == sheet_id
        && *preview_idx == idx
    {
        bounds.width = *preview_w;
        bounds.height = *preview_h;
        return bounds;
    }
    active_gesture_bounds(state, sheet_id, true, idx, bounds)
}

fn render_layout_hud_overlays(
    ui: &mut egui::Ui,
    input: LayoutHudInput<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    report: &mut CanvasViewFrameReport,
) {
    let LayoutHudInput { painter, app, ls, scene, mat_rect, paper_rect, eff_scale, canvas_resp, ctx_in } = input;
    let doc = app.document();
    let tokens = ctx_in.tokens;
    let scene_w = scene.map_or(ls.spec.page_size_pt().width.max(1.0), |s| s.width_pt.max(1.0)) as f32;
    let scene_h = scene.map_or(ls.spec.page_size_pt().height.max(1.0), |s| s.height_pt.max(1.0)) as f32;
    let sx = paper_rect.width() / scene_w;
    let sy = paper_rect.height() / scene_h;
    let _ = eff_scale;
    let ov = CanvasOverlayCtx {
        app,
        painter,
        mat_rect,
        paper_rect,
        sx,
        sy,
        tokens,
        enabled: ctx_in.enabled,
        is_secondary_split: ctx_in.is_secondary_split,
    };

    let selected_img = state.selected_panel_index.and_then(|sel_idx| match ls.spec.items.get(sel_idx) {
        Some(LayoutItem::EmbeddedImage { bounds_pt, rotation_deg, lock_aspect_ratio, .. }) => {
            Some((sel_idx, *bounds_pt, *rotation_deg, *lock_aspect_ratio))
        }
        _ => None,
    });
    let ptr_pos = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let resize_or_rot_active = state.image_gesture.as_ref().is_some_and(|g| g.is_layout && g.kind != ImageGestureKind::Move);
    let pointer_in_img_handle = selected_img.is_some_and(|(sel_idx, init_bounds, _, _)| {
        let disp = active_gesture_bounds(state, &ls.id, true, sel_idx, init_bounds);
        let sel_r = doc_rect_to_screen(paper_rect, sx, sy, disp);
        let h_rects = image_handle_rects(sel_r, mat_rect);
        ptr_pos.is_some_and(|p| h_rects.iter().any(|hr| hr.contains(p)))
    });
    let (selected_non_img_idx, pointer_in_panel_resize, panel_resize_active) =
        selected_non_image_panel_state(ls, state, paper_rect, sx, sy, ptr_pos, selected_img.is_some());

    let studio_size_preview = super::trailing_studio::studio_panel_size_preview(ui.ctx());
    let mut panel_rects = Vec::with_capacity(ls.spec.items.len());
    for (idx, item) in ls.spec.items.iter().enumerate() {
        let bounds = resolve_layout_panel_bounds_with_preview(state, &ls.id, idx, item, studio_size_preview.as_ref());
        let r = doc_rect_to_screen(paper_rect, sx, sy, bounds);
        panel_rects.push((idx, item, bounds, r));
    }

    let plot_origins = collect_layout_snap_plot_origins(ui.ctx(), app, ls, state);

    let mut panel_opened_ctx_menu = false;
    for (idx, item, bounds, r) in panel_rects {
        let selected = state.selected_panel_index == Some(idx);
        let suppress_drag = selected && (pointer_in_img_handle || resize_or_rot_active || pointer_in_panel_resize || panel_resize_active);
        let sense = if ctx_in.enabled && !suppress_drag { Sense::click_and_drag() } else { Sense::hover() };
        let p_resp = ui.interact(r, Id::unique(("layout_panel", ctx_in.is_secondary_split, ls.id.as_str(), idx)), sense);

        let stroke_col = if selected {
            tokens.accent
        } else if p_resp.hovered() {
            tokens.focus_ring
        } else {
            Color32::TRANSPARENT
        };
        if stroke_col != Color32::TRANSPARENT {
            painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(if selected { 2.0 } else { 1.0 }, stroke_col), StrokeKind::Inside);
        }

        let badge = ls.spec.panel_badges.badge_for(idx).unwrap_or_else(|| format!("P{}", idx + 1));
        if selected || p_resp.hovered() {
            let chip_rect = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(30.0, 20.0));
            painter.rect_filled(chip_rect, CornerRadius::same(tokens.metrics.radius_sm), tokens.accent_strong);
            painter.text(
                chip_rect.center(),
                egui::Align2::CENTER_CENTER,
                &badge,
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.on_accent,
            );
        }

        let wid = format!("canvas.layout_panel.{idx}");
        let panel_label = format!("Layout Panel {badge}");
        let panel_ak = panel_label.clone();
        let panel_enabled = ctx_in.enabled;
        p_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, panel_enabled, panel_ak.clone()));
        meta.record_response(
            ui,
            &p_resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: &panel_label,
                command_id: None,
                value: Some(json!({ "selected": selected, "x": bounds.x, "y": bounds.y })),
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::FloatingOverlay,
                ellipsized: false,
                full_label: None,
            },
        );

        if ctx_in.enabled {
            if p_resp.double_clicked() || p_resp.triple_clicked() {
                match item {
                    LayoutItem::LiveGraph { graph_sheet_id, .. } if doc.graph_sheet(graph_sheet_id).is_some() => {
                        state.slot.layout_return_breadcrumb = Some(ls.id.clone());
                        intents.push_engine("sheet.select", json!({ "sheet_id": graph_sheet_id.as_str() }));
                        return;
                    }
                    LayoutItem::LiveTable { .. } => {
                        intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": ls.id.as_str(), "panel_index": idx }));
                        return;
                    }
                    LayoutItem::EmbeddedImage { .. } => {
                        intents.push_ui("ui.image.format.open", json!({ "sheet_id": ls.id.as_str(), "panel_index": idx }));
                        return;
                    }
                    _ => {}
                }
            }
            if p_resp.clicked() {
                state.selected_panel_index = Some(idx);
                intents.push(UiIntent::OpenInspector);
            }
            if p_resp.secondary_clicked() {
                let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(r.center());
                state.selected_panel_index = Some(idx);
                intents.push(UiIntent::OpenInspector);
                state.layout_context_menu = Some((ls.id.clone(), Some(idx), anchor));
                panel_opened_ctx_menu = true;
            }
            if !suppress_drag && p_resp.drag_started() {
                state.selected_panel_index = Some(idx);
                let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(r.center());
                let scene_pt =
                    PointPt::new(f64::from((ptr.x - paper_rect.left()) / sx.max(1e-4)), f64::from((ptr.y - paper_rect.top()) / sy.max(1e-4)));
                state.layout_drag = Some(LayoutPanelDragState {
                    sheet_id: ls.id.clone(),
                    item_index: idx,
                    start_scene_pt: [scene_pt.x, scene_pt.y],
                    initial_bounds_pt: bounds,
                    current_bounds_pt: bounds,
                    resizing_corner: false,
                });
            }
            if p_resp.dragged()
                && let Some(drag) = state.layout_drag.as_mut()
                && drag.item_index == idx
                && !drag.resizing_corner
            {
                let ptr = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())).unwrap_or(r.center());
                let scene_pt =
                    PointPt::new(f64::from((ptr.x - paper_rect.left()) / sx.max(1e-4)), f64::from((ptr.y - paper_rect.top()) / sy.max(1e-4)));
                let dx = scene_pt.x - drag.start_scene_pt[0];
                let dy = scene_pt.y - drag.start_scene_pt[1];
                let raw_x = round_tenth_pt(drag.initial_bounds_pt.x + dx);
                let raw_y = round_tenth_pt(drag.initial_bounds_pt.y + dy);
                let cand = curvebook_chart::RectPt::new(raw_x, raw_y, drag.initial_bounds_pt.width, drag.initial_bounds_pt.height);
                let (snapped, guides) = if super::trailing_studio::studio_snap_enabled(ui.ctx()) {
                    snap_panel_with_tenth_precision(app, ls, idx, cand, &plot_origins)
                } else {
                    (cand, Vec::new())
                };
                drag.current_bounds_pt = DocRectPt::new(snapped.x, snapped.y, snapped.width, snapped.height);
                state.active_snap_guides = guides;
                state.last_snap_readout = if super::trailing_studio::studio_snap_enabled(ui.ctx()) {
                    Some(format!("Snap: X={:.1} pt, Y={:.1} pt (0.1 pt)", snapped.x, snapped.y))
                } else {
                    None
                };
            }
            if p_resp.drag_stopped()
                && state.layout_drag.as_ref().is_some_and(|d| d.item_index == idx && !d.resizing_corner)
                && let Some(drag) = state.layout_drag.take()
            {
                if drag.current_bounds_pt != drag.initial_bounds_pt {
                    let mut updated_items = ls.spec.items.clone();
                    if let Some(target_item) = updated_items.get_mut(idx) {
                        set_layout_item_bounds_doc(target_item, drag.current_bounds_pt);
                        intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
                    }
                }
                state.active_snap_guides.clear();
            }
        }
    }

    if ctx_in.enabled && !panel_opened_ctx_menu && canvas_resp.secondary_clicked() {
        let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(paper_rect.center());
        state.layout_context_menu = Some((ls.id.clone(), None, anchor));
    }

    if let Some((sel_idx, init_bounds, rot_deg, lock_aspect)) = selected_img {
        render_selected_image_handles(
            ui,
            &ov,
            SelectedImageTarget {
                sheet_id: &ls.id,
                target_idx: sel_idx,
                init_bounds,
                commit: RectHandleCommit::Image { is_layout: true, init_rot_deg: rot_deg, lock_aspect },
            },
            state,
            meta,
            intents,
        );
    } else if ctx_in.enabled
        && let Some(sel_idx) = selected_non_img_idx
    {
        render_layout_panel_resize_handle(ui, &ov, ls, state, sel_idx, meta, intents);
    }

    // Draw active 0.1 pt snap guides (both internal live drag & CanvasToolState active_snap_guides)
    let guides_to_draw = if !state.active_snap_guides.is_empty() { &state.active_snap_guides } else { &app.canvas_dialogs.canvas.active_snap_guides };
    report.snap_guide_count = guides_to_draw.len();
    for guide in guides_to_draw {
        let col = if guide.source == SnapSource::PlotOrigin { tokens.error } else { tokens.accent };
        match guide.orientation {
            SnapOrientation::Vertical => {
                let x = paper_rect.left() + (guide.position_pt as f32) * sx;
                let y0 = paper_rect.top() + (guide.span_start_pt as f32) * sy;
                let y1 = paper_rect.top() + (guide.span_end_pt as f32) * sy;
                painter.line_segment([pos2(x, y0), pos2(x, y1)], Stroke::new(1.5, col));
            }
            SnapOrientation::Horizontal => {
                let y = paper_rect.top() + (guide.position_pt as f32) * sy;
                let x0 = paper_rect.left() + (guide.span_start_pt as f32) * sx;
                let x1 = paper_rect.left() + (guide.span_end_pt as f32) * sx;
                painter.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.5, col));
            }
        }
    }
    if !guides_to_draw.is_empty()
        && let Some(readout) = &state.last_snap_readout
    {
        paint_hover_hud_card(painter, pos2(paper_rect.left() + 8.0, paper_rect.top() + 8.0), readout, tokens);
    }

    render_layout_context_menu_popup(ui, &ov, ls, state, meta, intents);
}

fn snap_panel_with_tenth_precision(
    app: &UiApp,
    ls: &LayoutSheet,
    moving_index: usize,
    candidate: RectPt,
    plot_origins: &[(usize, PointPt)],
) -> (RectPt, Vec<SnapGuide>) {
    let sibling_origins: Vec<PointPt> = plot_origins
        .iter()
        .filter(|(idx, _)| *idx != moving_index)
        .filter_map(|(idx, off)| {
            ls.spec.items.get(*idx).map(|it| {
                let b = layout_item_bounds_doc(it);
                PointPt::new(b.x + off.x, b.y + off.y)
            })
        })
        .collect();
    let snap = app.canvas_dialogs.canvas.compute_layout_snap(&ls.spec, Some(moving_index), candidate, &sibling_origins);
    let mut snapped = snap.snapped_bounds_pt;
    let mut guides = snap.guides;

    // 0.1 pt plot-axis frame alignment against sibling plot frames
    if let Some((_, own_off)) = plot_origins.iter().find(|(idx, _)| *idx == moving_index) {
        let tol = app.canvas_dialogs.canvas.snap_tolerance_pt.max(2.0);
        let page = ls.spec.page_size_pt();
        for origin in &sibling_origins {
            if ((snapped.x + own_off.x) - origin.x).abs() <= tol {
                snapped.x = round_tenth_pt(origin.x - own_off.x);
                guides.push(SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: round_tenth_pt(origin.x),
                    span_start_pt: 0.0,
                    span_end_pt: page.height,
                    source: SnapSource::PlotOrigin,
                });
            }
            if ((snapped.y + own_off.y) - origin.y).abs() <= tol {
                snapped.y = round_tenth_pt(origin.y - own_off.y);
                guides.push(SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: round_tenth_pt(origin.y),
                    span_start_pt: 0.0,
                    span_end_pt: page.width,
                    source: SnapSource::PlotOrigin,
                });
            }
        }
    }

    snapped.x = round_tenth_pt(snapped.x);
    snapped.y = round_tenth_pt(snapped.y);
    (snapped, guides)
}

fn round_tenth_pt(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

const fn layout_item_bounds_doc(item: &LayoutItem) -> DocRectPt {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
    }
}

fn set_layout_item_bounds_doc(item: &mut LayoutItem, bounds: DocRectPt) {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => {
            *bounds_pt = bounds;
        }
    }
}

struct CanvasRulersSpec<'a> {
    mat_rect: Rect,
    top_r: Rect,
    left_r: Rect,
    paper_rect: Rect,
    eff_scale: f32,
    unit: PhysicalUnit,
    tokens: &'a Tokens,
}

fn render_canvas_rulers(ui: &egui::Ui, spec: CanvasRulersSpec<'_>) {
    let CanvasRulersSpec { mat_rect, top_r, left_r, paper_rect, eff_scale, unit, tokens } = spec;
    let outer_clip = ui.painter().clip_rect();
    let corner = Rect::from_min_size(pos2(left_r.left(), top_r.top()), vec2(RULER_THICKNESS_PT, RULER_THICKNESS_PT));
    let corner_clip = outer_clip.intersect(corner);
    let top_clip = outer_clip.intersect(top_r);
    let left_clip = outer_clip.intersect(left_r);
    let corner_painter = ui.painter().with_clip_rect(corner_clip);
    let top_painter = ui.painter().with_clip_rect(top_clip);
    let left_painter = ui.painter().with_clip_rect(left_clip);
    let unit_lbl = match unit {
        PhysicalUnit::Points => "pt",
        PhysicalUnit::Inches => "in",
        PhysicalUnit::Millimeters => "mm",
    };
    corner_painter.rect_filled(corner, CornerRadius::ZERO, tokens.header_bg);
    top_painter.rect_filled(top_r, CornerRadius::ZERO, tokens.header_bg);
    left_painter.rect_filled(left_r, CornerRadius::ZERO, tokens.header_bg);
    let unit_galley = corner_painter.layout_no_wrap(unit_lbl.to_owned(), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    let unit_pos = corner.center() - unit_galley.size() * 0.5;
    if unit_pos.x >= corner_clip.left()
        && unit_pos.y >= corner_clip.top()
        && unit_pos.x + unit_galley.size().x <= corner_clip.right()
        && unit_pos.y + unit_galley.size().y <= corner_clip.bottom()
    {
        corner_painter.galley(unit_pos, unit_galley, tokens.text_muted);
    }

    for (x, val) in compute_ruler_ticks(paper_rect.left(), top_r.left(), mat_rect.right(), eff_scale, unit) {
        if x >= top_r.left() && x <= mat_rect.right() {
            top_painter.line_segment([pos2(x, top_r.bottom() - 6.0), pos2(x, top_r.bottom())], Stroke::new(1.0, tokens.border));
            let galley = top_painter.layout_no_wrap(
                format!("{val}"),
                FontId::monospace(9.0), // design-token-exempt: compact page-layout ruler tick label inside narrow ruler strip
                tokens.text_muted,
            );
            let label_pos = pos2(x + 2.0, top_r.top() + 3.0);
            if label_pos.x >= top_clip.left()
                && label_pos.y >= top_clip.top()
                && label_pos.x + galley.size().x <= top_clip.right() - 1.0
                && label_pos.y + galley.size().y <= top_clip.bottom()
            {
                top_painter.galley(label_pos, galley, tokens.text_muted);
            }
        }
    }

    for (y, val) in compute_ruler_ticks(paper_rect.top(), left_r.top(), mat_rect.bottom(), eff_scale, unit) {
        if y >= left_r.top() && y <= mat_rect.bottom() {
            left_painter.line_segment([pos2(left_r.right() - 6.0, y), pos2(left_r.right(), y)], Stroke::new(1.0, tokens.border));
            let label = format!("{val}");
            let mut galley = left_painter.layout_no_wrap(
                label.clone(),
                FontId::monospace(9.0), // design-token-exempt: compact page-layout ruler tick label inside narrow ruler strip
                tokens.text_muted,
            );
            if galley.size().x > left_clip.width() - 2.0 {
                galley = left_painter.layout_no_wrap(
                    label,
                    FontId::monospace(8.5), // design-token-exempt: compact page-layout ruler tick label fallback for wide values
                    tokens.text_muted,
                );
            }
            let label_pos = pos2(left_r.left() + 2.0, y + 2.0);
            if label_pos.x >= left_clip.left()
                && label_pos.y >= left_clip.top()
                && label_pos.y + galley.size().y <= left_clip.bottom() - 1.0
                && label_pos.x + galley.size().x <= left_clip.right()
            {
                left_painter.galley(label_pos, galley, tokens.text_muted);
            }
        }
    }
}

/// Compute `(screen_px, physical_unit_label_value)` ruler ticks across `[visible_min_px, visible_max_px]`
/// using nice `1-2-5` multiples so labels always match true physical scale (`>= 28 pt` screen spacing)
/// and cover arbitrary panned/zoomed ranges without a fixed 32-tick cutoff (`AUD-08-06`).
#[must_use]
pub fn compute_ruler_ticks(origin_px: f32, visible_min_px: f32, visible_max_px: f32, eff_scale: f32, unit: PhysicalUnit) -> Vec<(f32, i64)> {
    if !origin_px.is_finite() || !visible_min_px.is_finite() || !visible_max_px.is_finite() || visible_max_px < visible_min_px {
        return Vec::new();
    }
    let (base_pt, base_val): (f32, i64) = match unit {
        PhysicalUnit::Points => (72.0, 72),
        PhysicalUnit::Inches => (72.0, 1),
        PhysicalUnit::Millimeters => (72.0 / 25.4 * 10.0, 10),
    };
    let safe_scale = if eff_scale.is_finite() && eff_scale > 1e-4 { eff_scale } else { 1.0 };
    let mut mult: i64 = 1;
    let mut decade: i64 = 1;
    'outer: for _ in 0..7 {
        for factor in [1_i64, 2, 5] {
            let cand = decade.saturating_mul(factor);
            #[allow(clippy::cast_precision_loss)]
            let px = base_pt * (cand as f32) * safe_scale;
            if px >= 28.0 {
                mult = cand;
                break 'outer;
            }
        }
        decade = decade.saturating_mul(10);
        mult = decade;
    }
    #[allow(clippy::cast_precision_loss)]
    let step_px = (base_pt * (mult as f32) * safe_scale).max(28.0);
    let step_val = base_val.saturating_mul(mult);

    #[allow(clippy::cast_possible_truncation)]
    let start_idx = ((visible_min_px - origin_px) / step_px).floor() as i64;
    #[allow(clippy::cast_possible_truncation)]
    let end_idx = ((visible_max_px - origin_px) / step_px).ceil() as i64;
    let clamped_end = end_idx.min(start_idx.saturating_add(512));
    let mut out = Vec::new();
    for idx in start_idx..=clamped_end {
        #[allow(clippy::cast_precision_loss)]
        let pos = origin_px + (idx as f32) * step_px;
        if pos >= visible_min_px - 0.5 && pos <= visible_max_px + 0.5 {
            out.push((pos, idx.saturating_mul(step_val)));
        }
    }
    out
}

struct CanvasOverlayCtx<'a> {
    app: &'a UiApp,
    painter: &'a egui::Painter,
    mat_rect: Rect,
    paper_rect: Rect,
    sx: f32,
    sy: f32,
    tokens: &'a Tokens,
    enabled: bool,
    is_secondary_split: bool,
}

impl CanvasOverlayCtx<'_> {
    fn screen_to_scene(&self, pos: Pos2) -> PointPt {
        PointPt::new(f64::from((pos.x - self.paper_rect.left()) / self.sx.max(1e-4)), f64::from((pos.y - self.paper_rect.top()) / self.sy.max(1e-4)))
    }

    fn push_scene_paste_table(&self, target_sheet_id: &SheetId, scene_anchor: [f64; 2], intents: &mut PendingUiIntents) {
        let Some(copied) = self.app.interaction.last_copied_result_table.as_ref() else {
            return;
        };
        let mut params = serde_json::Map::new();
        params.insert(String::from("source_sheet_id"), json!(copied.source_sheet_id.as_str()));
        params.insert(String::from("target_sheet_id"), json!(target_sheet_id.as_str()));
        if let Some(tab_id) = &copied.tab_id {
            params.insert(String::from("tab_id"), json!(tab_id));
        }
        if let Some(rows) = &copied.selected_rows {
            params.insert(String::from("selected_rows"), json!(rows));
        }
        if let Some(cols) = &copied.selected_cols {
            params.insert(String::from("selected_cols"), json!(cols));
        }
        params.insert(String::from("bounds_pt"), json!([scene_anchor[0].max(4.0), scene_anchor[1].max(4.0), 180.0, 90.0]));
        intents.push_engine("edit.pasteResultTable", serde_json::Value::Object(params));
    }
}

fn doc_rect_to_screen(paper_rect: Rect, sx: f32, sy: f32, bounds: DocRectPt) -> Rect {
    Rect::from_min_size(
        pos2(paper_rect.left() + (bounds.x as f32) * sx, paper_rect.top() + (bounds.y as f32) * sy),
        vec2((bounds.width as f32) * sx, (bounds.height as f32) * sy),
    )
}

fn active_gesture_bounds(state: &CanvasViewEguiState, sheet_id: &SheetId, is_layout: bool, target_idx: usize, fallback: DocRectPt) -> DocRectPt {
    if let Some(g) = &state.image_gesture
        && g.is_layout == is_layout
        && &g.sheet_id == sheet_id
        && g.target_index == target_idx
        && matches!(g.kind, ImageGestureKind::Move | ImageGestureKind::ResizeCorner { .. })
    {
        g.current_bounds_pt
    } else {
        fallback
    }
}

fn line_bounds_doc(start_pt: (f64, f64), end_pt: (f64, f64)) -> DocRectPt {
    let min_x = start_pt.0.min(end_pt.0);
    let min_y = start_pt.1.min(end_pt.1);
    let max_x = start_pt.0.max(end_pt.0);
    let max_y = start_pt.1.max(end_pt.1);
    DocRectPt::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

fn scene_tuple_to_screen(paper_rect: Rect, sx: f32, sy: f32, pt: (f64, f64)) -> Pos2 {
    pos2(paper_rect.left() + (pt.0 as f32) * sx, paper_rect.top() + (pt.1 as f32) * sy)
}

fn active_gesture_line_pts(
    state: &CanvasViewEguiState,
    sheet_id: &SheetId,
    target_idx: usize,
    fallback_start: (f64, f64),
    fallback_end: (f64, f64),
) -> ((f64, f64), (f64, f64)) {
    if let Some(g) = &state.image_gesture
        && !g.is_layout
        && &g.sheet_id == sheet_id
        && g.target_index == target_idx
        && matches!(g.kind, ImageGestureKind::Move | ImageGestureKind::MoveLineEndpoint { .. })
        && let Some([s, e]) = g.current_line_pts
    {
        (s, e)
    } else {
        (fallback_start, fallback_end)
    }
}

fn paint_line_or_arrow_preview(painter: &egui::Painter, p0: Pos2, p1: Pos2, arrowhead: bool, stroke: Stroke) {
    painter.line_segment([p0, p1], stroke);
    if arrowhead {
        let delta = p1 - p0;
        let len = delta.length();
        if len > 1e-3 {
            let dir = delta / len;
            let perp = vec2(-dir.y, dir.x);
            let head_len = 10.0_f32.min(len * 0.4).max(5.0);
            let wing = head_len * 0.45;
            let left_wing = p1 - dir * head_len + perp * wing;
            let right_wing = p1 - dir * head_len - perp * wing;
            painter.line_segment([p1, left_wing], stroke);
            painter.line_segment([p1, right_wing], stroke);
        }
    }
}

fn active_gesture_rotation(state: &CanvasViewEguiState, sheet_id: &SheetId, is_layout: bool, target_idx: usize, fallback: f64) -> f64 {
    if let Some(g) = &state.image_gesture
        && g.is_layout == is_layout
        && &g.sheet_id == sheet_id
        && g.target_index == target_idx
        && g.kind == ImageGestureKind::Rotate
    {
        g.current_rotation_deg
    } else {
        fallback
    }
}

fn paint_canvas_grid_overlay(
    painter: &egui::Painter,
    mat_rect: Rect,
    paper_rect: Rect,
    scene_w_pt: f32,
    scene_h_pt: f32,
    spacing_pt: f64,
    tokens: &Tokens,
) {
    let grid_clip = paper_rect.intersect(mat_rect);
    if !grid_clip.is_positive() {
        return;
    }
    let gp = painter.with_clip_rect(grid_clip);
    let spacing = spacing_pt.clamp_or_lo(4.0, 200.0) as f32;
    let step_x = (spacing * paper_rect.width() / scene_w_pt.max(1.0)).max(6.0);
    let step_y = (spacing * paper_rect.height() / scene_h_pt.max(1.0)).max(6.0);
    let col = crate::egui_shell::rgba8_to_color32(crate::egui_shell::color32_to_rgba8(tokens.accent).with_alpha(48));
    let stroke = Stroke::new(0.75, col);

    let mut x = paper_rect.left() + step_x;
    let mut guard = 0usize;
    while x < paper_rect.right() - 1.0 && guard < 256 {
        gp.line_segment([pos2(x, grid_clip.top()), pos2(x, grid_clip.bottom())], stroke);
        x += step_x;
        guard += 1;
    }
    let mut y = paper_rect.top() + step_y;
    let mut y_guard = 0usize;
    while y < paper_rect.bottom() - 1.0 && y_guard < 256 {
        gp.line_segment([pos2(grid_clip.left(), y), pos2(grid_clip.right(), y)], stroke);
        y += step_y;
        y_guard += 1;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmbeddedAnnKind {
    ResultTable,
    Image,
    TextBox,
    Shape,
    LineOrArrow,
    ModelEquation,
}

fn graph_annotation_embedded_bounds(scene: &ChartScene, ann: &GraphAnnotation) -> Option<(DocRectPt, EmbeddedAnnKind, f64, bool)> {
    match ann {
        GraphAnnotation::EmbeddedResultTable { bounds_pt, .. } => Some((*bounds_pt, EmbeddedAnnKind::ResultTable, 0.0, false)),
        GraphAnnotation::EmbeddedImage { bounds_pt, rotation_deg, lock_aspect_ratio, .. } => {
            Some((*bounds_pt, EmbeddedAnnKind::Image, *rotation_deg, *lock_aspect_ratio))
        }
        GraphAnnotation::TextBox { bounds_pt, .. } => {
            let rect =
                if bounds_pt.width > 0.0 && bounds_pt.height > 0.0 { *bounds_pt } else { DocRectPt::new(bounds_pt.x, bounds_pt.y, 120.0, 24.0) };
            Some((rect, EmbeddedAnnKind::TextBox, 0.0, false))
        }
        GraphAnnotation::Shape { bounds_pt, .. } => Some((*bounds_pt, EmbeddedAnnKind::Shape, 0.0, false)),
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => {
            Some((line_bounds_doc(*start_pt, *end_pt), EmbeddedAnnKind::LineOrArrow, 0.0, false))
        }
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, bordered, .. } => {
            let rect = match resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered) {
                Some(r) if r.width > 0.0 && r.height > 0.0 => DocRectPt::new(r.x, r.y, r.width, r.height),
                _ => DocRectPt::new(
                    bounds_pt.x,
                    bounds_pt.y,
                    if bounds_pt.width > 0.0 { bounds_pt.width } else { 160.0 },
                    if bounds_pt.height > 0.0 { bounds_pt.height } else { 28.0 },
                ),
            };
            Some((rect, EmbeddedAnnKind::ModelEquation, 0.0, false))
        }
    }
}

enum SelectedGraphHandleTarget {
    Image { idx: usize, bounds: DocRectPt, rot_deg: f64, lock_aspect: bool },
    Shape { idx: usize, bounds: DocRectPt },
    Line { idx: usize, start_pt: (f64, f64), end_pt: (f64, f64) },
}

fn selected_graph_handle_target(gs: &GraphSheet, selected_idx: Option<usize>) -> Option<SelectedGraphHandleTarget> {
    let sel_idx = selected_idx?;
    let ann = gs.spec.annotations.get(sel_idx)?;
    match ann {
        GraphAnnotation::EmbeddedImage { bounds_pt, rotation_deg, lock_aspect_ratio, .. } => {
            Some(SelectedGraphHandleTarget::Image { idx: sel_idx, bounds: *bounds_pt, rot_deg: *rotation_deg, lock_aspect: *lock_aspect_ratio })
        }
        GraphAnnotation::Shape { bounds_pt, .. } => Some(SelectedGraphHandleTarget::Shape { idx: sel_idx, bounds: *bounds_pt }),
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => {
            Some(SelectedGraphHandleTarget::Line { idx: sel_idx, start_pt: *start_pt, end_pt: *end_pt })
        }
        _ => None,
    }
}

fn pointer_in_selected_graph_handle(
    ov: &CanvasOverlayCtx<'_>,
    sheet_id: &SheetId,
    state: &CanvasViewEguiState,
    target: Option<&SelectedGraphHandleTarget>,
    ptr_pos: Option<Pos2>,
) -> bool {
    let (Some(target), Some(p)) = (target, ptr_pos) else {
        return false;
    };
    match *target {
        SelectedGraphHandleTarget::Image { idx, bounds, .. } => {
            let disp = active_gesture_bounds(state, sheet_id, false, idx, bounds);
            let sel_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp);
            image_handle_rects(sel_r, ov.mat_rect).iter().any(|hr| hr.contains(p))
        }
        SelectedGraphHandleTarget::Shape { idx, bounds } => {
            let disp = active_gesture_bounds(state, sheet_id, false, idx, bounds);
            let sel_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp);
            shape_corner_handle_rects(sel_r).iter().any(|hr| hr.contains(p))
        }
        SelectedGraphHandleTarget::Line { idx, start_pt, end_pt } => {
            let (disp_s, disp_e) = active_gesture_line_pts(state, sheet_id, idx, start_pt, end_pt);
            let p_s = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_s);
            let p_e = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_e);
            line_endpoint_handle_rects(p_s, p_e).iter().any(|hr| hr.contains(p))
        }
    }
}

struct GraphAnnDragInput<'a> {
    gs: &'a GraphSheet,
    ann: &'a GraphAnnotation,
    ann_idx: usize,
    kind: EmbeddedAnnKind,
    init_bounds: DocRectPt,
    r_vis: Rect,
    suppress_drag: bool,
}

fn handle_graph_annotation_body_drag(
    ui: &egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    resp: &egui::Response,
    input: &GraphAnnDragInput<'_>,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    let GraphAnnDragInput { gs, ann, ann_idx, kind, init_bounds, r_vis, suppress_drag } = *input;
    if !suppress_drag && resp.drag_started_by(egui::PointerButton::Primary) {
        state.selected_graph_annotation = Some(ann_idx);
        let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(r_vis.center());
        let sc = ov.screen_to_scene(ptr);
        let init_line = if let GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } = ann { Some([*start_pt, *end_pt]) } else { None };
        state.image_gesture = Some(ImageTransformGestureState {
            sheet_id: gs.id.clone(),
            is_layout: false,
            target_index: ann_idx,
            kind: ImageGestureKind::Move,
            start_scene_pt: [sc.x, sc.y],
            start_screen_pt: [ptr.x, ptr.y],
            initial_bounds_pt: init_bounds,
            current_bounds_pt: init_bounds,
            initial_rotation_deg: 0.0,
            current_rotation_deg: 0.0,
            initial_lock_aspect: true,
            shift_unlocked: false,
            initial_line_pts: init_line,
            current_line_pts: init_line,
        });
    }
    if (resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary))
        && let Some(g) = state.image_gesture.as_mut()
        && !g.is_layout
        && g.sheet_id == gs.id
        && g.target_index == ann_idx
        && g.kind == ImageGestureKind::Move
        && let Some(ptr) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()))
    {
        let sc = ov.screen_to_scene(ptr);
        let dx = sc.x - g.start_scene_pt[0];
        let dy = sc.y - g.start_scene_pt[1];
        if let Some([init_s, init_e]) = g.initial_line_pts {
            let next_s = (round_tenth_pt(init_s.0 + dx), round_tenth_pt(init_s.1 + dy));
            let next_e = (round_tenth_pt(init_e.0 + dx), round_tenth_pt(init_e.1 + dy));
            g.current_line_pts = Some([next_s, next_e]);
            g.current_bounds_pt = line_bounds_doc(next_s, next_e);
        } else {
            g.current_bounds_pt.x = round_tenth_pt(g.initial_bounds_pt.x + dx);
            g.current_bounds_pt.y = round_tenth_pt(g.initial_bounds_pt.y + dy);
        }
    }
    let finish_move = resp.drag_stopped_by(egui::PointerButton::Primary)
        && state
            .image_gesture
            .as_ref()
            .is_some_and(|g| !g.is_layout && g.sheet_id == gs.id && g.target_index == ann_idx && g.kind == ImageGestureKind::Move);
    if finish_move && let Some(g) = state.image_gesture.take() {
        if kind == EmbeddedAnnKind::LineOrArrow {
            if let (Some([init_s, init_e]), Some([cur_s, cur_e])) = (g.initial_line_pts, g.current_line_pts)
                && (cur_s != init_s || cur_e != init_e)
            {
                commit_graph_line_update(gs, ann_idx, cur_s, cur_e, intents);
            }
        } else if g.current_bounds_pt != g.initial_bounds_pt {
            commit_graph_embedded_move(gs, ann_idx, kind, g.current_bounds_pt, intents);
        }
    }
}

fn point_to_segment_dist_sq(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= 1e-6 {
        return (p - a).length_sq();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp_or_lo(0.0, 1.0);
    let proj = a + ab * t;
    (p - proj).length_sq()
}

fn render_graph_embedded_objects(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    scene: &ChartScene,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> (bool, bool) {
    if let Some(sel) = state.selected_graph_annotation
        && gs.spec.annotations.get(sel).and_then(|a| graph_annotation_embedded_bounds(scene, a)).is_none()
    {
        state.selected_graph_annotation = None;
    }
    if let Some(edit) = state.editing_textbox.as_ref()
        && (!ov.enabled
            || edit.sheet_id != gs.id
            || !matches!(
                gs.spec.annotations.get(edit.annotation_index),
                Some(GraphAnnotation::TextBox { markdown, .. }) if markdown == &edit.original_markdown
            ))
    {
        state.editing_textbox = None;
    }
    if let Some(g) = state.image_gesture.as_ref()
        && !g.is_layout
    {
        let compatible = ov.enabled
            && g.sheet_id == gs.id
            && gs.spec.annotations.get(g.target_index).is_some_and(|ann| match g.kind {
                ImageGestureKind::Move => graph_annotation_embedded_bounds(scene, ann).is_some(),
                ImageGestureKind::ResizeCorner { .. } => {
                    matches!(ann, GraphAnnotation::EmbeddedImage { .. } | GraphAnnotation::Shape { .. })
                }
                ImageGestureKind::Rotate => matches!(ann, GraphAnnotation::EmbeddedImage { .. }),
                ImageGestureKind::MoveLineEndpoint { .. } => matches!(ann, GraphAnnotation::LineOrArrow { .. }),
            });
        if !compatible {
            state.image_gesture = None;
        }
    }

    let handle_target = selected_graph_handle_target(gs, state.selected_graph_annotation);
    let ptr_pos = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let resize_or_rot_active = state.image_gesture.as_ref().is_some_and(|g| !g.is_layout && g.sheet_id == gs.id && g.kind != ImageGestureKind::Move);
    let pointer_in_handle = pointer_in_selected_graph_handle(ov, &gs.id, state, handle_target.as_ref(), ptr_pos);

    let mut claimed_click = false;
    let mut opened_ctx_menu = false;
    for (ann_idx, ann) in gs.spec.annotations.iter().enumerate() {
        let Some((init_bounds, kind, _, _)) = graph_annotation_embedded_bounds(scene, ann) else {
            continue;
        };
        let is_editing_this_textbox =
            kind == EmbeddedAnnKind::TextBox && state.editing_textbox.as_ref().is_some_and(|e| e.sheet_id == gs.id && e.annotation_index == ann_idx);

        let (bounds, line_disp, r, r_hit) = if let GraphAnnotation::LineOrArrow { start_pt, end_pt, arrowhead, .. } = ann {
            let (disp_start, disp_end) = active_gesture_line_pts(state, &gs.id, ann_idx, *start_pt, *end_pt);
            let disp_bounds = line_bounds_doc(disp_start, disp_end);
            let raw_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_bounds);
            (disp_bounds, Some((disp_start, disp_end, *arrowhead)), raw_r, raw_r.expand(8.0))
        } else {
            let disp_bounds = active_gesture_bounds(state, &gs.id, false, ann_idx, init_bounds);
            let raw_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_bounds);
            (disp_bounds, None, raw_r, raw_r)
        };

        if is_editing_this_textbox {
            if render_inline_textbox_editor(ui, ov, InlineTextBoxTarget { gs, ann_idx, ann_rect: r }, state, meta, intents) {
                claimed_click = true;
            }
            continue;
        }

        let r_vis = r_hit.intersect(ov.mat_rect).intersect(ui.clip_rect()).intersect(meta.viewport_rect);
        if r_vis.width() < 4.0 || r_vis.height() < 4.0 {
            continue;
        }
        let selected = state.selected_graph_annotation == Some(ann_idx);
        let has_handles = matches!(kind, EmbeddedAnnKind::Image | EmbeddedAnnKind::Shape | EmbeddedAnnKind::LineOrArrow);
        let suppress_drag = selected && has_handles && (pointer_in_handle || resize_or_rot_active);
        let is_dragging_this = state.image_gesture.as_ref().is_some_and(|g| !g.is_layout && g.sheet_id == gs.id && g.target_index == ann_idx);
        let line_screen = line_disp.map(|(disp_start, disp_end, has_arrowhead)| {
            let p0 = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_start);
            let p1 = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_end);
            (p0, p1, has_arrowhead)
        });
        let ptr_near_segment = line_screen.is_none_or(|(p0, p1, _)| {
            const LINE_HIT_TOL_PX: f32 = 8.0;
            ptr_pos.is_some_and(|p| point_to_segment_dist_sq(p, p0, p1) <= LINE_HIT_TOL_PX * LINE_HIT_TOL_PX)
        });
        let sense = if line_screen.is_some() && !is_dragging_this && !ptr_near_segment {
            Sense::empty()
        } else if ov.enabled && !suppress_drag {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(r_vis, Id::unique(("graph_ann", ov.is_secondary_split, gs.id.as_str(), ann_idx)), sense);
        if selected || (resp.hovered() && ptr_near_segment) || is_dragging_this {
            let active = selected || is_dragging_this;
            let stroke_col = if active { ov.tokens.accent } else { ov.tokens.focus_ring };
            if let Some((p0, p1, has_arrowhead)) = line_screen {
                paint_line_or_arrow_preview(ov.painter, p0, p1, has_arrowhead, Stroke::new(if active { 2.0 } else { 1.5 }, stroke_col));
            } else {
                ov.painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(if active { 2.0 } else { 1.0 }, stroke_col), StrokeKind::Inside);
            }
        }

        let wid = format!("canvas.graph_ann.{ann_idx}");
        let lbl = match kind {
            EmbeddedAnnKind::Image => "Embedded Image",
            EmbeddedAnnKind::ResultTable => "Embedded Result Table",
            EmbeddedAnnKind::TextBox => "Text Box",
            EmbeddedAnnKind::Shape => "Shape",
            EmbeddedAnnKind::LineOrArrow => "Line or Arrow",
            EmbeddedAnnKind::ModelEquation => "Model Equation",
        };
        let value_json = if let Some((disp_start, disp_end, _)) = line_disp {
            json!({
                "selected": selected,
                "x": bounds.x,
                "y": bounds.y,
                "start_pt": [disp_start.0, disp_start.1],
                "end_pt": [disp_end.0, disp_end.1],
            })
        } else {
            json!({ "selected": selected, "x": bounds.x, "y": bounds.y })
        };
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: lbl,
                command_id: None,
                value: Some(value_json),
                enabled: ov.enabled,
                disabled_reason: (!ov.enabled).then_some("modal dialog is active"),
                z_layer: if kind == EmbeddedAnnKind::TextBox { ZLayer::Workspace } else { ZLayer::FloatingOverlay },
                ellipsized: false,
                full_label: None,
            },
        );

        if !ov.enabled {
            continue;
        }
        if resp.clicked() {
            state.selected_graph_annotation = Some(ann_idx);
            claimed_click = true;
        }
        if resp.double_clicked() || resp.triple_clicked() {
            state.selected_graph_annotation = Some(ann_idx);
            claimed_click = true;
            handle_graph_annotation_double_click(ui, gs, ann, ann_idx, kind, state, intents);
        }
        if resp.secondary_clicked() {
            let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(r_vis.center());
            let sc_pt = ov.screen_to_scene(anchor);
            state.selected_graph_annotation = Some(ann_idx);
            intents.push(UiIntent::OpenInspector);
            state.graph_context_menu = Some((gs.id.clone(), Some(ann_idx), anchor, [sc_pt.x, sc_pt.y]));
            opened_ctx_menu = true;
        }
        handle_graph_annotation_body_drag(
            ui,
            ov,
            &resp,
            &GraphAnnDragInput { gs, ann, ann_idx, kind, init_bounds, r_vis, suppress_drag },
            state,
            intents,
        );
    }

    match handle_target {
        Some(SelectedGraphHandleTarget::Image { idx, bounds, rot_deg, lock_aspect }) => {
            render_selected_image_handles(
                ui,
                ov,
                SelectedImageTarget {
                    sheet_id: &gs.id,
                    target_idx: idx,
                    init_bounds: bounds,
                    commit: RectHandleCommit::Image { is_layout: false, init_rot_deg: rot_deg, lock_aspect },
                },
                state,
                meta,
                intents,
            );
        }
        Some(SelectedGraphHandleTarget::Shape { idx, bounds }) => {
            render_selected_image_handles(
                ui,
                ov,
                SelectedImageTarget { sheet_id: &gs.id, target_idx: idx, init_bounds: bounds, commit: RectHandleCommit::GraphShape(gs) },
                state,
                meta,
                intents,
            );
        }
        Some(SelectedGraphHandleTarget::Line { idx, start_pt, end_pt }) => {
            render_selected_line_handles(
                ui,
                ov,
                SelectedLineTarget { gs, target_idx: idx, init_start: start_pt, init_end: end_pt },
                state,
                meta,
                intents,
            );
        }
        None => {}
    }

    finalize_clipped_graph_gesture_if_released(ui, gs, scene, state, intents);

    if pointer_in_handle || resize_or_rot_active {
        claimed_click = true;
    }

    let (_, focused_is_secondary) = focused_pane_sheet_and_slot(ov.app);
    let pane_focused =
        ov.app.nav.active_pane == crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid && ov.is_secondary_split == focused_is_secondary;
    if ov.enabled
        && pane_focused
        && state.editing_textbox.is_none()
        && !ui.ctx().egui_wants_keyboard_input()
        && let Some(sel_idx) = state.selected_graph_annotation
        && sel_idx < gs.spec.annotations.len()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
    {
        commit_graph_remove_annotation(gs, sel_idx, state, intents);
    }

    (claimed_click, opened_ctx_menu)
}

fn handle_graph_annotation_double_click(
    ui: &egui::Ui,
    gs: &GraphSheet,
    ann: &GraphAnnotation,
    ann_idx: usize,
    kind: EmbeddedAnnKind,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    match kind {
        EmbeddedAnnKind::Image => {
            intents.push_ui("ui.image.format.open", json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx }));
        }
        EmbeddedAnnKind::ResultTable => {
            intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx }));
        }
        EmbeddedAnnKind::TextBox => {
            if let GraphAnnotation::TextBox { markdown, .. } = ann {
                state.image_gesture = None;
                state.editing_textbox = Some(InlineTextBoxEditState {
                    sheet_id: gs.id.clone(),
                    annotation_index: ann_idx,
                    original_markdown: markdown.clone(),
                    draft_markdown: markdown.clone(),
                    needs_focus: true,
                });
                ui.ctx().request_repaint();
            }
        }
        EmbeddedAnnKind::ModelEquation => {
            intents.push_ui("ui.graph.insertModelEquation", json!({ "sheet_id": gs.id.as_str() }));
        }
        EmbeddedAnnKind::Shape | EmbeddedAnnKind::LineOrArrow => {}
    }
}

struct InlineTextBoxTarget<'a> {
    gs: &'a GraphSheet,
    ann_idx: usize,
    ann_rect: Rect,
}

fn render_inline_textbox_editor(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: InlineTextBoxTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let InlineTextBoxTarget { gs, ann_idx, ann_rect } = target;
    let Some(edit) = state.editing_textbox.as_mut() else {
        return false;
    };
    if edit.sheet_id != gs.id || edit.annotation_index != ann_idx {
        return false;
    }
    let w = ann_rect.width().max(120.0).min(ov.mat_rect.width().max(24.0));
    let h = ann_rect.height().max(24.0).min(ov.mat_rect.height().max(20.0));
    let x = ann_rect.left().clamp_or_lo(ov.mat_rect.left(), (ov.mat_rect.right() - w).max(ov.mat_rect.left()));
    let y = ann_rect.top().clamp_or_lo(ov.mat_rect.top(), (ov.mat_rect.bottom() - h).max(ov.mat_rect.top()));
    let edit_rect = Rect::from_min_size(pos2(x, y), vec2(w, h)).intersect(ov.mat_rect);
    if !edit_rect.is_positive() {
        state.editing_textbox = None;
        return false;
    }

    ov.painter.rect_filled(edit_rect, CornerRadius::same(2), ov.tokens.input_bg);
    ov.painter.rect_stroke(edit_rect, CornerRadius::same(2), Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);

    let editor_id = Id::unique(("graph_ann_textbox_editor", ov.is_secondary_split, gs.id.as_str(), ann_idx));
    let was_just_opened = edit.needs_focus;
    let escape_pressed = !was_just_opened && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    // Consume unmodified Enter before TextEdit::multiline processes it so Enter commits while
    // Shift+Enter inserts a newline without flattening existing multiline markdown.
    let enter_pressed = !was_just_opened && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));

    let pad_x = ov.tokens.metrics.space_xs;
    let inner = edit_rect.shrink2(vec2(pad_x, pad_x * 0.5));
    let edit_resp = ui
        .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            ui.add_sized(
                inner.size(),
                egui::TextEdit::multiline(&mut edit.draft_markdown)
                    .id(editor_id)
                    .frame(egui::Frame::NONE)
                    .clip_text(true)
                    .text_color(ov.tokens.text_primary)
                    .desired_width(inner.width().max(12.0)),
            )
        })
        .inner;

    let editor_wid = format!("canvas.graph_ann.{ann_idx}.editor");
    edit_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Edit Text Box"));
    meta.record_response(
        ui,
        &edit_resp,
        FrameInspectEntryInput {
            widget_id: &editor_wid,
            role: "textbox",
            label: "Edit Text Box",
            command_id: Some("graph.setSpec"),
            value: Some(json!({ "markdown": edit.draft_markdown })),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::FloatingOverlay,
            ellipsized: false,
            full_label: None,
        },
    );

    let claimed = edit_resp.clicked() || edit_resp.has_focus();
    if edit.needs_focus {
        edit_resp.request_focus();
        edit.needs_focus = false;
        ui.ctx().request_repaint();
    }

    if escape_pressed {
        ui.memory_mut(|m| m.surrender_focus(editor_id));
        state.editing_textbox = None;
        ui.ctx().request_repaint();
    } else if enter_pressed || (!was_just_opened && edit_resp.lost_focus()) {
        if let Some(finished) = state.editing_textbox.take()
            && finished.draft_markdown != finished.original_markdown
        {
            commit_graph_textbox_markdown(gs, ann_idx, finished.draft_markdown, intents);
        }
        ui.ctx().request_repaint();
    }

    claimed
}

fn finalize_clipped_graph_gesture_if_released(
    ui: &egui::Ui,
    gs: &GraphSheet,
    scene: &ChartScene,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    if ui.input(|i| i.pointer.primary_down()) || !state.image_gesture.as_ref().is_some_and(|g| !g.is_layout && g.sheet_id == gs.id) {
        return;
    }
    let Some(g) = state.image_gesture.take() else {
        return;
    };
    let Some(ann) = gs.spec.annotations.get(g.target_index) else {
        return;
    };
    match g.kind {
        ImageGestureKind::MoveLineEndpoint { .. } => {
            if let Some(([init_s, init_e], [cur_s, cur_e])) = g.initial_line_pts.zip(g.current_line_pts)
                && (cur_s != init_s || cur_e != init_e)
            {
                commit_graph_line_update(gs, g.target_index, cur_s, cur_e, intents);
            }
        }
        ImageGestureKind::Move => {
            if let Some(([init_s, init_e], [cur_s, cur_e])) = g.initial_line_pts.zip(g.current_line_pts) {
                if cur_s != init_s || cur_e != init_e {
                    commit_graph_line_update(gs, g.target_index, cur_s, cur_e, intents);
                }
            } else if g.current_bounds_pt != g.initial_bounds_pt
                && let Some((_, kind, _, _)) = graph_annotation_embedded_bounds(scene, ann)
            {
                commit_graph_embedded_move(gs, g.target_index, kind, g.current_bounds_pt, intents);
            }
        }
        ImageGestureKind::ResizeCorner { .. } => {
            if g.current_bounds_pt != g.initial_bounds_pt {
                match ann {
                    GraphAnnotation::EmbeddedImage { .. } => {
                        commit_graph_embedded_move(gs, g.target_index, EmbeddedAnnKind::Image, g.current_bounds_pt, intents);
                    }
                    GraphAnnotation::Shape { .. } => {
                        commit_graph_embedded_move(gs, g.target_index, EmbeddedAnnKind::Shape, g.current_bounds_pt, intents);
                    }
                    _ => {}
                }
            }
        }
        ImageGestureKind::Rotate => {}
    }
}

fn commit_graph_embedded_move(gs: &GraphSheet, ann_idx: usize, kind: EmbeddedAnnKind, bounds: DocRectPt, intents: &mut PendingUiIntents) {
    if kind == EmbeddedAnnKind::Image {
        intents.push_engine(
            "graph.updateImage",
            json!({
                "sheet_id": gs.id.as_str(),
                "annotation_index": ann_idx,
                "bounds_pt": [bounds.x, bounds.y, bounds.width, bounds.height],
            }),
        );
        return;
    }
    let mut updated = gs.spec.annotations.clone();
    match updated.get_mut(ann_idx) {
        Some(
            GraphAnnotation::EmbeddedResultTable { bounds_pt, .. }
            | GraphAnnotation::TextBox { bounds_pt, .. }
            | GraphAnnotation::Shape { bounds_pt, .. },
        ) => {
            *bounds_pt = bounds;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
        }
        Some(GraphAnnotation::ModelEquation { bounds_pt, .. }) => {
            bounds_pt.x = bounds.x;
            bounds_pt.y = bounds.y;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
        }
        _ => {}
    }
}

fn commit_graph_remove_annotation(gs: &GraphSheet, ann_idx: usize, state: &mut CanvasViewEguiState, intents: &mut PendingUiIntents) {
    if ann_idx >= gs.spec.annotations.len() {
        return;
    }
    let mut next_annots = gs.spec.annotations.clone();
    next_annots.remove(ann_idx);
    state.selected_graph_annotation = None;
    state.image_gesture = None;
    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": next_annots } }));
}

fn commit_graph_line_update(gs: &GraphSheet, ann_idx: usize, next_start: (f64, f64), next_end: (f64, f64), intents: &mut PendingUiIntents) {
    let mut updated = gs.spec.annotations.clone();
    if let Some(GraphAnnotation::LineOrArrow { start_pt, end_pt, .. }) = updated.get_mut(ann_idx) {
        *start_pt = next_start;
        *end_pt = next_end;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
    }
}

fn commit_graph_textbox_markdown(gs: &GraphSheet, ann_idx: usize, next_markdown: String, intents: &mut PendingUiIntents) {
    let mut updated = gs.spec.annotations.clone();
    if let Some(GraphAnnotation::TextBox { markdown, .. }) = updated.get_mut(ann_idx) {
        *markdown = next_markdown;
        intents.prepend_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
    }
}

#[derive(Clone, Copy)]
enum GraphCtxAction {
    CopyImage,
    PasteTable,
    PasteImage,
    InsertImage,
    FormatTable(usize),
    FormatImage(usize),
    RemoveAnnotation(usize),
    ToggleGrid,
}

fn render_graph_context_menu(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !ov.enabled {
        state.graph_context_menu = None;
        return;
    }
    let Some((ref menu_sheet, opt_ann_idx, anchor, scene_anchor)) = state.graph_context_menu.clone() else {
        return;
    };
    if menu_sheet != &gs.id {
        state.graph_context_menu = None;
        return;
    }
    let target_is_table =
        opt_ann_idx.and_then(|i| gs.spec.annotations.get(i)).is_some_and(|a| matches!(a, GraphAnnotation::EmbeddedResultTable { .. }));
    let target_is_image = opt_ann_idx.and_then(|i| gs.spec.annotations.get(i)).is_some_and(|a| matches!(a, GraphAnnotation::EmbeddedImage { .. }));
    let has_copied_table = ov.app.interaction.last_copied_result_table.is_some();
    let locale = ov.tokens.locale;

    let mut entries = vec![
        ActionMenuEntry::Item(ActionMenuItem::menu_item("canvas.graph_ctx.copy_image", tr(locale, "menu.edit.copy")).command_id(Some("edit.copy"))),
        ActionMenuEntry::Separator,
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.paste_table", tr(locale, "r13.canvas.paste_table"))
                .command_id(Some("edit.pasteResultTable"))
                .enabled(has_copied_table)
                .disabled_reason((!has_copied_table).then_some("Copy a result table selection first")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.paste_image", tr(locale, "r13.canvas.paste_image")).command_id(Some("edit.pasteImage")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.insert_image", tr(locale, "r13.canvas.insert_image")).command_id(Some("graph.insertImage")),
        ),
    ];
    let mut actions = vec![
        Some(GraphCtxAction::CopyImage),
        None,
        Some(GraphCtxAction::PasteTable),
        Some(GraphCtxAction::PasteImage),
        Some(GraphCtxAction::InsertImage),
    ];

    if let Some(ann_idx) = opt_ann_idx
        && ann_idx < gs.spec.annotations.len()
    {
        if target_is_table {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.graph_ctx.format_embedded_table", tr(locale, "r13.canvas.format_embedded_table"))
                    .command_id(Some("ui.embeddedTable.format.open")),
            ));
            actions.push(Some(GraphCtxAction::FormatTable(ann_idx)));
        }
        if target_is_image {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.graph_ctx.format_image", tr(locale, "r13.canvas.format_image"))
                    .command_id(Some("ui.image.format.open")),
            ));
            actions.push(Some(GraphCtxAction::FormatImage(ann_idx)));
        }
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.remove_annotation", tr(locale, "studio.tip.remove_annotation"))
                .command_id(Some("graph.setSpec")),
        ));
        actions.push(Some(GraphCtxAction::RemoveAnnotation(ann_idx)));
    }

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.graph_ctx.toggle_grid", tr(locale, "r13.canvas.grid_overlay")).command_id(Some("ui.gridOverlay.toggle")),
    ));
    actions.push(Some(GraphCtxAction::ToggleGrid));

    let out = action_menu_popup(
        ui.ctx(),
        ov.tokens,
        Some(meta),
        ActionMenuSpec::context(Id::unique(("graph_ctx_menu", gs.id.as_str())), "popup.canvas.graph_ctx", "Graph Actions", anchor),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match *action {
            GraphCtxAction::CopyImage => intents.push(UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI }),
            GraphCtxAction::PasteTable => ov.push_scene_paste_table(&gs.id, scene_anchor, intents),
            GraphCtxAction::PasteImage => {
                intents.push(UiIntent::PasteImageFromClipboard { target_sheet_id: gs.id.clone(), anchor_pt: Some(scene_anchor) });
            }
            GraphCtxAction::InsertImage => intents.push_engine("graph.insertImage", json!({ "sheet_id": gs.id.as_str() })),
            GraphCtxAction::FormatTable(ann_idx) => {
                intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx }));
            }
            GraphCtxAction::FormatImage(ann_idx) => {
                intents.push_ui("ui.image.format.open", json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx }));
            }
            GraphCtxAction::RemoveAnnotation(ann_idx) => {
                commit_graph_remove_annotation(gs, ann_idx, state, intents);
            }
            GraphCtxAction::ToggleGrid => intents.push_ui("ui.gridOverlay.toggle", json!({})),
        }
        state.graph_context_menu = None;
    } else if out.dismissed {
        state.graph_context_menu = None;
    }
}

#[derive(Clone, Copy)]
enum LayoutCtxAction<'a> {
    Reorder(usize, &'a str),
    CopyImage,
    FormatTable(usize),
    FormatImage(usize),
    PasteImage,
    InsertImage,
    ToggleGrid,
    AddGraphPanel(usize),
}

fn render_layout_context_menu_popup(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !ov.enabled {
        state.layout_context_menu = None;
        return;
    }
    let Some((ref menu_sheet, opt_panel_idx, anchor)) = state.layout_context_menu.clone() else {
        return;
    };
    if menu_sheet != &ls.id || opt_panel_idx.is_some_and(|idx| idx >= ls.spec.items.len()) {
        state.layout_context_menu = None;
        return;
    }
    let locale = ov.tokens.locale;
    let sc_pt = ov.screen_to_scene(anchor);
    let item_opt = opt_panel_idx.and_then(|idx| ls.spec.items.get(idx));
    let graphs = &ov.app.document().graph_sheets;
    let add_panel_strings: Vec<(String, String)> =
        graphs.iter().enumerate().map(|(idx, gs)| (format!("canvas.layout_ctx.add_panel.{idx}"), format!("+ {}", gs.title))).collect();

    let mut entries = Vec::new();
    let mut actions: Vec<Option<LayoutCtxAction<'_>>> = Vec::new();

    if let Some(panel_idx) = opt_panel_idx {
        for (wid, lbl, action_str) in [
            ("canvas.layout_ctx.front", "Bring to Front", "bring_to_front"),
            ("canvas.layout_ctx.forward", "Bring Forward", "bring_forward"),
            ("canvas.layout_ctx.backward", "Send Backward", "send_backward"),
            ("canvas.layout_ctx.back", "Send to Back", "send_to_back"),
        ] {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item(wid, lbl).command_id(Some("layout.reorderPanel")).value(Some(json!(action_str))),
            ));
            actions.push(Some(LayoutCtxAction::Reorder(panel_idx, action_str)));
        }
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
    }

    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.copy_image", tr(locale, "menu.edit.copy")).command_id(Some("edit.copy")),
    ));
    actions.push(Some(LayoutCtxAction::CopyImage));
    entries.push(ActionMenuEntry::Separator);
    actions.push(None);

    if let Some(panel_idx) = opt_panel_idx {
        if matches!(item_opt, Some(LayoutItem::LiveTable { .. })) {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.layout_ctx.format_embedded_table", tr(locale, "r13.canvas.format_embedded_table"))
                    .command_id(Some("ui.embeddedTable.format.open")),
            ));
            actions.push(Some(LayoutCtxAction::FormatTable(panel_idx)));
        }
        if matches!(item_opt, Some(LayoutItem::EmbeddedImage { .. })) {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.layout_ctx.format_image", tr(locale, "r13.canvas.format_image"))
                    .command_id(Some("ui.image.format.open")),
            ));
            actions.push(Some(LayoutCtxAction::FormatImage(panel_idx)));
        }
    }

    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.paste_image", tr(locale, "r13.canvas.paste_image")).command_id(Some("edit.pasteImage")),
    ));
    actions.push(Some(LayoutCtxAction::PasteImage));
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.insert_image", tr(locale, "r13.canvas.insert_image")).command_id(Some("layout.insertImage")),
    ));
    actions.push(Some(LayoutCtxAction::InsertImage));
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.toggle_grid", tr(locale, "r13.canvas.grid_overlay")).command_id(Some("ui.gridOverlay.toggle")),
    ));
    actions.push(Some(LayoutCtxAction::ToggleGrid));

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Header("Add Graph Panel"));
    actions.push(None);

    if add_panel_strings.is_empty() {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.layout_ctx.add_panel.empty", "No Graph Sheets")
                .command_id(Some("layout.addPanel"))
                .enabled(false)
                .disabled_reason(Some("Create a graph sheet first")),
        ));
        actions.push(None);
    } else {
        for (idx, (wid, lbl)) in add_panel_strings.iter().enumerate() {
            entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(wid, lbl).command_id(Some("layout.addPanel"))));
            actions.push(Some(LayoutCtxAction::AddGraphPanel(idx)));
        }
    }

    let out = action_menu_popup(
        ui.ctx(),
        ov.tokens,
        Some(meta),
        ActionMenuSpec::context(Id::unique(("layout_panel_ctx_menu", ls.id.as_str())), "popup.canvas.layout_ctx", "Layout Actions", anchor),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match *action {
            LayoutCtxAction::Reorder(panel_idx, action_str) => {
                intents.push_engine("layout.reorderPanel", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx, "action": action_str }));
            }
            LayoutCtxAction::CopyImage => intents.push(UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI }),
            LayoutCtxAction::FormatTable(panel_idx) => {
                intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx }));
            }
            LayoutCtxAction::FormatImage(panel_idx) => {
                intents.push_ui("ui.image.format.open", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx }));
            }
            LayoutCtxAction::PasteImage => {
                intents.push(UiIntent::PasteImageFromClipboard { target_sheet_id: ls.id.clone(), anchor_pt: Some([sc_pt.x, sc_pt.y]) });
            }
            LayoutCtxAction::InsertImage => intents.push_engine("layout.insertImage", json!({ "sheet_id": ls.id.as_str() })),
            LayoutCtxAction::ToggleGrid => intents.push_ui("ui.gridOverlay.toggle", json!({})),
            LayoutCtxAction::AddGraphPanel(idx) => {
                if let Some(gs) = graphs.get(idx) {
                    intents.push_engine("layout.addPanel", json!({ "sheet_id": ls.id.as_str(), "kind": "graph", "graph_sheet_id": gs.id.as_str() }));
                }
            }
        }
        state.layout_context_menu = None;
    } else if out.dismissed {
        state.layout_context_menu = None;
    }
}

fn selected_non_image_panel_state(
    ls: &LayoutSheet,
    state: &CanvasViewEguiState,
    paper_rect: Rect,
    sx: f32,
    sy: f32,
    ptr_pos: Option<Pos2>,
    selected_is_image: bool,
) -> (Option<usize>, bool, bool) {
    let panel_resize_active = state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.resizing_corner);
    if selected_is_image {
        return (None, false, panel_resize_active);
    }
    let Some(sel_idx) = state.selected_panel_index else {
        return (None, false, panel_resize_active);
    };
    let Some(item) = ls.spec.items.get(sel_idx) else {
        return (None, false, panel_resize_active);
    };
    let b = state
        .layout_drag
        .as_ref()
        .filter(|d| d.sheet_id == ls.id && d.item_index == sel_idx)
        .map_or_else(|| layout_item_bounds_doc(item), |d| d.current_bounds_pt);
    let sel_r = doc_rect_to_screen(paper_rect, sx, sy, b);
    let se_rect = Rect::from_center_size(sel_r.right_bottom(), vec2(10.0, 10.0));
    let ptr_in_handle = ptr_pos.is_some_and(|p| se_rect.contains(p));
    (Some(sel_idx), ptr_in_handle, panel_resize_active)
}

fn render_layout_panel_resize_handle(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    state: &mut CanvasViewEguiState,
    sel_idx: usize,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(item) = ls.spec.items.get(sel_idx) else {
        return;
    };
    let bounds = state
        .layout_drag
        .as_ref()
        .filter(|d| d.sheet_id == ls.id && d.item_index == sel_idx)
        .map_or_else(|| layout_item_bounds_doc(item), |d| d.current_bounds_pt);
    let sel_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, bounds);
    let clip_all = ov.mat_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
    let se_rect = Rect::from_center_size(sel_r.right_bottom(), vec2(10.0, 10.0));
    let resizing_this = state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.item_index == sel_idx && d.resizing_corner);
    let se_vis = se_rect.intersect(clip_all);
    let se_visible = se_vis.width() >= 4.0 && se_vis.height() >= 4.0;
    if !resizing_this && !se_visible {
        return;
    }

    if resizing_this {
        ov.painter.rect_stroke(sel_r, CornerRadius::ZERO, Stroke::new(1.5, ov.tokens.accent), StrokeKind::Outside);
    }

    let wid = format!("canvas.layout_panel.{sel_idx}.resize_se");
    let interact_rect = if se_visible { se_vis } else { se_rect };
    let h_resp = ui
        .interact(interact_rect, Id::unique(("layout_panel_resize_se", ov.is_secondary_split, ls.id.as_str(), sel_idx)), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    h_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ov.enabled, "Resize Panel Corner (SE)"));
    if se_visible {
        let fill = if h_resp.hovered() || resizing_this { ov.tokens.accent } else { ov.tokens.surface_bg };
        ov.painter.rect(se_rect, CornerRadius::same(2), fill, Stroke::new(1.5, ov.tokens.accent), StrokeKind::Middle);
        meta.record_response(
            ui,
            &h_resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: "Resize Panel Corner (SE)",
                command_id: Some("layout.setSpec"),
                value: Some(json!({ "bounds_pt": [bounds.x, bounds.y, bounds.width, bounds.height] })),
                enabled: ov.enabled,
                disabled_reason: None,
                z_layer: ZLayer::FloatingOverlay,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    if h_resp.drag_started() {
        let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(se_rect.center());
        let sc = ov.screen_to_scene(ptr);
        let base_bounds = layout_item_bounds_doc(item);
        state.selected_panel_index = Some(sel_idx);
        state.layout_drag = Some(LayoutPanelDragState {
            sheet_id: ls.id.clone(),
            item_index: sel_idx,
            start_scene_pt: [sc.x, sc.y],
            initial_bounds_pt: base_bounds,
            current_bounds_pt: base_bounds,
            resizing_corner: true,
        });
    }
    if h_resp.dragged()
        && let Some(drag) = state.layout_drag.as_mut()
        && drag.sheet_id == ls.id
        && drag.item_index == sel_idx
        && drag.resizing_corner
    {
        let ptr = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos())).unwrap_or(se_rect.center());
        let sc = ov.screen_to_scene(ptr);
        let new_w = round_tenth_pt((drag.initial_bounds_pt.width + (sc.x - drag.start_scene_pt[0])).max(16.0));
        let new_h = round_tenth_pt((drag.initial_bounds_pt.height + (sc.y - drag.start_scene_pt[1])).max(16.0));
        drag.current_bounds_pt = DocRectPt::new(drag.initial_bounds_pt.x, drag.initial_bounds_pt.y, new_w, new_h);
        state.last_snap_readout = Some(format!("Size: W={new_w:.1} pt, H={new_h:.1} pt (0.1 pt)"));
    }
    if h_resp.drag_stopped()
        && state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.item_index == sel_idx && d.resizing_corner)
        && let Some(drag) = state.layout_drag.take()
    {
        if drag.current_bounds_pt != drag.initial_bounds_pt {
            let mut updated_items = ls.spec.items.clone();
            if let Some(target_item) = updated_items.get_mut(sel_idx) {
                set_layout_item_bounds_doc(target_item, drag.current_bounds_pt);
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
            }
        }
        state.active_snap_guides.clear();
        state.last_snap_readout = None;
    }
}

const CANVAS_HANDLE_SIZE: egui::Vec2 = egui::Vec2::splat(10.0);

fn shape_corner_handle_rects(r: Rect) -> [Rect; 4] {
    let nw = Rect::from_center_size(r.left_top(), CANVAS_HANDLE_SIZE);
    let ne = Rect::from_center_size(r.right_top(), CANVAS_HANDLE_SIZE);
    let sw = Rect::from_center_size(r.left_bottom(), CANVAS_HANDLE_SIZE);
    let se = Rect::from_center_size(r.right_bottom(), CANVAS_HANDLE_SIZE);
    [nw, ne, sw, se]
}

fn line_endpoint_handle_rects(p_start: Pos2, p_end: Pos2) -> [Rect; 2] {
    [Rect::from_center_size(p_start, CANVAS_HANDLE_SIZE), Rect::from_center_size(p_end, CANVAS_HANDLE_SIZE)]
}

fn image_handle_rects(r: Rect, mat_rect: Rect) -> [Rect; 5] {
    let [nw, ne, sw, se] = shape_corner_handle_rects(r);
    let rot_center = pos2(r.center().x, (r.top() - 18.0).max(mat_rect.top() + 8.0));
    let rot = Rect::from_center_size(rot_center, vec2(10.0, 10.0));
    [nw, ne, sw, se, rot]
}

fn shift_modifier_held(ui: &egui::Ui) -> bool {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                egui::Event::PointerButton { modifiers, .. } => Some(modifiers.shift),
                egui::Event::ModifiersChanged(m) => Some(m.shift),
                _ => None,
            })
            .unwrap_or(i.modifiers.shift)
    })
}

fn normalize_deg_180(deg: f64) -> f64 {
    let mut d = ((deg + 180.0).rem_euclid(360.0)) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    d
}

fn pointer_angle_deg(center: Pos2, pos: Pos2) -> f64 {
    f64::from((pos.y - center.y).atan2(pos.x - center.x)).to_degrees() + 90.0
}

enum RectHandleCommit<'a> {
    Image { is_layout: bool, init_rot_deg: f64, lock_aspect: bool },
    GraphShape(&'a GraphSheet),
}

struct SelectedImageTarget<'a> {
    sheet_id: &'a SheetId,
    target_idx: usize,
    init_bounds: DocRectPt,
    commit: RectHandleCommit<'a>,
}

fn render_selected_image_handles(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: SelectedImageTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SelectedImageTarget { sheet_id, target_idx, init_bounds, commit } = target;
    if !ov.enabled {
        return;
    }
    let (is_layout, init_rot_deg, lock_aspect) = match commit {
        RectHandleCommit::Image { is_layout, init_rot_deg, lock_aspect } => (is_layout, init_rot_deg, lock_aspect),
        RectHandleCommit::GraphShape(_) => (false, 0.0, false),
    };
    let disp_bounds = active_gesture_bounds(state, sheet_id, is_layout, target_idx, init_bounds);
    let disp_rot = active_gesture_rotation(state, sheet_id, is_layout, target_idx, init_rot_deg);
    let r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_bounds);
    let clip_all = ov.mat_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);

    if state.image_gesture.as_ref().is_some_and(|g| g.sheet_id == *sheet_id && g.is_layout == is_layout && g.target_index == target_idx) {
        ov.painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);
    }

    let corners = [
        ("nw", true, true, r.left_top()),
        ("ne", false, true, r.right_top()),
        ("sw", true, false, r.left_bottom()),
        ("se", false, false, r.right_bottom()),
    ];
    for (slug, left, top, c_pos) in corners {
        let h_rect = Rect::from_center_size(c_pos, vec2(10.0, 10.0));
        let h_vis = h_rect.intersect(clip_all);
        if h_vis.width() < 4.0 || h_vis.height() < 4.0 {
            continue;
        }
        ov.painter.rect_filled(h_vis, CornerRadius::same(1), ov.tokens.paper_white);
        ov.painter.rect_stroke(h_vis, CornerRadius::same(1), Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);
        let h_resp =
            ui.interact(h_vis, Id::unique(("img_handle", ov.is_secondary_split, sheet_id.as_str(), is_layout, target_idx, slug)), Sense::drag());
        let wid = format!("canvas.image.handle.{slug}");
        meta.record_response(
            ui,
            &h_resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: &format!("Resize Handle {}", slug.to_ascii_uppercase()),
                command_id: None,
                value: Some(json!({ "bounds_pt": [disp_bounds.x, disp_bounds.y, disp_bounds.width, disp_bounds.height] })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::FloatingOverlay,
                ellipsized: false,
                full_label: None,
            },
        );
        if h_resp.drag_started_by(egui::PointerButton::Primary) {
            let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(c_pos);
            let sc = ov.screen_to_scene(ptr);
            state.image_gesture = Some(ImageTransformGestureState {
                sheet_id: sheet_id.clone(),
                is_layout,
                target_index: target_idx,
                kind: ImageGestureKind::ResizeCorner { left, top },
                start_scene_pt: [sc.x, sc.y],
                start_screen_pt: [ptr.x, ptr.y],
                initial_bounds_pt: init_bounds,
                current_bounds_pt: init_bounds,
                initial_rotation_deg: init_rot_deg,
                current_rotation_deg: init_rot_deg,
                initial_lock_aspect: lock_aspect,
                shift_unlocked: shift_modifier_held(ui),
                initial_line_pts: None,
                current_line_pts: None,
            });
        }
        let mut commit_bounds = None;
        if (h_resp.dragged_by(egui::PointerButton::Primary) || h_resp.drag_stopped_by(egui::PointerButton::Primary))
            && let Some(g) = state.image_gesture.as_mut()
            && g.sheet_id == *sheet_id
            && g.is_layout == is_layout
            && g.target_index == target_idx
            && g.kind == (ImageGestureKind::ResizeCorner { left, top })
        {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())) {
                update_corner_resize_gesture(ui, ov, g, pos, left, top);
            }
            if h_resp.drag_stopped_by(egui::PointerButton::Primary) {
                commit_bounds = Some((g.initial_bounds_pt, g.current_bounds_pt));
            }
        }
        if let Some((orig_b, b)) = commit_bounds {
            state.image_gesture = None;
            match commit {
                RectHandleCommit::Image { is_layout, .. } => {
                    let cmd = if is_layout { "layout.updateImage" } else { "graph.updateImage" };
                    let idx_key = if is_layout { "item_index" } else { "annotation_index" };
                    intents.push_engine(
                        cmd,
                        json!({
                            "sheet_id": sheet_id.as_str(),
                            idx_key: target_idx,
                            "bounds_pt": [b.x, b.y, b.width, b.height],
                        }),
                    );
                }
                RectHandleCommit::GraphShape(gs) => {
                    if b != orig_b {
                        commit_graph_embedded_move(gs, target_idx, EmbeddedAnnKind::Shape, b, intents);
                    }
                }
            }
        }
    }

    if matches!(commit, RectHandleCommit::GraphShape(_)) {
        return;
    }

    // Top-center rotation handle
    let rot_center = pos2(r.center().x, (r.top() - 18.0).max(ov.mat_rect.top() + 8.0));
    let rot_rect = Rect::from_center_size(rot_center, vec2(10.0, 10.0));
    let rot_vis = rot_rect.intersect(clip_all);
    if rot_vis.width() >= 4.0 && rot_vis.height() >= 4.0 {
        ov.painter.line_segment([pos2(r.center().x, r.top()), rot_center], Stroke::new(1.25, ov.tokens.accent));
        ov.painter.circle_filled(rot_center, 5.0, ov.tokens.paper_white);
        ov.painter.circle_stroke(rot_center, 5.0, Stroke::new(1.5, ov.tokens.accent));
        let rot_resp =
            ui.interact(rot_vis, Id::unique(("img_rot_handle", ov.is_secondary_split, sheet_id.as_str(), is_layout, target_idx)), Sense::drag());
        meta.record_response(
            ui,
            &rot_resp,
            FrameInspectEntryInput {
                widget_id: "canvas.image.handle.rotate",
                role: "button",
                label: "Rotate Handle",
                command_id: None,
                value: Some(json!({ "rotation_deg": disp_rot })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::FloatingOverlay,
                ellipsized: false,
                full_label: None,
            },
        );
        if rot_resp.drag_started_by(egui::PointerButton::Primary) {
            let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(rot_center);
            let sc = ov.screen_to_scene(ptr);
            state.image_gesture = Some(ImageTransformGestureState {
                sheet_id: sheet_id.clone(),
                is_layout,
                target_index: target_idx,
                kind: ImageGestureKind::Rotate,
                start_scene_pt: [sc.x, sc.y],
                start_screen_pt: [ptr.x, ptr.y],
                initial_bounds_pt: init_bounds,
                current_bounds_pt: init_bounds,
                initial_rotation_deg: init_rot_deg,
                current_rotation_deg: init_rot_deg,
                initial_lock_aspect: lock_aspect,
                shift_unlocked: shift_modifier_held(ui),
                initial_line_pts: None,
                current_line_pts: None,
            });
        }
        let mut commit_rot = None;
        if (rot_resp.dragged_by(egui::PointerButton::Primary) || rot_resp.drag_stopped_by(egui::PointerButton::Primary))
            && let Some(g) = state.image_gesture.as_mut()
            && g.sheet_id == *sheet_id
            && g.is_layout == is_layout
            && g.target_index == target_idx
            && g.kind == ImageGestureKind::Rotate
        {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())) {
                let start_pos = pos2(g.start_screen_pt[0], g.start_screen_pt[1]);
                let delta = normalize_deg_180(pointer_angle_deg(r.center(), pos) - pointer_angle_deg(r.center(), start_pos));
                let raw_deg = normalize_deg_180(g.initial_rotation_deg + delta);
                g.current_rotation_deg = if shift_modifier_held(ui) { (raw_deg / 15.0).round() * 15.0 } else { round_tenth_pt(raw_deg) };
                paint_hover_hud_card(ov.painter, pos + vec2(12.0, -18.0), &format!("{:.1}°", g.current_rotation_deg), ov.tokens);
            }
            if rot_resp.drag_stopped_by(egui::PointerButton::Primary) {
                commit_rot = Some(g.current_rotation_deg);
            }
        }
        if let Some(next_rot) = commit_rot {
            state.image_gesture = None;
            let cmd = if is_layout { "layout.updateImage" } else { "graph.updateImage" };
            let idx_key = if is_layout { "item_index" } else { "annotation_index" };
            intents.push_engine(cmd, json!({ "sheet_id": sheet_id.as_str(), idx_key: target_idx, "rotation_deg": next_rot }));
        }
    }
}

struct SelectedLineTarget<'a> {
    gs: &'a GraphSheet,
    target_idx: usize,
    init_start: (f64, f64),
    init_end: (f64, f64),
}

fn render_selected_line_handles(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: SelectedLineTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SelectedLineTarget { gs, target_idx, init_start, init_end } = target;
    if !ov.enabled {
        return;
    }
    let (disp_start, disp_end) = active_gesture_line_pts(state, &gs.id, target_idx, init_start, init_end);
    let p_start = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_start);
    let p_end = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_end);
    let clip_all = ov.mat_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);

    let endpoints = [("start", false, p_start, "Line Start Handle"), ("end", true, p_end, "Line End Handle")];
    for (slug, is_end, c_pos, label) in endpoints {
        let h_rect = Rect::from_center_size(c_pos, CANVAS_HANDLE_SIZE);
        let h_vis = h_rect.intersect(clip_all);
        if h_vis.width() < 4.0 || h_vis.height() < 4.0 {
            continue;
        }
        ov.painter.circle_filled(c_pos, 5.0, ov.tokens.paper_white);
        ov.painter.circle_stroke(c_pos, 5.0, Stroke::new(1.5, ov.tokens.accent));
        let h_resp = ui.interact(h_vis, Id::unique(("line_handle", ov.is_secondary_split, gs.id.as_str(), target_idx, slug)), Sense::drag());
        let wid = format!("canvas.line.handle.{slug}");
        meta.record_response(
            ui,
            &h_resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label,
                command_id: None,
                value: Some(json!({ "start_pt": [disp_start.0, disp_start.1], "end_pt": [disp_end.0, disp_end.1] })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::FloatingOverlay,
                ellipsized: false,
                full_label: None,
            },
        );
        if h_resp.drag_started_by(egui::PointerButton::Primary) {
            let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(c_pos);
            let sc = ov.screen_to_scene(ptr);
            let init_bounds = line_bounds_doc(init_start, init_end);
            state.image_gesture = Some(ImageTransformGestureState {
                sheet_id: gs.id.clone(),
                is_layout: false,
                target_index: target_idx,
                kind: ImageGestureKind::MoveLineEndpoint { is_end },
                start_scene_pt: [sc.x, sc.y],
                start_screen_pt: [ptr.x, ptr.y],
                initial_bounds_pt: init_bounds,
                current_bounds_pt: init_bounds,
                initial_rotation_deg: 0.0,
                current_rotation_deg: 0.0,
                initial_lock_aspect: false,
                shift_unlocked: false,
                initial_line_pts: Some([init_start, init_end]),
                current_line_pts: Some([init_start, init_end]),
            });
        }
        let mut commit_pts = None;
        if (h_resp.dragged_by(egui::PointerButton::Primary) || h_resp.drag_stopped_by(egui::PointerButton::Primary))
            && let Some(g) = state.image_gesture.as_mut()
            && !g.is_layout
            && g.sheet_id == gs.id
            && g.target_index == target_idx
            && g.kind == (ImageGestureKind::MoveLineEndpoint { is_end })
        {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())) {
                let sc = ov.screen_to_scene(pos);
                let dx = sc.x - g.start_scene_pt[0];
                let dy = sc.y - g.start_scene_pt[1];
                if let Some([init_s, init_e]) = g.initial_line_pts {
                    let (next_s, next_e) = if is_end {
                        (init_s, (round_tenth_pt(init_e.0 + dx), round_tenth_pt(init_e.1 + dy)))
                    } else {
                        ((round_tenth_pt(init_s.0 + dx), round_tenth_pt(init_s.1 + dy)), init_e)
                    };
                    g.current_line_pts = Some([next_s, next_e]);
                    g.current_bounds_pt = line_bounds_doc(next_s, next_e);
                }
            }
            if h_resp.drag_stopped_by(egui::PointerButton::Primary) {
                commit_pts = g.initial_line_pts.zip(g.current_line_pts);
            }
        }
        if let Some(([init_s, init_e], [cur_s, cur_e])) = commit_pts {
            state.image_gesture = None;
            if cur_s != init_s || cur_e != init_e {
                commit_graph_line_update(gs, target_idx, cur_s, cur_e, intents);
            }
        }
    }
}

fn update_corner_resize_gesture(ui: &egui::Ui, ov: &CanvasOverlayCtx<'_>, g: &mut ImageTransformGestureState, pos: Pos2, left: bool, top: bool) {
    let sc = ov.screen_to_scene(pos);
    let init = g.initial_bounds_pt;
    let dx = sc.x - g.start_scene_pt[0];
    let dy = sc.y - g.start_scene_pt[1];
    let raw_w = if left { init.width - dx } else { init.width + dx }.max(12.0);
    let raw_h = if top { init.height - dy } else { init.height + dy }.max(12.0);
    let shift_held = shift_modifier_held(ui);
    g.shift_unlocked = shift_held;

    let (new_w, new_h) = if g.initial_lock_aspect && !shift_held {
        let aspect = (init.width / init.height.max(1e-6)).max(1e-4);
        let rel_dw = (raw_w - init.width).abs() / init.width.max(1.0);
        let rel_dh = (raw_h - init.height).abs() / init.height.max(1.0);
        if rel_dw >= rel_dh { (raw_w, (raw_w / aspect).max(12.0)) } else { ((raw_h * aspect).max(12.0), raw_h) }
    } else {
        (raw_w, raw_h)
    };

    let anchor_x = init.x + init.width;
    let anchor_y = init.y + init.height;
    let new_x = if left { anchor_x - new_w } else { init.x };
    let new_y = if top { anchor_y - new_h } else { init.y };
    g.current_bounds_pt = DocRectPt::new(round_tenth_pt(new_x), round_tenth_pt(new_y), round_tenth_pt(new_w), round_tenth_pt(new_h));
}

#[cfg(test)]
mod raster_worker_drop_tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use curvebook_platform::sync::RwLock;
    use egui::{Pos2, Rect, Sense, pos2, vec2};

    use super::{
        AsyncRasterWorkerOwner, CanvasViewContext, CanvasViewEguiState, CanvasViewFrameReport, GraphHudInput, RasterWorkerResults,
        render_graph_hud_overlays,
    };
    use crate::UiApp;
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents};

    /// Dropping the last owner reference on the worker thread itself must detach rather than
    /// self-join (which panics with `EDEADLK`), so the thread runs to completion.
    #[test]
    fn owner_dropped_on_its_own_worker_thread_does_not_self_join() {
        let (owner_tx, owner_rx) = mpsc::channel::<Arc<AsyncRasterWorkerOwner>>();
        let finished = Arc::new(AtomicBool::new(false));
        let finished_bg = Arc::clone(&finished);
        let spawned = std::thread::Builder::new().spawn(move || {
            if let Ok(owner) = owner_rx.recv() {
                drop(owner);
                finished_bg.store(true, Ordering::SeqCst);
            }
        });
        let Ok(join_handle) = spawned else {
            return;
        };
        let owner = Arc::new(AsyncRasterWorkerOwner {
            tx: RwLock::new(None),
            results: Arc::new(RwLock::new(RasterWorkerResults::default())),
            pending_jobs: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            join: RwLock::new(Some(join_handle)),
        });
        assert!(owner_tx.send(owner).is_ok(), "owner hand-off to worker thread failed");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !finished.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(finished.load(Ordering::SeqCst), "worker thread panicked or hung while dropping its own owner");
    }

    #[test]
    fn async_failed_raster_clears_stale_texture_and_stops_polling() {
        use std::sync::atomic::AtomicUsize;

        use curvebook_chart::ChartScene;
        use curvebook_doc::SheetId;
        use curvebook_palette::Rgba8;

        use super::{CanvasViewEguiState, CompositeSceneSpec, composite_async_scene_texture};
        use crate::UiApp;

        let ctx = egui::Context::default();
        let repaints = Arc::new(AtomicUsize::new(0));
        let repaints_cb = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            repaints_cb.fetch_add(1, Ordering::Relaxed);
        });

        let app = UiApp::new();
        let mut state = CanvasViewEguiState::default();
        // Seed a stale texture from an earlier valid sheet to verify failed raster clears it.
        state.slot.cached_texture = Some(egui::TextureId::Managed(42));
        state.slot.last_sheet_id = Some(SheetId::from("old-sheet"));

        // Scene with invalid width_pt = 0.0 causes render_scene() to return Err -> worker yields None.
        let mut raw_bad = ChartScene::new("bad-gs", "Bad", 100.0, 100.0, Some(Rgba8::WHITE));
        raw_bad.width_pt = 0.0;
        let bad_scene = Arc::new(raw_bad);
        let bad_id = SheetId::from("bad-gs");
        let paper = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(300.0, 220.0));

        // Warm up initial egui frame before measuring repaints from the async raster submission.
        let mut sim = 0.5_f64;
        let mut warm = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
                time: Some(sim),
                focused: true,
                ..Default::default()
            },
            |_| {},
        );
        warm.textures_delta.clear();
        repaints.store(0, Ordering::SeqCst);

        // Frame 0: submits async raster job without scheduling a 16 ms polling timer.
        sim = 1.0_f64;
        let mut out0 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
                time: Some(sim),
                focused: true,
                ..Default::default()
            },
            |ui| {
                composite_async_scene_texture(
                    ui,
                    &app,
                    CompositeSceneSpec { scene: &bad_scene, sheet_id: &bad_id, paper_rect: paper, slot_tag: "main", painter: ui.painter() },
                    &mut state,
                );
            },
        );
        out0.textures_delta.clear();
        let d0 = out0.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        assert_ne!(d0, Some(Duration::from_millis(16)), "must not poll at 16 ms while async worker runs");

        // Wait up to 2s for BOTH worker completion (`rendered_count >= 1`) AND wakeup callback.
        let worker = super::AsyncRasterWorkerHandle::try_get(&ctx).expect("worker handle must be installed");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let worker_done = worker.owner.results.read_or_recover().is_ok_and(|g| g.rendered_count >= 1);
            if worker_done && repaints.load(Ordering::SeqCst) >= 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(worker.owner.results.read_or_recover().is_ok_and(|g| g.rendered_count >= 1), "async worker must finish failed raster within 2s");
        assert!(repaints.load(Ordering::SeqCst) >= 1, "worker must wake ctx when job finishes");

        for pass in 0..10 {
            sim += 0.05;
            let before = repaints.load(Ordering::Relaxed);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
                    time: Some(sim),
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    composite_async_scene_texture(
                        ui,
                        &app,
                        CompositeSceneSpec { scene: &bad_scene, sheet_id: &bad_id, paper_rect: paper, slot_tag: "main", painter: ui.painter() },
                        &mut state,
                    );
                },
            );
            let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
            out.textures_delta.clear();
            let after = repaints.load(Ordering::Relaxed);
            assert!(!state.slot.rendering_in_flight, "failed raster must not leave rendering_in_flight=true on pass {pass}");
            assert!(state.slot.last_raster_failed, "failed raster flag must be recorded");
            assert!(state.slot.cached_texture.is_none(), "stale texture from previous sheet must be cleared");
            if pass >= 2 {
                assert_eq!(after - before, 0, "idle frame {pass} after failed raster must emit zero repaints");
                assert_eq!(delay, Some(Duration::MAX));
            }
        }
    }

    #[test]
    fn km_risk_rows_fallback_filters_excluded_negative_and_invalid_status_cells() {
        use curvebook_doc::{Cell, DataSheet, GraphSheet, ProjectDocument, SheetId, SurvivalTable, TableArchetype};

        let mut surv = SurvivalTable::new(1, 5).expect("survival table");
        // Row 0: valid event at t=10 (status=1)
        surv.times[0] = Cell::number(10.0);
        surv.cohorts[0].cells[0][0] = Cell::number(1.0);
        // Row 1: valid censored at t=20 (status=0)
        surv.times[1] = Cell::number(20.0);
        surv.cohorts[0].cells[1][0] = Cell::number(0.0);
        // Row 2: invalid status=7 triggers fallback branch in build_km_risk_rows and must be excluded
        surv.times[2] = Cell::number(30.0);
        surv.cohorts[0].cells[2][0] = Cell::number(7.0);
        // Row 3: negative time with valid status=1 must be excluded
        surv.times[3] = Cell::number(-5.0);
        surv.cohorts[0].cells[3][0] = Cell::number(1.0);
        // Row 4: excluded cell at t=40 must be excluded
        surv.times[4] = Cell::number(40.0);
        let mut excl = Cell::number(1.0);
        excl.excluded = true;
        surv.cohorts[0].cells[4][0] = excl;

        let ds = DataSheet::new(SheetId::new("surv-km"), "Survival", TableArchetype::Survival(surv)).expect("ds");
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-km"), &ds).expect("gs");
        let mut doc = ProjectDocument::new("KMTest").expect("doc");
        doc.data_sheets.push(ds);
        doc.graph_sheets.push(gs.clone());

        let tokens = super::Tokens::default();
        let rows = super::build_km_risk_rows(&gs, &doc, &[(0.0, 0.0), (15.0, 50.0), (25.0, 100.0)], &tokens);
        assert_eq!(rows.len(), 1);
        // Only Row 0 (t=10) and Row 1 (t=20) are valid -> at t=0: 2 at risk, at t=15: 1 at risk, at t=25: 0 at risk.
        assert_eq!(rows[0].counts, vec![2, 1, 0], "fallback must count only valid non-negative 0/1 unexcluded rows");
    }

    #[test]
    fn revisiting_sheet_after_switch_does_not_wedge_in_flight() {
        use curvebook_chart::ChartScene;
        use curvebook_doc::SheetId;
        use curvebook_palette::Rgba8;

        use super::{CanvasViewEguiState, CompositeSceneSpec, composite_async_scene_texture};
        use crate::UiApp;

        let ctx = egui::Context::default();
        let app = UiApp::new();
        let mut state = CanvasViewEguiState::default();
        let scene_a = Arc::new(ChartScene::new("sheet-a", "A", 120.0, 90.0, Some(Rgba8::WHITE)));
        let scene_b = Arc::new(ChartScene::new("sheet-b", "B", 120.0, 90.0, Some(Rgba8::WHITE)));
        let id_a = SheetId::from("sheet-a");
        let id_b = SheetId::from("sheet-b");
        let paper = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(120.0, 90.0));

        let pump_until_ready = |scene: &Arc<ChartScene>, sid: &SheetId, st: &mut CanvasViewEguiState| -> bool {
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                ctx.run_ui(
                    egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0))), ..Default::default() },
                    |ui| {
                        composite_async_scene_texture(
                            ui,
                            &app,
                            CompositeSceneSpec { scene, sheet_id: sid, paper_rect: paper, slot_tag: "main", painter: ui.painter() },
                            st,
                        );
                    },
                )
                .drop_without_applying_deltas();
                if st.slot.last_sheet_id.as_ref() == Some(sid) && st.slot.cached_texture.is_some() && !st.slot.rendering_in_flight {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };

        assert!(pump_until_ready(&scene_a, &id_a, &mut state), "initial Sheet A raster must complete");
        assert!(pump_until_ready(&scene_b, &id_b, &mut state), "switch to Sheet B raster must complete");
        assert!(pump_until_ready(&scene_a, &id_a, &mut state), "revisiting Sheet A after B must not wedge in InFlight");
    }

    #[test]
    fn r20_21_canvas_point_hover_readout_450ms_delay_dismiss_and_zero_idle_repaint() {
        use curvebook_chart::{ChartScene, PlottedPointMeta, PointPt, SourceCellId};
        use curvebook_doc::{DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_palette::Rgba8;

        let mut doc = ProjectDocument::new("CanvasHover").expect("doc");
        let ds = DataSheet::new(SheetId::new("ds-xy"), "Binding Curve", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy")))
            .expect("ds");
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy"), &ds).expect("gs");
        doc.data_sheets.push(ds);
        doc.graph_sheets.push(gs.clone());
        doc.active_sheet_id = Some(gs.id.clone());
        let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let tokens = super::Tokens::default();

        let mut scene = ChartScene::new("g-xy", "Binding", 300.0, 200.0, Some(Rgba8::WHITE));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt: PointPt::new(150.0, 100.0),
            radius_pt: 5.0,
            source_cell: SourceCellId { sheet_id: SheetId::new("ds-xy"), row: 0, col: 0, subcol: 0 },
            series_label: String::from("Drug A"),
            value_summary: String::from("X=10, Y=42.5"),
        });

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|s| tokens.configure_style(s));
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        let repaints = Arc::new(AtomicUsize::new(0));
        let rc = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            rc.fetch_add(1, Ordering::Relaxed);
        });

        let mut state = CanvasViewEguiState::default();
        let paper = Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 200.0));
        let pt_screen = pos2(170.0, 120.0);

        fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
            for cs in shapes {
                collect_rec(&cs.shape, out);
            }
        }
        fn collect_rec(s: &egui::epaint::Shape, out: &mut Vec<String>) {
            match s {
                egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::epaint::Shape::Vec(v) => {
                    for c in v {
                        collect_rec(c, out);
                    }
                }
                _ => {}
            }
        }

        let run_pass = |st: &mut CanvasViewEguiState, events: Vec<egui::Event>, time: f64| -> (Vec<String>, Option<Duration>, usize, bool) {
            let before = repaints.load(Ordering::Relaxed);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut meta = FrameInspectMeta::new();
                    let mut intents = PendingUiIntents::new();
                    let mut report = CanvasViewFrameReport::default();
                    let painter = ui.painter().clone();
                    let canvas_resp = ui.allocate_rect(paper, Sense::click_and_drag());
                    let ctx_in = CanvasViewContext { tokens: &tokens, enabled: true, is_secondary_split: false };
                    render_graph_hud_overlays(
                        ui,
                        GraphHudInput {
                            painter: &painter,
                            app: &app,
                            gs: &gs,
                            scene: &scene,
                            point_index: None,
                            mat_rect: paper,
                            paper_rect: paper,
                            canvas_resp: &canvas_resp,
                            ctx_in: &ctx_in,
                        },
                        st,
                        &mut meta,
                        &mut intents,
                        &mut report,
                    );
                },
            );
            let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
            out.textures_delta.clear();
            let mut texts = Vec::new();
            collect_shape_texts(&out.shapes, &mut texts);
            (texts, delay, repaints.load(Ordering::Relaxed) - before, st.hover_dwell_card_open)
        };

        // Move onto plotted point, then check before 450 ms dwell -> card must remain closed.
        let (t0, _, _, open0) = run_pass(&mut state, vec![egui::Event::PointerMoved(pt_screen)], 0.0);
        assert!(!open0 && !t0.iter().any(|t| t.contains("X=10, Y=42.5")));
        let (t_early, _, _, open_early) = run_pass(&mut state, Vec::new(), 0.25);
        assert!(!open_early && !t_early.iter().any(|t| t.contains("X=10, Y=42.5")));

        // After >= 0.45s dwell (+ settle pass for Tooltip::always_open popup layout) -> card opens showing (X, Y, series, row).
        let (_, _, _, open_dwell0) = run_pass(&mut state, Vec::new(), 0.50);
        assert!(open_dwell0);
        let (t_open, _, _, open_dwell) = run_pass(&mut state, Vec::new(), 0.53);
        assert!(open_dwell);
        assert!(t_open.iter().any(|t| t.contains("Drug A")), "missing series label: {t_open:?}");
        assert!(t_open.iter().any(|t| t.contains("X=10, Y=42.5") && t.contains("Row 1")), "missing X/Y/Row 1 readout: {t_open:?}");

        // After popup fade-in settles (>= 0.15s), idle frames must emit ZERO idle repaints (`R17.3`).
        let (_, _, _, _) = run_pass(&mut state, Vec::new(), 0.75);
        let (_, delay_idle, rep_idle, _) = run_pass(&mut state, Vec::new(), 0.80);
        assert_eq!(rep_idle, 0, "canvas hover card must not request idle repaints once open");
        assert_eq!(delay_idle, Some(Duration::MAX));

        // Scrolling dismisses immediately on the same frame.
        let (t_scroll, _, _, open_scroll) = run_pass(
            &mut state,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -30.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            }],
            0.82,
        );
        assert!(!open_scroll);
        assert!(!t_scroll.iter().any(|t| t.contains("X=10, Y=42.5")), "canvas tooltip must dismiss on scroll: {t_scroll:?}");

        // Drain residual smooth_scroll_delta across short frames, then re-dwell & press pointer -> immediate dismissal.
        for step in 1..=6 {
            let _ = run_pass(&mut state, Vec::new(), 0.82 + (step as f64) * 0.05);
        }
        let _ = run_pass(&mut state, Vec::new(), 1.15);
        let _ = run_pass(&mut state, Vec::new(), 1.65);
        let (_, _, _, open_again) = run_pass(&mut state, Vec::new(), 1.68);
        assert!(open_again);
        let (t_press, _, _, open_press) = run_pass(
            &mut state,
            vec![egui::Event::PointerButton {
                pos: pt_screen,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            1.70,
        );
        assert!(!open_press);
        assert!(!t_press.iter().any(|t| t.contains("X=10, Y=42.5")), "canvas tooltip must dismiss on press: {t_press:?}");
    }

    #[test]
    fn spatial_index_hit_test_matches_linear_scan_including_ties() {
        use super::{PlottedPointSpatialIndex, hit_test_point_indexed};
        use curvebook_chart::{ChartScene, PlottedPointMeta, PointPt};
        use curvebook_doc::{SheetId, SourceCellId};
        use curvebook_palette::Rgba8;

        let mut scene = ChartScene::new("g-spatial", "Spatial", 500.0, 400.0, Some(Rgba8::WHITE));
        // Build 320 points (> PLOTTED_POINT_SPATIAL_INDEX_THRESHOLD) with varying radii and exact ties.
        for i in 0..320usize {
            let x = ((i * 37) % 480) as f64 + 10.0;
            let y = ((i * 53) % 360) as f64 + 20.0;
            let radius = 2.0 + (i % 7) as f64;
            scene.plotted_points.push(PlottedPointMeta {
                source_cell: SourceCellId { sheet_id: SheetId::new("d1"), row: i, col: 0, subcol: 0 },
                center_pt: PointPt::new(x, y),
                radius_pt: radius,
                series_label: String::from("S"),
                value_summary: String::new(),
            });
        }
        // Add two equidistant points at opposite X offsets to verify earliest-index tie-breaking.
        scene.plotted_points.push(PlottedPointMeta {
            source_cell: SourceCellId { sheet_id: SheetId::new("d1"), row: 900, col: 0, subcol: 0 },
            center_pt: PointPt::new(252.0, 200.0),
            radius_pt: 5.0,
            series_label: String::from("TieFirst"),
            value_summary: String::new(),
        });
        scene.plotted_points.push(PlottedPointMeta {
            source_cell: SourceCellId { sheet_id: SheetId::new("d1"), row: 901, col: 0, subcol: 0 },
            center_pt: PointPt::new(248.0, 200.0),
            radius_pt: 5.0,
            series_label: String::from("TieSecond"),
            value_summary: String::new(),
        });

        let index = PlottedPointSpatialIndex::build(&scene.plotted_points);
        assert!(index.is_some());
        let index_ref = index.as_deref();

        let probes = [
            PointPt::new(250.0, 200.0),
            PointPt::new(10.0, 20.0),
            PointPt::new(490.0, 380.0),
            PointPt::new(123.5, 234.5),
            PointPt::new(-50.0, -50.0),
            PointPt::new(250.0, 199.0),
        ];
        for pt in probes {
            for tol in [1.0, 6.0, 15.0] {
                let linear = hit_test_point_indexed(&scene, None, pt, tol).map(|(i, _)| i);
                let indexed = hit_test_point_indexed(&scene, index_ref, pt, tol).map(|(i, _)| i);
                assert_eq!(indexed, linear, "mismatch at pt={pt:?} tol={tol}");
            }
        }
    }
}

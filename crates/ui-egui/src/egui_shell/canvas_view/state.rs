//! Canvas viewport state types, focused-pane zoom helpers, and overlay coordinate/grid utilities.

use curvebook_chart::{PointPt, RectPt};
use curvebook_doc::{LayoutItem, RectPt as DocRectPt, SheetId};
use curvebook_math::SafeClamp;
use curvebook_tools::bbox::{BboxCursor, BboxHandle};
use curvebook_tools::canvas::{PhysicalUnit, SnapGuide, SnapOrientation};
use egui::{Pos2, Rect, Stroke, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{PendingUiIntents, Tokens};

use super::CanvasViewEguiState;

/// Active gesture kind on an embedded canvas image or annotation (`R13.4` / `R13.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageGestureKind {
    Move,
    ResizeHandle(BboxHandle),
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
    pub cmd_held_at_start: bool,
    pub duplicate_on_commit: bool,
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
    pub resize_handle: Option<BboxHandle>,
    pub cmd_held_at_start: bool,
    pub duplicate_on_commit: bool,
}

/// Active ruler display unit, extending [`PhysicalUnit`] with DPI-scaled pixel coordinates (`#55`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerDisplayUnit {
    Millimeters,
    Inches,
    Points,
    Pixels,
}

impl From<PhysicalUnit> for RulerDisplayUnit {
    fn from(unit: PhysicalUnit) -> Self {
        match unit {
            PhysicalUnit::Millimeters => Self::Millimeters,
            PhysicalUnit::Inches => Self::Inches,
            PhysicalUnit::Points => Self::Points,
        }
    }
}

impl RulerDisplayUnit {
    /// Short ruler corner label (`mm`, `in`, `pt`, `px`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Millimeters => "mm",
            Self::Inches => "in",
            Self::Points => "pt",
            Self::Pixels => "px",
        }
    }

    /// Cycle to the next ruler unit on corner click (`mm -> in -> pt -> px -> mm`).
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Millimeters => Self::Inches,
            Self::Inches => Self::Points,
            Self::Points => Self::Pixels,
            Self::Pixels => Self::Millimeters,
        }
    }
}

/// Active session-only ruler drag-out guide gesture.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveUserGuideDrag {
    pub sheet_id: SheetId,
    pub orientation: curvebook_tools::guides::SnapOrientation,
    pub existing_index: Option<usize>,
    pub pos_pt: f64,
}

/// Active drag gesture for a placed direct line-end series label on `GraphSheet` (`F5.8`).
#[derive(Debug, Clone, PartialEq)]
pub struct DirectLabelDragState {
    pub sheet_id: SheetId,
    pub series_index: usize,
    pub start_scene_pt: [f64; 2],
    pub initial_offset_pt: [f64; 2],
    pub current_offset_pt: [f64; 2],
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
    pub last_view_affine_bits: [u64; 6],
    pub last_rendered_doc_rect: Option<[f64; 4]>,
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

/// Return `true` when hold-to-engage `Space`-drag panning is eligible to engage on the canvas
/// (`I4.8`, `DP4.4`, `docs/pitfalls.md` #21).
///
/// Strictly gated so `Space` never steals keystrokes from open modals, focused text inputs, or
/// inline canvas text editors.
#[must_use]
pub(super) fn can_engage_space_pan(app: &UiApp, ctx: &egui::Context, state: &CanvasViewEguiState, viewport_enabled: bool) -> bool {
    viewport_enabled
        && app.active_modal_kind().is_none()
        && !ctx.egui_wants_keyboard_input()
        && state.editing_textbox.is_none()
        && state.inline_text_session.is_none()
        && state.editing_user_guide.is_none()
        && (state.space_pan_dragging
            || (state.image_gesture.is_none()
                && state.layout_drag.is_none()
                && state.direct_label_drag.is_none()
                && state.dragging_user_guide.is_none()))
}

/// Update `state.space_pan_active` / `state.space_pan_dragging` for this frame and return whether
/// hold-to-engage `Space` panning is currently engaged (`I4.8`, `DP4.4`, `R36.12`).
#[must_use]
pub(super) fn sync_space_pan_engaged(ui: &egui::Ui, app: &UiApp, state: &mut CanvasViewEguiState, viewport_enabled: bool, over_canvas: bool) -> bool {
    let space_held = can_engage_space_pan(app, ui.ctx(), state, viewport_enabled)
        && ui.input(|i| {
            i.focused && i.key_down(egui::Key::Space) && !i.modifiers.ctrl && !i.modifiers.command && !i.modifiers.mac_cmd && !i.modifiers.alt
        });
    let engaged = space_held && (over_canvas || state.space_pan_dragging);
    state.space_pan_active = engaged;
    if !engaged {
        state.space_pan_dragging = false;
    }
    engaged
}

/// Apply cursor feedback and primary-button pan routing while hold-to-engage `Space` panning is
/// active (`I4.8`, `DP4.4`, `R36.12`). View navigation stays strictly off the document Undo stack.
pub(super) fn handle_space_pan_drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    state: &mut CanvasViewEguiState,
    is_secondary_split: bool,
    intents: &mut PendingUiIntents,
) {
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let is_dragging = resp.dragged_by(egui::PointerButton::Primary) || (state.space_pan_dragging && primary_down);
    if is_dragging {
        state.space_pan_dragging = true;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let drag_delta = if resp.dragged_by(egui::PointerButton::Primary) { resp.drag_delta() } else { ui.input(|i| i.pointer.delta()) };
        if drag_delta != egui::Vec2::ZERO {
            intents.push(crate::egui_shell::UiIntent::CanvasPanDelta { secondary: is_secondary_split, delta_x: drag_delta.x, delta_y: drag_delta.y });
        }
    } else {
        state.space_pan_dragging = false;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
}

/// Resolve `(focused_sheet_id, is_secondary_split)` for the currently focused center pane (`R29.1`).
pub(crate) fn focused_pane_sheet_and_slot(app: &UiApp) -> (Option<SheetId>, bool) {
    let doc = app.document();
    let is_secondary =
        app.split.enabled && app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
    (app.split.focused_pane_sheet(doc, is_secondary), is_secondary)
}

/// Return the [`CanvasViewEguiState`] belonging to the currently focused pane (`R29.1`).
#[must_use]
pub(crate) fn focused_canvas_view<'a>(app: &UiApp, views: &'a crate::egui_shell::EguiShellViewState) -> &'a CanvasViewEguiState {
    if app.split.enabled && views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary {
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
    let cur = if cur_view.fit_zoom_active { f64::from(cur_view.last_effective_scale.max(0.05)) } else { cur_view.manual_zoom };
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
        let old_scale = if view.fit_zoom_active { f64::from(view.last_effective_scale.max(0.05)) } else { view.manual_zoom.clamp_or_lo(0.1, 8.0) };
        let next = (old_scale * scale_delta).clamp_or_lo(0.1, 8.0);
        let new_scale = next;
        let mut camera = curvebook_tools::PanZoomInertiaState { zoom: old_scale, pan_pt: view.pan_pt.map(f64::from), ..Default::default() };
        camera.apply_pinch_zoom(new_scale / old_scale, anchor_pt);
        #[allow(clippy::cast_possible_truncation)]
        let pan = camera.pan_pt.map(|value| value as f32);
        if !pan.iter().all(|v| v.is_finite()) {
            return;
        }
        let (max_px, max_py) = view.last_scene_size_pt.map_or((4000.0_f32, 4000.0_f32), |[sw, sh]| {
            #[allow(clippy::cast_possible_truncation)]
            let (pw, ph) = ((sw * new_scale) as f32, (sh * new_scale) as f32);
            ((pw * 0.5 + 1200.0).max(600.0), (ph * 0.5 + 1200.0).max(600.0))
        });
        view.pan_pt = [pan[0].clamp_or_lo(-max_px, max_px), pan[1].clamp_or_lo(-max_py, max_py)];
        view.apply_manual_zoom(Some(&sheet_id), next);
        app.canvas_dialogs.mark_sheet_zoomed_in_session(&sheet_id);
        return;
    }

    let (target_sid, is_secondary) = focused_pane_sheet_and_slot(app);
    let (cur, cur_pan) = {
        let cur_view = if is_secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
        let cur = if cur_view.fit_zoom_active { f64::from(cur_view.last_effective_scale.max(0.05)) } else { cur_view.manual_zoom };
        (cur, [f64::from(cur_view.pan_pt[0]), f64::from(cur_view.pan_pt[1])])
    };
    app.canvas_dialogs.pan_zoom.zoom = cur;
    app.canvas_dialogs.pan_zoom.pan_pt = cur_pan;
    app.canvas_dialogs.pan_zoom.apply_pinch_zoom(scale_delta, anchor_pt);
    let next = app.canvas_dialogs.pan_zoom.zoom.clamp_or_lo(0.1, 8.0);
    app.canvas_dialogs.canvas.zoom = next;
    app.canvas_dialogs.canvas.pan_pt = curvebook_chart::PointPt::new(app.canvas_dialogs.pan_zoom.pan_pt[0], app.canvas_dialogs.pan_zoom.pan_pt[1]);
    if let Some(ref sid) = target_sid {
        app.canvas_dialogs.mark_sheet_zoomed_in_session(sid);
    }
    let next_pan = app.canvas_dialogs.pan_zoom.pan_pt;
    let view = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    #[allow(clippy::cast_possible_truncation)]
    if next_pan.iter().all(|v| v.is_finite()) {
        view.pan_pt = [next_pan[0] as f32, next_pan[1] as f32];
    }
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

/// Run `update` on the inertial camera of the focused pane's figure and draw that figure there.
///
/// The camera starts from the pan the pane shows and the result is limited to the same bounds as a
/// pointer drag, so callers can report `pan_zoom.pan_pt` as the position on screen.
pub(crate) fn apply_focused_pan<R>(app: &mut UiApp, update: impl FnOnce(&mut curvebook_tools::PanZoomInertiaState) -> R) -> R {
    let (target_sid, is_secondary) = focused_pane_sheet_and_slot(app);
    let figure = target_sid.filter(|id| app.document().graph_sheet(id).is_some() || app.document().layout_sheet(id).is_some());
    let Some(sheet_id) = figure else {
        return update(&mut app.canvas_dialogs.pan_zoom);
    };
    let slot = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    let mut view = std::mem::take(slot);
    super::sync_canvas_sheet_viewport_state(&mut view, app.document(), &app.canvas_dialogs, &sheet_id);
    app.canvas_dialogs.pan_zoom.pan_pt = view.pan_pt.map(f64::from);
    let out = update(&mut app.canvas_dialogs.pan_zoom);
    let mut pan = app.canvas_dialogs.pan_zoom.pan_pt;
    if let Some([mx, my]) = view.last_max_pan_pt.map(|m| m.map(f64::from)) {
        pan = [pan[0].clamp_or_lo(-mx, mx), pan[1].clamp_or_lo(-my, my)];
    }
    app.canvas_dialogs.pan_zoom.pan_pt = pan;
    #[allow(clippy::cast_possible_truncation)]
    {
        view.pan_pt = pan.map(|v| v as f32);
    }
    let slot = if is_secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
    *slot = view;
    out
}

/// Default logical display density (points per physical inch) when physical monitor size is unknown.
pub const DEFAULT_SCREEN_PPI: f32 = 96.0;

/// Compute the effective canvas scale (`eff_scale`) for 100% physical "Actual Print Size" so that
/// 1 typographic point (`1/72 in`) renders at `1/72` physical inch on a display at `screen_ppi`.
///
/// Accepts `screen_ppi` down to `16.0` (e.g., 96 PPI display at 300% UI scale -> 32 PPI) and up to
/// `800.0` (e.g., 600 PPI display at 75% UI scale -> 800 PPI) (`CB-1570`).
#[must_use]
pub fn actual_print_size_scale(screen_ppi: f32) -> f64 {
    let ppi = if screen_ppi.is_finite() && (16.0..=800.0).contains(&screen_ppi) { f64::from(screen_ppi) } else { f64::from(DEFAULT_SCREEN_PPI) };
    (ppi / 72.0).clamp_or_lo(0.1, 8.0)
}

/// Apply 100% physical "Actual Print Size" zoom (`eff_scale = screen_ppi / 72.0`) to ONLY the
/// focused pane and its active sheet.
pub(crate) fn apply_focused_actual_print_size_zoom(app: &mut UiApp) -> (f64, f32) {
    let (_, is_secondary) = focused_pane_sheet_and_slot(app);
    let view = if is_secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
    let ppi = if view.screen_ppi.is_finite() && (16.0..=800.0).contains(&view.screen_ppi) { view.screen_ppi } else { DEFAULT_SCREEN_PPI };
    let scale = actual_print_size_scale(ppi);
    let applied = apply_focused_manual_zoom(app, scale);
    (applied, ppi)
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

pub(super) struct CanvasOverlayCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) painter: &'a egui::Painter,
    pub(super) mat_rect: Rect,
    pub(super) paper_rect: Rect,
    pub(super) sx: f32,
    pub(super) sy: f32,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
    pub(super) is_secondary_split: bool,
    pub(super) preserve_inline_text_session: bool,
}

impl CanvasOverlayCtx<'_> {
    pub(super) fn scene_size_pt(&self) -> (f64, f64) {
        (f64::from(self.paper_rect.width() / self.sx.max(1e-4)), f64::from(self.paper_rect.height() / self.sy.max(1e-4)))
    }

    pub(super) fn screen_to_scene(&self, pos: Pos2) -> PointPt {
        PointPt::new(f64::from((pos.x - self.paper_rect.left()) / self.sx.max(1e-4)), f64::from((pos.y - self.paper_rect.top()) / self.sy.max(1e-4)))
    }

    pub(super) fn push_scene_paste_table(&self, target_sheet_id: &SheetId, scene_anchor: [f64; 2], intents: &mut PendingUiIntents) {
        let Some(copied) = self.app.interaction.last_copied_result_table.as_ref().filter(|copied| !copied.has_unselected_cells) else {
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
        let (scene_w, scene_h) = self.scene_size_pt();
        let clamped = hard_clamp_rect_to_scene(DocRectPt::new(scene_anchor[0], scene_anchor[1], 180.0, 90.0), scene_w, scene_h);
        params.insert(String::from("bounds_pt"), json!([clamped.x, clamped.y, clamped.width, clamped.height]));
        intents.push_engine("edit.pasteResultTable", serde_json::Value::Object(params));
    }
}

/// Minimum span (in scene points) kept on-paper during interactive drags/resizes so items stay selectable.
pub(super) const MIN_ON_PAPER_PT: f64 = 16.0;

/// Soft-clamp `rect` against `[0, scene_w] x [0, scene_h]` keeping at least `MIN_ON_PAPER_PT`
/// (or the item's full span when smaller) on-paper.
pub(super) fn soft_clamp_rect_to_scene(rect: DocRectPt, scene_w: f64, scene_h: f64) -> DocRectPt {
    let sw = if scene_w.is_finite() { scene_w.max(0.0) } else { 0.0 };
    let sh = if scene_h.is_finite() { scene_h.max(0.0) } else { 0.0 };
    let w = if rect.width.is_finite() { rect.width.max(0.0) } else { 0.0 };
    let h = if rect.height.is_finite() { rect.height.max(0.0) } else { 0.0 };
    let keep_w = w.min(MIN_ON_PAPER_PT).min(sw);
    let keep_h = h.min(MIN_ON_PAPER_PT).min(sh);
    let min_x = keep_w - w;
    let max_x = (sw - keep_w).max(min_x);
    let min_y = keep_h - h;
    let max_y = (sh - keep_h).max(min_y);
    DocRectPt::new(rect.x.clamp_or_lo(min_x, max_x), rect.y.clamp_or_lo(min_y, max_y), rect.width, rect.height)
}

/// Soft-clamp a line segment's bounding box against `[0, scene_w] x [0, scene_h]`, preserving its vector.
pub(super) fn soft_clamp_line_to_scene(start: (f64, f64), end: (f64, f64), scene_w: f64, scene_h: f64) -> ((f64, f64), (f64, f64)) {
    let lb = line_bounds_doc(start, end);
    let clamped = soft_clamp_rect_to_scene(lb, scene_w, scene_h);
    let dx = clamped.x - lb.x;
    let dy = clamped.y - lb.y;
    ((start.0 + dx, start.1 + dy), (end.0 + dx, end.1 + dy))
}

/// Hard-clamp `rect` fully inside `[0, scene_w] x [0, scene_h]` subtracting its width/height.
pub(super) fn hard_clamp_rect_to_scene(rect: DocRectPt, scene_w: f64, scene_h: f64) -> DocRectPt {
    let sw = if scene_w.is_finite() { scene_w.max(0.0) } else { 0.0 };
    let sh = if scene_h.is_finite() { scene_h.max(0.0) } else { 0.0 };
    let w = if rect.width.is_finite() { rect.width.max(0.0) } else { 0.0 };
    let h = if rect.height.is_finite() { rect.height.max(0.0) } else { 0.0 };
    let max_x = (sw - w).max(0.0);
    let max_y = (sh - h).max(0.0);
    DocRectPt::new(rect.x.clamp_or_lo(0.0, max_x), rect.y.clamp_or_lo(0.0, max_y), rect.width, rect.height)
}

/// Hard-clamp a line segment's bounding box fully inside `[0, scene_w] x [0, scene_h]`, preserving its vector.
pub(super) fn hard_clamp_line_to_scene(start: (f64, f64), end: (f64, f64), scene_w: f64, scene_h: f64) -> ((f64, f64), (f64, f64)) {
    let lb = line_bounds_doc(start, end);
    let clamped = hard_clamp_rect_to_scene(lb, scene_w, scene_h);
    let dx = clamped.x - lb.x;
    let dy = clamped.y - lb.y;
    ((start.0 + dx, start.1 + dy), (end.0 + dx, end.1 + dy))
}

/// Clamp a single scene point inside `[0, scene_w] x [0, scene_h]`.
pub(super) fn clamp_point_to_scene(pt: (f64, f64), scene_w: f64, scene_h: f64) -> (f64, f64) {
    let sw = if scene_w.is_finite() { scene_w.max(0.0) } else { 0.0 };
    let sh = if scene_h.is_finite() { scene_h.max(0.0) } else { 0.0 };
    (pt.0.clamp_or_lo(0.0, sw), pt.1.clamp_or_lo(0.0, sh))
}

pub(super) fn round_tenth_pt(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub(super) const fn layout_item_bounds_doc(item: &LayoutItem) -> DocRectPt {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
    }
}

pub(super) fn set_layout_item_bounds_doc(item: &mut LayoutItem, bounds: DocRectPt) {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => {
            *bounds_pt = bounds;
        }
    }
}

pub(super) fn doc_rect_to_screen(paper_rect: Rect, sx: f32, sy: f32, bounds: DocRectPt) -> Rect {
    Rect::from_min_size(
        pos2(paper_rect.left() + (bounds.x as f32) * sx, paper_rect.top() + (bounds.y as f32) * sy),
        vec2((bounds.width as f32) * sx, (bounds.height as f32) * sy),
    )
}

pub(super) fn active_gesture_bounds(
    state: &CanvasViewEguiState,
    sheet_id: &SheetId,
    is_layout: bool,
    target_idx: usize,
    fallback: DocRectPt,
) -> DocRectPt {
    if let Some(g) = &state.image_gesture
        && g.is_layout == is_layout
        && &g.sheet_id == sheet_id
        && g.target_index == target_idx
        && matches!(g.kind, ImageGestureKind::Move | ImageGestureKind::ResizeHandle(_))
    {
        g.current_bounds_pt
    } else {
        fallback
    }
}

pub(super) const fn bbox_cursor_to_egui(cursor: BboxCursor) -> egui::CursorIcon {
    match cursor {
        BboxCursor::ResizeNwSe => egui::CursorIcon::ResizeNwSe,
        BboxCursor::ResizeNeSw => egui::CursorIcon::ResizeNeSw,
        BboxCursor::ResizeHorizontal => egui::CursorIcon::ResizeHorizontal,
        BboxCursor::ResizeVertical => egui::CursorIcon::ResizeVertical,
        BboxCursor::Rotate => egui::CursorIcon::Grab,
    }
}

pub(super) fn bbox_handle_screen_pos(r: Rect, handle: BboxHandle) -> Pos2 {
    match handle {
        BboxHandle::TopLeft => r.left_top(),
        BboxHandle::Top => pos2(r.center().x, r.top()),
        BboxHandle::TopRight => r.right_top(),
        BboxHandle::Right => pos2(r.right(), r.center().y),
        BboxHandle::BottomRight => r.right_bottom(),
        BboxHandle::Bottom => pos2(r.center().x, r.bottom()),
        BboxHandle::BottomLeft => r.left_bottom(),
        BboxHandle::Left => pos2(r.left(), r.center().y),
    }
}

pub(super) const CANVAS_HANDLE_SIZE: egui::Vec2 = egui::Vec2::splat(10.0);

pub(super) fn bbox_screen_handle_rects(r: Rect) -> Vec<Rect> {
    bbox_handles_for_screen_rect(r).iter().map(|&h| Rect::from_center_size(bbox_handle_screen_pos(r, h), CANVAS_HANDLE_SIZE)).collect()
}

pub(super) fn line_endpoint_handle_rects(p_start: Pos2, p_end: Pos2) -> [Rect; 2] {
    [Rect::from_center_size(p_start, CANVAS_HANDLE_SIZE), Rect::from_center_size(p_end, CANVAS_HANDLE_SIZE)]
}

pub(super) fn image_handle_rects(r: Rect, mat_rect: Rect) -> Vec<Rect> {
    let mut rects = bbox_screen_handle_rects(r);
    let rot_center = pos2(r.center().x, (r.top() - 18.0).max(mat_rect.top() + 8.0));
    rects.push(Rect::from_center_size(rot_center, vec2(10.0, 10.0)));
    rects
}

pub(super) fn point_to_segment_dist_sq(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= 1e-6 {
        return (p - a).length_sq();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp_or_lo(0.0, 1.0);
    let proj = a + ab * t;
    (p - proj).length_sq()
}

/// Constrain a move translation `(dx, dy)` to the nearest `0°`, `45°`, or `90°` axis via
/// orthogonal projection when `Shift` is held during a canvas object move drag.
#[must_use]
pub(super) fn constrain_move_delta_45(dx: f64, dy: f64) -> (f64, f64) {
    if !dx.is_finite() || !dy.is_finite() {
        return (0.0, 0.0);
    }
    let ax = dx.abs();
    let ay = dy.abs();
    if ax == 0.0 && ay == 0.0 {
        return (0.0, 0.0);
    }
    // tan(22.5°) = sqrt(2) - 1
    const TAN_22_5_DEG: f64 = std::f64::consts::SQRT_2 - 1.0;
    if ay <= ax * TAN_22_5_DEG {
        (dx, 0.0)
    } else if ax <= ay * TAN_22_5_DEG {
        (0.0, dy)
    } else {
        let diag = (ax + ay) * 0.5;
        (diag.copysign(dx), diag.copysign(dy))
    }
}

/// Keep a snapped move on the axis chosen by [`constrain_move_delta_45`].
///
/// `delta` is the constrained move, `raw` the unsnapped rectangle. A diagonal move cannot follow a
/// snap on either axis, so it keeps the raw position.
pub(super) fn keep_snap_on_constrained_axis(delta: (f64, f64), raw: RectPt, snapped: RectPt, guides: Vec<SnapGuide>) -> (RectPt, Vec<SnapGuide>) {
    let (x_free, y_free) = (delta.1 == 0.0 && delta.0 != 0.0, delta.0 == 0.0 && delta.1 != 0.0);
    let rect = RectPt::new(if x_free { snapped.x } else { raw.x }, if y_free { snapped.y } else { raw.y }, raw.width, raw.height);
    let guides = guides
        .into_iter()
        .filter(|g| match g.orientation {
            SnapOrientation::Vertical => x_free,
            SnapOrientation::Horizontal => y_free,
        })
        .collect();
    (rect, guides)
}

pub(super) fn shift_modifier_held(ui: &egui::Ui) -> bool {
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

/// Return `true` when any interactive canvas drag/resize/rotate/guide/label gesture is active.
#[must_use]
pub(super) const fn has_active_canvas_drag(state: &CanvasViewEguiState) -> bool {
    state.layout_drag.is_some() || state.image_gesture.is_some() || state.dragging_user_guide.is_some() || state.direct_label_drag.is_some()
}

/// Cancel any active canvas drag gesture when `Escape` is pressed, clearing snap guides and live
/// drag previews while preserving object selection and emitting zero undo steps (`#5`).
///
/// Subsequent `Escape` presses when idle are left unconsumed so normal deselection still runs.
pub(super) fn cancel_active_canvas_drag_on_escape(ui: &mut egui::Ui, enabled: bool, state: &mut CanvasViewEguiState) -> bool {
    if !enabled
        || !has_active_canvas_drag(state)
        || state.editing_textbox.is_some()
        || state.inline_text_session.is_some()
        || ui.ctx().egui_wants_keyboard_input()
    {
        return false;
    }
    let current_mods = ui.input(|i| i.modifiers);
    let esc = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape)
        || crate::egui_shell::ui_kit::consume_key_if(ui, true, current_mods, egui::Key::Escape);
    if !esc {
        return false;
    }
    state.layout_drag = None;
    state.image_gesture = None;
    state.dragging_user_guide = None;
    state.direct_label_drag = None;
    state.active_snap_guides.clear();
    state.last_snap_readout = None;
    state.annotation_drag_preview = None;
    ui.ctx().request_repaint();
    true
}

/// Return `true` when mid-drag `Ctrl`/`Cmd` temporarily suppresses snapping (`#6`).
///
/// Holding `Ctrl`/`Cmd` *before* starting the drag does not suppress snapping; only pressing it
/// after the drag begins temporarily bypasses snapping.
#[must_use]
pub(super) const fn snap_suppressed_by_command(cmd_held_now: bool, cmd_held_at_start: bool) -> bool {
    cmd_held_now && !cmd_held_at_start
}

pub(super) fn command_modifier_held(ui: &egui::Ui) -> bool {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                egui::Event::PointerButton { modifiers, .. } => Some(modifiers.command),
                egui::Event::ModifiersChanged(m) => Some(m.command),
                _ => None,
            })
            .unwrap_or(i.modifiers.command)
    })
}

pub(super) fn alt_modifier_held(ui: &egui::Ui) -> bool {
    ui.input(|i| {
        i.events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                egui::Event::PointerButton { modifiers, .. } => Some(modifiers.alt),
                egui::Event::ModifiersChanged(m) => Some(m.alt),
                _ => None,
            })
            .unwrap_or(i.modifiers.alt)
    })
}

pub(super) fn bbox_handles_for_screen_rect(r: Rect) -> &'static [BboxHandle] {
    if r.width() >= 24.0 && r.height() >= 24.0 { &BboxHandle::ALL } else { &BboxHandle::CORNERS }
}

pub(super) fn line_bounds_doc(start_pt: (f64, f64), end_pt: (f64, f64)) -> DocRectPt {
    let min_x = start_pt.0.min(end_pt.0);
    let min_y = start_pt.1.min(end_pt.1);
    let max_x = start_pt.0.max(end_pt.0);
    let max_y = start_pt.1.max(end_pt.1);
    DocRectPt::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

pub(super) fn scene_tuple_to_screen(paper_rect: Rect, sx: f32, sy: f32, pt: (f64, f64)) -> Pos2 {
    pos2(paper_rect.left() + (pt.0 as f32) * sx, paper_rect.top() + (pt.1 as f32) * sy)
}

pub(super) fn active_gesture_line_pts(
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

pub(super) fn paint_line_or_arrow_preview(painter: &egui::Painter, p0: Pos2, p1: Pos2, arrowhead: bool, stroke: Stroke) {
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

pub(super) fn active_gesture_rotation(state: &CanvasViewEguiState, sheet_id: &SheetId, is_layout: bool, target_idx: usize, fallback: f64) -> f64 {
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

pub(super) fn paint_canvas_grid_overlay(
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

//! Canvas viewport state types, focused-pane zoom helpers, and overlay coordinate/grid utilities.

use curvebook_chart::PointPt;
use curvebook_doc::{RectPt as DocRectPt, SheetId};
use curvebook_math::SafeClamp;
use curvebook_tools::bbox::{BboxCursor, BboxHandle};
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
        params.insert(String::from("bounds_pt"), json!([scene_anchor[0].max(4.0), scene_anchor[1].max(4.0), 180.0, 90.0]));
        intents.push_engine("edit.pasteResultTable", serde_json::Value::Object(params));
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

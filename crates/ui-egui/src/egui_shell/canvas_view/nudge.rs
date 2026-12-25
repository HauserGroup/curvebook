//! Arrow-key nudging (`1 pt` / `Shift+Arrow` `10 pt`, debounced single undo) and `Alt+Drag`
//! duplicate-in-place commit helpers for `LayoutSheet` panels and `GraphSheet` annotations.

use curvebook_chart::ChartScene;
use curvebook_doc::{GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet, ProjectDocument, RectPt as DocRectPt, SheetId};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{PendingUiIntents, UiIntent};

use super::CanvasViewEguiState;
use super::a11y_spatial;
use super::embedded_objects::{EmbeddedAnnKind, commit_graph_line_update};
use super::layout_hud::{layout_item_bounds_doc, round_tenth_pt, set_layout_item_bounds_doc};
use super::state::{
    CanvasOverlayCtx, ImageTransformGestureState, LayoutPanelDragState, focused_pane_sheet_and_slot, has_active_canvas_drag, line_bounds_doc,
    soft_clamp_line_to_scene, soft_clamp_rect_to_scene,
};

/// Pause after the last arrow-key press before committing accumulated nudges as one undo step.
pub(super) const NUDGE_COMMIT_DEBOUNCE_SEC: f64 = 0.35;

/// Target of a buffered arrow-key nudge session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasNudgeTarget {
    LayoutPanel { sheet_id: SheetId, panel_index: usize },
    GraphAnnotation { sheet_id: SheetId, ann_index: usize },
}

impl CanvasNudgeTarget {
    #[must_use]
    pub fn sheet_id(&self) -> &SheetId {
        match self {
            Self::LayoutPanel { sheet_id, .. } | Self::GraphAnnotation { sheet_id, .. } => sheet_id,
        }
    }
}

/// Buffered live arrow-key nudge state awaiting debounce expiry or explicit flush.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasNudgeState {
    pub target: CanvasNudgeTarget,
    pub initial_bounds_pt: DocRectPt,
    pub initial_line_pts: Option<[(f64, f64); 2]>,
    pub accum_dx_pt: f64,
    pub accum_dy_pt: f64,
    pub last_key_time_sec: f64,
}

impl CanvasNudgeState {
    #[must_use]
    pub fn current_bounds_pt(&self) -> DocRectPt {
        DocRectPt::new(
            round_tenth_pt(self.initial_bounds_pt.x + self.accum_dx_pt),
            round_tenth_pt(self.initial_bounds_pt.y + self.accum_dy_pt),
            self.initial_bounds_pt.width,
            self.initial_bounds_pt.height,
        )
    }

    #[must_use]
    pub fn current_line_pts(&self) -> Option<[(f64, f64); 2]> {
        self.initial_line_pts.map(|[s, e]| {
            [
                (round_tenth_pt(s.0 + self.accum_dx_pt), round_tenth_pt(s.1 + self.accum_dy_pt)),
                (round_tenth_pt(e.0 + self.accum_dx_pt), round_tenth_pt(e.1 + self.accum_dy_pt)),
            ]
        })
    }
}

/// Apply any active buffered nudge preview to a layout panel's bounds.
#[must_use]
pub(super) fn active_nudge_layout_bounds(state: &CanvasViewEguiState, sheet_id: &SheetId, idx: usize, fallback: DocRectPt) -> DocRectPt {
    if let Some(n) = &state.active_nudge
        && matches!(&n.target, CanvasNudgeTarget::LayoutPanel { sheet_id: sid, panel_index } if sid == sheet_id && *panel_index == idx)
    {
        n.current_bounds_pt()
    } else {
        fallback
    }
}

/// Apply any active buffered nudge preview to a graph annotation's bounds.
#[must_use]
pub(super) fn active_nudge_graph_bounds(state: &CanvasViewEguiState, sheet_id: &SheetId, idx: usize, fallback: DocRectPt) -> DocRectPt {
    if let Some(n) = &state.active_nudge
        && matches!(&n.target, CanvasNudgeTarget::GraphAnnotation { sheet_id: sid, ann_index } if sid == sheet_id && *ann_index == idx)
    {
        n.current_bounds_pt()
    } else {
        fallback
    }
}

/// Apply any active buffered nudge preview to a graph line annotation's endpoints.
#[must_use]
pub(super) fn active_nudge_graph_line_pts(
    state: &CanvasViewEguiState,
    sheet_id: &SheetId,
    idx: usize,
    fallback_start: (f64, f64),
    fallback_end: (f64, f64),
) -> ((f64, f64), (f64, f64)) {
    if let Some(n) = &state.active_nudge
        && matches!(&n.target, CanvasNudgeTarget::GraphAnnotation { sheet_id: sid, ann_index } if sid == sheet_id && *ann_index == idx)
        && let Some([s, e]) = n.current_line_pts()
    {
        (s, e)
    } else {
        (fallback_start, fallback_end)
    }
}

/// Flush any buffered nudge immediately if the active sheet changed.
pub(super) fn flush_nudge_if_sheet_changed(app: &UiApp, target_sheet_id: &SheetId, state: &mut CanvasViewEguiState, intents: &mut PendingUiIntents) {
    if state.active_nudge.as_ref().is_some_and(|n| n.target.sheet_id() != target_sheet_id) {
        flush_pending_nudge(app, state, intents);
    }
}

/// Commit any buffered arrow-key nudge as a single undoable engine command and clear `state.active_nudge`.
///
/// The command goes ahead of everything already queued this frame: the nudge happened first, and it
/// was measured against the document as it was before those intents.
pub(crate) fn flush_pending_nudge(app: &UiApp, state: &mut CanvasViewEguiState, intents: &mut PendingUiIntents) {
    if state.active_nudge.is_none() {
        return;
    }
    let mut commit = PendingUiIntents::default();
    commit_pending_nudge(app, state, &mut commit);
    for intent in commit.intents().iter().rev() {
        if let UiIntent::EngineCommand { command_id, params } = intent {
            intents.prepend_engine(command_id.clone(), params.clone());
        }
    }
}

/// Take the engine commands that commit the arrow-key nudges pending in either canvas pane.
pub(crate) fn take_pending_nudge_commands(app: &mut UiApp) -> Vec<(String, serde_json::Value)> {
    let mut commit = PendingUiIntents::default();
    if app.egui_views.canvas_view.active_nudge.is_some() {
        let mut view = std::mem::take(&mut app.egui_views.canvas_view);
        commit_pending_nudge(app, &mut view, &mut commit);
        app.egui_views.canvas_view = view;
    }
    if app.egui_views.center_stage.secondary_canvas_view.active_nudge.is_some() {
        let mut view = std::mem::take(&mut app.egui_views.center_stage.secondary_canvas_view);
        commit_pending_nudge(app, &mut view, &mut commit);
        app.egui_views.center_stage.secondary_canvas_view = view;
    }
    commit
        .intents()
        .iter()
        .filter_map(|intent| match intent {
            UiIntent::EngineCommand { command_id, params } => Some((command_id.clone(), params.clone())),
            _ => None,
        })
        .collect()
}

fn commit_pending_nudge(app: &UiApp, state: &mut CanvasViewEguiState, intents: &mut PendingUiIntents) {
    let Some(nudge) = state.active_nudge.take() else {
        return;
    };
    if nudge.accum_dx_pt.abs() <= 1e-9 && nudge.accum_dy_pt.abs() <= 1e-9 {
        return;
    }
    let doc = app.document();
    match &nudge.target {
        CanvasNudgeTarget::LayoutPanel { sheet_id, panel_index } => {
            let Some(ls) = doc.layout_sheet(sheet_id) else { return };
            let mut updated_items = ls.spec.items.clone();
            let Some(item) = updated_items.get_mut(*panel_index) else { return };
            // Another object may have taken this index since the key press.
            if layout_item_bounds_doc(item) != nudge.initial_bounds_pt {
                return;
            }
            let next_bounds = nudge.current_bounds_pt();
            set_layout_item_bounds_doc(item, next_bounds);
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
            a11y_spatial::announce_layout_panel(&mut state.live_announcements, doc, &app.locale, ls, *panel_index, |loc, obj| {
                a11y_spatial::format_canvas_moved(loc, obj, next_bounds.x, next_bounds.y)
            });
        }
        CanvasNudgeTarget::GraphAnnotation { sheet_id, ann_index } => {
            let Some(gs) = doc.graph_sheet(sheet_id) else { return };
            let Some(ann) = gs.spec.annotations.get(*ann_index) else { return };
            if graph_ann_geometry(ann) != (nudge.initial_bounds_pt, nudge.initial_line_pts) {
                return;
            }
            if let Some([s, e]) = nudge.current_line_pts() {
                commit_graph_line_update(gs, *ann_index, s, e, intents);
                state.live_announcements.push_polite(
                    "canvas",
                    a11y_spatial::format_canvas_updated(&app.locale, "Line or Arrow"),
                    Some(format!("canvas.graph_ann.{ann_index}")),
                );
            } else {
                let kind = graph_ann_kind(ann);
                let next_bounds = nudge.current_bounds_pt();
                commit_graph_embedded_move(gs, *ann_index, kind, next_bounds, intents);
                let msg = a11y_spatial::format_canvas_moved(&app.locale, kind.label(), next_bounds.x, next_bounds.y);
                state.live_announcements.push_polite("canvas", msg, Some(format!("canvas.graph_ann.{ann_index}")));
            }
        }
    }
}

fn graph_ann_geometry(ann: &GraphAnnotation) -> (DocRectPt, Option<[(f64, f64); 2]>) {
    match ann {
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => (line_bounds_doc(*start_pt, *end_pt), Some([*start_pt, *end_pt])),
        GraphAnnotation::EmbeddedResultTable { bounds_pt, .. }
        | GraphAnnotation::EmbeddedImage { bounds_pt, .. }
        | GraphAnnotation::TextBox { bounds_pt, .. }
        | GraphAnnotation::Shape { bounds_pt, .. }
        | GraphAnnotation::ModelEquation { bounds_pt, .. } => (*bounds_pt, None),
    }
}

const fn graph_ann_kind(ann: &GraphAnnotation) -> EmbeddedAnnKind {
    match ann {
        GraphAnnotation::EmbeddedImage { .. } => EmbeddedAnnKind::Image,
        GraphAnnotation::EmbeddedResultTable { .. } => EmbeddedAnnKind::ResultTable,
        GraphAnnotation::TextBox { .. } => EmbeddedAnnKind::TextBox,
        GraphAnnotation::Shape { .. } => EmbeddedAnnKind::Shape,
        GraphAnnotation::LineOrArrow { .. } => EmbeddedAnnKind::LineOrArrow,
        GraphAnnotation::ModelEquation { .. } => EmbeddedAnnKind::ModelEquation,
    }
}

const ARROW_KEYS: [(egui::Key, f64, f64); 4] =
    [(egui::Key::ArrowLeft, -1.0, 0.0), (egui::Key::ArrowRight, 1.0, 0.0), (egui::Key::ArrowUp, 0.0, -1.0), (egui::Key::ArrowDown, 0.0, 1.0)];

/// Consume an arrow-key press (unmodified `1 pt` or `Shift+Arrow` `10 pt`) when no modal/text input
/// is active (Pitfall #21).
fn consume_arrow_nudge_delta(ui: &mut egui::Ui, enabled: bool) -> Option<(f64, f64)> {
    if !enabled {
        return None;
    }
    for (key, ux, uy) in ARROW_KEYS {
        if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::SHIFT, key) {
            return Some((ux * 10.0, uy * 10.0));
        }
        if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, key) {
            return Some((ux, uy));
        }
    }
    None
}

fn can_accept_canvas_nudge(ui: &egui::Ui, enabled: bool, pane_focused: bool, app: &UiApp, state: &CanvasViewEguiState) -> bool {
    enabled
        && pane_focused
        && app.active_modal_kind().is_none()
        && !ui.ctx().egui_wants_keyboard_input()
        && state.editing_textbox.is_none()
        && state.inline_text_session.is_none()
        && state.editing_user_guide.is_none()
        && state.layout_context_menu.is_none()
        && state.graph_context_menu.is_none()
        && !has_active_canvas_drag(state)
}

fn check_nudge_flush_triggers(
    ui: &egui::Ui,
    app: &UiApp,
    expected_target: Option<&CanvasNudgeTarget>,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    let Some(nudge) = state.active_nudge.as_ref() else {
        return;
    };
    let now = ui.input(|i| i.time);
    let pointer_pressed = ui.input(|i| i.pointer.any_pressed());
    let target_mismatch = expected_target != Some(&nudge.target);
    // The system's first key repeat can take longer than the pause, so a held key keeps the nudge open.
    let arrow_held = ui.input(|i| ARROW_KEYS.iter().any(|(key, ..)| i.key_down(*key)));
    let expired = !arrow_held && now.is_finite() && (now - nudge.last_key_time_sec) >= NUDGE_COMMIT_DEBOUNCE_SEC;
    if target_mismatch || pointer_pressed || expired || has_active_canvas_drag(state) || app.active_modal_kind().is_some() {
        flush_pending_nudge(app, state, intents);
    } else {
        let remaining = (NUDGE_COMMIT_DEBOUNCE_SEC - (now - nudge.last_key_time_sec)).max(0.05);
        let delay = std::time::Duration::try_from_secs_f64(remaining).unwrap_or(std::time::Duration::from_millis(16));
        ui.ctx().request_repaint_after(delay);
    }
}

/// Handle arrow-key nudging for the selected panel on a `LayoutSheet`.
pub(super) fn handle_layout_arrow_nudge(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    pane_focused: bool,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    let expected = state
        .selected_panel_index
        .filter(|&idx| idx < ls.spec.items.len())
        .map(|panel_index| CanvasNudgeTarget::LayoutPanel { sheet_id: ls.id.clone(), panel_index });
    check_nudge_flush_triggers(ui, ov.app, expected.as_ref(), state, intents);

    if !can_accept_canvas_nudge(ui, ov.enabled, pane_focused, ov.app, state) {
        return;
    }
    let Some(target) = expected else { return };
    let CanvasNudgeTarget::LayoutPanel { panel_index, .. } = target else { return };
    let Some((dx, dy)) = consume_arrow_nudge_delta(ui, true) else { return };
    let Some(item) = ls.spec.items.get(panel_index) else { return };

    let now = ui.input(|i| i.time);
    let page = ls.spec.page_size_pt();
    let base_bounds = layout_item_bounds_doc(item);
    let entry = state.active_nudge.get_or_insert_with(|| CanvasNudgeState {
        target: CanvasNudgeTarget::LayoutPanel { sheet_id: ls.id.clone(), panel_index },
        initial_bounds_pt: base_bounds,
        initial_line_pts: None,
        accum_dx_pt: 0.0,
        accum_dy_pt: 0.0,
        last_key_time_sec: now,
    });
    let cand = DocRectPt::new(
        entry.initial_bounds_pt.x + entry.accum_dx_pt + dx,
        entry.initial_bounds_pt.y + entry.accum_dy_pt + dy,
        entry.initial_bounds_pt.width,
        entry.initial_bounds_pt.height,
    );
    let clamped = soft_clamp_rect_to_scene(cand, page.width, page.height);
    entry.accum_dx_pt = round_tenth_pt(clamped.x - entry.initial_bounds_pt.x);
    entry.accum_dy_pt = round_tenth_pt(clamped.y - entry.initial_bounds_pt.y);
    entry.last_key_time_sec = now;
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(350));
}

/// Handle arrow-key nudging for the selected annotation on a `GraphSheet`.
pub(super) fn handle_graph_arrow_nudge(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    scene: &ChartScene,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    let (_, focused_is_secondary) = focused_pane_sheet_and_slot(ov.app);
    let pane_focused =
        ov.app.nav.active_pane == crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid && ov.is_secondary_split == focused_is_secondary;
    let expected = state
        .selected_graph_annotation
        .filter(|&idx| idx < gs.spec.annotations.len())
        .map(|ann_index| CanvasNudgeTarget::GraphAnnotation { sheet_id: gs.id.clone(), ann_index });
    check_nudge_flush_triggers(ui, ov.app, expected.as_ref(), state, intents);

    if !can_accept_canvas_nudge(ui, ov.enabled, pane_focused, ov.app, state) {
        return;
    }
    let Some(target) = expected else { return };
    let CanvasNudgeTarget::GraphAnnotation { ann_index, .. } = target else { return };
    let Some((dx, dy)) = consume_arrow_nudge_delta(ui, true) else { return };
    let Some(ann) = gs.spec.annotations.get(ann_index) else { return };

    let now = ui.input(|i| i.time);
    let (base_bounds, init_line) = graph_ann_geometry(ann);
    let entry = state.active_nudge.get_or_insert_with(|| CanvasNudgeState {
        target: CanvasNudgeTarget::GraphAnnotation { sheet_id: gs.id.clone(), ann_index },
        initial_bounds_pt: base_bounds,
        initial_line_pts: init_line,
        accum_dx_pt: 0.0,
        accum_dy_pt: 0.0,
        last_key_time_sec: now,
    });
    if let Some([s, e]) = entry.initial_line_pts {
        let (cs, _) = soft_clamp_line_to_scene(
            (s.0 + entry.accum_dx_pt + dx, s.1 + entry.accum_dy_pt + dy),
            (e.0 + entry.accum_dx_pt + dx, e.1 + entry.accum_dy_pt + dy),
            scene.width_pt,
            scene.height_pt,
        );
        entry.accum_dx_pt = round_tenth_pt(cs.0 - s.0);
        entry.accum_dy_pt = round_tenth_pt(cs.1 - s.1);
    } else {
        let cand = DocRectPt::new(
            entry.initial_bounds_pt.x + entry.accum_dx_pt + dx,
            entry.initial_bounds_pt.y + entry.accum_dy_pt + dy,
            entry.initial_bounds_pt.width,
            entry.initial_bounds_pt.height,
        );
        let clamped = soft_clamp_rect_to_scene(cand, scene.width_pt, scene.height_pt);
        entry.accum_dx_pt = round_tenth_pt(clamped.x - entry.initial_bounds_pt.x);
        entry.accum_dy_pt = round_tenth_pt(clamped.y - entry.initial_bounds_pt.y);
    }
    entry.last_key_time_sec = now;
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(350));
}

/// Clone a `LayoutItem` with a unique `-copy` ID placed at `bounds`.
#[must_use]
pub(super) fn clone_layout_item_at(item: &LayoutItem, bounds: DocRectPt, existing: &[LayoutItem]) -> LayoutItem {
    let mut cloned = item.clone();
    let base_id = item.id();
    let mut candidate_id = format!("{base_id}-copy");
    let mut suffix = 2usize;
    while existing.iter().any(|it| it.id() == candidate_id) {
        candidate_id = format!("{base_id}-copy-{suffix}");
        suffix += 1;
    }
    match &mut cloned {
        LayoutItem::LiveGraph { id, bounds_pt, .. }
        | LayoutItem::LiveTable { id, bounds_pt, .. }
        | LayoutItem::TextCallout { id, bounds_pt, .. }
        | LayoutItem::EmbeddedImage { id, bounds_pt, .. } => {
            *id = candidate_id;
            *bounds_pt = bounds;
        }
    }
    cloned
}

/// Commit a finished `LayoutPanelDragState` move: either duplicate-in-place (`Alt+Drag`) leaving the
/// original untouched and selecting the new copy, or move the original item.
pub(super) fn commit_layout_move_or_duplicate(
    ls: &LayoutSheet,
    idx: usize,
    drag: LayoutPanelDragState,
    doc: &ProjectDocument,
    locale: &str,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    if drag.current_bounds_pt == drag.initial_bounds_pt {
        return;
    }
    let mut updated_items = ls.spec.items.clone();
    if drag.duplicate_on_commit {
        let Some(orig) = ls.spec.items.get(idx) else { return };
        let cloned = clone_layout_item_at(orig, drag.current_bounds_pt, &updated_items);
        let new_idx = updated_items.len();
        updated_items.push(cloned);
        state.selected_panel_index = Some(new_idx);
        intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
        let b = drag.current_bounds_pt;
        a11y_spatial::announce_layout_panel(&mut state.live_announcements, doc, locale, ls, idx, |loc, obj| {
            a11y_spatial::format_canvas_duplicated(loc, obj, b.x, b.y)
        });
    } else if let Some(target_item) = updated_items.get_mut(idx) {
        set_layout_item_bounds_doc(target_item, drag.current_bounds_pt);
        intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
        let b = drag.current_bounds_pt;
        a11y_spatial::announce_layout_panel(&mut state.live_announcements, doc, locale, ls, idx, |loc, obj| {
            a11y_spatial::format_canvas_moved(loc, obj, b.x, b.y)
        });
    }
}

pub(super) fn commit_graph_embedded_move(gs: &GraphSheet, ann_idx: usize, kind: EmbeddedAnnKind, bounds: DocRectPt, intents: &mut PendingUiIntents) {
    commit_graph_embedded_bounds(gs, ann_idx, kind, bounds, false, intents);
}

pub(super) fn commit_graph_embedded_bounds(
    gs: &GraphSheet,
    ann_idx: usize,
    kind: EmbeddedAnnKind,
    bounds: DocRectPt,
    is_resize: bool,
    intents: &mut PendingUiIntents,
) {
    if kind == EmbeddedAnnKind::Image {
        intents.push_engine(
            "graph.updateImage",
            json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx, "bounds_pt": [bounds.x, bounds.y, bounds.width, bounds.height] }),
        );
        return;
    }
    let mut updated = gs.spec.annotations.clone();
    let changed = match updated.get_mut(ann_idx) {
        Some(GraphAnnotation::EmbeddedResultTable { bounds_pt, .. } | GraphAnnotation::Shape { bounds_pt, .. }) => {
            *bounds_pt = bounds;
            true
        }
        // Preserve point-anchored auto-size `(0, 0)` on pure moves while storing explicit width/height on resize (`CB-1841`).
        Some(GraphAnnotation::TextBox { bounds_pt, .. }) => {
            if is_resize || bounds_pt.width > 0.0 || bounds_pt.height > 0.0 {
                *bounds_pt = bounds;
            } else {
                (bounds_pt.x, bounds_pt.y) = (bounds.x, bounds.y);
            }
            true
        }
        Some(GraphAnnotation::ModelEquation { bounds_pt, .. }) => {
            (bounds_pt.x, bounds_pt.y) = (bounds.x, bounds.y);
            true
        }
        _ => false,
    };
    if changed {
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
    }
}

/// Forward a middle-mouse drag over a layout panel into canvas panning (`CB-1845`).
pub(super) fn forward_panel_middle_drag_pan(resp: &egui::Response, secondary: bool, intents: &mut PendingUiIntents) {
    if resp.dragged_by(egui::PointerButton::Middle) {
        let delta = resp.drag_delta();
        if delta != egui::Vec2::ZERO {
            intents.push(UiIntent::CanvasPanDelta { secondary, delta_x: delta.x, delta_y: delta.y });
        }
    }
}

/// Finalize an active layout move or resize drag when the primary pointer was released while the
/// panel or resize handle was clipped out of view (`CB-1842`).
pub(super) fn finalize_clipped_layout_drag_if_released(
    ui: &egui::Ui,
    ls: &LayoutSheet,
    doc: &ProjectDocument,
    locale: &str,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    if ui.input(|i| i.pointer.primary_down()) {
        return;
    }
    if !state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id) {
        return;
    }
    let Some(drag) = state.layout_drag.take() else {
        return;
    };
    let idx = drag.item_index;
    if drag.resize_handle.is_none() {
        commit_layout_move_or_duplicate(ls, idx, drag, doc, locale, state, intents);
    } else if drag.current_bounds_pt != drag.initial_bounds_pt {
        let mut updated_items = ls.spec.items.clone();
        if let Some(target_item) = updated_items.get_mut(idx) {
            set_layout_item_bounds_doc(target_item, drag.current_bounds_pt);
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
            let b = drag.current_bounds_pt;
            a11y_spatial::announce_layout_panel(&mut state.live_announcements, doc, locale, ls, idx, |loc, obj| {
                a11y_spatial::format_canvas_resized(loc, obj, b.width, b.height)
            });
        }
    }
    state.active_snap_guides.clear();
    state.last_snap_readout = None;
}

/// Clone a `GraphAnnotation` placed at `bounds` (or `line_pts` for `LineOrArrow`).
#[must_use]
pub(super) fn clone_graph_annotation_at(ann: &GraphAnnotation, bounds: DocRectPt, line_pts: Option<[(f64, f64); 2]>) -> GraphAnnotation {
    let mut cloned = ann.clone();
    match &mut cloned {
        GraphAnnotation::EmbeddedResultTable { bounds_pt, .. }
        | GraphAnnotation::EmbeddedImage { bounds_pt, .. }
        | GraphAnnotation::Shape { bounds_pt, .. } => {
            *bounds_pt = bounds;
        }
        GraphAnnotation::TextBox { bounds_pt, .. } => {
            if bounds_pt.width > 0.0 || bounds_pt.height > 0.0 {
                *bounds_pt = bounds;
            } else {
                (bounds_pt.x, bounds_pt.y) = (bounds.x, bounds.y);
            }
        }
        GraphAnnotation::ModelEquation { bounds_pt, .. } => {
            bounds_pt.x = bounds.x;
            bounds_pt.y = bounds.y;
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => {
            if let Some([s, e]) = line_pts {
                *start_pt = s;
                *end_pt = e;
            }
        }
    }
    cloned
}

/// Commit a finished `ImageTransformGestureState` move on a `GraphSheet`: either duplicate-in-place
/// (`Alt+Drag`) leaving the original untouched and selecting the new copy, or move the original.
pub(super) fn commit_graph_move_or_duplicate(
    gs: &GraphSheet,
    ann_idx: usize,
    kind: EmbeddedAnnKind,
    g: ImageTransformGestureState,
    locale: &str,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    let wid = Some(format!("canvas.graph_ann.{ann_idx}"));
    let moved_line = g.initial_line_pts.zip(g.current_line_pts).is_some_and(|([is, ie], [cs, ce])| cs != is || ce != ie);
    let moved_rect = g.current_bounds_pt != g.initial_bounds_pt;
    if !moved_line && !moved_rect {
        return;
    }
    if g.duplicate_on_commit {
        let Some(orig) = gs.spec.annotations.get(ann_idx) else { return };
        let mut updated = gs.spec.annotations.clone();
        let cloned = clone_graph_annotation_at(orig, g.current_bounds_pt, g.current_line_pts);
        let new_idx = updated.len();
        updated.push(cloned);
        state.selected_graph_annotation = Some(new_idx);
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
        let msg = a11y_spatial::format_canvas_duplicated(locale, kind.label(), g.current_bounds_pt.x, g.current_bounds_pt.y);
        state.live_announcements.push_polite("canvas", msg, Some(format!("canvas.graph_ann.{new_idx}")));
    } else if kind == EmbeddedAnnKind::LineOrArrow {
        if let Some([cur_s, cur_e]) = g.current_line_pts {
            commit_graph_line_update(gs, ann_idx, cur_s, cur_e, intents);
            state.live_announcements.push_polite("canvas", a11y_spatial::format_canvas_updated(locale, kind.label()), wid);
        }
    } else {
        commit_graph_embedded_move(gs, ann_idx, kind, g.current_bounds_pt, intents);
        let msg = a11y_spatial::format_canvas_moved(locale, kind.label(), g.current_bounds_pt.x, g.current_bounds_pt.y);
        state.live_announcements.push_polite("canvas", msg, wid);
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{GraphAnnotation, LayoutItem, RectPt as DocRectPt, SheetId};
    use egui::{Pos2, Rect, vec2};

    use super::*;
    use crate::egui_shell::canvas_view::{CanvasViewContext, CanvasViewEguiState, render_canvas_view_for_sheet};
    use crate::egui_shell::{FrameInspectMeta, Tokens, UiIntent};

    #[test]
    fn arrow_key_nudge_steps_1pt_and_10pt_and_commits_single_debounced_undo() {
        let ctx = egui::Context::default();
        let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
        let mut app = UiApp::new();
        let ls_id = app.execute_command("layout.create", json!({ "title": "Nudge Layout" })).expect("layout.create").payload["sheet_id"]
            .as_str()
            .map(SheetId::from)
            .expect("ls id");
        let init = DocRectPt::new(40.0, 50.0, 100.0, 80.0);
        app.execute_command(
            "layout.setSpec",
            json!({ "sheet_id": ls_id.as_str(), "spec": { "items": [
                LayoutItem::TextCallout { id: "p1".into(), markdown: "P1".into(), bounds_pt: init, font_size_pt: 11.0 }
            ] } }),
        )
        .expect("setSpec");

        let mut state = CanvasViewEguiState {
            synchronous_raster: true,
            active_viewport_sheet: Some(ls_id.clone()),
            selected_panel_index: Some(0),
            ..CanvasViewEguiState::default()
        };
        let run = |time: f64, enabled: bool, events: Vec<egui::Event>, st: &mut CanvasViewEguiState| {
            let mut intents = PendingUiIntents::default();
            let mut meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    time: Some(time),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_canvas_view_for_sheet(
                        ui,
                        &app,
                        Some(&ls_id),
                        st,
                        CanvasViewContext {
                            tokens: &tokens,
                            enabled,
                            pane_focused: true,
                            is_secondary_split: false,
                            preserve_inline_text_session: false,
                        },
                        &mut meta,
                        &mut intents,
                    );
                },
            );
            out.textures_delta.clear();
            intents
        };
        let key_ev =
            |key: egui::Key, modifiers: egui::Modifiers| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }];
        let release = |keys: [egui::Key; 2]| {
            keys.map(|key| egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE }).to_vec()
        };

        // Modal / disabled gate (Pitfall #21): ArrowRight while disabled must not nudge.
        let i0 = run(1.0, false, key_ev(egui::Key::ArrowRight, egui::Modifiers::NONE), &mut state);
        assert!(state.active_nudge.is_none());
        assert!(i0.is_empty());

        // ArrowRight (1 pt) then Shift+ArrowDown (10 pt) within 100 ms -> buffered, zero commits yet.
        let i1 = run(1.0, true, key_ev(egui::Key::ArrowRight, egui::Modifiers::NONE), &mut state);
        let i2 = run(1.1, true, key_ev(egui::Key::ArrowDown, egui::Modifiers::SHIFT), &mut state);
        assert!(i1.is_empty() && i2.is_empty(), "rapid nudges must debounce before committing");
        let n = state.active_nudge.as_ref().expect("buffered nudge");
        assert!((n.accum_dx_pt - 1.0).abs() < 1e-9);
        assert!((n.accum_dy_pt - 10.0).abs() < 1e-9);

        // The first key repeat can take longer than the pause: a key still held keeps the nudge open.
        let held = run(1.6, true, Vec::new(), &mut state);
        assert!(held.is_empty() && state.has_pending_nudge(), "a held arrow key must not commit");

        // Released after the pause -> commits exactly ONE `layout.setSpec` intent with combined (+1, +10).
        let i3 = run(1.7, true, release([egui::Key::ArrowRight, egui::Key::ArrowDown]), &mut state);
        assert!(state.active_nudge.is_none(), "debounce expiry must clear active_nudge");
        assert_eq!(i3.len(), 1, "expected exactly one debounced commit intent");
        match &i3.intents()[0] {
            UiIntent::EngineCommand { command_id, params } => {
                assert_eq!(command_id, "layout.setSpec");
                let items: Vec<LayoutItem> = serde_json::from_value(params["spec"]["items"].clone()).expect("items");
                let b = layout_item_bounds_doc(&items[0]);
                assert!((b.x - 41.0).abs() < 1e-9);
                assert!((b.y - 60.0).abs() < 1e-9);
            }
            other => panic!("expected EngineCommand, got {other:?}"),
        }
    }

    fn app_with_two_text_boxes() -> (UiApp, SheetId) {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "d", "title": "D", "kind": "column", "rows": 2, "cols": 1 })).expect("data");
        app.execute_command("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "title": "G" })).expect("graph");
        app.execute_command(
            "graph.setSpec",
            json!({ "sheet_id": "g", "spec": { "annotations": [
                GraphAnnotation::TextBox { bounds_pt: DocRectPt::new(20.0, 20.0, 60.0, 20.0), markdown: "First".into(), bordered: true },
                GraphAnnotation::TextBox { bounds_pt: DocRectPt::new(20.0, 90.0, 60.0, 20.0), markdown: "Second".into(), bordered: true },
            ] } }),
        )
        .expect("annotations");
        (app, SheetId::from("g"))
    }

    fn nudge_of(app: &UiApp, sheet_id: &SheetId, ann_index: usize, dx: f64) -> CanvasNudgeState {
        let (initial_bounds_pt, initial_line_pts) =
            graph_ann_geometry(&app.document().graph_sheet(sheet_id).expect("graph").spec.annotations[ann_index]);
        CanvasNudgeState {
            target: CanvasNudgeTarget::GraphAnnotation { sheet_id: sheet_id.clone(), ann_index },
            initial_bounds_pt,
            initial_line_pts,
            accum_dx_pt: dx,
            accum_dy_pt: 0.0,
            last_key_time_sec: 0.0,
        }
    }

    fn text_box_xs(app: &UiApp, sheet_id: &SheetId) -> Vec<(String, f64)> {
        let gs = app.document().graph_sheet(sheet_id).expect("graph");
        gs.spec
            .annotations
            .iter()
            .filter_map(|a| match a {
                GraphAnnotation::TextBox { bounds_pt, markdown, .. } => Some((markdown.clone(), bounds_pt.x)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn deleting_an_object_never_moves_the_one_that_takes_its_place() {
        let (mut app, sheet) = app_with_two_text_boxes();

        // The nudged object is deleted: its nudge goes with it.
        app.egui_views.canvas_view.active_nudge = Some(nudge_of(&app, &sheet, 0, 5.0));
        let mut remove = PendingUiIntents::default();
        remove.push(UiIntent::RemoveGraphAnnotation { sheet_id: sheet.clone(), removed_idx: 0 });
        let _ = remove.commit_if_settled(&mut app, false).expect("remove");
        assert!(app.egui_views.canvas_view.active_nudge.is_none());
        assert_eq!(text_box_xs(&app, &sheet), vec![(String::from("Second"), 20.0)]);

        // The object under the index changed behind the nudge's back: nothing is moved.
        let stale = CanvasNudgeState { initial_bounds_pt: DocRectPt::new(20.0, 20.0, 60.0, 20.0), ..nudge_of(&app, &sheet, 0, 5.0) };
        app.egui_views.canvas_view.active_nudge = Some(stale);
        assert!(take_pending_nudge_commands(&mut app).is_empty());
        assert!(!app.egui_views.canvas_view.has_pending_nudge());
    }

    #[test]
    fn undo_after_a_nudge_takes_back_the_nudge_and_not_the_edit_before_it() {
        let (mut app, sheet) = app_with_two_text_boxes();
        let start = text_box_xs(&app, &sheet);
        let mut view = CanvasViewEguiState { active_nudge: Some(nudge_of(&app, &sheet, 1, 5.0)), ..CanvasViewEguiState::default() };
        let mut intents = PendingUiIntents::default();
        intents.push_engine("edit.undo", json!({}));
        flush_pending_nudge(&app, &mut view, &mut intents);

        let ids: Vec<&str> = intents
            .intents()
            .iter()
            .map(|i| match i {
                UiIntent::EngineCommand { command_id, .. } => command_id.as_str(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(ids, vec!["graph.setSpec", "edit.undo"], "the nudge happened first");
        let _ = intents.commit_if_settled(&mut app, false).expect("apply");
        assert_eq!(text_box_xs(&app, &sheet), start);
    }

    #[test]
    fn saving_or_closing_commits_a_waiting_nudge() {
        let (mut app, sheet) = app_with_two_text_boxes();
        app.egui_views.canvas_view.active_nudge = Some(nudge_of(&app, &sheet, 1, 5.0));
        assert!(app.egui_views.has_pending_edit(app.document()));
        for (id, params) in app.take_pending_nudge_commands() {
            app.execute_command(&id, params).expect("nudge commits");
        }
        assert_eq!(text_box_xs(&app, &sheet), vec![(String::from("First"), 20.0), (String::from("Second"), 25.0)]);
        assert!(!app.egui_views.has_pending_edit(app.document()));
    }

    #[test]
    fn alt_drag_duplicate_preserves_original_and_selects_new_copy() {
        let mut app = UiApp::new();
        let ls_id = app.execute_command("layout.create", json!({ "title": "Dup Layout" })).expect("layout.create").payload["sheet_id"]
            .as_str()
            .map(SheetId::from)
            .expect("ls id");
        let orig_b = DocRectPt::new(20.0, 30.0, 100.0, 60.0);
        let dest_b = DocRectPt::new(160.0, 30.0, 100.0, 60.0);
        app.execute_command(
            "layout.setSpec",
            json!({ "sheet_id": ls_id.as_str(), "spec": { "items": [
                LayoutItem::TextCallout { id: "panel-a".into(), markdown: "A".into(), bounds_pt: orig_b, font_size_pt: 11.0 }
            ] } }),
        )
        .expect("setSpec");

        let ls = app.document().layout_sheet(&ls_id).expect("ls");
        let mut state = CanvasViewEguiState { selected_panel_index: Some(0), ..CanvasViewEguiState::default() };
        let mut intents = PendingUiIntents::default();
        commit_layout_move_or_duplicate(
            ls,
            0,
            LayoutPanelDragState {
                sheet_id: ls_id.clone(),
                item_index: 0,
                start_scene_pt: [40.0, 40.0],
                initial_bounds_pt: orig_b,
                current_bounds_pt: dest_b,
                resize_handle: None,
                cmd_held_at_start: false,
                duplicate_on_commit: true,
            },
            app.document(),
            &app.locale,
            &mut state,
            &mut intents,
        );
        assert_eq!(state.selected_panel_index, Some(1), "Alt+Drag duplicate must select the new copy");
        assert_eq!(intents.len(), 1);
        match &intents.intents()[0] {
            UiIntent::EngineCommand { command_id, params } => {
                assert_eq!(command_id, "layout.setSpec");
                let items: Vec<LayoutItem> = serde_json::from_value(params["spec"]["items"].clone()).expect("items");
                assert_eq!(items.len(), 2, "original must remain alongside duplicate");
                assert!((layout_item_bounds_doc(&items[0]).x - 20.0).abs() < 1e-9);
                assert!((layout_item_bounds_doc(&items[1]).x - 160.0).abs() < 1e-9);
                assert_eq!(items[1].id(), "panel-a-copy");
            }
            other => panic!("expected EngineCommand, got {other:?}"),
        }

        // Graph annotation duplicate-in-place leaves original untouched and selects new copy.
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-dup", "title": "D", "kind": "column", "rows": 2, "cols": 1 }))
            .expect("createData");
        app.execute_command("graph.create", json!({ "sheet_id": "g-dup", "data_sheet_id": "ds-dup", "title": "G" })).expect("graph.create");
        let gs_id = SheetId::from("g-dup");
        app.execute_command(
            "graph.setSpec",
            json!({ "sheet_id": "g-dup", "spec": { "annotations": [
                GraphAnnotation::TextBox { bounds_pt: orig_b, markdown: "Note".into(), bordered: true }
            ] } }),
        )
        .expect("graph.setSpec");
        let gs = app.document().graph_sheet(&gs_id).expect("gs");
        let mut g_state = CanvasViewEguiState { selected_graph_annotation: Some(0), ..CanvasViewEguiState::default() };
        let mut g_intents = PendingUiIntents::default();
        commit_graph_move_or_duplicate(
            gs,
            0,
            EmbeddedAnnKind::TextBox,
            ImageTransformGestureState {
                sheet_id: gs_id,
                is_layout: false,
                target_index: 0,
                kind: super::super::state::ImageGestureKind::Move,
                start_scene_pt: [40.0, 40.0],
                start_screen_pt: [80.0, 80.0],
                initial_bounds_pt: orig_b,
                current_bounds_pt: dest_b,
                initial_rotation_deg: 0.0,
                current_rotation_deg: 0.0,
                initial_lock_aspect: true,
                shift_unlocked: false,
                cmd_held_at_start: false,
                duplicate_on_commit: true,
                initial_line_pts: None,
                current_line_pts: None,
            },
            &app.locale,
            &mut g_state,
            &mut g_intents,
        );
        assert_eq!(g_state.selected_graph_annotation, Some(1));
        assert_eq!(g_intents.len(), 1);
    }

    #[test]
    fn clipped_layout_drag_finalizes_on_release_and_middle_drag_pans_not_moves_cb1842_cb1845() {
        let mut app = UiApp::new();
        let ls_id = app.execute_command("layout.create", json!({ "title": "Clip Layout" })).expect("layout").payload["sheet_id"]
            .as_str()
            .map(SheetId::from)
            .expect("ls id");
        let orig_b = DocRectPt::new(20.0, 20.0, 100.0, 60.0);
        let moved_b = DocRectPt::new(220.0, 120.0, 100.0, 60.0);
        app.execute_command(
            "layout.setSpec",
            json!({ "sheet_id": ls_id.as_str(), "spec": { "items": [
                LayoutItem::TextCallout { id: "p-clip".into(), markdown: "P".into(), bounds_pt: orig_b, font_size_pt: 11.0 }
            ] } }),
        )
        .expect("setSpec");

        let ls = app.document().layout_sheet(&ls_id).expect("ls");
        let mut state = CanvasViewEguiState {
            layout_drag: Some(LayoutPanelDragState {
                sheet_id: ls_id.clone(),
                item_index: 0,
                start_scene_pt: [40.0, 40.0],
                initial_bounds_pt: orig_b,
                current_bounds_pt: moved_b,
                resize_handle: None,
                cmd_held_at_start: false,
                duplicate_on_commit: false,
            }),
            ..CanvasViewEguiState::default()
        };
        let ctx = egui::Context::default();
        let mut intents = PendingUiIntents::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            finalize_clipped_layout_drag_if_released(ui, ls, app.document(), &app.locale, &mut state, &mut intents);
        });
        out.textures_delta.clear();
        assert!(state.layout_drag.is_none(), "released clipped layout drag must clear state.layout_drag");
        assert_eq!(intents.len(), 1, "released clipped layout drag must commit layout.setSpec");

        // CB-1845: middle-mouse dragging over a layout panel must NOT start a panel drag.
        let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
        let mut view_state = CanvasViewEguiState { synchronous_raster: true, active_viewport_sheet: Some(ls_id.clone()), ..Default::default() };
        let run_mid = |ev: Vec<egui::Event>, st: &mut CanvasViewEguiState| {
            let mut its = PendingUiIntents::default();
            let mut meta = FrameInspectMeta::default();
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    events: ev,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_canvas_view_for_sheet(
                        ui,
                        &app,
                        Some(&ls_id),
                        st,
                        CanvasViewContext {
                            tokens: &tokens,
                            enabled: true,
                            pane_focused: true,
                            is_secondary_split: false,
                            preserve_inline_text_session: false,
                        },
                        &mut meta,
                        &mut its,
                    );
                },
            );
            o.textures_delta.clear();
            its
        };
        let _ = run_mid(Vec::new(), &mut view_state);
        let paper = view_state.last_paper_rect_pt.expect("paper rect");
        let panel_pos = Pos2::new(paper.left() + 40.0, paper.top() + 30.0);
        let _ = run_mid(
            vec![
                egui::Event::PointerMoved(panel_pos),
                egui::Event::PointerButton { pos: panel_pos, button: egui::PointerButton::Middle, pressed: true, modifiers: egui::Modifiers::NONE },
            ],
            &mut view_state,
        );
        let mid_intents = run_mid(vec![egui::Event::PointerMoved(panel_pos + vec2(30.0, 20.0))], &mut view_state);
        assert!(view_state.layout_drag.is_none(), "middle-button drag over a panel must not start layout_drag");
        assert!(
            !mid_intents.intents().iter().any(|it| matches!(it, UiIntent::EngineCommand { command_id, .. } if command_id == "layout.setSpec")),
            "middle-button drag must not move layout panel"
        );
    }

    #[test]
    fn layout_plot_origin_snap_respects_align_plot_origins_flag_cb1843() {
        let mut app = UiApp::new();
        app.canvas_dialogs.canvas.snap_to_grid = false;
        let ls_id = app.execute_command("layout.create", json!({ "title": "Align" })).expect("layout").payload["sheet_id"]
            .as_str()
            .map(SheetId::from)
            .expect("ls id");
        app.execute_command(
            "layout.setSpec",
            json!({ "sheet_id": ls_id.as_str(), "spec": { "align_plot_origins": false, "items": [
                LayoutItem::TextCallout { id: "a".into(), markdown: "A".into(), bounds_pt: DocRectPt::new(40.0, 40.0, 120.0, 80.0), font_size_pt: 11.0 },
                LayoutItem::TextCallout { id: "b".into(), markdown: "B".into(), bounds_pt: DocRectPt::new(40.0, 160.0, 120.0, 80.0), font_size_pt: 11.0 }
            ] } }),
        )
        .expect("setSpec");
        let ls = app.document().layout_sheet(&ls_id).expect("ls");
        let plot_origins = vec![(0usize, curvebook_chart::PointPt::new(30.0, 20.0)), (1usize, curvebook_chart::PointPt::new(15.0, 20.0))];
        let cand = curvebook_chart::RectPt::new(54.0, 160.0, 120.0, 80.0);
        let (snapped, guides) = super::super::layout_hud::snap_panel_with_tenth_precision(&app, ls, 1, cand, &plot_origins, &[]);
        assert!(
            !guides.iter().any(|g| g.source == curvebook_tools::SnapSource::PlotOrigin),
            "align_plot_origins=false must suppress PlotOrigin snap guides"
        );
        assert!((snapped.x - 54.0).abs() < 1e-9, "panel must not snap to plot origin when disabled");
    }
}

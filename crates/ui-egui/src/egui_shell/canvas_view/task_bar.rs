//! Contextual floating task bar anchored near the selected layout panel or graph annotation,
//! with viewport-clamped non-overlapping placement and per-sheet remembered drag offset.

use curvebook_chart::ChartScene;
use curvebook_chart::equation_box::resolve_model_equation_hit_bounds;
use curvebook_doc::{GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet, RectPt as DocRectPt, SheetId};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde_json::json;

use crate::egui_shell::ui_kit::{ButtonRole, egui_button};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;

use super::CanvasViewEguiState;
use super::layout_hud::layout_item_bounds_doc;
use super::state::{
    CanvasOverlayCtx, active_gesture_bounds, doc_rect_to_screen, hard_clamp_line_to_scene, hard_clamp_rect_to_scene, line_bounds_doc,
};

const BAR_GAP_PX: f32 = 10.0;
const BAR_MARGIN_PX: f32 = 6.0;
const BAR_HEIGHT_PX: f32 = 30.0;
const BAR_PAD_X_PX: f32 = 6.0;

/// Remembered drag offset and pin state for the contextual floating task bar.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TaskBarPlace {
    pub offset_px: [f32; 2],
    pub pinned: bool,
}

/// A [`TaskBarPlace`] scoped by `(sheet_id, is_layout)` so an unpinned drag offset on one
/// sheet does not displace the bar on another sheet, while a pinned bar holds everywhere.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyedPlace {
    pub place: TaskBarPlace,
    pub key: Option<(SheetId, bool)>,
}

impl KeyedPlace {
    /// Return the active [`TaskBarPlace`] for `key`.
    #[must_use]
    pub fn for_key(&self, sheet_id: &SheetId, is_layout: bool) -> TaskBarPlace {
        if self.place.pinned || self.key.as_ref().is_some_and(|(sid, lay)| sid == sheet_id && *lay == is_layout) {
            self.place
        } else {
            TaskBarPlace::default()
        }
    }

    /// Record `place` for `(sheet_id, is_layout)`.
    pub fn set(&mut self, sheet_id: SheetId, is_layout: bool, place: TaskBarPlace) {
        self.place = place;
        self.key = Some((sheet_id, is_layout));
    }
}

/// Compute a viewport-clamped, non-overlapping screen rectangle for a floating task bar of
/// `bar_size` anchored to `anchor` inside `viewport`, shifted by user `offset`.
///
/// Prefers sitting below `anchor` with a [`BAR_GAP_PX`] gap; flips above `anchor` if sitting
/// below would clip against the bottom of `viewport` and overlap `anchor`. Always clamps
/// strictly inside `viewport` (inset by [`BAR_MARGIN_PX`] when space allows).
#[must_use]
pub(crate) fn compute_task_bar_rect(anchor: Rect, bar_size: Vec2, viewport: Rect, offset: Vec2) -> Rect {
    let inset_x = BAR_MARGIN_PX.min((viewport.width() * 0.25).max(0.0));
    let inset_y = BAR_MARGIN_PX.min((viewport.height() * 0.25).max(0.0));
    let safe = viewport.shrink2(vec2(inset_x, inset_y));
    let w = bar_size.x.max(1.0).min(safe.width().max(1.0));
    let h = bar_size.y.max(1.0).min(safe.height().max(1.0));

    let max_x = (safe.right() - w).max(safe.left());
    let max_y = (safe.bottom() - h).max(safe.top());

    let ideal_x = (anchor.center().x - w * 0.5 + offset.x).clamp_or_lo(safe.left(), max_x);
    let below_y = anchor.bottom() + BAR_GAP_PX + offset.y;
    let above_y = anchor.top() - BAR_GAP_PX - h + offset.y;

    let chosen_y = if below_y + h <= safe.bottom() {
        below_y.clamp_or_lo(safe.top(), max_y)
    } else if above_y >= safe.top() {
        above_y.clamp_or_lo(safe.top(), max_y)
    } else {
        let clamped_below = below_y.clamp_or_lo(safe.top(), max_y);
        let clamped_above = above_y.clamp_or_lo(safe.top(), max_y);
        let below_rect = Rect::from_min_size(pos2(ideal_x, clamped_below), vec2(w, h));
        let above_rect = Rect::from_min_size(pos2(ideal_x, clamped_above), vec2(w, h));
        if rect_overlap_area(above_rect, anchor) < rect_overlap_area(below_rect, anchor) { clamped_above } else { clamped_below }
    };

    Rect::from_min_size(pos2(ideal_x, chosen_y), vec2(w, h))
}

fn rect_overlap_area(a: Rect, b: Rect) -> f32 {
    let inter = a.intersect(b);
    if inter.is_positive() { inter.width() * inter.height() } else { 0.0 }
}

#[derive(Clone)]
struct BarAction {
    slug: &'static str,
    label: &'static str,
    tooltip: &'static str,
    toggled: bool,
    enabled: bool,
    action: TaskBarActionKind,
}

#[derive(Clone)]
enum TaskBarActionKind {
    Engine(&'static str, serde_json::Value),
    RemoveGraphAnnotation { sheet_id: SheetId, removed_idx: usize },
}

/// Render the contextual floating task bar for the selected layout panel (when one is selected
/// and no drag or inline text edit is in progress).
pub(super) fn render_layout_task_bar(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !ov.enabled || state.layout_drag.is_some() || state.image_gesture.is_some() || state.editing_textbox.is_some() {
        return;
    }
    let Some(sel_idx) = state.selected_panel_index else {
        return;
    };
    let Some(item) = ls.spec.items.get(sel_idx) else {
        return;
    };
    let bounds = active_gesture_bounds(state, &ls.id, true, sel_idx, layout_item_bounds_doc(item));
    let anchor = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, bounds);
    let item_count = ls.spec.items.len();

    let mut actions = Vec::new();
    if item_count >= 2 {
        actions.push(BarAction {
            slug: "align",
            label: "Align",
            tooltip: "Align plot origins across layout panels",
            toggled: ls.spec.align_plot_origins,
            enabled: true,
            action: TaskBarActionKind::Engine("layout.alignOrigins", json!({ "sheet_id": ls.id.as_str(), "align": !ls.spec.align_plot_origins })),
        });
        actions.push(BarAction {
            slug: "forward",
            label: "Fwd",
            tooltip: "Bring panel forward",
            toggled: false,
            enabled: sel_idx + 1 < item_count,
            action: TaskBarActionKind::Engine(
                "layout.reorderPanel",
                json!({ "sheet_id": ls.id.as_str(), "panel_index": sel_idx, "action": "bring_forward" }),
            ),
        });
        actions.push(BarAction {
            slug: "backward",
            label: "Back",
            tooltip: "Send panel backward",
            toggled: false,
            enabled: sel_idx > 0,
            action: TaskBarActionKind::Engine(
                "layout.reorderPanel",
                json!({ "sheet_id": ls.id.as_str(), "panel_index": sel_idx, "action": "send_backward" }),
            ),
        });
    }
    if let LayoutItem::EmbeddedImage { lock_aspect_ratio, .. } = item {
        actions.push(BarAction {
            slug: "lock_aspect",
            label: if *lock_aspect_ratio { "Lock ✓" } else { "Lock" },
            tooltip: "Toggle aspect-ratio lock",
            toggled: *lock_aspect_ratio,
            enabled: true,
            action: TaskBarActionKind::Engine(
                "layout.updateImage",
                json!({ "sheet_id": ls.id.as_str(), "item_index": sel_idx, "lock_aspect_ratio": !*lock_aspect_ratio }),
            ),
        });
    }
    let mut dup_items = ls.spec.items.clone();
    let mut cloned = item.clone();
    let page = ls.spec.page_size_pt();
    offset_layout_item(&mut cloned, 12.0, 12.0, page.width, page.height);
    dup_items.push(cloned);
    actions.push(BarAction {
        slug: "duplicate",
        label: "Dup",
        tooltip: "Duplicate selected panel",
        toggled: false,
        enabled: true,
        action: TaskBarActionKind::Engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": dup_items } })),
    });
    actions.push(BarAction {
        slug: "delete",
        label: "Del",
        tooltip: "Delete selected panel",
        toggled: false,
        enabled: true,
        action: TaskBarActionKind::Engine("layout.removePanel", json!({ "sheet_id": ls.id.as_str(), "panel_index": sel_idx })),
    });

    render_floating_bar_shell(ui, ov, &FloatingBarSpec { sheet_id: &ls.id, is_layout: true, anchor, actions: &actions }, state, meta, intents);
}

/// Render the contextual floating task bar for the selected graph annotation (when one is
/// selected and no drag or inline text edit is in progress).
pub(super) fn render_graph_task_bar(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    scene: &ChartScene,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !ov.enabled || state.image_gesture.is_some() || state.editing_textbox.is_some() {
        return;
    }
    let Some(sel_idx) = state.selected_graph_annotation else {
        return;
    };
    let Some(ann) = gs.spec.annotations.get(sel_idx) else {
        return;
    };
    let bounds = match ann {
        GraphAnnotation::EmbeddedResultTable { bounds_pt, .. }
        | GraphAnnotation::EmbeddedImage { bounds_pt, .. }
        | GraphAnnotation::Shape { bounds_pt, .. } => *bounds_pt,
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, bordered, .. } => {
            match resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered) {
                Some(r) if r.width > 0.0 && r.height > 0.0 => DocRectPt::new(r.x, r.y, r.width, r.height),
                _ => DocRectPt::new(
                    bounds_pt.x,
                    bounds_pt.y,
                    if bounds_pt.width > 0.0 { bounds_pt.width } else { 160.0 },
                    if bounds_pt.height > 0.0 { bounds_pt.height } else { 28.0 },
                ),
            }
        }
        GraphAnnotation::TextBox { bounds_pt, .. } => {
            if bounds_pt.width > 0.0 && bounds_pt.height > 0.0 {
                *bounds_pt
            } else {
                DocRectPt::new(bounds_pt.x, bounds_pt.y, 120.0, 24.0)
            }
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => line_bounds_doc(*start_pt, *end_pt),
    };
    let anchor = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, bounds);
    let count = gs.spec.annotations.len();

    let mut actions = Vec::new();
    if count >= 2 {
        let mut fwd = gs.spec.annotations.clone();
        if sel_idx + 1 < fwd.len() {
            fwd.swap(sel_idx, sel_idx + 1);
        }
        actions.push(BarAction {
            slug: "forward",
            label: "Fwd",
            tooltip: "Bring annotation forward",
            toggled: false,
            enabled: sel_idx + 1 < count,
            action: TaskBarActionKind::Engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": fwd } })),
        });
        let mut back = gs.spec.annotations.clone();
        if sel_idx > 0 && sel_idx < back.len() {
            back.swap(sel_idx, sel_idx - 1);
        }
        actions.push(BarAction {
            slug: "backward",
            label: "Back",
            tooltip: "Send annotation backward",
            toggled: false,
            enabled: sel_idx > 0,
            action: TaskBarActionKind::Engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": back } })),
        });
    }
    if let GraphAnnotation::EmbeddedImage { lock_aspect_ratio, .. } = ann {
        actions.push(BarAction {
            slug: "lock_aspect",
            label: if *lock_aspect_ratio { "Lock ✓" } else { "Lock" },
            tooltip: "Toggle aspect-ratio lock",
            toggled: *lock_aspect_ratio,
            enabled: true,
            action: TaskBarActionKind::Engine(
                "graph.updateImage",
                json!({ "sheet_id": gs.id.as_str(), "annotation_index": sel_idx, "lock_aspect_ratio": !*lock_aspect_ratio }),
            ),
        });
    }
    let mut dup_anns = gs.spec.annotations.clone();
    let mut cloned = ann.clone();
    offset_graph_annotation(&mut cloned, 12.0, 12.0, scene.width_pt, scene.height_pt);
    dup_anns.push(cloned);
    actions.push(BarAction {
        slug: "duplicate",
        label: "Dup",
        tooltip: "Duplicate selected annotation",
        toggled: false,
        enabled: true,
        action: TaskBarActionKind::Engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": dup_anns } })),
    });
    actions.push(BarAction {
        slug: "delete",
        label: "Del",
        tooltip: "Delete selected annotation",
        toggled: false,
        enabled: true,
        action: TaskBarActionKind::RemoveGraphAnnotation { sheet_id: gs.id.clone(), removed_idx: sel_idx },
    });

    render_floating_bar_shell(ui, ov, &FloatingBarSpec { sheet_id: &gs.id, is_layout: false, anchor, actions: &actions }, state, meta, intents);
}

struct FloatingBarSpec<'a> {
    sheet_id: &'a SheetId,
    is_layout: bool,
    anchor: Rect,
    actions: &'a [BarAction],
}

fn render_floating_bar_shell(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    spec: &FloatingBarSpec<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FloatingBarSpec { sheet_id, is_layout, anchor, actions } = *spec;
    if actions.is_empty() || ov.mat_rect.width() < 120.0 || ov.mat_rect.height() < 64.0 {
        return;
    }
    let max_bar_w = (ov.mat_rect.width() - BAR_MARGIN_PX * 2.0).max(80.0);
    let est_w = 24.0 + (actions.len() as f32) * 52.0 + BAR_PAD_X_PX * 2.0;
    let wrapped = est_w > max_bar_w;
    let rows = if wrapped { (est_w / max_bar_w).ceil().clamp_or_lo(2.0, 3.0) } else { 1.0 };
    let bar_h = (rows * BAR_HEIGHT_PX).min((ov.mat_rect.height() - BAR_MARGIN_PX * 2.0).max(BAR_HEIGHT_PX));
    let bar_size = vec2(est_w.min(max_bar_w), bar_h);
    let place = state.task_bar_place.for_key(sheet_id, is_layout);
    let bar_rect = compute_task_bar_rect(anchor, bar_size, ov.mat_rect, vec2(place.offset_px[0], place.offset_px[1]));
    let tokens: &Tokens = ov.tokens;

    let painter = ui.painter().with_clip_rect(ov.mat_rect);
    painter.rect_filled(bar_rect, CornerRadius::same(tokens.metrics.radius_md), tokens.surface_bg);
    painter.rect_stroke(
        bar_rect,
        CornerRadius::same(tokens.metrics.radius_md),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border),
        StrokeKind::Inside,
    );

    let inner = bar_rect.shrink2(vec2(BAR_PAD_X_PX, 3.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(bar_rect.intersect(ov.mat_rect));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 3.0);

            let grip_size = vec2(12.0, (BAR_HEIGHT_PX - 6.0).max(16.0));
            let (grip_rect, grip_resp) = ui.allocate_exact_size(grip_size, Sense::drag());
            let grip_resp = grip_resp.on_hover_cursor(egui::CursorIcon::Grab);
            let grip_resp = crate::egui_shell::ui_kit::show_tooltip(
                &grip_resp,
                tokens,
                crate::egui_shell::ui_kit::TooltipSpec::new(crate::i18n::tr(tokens.locale, "canvas.task_bar.drag_tooltip")),
            );
            grip_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Move Contextual Task Bar"));
            paint_grip_dots(ui.painter(), grip_rect, tokens.text_muted);
            if grip_resp.dragged() {
                let delta = grip_resp.drag_delta();
                let next = TaskBarPlace { offset_px: [place.offset_px[0] + delta.x, place.offset_px[1] + delta.y], pinned: place.pinned };
                state.task_bar_place.set(sheet_id.clone(), is_layout, next);
            }

            for act in actions {
                let role = if act.toggled { ButtonRole::Toggle } else { ButtonRole::Secondary };
                let btn = egui_button(ui, act.label, role, act.toggled);
                let resp = ui.add_enabled(act.enabled, btn);
                let resp = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(act.tooltip));
                let wid = format!("canvas.task_bar.{}", act.slug);
                let ak_lbl = act.tooltip.to_owned();
                let act_enabled = act.enabled;
                resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, act_enabled, ak_lbl.clone()));
                meta.record_response(
                    ui,
                    &resp,
                    FrameInspectEntryInput {
                        widget_id: &wid,
                        role: "button",
                        label: act.label,
                        command_id: match &act.action {
                            TaskBarActionKind::Engine(cmd, _) => Some(*cmd),
                            TaskBarActionKind::RemoveGraphAnnotation { .. } => Some("graph.setSpec"),
                        },
                        value: Some(json!({ "toggled": act.toggled })),
                        enabled: act.enabled,
                        disabled_reason: (!act.enabled).then_some("action unavailable for current selection"),
                        z_layer: ZLayer::FloatingOverlay,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if act.enabled && resp.clicked() {
                    match &act.action {
                        TaskBarActionKind::Engine(cmd, params) => {
                            intents.push_engine(*cmd, params.clone());
                        }
                        TaskBarActionKind::RemoveGraphAnnotation { sheet_id, removed_idx } => {
                            intents.push(UiIntent::RemoveGraphAnnotation { sheet_id: sheet_id.clone(), removed_idx: *removed_idx });
                        }
                    }
                }
            }
        });
    });
}

fn paint_grip_dots(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    for dx in [-2.0_f32, 2.0] {
        for dy in [-4.0_f32, 0.0, 4.0] {
            painter.circle_filled(Pos2::new(cx + dx, cy + dy), 1.1, color);
        }
    }
}

fn offset_layout_item(item: &mut LayoutItem, dx: f64, dy: f64, page_w: f64, page_h: f64) {
    match item {
        LayoutItem::LiveGraph { id, bounds_pt, .. }
        | LayoutItem::LiveTable { id, bounds_pt, .. }
        | LayoutItem::TextCallout { id, bounds_pt, .. }
        | LayoutItem::EmbeddedImage { id, bounds_pt, .. } => {
            id.push_str("-copy");
            bounds_pt.x += dx;
            bounds_pt.y += dy;
            *bounds_pt = hard_clamp_rect_to_scene(*bounds_pt, page_w, page_h);
        }
    }
}

fn offset_graph_annotation(ann: &mut GraphAnnotation, dx: f64, dy: f64, scene_w: f64, scene_h: f64) {
    match ann {
        GraphAnnotation::EmbeddedResultTable { bounds_pt, .. }
        | GraphAnnotation::EmbeddedImage { bounds_pt, .. }
        | GraphAnnotation::TextBox { bounds_pt, .. }
        | GraphAnnotation::Shape { bounds_pt, .. }
        | GraphAnnotation::ModelEquation { bounds_pt, .. } => {
            bounds_pt.x += dx;
            bounds_pt.y += dy;
            *bounds_pt = hard_clamp_rect_to_scene(*bounds_pt, scene_w, scene_h);
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => {
            let (ns, ne) = hard_clamp_line_to_scene((start_pt.0 + dx, start_pt.1 + dy), (end_pt.0 + dx, end_pt.1 + dy), scene_w, scene_h);
            *start_pt = ns;
            *end_pt = ne;
        }
    }
}

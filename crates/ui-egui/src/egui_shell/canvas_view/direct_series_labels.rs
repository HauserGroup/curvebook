//! Direct series label drag handles on the graph canvas.

use curvebook_chart::ChartScene;
use curvebook_doc::{GraphSheet, RectPt as DocRectPt};
use egui::{CornerRadius, Id, Sense, Stroke, StrokeKind};
use serde_json::json;

use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents};
use crate::inspect::ZLayer;

use super::super::CanvasViewEguiState;
use super::super::layout_hud::round_tenth_pt;
use super::super::state::{
    CanvasOverlayCtx, DirectLabelDragState, cancel_active_canvas_drag_on_escape, doc_rect_to_screen, hard_clamp_rect_to_scene,
};

pub(super) fn render_direct_series_label_handles(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    scene: &ChartScene,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    cancel_active_canvas_drag_on_escape(ui, ov.enabled, state);
    if let Some(d) = state.direct_label_drag.as_ref()
        && (!ov.enabled || d.sheet_id != gs.id || !scene.direct_labels.iter().any(|dl| dl.series_index == d.series_index))
    {
        state.direct_label_drag = None;
    }
    if scene.direct_labels.is_empty() {
        return false;
    }

    let mut claimed = false;
    for dl in &scene.direct_labels {
        let active_drag_offset = state
            .direct_label_drag
            .as_ref()
            .filter(|d| d.sheet_id == gs.id && d.series_index == dl.series_index)
            .map(|d| [d.current_offset_pt[0] - d.initial_offset_pt[0], d.current_offset_pt[1] - d.initial_offset_pt[1]])
            .unwrap_or([0.0, 0.0]);
        let disp_bounds =
            DocRectPt::new(dl.bounds_pt.x + active_drag_offset[0], dl.bounds_pt.y + active_drag_offset[1], dl.bounds_pt.width, dl.bounds_pt.height);
        let r_screen = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_bounds);
        let r_vis = r_screen.intersect(ov.mat_rect).intersect(ui.clip_rect()).intersect(meta.viewport_rect);
        if r_vis.width() < 2.0 || r_vis.height() < 2.0 {
            continue;
        }
        let sense = if ov.enabled { Sense::click_and_drag() } else { Sense::hover() };
        let resp = ui.interact(r_vis, Id::unique(("graph_direct_label", ov.is_secondary_split, gs.id.as_str(), dl.series_index)), sense);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ov.enabled, &dl.label));
        let wid = format!("canvas.direct_label.{}", dl.series_index);
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "label",
                label: &dl.label,
                command_id: Some("graph.setDirectLabelOffset"),
                value: None,
                enabled: ov.enabled,
                disabled_reason: (!ov.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if resp.hovered() || resp.dragged() {
            ov.painter.rect_stroke(r_screen, CornerRadius::same(2), Stroke::new(1.0, ov.tokens.accent), StrokeKind::Outside);
            if ov.enabled {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        if !ov.enabled {
            continue;
        }
        if resp.clicked() || resp.dragged() {
            claimed = true;
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(r_screen.center());
            let sc = ov.screen_to_scene(ptr);
            let init_off = gs.spec.series.get(dl.series_index).and_then(|s| s.direct_label_offset_pt).map_or([0.0, 0.0], |(x, y)| [x, y]);
            state.direct_label_drag = Some(DirectLabelDragState {
                sheet_id: gs.id.clone(),
                series_index: dl.series_index,
                start_scene_pt: [sc.x, sc.y],
                initial_offset_pt: init_off,
                current_offset_pt: init_off,
            });
        }
        if (resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary))
            && let Some(d) = state.direct_label_drag.as_mut()
            && d.sheet_id == gs.id
            && d.series_index == dl.series_index
            && let Some(ptr) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()))
        {
            let sc = ov.screen_to_scene(ptr);
            let raw = DocRectPt::new(
                dl.bounds_pt.x + (sc.x - d.start_scene_pt[0]),
                dl.bounds_pt.y + (sc.y - d.start_scene_pt[1]),
                dl.bounds_pt.width,
                dl.bounds_pt.height,
            );
            let clamped = hard_clamp_rect_to_scene(raw, scene.width_pt, scene.height_pt);
            d.current_offset_pt = [
                round_tenth_pt(d.initial_offset_pt[0] + (clamped.x - dl.bounds_pt.x)),
                round_tenth_pt(d.initial_offset_pt[1] + (clamped.y - dl.bounds_pt.y)),
            ];
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary)
            && state.direct_label_drag.as_ref().is_some_and(|d| d.sheet_id == gs.id && d.series_index == dl.series_index)
            && let Some(d) = state.direct_label_drag.take()
            && d.current_offset_pt != d.initial_offset_pt
        {
            intents.push_engine(
                "graph.setDirectLabelOffset",
                json!({
                    "sheet_id": gs.id.as_str(),
                    "series_index": d.series_index,
                    "offset_pt": d.current_offset_pt,
                }),
            );
        }
    }
    claimed
}

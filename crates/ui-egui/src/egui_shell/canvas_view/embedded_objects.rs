//! Embedded graph/layout objects: drag/resize/rotate handles, inline textbox editor, and annotation commit helpers.

#[path = "direct_series_labels.rs"]
mod direct_series_labels;

use curvebook_chart::equation_box::resolve_model_equation_hit_bounds;
use curvebook_chart::{ChartScene, PointPt, RectPt};
use curvebook_doc::{GraphAnnotation, GraphSheet, RectPt as DocRectPt, SheetId};
use curvebook_math::SafeClamp;
use curvebook_tools::bbox::{BboxCursor, BboxHandle, ResizeOptions, resize_rect_for_drag, rotate_deg_for_drag};
use curvebook_tools::guides::{SnapGuide, SnapOrientation, SnapSolveInput, SnapSource, solve_snap_guides};
use curvebook_tools::readout::GestureReadout;
use egui::{CornerRadius, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::inspect::ZLayer;

use super::CanvasViewEguiState;
use super::a11y_spatial::{self, SpatialCanvasItem};
use super::layout_hud::round_tenth_pt;
use super::spatial_hover::paint_hover_hud_card;
pub(super) use super::state::{CANVAS_HANDLE_SIZE, image_handle_rects};
use super::state::{
    CanvasOverlayCtx, ImageGestureKind, ImageTransformGestureState, InlineTextBoxEditState, active_gesture_bounds, active_gesture_line_pts,
    active_gesture_rotation, alt_modifier_held, bbox_cursor_to_egui, bbox_handle_screen_pos, bbox_handles_for_screen_rect, bbox_screen_handle_rects,
    cancel_active_canvas_drag_on_escape, clamp_point_to_scene, command_modifier_held, constrain_move_delta_45, doc_rect_to_screen,
    focused_pane_sheet_and_slot, line_bounds_doc, line_endpoint_handle_rects, paint_line_or_arrow_preview, point_to_segment_dist_sq,
    scene_tuple_to_screen, shift_modifier_held, snap_suppressed_by_command, soft_clamp_line_to_scene, soft_clamp_rect_to_scene,
};
use super::task_bar::render_graph_task_bar;
use direct_series_labels::render_direct_series_label_handles;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EmbeddedAnnKind {
    ResultTable,
    Image,
    TextBox,
    Shape,
    LineOrArrow,
    ModelEquation,
}

impl EmbeddedAnnKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Image => "Embedded Image",
            Self::ResultTable => "Embedded Result Table",
            Self::TextBox => "Text Box",
            Self::Shape => "Shape",
            Self::LineOrArrow => "Line or Arrow",
            Self::ModelEquation => "Model Equation",
        }
    }
}

fn graph_annotation_label(gs: &GraphSheet, ann_idx: usize) -> &'static str {
    match gs.spec.annotations.get(ann_idx) {
        Some(GraphAnnotation::EmbeddedImage { .. }) => "Embedded Image",
        Some(GraphAnnotation::EmbeddedResultTable { .. }) => "Embedded Result Table",
        Some(GraphAnnotation::TextBox { .. }) => "Text Box",
        Some(GraphAnnotation::Shape { .. }) => "Shape",
        Some(GraphAnnotation::LineOrArrow { .. }) => "Line or Arrow",
        Some(GraphAnnotation::ModelEquation { .. }) => "Model Equation",
        None => "Annotation",
    }
}

fn graph_annotation_embedded_bounds(
    scene: &ChartScene,
    ann: &GraphAnnotation,
    cached_eq_bounds: Option<Option<curvebook_chart::RectPt>>,
) -> Option<(DocRectPt, EmbeddedAnnKind, f64, bool)> {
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
            let resolved = cached_eq_bounds.unwrap_or_else(|| resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered));
            let rect = match resolved {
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
    RectAnn { idx: usize, bounds: DocRectPt, kind: EmbeddedAnnKind },
    Line { idx: usize, start_pt: (f64, f64), end_pt: (f64, f64) },
}

fn selected_graph_handle_target(
    gs: &GraphSheet,
    scene: &ChartScene,
    selected_idx: Option<usize>,
    editing_textbox: Option<&InlineTextBoxEditState>,
) -> Option<SelectedGraphHandleTarget> {
    let sel_idx = selected_idx?;
    let ann = gs.spec.annotations.get(sel_idx)?;
    match ann {
        GraphAnnotation::EmbeddedImage { bounds_pt, rotation_deg, lock_aspect_ratio, .. } => {
            Some(SelectedGraphHandleTarget::Image { idx: sel_idx, bounds: *bounds_pt, rot_deg: *rotation_deg, lock_aspect: *lock_aspect_ratio })
        }
        GraphAnnotation::Shape { bounds_pt, .. } => {
            Some(SelectedGraphHandleTarget::RectAnn { idx: sel_idx, bounds: *bounds_pt, kind: EmbeddedAnnKind::Shape })
        }
        GraphAnnotation::TextBox { .. } => {
            if editing_textbox.is_some_and(|e| e.sheet_id == gs.id && e.annotation_index == sel_idx) {
                return None;
            }
            let (bounds, ..) = graph_annotation_embedded_bounds(scene, ann, None)?;
            Some(SelectedGraphHandleTarget::RectAnn { idx: sel_idx, bounds, kind: EmbeddedAnnKind::TextBox })
        }
        GraphAnnotation::EmbeddedResultTable { bounds_pt, .. } => {
            Some(SelectedGraphHandleTarget::RectAnn { idx: sel_idx, bounds: *bounds_pt, kind: EmbeddedAnnKind::ResultTable })
        }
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
        SelectedGraphHandleTarget::RectAnn { idx, bounds, .. } => {
            let disp = active_gesture_bounds(state, sheet_id, false, idx, bounds);
            let sel_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp);
            bbox_screen_handle_rects(sel_r).iter().any(|hr| hr.contains(p))
        }
        SelectedGraphHandleTarget::Line { idx, start_pt, end_pt } => {
            let (disp_s, disp_e) = active_gesture_line_pts(state, sheet_id, idx, start_pt, end_pt);
            let p_s = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_s);
            let p_e = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_e);
            line_endpoint_handle_rects(p_s, p_e).iter().any(|hr| hr.contains(p))
        }
    }
}

fn collect_graph_sibling_rects(gs: &GraphSheet, scene: &ChartScene, exclude_idx: usize) -> Vec<RectPt> {
    gs.spec
        .annotations
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx != exclude_idx)
        .filter_map(|(_, ann)| graph_annotation_embedded_bounds(scene, ann, None).map(|(b, ..)| b.into()))
        .collect()
}

fn paint_graph_snap_guides(ov: &CanvasOverlayCtx<'_>, guides: &[SnapGuide]) {
    for guide in guides {
        let col = match guide.source {
            SnapSource::PlotOrigin => ov.tokens.error,
            SnapSource::EqualGap => ov.tokens.warning,
            _ => ov.tokens.accent,
        };
        match guide.orientation {
            SnapOrientation::Vertical => {
                let x = ov.paper_rect.left() + (guide.position_pt as f32) * ov.sx;
                let y0 = ov.paper_rect.top() + (guide.span_start_pt as f32) * ov.sy;
                let y1 = ov.paper_rect.top() + (guide.span_end_pt as f32) * ov.sy;
                ov.painter.line_segment([pos2(x, y0), pos2(x, y1)], Stroke::new(1.25, col));
            }
            SnapOrientation::Horizontal => {
                let y = ov.paper_rect.top() + (guide.position_pt as f32) * ov.sy;
                let x0 = ov.paper_rect.left() + (guide.span_start_pt as f32) * ov.sx;
                let x1 = ov.paper_rect.left() + (guide.span_end_pt as f32) * ov.sx;
                ov.painter.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.25, col));
            }
        }
    }
}

struct GraphAnnDragInput<'a> {
    gs: &'a GraphSheet,
    scene: &'a ChartScene,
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
    let GraphAnnDragInput { gs, scene, ann, ann_idx, kind, init_bounds, r_vis, suppress_drag } = *input;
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
            cmd_held_at_start: command_modifier_held(ui),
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
        let raw_dx = sc.x - g.start_scene_pt[0];
        let raw_dy = sc.y - g.start_scene_pt[1];
        let (dx, dy) = if shift_modifier_held(ui) { constrain_move_delta_45(raw_dx, raw_dy) } else { (raw_dx, raw_dy) };
        if let Some([init_s, init_e]) = g.initial_line_pts {
            let (cs, ce) = soft_clamp_line_to_scene((init_s.0 + dx, init_s.1 + dy), (init_e.0 + dx, init_e.1 + dy), scene.width_pt, scene.height_pt);
            let next_s = (round_tenth_pt(cs.0), round_tenth_pt(cs.1));
            let next_e = (round_tenth_pt(ce.0), round_tenth_pt(ce.1));
            g.current_line_pts = Some([next_s, next_e]);
            g.current_bounds_pt = line_bounds_doc(next_s, next_e);
        } else {
            let raw_cand = RectPt::new(
                round_tenth_pt(g.initial_bounds_pt.x + dx),
                round_tenth_pt(g.initial_bounds_pt.y + dy),
                g.initial_bounds_pt.width,
                g.initial_bounds_pt.height,
            );
            let siblings = collect_graph_sibling_rects(gs, scene, ann_idx);
            let user_guides = state.user_guides.get(&gs.id).map_or(&[][..], Vec::as_slice);
            let snap_on = crate::egui_shell::trailing_studio::studio_snap_enabled(ui.ctx())
                && !snap_suppressed_by_command(command_modifier_held(ui), g.cmd_held_at_start);
            let snap_out = if snap_on {
                solve_snap_guides(&SnapSolveInput {
                    candidate: raw_cand,
                    page_bounds: Some(scene.plot_rect_pt),
                    page_margin_pt: None,
                    siblings: &siblings,
                    plot_origins: &[],
                    user_guides,
                    snap_to_grid: false,
                    grid_pt: ov.app.canvas_dialogs.canvas.snap_grid_pt,
                    tolerance_pt: ov.app.canvas_dialogs.canvas.snap_tolerance_pt.min(2.0),
                    resize_handle: None,
                    min_span_pt: 12.0,
                })
            } else {
                curvebook_tools::guides::SnapSolveOutput { snapped_rect: raw_cand, guides: Vec::new(), snapped_x: false, snapped_y: false }
            };
            let clamped = soft_clamp_rect_to_scene(
                DocRectPt::new(snap_out.snapped_rect.x, snap_out.snapped_rect.y, g.initial_bounds_pt.width, g.initial_bounds_pt.height),
                scene.width_pt,
                scene.height_pt,
            );
            g.current_bounds_pt = DocRectPt::new(round_tenth_pt(clamped.x), round_tenth_pt(clamped.y), clamped.width, clamped.height);
            paint_graph_snap_guides(ov, &snap_out.guides);
            let readout = GestureReadout::from_move(g.initial_bounds_pt.into(), g.current_bounds_pt.into()).format_compact();
            paint_hover_hud_card(ov.painter, ptr + vec2(12.0, -18.0), &readout, ov.tokens);
        }
    }
    let finish_move = resp.drag_stopped_by(egui::PointerButton::Primary)
        && state
            .image_gesture
            .as_ref()
            .is_some_and(|g| !g.is_layout && g.sheet_id == gs.id && g.target_index == ann_idx && g.kind == ImageGestureKind::Move);
    if finish_move && let Some(g) = state.image_gesture.take() {
        let loc = &ov.app.locale;
        let wid = Some(format!("canvas.graph_ann.{ann_idx}"));
        if kind == EmbeddedAnnKind::LineOrArrow {
            if let (Some([init_s, init_e]), Some([cur_s, cur_e])) = (g.initial_line_pts, g.current_line_pts)
                && (cur_s != init_s || cur_e != init_e)
            {
                commit_graph_line_update(gs, ann_idx, cur_s, cur_e, intents);
                state.live_announcements.push_polite("canvas", a11y_spatial::format_canvas_updated(loc, kind.label()), wid);
            }
        } else if g.current_bounds_pt != g.initial_bounds_pt {
            commit_graph_embedded_move(gs, ann_idx, kind, g.current_bounds_pt, intents);
            let msg = a11y_spatial::format_canvas_moved(loc, kind.label(), g.current_bounds_pt.x, g.current_bounds_pt.y);
            state.live_announcements.push_polite("canvas", msg, wid);
        }
    }
}

pub(super) struct GraphEmbeddedTarget<'a> {
    pub(super) gs: &'a GraphSheet,
    pub(super) scene: &'a ChartScene,
    pub(super) equation_hit_bounds: &'a [Option<curvebook_chart::RectPt>],
}
pub(super) fn render_graph_embedded_objects(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: GraphEmbeddedTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> (bool, bool) {
    let GraphEmbeddedTarget { gs, scene, equation_hit_bounds } = target;
    cancel_active_canvas_drag_on_escape(ui, ov.enabled, state);
    if let Some(sel) = state.selected_graph_annotation
        && gs.spec.annotations.get(sel).and_then(|a| graph_annotation_embedded_bounds(scene, a, equation_hit_bounds.get(sel).copied())).is_none()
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
                ImageGestureKind::Move => graph_annotation_embedded_bounds(scene, ann, equation_hit_bounds.get(g.target_index).copied()).is_some(),
                ImageGestureKind::ResizeHandle(_) => {
                    matches!(
                        ann,
                        GraphAnnotation::EmbeddedImage { .. }
                            | GraphAnnotation::Shape { .. }
                            | GraphAnnotation::TextBox { .. }
                            | GraphAnnotation::EmbeddedResultTable { .. }
                    )
                }
                ImageGestureKind::Rotate => matches!(ann, GraphAnnotation::EmbeddedImage { .. }),
                ImageGestureKind::MoveLineEndpoint { .. } => matches!(ann, GraphAnnotation::LineOrArrow { .. }),
            });
        if !compatible {
            state.image_gesture = None;
        }
    }

    let handle_target = selected_graph_handle_target(gs, scene, state.selected_graph_annotation, state.editing_textbox.as_ref());
    let ptr_pos = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let resize_or_rot_active = state.image_gesture.as_ref().is_some_and(|g| !g.is_layout && g.sheet_id == gs.id && g.kind != ImageGestureKind::Move);
    let pointer_in_handle = pointer_in_selected_graph_handle(ov, &gs.id, state, handle_target.as_ref(), ptr_pos);

    let mut candidates = Vec::with_capacity(gs.spec.annotations.len());
    let mut spatial_items = Vec::with_capacity(gs.spec.annotations.len());
    for (ann_idx, ann) in gs.spec.annotations.iter().enumerate() {
        let Some((init_bounds, kind, _, _)) = graph_annotation_embedded_bounds(scene, ann, equation_hit_bounds.get(ann_idx).copied()) else {
            continue;
        };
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
        let acc_name = a11y_spatial::graph_annotation_accessible_name(ann);
        spatial_items.push(SpatialCanvasItem {
            source_index: ann_idx,
            widget_id: format!("canvas.graph_ann.{ann_idx}"),
            label: acc_name,
            bounds_pt: RectPt::from(bounds),
        });
        candidates.push((ann_idx, ann, init_bounds, kind, bounds, line_disp, r, r_hit));
    }
    let ordered_anns = a11y_spatial::order_with_cues(&spatial_items, [scene.width_pt, scene.height_pt], &ov.app.locale);

    let z_hit_rects = collect_graph_z_hit_rects(ov, meta.viewport_rect, ui.clip_rect(), ptr_pos, &candidates);

    let mut claimed_click = false;
    let mut opened_ctx_menu = false;
    for (pos_idx, cues) in ordered_anns {
        let (ann_idx, ann, init_bounds, kind, bounds, line_disp, r, r_hit) = candidates[pos_idx];
        let is_editing_this_textbox =
            kind == EmbeddedAnnKind::TextBox && state.editing_textbox.as_ref().is_some_and(|e| e.sheet_id == gs.id && e.annotation_index == ann_idx);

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
        let has_handles = matches!(
            kind,
            EmbeddedAnnKind::Image | EmbeddedAnnKind::Shape | EmbeddedAnnKind::TextBox | EmbeddedAnnKind::ResultTable | EmbeddedAnnKind::LineOrArrow
        );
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
        let occluded_by_higher_z = !is_dragging_this && a11y_spatial::is_pointer_occluded_by_higher_z(ptr_pos, ann_idx, r_vis, &z_hit_rects);
        let sense = if occluded_by_higher_z {
            Sense::focusable_noninteractive()
        } else if line_screen.is_some() && !is_dragging_this && !ptr_near_segment {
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
        let base_lbl = kind.label();
        let ak_lbl = cues.format_accessible_label(&spatial_items[pos_idx].label);
        let ann_enabled = ov.enabled;
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ann_enabled, ak_lbl.clone()));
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
                label: base_lbl,
                command_id: None,
                value: Some(cues.merge_into_value(value_json)),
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
            let (cx, cy) = clamp_point_to_scene((sc_pt.x, sc_pt.y), scene.width_pt, scene.height_pt);
            state.selected_graph_annotation = Some(ann_idx);
            intents.push(UiIntent::OpenInspector);
            state.graph_context_menu = Some((gs.id.clone(), Some(ann_idx), anchor, [cx, cy]));
            opened_ctx_menu = true;
        }
        handle_graph_annotation_body_drag(
            ui,
            ov,
            &resp,
            &GraphAnnDragInput { gs, scene, ann, ann_idx, kind, init_bounds, r_vis, suppress_drag },
            state,
            intents,
        );
    }

    claimed_click |= render_direct_series_label_handles(ui, ov, gs, scene, state, meta, intents);

    match handle_target {
        Some(SelectedGraphHandleTarget::Image { idx, bounds, rot_deg, lock_aspect }) => {
            let siblings = collect_graph_sibling_rects(gs, scene, idx);
            render_selected_image_handles(
                ui,
                ov,
                SelectedImageTarget {
                    sheet_id: &gs.id,
                    target_idx: idx,
                    init_bounds: bounds,
                    commit: RectHandleCommit::Image { is_layout: false, init_rot_deg: rot_deg, lock_aspect },
                    snap_page_bounds: Some(scene.plot_rect_pt),
                    snap_siblings: siblings,
                },
                state,
                meta,
                intents,
            );
        }
        Some(SelectedGraphHandleTarget::RectAnn { idx, bounds, kind }) => {
            let siblings = collect_graph_sibling_rects(gs, scene, idx);
            render_selected_image_handles(
                ui,
                ov,
                SelectedImageTarget {
                    sheet_id: &gs.id,
                    target_idx: idx,
                    init_bounds: bounds,
                    commit: RectHandleCommit::GraphAnnotation { gs, kind },
                    snap_page_bounds: Some(scene.plot_rect_pt),
                    snap_siblings: siblings,
                },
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

    let distance_bounds: Vec<(usize, DocRectPt)> = candidates.iter().map(|&(idx, _, _, _, b, ..)| (idx, b)).collect();
    let _ = super::distance_guides::render_graph_distance_guides(ui, ov, scene, &distance_bounds, state);

    render_graph_task_bar(ui, ov, gs, scene, state, meta, intents);

    if pointer_in_handle || resize_or_rot_active {
        claimed_click = true;
    }

    handle_graph_annotation_keyboard_actions(ui, ov, gs, state, intents);

    (claimed_click, opened_ctx_menu)
}

type GraphAnnCandidate<'a> = (usize, &'a GraphAnnotation, DocRectPt, EmbeddedAnnKind, DocRectPt, Option<((f64, f64), (f64, f64), bool)>, Rect, Rect);

fn collect_graph_z_hit_rects(
    ov: &CanvasOverlayCtx<'_>,
    viewport_rect: Rect,
    clip_rect: Rect,
    ptr_pos: Option<Pos2>,
    candidates: &[GraphAnnCandidate<'_>],
) -> Vec<(usize, Rect)> {
    let mut z_hit_rects = Vec::with_capacity(candidates.len());
    for &(ann_idx, _, _, _, _, line_disp, _, r_hit) in candidates {
        let r_vis = r_hit.intersect(ov.mat_rect).intersect(clip_rect).intersect(viewport_rect);
        if r_vis.width() < 4.0 || r_vis.height() < 4.0 {
            continue;
        }
        let near = line_disp.is_none_or(|(s, e, _)| {
            let p0 = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, s);
            let p1 = scene_tuple_to_screen(ov.paper_rect, ov.sx, ov.sy, e);
            ptr_pos.is_some_and(|p| point_to_segment_dist_sq(p, p0, p1) <= 64.0)
        });
        if near {
            z_hit_rects.push((ann_idx, r_vis));
        }
    }
    z_hit_rects
}

fn handle_graph_annotation_keyboard_actions(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    let (_, focused_is_secondary) = focused_pane_sheet_and_slot(ov.app);
    let pane_focused =
        ov.app.nav.active_pane == crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid && ov.is_secondary_split == focused_is_secondary;
    if !(ov.enabled && pane_focused && state.editing_textbox.is_none() && !ui.ctx().egui_wants_keyboard_input()) {
        return;
    }
    if state.selected_graph_annotation.is_some() && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape) {
        state.selected_graph_annotation = None;
        a11y_spatial::surrender_focused_widget(ui);
    } else if let Some(sel_idx) = state.selected_graph_annotation
        && sel_idx < gs.spec.annotations.len()
        && (crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Delete)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Backspace))
    {
        commit_graph_remove_annotation(gs, sel_idx, &ov.app.locale, state, intents);
    }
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

pub(super) struct InlineTextBoxTarget<'a> {
    pub(super) gs: &'a GraphSheet,
    pub(super) ann_idx: usize,
    pub(super) ann_rect: Rect,
}

pub(super) struct CanvasInlineMarkdownEditorSpec<'a> {
    pub id_salt: &'static str,
    pub sheet_id: &'a SheetId,
    pub item_index: usize,
    pub target_rect: Rect,
    pub min_height: f32,
    pub widget_id: String,
    pub label: &'static str,
    pub command_id: &'static str,
}

pub(super) enum CanvasInlineMarkdownEditorOutcome {
    Inactive,
    Active { claimed: bool },
    Cancelled { claimed: bool },
    UndoUnmodified { claimed: bool },
    Committed { markdown: String, claimed: bool },
}

pub(super) fn render_canvas_inline_markdown_editor(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    spec: &CanvasInlineMarkdownEditorSpec<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
) -> CanvasInlineMarkdownEditorOutcome {
    let Some(edit) = state.editing_textbox.as_mut() else {
        return CanvasInlineMarkdownEditorOutcome::Inactive;
    };
    if edit.sheet_id != *spec.sheet_id || edit.annotation_index != spec.item_index {
        return CanvasInlineMarkdownEditorOutcome::Inactive;
    }
    let editor_id = Id::unique((spec.id_salt, ov.is_secondary_split, spec.sheet_id.as_str(), spec.item_index));
    if !ov.enabled {
        ui.memory_mut(|m| m.surrender_focus(editor_id));
        edit.needs_focus = true;
        return CanvasInlineMarkdownEditorOutcome::Inactive;
    }
    let w = spec.target_rect.width().max(120.0).min(ov.mat_rect.width().max(24.0));
    let h = spec.target_rect.height().max(spec.min_height).min(ov.mat_rect.height().max(20.0));
    let x = spec.target_rect.left().clamp_or_lo(ov.mat_rect.left(), (ov.mat_rect.right() - w).max(ov.mat_rect.left()));
    let y = spec.target_rect.top().clamp_or_lo(ov.mat_rect.top(), (ov.mat_rect.bottom() - h).max(ov.mat_rect.top()));
    let edit_rect = Rect::from_min_size(pos2(x, y), vec2(w, h)).intersect(ov.mat_rect);
    if !edit_rect.is_positive() {
        state.editing_textbox = None;
        return CanvasInlineMarkdownEditorOutcome::Inactive;
    }

    ov.painter.rect_filled(edit_rect, CornerRadius::same(2), ov.tokens.input_bg);
    ov.painter.rect_stroke(edit_rect, CornerRadius::same(2), Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);

    let was_just_opened = edit.needs_focus;
    let undo_unmodified = !was_just_opened
        && edit.draft_markdown == edit.original_markdown
        && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::COMMAND, egui::Key::Z);
    let escape_pressed = !was_just_opened && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape);
    // Consume unmodified Enter before TextEdit::multiline processes it so Enter commits while
    // Shift+Enter inserts a newline without flattening existing multiline markdown.
    let enter_pressed = !was_just_opened && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Enter);

    let pad_x = ov.tokens.metrics.space_xs;
    let inner = edit_rect.shrink2(vec2(pad_x, pad_x * 0.5));
    let edit_resp = ui
        .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            ui.add_sized(
                inner.size(),
                crate::egui_shell::ui_kit::multiline_text_edit(&mut edit.draft_markdown)
                    .id(editor_id)
                    .frame(egui::Frame::NONE)
                    .clip_text(true)
                    .text_color(ov.tokens.text_primary)
                    .desired_width(inner.width().max(12.0)),
            )
        })
        .inner;

    let label = spec.label;
    edit_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, label));
    meta.record_response(
        ui,
        &edit_resp,
        FrameInspectEntryInput {
            widget_id: &spec.widget_id,
            role: "textbox",
            label: spec.label,
            command_id: Some(spec.command_id),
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

    if undo_unmodified {
        ui.memory_mut(|m| m.surrender_focus(editor_id));
        state.editing_textbox = None;
        ui.ctx().request_repaint();
        CanvasInlineMarkdownEditorOutcome::UndoUnmodified { claimed }
    } else if escape_pressed {
        ui.memory_mut(|m| m.surrender_focus(editor_id));
        state.editing_textbox = None;
        ui.ctx().request_repaint();
        CanvasInlineMarkdownEditorOutcome::Cancelled { claimed }
    } else if enter_pressed || (!was_just_opened && edit_resp.lost_focus()) {
        let committed = state.editing_textbox.take().filter(|f| f.draft_markdown != f.original_markdown).map(|f| f.draft_markdown);
        ui.ctx().request_repaint();
        match committed {
            Some(markdown) => CanvasInlineMarkdownEditorOutcome::Committed { markdown, claimed },
            None => CanvasInlineMarkdownEditorOutcome::Cancelled { claimed },
        }
    } else {
        CanvasInlineMarkdownEditorOutcome::Active { claimed }
    }
}

pub(super) fn render_inline_textbox_editor(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: InlineTextBoxTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let InlineTextBoxTarget { gs, ann_idx, ann_rect } = target;
    let spec = CanvasInlineMarkdownEditorSpec {
        id_salt: "graph_ann_textbox_editor",
        sheet_id: &gs.id,
        item_index: ann_idx,
        target_rect: ann_rect,
        min_height: 24.0,
        widget_id: format!("canvas.graph_ann.{ann_idx}.editor"),
        label: "Edit Text Box",
        command_id: "graph.setSpec",
    };
    match render_canvas_inline_markdown_editor(ui, ov, &spec, state, meta) {
        CanvasInlineMarkdownEditorOutcome::Inactive => false,
        CanvasInlineMarkdownEditorOutcome::Active { claimed } | CanvasInlineMarkdownEditorOutcome::Cancelled { claimed } => claimed,
        CanvasInlineMarkdownEditorOutcome::UndoUnmodified { claimed } => {
            intents.push_engine("edit.undo", json!({}));
            claimed
        }
        CanvasInlineMarkdownEditorOutcome::Committed { markdown, claimed } => {
            commit_graph_textbox_markdown(gs, ann_idx, markdown, intents);
            let msg = a11y_spatial::format_canvas_text_updated(&ov.app.locale, "Text Box");
            state.live_announcements.push_polite("canvas", msg, Some(format!("canvas.graph_ann.{ann_idx}")));
            claimed
        }
    }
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
                && let Some((_, kind, _, _)) = graph_annotation_embedded_bounds(scene, ann, None)
            {
                commit_graph_embedded_move(gs, g.target_index, kind, g.current_bounds_pt, intents);
            }
        }
        ImageGestureKind::ResizeHandle(_) => {
            if g.current_bounds_pt != g.initial_bounds_pt {
                match ann {
                    GraphAnnotation::EmbeddedImage { .. } => {
                        commit_graph_embedded_move(gs, g.target_index, EmbeddedAnnKind::Image, g.current_bounds_pt, intents);
                    }
                    GraphAnnotation::Shape { .. } => {
                        commit_graph_embedded_move(gs, g.target_index, EmbeddedAnnKind::Shape, g.current_bounds_pt, intents);
                    }
                    GraphAnnotation::TextBox { .. } => {
                        commit_graph_embedded_move(gs, g.target_index, EmbeddedAnnKind::TextBox, g.current_bounds_pt, intents);
                    }
                    GraphAnnotation::EmbeddedResultTable { .. } => {
                        commit_graph_embedded_move(gs, g.target_index, EmbeddedAnnKind::ResultTable, g.current_bounds_pt, intents);
                    }
                    _ => {}
                }
            }
        }
        ImageGestureKind::Rotate => {
            if (g.current_rotation_deg - g.initial_rotation_deg).abs() > 1e-6 && matches!(ann, GraphAnnotation::EmbeddedImage { .. }) {
                intents.push_engine(
                    "graph.updateImage",
                    json!({ "sheet_id": gs.id.as_str(), "annotation_index": g.target_index, "rotation_deg": g.current_rotation_deg }),
                );
            }
        }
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
        Some(GraphAnnotation::EmbeddedResultTable { bounds_pt, .. } | GraphAnnotation::Shape { bounds_pt, .. }) => {
            *bounds_pt = bounds;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
        }
        Some(GraphAnnotation::TextBox { bounds_pt, .. } | GraphAnnotation::ModelEquation { bounds_pt, .. }) => {
            bounds_pt.x = bounds.x;
            bounds_pt.y = bounds.y;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": updated } }));
        }
        _ => {}
    }
}

pub(super) fn commit_graph_remove_annotation(
    gs: &GraphSheet,
    ann_idx: usize,
    locale: &str,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    if ann_idx >= gs.spec.annotations.len() {
        return;
    }
    let msg = a11y_spatial::format_canvas_removed(locale, graph_annotation_label(gs, ann_idx));
    state.live_announcements.push_polite("canvas", msg, Some(format!("canvas.graph_ann.{ann_idx}")));
    intents.push(UiIntent::RemoveGraphAnnotation { sheet_id: gs.id.clone(), removed_idx: ann_idx });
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

pub(super) enum RectHandleCommit<'a> {
    Image { is_layout: bool, init_rot_deg: f64, lock_aspect: bool },
    GraphAnnotation { gs: &'a GraphSheet, kind: EmbeddedAnnKind },
}

pub(super) struct SelectedImageTarget<'a> {
    pub(super) sheet_id: &'a SheetId,
    pub(super) target_idx: usize,
    pub(super) init_bounds: DocRectPt,
    pub(super) commit: RectHandleCommit<'a>,
    pub(super) snap_page_bounds: Option<RectPt>,
    pub(super) snap_siblings: Vec<RectPt>,
}

pub(super) fn render_selected_image_handles(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: SelectedImageTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SelectedImageTarget { sheet_id, target_idx, init_bounds, commit, snap_page_bounds, snap_siblings } = target;
    if !ov.enabled {
        return;
    }
    let (is_layout, init_rot_deg, lock_aspect) = match commit {
        RectHandleCommit::Image { is_layout, init_rot_deg, lock_aspect } => (is_layout, init_rot_deg, lock_aspect),
        RectHandleCommit::GraphAnnotation { .. } => (false, 0.0, false),
    };
    let disp_bounds = active_gesture_bounds(state, sheet_id, is_layout, target_idx, init_bounds);
    let disp_rot = active_gesture_rotation(state, sheet_id, is_layout, target_idx, init_rot_deg);
    let r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, disp_bounds);
    let clip_all = ov.mat_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);

    if state.image_gesture.as_ref().is_some_and(|g| g.sheet_id == *sheet_id && g.is_layout == is_layout && g.target_index == target_idx) {
        ov.painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);
    }

    for &handle in bbox_handles_for_screen_rect(r) {
        let slug = handle.slug();
        let c_pos = bbox_handle_screen_pos(r, handle);
        let h_rect = Rect::from_center_size(c_pos, CANVAS_HANDLE_SIZE);
        let h_vis = h_rect.intersect(clip_all);
        if h_vis.width() < 4.0 || h_vis.height() < 4.0 {
            continue;
        }
        ov.painter.rect_filled(h_vis, CornerRadius::same(1), ov.tokens.paper_white);
        ov.painter.rect_stroke(h_vis, CornerRadius::same(1), Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);
        let h_resp = ui
            .interact(h_vis, Id::unique(("img_handle", ov.is_secondary_split, sheet_id.as_str(), is_layout, target_idx, slug)), Sense::drag())
            .on_hover_cursor(bbox_cursor_to_egui(handle.cursor()));
        let wid = format!("canvas.image.handle.{slug}");
        meta.record_response(
            ui,
            &h_resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: &format!("Resize Handle {}", handle.label()),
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
                kind: ImageGestureKind::ResizeHandle(handle),
                start_scene_pt: [sc.x, sc.y],
                start_screen_pt: [ptr.x, ptr.y],
                initial_bounds_pt: init_bounds,
                current_bounds_pt: init_bounds,
                initial_rotation_deg: init_rot_deg,
                current_rotation_deg: init_rot_deg,
                initial_lock_aspect: lock_aspect,
                shift_unlocked: shift_modifier_held(ui),
                cmd_held_at_start: command_modifier_held(ui),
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
            && g.kind == ImageGestureKind::ResizeHandle(handle)
        {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())) {
                let user_guides = state.user_guides.get(sheet_id).map_or(&[][..], Vec::as_slice);
                let guides = update_bbox_resize_gesture(
                    ui,
                    ov,
                    g,
                    pos,
                    handle,
                    &BboxResizeSnapContext { page_bounds: snap_page_bounds, siblings: &snap_siblings, user_guides },
                );
                if is_layout {
                    state.active_snap_guides = guides;
                } else {
                    paint_graph_snap_guides(ov, &guides);
                }
                let readout = GestureReadout::from_resize(g.current_bounds_pt.into()).format_compact();
                paint_hover_hud_card(ov.painter, pos + vec2(12.0, -18.0), &readout, ov.tokens);
            }
            if h_resp.drag_stopped_by(egui::PointerButton::Primary) {
                commit_bounds = Some((g.initial_bounds_pt, g.current_bounds_pt));
            }
        }
        if let Some((orig_b, b)) = commit_bounds {
            state.image_gesture = None;
            state.active_snap_guides.clear();
            match commit {
                RectHandleCommit::Image { is_layout, .. } => {
                    if b != orig_b {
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
                        let wid = if is_layout { format!("canvas.layout_panel.{target_idx}") } else { format!("canvas.graph_ann.{target_idx}") };
                        let msg = a11y_spatial::format_canvas_resized(&ov.app.locale, "Embedded Image", b.width, b.height);
                        state.live_announcements.push_polite("canvas", msg, Some(wid));
                    }
                }
                RectHandleCommit::GraphAnnotation { gs, kind } => {
                    if b != orig_b {
                        commit_graph_embedded_move(gs, target_idx, kind, b, intents);
                        let msg = a11y_spatial::format_canvas_resized(&ov.app.locale, kind.label(), b.width, b.height);
                        state.live_announcements.push_polite("canvas", msg, Some(format!("canvas.graph_ann.{target_idx}")));
                    }
                }
            }
        }
    }

    if matches!(commit, RectHandleCommit::GraphAnnotation { .. }) {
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
        let rot_resp = ui
            .interact(rot_vis, Id::unique(("img_rot_handle", ov.is_secondary_split, sheet_id.as_str(), is_layout, target_idx)), Sense::drag())
            .on_hover_cursor(bbox_cursor_to_egui(BboxCursor::Rotate));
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
                cmd_held_at_start: command_modifier_held(ui),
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
                let center_pt = PointPt::new(f64::from(r.center().x), f64::from(r.center().y));
                let start_pt = PointPt::new(f64::from(g.start_screen_pt[0]), f64::from(g.start_screen_pt[1]));
                let cur_pt = PointPt::new(f64::from(pos.x), f64::from(pos.y));
                let step = (shift_modifier_held(ui) && !snap_suppressed_by_command(command_modifier_held(ui), g.cmd_held_at_start)).then_some(15.0);
                let deg = rotate_deg_for_drag(center_pt, start_pt, cur_pt, g.initial_rotation_deg, step);
                g.current_rotation_deg = if step.is_some() { deg } else { round_tenth_pt(deg) };
                let readout = GestureReadout::from_rotate(g.current_rotation_deg).format_compact();
                paint_hover_hud_card(ov.painter, pos + vec2(12.0, -18.0), &readout, ov.tokens);
            }
            if rot_resp.drag_stopped_by(egui::PointerButton::Primary) {
                commit_rot = Some((g.initial_rotation_deg, g.current_rotation_deg));
            }
        }
        if let Some((orig_rot, next_rot)) = commit_rot {
            state.image_gesture = None;
            if (next_rot - orig_rot).abs() > 1e-6 {
                let cmd = if is_layout { "layout.updateImage" } else { "graph.updateImage" };
                let idx_key = if is_layout { "item_index" } else { "annotation_index" };
                intents.push_engine(cmd, json!({ "sheet_id": sheet_id.as_str(), idx_key: target_idx, "rotation_deg": next_rot }));
                let wid = if is_layout { format!("canvas.layout_panel.{target_idx}") } else { format!("canvas.graph_ann.{target_idx}") };
                let msg = a11y_spatial::format_canvas_rotated(&ov.app.locale, "Embedded Image", next_rot);
                state.live_announcements.push_polite("canvas", msg, Some(wid));
            }
        }
    }
}

pub(super) struct SelectedLineTarget<'a> {
    pub(super) gs: &'a GraphSheet,
    pub(super) target_idx: usize,
    pub(super) init_start: (f64, f64),
    pub(super) init_end: (f64, f64),
}

pub(super) fn render_selected_line_handles(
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
                cmd_held_at_start: command_modifier_held(ui),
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
                    let (sw, sh) = ov.scene_size_pt();
                    let (next_s, next_e) = if is_end {
                        let c = clamp_point_to_scene((init_e.0 + dx, init_e.1 + dy), sw, sh);
                        (init_s, (round_tenth_pt(c.0), round_tenth_pt(c.1)))
                    } else {
                        let c = clamp_point_to_scene((init_s.0 + dx, init_s.1 + dy), sw, sh);
                        ((round_tenth_pt(c.0), round_tenth_pt(c.1)), init_e)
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
                let msg = a11y_spatial::format_canvas_updated(&ov.app.locale, "Line or Arrow");
                state.live_announcements.push_polite("canvas", msg, Some(format!("canvas.graph_ann.{target_idx}")));
            }
        }
    }
}

struct BboxResizeSnapContext<'a> {
    page_bounds: Option<RectPt>,
    siblings: &'a [RectPt],
    user_guides: &'a [curvebook_tools::guides::UserGuide],
}

fn update_bbox_resize_gesture(
    ui: &egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    g: &mut ImageTransformGestureState,
    pos: Pos2,
    handle: BboxHandle,
    snap: &BboxResizeSnapContext<'_>,
) -> Vec<SnapGuide> {
    let BboxResizeSnapContext { page_bounds, siblings, user_guides } = *snap;
    let sc = ov.screen_to_scene(pos);
    let init_rect: RectPt = g.initial_bounds_pt.into();
    let dx = sc.x - g.start_scene_pt[0];
    let dy = sc.y - g.start_scene_pt[1];
    let start_handle = handle.pos(init_rect);
    let target_pt = PointPt::new(start_handle.x + dx, start_handle.y + dy);

    let shift_held = shift_modifier_held(ui);
    let from_center = alt_modifier_held(ui);
    g.shift_unlocked = shift_held;
    let proportional = if g.initial_lock_aspect { !shift_held } else { shift_held };

    let mut resized =
        resize_rect_for_drag(init_rect, handle, target_pt, ResizeOptions { proportional, from_center, min_width_pt: 12.0, min_height_pt: 12.0 });
    let mut guides = Vec::new();
    let snap_on = !proportional
        && !from_center
        && crate::egui_shell::trailing_studio::studio_snap_enabled(ui.ctx())
        && !snap_suppressed_by_command(command_modifier_held(ui), g.cmd_held_at_start);
    if snap_on {
        let out = solve_snap_guides(&SnapSolveInput {
            candidate: resized,
            page_bounds,
            page_margin_pt: None,
            siblings,
            plot_origins: &[],
            user_guides,
            snap_to_grid: false,
            grid_pt: ov.app.canvas_dialogs.canvas.snap_grid_pt,
            tolerance_pt: ov.app.canvas_dialogs.canvas.snap_tolerance_pt.max(2.0),
            resize_handle: Some(handle),
            min_span_pt: 12.0,
        });
        resized = out.snapped_rect;
        guides = out.guides;
    }

    let (sw, sh) = ov.scene_size_pt();
    let c = soft_clamp_rect_to_scene(DocRectPt::new(resized.x, resized.y, resized.width, resized.height), sw, sh);
    g.current_bounds_pt = DocRectPt::new(round_tenth_pt(c.x), round_tenth_pt(c.y), round_tenth_pt(c.width), round_tenth_pt(c.height));
    guides
}

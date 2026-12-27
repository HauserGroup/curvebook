//! Read-only `Alt`-hover redline distance guides for `LayoutSheet` panels and `GraphSheet` annotations.

use curvebook_chart::{ChartScene, PointPt, RectPt};
use curvebook_doc::{LayoutSheet, RectPt as DocRectPt};
use curvebook_math::SafeClamp;
use curvebook_tools::canvas::PhysicalUnit;
use curvebook_tools::guides::{DistanceGuide, SnapOrientation, solve_distance_guides};
use egui::{CornerRadius, FontId, Id, Pos2, Rect, Stroke, pos2, vec2};

use super::CanvasViewEguiState;
use super::state::{CanvasOverlayCtx, RulerDisplayUnit, alt_modifier_held, has_active_canvas_drag};

/// Resolve the active physical unit for distance guide labels, honoring ruler corner clicks
/// (`mm`/`in`/`pt`) and falling back to `fallback` when the ruler is displaying pixels (`px`).
#[must_use]
pub(super) fn resolve_distance_unit(ctx: &egui::Context, fallback: PhysicalUnit) -> PhysicalUnit {
    let unit_state_id = Id::unique("curvebook.canvas.ruler_display_unit");
    match ctx.data(|d| d.get_temp::<(PhysicalUnit, RulerDisplayUnit)>(unit_state_id)) {
        Some((last_base, chosen)) if last_base == fallback => match chosen {
            RulerDisplayUnit::Millimeters => PhysicalUnit::Millimeters,
            RulerDisplayUnit::Inches => PhysicalUnit::Inches,
            RulerDisplayUnit::Points => PhysicalUnit::Points,
            RulerDisplayUnit::Pixels => fallback,
        },
        _ => fallback,
    }
}

fn can_show_distance_guides(ui: &egui::Ui, ov: &CanvasOverlayCtx<'_>, state: &CanvasViewEguiState) -> bool {
    ov.enabled
        && !has_active_canvas_drag(state)
        && state.editing_textbox.is_none()
        && state.inline_text_session.is_none()
        && state.editing_user_guide.is_none()
        && state.layout_context_menu.is_none()
        && state.graph_context_menu.is_none()
        && alt_modifier_held(ui)
        && !ui.input(|i| i.pointer.primary_down())
}

fn hovered_scene_point(ui: &egui::Ui, ov: &CanvasOverlayCtx<'_>) -> Option<PointPt> {
    let ptr = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()))?;
    if !ov.mat_rect.contains(ptr) || !ui.ctx().layer_id_at(ptr).is_none_or(|top| top == ui.layer_id()) {
        return None;
    }
    Some(ov.screen_to_scene(ptr))
}

fn rect_contains_pt(r: DocRectPt, pt: PointPt) -> bool {
    pt.x >= r.x && pt.x <= r.x + r.width && pt.y >= r.y && pt.y <= r.y + r.height
}

/// Paint read-only redline distance guides on a `LayoutSheet` when a panel is selected, no drag
/// is active, and `Alt`/`Option` is held while hovering a sibling panel or empty page.
pub(super) fn render_layout_distance_guides(
    ui: &egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    panel_bounds: &[DocRectPt],
    state: &CanvasViewEguiState,
) -> usize {
    if !can_show_distance_guides(ui, ov, state) {
        return 0;
    }
    let Some(sel_idx) = state.selected_panel_index else {
        return 0;
    };
    let Some(&sel_bounds) = panel_bounds.get(sel_idx) else {
        return 0;
    };
    let Some(sc) = hovered_scene_point(ui, ov) else {
        return 0;
    };

    let page = ls.spec.page_size_pt();
    let page_rect = RectPt::new(0.0, 0.0, page.width, page.height);
    let hovered_idx = panel_bounds.iter().enumerate().rev().find_map(|(idx, &b)| rect_contains_pt(b, sc).then_some(idx));
    let target = match hovered_idx {
        Some(idx) if idx == sel_idx => return 0,
        Some(idx) => panel_bounds.get(idx).map(|&b| RectPt::from(b)),
        None if sc.x >= 0.0 && sc.x <= page.width && sc.y >= 0.0 && sc.y <= page.height => None,
        None => return 0,
    };

    let unit = resolve_distance_unit(ui.ctx(), ov.app.canvas_dialogs.ruler_unit);
    let guides = solve_distance_guides(RectPt::from(sel_bounds), target, page_rect, unit);
    paint_distance_guides(ov, &guides);
    guides.len()
}

/// Paint read-only redline distance guides on a `GraphSheet` when an annotation is selected, no
/// drag is active, and `Alt`/`Option` is held while hovering a sibling annotation or empty page.
pub(super) fn render_graph_distance_guides(
    ui: &egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    scene: &ChartScene,
    annotation_bounds: &[(usize, DocRectPt)],
    state: &CanvasViewEguiState,
) -> usize {
    if !can_show_distance_guides(ui, ov, state) {
        return 0;
    }
    let Some(sel_idx) = state.selected_graph_annotation else {
        return 0;
    };
    let Some(&(_, sel_bounds)) = annotation_bounds.iter().find(|&&(idx, _)| idx == sel_idx) else {
        return 0;
    };
    let Some(sc) = hovered_scene_point(ui, ov) else {
        return 0;
    };

    let page_rect = RectPt::new(0.0, 0.0, scene.width_pt, scene.height_pt);
    let hovered = annotation_bounds.iter().rev().find(|&&(_, b)| rect_contains_pt(b, sc)).copied();
    let target = match hovered {
        Some((idx, _)) if idx == sel_idx => return 0,
        Some((_, b)) => Some(RectPt::from(b)),
        None if sc.x >= 0.0 && sc.x <= scene.width_pt && sc.y >= 0.0 && sc.y <= scene.height_pt => None,
        None => return 0,
    };

    let unit = resolve_distance_unit(ui.ctx(), ov.app.canvas_dialogs.ruler_unit);
    let guides = solve_distance_guides(RectPt::from(sel_bounds), target, page_rect, unit);
    paint_distance_guides(ov, &guides);
    guides.len()
}

fn scene_pt_to_screen(ov: &CanvasOverlayCtx<'_>, pt: PointPt) -> Pos2 {
    pos2(ov.paper_rect.left() + (pt.x as f32) * ov.sx, ov.paper_rect.top() + (pt.y as f32) * ov.sy)
}

fn paint_dashed_segment(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, dash_len: f32, gap_len: f32) {
    let delta = b - a;
    let total = delta.length();
    if !total.is_finite() || total <= 0.5 {
        return;
    }
    let dir = delta / total;
    let step = (dash_len + gap_len).max(1.0);
    let mut dist = 0.0_f32;
    let mut guard = 0usize;
    while dist < total && guard < 256 {
        let end = (dist + dash_len).min(total);
        painter.line_segment([a + dir * dist, a + dir * end], stroke);
        dist += step;
        guard += 1;
    }
}

fn paint_distance_guides(ov: &CanvasOverlayCtx<'_>, guides: &[DistanceGuide]) {
    if guides.is_empty() {
        return;
    }
    let col = ov.tokens.error;
    let line_stroke = Stroke::new(1.25, col);
    let ext_stroke = Stroke::new(1.0, col);
    let cap_half = 3.5_f32;
    let font = FontId::monospace(ov.tokens.metrics.font_ui_small_pt);

    for guide in guides {
        let p0 = scene_pt_to_screen(ov, guide.start_pt);
        let p1 = scene_pt_to_screen(ov, guide.end_pt);
        ov.painter.line_segment([p0, p1], line_stroke);

        let cap = match guide.orientation {
            SnapOrientation::Horizontal => vec2(0.0, cap_half),
            SnapOrientation::Vertical => vec2(cap_half, 0.0),
        };
        ov.painter.line_segment([p0 - cap, p0 + cap], line_stroke);
        ov.painter.line_segment([p1 - cap, p1 + cap], line_stroke);

        if let Some([ea, eb]) = guide.extension {
            let pa = scene_pt_to_screen(ov, ea);
            let pb = scene_pt_to_screen(ov, eb);
            paint_dashed_segment(ov.painter, pa, pb, ext_stroke, 4.0, 3.0);
        }

        let galley = ov.painter.layout_no_wrap(guide.label.clone(), font.clone(), ov.tokens.on_accent);
        let pill_size = galley.size() + vec2(8.0, 3.0);
        let mid = pos2((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);
        let raw_min = mid - pill_size * 0.5;
        let max_x = (ov.mat_rect.right() - pill_size.x - 2.0).max(ov.mat_rect.left() + 2.0);
        let max_y = (ov.mat_rect.bottom() - pill_size.y - 2.0).max(ov.mat_rect.top() + 2.0);
        let clamped_min = pos2(raw_min.x.clamp_or_lo(ov.mat_rect.left() + 2.0, max_x), raw_min.y.clamp_or_lo(ov.mat_rect.top() + 2.0, max_y));
        let pill_rect = Rect::from_min_size(clamped_min, pill_size);
        ov.painter.rect_filled(pill_rect, CornerRadius::same(3), col);
        ov.painter.galley(pill_rect.min + vec2(4.0, 1.5), galley, ov.tokens.on_accent);
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{GraphAnnotation, LayoutItem, RectPt as DocRectPt, SheetId};
    use curvebook_tools::guides::{SnapGuide, SnapOrientation, SnapSource, UserGuide};
    use egui::{Pos2, Rect, pos2, vec2};

    use super::super::state::{
        ActiveUserGuideDrag, DirectLabelDragState, ImageGestureKind, ImageTransformGestureState, LayoutPanelDragState, snap_suppressed_by_command,
    };
    use super::super::{CanvasViewContext, CanvasViewEguiState, CanvasViewFrameReport, render_canvas_view_for_sheet};
    use crate::UiApp;
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};

    #[test]
    fn escape_cancels_all_four_canvas_drag_gestures_preserving_selection_and_zero_undo() {
        let ctx = egui::Context::default();
        let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
        let mut app = UiApp::new();
        let esc_event =
            || vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        let run_sheet_frame = |app: &UiApp, sid: &SheetId, state: &mut CanvasViewEguiState, events: Vec<egui::Event>| {
            let mut intents = PendingUiIntents::default();
            let mut meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_canvas_view_for_sheet(
                        ui,
                        app,
                        Some(sid),
                        state,
                        CanvasViewContext {
                            tokens: &tokens,
                            enabled: true,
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

        // 1. Layout panel drag (`layout_drag`): first Escape cancels drag + clears snap guides, preserves selection;
        // second Escape when idle deselects.
        let ls_id = app.execute_command("layout.create", serde_json::json!({ "title": "Esc Layout" })).expect("layout.create").payload["sheet_id"]
            .as_str()
            .map(SheetId::from)
            .expect("layout id");
        let init_panel = DocRectPt::new(40.0, 40.0, 120.0, 90.0);
        let _ = app
            .execute_command(
                "layout.setSpec",
                serde_json::json!({
                    "sheet_id": ls_id.as_str(),
                    "spec": { "items": [LayoutItem::TextCallout {
                        id: "c1".into(),
                        markdown: "Panel".into(),
                        bounds_pt: init_panel,
                        font_size_pt: 11.0,
                    }] }
                }),
            )
            .expect("layout.setSpec");
        let undo_before = app.session.undo_action_label().map(str::to_owned);
        let mut state = CanvasViewEguiState {
            synchronous_raster: true,
            active_viewport_sheet: Some(ls_id.clone()),
            selected_panel_index: Some(0),
            layout_drag: Some(LayoutPanelDragState {
                sheet_id: ls_id.clone(),
                item_index: 0,
                start_scene_pt: [50.0, 50.0],
                initial_bounds_pt: init_panel,
                current_bounds_pt: DocRectPt::new(100.0, 90.0, 120.0, 90.0),
                resize_handle: None,
                cmd_held_at_start: false,
                duplicate_on_commit: false,
            }),
            active_snap_guides: vec![SnapGuide {
                orientation: SnapOrientation::Vertical,
                position_pt: 100.0,
                span_start_pt: 0.0,
                span_end_pt: 300.0,
                source: SnapSource::PageEdge,
            }],
            last_snap_readout: Some("Δx +60.0 pt".into()),
            ..CanvasViewEguiState::default()
        };
        let intents = run_sheet_frame(&app, &ls_id, &mut state, esc_event());
        assert!(state.layout_drag.is_none(), "Escape must cancel layout_drag");
        assert!(state.active_snap_guides.is_empty(), "Escape must clear active_snap_guides");
        assert!(state.last_snap_readout.is_none(), "Escape must clear snap readout");
        assert_eq!(state.selected_panel_index, Some(0), "Escape mid-drag must preserve selection");
        assert!(intents.is_empty(), "cancelled drag must emit zero engine intents");
        assert_eq!(app.session.undo_action_label().map(str::to_owned), undo_before, "cancelled drag must emit zero undo step");
        // Second Escape when idle deselects the panel.
        let _ = run_sheet_frame(&app, &ls_id, &mut state, esc_event());
        assert_eq!(state.selected_panel_index, None, "second Escape when idle must deselect");

        // 2. User guide drag (`dragging_user_guide`): Escape cancels existing guide drag and preserves position.
        state.user_guides.insert(ls_id.clone(), vec![UserGuide { orientation: SnapOrientation::Vertical, pos_pt: 75.0 }]);
        state.dragging_user_guide =
            Some(ActiveUserGuideDrag { sheet_id: ls_id.clone(), orientation: SnapOrientation::Vertical, existing_index: Some(0), pos_pt: 140.0 });
        let _ = run_sheet_frame(&app, &ls_id, &mut state, esc_event());
        assert!(state.dragging_user_guide.is_none(), "Escape must cancel dragging_user_guide");
        assert_eq!(
            state.user_guides.get(&ls_id).and_then(|v| v.first()).map(|g| g.pos_pt),
            Some(75.0),
            "existing guide must stay at original position"
        );

        // 3 & 4. GraphSheet `image_gesture` and `direct_label_drag`.
        let gs_id = app.document().graph_sheets.first().map(|g| g.id.clone()).unwrap_or_else(|| {
            app.execute_command(
                "sheet.createData",
                serde_json::json!({ "sheet_id": "ds-esc", "title": "D", "kind": "column", "rows": 3, "cols": 1 }),
            )
            .expect("sheet.createData");
            app.execute_command("graph.create", serde_json::json!({ "sheet_id": "g-esc", "data_sheet_id": "ds-esc", "title": "G" }))
                .expect("graph.create");
            SheetId::from("g-esc")
        });
        let init_ann = DocRectPt::new(30.0, 30.0, 90.0, 40.0);
        let _ = app
            .execute_command(
                "graph.setSpec",
                serde_json::json!({
                    "sheet_id": gs_id.as_str(),
                    "spec": { "annotations": [GraphAnnotation::TextBox {
                        bounds_pt: init_ann,
                        markdown: "Note".into(),
                        bordered: true,
                    }] }
                }),
            )
            .expect("graph.setSpec");
        let mut g_state = CanvasViewEguiState {
            synchronous_raster: true,
            active_viewport_sheet: Some(gs_id.clone()),
            selected_graph_annotation: Some(0),
            image_gesture: Some(ImageTransformGestureState {
                sheet_id: gs_id.clone(),
                is_layout: false,
                target_index: 0,
                kind: ImageGestureKind::Move,
                start_scene_pt: [40.0, 40.0],
                start_screen_pt: [80.0, 80.0],
                initial_bounds_pt: init_ann,
                current_bounds_pt: DocRectPt::new(110.0, 80.0, 90.0, 40.0),
                initial_rotation_deg: 0.0,
                current_rotation_deg: 0.0,
                initial_lock_aspect: true,
                shift_unlocked: false,
                cmd_held_at_start: false,
                duplicate_on_commit: false,
                initial_line_pts: None,
                current_line_pts: None,
            }),
            ..CanvasViewEguiState::default()
        };
        let g_intents = run_sheet_frame(&app, &gs_id, &mut g_state, esc_event());
        assert!(g_state.image_gesture.is_none(), "Escape must cancel image_gesture");
        assert_eq!(g_state.selected_graph_annotation, Some(0), "Escape mid-drag must preserve annotation selection");
        assert!(g_intents.is_empty(), "cancelled image_gesture must emit zero engine intents");
        let _ = run_sheet_frame(&app, &gs_id, &mut g_state, esc_event());
        assert_eq!(g_state.selected_graph_annotation, None);

        // Direct label drag (`direct_label_drag`).
        g_state.direct_label_drag = Some(DirectLabelDragState {
            sheet_id: gs_id.clone(),
            series_index: 0,
            start_scene_pt: [100.0, 100.0],
            initial_offset_pt: [0.0, 0.0],
            current_offset_pt: [24.0, -12.0],
        });
        let dl_intents = run_sheet_frame(&app, &gs_id, &mut g_state, esc_event());
        assert!(g_state.direct_label_drag.is_none(), "Escape must cancel direct_label_drag");
        assert!(dl_intents.is_empty(), "cancelled direct_label_drag must emit zero engine intents");
    }

    #[test]
    fn mid_drag_command_modifier_suppresses_snap_only_when_pressed_after_start() {
        assert!(!snap_suppressed_by_command(false, false), "no Cmd -> snap remains active");
        assert!(snap_suppressed_by_command(true, false), "Cmd pressed mid-drag -> snap suppressed");
        assert!(!snap_suppressed_by_command(true, true), "Cmd already held at press -> snap not suppressed");
        assert!(!snap_suppressed_by_command(false, true), "Cmd released -> snap remains active");
    }

    #[test]
    fn shift_drag_constrains_move_delta_to_nearest_45_degree_axis() {
        use super::super::state::constrain_move_delta_45;

        // Horizontal (0° / 180°)
        assert_eq!(constrain_move_delta_45(20.0, 4.0), (20.0, 0.0));
        assert_eq!(constrain_move_delta_45(-20.0, -3.0), (-20.0, 0.0));
        // Vertical (90° / 270°)
        assert_eq!(constrain_move_delta_45(3.0, 20.0), (0.0, 20.0));
        assert_eq!(constrain_move_delta_45(-4.0, -20.0), (0.0, -20.0));
        // Diagonal (45° / 135° / 225° / 315°)
        assert_eq!(constrain_move_delta_45(12.0, 8.0), (10.0, 10.0));
        assert_eq!(constrain_move_delta_45(-12.0, 8.0), (-10.0, 10.0));
        assert_eq!(constrain_move_delta_45(-10.0, -10.0), (-10.0, -10.0));
        assert_eq!(constrain_move_delta_45(8.0, -12.0), (10.0, -10.0));
        // Degenerate / non-finite guards
        assert_eq!(constrain_move_delta_45(0.0, 0.0), (0.0, 0.0));
        assert_eq!(constrain_move_delta_45(f64::NAN, 10.0), (0.0, 0.0));
        assert_eq!(constrain_move_delta_45(10.0, f64::INFINITY), (0.0, 0.0));
    }

    #[test]
    fn shift_drag_snaps_only_along_the_constrained_axis() {
        use super::super::state::keep_snap_on_constrained_axis;
        use curvebook_chart::RectPt;
        use curvebook_tools::canvas::{SnapGuide, SnapOrientation, SnapSource};

        let raw = RectPt::new(60.0, 40.0, 100.0, 80.0);
        let snapped = RectPt::new(62.0, 43.0, 100.0, 80.0);
        let guide = |orientation| SnapGuide { orientation, position_pt: 0.0, span_start_pt: 0.0, span_end_pt: 10.0, source: SnapSource::PageEdge };
        let guides = || vec![guide(SnapOrientation::Vertical), guide(SnapOrientation::Horizontal)];

        let (r, g) = keep_snap_on_constrained_axis((20.0, 0.0), raw, snapped, guides());
        assert_eq!((r.x, r.y), (62.0, 40.0));
        assert_eq!(g.iter().map(|g| g.orientation).collect::<Vec<_>>(), vec![SnapOrientation::Vertical]);
        let (r, g) = keep_snap_on_constrained_axis((0.0, 20.0), raw, snapped, guides());
        assert_eq!((r.x, r.y), (60.0, 43.0));
        assert_eq!(g.iter().map(|g| g.orientation).collect::<Vec<_>>(), vec![SnapOrientation::Horizontal]);
        let (r, g) = keep_snap_on_constrained_axis((20.0, 20.0), raw, snapped, guides());
        assert_eq!((r.x, r.y), (60.0, 40.0));
        assert!(g.is_empty());
    }

    #[test]
    fn alt_hover_distance_guides_paint_for_sibling_and_page_and_hide_during_drag_or_self_hover() {
        let ctx = egui::Context::default();
        let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
        let mut app = UiApp::new();
        let ls_id = app.execute_command("layout.create", serde_json::json!({ "title": "Dist Layout" })).expect("layout.create").payload["sheet_id"]
            .as_str()
            .map(SheetId::from)
            .expect("layout id");
        let p0 = DocRectPt::new(40.0, 40.0, 100.0, 80.0);
        let p1 = DocRectPt::new(200.0, 40.0, 100.0, 80.0);
        let _ = app
            .execute_command(
                "layout.setSpec",
                serde_json::json!({
                    "sheet_id": ls_id.as_str(),
                    "spec": { "items": [
                        LayoutItem::TextCallout { id: "a".into(), markdown: "A".into(), bounds_pt: p0, font_size_pt: 11.0 },
                        LayoutItem::TextCallout { id: "b".into(), markdown: "B".into(), bounds_pt: p1, font_size_pt: 11.0 },
                    ] }
                }),
            )
            .expect("layout.setSpec");

        let mut state = CanvasViewEguiState { synchronous_raster: true, selected_panel_index: Some(0), ..CanvasViewEguiState::default() };
        let run = |state: &mut CanvasViewEguiState, pos: Option<Pos2>, modifiers: egui::Modifiers| {
            let mut intents = PendingUiIntents::default();
            let mut meta = FrameInspectMeta::default();
            let mut report = CanvasViewFrameReport::default();
            let mut events = vec![egui::Event::ModifiersChanged(modifiers)];
            if let Some(p) = pos {
                events.push(egui::Event::PointerMoved(p));
            }
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    report = render_canvas_view_for_sheet(
                        ui,
                        &app,
                        Some(&ls_id),
                        state,
                        CanvasViewContext {
                            tokens: &tokens,
                            enabled: true,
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
            (report, intents)
        };

        // Warm up to obtain paper_rect and scale.
        let (warm, _) = run(&mut state, None, egui::Modifiers::NONE);
        let paper = warm.paper_rect_pt.expect("paper_rect");
        let page = app.document().layout_sheet(&ls_id).expect("ls").spec.page_size_pt();
        let sx = paper.width() / (page.width as f32);
        let sy = paper.height() / (page.height as f32);
        let to_scr = |x: f64, y: f64| pos2(paper.left() + (x as f32) * sx, paper.top() + (y as f32) * sy);

        // Alt + hover sibling p1 -> emits gap guide, zero intents.
        let (sib_rep, sib_intents) = run(&mut state, Some(to_scr(240.0, 80.0)), egui::Modifiers::ALT);
        assert_eq!(sib_rep.distance_guide_count, 1, "horizontally disjoint same-Y siblings should emit 1 gap guide");
        assert!(sib_intents.is_empty(), "Alt-hover distance guides must be read-only");

        // Hover sibling without Alt -> 0 guides.
        let (no_alt, _) = run(&mut state, Some(to_scr(240.0, 80.0)), egui::Modifiers::NONE);
        assert_eq!(no_alt.distance_guide_count, 0);

        // Alt + hover selected panel p0 itself -> 0 guides.
        let (self_rep, _) = run(&mut state, Some(to_scr(80.0, 80.0)), egui::Modifiers::ALT);
        assert_eq!(self_rep.distance_guide_count, 0);

        // Alt + hover empty page area -> 4 page margin guides.
        let (page_rep, _) = run(&mut state, Some(to_scr(20.0, 200.0)), egui::Modifiers::ALT);
        assert_eq!(page_rep.distance_guide_count, 4, "selected panel strictly inside page should emit 4 margin guides");

        // Active drag hides Alt-hover distance guides.
        state.layout_drag = Some(LayoutPanelDragState {
            sheet_id: ls_id.clone(),
            item_index: 0,
            start_scene_pt: [50.0, 50.0],
            initial_bounds_pt: p0,
            current_bounds_pt: p0,
            resize_handle: None,
            cmd_held_at_start: false,
            duplicate_on_commit: false,
        });
        let (drag_rep, _) = run(&mut state, Some(to_scr(240.0, 80.0)), egui::Modifiers::ALT);
        assert_eq!(drag_rep.distance_guide_count, 0, "active drag must hide Alt-hover distance guides");
    }
}

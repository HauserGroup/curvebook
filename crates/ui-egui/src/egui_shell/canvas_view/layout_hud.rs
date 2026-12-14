//! Layout sheet HUD overlays, panel snapping/resizing, rulers, and tick computation.

use curvebook_chart::{ChartScene, PointPt, RectPt};
use curvebook_doc::{LayoutItem, LayoutSheet, RectPt as DocRectPt, SheetId};
use curvebook_math::SafeClamp;
use curvebook_tools::bbox::{ResizeOptions, resize_rect_for_drag};
use curvebook_tools::canvas::{PhysicalUnit, SnapGuide, SnapOrientation, SnapSource};
use curvebook_tools::guides::{SnapSolveInput, UserGuide, solve_snap_guides};
use curvebook_tools::readout::GestureReadout;
use egui::{Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;

use super::async_raster::resolve_cached_scene;
use super::context_menus::render_layout_context_menu_popup;
use super::embedded_objects::{CANVAS_HANDLE_SIZE, RectHandleCommit, SelectedImageTarget, image_handle_rects, render_selected_image_handles};
use super::spatial_hover::paint_hover_hud_card;
use super::state::{
    ActiveUserGuideDrag, CanvasOverlayCtx, ImageGestureKind, InlineTextBoxEditState, LayoutPanelDragState, active_gesture_bounds,
    bbox_cursor_to_egui, bbox_handle_screen_pos, bbox_handles_for_screen_rect, doc_rect_to_screen,
};
use super::task_bar::render_layout_task_bar;
use super::{CanvasViewContext, CanvasViewEguiState, CanvasViewFrameReport, RULER_THICKNESS_PT};

pub(super) struct LayoutHudInput<'a> {
    pub(super) painter: &'a egui::Painter,
    pub(super) app: &'a UiApp,
    pub(super) ls: &'a LayoutSheet,
    pub(super) scene: Option<&'a ChartScene>,
    pub(super) mat_rect: Rect,
    pub(super) paper_rect: Rect,
    pub(super) eff_scale: f32,
    pub(super) canvas_resp: &'a egui::Response,
    pub(super) ctx_in: &'a CanvasViewContext<'a>,
}

fn collect_layout_snap_plot_origins(ctx: &egui::Context, app: &UiApp, ls: &LayoutSheet, state: &CanvasViewEguiState) -> Vec<(usize, PointPt)> {
    if state.layout_drag.is_none() || !crate::egui_shell::trailing_studio::studio_snap_enabled(ctx) {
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

pub(super) fn render_layout_hud_overlays(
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

    // Validate active inline TextCallout edit state and auto-open newly inserted callouts (#20).
    sync_newly_inserted_callout_edit(ui, ls, ctx_in.is_secondary_split, ctx_in.enabled, state);

    // Render clickable dashed `+ Add Graph` empty-slot placeholders on empty/partial layout pages (#13).
    let any_placeholder_clicked = render_empty_layout_slot_placeholders(ui, &ov, ls, state, meta, intents);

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

    let studio_size_preview = crate::egui_shell::trailing_studio::studio_panel_size_preview(ui.ctx());
    let mut panel_rects = Vec::with_capacity(ls.spec.items.len());
    for (idx, item) in ls.spec.items.iter().enumerate() {
        let bounds = resolve_layout_panel_bounds_with_preview(state, &ls.id, idx, item, studio_size_preview.as_ref());
        let r = doc_rect_to_screen(paper_rect, sx, sy, bounds);
        panel_rects.push((idx, item, bounds, r));
    }

    let plot_origins = collect_layout_snap_plot_origins(ui.ctx(), app, ls, state);

    let mut panel_opened_ctx_menu = false;
    let mut any_panel_clicked = false;
    let mut inline_edit_claimed = false;
    for (idx, item, bounds, r) in panel_rects {
        let is_editing_this = matches!(item, LayoutItem::TextCallout { .. })
            && state.editing_textbox.as_ref().is_some_and(|e| e.sheet_id == ls.id && e.annotation_index == idx);
        if is_editing_this {
            if render_layout_inline_callout_editor(ui, &ov, LayoutCalloutTarget { ls, panel_idx: idx, panel_rect: r }, state, meta, intents) {
                inline_edit_claimed = true;
            }
            continue;
        }

        let selected = state.selected_panel_index == Some(idx);
        let suppress_drag = pointer_in_img_handle || resize_or_rot_active || pointer_in_panel_resize || panel_resize_active;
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
                any_panel_clicked = true;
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
                    LayoutItem::TextCallout { markdown, .. } => {
                        state.selected_panel_index = Some(idx);
                        state.editing_textbox = Some(InlineTextBoxEditState {
                            sheet_id: ls.id.clone(),
                            annotation_index: idx,
                            original_markdown: markdown.clone(),
                            draft_markdown: markdown.clone(),
                            needs_focus: true,
                        });
                        ui.ctx().request_repaint();
                        return;
                    }
                    _ => {}
                }
            }
            if p_resp.clicked() {
                any_panel_clicked = true;
                if selected
                    && !p_resp.dragged()
                    && let LayoutItem::TextCallout { markdown, .. } = item
                {
                    state.editing_textbox = Some(InlineTextBoxEditState {
                        sheet_id: ls.id.clone(),
                        annotation_index: idx,
                        original_markdown: markdown.clone(),
                        draft_markdown: markdown.clone(),
                        needs_focus: true,
                    });
                    ui.ctx().request_repaint();
                } else {
                    state.selected_panel_index = Some(idx);
                    intents.push(UiIntent::OpenInspector);
                }
            }
            if p_resp.secondary_clicked() {
                any_panel_clicked = true;
                let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(r.center());
                state.selected_panel_index = Some(idx);
                intents.push(UiIntent::OpenInspector);
                state.layout_context_menu = Some((ls.id.clone(), Some(idx), anchor));
                panel_opened_ctx_menu = true;
            }
            if !suppress_drag && p_resp.drag_started() {
                any_panel_clicked = true;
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
                    resize_handle: None,
                });
            }
            if p_resp.dragged()
                && let Some(drag) = state.layout_drag.as_mut()
                && drag.item_index == idx
                && drag.resize_handle.is_none()
            {
                let ptr = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())).unwrap_or(r.center());
                let scene_pt =
                    PointPt::new(f64::from((ptr.x - paper_rect.left()) / sx.max(1e-4)), f64::from((ptr.y - paper_rect.top()) / sy.max(1e-4)));
                let dx = scene_pt.x - drag.start_scene_pt[0];
                let dy = scene_pt.y - drag.start_scene_pt[1];
                let raw_x = round_tenth_pt(drag.initial_bounds_pt.x + dx);
                let raw_y = round_tenth_pt(drag.initial_bounds_pt.y + dy);
                let cand = curvebook_chart::RectPt::new(raw_x, raw_y, drag.initial_bounds_pt.width, drag.initial_bounds_pt.height);
                let user_guides = state.user_guides.get(&ls.id).map_or(&[][..], Vec::as_slice);
                let (snapped, guides) = if crate::egui_shell::trailing_studio::studio_snap_enabled(ui.ctx()) {
                    snap_panel_with_tenth_precision(app, ls, idx, cand, &plot_origins, user_guides)
                } else {
                    (cand, Vec::new())
                };
                drag.current_bounds_pt = DocRectPt::new(snapped.x, snapped.y, snapped.width, snapped.height);
                state.active_snap_guides = guides;
                let readout = format!("{} · 0.1 pt", GestureReadout::from_move(drag.initial_bounds_pt.into(), snapped).format_compact());
                state.last_snap_readout = Some(readout.clone());
                paint_hover_hud_card(painter, ptr + vec2(12.0, -18.0), &readout, tokens);
            }
            if p_resp.drag_stopped()
                && state.layout_drag.as_ref().is_some_and(|d| d.item_index == idx && d.resize_handle.is_none())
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

    let suppress_deselect = any_panel_clicked
        || any_placeholder_clicked
        || inline_edit_claimed
        || pointer_in_img_handle
        || pointer_in_panel_resize
        || resize_or_rot_active
        || panel_resize_active;
    handle_layout_canvas_deselect_and_delete(ui, ls, canvas_resp, ctx_in, suppress_deselect, state, intents);

    if let Some((sel_idx, init_bounds, rot_deg, lock_aspect)) = selected_img {
        let page = ls.spec.page_size_pt();
        let siblings: Vec<RectPt> =
            ls.spec.items.iter().enumerate().filter(|(idx, _)| *idx != sel_idx).map(|(_, it)| layout_item_bounds_doc(it).into()).collect();
        render_selected_image_handles(
            ui,
            &ov,
            SelectedImageTarget {
                sheet_id: &ls.id,
                target_idx: sel_idx,
                init_bounds,
                commit: RectHandleCommit::Image { is_layout: true, init_rot_deg: rot_deg, lock_aspect },
                snap_page_bounds: Some(RectPt::new(0.0, 0.0, page.width, page.height)),
                snap_siblings: siblings,
            },
            state,
            meta,
            intents,
        );
    } else if ctx_in.enabled
        && let Some(sel_idx) = selected_non_img_idx
    {
        render_layout_panel_resize_handles(ui, &ov, ls, state, sel_idx, meta, intents);
    }

    paint_layout_snap_guides(painter, app, SnapGuideViewport { paper_rect, sx, sy }, tokens, state, report);

    render_layout_task_bar(ui, &ov, ls, state, meta, intents);

    render_layout_context_menu_popup(ui, &ov, ls, state, meta, intents);
}

struct SnapGuideViewport {
    paper_rect: Rect,
    sx: f32,
    sy: f32,
}

fn paint_layout_snap_guides(
    painter: &egui::Painter,
    app: &UiApp,
    vp: SnapGuideViewport,
    tokens: &Tokens,
    state: &CanvasViewEguiState,
    report: &mut CanvasViewFrameReport,
) {
    let SnapGuideViewport { paper_rect, sx, sy } = vp;
    let guides_to_draw = if !state.active_snap_guides.is_empty() { &state.active_snap_guides } else { &app.canvas_dialogs.canvas.active_snap_guides };
    report.snap_guide_count = guides_to_draw.len();
    for guide in guides_to_draw {
        let col = match guide.source {
            SnapSource::PlotOrigin => tokens.error,
            SnapSource::EqualGap => tokens.warning,
            _ => tokens.accent,
        };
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
}

fn sync_newly_inserted_callout_edit(ui: &egui::Ui, ls: &LayoutSheet, is_secondary_split: bool, enabled: bool, state: &mut CanvasViewEguiState) {
    if let Some(edit) = state.editing_textbox.as_ref()
        && edit.sheet_id == ls.id
        && !matches!(ls.spec.items.get(edit.annotation_index), Some(LayoutItem::TextCallout { .. }))
    {
        state.editing_textbox = None;
    }

    let known_ids_key = Id::unique(("layout_hud.known_item_ids", is_secondary_split, ls.id.as_str()));
    let current_ids: Vec<String> = ls.spec.items.iter().map(|it| it.id().to_owned()).collect();
    if let Some(prev_ids) = ui.ctx().data(|d| d.get_temp::<Vec<String>>(known_ids_key))
        && enabled
        && state.editing_textbox.is_none()
    {
        for (idx, item) in ls.spec.items.iter().enumerate() {
            if let LayoutItem::TextCallout { id, markdown, .. } = item
                && !prev_ids.iter().any(|p| p == id)
            {
                state.selected_panel_index = Some(idx);
                state.editing_textbox = Some(InlineTextBoxEditState {
                    sheet_id: ls.id.clone(),
                    annotation_index: idx,
                    original_markdown: markdown.clone(),
                    draft_markdown: markdown.clone(),
                    needs_focus: true,
                });
                break;
            }
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(known_ids_key, current_ids));
}

fn handle_layout_canvas_deselect_and_delete(
    ui: &mut egui::Ui,
    ls: &LayoutSheet,
    canvas_resp: &egui::Response,
    ctx_in: &CanvasViewContext<'_>,
    suppress_deselect: bool,
    state: &mut CanvasViewEguiState,
    intents: &mut PendingUiIntents,
) {
    if !ctx_in.enabled {
        return;
    }
    if !suppress_deselect && canvas_resp.clicked() {
        state.selected_panel_index = None;
        state.selected_graph_annotation = None;
    }
    if ctx_in.pane_focused && state.editing_textbox.is_none() && state.layout_context_menu.is_none() && !ui.ctx().egui_wants_keyboard_input() {
        if state.selected_panel_index.is_some() && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape) {
            state.selected_panel_index = None;
            state.selected_graph_annotation = None;
        } else if let Some(sel_idx) = state.selected_panel_index
            && sel_idx < ls.spec.items.len()
            && (crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Delete)
                || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Backspace))
        {
            state.selected_panel_index = None;
            intents.push_engine("layout.removePanel", json!({ "sheet_id": ls.id.as_str(), "panel_index": sel_idx }));
        }
    }
}

fn snap_panel_with_tenth_precision(
    app: &UiApp,
    ls: &LayoutSheet,
    moving_index: usize,
    candidate: RectPt,
    plot_origins: &[(usize, PointPt)],
    user_guides: &[UserGuide],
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
    let page = ls.spec.page_size_pt();
    let siblings: Vec<RectPt> =
        ls.spec.items.iter().enumerate().filter(|(idx, _)| *idx != moving_index).map(|(_, it)| layout_item_bounds_doc(it).into()).collect();
    let snap = solve_snap_guides(&SnapSolveInput {
        candidate,
        page_bounds: Some(RectPt::new(0.0, 0.0, page.width, page.height)),
        page_margin_pt: Some(36.0),
        siblings: &siblings,
        plot_origins: if ls.spec.align_plot_origins { &sibling_origins } else { &[] },
        user_guides,
        snap_to_grid: app.canvas_dialogs.canvas.snap_to_grid,
        grid_pt: app.canvas_dialogs.canvas.snap_grid_pt,
        tolerance_pt: app.canvas_dialogs.canvas.snap_tolerance_pt.max(0.0),
        resize_handle: None,
        min_span_pt: 16.0,
    });
    let mut snapped = snap.snapped_rect;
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

pub(super) struct CanvasRulersSpec<'a> {
    pub(super) sheet_id: &'a SheetId,
    pub(super) mat_rect: Rect,
    pub(super) top_r: Rect,
    pub(super) left_r: Rect,
    pub(super) paper_rect: Rect,
    pub(super) scene_w_pt: f32,
    pub(super) scene_h_pt: f32,
    pub(super) eff_scale: f32,
    pub(super) unit: PhysicalUnit,
    pub(super) dpi: f32,
    pub(super) enabled: bool,
    pub(super) is_secondary_split: bool,
    pub(super) tokens: &'a Tokens,
}

pub(super) fn render_canvas_rulers(ui: &mut egui::Ui, spec: CanvasRulersSpec<'_>, state: &mut CanvasViewEguiState, meta: &mut FrameInspectMeta) {
    let CanvasRulersSpec {
        sheet_id,
        mat_rect,
        top_r,
        left_r,
        paper_rect,
        scene_w_pt,
        scene_h_pt,
        eff_scale,
        unit,
        dpi,
        enabled,
        is_secondary_split,
        tokens,
    } = spec;
    let outer_clip = ui.painter().clip_rect();
    let corner = Rect::from_min_size(pos2(left_r.left(), top_r.top()), vec2(RULER_THICKNESS_PT, RULER_THICKNESS_PT));
    let corner_clip = outer_clip.intersect(corner);
    let top_clip = outer_clip.intersect(top_r);
    let left_clip = outer_clip.intersect(left_r);

    // Sync user-clicked ruler display unit with app `ruler_unit` (preserving `px` and manual clicks).
    let unit_state_id = Id::unique("curvebook.canvas.ruler_display_unit");
    let mut active_unit = ui.ctx().data_mut(|d| {
        let entry = d.get_temp::<(PhysicalUnit, RulerDisplayUnit)>(unit_state_id);
        match entry {
            Some((last_base, chosen)) if last_base == unit => chosen,
            _ => {
                let next = RulerDisplayUnit::from(unit);
                d.insert_temp(unit_state_id, (unit, next));
                next
            }
        }
    });

    let corner_sense = if enabled { Sense::click() } else { Sense::hover() };
    let corner_resp = ui.interact(corner, Id::unique("canvas_ruler_unit_corner"), corner_sense);
    let corner_resp = if enabled { corner_resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { corner_resp };
    if enabled && (corner_resp.clicked() || corner_resp.secondary_clicked()) {
        active_unit = active_unit.next();
        ui.ctx().data_mut(|d| d.insert_temp(unit_state_id, (unit, active_unit)));
        ui.ctx().request_repaint();
    }

    let unit_lbl = active_unit.label();
    let corner_label = format!("Ruler Unit ({unit_lbl})");
    let corner_ak = corner_label.clone();
    corner_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, corner_ak.clone()));
    let corner_resp = corner_resp.on_hover_text(format!("Ruler unit: {unit_lbl} — Click to switch (mm / in / pt / px)"));
    meta.record_response(
        ui,
        &corner_resp,
        FrameInspectEntryInput {
            widget_id: "canvas.ruler.unit",
            role: "button",
            label: &corner_label,
            command_id: None,
            value: Some(json!(unit_lbl)),
            enabled,
            disabled_reason: (!enabled).then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );

    let corner_painter = ui.painter().with_clip_rect(corner_clip);
    let top_painter = ui.painter().with_clip_rect(top_clip);
    let left_painter = ui.painter().with_clip_rect(left_clip);
    let corner_bg = if enabled && corner_resp.hovered() { tokens.hover_bg } else { tokens.header_bg };
    let corner_fg = if enabled && corner_resp.hovered() { tokens.text_primary } else { tokens.text_muted };
    corner_painter.rect_filled(corner, CornerRadius::ZERO, corner_bg);
    top_painter.rect_filled(top_r, CornerRadius::ZERO, tokens.header_bg);
    left_painter.rect_filled(left_r, CornerRadius::ZERO, tokens.header_bg);
    let unit_galley = corner_painter.layout_no_wrap(unit_lbl.to_owned(), FontId::proportional(tokens.metrics.font_ui_small_pt), corner_fg);
    let unit_pos = corner.center() - unit_galley.size() * 0.5;
    if unit_pos.x >= corner_clip.left()
        && unit_pos.y >= corner_clip.top()
        && unit_pos.x + unit_galley.size().x <= corner_clip.right()
        && unit_pos.y + unit_galley.size().y <= corner_clip.bottom()
    {
        corner_painter.galley(unit_pos, unit_galley, corner_fg);
    }

    for (x, val) in compute_ruler_ticks_for_display_unit(paper_rect.left(), top_r.left(), mat_rect.right(), eff_scale, active_unit, dpi) {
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

    for (y, val) in compute_ruler_ticks_for_display_unit(paper_rect.top(), left_r.top(), mat_rect.bottom(), eff_scale, active_unit, dpi) {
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

    // Ruler drag-out session guides: drag from top ruler for Horizontal guide, left ruler for Vertical guide.
    if enabled {
        let sx = (paper_rect.width() / scene_w_pt.max(1.0)).max(1e-4);
        let sy = (paper_rect.height() / scene_h_pt.max(1.0)).max(1e-4);
        for (strip_r, orient, slug) in [(top_r, SnapOrientation::Horizontal, "top"), (left_r, SnapOrientation::Vertical, "left")] {
            let strip_resp = ui
                .interact(strip_r, Id::unique(("canvas_ruler_drag", is_secondary_split, sheet_id.as_str(), slug)), Sense::drag())
                .on_hover_cursor(match orient {
                    SnapOrientation::Horizontal => egui::CursorIcon::ResizeVertical,
                    SnapOrientation::Vertical => egui::CursorIcon::ResizeHorizontal,
                });
            if strip_resp.drag_started_by(egui::PointerButton::Primary) {
                let ptr = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())).unwrap_or(strip_r.center());
                let pos_pt = match orient {
                    SnapOrientation::Horizontal => f64::from((ptr.y - paper_rect.top()) / sy),
                    SnapOrientation::Vertical => f64::from((ptr.x - paper_rect.left()) / sx),
                };
                state.dragging_user_guide = Some(ActiveUserGuideDrag {
                    sheet_id: sheet_id.clone(),
                    orientation: orient,
                    existing_index: None,
                    pos_pt: round_tenth_pt(pos_pt),
                });
            }
            if strip_resp.dragged_by(egui::PointerButton::Primary)
                && let Some(drag) = state.dragging_user_guide.as_mut()
                && drag.sheet_id == *sheet_id
                && drag.existing_index.is_none()
                && drag.orientation == orient
                && let Some(ptr) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()))
            {
                let pos_pt = match orient {
                    SnapOrientation::Horizontal => f64::from((ptr.y - paper_rect.top()) / sy),
                    SnapOrientation::Vertical => f64::from((ptr.x - paper_rect.left()) / sx),
                };
                drag.pos_pt = round_tenth_pt(pos_pt);
            }
            if strip_resp.drag_stopped_by(egui::PointerButton::Primary)
                && state
                    .dragging_user_guide
                    .as_ref()
                    .is_some_and(|d| d.sheet_id == *sheet_id && d.existing_index.is_none() && d.orientation == orient)
                && let Some(drag) = state.dragging_user_guide.take()
            {
                let ptr = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
                let in_canvas = ptr.is_some_and(|p| mat_rect.contains(p));
                if in_canvas {
                    state.user_guides.entry(sheet_id.clone()).or_default().push(UserGuide { orientation: drag.orientation, pos_pt: drag.pos_pt });
                }
            }
        }
    }
}

pub(super) struct UserGuidesInput<'a> {
    pub(super) painter: &'a egui::Painter,
    pub(super) sheet_id: &'a SheetId,
    pub(super) mat_rect: Rect,
    pub(super) paper_rect: Rect,
    pub(super) scene_size_pt: (f32, f32),
    pub(super) enabled: bool,
    pub(super) is_secondary_split: bool,
    pub(super) tokens: &'a Tokens,
}

pub(super) fn paint_and_interact_user_guides(ui: &mut egui::Ui, input: &UserGuidesInput<'_>, state: &mut CanvasViewEguiState) {
    let UserGuidesInput { painter, sheet_id, mat_rect, paper_rect, scene_size_pt, enabled, is_secondary_split, tokens } = *input;
    let sx = (paper_rect.width() / scene_size_pt.0.max(1.0)).max(1e-4);
    let sy = (paper_rect.height() / scene_size_pt.1.max(1.0)).max(1e-4);
    let guide_col = tokens.accent_strong;
    let guides_snapshot = state.user_guides.get(sheet_id).cloned().unwrap_or_default();
    let mut remove_idx: Option<usize> = None;
    let mut update_entry: Option<(usize, f64)> = None;

    for (idx, guide) in guides_snapshot.iter().enumerate() {
        let active_pos = state
            .dragging_user_guide
            .as_ref()
            .filter(|d| d.sheet_id == *sheet_id && d.existing_index == Some(idx))
            .map_or(guide.pos_pt, |d| d.pos_pt);
        let hit_rect = match guide.orientation {
            SnapOrientation::Vertical => {
                let x = paper_rect.left() + (active_pos as f32) * sx;
                painter.line_segment([pos2(x, mat_rect.top()), pos2(x, mat_rect.bottom())], Stroke::new(1.0, guide_col));
                Rect::from_center_size(pos2(x, mat_rect.center().y), vec2(8.0, mat_rect.height()))
            }
            SnapOrientation::Horizontal => {
                let y = paper_rect.top() + (active_pos as f32) * sy;
                painter.line_segment([pos2(mat_rect.left(), y), pos2(mat_rect.right(), y)], Stroke::new(1.0, guide_col));
                Rect::from_center_size(pos2(mat_rect.center().x, y), vec2(mat_rect.width(), 8.0))
            }
        };
        if !enabled {
            continue;
        }
        let g_resp = ui
            .interact(hit_rect.intersect(mat_rect), Id::unique(("canvas_user_guide", is_secondary_split, sheet_id.as_str(), idx)), Sense::drag())
            .on_hover_cursor(match guide.orientation {
                SnapOrientation::Vertical => egui::CursorIcon::ResizeHorizontal,
                SnapOrientation::Horizontal => egui::CursorIcon::ResizeVertical,
            });
        if g_resp.drag_started_by(egui::PointerButton::Primary) {
            state.dragging_user_guide = Some(ActiveUserGuideDrag {
                sheet_id: sheet_id.clone(),
                orientation: guide.orientation,
                existing_index: Some(idx),
                pos_pt: guide.pos_pt,
            });
        }
        if g_resp.dragged_by(egui::PointerButton::Primary)
            && let Some(drag) = state.dragging_user_guide.as_mut()
            && drag.sheet_id == *sheet_id
            && drag.existing_index == Some(idx)
            && let Some(ptr) = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()))
        {
            drag.pos_pt = round_tenth_pt(match guide.orientation {
                SnapOrientation::Vertical => f64::from((ptr.x - paper_rect.left()) / sx),
                SnapOrientation::Horizontal => f64::from((ptr.y - paper_rect.top()) / sy),
            });
        }
        if g_resp.drag_stopped_by(egui::PointerButton::Primary)
            && state.dragging_user_guide.as_ref().is_some_and(|d| d.sheet_id == *sheet_id && d.existing_index == Some(idx))
            && let Some(drag) = state.dragging_user_guide.take()
        {
            let ptr = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
            if ptr.is_some_and(|p| mat_rect.contains(p)) {
                update_entry = Some((idx, drag.pos_pt));
            } else {
                remove_idx = Some(idx);
            }
        }
    }

    if let Some((idx, pos_pt)) = update_entry
        && let Some(list) = state.user_guides.get_mut(sheet_id)
        && let Some(entry) = list.get_mut(idx)
    {
        entry.pos_pt = pos_pt;
    } else if let Some(idx) = remove_idx
        && let Some(list) = state.user_guides.get_mut(sheet_id)
        && idx < list.len()
    {
        list.remove(idx);
    }

    if let Some(drag) = state.dragging_user_guide.as_ref()
        && drag.sheet_id == *sheet_id
        && drag.existing_index.is_none()
    {
        match drag.orientation {
            SnapOrientation::Vertical => {
                let x = paper_rect.left() + (drag.pos_pt as f32) * sx;
                painter.line_segment([pos2(x, mat_rect.top()), pos2(x, mat_rect.bottom())], Stroke::new(1.25, tokens.accent));
            }
            SnapOrientation::Horizontal => {
                let y = paper_rect.top() + (drag.pos_pt as f32) * sy;
                painter.line_segment([pos2(mat_rect.left(), y), pos2(mat_rect.right(), y)], Stroke::new(1.25, tokens.accent));
            }
        }
    }
}

/// Compute `(screen_px, physical_unit_label_value)` ruler ticks across `[visible_min_px, visible_max_px]`
/// using nice `1-2-5` multiples so labels always match true physical scale (`>= 28 pt` screen spacing)
/// and cover arbitrary panned/zoomed ranges without a fixed 32-tick cutoff (`AUD-08-06`).
#[must_use]
pub fn compute_ruler_ticks(origin_px: f32, visible_min_px: f32, visible_max_px: f32, eff_scale: f32, unit: PhysicalUnit) -> Vec<(f32, i64)> {
    compute_ruler_ticks_for_display_unit(origin_px, visible_min_px, visible_max_px, eff_scale, RulerDisplayUnit::from(unit), 96.0)
}

/// Compute `(screen_px, unit_label_value)` ruler ticks for any [`RulerDisplayUnit`], including
/// clean `10 / 20 / 50 / 100 pt` cadence and DPI-scaled `px` (`pt * dpi / 72.0`).
#[must_use]
pub fn compute_ruler_ticks_for_display_unit(
    origin_px: f32,
    visible_min_px: f32,
    visible_max_px: f32,
    eff_scale: f32,
    unit: RulerDisplayUnit,
    dpi: f32,
) -> Vec<(f32, i64)> {
    if !origin_px.is_finite() || !visible_min_px.is_finite() || !visible_max_px.is_finite() || visible_max_px < visible_min_px {
        return Vec::new();
    }
    let safe_dpi = if dpi.is_finite() && dpi >= 1.0 { dpi } else { 96.0 };
    let (base_pt, base_val): (f32, i64) = match unit {
        RulerDisplayUnit::Points => (10.0, 10),
        RulerDisplayUnit::Inches => (72.0, 1),
        RulerDisplayUnit::Millimeters => (72.0 / 25.4 * 10.0, 10),
        RulerDisplayUnit::Pixels => (10.0 * 72.0 / safe_dpi, 10),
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

fn selected_non_image_panel_state(
    ls: &LayoutSheet,
    state: &CanvasViewEguiState,
    paper_rect: Rect,
    sx: f32,
    sy: f32,
    ptr_pos: Option<Pos2>,
    selected_is_image: bool,
) -> (Option<usize>, bool, bool) {
    let panel_resize_active = state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.resize_handle.is_some());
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
    let ptr_in_handle = ptr_pos.is_some_and(|p| {
        bbox_handles_for_screen_rect(sel_r).iter().any(|&h| Rect::from_center_size(bbox_handle_screen_pos(sel_r, h), CANVAS_HANDLE_SIZE).contains(p))
    });
    (Some(sel_idx), ptr_in_handle, panel_resize_active)
}

fn render_layout_panel_resize_handles(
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
    let resizing_this = state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.item_index == sel_idx && d.resize_handle.is_some());

    if resizing_this {
        ov.painter.rect_stroke(sel_r, CornerRadius::ZERO, Stroke::new(1.5, ov.tokens.accent), StrokeKind::Outside);
    }

    let page = ls.spec.page_size_pt();
    let page_bounds = RectPt::new(0.0, 0.0, page.width, page.height);
    let siblings: Vec<RectPt> =
        ls.spec.items.iter().enumerate().filter(|(idx, _)| *idx != sel_idx).map(|(_, it)| layout_item_bounds_doc(it).into()).collect();

    for &handle in bbox_handles_for_screen_rect(sel_r) {
        let slug = handle.slug();
        let h_center = bbox_handle_screen_pos(sel_r, handle);
        let h_rect = Rect::from_center_size(h_center, CANVAS_HANDLE_SIZE);
        let h_vis = h_rect.intersect(clip_all);
        let h_visible = h_vis.width() >= 4.0 && h_vis.height() >= 4.0;
        let active_this =
            state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.item_index == sel_idx && d.resize_handle == Some(handle));
        if !active_this && !h_visible {
            continue;
        }

        let wid = format!("canvas.layout_panel.{sel_idx}.resize_{slug}");
        let label = format!("Resize Panel ({})", handle.label());
        let ak_label = label.clone();
        let interact_rect = if h_visible { h_vis } else { h_rect };
        let enabled = ov.enabled;
        let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
        let mut h_resp = ui.interact(interact_rect, Id::unique(("layout_panel_resize", ov.is_secondary_split, ls.id.as_str(), sel_idx, slug)), sense);
        if enabled {
            h_resp = h_resp.on_hover_cursor(bbox_cursor_to_egui(handle.cursor()));
        }
        h_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_label.clone()));
        if h_visible {
            let fill = if h_resp.hovered() || active_this { ov.tokens.accent } else { ov.tokens.surface_bg };
            ov.painter.rect(h_rect, CornerRadius::same(2), fill, Stroke::new(1.5, ov.tokens.accent), StrokeKind::Middle);
            meta.record_response(
                ui,
                &h_resp,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "button",
                    label: &label,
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

        if enabled && h_resp.drag_started() {
            let ptr = ui.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos())).unwrap_or(h_rect.center());
            let sc = ov.screen_to_scene(ptr);
            let base_bounds = layout_item_bounds_doc(item);
            state.selected_panel_index = Some(sel_idx);
            state.layout_drag = Some(LayoutPanelDragState {
                sheet_id: ls.id.clone(),
                item_index: sel_idx,
                start_scene_pt: [sc.x, sc.y],
                initial_bounds_pt: base_bounds,
                current_bounds_pt: base_bounds,
                resize_handle: Some(handle),
            });
        }
        if enabled
            && (h_resp.dragged() || h_resp.drag_stopped())
            && let Some(drag) = state.layout_drag.as_mut()
            && drag.sheet_id == ls.id
            && drag.item_index == sel_idx
            && drag.resize_handle == Some(handle)
        {
            let ptr = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos())).unwrap_or(h_rect.center());
            let sc = ov.screen_to_scene(ptr);
            let init_rect: RectPt = drag.initial_bounds_pt.into();
            let start_handle = handle.pos(init_rect);
            let target_pt = PointPt::new(start_handle.x + (sc.x - drag.start_scene_pt[0]), start_handle.y + (sc.y - drag.start_scene_pt[1]));
            let (shift_held, alt_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
            let proportional = if matches!(item, LayoutItem::LiveGraph { .. }) && handle.is_corner() { !shift_held } else { shift_held };

            let mut resized = resize_rect_for_drag(
                init_rect,
                handle,
                target_pt,
                ResizeOptions { proportional, from_center: alt_held, min_width_pt: 16.0, min_height_pt: 16.0 },
            );
            if !proportional && !alt_held && crate::egui_shell::trailing_studio::studio_snap_enabled(ui.ctx()) {
                let user_guides = state.user_guides.get(&ls.id).map_or(&[][..], Vec::as_slice);
                let out = solve_snap_guides(&SnapSolveInput {
                    candidate: resized,
                    page_bounds: Some(page_bounds),
                    page_margin_pt: Some(36.0),
                    siblings: &siblings,
                    plot_origins: &[],
                    user_guides,
                    snap_to_grid: ov.app.canvas_dialogs.canvas.snap_to_grid,
                    grid_pt: ov.app.canvas_dialogs.canvas.snap_grid_pt,
                    tolerance_pt: ov.app.canvas_dialogs.canvas.snap_tolerance_pt.max(2.0),
                    resize_handle: Some(handle),
                    min_span_pt: 16.0,
                });
                resized = out.snapped_rect;
                state.active_snap_guides = out.guides;
            } else {
                state.active_snap_guides.clear();
            }

            let next_x = if (resized.x - init_rect.x).abs() < 1e-9 { drag.initial_bounds_pt.x } else { round_tenth_pt(resized.x) };
            let next_y = if (resized.y - init_rect.y).abs() < 1e-9 { drag.initial_bounds_pt.y } else { round_tenth_pt(resized.y) };
            let next_bounds = DocRectPt::new(next_x, next_y, round_tenth_pt(resized.width), round_tenth_pt(resized.height));
            drag.current_bounds_pt = next_bounds;
            let readout = GestureReadout::from_resize(next_bounds.into()).format_compact();
            state.last_snap_readout = Some(readout.clone());
            paint_hover_hud_card(ov.painter, ptr + vec2(12.0, -18.0), &readout, ov.tokens);
        }
        if enabled
            && h_resp.drag_stopped()
            && state.layout_drag.as_ref().is_some_and(|d| d.sheet_id == ls.id && d.item_index == sel_idx && d.resize_handle == Some(handle))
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
}

fn paint_dashed_rect(painter: &egui::Painter, rect: Rect, stroke: Stroke, dash_len: f32, gap_len: f32) {
    let step = (dash_len + gap_len).max(2.0);
    for (p0, p1) in [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ] {
        let delta = p1 - p0;
        let len = delta.length();
        if len < 1.0 {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let end_t = (t + dash_len).min(len);
            painter.line_segment([p0 + dir * t, p0 + dir * end_t], stroke);
            t += step;
        }
    }
}

fn render_empty_layout_slot_placeholders(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let Some((rows_u8, cols_u8)) = ls.spec.grid_template.or_else(|| ls.spec.items.is_empty().then_some((1, 2))) else {
        return false;
    };
    let rows = usize::from(rows_u8.max(1));
    let cols = usize::from(cols_u8.max(1));
    let page = ls.spec.page_size_pt();
    let margin = 18.0_f64;
    let gutter = 12.0_f64;
    let usable_w = (page.width - 2.0 * margin - gutter * ((cols - 1) as f64)).max(40.0);
    let usable_h = (page.height - 2.0 * margin - gutter * ((rows - 1) as f64)).max(40.0);
    let cell_w = usable_w / (cols as f64);
    let cell_h = usable_h / (rows as f64);

    let graphs = &ov.app.document().graph_sheets;
    let has_graphs = !graphs.is_empty();
    let mut clicked_any = false;

    for r in 0..rows {
        for c in 0..cols {
            let cell = DocRectPt::new(margin + (c as f64) * (cell_w + gutter), margin + (r as f64) * (cell_h + gutter), cell_w, cell_h);
            let occupied = ls.spec.items.iter().any(|it| {
                if !matches!(it, LayoutItem::LiveGraph { .. } | LayoutItem::LiveTable { .. }) {
                    return false;
                }
                let b = layout_item_bounds_doc(it);
                let cx = b.x + b.width * 0.5;
                let cy = b.y + b.height * 0.5;
                cx >= cell.x && cx <= cell.x + cell.width && cy >= cell.y && cy <= cell.y + cell.height
            });
            if occupied {
                continue;
            }
            let slot_r = doc_rect_to_screen(ov.paper_rect, ov.sx, ov.sy, cell);
            if slot_r.width() < 28.0 || slot_r.height() < 24.0 {
                continue;
            }
            let slot_enabled = ov.enabled && has_graphs;
            let sense = if slot_enabled { Sense::click() } else { Sense::hover() };
            let resp = ui.interact(slot_r, Id::unique(("layout_empty_slot", ov.is_secondary_split, ls.id.as_str(), r, c)), sense);
            let resp = if slot_enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };

            // Layout page is always WYSIWYG white publication paper, so empty-slot chrome uses
            // Light-mode paper-contrast tokens rather than Dark-mode UI text tokens.
            let paper_tokens = crate::egui_shell::Tokens::for_mode(crate::UiThemeMode::Light);
            let hovered = slot_enabled && resp.hovered();
            if hovered {
                ov.painter.rect_filled(slot_r, CornerRadius::same(ov.tokens.metrics.radius_sm), paper_tokens.hover_bg);
            }
            let border_col = if hovered { ov.tokens.accent } else { paper_tokens.border };
            paint_dashed_rect(ov.painter, slot_r.shrink(1.0), Stroke::new(1.0, border_col), 6.0, 4.0);

            let lbl = if has_graphs { "+ Add Graph" } else { "No Graph Sheets" };
            let text_col = if hovered {
                paper_tokens.text_strong
            } else if has_graphs {
                paper_tokens.text_muted
            } else {
                paper_tokens.text_disabled
            };
            ov.painter.text(slot_r.center(), egui::Align2::CENTER_CENTER, lbl, FontId::proportional(ov.tokens.metrics.font_ui_body_pt), text_col);

            let wid = format!("canvas.layout_slot.{r}_{c}");
            let ak_lbl = format!("Add Graph to Slot ({}, {})", r + 1, c + 1);
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, slot_enabled, ak_lbl.clone()));
            meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "button",
                    label: lbl,
                    command_id: Some("layout.addPanel"),
                    value: Some(json!({ "row": r, "col": c })),
                    enabled: slot_enabled,
                    disabled_reason: if !ov.enabled {
                        Some("modal dialog is active")
                    } else if !has_graphs {
                        Some("Create a graph sheet first")
                    } else {
                        None
                    },
                    z_layer: ZLayer::FloatingOverlay,
                    ellipsized: false,
                    full_label: None,
                },
            );

            if ov.enabled && resp.secondary_clicked() {
                clicked_any = true;
                let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(slot_r.center());
                state.layout_context_menu = Some((ls.id.clone(), None, anchor));
            }
            if slot_enabled && resp.clicked() {
                clicked_any = true;
                let unplaced = graphs.iter().find(|gs| {
                    !ls.spec.items.iter().any(|it| matches!(it, LayoutItem::LiveGraph { graph_sheet_id, .. } if graph_sheet_id == &gs.id))
                });
                if let Some(gs) = unplaced.or_else(|| (graphs.len() == 1).then(|| &graphs[0])) {
                    intents.push_engine(
                        "layout.addPanel",
                        json!({
                            "sheet_id": ls.id.as_str(),
                            "kind": "graph",
                            "graph_sheet_id": gs.id.as_str(),
                            "row": r,
                            "col": c,
                        }),
                    );
                } else {
                    state.layout_context_menu = Some((ls.id.clone(), None, slot_r.center()));
                }
            }
        }
    }
    clicked_any
}

struct LayoutCalloutTarget<'a> {
    ls: &'a LayoutSheet,
    panel_idx: usize,
    panel_rect: Rect,
}

fn render_layout_inline_callout_editor(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    target: LayoutCalloutTarget<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let LayoutCalloutTarget { ls, panel_idx, panel_rect } = target;
    let Some(edit) = state.editing_textbox.as_mut() else {
        return false;
    };
    if edit.sheet_id != ls.id || edit.annotation_index != panel_idx {
        return false;
    }
    let editor_id = Id::unique(("layout_callout_editor", ov.is_secondary_split, ls.id.as_str(), panel_idx));
    if !ov.enabled {
        ui.memory_mut(|m| m.surrender_focus(editor_id));
        edit.needs_focus = true;
        return false;
    }
    let w = panel_rect.width().max(120.0).min(ov.mat_rect.width().max(24.0));
    let h = panel_rect.height().max(26.0).min(ov.mat_rect.height().max(20.0));
    let x = panel_rect.left().clamp_or_lo(ov.mat_rect.left(), (ov.mat_rect.right() - w).max(ov.mat_rect.left()));
    let y = panel_rect.top().clamp_or_lo(ov.mat_rect.top(), (ov.mat_rect.bottom() - h).max(ov.mat_rect.top()));
    let edit_rect = Rect::from_min_size(pos2(x, y), vec2(w, h)).intersect(ov.mat_rect);
    if !edit_rect.is_positive() {
        state.editing_textbox = None;
        return false;
    }

    ov.painter.rect_filled(edit_rect, CornerRadius::same(2), ov.tokens.input_bg);
    ov.painter.rect_stroke(edit_rect, CornerRadius::same(2), Stroke::new(1.5, ov.tokens.accent), StrokeKind::Inside);

    let was_just_opened = edit.needs_focus;
    let undo_unmodified = !was_just_opened
        && edit.draft_markdown == edit.original_markdown
        && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::COMMAND, egui::Key::Z);
    let escape_pressed = !was_just_opened && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape);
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

    let editor_wid = format!("canvas.layout_panel.{panel_idx}.editor");
    edit_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Edit Text Callout"));
    meta.record_response(
        ui,
        &edit_resp,
        FrameInspectEntryInput {
            widget_id: &editor_wid,
            role: "textbox",
            label: "Edit Text Callout",
            command_id: Some("layout.setSpec"),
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
        intents.push_engine("edit.undo", json!({}));
        ui.ctx().request_repaint();
    } else if escape_pressed {
        ui.memory_mut(|m| m.surrender_focus(editor_id));
        state.editing_textbox = None;
        ui.ctx().request_repaint();
    } else if enter_pressed || (!was_just_opened && edit_resp.lost_focus()) {
        if let Some(finished) = state.editing_textbox.take()
            && finished.draft_markdown != finished.original_markdown
        {
            let mut updated_items = ls.spec.items.clone();
            if let Some(LayoutItem::TextCallout { markdown, .. }) = updated_items.get_mut(panel_idx) {
                *markdown = finished.draft_markdown;
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": updated_items } }));
            }
        }
        ui.ctx().request_repaint();
    }

    claimed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_ticks_points_use_clean_decimal_steps_and_pixels_scale_by_dpi() {
        let pt_ticks = compute_ruler_ticks(0.0, 0.0, 300.0, 1.0, PhysicalUnit::Points);
        assert!(pt_ticks.len() >= 4, "expected at least 4 pt ticks, got {pt_ticks:?}");
        let step_pt = pt_ticks[1].1 - pt_ticks[0].1;
        assert!(matches!(step_pt, 10 | 20 | 50 | 100), "expected clean decimal pt step, got {step_pt}");

        let px_300 = compute_ruler_ticks_for_display_unit(0.0, 0.0, 300.0, 1.0, RulerDisplayUnit::Pixels, 300.0);
        let px_96 = compute_ruler_ticks_for_display_unit(0.0, 0.0, 300.0, 1.0, RulerDisplayUnit::Pixels, 96.0);
        assert!(px_300.len() >= 2 && px_96.len() >= 2);
        let step_300 = px_300[1].1 - px_300[0].1;
        let step_96 = px_96[1].1 - px_96[0].1;
        assert!(step_300 > step_96, "300 DPI pixel step ({step_300}) should exceed 96 DPI pixel step ({step_96})");

        assert_eq!(RulerDisplayUnit::Millimeters.next(), RulerDisplayUnit::Inches);
        assert_eq!(RulerDisplayUnit::Inches.next(), RulerDisplayUnit::Points);
        assert_eq!(RulerDisplayUnit::Points.next(), RulerDisplayUnit::Pixels);
        assert_eq!(RulerDisplayUnit::Pixels.next(), RulerDisplayUnit::Millimeters);
    }
}

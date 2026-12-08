//! Layout sheet HUD overlays, panel snapping/resizing, rulers, and tick computation.

use curvebook_chart::{ChartScene, PointPt, RectPt};
use curvebook_doc::{LayoutItem, LayoutSheet, RectPt as DocRectPt, SheetId};
use curvebook_tools::canvas::{PhysicalUnit, SnapGuide, SnapOrientation, SnapSource};
use egui::{Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;

use super::async_raster::resolve_cached_scene;
use super::context_menus::render_layout_context_menu_popup;
use super::embedded_objects::{RectHandleCommit, SelectedImageTarget, image_handle_rects, render_selected_image_handles};
use super::spatial_hover::paint_hover_hud_card;
use super::state::{CanvasOverlayCtx, ImageGestureKind, LayoutPanelDragState, active_gesture_bounds, doc_rect_to_screen};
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
                let (snapped, guides) = if crate::egui_shell::trailing_studio::studio_snap_enabled(ui.ctx()) {
                    snap_panel_with_tenth_precision(app, ls, idx, cand, &plot_origins)
                } else {
                    (cand, Vec::new())
                };
                drag.current_bounds_pt = DocRectPt::new(snapped.x, snapped.y, snapped.width, snapped.height);
                state.active_snap_guides = guides;
                state.last_snap_readout = if crate::egui_shell::trailing_studio::studio_snap_enabled(ui.ctx()) {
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

pub(super) struct CanvasRulersSpec<'a> {
    pub(super) mat_rect: Rect,
    pub(super) top_r: Rect,
    pub(super) left_r: Rect,
    pub(super) paper_rect: Rect,
    pub(super) eff_scale: f32,
    pub(super) unit: PhysicalUnit,
    pub(super) tokens: &'a Tokens,
}

pub(super) fn render_canvas_rulers(ui: &egui::Ui, spec: CanvasRulersSpec<'_>) {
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

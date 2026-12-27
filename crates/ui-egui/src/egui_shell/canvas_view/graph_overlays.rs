//! Graph canvas HUD overlays: hover readouts, pairwise CLD badges, Kaplan-Meier risk tracks, and live TeX equations.

use std::collections::HashSet;

use curvebook_chart::equation_box::resolve_model_equation_hit_bounds;
use curvebook_chart::{ChartScene, PointPt, RectPt, ScenePrimitive};
use curvebook_doc::{
    AnalysisKind, EquationDisplayMode, GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject, ProjectDocument, ResultSheet, SheetId,
};
use curvebook_fit::tex_format::{
    format_linear_regression_equation_tex, format_model_equation_tex_for_dataset, format_number_sig_figs, format_polynomial_equation_tex,
};
use curvebook_math::SafeClamp;
use curvebook_tools::{GridCellCoord, InlineTextSession};
use egui::{Id, Pos2, Rect, Sense, Stroke, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{LinkButtonSpec, TooltipSpec, link_button, show_floating_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;

use super::a11y_spatial::{self, SpatialCanvasItem};
use super::context_menus::render_graph_context_menu;
use super::embedded_objects::{GraphEmbeddedTarget, render_graph_embedded_objects};
use super::inline_text::render_inline_canvas_text_editor;
use super::spatial_hover::{
    PlottedPointSpatialIndex, detect_colorbar_region, format_canvas_point_xy, hit_test_point_indexed, hover_row_title, parse_scene_tick_number,
    rect_pt_contains, resolve_graph_canvas_double_click, resolve_graph_canvas_text_double_click, sample_colorbar_readout, update_canvas_hover_dwell,
};
use super::state::{CanvasHoverReadout, CanvasOverlayCtx};
use super::{CanvasViewContext, CanvasViewEguiState, CanvasViewFrameReport};

pub(super) struct GraphHudInput<'a> {
    pub(super) painter: &'a egui::Painter,
    pub(super) app: &'a UiApp,
    pub(super) gs: &'a GraphSheet,
    pub(super) scene: &'a ChartScene,
    pub(super) point_index: Option<&'a PlottedPointSpatialIndex>,
    pub(super) mat_rect: Rect,
    pub(super) paper_rect: Rect,
    pub(super) canvas_resp: &'a egui::Response,
    pub(super) ctx_in: &'a CanvasViewContext<'a>,
}

pub(super) struct GraphOverlayCtx<'a> {
    pub(super) gs: &'a GraphSheet,
    pub(super) doc: &'a ProjectDocument,
    pub(super) scene: &'a ChartScene,
    pub(super) mat_rect: Rect,
    pub(super) paper_rect: Rect,
    pub(super) tokens: &'a Tokens,
    pub(super) locale: &'a str,
    pub(super) locale_preset: &'a crate::i18n::LocalePreset,
}

pub(super) fn render_graph_hud_overlays(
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
        preserve_inline_text_session: ctx_in.preserve_inline_text_session,
    };
    let cached_scene_entry = super::async_raster::resolve_cached_scene_entry(ui.ctx(), app, &gs.id);
    let equation_hit_bounds: &[Option<RectPt>] = cached_scene_entry.as_ref().map_or(&[], |entry| entry.equation_hit_bounds.as_slice());

    let (ann_claimed_click, ann_opened_ctx_menu) =
        render_graph_embedded_objects(ui, &canvas_ov, GraphEmbeddedTarget { gs, scene, equation_hit_bounds }, state, meta, intents);
    if ctx_in.enabled && !ann_claimed_click && canvas_resp.clicked() {
        state.selected_graph_annotation = None;
    }

    if ctx_in.enabled && !ann_opened_ctx_menu && canvas_resp.secondary_clicked() {
        let anchor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(paper_rect.center());
        let sc_pt = screen_to_scene(anchor);
        let max_x = (scene.width_pt - 180.0).max(0.0);
        let max_y = (scene.height_pt - 90.0).max(0.0);
        state.graph_context_menu = Some((gs.id.clone(), None, anchor, [sc_pt.x.clamp_or_lo(0.0, max_x), sc_pt.y.clamp_or_lo(0.0, max_y)]));
    }

    // 1. Highlight any active brushed points (`UiApp::brushed_points`) via cached O(1) cell index (`CB-1205`)
    if !app.brushed_points.is_empty() {
        if let Some(entry) = cached_scene_entry.as_ref()
            && !entry.cell_point_map.is_empty()
        {
            for brushed_cell in &app.brushed_points {
                if let Some(indices) = entry.cell_point_map.get(brushed_cell) {
                    for &pt_idx in indices {
                        if let Some(pt) = scene.plotted_points.get(pt_idx) {
                            let center = scene_to_screen(pt.center_pt);
                            let r = ((pt.radius_pt as f32) * sx + 4.0).clamp_or_lo(6.0, 16.0);
                            painter.circle_stroke(center, r, Stroke::new(2.0, tokens.focus_ring));
                        }
                    }
                }
            }
        } else {
            let brushed_set: HashSet<&curvebook_doc::SourceCellId> = app.brushed_points.iter().collect();
            for pt in &scene.plotted_points {
                if brushed_set.contains(&pt.source_cell) {
                    let center = scene_to_screen(pt.center_pt);
                    let r = ((pt.radius_pt as f32) * sx + 4.0).clamp_or_lo(6.0, 16.0);
                    painter.circle_stroke(center, r, Stroke::new(2.0, tokens.focus_ring));
                }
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
    let visible_paper = paper_rect.intersect(mat_rect);
    let pointer_pos = ui.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos())).filter(|p| visible_paper.contains(*p));
    let colorbar_opt = if pointer_pos.is_some() {
        cached_scene_entry.as_ref().map(|entry| entry.colorbar_region.clone()).unwrap_or_else(|| detect_colorbar_region(scene, &app.locale_preset))
    } else {
        None
    };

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
        if ctx_in.enabled && !ann_claimed_click && primary_dbl {
            if let Some((text_target, initial_markup)) = resolve_graph_canvas_text_double_click(scene, gs, scene_pt, sx) {
                state.editing_textbox = None;
                state.image_gesture = None;
                state.inline_symbol_popover_open = false;
                state.inline_text_session = Some(InlineTextSession::start(text_target, initial_markup));
                ui.ctx().request_repaint();
            } else if let Some(dbl_intent) = resolve_graph_canvas_double_click(scene, point_index, gs, scene_pt, sx) {
                intents.push(dbl_intent);
            }
        }
    }

    if ctx_in.enabled {
        render_inline_canvas_text_editor(ui, &canvas_ov, gs, scene, state, meta, intents);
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
            Id::unique(("canvas_hover_card", ctx_in.is_secondary_split, gs.id.as_str())),
            egui::PopupAnchor::Position(clamped_pos),
            tokens,
            TooltipSpec::new(&tip_title).with_summary(&tip_body),
        );
    }

    let ov = GraphOverlayCtx { gs, doc, scene, mat_rect, paper_rect, tokens, locale: &app.locale, locale_preset: &app.locale_preset };

    // 3. Pairwise Significance Brackets & Compact Letter Display (CLD) HUD
    if should_show_pairwise_cld_hud(gs, doc) {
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
    let eq_rects = render_live_tex_equations(ui, &ov, (sx, sy), equation_hit_bounds, state, meta);
    report.tex_equation_rects_pt = eq_rects;

    render_graph_context_menu(ui, &canvas_ov, gs, state, meta, intents);
}

/// Return `true` when the Pairwise/CLD quick-action HUD pill should be rendered outside the
/// figure paper on a graph canvas (`R36.3`).
pub(super) fn should_show_pairwise_cld_hud(gs: &GraphSheet, doc: &ProjectDocument) -> bool {
    let supports_categorical_pairwise =
        matches!(gs.spec.kind, curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped | curvebook_doc::GraphKind::Contingency);
    let has_pairwise_results = supports_categorical_pairwise && doc.result_sheets.iter().any(|r| !r.pairwise_comparisons.is_empty());
    !gs.spec.comparisons.is_empty() || gs.spec.compact_letter_display.is_some() || has_pairwise_results
}

/// Top mat gutter clearance (in points) reserved for the Pairwise/CLD HUD on fit-to-window canvases.
pub(super) fn pairwise_hud_clearance_pt(gs_opt: Option<&GraphSheet>, doc: &ProjectDocument, mat_rect: Rect) -> f32 {
    if mat_rect.height() >= 180.0 && gs_opt.is_some_and(|gs| should_show_pairwise_cld_hud(gs, doc)) { 36.0 } else { 0.0 }
}

fn render_pairwise_cld_hud(ui: &mut egui::Ui, ov: &GraphOverlayCtx<'_>, enabled: bool, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let GraphOverlayCtx { gs, doc, mat_rect, paper_rect, tokens, .. } = *ov;
    let brackets_lbl = crate::i18n::tr(tokens.locale, "inspector.annotations.pw.brackets");
    let has_custom_brackets = gs.spec.comparisons.iter().any(|b| matches!(b.label_mode, curvebook_doc::BracketLabelMode::Custom(_)));
    let mode_lbl = match (gs.spec.comparisons.is_empty(), gs.spec.compact_letter_display.is_some()) {
        (false, true) if has_custom_brackets => format!("{brackets_lbl} ({}, Typed text (custom)) + Letters", gs.spec.comparisons.len()),
        (false, true) => format!("{brackets_lbl} ({}) + Letters", gs.spec.comparisons.len()),
        (true, true) => String::from("Letters Active"),
        (false, false) if has_custom_brackets => format!("{brackets_lbl} ({}, Typed text (custom))", gs.spec.comparisons.len()),
        (false, false) => format!("{brackets_lbl} ({})", gs.spec.comparisons.len()),
        (true, false) => crate::i18n::tr(tokens.locale, "canvas.pairwise_letters").to_owned(),
    };
    let margin_x = tokens.metrics.space_sm;
    let pad = tokens.metrics.space_xs;
    let hud_h = 28.0_f32;
    let avail_w = mat_rect.width() - margin_x * 2.0;
    if avail_w < 80.0 || mat_rect.height() < hud_h + pad * 2.0 {
        return;
    }
    let font_pt = tokens.metrics.font_ui_small_pt;
    let mode_w = ui.painter().layout_no_wrap(mode_lbl.clone(), egui::FontId::proportional(font_pt), tokens.text_primary).size().x.ceil();
    let cld_extra_w = if gs.spec.comparisons.len() > 6 && gs.spec.compact_letter_display.is_none() { 132.0 } else { 0.0 };
    let est_pill_w = (mode_w + cld_extra_w + 32.0).min(avail_w).min(360.0);

    // Place strictly in a clear mat gutter outside `paper_rect` so an interactive UI button is
    // NEVER stamped inside white figure paper (`P2 #1`). If zoomed past all mat gutters, omit the
    // floating pill — pairwise controls remain reachable via Insert > Pairwise Comparisons and the
    // Inspector.
    let top_gutter = paper_rect.top() - mat_rect.top();
    let bot_gutter = mat_rect.bottom() - paper_rect.bottom();
    let right_gutter = mat_rect.right() - paper_rect.right();
    let left_gutter = paper_rect.left() - mat_rect.left();
    let hud_rect = if top_gutter >= hud_h + pad * 2.0 {
        let y = mat_rect.top() + ((top_gutter - hud_h) * 0.5).max(pad);
        let right_edge = paper_rect.right().min(mat_rect.right() - margin_x);
        let left_edge = (right_edge - est_pill_w).max(mat_rect.left() + margin_x);
        Rect::from_min_max(pos2(left_edge, y), pos2(right_edge.max(left_edge + 80.0), y + hud_h))
    } else if bot_gutter >= hud_h + pad * 2.0 {
        let y = paper_rect.bottom() + ((bot_gutter - hud_h) * 0.5).max(pad);
        let right_edge = paper_rect.right().min(mat_rect.right() - margin_x);
        let left_edge = (right_edge - est_pill_w).max(mat_rect.left() + margin_x);
        Rect::from_min_max(pos2(left_edge, y), pos2(right_edge.max(left_edge + 80.0), y + hud_h))
    } else if right_gutter >= est_pill_w + pad * 2.0 {
        let left_edge = paper_rect.right() + pad;
        let right_edge = (left_edge + est_pill_w).min(mat_rect.right() - pad);
        let y = paper_rect.top().max(mat_rect.top() + pad);
        Rect::from_min_max(pos2(left_edge, y), pos2(right_edge, y + hud_h))
    } else if left_gutter >= est_pill_w + pad * 2.0 {
        let right_edge = paper_rect.left() - pad;
        let left_edge = (right_edge - est_pill_w).max(mat_rect.left() + pad);
        let y = paper_rect.top().max(mat_rect.top() + pad);
        Rect::from_min_max(pos2(left_edge, y), pos2(right_edge, y + hud_h))
    } else {
        return;
    };

    ui.scope_builder(egui::UiBuilder::new().max_rect(hud_rect), |ui| {
        ui.set_clip_rect(mat_rect);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::Frame::new()
                .fill(tokens.surface_card)
                .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let btn = ui.add_enabled(
                            enabled,
                            crate::egui_shell::ui_kit::egui_button(
                                ui,
                                egui::RichText::new(&mode_lbl).size(font_pt),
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
                                        TooltipSpec::new("Switch to Group Letters (CLD)")
                                            .with_summary("Hide crowded comparison brackets and show group significance letters"),
                                    ),
                                    pad_x: 4.0,
                                    ..LinkButtonSpec::new("canvas.pairwise_cld_recommend", "Switch to Letters", ZLayer::FloatingOverlay)
                                },
                            );
                            if cld_btn.clicked() && enabled {
                                let rs_id = gs
                                    .spec
                                    .comparisons
                                    .first()
                                    .map(|b| &b.result_sheet_id)
                                    .filter(|id| doc.result_sheet(id).is_some_and(|r| !r.pairwise_comparisons.is_empty()))
                                    .or_else(|| {
                                        doc.result_sheets
                                            .iter()
                                            .find(|r| {
                                                !r.pairwise_comparisons.is_empty()
                                                    && r.analysis.source_sheet_id.as_ref() == Some(&gs.spec.primary_source_sheet_id)
                                            })
                                            .map(|r| &r.id)
                                    })
                                    .or_else(|| doc.result_sheets.iter().find(|r| !r.pairwise_comparisons.is_empty()).map(|r| &r.id));
                                if let Some(rs_id) = rs_id {
                                    intents.push_engine(
                                        "graph.setCompactLetterDisplay",
                                        json!({
                                            "sheet_id": gs.id.as_str(),
                                            "result_sheet_id": rs_id.as_str(),
                                            "enabled": true,
                                            "pairwise_display_mode": "compact_letter_display_only",
                                        }),
                                    );
                                }
                            }
                        }
                    });
                });
        });
    });
}

pub(super) fn should_show_km_track(gs: &GraphSheet) -> bool {
    gs.spec.kind == GraphKind::Survival && gs.spec.survival_number_at_risk
}

fn render_km_number_at_risk_track(
    ui: &mut egui::Ui,
    ov: &GraphOverlayCtx<'_>,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
) -> Option<Rect> {
    let GraphOverlayCtx { gs, doc, scene, paper_rect, locale_preset, .. } = *ov;
    let ticks = extract_x_axis_ticks_pt(gs, scene, locale_preset);
    if ticks.is_empty() {
        state.km_at_risk_rows = 0;
        return None;
    }
    let row_count = km_cohort_count(gs, doc);
    state.km_at_risk_rows = row_count;
    if row_count == 0 {
        return None;
    }

    // The canonical Kaplan-Meier "Number at risk" table is rendered in-canvas by
    // `curvebook-chart` inside the lower margin of `paper_rect` (so screen and SVG/PDF/PNG
    // exports stay identical without a duplicate chrome strip below the page). Register an
    // invisible AccessKit / inspection region aligned to that in-canvas band.
    let sy = paper_rect.height() / (scene.height_pt.max(1.0) as f32);
    let plot_bottom_y = paper_rect.top() + ((scene.plot_rect_pt.y + scene.plot_rect_pt.height) as f32) * sy;
    let band_top = (plot_bottom_y + 18.0 * sy).clamp_or_lo(paper_rect.top(), (paper_rect.bottom() - 12.0).max(paper_rect.top()));
    let track_rect = Rect::from_min_max(pos2(paper_rect.left(), band_top), paper_rect.max);

    let track_vis = track_rect.intersect(ov.mat_rect).intersect(ui.clip_rect()).intersect(meta.viewport_rect);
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
                value: Some(json!({ "cohorts": row_count, "ticks": ticks.len() })),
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

fn extract_x_axis_ticks_pt(gs: &GraphSheet, scene: &ChartScene, locale_preset: &crate::i18n::LocalePreset) -> Vec<(f64, f64)> {
    let plot_r = scene.plot_rect_pt;
    let mut ticks = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && (t.anchor_pt.y - (plot_r.bottom() + 10.0)).abs() <= 14.0
            && t.anchor_pt.x >= plot_r.x - 4.0
            && t.anchor_pt.x <= plot_r.right() + 4.0
            && let Some(val) = parse_scene_tick_number(&t.rich.plain_text(), locale_preset)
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

/// Number of Kaplan-Meier "number at risk" rows (one per survival cohort) without materialising per-tick counts.
fn km_cohort_count(gs: &GraphSheet, doc: &ProjectDocument) -> usize {
    match doc.data_sheet(&gs.spec.primary_source_sheet_id).map(|ds| &ds.archetype) {
        Some(curvebook_doc::TableArchetype::Survival(surv)) => surv.cohorts.len(),
        _ => 0,
    }
}

fn render_live_tex_equations(
    ui: &mut egui::Ui,
    ov: &GraphOverlayCtx<'_>,
    scale_xy: (f32, f32),
    equation_hit_bounds: &[Option<RectPt>],
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
) -> Vec<Rect> {
    let GraphOverlayCtx { gs, doc, scene, paper_rect, locale, .. } = *ov;
    let (sx, sy) = scale_xy;
    let mut candidates = Vec::new();
    let mut spatial_items = Vec::new();
    let mut eq_idx = 0usize;

    for (ann_idx, ann) in gs.spec.annotations.iter().enumerate() {
        let GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, mode, bounds_pt, font_size_pt, bordered } = ann else {
            continue;
        };
        let Some(tex) = resolve_live_equation_tex(doc, result_sheet_id, *data_set_index, *mode) else {
            continue;
        };
        if tex.trim().is_empty() {
            continue;
        }
        let eff_bounds = equation_hit_bounds
            .get(ann_idx)
            .copied()
            .unwrap_or_else(|| resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered))
            .unwrap_or_else(|| RectPt::from(*bounds_pt));
        let box_rect = Rect::from_min_size(
            pos2(paper_rect.left() + (eff_bounds.x as f32) * sx, paper_rect.top() + (eff_bounds.y as f32) * sy),
            vec2((eff_bounds.width as f32 * sx).max(16.0), (eff_bounds.height as f32 * sy).max(12.0)),
        );
        let wid = format!("canvas.tex_equation.{eq_idx}");
        spatial_items.push(SpatialCanvasItem { source_index: eq_idx, widget_id: wid.clone(), label: tex.clone(), bounds_pt: eff_bounds });
        candidates.push((wid, tex, box_rect));
        eq_idx += 1;
    }

    let ordered = a11y_spatial::order_with_cues(&spatial_items, [scene.width_pt, scene.height_pt], locale);
    let mut rects = Vec::with_capacity(candidates.len());
    for (pos_idx, cues) in ordered {
        let (wid, tex, box_rect) = &candidates[pos_idx];
        let box_vis = box_rect.intersect(ov.mat_rect).intersect(ui.clip_rect()).intersect(meta.viewport_rect);
        if box_vis.width() >= 2.0 && box_vis.height() >= 2.0 {
            let resp = ui.allocate_rect(box_vis, Sense::hover());
            let ak_tex = cues.format_accessible_label(tex);
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_tex.clone()));
            meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: wid,
                    role: "label",
                    label: tex,
                    command_id: None,
                    value: Some(cues.merge_into_value(json!({ "tex": tex }))),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::FloatingOverlay,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
        rects.push(*box_rect);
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

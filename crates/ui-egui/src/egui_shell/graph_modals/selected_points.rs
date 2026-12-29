//! `Format Selected Points` modal body (`gui-layout-spec.md` §8.11).

use curvebook_math::SafeClamp;
use curvebook_palette::MarkerShape;
use egui::{Color32, CornerRadius, Pos2, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};

use crate::egui_shell::FrameInspectMeta;
use crate::egui_shell::form_ctx::FormCtx;
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::ui_kit::{TooltipMode, TooltipSpec, paint_rect_snapped, show_tooltip_with_mode};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectEntryInput, UiIntent};
use super::helpers::GraphModalCtx;
use super::state::GraphModalEguiState;

fn paint_symbol_glyph(painter: &egui::Painter, center: Pos2, radius: f32, shape: MarkerShape, color: Color32) {
    match shape {
        MarkerShape::Circle => {
            painter.circle_filled(center, radius, color);
        }
        MarkerShape::Square => {
            let rect = egui::Rect::from_center_size(center, Vec2::splat(radius * 1.85));
            painter.rect_filled(rect, CornerRadius::same(1), color);
        }
        MarkerShape::TriangleUp => {
            let pts = vec![
                Pos2::new(center.x, center.y - radius),
                Pos2::new(center.x + radius * 1.05, center.y + radius * 0.85),
                Pos2::new(center.x - radius * 1.05, center.y + radius * 0.85),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        MarkerShape::Diamond => {
            let pts = vec![
                Pos2::new(center.x, center.y - radius * 1.05),
                Pos2::new(center.x + radius * 1.05, center.y),
                Pos2::new(center.x, center.y + radius * 1.05),
                Pos2::new(center.x - radius * 1.05, center.y),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        _ => {
            painter.circle_filled(center, radius, color);
        }
    }
}

pub(super) fn render_format_selected_points_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let mut fp_owned = gctx.app.canvas_dialogs.format_points.clone();
    if fp_owned.selected_points.is_empty() {
        let fallback = crate::modal_predicates::resolve_format_points_fallback_targets(gctx.app);
        if !fallback.is_empty()
            && let Some(gid) = fp_owned.graph_sheet_id.clone()
            && let Some(gs) = gctx.app.document().graph_sheet(&gid)
        {
            fp_owned.set_selected_targets(fallback);
            fp_owned.seed_from_graph_preserving_edits(gs);
            gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(fp_owned.clone())));
        }
    }
    let fp = &fp_owned;
    let tokens = gctx.tokens;
    ui.label(format!("Selected points: {}", fp.selected_points.len()));
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip("Color:", tr(gctx.locale, "tooltip.graph.selected_points.color"));
        for (name, hex, swatch) in [
            ("Black", "#111827", Color32::from_rgb(0x11, 0x18, 0x27)), // design-token-exempt: data-point series color swatch
            ("Red", "#DC2626", Color32::from_rgb(0xDC, 0x26, 0x26)),   // design-token-exempt: data-point series color swatch
            ("Blue", "#2563EB", Color32::from_rgb(0x25, 0x63, 0xEB)),  // design-token-exempt: data-point series color swatch
            ("Green", "#16A34A", Color32::from_rgb(0x16, 0xA3, 0x4A)), // design-token-exempt: data-point series color swatch
            ("Orange", "#EA580C", Color32::from_rgb(0xEA, 0x58, 0x0C)), // design-token-exempt: data-point series color swatch
            ("Purple", "#7C3AED", Color32::from_rgb(0x7C, 0x3A, 0xED)), // design-token-exempt: data-point series color swatch
        ] {
            let selected = fp.color.as_deref() == Some(hex);
            let dim = tokens.metrics.min_hit_target_pt.max(28.0);
            let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(dim), Sense::click());
            let bg = if selected {
                tokens.active_bg
            } else if resp.hovered() {
                tokens.hover_bg
            } else {
                tokens.button_bg
            };
            let stroke = if resp.has_focus() {
                Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
            } else {
                crate::egui_shell::ui_kit::control_stroke(tokens, true, selected, resp.hovered())
            };
            paint_rect_snapped(ui.painter(), rect, CornerRadius::same(tokens.metrics.radius_md), bg, stroke, StrokeKind::Inside);
            ui.painter().circle_filled(rect.center(), 7.5, swatch);
            ui.painter().circle_stroke(rect.center(), 7.5, Stroke::new(1.0, tokens.border));

            let name_owned = name.to_owned();
            resp.widget_info(move || WidgetInfo::selected(egui::Role::Button, true, selected, name_owned.clone()));
            resp = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(name), TooltipMode::ModalAlwaysOpen);
            let wid = format!("fmt_pts.col.{name}");
            gctx.meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "button",
                    label: name,
                    command_id: None,
                    value: Some(serde_json::json!(selected)),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::ModalDialog,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if resp.clicked() {
                let mut next = fp.clone();
                next.color = Some(hex.to_owned());
                next.fill_color = Some(hex.to_owned());
                gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(next)));
            }
        }
    });

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip("Symbol:", tr(gctx.locale, "tooltip.graph.selected_points.symbol"));
        for (lbl, shape) in [
            ("Circle", MarkerShape::Circle),
            ("Square", MarkerShape::Square),
            ("Triangle", MarkerShape::TriangleUp),
            ("Diamond", MarkerShape::Diamond),
        ] {
            let slug = format!("{shape:?}");
            let selected = fp.symbol.as_deref() == Some(slug.as_str());
            let dim = tokens.metrics.min_hit_target_pt.max(28.0);
            let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(dim), Sense::click());
            let bg = if selected {
                tokens.active_bg
            } else if resp.hovered() {
                tokens.hover_bg
            } else {
                tokens.button_bg
            };
            let stroke = if resp.has_focus() {
                Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
            } else {
                crate::egui_shell::ui_kit::control_stroke(tokens, true, selected, resp.hovered())
            };
            paint_rect_snapped(ui.painter(), rect, CornerRadius::same(tokens.metrics.radius_md), bg, stroke, StrokeKind::Inside);
            let glyph_col = if selected { tokens.selected_accent_text() } else { tokens.text_strong };
            paint_symbol_glyph(ui.painter(), rect.center(), 6.5, shape, glyph_col);

            let lbl_owned = lbl.to_owned();
            resp.widget_info(move || WidgetInfo::selected(egui::Role::Button, true, selected, lbl_owned.clone()));
            resp = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(lbl), TooltipMode::ModalAlwaysOpen);
            let wid = format!("fmt_pts.sym.{lbl}");
            gctx.meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "button",
                    label: lbl,
                    command_id: None,
                    value: Some(serde_json::json!(selected)),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::ModalDialog,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if resp.clicked() {
                let mut next = fp.clone();
                next.symbol = Some(slug);
                gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(next)));
            }
        }
    });

    ui.add_space(6.0);
    state.pts_size_spinner.refuse_out_of_range = true;
    let size_cfg = ScrubUnitFieldConfig {
        step_per_pt: 0.5,
        decimals: 1,
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("fmt_pts.size", "Point Size", 2.0, 24.0)
    };
    let size_out = render_scrub_unit_field(ui, fp.size_pt.unwrap_or(5.0), &mut state.pts_size_spinner, size_cfg, gctx.tokens, gctx.meta);
    if let Some(val) = size_out.committed_value {
        let mut next = fp.clone();
        next.size_pt = Some(val.clamp_or_lo(0.5, 144.0));
        gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(next)));
    }

    state.pts_border_spinner.refuse_out_of_range = true;
    let bw_cfg = ScrubUnitFieldConfig {
        step_per_pt: 0.25,
        decimals: 2,
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("fmt_pts.border", "Border Width", 0.0, 6.0)
    };
    let bw_out = render_scrub_unit_field(ui, fp.border_width_pt.unwrap_or(1.0), &mut state.pts_border_spinner, bw_cfg, gctx.tokens, gctx.meta);
    if let Some(val) = bw_out.committed_value {
        let mut next = fp.clone();
        next.border_width_pt = Some(val.clamp_or_lo(0.0, 48.0));
        gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(next)));
    }

    ui.add_space(4.0);
    let visible = !fp.hidden.unwrap_or(false);
    let show_lbl = tr(gctx.locale, "selected_points.show_selected");
    let hidden_tip = tr(gctx.locale, "tooltip.graph.selected_points.hidden");
    if gctx.form(ui).modal_checkbox_with_tooltip("fmt_pts.hidden", show_lbl, visible, &ControlEnablement::enabled(), hidden_tip) {
        let mut next = fp.clone();
        next.hidden = Some(visible);
        gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(next)));
    }

    let clear_lbl = tr(gctx.locale, "selected_points.clear_overrides");
    let clear_tip = tr(gctx.locale, "tooltip.graph.selected_points.clear");
    if gctx.form(ui).modal_checkbox_with_tooltip("fmt_pts.clear", clear_lbl, fp.clear_overrides, &ControlEnablement::enabled(), clear_tip) {
        let mut next = fp.clone();
        next.clear_overrides = !fp.clear_overrides;
        gctx.intents.push(UiIntent::UpdateFormatSelectedPointsState(Box::new(next)));
    }
}

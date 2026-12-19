//! Shared layout bounds, button/tab wrappers, and inspection-recording helpers for `app_modals`.

use curvebook_math::SafeClamp;
use egui::{Context, Response, Stroke, Ui};

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::{ButtonRole, TooltipMode, TooltipSpec, egui_button, show_tooltip_with_mode};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;

pub(super) struct AppBtn<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<&'a str>,
}

pub(super) fn render_modal_close_x_button(ui: &mut Ui, widget_id: &str, close_lbl: &str, tokens: &Tokens, meta: &mut FrameInspectMeta) -> bool {
    let close_dim = tokens.metrics.min_hit_target_pt;
    let spacer = (ui.available_width() - close_dim).max(tokens.metrics.space_sm);
    ui.add_space(spacer);
    let (close_rect, close_resp) = ui.allocate_exact_size(egui::Vec2::splat(close_dim), egui::Sense::click());
    if close_resp.hovered() || close_resp.has_focus() {
        let border = if close_resp.has_focus() { Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring) } else { Stroke::NONE };
        ui.painter().rect(close_rect, egui::CornerRadius::same(tokens.metrics.radius_md), tokens.hover_bg, border, egui::StrokeKind::Inside);
    }
    let fg = if close_resp.hovered() { tokens.text_primary } else { tokens.text_muted };
    super::super::icons::paint_icon_at(
        ui.painter(),
        close_rect.center(),
        super::super::icons::ICON_INLINE_PT,
        super::super::icons::IconId::X,
        super::super::icons::IconWeight::Regular,
        fg,
    );
    let close_a11y = close_lbl.to_owned();
    close_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, close_a11y.clone()));
    FormCtx::modal(ui, tokens, meta).record_if_visible(&close_resp, crate::egui_shell::FrameInspectEntryInput::new(widget_id, "button", close_lbl));
    close_resp.clicked()
}

// ============================================================================
// Shared Layout Bounds, Recording & Localization Helpers
// ============================================================================

pub(super) fn modal_bounds(ctx: &Context, preferred_w: f32) -> (f32, f32, f32) {
    let screen = ctx.content_rect();
    let max_w = (screen.width() - 28.0).clamp_or_lo(260.0, 920.0);
    let max_h = (screen.height() - 28.0).clamp_or_lo(220.0, 640.0);
    let inner_w = max_w.min(preferred_w).max(260.0);
    let body_w = (inner_w - 28.0).max(180.0);
    (inner_w, max_h, body_w)
}

fn app_button_with_role(ui: &mut Ui, meta: &mut FrameInspectMeta, entry: AppBtn<'_>, role: ButtonRole, primary: bool, tokens: &Tokens) -> Response {
    let label_text: egui::WidgetText = if primary && entry.enabled {
        egui::RichText::new(entry.label).color(tokens.on_accent).into()
    } else if role == ButtonRole::DestructiveSecondary && entry.enabled {
        egui::RichText::new(entry.label).color(tokens.error).into()
    } else {
        entry.label.into()
    };
    let is_selected_pill = entry.selected && !primary;
    let btn = egui_button(ui, label_text, role, is_selected_pill);
    let mut resp = ui.add_enabled(entry.enabled, btn);
    if is_selected_pill {
        let lbl = entry.label.to_owned();
        let enabled = entry.enabled;
        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, true, lbl.clone()));
    }
    if let Some(reason) = entry.disabled_reason {
        resp = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(entry.label).with_disabled_reason(reason), TooltipMode::ModalAlwaysOpen);
    }
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() > 0.0 && clipped.height() > 0.0 {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: entry.widget_id,
                role: "button",
                label: entry.label,
                command_id: entry.command_id,
                value: Some(serde_json::json!(entry.selected)),
                enabled: entry.enabled,
                disabled_reason: entry.disabled_reason,
                z_layer: ZLayer::ModalDialog,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    resp
}
pub(super) fn app_button(ui: &mut Ui, meta: &mut FrameInspectMeta, entry: AppBtn<'_>, tokens: &Tokens) -> Response {
    let primary =
        entry.selected && matches!(entry.widget_id, "modal.ok" | "dialog.button.save" | "dialog.button.save_as" | "import_project_mode.merge");
    let role = if primary && entry.enabled {
        ButtonRole::Primary
    } else if entry.selected {
        ButtonRole::Toggle
    } else {
        ButtonRole::Secondary
    };
    app_button_with_role(ui, meta, entry, role, primary, tokens)
}

pub(super) fn app_button_with_tooltip(ui: &mut Ui, meta: &mut FrameInspectMeta, entry: AppBtn<'_>, tokens: &Tokens, tooltip: &str) -> Response {
    let enabled = entry.enabled;
    let label = entry.label;
    let resp = app_button(ui, meta, entry, tokens);
    if enabled && !tooltip.trim().is_empty() {
        show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(label).with_summary(tooltip), TooltipMode::ModalAlwaysOpen)
    } else {
        resp
    }
}

pub(super) fn modal_label_with_tooltip(ui: &mut Ui, tokens: &Tokens, label: &str, tooltip: &str) {
    let resp = ui.add(egui::Label::new(label).sense(egui::Sense::hover()));
    let title = label.trim_end_matches([':', '：', ' ']);
    let _ = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(title).with_summary(tooltip), TooltipMode::ModalAlwaysOpen);
}

pub(super) fn app_destructive_button(ui: &mut Ui, meta: &mut FrameInspectMeta, entry: AppBtn<'_>, tokens: &Tokens) -> Response {
    app_button_with_role(ui, meta, entry, ButtonRole::DestructiveSecondary, false, tokens)
}

fn estimate_egui_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font, ui.visuals().text_color()).size().x;
    (text_w + ui.spacing().button_padding.x * 2.0).max(ui.spacing().interact_size.x)
}

#[allow(clippy::too_many_arguments, clippy::cast_precision_loss)]
pub(super) fn render_trailing_modal_footer<S>(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    body_w: f32,
    leading_labels: &[&str],
    trailing_labels: &[&str],
    tokens: &Tokens,
    state: &mut S,
    render_leading: impl FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    render_trailing: impl FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
) {
    let item_gap = ui.spacing().item_spacing.x;
    let group_width = |labels: &[&str]| -> f32 {
        if labels.is_empty() {
            0.0
        } else {
            let sum: f32 = labels.iter().map(|lbl| estimate_egui_button_width(ui, lbl)).sum();
            sum + item_gap * (labels.len().saturating_sub(1) as f32)
        }
    };
    let leading_w = group_width(leading_labels);
    let trailing_w = group_width(trailing_labels);
    let min_sep = if leading_labels.is_empty() { 0.0 } else { tokens.metrics.space_lg.max(item_gap) };
    let fits_single_row = leading_labels.is_empty() || (leading_w + min_sep + trailing_w <= body_w);
    if fits_single_row {
        ui.allocate_ui(egui::Vec2::new(body_w, tokens.metrics.min_hit_target_pt), |ui| {
            ui.horizontal(|ui| {
                if !leading_labels.is_empty() {
                    render_leading(ui, meta, state);
                }
                let spacer = (ui.available_width() - trailing_w).max(min_sep);
                if spacer > 0.0 {
                    ui.add_space(spacer);
                }
                render_trailing(ui, meta, state);
            });
        });
    } else {
        ui.vertical(|ui| {
            ui.set_max_width(body_w);
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(body_w);
                render_leading(ui, meta, state);
            });
            ui.add_space(tokens.metrics.space_sm);
            ui.allocate_ui(egui::Vec2::new(body_w, tokens.metrics.min_hit_target_pt), |ui| {
                ui.horizontal(|ui| {
                    let spacer = (ui.available_width() - trailing_w).max(0.0);
                    if spacer > 0.0 {
                        ui.add_space(spacer);
                    }
                    render_trailing(ui, meta, state);
                });
            });
        });
    }
}

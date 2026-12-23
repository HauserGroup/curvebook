//! Shared layout bounds, button/tab wrappers, and inspection-recording helpers for `app_modals`.

use curvebook_math::SafeClamp;
use egui::{Context, Response, Ui};

use super::super::ui_kit::{ButtonRole, TooltipMode, TooltipSpec, egui_button, show_tooltip_with_mode};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;

/// Explicit visual hierarchy role for [`AppBtn`] (`H1`, `V2.3`, `V3.6`, `I4.1`).
///
/// Replaces the legacy 4-ID primary allowlist so every modal explicitly distinguishes primary
/// commit CTAs, dialog-footer secondary actions, body ghost actions, and selectable toggles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AppBtnRole {
    /// Primary commit CTA (`ButtonRole::Primary`; accented fill with `on_accent` ink).
    Primary,
    /// Dialog-footer secondary action (`ButtonRole::Secondary`; dialog footers only per `§7`).
    FooterSecondary,
    /// Non-footer body action (`ButtonRole::Ghost`; transparent at rest per `V3.6`).
    Ghost,
    /// Selectable body toggle/option (`ButtonRole::Toggle` when selected, `ButtonRole::Ghost` at rest).
    Toggle,
}

pub(super) struct AppBtn<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<&'a str>,
    pub(super) role: AppBtnRole,
}

// ============================================================================
// Shared Layout Bounds, Recording & Localization Helpers
// ============================================================================

pub(super) fn modal_bounds(ctx: &Context, preferred_w: f32) -> (f32, f32, f32) {
    let screen = ctx.content_rect();
    // Reserve `show_modal_shell`'s `space_lg * 2` (`32 pt`) outer frame padding plus `16 pt`
    // viewport breathing room so modals stay strictly inside tight/high-DPI viewports.
    let max_w = (screen.width() - 48.0).clamp_or_lo(260.0, 920.0);
    let max_h = (screen.height() - 48.0).clamp_or_lo(220.0, 640.0);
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
    let is_selected_pill = entry.role == AppBtnRole::Toggle && entry.selected;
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
    let primary = entry.role == AppBtnRole::Primary;
    let role = match entry.role {
        AppBtnRole::Primary => {
            if entry.enabled {
                ButtonRole::Primary
            } else {
                ButtonRole::Secondary
            }
        }
        AppBtnRole::FooterSecondary => ButtonRole::Secondary,
        AppBtnRole::Ghost => ButtonRole::Ghost,
        AppBtnRole::Toggle => {
            if entry.selected {
                ButtonRole::Toggle
            } else {
                ButtonRole::Ghost
            }
        }
    };
    app_button_with_role(ui, meta, entry, role, primary, tokens)
}

pub(super) fn app_button_with_tooltip(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    entry: AppBtn<'_>,
    tokens: &Tokens,
    tooltip: &str,
) -> Response {
    let (label, enabled) = (entry.label, entry.enabled);
    let resp = app_button(ui, meta, entry, tokens);
    super::super::form_ctx::FormCtx::modal(ui, tokens, meta).attach_button_tooltip(resp, label, enabled, tooltip)
}

pub(super) fn app_destructive_button(ui: &mut Ui, meta: &mut FrameInspectMeta, entry: AppBtn<'_>, tokens: &Tokens) -> Response {
    app_button_with_role(ui, meta, entry, ButtonRole::DestructiveSecondary, false, tokens)
}

fn estimate_egui_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font, ui.visuals().text_color()).size().x;
    (text_w + ui.spacing().button_padding.x * 2.0).max(ui.spacing().interact_size.x)
}

pub(super) struct TrailingModalFooterSpec<'a> {
    pub(super) body_w: f32,
    pub(super) leading_labels: &'a [&'a str],
    pub(super) trailing_labels: &'a [&'a str],
    pub(super) tokens: &'a Tokens,
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn render_trailing_modal_footer<S>(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    spec: TrailingModalFooterSpec<'_>,
    state: &mut S,
    render_leading: impl FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    render_trailing: impl FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
) {
    let TrailingModalFooterSpec { body_w, leading_labels, trailing_labels, tokens } = spec;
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

#[cfg(test)]
mod tests {
    use super::{AppBtn, AppBtnRole, app_button};
    use crate::egui_shell::{FrameInspectMeta, Tokens};

    fn has_rect_fill(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32) -> bool {
        fn walk(s: &egui::Shape, fill: egui::Color32) -> bool {
            match s {
                egui::Shape::Rect(r) => r.fill == fill,
                egui::Shape::Vec(v) => v.iter().any(|c| walk(c, fill)),
                _ => false,
            }
        }
        shapes.iter().any(|cs| walk(&cs.shape, fill))
    }

    #[test]
    fn h1_app_btn_role_primary_renders_accent_without_id_allowlist() {
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        tokens.apply_to_ctx(&ctx);
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 120.0))), ..Default::default() },
            |ui| {
                let _ = app_button(
                    ui,
                    &mut meta,
                    AppBtn {
                        widget_id: "export_office.commit_custom",
                        label: "Export Slides",
                        command_id: None,
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                        role: AppBtnRole::Primary,
                    },
                    &tokens,
                );
                let _ = app_button(
                    ui,
                    &mut meta,
                    AppBtn {
                        widget_id: "body.ghost_action",
                        label: "Refresh",
                        command_id: None,
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                        role: AppBtnRole::Ghost,
                    },
                    &tokens,
                );
            },
        );
        assert!(has_rect_fill(&out.shapes, tokens.accent_strong), "AppBtnRole::Primary must render accent_strong fill");
        assert!(!has_rect_fill(&out.shapes, tokens.button_bg), "Primary + Ghost buttons must not paint resting button_bg fill");
        out.textures_delta.clear();
    }
}

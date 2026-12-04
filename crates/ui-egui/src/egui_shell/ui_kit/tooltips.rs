//! Structured 3-band hover tooltips and no-echo dismissal helpers for `ui_kit` (`R20.21`).

use curvebook_math::SafeClamp;
use egui::{Color32, Context, CornerRadius, FontId, Response, Sense, Stroke, Ui, Vec2};

use crate::egui_shell::Tokens;

/// Tooltip presentation mode for [`styled_button`], [`choice_row`], and [`link_button`].
#[derive(Debug, Clone, Copy)]
pub enum TooltipMode {
    /// Standard `resp.on_hover_text` (or `on_disabled_hover_text` when the parent `Ui` is disabled).
    Standard,
    /// Immediate modal-safe `Tooltip::always_open` (avoids outer `ScrollArea` hover swallowing).
    ModalAlwaysOpen,
}

/// Canonical 3-band structured hover tooltip specification (`R20.21`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TooltipSpec<'a> {
    /// Primary strong title (Band 1 left).
    pub title: &'a str,
    /// Optional platform-formatted shortcut keycap pill (`11.5 pt`, Band 1 right).
    pub shortcut: Option<&'a str>,
    /// Optional concise single-line muted body explanation or precision readout (Band 2).
    pub summary: Option<&'a str>,
    /// Optional actionable disabled reason footer shown when a control is disabled (Band 3).
    pub disabled_reason: Option<&'a str>,
}

impl<'a> TooltipSpec<'a> {
    #[must_use]
    pub const fn new(title: &'a str) -> Self {
        Self { title, shortcut: None, summary: None, disabled_reason: None }
    }

    #[must_use]
    pub const fn with_shortcut(mut self, shortcut: &'a str) -> Self {
        self.shortcut = Some(shortcut);
        self
    }

    #[must_use]
    pub const fn with_summary(mut self, summary: &'a str) -> Self {
        self.summary = Some(summary);
        self
    }

    #[must_use]
    pub const fn with_disabled_reason(mut self, disabled_reason: &'a str) -> Self {
        self.disabled_reason = Some(disabled_reason);
        self
    }
}

#[derive(Clone, Copy)]
struct CleanedTooltip<'a> {
    title: &'a str,
    shortcut: Option<&'a str>,
    summary: Option<&'a str>,
    disabled_reason: Option<&'a str>,
}

fn clean_opt(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

fn clean_tooltip_spec(spec: TooltipSpec<'_>) -> Option<CleanedTooltip<'_>> {
    let title = spec.title.trim();
    let shortcut = clean_opt(spec.shortcut);
    let mut summary = clean_opt(spec.summary);
    let disabled_reason = clean_opt(spec.disabled_reason);
    if let Some(body) = summary
        && !title.is_empty()
        && body.eq_ignore_ascii_case(title)
    {
        summary = None;
    }
    if title.is_empty() && summary.is_none() && disabled_reason.is_none() {
        return None;
    }
    Some(CleanedTooltip { title, shortcut, summary, disabled_reason })
}

fn is_self_explanatory_label(label: &str) -> bool {
    let t = label.trim();
    matches!(t, "OK" | "Ok" | "Cancel" | "Close" | "Apply" | "Done" | "Yes" | "No" | "Dismiss")
}

/// Returns `true` when `spec` merely echoes an unclipped self-explanatory `control_label`
/// without adding a shortcut, non-echo summary, or disabled reason (`R20.21` no-echo invariant).
#[must_use]
pub(crate) fn is_echo_tooltip(control_label: &str, ellipsized: bool, spec: &TooltipSpec<'_>) -> bool {
    if ellipsized {
        return false;
    }
    let Some(cleaned) = clean_tooltip_spec(*spec) else {
        return true;
    };
    if cleaned.shortcut.is_some() || cleaned.disabled_reason.is_some() {
        return false;
    }
    let ctrl_trimmed = control_label.trim();
    if let Some(body) = cleaned.summary {
        return body.eq_ignore_ascii_case(ctrl_trimmed) || (is_self_explanatory_label(ctrl_trimmed) && body.eq_ignore_ascii_case(ctrl_trimmed));
    }
    cleaned.title.is_empty() || cleaned.title.eq_ignore_ascii_case(ctrl_trimmed) || is_self_explanatory_label(ctrl_trimmed)
}

/// Dismiss hover tooltips immediately when pointer buttons are held/pressed, scrolling occurs, or dragging starts.
#[must_use]
pub(crate) fn should_dismiss_tooltip(ctx: &Context, resp: &Response) -> bool {
    resp.dragged()
        || ctx.input(|i| {
            i.pointer.any_down()
                || i.pointer.any_pressed()
                || i.smooth_scroll_delta.length_sq() > 0.25
                || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))
                || i.pointer.is_decidedly_dragging()
        })
}

fn paint_tooltip_shortcut_pill(ui: &mut Ui, tokens: &Tokens, shortcut: &str) {
    let m = tokens.metrics;
    let pad_x = m.space_xs as i8 + 1;
    let pad_y = m.space_xxs as i8;
    let border = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.border } else { Color32::TRANSPARENT };
    let fill = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.surface_recessed } else { Color32::TRANSPARENT };
    egui::Frame::NONE
        .fill(fill)
        .stroke(if border == Color32::TRANSPARENT { Stroke::NONE } else { Stroke::new(m.stroke_thin_pt, border) })
        .corner_radius(CornerRadius::same(m.radius_sm))
        .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(shortcut).size(super::super::fonts::SHORTCUT_PILL_FONT_PT).color(tokens.text_muted));
        });
}

fn render_tooltip_card(ui: &mut Ui, tokens: &Tokens, cleaned: CleanedTooltip<'_>) {
    let m = tokens.metrics;
    let max_w = (ui.style().spacing.tooltip_width).clamp_or_lo(300.0, 320.0);
    ui.set_max_width(max_w);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = m.space_xs;
        if !cleaned.title.is_empty() || cleaned.shortcut.is_some() {
            if let Some(sc) = cleaned.shortcut {
                let sc_font = FontId::proportional(super::super::fonts::SHORTCUT_PILL_FONT_PT);
                let sc_galley = ui.painter().layout_no_wrap(sc.to_owned(), sc_font, tokens.text_primary);
                let pill_w = sc_galley.size().x + m.space_sm * 2.0 + m.stroke_thin_pt * 2.0;
                let title_cap = (max_w - pill_w - m.space_md).max(m.min_hit_target_pt * 3.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = m.space_md;
                    if !cleaned.title.is_empty() {
                        ui.scope(|ui| {
                            ui.set_max_width(title_cap);
                            ui.add(
                                egui::Label::new(egui::RichText::new(cleaned.title).size(m.font_ui_body_pt).strong().color(tokens.text_strong))
                                    .wrap(),
                            );
                        });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        paint_tooltip_shortcut_pill(ui, tokens, sc);
                    });
                });
            } else {
                ui.add(egui::Label::new(egui::RichText::new(cleaned.title).size(m.font_ui_body_pt).strong().color(tokens.text_strong)).wrap());
            }
        }
        if let Some(body) = cleaned.summary {
            ui.add(egui::Label::new(egui::RichText::new(body).size(m.font_ui_small_pt).color(tokens.text_muted)).wrap());
        }
        if let Some(reason) = cleaned.disabled_reason {
            let div_w = ui.available_width().max(m.min_hit_target_pt);
            let (div_rect, _) = ui.allocate_exact_size(Vec2::new(div_w, m.stroke_thin_pt), Sense::hover());
            super::paint_hline_snapped(
                ui.painter(),
                div_rect.left(),
                div_rect.right(),
                div_rect.center().y,
                Stroke::new(m.stroke_thin_pt, tokens.divider),
            );
            ui.add(egui::Label::new(egui::RichText::new(reason).size(m.font_ui_small_pt).color(tokens.text_muted)).wrap());
        }
    });
}

/// Attach a token-styled 3-band structured hover tooltip onto `resp` (`R20.21`).
///
/// Respects the global `450 ms` `tooltip_delay`, dismisses immediately on click/scroll/drag,
/// strips Band 2 if it merely repeats `title`, and exposes each text band to AccessKit `Role::Tooltip`.
pub(crate) fn show_tooltip(resp: &Response, tokens: &Tokens, spec: TooltipSpec<'_>) -> Response {
    show_tooltip_with_mode(resp, tokens, spec, TooltipMode::Standard)
}

/// Attach `spec` unless it violates the no-echo invariant for `(control_label, ellipsized)`.
pub(crate) fn show_tooltip_for_control(resp: &Response, tokens: &Tokens, control_label: &str, ellipsized: bool, spec: TooltipSpec<'_>) -> Response {
    show_tooltip_for_control_with_mode(resp, tokens, control_label, ellipsized, spec, TooltipMode::Standard)
}

pub(super) fn show_tooltip_for_control_with_mode(
    resp: &Response,
    tokens: &Tokens,
    control_label: &str,
    ellipsized: bool,
    spec: TooltipSpec<'_>,
    mode: TooltipMode,
) -> Response {
    if is_echo_tooltip(control_label, ellipsized, &spec) {
        return resp.clone();
    }
    show_tooltip_with_mode(resp, tokens, spec, mode)
}

/// Render a token-styled structured floating tooltip card at `anchor` (for Graph Canvas point dwell readouts).
pub(crate) fn show_floating_tooltip(
    ctx: &Context,
    layer_id: egui::LayerId,
    id: egui::Id,
    anchor: egui::PopupAnchor,
    tokens: &Tokens,
    spec: TooltipSpec<'_>,
) {
    let Some(cleaned) = clean_tooltip_spec(spec) else {
        return;
    };
    egui::Tooltip::always_open(ctx.clone(), layer_id, id, anchor).show(|ui| {
        render_tooltip_card(ui, tokens, cleaned);
    });
}

fn show_tooltip_with_mode(resp: &Response, tokens: &Tokens, spec: TooltipSpec<'_>, mode: TooltipMode) -> Response {
    let Some(cleaned) = clean_tooltip_spec(spec) else {
        return resp.clone();
    };
    if should_dismiss_tooltip(&resp.ctx, resp) {
        return resp.clone();
    }
    let in_open_popup_layer = resp.layer_id.order == egui::Order::Foreground && egui::Popup::is_any_open(&resp.ctx);
    let use_always_open = matches!(mode, TooltipMode::ModalAlwaysOpen) || in_open_popup_layer;
    if !use_always_open {
        let r = resp.clone();
        if r.enabled() {
            return r.on_hover_ui(|ui| render_tooltip_card(ui, tokens, cleaned));
        }
        return r.on_disabled_hover_ui(|ui| render_tooltip_card(ui, tokens, cleaned));
    }
    let delay = resp.ctx.global_style().interaction.tooltip_delay;
    let (any_down, is_still, since_move, since_scroll) =
        resp.ctx.input(|i| (i.pointer.any_down(), i.pointer.is_still(), i.pointer.time_since_last_movement(), i.time_since_last_scroll()));
    let elapsed = since_move.min(since_scroll);
    if resp.hovered() && !any_down && is_still {
        if elapsed >= delay {
            let anchor =
                if matches!(mode, TooltipMode::ModalAlwaysOpen) { egui::PopupAnchor::Pointer } else { egui::PopupAnchor::ParentRect(resp.rect) };
            egui::Tooltip::always_open(resp.ctx.clone(), resp.layer_id, resp.id.with("hover_tooltip"), anchor)
                .show(|ui| render_tooltip_card(ui, tokens, cleaned));
        } else {
            resp.ctx.request_repaint_after_secs((delay - elapsed).max(0.0));
        }
    }
    resp.clone()
}

fn resolve_structured_tooltip<'a>(
    enabled: bool,
    disabled_reason: Option<&'a str>,
    ellipsized: bool,
    label: &'a str,
    custom_tip: Option<&'a str>,
) -> Option<TooltipSpec<'a>> {
    let summary = custom_tip.map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case(label.trim()));
    if !enabled {
        let reason = disabled_reason.map(str::trim).filter(|s| !s.is_empty());
        if reason.is_none() && summary.is_none() {
            return None;
        }
        let mut spec = TooltipSpec::new(label);
        if let Some(body) = summary {
            spec = spec.with_summary(body);
        }
        if let Some(r) = reason {
            spec = spec.with_disabled_reason(r);
        }
        return Some(spec);
    }
    if ellipsized {
        let mut spec = TooltipSpec::new(label);
        if let Some(body) = summary {
            spec = spec.with_summary(body);
        }
        return Some(spec);
    }
    summary.map(|body| TooltipSpec::new(label).with_summary(body))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_resolved_tooltip(
    _ui: &Ui,
    tokens: &Tokens,
    resp: Response,
    enabled: bool,
    disabled_reason: Option<&str>,
    ellipsized: bool,
    label: &str,
    custom_tip: Option<&str>,
    mode: TooltipMode,
) -> Response {
    let Some(spec) = resolve_structured_tooltip(enabled, disabled_reason, ellipsized, label, custom_tip) else {
        return resp;
    };
    show_tooltip_for_control_with_mode(&resp, tokens, label, ellipsized, spec, mode)
}

//! Modal inspection recorders, modal buttons/tabs, scrolled modal shell, link buttons, and analysis footers.

use super::{
    ActionRank, ButtonRole, ButtonSpec, ButtonWidth, Color32, Context, ControlEnablement, CornerRadius, FontId, FrameInspectEntryInput,
    FrameInspectMeta, ModalCaptureReport, ModalCaptureSpec, Pos2, Response, Role, ScrollBarVisibility, Sense, Stroke, StrokeKind, Tokens,
    TooltipMode, TooltipSpec, Ui, Value, Vec2, WidgetInfo, ZLayer, apply_platform_scroll_style, button, control_stroke, egui_button, elided_galley,
    finalize_egui_modal_response, json, paint_focus_ring_snapped, paint_rect_snapped, show_resolved_tooltip, show_tooltip,
    show_tooltip_for_control_with_mode, tr,
};

/// Record a widget in `meta` only when its interaction rect is visible in `ui.clip_rect()` and `meta.viewport_rect`.
pub(in crate::egui_shell) fn record_visible_viewport(ui: &Ui, meta: &mut FrameInspectMeta, resp: &Response, input: FrameInspectEntryInput<'_>) {
    let clipped = if meta.viewport_rect.is_positive() {
        resp.interact_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect)
    } else {
        resp.interact_rect.intersect(ui.clip_rect())
    };
    if clipped.is_positive() {
        meta.record_response(ui, resp, input);
    }
}

pub(super) fn record_visible_viewport_ranked(
    ui: &Ui,
    meta: &mut FrameInspectMeta,
    resp: &Response,
    input: FrameInspectEntryInput<'_>,
    rank: ActionRank,
) {
    let clipped = if meta.viewport_rect.is_positive() {
        resp.interact_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect)
    } else {
        resp.interact_rect.intersect(ui.clip_rect())
    };
    if clipped.is_positive() {
        meta.record_ranked_response(ui, resp, input, rank);
    }
}

/// Record a widget in `meta` only when its interaction rect intersects `ui.clip_rect()`.
pub(in crate::egui_shell) fn record_if_visible(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, input: FrameInspectEntryInput<'_>) {
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() > 0.0 && clipped.height() > 0.0 {
        meta.record_response(ui, resp, input);
    }
}

/// Shared selectable pill button used across import/transform modals.
pub(in crate::egui_shell) fn choice_pill(ui: &mut Ui, tokens: &Tokens, label: &str, selected: bool, enabled: bool) -> Response {
    let mut text = egui::RichText::new(label);
    if selected {
        text = text.color(tokens.text_strong).strong();
    }
    ui.add_enabled(enabled, egui_button(ui, text, ButtonRole::Toggle, selected))
}

/// Configuration for [`modal_button`] (shared by `app_modals` and `graph_modals`).
pub(in crate::egui_shell) struct ModalButtonSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub command_id: Option<&'a str>,
    pub selected: bool,
    pub primary: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub ranked: bool,
}

/// Render an `egui::Button` for modal dialogs with `R15.10` token styling and `FrameInspectMeta` recording.
pub(in crate::egui_shell) fn modal_button(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ModalButtonSpec<'_>, tokens: &Tokens) -> Response {
    let btn = if spec.primary && spec.enabled {
        egui_button(ui, egui::RichText::new(spec.label).color(tokens.on_accent), ButtonRole::Primary, false)
    } else if spec.selected {
        egui_button(ui, spec.label, ButtonRole::Toggle, true)
    } else {
        egui_button(ui, spec.label, ButtonRole::Secondary, false)
    };
    let mut resp = ui.add_enabled(spec.enabled, btn);
    if let Some(reason) = spec.disabled_reason {
        resp = show_tooltip(&resp, tokens, TooltipSpec::new(spec.label).with_disabled_reason(reason));
    }
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() > 0.0 && clipped.height() > 0.0 {
        let entry = FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "button",
            label: spec.label,
            command_id: spec.command_id,
            value: Some(json!({ "selected": spec.selected })),
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        };
        if spec.ranked {
            let rank = if spec.primary { ActionRank::Primary } else { ActionRank::Secondary };
            meta.record_ranked_response(ui, &resp, entry, rank);
        } else {
            meta.record_response(ui, &resp, entry);
        }
    }
    resp
}

/// Draw a dashed 4 pt / 3 pt rectangular outline around `rect` (used for High Contrast unfocused emphasis).
pub(in crate::egui_shell) fn paint_dashed_rect_stroke(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke) {
    let r = rect.shrink(stroke.width * 0.5);
    if r.width() <= 0.0 || r.height() <= 0.0 {
        return;
    }
    let dash = 4.0_f32;
    let step = dash + 3.0_f32;
    let edges =
        [(r.left_top(), r.right_top()), (r.right_top(), r.right_bottom()), (r.right_bottom(), r.left_bottom()), (r.left_bottom(), r.left_top())];
    for (p0, p1) in edges {
        let delta = p1 - p0;
        let len = delta.length();
        if len <= f32::EPSILON {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let t1 = (t + dash).min(len);
            painter.line_segment([p0 + dir * t, p0 + dir * t1], stroke);
            t += step;
        }
    }
}

/// Render a borderless underline tab button of width `width_pt` with active `2.0 pt` accent underline.
#[allow(clippy::too_many_arguments)]
pub(in crate::egui_shell) fn underline_tab_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    width_pt: f32,
    height_pt: f32,
    selected: bool,
    enabled: bool,
    value: Option<serde_json::Value>,
) -> (Response, bool) {
    let desired = egui::vec2(width_pt.max(tokens.metrics.min_hit_target_pt), height_pt.max(tokens.metrics.min_hit_target_pt));
    let (rect, mut resp) = ui.allocate_exact_size(desired, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let hovered = enabled && resp.hovered();
    if ui.is_rect_visible(rect) {
        let bg = if hovered { tokens.hover_bg } else { Color32::TRANSPARENT };
        if bg != Color32::TRANSPARENT {
            paint_rect_snapped(ui.painter(), rect, CornerRadius::same(tokens.metrics.radius_sm), bg, Stroke::NONE, StrokeKind::Inside);
        }
        let text_color = if !enabled {
            tokens.text_disabled
        } else if selected {
            tokens.text_strong
        } else if hovered {
            tokens.text_primary
        } else {
            tokens.text_muted
        };
        let font_id = if selected && crate::egui_shell::fonts::has_bold_font(ui.ctx()) {
            FontId::new(tokens.metrics.font_ui_body_pt, egui::FontFamily::Name(crate::egui_shell::fonts::BOLD_FONT_FAMILY.into()))
        } else {
            FontId::proportional(tokens.metrics.font_ui_body_pt)
        };
        let pad_x = tokens.metrics.space_sm.max(8.0);
        let max_text_w = (rect.width() - pad_x * 2.0).max(8.0);
        let (galley, elided) = elided_galley(ui.painter(), label, font_id, text_color, max_text_w, false);
        let text_pos = egui::Pos2::new(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, text_color);
        if selected {
            let line_h = tokens.metrics.stroke_focus_pt;
            let bar_rect = egui::Rect::from_min_max(
                egui::Pos2::new(rect.left() + pad_x * 0.5, rect.bottom() - line_h),
                egui::Pos2::new(rect.right() - pad_x * 0.5, rect.bottom()),
            );
            paint_rect_snapped(ui.painter(), bar_rect, CornerRadius::ZERO, tokens.accent, Stroke::NONE, StrokeKind::Inside);
        }
        if elided {
            resp = show_tooltip(&resp, tokens, TooltipSpec::new(label));
        }
        resp.widget_info(|| WidgetInfo::selected(Role::Tab, enabled, selected, label));
        record_if_visible(
            ui,
            &resp,
            meta,
            FrameInspectEntryInput {
                widget_id,
                role: "tab",
                label,
                command_id: None,
                value: Some(value.unwrap_or_else(|| json!({ "selected": selected }))),
                enabled,
                disabled_reason: (!enabled).then_some("disabled"),
                z_layer: ZLayer::Workspace,
                ellipsized: elided,
                full_label: elided.then_some(label),
            },
        );
    } else {
        resp.widget_info(|| WidgetInfo::selected(Role::Tab, enabled, selected, label));
    }
    let clicked = enabled && resp.clicked();
    (resp, clicked)
}

/// Render a modal tab button with `Role::Tab` AccessKit info and `FrameInspectMeta` recording.
pub(in crate::egui_shell) fn modal_tab(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    tokens: &Tokens,
) -> Response {
    let resting_fill = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.surface_card } else { Color32::TRANSPARENT };
    let btn =
        egui::Button::new(label).fill(if selected { tokens.active_bg } else { resting_fill }).stroke(control_stroke(tokens, true, selected, false));
    let resp = ui.add(btn);
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    record_if_visible(
        ui,
        &resp,
        meta,
        FrameInspectEntryInput {
            widget_id,
            role: "tab",
            label,
            command_id: None,
            value: Some(json!({ "selected": selected })),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
    resp
}

/// Record a modal checkbox response into `meta` when visible.
pub(in crate::egui_shell) fn record_modal_checkbox(
    ui: &Ui,
    resp: &Response,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    checked: bool,
) {
    record_modal_checkbox_enabled(ui, resp, meta, widget_id, label, checked, true, None);
}

/// Record a modal checkbox response with explicit enablement metadata when visible.
#[allow(clippy::too_many_arguments)]
pub(in crate::egui_shell) fn record_modal_checkbox_enabled(
    ui: &Ui,
    resp: &Response,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    checked: bool,
    enabled: bool,
    disabled_reason: Option<&str>,
) {
    record_if_visible(
        ui,
        resp,
        meta,
        FrameInspectEntryInput {
            widget_id,
            role: "checkbox",
            label,
            command_id: None,
            value: Some(Value::Bool(checked)),
            enabled,
            disabled_reason,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Record a modal text input response with `Role::TextInput` AccessKit info when visible.
pub(in crate::egui_shell) fn record_modal_input(
    ui: &Ui,
    resp: &Response,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    text: &str,
    enabled: bool,
) {
    let ak_lbl = label.to_owned();
    resp.widget_info(move || WidgetInfo::labeled(Role::TextInput, enabled, ak_lbl.clone()));
    record_if_visible(
        ui,
        resp,
        meta,
        FrameInspectEntryInput {
            widget_id,
            role: "textbox",
            label,
            command_id: None,
            value: Some(Value::String(text.to_owned())),
            enabled,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Record a modal static text label into `meta`.
pub(in crate::egui_shell) fn record_modal_text(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, widget_id: &str, text: &str) {
    meta.record_modal_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id,
            role: "text",
            label: text,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Record a rendered widget response into [`FrameInspectMeta`] when visible in the viewport clip.
#[allow(clippy::too_many_arguments)]
pub(in crate::egui_shell) fn record_widget(
    ui: &Ui,
    meta: &mut FrameInspectMeta,
    resp: &Response,
    widget_id: &str,
    role: &str,
    label: &str,
    command_id: Option<&str>,
    value: Option<Value>,
    enabled: bool,
    disabled_reason: Option<&str>,
    z_layer: ZLayer,
    ellipsized: bool,
    full_label: Option<&str>,
) {
    record_visible_viewport(
        ui,
        meta,
        resp,
        FrameInspectEntryInput { widget_id, role, label, command_id, value, enabled, disabled_reason, z_layer, ellipsized, full_label },
    );
}

/// Configuration for [`show_scrolled_modal`], used by `app_modals` dialogs.
pub(in crate::egui_shell) struct ScrolledModalCfg<'a> {
    pub tokens: &'a Tokens,
    pub modal_id: egui::Id,
    pub scroll_id: &'a str,
    pub widget_id: &'a str,
    pub title: &'a str,
    pub inner_w: f32,
    pub max_h: f32,
    pub body_w: f32,
    pub body_max_h: f32,
    pub footer_separator: bool,
}

/// Show a standard heading + vertical scroll body + optional separator + footer modal with `Role::Dialog` capture.
///
/// Threads `shared: &mut S` sequentially through `header_extra`, `body_fn`, and `footer_fn` so all three
/// phases can mutate dialog state and `PendingUiIntents` without closure borrow conflicts.
pub(in crate::egui_shell) fn show_scrolled_modal<S, H, B, F>(
    ctx: &Context,
    meta: &mut FrameInspectMeta,
    cfg: ScrolledModalCfg<'_>,
    shared: &mut S,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> ModalCaptureReport
where
    H: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    B: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    F: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
{
    let modal_resp = egui::Modal::new(cfg.modal_id).backdrop_color(cfg.tokens.scrim).show(ctx, |ui| {
        ui.set_min_width(cfg.inner_w);
        ui.set_max_width(cfg.inner_w);
        ui.set_max_height(cfg.max_h);
        apply_platform_scroll_style(ui, cfg.tokens);

        ui.heading(cfg.title);
        ui.add_space(cfg.tokens.metrics.space_md);
        header_extra(ui, meta, shared);
        ui.add_space(cfg.tokens.metrics.space_lg);

        egui::ScrollArea::vertical()
            .id_salt(cfg.scroll_id)
            .max_height(cfg.body_max_h)
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                ui.set_width(cfg.body_w);
                ui.set_max_width(cfg.body_w);
                body_fn(ui, meta, shared);
            });

        if cfg.footer_separator {
            ui.add_space(cfg.tokens.metrics.space_lg);
            ui.separator();
            ui.add_space(cfg.tokens.metrics.space_sm);
        } else {
            ui.add_space(cfg.tokens.metrics.space_lg);
        }
        footer_fn(ui, meta, shared);
    });

    modal_resp.response.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, cfg.title));
    finalize_egui_modal_response(
        ctx,
        &modal_resp,
        ModalCaptureSpec { widget_id: cfg.widget_id, title: cfg.title, z_dialog: ZLayer::ModalDialog },
        meta,
    )
}

/// Configuration for [`link_button`] (canonical borderless clickable text link, `R20.14`).
pub(crate) struct LinkButtonSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub font_size: f32,
    pub command_id: Option<&'a str>,
    pub value: Option<Value>,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub tooltip: Option<TooltipSpec<'a>>,
    pub z_layer: ZLayer,
    /// Minimum allocated width (for uniform-width menu rows such as the search dropdown footer).
    pub min_width: Option<f32>,
    /// Optional maximum width before single-line ellipsis truncation.
    pub max_width: Option<f32>,
    /// Minimum allocated height (`>= 24.0 pt` per WCAG 2.5.8).
    pub min_height: f32,
    /// Horizontal text padding inside the link target (`>= 0.0`).
    pub pad_x: f32,
    /// Whether to center text inside the allocated hit target.
    pub center_text: bool,
    /// Whether to record this control in [`FrameInspectMeta`].
    pub record_in_meta: bool,
    /// Structured role label in [`FrameInspectMeta`] (defaults to `"link"`).
    pub meta_role: &'a str,
    /// Tooltip scheduling mode (`Standard` or `ModalAlwaysOpen`).
    pub tooltip_mode: TooltipMode,
}

impl<'a> LinkButtonSpec<'a> {
    /// Create a canonical clickable link button specification (`widget_id`, `label`, `z_layer`).
    #[must_use]
    pub(crate) const fn new(widget_id: &'a str, label: &'a str, z_layer: ZLayer) -> Self {
        Self {
            widget_id,
            label,
            font_size: 13.0,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            tooltip: None,
            z_layer,
            min_width: None,
            max_width: None,
            min_height: 24.0,
            pad_x: 4.0,
            center_text: false,
            record_in_meta: true,
            meta_role: "link",
            tooltip_mode: TooltipMode::Standard,
        }
    }
}

/// Render a canonical borderless clickable text link (`R20.14`):
/// blue [`Tokens::text_link`] foreground, `PointingHand` cursor, hover/focus underline,
/// `>= 24 pt` target height, AccessKit `Role::Link`, structured tooltip, and [`FrameInspectMeta`] entry.
pub(crate) fn link_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: LinkButtonSpec<'_>) -> Response {
    let fg = if spec.enabled { tokens.text_link } else { tokens.text_disabled };
    let hit_h = spec.min_height.max(tokens.metrics.min_hit_target_pt.max(24.0));
    let avail_w = spec.max_width.map_or_else(|| ui.available_width().max(24.0), |mw| mw.max(24.0));
    let pad_x = spec.pad_x.max(0.0);
    let layout_max_w = (avail_w - pad_x * 2.0).max(12.0);
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.label, FontId::proportional(spec.font_size), fg, layout_max_w, false);

    let natural_w = galley.size().x + pad_x * 2.0;
    let mut alloc_w = natural_w.max(spec.min_width.unwrap_or(0.0));
    if let Some(max_w) = spec.max_width {
        alloc_w = alloc_w.min(max_w.max(spec.min_width.unwrap_or(0.0)));
    }
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(alloc_w.max(1.0), hit_h), if spec.enabled { Sense::click() } else { Sense::hover() });
    resp = if spec.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };

    let text_x = if spec.center_text { rect.left() + ((rect.width() - galley.size().x) * 0.5).max(pad_x) } else { rect.left() + pad_x };
    let text_y = rect.center().y - galley.size().y * 0.5;
    let text_pos = Pos2::new(text_x, text_y);
    let visible = rect.intersect(ui.clip_rect());
    if visible.is_positive() {
        let painter = ui.painter().with_clip_rect(visible);
        painter.galley(text_pos, galley.clone(), fg);
        if spec.enabled && (resp.hovered() || resp.has_focus()) {
            let underline_y = (text_y + galley.size().y - 0.5).min(rect.bottom() - 1.0);
            painter.line_segment([Pos2::new(text_x, underline_y), Pos2::new(text_x + galley.size().x, underline_y)], Stroke::new(1.0, fg));
        }
        if resp.has_focus() {
            paint_focus_ring_snapped(&painter, rect.shrink(1.0), CornerRadius::same(tokens.metrics.radius_sm), tokens);
        }
    }

    let a11y_label = spec.label.to_owned();
    let a11y_enabled = spec.enabled;
    resp.widget_info(move || WidgetInfo::labeled(Role::Link, a11y_enabled, a11y_label.clone()));

    resp = if let Some(tip_spec) = spec.tooltip {
        let final_tip = if !spec.enabled {
            if let Some(reason) = spec.disabled_reason.map(str::trim).filter(|s| !s.is_empty()) {
                tip_spec.with_disabled_reason(reason)
            } else {
                tip_spec
            }
        } else {
            tip_spec
        };
        show_tooltip_for_control_with_mode(&resp, tokens, spec.label, ellipsized, final_tip, spec.tooltip_mode)
    } else {
        show_resolved_tooltip(ui, tokens, resp, spec.enabled, spec.disabled_reason, ellipsized, spec.label, None, spec.tooltip_mode)
    };

    if spec.record_in_meta {
        record_visible_viewport(
            ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: spec.meta_role,
                label: spec.label,
                command_id: spec.command_id,
                value: spec.value,
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
                z_layer: spec.z_layer,
                ellipsized,
                full_label: ellipsized.then_some(spec.label),
            },
        );
    }

    resp
}

/// Configuration for [`render_analysis_param_footer`] (`R10.45`).
pub(in crate::egui_shell) struct AnalysisParamFooterSpec<'a> {
    pub locale: &'a str,
    pub is_create_mode: bool,
    pub show_save_default: bool,
    pub saved_as_default: bool,
    pub show_method_reference: bool,
    pub method_reference_open: bool,
    pub ok_enablement: ControlEnablement,
    pub apply_enablement: ControlEnablement,
}

/// Action emitted by [`render_analysis_param_footer`] (`R10.45`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::egui_shell) enum AnalysisParamFooterAction {
    None,
    Cancel,
    SaveDefault,
    ToggleMethodReference,
    Apply,
    Commit,
}

#[allow(clippy::too_many_arguments)]
fn render_analysis_footer_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    tooltip: Option<&str>,
    primary: bool,
    selected: bool,
    enablement: &ControlEnablement,
) -> bool {
    let min_w: f32 = if primary { 92.0 } else { 66.0 };
    let max_w = (ui.available_width() - 4.0).max(48.0);
    let role = if primary {
        ButtonRole::Primary
    } else if selected {
        ButtonRole::Toggle
    } else {
        ButtonRole::Secondary
    };
    let (_, clicked) = button(
        ui,
        tokens,
        Some(meta),
        role,
        ButtonSpec {
            widget_id,
            label,
            tooltip,
            width: ButtonWidth::FitText { min_w, max_w, pad_x: 18.0 },
            height: 25.0,
            font_size: tokens.metrics.font_ui_body_pt,
            selected,
            enabled: enablement.enabled,
            disabled_reason: enablement.disabled_reason.as_deref(),
            z_layer: ZLayer::ModalDialog,
            skip_offscreen: true,
            ..ButtonSpec::new(label)
        },
    );
    clicked
}

/// Render the unified analysis parameter dialog footer (`R10.45`, `R10.60`, `I5.1`).
///
/// Canonical left-to-right order (`I5.1`):
/// `[Save as Default] · [Method Reference]        Cancel · [Apply] · Primary`
///
/// - Create mode (`is_create_mode == true`): Primary = **Run Analysis**, Apply omitted.
/// - Edit mode (`is_create_mode == false`): Apply (**Apply**) + Primary (**OK**).
/// - Wide (`>= 640 pt`): leading `[Save as Default] · [Method Reference]`, trailing `Cancel · [Apply] · Primary`.
/// - Compact (`< 640 pt`): `horizontal_wrapped` in the exact same order.
pub(in crate::egui_shell) fn render_analysis_param_footer(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &AnalysisParamFooterSpec<'_>,
) -> AnalysisParamFooterAction {
    let enabled = ControlEnablement::enabled();
    let cancel_lbl = tr(spec.locale, "btn.cancel");
    let save_lbl = tr(spec.locale, if spec.saved_as_default { "dialog.analysis.saved_default" } else { "dialog.analysis.save_default" });
    let save_tip = "Saves analysis method, test options, confidence level, and P-value formatting as the default for new future analyses (does not store dataset selections or custom titles).";
    let method_ref_lbl = tr(spec.locale, "dialog.analysis.method_ref");
    let apply_lbl = tr(spec.locale, "btn.apply");
    let primary_lbl = tr(spec.locale, if spec.is_create_mode { "dialog.analysis.run_analysis" } else { "btn.ok" });

    let mut action = AnalysisParamFooterAction::None;

    let gap = ui.spacing().item_spacing.x;
    let measure_btn = |lbl: &str, primary: bool| -> f32 {
        let min_w: f32 = if primary { 92.0 } else { 66.0 };
        let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(lbl.to_owned(), FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_primary));
        (g.size().x + 18.0).max(min_w)
    };
    let mut needed_w = measure_btn(cancel_lbl, false) + gap + measure_btn(primary_lbl, true);
    if !spec.is_create_mode {
        needed_w += measure_btn(apply_lbl, false) + gap;
    }
    if spec.show_save_default {
        needed_w += measure_btn(save_lbl, false) + gap;
    }
    if spec.show_method_reference {
        needed_w += measure_btn(method_ref_lbl, false) + gap;
    }
    let avail_w = ui.available_width();
    if avail_w < 640.0 || needed_w + 16.0 > avail_w {
        ui.horizontal_wrapped(|ui| {
            if spec.show_save_default
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.save_default",
                    save_lbl,
                    Some(save_tip),
                    false,
                    spec.saved_as_default,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::SaveDefault;
            }
            if spec.show_method_reference
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.method_ref",
                    method_ref_lbl,
                    None,
                    false,
                    spec.method_reference_open,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::ToggleMethodReference;
            }
            if render_analysis_footer_button(ui, tokens, meta, "modal.cancel", cancel_lbl, None, false, false, &enabled) {
                action = AnalysisParamFooterAction::Cancel;
            }
            if !spec.is_create_mode
                && render_analysis_footer_button(ui, tokens, meta, "modal.apply", apply_lbl, None, false, false, &spec.apply_enablement)
            {
                action = AnalysisParamFooterAction::Apply;
            }
            if render_analysis_footer_button(ui, tokens, meta, "modal.ok", primary_lbl, None, true, false, &spec.ok_enablement) {
                action = AnalysisParamFooterAction::Commit;
            }
        });
    } else {
        ui.horizontal(|ui| {
            if spec.show_save_default
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.save_default",
                    save_lbl,
                    Some(save_tip),
                    false,
                    spec.saved_as_default,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::SaveDefault;
            }
            if spec.show_method_reference
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.method_ref",
                    method_ref_lbl,
                    None,
                    false,
                    spec.method_reference_open,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::ToggleMethodReference;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_analysis_footer_button(ui, tokens, meta, "modal.ok", primary_lbl, None, true, false, &spec.ok_enablement) {
                    action = AnalysisParamFooterAction::Commit;
                }
                if !spec.is_create_mode
                    && render_analysis_footer_button(ui, tokens, meta, "modal.apply", apply_lbl, None, false, false, &spec.apply_enablement)
                {
                    action = AnalysisParamFooterAction::Apply;
                }
                if render_analysis_footer_button(ui, tokens, meta, "modal.cancel", cancel_lbl, None, false, false, &enabled) {
                    action = AnalysisParamFooterAction::Cancel;
                }
            });
        });
    }

    action
}

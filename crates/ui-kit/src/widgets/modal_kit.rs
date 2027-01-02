//! Modal inspection recorders, modal buttons/tabs, scrolled modal shell, link buttons, and analysis footers.

use curvebook_math::SafeClamp;

use super::{
    ActionRank, ButtonRole, ButtonSpec, ButtonWidth, Color32, Context, ControlEnablement, ControlTooltipSpec, CornerRadius, FontId,
    FrameInspectEntryInput, FrameInspectMeta, ModalCaptureReport, ModalCaptureSpec, Pos2, Response, Role, ScrollBarVisibility, Sense, Stroke,
    StrokeKind, Tokens, TooltipMode, TooltipSpec, Ui, Value, Vec2, WidgetInfo, ZLayer, apply_platform_scroll_style, button, egui_button,
    elided_galley, finalize_egui_modal_response, json, paint_focus_ring_snapped, paint_rect_snapped, show_resolved_tooltip, show_tooltip,
    show_tooltip_for_control_with_mode, tr,
};

/// Record a widget in `meta` only when its interaction rect is visible in `ui.clip_rect()` and `meta.viewport_rect`.
pub fn record_visible_viewport(ui: &Ui, meta: &mut FrameInspectMeta, resp: &Response, input: FrameInspectEntryInput<'_>) {
    let clipped = if meta.viewport_rect.is_positive() {
        resp.interact_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect)
    } else {
        resp.interact_rect.intersect(ui.clip_rect())
    };
    if clipped.is_positive() {
        meta.record_response(ui, resp, input);
    }
}

pub fn record_visible_viewport_ranked(ui: &Ui, meta: &mut FrameInspectMeta, resp: &Response, input: FrameInspectEntryInput<'_>, rank: ActionRank) {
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
pub fn record_if_visible(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, input: FrameInspectEntryInput<'_>) {
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() > 0.0 && clipped.height() > 0.0 {
        meta.record_response(ui, resp, input);
    }
}

/// Shared selectable pill button used across import/transform modals.
pub fn choice_pill(ui: &mut Ui, tokens: &Tokens, label: &str, selected: bool, enabled: bool) -> Response {
    let mut text = egui::RichText::new(label);
    if selected {
        text = text.font(crate::font_roles::section_heading_font_id(ui.ctx(), tokens)).color(tokens.text_strong);
    }
    let min_h = tokens.metrics.min_hit_target_pt.max(24.0);
    let btn = egui_button(ui, text, ButtonRole::Toggle, selected)
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .min_size(Vec2::new(min_h, min_h));
    ui.add_enabled(enabled, btn)
}

/// Configuration for [`modal_button`] (shared by `app_modals` and `graph_modals`).
pub struct ModalButtonSpec<'a> {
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
pub fn modal_button(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ModalButtonSpec<'_>, tokens: &Tokens) -> Response {
    let btn = if spec.primary && spec.enabled {
        egui_button(ui, egui::RichText::new(spec.label).color(tokens.on_accent), ButtonRole::Primary, false)
    } else if spec.selected {
        egui_button(ui, spec.label, ButtonRole::Toggle, true)
    } else {
        egui_button(ui, spec.label, ButtonRole::Secondary, false)
    };
    let mut resp = ui.add_enabled(spec.enabled, btn);
    if !spec.enabled
        && let Some(reason) = spec.disabled_reason
    {
        resp = super::show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(spec.label).with_disabled_reason(reason), TooltipMode::ModalAlwaysOpen);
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

/// Draw a dashed rectangular outline around `rect` with configurable `dash_len` and `gap_len`.
pub fn paint_dashed_rect(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke, dash_len: f32, gap_len: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let step = (dash_len + gap_len).max(2.0);
    let edges = [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ];
    for (p0, p1) in edges {
        let delta = p1 - p0;
        let len = delta.length();
        if len <= f32::EPSILON {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let t1 = (t + dash_len).min(len);
            painter.line_segment([p0 + dir * t, p0 + dir * t1], stroke);
            t += step;
        }
    }
}

/// Draw a dashed 4 pt / 3 pt rectangular outline around `rect` (used for High Contrast unfocused emphasis).
pub fn paint_dashed_rect_stroke(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke) {
    paint_dashed_rect(painter, rect.shrink(stroke.width * 0.5), stroke, 4.0, 3.0);
}

/// Render a borderless underline tab button of width `width_pt` with active `2.0 pt` accent underline.
/// Configuration for [`underline_tab_button`].
pub struct TabButtonSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub full_label: &'a str,
    pub width_pt: f32,
    pub height_pt: f32,
    pub selected: bool,
    pub enabled: bool,
    pub value: Option<serde_json::Value>,
}

/// Paint a horizontal underline tab button (used by the Results tab strip).
pub fn underline_tab_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: TabButtonSpec<'_>) -> (Response, bool) {
    let TabButtonSpec { widget_id, label, full_label, width_pt, height_pt, selected, enabled, value } = spec;
    let eff_enabled = enabled && ui.is_enabled();
    let disabled_reason = (!eff_enabled).then_some("modal dialog is active");
    let desired = egui::vec2(width_pt.max(tokens.metrics.min_hit_target_pt), height_pt.max(tokens.metrics.min_hit_target_pt));
    let (rect, mut resp) = ui.allocate_exact_size(desired, if eff_enabled { egui::Sense::click() } else { egui::Sense::hover() });
    resp =
        if eff_enabled && !selected { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let hovered = eff_enabled && resp.hovered();
    let pressed = eff_enabled && !selected && resp.is_pointer_button_down_on();
    let visible = ui.is_rect_visible(rect);
    if visible {
        let bg = match (pressed, hovered) {
            (true, _) => tokens.pressed_bg,
            (false, true) => tokens.hover_bg,
            _ => Color32::TRANSPARENT,
        };
        if bg != Color32::TRANSPARENT {
            paint_rect_snapped(ui.painter(), rect, CornerRadius::same(tokens.metrics.radius_sm), bg, Stroke::NONE, StrokeKind::Inside);
        }
        let text_color = match (eff_enabled, selected, hovered) {
            (false, _, _) => tokens.text_disabled,
            (true, true, _) => tokens.text_strong,
            (true, false, true) => tokens.text_primary,
            (true, false, false) => tokens.text_muted,
        };
        let font_id = if selected && crate::font_roles::has_bold_font(ui.ctx()) {
            FontId::new(tokens.metrics.font_ui_body_pt, egui::FontFamily::Name(crate::font_roles::BOLD_FONT_FAMILY.into()))
        } else {
            FontId::proportional(tokens.metrics.font_ui_body_pt)
        };
        let pad_x = tokens.metrics.space_md;
        let (galley, elided) = elided_galley(ui.painter(), label, font_id, text_color, (rect.width() - pad_x * 2.0).max(8.0), false);
        ui.painter().galley(egui::Pos2::new(rect.left() + pad_x, super::centered_singleline_text_y(ui.painter(), rect, &galley)), galley, text_color);
        if selected {
            let bar_rect = egui::Rect::from_min_max(
                egui::Pos2::new(rect.left() + pad_x * 0.5, rect.bottom() - tokens.metrics.stroke_focus_pt),
                egui::Pos2::new(rect.right() - pad_x * 0.5, rect.bottom()),
            );
            paint_rect_snapped(ui.painter(), bar_rect, CornerRadius::ZERO, tokens.accent, Stroke::NONE, StrokeKind::Inside);
        }
        if eff_enabled && resp.has_focus() {
            paint_focus_ring_snapped(ui.painter(), rect, CornerRadius::same(tokens.metrics.radius_sm), tokens);
        }
        if let Some(reason) = disabled_reason {
            resp = show_tooltip(&resp, tokens, TooltipSpec::new(full_label).with_disabled_reason(reason));
        } else if elided || label != full_label {
            resp = show_tooltip(&resp, tokens, TooltipSpec::new(full_label));
        }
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
                enabled: eff_enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: elided,
                full_label: elided.then_some(full_label),
            },
        );
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, eff_enabled, selected, full_label));
    if let Some(reason) = disabled_reason {
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(reason.to_owned()));
    }
    let clicked = eff_enabled && resp.clicked();
    (resp, clicked)
}

/// Render a modal tab button with `Role::Tab` AccessKit info and `FrameInspectMeta` recording.
pub fn modal_tab(ui: &mut Ui, meta: &mut FrameInspectMeta, widget_id: &str, label: &str, selected: bool, _tokens: &Tokens) -> Response {
    let btn = super::egui_button(ui, label, super::ButtonRole::Toggle, selected);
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

/// Record a modal text input response with `Role::TextInput` AccessKit info when visible.
pub fn record_modal_input(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, widget_id: &str, label: &str, text: &str, enabled: bool) {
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
pub fn record_modal_text(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, widget_id: &str, text: &str) {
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
/// Structured inspection metadata for [`record_widget`].
pub struct WidgetMetaSpec<'a> {
    pub widget_id: &'a str,
    pub role: &'a str,
    pub label: &'a str,
    pub command_id: Option<&'a str>,
    pub value: Option<Value>,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub z_layer: ZLayer,
    pub ellipsized: bool,
    pub full_label: Option<&'a str>,
}

impl<'a> WidgetMetaSpec<'a> {
    /// Construct an enabled [`WidgetMetaSpec`] with default optional metadata fields.
    #[must_use]
    pub const fn new(widget_id: &'a str, role: &'a str, label: &'a str, z_layer: ZLayer) -> Self {
        Self {
            widget_id,
            role,
            label,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer,
            ellipsized: false,
            full_label: None,
        }
    }
}

/// Record a widget in `meta` via [`record_visible_viewport`] using [`WidgetMetaSpec`].
pub fn record_widget(ui: &Ui, meta: &mut FrameInspectMeta, resp: &Response, spec: WidgetMetaSpec<'_>) {
    record_visible_viewport(
        ui,
        meta,
        resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: spec.role,
            label: spec.label,
            command_id: spec.command_id,
            value: spec.value,
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            z_layer: spec.z_layer,
            ellipsized: spec.ellipsized,
            full_label: spec.full_label,
        },
    );
}

/// Vertical body scroll policy for [`show_modal_shell`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModalScrollMode {
    /// Body renders directly inside the modal without an outer vertical scroll container.
    None,
    /// Body renders inside a vertical [`egui::ScrollArea`] with configurable drag-scroll,
    /// scrollbar gutter reservation, and scrollbar visibility.
    Vertical { drag_scroll: bool, gutter_pt: f32, always_visible: bool },
}

/// Unified shell specification for [`show_modal_shell`].
pub struct ModalShellSpec<'a> {
    pub id_salt: egui::Id,
    pub scroll_id_salt: Option<egui::Id>,
    pub widget_id: &'a str,
    pub title: &'a str,
    pub min_size: Vec2,
    pub max_size: Vec2,
    pub constrain_to_screen: bool,
    /// When `true`, renders the standard modal title (`modal.title`) + right-aligned X close button (`modal.close`).
    pub show_close_x: bool,
    /// Optional widget ID override for the top-right close button (defaults to `"modal.close"`).
    pub close_widget_id: Option<&'a str>,
    /// Optional accessible label/tooltip override for the top-right close button (defaults to `tr("btn.cancel")`).
    pub close_label: Option<&'a str>,
    /// Optional status banner rendered below the title header with `role: "status"`.
    pub banner: Option<&'a str>,
    pub banner_widget_id: &'a str,
    pub scroll_mode: ModalScrollMode,
    /// Optional explicit scroll viewport height cap (when `None`, derived from `ui.available_height()`).
    pub scroll_max_height: Option<f32>,
    /// When `true`, keeps the scroll viewport at `min_scrolled_height` and sets `auto_shrink([false, false])`.
    pub fill_scroll_height: bool,
    /// When `true`, applies muted scrollbar visuals around the body scroll area.
    pub muted_scroll_visuals: bool,
    /// Optional custom frame border stroke (defaults to `stroke_thin_pt` + `float_edge_color`).
    pub border_override: Option<Stroke>,
    /// When `true` (or when `border_override.is_some()`), applies the canonical token window frame
    /// with `space_lg` inner margin; otherwise uses `egui::Modal`'s default compact modal frame.
    pub use_window_frame: bool,
    /// Optional footer height reserved below the body area (when `scroll_max_height` is `None`).
    pub footer_reserve_pt: f32,
    /// Whether to draw a separator above the footer.
    pub footer_separator: bool,
    /// Whether to render the default title label when `show_close_x` is `false`.
    pub render_default_title: bool,
    /// Spacing below the default title label (when `show_close_x == false && render_default_title`).
    pub header_bottom_space: f32,
    /// Spacing between `header_extra` and the body area.
    pub post_header_space: f32,
}

impl<'a> ModalShellSpec<'a> {
    /// Construct a default modal shell specification with canonical frame styling.
    #[must_use]
    pub fn new(id_salt: egui::Id, widget_id: &'a str, title: &'a str) -> Self {
        Self {
            id_salt,
            scroll_id_salt: None,
            widget_id,
            title,
            min_size: Vec2::ZERO,
            max_size: Vec2::ZERO,
            constrain_to_screen: false,
            show_close_x: false,
            close_widget_id: None,
            close_label: None,
            banner: None,
            banner_widget_id: "modal.banner",
            scroll_mode: ModalScrollMode::None,
            scroll_max_height: None,
            fill_scroll_height: false,
            muted_scroll_visuals: false,
            border_override: None,
            use_window_frame: false,
            footer_reserve_pt: 0.0,
            footer_separator: false,
            render_default_title: true,
            header_bottom_space: 4.0,
            post_header_space: 0.0,
        }
    }

    /// Construct a centered, responsive dialog preset with pinned header/footer, close-X button,
    /// and vertical body scrolling (`CB-913`).
    #[must_use]
    pub fn analysis_dialog(ctx: &Context, widget_id: &'a str, title: &'a str, max_width_pt: f32, max_height_pt: f32) -> Self {
        let screen = ctx.content_rect();
        let modal_w = (screen.width() - 24.0).clamp_or_lo(280.0, max_width_pt);
        let modal_h = (screen.height() - 32.0).clamp_or_lo(240.0, max_height_pt);
        let inner_w = (modal_w - 24.0).max(240.0);
        let inner_h = (modal_h - 24.0).max(180.0);
        let mut spec = Self::new(egui::Id::unique(("analysis_dialog", widget_id)), widget_id, title);
        spec.scroll_id_salt = Some(egui::Id::unique(("analysis_dialog_scroll", widget_id)));
        spec.min_size = Vec2::new(inner_w, inner_h);
        spec.max_size = Vec2::new(inner_w, inner_h);
        spec.constrain_to_screen = true;
        spec.show_close_x = true;
        spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: false, gutter_pt: 18.0, always_visible: false };
        spec.fill_scroll_height = true;
        spec.use_window_frame = true;
        spec.footer_reserve_pt = 42.0;
        spec.footer_separator = true;
        spec.post_header_space = 4.0;
        spec
    }

    /// Attach an optional status banner below the dialog header.
    #[must_use]
    pub fn with_banner(mut self, banner: Option<&'a str>, widget_id: &'a str) -> Self {
        (self.banner, self.banner_widget_id) = (banner, widget_id);
        self
    }

    /// Toggle whether the modal shell wraps its body in a vertical scroll container.
    #[must_use]
    pub fn with_body_scroll(mut self, use_body_scroll: bool) -> Self {
        self.scroll_mode = if use_body_scroll {
            ModalScrollMode::Vertical { drag_scroll: false, gutter_pt: 18.0, always_visible: false }
        } else {
            ModalScrollMode::None
        };
        self
    }

    /// Override the footer height reserved below the dialog body.
    #[must_use]
    pub fn with_footer_reserve(mut self, footer_reserve_pt: f32) -> Self {
        self.footer_reserve_pt = footer_reserve_pt.max(36.0);
        self
    }

    /// Let the dialog shrink vertically to fit sparse tabs while still capping and scrolling at `max_size.y`.
    #[must_use]
    pub fn with_auto_height(mut self) -> Self {
        (self.min_size.y, self.fill_scroll_height) = (0.0, false);
        self
    }
}

/// Shared frame context (`Context`, `Tokens`, `FrameInspectMeta`) for modal shells.
pub struct ModalFrameCtx<'a> {
    pub ctx: &'a Context,
    pub tokens: &'a Tokens,
    pub meta: &'a mut FrameInspectMeta,
}

/// Capture and interaction outcome returned by [`show_modal_shell`].
pub struct ModalShellOutcome {
    pub capture: ModalCaptureReport,
    pub close_x_clicked: bool,
    pub backdrop_clicked: bool,
}

/// Render a unified `egui::Modal` shell with canonical frame styling, optional title+X header,
/// optional `role: "status"` banner, optional vertical scroll container, `Role::Dialog` AccessKit
/// metadata, and [`finalize_egui_modal_response`] backdrop/bounds capture.
pub fn show_modal_shell<S, H, B, F>(
    frame: ModalFrameCtx<'_>,
    spec: ModalShellSpec<'_>,
    shared: &mut S,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> ModalShellOutcome
where
    H: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    B: FnOnce(&mut Ui, f32, f32, &mut FrameInspectMeta, &mut S),
    F: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
{
    let ModalFrameCtx { ctx, tokens, meta } = frame;
    let use_window_frame = spec.use_window_frame || spec.border_override.is_some();
    let mut modal = egui::Modal::new(spec.id_salt).backdrop_color(tokens.scrim);
    if use_window_frame {
        // Dual-layer `elevation_modal` (.ambient + .key, V3.3) and elevated Dark/HC fill
        // (`surface_card`, V3.2) are painted strictly behind the modal content inside `modal.show`.
        modal = modal.frame(egui::Frame::NONE);
    }
    let area_id = if spec.constrain_to_screen { spec.id_salt.with("area") } else { spec.id_salt };
    super::capture_modal_opener_focus(ctx, area_id, None);
    let mut area = egui::Modal::default_area(area_id).fade_in(false);
    if spec.constrain_to_screen {
        area = area.constrain_to(ctx.content_rect());
        let def_w = spec.min_size.x.max(spec.max_size.x);
        let def_h = spec.min_size.y.max(spec.max_size.y);
        if def_w > 0.0 && def_h > 0.0 {
            let pad = if use_window_frame { tokens.metrics.space_lg * 2.0 } else { 12.0 };
            area = area.default_size(Vec2::new(def_w + pad, def_h + pad));
        }
    }
    modal = modal.area(area);

    let mut close_x_clicked = false;
    let modal_resp = modal.show(ctx, |outer_ui| {
        let render_body = |ui: &mut Ui| {
            let content_top = ui.cursor().top();
            if spec.min_size.x > 0.0 {
                ui.set_min_width(spec.min_size.x);
            }
            if spec.min_size.y > 0.0 {
                ui.set_min_height(spec.min_size.y);
            }
            if spec.max_size.x > 0.0 {
                ui.set_max_width(spec.max_size.x);
            }
            if spec.max_size.y > 0.0 {
                ui.set_max_height(spec.max_size.y);
            }
            apply_platform_scroll_style(ui, tokens);

            let inner_w = if spec.max_size.x > 0.0 {
                spec.max_size.x
            } else if spec.min_size.x > 0.0 {
                spec.min_size.x
            } else {
                ui.available_width().max(120.0)
            };

            if spec.show_close_x {
                ui.horizontal(|ui| {
                    ui.set_min_width(inner_w);
                    let close_side = tokens.metrics.min_hit_target_pt;
                    let title_w = (inner_w - close_side - tokens.metrics.space_md).max(80.0);
                    let _ = super::clipped_label(
                        ui,
                        meta,
                        super::ClippedLabelSpec {
                            widget_id: "modal.title",
                            role: "label",
                            text: spec.title,
                            max_w: title_w,
                            fixed_width: false,
                            min_h: close_side,
                            font: crate::font_roles::title_font_id(ui.ctx(), tokens),
                            color: tokens.text_strong,
                            z_layer: ZLayer::ModalDialog,
                            tooltip: None,
                            record_meta: true,
                            record_value: true,
                            skip_offscreen: false,
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (_, close_alloc) = ui.allocate_exact_size(Vec2::splat(close_side), Sense::click());
                        let close_lbl = spec.close_label.unwrap_or_else(|| tr(tokens.locale, "btn.cancel"));
                        let close_wid = spec.close_widget_id.unwrap_or("modal.close");
                        let close_resp = super::paint_icon_button_named(ui, close_alloc, crate::icons::IconId::X, close_lbl, close_lbl, false);
                        record_widget(ui, meta, &close_resp, WidgetMetaSpec::new(close_wid, "button", close_lbl, ZLayer::ModalDialog));
                        if close_resp.clicked() {
                            close_x_clicked = true;
                        }
                    });
                });
            } else if spec.render_default_title {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(inner_w);
                    ui.label(egui::RichText::new(spec.title).font(crate::font_roles::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
                });
                if spec.header_bottom_space > 0.0 {
                    ui.add_space(spec.header_bottom_space);
                }
            }

            if let Some(banner_text) = spec.banner
                && !banner_text.trim().is_empty()
            {
                ui.add_space(4.0);
                let banner_frame = egui::Frame::NONE
                    .fill(tokens.surface_recessed)
                    .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, super::card_edge_color(tokens)))
                    .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
                    .inner_margin(egui::Margin::symmetric(8, 4));
                let bw = (inner_w - 16.0).max(120.0);
                banner_frame.show(ui, |ui| {
                    ui.set_width(bw);
                    ui.set_max_width(bw);
                    super::render_clipped_text(
                        ui,
                        meta,
                        super::ClippedTextSpec {
                            widget_id: spec.banner_widget_id,
                            role: "status",
                            text: banner_text,
                            font_size: 11.5,
                            color: tokens.text_strong,
                            z_layer: ZLayer::ModalDialog,
                            tooltip: None,
                            record_meta: true,
                        },
                    );
                });
            }

            header_extra(ui, meta, shared);
            if spec.post_header_space > 0.0 {
                ui.add_space(spec.post_header_space);
            }
            match spec.scroll_mode {
                ModalScrollMode::None => {
                    if spec.footer_reserve_pt > 0.0 {
                        let body_h = (ui.available_height() - spec.footer_reserve_pt - 6.0).max(72.0);
                        ui.allocate_ui(Vec2::new(inner_w, body_h), |ui| {
                            ui.set_width(inner_w);
                            ui.set_max_width(inner_w);
                            body_fn(ui, inner_w, body_h, meta, shared);
                        });
                    } else {
                        let body_h = ui.available_height().max(72.0);
                        body_fn(ui, inner_w, body_h, meta, shared);
                    }
                }
                ModalScrollMode::Vertical { drag_scroll, gutter_pt, always_visible } => {
                    let header_h = (ui.cursor().top() - content_top).max(0.0);
                    let max_avail =
                        if !spec.fill_scroll_height && spec.max_size.y > 0.0 { (spec.max_size.y - header_h).max(0.0) } else { ui.available_height() };
                    let body_h = spec.scroll_max_height.unwrap_or_else(|| (max_avail - spec.footer_reserve_pt - 6.0).max(72.0));
                    let scroll_w = (inner_w - gutter_pt.max(0.0)).max(160.0);
                    let _ = spec.muted_scroll_visuals;
                    let saved_scroll = super::apply_muted_scroll_visuals(ui, tokens);
                    let scroll_id = spec.scroll_id_salt.unwrap_or_else(|| spec.id_salt.with("scroll"));
                    let mut sa = egui::ScrollArea::vertical()
                        .id_salt(scroll_id)
                        .max_height(body_h)
                        .auto_shrink([false, !spec.fill_scroll_height])
                        .scroll_bar_visibility(if always_visible {
                            ScrollBarVisibility::AlwaysVisible
                        } else {
                            ScrollBarVisibility::VisibleWhenNeeded
                        });
                    if spec.fill_scroll_height {
                        sa = sa.min_scrolled_height(body_h);
                    }
                    if !drag_scroll {
                        sa = sa.scroll_source(egui::scroll_area::ScrollSource {
                            mouse_wheel: true,
                            scroll_bar: true,
                            ..egui::scroll_area::ScrollSource::NONE
                        });
                    }
                    let scroll_out = sa.show(ui, |ui| {
                        saved_scroll.restore(ui);
                        let w = scroll_w.min(ui.available_width()).max(120.0);
                        ui.set_width(w);
                        ui.set_max_width(w);
                        body_fn(ui, w, body_h, meta, shared);
                    });
                    saved_scroll.restore(ui);
                    let off = scroll_out.state.clamped_offset();
                    super::paint_vertical_scroll_overflow_cue(ui, tokens, scroll_out.inner_rect, scroll_out.content_size, off);
                }
            }

            if spec.footer_separator {
                ui.add_space(tokens.metrics.space_xs);
                let sep_w = ui.available_width().max(tokens.metrics.min_hit_target_pt);
                let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(sep_w, tokens.metrics.stroke_thin_pt), Sense::hover());
                super::paint_hline_snapped(
                    ui.painter(),
                    sep_rect.left(),
                    sep_rect.right(),
                    sep_rect.center().y,
                    Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                );
                ui.add_space(tokens.metrics.space_xs);
            }
            footer_fn(ui, meta, shared);
        };

        if use_window_frame {
            #[allow(clippy::cast_possible_truncation)]
            let margin = egui::Margin::same(tokens.metrics.space_lg as i8);
            let bg_idx = outer_ui.painter().add(egui::Shape::Noop);
            let inner_resp = egui::Frame::NONE.inner_margin(margin).show(outer_ui, render_body);
            let ppp = outer_ui.painter().pixels_per_point();
            let snapped = super::snap_rect_px(inner_resp.response.rect, ppp);
            let radius = CornerRadius::same(tokens.metrics.radius_lg);
            let modal_fill = if tokens.dark { tokens.surface_card } else { tokens.panel_bg };
            let raw_stroke = spec.border_override.unwrap_or_else(|| Stroke::new(tokens.metrics.stroke_thin_pt, super::float_edge_color(tokens)));
            let modal_stroke = Stroke::new(super::snap_stroke_px(raw_stroke.width, ppp), raw_stroke.color);
            let mut shapes = Vec::with_capacity(3);
            if tokens.elevation_modal.ambient.color.a() > 0 {
                shapes.push(egui::Shape::Rect(tokens.elevation_modal.ambient.as_shape(snapped, radius)));
            }
            if tokens.elevation_modal.key.color.a() > 0 {
                shapes.push(egui::Shape::Rect(tokens.elevation_modal.key.as_shape(snapped, radius)));
            }
            shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(snapped, radius, modal_fill, modal_stroke, StrokeKind::Inside)));
            outer_ui.painter().set(bg_idx, egui::Shape::Vec(shapes));
        } else {
            render_body(outer_ui);
        }
    });

    if !spec.fill_scroll_height {
        let size_key = area_id.with("auto_height_last_size");
        let current_size = modal_resp.response.rect.size();
        let prev_size: Option<Vec2> = ctx.data(|d| d.get_temp(size_key));
        if prev_size.is_none_or(|p| (p.x - current_size.x).abs() > 0.5 || (p.y - current_size.y).abs() > 0.5) {
            ctx.data_mut(|d| d.insert_temp(size_key, current_size));
            ctx.request_repaint();
        }
    }

    let title_for_ak = spec.title.to_owned();
    modal_resp.response.widget_info(move || WidgetInfo::labeled(Role::Dialog, true, title_for_ak.clone()));
    let backdrop_clicked = modal_resp.backdrop_response.clicked();
    let capture = finalize_egui_modal_response(
        ctx,
        &modal_resp,
        ModalCaptureSpec { widget_id: spec.widget_id, title: spec.title, z_dialog: ZLayer::ModalDialog },
        meta,
    );
    ModalShellOutcome { capture, close_x_clicked, backdrop_clicked }
}

/// Configuration for [`show_scrolled_modal`], used by `app_modals` dialogs.
pub struct ScrolledModalCfg<'a> {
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

/// Top-right dismiss icon button specification for [`show_scrolled_modal_with_close`].
#[derive(Debug, Clone, Copy)]
pub struct ModalCloseSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
}

/// Show a standard heading + vertical scroll body + optional separator + footer modal with `Role::Dialog` capture.
///
/// Threads `shared: &mut S` sequentially through `header_extra`, `body_fn`, and `footer_fn` so all three
/// phases can mutate dialog state and `PendingUiIntents` without closure borrow conflicts.
pub fn show_scrolled_modal<S, H, B, F>(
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
    let tokens = cfg.tokens;
    show_scrolled_modal_inner(ModalFrameCtx { ctx, tokens, meta }, cfg, None, shared, header_extra, body_fn, footer_fn).0
}

/// Variant of [`show_scrolled_modal`] that renders the standard top-right `×` dismiss icon button
/// alongside the modal title and returns `(ModalCaptureReport, close_clicked)`.
pub fn show_scrolled_modal_with_close<S, H, B, F>(
    frame: ModalFrameCtx<'_>,
    cfg: ScrolledModalCfg<'_>,
    close: ModalCloseSpec<'_>,
    shared: &mut S,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> (ModalCaptureReport, bool)
where
    H: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    B: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    F: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
{
    show_scrolled_modal_inner(frame, cfg, Some(close), shared, header_extra, body_fn, footer_fn)
}

fn show_scrolled_modal_inner<S, H, B, F>(
    frame: ModalFrameCtx<'_>,
    cfg: ScrolledModalCfg<'_>,
    close_btn: Option<ModalCloseSpec<'_>>,
    shared: &mut S,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> (ModalCaptureReport, bool)
where
    H: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    B: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    F: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
{
    let gutter_pt = (cfg.inner_w - cfg.body_w).max(0.0);
    let mut spec = ModalShellSpec::new(cfg.modal_id, cfg.widget_id, cfg.title);
    spec.scroll_id_salt = Some(egui::Id::unique(cfg.scroll_id));
    spec.min_size = Vec2::new(cfg.inner_w, 0.0);
    spec.max_size = Vec2::new(cfg.inner_w, cfg.max_h);
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt, always_visible: false };
    spec.scroll_max_height = Some(cfg.body_max_h);
    spec.muted_scroll_visuals = true;
    spec.use_window_frame = true;
    spec.header_bottom_space = cfg.tokens.metrics.space_md;
    spec.post_header_space = cfg.tokens.metrics.space_lg;
    if let Some(close) = close_btn {
        spec.show_close_x = true;
        spec.close_widget_id = Some(close.widget_id);
        spec.close_label = Some(close.label);
    }

    let tokens = frame.tokens;
    let footer_sep = cfg.footer_separator;
    let out = show_modal_shell(
        frame,
        spec,
        shared,
        header_extra,
        |ui, _w, _h, meta, shared| body_fn(ui, meta, shared),
        |ui, meta, shared| {
            ui.add_space(tokens.metrics.space_lg);
            if footer_sep {
                let sep_w = ui.available_width().max(tokens.metrics.min_hit_target_pt);
                let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(sep_w, tokens.metrics.stroke_thin_pt), Sense::hover());
                super::paint_hline_snapped(
                    ui.painter(),
                    sep_rect.left(),
                    sep_rect.right(),
                    sep_rect.center().y,
                    Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                );
                ui.add_space(tokens.metrics.space_md);
            }
            footer_fn(ui, meta, shared);
        },
    );
    (out.capture, out.close_x_clicked)
}

/// Configuration for [`link_button`] (canonical borderless clickable text link, `R20.14`).
pub struct LinkButtonSpec<'a> {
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
    pub const fn new(widget_id: &'a str, label: &'a str, z_layer: ZLayer) -> Self {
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
pub fn link_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: LinkButtonSpec<'_>) -> Response {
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
    let text_y = super::centered_singleline_text_y(ui.painter(), rect, &galley);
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
        show_resolved_tooltip(
            tokens,
            resp,
            ControlTooltipSpec {
                enabled: spec.enabled,
                disabled_reason: spec.disabled_reason,
                ellipsized,
                label: spec.label,
                custom_tip: None,
                mode: spec.tooltip_mode,
            },
        )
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
pub struct AnalysisParamFooterSpec<'a> {
    pub locale: &'a str,
    pub is_create_mode: bool,
    pub show_method_reference: bool,
    pub method_reference_open: bool,
    pub ok_enablement: ControlEnablement,
    pub apply_enablement: ControlEnablement,
}

/// Action emitted by [`render_analysis_param_footer`] (`R10.45`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisParamFooterAction {
    None,
    Cancel,
    ToggleMethodReference,
    Apply,
    Commit,
}

struct AnalysisFooterButtonSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    tooltip: Option<&'a str>,
    primary: bool,
    selected: bool,
    enablement: &'a ControlEnablement,
}

fn render_analysis_footer_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: AnalysisFooterButtonSpec<'_>) -> bool {
    let AnalysisFooterButtonSpec { widget_id, label, tooltip, primary, selected, enablement } = spec;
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
/// `[Method Reference]        Cancel · [Apply] · Primary`
///
/// - Create mode (`is_create_mode == true`): Primary = **Run Analysis**, Apply omitted.
/// - Edit mode (`is_create_mode == false`): Apply (**Apply**) + Primary (**OK**).
/// - Wide (`>= 640 pt`): leading `[Method Reference]`, trailing `Cancel · [Apply] · Primary`.
/// - Compact (`< 640 pt`): `horizontal_wrapped` in the exact same order.
pub fn render_analysis_param_footer(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &AnalysisParamFooterSpec<'_>,
) -> AnalysisParamFooterAction {
    let enabled = ControlEnablement::enabled();
    let cancel_lbl = tr(spec.locale, "btn.cancel");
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
    if spec.show_method_reference {
        needed_w += measure_btn(method_ref_lbl, false) + gap;
    }
    let avail_w = ui.available_width();
    let method_ref_btn = || AnalysisFooterButtonSpec {
        widget_id: "dialog.button.method_ref",
        label: method_ref_lbl,
        tooltip: None,
        primary: false,
        selected: spec.method_reference_open,
        enablement: &enabled,
    };
    let cancel_btn = || AnalysisFooterButtonSpec {
        widget_id: "modal.cancel",
        label: cancel_lbl,
        tooltip: None,
        primary: false,
        selected: false,
        enablement: &enabled,
    };
    let apply_btn = || AnalysisFooterButtonSpec {
        widget_id: "modal.apply",
        label: apply_lbl,
        tooltip: None,
        primary: false,
        selected: false,
        enablement: &spec.apply_enablement,
    };
    let ok_btn = || AnalysisFooterButtonSpec {
        widget_id: "modal.ok",
        label: primary_lbl,
        tooltip: None,
        primary: true,
        selected: false,
        enablement: &spec.ok_enablement,
    };
    if needed_w + 8.0 > avail_w {
        ui.horizontal_wrapped(|ui| {
            if spec.show_method_reference && render_analysis_footer_button(ui, tokens, meta, method_ref_btn()) {
                action = AnalysisParamFooterAction::ToggleMethodReference;
            }
            if render_analysis_footer_button(ui, tokens, meta, cancel_btn()) {
                action = AnalysisParamFooterAction::Cancel;
            }
            if !spec.is_create_mode && render_analysis_footer_button(ui, tokens, meta, apply_btn()) {
                action = AnalysisParamFooterAction::Apply;
            }
            if render_analysis_footer_button(ui, tokens, meta, ok_btn()) {
                action = AnalysisParamFooterAction::Commit;
            }
        });
    } else {
        ui.horizontal(|ui| {
            if spec.show_method_reference && render_analysis_footer_button(ui, tokens, meta, method_ref_btn()) {
                action = AnalysisParamFooterAction::ToggleMethodReference;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_analysis_footer_button(ui, tokens, meta, ok_btn()) {
                    action = AnalysisParamFooterAction::Commit;
                }
                if !spec.is_create_mode && render_analysis_footer_button(ui, tokens, meta, apply_btn()) {
                    action = AnalysisParamFooterAction::Apply;
                }
                if render_analysis_footer_button(ui, tokens, meta, cancel_btn()) {
                    action = AnalysisParamFooterAction::Cancel;
                }
            });
        });
    }

    action
}

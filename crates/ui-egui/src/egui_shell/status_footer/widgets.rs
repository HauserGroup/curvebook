//! Low-level footer chip, divider, and summary-label rendering primitives.

use curvebook_math::SafeClamp;
use egui::{Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};

use super::layout_fit::{footer_ctrl_h, footer_ui_scale};
use crate::egui_shell::icons::{ICON_BADGE_PT, ICON_INLINE_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;

#[inline]
fn is_footer_toggle_widget(widget_id: &str) -> bool {
    matches!(widget_id, "status.zoom.fit" | "status.rulers" | "status.gallery")
        || (widget_id.starts_with("status.kind.") && widget_id != "status.kind.menu")
}

pub(super) struct FooterChipSpec<'a> {
    pub(super) label: &'a str,
    pub(super) icon: Option<IconId>,
    pub(super) a11y_label: Option<&'a str>,
    pub(super) tooltip: &'a str,
    pub(super) max_w: f32,
    pub(super) min_w: f32,
    pub(super) monospace: bool,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) accent_override: Option<Color32>,
    pub(super) widget_id: &'a str,
    pub(super) role: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) disabled_reason: Option<&'a str>,
}

pub(super) fn draw_footer_chip(ui: &mut egui::Ui, tokens: &Tokens, spec: FooterChipSpec<'_>, meta: &mut FrameInspectMeta) -> Response {
    let FooterChipSpec {
        label,
        icon,
        a11y_label,
        tooltip,
        max_w,
        min_w,
        monospace,
        selected,
        enabled,
        accent_override,
        widget_id,
        role,
        command_id,
        disabled_reason,
    } = spec;
    let font_id = if monospace {
        egui::FontId::monospace(tokens.metrics.font_ui_small_pt)
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
    };
    let text_color = if !enabled {
        tokens.text_disabled
    } else if let Some(ov) = accent_override {
        ov
    } else if selected {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let s = footer_ui_scale(tokens);
    let ctrl_h = footer_ctrl_h(tokens);
    let scaled_max_w = max_w * s;
    let scaled_min_w = min_w * s;
    let icon_only = icon.is_some() && label.is_empty();
    let icon_sz = (if icon_only { ICON_INLINE_PT } else { ICON_BADGE_PT }) * s.min(1.5);
    let icon_gap = if icon.is_some() && !label.is_empty() { tokens.metrics.space_xs } else { 0.0 };
    let icon_reserve = if icon.is_some() { icon_sz + icon_gap } else { 0.0 };
    let pad_x = 12.0 * s;
    let max_text_w = (scaled_max_w - pad_x - icon_reserve).max(8.0);
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font_id, text_color);
    job.wrap = egui::text::TextWrapping { max_rows: 1, break_anywhere: true, overflow_character: Some('…'), ..Default::default() };
    job.wrap.max_width = max_text_w;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let ellipsized = galley.elided;
    let content_w = if icon_only { icon_sz } else { icon_reserve + galley.size().x };
    let w = (content_w + pad_x).clamp_or_lo(scaled_min_w.min(scaled_max_w), scaled_max_w.max(12.0));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ctrl_h), if enabled { Sense::click() } else { Sense::hover() });

    if ui.is_rect_visible(rect) {
        paint_footer_chip_visuals(
            ui,
            tokens,
            &resp,
            FooterChipVisuals {
                rect,
                galley,
                text_color,
                content_w,
                icon_only,
                icon_sz,
                icon_gap,
                icon,
                widget_id,
                selected,
                enabled,
                accent_override,
            },
        );
    }

    let resolved_label = a11y_label.filter(|s| !s.is_empty()).unwrap_or(label);
    let acc_name = resolved_label.to_owned();
    let ak_role = match role {
        "menuitem" => egui::Role::MenuItem,
        "tab" => egui::Role::Tab,
        "text" => egui::Role::Label,
        _ => egui::Role::Button,
    };
    let is_toggle_chip = is_footer_toggle_widget(widget_id);
    resp.widget_info(move || {
        if is_toggle_chip || selected {
            egui::WidgetInfo::selected(ak_role, enabled, selected, acc_name.clone())
        } else {
            egui::WidgetInfo::labeled(ak_role, enabled, acc_name.clone())
        }
    });

    let effective_disabled_reason =
        if !enabled { disabled_reason.or_else(|| Some(crate::i18n::tr(tokens.locale, "status.disabled_close_dialog_first"))) } else { None };
    let resp = if !enabled {
        if let Some(reason) = effective_disabled_reason {
            crate::egui_shell::ui_kit::show_tooltip(
                &resp,
                tokens,
                crate::egui_shell::ui_kit::TooltipSpec::new(resolved_label).with_disabled_reason(reason),
            )
        } else {
            resp
        }
    } else if ellipsized && !tooltip.is_empty() && tooltip.contains(resolved_label) {
        crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(tooltip))
    } else if ellipsized {
        crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(resolved_label))
    } else if !tooltip.is_empty() && tooltip != resolved_label {
        crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(tooltip))
    } else {
        resp
    };

    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id,
                role,
                label: resolved_label,
                command_id,
                value: is_toggle_chip.then_some(serde_json::json!(selected)),
                enabled,
                disabled_reason: effective_disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(resolved_label),
            },
        );
    }
    resp
}

struct FooterChipVisuals<'a> {
    rect: egui::Rect,
    galley: std::sync::Arc<egui::Galley>,
    text_color: Color32,
    content_w: f32,
    icon_only: bool,
    icon_sz: f32,
    icon_gap: f32,
    icon: Option<IconId>,
    widget_id: &'a str,
    selected: bool,
    enabled: bool,
    accent_override: Option<Color32>,
}

fn footer_chip_icon_ink(widget_id: &str, accent_override: Option<Color32>, tokens: &Tokens) -> ToolbarIconInk {
    match widget_id {
        "status.kind.data" => ToolbarIconInk::Blue,
        "status.kind.info" => ToolbarIconInk::Cyan,
        "status.kind.results" => ToolbarIconInk::Purple,
        "status.kind.graphs" | "status.kind.layouts" => ToolbarIconInk::Orange,
        "status.link_indicator" if accent_override == Some(tokens.link_red) => ToolbarIconInk::Red,
        "status.import_warnings" | "status.figure_export_warning" => ToolbarIconInk::Red,
        _ => ToolbarIconInk::Neutral,
    }
}

pub(super) fn draw_footer_divider(ui: &mut egui::Ui, tokens: &Tokens) {
    let s = footer_ui_scale(tokens);
    let ctrl_h = footer_ctrl_h(tokens);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(5.0 * s, ctrl_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let inset = 5.0 * s;
        crate::egui_shell::ui_kit::paint_vline_snapped(
            ui.painter(),
            rect.center().x,
            rect.top() + inset,
            rect.bottom() - inset,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
        );
    }
}

fn paint_footer_chip_visuals(ui: &egui::Ui, tokens: &Tokens, resp: &Response, v: FooterChipVisuals<'_>) {
    let is_fit_btn = v.widget_id == "status.zoom.fit";
    let bg = if !v.enabled {
        Color32::TRANSPARENT
    } else if resp.is_pointer_button_down_on() {
        tokens.pressed_bg
    } else if v.selected {
        tokens.active_bg
    } else if resp.hovered() {
        tokens.hover_bg
    } else if is_fit_btn {
        tokens.button_bg
    } else {
        Color32::TRANSPARENT
    };
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let border_stroke = if v.enabled && resp.has_focus() {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if is_hc && v.enabled && (v.selected || resp.hovered()) {
        let stroke = crate::egui_shell::ui_kit::control_stroke(tokens, true, v.selected, resp.hovered());
        if v.selected { Stroke::new(stroke.width, v.accent_override.unwrap_or(tokens.accent)) } else { stroke }
    } else if is_fit_btn && v.enabled {
        let col = if v.selected || resp.hovered() { tokens.accent } else { tokens.button_border };
        Stroke::new(tokens.metrics.stroke_thin_pt, col)
    } else {
        Stroke::NONE
    };
    let paint_rect = v.rect.shrink2(Vec2::new(0.0, 2.0));
    let radius = egui::CornerRadius::same(tokens.metrics.radius_md);
    if bg != Color32::TRANSPARENT || border_stroke != Stroke::NONE {
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), paint_rect, radius, bg, border_stroke, StrokeKind::Inside);
    }
    let is_toggle_chip = is_footer_toggle_widget(v.widget_id);
    let icon_ink = footer_chip_icon_ink(v.widget_id, v.accent_override, tokens);
    let icon_palette = if v.enabled
        && let Some(ov) = v.accent_override
    {
        IconPalette::from_colors(ov, ov, ov)
    } else {
        IconPalette::toolbar_solid(tokens, icon_ink, v.enabled, false)
    };
    if v.icon_only {
        if let Some(icon_id) = v.icon {
            let icon_weight = if is_toggle_chip && v.selected && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
            paint_icon_with_palette_at(ui.painter(), v.rect.center(), v.icon_sz, icon_id, icon_weight, icon_palette);
        }
        return;
    }
    let start_x = v.rect.min.x + ((v.rect.width() - v.content_w) * 0.5).max(5.0);
    let painter = ui.painter().with_clip_rect(v.rect.shrink2(Vec2::new(3.0, 1.0)));
    let mut text_x = start_x;
    if let Some(icon_id) = v.icon {
        let icon_weight = if is_toggle_chip && v.selected && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
        paint_icon_with_palette_at(&painter, Pos2::new(start_x + v.icon_sz * 0.5, v.rect.center().y), v.icon_sz, icon_id, icon_weight, icon_palette);
        text_x += v.icon_sz + v.icon_gap;
    }
    let text_pos = Pos2::new(text_x, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), v.rect, &v.galley));
    painter.galley(text_pos, v.galley, v.text_color);
}

pub(super) struct FooterSummarySpec<'a> {
    pub(super) text: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) min_w: f32,
    pub(super) max_w: f32,
    pub(super) aligned_numerals: bool,
    pub(super) clickable: bool,
    pub(super) enabled: bool,
    pub(super) widget_id: &'a str,
}

pub(super) fn draw_footer_summary_label(ui: &mut egui::Ui, tokens: &Tokens, spec: FooterSummarySpec<'_>, meta: &mut FrameInspectMeta) -> Response {
    let font_id = if spec.aligned_numerals {
        egui::FontId::monospace(tokens.metrics.font_ui_small_pt)
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
    };
    let text_color = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
    let mut job = egui::text::LayoutJob::simple_singleline(spec.text.to_owned(), font_id, text_color);
    job.wrap = egui::text::TextWrapping { max_rows: 1, break_anywhere: true, overflow_character: Some('…'), ..Default::default() };
    job.wrap.max_width = (spec.max_w - 8.0).max(8.0);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let ellipsized = galley.elided;
    let max_w = spec.max_w.max(8.0);
    let min_w = spec.min_w.clamp_or_lo(24.0_f32.min(max_w), max_w);
    let w = (galley.size().x + 8.0).clamp_or_lo(min_w, max_w);
    let active_clickable = spec.clickable && spec.enabled;
    let ctrl_h = footer_ctrl_h(tokens);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ctrl_h), if active_clickable { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        if active_clickable && resp.hovered() {
            let hover_rect = Rect::from_min_size(rect.min, Vec2::new((galley.size().x + 8.0).min(rect.width()), rect.height()));
            ui.painter().rect_filled(hover_rect, 4.0, tokens.hover_bg);
        }
        let text_pos = Pos2::new(rect.min.x + 4.0, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley));
        let painter = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(2.0, 1.0)));
        painter.galley(text_pos, galley, text_color);
    }
    let acc_sum = spec.text.to_owned();
    let sum_role = if spec.clickable { egui::Role::Button } else { egui::Role::Label };
    let sum_en = spec.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(sum_role, sum_en, acc_sum.clone()));

    let hover_tip = if !spec.tooltip.is_empty() && (ellipsized || spec.tooltip != spec.text) {
        Some(spec.tooltip)
    } else if ellipsized {
        Some(spec.text)
    } else {
        None
    };
    let resp = if let Some(tip) = hover_tip {
        crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(tip))
    } else {
        resp
    };
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: if spec.clickable { "button" } else { "text" },
                label: spec.text,
                command_id: None,
                value: None,
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(spec.text),
            },
        );
    }
    resp
}

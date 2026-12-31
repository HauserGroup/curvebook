//! Two-column layout rails, section headers, disclosures, switches, segmented controls,
//! steppers, series chips, action grids, and range inputs for Trailing Studio Docks.

use curvebook_math::SafeClamp;
use egui::{Color32, Pos2, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::icons::{ICON_INLINE_PT, IconId, IconWeight, paint_icon_at};
use crate::egui_shell::unit_spinners::{studio_control_col_width, studio_label_galley, studio_two_col_gap};
use crate::egui_shell::{FrameInspectMeta, Tokens, ui_kit};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, is_rtl_locale, tr};
use crate::inspect::ZLayer;

use super::{StudioButtonSpec, StudioCtx, studio_sized_button};

/// Canonical fallback for disabled studio controls.
pub(in crate::egui_shell::trailing_studio) fn effective_disabled_reason<'a>(
    enabled: bool,
    reason: Option<&'a str>,
    locale: &'a str,
) -> Option<&'a str> {
    (!enabled).then(|| reason.unwrap_or_else(|| tr(locale, "studio.disabled.modal_dialog_active")))
}

/// Collapsible section disclosure row with an optional concise domain tooltip (`R31.10`).
pub(in crate::egui_shell::trailing_studio) fn studio_disclosure_button_with_tooltip(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    header: (&str, &str, Option<&str>),
    open: bool,
    enabled: bool,
) -> bool {
    let (widget_id, label, tooltip) = header;
    let m = tokens.metrics;
    let width = ui.available_width().max(48.0);
    let height = m.min_hit_target_pt;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + height <= vis_clip.top() {
        ui.allocate_space(Vec2::new(width, height));
        return false;
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), if enabled { Sense::click() } else { Sense::hover() });
    let resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    let mut ellipsized = false;
    if ui.is_rect_visible(rect) {
        let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
        let fill = if !enabled {
            Color32::TRANSPARENT
        } else if resp.is_pointer_button_down_on() {
            tokens.pressed_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if high_contrast { Stroke::new(m.stroke_thin_pt, tokens.divider) } else { Stroke::NONE };
        let r = egui::CornerRadius::same(m.radius_md);
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, r, fill, stroke, StrokeKind::Inside);
        if enabled && resp.has_focus() {
            ui_kit::paint_focus_ring_snapped(ui.painter(), rect, r, tokens);
        }

        let ppp = ui.painter().pixels_per_point();
        let chev_cx = ui_kit::snap_px(rect.left() + m.space_md, ppp);
        let chev_cy = ui_kit::snap_px(rect.center().y, ppp);
        let chev_col = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let chev_stroke = Stroke::new(ui_kit::snap_stroke_px(m.stroke_thin_pt * 1.5, ppp), chev_col);
        if open {
            let p0 = Pos2::new(chev_cx - 3.5, chev_cy - 1.5);
            let p1 = Pos2::new(chev_cx, chev_cy + 2.0);
            let p2 = Pos2::new(chev_cx + 3.5, chev_cy - 1.5);
            ui.painter().line_segment([p0, p1], chev_stroke);
            ui.painter().line_segment([p1, p2], chev_stroke);
        } else if is_rtl_locale(tokens.locale) {
            let p0 = Pos2::new(chev_cx + 2.0, chev_cy - 3.5);
            let p1 = Pos2::new(chev_cx - 2.0, chev_cy);
            let p2 = Pos2::new(chev_cx + 2.0, chev_cy + 3.5);
            ui.painter().line_segment([p0, p1], chev_stroke);
            ui.painter().line_segment([p1, p2], chev_stroke);
        } else {
            let p0 = Pos2::new(chev_cx - 2.0, chev_cy - 3.5);
            let p1 = Pos2::new(chev_cx + 2.0, chev_cy);
            let p2 = Pos2::new(chev_cx - 2.0, chev_cy + 3.5);
            ui.painter().line_segment([p0, p1], chev_stroke);
            ui.painter().line_segment([p1, p2], chev_stroke);
        }

        let fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
        let text_x = rect.left() + m.space_xl + m.space_xs;
        let max_w = (rect.right() - text_x - m.space_xs).max(16.0);
        let (galley, elided) = ui_kit::elided_galley(ui.painter(), label, egui::FontId::proportional(m.font_ui_body_pt), fg, max_w, false);
        ellipsized = elided;
        let text_y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley);
        ui.painter().with_clip_rect(rect).galley(Pos2::new(text_x, text_y), galley, fg);
    }

    let acc_lbl = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, enabled, acc_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(open));
    let disabled_reason = effective_disabled_reason(enabled, None, tokens.locale);
    let resp = ui_kit::show_domain_help_tooltip(
        tokens,
        resp,
        ui_kit::ControlTooltipSpec { enabled, disabled_reason, ellipsized, label, custom_tip: tooltip, mode: ui_kit::TooltipMode::Standard },
    );
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new(widget_id, "button", label)
            .value(Some(json!({ "expanded": open })))
            .enabled(enabled)
            .disabled_reason(disabled_reason)
            .ellipsized(ellipsized),
    );
    enabled && resp.clicked()
}

pub(in crate::egui_shell::trailing_studio) enum SeriesChipSwatch<'a> {
    Single(Color32),
    Multi(&'a [Color32]),
}

pub(in crate::egui_shell::trailing_studio) struct StudioSeriesChipSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) max_w: f32,
    pub(in crate::egui_shell::trailing_studio) selected: bool,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) swatch: SeriesChipSwatch<'a>,
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
}

/// Calm neutral series-target chip with painted colored dot(s) and accent-only active selection.
pub(in crate::egui_shell::trailing_studio) fn studio_series_chip(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSeriesChipSpec<'_>,
) -> bool {
    studio_series_chip_inner(ui, tokens, meta, spec, false)
}

pub(in crate::egui_shell::trailing_studio) fn studio_series_toggle_chip(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSeriesChipSpec<'_>,
) -> bool {
    studio_series_chip_inner(ui, tokens, meta, spec, true)
}

fn studio_series_chip_inner(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSeriesChipSpec<'_>,
    allow_unpick: bool,
) -> bool {
    let m = tokens.metrics;
    let h = m.min_hit_target_pt;
    let pad_l = m.space_sm;
    let pad_r = m.space_sm;
    let dot_r = m.space_xs;
    let multi_r = 2.5_f32;
    let multi_step = multi_r * 2.0 + 1.5;
    let dot_area_w = match spec.swatch {
        SeriesChipSwatch::Single(_) => dot_r * 2.0 + m.space_xs,
        SeriesChipSwatch::Multi(colors) => {
            let n = colors.len().clamp_or_lo(1, 3) as f32;
            multi_r * 2.0 + (n - 1.0) * multi_step + m.space_xs
        }
    };
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_primary
    };
    let font = egui::FontId::proportional(m.font_ui_body_pt);
    let max_text_w = (spec.max_w - pad_l - dot_area_w - pad_r).max(m.min_hit_target_pt);
    let (galley, ellipsized) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), spec.label, font, fg, max_text_w, false);
    let w = (pad_l + dot_area_w + galley.size().x + pad_r).clamp_or_lo(m.min_hit_target_pt, spec.max_w.max(m.min_hit_target_pt));

    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(w, h));
        return false;
    }

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), if spec.enabled { Sense::click() } else { Sense::hover() });
    resp = resp.on_hover_cursor(if spec.enabled && !spec.selected { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    if ui.is_rect_visible(rect) {
        let fill = if !spec.enabled {
            Color32::TRANSPARENT
        } else if resp.is_pointer_button_down_on() {
            tokens.pressed_bg
        } else if spec.selected {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            Stroke::new(m.stroke_thin_pt, if spec.selected { tokens.accent } else { tokens.divider })
        } else {
            Stroke::NONE
        };
        let r = egui::CornerRadius::same(m.radius_sm.max(4));
        if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
            crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, r, fill, stroke, StrokeKind::Inside);
        }
        if spec.enabled && resp.has_focus() {
            ui_kit::paint_focus_ring_snapped(ui.painter(), rect, r, tokens);
        }

        let cy = rect.center().y;
        let dot_ring = Stroke::new(m.stroke_thin_pt, if spec.enabled { tokens.border } else { tokens.divider });
        match spec.swatch {
            SeriesChipSwatch::Single(color) => {
                let cx = rect.left() + pad_l + dot_r;
                let fill_col = if spec.enabled { color } else { tokens.text_disabled };
                ui.painter().circle(Pos2::new(cx, cy), dot_r, fill_col, dot_ring);
            }
            SeriesChipSwatch::Multi(colors) => {
                let shown: &[Color32] = if colors.len() > 3 { &colors[..3] } else { colors };
                if shown.is_empty() {
                    let cx = rect.left() + pad_l + multi_r;
                    ui.painter().circle(Pos2::new(cx, cy), multi_r, tokens.accent, dot_ring);
                } else {
                    for (idx, &col) in shown.iter().enumerate() {
                        let cx = rect.left() + pad_l + multi_r + (idx as f32) * multi_step;
                        let fill_col = if spec.enabled { col } else { tokens.text_disabled };
                        ui.painter().circle_filled(Pos2::new(cx, cy), multi_r, fill_col);
                    }
                }
            }
        }

        let text_x = rect.left() + pad_l + dot_area_w;
        let text_y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley);
        ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(text_x, text_y), galley, fg);
    }

    let acc_lbl = spec.label.to_owned();
    let en = spec.enabled;
    let sel = spec.selected;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, en, sel, acc_lbl.clone()));
    let disabled_reason = effective_disabled_reason(spec.enabled, None, tokens.locale);
    resp = ui_kit::show_domain_help_tooltip(
        tokens,
        resp,
        ui_kit::ControlTooltipSpec {
            enabled: spec.enabled,
            disabled_reason,
            ellipsized,
            label: spec.label,
            custom_tip: (!spec.tooltip.is_empty()).then_some(spec.tooltip),
            mode: ui_kit::TooltipMode::Standard,
        },
    );
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new(spec.widget_id, "button", spec.label)
            .value(Some(json!({ "selected": spec.selected })))
            .enabled(spec.enabled)
            .disabled_reason(disabled_reason)
            .ellipsized(ellipsized),
    );
    spec.enabled && (allow_unpick || !spec.selected) && resp.clicked()
}

pub(in crate::egui_shell::trailing_studio) struct StudioTextInputSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) id: egui::Id,
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) hint: &'a str,
    pub(in crate::egui_shell::trailing_studio) width: f32,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
}

/// Single-line `24 pt`-minimum text input recorded in `FrameInspectMeta` at `ZLayer::Workspace`,
/// with an optional domain-specific `disabled_reason` (`I4.7`).
pub(in crate::egui_shell::trailing_studio) fn studio_text_input(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    text: &mut String,
    spec: &StudioTextInputSpec<'_>,
    disabled_reason: Option<&str>,
) -> egui::Response {
    let min_h = tokens.metrics.min_hit_target_pt;
    let w = spec.width.max(min_h);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    let is_focused = ui.ctx().memory(|m| m.has_focus(spec.id));
    if !is_focused && (row_top >= vis_clip.bottom() || row_top + min_h <= vis_clip.top()) {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(w, min_h), Sense::hover());
        return resp;
    }
    let edit = crate::egui_shell::ui_kit::singleline_text_edit(text).id(spec.id).hint_text(spec.hint).desired_width(w).min_size(Vec2::new(w, min_h));
    let mut resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| ui.add_enabled(spec.enabled, edit));
    let eff_reason = effective_disabled_reason(spec.enabled, disabled_reason, tokens.locale);
    if let Some(reason) = eff_reason {
        resp = ui_kit::show_tooltip(&resp, tokens, ui_kit::TooltipSpec::new(spec.label).with_disabled_reason(reason));
    }
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new(spec.widget_id, "textbox", spec.label)
            .value(Some(json!(text.as_str())))
            .enabled(spec.enabled)
            .disabled_reason(eff_reason),
    );
    resp
}

pub(in crate::egui_shell::trailing_studio) fn record_studio_error_label(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    text: &str,
) {
    let m = tokens.metrics;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = m.space_xs;
        let (icon_rect, _) = row.allocate_exact_size(Vec2::new(ICON_INLINE_PT, m.line_height_ui_small_pt), Sense::hover());
        if row.is_rect_visible(icon_rect) {
            paint_icon_at(row.painter(), icon_rect.center(), ICON_INLINE_PT, IconId::XCircle, IconWeight::Fill, tokens.error);
        }
        let resp = row.add(egui::Label::new(egui::RichText::new(text).size(m.font_ui_small_pt).color(tokens.error)).wrap());
        let ak_text = text.to_owned();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Alert, true, ak_text.clone()));
        row.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_role(egui::accesskit::Role::Alert);
            node.set_live(egui::accesskit::Live::Polite);
        });
        FormCtx::workspace(row, tokens, meta).record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new(widget_id, "alert", text));
    });
}

/// Shared two-column split for Inspector property rows (`V4.11`, `V7.8`, `R10.65`).
///
/// Shares [`studio_control_col_width`] and [`studio_two_col_gap`] with `render_scrub_unit_field`
/// so dropdowns, segmented pickers, and scrub-unit spinners align on one vertical leading edge.
pub(in crate::egui_shell::trailing_studio) fn studio_two_col_widths(avail_w: f32, tokens: &Tokens) -> (f32, f32) {
    let m = tokens.metrics;
    let gap = studio_two_col_gap(tokens);
    let right = studio_control_col_width(avail_w, tokens);
    let left = (avail_w - right - gap).max(40.0);
    let final_right = (avail_w - left - gap).max(m.min_hit_target_pt * 3.0);
    (left, final_right)
}

/// Calm section header with optional hairline divider (`V4.3`, `V7.8`), harmonized with Navigator.
pub(in crate::egui_shell::trailing_studio) fn studio_section_header(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    title: &str,
    meta_right: Option<&str>,
    top_divider: bool,
) {
    studio_section_header_inner(ui, tokens, title, meta_right, top_divider, None);
}

/// Calm section header with a concise domain tooltip attached to the section title (`R31.10`).
pub(in crate::egui_shell::trailing_studio) fn studio_section_header_with_tooltip(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    title: &str,
    meta_right: Option<&str>,
    top_divider: bool,
    tooltip: &str,
) {
    studio_section_header_inner(ui, tokens, title, meta_right, top_divider, Some(tooltip));
}

fn studio_section_header_inner(ui: &mut egui::Ui, tokens: &Tokens, title: &str, meta_right: Option<&str>, top_divider: bool, tooltip: Option<&str>) {
    let m = tokens.metrics;
    let avail_w = ui.available_width().max(48.0);
    if top_divider {
        let sep_h = (m.space_lg - 2.0 * ui.spacing().item_spacing.y).max(m.space_xs);
        let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, sep_h), Sense::hover());
        if ui.is_rect_visible(sep_rect) {
            let y = sep_rect.center().y;
            ui.painter().hline(sep_rect.x_range(), y, Stroke::new(m.stroke_thin_pt, tokens.divider));
        }
    }
    let clean_title = title.trim_end_matches([':', '：', ' ']);
    let font = crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens);
    ui.allocate_ui_with_layout(Vec2::new(avail_w, m.line_height_ui_section_pt), egui::Layout::left_to_right(egui::Align::Center), |row| {
        let lbl = row.add(egui::Label::new(egui::RichText::new(clean_title).font(font).color(tokens.text_strong)).sense(Sense::hover()));
        if let Some(tip) = tooltip {
            let _ = ui_kit::show_domain_tooltip(&lbl, tokens, clean_title, false, ui_kit::TooltipSpec::new(clean_title).with_summary(tip));
        }
        if let Some(meta_text) = meta_right {
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                r.label(egui::RichText::new(meta_text).size(m.font_ui_small_pt).color(tokens.text_muted));
            });
        }
    });
}

/// Compact subheader label with a concise domain tooltip (`R31.10`).
pub(in crate::egui_shell::trailing_studio) fn studio_subheader_with_tooltip(ui: &mut egui::Ui, tokens: &Tokens, label: &str, tooltip: &str) {
    let clean = label.trim_end_matches([':', '：', ' ']);
    let font = crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens);
    let resp = ui.add(egui::Label::new(egui::RichText::new(label).font(font).color(tokens.text_strong)).sense(Sense::hover()));
    let _ = ui_kit::show_domain_tooltip(&resp, tokens, clean, false, ui_kit::TooltipSpec::new(clean).with_summary(tooltip));
}

/// Muted small caption label with a concise domain tooltip (`R31.10`).
pub(in crate::egui_shell::trailing_studio) fn studio_dim_label_with_tooltip(ui: &mut egui::Ui, tokens: &Tokens, label: &str, tooltip: &str) {
    let clean = label.trim_end_matches([':', '：', ' ']);
    let resp =
        ui.add(egui::Label::new(egui::RichText::new(label).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).sense(Sense::hover()));
    let _ = ui_kit::show_domain_tooltip(&resp, tokens, clean, false, ui_kit::TooltipSpec::new(clean).with_summary(tooltip));
}

/// Consistent muted `13 pt` field label for full-width stacked Inspector controls (`V4.11`, `#1.2`).
pub(in crate::egui_shell::trailing_studio) fn studio_field_label(ui: &mut egui::Ui, tokens: &Tokens, label: &str, enabled: bool) {
    let clean = label.trim_end_matches([':', '：', ' ']);
    let fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    ui.label(egui::RichText::new(clean).size(tokens.metrics.font_ui_body_pt).color(fg));
}

/// Muted `13 pt` field label with a concise domain tooltip (`R31.10`).
pub(in crate::egui_shell::trailing_studio) fn studio_field_label_with_tooltip(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    tooltip: &str,
    enabled: bool,
) {
    let clean = label.trim_end_matches([':', '：', ' ']);
    let fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let resp = ui.add(egui::Label::new(egui::RichText::new(clean).size(tokens.metrics.font_ui_body_pt).color(fg)).sense(Sense::hover()));
    let _ = ui_kit::show_domain_tooltip(&resp, tokens, clean, false, ui_kit::TooltipSpec::new(clean).with_summary(tooltip));
}

/// Strict two-column property row: muted label on the left, aligned control region on the right.
pub(in crate::egui_shell::trailing_studio) fn studio_two_col_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    enabled: bool,
    add_right: impl FnOnce(&mut egui::Ui, f32),
) {
    let m = tokens.metrics;
    let gap = studio_two_col_gap(tokens);
    let avail_w = ui.available_width().max(110.0);
    let (label_w, right_w) = studio_two_col_widths(avail_w, tokens);
    let ctrl_h = m.min_hit_target_pt;
    let clean_label = label.trim_end_matches([':', '：', ' ']);
    let fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let (galley, ellipsized, row_h) = studio_label_galley(ui.painter(), clean_label, fg, label_w, tokens);
    ui.allocate_ui_with_layout(Vec2::new(avail_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |row| {
        row.spacing_mut().item_spacing.x = 0.0;
        let (lbl_slot, lbl_resp) = row.allocate_exact_size(Vec2::new(label_w, row_h), Sense::hover());
        row.add_space(gap);
        let right_resp = row
            .allocate_ui_with_layout(Vec2::new(right_w, ctrl_h), egui::Layout::left_to_right(egui::Align::Center), |right_ui| {
                right_ui.set_width(right_w);
                add_right(right_ui, right_w);
            })
            .response;
        let single_line = galley.rows.len() <= 1;
        let lbl_rect = if single_line {
            egui::Rect::from_min_max(Pos2::new(lbl_slot.left(), right_resp.rect.top()), Pos2::new(lbl_slot.right(), right_resp.rect.bottom()))
        } else {
            lbl_slot
        };
        if row.is_rect_visible(lbl_rect) {
            let y = if single_line {
                ui_kit::centered_singleline_text_y(row.painter(), lbl_rect, &galley)
            } else {
                lbl_rect.center().y - galley.size().y * 0.5
            };
            row.painter().with_clip_rect(lbl_rect.intersect(row.clip_rect())).galley(Pos2::new(lbl_rect.left(), y), galley, fg);
            if ellipsized {
                let _ = ui_kit::show_tooltip(&lbl_resp, tokens, ui_kit::TooltipSpec::new(clean_label));
            }
        }
    });
}

pub(in crate::egui_shell::trailing_studio) struct StudioSegmentItem<'a> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) selected: bool,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
}

/// Recessed segmented control track delegating to [`crate::egui_shell::ui_kit::segmented_control`].
pub(in crate::egui_shell::trailing_studio) fn studio_segmented_bar(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    items: &[StudioSegmentItem<'_>],
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let dis = tr(tokens.locale, "studio.disabled.modal_dialog_active");
    let seg_opts: Vec<crate::egui_shell::ui_kit::SegmentedOption<'_>> = items
        .iter()
        .map(|item| crate::egui_shell::ui_kit::SegmentedOption {
            widget_id: item.widget_id,
            label: item.label,
            tooltip: (!item.tooltip.is_empty()).then_some(item.tooltip),
            value: None,
            disabled_reason: (!item.enabled).then_some(dis),
        })
        .collect();
    let selected = items.iter().position(|item| item.selected).unwrap_or(usize::MAX);
    let enabled = items.iter().all(|item| item.enabled);
    crate::egui_shell::ui_kit::segmented_control(ui, tokens, meta, &seg_opts, selected, enabled, ZLayer::Workspace)
}

pub(in crate::egui_shell::trailing_studio) struct StudioStepperSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) value_text: &'a str,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) dec_widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) inc_widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) can_dec: bool,
    pub(in crate::egui_shell::trailing_studio) can_inc: bool,
    pub(in crate::egui_shell::trailing_studio) dec_disabled_reason: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) inc_disabled_reason: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) command_id: Option<&'a str>,
}

/// Unified bordered `[ − | value | + ]` stepper control. Returns `(dec_clicked, inc_clicked)`.
pub(in crate::egui_shell::trailing_studio) fn studio_stepper(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioStepperSpec<'_>,
) -> (bool, bool) {
    let m = tokens.metrics;
    let w = ui.available_width().max(84.0);
    let h = m.min_hit_target_pt;
    let btn_w = 26.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    let dec_rect = egui::Rect::from_min_size(rect.min, Vec2::new(btn_w, h));
    let inc_rect = egui::Rect::from_min_size(Pos2::new(rect.right() - btn_w, rect.top()), Vec2::new(btn_w, h));
    let val_rect = egui::Rect::from_min_max(Pos2::new(dec_rect.right(), rect.top()), Pos2::new(inc_rect.left(), rect.bottom()));

    let mut dec_resp = ui
        .interact(
            dec_rect,
            ui.make_persistent_id(("egui_shell.studio_stepper", spec.dec_widget_id)),
            if spec.can_dec { Sense::click() } else { Sense::hover() },
        )
        .on_hover_cursor(if spec.can_dec { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    let mut inc_resp = ui
        .interact(
            inc_rect,
            ui.make_persistent_id(("egui_shell.studio_stepper", spec.inc_widget_id)),
            if spec.can_inc { Sense::click() } else { Sense::hover() },
        )
        .on_hover_cursor(if spec.can_inc { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let r = egui::CornerRadius::same(m.radius_md);
    let inner_r = m.radius_md.saturating_sub(1);
    let any_enabled = spec.can_dec || spec.can_inc;
    let outer_fill = if any_enabled { tokens.input_bg } else { tokens.panel_bg };
    let outer_border =
        if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) && any_enabled { tokens.input_border } else { tokens.divider };
    crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, r, outer_fill, Stroke::new(m.stroke_thin_pt, outer_border), StrokeKind::Inside);
    let dec_bg = if !spec.can_dec {
        Color32::TRANSPARENT
    } else if dec_resp.is_pointer_button_down_on() {
        tokens.pressed_bg
    } else if dec_resp.hovered() {
        tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let inc_bg = if !spec.can_inc {
        Color32::TRANSPARENT
    } else if inc_resp.is_pointer_button_down_on() {
        tokens.pressed_bg
    } else if inc_resp.hovered() {
        tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    if dec_bg != Color32::TRANSPARENT {
        ui_kit::paint_rect_snapped(
            ui.painter(),
            dec_rect.shrink(m.stroke_thin_pt),
            egui::CornerRadius { nw: inner_r, sw: inner_r, ne: 0, se: 0 },
            dec_bg,
            Stroke::NONE,
            StrokeKind::Inside,
        );
    }
    if inc_bg != Color32::TRANSPARENT {
        ui_kit::paint_rect_snapped(
            ui.painter(),
            inc_rect.shrink(m.stroke_thin_pt),
            egui::CornerRadius { nw: 0, sw: 0, ne: inner_r, se: inner_r },
            inc_bg,
            Stroke::NONE,
            StrokeKind::Inside,
        );
    }
    let sep = Stroke::new(m.stroke_thin_pt, tokens.divider);
    ui_kit::paint_vline_snapped(ui.painter(), dec_rect.right(), rect.top() + 1.0, rect.bottom() - 1.0, sep);
    ui_kit::paint_vline_snapped(ui.painter(), inc_rect.left(), rect.top() + 1.0, rect.bottom() - 1.0, sep);

    let dec_fg = if spec.can_dec { tokens.text_primary } else { tokens.text_disabled };
    let inc_fg = if spec.can_inc { tokens.text_primary } else { tokens.text_disabled };
    let val_fg = if !any_enabled {
        tokens.text_disabled
    } else if spec.value_text == "\u{2014}" {
        tokens.text_muted
    } else {
        tokens.text_strong
    };
    let ppp = ui.painter().pixels_per_point();
    let sym_font = egui::FontId::proportional(m.font_ui_body_pt);
    let dec_galley = ui.painter().layout_no_wrap(String::from("\u{2212}"), sym_font.clone(), dec_fg);
    let inc_galley = ui.painter().layout_no_wrap(String::from("+"), sym_font, inc_fg);
    let val_font = crate::egui_shell::fonts::aligned_numeral_font_id(ui.ctx(), tokens);
    let val_galley = ui.painter().layout_no_wrap(spec.value_text.to_owned(), val_font, val_fg);
    ui.painter().galley(
        Pos2::new(
            ui_kit::snap_px(dec_rect.center().x - dec_galley.size().x * 0.5, ppp),
            ui_kit::centered_singleline_text_y(ui.painter(), dec_rect, &dec_galley),
        ),
        dec_galley,
        dec_fg,
    );
    ui.painter().galley(
        Pos2::new(
            ui_kit::snap_px(inc_rect.center().x - inc_galley.size().x * 0.5, ppp),
            ui_kit::centered_singleline_text_y(ui.painter(), inc_rect, &inc_galley),
        ),
        inc_galley,
        inc_fg,
    );
    ui.painter().with_clip_rect(val_rect.shrink(m.stroke_thin_pt)).galley(
        Pos2::new(
            ui_kit::snap_px(val_rect.center().x - val_galley.size().x * 0.5, ppp),
            ui_kit::centered_singleline_text_y(ui.painter(), val_rect, &val_galley),
        ),
        val_galley,
        val_fg,
    );
    if spec.can_dec && dec_resp.has_focus() {
        ui_kit::paint_focus_ring_snapped(ui.painter(), dec_rect, egui::CornerRadius { nw: m.radius_md, sw: m.radius_md, ne: 0, se: 0 }, tokens);
    }
    if spec.can_inc && inc_resp.has_focus() {
        ui_kit::paint_focus_ring_snapped(ui.painter(), inc_rect, egui::CornerRadius { nw: 0, sw: 0, ne: m.radius_md, se: m.radius_md }, tokens);
    }

    let clean_tip = spec.tooltip.trim().trim_end_matches([':', '：', ' ']);
    let step_name = |plain: &str, named: &str| {
        if clean_tip.is_empty() { tr(tokens.locale, plain).to_owned() } else { tr(tokens.locale, named).replace("{name}", clean_tip) }
    };
    let dec_name = step_name("a11y.stepper.decrease", "a11y.stepper.decrease_named");
    let inc_name = step_name("a11y.stepper.increase", "a11y.stepper.increase_named");
    let can_dec = spec.can_dec;
    let dec_a11y = dec_name.clone();
    dec_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_dec, dec_a11y.clone()));
    let can_inc = spec.can_inc;
    let inc_a11y = inc_name.clone();
    inc_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_inc, inc_a11y.clone()));
    if !spec.tooltip.is_empty() || spec.dec_disabled_reason.is_some() {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.tooltip);
        if !spec.can_dec
            && let Some(r) = spec.dec_disabled_reason
        {
            tip = tip.with_disabled_reason(r);
        }
        dec_resp = crate::egui_shell::ui_kit::show_tooltip(&dec_resp, tokens, tip);
    }
    if !spec.tooltip.is_empty() || spec.inc_disabled_reason.is_some() {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.tooltip);
        if !spec.can_inc
            && let Some(r) = spec.inc_disabled_reason
        {
            tip = tip.with_disabled_reason(r);
        }
        inc_resp = crate::egui_shell::ui_kit::show_tooltip(&inc_resp, tokens, tip);
    }
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &dec_resp,
        crate::egui_shell::FrameInspectEntryInput::new(spec.dec_widget_id, "button", "-")
            .command_id(spec.command_id)
            .enabled(spec.can_dec)
            .disabled_reason(spec.dec_disabled_reason),
    );
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &inc_resp,
        crate::egui_shell::FrameInspectEntryInput::new(spec.inc_widget_id, "button", "+")
            .command_id(spec.command_id)
            .enabled(spec.can_inc)
            .disabled_reason(spec.inc_disabled_reason),
    );
    (spec.can_dec && dec_resp.clicked(), spec.can_inc && inc_resp.clicked())
}

pub(in crate::egui_shell::trailing_studio) struct StudioSwitchPatchSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) checked: bool,
    pub(in crate::egui_shell::trailing_studio) tooltip: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) disabled_reason: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
}

impl<'a> StudioSwitchPatchSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) const fn new(widget_id: &'a str, label: &'a str, checked: bool, enabled: bool) -> Self {
        Self { widget_id, label, checked, tooltip: None, disabled_reason: None, enabled }
    }

    pub(in crate::egui_shell::trailing_studio) const fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    pub(in crate::egui_shell::trailing_studio) const fn with_disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

/// Self-recording workspace switch row that invokes `on_toggle(next_checked)` when clicked.
pub(in crate::egui_shell::trailing_studio) fn studio_switch_patch_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSwitchPatchSpec<'_>,
    on_toggle: impl FnOnce(bool),
) -> bool {
    let clicked = if spec.disabled_reason.is_none() {
        FormCtx::workspace(ui, tokens, meta).workspace_switch_row(spec.widget_id, spec.label, spec.checked, spec.tooltip, spec.enabled)
    } else {
        let disabled_reason = effective_disabled_reason(spec.enabled, spec.disabled_reason, tokens.locale);
        ui_kit::switch_row(
            ui,
            tokens,
            meta,
            ui_kit::SwitchRowSpec {
                widget_id: spec.widget_id,
                label: spec.label,
                checked: spec.checked,
                enabled: spec.enabled,
                disabled_reason,
                tooltip: spec.tooltip,
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: serde_json::Value::Bool(spec.checked),
                tooltip_mode: ui_kit::TooltipMode::Standard,
            },
        )
    };
    if clicked {
        on_toggle(!spec.checked);
        true
    } else {
        false
    }
}

pub(in crate::egui_shell::trailing_studio) struct StudioSegmentedOption<'a, T> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) tooltip: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) inspect_value: Option<serde_json::Value>,
    pub(in crate::egui_shell::trailing_studio) value: T,
}

impl<'a, T> StudioSegmentedOption<'a, T> {
    pub(in crate::egui_shell::trailing_studio) const fn new(widget_id: &'a str, label: &'a str, value: T) -> Self {
        Self { widget_id, label, tooltip: None, inspect_value: None, value }
    }

    pub(in crate::egui_shell::trailing_studio) const fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    pub(in crate::egui_shell::trailing_studio) fn with_inspect_value(mut self, inspect_value: serde_json::Value) -> Self {
        self.inspect_value = Some(inspect_value);
        self
    }
}

/// Self-recording workspace segmented control that invokes `on_select(value)` when changed,
/// with an optional domain-specific `disabled_reason` (`I4.7`).
pub(in crate::egui_shell::trailing_studio) fn studio_segmented_patch_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    sctx: &mut StudioCtx<'_>,
    options: &[StudioSegmentedOption<'_, T>],
    current: Option<T>,
    tooltips: (Option<&str>, Option<&str>),
    enabled: bool,
    on_select: impl FnOnce(T),
) {
    let (default_tooltip, disabled_reason) = tooltips;
    let dis = effective_disabled_reason(enabled, disabled_reason, sctx.tokens.locale);
    let seg_opts: Vec<crate::egui_shell::ui_kit::SegmentedOption<'_>> = options
        .iter()
        .map(|opt| crate::egui_shell::ui_kit::SegmentedOption {
            widget_id: opt.widget_id,
            label: opt.label,
            tooltip: opt.tooltip.or(default_tooltip),
            value: opt.inspect_value.clone(),
            disabled_reason: dis,
        })
        .collect();
    let active_idx = current.and_then(|cur| options.iter().position(|opt| opt.value == cur)).unwrap_or(usize::MAX);
    if let Some(chosen) = crate::egui_shell::ui_kit::segmented_control(ui, sctx.tokens, sctx.meta, &seg_opts, active_idx, enabled, ZLayer::Workspace)
        && let Some(opt) = options.get(chosen)
    {
        on_select(opt.value);
    }
}

pub(in crate::egui_shell::trailing_studio) struct StudioChipOption<'a, T> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) selected: bool,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) disabled_reason: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) value: T,
}

impl<'a, T> StudioChipOption<'a, T> {
    pub(in crate::egui_shell::trailing_studio) const fn new(
        widget_id: &'a str,
        label: &'a str,
        tooltip: &'a str,
        selected: bool,
        enabled: bool,
        value: T,
    ) -> Self {
        Self { widget_id, label, tooltip, selected, enabled, disabled_reason: None, value }
    }

    pub(in crate::egui_shell::trailing_studio) const fn with_disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

/// Render a fixed-column grid of equal-width bordered studio buttons (`V4.11`, `V7.4`).
/// Replaces ragged free-wrapping chip rows for compact icon/preset strips (2–4 items).
pub(in crate::egui_shell::trailing_studio) fn studio_action_grid<'a, T>(
    ui: &mut egui::Ui,
    sctx: &mut StudioCtx<'_>,
    cols: usize,
    pick_one: bool,
    command_id: Option<&str>,
    items: impl IntoIterator<Item = StudioChipOption<'a, T>>,
    mut on_click: impl FnMut(T),
) {
    let tokens = sctx.tokens;
    let cols = cols.max(1);
    let gap = tokens.metrics.space_xs;
    let all: Vec<StudioChipOption<'a, T>> = items.into_iter().collect();
    if all.is_empty() {
        return;
    }
    let avail_w = ui.available_width().max(tokens.metrics.min_hit_target_pt * (cols as f32));
    let cell_w = ((avail_w - gap * ((cols - 1) as f32)) / (cols as f32)).max(tokens.metrics.min_hit_target_pt);
    let mut iter = all.into_iter().peekable();
    let mut first_row = true;
    while iter.peek().is_some() {
        if !first_row {
            ui.add_space(gap);
        }
        first_row = false;
        ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = gap;
            for _ in 0..cols {
                let Some(item) = iter.next() else {
                    break;
                };
                if studio_sized_button(
                    row,
                    tokens,
                    sctx.meta,
                    cell_w,
                    &StudioButtonSpec::new(item.widget_id, item.label, item.tooltip, item.enabled)
                        .with_selected(item.selected)
                        .with_pick_one(pick_one)
                        .with_command_id(command_id)
                        .with_disabled_reason(item.disabled_reason),
                ) {
                    on_click(item.value);
                }
            }
        });
    }
}

/// Parse an optional `[min, max]` localized numeric range pair where empty/empty yields `Ok(None)`.
pub(in crate::egui_shell::trailing_studio) fn parse_studio_range_pair(
    min_raw: &str,
    max_raw: &str,
    label_prefix: &str,
    preset: &LocalePreset,
) -> Result<Option<(f64, f64)>, String> {
    let lo_s = min_raw.trim();
    let hi_s = max_raw.trim();
    if lo_s.is_empty() && hi_s.is_empty() {
        return Ok(None);
    }
    if lo_s.is_empty() || hi_s.is_empty() {
        return Err(format!("Enter both {label_prefix} Min and Max, or leave both empty for Auto"));
    }
    let Some(lo) = parse_localized_number_input(lo_s, preset).filter(|v| v.is_finite()) else {
        return Err(format!("Invalid {label_prefix} Min `{lo_s}`"));
    };
    let Some(hi) = parse_localized_number_input(hi_s, preset).filter(|v| v.is_finite()) else {
        return Err(format!("Invalid {label_prefix} Max `{hi_s}`"));
    };
    if lo >= hi {
        return Err(format!("{label_prefix} Min ({lo}) must be strictly less than Max ({hi})"));
    }
    Ok(Some((lo, hi)))
}

pub(in crate::egui_shell::trailing_studio) struct StudioRangeFieldSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) id: egui::Id,
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) hint: &'a str,
    pub(in crate::egui_shell::trailing_studio) inline_prefix: Option<&'a str>,
}

pub(in crate::egui_shell::trailing_studio) struct StudioRangePairSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) min: StudioRangeFieldSpec<'a>,
    pub(in crate::egui_shell::trailing_studio) max: StudioRangeFieldSpec<'a>,
    pub(in crate::egui_shell::trailing_studio) width: f32,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) track_events: bool,
    pub(in crate::egui_shell::trailing_studio) error_widget_id: &'a str,
}

/// Shared Min/Max range text-input pair with change/blur/Enter handling, inline error display,
/// and an optional domain-specific `disabled_reason` (`I4.7`).
pub(in crate::egui_shell::trailing_studio) fn studio_range_pair_inputs(
    ui: &mut egui::Ui,
    sctx: &mut StudioCtx<'_>,
    drafts: (&mut String, &mut String, &mut Option<String>),
    spec: &StudioRangePairSpec<'_>,
    disabled_reason: Option<&str>,
    on_change: impl FnOnce(&str, &str, bool) -> Result<(), String>,
) {
    let (min_draft, max_draft, error) = drafts;
    let gap = sctx.tokens.metrics.space_xs;
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut validate = false;
    let mut commit = false;
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        if let Some(prefix) = spec.min.inline_prefix {
            row.label(prefix);
        }
        let min_r = studio_text_input(
            row,
            sctx.tokens,
            sctx.meta,
            min_draft,
            &StudioTextInputSpec {
                id: spec.min.id,
                widget_id: spec.min.widget_id,
                label: spec.min.label,
                hint: spec.min.hint,
                width: spec.width,
                enabled: spec.enabled,
            },
            disabled_reason,
        );
        if let Some(prefix) = spec.max.inline_prefix {
            row.label(prefix);
        }
        let max_r = studio_text_input(
            row,
            sctx.tokens,
            sctx.meta,
            max_draft,
            &StudioTextInputSpec {
                id: spec.max.id,
                widget_id: spec.max.widget_id,
                label: spec.max.label,
                hint: spec.max.hint,
                width: spec.width,
                enabled: spec.enabled,
            },
            disabled_reason,
        );
        if spec.track_events {
            if min_r.changed() || max_r.changed() {
                validate = true;
            }
            if min_r.lost_focus() || max_r.lost_focus() || (enter_pressed && (min_r.has_focus() || max_r.has_focus())) {
                validate = true;
                commit = true;
            }
        }
    });
    if validate {
        match on_change(min_draft.as_str(), max_draft.as_str(), commit) {
            Ok(()) => *error = None,
            Err(err) => *error = Some(err),
        }
    }
    if let Some(err) = error.as_deref() {
        record_studio_error_label(ui, sctx.tokens, sctx.meta, spec.error_widget_id, err);
    }
}

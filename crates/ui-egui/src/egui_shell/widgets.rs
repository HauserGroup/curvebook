// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Copyright (c) 2026 CurveBook contributors
// Adapted from upstream MIT OR Apache-2.0 pure-egui helpers; see ATTRIBUTION.md and NOTICE.

//! Pure-`egui` widget primitives adapted for CurveBook's [`Tokens`] and `i18n::tr_or`.

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::Tokens;
use crate::i18n;

/// Panel footer context stack tag used by [`bottom_bar`] and [`panel_footer`].
pub const PANEL_FOOTER: &str = "curvebook-panel-footer";
const FOOTER_HEIGHT: f32 = 31.0;

/// Seconds without wheel input that terminate an active wheel stream.
pub const WHEEL_STREAM_GAP: f64 = 0.5;

fn tr_text<'a>(ui: &Ui, key_or_text: &'a str) -> std::borrow::Cow<'a, str> {
    let locale = Tokens::get(ui.ctx()).locale;
    i18n::tr_or(locale, key_or_text)
}

fn next_label_id() -> egui::Id {
    egui::Id::unique("curvebook-next-input-label")
}

fn paint_chevron(ui: &Ui, rect: Rect, down: bool, color: Color32) {
    let ppp = ui.painter().pixels_per_point();
    let cx = super::ui_kit::snap_px(rect.center().x, ppp);
    let cy = super::ui_kit::snap_px(rect.center().y, ppp);
    let r = (rect.width().min(rect.height()) * 0.28).max(2.5);
    let stroke = Stroke::new(super::ui_kit::snap_stroke_px(1.5, ppp), color);
    if down {
        let left = pos2(cx - r, cy - r * 0.4);
        let tip = pos2(cx, cy + r * 0.55);
        let right = pos2(cx + r, cy - r * 0.4);
        ui.painter().line_segment([left, tip], stroke);
        ui.painter().line_segment([tip, right], stroke);
    } else if i18n::is_rtl_locale(Tokens::get(ui.ctx()).locale) {
        let top = pos2(cx + r * 0.4, cy - r);
        let tip = pos2(cx - r * 0.55, cy);
        let bottom = pos2(cx + r * 0.4, cy + r);
        ui.painter().line_segment([top, tip], stroke);
        ui.painter().line_segment([tip, bottom], stroke);
    } else {
        let top = pos2(cx - r * 0.4, cy - r);
        let tip = pos2(cx + r * 0.55, cy);
        let bottom = pos2(cx - r * 0.4, cy + r);
        ui.painter().line_segment([top, tip], stroke);
        ui.painter().line_segment([tip, bottom], stroke);
    }
}

// ============================================================================
// Toggles (checkboxes and radio buttons)
// ============================================================================

/// Width a [`check`] or [`radio`] row takes with translated `label`.
#[must_use]
pub fn choice_width(ui: &Ui, label: &str) -> f32 {
    let t = Tokens::get(ui.ctx());
    let text = tr_text(ui, label);
    22.0 + ui.painter().layout_no_wrap(text.into_owned(), egui::FontId::proportional(t.metrics.font_ui_body_pt), Color32::PLACEHOLDER).size().x
}

fn choice_row(ui: &mut Ui, text: &str, enabled: bool) -> (Rect, Response) {
    let t = Tokens::get(ui.ctx());
    let min_hit = t.metrics.min_hit_target_pt;
    let indicator_size = 15.0_f32;
    let label_gap = t.metrics.space_md;
    let fg = if enabled { t.text_primary } else { t.text_disabled };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(t.metrics.font_ui_body_pt), fg);
    let alloc_w = if text.is_empty() { min_hit } else { (1.0 + indicator_size + label_gap + galley.size().x).max(min_hit) };
    let (rect, resp) = ui.allocate_exact_size(vec2(alloc_w, min_hit.max(galley.size().y)), if enabled { Sense::click() } else { Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let ppp = ui.painter().pixels_per_point();
    let bx_left = if text.is_empty() { rect.center().x - indicator_size * 0.5 } else { rect.left() + 1.0 };
    let bx =
        super::ui_kit::snap_rect_px(Rect::from_min_size(pos2(bx_left, rect.center().y - indicator_size * 0.5), Vec2::splat(indicator_size)), ppp);
    if !text.is_empty() {
        let text_y = super::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley);
        ui.painter().galley(pos2(bx.right() + label_gap, text_y), galley, fg);
    }
    (bx, resp)
}

fn choice_indicator_colors(t: &Tokens, active: bool, enabled: bool, hovered: bool, pressed: bool) -> (Color32, Color32) {
    let is_hc = matches!(t.mode, crate::theme::UiThemeMode::HighContrast);
    let fill = if !enabled {
        t.input_bg
    } else if active && pressed {
        t.accent_pressed
    } else if active && hovered {
        t.accent_hover
    } else if active {
        t.accent_strong
    } else if pressed {
        t.pressed_bg
    } else if hovered {
        t.hover_bg
    } else {
        t.input_bg
    };
    let border = if !enabled {
        t.divider
    } else if active && (hovered || pressed) {
        t.accent_hover
    } else if active {
        t.accent
    } else if hovered || pressed {
        if is_hc { t.text_primary } else { t.hover_border }
    } else {
        t.input_border
    };
    (fill, border)
}

/// Panel-style checkbox with a disabled state. Returns `true` when toggled.
pub fn check(ui: &mut Ui, label: &str, value: bool, enabled: bool) -> bool {
    check_row_translated(ui, label, Some(value), enabled, None)
}

/// [`check`] with hover tooltip `tip`. Returns `true` when toggled.
pub fn check_tip(ui: &mut Ui, label: &str, value: bool, enabled: bool, tip: &str) -> bool {
    check_row_translated(ui, label, Some(value), enabled, Some(tip))
}

/// [`check3`] with hover tooltip `tip`. Returns `true` when clicked.
pub fn check3_tip(ui: &mut Ui, label: &str, value: Option<bool>, enabled: bool, tip: &str) -> bool {
    check_row_translated(ui, label, value, enabled, Some(tip))
}

/// Three-state [`check`]: `None` shows an indeterminate dash. Returns `true` when clicked.
pub fn check3(ui: &mut Ui, label: &str, value: Option<bool>, enabled: bool) -> bool {
    check_row_translated(ui, label, value, enabled, None)
}

/// [`check`] for untranslated user data names (sheet titles, datasets). Returns `true` when toggled.
pub fn check_name(ui: &mut Ui, name: &str, value: bool) -> bool {
    check_row_named(ui, name, name, Some(value), true).0
}

/// Checkbox without visible label text, exposing `name` to screen readers.
pub fn check_box(ui: &mut Ui, name: &str, value: bool, enabled: bool) -> bool {
    check_row_named(ui, "", name, Some(value), enabled).0
}

fn check_row_translated(ui: &mut Ui, label: &str, value: Option<bool>, enabled: bool, tip: Option<&str>) -> bool {
    let text = tr_text(ui, label).into_owned();
    let (clicked, resp) = check_row_named(ui, &text, &text, value, enabled);
    if let Some(tip_key) = tip {
        let tip_text = tr_text(ui, tip_key).into_owned();
        if !tip_text.is_empty() {
            let t = Tokens::get(ui.ctx());
            let _ = super::ui_kit::show_tooltip(&resp, &t, super::ui_kit::TooltipSpec::new(&tip_text));
        }
    }
    clicked
}

fn check_row_named(ui: &mut Ui, text: &str, name: &str, value: Option<bool>, enabled: bool) -> (bool, Response) {
    let t = Tokens::get(ui.ctx());
    let (bx, resp) = choice_row(ui, text, enabled);
    let active = value != Some(false);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (fill, box_border) = choice_indicator_colors(&t, active, enabled, hovered, pressed);
    let radius = CornerRadius::same(t.metrics.radius_sm);
    super::ui_kit::paint_rect_snapped(ui.painter(), bx, radius, fill, Stroke::new(t.metrics.stroke_thin_pt, box_border), StrokeKind::Inside);
    match value {
        Some(true) => {
            let c = if enabled { t.on_accent } else { t.text_disabled };
            let p0 = pos2(bx.left() + 3.5, bx.center().y + 0.25);
            let p1 = pos2(bx.center().x - 1.0, bx.bottom() - 3.75);
            let p2 = pos2(bx.right() - 3.25, bx.top() + 3.75);
            ui.painter().line_segment([p0, p1], Stroke::new(1.75, c));
            ui.painter().line_segment([p1, p2], Stroke::new(1.75, c));
        }
        None => {
            let c = if enabled { t.on_accent } else { t.text_disabled };
            super::ui_kit::paint_hline_snapped(ui.painter(), bx.left() + 3.5, bx.right() - 3.5, bx.center().y, Stroke::new(1.75, c));
        }
        Some(false) => {}
    }
    if enabled && resp.has_focus() {
        super::ui_kit::paint_focus_ring_snapped(ui.painter(), bx.expand(2.0), CornerRadius::same(t.metrics.radius_sm.saturating_add(2)), &t);
    }
    let accessible_name = name.to_owned();
    let row_enabled = enabled && ui.is_enabled();
    resp.widget_info(move || match value {
        Some(on) => egui::WidgetInfo::selected(egui::Role::CheckBox, row_enabled, on, accessible_name.clone()),
        None => egui::WidgetInfo::labeled(egui::Role::CheckBox, row_enabled, accessible_name.clone()),
    });
    (enabled && resp.clicked(), resp)
}

/// Radio button matching [`check`] with an explicit `enabled` state.
pub fn radio(ui: &mut Ui, label: &str, selected: bool, enabled: bool) -> bool {
    let text = tr_text(ui, label).into_owned();
    radio_row(ui, &text, &text, selected, enabled)
}

/// Radio button without visible label text, exposing `name` to screen readers.
pub fn radio_button(ui: &mut Ui, name: &str, selected: bool, enabled: bool) -> bool {
    radio_row(ui, "", name, selected, enabled)
}

fn radio_row(ui: &mut Ui, text: &str, name: &str, selected: bool, enabled: bool) -> bool {
    let t = Tokens::get(ui.ctx());
    let (bx, resp) = choice_row(ui, text, enabled);
    let ppp = ui.painter().pixels_per_point();
    let c = pos2(super::ui_kit::snap_px(bx.center().x, ppp), super::ui_kit::snap_px(bx.center().y, ppp));
    let r = 8.0_f32;
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (fill, border) = choice_indicator_colors(&t, selected, enabled, hovered, pressed);
    ui.painter().circle(c, r, fill, Stroke::new(super::ui_kit::snap_stroke_px(t.metrics.stroke_thin_pt, ppp), border));
    if selected {
        ui.painter().circle_filled(c, 3.0, if enabled { t.on_accent } else { t.text_disabled });
    }
    if enabled && resp.has_focus() {
        ui.painter().circle_stroke(c, r + 2.5, Stroke::new(super::ui_kit::snap_stroke_px(t.metrics.stroke_focus_pt, ppp), t.focus_ring));
    }
    let accessible_name = name.to_owned();
    let row_enabled = enabled && ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, row_enabled, selected, accessible_name.clone()));
    enabled && resp.clicked()
}

// ============================================================================
// Row Selection & Hover Chrome
// ============================================================================

/// Leading accent bar marking the selected row in a list (the V2.9 selection cue for rows).
pub fn paint_selection_bar(painter: &egui::Painter, rect: Rect, tokens: &Tokens) {
    let w = tokens.metrics.space_xxs + 1.0;
    let inset = tokens.metrics.space_xs.min((rect.height() * 0.25).max(0.0));
    let bar = Rect::from_min_size(egui::pos2(rect.left() + 1.0, rect.top() + inset), vec2(w, (rect.height() - inset * 2.0).max(w)));
    painter.rect_filled(bar, CornerRadius::same(2), tokens.accent);
}

/// Paint canonical §10.6 hover/selected chrome for list rows and menu items: a fill, plus a
/// leading accent bar on the selected row (its V2.9 cue). Only `HighContrast` outlines rows.
pub fn paint_hover_row(ui: &Ui, rect: Rect, radius: CornerRadius, hovered: bool, selected: bool, tokens: &Tokens) {
    let bg = if selected {
        tokens.active_bg
    } else if hovered {
        tokens.hover_bg
    } else {
        return;
    };
    let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        super::ui_kit::control_stroke(tokens, true, selected, hovered)
    } else {
        Stroke::NONE
    };
    super::ui_kit::paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    if selected {
        paint_selection_bar(ui.painter(), rect, tokens);
    }
}

// ============================================================================
// Labels & Accessibility Pairing
// ============================================================================

/// Single-line width of `text` as drawn by `ui`.
#[must_use]
pub fn text_width(ui: &Ui, text: egui::RichText) -> f32 {
    egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x
}

#[must_use]
pub fn dim_label_width(ui: &Ui, text: &str) -> f32 {
    let t = Tokens::get(ui.ctx());
    let shown = tr_text(ui, text).into_owned();
    text_width(ui, egui::RichText::new(shown).size(t.metrics.font_ui_body_pt))
}

/// Bold section heading in inspector/panel forms (§10.2 `type.section` or `14 pt` regular fallback).
pub fn section_header(ui: &mut Ui, text: &str) {
    let t = Tokens::get(ui.ctx());
    let shown = tr_text(ui, text).into_owned();
    let font = super::fonts::section_heading_font_id(ui.ctx(), &t);
    ui.add_space(t.metrics.space_lg);
    ui.label(egui::RichText::new(shown).font(font).color(t.text_strong));
    ui.add_space(t.metrics.space_xs);
}

/// Collapsible section header with disclosure chevron; returns `true` when clicked.
pub fn section_toggle(ui: &mut Ui, text: &str, open: bool) -> bool {
    let shown = tr_text(ui, text).into_owned();
    section_toggle_name(ui, &shown, open).clicked()
}

/// [`section_toggle`] taking a literal untranslated name and returning the full `Response`.
pub fn section_toggle_name(ui: &mut Ui, text: &str, open: bool) -> Response {
    let t = Tokens::get(ui.ctx());
    let radius = CornerRadius::same(t.metrics.radius_md);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), t.metrics.min_hit_target_pt), Sense::click());
    if resp.is_pointer_button_down_on() {
        super::ui_kit::paint_rect_snapped(ui.painter(), rect, radius, t.pressed_bg, Stroke::NONE, StrokeKind::Inside);
    } else {
        paint_hover_row(ui, rect, radius, resp.hovered(), false, &t);
    }
    if resp.has_focus() {
        super::ui_kit::paint_focus_ring_snapped(ui.painter(), rect, radius, &t);
    }
    let chevron = Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(12.0, 12.0));
    paint_chevron(ui, chevron, open, if resp.hovered() { t.text_strong } else { t.icon });
    let font = super::fonts::section_heading_font_id(ui.ctx(), &t);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, t.text_strong);
    let text_y = super::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley);
    ui.painter().with_clip_rect(rect).galley(pos2(rect.left() + 18.0, text_y), galley, t.text_strong);
    let accessible = text.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, accessible.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(open));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Full-width 1 px horizontal divider with vertical spacing.
pub fn divider(ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    ui.add_space(t.metrics.space_xs);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), t.metrics.stroke_thin_pt), Sense::hover());
    super::ui_kit::paint_hline_snapped(ui.painter(), rect.left(), rect.right(), rect.center().y, Stroke::new(t.metrics.stroke_thin_pt, t.divider));
    ui.add_space(t.metrics.space_xs);
}

#[derive(Clone, Copy)]
struct NextLabel {
    id: egui::Id,
    viewport: egui::ViewportId,
    pass: u64,
    at: Pos2,
    next_auto_id: egui::Id,
}

fn remember_next_label(ui: &Ui, id: egui::Id) {
    let label = NextLabel {
        id,
        viewport: ui.ctx().viewport_id(),
        pass: ui.ctx().cumulative_pass_nr(),
        at: ui.next_widget_position(),
        next_auto_id: ui.next_auto_id(),
    };
    ui.ctx().data_mut(|d| d.insert_temp(next_label_id(), label));
}

pub struct PreviousLabel {
    id: egui::Id,
    at: Pos2,
    immediate: bool,
}

pub fn take_previous_label(ui: &Ui) -> Option<PreviousLabel> {
    let label = ui.ctx().data_mut(|d| {
        let label = d.get_temp::<NextLabel>(next_label_id());
        d.remove::<NextLabel>(next_label_id());
        label
    })?;
    (label.viewport == ui.ctx().viewport_id() && label.pass == ui.ctx().cumulative_pass_nr()).then(|| PreviousLabel {
        id: label.id,
        at: label.at,
        immediate: ui.next_auto_id() == label.next_auto_id,
    })
}

pub fn label_field(resp: Response, label: Option<PreviousLabel>) -> Response {
    let Some(label) = label else { return resp };
    let adjacent = label.immediate || resp.rect.min.distance(label.at) <= 16.0 || resp.rect.contains(label.at);
    if adjacent { resp.labelled_by(label.id) } else { resp }
}

/// Secondary field label remembered for the immediately following input widget.
pub fn dim_label(ui: &mut Ui, text: &str) -> Response {
    let shown = tr_text(ui, text).into_owned();
    let resp = dim_name(ui, &shown);
    remember_next_label(ui, resp.id);
    resp
}

/// Styled field label remembered for the immediately following input widget.
pub fn field_label(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    let resp = ui.label(text);
    remember_next_label(ui, resp.id);
    resp
}

/// Literal untranslated field label.
pub fn dim_name(ui: &mut Ui, text: &str) -> Response {
    let t = Tokens::get(ui.ctx());
    ui.label(egui::RichText::new(text).color(t.text_primary).size(t.metrics.font_ui_body_pt))
}

/// Horizontal form row with fixed-width `label` column paired to the control emitted by `add`.
///
/// Caps label width at `40%` of the panel width per §10.4; stacks above `add` instead of truncating.
pub fn label_row(ui: &mut Ui, label: &str, label_width: f32, add: impl FnOnce(&mut Ui)) {
    let t = Tokens::get(ui.ctx());
    let shown = tr_text(ui, label).into_owned();
    let cap = (ui.available_width() * 0.40).max(48.0);
    let capped_w = label_width.min(cap);
    let measured_w = if shown.trim().is_empty() {
        0.0
    } else {
        ui.painter().layout_no_wrap(shown.clone(), egui::FontId::proportional(t.metrics.font_ui_body_pt), t.text_primary).size().x
    };
    if !shown.trim().is_empty() && measured_w > cap {
        ui.vertical(|ui| {
            let resp = ui.label(egui::RichText::new(&shown).size(t.metrics.font_ui_body_pt).color(t.text_primary));
            ui.label_inputs_by(resp.id, add);
        });
        return;
    }
    let alloc_w = capped_w.max(measured_w).min(cap);
    ui.horizontal(|ui| {
        let (r, mut resp) =
            ui.allocate_exact_size(vec2(alloc_w, t.metrics.min_hit_target_pt), super::ui_kit::static_text_sense(ui).union(Sense::hover()));
        let (galley, elided) = super::ui_kit::elided_galley(
            ui.painter(),
            &shown,
            egui::FontId::proportional(t.metrics.font_ui_body_pt),
            t.text_primary,
            alloc_w.max(8.0),
            false,
        );
        let text_pos = egui::pos2(r.left(), super::ui_kit::centered_singleline_text_y(ui.painter(), r, &galley));
        let prev_clip = ui.clip_rect();
        ui.set_clip_rect(r.intersect(prev_clip));
        super::ui_kit::paint_static_text(ui, &resp, text_pos, galley, t.text_primary);
        ui.set_clip_rect(prev_clip);
        if elided && !shown.trim().is_empty() {
            resp = super::ui_kit::show_tooltip(&resp, &t, super::ui_kit::TooltipSpec::new(&shown));
        }
        let accessible = shown.clone();
        let ui_enabled = ui.is_enabled();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, ui_enabled, accessible.clone()));
        if label.trim().is_empty() {
            add(ui);
        } else {
            ui.label_inputs_by(resp.id, add);
        }
    });
}

/// Panel section sub-header styled with `type.section` (`13 pt` bold or `14 pt` regular fallback).
pub fn subheader(ui: &mut Ui, text: &str) {
    let shown = tr_text(ui, text).into_owned();
    subheader_name(ui, &shown);
}

/// Literal or pre-translated panel section sub-header styled with `type.section` without re-querying `i18n::tr_or`.
pub fn subheader_name(ui: &mut Ui, text: &str) {
    let t = Tokens::get(ui.ctx());
    let font = super::fonts::section_heading_font_id(ui.ctx(), &t);
    ui.label(egui::RichText::new(text).font(font).color(t.text_strong));
}

// ============================================================================
// Panel Chrome (footers, bordered lists, tab bars, layout/orientation toggles)
// ============================================================================

#[must_use]
pub fn panel_footer_bottom(ui: &Ui) -> Option<f32> {
    ui.stack().iter().find_map(|stack| stack.tags().get_downcast::<Option<f32>>(PANEL_FOOTER)).copied().flatten()
}

#[must_use]
pub fn panel_list_height(ui: &Ui, fallback: f32, after: f32) -> f32 {
    panel_footer_bottom(ui).map_or(fallback, |bottom| (bottom - ui.next_widget_position().y - FOOTER_HEIGHT - after).max(0.0))
}

pub fn panel_footer_space(ui: &mut Ui, height: f32) {
    if let Some(bottom) = panel_footer_bottom(ui) {
        ui.add_space((bottom - ui.next_widget_position().y - height).max(0.0));
    }
}

/// Pin a custom footer bar at the bottom edge of a sized dock/panel.
pub fn panel_footer(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    let Some(bottom) = panel_footer_bottom(ui) else {
        add(ui);
        return;
    };
    let top = bottom - height;
    if ui.next_widget_position().y > top {
        ui.add_space(height);
    }
    let rect = Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(ui.available_width(), height));
    ui.painter().rect_filled(rect, 0.0, Tokens::get(ui.ctx()).panel_bg);
    let _background = ui.interact(rect, ui.scope_id().with("panel-footer-background"), Sense::CLICK);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add);
    ui.advance_cursor_after_rect(rect);
}

/// Bordered container frame for list views (`V6.3`: quiet `divider` hairline, not `input_border`).
pub fn list_box<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = Tokens::get(ui.ctx());
    egui::Frame::NONE.stroke(Stroke::new(t.metrics.stroke_thin_pt, t.divider)).inner_margin(egui::Margin::same(1)).show(ui, add).inner
}

/// Bottom button bar separated by a divider, blocking click-through onto scrolled content behind it.
pub fn bottom_bar(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let t = Tokens::get(ui.ctx());
    if let Some(bottom) = panel_footer_bottom(ui) {
        let top = bottom - FOOTER_HEIGHT;
        if ui.next_widget_position().y > top {
            ui.add_space(FOOTER_HEIGHT);
        }
        let footer = Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(ui.available_width(), FOOTER_HEIGHT));
        ui.painter().rect_filled(footer, 0.0, t.panel_bg);
        let _background = ui.interact(footer, ui.scope_id().with("panel-footer-background"), Sense::CLICK);
        ui.painter().hline(footer.x_range(), top + 4.0, Stroke::new(1.0, t.divider));
        let row = Rect::from_min_max(pos2(footer.left(), top + 7.0), footer.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            add(ui);
        });
        ui.advance_cursor_after_rect(footer);
        return;
    }
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, t.divider);
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        add(ui);
    });
}

pub fn alt_down_in_field(ui: &Ui, field: Rect) -> Option<egui::Id> {
    let focused = ui.memory(|m| m.focused())?;
    let in_field = ui.ctx().read_response(focused).is_some_and(|r| field.expand(1.0).contains_rect(r.rect));
    let alt_down = |e: &egui::Event| {
        matches!(
            e,
            egui::Event::Key {
                key: egui::Key::ArrowDown,
                pressed: true,
                modifiers,
                ..
            } if modifiers.matches_exact(egui::Modifiers::ALT)
        )
    };
    let pressed = in_field
        && ui.is_enabled()
        && ui.input_mut(|i| {
            let before = i.events.len();
            i.events.retain(|e| !alt_down(e));
            i.events.len() != before
        });
    pressed.then_some(focused)
}

pub fn open_presets_from_keys(ui: &Ui, chevron: &Response, field: Option<egui::Id>) -> bool {
    let Some(field) = field else { return false };
    let popup = egui::Popup::default_response_id(chevron);
    egui::Popup::open_id(ui.ctx(), popup);
    ui.data_mut(|d| d.insert_temp(popup.with("return focus"), field));
    true
}

pub fn presets_open(ui: &Ui, chevron: &Response) -> bool {
    egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(chevron))
}

pub fn keep_enter_in_presets(ui: &Ui, was_open: bool) {
    if was_open {
        let _ = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Enter);
    }
}

pub fn return_focus_from_presets(ui: &Ui, chevron: &Response) {
    let popup = egui::Popup::default_response_id(chevron);
    let key = popup.with("return focus");
    let Some(field) = ui.data(|d| d.get_temp::<egui::Id>(key)) else {
        return;
    };
    if egui::Popup::is_id_open(ui.ctx(), popup) {
        return;
    }
    ui.data_mut(|d| d.remove::<egui::Id>(key));
    let elsewhere = ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| r.layer_id.id != popup);
    if !elsewhere {
        ui.memory_mut(|m| m.request_focus(field));
    }
}

pub fn entry_to_focus(opened_from_keys: bool, chosen: impl IntoIterator<Item = bool>) -> Option<usize> {
    opened_from_keys.then(|| chosen.into_iter().position(|c| c).unwrap_or(0))
}

/// Trailing preset dropdown chevron attached to the right edge of a field.
pub fn chevron_cell(ui: &mut Ui, h: f32) -> Response {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, "Presets").into_owned();
    let enabled = ui.is_enabled();
    let eff_h = h.max(t.metrics.min_hit_target_pt);
    let (dr, dresp) = ui.allocate_exact_size(vec2(t.metrics.min_hit_target_pt.max(24.0), eff_h), Sense::CLICK);
    let dresp = dresp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    let radius = CornerRadius { nw: 0, sw: 0, ne: t.metrics.radius_md, se: t.metrics.radius_md };
    let bg = if !enabled {
        t.panel_bg
    } else if dresp.is_pointer_button_down_on() {
        t.pressed_bg
    } else if dresp.hovered() {
        t.hover_bg
    } else {
        t.input_bg
    };
    super::ui_kit::paint_rect_snapped(ui.painter(), dr, radius, bg, Stroke::new(t.metrics.stroke_thin_pt, t.input_border), StrokeKind::Inside);
    if enabled && dresp.has_focus() {
        super::ui_kit::paint_focus_ring_snapped(ui.painter(), dr, radius, &t);
    }
    let c = if !enabled {
        t.text_disabled
    } else if dresp.hovered() {
        t.text_strong
    } else {
        t.icon
    };
    paint_chevron(ui, Rect::from_center_size(dr.center(), Vec2::splat(12.0)), true, c);
    dresp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.clone()));
    dresp
}

// ============================================================================
// Growable Dropdown (Combobox replacement free of egui #5225 height trapping)
// ============================================================================

const DEFAULT_DROPDOWN_MAX_HEIGHT: f32 = 260.0;

/// Output returned by [`Dropdown::show_ui`].
pub struct DropdownOutput<R> {
    /// Trigger button [`Response`] exposing `egui::Role::ComboBox` metadata.
    pub response: Response,
    /// Open popup area [`Response`] when the dropdown list is currently open.
    pub popup_response: Option<Response>,
    /// Inner closure output when the dropdown popup is open.
    pub inner: Option<R>,
    /// Whether the selected label was ellipsized to fit the trigger button width.
    pub ellipsized: bool,
}

/// Growable combobox dropdown widget replacing `egui::ComboBox` (which traps open popups at opening height; egui #5225).
pub struct Dropdown<S> {
    id_salt: S,
    selected_text: egui::WidgetText,
    width: Option<f32>,
    height: Option<f32>,
    max_popup_height: f32,
    enabled: bool,
    disabled_reason: Option<String>,
    emphasized_border: bool,
    accessible_name: Option<String>,
}

/// Construct a growable [`Dropdown`] keyed by `id_salt` displaying `selected_text`.
#[must_use]
pub fn dropdown<S: std::hash::Hash + std::fmt::Debug>(id_salt: S, selected_text: impl Into<egui::WidgetText>) -> Dropdown<S> {
    Dropdown {
        id_salt,
        selected_text: selected_text.into(),
        width: None,
        height: None,
        max_popup_height: DEFAULT_DROPDOWN_MAX_HEIGHT,
        enabled: true,
        disabled_reason: None,
        emphasized_border: false,
        accessible_name: None,
    }
}

impl<S: std::hash::Hash + std::fmt::Debug> Dropdown<S> {
    /// Set the trigger button width in logical points.
    #[must_use]
    pub const fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Override the trigger button height in logical points (clamped to `min_hit_target_pt`, `V4.6`).
    #[must_use]
    pub const fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// Maximum height of the open dropdown list before vertical scrolling activates.
    #[must_use]
    pub const fn max_popup_height(mut self, max_popup_height: f32) -> Self {
        self.max_popup_height = max_popup_height;
        self
    }

    /// Enable or disable opening the dropdown popup.
    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Attach a localized explanation surfaced via tooltip and AccessKit when disabled (`I5.9`).
    #[must_use]
    pub fn disabled_reason(mut self, reason: impl Into<Option<String>>) -> Self {
        self.disabled_reason = reason.into();
        self
    }

    /// Use the stronger `input_border` hairline at rest in Light/Dark themes (`V7.8`).
    #[must_use]
    pub const fn emphasized_border(mut self, emphasized: bool) -> Self {
        self.emphasized_border = emphasized;
        self
    }

    /// Override the AccessKit label exposed on the `Role::ComboBox` trigger button.
    #[must_use]
    pub fn accessible_name(mut self, name: impl Into<String>) -> Self {
        self.accessible_name = Some(name.into());
        self
    }

    /// Render the dropdown trigger button and, when open, its dynamically sized scrollable popup.
    pub fn show_ui<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> DropdownOutput<R> {
        let Self { id_salt, selected_text, width, height, max_popup_height, enabled, disabled_reason, emphasized_border, accessible_name } = self;
        ui.push_id(id_salt, |ui| {
            show_dropdown_inner(
                ui,
                DropdownInnerCfg { selected_text, width, height, max_popup_height, enabled, disabled_reason, emphasized_border, accessible_name },
                add_contents,
            )
        })
        .inner
    }
}

struct DropdownInnerCfg {
    selected_text: egui::WidgetText,
    width: Option<f32>,
    height: Option<f32>,
    max_popup_height: f32,
    enabled: bool,
    disabled_reason: Option<String>,
    emphasized_border: bool,
    accessible_name: Option<String>,
}

struct DropdownTriggerPaintSpec<'a> {
    rect: Rect,
    resp: &'a Response,
    is_open: bool,
    row_enabled: bool,
    emphasized_border: bool,
    galley: std::sync::Arc<egui::Galley>,
    pad_x: f32,
    icon_size: f32,
    icon_gap: f32,
}

struct DropdownPopupSpec<'a> {
    trigger_resp: &'a Response,
    popup_id: egui::Id,
    button_w: f32,
    max_popup_height: f32,
    opened_by_kb: bool,
}

fn show_dropdown_inner<R>(ui: &mut Ui, cfg: DropdownInnerCfg, add_contents: impl FnOnce(&mut Ui) -> R) -> DropdownOutput<R> {
    let DropdownInnerCfg { selected_text, width, height, max_popup_height, enabled, disabled_reason, emphasized_border, accessible_name } = cfg;
    let disabled_reason = disabled_reason.as_deref();
    let t = Tokens::get(ui.ctx());
    let row_enabled = enabled && ui.is_enabled();
    let button_w = width.unwrap_or_else(|| ui.spacing().combo_width).max(32.0);
    let pad_x = ui.spacing().button_padding.x.max(6.0);
    let icon_size = 12.0_f32;
    let icon_gap = 4.0_f32;
    let text_max_w = (button_w - pad_x * 2.0 - icon_size - icon_gap).max(8.0);

    let galley = if !row_enabled {
        let mut job = std::sync::Arc::unwrap_or_clone(selected_text.into_layout_job(
            ui.style(),
            egui::FontSelection::Style(egui::TextStyle::Button),
            egui::Align::LEFT,
        ));
        for sec in &mut job.sections {
            sec.format.color = t.text_disabled;
        }
        job.wrap = egui::text::TextWrapping { max_width: text_max_w, max_rows: 1, break_anywhere: false, overflow_character: Some('…') };
        ui.painter().layout_job(job)
    } else {
        selected_text.into_galley(ui, Some(egui::TextWrapMode::Truncate), text_max_w, egui::TextStyle::Button)
    };
    let ellipsized = galley.elided;
    let full_text = galley.text().to_owned();
    let pad_y = ui.spacing().button_padding.y.max(2.0);
    let button_h = height.unwrap_or_else(|| ui.spacing().interact_size.y.max(galley.size().y + pad_y * 2.0)).max(t.metrics.min_hit_target_pt);

    let (rect, mut resp) = ui.allocate_exact_size(vec2(button_w, button_h), if row_enabled { Sense::click() } else { Sense::hover() });
    resp = if row_enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let popup_id = egui::Popup::default_response_id(&resp);
    let was_open_key = popup_id.with("cb_dropdown_was_open");
    let was_open = ui.ctx().data(|d| d.get_temp::<bool>(was_open_key)).unwrap_or(false);

    if !row_enabled {
        egui::Popup::close_id(ui.ctx(), popup_id);
        super::ui_kit::clear_popover_opener(ui.ctx(), popup_id);
    }

    let mut opened_by_kb = false;
    if row_enabled
        && resp.has_focus()
        && !egui::Popup::is_id_open(ui.ctx(), popup_id)
        && super::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown)
    {
        egui::Popup::open_id(ui.ctx(), popup_id);
        super::ui_kit::capture_popover_opener(ui.ctx(), popup_id, Some(resp.id));
        opened_by_kb = true;
    }

    let mut is_open = row_enabled && egui::Popup::is_id_open(ui.ctx(), popup_id);
    let mut dismissed_by_kb = false;
    if is_open {
        super::ui_kit::capture_popover_opener(ui.ctx(), popup_id, Some(resp.id));
        if super::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape) {
            egui::Popup::close_id(ui.ctx(), popup_id);
            let _ = super::ui_kit::restore_popover_opener(ui.ctx(), popup_id);
            is_open = false;
            dismissed_by_kb = true;
        }
    }

    let rect_visible = ui.is_rect_visible(rect);
    if rect_visible {
        paint_dropdown_trigger(
            ui,
            &t,
            DropdownTriggerPaintSpec { rect, resp: &resp, is_open, row_enabled, emphasized_border, galley, pad_x, icon_size, icon_gap },
        );
    }

    let none_fallback = i18n::tr_or_fallback(t.locale, "transform.extract.option.none", "(None)");
    let accessible = accessible_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| if full_text.trim().is_empty() { none_fallback.to_owned() } else { full_text.clone() });
    let a11y_title = accessible.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, row_enabled, accessible.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_expanded(is_open);
        if !rect_visible {
            node.set_hidden();
        }
        if !row_enabled && let Some(reason) = disabled_reason.map(str::trim).filter(|s| !s.is_empty()) {
            node.set_description(reason.to_owned());
        }
    });

    let tip_mode = if ui.layer_id().order == egui::Order::Foreground {
        super::ui_kit::TooltipMode::ModalAlwaysOpen
    } else {
        super::ui_kit::TooltipMode::Standard
    };
    if !row_enabled && let Some(reason) = disabled_reason.map(str::trim).filter(|s| !s.is_empty()) {
        resp = super::ui_kit::show_tooltip_with_mode(&resp, &t, super::ui_kit::TooltipSpec::new(&a11y_title).with_disabled_reason(reason), tip_mode);
    } else if ellipsized && !full_text.is_empty() {
        resp = super::ui_kit::show_tooltip_with_mode(&resp, &t, super::ui_kit::TooltipSpec::new(&full_text), tip_mode);
    }

    let kb_enter_before = is_open && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
    let (popup_response, inner) = if row_enabled {
        match show_dropdown_popup(ui, &t, DropdownPopupSpec { trigger_resp: &resp, popup_id, button_w, max_popup_height, opened_by_kb }, add_contents)
        {
            Some((p_resp, out)) => (Some(p_resp), Some(out)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    let still_open = row_enabled && egui::Popup::is_id_open(ui.ctx(), popup_id);
    if was_open && !still_open && !dismissed_by_kb {
        if kb_enter_before {
            let _ = super::ui_kit::restore_popover_opener(ui.ctx(), popup_id);
        } else {
            super::ui_kit::clear_popover_opener(ui.ctx(), popup_id);
        }
    }
    if still_open {
        ui.ctx().data_mut(|d| d.insert_temp(was_open_key, true));
    } else {
        ui.ctx().data_mut(|d| d.remove::<bool>(was_open_key));
    }

    DropdownOutput { response: resp, popup_response, inner, ellipsized }
}

fn paint_dropdown_trigger(ui: &Ui, t: &Tokens, spec: DropdownTriggerPaintSpec<'_>) {
    let DropdownTriggerPaintSpec { rect, resp, is_open, row_enabled, emphasized_border, galley, pad_x, icon_size, icon_gap } = spec;
    let active_tint = resp.hovered() || is_open || resp.is_pointer_button_down_on();
    let is_hc = matches!(t.mode, crate::theme::UiThemeMode::HighContrast);
    let bg = if !row_enabled {
        t.panel_bg
    } else if resp.is_pointer_button_down_on() {
        t.pressed_bg
    } else if is_open {
        t.active_bg
    } else if resp.hovered() {
        t.hover_bg
    } else {
        t.input_bg
    };
    let border_col = if !row_enabled {
        t.divider
    } else if is_open && is_hc {
        t.accent
    } else if resp.hovered() && is_hc {
        t.hover_border
    } else if is_hc || emphasized_border || active_tint {
        t.input_border
    } else {
        t.divider
    };
    let radius = CornerRadius::same(t.metrics.radius_md);
    super::ui_kit::paint_rect_snapped(ui.painter(), rect, radius, bg, Stroke::new(t.metrics.stroke_thin_pt, border_col), StrokeKind::Inside);
    if row_enabled && resp.has_focus() {
        super::ui_kit::paint_focus_ring_snapped(ui.painter(), rect, radius, t);
    }
    let text_color = if !row_enabled {
        t.text_disabled
    } else if active_tint {
        t.text_strong
    } else {
        t.text_primary
    };
    let text_right = (rect.right() - pad_x - icon_size - icon_gap).max(rect.left() + pad_x + 4.0);
    let text_clip = Rect::from_min_max(pos2(rect.left() + pad_x, rect.top() + 1.0), pos2(text_right, rect.bottom() - 1.0));
    let text_pos = pos2(rect.left() + pad_x, super::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley));
    ui.painter().with_clip_rect(text_clip).galley(text_pos, galley, text_color);

    let chevron_rect = Rect::from_center_size(pos2(rect.right() - pad_x - icon_size * 0.5, rect.center().y), Vec2::splat(icon_size));
    let chevron_color = if !row_enabled {
        t.text_disabled
    } else if active_tint {
        t.text_strong
    } else {
        t.icon
    };
    paint_chevron(ui, chevron_rect, true, chevron_color);
}

fn dropdown_opens_above(space_above: f32, space_below: f32, desired_height: f32) -> bool {
    space_below < desired_height && space_above > space_below
}

fn show_dropdown_popup<R>(ui: &Ui, t: &Tokens, spec: DropdownPopupSpec<'_>, add_contents: impl FnOnce(&mut Ui) -> R) -> Option<(Response, R)> {
    let DropdownPopupSpec { trigger_resp, popup_id, button_w, max_popup_height, opened_by_kb } = spec;
    let screen = ui.ctx().content_rect();
    let space_below = (screen.bottom() - trigger_resp.rect.bottom() - 16.0).max(0.0);
    let space_above = (trigger_resp.rect.top() - screen.top() - 16.0).max(0.0);
    let desired_h = max_popup_height.min((screen.height() - 24.0).max(48.0));
    let open_above = dropdown_opens_above(space_above, space_below, desired_h);
    let available_h = if open_above { space_above } else { space_below };
    let max_popup_h = desired_h.min(available_h).max(48.0);
    let max_popup_w = (screen.width() - 24.0).max(button_w.min((screen.width() - 24.0).max(40.0)));
    let inner_min_w = (button_w - 8.0).max(40.0);
    let inner_max_w = (max_popup_w - 8.0).max(inner_min_w);

    let ctx = ui.ctx();
    let prev_anim = ctx.global_style().animation_time;
    if prev_anim > 0.0 {
        ctx.global_style_mut(|s| s.animation_time = 0.0);
    }

    let popup = egui::Popup::from_toggle_button_response(trigger_resp)
        .align(if open_above { egui::RectAlign::TOP_START } else { egui::RectAlign::BOTTOM_START })
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .frame(egui::Frame::NONE);

    let out = popup
        .show(|ui| {
            ui.set_opacity(1.0);
            if opened_by_kb
                || super::ui_kit::consume_key_if(ui, !super::ui_kit::is_text_edit_focused(ui.ctx()), egui::Modifiers::NONE, egui::Key::ArrowDown)
            {
                ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Down));
            } else if super::ui_kit::consume_key_if(ui, !super::ui_kit::is_text_edit_focused(ui.ctx()), egui::Modifiers::NONE, egui::Key::ArrowUp) {
                ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Up));
            }
            super::ui_kit::show_float_frame(ui, t, egui::Margin::same(t.metrics.space_xs as i8), CornerRadius::same(t.metrics.radius_lg), |ui| {
                let saved_scroll = super::ui_kit::apply_muted_scroll_visuals(ui, t);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.set_min_width(inner_min_w);
                ui.set_max_width(inner_max_w);
                // Supply an explicit max-height budget to `ScrollArea` instead of inheriting the
                // `Area`'s previous-frame height so dynamic item additions grow immediately (#5225).
                let budget_rect = Rect::from_min_size(ui.next_widget_position(), vec2(inner_max_w, max_popup_h));
                let res = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(budget_rect), |ui| {
                        let scroll_out = egui::ScrollArea::vertical()
                            .id_salt(popup_id.with("scroll"))
                            .max_height(max_popup_h)
                            .auto_shrink([true, true])
                            .show(ui, |ui| {
                                saved_scroll.restore(ui);
                                ui.set_min_width(inner_min_w);
                                ui.set_max_width(inner_max_w);
                                add_contents(ui)
                            });
                        super::ui_kit::paint_vertical_scroll_overflow_cue(
                            ui,
                            t,
                            scroll_out.inner_rect,
                            scroll_out.content_size,
                            scroll_out.state.clamped_offset(),
                        );
                        scroll_out.inner
                    })
                    .inner;
                saved_scroll.restore(ui);
                res
            })
            .inner
        })
        .map(|res| (res.response, res.inner));

    if prev_anim > 0.0 {
        ctx.global_style_mut(|s| s.animation_time = prev_anim);
    }
    out
}

// ============================================================================
// Wheel Stream Ownership
// ============================================================================

/// Context data key recording the timestamp of wheel events consumed from raw input.
pub fn taken_from_raw_id(viewport: egui::ViewportId) -> egui::Id {
    egui::Id::unique("wheel-taken-from-raw").with(viewport)
}

/// Field currently armed to capture a wheel scroll stream.
#[derive(Clone, Copy)]
pub struct ArmedWheelField {
    pub id: egui::Id,
    pub rect: Rect,
    pub pass: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelStreamOwner {
    Field(egui::Id),
    Elsewhere,
}

/// Continuous wheel input gesture tracking ownership between fields and scroll containers.
#[derive(Clone, Copy, Default)]
pub struct WheelStream {
    last: Option<f64>,
    pub owner: Option<WheelStreamOwner>,
}

impl WheelStream {
    pub fn note_input(&mut self, now: f64) {
        if !self.last.is_some_and(|last| (0.0..WHEEL_STREAM_GAP).contains(&(now - last))) {
            self.owner = None;
        }
        self.last = Some(now);
    }

    pub fn note_taken_elsewhere(&mut self, at: f64) {
        if self.last.is_none_or(|last| last <= at) {
            self.note_input(at);
        }
        self.owner = Some(WheelStreamOwner::Elsewhere);
    }

    pub fn release(&mut self, field: egui::Id) {
        if self.owner == Some(WheelStreamOwner::Field(field)) {
            self.owner = Some(WheelStreamOwner::Elsewhere);
        }
    }

    pub fn release_any(&mut self) {
        if let Some(WheelStreamOwner::Field(field)) = self.owner {
            self.release(field);
        }
    }
}

#[cfg(test)]
#[path = "widgets_tests.rs"]
mod tests;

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
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.28).max(2.5);
    let stroke = Stroke::new(1.5, color);
    if down {
        let left = pos2(c.x - r, c.y - r * 0.4);
        let tip = pos2(c.x, c.y + r * 0.55);
        let right = pos2(c.x + r, c.y - r * 0.4);
        ui.painter().line_segment([left, tip], stroke);
        ui.painter().line_segment([tip, right], stroke);
    } else {
        let top = pos2(c.x - r * 0.4, c.y - r);
        let tip = pos2(c.x + r * 0.55, c.y);
        let bottom = pos2(c.x - r * 0.4, c.y + r);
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
    let label_gap = 6.0_f32;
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
    let r = 7.0_f32;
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
    ui.add_space(t.metrics.space_md);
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
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    paint_hover_row(ui, rect, CornerRadius::same(t.metrics.radius_md), resp.hovered(), false, &t);
    let chevron = Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(12.0, 12.0));
    paint_chevron(ui, chevron, open, if resp.hovered() { t.text_strong } else { t.icon });
    let font = super::fonts::section_heading_font_id(ui.ctx(), &t);
    ui.painter().with_clip_rect(rect).text(pos2(rect.left() + 18.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, t.text_strong);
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
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(capped_w, t.metrics.min_hit_target_pt), super::ui_kit::static_text_sense(ui));
        let galley = ui.painter().layout_no_wrap(shown.clone(), egui::FontId::proportional(t.metrics.font_ui_body_pt), t.text_primary);
        let text_pos = egui::pos2(r.left(), super::ui_kit::centered_singleline_text_y(ui.painter(), r, &galley));
        super::ui_kit::paint_static_text(ui, &resp, text_pos, galley, t.text_primary);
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

/// Bordered container frame for list views.
pub fn list_box<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = Tokens::get(ui.ctx());
    egui::Frame::NONE.stroke(Stroke::new(1.0, t.input_border)).inner_margin(egui::Margin::same(1)).show(ui, add).inner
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
    let (dr, dresp) = ui.allocate_exact_size(vec2(t.metrics.min_hit_target_pt.max(24.0), h), Sense::CLICK);
    super::ui_kit::paint_rect_snapped(
        ui.painter(),
        dr,
        CornerRadius { nw: 0, sw: 0, ne: t.metrics.radius_md, se: t.metrics.radius_md },
        t.input_bg,
        Stroke::new(t.metrics.stroke_thin_pt, t.input_border),
        StrokeKind::Inside,
    );
    let c = if !ui.is_enabled() {
        t.text_disabled
    } else if dresp.hovered() {
        t.text_strong
    } else {
        t.icon
    };
    paint_chevron(ui, Rect::from_center_size(dr.center(), Vec2::splat(12.0)), true, c);
    let ui_enabled = ui.is_enabled();
    dresp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, label.clone()));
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

    /// Override the trigger button height in logical points.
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
        let Self { id_salt, selected_text, width, height, max_popup_height, enabled, emphasized_border, accessible_name } = self;
        ui.push_id(id_salt, |ui| {
            show_dropdown_inner(ui, selected_text, width, height, max_popup_height, enabled, emphasized_border, accessible_name, add_contents)
        })
        .inner
    }
}

#[allow(clippy::too_many_arguments)]
fn show_dropdown_inner<R>(
    ui: &mut Ui,
    selected_text: egui::WidgetText,
    width: Option<f32>,
    height: Option<f32>,
    max_popup_height: f32,
    enabled: bool,
    emphasized_border: bool,
    accessible_name: Option<String>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> DropdownOutput<R> {
    let t = Tokens::get(ui.ctx());
    let row_enabled = enabled && ui.is_enabled();
    let button_w = width.unwrap_or_else(|| ui.spacing().combo_width).max(32.0);
    let pad_x = ui.spacing().button_padding.x.max(6.0);
    let icon_size = 12.0_f32;
    let icon_gap = 4.0_f32;
    let text_max_w = (button_w - pad_x * 2.0 - icon_size - icon_gap).max(8.0);

    let galley = selected_text.into_galley(ui, Some(egui::TextWrapMode::Truncate), text_max_w, egui::TextStyle::Button);
    let ellipsized = galley.elided;
    let full_text = galley.text().to_owned();
    let pad_y = ui.spacing().button_padding.y.max(2.0);
    let button_h = height.unwrap_or_else(|| ui.spacing().interact_size.y.max(galley.size().y + pad_y * 2.0));

    let (rect, mut resp) = ui.allocate_exact_size(vec2(button_w, button_h), if row_enabled { Sense::click() } else { Sense::hover() });
    resp = if row_enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let popup_id = egui::Popup::default_response_id(&resp);
    if !row_enabled {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
    let is_open = row_enabled && egui::Popup::is_id_open(ui.ctx(), popup_id);

    if ui.is_rect_visible(rect) {
        paint_dropdown_trigger(ui, &t, rect, &resp, is_open, row_enabled, emphasized_border, galley, pad_x, icon_size, icon_gap);
    }

    let accessible = accessible_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| if full_text.trim().is_empty() { String::from("(None)") } else { full_text.clone() });
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, row_enabled, accessible.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(is_open));
    if ellipsized && !full_text.is_empty() {
        resp = super::ui_kit::show_tooltip(&resp, &t, super::ui_kit::TooltipSpec::new(&full_text));
    }

    let (popup_response, inner) = if row_enabled {
        match show_dropdown_popup(ui, &t, &resp, popup_id, button_w, max_popup_height, add_contents) {
            Some((p_resp, out)) => (Some(p_resp), Some(out)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    DropdownOutput { response: resp, popup_response, inner, ellipsized }
}

#[allow(clippy::too_many_arguments)]
fn paint_dropdown_trigger(
    ui: &Ui,
    t: &Tokens,
    rect: Rect,
    resp: &Response,
    is_open: bool,
    row_enabled: bool,
    emphasized_border: bool,
    galley: std::sync::Arc<egui::Galley>,
    pad_x: f32,
    icon_size: f32,
    icon_gap: f32,
) {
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

fn show_dropdown_popup<R>(
    ui: &Ui,
    t: &Tokens,
    trigger_resp: &Response,
    popup_id: egui::Id,
    button_w: f32,
    max_popup_height: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<(Response, R)> {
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
    let popup_frame = egui::Frame::popup(ui.style())
        .fill(t.surface_card)
        .stroke(Stroke::new(t.metrics.stroke_thin_pt, super::ui_kit::float_edge_color(t)))
        .corner_radius(CornerRadius::same(t.metrics.radius_lg))
        .shadow(t.elevation_float.ambient)
        .inner_margin(egui::Margin::same(t.metrics.space_xs as i8));

    let popup = egui::Popup::from_toggle_button_response(trigger_resp)
        .align(if open_above { egui::RectAlign::TOP_START } else { egui::RectAlign::BOTTOM_START })
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .frame(popup_frame);

    popup
        .show(|ui| {
            super::ui_kit::apply_platform_scroll_style(ui, t);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.set_min_width(inner_min_w);
            ui.set_max_width(inner_max_w);
            // Supply an explicit max-height budget to `ScrollArea` instead of inheriting the
            // `Area`'s previous-frame height so dynamic item additions grow immediately (#5225).
            let budget_rect = Rect::from_min_size(ui.next_widget_position(), vec2(inner_max_w, max_popup_h));
            ui.scope_builder(egui::UiBuilder::new().max_rect(budget_rect), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(popup_id.with("scroll"))
                    .max_height(max_popup_h)
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        ui.set_min_width(inner_min_w);
                        ui.set_max_width(inner_max_w);
                        add_contents(ui)
                    })
                    .inner
            })
            .inner
        })
        .map(|res| (res.response, res.inner))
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
mod tests {
    use super::{PANEL_FOOTER, Tokens, WheelStream, WheelStreamOwner, bottom_bar, panel_footer};

    fn test_font_definitions() -> egui::FontDefinitions {
        let mut defs = egui::FontDefinitions::empty();
        let minimal = curvebook_text::build_minimal_truetype_font();
        let key = String::from("minimal-fallback");
        defs.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData::from_owned(minimal)));
        defs.families.insert(egui::FontFamily::Proportional, vec![key.clone()]);
        defs.families.insert(egui::FontFamily::Monospace, vec![key]);
        defs
    }

    #[test]
    fn blank_footer_space_does_not_click_a_row_scrolled_behind_it() {
        use egui::{Event, PointerButton, Rect, Sense, UiBuilder, UiStackInfo, pos2};
        for custom in [false, true] {
            let ctx = egui::Context::default();
            ctx.set_fonts(test_font_definitions());
            Tokens::default().apply_to_ctx(&ctx);
            let mut clicked = false;
            let at = pos2(150.0, 190.0);
            let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            for events in [vec![], vec![], vec![Event::PointerMoved(at), button(true)], vec![button(false)]] {
                let input =
                    egui::RawInput { screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 200.0))), events, ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| {
                    let info = UiStackInfo::default().with_tag_value(PANEL_FOOTER, Some(200.0_f32));
                    ui.scope_builder(UiBuilder::new().ui_stack_info(info), |ui| {
                        clicked |= ui.allocate_rect(Rect::from_min_max(pos2(0.0, 100.0), pos2(200.0, 200.0)), Sense::click()).clicked();
                        let contents = |ui: &mut egui::Ui| {
                            let _button = ui.button("Footer button");
                        };
                        if custom {
                            panel_footer(ui, 31.0, contents);
                        } else {
                            bottom_bar(ui, contents);
                        }
                    });
                });
                output.textures_delta.clear();
            }
            assert!(!clicked, "custom={custom}: a hidden row received the footer click");
        }
    }

    #[test]
    fn wheel_stream_resets_owner_after_gap() {
        let mut stream = WheelStream::default();
        let field = egui::Id::unique("field");
        stream.note_input(1.0);
        stream.owner = Some(WheelStreamOwner::Field(field));
        stream.note_input(1.2);
        assert_eq!(stream.owner, Some(WheelStreamOwner::Field(field)));
        stream.release(field);
        assert_eq!(stream.owner, Some(WheelStreamOwner::Elsewhere));
        stream.owner = Some(WheelStreamOwner::Field(field));
        stream.release_any();
        assert_eq!(stream.owner, Some(WheelStreamOwner::Elsewhere));
        stream.note_taken_elsewhere(1.3);
        assert_eq!(stream.owner, Some(WheelStreamOwner::Elsewhere));
        stream.note_input(2.5);
        assert_eq!(stream.owner, None);
    }

    #[test]
    fn pure_egui_widget_primitives_render_without_panics() {
        let ctx = egui::Context::default();
        ctx.set_fonts(test_font_definitions());
        Tokens::default().apply_to_ctx(&ctx);
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0))), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = super::check(ui, "menu.file.save", true, true);
            let _ = super::check3_tip(ui, "Mixed", None, true, "Tooltip");
            let _ = super::radio(ui, "Option A", true, true);
            let _ = super::section_toggle(ui, "Details", true);
            super::divider(ui);
            let _ = super::dim_label(ui, "Label");
            let _ = super::take_previous_label(ui);
            super::label_row(ui, "Alpha", 64.0, |ui| {
                let _ = ui.button("0.05");
            });
            let _ = super::chevron_cell(ui, 24.0);
            let _ = super::dropdown("unit_dropdown", "Tukey HSD").width(140.0).show_ui(ui, |ui| {
                let _ = ui.add(crate::egui_shell::ui_kit::egui_button(ui, "Tukey HSD", crate::egui_shell::ui_kit::ButtonRole::Toggle, true));
            });
        });
        output.textures_delta.clear();
    }

    #[test]
    fn dropdown_opens_below_when_it_fits_even_if_more_space_above() {
        // Trigger in lower half of an 800pt window: 440pt above vs 300pt below, 260pt popup fits below.
        assert!(!super::dropdown_opens_above(440.0, 300.0, 260.0));
        // Near bottom edge: 80pt below cannot fit 260pt and 660pt above > 80pt below -> opens above.
        assert!(super::dropdown_opens_above(660.0, 80.0, 260.0));
        // Near top edge: doesn't fit below (only 80pt) AND even less space above (40pt) -> stays below.
        assert!(!super::dropdown_opens_above(40.0, 80.0, 260.0));

        // End-to-end egui popup placement check in lower half of an 800pt screen.
        let ctx = egui::Context::default();
        ctx.set_fonts(test_font_definitions());
        Tokens::default().apply_to_ctx(&ctx);
        let mut trigger_rect = egui::Rect::NOTHING;
        let mut popup_rect = egui::Rect::NOTHING;
        for frame in 0..3 {
            let input =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 800.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                ui.add_space(450.0);
                let out_dd = super::dropdown("lower_half_dropdown", "Item A").width(160.0).max_popup_height(180.0).show_ui(ui, |ui| {
                    let _ = ui.add(crate::egui_shell::ui_kit::egui_button(ui, "Item A", crate::egui_shell::ui_kit::ButtonRole::Toggle, true));
                    let _ = ui.add(crate::egui_shell::ui_kit::egui_button(ui, "Item B", crate::egui_shell::ui_kit::ButtonRole::Toggle, false));
                });
                trigger_rect = out_dd.response.rect;
                if frame == 0 {
                    egui::Popup::open_id(&ctx, egui::Popup::default_response_id(&out_dd.response));
                }
                if frame == 2
                    && let Some(p_resp) = out_dd.popup_response
                {
                    popup_rect = p_resp.rect;
                }
            });
            out.textures_delta.clear();
        }
        assert!(popup_rect.is_positive(), "expected open dropdown popup rect");
        assert!(
            popup_rect.top() >= trigger_rect.bottom() - 1.0,
            "dropdown that fits below must open downward (trigger={trigger_rect:?}, popup={popup_rect:?})"
        );
    }

    #[test]
    fn dropdown_rest_uses_input_bg_quiet_divider_hairline_and_chevron_meets_24pt() {
        fn has_rect_with(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32, stroke_col: egui::Color32) -> bool {
            fn walk(s: &egui::Shape, fill: egui::Color32, stroke_col: egui::Color32) -> bool {
                match s {
                    egui::Shape::Rect(r) => r.fill == fill && r.stroke.color == stroke_col && r.stroke.width > 0.0,
                    egui::Shape::Vec(v) => v.iter().any(|c| walk(c, fill, stroke_col)),
                    _ => false,
                }
            }
            shapes.iter().any(|cs| walk(&cs.shape, fill, stroke_col))
        }

        for mode in crate::theme::UiThemeMode::ALL {
            let ctx = egui::Context::default();
            ctx.set_fonts(test_font_definitions());
            let tokens = Tokens::for_mode(mode);
            tokens.apply_to_ctx(&ctx);
            let mut chev_w = 0.0_f32;
            let input =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 200.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = super::dropdown("quiet_dd", "Quiet").width(140.0).show_ui(ui, |_| {});
                let _ = super::dropdown("emph_dd", "Emphasized").width(140.0).emphasized_border(true).show_ui(ui, |_| {});
                chev_w = super::chevron_cell(ui, 24.0).rect.width();
            });
            let expected_rest_border = if matches!(mode, crate::theme::UiThemeMode::HighContrast) { tokens.input_border } else { tokens.divider };
            assert!(
                has_rect_with(&out.shapes, tokens.input_bg, expected_rest_border),
                "{mode:?}: default dropdown at rest must paint input_bg + quiet hairline"
            );
            assert!(
                has_rect_with(&out.shapes, tokens.input_bg, tokens.input_border),
                "{mode:?}: emphasized dropdown at rest must paint input_bg + input_border"
            );
            assert!(chev_w >= 24.0, "{mode:?}: chevron_cell width must be >= 24 pt (V4.6), got {chev_w}");
            out.textures_delta.clear();
        }
    }
}

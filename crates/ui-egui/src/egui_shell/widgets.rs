// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Copyright (c) 2026 CurveBook contributors
// Adapted from upstream MIT OR Apache-2.0 pure-egui helpers; see ATTRIBUTION.md and NOTICE.

//! Pure-`egui` widget primitives adapted for CurveBook's [`Tokens`] and `i18n::tr_or`.

use curvebook_math::SafeClamp;
use std::borrow::Cow;

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::Tokens;
use crate::i18n;

/// Width of a [`split_button`]'s menu chevron segment.
pub const SPLIT_ARROW: f32 = 18.0;

/// Panel footer context stack tag used by [`bottom_bar`] and [`panel_footer`].
pub const PANEL_FOOTER: &str = "curvebook-panel-footer";
const FOOTER_HEIGHT: f32 = 31.0;

/// Seconds without wheel input that terminate an active wheel stream.
pub const WHEEL_STREAM_GAP: f64 = 0.5;

fn tr_text<'a>(ui: &Ui, key_or_text: &'a str) -> Cow<'a, str> {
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

fn paint_symbol(ui: &Ui, symbol: &str, rect: Rect, color: Color32) {
    match symbol {
        "chevron-down" => paint_chevron(ui, rect, true, color),
        "chevron-right" => paint_chevron(ui, rect, false, color),
        "plus" | "+" => {
            let c = rect.center();
            let half = (rect.width().min(rect.height()) * 0.32).max(3.0);
            let stroke = Stroke::new(1.5, color);
            ui.painter().line_segment([pos2(c.x - half, c.y), pos2(c.x + half, c.y)], stroke);
            ui.painter().line_segment([pos2(c.x, c.y - half), pos2(c.x, c.y + half)], stroke);
        }
        "minus" | "-" => {
            let c = rect.center();
            let half = (rect.width().min(rect.height()) * 0.32).max(3.0);
            ui.painter().line_segment([pos2(c.x - half, c.y), pos2(c.x + half, c.y)], Stroke::new(1.5, color));
        }
        "close" | "x" => {
            let c = rect.center();
            let half = (rect.width().min(rect.height()) * 0.28).max(3.0);
            let stroke = Stroke::new(1.5, color);
            ui.painter().line_segment([pos2(c.x - half, c.y - half), pos2(c.x + half, c.y + half)], stroke);
            ui.painter().line_segment([pos2(c.x - half, c.y + half), pos2(c.x + half, c.y - half)], stroke);
        }
        "check" => {
            let stroke = Stroke::new(1.6, color);
            ui.painter().line_segment([rect.left_center() + vec2(2.0, 0.0), rect.center_bottom() + vec2(-1.0, -2.5)], stroke);
            ui.painter().line_segment([rect.center_bottom() + vec2(-1.0, -2.5), rect.right_top() + vec2(-2.0, 2.5)], stroke);
        }
        "search" => {
            let c = rect.center() - vec2(1.5, 1.5);
            let r = (rect.width().min(rect.height()) * 0.26).max(3.0);
            let stroke = Stroke::new(1.5, color);
            ui.painter().circle_stroke(c, r, stroke);
            let dir = Vec2::splat(std::f32::consts::FRAC_1_SQRT_2);
            ui.painter().line_segment([c + dir * r, c + dir * (r + 4.0)], stroke);
        }
        other => {
            let size = (rect.height() * 0.72).clamp_or_lo(10.0, 18.0);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, other, egui::FontId::proportional(size), color);
        }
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
    18.0 + ui.painter().layout_no_wrap(text.into_owned(), egui::FontId::proportional(t.metrics.font_ui_body_pt), Color32::PLACEHOLDER).size().x
}

fn choice_row(ui: &mut Ui, text: &str, enabled: bool) -> (Rect, Response, Color32) {
    let t = Tokens::get(ui.ctx());
    let min_hit = t.metrics.min_hit_target_pt;
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(t.metrics.font_ui_body_pt),
        if enabled { t.text_primary } else { t.text_disabled },
    );
    let alloc_w = if text.is_empty() { min_hit } else { (18.0 + galley.size().x).max(min_hit) };
    let (rect, resp) = ui.allocate_exact_size(vec2(alloc_w, min_hit.max(galley.size().y)), if enabled { Sense::click() } else { Sense::hover() });
    let bx_left = if text.is_empty() { rect.center().x - 6.5 } else { rect.left() };
    let bx = Rect::from_min_size(pos2(bx_left, rect.center().y - 6.5), Vec2::splat(13.0));
    if !text.is_empty() {
        ui.painter().galley(pos2(bx.right() + t.metrics.space_xs, rect.center().y - galley.size().y / 2.0), galley, t.text_primary);
    }
    let border = if !enabled {
        t.divider
    } else if resp.hovered() {
        t.text_primary
    } else {
        t.input_border
    };
    (bx, resp, border)
}

/// Panel-style checkbox with a disabled state. Returns `true` when toggled.
pub fn check(ui: &mut Ui, label: &str, value: bool, enabled: bool) -> bool {
    check3(ui, label, Some(value), enabled)
}

/// [`check`] with hover tooltip `tip`. Returns `true` when toggled.
pub fn check_tip(ui: &mut Ui, label: &str, value: bool, enabled: bool, tip: &str) -> bool {
    check3_tip(ui, label, Some(value), enabled, tip)
}

/// [`check3`] with hover tooltip `tip`. Returns `true` when clicked.
pub fn check3_tip(ui: &mut Ui, label: &str, value: Option<bool>, enabled: bool, tip: &str) -> bool {
    let text = tr_text(ui, label).into_owned();
    let tip_text = tr_text(ui, tip).into_owned();
    let (clicked, resp) = check_row(ui, &text, value, enabled);
    if !tip_text.is_empty() {
        resp.on_hover_text(tip_text);
    }
    clicked
}

/// Three-state [`check`]: `None` shows an indeterminate dash. Returns `true` when clicked.
pub fn check3(ui: &mut Ui, label: &str, value: Option<bool>, enabled: bool) -> bool {
    let text = tr_text(ui, label).into_owned();
    check_row(ui, &text, value, enabled).0
}

/// [`check`] for untranslated user data names (sheet titles, datasets). Returns `true` when toggled.
pub fn check_name(ui: &mut Ui, name: &str, value: bool) -> bool {
    check_row(ui, name, Some(value), true).0
}

/// Checkbox without visible label text, exposing `name` to screen readers.
pub fn check_box(ui: &mut Ui, name: &str, value: bool, enabled: bool) -> bool {
    check_row_named(ui, "", name, Some(value), enabled).0
}

fn check_row(ui: &mut Ui, text: &str, value: Option<bool>, enabled: bool) -> (bool, Response) {
    check_row_named(ui, text, text, value, enabled)
}

fn check_row_named(ui: &mut Ui, text: &str, name: &str, value: Option<bool>, enabled: bool) -> (bool, Response) {
    let t = Tokens::get(ui.ctx());
    let (bx, resp, border) = choice_row(ui, text, enabled);
    let checked = value == Some(true);
    let box_border = if checked && enabled { t.accent } else { border };
    ui.painter().rect_filled(bx, CornerRadius::same(2), if checked && enabled { t.accent_strong } else { t.input_bg });
    ui.painter().rect_stroke(bx, CornerRadius::same(2), Stroke::new(1.0, box_border), StrokeKind::Inside);
    match value {
        Some(true) => {
            let c = if enabled { Color32::WHITE } else { t.text_disabled };
            ui.painter().line_segment([bx.left_center() + vec2(3.0, 0.0), bx.center_bottom() + vec2(-1.0, -3.5)], Stroke::new(1.6, c));
            ui.painter().line_segment([bx.center_bottom() + vec2(-1.0, -3.5), bx.right_top() + vec2(-3.0, 3.0)], Stroke::new(1.6, c));
        }
        None => {
            let c = if enabled { t.text_primary } else { t.text_disabled };
            ui.painter().line_segment([bx.left_center() + vec2(3.0, 0.0), bx.right_center() - vec2(3.0, 0.0)], Stroke::new(1.6, c));
        }
        Some(false) => {}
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
    let (bx, resp, border) = choice_row(ui, text, enabled);
    let c = bx.center();
    ui.painter().circle(c, 6.0, if selected && enabled { t.accent_strong } else { t.input_bg }, Stroke::new(1.0, border));
    if selected {
        ui.painter().circle_filled(c, 2.5, if enabled { Color32::WHITE } else { t.text_disabled });
    }
    let accessible_name = name.to_owned();
    let row_enabled = enabled && ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, row_enabled, selected, accessible_name.clone()));
    enabled && resp.clicked()
}

/// Leading-aligned affirmative toggle switch (`docs/design-language.md` §7). Returns `true` when toggled.
pub fn switch(ui: &mut Ui, label: &str, value: bool, enabled: bool) -> bool {
    let t = Tokens::get(ui.ctx());
    let m = t.metrics;
    let text = tr_text(ui, label).into_owned();
    let fg = if enabled { t.text_primary } else { t.text_disabled };
    let galley = ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(m.font_ui_body_pt), fg);
    let track_w = m.space_xxl + m.space_xs;
    let track_h = m.space_xl;
    let gap = m.space_md;
    let alloc_w = if text.is_empty() { track_w.max(m.min_hit_target_pt) } else { (track_w + gap + galley.size().x).max(m.min_hit_target_pt) };
    let alloc_h = m.min_hit_target_pt.max(galley.size().y);
    let (rect, resp) = ui.allocate_exact_size(vec2(alloc_w, alloc_h), if enabled { Sense::click() } else { Sense::hover() });
    let track = Rect::from_min_size(pos2(rect.left(), rect.center().y - track_h * 0.5), vec2(track_w, track_h));
    let pill_r = CornerRadius::same((track_h * 0.5) as u8);
    let (fill, border_col) = if !enabled {
        (t.panel_bg, t.divider)
    } else if value {
        (if resp.hovered() { t.accent_hover } else { t.accent_strong }, t.accent)
    } else {
        (t.surface_recessed, if resp.hovered() { t.text_primary } else { t.input_border })
    };
    ui.painter().rect_filled(track, pill_r, fill);
    ui.painter().rect_stroke(track, pill_r, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);
    let thumb_r = (track_h - m.space_xs) * 0.5;
    let thumb_x = if value { track.right() - m.space_xxs - thumb_r } else { track.left() + m.space_xxs + thumb_r };
    let thumb_col = if !enabled {
        t.text_disabled
    } else if value {
        t.on_accent
    } else {
        t.text_primary
    };
    ui.painter().circle_filled(pos2(thumb_x, track.center().y), thumb_r, thumb_col);
    if !text.is_empty() {
        ui.painter().galley(pos2(track.right() + gap, rect.center().y - galley.size().y * 0.5), galley, fg);
    }
    let row_enabled = enabled && ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::CheckBox, row_enabled, value, text.clone()));
    enabled && resp.clicked()
}

/// Borderless ghost action at rest on `surface_chrome`, highlighting with `hover_bg` on hover (`R20.2`).
pub fn ghost_button(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let t = Tokens::get(ui.ctx());
    let m = t.metrics;
    let label = tr_text(ui, text).into_owned();
    let enabled = ui.is_enabled();
    let fg = if !enabled {
        t.text_disabled
    } else if selected {
        t.selected_accent_text()
    } else {
        t.text_primary
    };
    let galley = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(m.font_ui_body_pt), fg);
    let w = (galley.size().x + m.space_xl).max(m.min_hit_target_pt);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, m.min_hit_target_pt), if enabled { Sense::click() } else { Sense::hover() });
    let r = CornerRadius::same(m.radius_md);
    let bg = if !enabled {
        Color32::TRANSPARENT
    } else if resp.is_pointer_button_down_on() || selected {
        t.active_bg
    } else if resp.hovered() {
        t.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, r, bg);
    }
    if enabled && (selected || resp.hovered()) && matches!(t.mode, crate::theme::UiThemeMode::HighContrast) {
        let sc = if selected { t.accent } else { t.hover_border };
        ui.painter().rect_stroke(rect, r, Stroke::new(m.stroke_thin_pt, sc), StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp.widget_info(move || {
        if selected {
            egui::WidgetInfo::selected(egui::Role::Button, enabled, true, label.clone())
        } else {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.clone())
        }
    });
    resp
}

/// Equal-width segmented control on a shared `surface_recessed` track (`docs/design-language.md` §7).
/// Returns the clicked segment index when changed.
pub fn segmented_control(ui: &mut Ui, options: &[&str], selected: usize) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let t = Tokens::get(ui.ctx());
    let m = t.metrics;
    let enabled = ui.is_enabled();
    let count = options.len();
    let total_w = ui.available_width().max(m.min_hit_target_pt * (count as f32) + m.space_xs);
    let track_h = m.min_hit_target_pt + m.space_xs;
    let (track_rect, _) = ui.allocate_exact_size(vec2(total_w, track_h), Sense::hover());
    let track_r = CornerRadius::same(m.radius_md);
    ui.painter().rect_filled(track_rect, track_r, t.surface_recessed);
    if matches!(t.mode, crate::theme::UiThemeMode::HighContrast) {
        ui.painter().rect_stroke(track_rect, track_r, Stroke::new(m.stroke_thin_pt, t.border), StrokeKind::Inside);
    }
    let inner = track_rect.shrink(m.space_xxs);
    let seg_w = (inner.width() / (count as f32)).max(m.min_hit_target_pt);
    let seg_r = CornerRadius::same(m.radius_sm);
    let mut clicked = None;
    for (idx, opt) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(pos2(inner.left() + seg_w * (idx as f32), inner.top()), vec2(seg_w, inner.height()));
        let seg_resp = ui.interact(seg_rect, ui.scope_id().with(("segmented", idx, *opt)), if enabled { Sense::click() } else { Sense::hover() });
        let is_sel = idx == selected;
        if is_sel {
            ui.painter().rect_filled(seg_rect, seg_r, t.surface_bg);
            let border_col = if matches!(t.mode, crate::theme::UiThemeMode::HighContrast) { t.accent } else { t.border };
            ui.painter().rect_stroke(seg_rect, seg_r, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);
        } else if enabled && seg_resp.hovered() {
            ui.painter().rect_filled(seg_rect, seg_r, t.hover_bg);
        }
        let fg = if !enabled {
            t.text_disabled
        } else if is_sel {
            t.text_strong
        } else {
            t.text_primary
        };
        let label = tr_text(ui, opt).into_owned();
        ui.painter().with_clip_rect(seg_rect.shrink(m.space_xxs)).text(
            seg_rect.center(),
            egui::Align2::CENTER_CENTER,
            &label,
            egui::FontId::proportional(m.font_ui_body_pt),
            fg,
        );
        seg_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, is_sel, label.clone()));
        if enabled && !is_sel && seg_resp.clicked() {
            clicked = Some(idx);
        }
    }
    clicked
}

// ============================================================================
// Buttons & Interactive Chrome (§10.3 & §10.6)
// ============================================================================

/// Parameters controlling [`paint_interactive_chrome`].
#[derive(Clone, Copy, Debug)]
pub struct InteractiveChromeSpec {
    pub radius: CornerRadius,
    pub base_bg: Color32,
    pub base_border: Option<Color32>,
    pub hovered: bool,
    pub selected: bool,
    pub pressed: bool,
    pub enabled: bool,
}

/// Resting, hover, and selection outline for a text, chip, or row control (`design-language.md` V6.3, V7).
///
/// `Light` and `Dark` draw no resting or hover outline: a text label identifies the control, and
/// only editable inputs carry `input_border` (V6.3). A selected chip or toggle keeps a `1 pt`
/// accent outline as its non-colour-fill cue (V2.9); the `2 pt` stroke stays reserved for keyboard
/// focus (V6.4). `HighContrast` keeps every structural boundary (V2.10).
#[must_use]
pub fn control_stroke(tokens: &Tokens, enabled: bool, selected: bool, hovered: bool) -> Stroke {
    let thin = tokens.metrics.stroke_thin_pt;
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        let c = if !enabled {
            tokens.divider
        } else if selected {
            tokens.accent
        } else if hovered {
            tokens.hover_border
        } else {
            tokens.button_border
        };
        Stroke::new(thin, c)
    } else if enabled && selected {
        Stroke::new(thin, tokens.accent)
    } else {
        Stroke::NONE
    }
}

/// `egui::Button` for a plain text action, with the outline from [`control_stroke`] at rest.
///
/// In `HighContrast` the button keeps the theme's state-dependent outline; in `Light` and `Dark`
/// it is drawn without one, so only editable inputs show a resting border (V6.3).
pub fn text_button<'a>(ui: &Ui, text: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    toggle_text_button(ui, text, false)
}

/// [`text_button`] that can show a selected state (fill plus the [`control_stroke`] accent outline).
pub fn toggle_text_button<'a>(ui: &Ui, text: impl Into<egui::WidgetText>, selected: bool) -> egui::Button<'a> {
    let t = Tokens::get(ui.ctx());
    let btn = egui::Button::new(text).selected(selected);
    if selected {
        btn.fill(t.active_bg).stroke(control_stroke(&t, true, true, false))
    } else if matches!(t.mode, crate::theme::UiThemeMode::HighContrast) {
        btn
    } else {
        btn.stroke(Stroke::NONE)
    }
}

/// Paint canonical §10.6 rest / hover / active / selected / disabled background and outline chrome
/// for buttons, chips, and toggles; outlines come from [`control_stroke`]. A transparent control
/// (`base_border: None`) shows no resting outline, even in `HighContrast`.
pub fn paint_interactive_chrome(ui: &Ui, rect: Rect, tokens: &Tokens, spec: InteractiveChromeSpec) {
    let bg = if !spec.enabled {
        spec.base_bg
    } else if spec.pressed || spec.selected {
        tokens.active_bg
    } else if spec.hovered {
        tokens.hover_bg
    } else {
        spec.base_bg
    };
    let at_rest = !spec.selected && !spec.hovered && !spec.pressed;
    let stroke = if spec.base_border.is_none() && at_rest {
        Stroke::NONE
    } else {
        control_stroke(tokens, spec.enabled, spec.selected, spec.hovered || spec.pressed)
    };
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        ui.painter().rect(rect, spec.radius, bg, stroke, StrokeKind::Inside);
    }
}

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
    let stroke =
        if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { control_stroke(tokens, true, selected, hovered) } else { Stroke::NONE };
    ui.painter().rect(rect, radius, bg, stroke, StrokeKind::Inside);
    if selected {
        paint_selection_bar(ui.painter(), rect, tokens);
    }
}

/// Square icon/symbol button; `selected` draws the active well.
pub fn icon_button(ui: &mut Ui, symbol: &str, tip: &str, selected: bool, size: f32) -> Response {
    let (_, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_icon_button(ui, resp, symbol, tip, selected)
}

/// Draw [`icon_button`] onto an existing `resp`.
pub fn paint_icon_button(ui: &mut Ui, resp: Response, symbol: &str, tip: &str, selected: bool) -> Response {
    let text = tr_text(ui, tip).into_owned();
    paint_icon_button_named(ui, resp, symbol, &text, &text, selected)
}

/// Draw an icon button with explicit screen-reader `name` and hover `tip`.
pub fn paint_icon_button_named(ui: &mut Ui, resp: Response, symbol: &str, name: &str, tip: &str, selected: bool) -> Response {
    let t = Tokens::get(ui.ctx());
    let rect = resp.rect;
    let size = rect.width();
    let enabled = ui.is_enabled();
    paint_interactive_chrome(
        ui,
        rect,
        &t,
        InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
    );
    let pad = (size * 0.2).round();
    paint_symbol(ui, symbol, rect.shrink(pad), if selected { t.text_strong } else { t.icon });
    let accessible_name = name.to_owned();
    resp.widget_info(move || icon_button_info(enabled, selected, &accessible_name));
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

/// Compact flat text button with fixed `width`.
pub fn flat_button(ui: &mut Ui, text: &str, width: f32) -> Response {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, t.metrics.min_hit_target_pt), Sense::click());
    let rect = rect.shrink2(vec2(0.0, 0.5));
    let r = CornerRadius::same(t.metrics.radius_md);
    ui.painter().rect_filled(rect, r, t.button_bg);
    flat_fill(ui, rect, &resp);
    ui.painter().with_clip_rect(rect).text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        &label,
        egui::FontId::proportional(t.metrics.font_ui_body_pt),
        t.text_strong,
    );
    let ui_enabled = ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, label.clone()));
    resp
}

/// [`flat_button`] expanding horizontally to fit localized labels wider than `min_width`.
pub fn flat_button_fit(ui: &mut Ui, text: &str, min_width: f32) -> Response {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let width = flat_button_fit_width(ui, &label, min_width);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, t.metrics.min_hit_target_pt), Sense::click());
    let rect = rect.shrink2(vec2(0.0, 0.5));
    let r = CornerRadius::same(t.metrics.radius_md);
    ui.painter().rect_filled(rect, r, t.button_bg);
    flat_fill(ui, rect, &resp);
    ui.painter().with_clip_rect(rect).text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        &label,
        egui::FontId::proportional(t.metrics.font_ui_body_pt),
        t.text_strong,
    );
    let ui_enabled = ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, label.clone()));
    resp
}

/// Width computed by [`flat_button_fit`] for `text`.
#[must_use]
pub fn flat_button_fit_width(ui: &Ui, text: &str, min_width: f32) -> f32 {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let galley = ui.painter().layout_no_wrap(label, egui::FontId::proportional(t.metrics.font_ui_body_pt), Color32::PLACEHOLDER);
    (galley.size().x + t.metrics.space_xxl).max(min_width)
}

/// Split button with primary click area and trailing menu chevron (`(main, arrow)`).
pub fn split_button(ui: &mut Ui, text: &str, width: f32) -> (Response, Response) {
    split_button_named(ui, text, "", width)
}

/// [`split_button`] with explicit tooltip and accessible name `arrow_tip` on the chevron segment.
pub fn split_button_named(ui: &mut Ui, text: &str, arrow_tip: &str, width: f32) -> (Response, Response) {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let arrow_label = tr_text(ui, arrow_tip).into_owned();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    let rect = rect.shrink2(vec2(0.0, 0.5));
    let split = rect.right() - SPLIT_ARROW;
    let main_rect = Rect::from_min_max(rect.min, pos2(split, rect.bottom()));
    let arrow_rect = Rect::from_min_max(pos2(split, rect.top()), rect.max);
    let main = ui.interact(main_rect, ui.scope_id().with((text, "split")), Sense::click());
    let arrow = ui.interact(arrow_rect, ui.scope_id().with((text, "split-arrow")), Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::same(t.metrics.radius_md), t.button_bg);
    flat_fill(ui, main_rect, &main);
    flat_fill(ui, arrow_rect, &arrow);
    ui.painter().vline(split, rect.y_range().shrink(5.0), Stroke::new(1.0, t.panel_bg));
    ui.painter().with_clip_rect(main_rect).text(
        main_rect.center(),
        egui::Align2::CENTER_CENTER,
        &label,
        egui::FontId::proportional(t.metrics.font_ui_body_pt),
        t.text_strong,
    );
    paint_chevron(ui, Rect::from_center_size(arrow_rect.center(), vec2(12.0, 12.0)), true, t.text_muted);
    let ui_enabled = ui.is_enabled();
    main.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, label.clone()));
    if arrow_label.is_empty() {
        return (main, arrow);
    }
    let arrow_tip_hover = arrow_label.clone();
    arrow.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, arrow_label.clone()));
    (main, arrow.on_hover_text(arrow_tip_hover))
}

fn flat_fill(ui: &Ui, rect: Rect, resp: &Response) {
    let t = Tokens::get(ui.ctx());
    paint_interactive_chrome(
        ui,
        rect,
        &t,
        InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected: false,
            pressed: resp.is_pointer_button_down_on(),
            enabled: ui.is_enabled(),
        },
    );
}

/// Width [`primary_button`] and [`secondary_button`] allocate for `text`.
#[must_use]
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let galley = ui.painter().layout_no_wrap(label, egui::FontId::proportional(t.metrics.font_ui_body_pt), Color32::PLACEHOLDER);
    (galley.size().x + 32.0).max(72.0)
}

/// Accent call-to-action button (e.g. `OK`, `Run Analysis`).
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    primary_button_enabled(ui, text, true)
}

/// [`primary_button`] rendered disabled when `enabled` is `false`.
pub fn primary_button_enabled(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    primary_button_sized(ui, text, enabled, 72.0)
}

pub fn primary_button_width(ui: &mut Ui, text: &str, min_width: f32) -> Response {
    primary_button_sized(ui, text, true, min_width)
}

fn primary_button_sized(ui: &mut Ui, text: &str, enabled: bool, min_width: f32) -> Response {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let fg = if enabled { t.on_accent } else { t.text_disabled };
    let galley = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(t.metrics.font_ui_body_pt), fg);
    let w = galley.size().x + 32.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w.max(min_width), 28.0), if enabled { Sense::click() } else { Sense::hover() });
    let bg = match (enabled, resp.hovered()) {
        (false, _) => t.input_bg,
        (true, true) => t.accent_hover,
        (true, false) => t.accent_strong,
    };
    let radius = CornerRadius::same(t.metrics.radius_md);
    ui.painter().rect_filled(rect, radius, bg);
    if !enabled {
        ui.painter().rect_stroke(rect, radius, Stroke::new(t.metrics.stroke_thin_pt, t.divider), StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    let row_enabled = enabled && ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, row_enabled, label.clone()));
    resp
}

/// Secondary action button (e.g. `Cancel`).
pub fn secondary_button(ui: &mut Ui, text: &str) -> Response {
    secondary_button_width_enabled(ui, text, 72.0, true)
}

/// [`secondary_button`] rendered disabled when `enabled` is `false`.
pub fn secondary_button_enabled(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    secondary_button_width_enabled(ui, text, 72.0, enabled)
}

pub fn secondary_button_width(ui: &mut Ui, text: &str, min_width: f32) -> Response {
    secondary_button_width_enabled(ui, text, min_width, true)
}

fn secondary_button_width_enabled(ui: &mut Ui, text: &str, min_width: f32, enabled: bool) -> Response {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, text).into_owned();
    let fg = if enabled { t.text_primary } else { t.text_disabled };
    let galley = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(t.metrics.font_ui_body_pt), fg);
    let w = galley.size().x + 32.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w.max(min_width), 28.0), if enabled { Sense::click() } else { Sense::hover() });
    paint_interactive_chrome(
        ui,
        rect,
        &t,
        InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: if enabled { t.button_bg } else { t.panel_bg },
            base_border: Some(if enabled { t.button_border } else { t.divider }),
            hovered: resp.hovered(),
            selected: false,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
    );
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    let ui_enabled = enabled && ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, label.clone()));
    resp
}

/// Toggleable symbol button returning `true` when clicked.
pub fn toggle_icon(ui: &mut Ui, on_symbol: &str, on: bool, size: f32, tip: &str) -> bool {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, tip).into_owned();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if on {
        paint_symbol(ui, on_symbol, rect.shrink(size * 0.2), if resp.hovered() { t.text_primary } else { t.icon });
    } else if resp.hovered() {
        paint_symbol(ui, on_symbol, rect.shrink(size * 0.2), t.text_disabled);
    }
    let accessible = label.clone();
    let ui_enabled = ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, ui_enabled, on, accessible.clone()));
    resp.on_hover_text(label).clicked()
}

/// Icon button that disables interaction when `enabled` is `false`.
pub fn icon_button_enabled(ui: &mut Ui, symbol: &str, tip: &str, selected: bool, enabled: bool, size: f32) -> Response {
    if enabled {
        return icon_button(ui, symbol, tip, selected, size);
    }
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, tip).into_owned();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let pad = (size * 0.2).round();
    paint_symbol(ui, symbol, rect.shrink(pad), t.text_disabled);
    let accessible = label.clone();
    resp.widget_info(move || icon_button_info(false, selected, &accessible));
    if label.is_empty() { resp } else { resp.on_hover_text(label) }
}

pub fn icon_button_info(enabled: bool, selected: bool, name: &str) -> egui::WidgetInfo {
    egui::WidgetInfo { selected: selected.then_some(true), ..egui::WidgetInfo::labeled(egui::Role::Button, enabled, name) }
}

/// Menu row with optional check mark and disabled state.
pub fn menu_item(ui: &mut Ui, label: &str, enabled: bool, checked: bool) -> bool {
    let text = tr_text(ui, label).into_owned();
    menu_item_name(ui, &text, enabled, checked)
}

/// [`menu_item`] taking a literal untranslated display name.
pub fn menu_item_name(ui: &mut Ui, label: &str, enabled: bool, checked: bool) -> bool {
    let t = Tokens::get(ui.ctx());
    let text = if checked { format!("✓ {label}") } else { format!("   {label}") };
    ui.add_enabled(enabled, text_button(ui, egui::RichText::new(text).size(t.metrics.font_ui_body_pt)).frame_when_inactive(false)).clicked()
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
    ui.painter().rect_filled(rect, 0.0, t.divider);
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
        let text_pos = egui::pos2(r.left(), r.center().y - galley.size().y * 0.5);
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

/// Label rendered with a dotted underline acting as an interactive link button.
pub fn link_label(ui: &mut Ui, text: &str) -> Response {
    let t = Tokens::get(ui.ctx());
    let shown = tr_text(ui, text).into_owned();
    let galley = ui.painter().layout_no_wrap(shown.clone(), egui::FontId::proportional(t.metrics.font_ui_body_pt), t.text_strong);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(0.0, 3.0), Sense::click());
    let y = rect.top() + galley.size().y + 1.0;
    ui.painter().galley(rect.min, galley, t.text_strong);
    let mut x = rect.left();
    while x < rect.right() - 1.0 {
        ui.painter().line_segment([pos2(x, y), pos2((x + 1.0).min(rect.right()), y)], Stroke::new(1.0, t.text_muted));
        x += 2.5;
    }
    let ui_enabled = ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ui_enabled, shown.clone()));
    resp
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

/// Underline tab strip returning the clicked tab index if changed.
pub fn tab_bar(ui: &mut Ui, tabs: &[&str], current: usize) -> Option<usize> {
    let translated: Vec<String> = tabs.iter().map(|tab| tr_text(ui, tab).into_owned()).collect();
    let refs: Vec<&str> = translated.iter().map(String::as_str).collect();
    tab_bar_names(ui, &refs, current)
}

/// Underline tab strip taking literal or pre-translated labels without re-querying `i18n::tr_or`.
pub fn tab_bar_names(ui: &mut Ui, tabs: &[&str], current: usize) -> Option<usize> {
    let t = Tokens::get(ui.ctx());
    let m = t.metrics;
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = m.space_xl;
        for (i, tab) in tabs.iter().enumerate() {
            let sel = i == current;
            let label = (*tab).to_owned();
            let galley = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(m.font_ui_body_pt), t.text_primary);
            let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x, m.min_toolbar_target_pt), Sense::click());
            let color = if sel || resp.hovered() { t.text_strong } else { t.text_muted };
            ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0 - m.space_xxs), galley, color);
            if sel {
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(rect.left(), rect.bottom() - m.stroke_focus_pt), rect.right_bottom()),
                    CornerRadius::same(1),
                    t.accent,
                );
            }
            let ui_enabled = ui.is_enabled();
            resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Tab, ui_enabled, sel, label.clone()));
            if resp.clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// Vector page-orientation toggle button (`portrait` / `landscape`); returns `true` when clicked.
pub fn orientation_button(ui: &mut Ui, landscape: bool, selected: bool, tip: &str) -> bool {
    let t = Tokens::get(ui.ctx());
    let label = tr_text(ui, tip).into_owned();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    paint_hover_row(ui, rect, CornerRadius::same(t.metrics.radius_md), resp.hovered(), selected, &t);
    let size = if landscape { vec2(16.0, 12.0) } else { vec2(12.0, 16.0) };
    let page = Rect::from_center_size(rect.center(), size);
    let color = if selected { t.accent } else { t.icon };
    let fold = 4.0;
    let outline =
        vec![page.left_top(), page.right_top() - vec2(fold, 0.0), page.right_top() + vec2(0.0, fold), page.right_bottom(), page.left_bottom()];
    let fill = if selected { t.accent } else { Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::convex_polygon(outline, fill, Stroke::new(1.2, color)));
    let corner = [page.right_top() - vec2(fold, 0.0), page.right_top() + vec2(-fold, fold), page.right_top() + vec2(0.0, fold)];
    ui.painter().add(egui::Shape::line(corner.to_vec(), Stroke::new(1.2, if selected { t.panel_bg } else { color })));
    let accessible = label.clone();
    let ui_enabled = ui.is_enabled();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, ui_enabled, selected, accessible.clone()));
    resp.on_hover_text(label).clicked()
}

/// Grid arrangement preview button drawing mini panel tiles and flow order.
pub fn layout_button(ui: &mut Ui, tiles: &[(u8, u8)], selected: bool, tip: &str) -> bool {
    let t = Tokens::get(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let enabled = ui.is_enabled();
    paint_interactive_chrome(
        ui,
        rect,
        &t,
        InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
    );
    let color = if !enabled {
        t.text_disabled
    } else if selected {
        t.accent
    } else {
        t.icon
    };
    let (cols, rows) = tiles.iter().fold((1u8, 1u8), |(c, r), &(x, y)| (c.max(x.saturating_add(1)), r.max(y.saturating_add(1))));
    let cell = vec2((20.0 / f32::from(cols)).min(10.0), (20.0 / f32::from(rows)).min(10.0));
    let origin = rect.center() - vec2(f32::from(cols) * cell.x, f32::from(rows) * cell.y) / 2.0;
    let centre = |&(x, y): &(u8, u8)| origin + vec2((f32::from(x) + 0.5) * cell.x, (f32::from(y) + 0.5) * cell.y);
    for tile in tiles {
        ui.painter().rect_filled(Rect::from_center_size(centre(tile), cell - vec2(2.0, 2.0)), 1.0, color.gamma_multiply(0.35));
    }
    let path: Vec<Pos2> = tiles.iter().map(centre).collect();
    if let ([first, ..], [.., from, to]) = (path.as_slice(), path.as_slice()) {
        let (first, from, to) = (*first, *from, *to);
        let dir = (to - from).normalized();
        let side = dir.rot90() * 2.5;
        let head = vec![to + dir * 1.5, to - dir * 2.5 + side, to - dir * 2.5 - side];
        ui.painter().circle_filled(first, 1.6, color);
        ui.painter().add(egui::Shape::line(path, Stroke::new(1.2, color)));
        ui.painter().add(egui::Shape::convex_polygon(head, color, Stroke::NONE));
    }
    let accessible = tip.to_owned();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, accessible.clone()));
    resp.on_hover_text(tip).clicked()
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
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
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
    let (dr, dresp) = ui.allocate_exact_size(vec2(20.0, h), Sense::CLICK);
    ui.painter().rect_filled(dr, CornerRadius { nw: 0, sw: 0, ne: 2, se: 2 }, t.input_bg);
    ui.painter().rect_stroke(dr, CornerRadius { nw: 0, sw: 0, ne: 2, se: 2 }, Stroke::new(1.0, t.input_border), StrokeKind::Inside);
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

    /// Override the AccessKit label exposed on the `Role::ComboBox` trigger button.
    #[must_use]
    pub fn accessible_name(mut self, name: impl Into<String>) -> Self {
        self.accessible_name = Some(name.into());
        self
    }

    /// Render the dropdown trigger button and, when open, its dynamically sized scrollable popup.
    pub fn show_ui<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> DropdownOutput<R> {
        let Self { id_salt, selected_text, width, height, max_popup_height, enabled, accessible_name } = self;
        ui.push_id(id_salt, |ui| show_dropdown_inner(ui, selected_text, width, height, max_popup_height, enabled, accessible_name, add_contents))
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
    let popup_id = egui::Popup::default_response_id(&resp);
    if !row_enabled {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
    let is_open = row_enabled && egui::Popup::is_id_open(ui.ctx(), popup_id);

    if ui.is_rect_visible(rect) {
        paint_dropdown_trigger(ui, &t, rect, &resp, is_open, row_enabled, galley, pad_x, icon_size, icon_gap);
    }

    let accessible = accessible_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| if full_text.trim().is_empty() { String::from("(None)") } else { full_text.clone() });
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, row_enabled, accessible.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(is_open));
    if ellipsized && !full_text.is_empty() {
        resp = resp.on_hover_text(full_text);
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
    galley: std::sync::Arc<egui::Galley>,
    pad_x: f32,
    icon_size: f32,
    icon_gap: f32,
) {
    paint_interactive_chrome(
        ui,
        rect,
        t,
        InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: if row_enabled { t.button_bg } else { t.panel_bg },
            base_border: Some(if row_enabled { t.button_border } else { t.divider }),
            hovered: resp.hovered(),
            selected: is_open,
            pressed: resp.is_pointer_button_down_on(),
            enabled: row_enabled,
        },
    );
    let active_tint = resp.hovered() || is_open || resp.is_pointer_button_down_on();
    let text_color = if !row_enabled {
        t.text_disabled
    } else if active_tint {
        t.text_strong
    } else {
        t.text_primary
    };
    let text_right = (rect.right() - pad_x - icon_size - icon_gap).max(rect.left() + pad_x + 4.0);
    let text_clip = Rect::from_min_max(pos2(rect.left() + pad_x, rect.top() + 1.0), pos2(text_right, rect.bottom() - 1.0));
    let text_pos = pos2(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5);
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
        .fill(t.surface_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(t.metrics.radius_md))
        .inner_margin(egui::Margin::same(4));

    let popup = egui::Popup::from_toggle_button_response(trigger_resp)
        .align(if open_above { egui::RectAlign::TOP_START } else { egui::RectAlign::BOTTOM_START })
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .frame(popup_frame);

    popup
        .show(|ui| {
            ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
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
            let _ = super::icon_button(ui, "search", "Search", false, 28.0);
            let _ = super::flat_button_fit(ui, "Analyze", 72.0);
            let _ = super::split_button_named(ui, "Export", "More formats", 96.0);
            let _ = super::primary_button_enabled(ui, "Run", true);
            let _ = super::secondary_button(ui, "Cancel");
            let _ = super::section_toggle(ui, "Details", true);
            super::divider(ui);
            let _ = super::dim_label(ui, "Label");
            let _ = super::take_previous_label(ui);
            super::label_row(ui, "Alpha", 64.0, |ui| {
                let _ = ui.button("0.05");
            });
            let _ = super::link_label(ui, "Options");
            let _ = super::tab_bar(ui, &["Data", "Options"], 0);
            let _ = super::orientation_button(ui, true, true, "Landscape");
            let _ = super::layout_button(ui, &[(0, 0), (1, 0)], true, "2x1");
            let _ = super::chevron_cell(ui, 24.0);
            let _ = super::dropdown("unit_dropdown", "Tukey HSD").width(140.0).show_ui(ui, |ui| {
                let _ = ui.selectable_label(true, "Tukey HSD");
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
                    let _ = ui.selectable_label(true, "Item A");
                    let _ = ui.selectable_label(false, "Item B");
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
}

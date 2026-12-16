//! Tier-2 toolbar band, split, and two-row labelled anchor button painters (`CB-654`).

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::egui_shell::icons::{
    ICON_TOOLBAR_ANCHOR_PT, ICON_TOOLBAR_HERO_PT, ICON_TOOLBAR_PT, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at,
};
use crate::egui_shell::ui_kit::{ButtonRole, TooltipSpec, paint_rect_snapped, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;

use super::Tier2ActionSpec;
use super::icons::paint_chevron_down;

/// Interactive width of the split-button dropdown half (`>= 24 pt` for WCAG 2.5.8 target size).
/// Visually, the main icon and chevron are pulled tight toward the shared seam so they read as one
/// compact control rather than a floating chevron.
pub(super) const SPLIT_CHEVRON_W_PT: f32 = 24.0;

const fn is_landmark_hero_ink(ink: ToolbarIconInk) -> bool {
    matches!(ink, ToolbarIconInk::Cyan | ToolbarIconInk::Purple | ToolbarIconInk::Blue)
}

fn is_destructive_toolbar_widget(widget_id: &str) -> bool {
    matches!(widget_id, "toolbar.sheet_delete" | "toolbar.table_clear" | "toolbar.info_remove_constant" | "toolbar.exclude")
}

/// Swap the shared ghost hover / toggled fills for the toolbar-band variants that keep every solid
/// group ink at `>= 3:1` (`Tokens::toolbar_hover_bg`, `Tokens::toolbar_active_bg`).
fn toolbar_ghost_bg(tokens: &Tokens, bg: Color32) -> Color32 {
    if bg == tokens.hover_bg {
        tokens.toolbar_hover_bg()
    } else if bg == tokens.active_bg {
        tokens.toolbar_active_bg()
    } else if bg == tokens.pressed_bg {
        tokens.toolbar_pressed_bg()
    } else {
        bg
    }
}

/// A toggled band button is a toggle button: fill plus a `1 pt` accent outline, matching every
/// other selected toggle and picker (`docs/design-language.md` "Toggle button").
fn toggle_outline(tokens: &Tokens, hovered: bool) -> Stroke {
    Stroke::new(tokens.metrics.stroke_thin_pt, if hovered { tokens.accent_hover } else { tokens.accent })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_band_item_button_sized(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    selected: bool,
    chevron: bool,
    has_dropdown_indicator: bool,
    size: Vec2,
    icon_pt: f32,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let (rect, mut resp) = ui.allocate_exact_size(size, if act.enabled { Sense::click() } else { Sense::hover() });
    if !act.enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    } else {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    // Toolbar band buttons never carry a resting primary background fill; backgrounds are reserved
    // strictly for active toggles (`selected`), hover, and press so heroes never look highlighted.
    let role = ButtonRole::Ghost;
    let hovered = act.enabled && resp.hovered();
    let pressed = act.enabled && resp.is_pointer_button_down_on();
    let (mut bg, mut stroke) = crate::egui_shell::ui_kit::role_colors(tokens, role, selected, act.enabled, hovered, pressed, None);
    bg = toolbar_ghost_bg(tokens, bg);
    if selected && act.enabled && stroke == Stroke::NONE {
        stroke = toggle_outline(tokens, hovered && !pressed);
    } else if pressed && stroke == Stroke::NONE {
        // V7.2: a 1 pt inset edge marks the press without darkening the fill past the band's
        // icon-ink contrast floor (`Tokens::toolbar_pressed_bg`).
        stroke = Stroke::new(m.stroke_thin_pt, tokens.border);
    }
    if act.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let fg = if !act.enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else if hovered {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    let effective_icon_pt =
        if !chevron && is_landmark_hero_ink(act.ink) && (icon_pt - ICON_TOOLBAR_PT).abs() < 0.5 { ICON_TOOLBAR_HERO_PT } else { icon_pt };
    let icon_center = if has_dropdown_indicator && !chevron { Pos2::new(rect.center().x - 3.0, rect.center().y) } else { rect.center() };
    let icon_rect = Rect::from_center_size(icon_center, Vec2::splat(effective_icon_pt));
    if chevron {
        let chev_center = Pos2::new(rect.center().x - 1.0, rect.center().y);
        paint_chevron_down(ui.painter(), chev_center, fg, 4.8);
    } else {
        let paint_ink = if (hovered || pressed) && is_destructive_toolbar_widget(&act.widget_id) { ToolbarIconInk::Red } else { act.ink };
        let palette = IconPalette::toolbar_solid(tokens, paint_ink, act.enabled, false);
        paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Toolbar, palette);
    }
    if has_dropdown_indicator && !chevron {
        let ind_col = if !act.enabled {
            tokens.text_disabled
        } else if hovered || selected {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        paint_chevron_down(ui.painter(), Pos2::new(rect.right() - 4.5, rect.center().y), ind_col, 4.5);
    }
    #[cfg(any(test, feature = "test-support"))]
    meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
        widget_id: act.widget_id.clone(),
        rect,
        icon: icon_rect,
        glyph: (!chevron).then_some((act.icon, act.ink)),
    });

    let ak_label = act.label.clone();
    let ak_enabled = act.enabled;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, ak_enabled, selected, ak_label.clone()));
    let resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: &act.label,
            shortcut: (!act.shortcut.is_empty()).then_some(act.shortcut.as_str()),
            summary: (!act.tooltip.is_empty()).then_some(act.tooltip.as_str()),
            disabled_reason: act.disabled_reason.as_deref(),
        },
    );

    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_ranked_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &act.widget_id,
                role: "button",
                label: &act.label,
                command_id: (!act.command_id.is_empty()).then_some(act.command_id.as_str()),
                value: Some(json!(selected)),
                enabled: act.enabled,
                disabled_reason: act.disabled_reason.as_deref(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
            act.rank,
        );
    }

    let clicked = act.enabled && resp.clicked();
    (resp, clicked)
}

pub(super) fn render_band_item_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    selected: bool,
    chevron: bool,
) -> (egui::Response, bool) {
    let cell = tokens.metrics.toolbar_cell_pt();
    render_band_item_button_sized(ui, tokens, meta, act, selected, chevron, false, Vec2::splat(cell), ICON_TOOLBAR_PT)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_split_band_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    trigger: &Tier2ActionSpec,
    selected: bool,
    trig_open: bool,
    main_size: Vec2,
    icon_pt: f32,
) -> (bool, Rect, bool) {
    let m = tokens.metrics;
    let total_size = Vec2::new(main_size.x + SPLIT_CHEVRON_W_PT, main_size.y);
    let (outer_rect, _) = ui.allocate_exact_size(total_size, Sense::hover());
    let left_rect = Rect::from_min_size(outer_rect.min, main_size);
    let right_rect = Rect::from_min_size(Pos2::new(left_rect.right(), outer_rect.top()), Vec2::new(SPLIT_CHEVRON_W_PT, main_size.y));

    let mut left_resp =
        ui.interact(left_rect, ui.make_persistent_id(("split_main", &act.widget_id)), if act.enabled { Sense::click() } else { Sense::hover() });
    let mut right_resp = ui.interact(
        right_rect,
        ui.make_persistent_id(("split_trig", &trigger.widget_id)),
        if trigger.enabled { Sense::click() } else { Sense::hover() },
    );
    left_resp = left_resp.on_hover_cursor(if act.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    right_resp = right_resp.on_hover_cursor(if trigger.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let left_hov = act.enabled && left_resp.hovered();
    let right_hov = trigger.enabled && right_resp.hovered();
    let left_press = act.enabled && left_resp.is_pointer_button_down_on();
    let right_press = trigger.enabled && right_resp.is_pointer_button_down_on();
    let any_hov = left_hov || right_hov;
    let any_focus = (act.enabled && left_resp.has_focus()) || (trigger.enabled && right_resp.has_focus());

    let role = ButtonRole::Ghost;
    let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);

    // Unified outer frame: quiet at rest, one bounded control on hover/open/focus.
    let (mut outer_bg, mut outer_stroke) = crate::egui_shell::ui_kit::role_colors(
        tokens,
        role,
        selected || trig_open,
        act.enabled || trigger.enabled,
        any_hov,
        left_press || right_press,
        None,
    );
    if any_hov && !selected && !trig_open {
        outer_bg = tokens.toolbar_hover_bg().linear_multiply(0.55);
        outer_stroke = Stroke::new(m.stroke_thin_pt, tokens.border);
    } else {
        outer_bg = toolbar_ghost_bg(tokens, outer_bg);
    }
    if selected && act.enabled && outer_stroke == Stroke::NONE {
        outer_stroke = toggle_outline(tokens, any_hov);
    }
    if any_focus {
        outer_stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    if outer_bg != Color32::TRANSPARENT || outer_stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), outer_rect, radius, outer_bg, outer_stroke, StrokeKind::Inside);
    }

    // Distinct half-highlight on the hovered or open segment.
    if left_hov || left_press {
        let half_r = CornerRadius { nw: radius.nw, sw: radius.sw, ne: 0, se: 0 };
        let bg = if left_press { tokens.toolbar_pressed_bg() } else { tokens.toolbar_hover_bg() };
        let stroke = if left_press { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
        paint_rect_snapped(ui.painter(), left_rect, half_r, bg, stroke, StrokeKind::Inside);
    } else if right_hov || right_press || trig_open {
        let half_r = CornerRadius { nw: 0, sw: 0, ne: radius.ne, se: radius.se };
        let bg = if right_press {
            tokens.toolbar_pressed_bg()
        } else if trig_open {
            tokens.toolbar_active_bg()
        } else {
            tokens.toolbar_hover_bg()
        };
        let stroke = if right_press { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
        paint_rect_snapped(ui.painter(), right_rect, half_r, bg, stroke, StrokeKind::Inside);
    }

    // Hover/open-only hairline divider between halves (V7.6).
    if any_hov || trig_open || any_focus {
        let inset = m.space_sm;
        crate::egui_shell::ui_kit::paint_vline_snapped(
            ui.painter(),
            left_rect.right(),
            outer_rect.top() + inset,
            outer_rect.bottom() - inset,
            Stroke::new(m.stroke_thin_pt, tokens.divider),
        );
    }

    let right_fg = if !trigger.enabled {
        tokens.text_disabled
    } else if trig_open {
        tokens.selected_accent_text()
    } else if right_hov {
        tokens.text_strong
    } else {
        tokens.text_muted
    };

    let effective_icon_pt = if is_landmark_hero_ink(act.ink) && (icon_pt - ICON_TOOLBAR_PT).abs() < 0.5 { ICON_TOOLBAR_HERO_PT } else { icon_pt };
    let icon_rect = Rect::from_center_size(Pos2::new(left_rect.center().x + 3.0, left_rect.center().y), Vec2::splat(effective_icon_pt));
    let palette = IconPalette::toolbar_solid(tokens, act.ink, act.enabled, false);
    paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Toolbar, palette);
    #[cfg(any(test, feature = "test-support"))]
    let chev_icon_rect = Rect::from_center_size(right_rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
    paint_chevron_down(ui.painter(), Pos2::new(left_rect.right() + 5.5, right_rect.center().y), right_fg, 4.8);

    #[cfg(any(test, feature = "test-support"))]
    {
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: act.widget_id.clone(),
            rect: left_rect,
            icon: icon_rect,
            glyph: Some((act.icon, act.ink)),
        });
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: trigger.widget_id.clone(),
            rect: right_rect,
            icon: chev_icon_rect,
            glyph: None,
        });
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Split { rect: outer_rect });
    }

    let main_ak = act.label.clone();
    let main_en = act.enabled;
    left_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, main_en, selected, main_ak.clone()));
    let trig_ak = trigger.label.clone();
    let trig_en = trigger.enabled;
    right_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, trig_en, trig_open, trig_ak.clone()));

    let left_resp = show_tooltip(
        &left_resp,
        tokens,
        TooltipSpec {
            title: &act.label,
            shortcut: (!act.shortcut.is_empty()).then_some(act.shortcut.as_str()),
            summary: (!act.tooltip.is_empty()).then_some(act.tooltip.as_str()),
            disabled_reason: act.disabled_reason.as_deref(),
        },
    );
    let right_resp = show_tooltip(
        &right_resp,
        tokens,
        TooltipSpec {
            title: &trigger.label,
            shortcut: (!trigger.shortcut.is_empty()).then_some(trigger.shortcut.as_str()),
            summary: (!trigger.tooltip.is_empty()).then_some(trigger.tooltip.as_str()),
            disabled_reason: trigger.disabled_reason.as_deref(),
        },
    );

    if left_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_ranked_response(
            ui,
            &left_resp,
            FrameInspectEntryInput {
                widget_id: &act.widget_id,
                role: "button",
                label: &act.label,
                command_id: (!act.command_id.is_empty()).then_some(act.command_id.as_str()),
                value: Some(json!(selected)),
                enabled: act.enabled,
                disabled_reason: act.disabled_reason.as_deref(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
            act.rank,
        );
    }
    if right_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_ranked_response(
            ui,
            &right_resp,
            FrameInspectEntryInput {
                widget_id: &trigger.widget_id,
                role: "button",
                label: &trigger.label,
                command_id: (!trigger.command_id.is_empty()).then_some(trigger.command_id.as_str()),
                value: Some(json!(trig_open)),
                enabled: trigger.enabled,
                disabled_reason: trigger.disabled_reason.as_deref(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
            trigger.rank,
        );
    }

    let alt_down = any_focus && trigger.enabled && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);
    let main_clicked = act.enabled && left_resp.clicked();
    let trig_activated = (trigger.enabled && right_resp.clicked()) || alt_down;
    (main_clicked, outer_rect, trig_activated)
}

/// Large two-row (`>= 60 × 76 pt`) labelled split anchor button (`Save`, `Paste`; `R31.7`, `V7.6`, `D17`).
///
/// The upper `48 pt` half centers a `32 pt` glyph and runs the default action; the lower `28 pt`
/// half shows `Label ▾` and opens the split dropdown (and both halves clear `min_toolbar_target_pt`).
/// Paint the centered anchor icon in `top_rect` and return its icon bounds (`CB-654`).
fn paint_anchor_icon(painter: &egui::Painter, tokens: &Tokens, top_rect: Rect, act: &Tier2ActionSpec, paint_ink: ToolbarIconInk) -> Rect {
    let icon_rect = Rect::from_center_size(top_rect.center(), Vec2::splat(ICON_TOOLBAR_ANCHOR_PT));
    let palette = IconPalette::toolbar_solid(tokens, paint_ink, act.enabled, false);
    paint_icon_with_palette_at(painter, icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Toolbar, palette);
    icon_rect
}

/// Wire AccessKit metadata, hover tooltip, and ranked frame-inspect registration for a toolbar
/// anchor or split-anchor control (`CB-654`).
fn wire_anchor_control_meta(
    ui: &egui::Ui,
    resp: egui::Response,
    rect: Rect,
    act: &Tier2ActionSpec,
    selected: bool,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> egui::Response {
    let ak_label = act.label.clone();
    let ak_enabled = act.enabled;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, ak_enabled, selected, ak_label.clone()));
    let resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: &act.label,
            shortcut: (!act.shortcut.is_empty()).then_some(act.shortcut.as_str()),
            summary: (!act.tooltip.is_empty()).then_some(act.tooltip.as_str()),
            disabled_reason: act.disabled_reason.as_deref(),
        },
    );
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_ranked_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &act.widget_id,
                role: "button",
                label: &act.label,
                command_id: (!act.command_id.is_empty()).then_some(act.command_id.as_str()),
                value: Some(json!(selected)),
                enabled: act.enabled,
                disabled_reason: act.disabled_reason.as_deref(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
            act.rank,
        );
    }
    resp
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_anchor_split_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    trigger: &Tier2ActionSpec,
    selected: bool,
    trig_open: bool,
    anchor_w: f32,
) -> (bool, Rect, bool) {
    let m = tokens.metrics;
    let anchor_h = m.toolbar_anchor_h_pt();
    let top_h = m.toolbar_anchor_icon_h_pt();
    let bot_h = anchor_h - top_h;
    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(anchor_w, anchor_h), Sense::hover());
    let top_rect = Rect::from_min_size(outer_rect.min, Vec2::new(anchor_w, top_h));
    let bot_rect = Rect::from_min_size(Pos2::new(outer_rect.left(), top_rect.bottom()), Vec2::new(anchor_w, bot_h));

    let mut top_resp = ui.interact(
        top_rect,
        ui.make_persistent_id(("anchor_split_main", &act.widget_id)),
        if act.enabled { Sense::click() } else { Sense::hover() },
    );
    let mut bot_resp = ui.interact(
        bot_rect,
        ui.make_persistent_id(("anchor_split_trig", &trigger.widget_id)),
        if trigger.enabled { Sense::click() } else { Sense::hover() },
    );
    top_resp = top_resp.on_hover_cursor(if act.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    bot_resp = bot_resp.on_hover_cursor(if trigger.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let top_hov = act.enabled && top_resp.hovered();
    let bot_hov = trigger.enabled && bot_resp.hovered();
    let top_press = act.enabled && top_resp.is_pointer_button_down_on();
    let bot_press = trigger.enabled && bot_resp.is_pointer_button_down_on();
    let any_hov = top_hov || bot_hov;
    let any_focus = (act.enabled && top_resp.has_focus()) || (trigger.enabled && bot_resp.has_focus());

    let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    let (mut outer_bg, mut outer_stroke) = crate::egui_shell::ui_kit::role_colors(
        tokens,
        ButtonRole::Ghost,
        selected || trig_open,
        act.enabled || trigger.enabled,
        any_hov,
        top_press || bot_press,
        None,
    );
    if any_hov && !selected && !trig_open {
        outer_bg = tokens.toolbar_hover_bg().linear_multiply(0.55);
        outer_stroke = Stroke::new(m.stroke_thin_pt, tokens.border);
    } else {
        outer_bg = toolbar_ghost_bg(tokens, outer_bg);
    }
    if selected && act.enabled && outer_stroke == Stroke::NONE {
        outer_stroke = toggle_outline(tokens, any_hov);
    }
    if any_focus {
        outer_stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    if outer_bg != Color32::TRANSPARENT || outer_stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), outer_rect, radius, outer_bg, outer_stroke, StrokeKind::Inside);
    }

    if top_hov || top_press {
        let half_r = CornerRadius { nw: radius.nw, ne: radius.ne, sw: 0, se: 0 };
        let bg = if top_press { tokens.toolbar_pressed_bg() } else { tokens.toolbar_hover_bg() };
        let stroke = if top_press { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
        paint_rect_snapped(ui.painter(), top_rect, half_r, bg, stroke, StrokeKind::Inside);
    } else if bot_hov || bot_press || trig_open {
        let half_r = CornerRadius { nw: 0, ne: 0, sw: radius.sw, se: radius.se };
        let bg = if bot_press {
            tokens.toolbar_pressed_bg()
        } else if trig_open {
            tokens.toolbar_active_bg()
        } else {
            tokens.toolbar_hover_bg()
        };
        let stroke = if bot_press { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
        paint_rect_snapped(ui.painter(), bot_rect, half_r, bg, stroke, StrokeKind::Inside);
    }

    if any_hov || trig_open || any_focus {
        let inset = m.space_xs;
        crate::egui_shell::ui_kit::paint_hline_snapped(
            ui.painter(),
            outer_rect.left() + inset,
            outer_rect.right() - inset,
            top_rect.bottom(),
            Stroke::new(m.stroke_thin_pt, tokens.divider),
        );
    }

    let icon_rect = paint_anchor_icon(ui.painter(), tokens, top_rect, act, act.ink);

    let label_fg = if !trigger.enabled {
        tokens.text_disabled
    } else if trig_open {
        tokens.selected_accent_text()
    } else if bot_hov || top_hov {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let chev_fg = if !trigger.enabled {
        tokens.text_disabled
    } else if trig_open {
        tokens.selected_accent_text()
    } else if bot_hov {
        tokens.text_strong
    } else {
        tokens.text_muted
    };
    let galley = ui.painter().layout_no_wrap(act.label.clone(), FontId::proportional(m.font_ui_small_pt), label_fg);
    let chev_gap = m.space_xs;
    let chev_size = 4.5_f32;
    let content_w = galley.size().x + chev_gap + chev_size;
    let start_x = bot_rect.center().x - content_w * 0.5;
    let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), bot_rect, &galley);
    let text_w = galley.size().x;
    ui.painter().with_clip_rect(bot_rect).galley(Pos2::new(start_x, text_y), galley, label_fg);
    let chev_center = Pos2::new(start_x + text_w + chev_gap + chev_size * 0.5, bot_rect.center().y + 0.5);
    paint_chevron_down(ui.painter(), chev_center, chev_fg, chev_size);

    #[cfg(any(test, feature = "test-support"))]
    {
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: act.widget_id.clone(),
            rect: top_rect,
            icon: icon_rect,
            glyph: Some((act.icon, act.ink)),
        });
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: trigger.widget_id.clone(),
            rect: bot_rect,
            icon: Rect::from_center_size(bot_rect.center(), Vec2::splat(ICON_TOOLBAR_PT)),
            glyph: None,
        });
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Split { rect: outer_rect });
    }
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = icon_rect;

    let top_resp = wire_anchor_control_meta(ui, top_resp, top_rect, act, selected, tokens, meta);
    let bot_resp = wire_anchor_control_meta(ui, bot_resp, bot_rect, trigger, trig_open, tokens, meta);

    let alt_down = any_focus && trigger.enabled && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);
    let main_clicked = act.enabled && top_resp.clicked();
    let trig_activated = (trigger.enabled && bot_resp.clicked()) || alt_down;
    (main_clicked, outer_rect, trig_activated)
}

/// Large two-row (`>= 60 × 76 pt`) labelled anchor button (`Analyze`; `R31.7`, `V8.1`, `D17`).
pub(super) fn render_anchor_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    selected: bool,
    anchor_w: f32,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let anchor_h = m.toolbar_anchor_h_pt();
    let top_h = m.toolbar_anchor_icon_h_pt();
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(anchor_w, anchor_h), if act.enabled { Sense::click() } else { Sense::hover() });
    resp = resp.on_hover_cursor(if act.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let hovered = act.enabled && resp.hovered();
    let pressed = act.enabled && resp.is_pointer_button_down_on();
    let (mut bg, mut stroke) = crate::egui_shell::ui_kit::role_colors(tokens, ButtonRole::Ghost, selected, act.enabled, hovered, pressed, None);
    bg = toolbar_ghost_bg(tokens, bg);
    if pressed && stroke == Stroke::NONE {
        // V7.2: a 1 pt inset edge marks the press without darkening the fill past the band's
        // icon-ink contrast floor (`Tokens::toolbar_pressed_bg`).
        stroke = Stroke::new(m.stroke_thin_pt, tokens.border);
    }
    if act.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let top_rect = Rect::from_min_size(rect.min, Vec2::new(anchor_w, top_h));
    let bot_rect = Rect::from_min_size(Pos2::new(rect.left(), top_rect.bottom()), Vec2::new(anchor_w, anchor_h - top_h));
    let paint_ink = if (hovered || pressed) && is_destructive_toolbar_widget(&act.widget_id) { ToolbarIconInk::Red } else { act.ink };
    let icon_rect = paint_anchor_icon(ui.painter(), tokens, top_rect, act, paint_ink);

    let label_fg = if !act.enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else if hovered {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let galley = ui.painter().layout_no_wrap(act.label.clone(), FontId::proportional(m.font_ui_small_pt), label_fg);
    let text_x = bot_rect.center().x - galley.size().x * 0.5;
    let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), bot_rect, &galley);
    ui.painter().with_clip_rect(bot_rect).galley(Pos2::new(text_x, text_y), galley, label_fg);

    #[cfg(any(test, feature = "test-support"))]
    meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
        widget_id: act.widget_id.clone(),
        rect,
        icon: icon_rect,
        glyph: Some((act.icon, act.ink)),
    });
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = icon_rect;

    let resp = wire_anchor_control_meta(ui, resp, rect, act, selected, tokens, meta);
    let clicked = act.enabled && resp.clicked();
    (resp, clicked)
}

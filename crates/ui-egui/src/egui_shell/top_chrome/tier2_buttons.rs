//! Tier-2 Uniform 2×N Swiss Grid toolbar band and paired split button painters (`V4.8`, `V7.6`, `V8.1`, `R36.3`).

use curvebook_doc::SheetId;
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::egui_shell::icons::{ICON_TOOLBAR_PT, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at};
use crate::egui_shell::ui_kit::{ButtonRole, TooltipSpec, paint_rect_snapped, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;

use super::Tier2ActionSpec;
use super::icons::{paint_chevron_down, paint_corner_pip};

#[derive(Clone, Debug)]
pub(super) struct DropdownOptionSpec {
    pub(super) widget_id: String,
    pub(super) label: String,
    pub(super) command_id: String,
    pub(super) variant: Option<String>,
    pub(super) params: Value,
    pub(super) is_engine: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<String>,
    pub(super) tooltip: String,
    pub(super) shortcut: String,
    pub(super) retarget_sheet_id: Option<SheetId>,
}

/// Visual dropdown indicator for a non-split Tier-2 toolbar cell (`docs/design-language.md` V7.6, D19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropdownIndicator {
    /// Direct single-click action or toggle without an attached menu.
    None,
    /// Pure menu/picker button inside the standard 2×N Swiss Grid: dead-centered `22 pt` glyph with
    /// a crisp bottom-right corner pip (`◢`) adding `0 pt` extra width (`V7.6`).
    CornerPip,
    /// Collapsed or compact whole-group dropdown picker retaining a visible `▾` chevron (`D19`).
    Chevron,
}

#[derive(Clone, Debug)]
pub(super) struct BandItemSpec {
    pub(super) action: Tier2ActionSpec,
    pub(super) dropdown_items: Vec<DropdownOptionSpec>,
    pub(super) split_trigger: Option<Tier2ActionSpec>,
    pub(super) opens_graph_type_gallery: bool,
    pub(super) opens_palette_gallery: bool,
    pub(super) opens_split_menu: bool,
}

impl BandItemSpec {
    pub(super) fn flat(action: Tier2ActionSpec) -> Self {
        Self {
            action,
            dropdown_items: Vec::new(),
            split_trigger: None,
            opens_graph_type_gallery: false,
            opens_palette_gallery: false,
            opens_split_menu: false,
        }
    }

    pub(super) const fn with_active_fill(mut self, active_fill: bool) -> Self {
        self.action.active_fill = active_fill;
        self
    }

    pub(super) fn has_dropdown_indicator(&self) -> bool {
        let normal_dropdown = self.split_trigger.is_none() && !self.dropdown_items.is_empty();
        normal_dropdown || self.opens_graph_type_gallery || self.opens_palette_gallery || self.opens_split_menu
    }

    pub(super) fn with_dropdown(mut self, items: Vec<DropdownOptionSpec>) -> Self {
        self.dropdown_items = items;
        self
    }

    pub(super) fn split_with(mut self, trigger: BandItemSpec) -> Self {
        self.dropdown_items = trigger.dropdown_items;
        self.split_trigger = Some(trigger.action);
        self
    }
}

pub(super) fn band_item_to_dropdown_opt(item: &BandItemSpec) -> DropdownOptionSpec {
    DropdownOptionSpec {
        widget_id: item.action.widget_id.clone(),
        label: item.action.label.clone(),
        command_id: item.action.command_id.clone(),
        variant: None,
        params: item.action.params.clone(),
        is_engine: item.action.is_engine,
        enabled: item.action.enabled,
        disabled_reason: item.action.disabled_reason.clone(),
        tooltip: item.action.tooltip.clone(),
        shortcut: item.action.shortcut.clone(),
        retarget_sheet_id: item.action.retarget_sheet_id.clone(),
    }
}

/// Primary icon half width of a Mode 2 paired split toolbar cell (`28 × 36 pt`; `V7.6`, `R36.3`).
pub(super) const SPLIT_MAIN_W_PT: f32 = 28.0;

/// Compact chevron half width of a Mode 2 paired split toolbar cell (`16 × 36 pt`; `V7.6`, `R36.3`).
///
/// The split chevron is nudged tightly (`~2 pt` optical gap) against the `22 pt` icon with a
/// hover-only hairline divider between halves; WCAG 2.2 SC 2.5.8 **Equivalent** is satisfied by
/// right-clicking the `28 × 36 pt` primary half, pressing `Alt+Down`, or using the Tier-1 menu bar
/// / `Ctrl+K` command palette.
pub(super) const SPLIT_CHEVRON_W_PT: f32 = 16.0;

/// Combined width of a Mode 2 paired split column (`44 × 36 pt`; `V7.6`, `R36.3`).
pub(super) const SPLIT_TOTAL_W_PT: f32 = SPLIT_MAIN_W_PT + SPLIT_CHEVRON_W_PT;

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

pub(super) struct BandButtonLayout {
    pub(super) selected: bool,
    pub(super) chevron: bool,
    pub(super) indicator: DropdownIndicator,
    pub(super) size: Vec2,
    pub(super) icon_pt: f32,
}

pub(super) fn render_band_item_button_sized(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    layout: BandButtonLayout,
) -> (egui::Response, bool) {
    let BandButtonLayout { selected, chevron, indicator, size, icon_pt } = layout;
    let m = tokens.metrics;
    let (rect, mut resp) = ui.allocate_exact_size(size, if act.enabled { Sense::click() } else { Sense::hover() });
    resp = resp.on_hover_cursor(if act.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    // Toolbar band buttons never carry a resting primary background fill; backgrounds are reserved
    // strictly for active toggles (`selected`), hover, and press so heroes never look highlighted.
    let hovered = act.enabled && resp.hovered();
    let pressed = act.enabled && resp.is_pointer_button_down_on();
    let (mut bg, mut stroke) = crate::egui_shell::ui_kit::role_colors(
        tokens,
        ButtonRole::Ghost,
        selected,
        act.enabled,
        hovered,
        pressed,
        crate::egui_shell::ui_kit::ButtonBorder::None,
    );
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

    // Single uniform icon size across the entire Tier-2 band (`V8.1`); pure corner-pip dropdowns
    // keep the glyph dead-centered with `0 pt` extra width (`V7.6`).
    let icon_center =
        if !chevron && indicator == DropdownIndicator::Chevron { Pos2::new(rect.center().x - 3.0, rect.center().y) } else { rect.center() };
    let icon_rect = Rect::from_center_size(icon_center, Vec2::splat(icon_pt));
    if chevron {
        let chev_center = Pos2::new(rect.center().x - 1.0, rect.center().y);
        paint_chevron_down(ui.painter(), chev_center, fg, 4.8);
    } else {
        let paint_ink = if (hovered || pressed) && is_destructive_toolbar_widget(&act.widget_id) { ToolbarIconInk::Red } else { act.ink };
        let palette = IconPalette::toolbar_solid(tokens, paint_ink, act.enabled, false);
        let weight = if selected && act.icon.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
        paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, weight, palette);
    }
    if !chevron {
        let ind_col = if !act.enabled {
            tokens.text_disabled
        } else if hovered || selected {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        match indicator {
            DropdownIndicator::None => {}
            DropdownIndicator::CornerPip => paint_corner_pip(ui.painter(), rect, ind_col),
            DropdownIndicator::Chevron => paint_chevron_down(ui.painter(), Pos2::new(rect.right() - 4.5, rect.center().y), ind_col, 4.5),
        }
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
    render_band_item_button_sized(
        ui,
        tokens,
        meta,
        act,
        BandButtonLayout { selected, chevron, indicator: DropdownIndicator::None, size: Vec2::splat(cell), icon_pt: ICON_TOOLBAR_PT },
    )
}

pub(super) struct SplitBandButtonSpec<'a> {
    pub(super) act: &'a Tier2ActionSpec,
    pub(super) trigger: &'a Tier2ActionSpec,
    pub(super) selected: bool,
    pub(super) trig_open: bool,
    pub(super) cell_h: f32,
    pub(super) icon_pt: f32,
}

pub(super) fn render_split_band_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: SplitBandButtonSpec<'_>,
) -> (bool, Rect, bool) {
    let SplitBandButtonSpec { act, trigger, selected, trig_open, cell_h, icon_pt } = spec;
    let m = tokens.metrics;
    let total_size = Vec2::new(SPLIT_TOTAL_W_PT, cell_h);
    let (outer_rect, _) = ui.allocate_exact_size(total_size, Sense::hover());
    let left_rect = Rect::from_min_size(outer_rect.min, Vec2::new(SPLIT_MAIN_W_PT, cell_h));
    let right_rect = Rect::from_min_size(Pos2::new(left_rect.right(), outer_rect.top()), Vec2::new(SPLIT_CHEVRON_W_PT, cell_h));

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

    let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);

    // Unified outer frame: quiet at rest, one bounded control on hover/open/focus.
    let (mut outer_bg, mut outer_stroke) = crate::egui_shell::ui_kit::role_colors(
        tokens,
        ButtonRole::Ghost,
        selected || trig_open,
        act.enabled || trigger.enabled,
        any_hov,
        left_press || right_press,
        crate::egui_shell::ui_kit::ButtonBorder::None,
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

    // Tight Mode 2 paired geometry: single uniform `22 pt` glyph nudged right toward the seam,
    // chevron nudged tightly (`~2 pt` optical gap) against the icon with balanced outer margins.
    let icon_center = Pos2::new(left_rect.right() - icon_pt * 0.5 - 1.0, left_rect.center().y);
    let icon_rect = Rect::from_center_size(icon_center, Vec2::splat(icon_pt));
    let paint_ink = if (left_hov || left_press) && is_destructive_toolbar_widget(&act.widget_id) { ToolbarIconInk::Red } else { act.ink };
    let palette = IconPalette::toolbar_solid(tokens, paint_ink, act.enabled, false);
    let weight = if (selected || trig_open) && act.icon.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
    paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, weight, palette);
    #[cfg(any(test, feature = "test-support"))]
    let chev_icon_rect = Rect::from_center_size(right_rect.center(), Vec2::splat(icon_pt));
    paint_chevron_down(ui.painter(), Pos2::new(left_rect.right() + 5.0, right_rect.center().y), right_fg, 4.8);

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
    // WCAG 2.2 SC 2.5.8 Equivalent: secondary-clicking the `28 × 36 pt` primary half also opens
    // the split dropdown alongside clicking the `16 × 36 pt` chevron or pressing `Alt+Down`.
    let trig_activated = (trigger.enabled && (right_resp.clicked() || left_resp.secondary_clicked())) || alt_down;
    (main_clicked, outer_rect, trig_activated)
}

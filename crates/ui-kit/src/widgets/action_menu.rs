//! Canonical content-measured action, overflow, and context menu popup (`R20.16`).

use curvebook_math::SafeClamp;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Color32, Context, CornerRadius, FontId, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2, WidgetInfo};
use serde_json::{Value, json};

use super::{TooltipMode, elided_galley, show_resolved_tooltip, slot_visible_in_clip};
use crate::z_layer::ZLayer;
use crate::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, Tokens};

// ============================================================================
// Canonical Content-Measured Action / Overflow / Context Menu Primitive (R20.16)
// ============================================================================

/// Placement strategy for [`action_menu_popup`].
#[derive(Debug, Clone, Copy)]
pub enum ActionMenuAnchor {
    /// Trigger-button anchored dropdown or overflow menu: opens below by default, flips above
    /// `anchor.top() - 4.0` when space below is insufficient, and right-aligns to `anchor.right()`
    /// when `anchor.center().x > viewport.center().x`.
    Trigger(Rect),
    /// Trigger-button anchored menu preferring upward placement above `anchor.top() - 4.0`
    /// (e.g. bottom status footer popups), flipping below only when room above is insufficient.
    TriggerAbove(Rect),
    /// Pointer-anchored context menu clamped cleanly inside `viewport_rect.shrink(4.0)`.
    Pointer(Pos2),
}

/// Optional leading check indicator rendered in an [`action_menu_popup`] row.
#[derive(Debug, Clone, Copy)]
pub enum ActionMenuIcon {
    /// Checkmark drawn when `true` (always reserves the leading icon column for alignment).
    Check(bool),
}

/// Single interactive (or disabled) item inside [`action_menu_popup`].
pub struct ActionMenuItem<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub role: &'a str,
    pub a11y_role: Role,
    pub command_id: Option<&'a str>,
    pub value: Option<Value>,
    pub shortcut: Option<&'a str>,
    pub icon: Option<ActionMenuIcon>,
    pub selected: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub text_color_override: Option<Color32>,
}

impl<'a> ActionMenuItem<'a> {
    /// Construct a standard `"menuitem"` (`Role::MenuItem`) entry.
    #[must_use]
    pub const fn menu_item(widget_id: &'a str, label: &'a str) -> Self {
        Self {
            widget_id,
            label,
            role: "menuitem",
            a11y_role: Role::MenuItem,
            command_id: None,
            value: None,
            shortcut: None,
            icon: None,
            selected: false,
            enabled: true,
            disabled_reason: None,
            tooltip: None,
            text_color_override: None,
        }
    }

    /// Construct a `"button"` (`Role::Button`) popup action entry (e.g. Split preset / Toolbar overflow).
    #[must_use]
    pub const fn button_item(widget_id: &'a str, label: &'a str) -> Self {
        Self {
            widget_id,
            label,
            role: "button",
            a11y_role: Role::Button,
            command_id: None,
            value: None,
            shortcut: None,
            icon: None,
            selected: false,
            enabled: true,
            disabled_reason: None,
            tooltip: None,
            text_color_override: None,
        }
    }

    #[must_use]
    pub const fn command_id(mut self, command_id: Option<&'a str>) -> Self {
        self.command_id = command_id;
        self
    }

    #[must_use]
    pub fn value(mut self, value: Option<Value>) -> Self {
        self.value = value;
        self
    }

    #[must_use]
    pub const fn shortcut(mut self, shortcut: Option<&'a str>) -> Self {
        self.shortcut = shortcut;
        self
    }

    #[must_use]
    pub const fn icon(mut self, icon: Option<ActionMenuIcon>) -> Self {
        self.icon = icon;
        self
    }

    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn disabled_reason(mut self, disabled_reason: Option<&'a str>) -> Self {
        self.disabled_reason = disabled_reason;
        self
    }

    #[must_use]
    pub const fn tooltip(mut self, tooltip: Option<&'a str>) -> Self {
        self.tooltip = tooltip;
        self
    }

    #[must_use]
    pub const fn text_color(mut self, color: Option<Color32>) -> Self {
        self.text_color_override = color;
        self
    }
}

/// Single interactive color-tag swatch button inside an [`ActionMenuEntry::SwatchRow`].
pub struct ActionMenuSwatch<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub command_id: Option<&'a str>,
    pub value: Option<Value>,
    /// `Some(color)` paints a filled circular colour swatch; `None` paints a clear-tag swatch.
    pub color: Option<Color32>,
    pub selected: bool,
    pub enabled: bool,
}

/// Entry rendered inside [`action_menu_popup`].
pub enum ActionMenuEntry<'a> {
    Item(ActionMenuItem<'a>),
    Header(&'a str),
    SwatchRow(&'a [ActionMenuSwatch<'a>]),
    Separator,
}

/// Configuration for [`action_menu_popup`].
pub struct ActionMenuSpec<'a> {
    pub area_id: egui::Id,
    pub widget_id: &'a str,
    pub label: &'a str,
    pub anchor: ActionMenuAnchor,
    pub z_layer: ZLayer,
    pub min_w: f32,
    pub max_w: f32,
    pub max_height: Option<f32>,
    pub allow_outside_dismiss: bool,
}

impl<'a> ActionMenuSpec<'a> {
    /// Construct a trigger-anchored `ZLayer::DropdownMenu` specification with canonical sizing bounds.
    #[must_use]
    pub const fn dropdown(area_id: egui::Id, widget_id: &'a str, label: &'a str, anchor: ActionMenuAnchor) -> Self {
        Self {
            area_id,
            widget_id,
            label,
            anchor,
            z_layer: ZLayer::DropdownMenu,
            min_w: 76.0,
            max_w: f32::INFINITY,
            max_height: None,
            allow_outside_dismiss: true,
        }
    }

    /// Construct a pointer-anchored `ZLayer::ContextMenu` specification with canonical sizing bounds.
    #[must_use]
    pub const fn context(area_id: egui::Id, widget_id: &'a str, label: &'a str, pointer: Pos2) -> Self {
        Self {
            area_id,
            widget_id,
            label,
            anchor: ActionMenuAnchor::Pointer(pointer),
            z_layer: ZLayer::ContextMenu,
            min_w: 76.0,
            max_w: f32::INFINITY,
            max_height: None,
            allow_outside_dismiss: true,
        }
    }

    #[must_use]
    pub const fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self
    }

    #[must_use]
    pub const fn allow_outside_dismiss(mut self, allow: bool) -> Self {
        self.allow_outside_dismiss = allow;
        self
    }
}

/// Rendered result of [`action_menu_popup`].
#[derive(Debug, Clone, Copy)]
pub struct ActionMenuOutput {
    /// Index into `entries` for the enabled [`ActionMenuEntry::Item`] clicked this frame, if any.
    pub clicked_entry: Option<usize>,
    /// `(entry_index, swatch_index)` for an enabled [`ActionMenuEntry::SwatchRow`] swatch clicked this frame, if any.
    pub clicked_swatch: Option<(usize, usize)>,
    /// `true` when `Escape` or an outside pointer click dismissed the popup this frame.
    pub dismissed: bool,
    /// Outer rectangle of the rendered popup `Area`.
    #[cfg(test)]
    pub popup_rect: Rect,
}

const SWATCH_MAX_COLS: usize = 4;

const fn swatch_grid_dims(count: usize) -> (usize, usize) {
    if count == 0 {
        return (1, 1);
    }
    let cols = if count < SWATCH_MAX_COLS { count } else { SWATCH_MAX_COLS };
    let rows = count.div_ceil(cols);
    (cols, rows)
}

#[derive(Debug, Clone, Copy)]
struct ActionMenuLayout {
    pos: Pos2,
    outer_w: f32,
    popup_h: f32,
    content_w: f32,
    row_w: f32,
    max_inner_h: f32,
    needs_scroll: bool,
    icon_col_w: f32,
    row_h: f32,
    header_h: f32,
    sep_h: f32,
    spacing_y: f32,
    font_size: f32,
    margin_i8: i8,
}

fn measure_action_menu_content(ctx: &Context, tokens: &Tokens, entries: &[ActionMenuEntry<'_>], font_size: f32) -> (f32, f32, f32) {
    let m = tokens.metrics;
    let label_font = FontId::proportional(font_size);
    let small_font = FontId::proportional(m.font_ui_small_pt);
    let row_pad_x = m.space_md * 2.0;
    let has_icon = entries.iter().any(|e| matches!(e, ActionMenuEntry::Item(it) if it.icon.is_some()));
    let icon_col_w = if has_icon { m.space_xl + m.space_xs } else { 0.0 };
    let shortcut_gap = m.space_xl;
    let row_h = m.min_hit_target_pt;
    let header_h = m.space_xl + m.space_xxs;
    let sep_h = m.space_sm + m.stroke_thin_pt;
    let spacing_y = m.space_xxs;

    let max_row_w = ctx.fonts_mut(|fonts| {
        let mut max_w = 0.0_f32;
        for entry in entries {
            let row_w = match entry {
                ActionMenuEntry::Item(it) => {
                    let lw = fonts.layout_no_wrap(it.label.to_owned(), label_font.clone(), tokens.text_primary).size().x.ceil();
                    let row_sc = it
                        .shortcut
                        .filter(|sc| !sc.is_empty())
                        .map_or(0.0, |sc| shortcut_gap + fonts.layout_no_wrap(sc.to_owned(), small_font.clone(), tokens.text_muted).size().x.ceil());
                    row_pad_x + icon_col_w + lw + m.space_xxs + row_sc
                }
                ActionMenuEntry::Header(hdr) => {
                    let hw = fonts.layout_no_wrap((*hdr).to_owned(), small_font.clone(), tokens.text_muted).size().x.ceil();
                    row_pad_x + hw + m.space_xxs
                }
                ActionMenuEntry::SwatchRow(swatches) => {
                    let (cols, _) = swatch_grid_dims(swatches.len());
                    row_pad_x + (cols as f32) * m.min_hit_target_pt.max(24.0)
                }
                ActionMenuEntry::Separator => 0.0,
            };
            max_w = max_w.max(row_w);
        }
        max_w
    });

    let mut inner_h = 0.0_f32;
    for (idx, entry) in entries.iter().enumerate() {
        if idx > 0 {
            inner_h += spacing_y;
        }
        inner_h += match entry {
            ActionMenuEntry::Item(_) => row_h,
            ActionMenuEntry::SwatchRow(swatches) => (swatch_grid_dims(swatches.len()).1 as f32) * row_h,
            ActionMenuEntry::Header(_) => header_h,
            ActionMenuEntry::Separator => sep_h,
        };
    }
    (max_row_w, inner_h.max(row_h), icon_col_w)
}

fn solve_action_menu_layout(ctx: &Context, tokens: &Tokens, spec: &ActionMenuSpec<'_>, entries: &[ActionMenuEntry<'_>]) -> ActionMenuLayout {
    let m = tokens.metrics;
    let font_size = (m.font_ui_small_pt + 0.5).max(12.0);
    #[allow(clippy::cast_possible_truncation)]
    let margin_i8 = m.space_sm.round() as i8;
    let frame_pad = (f32::from(margin_i8) + m.stroke_thin_pt) * 2.0;
    let row_h = m.min_hit_target_pt;
    let header_h = m.space_xl + m.space_xxs;
    let sep_h = m.space_sm + m.stroke_thin_pt;
    let spacing_y = m.space_xxs;
    let gap_y = m.space_xs;

    let (max_row_w, natural_inner_h, icon_col_w) = measure_action_menu_content(ctx, tokens, entries, font_size);
    let viewport = ctx.content_rect();
    let safe = match spec.anchor {
        ActionMenuAnchor::Pointer(_) => {
            let bottom_reserve = if viewport.height() > 200.0 { m.status_bar_height() + m.space_xs } else { m.space_xs };
            Rect::from_min_max(
                Pos2::new(viewport.left() + m.space_xs, viewport.top() + m.space_xs),
                Pos2::new(viewport.right() - m.space_sm, viewport.bottom() - bottom_reserve),
            )
        }
        ActionMenuAnchor::Trigger(_) | ActionMenuAnchor::TriggerAbove(_) => viewport.shrink(m.space_xs),
    };

    let min_outer_h = row_h + frame_pad;
    let viewport_max_outer_h = (viewport.height() - m.space_xl).max(min_outer_h);
    let base_max_outer_h = spec.max_height.map_or(viewport_max_outer_h, |mh| mh.min(viewport_max_outer_h)).max(min_outer_h);
    let natural_outer_h = (natural_inner_h + frame_pad).ceil();

    let (place_above, effective_max_outer_h) = match spec.anchor {
        ActionMenuAnchor::Trigger(anchor) => {
            let space_below = (safe.bottom() - (anchor.bottom() + gap_y)).max(0.0);
            let space_above = ((anchor.top() - gap_y) - safe.top()).max(0.0);
            let above = natural_outer_h > space_below && space_above > space_below;
            let side = if above { space_above } else { space_below };
            let cap = if side >= min_outer_h { base_max_outer_h.min(side) } else { base_max_outer_h };
            (above, cap)
        }
        ActionMenuAnchor::TriggerAbove(anchor) => {
            let space_above = ((anchor.top() - gap_y) - safe.top()).max(0.0);
            let space_below = (safe.bottom() - (anchor.bottom() + gap_y)).max(0.0);
            let above = !(natural_outer_h > space_above && space_below > space_above);
            let side = if above { space_above } else { space_below };
            let cap = if side >= min_outer_h { base_max_outer_h.min(side) } else { base_max_outer_h };
            (above, cap)
        }
        ActionMenuAnchor::Pointer(_) => (false, base_max_outer_h),
    };

    let max_inner_h = (effective_max_outer_h - frame_pad).floor().max(row_h);
    let needs_scroll = natural_inner_h > max_inner_h + 0.5;
    let scroll_reserve = if needs_scroll { m.scrollbar_width_pt + m.space_sm } else { 0.0 };

    let viewport_max_outer_w = (viewport.width() - m.space_xl).max(64.0);
    let max_outer_w = viewport_max_outer_w.min(spec.max_w).max(64.0);
    let min_outer_w = spec.min_w.min(max_outer_w);
    let outer_w = (max_row_w + scroll_reserve + frame_pad).ceil().clamp_or_lo(min_outer_w, max_outer_w);
    let content_w = (outer_w - frame_pad).max(48.0);
    let row_w = if needs_scroll { (content_w - scroll_reserve).max(48.0) } else { content_w };
    let popup_h = (if needs_scroll { max_inner_h } else { natural_inner_h } + frame_pad).ceil();

    let max_x = (safe.right() - outer_w).max(safe.left());
    let max_y = (safe.bottom() - popup_h).max(safe.top());
    let (x, y) = match spec.anchor {
        ActionMenuAnchor::Trigger(anchor) | ActionMenuAnchor::TriggerAbove(anchor) => {
            let raw_x = if anchor.center().x > viewport.center().x { anchor.right() - outer_w } else { anchor.left() };
            let raw_y = if place_above { anchor.top() - gap_y - popup_h } else { anchor.bottom() + gap_y };
            (raw_x.clamp_or_lo(safe.left(), max_x), raw_y.clamp_or_lo(safe.top(), max_y))
        }
        ActionMenuAnchor::Pointer(pt) => (pt.x.clamp_or_lo(safe.left(), max_x), pt.y.clamp_or_lo(safe.top(), max_y)),
    };

    ActionMenuLayout {
        pos: Pos2::new(x.round(), y.round()),
        outer_w,
        popup_h,
        content_w,
        row_w,
        max_inner_h,
        needs_scroll,
        icon_col_w,
        row_h,
        header_h,
        sep_h,
        spacing_y,
        font_size,
        margin_i8,
    }
}

fn paint_action_menu_icon(ui: &Ui, rect: Rect, icon: ActionMenuIcon, color: Color32) {
    match icon {
        ActionMenuIcon::Check(true) => {
            crate::icons::paint_icon_at(
                ui.painter(),
                rect.center(),
                crate::icons::ICON_TEXT_PT,
                crate::icons::IconId::Check,
                crate::icons::IconWeight::Regular,
                color,
            );
        }
        ActionMenuIcon::Check(false) => {}
    }
}

fn render_action_menu_item_row(
    ui: &mut Ui,
    tokens: &Tokens,
    layout: &ActionMenuLayout,
    z_layer: ZLayer,
    item: &ActionMenuItem<'_>,
    meta: &mut Option<&mut FrameInspectMeta>,
) -> bool {
    let m = tokens.metrics;
    let row_size = Vec2::new(layout.row_w, layout.row_h);
    if layout.needs_scroll && !slot_visible_in_clip(ui, None, row_size) {
        ui.allocate_space(row_size);
        return false;
    }

    let sense = if item.enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(row_size, sense);
    if !item.enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    }

    super::paint_interactive_chrome(
        ui,
        rect,
        tokens,
        super::InteractiveChromeSpec {
            radius: CornerRadius::same(m.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected: item.selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled: item.enabled,
        },
    );

    let fg = if !item.enabled {
        tokens.text_disabled
    } else if let Some(ov) = item.text_color_override {
        ov
    } else if item.selected || resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    if layout.icon_col_w > 0.0
        && let Some(icon) = item.icon
    {
        let icon_side = m.space_xl;
        let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + m.space_md, rect.center().y - icon_side * 0.5), Vec2::new(icon_side, icon_side));
        paint_action_menu_icon(ui, icon_rect, icon, fg);
    }

    let row_sc_col = if let Some(sc) = item.shortcut
        && !sc.is_empty()
    {
        let sc_color = if item.enabled { tokens.text_muted } else { tokens.text_disabled };
        let sc_galley = ui.painter().layout_no_wrap(sc.to_owned(), FontId::proportional(m.font_ui_small_pt), sc_color);
        let sc_w = sc_galley.size().x;
        let sc_pos = Pos2::new(rect.right() - m.space_md - sc_w, super::centered_singleline_text_y(ui.painter(), rect, &sc_galley));
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(sc_pos, sc_galley, sc_color);
        m.space_xl + sc_w.ceil()
    } else {
        0.0
    };

    let text_left = rect.left() + m.space_md + layout.icon_col_w;
    let text_right = (rect.right() - m.space_md - row_sc_col).max(text_left + m.space_xl);
    let text_max_w = (text_right - text_left).max(m.space_xl);
    let (galley, ellipsized) = elided_galley(ui.painter(), item.label, FontId::proportional(layout.font_size), fg, text_max_w, true);
    let text_clip = Rect::from_min_max(Pos2::new(text_left - 1.0, rect.top()), Pos2::new(text_right + 1.0, rect.bottom())).intersect(ui.clip_rect());
    ui.painter().with_clip_rect(text_clip).galley(Pos2::new(text_left, super::centered_singleline_text_y(ui.painter(), rect, &galley)), galley, fg);

    let ak_label = item.label.to_owned();
    let ak_role = item.a11y_role;
    let ak_enabled = item.enabled;
    resp.widget_info(move || WidgetInfo::labeled(ak_role, ak_enabled, ak_label.clone()));
    if !item.enabled
        && let Some(reason) = item.disabled_reason
    {
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(reason.to_owned()));
    }

    resp = show_resolved_tooltip(ui, tokens, resp, item.enabled, item.disabled_reason, ellipsized, item.label, item.tooltip, TooltipMode::Standard);

    if let Some(meta_ref) = meta.as_deref_mut() {
        let vis = if meta_ref.viewport_rect.is_positive() {
            resp.interact_rect.intersect(ui.clip_rect()).intersect(meta_ref.viewport_rect)
        } else {
            resp.interact_rect.intersect(ui.clip_rect())
        };
        if vis.width() >= 1.0 && vis.height() >= 1.0 {
            meta_ref.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: item.widget_id,
                    role: item.role,
                    label: item.label,
                    command_id: item.command_id,
                    value: item.value.clone(),
                    enabled: item.enabled,
                    disabled_reason: (!item.enabled).then_some(item.disabled_reason).flatten(),
                    z_layer,
                    ellipsized,
                    full_label: ellipsized.then_some(item.label),
                },
            );
        }
    }

    item.enabled && resp.clicked()
}

fn render_action_menu_swatch_row(
    ui: &mut Ui,
    tokens: &Tokens,
    layout: &ActionMenuLayout,
    z_layer: ZLayer,
    swatches: &[ActionMenuSwatch<'_>],
    meta: &mut Option<&mut FrameInspectMeta>,
) -> Option<usize> {
    let m = tokens.metrics;
    let (cols, rows) = swatch_grid_dims(swatches.len());
    let row_size = Vec2::new(layout.row_w, (rows as f32) * layout.row_h);
    if layout.needs_scroll && !slot_visible_in_clip(ui, None, row_size) {
        ui.allocate_space(row_size);
        return None;
    }
    let (row_rect, _) = ui.allocate_exact_size(row_size, Sense::hover());
    let mut clicked_idx = None;
    let cell_w = layout.row_w / (cols as f32);
    for (sidx, sw) in swatches.iter().enumerate() {
        let col = sidx % cols;
        let row = sidx / cols;
        let btn_rect = Rect::from_min_size(
            Pos2::new(row_rect.left() + (col as f32) * cell_w, row_rect.top() + (row as f32) * layout.row_h),
            Vec2::new(cell_w, layout.row_h),
        );
        let sense = if sw.enabled { Sense::click() } else { Sense::hover() };
        let mut resp = ui.interact(btn_rect, ui.scope_id().with(("swatch", sw.widget_id, sidx)), sense);
        super::paint_interactive_chrome(
            ui,
            btn_rect.shrink(1.0),
            tokens,
            super::InteractiveChromeSpec {
                radius: CornerRadius::same(m.radius_sm),
                base_bg: Color32::TRANSPARENT,
                base_border: None,
                hovered: resp.hovered(),
                selected: sw.selected,
                pressed: resp.is_pointer_button_down_on(),
                enabled: sw.enabled,
            },
        );
        let painter = ui.painter().with_clip_rect(row_rect.intersect(ui.clip_rect()));
        let center = btn_rect.center();
        let radius = 7.0_f32;
        if sw.selected || resp.hovered() {
            let ring_col = if sw.selected { tokens.accent } else { tokens.border };
            painter.circle_stroke(center, radius + 2.0, Stroke::new(1.5, ring_col));
        }
        if let Some(col) = sw.color {
            painter.circle_filled(center, radius, col);
            painter.circle_stroke(center, radius, Stroke::new(m.stroke_thin_pt, tokens.border));
        } else {
            painter.circle_filled(center, radius, tokens.surface_card);
            painter.circle_stroke(center, radius, Stroke::new(m.stroke_thin_pt, tokens.border));
            let d = 3.2_f32;
            painter.line_segment([Pos2::new(center.x - d, center.y - d), Pos2::new(center.x + d, center.y + d)], Stroke::new(1.2, tokens.text_muted));
            painter.line_segment([Pos2::new(center.x + d, center.y - d), Pos2::new(center.x - d, center.y + d)], Stroke::new(1.2, tokens.text_muted));
        }
        let ak_label = sw.label.to_owned();
        let ak_enabled = sw.enabled;
        resp.widget_info(move || WidgetInfo::labeled(Role::MenuItem, ak_enabled, ak_label.clone()));
        resp = show_resolved_tooltip(ui, tokens, resp, sw.enabled, None, false, sw.label, Some(sw.label), TooltipMode::Standard);
        if let Some(meta_ref) = meta.as_deref_mut() {
            let vis = if meta_ref.viewport_rect.is_positive() {
                resp.interact_rect.intersect(ui.clip_rect()).intersect(meta_ref.viewport_rect)
            } else {
                resp.interact_rect.intersect(ui.clip_rect())
            };
            if vis.width() >= 1.0 && vis.height() >= 1.0 {
                meta_ref.record_response(
                    ui,
                    &resp,
                    FrameInspectEntryInput {
                        widget_id: sw.widget_id,
                        role: "menuitem",
                        label: sw.label,
                        command_id: sw.command_id,
                        value: sw.value.clone(),
                        enabled: sw.enabled,
                        disabled_reason: None,
                        z_layer,
                        ellipsized: false,
                        full_label: None,
                    },
                );
            }
        }
        if sw.enabled && resp.clicked() {
            clicked_idx = Some(sidx);
        }
    }
    clicked_idx
}

fn render_action_menu_entries(
    ui: &mut Ui,
    tokens: &Tokens,
    layout: &ActionMenuLayout,
    z_layer: ZLayer,
    entries: &[ActionMenuEntry<'_>],
    meta: &mut Option<&mut FrameInspectMeta>,
) -> (Option<usize>, Option<(usize, usize)>) {
    let m = tokens.metrics;
    let mut clicked = None;
    let mut clicked_swatch = None;
    for (idx, entry) in entries.iter().enumerate() {
        match entry {
            ActionMenuEntry::Item(item) => {
                if render_action_menu_item_row(ui, tokens, layout, z_layer, item, meta) {
                    clicked = Some(idx);
                }
            }
            ActionMenuEntry::SwatchRow(swatches) => {
                if let Some(sidx) = render_action_menu_swatch_row(ui, tokens, layout, z_layer, swatches, meta) {
                    clicked_swatch = Some((idx, sidx));
                }
            }
            ActionMenuEntry::Header(title) => {
                let sz = Vec2::new(layout.row_w, layout.header_h);
                if layout.needs_scroll && !slot_visible_in_clip(ui, None, sz) {
                    ui.allocate_space(sz);
                } else {
                    let (rect, _) = ui.allocate_exact_size(sz, Sense::hover());
                    let text_left = rect.left() + m.space_md + layout.icon_col_w;
                    let text_max_w = (rect.right() - m.space_md - text_left).max(m.space_xl);
                    let hdr_font = FontId::proportional((m.font_ui_small_pt - 1.0).max(10.0));
                    let (galley, _) = elided_galley(ui.painter(), title, hdr_font, tokens.text_muted, text_max_w, true);
                    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(
                        Pos2::new(text_left, super::centered_singleline_text_y(ui.painter(), rect, &galley)),
                        galley,
                        tokens.text_muted,
                    );
                }
            }
            ActionMenuEntry::Separator => {
                let sz = Vec2::new(layout.row_w, layout.sep_h);
                if layout.needs_scroll && !slot_visible_in_clip(ui, None, sz) {
                    ui.allocate_space(sz);
                } else {
                    let (rect, _) = ui.allocate_exact_size(sz, Sense::hover());
                    let y = rect.center().y;
                    super::paint_hline_snapped(
                        ui.painter(),
                        rect.left() + m.space_xs,
                        rect.right() - m.space_xs,
                        y,
                        Stroke::new(m.stroke_thin_pt, tokens.divider),
                    );
                }
            }
        }
    }
    (clicked, clicked_swatch)
}

/// Canonical content-measured action, overflow, and context menu popup (`R20.16`).
///
/// Measures every visible item label plus optional icon and right-aligned shortcut columns with
/// `layout_no_wrap` before painting, clamps width once to `[min_w, (viewport_w - 16.0).min(max_w)]`,
/// sets `ui.set_width(content_w)` explicitly for Frame-1-to-Frame-2 stability, right-aligns triggers
/// on the right half of the viewport, flips above `anchor.top() - 4.0` when needed, clamps within
/// `viewport_rect.shrink(4.0)`, scrolls vertically only when taller than `(viewport_h - 16.0)`,
/// handles `Escape` and outside clicks uniformly, and always registers a `role: "menu"` container
/// node in [`FrameInspectMeta`] on `ZLayer::DropdownMenu` or `ZLayer::ContextMenu`.
pub fn action_menu_popup(
    ctx: &Context,
    tokens: &Tokens,
    mut meta: Option<&mut FrameInspectMeta>,
    spec: ActionMenuSpec<'_>,
    entries: &[ActionMenuEntry<'_>],
) -> ActionMenuOutput {
    let m = tokens.metrics;
    super::capture_popover_opener(ctx, spec.area_id, None);
    let layout = solve_action_menu_layout(ctx, tokens, &spec, entries);
    let mut clicked_entry = None;
    let mut clicked_swatch = None;

    let area = egui::Area::new(spec.area_id)
        .fixed_pos(layout.pos)
        .default_size(Vec2::new(layout.outer_w, layout.popup_h))
        .fade_in(false)
        .order(egui::Order::Foreground)
        .show(ctx, |area_ui| {
            super::show_float_frame(area_ui, tokens, egui::Margin::same(layout.margin_i8), CornerRadius::same(m.radius_lg), |ui| {
                ui.set_width(layout.content_w);
                ui.set_max_width(layout.content_w);
                ui.spacing_mut().item_spacing.y = layout.spacing_y;
                if layout.needs_scroll {
                    super::apply_platform_scroll_style(ui, tokens);
                    egui::ScrollArea::vertical()
                        .id_salt(spec.area_id.with("scroll"))
                        .max_height(layout.max_inner_h)
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                        .show(ui, |scroll_ui| {
                            scroll_ui.set_width(layout.row_w);
                            scroll_ui.set_max_width(layout.row_w);
                            scroll_ui.spacing_mut().item_spacing.y = layout.spacing_y;
                            let (hit_entry, hit_swatch) = render_action_menu_entries(scroll_ui, tokens, &layout, spec.z_layer, entries, &mut meta);
                            clicked_entry = hit_entry;
                            clicked_swatch = hit_swatch;
                        });
                } else {
                    let (hit_entry, hit_swatch) = render_action_menu_entries(ui, tokens, &layout, spec.z_layer, entries, &mut meta);
                    clicked_entry = hit_entry;
                    clicked_swatch = hit_swatch;
                }
            });
        });

    let popup_rect = area.response.rect;
    let menu_a11y_label = spec.label.to_owned();
    area.response.widget_info(move || WidgetInfo::labeled(Role::Menu, true, menu_a11y_label.clone()));

    if let Some(meta_ref) = meta {
        let clipped_rect = if meta_ref.viewport_rect.is_positive() { meta_ref.viewport_rect.intersect(popup_rect) } else { popup_rect };
        if clipped_rect.is_positive() {
            let value = match spec.anchor {
                ActionMenuAnchor::Trigger(a) | ActionMenuAnchor::TriggerAbove(a) => {
                    Some(json!({ "open": true, "anchor_rect": [a.min.x, a.min.y, a.max.x, a.max.y] }))
                }
                ActionMenuAnchor::Pointer(_) => Some(json!({ "open": true })),
            };
            meta_ref.record(FrameInspectNodeMeta {
                egui_id: area.response.id,
                accesskit_id: area.response.id.accesskit_id(),
                widget_id: spec.widget_id.to_owned(),
                role: String::from("menu"),
                label: spec.label.to_owned(),
                command_id: None,
                value,
                enabled: true,
                disabled_reason: None,
                unclipped_rect: popup_rect,
                clipped_rect,
                z_layer: spec.z_layer,
                ellipsized: false,
                full_label: None,
                action_rank: None,
            });
        }
    }

    let esc_pressed = crate::widgets::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape);
    let outside_clicked = spec.allow_outside_dismiss
        && match spec.anchor {
            ActionMenuAnchor::Trigger(anchor) | ActionMenuAnchor::TriggerAbove(anchor) => ctx.input(|i| {
                i.pointer.any_released()
                    && i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
                    && i.pointer.press_origin().is_none_or(|o| !popup_rect.contains(o) && !anchor.contains(o))
            }),
            ActionMenuAnchor::Pointer(_) => ctx.input(|i| {
                i.pointer.primary_clicked() && i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()).is_some_and(|p| !popup_rect.contains(p))
            }),
        };

    let dismissed = esc_pressed || outside_clicked;
    if clicked_entry.is_some() || clicked_swatch.is_some() {
        super::clear_popover_opener(ctx, spec.area_id);
    } else if dismissed {
        let _ = super::restore_popover_opener(ctx, spec.area_id);
    }

    ActionMenuOutput {
        clicked_entry,
        clicked_swatch,
        dismissed,
        #[cfg(test)]
        popup_rect,
    }
}

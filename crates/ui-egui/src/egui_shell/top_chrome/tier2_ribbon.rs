//! Tier-2 captioned-group toolbar layout, overflow folding, and slot/button painting.

use curvebook_doc::SheetId;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::egui_shell::icons::{
    ICON_TOOLBAR_ANCHOR_PT, ICON_TOOLBAR_HERO_PT, ICON_TOOLBAR_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at,
};
use crate::egui_shell::top_bar_fit::{
    CaptionedGroupId, CaptionedGroupSpec, CaptionedToolbarFitInput, GroupDisplayMode, fit_captioned_toolbar_groups,
};
use crate::egui_shell::ui_kit::{ButtonRole, TooltipSpec, paint_rect_snapped, show_tooltip};
use crate::egui_shell::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::{command_tooltip, format_shortcut_for_platform};
use crate::tr;

use super::dropdowns::emit_tier2_action_intent;
use super::icons::{
    BrandHomeGridAction, paint_band_divider, paint_chevron_down, paint_toolbar_divider, render_brand_home_button, render_brand_home_grid_column,
};
use super::right_group::{UnifiedRightGroupSpec, render_unified_right_group};
use super::tier2_groups::collect_captioned_groups;
use super::{ActiveDropdownState, Tier1Anchors, Tier1BarInput, Tier2ActionSpec, Tier2OverflowState, TopChromeEguiState, modal_reason};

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

/// Interactive width of the split-button dropdown half (`>= 24 pt` for WCAG 2.5.8 target size).
/// Visually, the main icon and chevron are pulled tight toward the shared seam so they read as one
/// compact control rather than a floating chevron.
const SPLIT_CHEVRON_W_PT: f32 = 24.0;

const fn is_landmark_hero_ink(ink: ToolbarIconInk) -> bool {
    matches!(ink, ToolbarIconInk::Cyan | ToolbarIconInk::Purple | ToolbarIconInk::Blue)
}

fn is_destructive_toolbar_widget(widget_id: &str) -> bool {
    matches!(widget_id, "toolbar.sheet_delete" | "toolbar.table_clear" | "toolbar.info_remove_constant" | "toolbar.exclude")
}

/// 3-tone landmark ink assignment for the captioned toolbar band (`docs/design-language.md` §2, §8):
/// ~80% neutral ground with `Cyan` (Create), `Purple` (Analysis), and `Blue` (Export) landmarks.
pub(super) fn landmark_ink_for_widget(widget_id: &str) -> ToolbarIconInk {
    match widget_id {
        "toolbar.new" | "toolbar.info_add_constant" => ToolbarIconInk::Cyan,
        "toolbar.analyze" | "toolbar.interpret" => ToolbarIconInk::Purple,
        "toolbar.export_figure" | "toolbar.export" => ToolbarIconInk::Blue,
        "toolbar.text_color" => ToolbarIconInk::Red,
        _ => ToolbarIconInk::Neutral,
    }
}

/// Swap the shared ghost hover / toggled fills for the toolbar-band variants that keep every solid
/// group ink at `>= 3:1` (`Tokens::toolbar_hover_bg`, `Tokens::toolbar_active_bg`).
fn toolbar_ghost_bg(tokens: &Tokens, bg: Color32) -> Color32 {
    if bg == tokens.hover_bg {
        tokens.toolbar_hover_bg()
    } else if bg == tokens.active_bg {
        tokens.toolbar_active_bg()
    } else {
        bg
    }
}

#[derive(Clone, Debug)]
pub(super) struct CaptionedGroupDef {
    pub(super) id: CaptionedGroupId,
    pub(super) widget_id: &'static str,
    pub(super) caption: String,
    pub(super) icon: IconId,
    /// Optional `60 × 76 pt` two-row labelled anchor button rendered on the leading side of the
    /// group (`Save` in `File`, `Paste` in `Clipboard`, `Analyze` in `Analysis`; `R31.7`, `D17`).
    pub(super) anchor: Option<BandItemSpec>,
    pub(super) rows: [Vec<BandItemSpec>; 2],
    /// Compact two-row icon-only fallback used when `GroupDisplayMode::IconOnly` drops the anchor
    /// label before collapsing whole groups (`R31.7`).
    pub(super) icon_only_rows: [Vec<BandItemSpec>; 2],
}

impl CaptionedGroupDef {
    pub(super) fn grid(id: CaptionedGroupId, widget_id: &'static str, caption: String, icon: IconId, rows: [Vec<BandItemSpec>; 2]) -> Self {
        Self { id, widget_id, caption, icon, anchor: None, rows, icon_only_rows: [Vec::new(), Vec::new()] }
    }

    pub(super) fn with_anchor(mut self, anchor: BandItemSpec, icon_only_rows: [Vec<BandItemSpec>; 2]) -> Self {
        self.anchor = Some(anchor);
        self.icon_only_rows = icon_only_rows;
        self
    }

    fn effective_icon_only_rows(&self) -> &[Vec<BandItemSpec>; 2] {
        if self.icon_only_rows.iter().any(|r| !r.is_empty()) { &self.icon_only_rows } else { &self.rows }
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

pub(super) fn collect_group_dropdown_options(group: &CaptionedGroupDef) -> Vec<DropdownOptionSpec> {
    let mut out = Vec::new();
    for item in group.anchor.iter().chain(group.rows.iter().flatten()) {
        if item.dropdown_items.is_empty() || item.split_trigger.is_some() {
            out.push(band_item_to_dropdown_opt(item));
        }
        out.extend(item.dropdown_items.iter().cloned());
    }
    out
}

fn measure_anchor_button_width(painter: &egui::Painter, tokens: &Tokens, item: &BandItemSpec) -> f32 {
    let m = tokens.metrics;
    let label_w = painter.layout_no_wrap(item.action.label.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_primary).size().x.ceil();
    let chevron_w = if item.split_trigger.is_some() { m.space_md + m.space_xxs } else { 0.0 };
    m.toolbar_anchor_w_pt().max(label_w + chevron_w + m.space_xs * 2.0)
}

fn band_item_width(item: &BandItemSpec, cell: f32) -> f32 {
    if item.split_trigger.is_some() { cell + SPLIT_CHEVRON_W_PT } else { cell }
}

fn band_row_width(items: &[BandItemSpec], cell: f32, gap: f32) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let sum: f32 = items.iter().map(|it| band_item_width(it, cell)).sum();
    sum + gap * items.len().saturating_sub(1) as f32
}

fn measure_captioned_group(painter: &egui::Painter, tokens: &Tokens, group: &CaptionedGroupDef) -> CaptionedGroupSpec {
    let m = tokens.metrics;
    let cell = m.toolbar_cell_pt();
    let caption_w =
        painter.layout_no_wrap(group.caption.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x.ceil() + m.space_xs * 2.0;
    let side_rows_w = group.rows.iter().fold(0.0_f32, |w, row| w.max(band_row_width(row, cell, m.space_xs)));
    let full_body_w = if let Some(anchor) = &group.anchor {
        let anchor_w = measure_anchor_button_width(painter, tokens, anchor);
        if side_rows_w > 0.0 { anchor_w + m.space_xs + side_rows_w } else { anchor_w }
    } else {
        side_rows_w
    };
    let full_w = caption_w.max(full_body_w);
    let icon_rows_w = group.effective_icon_only_rows().iter().fold(0.0_f32, |w, row| w.max(band_row_width(row, cell, m.space_xs)));
    let icon_only_w = caption_w.max(icon_rows_w);
    let primary_only_w = if group.id == CaptionedGroupId::Analysis { full_w } else { icon_only_w };
    CaptionedGroupSpec {
        id: group.id,
        full_labelled_w_pt: full_w,
        icon_only_w_pt: icon_only_w,
        primary_only_w_pt: primary_only_w,
        collapsed_dropdown_w_pt: cell.max(caption_w),
        compact_dropdown_w_pt: cell,
        compact_icon_dropdown_w_pt: cell,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_band_item_button_sized(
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

fn render_band_item_button(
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

fn render_group_caption_row(ui: &mut egui::Ui, tokens: &Tokens, group: &CaptionedGroupDef, width: f32, _meta: &mut FrameInspectMeta) {
    let m = tokens.metrics;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, m.toolbar_caption_pt()), Sense::hover());
    paint_toolbar_caption(ui, tokens, &group.caption, rect);
    #[cfg(any(test, feature = "test-support"))]
    _meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Caption { group_id: group.widget_id, rect });
}

pub(super) fn paint_toolbar_caption(ui: &egui::Ui, tokens: &Tokens, caption: &str, rect: Rect) {
    let galley = ui.painter().layout_no_wrap(caption.to_owned(), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    let pos = Pos2::new(rect.center().x - galley.size().x * 0.5, crate::egui_shell::ui_kit::centered_singleline_text_y(rect, &galley));
    ui.painter().with_clip_rect(rect).galley(pos, galley, tokens.text_muted);
}

fn toggle_band_dropdown(clicked: bool, widget_id: &str, state: &mut TopChromeEguiState) -> bool {
    let open = state.open_dropdown_id.as_deref() == Some(widget_id);
    if !clicked {
        return open;
    }
    state.close_all_popups();
    if !open {
        state.open_dropdown_id = Some(widget_id.to_owned());
    }
    !open
}

#[allow(clippy::too_many_arguments)]
fn render_split_band_button(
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
    if any_focus {
        outer_stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    if outer_bg != Color32::TRANSPARENT || outer_stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), outer_rect, radius, outer_bg, outer_stroke, StrokeKind::Inside);
    }

    // Distinct half-highlight on the hovered or open segment.
    if left_hov || left_press {
        let half_r = CornerRadius { nw: radius.nw, sw: radius.sw, ne: 0, se: 0 };
        let bg = if left_press { tokens.toolbar_active_bg() } else { tokens.toolbar_hover_bg() };
        paint_rect_snapped(ui.painter(), left_rect, half_r, bg, Stroke::NONE, StrokeKind::Inside);
    } else if right_hov || right_press || trig_open {
        let half_r = CornerRadius { nw: 0, sw: 0, ne: radius.ne, se: radius.se };
        let bg = if right_press || trig_open { tokens.toolbar_active_bg() } else { tokens.toolbar_hover_bg() };
        paint_rect_snapped(ui.painter(), right_rect, half_r, bg, Stroke::NONE, StrokeKind::Inside);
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

    let alt_down = any_focus && trigger.enabled && ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown));
    let main_clicked = act.enabled && left_resp.clicked();
    let trig_activated = (trigger.enabled && right_resp.clicked()) || alt_down;
    (main_clicked, outer_rect, trig_activated)
}

/// Large two-row (`>= 60 × 76 pt`) labelled split anchor button (`Save`, `Paste`; `R31.7`, `V7.6`, `D17`).
///
/// The upper `48 pt` half centers a `32 pt` glyph and runs the default action; the lower `28 pt`
/// half shows `Label ▾` and opens the split dropdown (and both halves clear `min_toolbar_target_pt`).
#[allow(clippy::too_many_arguments)]
fn render_anchor_split_button(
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
    if any_focus {
        outer_stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    if outer_bg != Color32::TRANSPARENT || outer_stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), outer_rect, radius, outer_bg, outer_stroke, StrokeKind::Inside);
    }

    if top_hov || top_press {
        let half_r = CornerRadius { nw: radius.nw, ne: radius.ne, sw: 0, se: 0 };
        let bg = if top_press { tokens.toolbar_active_bg() } else { tokens.toolbar_hover_bg() };
        paint_rect_snapped(ui.painter(), top_rect, half_r, bg, Stroke::NONE, StrokeKind::Inside);
    } else if bot_hov || bot_press || trig_open {
        let half_r = CornerRadius { nw: 0, ne: 0, sw: radius.sw, se: radius.se };
        let bg = if bot_press || trig_open { tokens.toolbar_active_bg() } else { tokens.toolbar_hover_bg() };
        paint_rect_snapped(ui.painter(), bot_rect, half_r, bg, Stroke::NONE, StrokeKind::Inside);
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

    let icon_rect = Rect::from_center_size(top_rect.center(), Vec2::splat(ICON_TOOLBAR_ANCHOR_PT));
    let palette = IconPalette::toolbar_solid(tokens, act.ink, act.enabled, false);
    paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Toolbar, palette);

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
    let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(bot_rect, &galley);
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

    let main_ak = act.label.clone();
    let main_en = act.enabled;
    top_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, main_en, selected, main_ak.clone()));
    let trig_ak = trigger.label.clone();
    let trig_en = trigger.enabled;
    bot_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, trig_en, trig_open, trig_ak.clone()));

    let top_resp = show_tooltip(
        &top_resp,
        tokens,
        TooltipSpec {
            title: &act.label,
            shortcut: (!act.shortcut.is_empty()).then_some(act.shortcut.as_str()),
            summary: (!act.tooltip.is_empty()).then_some(act.tooltip.as_str()),
            disabled_reason: act.disabled_reason.as_deref(),
        },
    );
    let bot_resp = show_tooltip(
        &bot_resp,
        tokens,
        TooltipSpec {
            title: &trigger.label,
            shortcut: (!trigger.shortcut.is_empty()).then_some(trigger.shortcut.as_str()),
            summary: (!trigger.tooltip.is_empty()).then_some(trigger.tooltip.as_str()),
            disabled_reason: trigger.disabled_reason.as_deref(),
        },
    );

    if top_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_ranked_response(
            ui,
            &top_resp,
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
    if bot_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_ranked_response(
            ui,
            &bot_resp,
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

    let alt_down = any_focus && trigger.enabled && ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown));
    let main_clicked = act.enabled && top_resp.clicked();
    let trig_activated = (trigger.enabled && bot_resp.clicked()) || alt_down;
    (main_clicked, outer_rect, trig_activated)
}

/// Large two-row (`>= 60 × 76 pt`) labelled anchor button (`Analyze`; `R31.7`, `V8.1`, `D17`).
#[allow(clippy::too_many_arguments)]
fn render_anchor_button(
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
    if act.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let top_rect = Rect::from_min_size(rect.min, Vec2::new(anchor_w, top_h));
    let bot_rect = Rect::from_min_size(Pos2::new(rect.left(), top_rect.bottom()), Vec2::new(anchor_w, anchor_h - top_h));
    let icon_rect = Rect::from_center_size(top_rect.center(), Vec2::splat(ICON_TOOLBAR_ANCHOR_PT));
    let paint_ink = if (hovered || pressed) && is_destructive_toolbar_widget(&act.widget_id) { ToolbarIconInk::Red } else { act.ink };
    let palette = IconPalette::toolbar_solid(tokens, paint_ink, act.enabled, false);
    paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Toolbar, palette);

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
    let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(bot_rect, &galley);
    ui.painter().with_clip_rect(bot_rect).galley(Pos2::new(text_x, text_y), galley, label_fg);

    #[cfg(any(test, feature = "test-support"))]
    meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
        widget_id: act.widget_id.clone(),
        rect,
        icon: icon_rect,
        glyph: Some((act.icon, act.ink)),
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

#[allow(clippy::too_many_arguments)]
fn render_anchor_slot(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    item: &BandItemSpec,
    anchor_w: f32,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    active_dropdown: &mut Option<ActiveDropdownState>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let act = &item.action;
    if let Some(trigger) = &item.split_trigger {
        let trig_open = state.open_dropdown_id.as_deref() == Some(trigger.widget_id.as_str());
        let (clicked, outer_rect, opt_activated) = render_anchor_split_button(ui, tokens, meta, act, trigger, act.active_fill, trig_open, anchor_w);
        if clicked {
            state.close_all_popups();
            emit_tier2_action_intent(act, intents);
        }
        if toggle_band_dropdown(opt_activated, &trigger.widget_id, state) {
            anchors.dropdown_trigger = Some(outer_rect);
            *active_dropdown =
                Some(ActiveDropdownState { id: trigger.widget_id.clone(), title: trigger.label.clone(), items: item.dropdown_items.clone() });
        }
        return;
    }

    let (_, clicked) = render_anchor_button(ui, tokens, meta, act, act.active_fill, anchor_w);
    if clicked {
        state.close_all_popups();
        emit_tier2_action_intent(act, intents);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_band_slot(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    item: &BandItemSpec,
    size: Vec2,
    icon_pt: f32,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    active_dropdown: &mut Option<ActiveDropdownState>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let act = &item.action;
    let normal_dropdown = item.split_trigger.is_none() && !item.dropdown_items.is_empty();
    let has_indicator = normal_dropdown || item.opens_graph_type_gallery || item.opens_palette_gallery || item.opens_split_menu;
    let selected = if item.opens_palette_gallery {
        state.palette_gallery_open
    } else if item.opens_graph_type_gallery {
        state.graph_type_gallery_open
    } else if item.opens_split_menu {
        act.active_fill || state.split_menu_open
    } else {
        act.active_fill || (normal_dropdown && state.open_dropdown_id.as_deref() == Some(act.widget_id.as_str()))
    };

    if let Some(trigger) = &item.split_trigger {
        let trig_open = state.open_dropdown_id.as_deref() == Some(trigger.widget_id.as_str());
        let (clicked, outer_rect, opt_activated) = render_split_band_button(ui, tokens, meta, act, trigger, selected, trig_open, size, icon_pt);
        if clicked {
            state.close_all_popups();
            emit_tier2_action_intent(act, intents);
        }
        if toggle_band_dropdown(opt_activated, &trigger.widget_id, state) {
            anchors.dropdown_trigger = Some(outer_rect);
            *active_dropdown =
                Some(ActiveDropdownState { id: trigger.widget_id.clone(), title: trigger.label.clone(), items: item.dropdown_items.clone() });
        }
        return;
    }

    let (resp, clicked) = render_band_item_button_sized(ui, tokens, meta, act, selected, false, has_indicator, size, icon_pt);
    let alt_down = resp.has_focus() && act.enabled && ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown));

    if item.opens_split_menu {
        anchors.split = Some(resp.rect);
        if clicked || alt_down {
            let next = !state.split_menu_open;
            state.close_all_popups();
            state.split_menu_open = next;
        }
        return;
    }

    if item.opens_palette_gallery || item.opens_graph_type_gallery {
        let open = if item.opens_palette_gallery {
            anchors.palette_gallery = Some(resp.rect);
            state.palette_gallery_open
        } else {
            anchors.graph_type_gallery = Some(resp.rect);
            state.graph_type_gallery_open
        };
        if clicked || alt_down {
            state.close_all_popups();
            state.palette_gallery_open = !open && item.opens_palette_gallery;
            state.graph_type_gallery_open = !open && item.opens_graph_type_gallery;
        }
        return;
    }

    if clicked && !normal_dropdown {
        state.close_all_popups();
        emit_tier2_action_intent(act, intents);
    }

    if normal_dropdown && toggle_band_dropdown(clicked || alt_down, &act.widget_id, state) {
        anchors.dropdown_trigger = Some(resp.rect);
        *active_dropdown = Some(ActiveDropdownState { id: act.widget_id.clone(), title: act.label.clone(), items: item.dropdown_items.clone() });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_captioned_group_box(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    group: &CaptionedGroupDef,
    measured: &CaptionedGroupSpec,
    mode: GroupDisplayMode,
    enabled: bool,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    active_dropdown: &mut Option<ActiveDropdownState>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let m = tokens.metrics;
    let cell = m.toolbar_cell_pt();
    let full_h = m.toolbar_caption_pt() + (cell + m.space_xs) * 2.0;
    if matches!(mode, GroupDisplayMode::CompactDropdown | GroupDisplayMode::CompactIconDropdown | GroupDisplayMode::CollapsedDropdown) {
        let act = Tier2ActionSpec {
            widget_id: group.widget_id.to_owned(),
            icon: group.icon,
            ink: group.id.ink(),
            active_fill: false,
            label: group.caption.clone(),
            shortcut: String::new(),
            tooltip: String::new(),
            command_id: String::new(),
            params: Value::Null,
            is_engine: false,
            enabled,
            disabled_reason: modal_reason(enabled).map(str::to_owned),
            rank: ActionRank::Secondary,
            retarget_sheet_id: None,
        };
        let open = state.open_dropdown_id.as_deref() == Some(group.widget_id);
        let mut render_picker = |ui: &mut egui::Ui, meta: &mut FrameInspectMeta| {
            let (response, clicked) = render_band_item_button(ui, tokens, meta, &act, open, false);
            if toggle_band_dropdown(clicked, group.widget_id, state) {
                anchors.dropdown_trigger = Some(response.rect);
                *active_dropdown = Some(ActiveDropdownState {
                    id: group.widget_id.to_owned(),
                    title: group.caption.clone(),
                    items: collect_group_dropdown_options(group),
                });
            }
        };
        if mode == GroupDisplayMode::CollapsedDropdown {
            let width = measured.collapsed_dropdown_w_pt;
            ui.allocate_ui_with_layout(Vec2::new(width, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                render_group_caption_row(ui, tokens, group, width, meta);
                render_picker(ui, meta);
            });
        } else {
            render_picker(ui, meta);
        }
        return;
    }
    if matches!(mode, GroupDisplayMode::FullLabelled | GroupDisplayMode::IconOnly | GroupDisplayMode::PrimaryLabelOnly) {
        let use_anchor = group.anchor.is_some()
            && (mode == GroupDisplayMode::FullLabelled || (mode == GroupDisplayMode::PrimaryLabelOnly && group.id == CaptionedGroupId::Analysis));
        let body_h = m.toolbar_anchor_h_pt();
        if use_anchor && let Some(anchor_item) = &group.anchor {
            let width = measured.full_labelled_w_pt;
            let anchor_w = measure_anchor_button_width(ui.painter(), tokens, anchor_item);
            let rows_w = group.rows.iter().map(|row| band_row_width(row, cell, m.space_xs)).fold(0.0, f32::max);
            let body_w = if rows_w > 0.0 { anchor_w + m.space_xs + rows_w } else { anchor_w };
            ui.allocate_ui_with_layout(Vec2::new(width, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                render_group_caption_row(ui, tokens, group, width, meta);
                ui.allocate_ui_with_layout(Vec2::new(body_w, body_h), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = m.space_xs;
                    render_anchor_slot(ui, tokens, anchor_item, anchor_w, state, anchors, active_dropdown, meta, intents);
                    if rows_w > 0.0 {
                        ui.allocate_ui_with_layout(Vec2::new(rows_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = m.space_xs;
                            for row in &group.rows {
                                if row.is_empty() {
                                    continue;
                                }
                                ui.allocate_ui_with_layout(Vec2::new(rows_w, cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = m.space_xs;
                                    for item in row {
                                        render_band_slot(
                                            ui,
                                            tokens,
                                            item,
                                            Vec2::splat(cell),
                                            ICON_TOOLBAR_PT,
                                            state,
                                            anchors,
                                            active_dropdown,
                                            meta,
                                            intents,
                                        );
                                    }
                                });
                            }
                        });
                    }
                });
            });
            return;
        }
        let active_rows = if group.anchor.is_some() { group.effective_icon_only_rows() } else { &group.rows };
        let width = measured.icon_only_w_pt;
        let rows_w = active_rows.iter().map(|row| band_row_width(row, cell, m.space_xs)).fold(0.0, f32::max);
        ui.allocate_ui_with_layout(Vec2::new(width, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = m.space_xs;
            render_group_caption_row(ui, tokens, group, width, meta);
            ui.allocate_ui_with_layout(Vec2::new(rows_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                for row in active_rows {
                    if row.is_empty() {
                        continue;
                    }
                    ui.allocate_ui_with_layout(Vec2::new(rows_w, cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = m.space_xs;
                        for item in row {
                            render_band_slot(ui, tokens, item, Vec2::splat(cell), ICON_TOOLBAR_PT, state, anchors, active_dropdown, meta, intents);
                        }
                    });
                }
            });
        });
    }
}

pub(super) fn render_captioned_toolbar(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    overflow: &mut Tier2OverflowState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> Option<ActiveDropdownState> {
    let Tier1BarInput { app, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    let m = tokens.metrics;
    let compact_mode = ctx_in.layout.compact_toolbar;
    let gap = m.space_xs;
    let sep_w = if compact_mode { m.space_md } else { m.space_lg };
    let cell = m.toolbar_cell_pt();
    let include_trailing_utility = true;
    let band_h = if compact_mode { cell } else { m.toolbar_caption_pt() + (cell + gap) * 2.0 };
    let utilities_title = tr(&app.locale, "menu.help");
    let search_shortcut = format_shortcut_for_platform(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"));
    let search_icon_sz = 14.0_f32;
    let search_inner_gap = 4.0_f32;
    let search_pill_pad_x = 12.0_f32;
    let search_shortcut_w =
        ui.painter().layout_no_wrap(search_shortcut.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x;
    let search_pill_min_w = search_icon_sz + search_inner_gap + search_shortcut_w + search_pill_pad_x;
    let utilities_width = if compact_mode {
        cell
    } else {
        (cell * 2.0 + gap)
            .max(
                ui.painter().layout_no_wrap(utilities_title.to_owned(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x
                    + gap * 2.0,
            )
            .max(search_pill_min_w)
    };

    let groups: Vec<CaptionedGroupDef> =
        collect_captioned_groups(app, enabled, ctx_in.has_pending_edit, ctx_in.host_draws_menu_bar, ctx_in.layout_dpi)
            .into_iter()
            .filter(|g| !(include_trailing_utility && !compact_mode && g.id == CaptionedGroupId::Help))
            .collect();
    let specs: Vec<CaptionedGroupSpec> = groups.iter().map(|g| measure_captioned_group(ui.painter(), tokens, g)).collect();

    let more_label = tr(&app.locale, "toolbar.overflow");
    let more_act = Tier2ActionSpec {
        widget_id: String::from("toolbar.overflow"),
        icon: IconId::DotsThree,
        ink: ToolbarIconInk::Neutral,
        active_fill: false,
        label: more_label.to_owned(),
        shortcut: String::new(),
        tooltip: tr(&app.locale, "tooltip.overflow.summary").to_owned(),
        command_id: String::new(),
        params: Value::Null,
        is_engine: false,
        enabled,
        disabled_reason: modal_reason(enabled).map(str::to_owned),
        rank: ActionRank::Secondary,
        retarget_sheet_id: None,
    };

    let mut active_dropdown: Option<ActiveDropdownState> = None;

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if compact_mode {
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, cell, meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_toolbar_divider(ui, tokens, band_h);
        } else {
            match render_brand_home_grid_column(ui, app, tokens, ctx_in.launcher_open, enabled, meta) {
                BrandHomeGridAction::OpenAbout if enabled => {
                    state.close_all_popups();
                    intents.push_ui("app.about", json!({}));
                }
                BrandHomeGridAction::ToggleLauncher if enabled => {
                    state.close_all_popups();
                    intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
                }
                _ => {}
            }
            paint_band_divider(ui, tokens, band_h, meta);
        }

        let avail_width_pt = ui.available_width().max(cell);
        let fit = fit_captioned_toolbar_groups(&CaptionedToolbarFitInput {
            avail_width_pt,
            compact_mode,
            include_trailing_utility,
            group_sep_w_pt: sep_w,
            more_btn_w_pt: cell,
            search_field_w_pt: f32::INFINITY,
            search_icon_w_pt: utilities_width,
            split_w_pt: 0.0,
            utility_gap_pt: gap,
            groups: &specs,
        });

        let mut any_visible = false;
        let mut trailing_help = None;
        for ((group, measured), &mode) in groups.iter().zip(&specs).zip(&fit.modes) {
            if mode == GroupDisplayMode::InMoreMenu {
                overflow.items.extend(collect_group_dropdown_options(group));
                continue;
            }
            if include_trailing_utility && group.id == CaptionedGroupId::Help {
                trailing_help = Some((group, measured, mode));
                continue;
            }
            if any_visible {
                if compact_mode {
                    paint_toolbar_divider(ui, tokens, band_h);
                } else {
                    paint_band_divider(ui, tokens, band_h, meta);
                }
            }
            any_visible = true;
            render_captioned_group_box(ui, tokens, group, measured, mode, enabled, state, anchors, &mut active_dropdown, meta, intents);
        }

        if fit.show_more_button {
            if any_visible {
                ui.add_space(gap);
            }
            ui.allocate_ui_with_layout(Vec2::new(cell, band_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if !compact_mode {
                    ui.add_space(m.toolbar_caption_pt() + gap);
                }
                let (response, clicked) = render_band_item_button(ui, tokens, meta, &more_act, state.overflow_menu_open, false);
                overflow.anchor = Some(response.rect);
                if clicked {
                    let next = !state.overflow_menu_open;
                    state.close_all_popups();
                    state.overflow_menu_open = next;
                }
            });
        }

        let show_trailing_utility =
            include_trailing_utility && (fit.search != crate::egui_shell::top_bar_fit::SearchVisibility::Hidden || fit.split_toggle);
        if include_trailing_utility && !show_trailing_utility {
            overflow.items.push(DropdownOptionSpec {
                widget_id: String::from("toolbar.search"),
                label: tr(&app.locale, "menu.view.command_palette").to_owned(),
                command_id: String::from("ui.palette.open"),
                variant: None,
                params: Value::Null,
                is_engine: false,
                enabled,
                disabled_reason: modal_reason(enabled).map(str::to_owned),
                tooltip: String::new(),
                shortcut: search_shortcut.clone(),
                retarget_sheet_id: None,
            });
            overflow.items.push(DropdownOptionSpec {
                widget_id: String::from("toolbar.split"),
                label: tr(&app.locale, "cmd.ui.split.toggle").to_owned(),
                command_id: String::from("ui.view.toggleSplit"),
                variant: None,
                params: Value::Null,
                is_engine: false,
                enabled,
                disabled_reason: modal_reason(enabled).map(str::to_owned),
                tooltip: String::new(),
                shortcut: String::new(),
                retarget_sheet_id: None,
            });
        }

        if show_trailing_utility {
            let show_sep = any_visible || fit.show_more_button;
            let filler = (ui.available_width() - utilities_width - if show_sep { sep_w } else { 0.0 }).max(0.0);
            ui.add_space(filler);
            if show_sep {
                if compact_mode {
                    paint_toolbar_divider(ui, tokens, band_h);
                } else {
                    paint_band_divider(ui, tokens, band_h, meta);
                }
            }
            ui.allocate_ui_with_layout(Vec2::new(utilities_width, band_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                if !compact_mode {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(utilities_width, m.toolbar_caption_pt()), Sense::hover());
                    paint_toolbar_caption(ui, tokens, utilities_title, rect);
                    #[cfg(any(test, feature = "test-support"))]
                    meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Caption { group_id: "toolbar.group.workspace", rect });
                }
                // Row 1: unified 2x1 Search pill (`🔍  ⌘K` / `🔍  Ctrl+K`) spanning both columns,
                // or single Search icon in compact mode.
                if compact_mode {
                    ui.allocate_ui_with_layout(Vec2::new(utilities_width, cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let row2_pad = ((utilities_width - (cell * 2.0 + gap)) * 0.5).max(0.0);
                        if row2_pad > 0.0 {
                            ui.add_space(row2_pad);
                        }
                        render_unified_right_group(
                            ui,
                            UnifiedRightGroupSpec { input, search_vis: fit.search, split_toggle: false },
                            state,
                            anchors,
                            meta,
                            intents,
                        );
                    });
                } else {
                    let (hit_rect, mut pill_resp) =
                        ui.allocate_exact_size(Vec2::new(utilities_width, cell), if enabled { Sense::click() } else { Sense::hover() });
                    pill_resp = pill_resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
                    let pill_h = (cell - m.space_sm).max(24.0);
                    let pill_rect = Rect::from_center_size(hit_rect.center(), Vec2::new(utilities_width, pill_h));
                    let hovered = enabled && pill_resp.hovered();
                    let pressed = enabled && pill_resp.is_pointer_button_down_on();
                    let bg = if pressed {
                        tokens.active_bg
                    } else if hovered {
                        tokens.hover_bg
                    } else {
                        tokens.input_bg
                    };
                    let stroke = if enabled && pill_resp.has_focus() {
                        Stroke::new(m.stroke_focus_pt, tokens.focus_ring)
                    } else {
                        Stroke::new(m.stroke_thin_pt, tokens.divider)
                    };
                    paint_rect_snapped(ui.painter(), pill_rect, CornerRadius::same(m.radius_md), bg, stroke, StrokeKind::Inside);
                    let text_fg = if !enabled {
                        tokens.text_disabled
                    } else if hovered {
                        tokens.text_primary
                    } else {
                        tokens.text_muted
                    };
                    let icon_sz = search_icon_sz;
                    let shortcut_font_pt = m.font_ui_small_pt;
                    let text_galley = ui.painter().layout_no_wrap(search_shortcut.clone(), FontId::proportional(shortcut_font_pt), text_fg);
                    let inner_gap = search_inner_gap;
                    let content_w = icon_sz + inner_gap + text_galley.size().x;
                    let start_x = pill_rect.center().x - content_w * 0.5;
                    let clip = ui.painter().with_clip_rect(pill_rect.shrink2(Vec2::new(3.0, 1.0)));
                    let icon_pal = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, enabled, false);
                    paint_icon_with_palette_at(
                        &clip,
                        Pos2::new(start_x + icon_sz * 0.5, pill_rect.center().y),
                        icon_sz,
                        IconId::MagnifyingGlass,
                        IconWeight::Toolbar,
                        icon_pal,
                    );
                    let text_pos =
                        Pos2::new(start_x + icon_sz + inner_gap, crate::egui_shell::ui_kit::centered_singleline_text_y(pill_rect, &text_galley));
                    clip.galley(text_pos, text_galley, text_fg);

                    let search_title = tr(&app.locale, "toolbar.palette");
                    let ak_lbl = format!("{search_title} ({search_shortcut})");
                    pill_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_lbl.clone()));
                    let pill_resp = show_tooltip(
                        &pill_resp,
                        tokens,
                        TooltipSpec {
                            title: search_title,
                            shortcut: Some(&search_shortcut),
                            summary: command_tooltip(app, "ui.palette.open").map(|t| t.summary),
                            disabled_reason: modal_reason(enabled),
                        },
                    );
                    meta.record_response(
                        ui,
                        &pill_resp,
                        FrameInspectEntryInput {
                            widget_id: "toolbar.command_palette",
                            role: "button",
                            label: search_title,
                            command_id: Some("ui.palette.open"),
                            value: None,
                            enabled,
                            disabled_reason: modal_reason(enabled),
                            z_layer: ZLayer::Workspace,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if pill_resp.clicked() && enabled {
                        state.close_all_popups();
                        intents.push(UiIntent::SetPaletteOpen { open: true });
                    }
                }
                // Row 2: Cite | Help (two cells)
                if !compact_mode {
                    let cite_lbl = tr(&app.locale, "menu.help.cite");
                    let cite_act = Tier2ActionSpec {
                        widget_id: String::from("toolbar.cite"),
                        icon: IconId::Quotes,
                        ink: ToolbarIconInk::Neutral,
                        active_fill: false,
                        label: cite_lbl.to_owned(),
                        shortcut: String::new(),
                        tooltip: String::from("Copy BibTeX, RIS, CSL-JSON, or plain-text citation"),
                        command_id: String::from("app.cite"),
                        params: json!({}),
                        is_engine: false,
                        enabled,
                        disabled_reason: modal_reason(enabled).map(str::to_owned),
                        rank: ActionRank::Secondary,
                        retarget_sheet_id: None,
                    };
                    let help_lbl = tr(&app.locale, "menu.help");
                    let help_act = Tier2ActionSpec {
                        widget_id: String::from("toolbar.help"),
                        icon: IconId::Question,
                        ink: ToolbarIconInk::Neutral,
                        active_fill: false,
                        label: help_lbl.to_owned(),
                        shortcut: String::new(),
                        tooltip: String::from("Manual website and GitHub Issues"),
                        command_id: String::new(),
                        params: Value::Null,
                        is_engine: false,
                        enabled,
                        disabled_reason: modal_reason(enabled).map(str::to_owned),
                        rank: ActionRank::Secondary,
                        retarget_sheet_id: None,
                    };
                    ui.allocate_ui_with_layout(Vec2::new(utilities_width, cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        let row2_pad = ((utilities_width - (cell * 2.0 + gap)) * 0.5).max(0.0);
                        if row2_pad > 0.0 {
                            ui.add_space(row2_pad);
                        }
                        let (_, cite_clicked) = render_band_item_button(ui, tokens, meta, &cite_act, false, false);
                        if cite_clicked && enabled {
                            state.close_all_popups();
                            intents.push_ui("app.cite", json!({}));
                        }
                        let (_, help_clicked) = render_band_item_button(ui, tokens, meta, &help_act, false, false);
                        if help_clicked && enabled {
                            state.close_all_popups();
                            intents.push(UiIntent::OpenHelpLinksModal);
                        }
                    });
                }
            });
            let _ = trailing_help;
        }
    });

    active_dropdown
}

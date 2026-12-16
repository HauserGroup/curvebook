//! Tier-2 captioned-group toolbar layout, overflow folding, and slot/button painting.

use std::sync::Arc;

use curvebook_doc::SheetId;
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::icons::{ICON_TOOLBAR_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at};
use crate::egui_shell::top_bar_fit::{
    CaptionedGroupId, CaptionedGroupSpec, CaptionedToolbarFitInput, GroupDisplayMode, fit_captioned_toolbar_groups,
};
use crate::egui_shell::ui_kit::{TooltipSpec, paint_rect_snapped, show_tooltip};
use crate::egui_shell::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::command_tooltip;
use crate::tr;

use super::dropdowns::emit_tier2_action_intent;
use super::icons::{
    BrandHomeGridAction, paint_band_divider, paint_toolbar_divider, render_brand_home_button, render_brand_home_grid_column, render_brand_mark_cell,
};
use super::right_group::{UnifiedRightGroupSpec, render_unified_right_group};
use super::tier2_buttons::{
    SPLIT_CHEVRON_W_PT, render_anchor_button, render_anchor_split_button, render_band_item_button, render_band_item_button_sized,
    render_split_band_button,
};
use super::tier2_groups::{RibbonZonesInput, Tier2RibbonZones, collect_ribbon_zones};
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

fn render_group_caption_row(ui: &mut egui::Ui, tokens: &Tokens, group: &CaptionedGroupDef, width: f32, _meta: &mut FrameInspectMeta) {
    let m = tokens.metrics;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, m.toolbar_caption_pt()), Sense::hover());
    paint_toolbar_caption(ui, tokens, &group.caption, rect);
    #[cfg(any(test, feature = "test-support"))]
    _meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Caption { group_id: group.widget_id, rect });
}

pub(super) fn paint_toolbar_caption(ui: &egui::Ui, tokens: &Tokens, caption: &str, rect: Rect) {
    let galley = ui.painter().layout_no_wrap(caption.to_owned(), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    let pos = Pos2::new(rect.center().x - galley.size().x * 0.5, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley));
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
    let alt_down = resp.has_focus() && act.enabled && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);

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
            // D19 / V4.6 / V4.8 / V7.7: every collapsed or compact group picker renders a visible
            // dropdown chevron (`has_dropdown_indicator = true`) inside the `36 × 36 pt` target.
            let (response, clicked) = render_band_item_button_sized(ui, tokens, meta, &act, open, false, true, Vec2::splat(cell), ICON_TOOLBAR_PT);
            let alt_down = response.has_focus()
                && act.enabled
                && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);
            if toggle_band_dropdown(clicked || alt_down, group.widget_id, state) {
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

#[derive(Clone, PartialEq, Eq)]
struct RibbonGroupsCacheKey {
    mutation_seq: u64,
    active_sheet_id: Option<SheetId>,
    locale: String,
    shortcut_rev: u64,
    modal_enabled: bool,
    has_pending_edit: bool,
    host_draws_menu_bar: bool,
    layout_dpi: u16,
    include_trailing_utility: bool,
    compact_mode: bool,
    live: super::TopChromeLiveViews,
    undo_depth: usize,
    redo_depth: usize,
    is_dirty: bool,
    navigator_open: bool,
    inspector_open: bool,
    gallery_open: bool,
    welcome_open: bool,
    family_open: bool,
    split_enabled: bool,
    split_secondary: Option<SheetId>,
    rulers_visible: bool,
    canvas_mode: curvebook_tools::CanvasToolMode,
    zoom_bits: u64,
    preview_filter: crate::CanvasPreviewFilter,
    grid_anchor: Option<curvebook_tools::GridCellCoord>,
    grid_active: Option<curvebook_tools::GridCellCoord>,
    grid_selected_len: usize,
    grid_active_x: Option<(usize, usize)>,
    info_selected_row: Option<usize>,
    gallery_selected_len: usize,
}

#[derive(Clone)]
struct CachedRibbonGroups {
    key: RibbonGroupsCacheKey,
    zones: Arc<Tier2RibbonZones>,
}

impl RibbonGroupsCacheKey {
    #[allow(clippy::too_many_arguments)]
    fn from_app(
        app: &UiApp,
        modal_enabled: bool,
        has_pending_edit: bool,
        host_draws_menu_bar: bool,
        layout_dpi: u16,
        live: super::TopChromeLiveViews,
        include_trailing_utility: bool,
        compact_mode: bool,
    ) -> Self {
        let doc = app.document();
        let active_id = doc.active_sheet_id.as_ref();
        Self {
            mutation_seq: app.mutation_seq(),
            active_sheet_id: active_id.cloned(),
            locale: app.locale.clone(),
            shortcut_rev: app.shortcuts.revision(),
            modal_enabled,
            has_pending_edit: has_pending_edit || app.egui_views.trailing_studio.has_effective_pending_edit(doc),
            host_draws_menu_bar,
            layout_dpi,
            include_trailing_utility,
            compact_mode,
            live,
            undo_depth: app.session().undo_depth(),
            redo_depth: app.session().redo_depth(),
            is_dirty: app.session().is_dirty(),
            navigator_open: app.nav.navigator_open,
            inspector_open: app.nav.inspector_open,
            gallery_open: app.nav.gallery.open,
            welcome_open: app.nav.welcome.open,
            family_open: app.family_open,
            split_enabled: app.split.enabled,
            split_secondary: app.split.secondary_sheet_id.clone(),
            rulers_visible: app.canvas_dialogs.rulers_visible,
            canvas_mode: app.canvas_dialogs.canvas.mode,
            zoom_bits: app.canvas_dialogs.canvas.zoom.to_bits(),
            preview_filter: app.preview_filter,
            grid_anchor: app.grid.tool.anchor,
            grid_active: app.grid.tool.active,
            grid_selected_len: app.grid.selected_coords.len(),
            grid_active_x: active_id.and_then(|id| app.grid.active_x_cell_for_sheet(id)),
            info_selected_row: app.egui_views.info_view.selected_row,
            gallery_selected_len: app.nav.selected_gallery_ids().len(),
        }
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
    let search_shortcut =
        crate::menus::shortcuts::format_shortcut_for_platform_locale(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"), &app.locale);
    let search_icon_sz = 14.0_f32;
    let search_inner_gap = 4.0_f32;
    let search_pill_pad_x = 12.0_f32;
    let search_shortcut_w =
        ui.painter().layout_no_wrap(search_shortcut.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x;
    let search_pill_min_w = search_icon_sz + search_inner_gap + search_shortcut_w + search_pill_pad_x;
    let utilities_width = if compact_mode {
        cell
    } else {
        (cell * 3.0 + gap * 2.0)
            .max(
                ui.painter().layout_no_wrap(utilities_title.to_owned(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x
                    + gap * 2.0,
            )
            .max(search_pill_min_w)
    };

    let cache_key = RibbonGroupsCacheKey::from_app(
        app,
        enabled,
        ctx_in.has_pending_edit,
        ctx_in.host_draws_menu_bar,
        ctx_in.layout_dpi,
        ctx_in.live,
        include_trailing_utility,
        compact_mode,
    );
    let cache_id = egui::Id::unique("cb_tier2_ribbon_groups_cache");
    let zones: Arc<Tier2RibbonZones> = ui.ctx().data_mut(|d| {
        if let Some(cached) = d.get_temp::<CachedRibbonGroups>(cache_id)
            && cached.key == cache_key
        {
            return Arc::clone(&cached.zones);
        }
        let built: Arc<Tier2RibbonZones> = Arc::new(collect_ribbon_zones(RibbonZonesInput {
            app,
            modal_enabled: enabled,
            has_pending_edit: ctx_in.has_pending_edit,
            host_draws_menu_bar: ctx_in.host_draws_menu_bar,
            layout_dpi: ctx_in.layout_dpi,
            live: ctx_in.live,
            include_compact_help: compact_mode,
        }));
        d.insert_temp(cache_id, CachedRibbonGroups { key: cache_key, zones: Arc::clone(&built) });
        built
    });
    let specs: Vec<CaptionedGroupSpec> = zones.iter_all().map(|g| measure_captioned_group(ui.painter(), tokens, g)).collect();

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
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, cell, ctx_in.live.active_easter_egg, meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_toolbar_divider(ui, tokens, band_h);
        } else {
            if matches!(
                render_brand_home_grid_column(ui, app, tokens, ctx_in.launcher_open, enabled, ctx_in.live.active_easter_egg, meta),
                BrandHomeGridAction::ToggleLauncher
            ) && enabled
            {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_band_divider(ui, tokens, band_h, meta);
        }

        let avail_width_pt = ui.available_width().max(cell);
        let left_len = zones.left_global.len();
        let mid_end = left_len + zones.middle_contextual.len();
        // Reserve a sheet-independent middle-zone floor (`380 pt`) before expanding outer anchors
        // (`Save`/`Paste`) so `LeftGlobal` & `RightGlobal` never jump across sheet switches at `1024 pt`.
        let full_outer_floor_pt = if compact_mode {
            0.0
        } else {
            let left_w: f32 = specs.get(..left_len).unwrap_or(&[]).iter().map(|s| s.full_labelled_w_pt).sum();
            let right_w: f32 = specs.get(mid_end..).unwrap_or(&[]).iter().map(|s| s.full_labelled_w_pt).sum();
            let outer_seps = (left_len.saturating_sub(1) + zones.right_global.len() + 2) as f32 * sep_w;
            let middle_floor = cell * 10.0 + sep_w * 2.0;
            left_w + right_w + utilities_width + outer_seps + middle_floor
        };
        let compact_outer_anchors = !compact_mode && avail_width_pt < full_outer_floor_pt;
        let fit = fit_captioned_toolbar_groups(&CaptionedToolbarFitInput {
            avail_width_pt,
            compact_mode,
            compact_outer_anchors,
            include_trailing_utility,
            group_sep_w_pt: sep_w,
            more_btn_w_pt: cell + (sep_w - gap).max(0.0),
            search_field_w_pt: f32::INFINITY,
            search_icon_w_pt: utilities_width,
            split_w_pt: 0.0,
            utility_gap_pt: gap,
            groups: &specs,
        });

        let paint_sep = |ui: &mut egui::Ui, meta: &mut FrameInspectMeta| {
            if compact_mode {
                paint_toolbar_divider(ui, tokens, band_h);
            } else {
                paint_band_divider(ui, tokens, band_h, meta);
            }
        };

        let mut any_left_or_mid = false;
        // Zone 1 (`LeftGlobal`): pinned leading landmarks (`File`, `Undo`, `Clipboard`; after `Home`).
        for (idx, group) in zones.left_global.iter().enumerate() {
            let Some((measured, &mode)) = specs.get(idx).zip(fit.modes.get(idx)) else { continue };
            if mode == GroupDisplayMode::InMoreMenu {
                overflow.items.extend(collect_group_dropdown_options(group));
                continue;
            }
            if any_left_or_mid {
                paint_sep(ui, meta);
            }
            any_left_or_mid = true;
            render_captioned_group_box(ui, tokens, group, measured, mode, enabled, state, anchors, &mut active_dropdown, meta, intents);
        }

        // Zone 2 (`MiddleContextual`): single bounded per-sheet middle zone (+ optional `More ▾`
        // placed before the elastic filler so `RightGlobal` never shifts horizontally).
        for (offset, group) in zones.middle_contextual.iter().enumerate() {
            let idx = left_len + offset;
            let Some((measured, &mode)) = specs.get(idx).zip(fit.modes.get(idx)) else { continue };
            if mode == GroupDisplayMode::InMoreMenu {
                overflow.items.extend(collect_group_dropdown_options(group));
                continue;
            }
            if any_left_or_mid {
                paint_sep(ui, meta);
            }
            any_left_or_mid = true;
            render_captioned_group_box(ui, tokens, group, measured, mode, enabled, state, anchors, &mut active_dropdown, meta, intents);
        }

        // Collect any spilled `RightGlobal` items into `overflow.items` before rendering `More ▾`,
        // and measure the exact rendered width of the surviving `RightGlobal` trailing cluster.
        let mut visible_right_count = 0usize;
        let mut right_groups_w = 0.0_f32;
        for (offset, group) in zones.right_global.iter().enumerate() {
            let idx = mid_end + offset;
            let Some((measured, &mode)) = specs.get(idx).zip(fit.modes.get(idx)) else { continue };
            if mode == GroupDisplayMode::InMoreMenu {
                overflow.items.extend(collect_group_dropdown_options(group));
            } else {
                visible_right_count += 1;
                right_groups_w += measured.width_for(mode);
            }
        }

        if fit.show_more_button {
            if any_left_or_mid {
                paint_sep(ui, meta);
            }
            any_left_or_mid = true;
            ui.allocate_ui_with_layout(Vec2::new(cell, band_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if !compact_mode {
                    ui.add_space(m.toolbar_caption_pt() + gap);
                }
                let (response, clicked) = render_band_item_button(ui, tokens, meta, &more_act, state.overflow_menu_open, false);
                let alt_down = response.has_focus()
                    && enabled
                    && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);
                overflow.anchor = Some(response.rect);
                if clicked || alt_down {
                    let next = !state.overflow_menu_open;
                    state.close_all_popups();
                    state.overflow_menu_open = next;
                }
            });
        }

        // Elastic filler between `MiddleContextual` and `RightGlobal` (`V4.8`, `V7.7`, `R36.2`)
        // so `Export`, `Pane`, and `Help`/`Search` anchor as one spatially stable trailing cluster.
        let show_trailing_utility =
            include_trailing_utility && (fit.search != crate::egui_shell::top_bar_fit::SearchVisibility::Hidden || fit.split_toggle);
        let has_right_cluster = visible_right_count > 0 || show_trailing_utility;
        if has_right_cluster {
            let right_inner_seps = visible_right_count.saturating_sub(1) as f32 * sep_w;
            let util_block_w = if show_trailing_utility { (if visible_right_count > 0 { sep_w } else { 0.0 }) + utilities_width } else { 0.0 };
            let leading_right_sep = if any_left_or_mid { sep_w } else { 0.0 };
            let right_cluster_total_w = leading_right_sep + right_groups_w + right_inner_seps + util_block_w;
            let filler = (ui.available_width() - right_cluster_total_w).max(0.0);
            if filler > 0.0 {
                ui.add_space(filler);
            }
            if any_left_or_mid {
                paint_sep(ui, meta);
            }
        }

        // Zone 3 (`RightGlobal`): pinned trailing landmarks (`Export`, `Pane`, compact `Help`, `Help`/`Search`).
        let mut rendered_right = false;
        for (offset, group) in zones.right_global.iter().enumerate() {
            let idx = mid_end + offset;
            let Some((measured, &mode)) = specs.get(idx).zip(fit.modes.get(idx)) else { continue };
            if mode == GroupDisplayMode::InMoreMenu {
                continue;
            }
            if rendered_right {
                paint_sep(ui, meta);
            }
            rendered_right = true;
            render_captioned_group_box(ui, tokens, group, measured, mode, enabled, state, anchors, &mut active_dropdown, meta, intents);
        }

        render_trailing_utilities_section(
            ui,
            TrailingUtilitiesCtx {
                input,
                compact_mode,
                include_trailing_utility,
                search_vis: fit.search,
                split_toggle: fit.split_toggle,
                show_sep: rendered_right,
                band_h,
                cell,
                gap,
                utilities_width,
                utilities_title,
                search_shortcut: &search_shortcut,
                search_icon_sz,
                search_inner_gap,
                enabled,
            },
            state,
            anchors,
            overflow,
            meta,
            intents,
        );
    });

    active_dropdown
}

struct TrailingUtilitiesCtx<'a> {
    input: Tier1BarInput<'a>,
    compact_mode: bool,
    include_trailing_utility: bool,
    search_vis: crate::egui_shell::top_bar_fit::SearchVisibility,
    split_toggle: bool,
    show_sep: bool,
    band_h: f32,
    cell: f32,
    gap: f32,
    utilities_width: f32,
    utilities_title: &'a str,
    search_shortcut: &'a str,
    search_icon_sz: f32,
    search_inner_gap: f32,
    enabled: bool,
}

fn render_trailing_utilities_section(
    ui: &mut egui::Ui,
    ctx: TrailingUtilitiesCtx<'_>,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    overflow: &mut Tier2OverflowState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let TrailingUtilitiesCtx {
        input,
        compact_mode,
        include_trailing_utility,
        search_vis,
        split_toggle,
        show_sep,
        band_h,
        cell,
        gap,
        utilities_width,
        utilities_title,
        search_shortcut,
        search_icon_sz,
        search_inner_gap,
        enabled,
    } = ctx;
    let app = input.app;
    let tokens = input.ctx_in.tokens;
    let m = tokens.metrics;
    let show_trailing_utility = include_trailing_utility && (search_vis != crate::egui_shell::top_bar_fit::SearchVisibility::Hidden || split_toggle);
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
            shortcut: search_shortcut.to_owned(),
            retarget_sheet_id: None,
        });
        overflow.items.push(DropdownOptionSpec {
            widget_id: String::from("toolbar.split"),
            label: tr(&app.locale, "cmd.ui.split.toggle").to_owned(),
            command_id: String::from("ui.split.toggle"),
            variant: None,
            params: json!({}),
            is_engine: false,
            enabled,
            disabled_reason: modal_reason(enabled).map(str::to_owned),
            tooltip: String::new(),
            shortcut: app.shortcuts.active_combo("ui.split.toggle").unwrap_or_default().to_owned(),
            retarget_sheet_id: None,
        });
    }

    if !show_trailing_utility {
        return;
    }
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
                render_unified_right_group(ui, UnifiedRightGroupSpec { input, search_vis, split_toggle: false }, state, anchors, meta, intents);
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
                tokens.pressed_bg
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
            let text_galley = ui.painter().layout_no_wrap(search_shortcut.to_owned(), FontId::proportional(shortcut_font_pt), text_fg);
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
            let text_pos = Pos2::new(
                start_x + icon_sz + inner_gap,
                crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), pill_rect, &text_galley),
            );
            clip.galley(text_pos, text_galley, text_fg);

            let search_title = tr(&app.locale, "toolbar.palette");
            let ak_lbl = format!("{search_title} ({search_shortcut})");
            pill_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_lbl.clone()));
            let pill_resp = show_tooltip(
                &pill_resp,
                tokens,
                TooltipSpec {
                    title: search_title,
                    shortcut: Some(search_shortcut),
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
        // Row 2: Cite | Help | About (`toolbar.brand_mark`) (three cells, per #51)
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
                let row2_pad = ((utilities_width - (cell * 3.0 + gap * 2.0)) * 0.5).max(0.0);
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
                if render_brand_mark_cell(ui, app, tokens, cell, enabled, meta) {
                    state.close_all_popups();
                    intents.push_ui("app.about", json!({}));
                }
            });
        }
    });
}

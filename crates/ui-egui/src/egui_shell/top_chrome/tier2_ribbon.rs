//! Tier-2 captioned-group toolbar layout, overflow folding, and slot/button painting.

use std::sync::Arc;

use curvebook_doc::SheetId;
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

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
    BrandHomeButtonSpec, BrandHomeGridAction, paint_band_divider, paint_toolbar_divider, render_brand_home_button, render_brand_home_grid_column,
    render_brand_mark_cell,
};
use super::right_group::{UnifiedRightGroupSpec, render_unified_right_group};
use super::tier2_buttons::{
    BandButtonLayout, DropdownIndicator, SPLIT_TOTAL_W_PT, SplitBandButtonSpec, render_band_item_button, render_band_item_button_sized,
    render_split_band_button,
};
pub(super) use super::tier2_buttons::{BandItemSpec, DropdownOptionSpec, band_item_to_dropdown_opt};
use super::tier2_groups::{RibbonZonesInput, Tier2RibbonZones, collect_ribbon_zones};
use super::{ActiveDropdownState, Tier1Anchors, Tier1BarInput, Tier2ActionSpec, Tier2OverflowState, TopChromeEguiState, modal_reason};

/// 4-role landmark ink assignment for the Uniform 2×N Swiss Grid toolbar (`docs/design-language.md` V2.2, §8):
/// ~80% neutral ground (100% neutral utility groups: `Home`, `Undo`, `Clipboard`, `Pane`, `Help`, `Insert`, `Text`),
/// with Flexoki ink strictly on the 4 scientific workflow landmark roles:
/// - `Cyan`: Create / Import (`New`, `+Sheet`, `Import`)
/// - `Purple`: Analysis / Interpret (`Analyze`, `Interpret`)
/// - `Orange`: Primary per-sheet `Change` (`Exclude`, `Graph Type`, `Extract Table`, `Layout Composer`, `+ Constant`)
/// - `Blue`: Export (`Export`, `Export Figure`)
pub(super) fn landmark_ink_for_widget(widget_id: &str) -> ToolbarIconInk {
    match widget_id {
        "toolbar.new" | "toolbar.new_sheet" | "toolbar.import" => ToolbarIconInk::Cyan,
        "toolbar.analyze" | "toolbar.interpret" => ToolbarIconInk::Purple,
        "toolbar.exclude" | "toolbar.graph_type" | "toolbar.table_from_tab" | "toolbar.layout_composer" | "toolbar.info_add_constant" => {
            ToolbarIconInk::Orange
        }
        "toolbar.export_figure" | "toolbar.export" => ToolbarIconInk::Blue,
        _ => ToolbarIconInk::Neutral,
    }
}

#[derive(Clone, Debug)]
pub(super) struct CaptionedGroupDef {
    pub(super) id: CaptionedGroupId,
    pub(super) widget_id: &'static str,
    pub(super) caption: String,
    pub(super) icon: IconId,
    pub(super) rows: [Vec<BandItemSpec>; 2],
}

impl CaptionedGroupDef {
    pub(super) fn grid(id: CaptionedGroupId, widget_id: &'static str, caption: String, icon: IconId, rows: [Vec<BandItemSpec>; 2]) -> Self {
        Self { id, widget_id, caption, icon, rows }
    }
}

pub(super) fn collect_group_dropdown_options(group: &CaptionedGroupDef) -> Vec<DropdownOptionSpec> {
    let mut out = Vec::new();
    for item in group.rows.iter().flatten() {
        if item.dropdown_items.is_empty() || item.split_trigger.is_some() {
            out.push(band_item_to_dropdown_opt(item));
        }
        out.extend(item.dropdown_items.iter().cloned());
    }
    out
}

fn band_item_width(item: &BandItemSpec, cell: f32) -> f32 {
    if item.split_trigger.is_some() { SPLIT_TOTAL_W_PT } else { cell }
}

fn band_row_width(items: &[BandItemSpec], cell: f32, gap: f32) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let sum: f32 = items.iter().map(|it| band_item_width(it, cell)).sum();
    sum + gap * items.len().saturating_sub(1) as f32
}

fn measure_group_body_width(tokens: &Tokens, group: &CaptionedGroupDef) -> f32 {
    let m = tokens.metrics;
    let cell = m.toolbar_cell_pt();
    group.rows.iter().fold(0.0_f32, |w, row| w.max(band_row_width(row, cell, m.space_xs)))
}

fn measure_captioned_group(painter: &egui::Painter, tokens: &Tokens, group: &CaptionedGroupDef) -> CaptionedGroupSpec {
    let m = tokens.metrics;
    let cell = m.toolbar_cell_pt();
    let caption_w =
        painter.layout_no_wrap(group.caption.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x.ceil() + m.space_xs * 2.0;
    let expanded_w = caption_w.max(measure_group_body_width(tokens, group));
    CaptionedGroupSpec {
        id: group.id,
        full_labelled_w_pt: expanded_w,
        icon_only_w_pt: expanded_w,
        primary_only_w_pt: expanded_w,
        collapsed_dropdown_w_pt: cell.max(caption_w),
        compact_dropdown_w_pt: cell,
        compact_icon_dropdown_w_pt: cell,
        has_primary_labels: false,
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

struct RibbonBandFrameCtx<'a> {
    tokens: &'a Tokens,
    state: &'a mut TopChromeEguiState,
    anchors: &'a mut Tier1Anchors,
    active_dropdown: &'a mut Option<ActiveDropdownState>,
    insert_popover_open: bool,
    meta: &'a mut FrameInspectMeta,
    intents: &'a mut PendingUiIntents,
}

fn render_band_slot(ui: &mut egui::Ui, rcx: &mut RibbonBandFrameCtx<'_>, item: &BandItemSpec, size: Vec2, icon_pt: f32) {
    let act = &item.action;
    let normal_dropdown = item.split_trigger.is_none() && !item.dropdown_items.is_empty();
    let indicator = if item.has_dropdown_indicator() { DropdownIndicator::CornerPip } else { DropdownIndicator::None };
    let is_insert_popover_trigger = act.widget_id == "toolbar.insert_col_or_rows";
    let is_preflight = act.widget_id == "toolbar.preflight";
    let selected = if item.opens_palette_gallery {
        rcx.state.palette_gallery_open
    } else if item.opens_graph_type_gallery {
        rcx.state.graph_type_gallery_open
    } else if item.opens_split_menu {
        act.active_fill || rcx.state.split_menu_open
    } else if is_insert_popover_trigger {
        rcx.insert_popover_open
    } else if is_preflight {
        act.active_fill || rcx.state.preflight_popover_open
    } else {
        act.active_fill || (normal_dropdown && rcx.state.open_dropdown_id.as_deref() == Some(act.widget_id.as_str()))
    };

    if let Some(trigger) = &item.split_trigger {
        let trig_open = rcx.state.open_dropdown_id.as_deref() == Some(trigger.widget_id.as_str());
        let (clicked, outer_rect, opt_activated) =
            render_split_band_button(ui, rcx.tokens, rcx.meta, SplitBandButtonSpec { act, trigger, selected, trig_open, cell_h: size.y, icon_pt });
        if clicked {
            rcx.state.close_all_popups();
            emit_tier2_action_intent(act, rcx.intents);
        }
        if toggle_band_dropdown(opt_activated, &trigger.widget_id, rcx.state) {
            rcx.anchors.dropdown_trigger = Some(outer_rect);
            *rcx.active_dropdown =
                Some(ActiveDropdownState { id: trigger.widget_id.clone(), title: trigger.label.clone(), items: item.dropdown_items.clone() });
        }
        return;
    }

    let (resp, clicked) =
        render_band_item_button_sized(ui, rcx.tokens, rcx.meta, act, BandButtonLayout { selected, chevron: false, indicator, size, icon_pt });
    let alt_down = resp.has_focus() && act.enabled && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);

    if item.opens_split_menu {
        rcx.anchors.split = Some(resp.rect);
        if clicked || alt_down {
            let next = !rcx.state.split_menu_open;
            rcx.state.close_all_popups();
            rcx.state.split_menu_open = next;
        }
        return;
    }

    if item.opens_palette_gallery || item.opens_graph_type_gallery {
        let open = if item.opens_palette_gallery {
            rcx.anchors.palette_gallery = Some(resp.rect);
            rcx.state.palette_gallery_open
        } else {
            rcx.anchors.graph_type_gallery = Some(resp.rect);
            rcx.state.graph_type_gallery_open
        };
        if clicked || alt_down {
            rcx.state.close_all_popups();
            rcx.state.palette_gallery_open = !open && item.opens_palette_gallery;
            rcx.state.graph_type_gallery_open = !open && item.opens_graph_type_gallery;
        }
        return;
    }

    if is_insert_popover_trigger {
        if clicked {
            rcx.state.close_all_popups();
            rcx.intents.push(UiIntent::ToggleInsertColRowsPopover { anchor_rect: Some(resp.rect) });
        }
        return;
    }

    if is_preflight {
        rcx.anchors.preflight = Some(resp.rect);
        if clicked {
            let was_open = rcx.state.preflight_popover_open;
            rcx.state.close_all_popups();
            if !was_open {
                emit_tier2_action_intent(act, rcx.intents);
            }
        }
        return;
    }

    if clicked && !normal_dropdown {
        rcx.state.close_all_popups();
        if act.widget_id == "toolbar.decimal_format" {
            rcx.intents.push(UiIntent::ToggleDecimalFormatPopover { anchor_rect: Some(resp.rect) });
            return;
        }
        emit_tier2_action_intent(act, rcx.intents);
    }

    if normal_dropdown && toggle_band_dropdown(clicked || alt_down, &act.widget_id, rcx.state) {
        rcx.anchors.dropdown_trigger = Some(resp.rect);
        *rcx.active_dropdown = Some(ActiveDropdownState { id: act.widget_id.clone(), title: act.label.clone(), items: item.dropdown_items.clone() });
    }
}

fn render_captioned_group_box(
    ui: &mut egui::Ui,
    rcx: &mut RibbonBandFrameCtx<'_>,
    group: &CaptionedGroupDef,
    measured: &CaptionedGroupSpec,
    mode: GroupDisplayMode,
    enabled: bool,
) {
    let tokens = rcx.tokens;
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
        let open = rcx.state.open_dropdown_id.as_deref() == Some(group.widget_id);
        let render_picker = |ui: &mut egui::Ui, rcx: &mut RibbonBandFrameCtx<'_>| {
            // D19 / V4.6 / V4.8 / V7.7: every collapsed or compact group picker renders a visible
            // dropdown chevron (`DropdownIndicator::Chevron`) inside the `36 × 36 pt` target.
            let (response, clicked) = render_band_item_button_sized(
                ui,
                rcx.tokens,
                rcx.meta,
                &act,
                BandButtonLayout {
                    selected: open,
                    chevron: false,
                    indicator: DropdownIndicator::Chevron,
                    size: Vec2::splat(cell),
                    icon_pt: ICON_TOOLBAR_PT,
                },
            );
            let alt_down = response.has_focus()
                && act.enabled
                && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, egui::Key::ArrowDown);
            if toggle_band_dropdown(clicked || alt_down, group.widget_id, rcx.state) {
                rcx.anchors.dropdown_trigger = Some(response.rect);
                *rcx.active_dropdown = Some(ActiveDropdownState {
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
                render_group_caption_row(ui, rcx.tokens, group, width, rcx.meta);
                render_picker(ui, rcx);
            });
        } else {
            render_picker(ui, rcx);
        }
        return;
    }
    if matches!(mode, GroupDisplayMode::FullLabelled | GroupDisplayMode::IconOnly | GroupDisplayMode::PrimaryLabelOnly) {
        let body_h = m.toolbar_grid_body_h_pt();
        let width = measured.width_for(mode);
        let rows_w = measure_group_body_width(tokens, group);
        // Keep `Analysis` (`toolbar.analyze`) left-aligned inside its group box so the 1×2 Graph
        // Analysis group never shifts `toolbar.analyze` horizontally relative to 3×2 Data/Result
        // sheets when the `"Analysis"` caption exceeds the single split-column width (`DP2.2`, `V4.8`).
        let body_align = if group.id == CaptionedGroupId::Analysis { egui::Align::Min } else { egui::Align::Center };
        ui.allocate_ui_with_layout(Vec2::new(width, full_h), egui::Layout::top_down(body_align), |ui| {
            ui.spacing_mut().item_spacing.y = m.space_xs;
            render_group_caption_row(ui, rcx.tokens, group, width, rcx.meta);
            ui.allocate_ui_with_layout(Vec2::new(rows_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                for row in &group.rows {
                    if row.is_empty() {
                        continue;
                    }
                    ui.allocate_ui_with_layout(Vec2::new(rows_w, cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = m.space_xs;
                        for item in row {
                            render_band_slot(ui, rcx, item, Vec2::splat(cell), ICON_TOOLBAR_PT);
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
    launcher_open: bool,
    preferences_open: bool,
    family_open: bool,
    split_enabled: bool,
    split_secondary: Option<SheetId>,
    rulers_visible: bool,
    grid_overlay_visible: bool,
    canvas_mode: curvebook_tools::CanvasToolMode,
    zoom_bits: u64,
    preview_filter: crate::CanvasPreviewFilter,
    grid_anchor: Option<curvebook_tools::GridCellCoord>,
    grid_active: Option<curvebook_tools::GridCellCoord>,
    grid_selected_len: usize,
    grid_active_x: Option<(usize, usize)>,
    info_selected_row: Option<usize>,
    info_selected_sheet: Option<SheetId>,
    secondary_info_selected_row: Option<usize>,
    secondary_info_selected_sheet: Option<SheetId>,
    gallery_selected_len: usize,
}

#[derive(Clone)]
struct CachedRibbonGroups {
    key: RibbonGroupsCacheKey,
    zones: Arc<Tier2RibbonZones>,
}

impl RibbonGroupsCacheKey {
    fn from_input(input: Tier1BarInput<'_>, include_trailing_utility: bool) -> Self {
        let Tier1BarInput { app, ctx_in, enabled: modal_enabled } = input;
        let doc = app.document();
        let active_id = doc.active_sheet_id.as_ref();
        Self {
            mutation_seq: app.mutation_seq(),
            active_sheet_id: active_id.cloned(),
            locale: app.locale.clone(),
            shortcut_rev: app.shortcuts.revision(),
            modal_enabled,
            has_pending_edit: ctx_in.has_pending_edit || app.egui_views.has_pending_edit(doc),
            host_draws_menu_bar: ctx_in.host_draws_menu_bar,
            layout_dpi: ctx_in.layout_dpi,
            include_trailing_utility,
            compact_mode: ctx_in.layout.compact_toolbar,
            live: ctx_in.live,
            undo_depth: app.session().undo_depth(),
            redo_depth: app.session().redo_depth(),
            is_dirty: app.session().is_dirty(),
            navigator_open: app.nav.navigator_open,
            inspector_open: app.nav.inspector_open,
            gallery_open: app.nav.gallery.open,
            welcome_open: app.nav.welcome.open,
            launcher_open: ctx_in.launcher_open || ctx_in.live.launcher_open || app.egui_views.launcher_open,
            preferences_open: app.egui_views.app_modals.preferences_open,
            family_open: app.family_open,
            split_enabled: app.split.enabled,
            split_secondary: app.split.secondary_sheet_id.clone(),
            rulers_visible: app.canvas_dialogs.rulers_visible,
            grid_overlay_visible: app.canvas_dialogs.grid_overlay_visible,
            canvas_mode: app.canvas_dialogs.canvas.mode,
            zoom_bits: app.canvas_dialogs.canvas.zoom.to_bits(),
            preview_filter: app.preview_filter,
            grid_anchor: app.grid.tool.anchor,
            grid_active: app.grid.tool.active,
            grid_selected_len: app.grid.selected_coords.len(),
            grid_active_x: active_id.and_then(|id| app.grid.active_x_cell_for_sheet(id)),
            info_selected_row: app.egui_views.info_view.selected_row,
            info_selected_sheet: app.egui_views.info_view.selected_sheet_id.clone(),
            secondary_info_selected_row: app.egui_views.center_stage.secondary_info_view.selected_row,
            secondary_info_selected_sheet: app.egui_views.center_stage.secondary_info_view.selected_sheet_id.clone(),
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
    let search_icon_sz = 15.0_f32;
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

    let cache_key = RibbonGroupsCacheKey::from_input(input, include_trailing_utility);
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
            let home_resp = render_brand_home_button(
                ui,
                app,
                tokens,
                meta,
                BrandHomeButtonSpec { launcher_open: ctx_in.launcher_open, enabled, tile_h: cell, active_easter_egg: ctx_in.live.active_easter_egg },
            );
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_toolbar_divider(ui, tokens, band_h);
        } else {
            match render_brand_home_grid_column(ui, app, tokens, ctx_in.launcher_open, enabled, ctx_in.live.active_easter_egg, meta) {
                BrandHomeGridAction::None => {}
                BrandHomeGridAction::ToggleLauncher if enabled => {
                    state.close_all_popups();
                    intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
                }
                BrandHomeGridAction::OpenPreferences if enabled => {
                    state.close_all_popups();
                    intents.push(UiIntent::OpenPreferences { category: None });
                }
                BrandHomeGridAction::ToggleLauncher | BrandHomeGridAction::OpenPreferences => {}
            }
            paint_band_divider(ui, tokens, band_h, meta);
        }

        let avail_width_pt = ui.available_width().max(cell);
        let left_len = zones.left_global.len();
        let mid_end = left_len + zones.middle_contextual.len();
        let fit = fit_captioned_toolbar_groups(&CaptionedToolbarFitInput {
            avail_width_pt,
            compact_mode,
            compact_outer_anchors: false,
            compact_right_labels: false,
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
            let mut band_rcx = RibbonBandFrameCtx {
                tokens,
                state,
                anchors,
                active_dropdown: &mut active_dropdown,
                insert_popover_open: ctx_in.live.insert_popover_open,
                meta,
                intents,
            };
            render_captioned_group_box(ui, &mut band_rcx, group, measured, mode, enabled);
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
            let mut band_rcx = RibbonBandFrameCtx {
                tokens,
                state,
                anchors,
                active_dropdown: &mut active_dropdown,
                insert_popover_open: ctx_in.live.insert_popover_open,
                meta,
                intents,
            };
            render_captioned_group_box(ui, &mut band_rcx, group, measured, mode, enabled);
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

        // Elastic filler strictly AFTER `MiddleContextual`'s trailing divider (`V4.8`, `R36.3`, `#505`)
        // so the last contextual group (`Import` on Data, `Text` on Graph, etc.) never traps an empty
        // void while `Export`, `Pane`, and `Help`/`Search` anchor as one stable trailing cluster.
        // Whenever a clear elastic gap (`>= 2 * sep_w`) opens between `MiddleContextual` and
        // `RightGlobal`, paint a crisp `1 pt` leading vertical divider on the left edge of `Export`
        // so `| Export | Pane | Help` is cleanly anchored; when the toolbar narrows and the gap
        // collapses, emit strictly ONE single `1 pt` divider (never a double line or narrow slit).
        let show_trailing_utility =
            include_trailing_utility && (fit.search != crate::egui_shell::top_bar_fit::SearchVisibility::Hidden || fit.split_toggle);
        let has_right_cluster = visible_right_count > 0 || show_trailing_utility;
        if has_right_cluster {
            let right_inner_seps = visible_right_count.saturating_sub(1) as f32 * sep_w;
            let util_block_w = if show_trailing_utility { (if visible_right_count > 0 { sep_w } else { 0.0 }) + utilities_width } else { 0.0 };
            let trailing_mid_sep = if any_left_or_mid { sep_w } else { 0.0 };
            let right_cluster_total_w = right_groups_w + right_inner_seps + util_block_w;
            let raw_filler = (ui.available_width() - trailing_mid_sep - right_cluster_total_w).max(0.0);
            let open_gap = raw_filler - sep_w;
            if any_left_or_mid {
                paint_sep(ui, meta);
            }
            if open_gap >= sep_w * 2.0 {
                ui.add_space(open_gap);
                paint_sep(ui, meta);
            } else if raw_filler > 0.0 {
                ui.add_space(raw_filler);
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
            let mut band_rcx = RibbonBandFrameCtx {
                tokens,
                state,
                anchors,
                active_dropdown: &mut active_dropdown,
                insert_popover_open: ctx_in.live.insert_popover_open,
                meta,
                intents,
            };
            render_captioned_group_box(ui, &mut band_rcx, group, measured, mode, enabled);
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
            let inner_gap = search_inner_gap;
            let search_title = tr(&app.locale, "toolbar.palette");
            let clip = ui.painter().with_clip_rect(pill_rect.shrink2(Vec2::new(3.0, 1.0)));
            let icon_pal = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, enabled, false);

            let keycap_galley = ui.painter().layout_no_wrap(search_shortcut.to_owned(), FontId::proportional(m.font_ui_small_pt), text_fg);
            let keycap_pad_x = 5.0_f32;
            let keycap_pad_y = 2.0_f32;
            let keycap_w = keycap_galley.size().x + keycap_pad_x * 2.0;
            let keycap_h = (keycap_galley.size().y + keycap_pad_y * 2.0).min((pill_rect.height() - 4.0).max(14.0));
            let label_galley = ui.painter().layout_no_wrap(search_title.to_owned(), FontId::proportional(m.font_ui_body_pt), text_fg);
            let pad_left = 8.0_f32;
            let pad_right = 6.0_f32;
            let min_gap = 6.0_f32;

            if pad_left + icon_sz + inner_gap + label_galley.size().x + min_gap + keycap_w + pad_right <= pill_rect.width() {
                let start_x = pill_rect.left() + pad_left;
                paint_icon_with_palette_at(
                    &clip,
                    Pos2::new(start_x + icon_sz * 0.5, pill_rect.center().y),
                    icon_sz,
                    IconId::MagnifyingGlass,
                    IconWeight::Toolbar,
                    icon_pal,
                );
                let label_pos = Pos2::new(
                    start_x + icon_sz + inner_gap,
                    crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), pill_rect, &label_galley),
                );
                clip.galley(label_pos, label_galley, text_fg);

                let keycap_rect = Rect::from_min_size(
                    Pos2::new(pill_rect.right() - pad_right - keycap_w, pill_rect.center().y - keycap_h * 0.5),
                    Vec2::new(keycap_w, keycap_h),
                );
                paint_rect_snapped(
                    &clip,
                    keycap_rect,
                    CornerRadius::same(m.radius_sm),
                    tokens.surface_recessed,
                    Stroke::new(m.stroke_thin_pt, tokens.divider),
                    StrokeKind::Inside,
                );
                let kc_pos = Pos2::new(
                    keycap_rect.center().x - keycap_galley.size().x * 0.5,
                    crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), keycap_rect, &keycap_galley),
                );
                clip.galley(kc_pos, keycap_galley, text_fg);
            } else {
                let text_galley = ui.painter().layout_no_wrap(search_shortcut.to_owned(), FontId::proportional(m.font_ui_body_pt), text_fg);
                let content_w = icon_sz + inner_gap + text_galley.size().x;
                let start_x = pill_rect.center().x - content_w * 0.5;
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
            }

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

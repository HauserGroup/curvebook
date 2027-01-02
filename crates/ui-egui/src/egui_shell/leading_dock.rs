//! Leading Dock: collapsible Project Navigator (`240 pt -> 36 pt` rail, `Cmd/Ctrl+Shift+N`) +
//! Scoped Linked Sheets pane (`68% / 32%` steady user-controlled split, `Cmd/Ctrl+Shift+L`)
//! (`docs/implementation/gui-layout-spec.md` §4, `R15.3`).

mod context_menu;
mod drag_drop;
mod family_keyboard;
mod family_pane;
mod family_summary;
mod section_headers;
mod state;
#[cfg(test)]
mod tests;
mod tree_rows;

use std::collections::BTreeSet;

use curvebook_doc::{SheetId, SheetSection};
use curvebook_math::SafeClamp;
use egui::{Align, Color32, CornerRadius, FontId, Key, Layout, Modifiers, Pos2, Rect, Response, Sense, Stroke, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{
    ICON_INLINE_PT, ICON_TEXT_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_at, paint_icon_with_palette,
    paint_icon_with_palette_at, sheet_section_icon,
};
use crate::egui_shell::inspect_bridge::{consume_matching_shortcut, has_registered_shortcut};
use crate::egui_shell::ui_kit::{TooltipSpec, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, ResponsiveShellLayout, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::format_shortcut_for_platform;
use crate::tr;
use crate::workspace_nav::{ActiveWorkspacePane, NavigatorNestingMode};

pub(super) use context_menu::build_delete_confirm_state;
pub(crate) use context_menu::render_navigator_delete_confirm_modal;
pub use state::{
    FamilyFocusTarget, NavigatorContextMenuState, NavigatorDeleteConfirmState, NavigatorKindChip, NavigatorTreeNode, collect_visible_sheet_ids,
};
pub use tree_rows::data_sheet_table_kind_icon;

use context_menu::render_navigator_context_menu;
use drag_drop::finalize_drag_state;
use family_keyboard::begin_family_inline_rename;
use family_pane::{render_family_collapsed_strip, render_family_pane};
use state::{
    NavFrameSignals, NavigatorTreeCtx, RailIconButtonSpec, RailIconKind, VisibleNavNode, begin_inline_rename, clear_inline_rename,
    collect_visible_nav_nodes, handle_navigator_keyboard, is_sheet_frozen, solve_nav_split_heights, sync_navigator_selection,
};
use tree_rows::{render_clipped_label, render_folder_navigator_tree, render_nested_navigator_tree};

/// Persistent `egui_shell` UI state for the Leading Dock (`Navigator` + `Family`).
#[derive(Debug, Clone, PartialEq)]
pub struct LeadingDockEguiState {
    pub search_draft: String,
    pub last_synced_query: String,
    pub kind_chip: NavigatorKindChip,
    pub nav_split_fraction: f32,
    pub selected_sheet_ids: BTreeSet<SheetId>,
    pub selection_anchor_sheet_id: Option<SheetId>,
    pub last_synced_active_sheet_id: Option<SheetId>,
    pub focus_cursor: Option<NavigatorTreeNode>,
    pub focus_cursor_parent: Option<NavigatorTreeNode>,
    pub keyboard_focus_sync_pending: bool,
    pub last_focused_tree_item_id: Option<egui::Id>,
    pub family_focus_cursor: Option<FamilyFocusTarget>,
    pub family_keyboard_focus_sync_pending: bool,
    pub last_focused_family_item_id: Option<egui::Id>,
    pub family_scroll_to_sheet: Option<SheetId>,
    pub renaming_sheet_id: Option<SheetId>,
    pub rename_draft: String,
    pub rename_initial_title: String,
    pub rename_just_started: bool,
    pub rename_reveal_pending: bool,
    pub rename_return_pane: Option<ActiveWorkspacePane>,
    pub rename_return_family_target: Option<FamilyFocusTarget>,
    pub dragging_sheet_id: Option<SheetId>,
    pub nav_pointer_hovered: bool,
    pub scroll_to_sheet: Option<SheetId>,
    pub scroll_to_sheet_retries: u8,
    pub scroll_to_section: Option<SheetSection>,
    pub context_menu: Option<NavigatorContextMenuState>,
    pub delete_confirm: Option<NavigatorDeleteConfirmState>,
}

impl Default for LeadingDockEguiState {
    fn default() -> Self {
        Self {
            search_draft: String::new(),
            last_synced_query: String::new(),
            kind_chip: NavigatorKindChip::All,
            nav_split_fraction: crate::workspace_prefs::DEFAULT_NAV_SPLIT_FRACTION,
            selected_sheet_ids: BTreeSet::new(),
            selection_anchor_sheet_id: None,
            last_synced_active_sheet_id: None,
            focus_cursor: None,
            focus_cursor_parent: None,
            keyboard_focus_sync_pending: false,
            last_focused_tree_item_id: None,
            family_focus_cursor: None,
            family_keyboard_focus_sync_pending: false,
            last_focused_family_item_id: None,
            family_scroll_to_sheet: None,
            renaming_sheet_id: None,
            rename_draft: String::new(),
            rename_initial_title: String::new(),
            rename_just_started: false,
            rename_reveal_pending: false,
            rename_return_pane: None,
            rename_return_family_target: None,
            dragging_sheet_id: None,
            nav_pointer_hovered: false,
            scroll_to_sheet: None,
            scroll_to_sheet_retries: 0,
            scroll_to_section: None,
            context_menu: None,
            delete_confirm: None,
        }
    }
}

impl LeadingDockEguiState {
    /// Request scrolling the Navigator tree until `sheet_id` is fully inside the viewport.
    pub fn request_scroll_to_sheet(&mut self, sheet_id: SheetId) {
        self.scroll_to_sheet = Some(sheet_id);
        self.scroll_to_sheet_retries = 0;
    }

    /// Clear any pending Navigator scroll-to-sheet request and reset its retry budget.
    pub fn clear_scroll_to_sheet(&mut self) {
        self.scroll_to_sheet = None;
        self.scroll_to_sheet_retries = 0;
    }
}

/// Input context bundle for [`render_leading_dock`] (`<= 7` function arguments).
#[derive(Debug, Clone, Copy)]
pub struct LeadingDockContext<'a> {
    pub tokens: &'a Tokens,
    pub layout: ResponsiveShellLayout,
    pub enabled: bool,
    pub focused: bool,
    pub family_focused: bool,
}

/// Per-frame geometry report emitted by [`render_leading_dock`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeadingDockFrameReport {
    pub dock_rect_pt: Option<Rect>,
    pub navigator_rect_pt: Option<Rect>,
    pub family_rect_pt: Option<Rect>,
    pub splitter_rect_pt: Option<Rect>,
}

/// Render the Leading Dock (`240 pt -> 36 pt` collapsed rail) containing `Navigator` and `Family`.
pub fn render_leading_dock(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> LeadingDockFrameReport {
    let mut report = LeadingDockFrameReport::default();
    if !ctx_in.focused
        && !state.keyboard_focus_sync_pending
        && let Some(id) = state.last_focused_tree_item_id
        && ui.ctx().memory(|m| m.has_focus(id))
    {
        ui.ctx().memory_mut(|m| m.surrender_focus(id));
        state.last_focused_tree_item_id = None;
    }
    if !ctx_in.family_focused
        && !state.family_keyboard_focus_sync_pending
        && let Some(id) = state.last_focused_family_item_id
        && ui.ctx().memory(|m| m.has_focus(id))
    {
        ui.ctx().memory_mut(|m| m.surrender_focus(id));
        state.last_focused_family_item_id = None;
    }
    sync_navigator_selection(ui.ctx(), app, state, intents);
    if ctx_in.enabled {
        handle_leading_dock_shortcuts(ui, app, state, &ctx_in, intents);
    }

    if !ctx_in.layout.leading_visible || ctx_in.layout.leading_dock_w_pt <= 0.0 {
        return report;
    }

    let tokens = ctx_in.tokens;
    let w = ctx_in.layout.leading_dock_w_pt;
    let dock_frame = egui::Frame::NONE
        .fill(tokens.surface_backdrop)
        .stroke(if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider)
        } else {
            Stroke::NONE
        })
        .inner_margin(if ctx_in.layout.leading_collapsed_to_rail { egui::Margin::same(4) } else { egui::Margin::ZERO });

    let panel_builder =
        if ctx_in.layout.rtl_mirrored { egui::Panel::right("egui_shell.leading_dock") } else { egui::Panel::left("egui_shell.leading_dock") };
    let panel_resp = panel_builder.exact_size(w).resizable(false).frame(dock_frame).show(ui, |ui| {
        crate::egui_shell::ui_kit::apply_platform_scroll_style(ui, tokens);
        if !ctx_in.enabled {
            ui.disable();
        }

        if ctx_in.layout.leading_collapsed_to_rail {
            render_collapsed_icon_rail(ui, app, state, ctx_in, meta, intents);
            return;
        }

        let mut signals = NavFrameSignals::default();
        let full_rect = ui.available_rect_before_wrap();
        let inner_h = full_rect.height().max(120.0);
        if state.last_synced_query != app.nav.search_query {
            state.search_draft = app.nav.search_query.clone();
            state.last_synced_query = app.nav.search_query.clone();
        }
        let visible_nodes = collect_visible_nav_nodes(Some(ui.ctx()), app, state);

        let show_family_body = ctx_in.layout.family_visible && app.family_open && inner_h >= 220.0;
        let family_bar_h =
            tokens.metrics.stroke_thin_pt + tokens.metrics.space_xxs * 2.0 + tokens.metrics.min_hit_target_pt + tokens.metrics.space_xs;
        let splitter_h = if show_family_body { tokens.metrics.splitter_visual_w } else { 0.0 };
        let (nav_h, family_h) = if show_family_body {
            solve_nav_split_heights(inner_h, splitter_h, state.nav_split_fraction)
        } else {
            ((inner_h - family_bar_h).max(60.0), family_bar_h)
        };

        let nav_rect = Rect::from_min_size(full_rect.min, Vec2::new(full_rect.width(), nav_h));
        report.navigator_rect_pt = Some(nav_rect);
        state.nav_pointer_hovered = ui.ctx().input(|i| i.pointer.hover_pos().is_some_and(|p| nav_rect.contains(p)));

        let mut nav_ui = ui.new_child(egui::UiBuilder::new().max_rect(nav_rect).layout(Layout::top_down(Align::Min)));
        nav_ui.set_clip_rect(nav_rect);
        render_navigator_pane(&mut nav_ui, app, state, (ctx_in, &visible_nodes), &mut signals, meta, intents);

        if show_family_body {
            let split_rect = Rect::from_min_size(Pos2::new(full_rect.left(), nav_rect.bottom()), Vec2::new(full_rect.width(), splitter_h));
            report.splitter_rect_pt = Some(split_rect);
            let split_hit = split_rect.expand2(Vec2::new(0.0, tokens.metrics.space_xxs));
            let split_sense = if ctx_in.enabled { Sense::click_and_drag() } else { Sense::hover() };
            let split_resp = ui.interact(split_hit, ui.scope_id().with("nav_family_splitter"), split_sense);
            let split_enabled = ctx_in.enabled;
            split_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Splitter, split_enabled, "Navigator / Linked sheets split"));
            if ctx_in.enabled && (split_resp.hovered() || split_resp.dragged()) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            crate::egui_shell::ui_kit::paint_splitter_gutter(
                ui.painter(),
                tokens,
                split_rect,
                true,
                ctx_in.enabled,
                split_resp.hovered(),
                split_resp.dragged(),
            );
            if ctx_in.enabled {
                if split_resp.double_clicked() {
                    intents.push(UiIntent::SyncNavSplitFraction { fraction: crate::workspace_prefs::DEFAULT_NAV_SPLIT_FRACTION });
                } else if split_resp.dragged()
                    && split_resp.drag_delta().y.abs() > 0.01
                    && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
                {
                    let frac = crate::workspace_prefs::clamp_nav_split_fraction((pos.y - full_rect.top() - splitter_h * 0.5) / inner_h.max(1.0));
                    intents.push(UiIntent::SyncNavSplitFraction { fraction: frac });
                }
            }
            let effective_frac = (nav_h / inner_h.max(1.0)).clamp_or_lo(0.0, 1.0);
            let saved_frac = crate::workspace_prefs::clamp_nav_split_fraction(state.nav_split_fraction);
            meta.record_response(
                ui,
                &split_resp,
                FrameInspectEntryInput {
                    widget_id: "nav.splitter",
                    role: "separator",
                    label: "Navigator / Linked sheets split",
                    command_id: None,
                    value: Some(json!({
                        "fraction": effective_frac,
                        "saved_fraction": saved_frac,
                    })),
                    enabled: ctx_in.enabled,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );

            let fam_rect = Rect::from_min_size(Pos2::new(full_rect.left(), split_rect.bottom()), Vec2::new(full_rect.width(), family_h));
            report.family_rect_pt = Some(fam_rect);
            let mut fam_ui = ui.new_child(egui::UiBuilder::new().max_rect(fam_rect).layout(Layout::top_down(Align::Min)));
            fam_ui.set_clip_rect(fam_rect);
            render_family_pane(&mut fam_ui, app, state, &ctx_in, meta, intents);
        } else {
            let fam_bar_rect = Rect::from_min_size(Pos2::new(full_rect.left(), nav_rect.bottom()), Vec2::new(full_rect.width(), family_bar_h));
            report.family_rect_pt = Some(fam_bar_rect);
            let mut fam_bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(fam_bar_rect).layout(Layout::top_down(Align::Min)));
            fam_bar_ui.set_clip_rect(fam_bar_rect);
            render_family_collapsed_strip(&mut fam_bar_ui, app, &ctx_in, meta, intents);
        }

        // Advance parent UI cursor cleanly over allocated dock body.
        let _ = ui.allocate_rect(full_rect, Sense::hover());

        finalize_drag_state(ui, app, ctx_in.enabled, state, &signals, intents);
    });

    report.dock_rect_pt = Some(panel_resp.response.rect);
    if ctx_in.layout.leading_collapsed_to_rail {
        report.navigator_rect_pt = Some(panel_resp.response.rect);
    } else if ctx_in.layout.leading_visible && ctx_in.layout.leading_splitter_w_pt > 0.5 {
        render_leading_dock_splitter(ui, app, ctx_in, meta, intents);
    }
    if !ctx_in.enabled {
        state.context_menu = None;
    } else {
        render_navigator_context_menu(ui, app, state, tokens, meta, intents);
    }
    report
}

fn handle_leading_dock_shortcuts(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    intents: &mut PendingUiIntents,
) {
    if crate::egui_shell::ui_kit::is_text_edit_focused(ui.ctx())
        || state.renaming_sheet_id.is_some()
        || crate::egui_shell::inspect_bridge::is_inline_canvas_text_editing(&app.egui_views)
    {
        return;
    }

    let on_result_sheet = crate::interaction::resolve_result_sheet_for_shortcut(app, true).is_some();
    let tree_item_has_focus = state.last_focused_tree_item_id.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
    let family_item_has_focus = state.last_focused_family_item_id.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
    let nav_rename_target = if !ctx_in.layout.leading_collapsed_to_rail && (ctx_in.focused || tree_item_has_focus) {
        match state.focus_cursor.as_ref() {
            Some(NavigatorTreeNode::Sheet(id)) => Some(id.clone()),
            _ => app.document().active_sheet_id.clone(),
        }
    } else {
        None
    };
    let family_rename_target = if !ctx_in.layout.leading_collapsed_to_rail && (ctx_in.family_focused || family_item_has_focus) {
        match state.family_focus_cursor.as_ref() {
            Some(FamilyFocusTarget::Row(id)) => Some(id.clone()),
            _ => None,
        }
    } else {
        None
    };
    let rename_from_family = family_rename_target.is_some();
    let rename_target = family_rename_target.or(nav_rename_target).filter(|id| !is_sheet_frozen(app.document(), id));
    let can_rename = rename_target.is_some() && state.renaming_sheet_id.is_none();

    let mut trigger_rename = false;
    while let Some(m) = consume_matching_shortcut(ui.ctx(), app, on_result_sheet, |cmd| match cmd {
        "ui.navigator.toggle" | "ui.family.toggle" => true,
        "sheet.rename" => can_rename,
        _ => false,
    }) {
        match m.command_id.as_str() {
            "ui.navigator.toggle" => intents.push(UiIntent::ToggleLeadingCollapsedRail),
            "ui.family.toggle" => intents.push_ui("ui.family.toggle", json!({})),
            "sheet.rename" => trigger_rename = true,
            _ => {}
        }
    }

    let f2_fallback_allowed = can_rename
        && !trigger_rename
        && app.shortcuts.active_combo("sheet.rename").is_none_or(str::is_empty)
        && !has_registered_shortcut(app, on_result_sheet, Key::F2, Modifiers::NONE);
    if f2_fallback_allowed && crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::F2) {
        trigger_rename = true;
    }
    if trigger_rename && let Some(target_id) = rename_target {
        if rename_from_family {
            begin_family_inline_rename(ui, app, state, target_id, intents);
        } else {
            begin_inline_rename(app, state, target_id);
            state.rename_return_pane = Some(ActiveWorkspacePane::Navigator);
        }
    }
}

fn render_collapsed_icon_rail(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let rtl_mirrored = ctx_in.layout.rtl_mirrored;
    let enabled = ctx_in.enabled;
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        let expand_resp = render_rail_icon_button(
            ui,
            app,
            RailIconButtonSpec {
                widget_id: "nav.rail.expand",
                icon: RailIconKind::Expand { rtl_mirrored },
                tooltip: tr(&app.locale, "menu.view.navigator"),
                command_id: Some("ui.navigator.toggle"),
                selected: false,
                enabled,
            },
            tokens,
            meta,
        );
        if expand_resp.clicked() && enabled {
            intents.push(UiIntent::ToggleLeadingCollapsedRail);
        }

        for (chip, section, wid) in [
            (NavigatorKindChip::Data, SheetSection::Data, "nav.rail.data"),
            (NavigatorKindChip::Info, SheetSection::Info, "nav.rail.info"),
            (NavigatorKindChip::Results, SheetSection::Analyses, "nav.rail.results"),
            (NavigatorKindChip::Graphs, SheetSection::Graphs, "nav.rail.graphs"),
            (NavigatorKindChip::Layouts, SheetSection::Layouts, "nav.rail.layouts"),
        ] {
            let selected = state.kind_chip == chip;
            let resp = render_rail_icon_button(
                ui,
                app,
                RailIconButtonSpec {
                    widget_id: wid,
                    icon: RailIconKind::Section(section),
                    tooltip: chip.label(&app.locale),
                    command_id: None,
                    selected,
                    enabled,
                },
                tokens,
                meta,
            );
            if resp.clicked() && enabled {
                state.kind_chip = chip;
                intents.push(UiIntent::ToggleLeadingCollapsedRail);
            }
        }

        let fam_resp = render_rail_icon_button(
            ui,
            app,
            RailIconButtonSpec {
                widget_id: "family.rail.toggle",
                icon: RailIconKind::FamilyTree,
                tooltip: tr(&app.locale, "menu.view.family_pane"),
                command_id: Some("ui.family.toggle"),
                selected: false,
                enabled,
            },
            tokens,
            meta,
        );
        if fam_resp.clicked() && enabled {
            intents.push_ui("ui.family.toggle", json!({}));
        }
    });
}

fn rail_command_tooltip(app: &UiApp, command_id: Option<&str>) -> (Option<String>, Option<&'static str>) {
    let Some(cid) = command_id else {
        return (None, None);
    };
    let sc = app.shortcuts.active_combo(cid).filter(|combo| !combo.trim().is_empty()).map(format_shortcut_for_platform);
    let summary = match cid {
        "ui.navigator.toggle" => Some("Expand or collapse the Project Navigator pane"),
        "ui.family.toggle" => Some("Show or hide the Linked sheets pane"),
        _ => None,
    };
    (sc, summary)
}

pub(super) fn section_toolbar_ink(section: SheetSection) -> ToolbarIconInk {
    match section {
        SheetSection::Data => ToolbarIconInk::Blue,
        SheetSection::Info => ToolbarIconInk::Cyan,
        SheetSection::Analyses => ToolbarIconInk::Purple,
        SheetSection::Graphs | SheetSection::Layouts => ToolbarIconInk::Orange,
    }
}

fn render_rail_icon_button(ui: &mut egui::Ui, app: &UiApp, spec: RailIconButtonSpec<'_>, tokens: &Tokens, meta: &mut FrameInspectMeta) -> Response {
    let RailIconButtonSpec { widget_id, icon, tooltip, command_id, selected, enabled } = spec;
    // Match `nav.collapse_rail` (`min_hit_target_pt`, 24×24 pt) so expanding/collapsing Navigator
    // never changes the toggle button's size or vertical center in the 32 pt header band (`R10.65`).
    let rail_btn_sz = tokens.metrics.min_hit_target_pt;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(rail_btn_sz), if enabled { Sense::click() } else { Sense::hover() });
    let is_expand_toggle = matches!(icon, RailIconKind::Expand { .. });
    crate::egui_shell::ui_kit::paint_interactive_chrome(
        ui,
        rect,
        tokens,
        crate::egui_shell::ui_kit::InteractiveChromeSpec {
            radius: CornerRadius::same(tokens.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
    );
    if selected && enabled && !is_expand_toggle {
        // Selected rail sections are toggles: fill plus a `1 pt` accent outline, like toolbar
        // toggles and pickers.
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            rect,
            CornerRadius::same(tokens.metrics.radius_md),
            Color32::TRANSPARENT,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if !enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.icon
    };
    let icon_sz = ICON_INLINE_PT;
    match icon {
        RailIconKind::Expand { rtl_mirrored } => {
            let id = if rtl_mirrored { IconId::CaretDoubleLeft } else { IconId::CaretDoubleRight };
            paint_icon_at(ui.painter(), rect.center(), icon_sz, id, IconWeight::Regular, fg);
        }
        RailIconKind::Section(section) => {
            let id = sheet_section_icon(section);
            let weight = if selected && id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
            // Guarantee >= 4.5:1 (Light/Dark) and >= 7:1 (HighContrast) contrast over `active_bg` (`#2.8`).
            let palette = if selected && enabled {
                let sel = tokens.selected_accent_text();
                IconPalette::from_colors(sel, sel, sel)
            } else {
                IconPalette::toolbar_solid(tokens, section_toolbar_ink(section), enabled, false)
            };
            paint_icon_with_palette_at(ui.painter(), rect.center(), icon_sz, id, weight, palette);
        }
        RailIconKind::FamilyTree => {
            let id = IconId::GitFork;
            let weight = if selected && id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
            let palette = if selected && enabled {
                let sel = tokens.selected_accent_text();
                IconPalette::from_colors(sel, sel, sel)
            } else {
                IconPalette::toolbar_solid(tokens, ToolbarIconInk::Purple, enabled, false)
            };
            paint_icon_with_palette_at(ui.painter(), rect.center(), icon_sz, id, weight, palette);
        }
    }
    let disabled_reason = (!enabled).then(|| tr(tokens.locale, "tooltip.disabled.close_dialog"));
    let (rail_sc, rail_summary) = rail_command_tooltip(app, command_id);
    let section_summary = (rail_summary.is_none() && command_id.is_none()).then_some("Open Navigator filtered to this section");
    resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec { title: tooltip, shortcut: rail_sc.as_deref(), summary: rail_summary.or(section_summary), disabled_reason },
    );
    let a11y_label = tooltip.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_label.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "button",
            label: tooltip,
            command_id,
            value: Some(json!({ "selected": selected })),
            enabled,
            disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    resp
}

fn render_navigator_pane(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    (ctx_in, visible_nodes): (LeadingDockContext<'_>, &[VisibleNavNode]),
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = &app.locale;
    let avail_w = ui.available_width().max(120.0);
    ui.spacing_mut().item_spacing.y = 0.0;

    // Shared 32 pt Panel Header (aligned flush with Center Split panes and Trailing Studio).
    let header_h = tokens.metrics.panel_header_h;
    let (header_rect, hdr_region) = ui.allocate_exact_size(Vec2::new(avail_w, header_h), Sense::hover());
    hdr_region.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Region, enabled, "Project Navigator Header"));
    ui.painter().rect_filled(header_rect, CornerRadius::ZERO, tokens.surface_backdrop);
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        header_rect.left(),
        header_rect.right(),
        header_rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    meta.record_response(
        ui,
        &hdr_region,
        FrameInspectEntryInput {
            widget_id: "nav.panel_header",
            role: "region",
            label: "Project Navigator Header",
            command_id: None,
            value: None,
            enabled,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    crate::egui_shell::ui_kit::register_pane_header_rect(ui.ctx(), header_rect);

    let mut hdr_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header_rect.shrink2(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_xs)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    hdr_ui.set_clip_rect(header_rect);
    hdr_ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
    let hdr_inner_w = hdr_ui.available_width().max(80.0);
    let icon_btn_sz = tokens.metrics.min_hit_target_pt;
    let title_w = (hdr_inner_w - icon_btn_sz * 2.0 - tokens.metrics.space_xs * 2.0).max(40.0);
    let heading_font = crate::egui_shell::fonts::section_heading_font_id(hdr_ui.ctx(), tokens);
    render_clipped_label(&mut hdr_ui, "nav.header.title", tr(locale, "menu.view.navigator"), title_w, heading_font, tokens.text_strong, meta);

    let is_nested = matches!(app.nav.nesting_mode, NavigatorNestingMode::NestedResultsUnderData);
    let view_lbl = if is_nested { "Nested" } else { "Folders" };
    let view_tip = if is_nested { "Nested view — switch to Folders" } else { "Folders view — switch to Nested" };
    let view_icon = if is_nested { IconId::TreeStructure } else { IconId::Folder };
    let (_, view_alloc) = hdr_ui.allocate_exact_size(Vec2::splat(icon_btn_sz), if enabled { Sense::click() } else { Sense::hover() });
    let view_resp = crate::egui_shell::ui_kit::paint_icon_button_state(&mut hdr_ui, view_alloc, view_icon, view_lbl, view_tip, is_nested, enabled);
    meta.record_response(
        &hdr_ui,
        &view_resp,
        FrameInspectEntryInput {
            widget_id: "nav.view_mode.toggle",
            role: "button",
            label: view_lbl,
            command_id: None,
            value: Some(json!({ "selected": is_nested })),
            enabled,
            disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    if view_resp.clicked() && enabled {
        let next = if is_nested { NavigatorNestingMode::SeparateFolders } else { NavigatorNestingMode::NestedResultsUnderData };
        intents.push(UiIntent::SetNavigatorNesting { mode: next });
    }

    let collapse_icon = if ctx_in.layout.rtl_mirrored { IconId::CaretDoubleRight } else { IconId::CaretDoubleLeft };
    let collapse_tip = tr(locale, "menu.view.navigator");
    let (_, col_alloc) =
        hdr_ui.allocate_exact_size(Vec2::splat(tokens.metrics.min_hit_target_pt), if enabled { Sense::click() } else { Sense::hover() });
    // Consistent borderless ghost icon beside the view-mode toggle (`#2.7`, `V3.6`).
    let col_resp =
        crate::egui_shell::ui_kit::paint_icon_button_state(&mut hdr_ui, col_alloc, collapse_icon, collapse_tip, collapse_tip, false, enabled);
    meta.record_response(
        &hdr_ui,
        &col_resp,
        FrameInspectEntryInput {
            widget_id: "nav.collapse_rail",
            role: "button",
            label: collapse_tip,
            command_id: Some("ui.navigator.toggle"),
            value: Some(json!({ "selected": false })),
            enabled,
            disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    if col_resp.clicked() && enabled {
        intents.push(UiIntent::ToggleLeadingCollapsedRail);
    }
    ui.add_space(tokens.metrics.space_xs);
    let pad_x = tokens.metrics.space_md;
    let inner_w = (avail_w - pad_x * 2.0).max(80.0);

    // Combined single-row Search + Kind Filter bar (`#2.7`): keeps top chrome to two rows
    // (32 pt panel header + 24 pt search/filter row) before the first section.
    let filter_btn_w = tokens.metrics.min_hit_target_pt + tokens.metrics.space_md + tokens.metrics.space_xxs;
    ui.horizontal(|ui| {
        ui.add_space(pad_x);
        ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
        let clear_w = if state.search_draft.is_empty() { 0.0 } else { tokens.metrics.min_hit_target_pt + tokens.metrics.space_xs };
        let search_w = (inner_w - clear_w - filter_btn_w - tokens.metrics.space_xs).max(60.0);
        let search_resp = ui
            .scope(|ui| {
                let border_col = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.input_border } else { tokens.divider };
                let visuals = &mut ui.style_mut().visuals;
                visuals.extreme_bg_color = tokens.input_bg;
                visuals.widgets.inactive.bg_stroke = Stroke::new(tokens.metrics.stroke_thin_pt, border_col);
                visuals.widgets.hovered.bg_stroke = Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border);
                ui.add_enabled(
                    enabled,
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.search_draft)
                        .hint_text(tr(locale, "nav.search_label"))
                        .desired_width(search_w),
                )
            })
            .inner;
        if search_resp.changed() && enabled {
            state.last_synced_query = state.search_draft.clone();
            intents.push(UiIntent::SetNavigatorSearch { query: state.search_draft.clone() });
        }
        meta.record_response(
            ui,
            &search_resp,
            FrameInspectEntryInput {
                widget_id: "nav.search_input",
                role: "textbox",
                label: tr(locale, "nav.search_label"),
                command_id: None,
                value: Some(json!(state.search_draft)),
                enabled,
                disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if !state.search_draft.is_empty() {
            let clear_lbl = tr(locale, "nav.search_clear");
            let (_, clr_alloc) =
                ui.allocate_exact_size(Vec2::splat(tokens.metrics.min_hit_target_pt), if enabled { Sense::click() } else { Sense::hover() });
            let clr_resp = crate::egui_shell::ui_kit::paint_icon_button_state(ui, clr_alloc, IconId::X, clear_lbl, clear_lbl, false, enabled);
            meta.record_response(
                ui,
                &clr_resp,
                FrameInspectEntryInput {
                    widget_id: "nav.search_clear",
                    role: "button",
                    label: clear_lbl,
                    command_id: None,
                    value: Some(json!({ "selected": false })),
                    enabled,
                    disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if clr_resp.clicked() && enabled {
                state.search_draft.clear();
                state.last_synced_query.clear();
                intents.push(UiIntent::SetNavigatorSearch { query: String::new() });
            }
        }
        render_kind_filter_button(ui, app, state, ctx_in, filter_btn_w, meta);
    });
    ui.add_space(tokens.metrics.space_xs);
    let strip_rect = ui.available_rect_before_wrap();
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        strip_rect.left(),
        strip_rect.right(),
        ui.cursor().top(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    ui.add_space(tokens.metrics.space_xxs);

    let visible_ids: Vec<SheetId> = visible_nodes
        .iter()
        .filter_map(|n| match &n.node {
            NavigatorTreeNode::Sheet(id) => Some(id.clone()),
            NavigatorTreeNode::Section(_) => None,
        })
        .collect();
    if !state.rename_reveal_pending
        && let Some(renaming_id) = state.renaming_sheet_id.as_ref()
        && !visible_ids.iter().any(|id| id == renaming_id)
    {
        clear_inline_rename(state);
    }
    handle_navigator_keyboard(ui, app, state, &ctx_in, visible_nodes, intents);

    let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
    let nav_scroll = egui::ScrollArea::vertical().id_salt("leading_nav_scroll").animated(false).auto_shrink([false, false]).show(ui, |ui| {
        saved_scroll.restore(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        let row_w = (ui.available_width() - pad_x * 2.0 - 4.0).max(96.0);
        let q = state.search_draft.trim().to_lowercase();
        let nested_mode = matches!(app.nav.nesting_mode, NavigatorNestingMode::NestedResultsUnderData);
        let tree_ctx = NavigatorTreeCtx { app, dock: ctx_in, row_w, query: &q, visible_ids: &visible_ids };

        ui.horizontal(|ui| {
            ui.add_space(pad_x);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if nested_mode {
                    render_nested_navigator_tree(ui, tree_ctx, state, signals, meta, intents);
                } else {
                    render_folder_navigator_tree(ui, tree_ctx, state, signals, meta, intents);
                }
            });
        });
    });
    saved_scroll.restore(ui);
    crate::egui_shell::ui_kit::paint_vertical_scroll_overflow_cue(
        ui,
        tokens,
        nav_scroll.inner_rect,
        nav_scroll.content_size,
        nav_scroll.state.clamped_offset(),
    );
}

const fn chip_section(chip: NavigatorKindChip) -> Option<SheetSection> {
    match chip {
        NavigatorKindChip::All => None,
        NavigatorKindChip::Data => Some(SheetSection::Data),
        NavigatorKindChip::Info => Some(SheetSection::Info),
        NavigatorKindChip::Results => Some(SheetSection::Analyses),
        NavigatorKindChip::Graphs => Some(SheetSection::Graphs),
        NavigatorKindChip::Layouts => Some(SheetSection::Layouts),
    }
}

fn section_count_for_chip(app: &UiApp, chip: NavigatorKindChip) -> usize {
    match chip {
        NavigatorKindChip::All => app.nav.all_entries.len(),
        _ => app.nav.all_entries.iter().filter(|e| chip.matches_section(e.section)).count(),
    }
}

fn render_kind_filter_button(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: LeadingDockContext<'_>,
    btn_w: f32,
    meta: &mut FrameInspectMeta,
) {
    let tokens = ctx_in.tokens;
    let rtl_mirrored = ctx_in.layout.rtl_mirrored;
    let enabled = ctx_in.enabled;
    let locale = app.locale.as_str();
    let cur_count = section_count_for_chip(app, state.kind_chip);
    let active_label = format!("{} ({cur_count})", state.kind_chip.label(locale));
    let is_filtered = state.kind_chip != NavigatorKindChip::All;
    let btn_h = tokens.metrics.min_hit_target_pt;

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(btn_w, btn_h), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let popup_id = egui::Popup::default_response_id(&resp);
    if !enabled {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
    let is_open = enabled && egui::Popup::is_id_open(ui.ctx(), popup_id);
    let selected = is_filtered || is_open;

    let radius = CornerRadius::same(tokens.metrics.radius_md);
    crate::egui_shell::ui_kit::paint_interactive_chrome(
        ui,
        rect,
        tokens,
        crate::egui_shell::ui_kit::InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: enabled && resp.hovered(),
            selected,
            pressed: enabled && resp.is_pointer_button_down_on(),
            enabled,
        },
    );
    if selected && enabled {
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            rect,
            radius,
            Color32::TRANSPARENT,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent),
            egui::StrokeKind::Inside,
        );
    }
    if enabled && resp.has_focus() {
        crate::egui_shell::ui_kit::paint_focus_ring_snapped(ui.painter(), rect, radius, tokens);
    }

    let glyph_fg = if !enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.icon
    };
    let trigger_icon = chip_section(state.kind_chip).map_or(IconId::Funnel, sheet_section_icon);
    let trigger_weight = if selected && trigger_icon.has_fill() { IconWeight::Fill } else { IconWeight::Regular };
    let icon_rect =
        Rect::from_min_size(Pos2::new(rect.left() + tokens.metrics.space_xs + 1.0, rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let trigger_pal = IconPalette::from_colors(glyph_fg, glyph_fg, glyph_fg);
    paint_icon_with_palette(ui.painter(), icon_rect, trigger_icon, trigger_weight, trigger_pal);

    let chevron_sz = tokens.metrics.space_md + tokens.metrics.space_xxs;
    let chevron_rect =
        Rect::from_center_size(Pos2::new(rect.right() - tokens.metrics.space_xs - chevron_sz * 0.5, rect.center().y), Vec2::splat(chevron_sz));
    section_headers::draw_disclosure_triangle(ui.painter(), chevron_rect.center(), false, glyph_fg);

    let disabled_reason = (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog"));
    resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec { title: &active_label, shortcut: None, summary: Some("Filter sheets by category"), disabled_reason },
    );
    let a11y_trigger = active_label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, a11y_trigger.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(is_open));

    let mut chosen_chip = None;
    if enabled {
        let screen = ui.ctx().content_rect();
        let max_popup_w = (screen.width() - tokens.metrics.space_xxl).max(160.0);
        let min_popup_w = 176.0_f32.min(max_popup_w);
        let popup_frame = egui::Frame::popup(ui.style())
            .fill(tokens.surface_card)
            .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, crate::egui_shell::ui_kit::float_edge_color(tokens)))
            .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
            .shadow(tokens.elevation_float.ambient)
            .inner_margin(egui::Margin::same(tokens.metrics.space_xs as i8));
        let popup = egui::Popup::from_toggle_button_response(&resp)
            .align(if rtl_mirrored { egui::RectAlign::BOTTOM_START } else { egui::RectAlign::BOTTOM_END })
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .frame(popup_frame);

        let _ = popup.show(|popup_ui| {
            crate::egui_shell::ui_kit::apply_platform_scroll_style(popup_ui, tokens);
            popup_ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            popup_ui.set_min_width(min_popup_w);
            popup_ui.set_max_width(max_popup_w);

            let row_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
            let icon_w = ICON_TEXT_PT;
            let gap = tokens.metrics.space_md;
            let pad_x = tokens.metrics.space_md;
            let row_h = tokens.metrics.min_hit_target_pt;
            let mut max_w = min_popup_w;
            let mut rows = Vec::with_capacity(NavigatorKindChip::ALL.len());
            for chip in NavigatorKindChip::ALL {
                let lbl = chip.label(locale).to_owned();
                let count_str = format!("({})", section_count_for_chip(app, chip));
                let lbl_w = popup_ui.painter().layout_no_wrap(lbl.clone(), row_font.clone(), tokens.text_primary).size().x;
                let cnt_w = popup_ui.painter().layout_no_wrap(count_str.clone(), row_font.clone(), tokens.text_muted).size().x;
                max_w = max_w.max(pad_x * 2.0 + icon_w + gap * 2.0 + lbl_w + cnt_w + tokens.metrics.space_md);
                rows.push((chip, lbl, count_str));
            }
            let row_w = max_w.ceil().min(max_popup_w);
            for (chip, lbl, count_str) in rows {
                let is_selected = state.kind_chip == chip;
                let (row_rect, row_resp) =
                    popup_ui.allocate_exact_size(Vec2::new(row_w, row_h), if enabled { Sense::click() } else { Sense::hover() });
                super::widgets::paint_hover_row(
                    popup_ui,
                    row_rect,
                    CornerRadius::same(tokens.metrics.radius_md),
                    row_resp.hovered(),
                    is_selected,
                    tokens,
                );
                let fg = if !enabled {
                    tokens.text_disabled
                } else if is_selected {
                    tokens.selected_accent_text()
                } else {
                    tokens.text_primary
                };
                let icon_id = chip_section(chip).map_or(IconId::SquaresFour, sheet_section_icon);
                let icon_weight = if is_selected && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
                // Keep selected dropdown row icon at >= 4.5:1 (Light/Dark) and >= 7:1 (HighContrast) on `active_bg` (`#2.8`).
                let icon_pal = if !enabled {
                    let ink = chip_section(chip).map_or(ToolbarIconInk::Neutral, section_toolbar_ink);
                    IconPalette::toolbar_solid(tokens, ink, false, false)
                } else if is_selected {
                    let sel = tokens.selected_accent_text();
                    IconPalette::from_colors(sel, sel, sel)
                } else {
                    let ink = chip_section(chip).map_or(ToolbarIconInk::Neutral, section_toolbar_ink);
                    IconPalette::toolbar_solid(tokens, ink, true, false)
                };
                let item_icon_rect =
                    Rect::from_min_size(Pos2::new(row_rect.left() + pad_x, row_rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
                paint_icon_with_palette(popup_ui.painter(), item_icon_rect, icon_id, icon_weight, icon_pal);
                let text_x = item_icon_rect.right() + gap;
                let cnt_galley =
                    popup_ui.painter().layout_no_wrap(count_str.clone(), row_font.clone(), if is_selected { fg } else { tokens.text_muted });
                let lbl_max_w = (row_rect.right() - pad_x - cnt_galley.size().x - gap - text_x).max(tokens.metrics.space_xl);
                let (lbl_galley, elided) = crate::egui_shell::ui_kit::elided_galley(popup_ui.painter(), &lbl, row_font.clone(), fg, lbl_max_w, true);
                popup_ui.painter().with_clip_rect(row_rect.shrink(tokens.metrics.space_xxs)).galley(
                    Pos2::new(text_x, crate::egui_shell::ui_kit::centered_singleline_text_y(popup_ui.painter(), row_rect, &lbl_galley)),
                    lbl_galley,
                    fg,
                );
                popup_ui.painter().galley(
                    Pos2::new(
                        row_rect.right() - pad_x - cnt_galley.size().x,
                        crate::egui_shell::ui_kit::centered_singleline_text_y(popup_ui.painter(), row_rect, &cnt_galley),
                    ),
                    cnt_galley,
                    if is_selected { fg } else { tokens.text_muted },
                );

                let full_item_lbl = format!("{lbl} {count_str}");
                let a11y = full_item_lbl.clone();
                row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, enabled, is_selected, a11y.clone()));
                meta.record_response(
                    popup_ui,
                    &row_resp,
                    FrameInspectEntryInput {
                        widget_id: chip.widget_id(),
                        role: "menuitem",
                        label: &full_item_lbl,
                        command_id: None,
                        value: Some(json!({ "selected": is_selected, "kind": chip.widget_id() })),
                        enabled,
                        disabled_reason,
                        z_layer: ZLayer::DropdownMenu,
                        ellipsized: elided,
                        full_label: elided.then_some(full_item_lbl.as_str()),
                    },
                );
                if row_resp.clicked() && enabled {
                    chosen_chip = Some(chip);
                }
            }
        });
    }

    if let Some(chip) = chosen_chip {
        state.kind_chip = chip;
    }
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "nav.kind_filter",
            role: "combobox",
            label: &active_label,
            command_id: None,
            value: Some(json!({ "selected_kind": state.kind_chip.widget_id(), "count": cur_count, "filtered": is_filtered })),
            enabled,
            disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Paint the resting `1 pt` structural pane seam (`tokens.pane_divider`) along the
/// workspace-adjoining edge of a dock splitter gutter, snapped to physical pixels (`V4.5`, `V6.2`, `V6.7`).
///
/// The seam is inset by half its snapped stroke width inside `split_rect` so its full physical
/// pixel thickness stays inside the splitter panel and is never overpainted by `CenterStage`.
pub(in crate::egui_shell) fn paint_dock_workspace_seam(painter: &egui::Painter, tokens: &Tokens, split_rect: Rect, workspace_on_right: bool) {
    let ppp = painter.pixels_per_point();
    let stroke = crate::egui_shell::ui_kit::snap_stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.pane_divider), ppp);
    if stroke == Stroke::NONE || stroke.width <= 0.0 {
        return;
    }
    let edge_x = if workspace_on_right {
        crate::egui_shell::ui_kit::snap_px(split_rect.right(), ppp) - stroke.width * 0.5
    } else {
        crate::egui_shell::ui_kit::snap_px(split_rect.left(), ppp) + stroke.width * 0.5
    };
    crate::egui_shell::ui_kit::paint_vline_snapped(painter, edge_x, split_rect.top(), split_rect.bottom(), stroke);
}

fn render_leading_dock_splitter(
    ui: &mut egui::Ui,
    _app: &UiApp,
    ctx_in: LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let metrics = tokens.metrics;
    let splitter_w = ctx_in.layout.leading_splitter_w_pt;
    let splitter_panel = if ctx_in.layout.rtl_mirrored {
        egui::Panel::right("egui_shell.leading_dock_splitter")
    } else {
        egui::Panel::left("egui_shell.leading_dock_splitter")
    };
    splitter_panel.exact_size(splitter_w).resizable(false).frame(egui::Frame::NONE.fill(tokens.surface_backdrop)).show(ui, |ui| {
        let split_rect = ui.available_rect_before_wrap();
        let _ = ui.allocate_rect(split_rect, Sense::hover());
        let slop = ((metrics.splitter_hit_slop_w - split_rect.width()) * 0.5).max(0.0);
        let hit_rect = split_rect.expand2(Vec2::new(slop, 0.0)).intersect(meta.viewport_rect);
        ui.set_clip_rect(hit_rect);
        let enabled = ctx_in.enabled;
        let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
        let resp = ui.interact(hit_rect, ui.scope_id().with("nav_dock_splitter"), sense);
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Splitter, enabled, "Navigator Dock Splitter"));
        if enabled && (resp.hovered() || resp.dragged()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            crate::egui_shell::ui_kit::paint_splitter_gutter(ui.painter(), tokens, split_rect, false, enabled, resp.hovered(), resp.dragged());
        } else {
            paint_dock_workspace_seam(ui.painter(), tokens, split_rect, !ctx_in.layout.rtl_mirrored);
        }

        if enabled {
            if resp.double_clicked() {
                intents.push(UiIntent::SyncLeadingWidth { width_pt: metrics.navigator_default_w });
            } else if resp.dragged() {
                let dx = if ctx_in.layout.rtl_mirrored { -resp.drag_delta().x } else { resp.drag_delta().x };
                if dx.abs() > 0.01 {
                    let vw = ui.ctx().content_rect().width().max(1.0);
                    let target_center_min = if !ctx_in.layout.leading_collapsed_to_rail
                        && !ctx_in.layout.trailing_collapsed_to_rail
                        && vw >= metrics.inspector_collapse_breakpoint_w
                    {
                        480.0
                    } else {
                        metrics.center_stage_min_w
                    };
                    let max_for_center = vw
                        - ctx_in.layout.trailing_dock_w_pt
                        - ctx_in.layout.leading_splitter_w_pt
                        - ctx_in.layout.trailing_splitter_w_pt
                        - target_center_min;
                    let new_w = crate::egui_shell::layout::pane_spec(crate::egui_shell::layout::SidePaneId::Navigator)
                        .clamp_width_with_cap(ctx_in.layout.leading_dock_w_pt + dx, max_for_center);
                    intents.push(UiIntent::SyncLeadingWidth { width_pt: new_w });
                }
            }
        }

        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "nav.dock_splitter",
                role: "splitter",
                label: "Navigator Dock Splitter",
                command_id: None,
                value: Some(json!({ "width_pt": ctx_in.layout.leading_dock_w_pt })),
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::SplitHandle,
                ellipsized: false,
                full_label: None,
            },
        );
    });
}

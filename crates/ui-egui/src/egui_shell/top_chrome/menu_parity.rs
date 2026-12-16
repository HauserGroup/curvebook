//! Curated in-window menu parity, submenu variant resolution, and Tier-1 menu bar rendering.

use std::sync::Arc;

use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, Pos2, Sense, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{ButtonRole, TooltipSpec, control_stroke, egui_button, show_menu_item_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::i18n::{BETA_ACTIVE_LOCALES, locale_picker_label, normalize_locale};
use crate::inspect::ZLayer;
use crate::menus::{CuratedMenuNode, command_disabled_reason_for_app, curated_menu_bar, format_shortcut_for_platform};
use crate::tr;
use curvebook_doc::InfoSheet;

use super::right_group::{layout_single_line_job, render_single_line_title_badge};
use super::{
    DropdownMenuContainerSpec, MenuRenderCtx, Tier1BarInput, TopChromeEguiState, TopMenuButtonSpec, modal_reason, record_dropdown_menu_container,
};

pub(super) fn next_unused_constant_name(info: &InfoSheet) -> String {
    for idx in 1usize.. {
        let candidate = format!("Constant {idx}");
        if !info.constants.iter().any(|c| c.name.eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
    }
    String::from("Constant 1")
}

/// Shared canonical variant lists for submenu-backed settings & layout commands.
pub fn submenu_variants_for_command(command_id: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match command_id {
        "ui.theme.set" => Some(&[("Light", "light"), ("Dark", "dark"), ("High Contrast", "high_contrast")]),
        "ui.previewFilter.set" => Some(&[
            ("Normal Vision", "normal"),
            ("Deuteranopia", "deuteranopia"),
            ("Protanopia", "protanopia"),
            ("Tritanopia", "tritanopia"),
            ("Grayscale Print", "grayscale"),
        ]),
        "ui.workspace.preset" => Some(&[
            ("Default", "default"),
            ("Data Prep", "data_prep"),
            ("Modeling", "modeling"),
            ("Publication", "publication"),
            ("Compact", "compact"),
        ]),
        "ui.split.toggle" => {
            Some(&[("Split Workspace", "toggle"), ("Data + Graph", "data_graph"), ("Data + Results", "data_results"), ("2-Up", "two_up")])
        }
        "ui.canvas.applyPreset" | "graph.applyCanvasPreset" | "layout.applyCanvasPreset" => Some(&[
            ("88 mm", "SingleColumn88mm"),
            ("130 mm", "ColumnAndHalf130mm"),
            ("180 mm", "DoubleColumn180mm"),
            ("Full Page Portrait (180 × 240 mm)", "FullPagePortrait"),
            ("Presentation Slide 16:9", "Slide16x9"),
            ("Poster Panel (12 × 9 in)", "PosterPanel"),
        ]),
        _ => None,
    }
}

pub(super) fn localized_submenu_variant_label<'a>(locale: &str, command_id: &str, variant: &str, fallback: &'a str) -> &'a str {
    if matches!(command_id, "ui.canvas.applyPreset" | "graph.applyCanvasPreset" | "layout.applyCanvasPreset") {
        return match variant {
            "SingleColumn88mm" => tr(locale, "inspector.canvas.preset.width_88mm"),
            "ColumnAndHalf130mm" => tr(locale, "inspector.canvas.preset.width_130mm"),
            "DoubleColumn180mm" => tr(locale, "inspector.canvas.preset.width_180mm"),
            "FullPagePortrait" => tr(locale, "inspector.canvas.preset.full_page_portrait"),
            "Slide16x9" => tr(locale, "inspector.canvas.preset.slide_16x9_full"),
            "PosterPanel" => tr(locale, "inspector.canvas.preset.poster_panel"),
            _ => fallback,
        };
    }
    fallback
}

fn is_menu_action_checked(app: &UiApp, live: super::TopChromeLiveViews, command_id: &str) -> Option<bool> {
    match command_id {
        "ui.navigator.toggle" => Some(app.nav.navigator_open && !live.leading_collapsed_rail),
        "ui.inspector.toggle" => Some(app.nav.inspector_open && !live.trailing_collapsed_rail),
        "ui.gallery.toggle" => Some(app.nav.gallery.open),
        "ui.rulers.toggle" => Some(app.canvas_dialogs.rulers_visible),
        "ui.gridOverlay.toggle" => Some(app.canvas_dialogs.grid_overlay_visible),
        "ui.view.rowTitles.toggle" => Some(!app.grid.row_titles_collapsed_override.unwrap_or(live.row_titles_collapsed)),
        "ui.family.toggle" => Some(app.family_open),
        _ => None,
    }
}

fn submenu_has_enabled_action(nodes: &[InWindowMenuNode]) -> bool {
    nodes.iter().any(|node| match node {
        InWindowMenuNode::Action(item) => item.enabled,
        InWindowMenuNode::Separator => false,
        InWindowMenuNode::Submenu { children, .. } => submenu_has_enabled_action(children),
    })
}

fn submenu_disabled_reason(app: &UiApp, nodes: &[InWindowMenuNode]) -> Option<&'static str> {
    for node in nodes {
        match node {
            InWindowMenuNode::Action(item) if !item.enabled => {
                return Some(command_disabled_reason_for_app(app, &item.command_id));
            }
            InWindowMenuNode::Action(_) | InWindowMenuNode::Separator => {}
            InWindowMenuNode::Submenu { children, .. } => {
                if let Some(reason) = submenu_disabled_reason(app, children) {
                    return Some(reason);
                }
            }
        }
    }
    None
}

fn split_variant_disabled_reason(variant: &str) -> Option<&'static str> {
    match variant {
        "data_graph" => Some("Requires a Data table and a Graph sheet."),
        "data_results" => Some("Requires a Data table and a Result sheet."),
        "two_up" => Some("Open at least two sheets for 2-Up view."),
        _ => None,
    }
}

fn apply_menu_popup_style(ui: &mut egui::Ui, tokens: &crate::egui_shell::Tokens) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    let spacing = ui.spacing_mut();
    spacing.button_padding = Vec2::new(10.0, 4.0);
    spacing.icon_spacing = 12.0;
    spacing.item_spacing = Vec2::new(6.0, 2.0);
    ui.visuals_mut().widgets.noninteractive.bg_stroke = egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.card_edge);
}

fn shortcut_rich_text(tokens: &crate::egui_shell::Tokens, shortcut: &str, enabled: bool) -> egui::RichText {
    egui::RichText::new(shortcut).color(if enabled { tokens.text_muted } else { tokens.text_disabled })
}

fn is_submenu_variant_selected(app: &UiApp, command_id: &str, variant: &str) -> Option<bool> {
    match command_id {
        "ui.theme.set" => {
            let active = match app.theme.mode {
                crate::theme::UiThemeMode::Light => "light",
                crate::theme::UiThemeMode::Dark => "dark",
                crate::theme::UiThemeMode::HighContrast => "high_contrast",
            };
            Some(active == variant)
        }
        "ui.previewFilter.set" => Some(app.preview_filter.as_str() == variant),
        "ui.workspace.preset" => Some(app.active_workspace_preset().map(|p| p.as_str()) == Some(variant)),
        "ui.split.toggle" => (variant == "toggle").then_some(app.split.enabled),
        _ => None,
    }
}

/// Hierarchical node inside [`InWindowMenuSectionParity`] (`R15-GUI-34`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InWindowMenuNode {
    Action(InWindowMenuItemParity),
    Separator,
    Submenu { id: String, title: String, children: Vec<Self> },
}

/// Cross-backend parity item descriptor shared between Tier 1 inline `egui::MenuBar` and `muda`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InWindowMenuItemParity {
    pub command_id: String,
    pub label: String,
    pub shortcut: String,
    pub summary: String,
    pub beginner: String,
    pub enabled: bool,
}

/// Cross-backend parity section descriptor shared between Tier 1 inline `egui::MenuBar` and `muda`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InWindowMenuSectionParity {
    pub menu_key: String,
    pub title: String,
    pub items: Vec<InWindowMenuItemParity>,
    pub nodes: Vec<InWindowMenuNode>,
}

/// Canonical filtering & effective enablement check for menu items across all hosts.
#[must_use]
pub fn is_menu_item_visible(command_id: &str) -> bool {
    command_id != "ui.event.dispatch"
}

/// Effective menu enablement shared between native `muda` menus and inline `egui::MenuBar`.
#[must_use]
pub fn effective_menu_item_enabled(command_id: &str, base_enabled: bool) -> bool {
    base_enabled && command_id != "ui.result.applyRemediation"
}

fn convert_curated_nodes_for_window(nodes: Vec<CuratedMenuNode>, flat: &mut Vec<InWindowMenuItemParity>) -> Vec<InWindowMenuNode> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            CuratedMenuNode::Action(item) if is_menu_item_visible(item.command_id) => {
                let entry = InWindowMenuItemParity {
                    command_id: item.command_id.to_owned(),
                    label: item.localized_label.to_owned(),
                    shortcut: item.shortcut,
                    summary: item.summary.to_owned(),
                    beginner: item.beginner.to_owned(),
                    enabled: effective_menu_item_enabled(item.command_id, item.enabled),
                };
                flat.push(entry.clone());
                out.push(InWindowMenuNode::Action(entry));
            }
            CuratedMenuNode::Action(_) => {}
            CuratedMenuNode::Separator => out.push(InWindowMenuNode::Separator),
            CuratedMenuNode::Submenu { id, title, children, .. } => {
                let converted = convert_curated_nodes_for_window(children, flat);
                if !converted.is_empty() {
                    out.push(InWindowMenuNode::Submenu { id: id.to_owned(), title, children: converted });
                }
            }
        }
    }
    out
}

/// Build canonical localized hierarchical menu sections from [`curated_menu_bar`] for `egui::MenuBar`
/// and desktop menu-bar parity checks.
#[must_use]
pub fn collect_in_window_menu_sections(app: &UiApp) -> Vec<InWindowMenuSectionParity> {
    curated_menu_bar(app)
        .into_iter()
        .map(|sec| {
            let mut items = Vec::new();
            let nodes = convert_curated_nodes_for_window(sec.nodes, &mut items);
            InWindowMenuSectionParity { menu_key: sec.menu_key.to_owned(), title: sec.title.to_owned(), items, nodes }
        })
        .collect()
}

#[derive(Clone, PartialEq, Eq)]
struct MenuBarCacheKey {
    mutation_seq: u64,
    active_sheet_id: Option<curvebook_doc::SheetId>,
    locale: String,
    shortcut_rev: u64,
    has_open_modal: bool,
    has_pending_edit: bool,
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
    split_inspector_pinned: bool,
    split_secondary: Option<curvebook_doc::SheetId>,
    rulers_visible: bool,
    preview_filter: crate::CanvasPreviewFilter,
    theme_mode: crate::UiThemeMode,
    ui_scale_bits: u32,
    grid_anchor: Option<curvebook_tools::GridCellCoord>,
    grid_active: Option<curvebook_tools::GridCellCoord>,
    grid_selected_len: usize,
    grid_active_x: Option<(usize, usize)>,
    recent_files_len: usize,
    info_selected_row: Option<usize>,
    gallery_selected_len: usize,
}

#[derive(Clone)]
struct CachedMenuBarSections {
    key: MenuBarCacheKey,
    sections: Arc<Vec<InWindowMenuSectionParity>>,
}

impl MenuBarCacheKey {
    fn from_app(app: &UiApp, has_pending_edit: bool, live: super::TopChromeLiveViews) -> Self {
        let doc = app.document();
        let active_id = doc.active_sheet_id.as_ref();
        Self {
            mutation_seq: app.mutation_seq(),
            active_sheet_id: active_id.cloned(),
            locale: app.locale.clone(),
            shortcut_rev: app.shortcuts.revision(),
            has_open_modal: app.has_open_modal(),
            has_pending_edit: has_pending_edit || app.egui_views.trailing_studio.has_effective_pending_edit(doc),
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
            split_inspector_pinned: app.split.inspector_pinned,
            split_secondary: app.split.secondary_sheet_id.clone(),
            rulers_visible: app.canvas_dialogs.rulers_visible,
            preview_filter: app.preview_filter,
            theme_mode: app.theme.mode,
            ui_scale_bits: app.ui_scale().to_bits(),
            grid_anchor: app.grid.tool.anchor,
            grid_active: app.grid.tool.active,
            grid_selected_len: app.grid.selected_coords.len(),
            grid_active_x: active_id.and_then(|id| app.grid.active_x_cell_for_sheet(id)),
            recent_files_len: app.recent_items.files.len(),
            info_selected_row: app.egui_views.info_view.selected_row,
            gallery_selected_len: app.nav.selected_gallery_ids().len(),
        }
    }
}

pub(super) fn render_tier1_menu_bar(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Tier1BarInput { app, ctx_in, enabled: _ } = input;
    let tokens = ctx_in.tokens;
    let total_w = ui.available_width().max(40.0);

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        state.active_in_window_menu = None;
        let menu_cache_key = MenuBarCacheKey::from_app(app, ctx_in.has_pending_edit, ctx_in.live);
        let menu_cache_id = egui::Id::unique("cb_tier1_menu_sections_cache");
        let sections: Arc<Vec<InWindowMenuSectionParity>> = ui.ctx().data_mut(|d| {
            if let Some(cached) = d.get_temp::<CachedMenuBarSections>(menu_cache_id)
                && cached.key == menu_cache_key
            {
                return Arc::clone(&cached.sections);
            }
            let mut built = collect_in_window_menu_sections(app);
            fn apply_live_menu_overrides(app: &UiApp, has_pending_edit: bool, live: super::TopChromeLiveViews, nodes: &mut [InWindowMenuNode]) {
                for node in nodes {
                    match node {
                        InWindowMenuNode::Action(item) => {
                            if has_pending_edit && item.command_id == "edit.undo" {
                                item.enabled = true;
                            } else if has_pending_edit && item.command_id == "edit.redo" {
                                item.enabled = false;
                            } else if item.command_id.starts_with("ui.text.")
                                || matches!(
                                    item.command_id.as_str(),
                                    "ui.layout.bringToFront" | "ui.layout.bringForward" | "ui.layout.sendBackward" | "ui.layout.sendToBack"
                                )
                            {
                                item.enabled = effective_menu_item_enabled(&item.command_id, live.ui_command_enabled(app, &item.command_id));
                            }
                        }
                        InWindowMenuNode::Submenu { children, .. } => apply_live_menu_overrides(app, has_pending_edit, live, children),
                        InWindowMenuNode::Separator => {}
                    }
                }
            }
            for sec in &mut built {
                for item in &mut sec.items {
                    if ctx_in.has_pending_edit && item.command_id == "edit.undo" {
                        item.enabled = true;
                    } else if ctx_in.has_pending_edit && item.command_id == "edit.redo" {
                        item.enabled = false;
                    } else if item.command_id.starts_with("ui.text.")
                        || matches!(
                            item.command_id.as_str(),
                            "ui.layout.bringToFront" | "ui.layout.bringForward" | "ui.layout.sendBackward" | "ui.layout.sendToBack"
                        )
                    {
                        item.enabled = effective_menu_item_enabled(&item.command_id, ctx_in.live.ui_command_enabled(app, &item.command_id));
                    }
                }
                apply_live_menu_overrides(app, ctx_in.has_pending_edit, ctx_in.live, &mut sec.nodes);
            }
            let arc = Arc::new(built);
            d.insert_temp(menu_cache_id, CachedMenuBarSections { key: menu_cache_key, sections: Arc::clone(&arc) });
            arc
        });
        let dirty_slot_title = format!("{} •", ctx_in.project_title);
        let (title_galley, _) = layout_single_line_job(ui.painter(), &dirty_slot_title, 220.0, tokens.text_strong, 12.0);
        let desired_title_w = (title_galley.size().x + 12.0).clamp_or_lo(48.0, 220.0);

        let all_menus_w: f32 = sections
            .iter()
            .map(|sec| {
                let (galley, _) = layout_single_line_job(ui.painter(), &sec.title, 96.0, tokens.text_primary, 12.0);
                (galley.size().x + 14.0).clamp_or_lo(32.0, 108.0) + 4.0
            })
            .sum();
        let title_reserve = if total_w >= all_menus_w + desired_title_w + 8.0 { desired_title_w } else { 0.0 };
        let menu_budget = (total_w - title_reserve - if title_reserve > 0.0 { 8.0 } else { 0.0 }).max(54.0);
        render_inline_menu_bar(ui, input, &sections, menu_budget, state, meta, intents);

        let title_slack = (ui.available_width() - 4.0).max(0.0);
        if title_reserve > 0.0 && title_slack >= 48.0 {
            let filler = (ui.available_width() - title_slack.min(desired_title_w)).max(0.0);
            if filler > 0.0 {
                ui.add_space(filler);
            }
            let title_slot_w = title_slack.min(desired_title_w);
            render_single_line_title_badge(ui, tokens, meta, ctx_in.project_title, ctx_in.dirty, title_slot_w);
        }
    });
}

pub(super) fn render_inline_menu_bar(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    sections: &[InWindowMenuSectionParity],
    budget_w: f32,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Tier1BarInput { app, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    if sections.is_empty() {
        return;
    }

    let overflow_lbl = "⋯";
    let overflow_btn_w = 34.0;
    let mut visible_count = 0usize;
    let mut acc_w = 0.0_f32;
    let mut measured_widths = Vec::with_capacity(sections.len());
    for sec in sections {
        let (galley, _) = layout_single_line_job(ui.painter(), &sec.title, 96.0, tokens.text_primary, 12.0);
        measured_widths.push((galley.size().x + 14.0).clamp_or_lo(32.0, 108.0));
    }
    for (idx, w) in measured_widths.iter().enumerate() {
        let has_more_after = idx + 1 < sections.len();
        let reserve = if has_more_after { overflow_btn_w + 4.0 } else { 0.0 };
        if acc_w + *w + reserve <= budget_w {
            acc_w += *w + 4.0;
            visible_count += 1;
        } else {
            break;
        }
    }

    let actual_w = (acc_w + if visible_count < sections.len() { overflow_btn_w } else { 0.0 }).clamp_or_lo(34.0, budget_w);
    let mut first_menu_id: Option<egui::Id> = None;
    ui.allocate_ui(Vec2::new(actual_w, tokens.metrics.min_hit_target_pt), |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (sec, &sec_w) in sections.iter().take(visible_count).zip(measured_widths.iter()) {
                let btn_id =
                    render_top_menu_button(ui, TopMenuButtonSpec { app, tokens, sec, sec_w, enabled, live: ctx_in.live }, state, meta, intents);
                if first_menu_id.is_none() {
                    first_menu_id = Some(btn_id);
                }
            }
            if visible_count < sections.len() {
                let ov_btn = crate::egui_shell::ui_kit::egui_button(ui, overflow_lbl, crate::egui_shell::ui_kit::ButtonRole::Ghost, false)
                    .min_size(Vec2::splat(tokens.metrics.min_hit_target_pt));
                let ov_resp = ui.add_enabled(enabled, ov_btn);
                if first_menu_id.is_none() {
                    first_menu_id = Some(ov_resp.id);
                }
                let ak_lbl = tr(&app.locale, "toolbar.overflow").to_owned();
                ov_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_lbl.clone()));
                meta.record_response(
                    ui,
                    &ov_resp,
                    FrameInspectEntryInput {
                        widget_id: "menu.bar.overflow",
                        role: "menu",
                        label: tr(&app.locale, "toolbar.overflow"),
                        command_id: None,
                        value: None,
                        enabled,
                        disabled_reason: modal_reason(enabled),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if enabled {
                    let mctx = MenuRenderCtx { app, tokens, locale: tokens.locale, live: ctx_in.live };
                    egui::Popup::menu(&ov_resp).show(|ui| {
                        apply_menu_popup_style(ui, mctx.tokens);
                        state.active_in_window_menu = Some(String::from("menu.bar.overflow"));
                        for sec in &sections[visible_count..] {
                            ui.menu_button(&sec.title, |ui| {
                                apply_menu_popup_style(ui, mctx.tokens);
                                render_section_menu_nodes(ui, mctx, &sec.nodes, meta, intents);
                            });
                        }
                    });
                }
            }
        });
    });
    state.first_menu_button_id = first_menu_id;
    handle_menu_bar_keyboard_activation(ui, app, enabled, state);
}

/// Decide whether the in-window menu bar should receive keyboard focus this frame.
///
/// `F10` always activates the menu bar; a lone `Alt` release activates it only when
/// `alt_selects_menu_bar` is explicitly enabled.
#[must_use]
pub const fn should_activate_menu_bar_from_keyboard(f10_pressed: bool, lone_alt_released: bool, alt_selects_menu_bar: bool) -> bool {
    f10_pressed || (lone_alt_released && alt_selects_menu_bar)
}

fn handle_menu_bar_keyboard_activation(ui: &egui::Ui, app: &UiApp, enabled: bool, state: &mut TopChromeEguiState) {
    if !enabled {
        state.alt_tap_armed = false;
        return;
    }
    let text_edit_focused = crate::egui_shell::ui_kit::is_text_edit_focused(ui.ctx());
    let f10_pressed = !text_edit_focused && crate::egui_shell::ui_kit::consume_key_if(ui, enabled, egui::Modifiers::NONE, egui::Key::F10);

    let (alt_held, other_mod_held, any_key_or_pointer) = ui.ctx().input(|i| {
        let m = i.modifiers;
        let other_mod = m.ctrl || m.shift || m.mac_cmd || m.command;
        let any_key = i.events.iter().any(|ev| matches!(ev, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)));
        (m.alt, other_mod, any_key || i.pointer.any_pressed())
    });

    let mut lone_alt_released = false;
    if text_edit_focused || other_mod_held || any_key_or_pointer {
        state.alt_tap_armed = false;
    } else if alt_held {
        state.alt_tap_armed = true;
    } else if state.alt_tap_armed {
        state.alt_tap_armed = false;
        lone_alt_released = true;
    }

    if should_activate_menu_bar_from_keyboard(f10_pressed, lone_alt_released, app.alt_selects_menu_bar)
        && let Some(first_id) = state.first_menu_button_id
    {
        ui.ctx().memory_mut(|m| m.request_focus(first_id));
    }
}

fn render_top_menu_button(
    ui: &mut egui::Ui,
    spec: TopMenuButtonSpec<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> egui::Id {
    let TopMenuButtonSpec { app, tokens, sec, sec_w, enabled, live } = spec;
    let (galley, ellipsized) = layout_single_line_job(ui.painter(), &sec.title, (sec_w - 10.0).max(16.0), tokens.text_primary, 12.0);
    let resp = ui.add_enabled_ui(enabled, |ui| ui.allocate_response(Vec2::new(sec_w, 22.0), Sense::click())).inner;
    let is_open = enabled && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let bg = if is_open {
        tokens.active_bg
    } else if (resp.hovered() || resp.has_focus()) && enabled {
        tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let r = CornerRadius::same(tokens.metrics.radius_md);
    if is_open || ((resp.hovered() || resp.has_focus()) && enabled) {
        let stroke = if resp.has_focus() && !is_open {
            egui::Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
        } else {
            control_stroke(tokens, enabled, false, true)
        };
        ui.painter().rect(resp.rect, r, bg, stroke, StrokeKind::Inside);
    }
    let fg = if enabled { tokens.text_primary } else { tokens.text_disabled };
    ui.painter().with_clip_rect(resp.rect.shrink(3.0)).galley(
        Pos2::new(resp.rect.center().x - galley.size().x * 0.5, resp.rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    let ak_label = sec.title.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, ak_label.clone()));
    if resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &sec.menu_key,
                role: "menu",
                label: &sec.title,
                command_id: None,
                value: Some(json!(is_open)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(sec.title.as_str()),
            },
        );
    }

    if enabled {
        let mctx = MenuRenderCtx { app, tokens, locale: tokens.locale, live };
        egui::Popup::menu(&resp).show(|ui| {
            apply_menu_popup_style(ui, mctx.tokens);
            state.active_in_window_menu = Some(sec.menu_key.clone());
            render_section_menu_nodes(ui, mctx, &sec.nodes, meta, intents);
            let popup_rect = ui.min_rect().intersect(ui.clip_rect()).intersect(meta.viewport_rect);
            if popup_rect.is_positive() {
                let popup_id = ui.scope_id().with(("popup", &sec.menu_key));
                let p_resp = ui.interact(popup_rect, popup_id, Sense::hover());
                let p_lbl = sec.title.clone();
                p_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, p_lbl.clone()));
                record_dropdown_menu_container(
                    meta,
                    DropdownMenuContainerSpec {
                        egui_id: p_resp.id,
                        widget_id: format!("popup.{}", sec.menu_key),
                        label: sec.title.clone(),
                        command_id: None,
                        value: Some(json!(true)),
                        enabled: true,
                        unclipped_rect: ui.min_rect(),
                        clipped_rect: popup_rect,
                    },
                );
            }
        });
    }
    resp.id
}

struct MenuPopupInspect<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    selected: Option<bool>,
    enabled: bool,
}

fn record_menu_popup_response(ui: &egui::Ui, resp: &egui::Response, meta: &mut FrameInspectMeta, spec: MenuPopupInspect<'_>) {
    if !resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        return;
    }
    meta.record_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "menuitem",
            label: spec.label,
            command_id: spec.command_id,
            value: spec.selected.map(|s| json!(s)),
            enabled: spec.enabled,
            disabled_reason: modal_reason(spec.enabled),
            z_layer: ZLayer::DropdownMenu,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn nodes_have_checkable_action(app: &UiApp, live: super::TopChromeLiveViews, nodes: &[InWindowMenuNode]) -> bool {
    nodes.iter().any(|node| matches!(node, InWindowMenuNode::Action(item) if is_menu_action_checked(app, live, &item.command_id).is_some()))
}

fn render_section_menu_nodes(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    nodes: &[InWindowMenuNode],
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let reserve_check_gutter = nodes_have_checkable_action(mctx.app, mctx.live, nodes);
    for node in nodes {
        match node {
            InWindowMenuNode::Action(item) => render_menu_leaf_item(ui, mctx, item, reserve_check_gutter, meta, intents),
            InWindowMenuNode::Separator => {
                ui.separator();
            }
            InWindowMenuNode::Submenu { id, title, children } => {
                let sub_enabled = submenu_has_enabled_action(children);
                let sub_disabled_reason = (!sub_enabled).then(|| submenu_disabled_reason(mctx.app, children)).flatten();
                let sub_title = if reserve_check_gutter { format!("    {title}") } else { title.clone() };
                let sub = ui
                    .add_enabled_ui(sub_enabled, |ui| {
                        ui.menu_button(sub_title, |ui| {
                            apply_menu_popup_style(ui, mctx.tokens);
                            render_section_menu_nodes(ui, mctx, children, meta, intents);
                        })
                    })
                    .inner;
                let sub_resp = show_menu_item_tooltip(
                    &sub.response,
                    mctx.tokens,
                    title,
                    false,
                    TooltipSpec { title, shortcut: None, summary: None, disabled_reason: sub_disabled_reason },
                );
                record_menu_popup_response(
                    ui,
                    &sub_resp,
                    meta,
                    MenuPopupInspect { widget_id: id, label: title, command_id: None, selected: None, enabled: sub_enabled },
                );
            }
        }
    }
}

fn render_menu_leaf_item(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    item: &InWindowMenuItemParity,
    reserve_check_gutter: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let plat_shortcut = (!item.shortcut.is_empty()).then(|| format_shortcut_for_platform(&item.shortcut));
    let disabled_reason = (!item.enabled).then(|| command_disabled_reason_for_app(mctx.app, &item.command_id));
    let sub_trigger_label = if reserve_check_gutter { format!("    {}", item.label) } else { item.label.clone() };
    if let Some(variants) = submenu_variants_for_command(&item.command_id) {
        let sub = ui
            .add_enabled_ui(item.enabled, |ui| {
                ui.menu_button(&sub_trigger_label, |ui| {
                    apply_menu_popup_style(ui, mctx.tokens);
                    for &(v_fallback, variant) in variants {
                        let v_label = localized_submenu_variant_label(mctx.app.locale.as_str(), &item.command_id, variant, v_fallback);
                        let is_selected = is_submenu_variant_selected(mctx.app, &item.command_id, variant);
                        let v_enabled = item.enabled
                            && if item.command_id == "ui.split.toggle" {
                                let doc = mctx.app.document();
                                match variant {
                                    "data_graph" => !doc.data_sheets.is_empty() && !doc.graph_sheets.is_empty(),
                                    "data_results" => !doc.data_sheets.is_empty() && !doc.result_sheets.is_empty(),
                                    "two_up" => {
                                        doc.data_sheets.len() + doc.result_sheets.len() + doc.graph_sheets.len() + doc.layout_sheets.len() >= 2
                                    }
                                    _ => true,
                                }
                            } else {
                                true
                            };
                        let v_disabled_reason = if !v_enabled {
                            disabled_reason
                                .or_else(|| (item.command_id == "ui.split.toggle").then(|| split_variant_disabled_reason(variant)).flatten())
                        } else {
                            None
                        };
                        let selected = is_selected == Some(true);
                        let mut btn = egui_button(ui, v_label, if selected { ButtonRole::Toggle } else { ButtonRole::Ghost }, selected);
                        let opt_shortcut = (!item.shortcut.is_empty()
                            && ((item.command_id == "ui.canvas.applyPreset" && variant == "SingleColumn88mm")
                                || (item.command_id == "ui.split.toggle" && variant == "toggle")))
                            .then(|| format_shortcut_for_platform(&item.shortcut));
                        if let Some(sc) = opt_shortcut.as_deref() {
                            btn = btn.shortcut_text(shortcut_rich_text(mctx.tokens, sc, v_enabled));
                        }
                        let mut resp = ui.add_enabled(v_enabled, btn);
                        resp = show_menu_item_tooltip(
                            &resp,
                            mctx.tokens,
                            v_label,
                            false,
                            TooltipSpec { title: v_label, shortcut: opt_shortcut.as_deref(), summary: None, disabled_reason: v_disabled_reason },
                        );
                        record_menu_popup_response(
                            ui,
                            &resp,
                            meta,
                            MenuPopupInspect {
                                widget_id: &format!("popup.menu.{}.opt.{}", item.command_id, variant),
                                label: v_label,
                                command_id: Some(&item.command_id),
                                selected: is_selected,
                                enabled: v_enabled,
                            },
                        );
                        if resp.clicked() && v_enabled {
                            push_menu_command_intent(mctx.app, &item.command_id, Some(variant), intents);
                            ui.close();
                        }
                    }
                })
            })
            .inner;
        let sub_resp = show_menu_item_tooltip(
            &sub.response,
            mctx.tokens,
            &item.label,
            false,
            TooltipSpec { title: &item.label, shortcut: plat_shortcut.as_deref(), summary: None, disabled_reason },
        );
        record_menu_popup_response(
            ui,
            &sub_resp,
            meta,
            MenuPopupInspect {
                widget_id: &format!("menu.{}", item.command_id),
                label: &item.label,
                command_id: Some(&item.command_id),
                selected: None,
                enabled: item.enabled,
            },
        );
        return;
    }

    if item.command_id == "ui.locale.set" {
        let active_canonical = normalize_locale(mctx.locale);
        const LOCALE_ROW_HEIGHT_PT: f32 = 24.0;
        const LOCALE_VISIBLE_ROWS: f32 = 9.0;
        const LOCALE_ROW_GAP_PT: f32 = 2.0;
        const LOCALE_SCROLL_MAX_H_PT: f32 = LOCALE_VISIBLE_ROWS * LOCALE_ROW_HEIGHT_PT + (LOCALE_VISIBLE_ROWS - 1.0) * LOCALE_ROW_GAP_PT;
        let sub = ui
            .add_enabled_ui(item.enabled, |ui| {
                ui.menu_button(&sub_trigger_label, |ui| {
                    apply_menu_popup_style(ui, mctx.tokens);
                    let scroll_out =
                        egui::ScrollArea::vertical().id_salt("popup.menu.ui.locale.set").max_height(LOCALE_SCROLL_MAX_H_PT).show(ui, |ui| {
                            for (idx, &loc) in BETA_ACTIVE_LOCALES.iter().enumerate() {
                                let canonical = normalize_locale(loc);
                                let caption = locale_picker_label(loc);
                                let is_selected = canonical == active_canonical;
                                let role = if is_selected { ButtonRole::Toggle } else { ButtonRole::Ghost };
                                let btn = egui_button(ui, &caption, role, is_selected).min_size(Vec2::new(0.0, LOCALE_ROW_HEIGHT_PT));
                                let mut opt_resp = ui.add_enabled(item.enabled, btn);
                                opt_resp = show_menu_item_tooltip(
                                    &opt_resp,
                                    mctx.tokens,
                                    &caption,
                                    false,
                                    TooltipSpec { title: &caption, shortcut: None, summary: None, disabled_reason },
                                );
                                record_menu_popup_response(
                                    ui,
                                    &opt_resp,
                                    meta,
                                    MenuPopupInspect {
                                        widget_id: &format!("popup.menu.ui.locale.set.opt.{idx}"),
                                        label: &caption,
                                        command_id: Some("ui.locale.set"),
                                        selected: Some(canonical == active_canonical),
                                        enabled: item.enabled,
                                    },
                                );
                                if opt_resp.clicked() && item.enabled {
                                    push_menu_command_intent(mctx.app, &item.command_id, Some(canonical), intents);
                                    ui.close();
                                }
                            }
                        });
                    let popup_rect = scroll_out.inner_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
                    if popup_rect.is_positive() {
                        let popup_id = ui.scope_id().with("popup.menu.ui.locale.set");
                        let p_resp = ui.interact(popup_rect, popup_id, Sense::hover());
                        let p_lbl = item.label.clone();
                        let p_en = item.enabled;
                        p_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, p_en, p_lbl.clone()));
                        record_dropdown_menu_container(
                            meta,
                            DropdownMenuContainerSpec {
                                egui_id: p_resp.id,
                                widget_id: String::from("popup.menu.ui.locale.set"),
                                label: item.label.clone(),
                                command_id: Some(String::from("ui.locale.set")),
                                value: None,
                                enabled: item.enabled,
                                unclipped_rect: scroll_out.inner_rect,
                                clipped_rect: popup_rect,
                            },
                        );
                    }
                })
            })
            .inner;
        record_menu_popup_response(
            ui,
            &sub.response,
            meta,
            MenuPopupInspect {
                widget_id: "menu.ui.locale.set",
                label: &item.label,
                command_id: Some("ui.locale.set"),
                selected: None,
                enabled: item.enabled,
            },
        );
        return;
    }

    let is_checked = is_menu_action_checked(mctx.app, mctx.live, &item.command_id);
    let display_label = if is_checked == Some(true) {
        format!("✓ {}", item.label)
    } else if reserve_check_gutter {
        format!("    {}", item.label)
    } else {
        item.label.clone()
    };
    let mut btn = egui_button(ui, display_label, ButtonRole::Ghost, false);
    if let Some(sc) = plat_shortcut.as_deref() {
        btn = btn.shortcut_text(shortcut_rich_text(mctx.tokens, sc, item.enabled));
    }
    let mut resp = ui.add_enabled(item.enabled, btn);
    resp = show_menu_item_tooltip(
        &resp,
        mctx.tokens,
        &item.label,
        false,
        TooltipSpec { title: &item.label, shortcut: plat_shortcut.as_deref(), summary: None, disabled_reason },
    );
    record_menu_popup_response(
        ui,
        &resp,
        meta,
        MenuPopupInspect {
            widget_id: &format!("menu.{}", item.command_id),
            label: &item.label,
            command_id: Some(&item.command_id),
            selected: is_checked,
            enabled: item.enabled,
        },
    );
    if resp.clicked() {
        push_menu_command_intent(mctx.app, &item.command_id, None, intents);
        ui.close();
    }
}

pub(super) fn push_menu_command_intent(app: &UiApp, command_id: &str, variant: Option<&str>, intents: &mut PendingUiIntents) {
    if let Some(var) = variant {
        match command_id {
            "ui.theme.set" => intents.push_ui("ui.theme.set", json!({ "mode": var })),
            "ui.locale.set" => intents.push_ui("ui.locale.set", json!({ "locale": var })),
            "ui.previewFilter.set" => intents.push_ui("ui.previewFilter.set", json!({ "filter": var })),
            "ui.workspace.preset" => intents.push_ui("ui.workspace.preset", json!({ "preset": var })),
            "ui.split.toggle" => {
                if var == "toggle" {
                    intents.push_ui("ui.split.toggle", json!({}));
                } else {
                    intents.push_ui("ui.split.toggle", json!({ "preset": var }));
                }
            }
            "ui.canvas.applyPreset" | "graph.applyCanvasPreset" | "layout.applyCanvasPreset" => {
                let mut params = json!({ "preset": var, "resize_mode": "KeepTypographyPt" });
                if let Some(sid) = crate::control_io::host_routing::resolve_renderable_sheet_id(app.document())
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.insert(String::from("sheet_id"), json!(sid.as_str()));
                }
                intents.push_ui("ui.canvas.applyPreset", params);
            }
            other => intents.push_ui(other, json!({ "value": var })),
        }
        return;
    }
    if matches!(command_id, "ui.import.data.open" | "table.importCsv" | "table.importXlsx") {
        intents
            .push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::MenuOrCommand)));
        return;
    }
    if crate::menus::is_desktop_host_routed_command(command_id) {
        intents.push_ui(command_id, json!({}));
        return;
    }
    let is_ui = command_id.starts_with("ui.") || command_id.starts_with("app.");
    match crate::egui_shell::command_palette::resolve_shell_command_route(app, command_id, is_ui) {
        Some(crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { command_id, params }) => {
            intents.push_ui(command_id, params);
        }
        Some(crate::egui_shell::command_palette::PaletteCommandRoute::EngineCommand { command_id, params }) => {
            intents.push_engine(command_id, params);
        }
        Some(crate::egui_shell::command_palette::PaletteCommandRoute::DirectIntent(intent)) => {
            intents.push(intent);
        }
        None => {}
    }
}

#[cfg(test)]
mod menu_bar_activation_tests {
    use super::should_activate_menu_bar_from_keyboard;

    #[test]
    fn f10_always_focuses_menu_bar_while_lone_alt_is_gated_on_preference() {
        assert!(should_activate_menu_bar_from_keyboard(true, false, false));
        assert!(should_activate_menu_bar_from_keyboard(true, false, true));
        assert!(!should_activate_menu_bar_from_keyboard(false, true, false));
        assert!(should_activate_menu_bar_from_keyboard(false, true, true));
        assert!(!should_activate_menu_bar_from_keyboard(false, false, true));
    }
}

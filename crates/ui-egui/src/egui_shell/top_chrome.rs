//! Unified Top Chrome (`28 pt` optional in-window menu bar when `host_draws_menu_bar == false` +
//! `60 pt` fixed action card on a `4 pt` margin, `V4.8`, `R29.9`).

use curvebook_math::SafeClamp;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ChangeGraphTypeState, GraphTypeOption, SplitWorkspaceState};
use crate::egui_shell::command_palette::{commit_unified_search_item, paint_inline_ghost_completion, paint_unified_search_row_content};
use crate::egui_shell::graph_modals::{active_graph_type_option_id, paint_graph_type_thumbnail};
use crate::egui_shell::icons::{ICON_INLINE_PT, ICON_TEXT_PT, ICON_TOOLBAR_PT, IconId, IconWeight, paint_icon_at};
use crate::egui_shell::inspect_bridge::HybridCoexistenceDecision;
use crate::egui_shell::top_bar_fit::{
    ActionStripSlot, InlineGalleryFitSpec, InlineGalleryMode, SearchVisibility, UnifiedToolbarFitInput, fit_unified_toolbar_with_gallery,
};
use crate::egui_shell::trailing_studio::{apply_graph_palette_intent, graph_palette_short_label};
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, ButtonRole, GalleryItemSpec, GalleryMoreSpec, GalleryWellSpec,
    InteractiveChromeSpec, LinkButtonSpec, PopoverGallerySpec, ToolbarActionSpec, TooltipSpec, action_menu_popup, control_stroke, egui_button,
    link_button, measure_inline_gallery_width, measure_toolbar_action_width, paint_interactive_chrome_with_focus, paint_rect_snapped,
    popover_gallery, render_gallery_well, show_tooltip, show_tooltip_for_control, toolbar_action_button,
};
use crate::egui_shell::{
    ActionRank, FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, ResponsiveShellLayout, Tokens, UiIntent,
    rgba8_to_color32,
};
use crate::i18n::{LOCALES, locale_picker_label, normalize_locale};
use crate::inspect::ZLayer;
use crate::interaction::resolve_result_sheet_for_shortcut;
use crate::menus::{
    CommandTooltip, CuratedMenuNode, command_disabled_reason_for_app, command_tooltip, curated_menu_bar, default_command_action_rank,
    format_shortcut_for_platform,
};
use crate::search_engine::{SearchRecents, UnifiedSearchAction, compute_ghost_completion, query_unified};
use crate::tr;
use curvebook_doc::{AnalysisKind, InfoSheet, MultivariateSpec, SheetId, TableArchetype};
use curvebook_palette::PaletteId;

fn next_unused_constant_name(info: &InfoSheet) -> String {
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
        "ui.split.toggle" => Some(&[
            ("Split Workspace", "toggle"),
            ("Data + Graph", "data_graph"),
            ("Data + Results", "data_results"),
            ("2-Up", "two_up"),
        ]),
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

fn localized_submenu_variant_label<'a>(locale: &str, command_id: &str, variant: &str, fallback: &'a str) -> &'a str {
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

/// Persistent `egui_shell` top chrome state (split/overflow popups, inline search, and active in-window menu).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TopChromeEguiState {
    pub split_menu_open: bool,
    pub overflow_menu_open: bool,
    pub palette_gallery_open: bool,
    pub active_in_window_menu: Option<String>,
    pub search_query: String,
    pub search_dropdown_open: bool,
    pub search_selected_index: usize,
    pub traffic_light_inset_override_pt: Option<f32>,
    pub titlebar_double_click_override: Option<curvebook_platform::MacosTitlebarDoubleClickAction>,
}

impl TopChromeEguiState {
    fn close_all_popups(&mut self) {
        self.split_menu_open = false;
        self.overflow_menu_open = false;
        self.palette_gallery_open = false;
        self.active_in_window_menu = None;
        self.search_dropdown_open = false;
    }

    fn close_menus_keep_search(&mut self) {
        self.split_menu_open = false;
        self.overflow_menu_open = false;
        self.palette_gallery_open = false;
        self.active_in_window_menu = None;
    }
}

/// Render context bundle for [`render_top_chrome`] (`<= 7` function arguments).
#[derive(Debug, Clone, Copy)]
pub struct TopChromeContext<'a> {
    pub tokens: &'a Tokens,
    pub decision: &'a HybridCoexistenceDecision,
    pub layout: ResponsiveShellLayout,
    pub launcher_open: bool,
    pub host_draws_menu_bar: bool,
    pub is_fullscreen: bool,
    pub is_maximized: bool,
    pub project_title: &'a str,
    pub dirty: bool,
    pub has_pending_edit: bool,
    pub layout_dpi: u16,
    pub search_recents: &'a SearchRecents,
}

/// Per-frame geometry & popup report emitted by [`render_top_chrome`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TopChromeFrameReport {
    pub tier1_rect_pt: Option<egui::Rect>,
    pub tier2_rect_pt: Option<egui::Rect>,
    pub total_height_pt: f32,
    pub overflow_item_count: usize,
    pub menu_popup_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tier2SheetContext {
    EmptyWorkspace,
    DataStructured,
    DataMultipleVariables,
    InfoSheet,
    ResultSheet,
    GraphSheet,
    LayoutSheet,
}

#[derive(Debug, Clone)]
struct Tier2ActionSpec {
    widget_id: String,
    icon: IconId,
    group: u8,
    label: String,
    shortcut: String,
    tooltip: String,
    command_id: String,
    params: Value,
    is_engine: bool,
    enabled: bool,
    disabled_reason: Option<String>,
    primary: bool,
    rank: ActionRank,
    retarget_sheet_id: Option<SheetId>,
}

#[derive(Debug, Clone, Copy)]
struct Tier1PopupsInput<'a> {
    app: &'a UiApp,
    tokens: &'a Tokens,
    enabled: bool,
    search_recents: &'a SearchRecents,
}

#[derive(Clone, Copy)]
struct Tier1BarInput<'a> {
    app: &'a UiApp,
    ctx_in: TopChromeContext<'a>,
    enabled: bool,
}

#[derive(Default)]
struct Tier1Anchors {
    split: Option<Rect>,
    search_capsule: Option<Rect>,
    palette_gallery: Option<Rect>,
}

#[derive(Default)]
struct Tier2OverflowState {
    items: Vec<Tier2ActionSpec>,
    anchor: Option<Rect>,
}

#[derive(Clone, Copy)]
struct TopMenuButtonSpec<'a> {
    app: &'a UiApp,
    tokens: &'a Tokens,
    sec: &'a InWindowMenuSectionParity,
    sec_w: f32,
    enabled: bool,
}

#[derive(Clone, Copy)]
struct MenuRenderCtx<'a> {
    app: &'a UiApp,
    tokens: &'a Tokens,
    locale: &'a str,
}

struct Tier2ActionInput<'a> {
    widget_id: &'a str,
    icon: IconId,
    group: u8,
    label: &'a str,
    command_id: &'a str,
    params: Value,
    enabled: bool,
    disabled_reason: Option<&'a str>,
    primary: bool,
}

fn paint_bar_bottom_divider(ui: &egui::Ui, rect: Rect, tokens: &Tokens) {
    super::ui_kit::paint_hline_snapped(
        ui.painter(),
        rect.left(),
        rect.right(),
        rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
}

struct DropdownMenuContainerSpec {
    egui_id: Id,
    widget_id: String,
    label: String,
    command_id: Option<String>,
    value: Option<Value>,
    enabled: bool,
    unclipped_rect: Rect,
    clipped_rect: Rect,
}

fn record_dropdown_menu_container(meta: &mut FrameInspectMeta, spec: DropdownMenuContainerSpec) {
    meta.record(FrameInspectNodeMeta {
        egui_id: spec.egui_id,
        accesskit_id: spec.egui_id.accesskit_id(),
        widget_id: spec.widget_id,
        role: String::from("menu"),
        label: spec.label,
        command_id: spec.command_id,
        value: spec.value,
        enabled: spec.enabled,
        disabled_reason: None,
        unclipped_rect: spec.unclipped_rect,
        clipped_rect: spec.clipped_rect,
        z_layer: ZLayer::DropdownMenu,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });
}

/// Render optional in-window menu bar (`28 pt`, strictly when `!host_draws_menu_bar`) and the
/// unified toolbar (`38 pt`) cleanly (`R20.9` + `R20.18`).
///
/// Preserves exact widget IDs (`toolbar.home`, `toolbar.new`, `toolbar.undo`, `toolbar.redo`,
/// `toolbar.command_palette`, `toolbar.search_input`, `toolbar.split`, `toolbar.analyze`,
/// `toolbar.edit_params`, `toolbar.overflow`).
pub fn render_top_chrome(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut TopChromeEguiState,
    ctx_in: TopChromeContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> TopChromeFrameReport {
    let mut report = TopChromeFrameReport::default();
    if ctx_in.layout.top_chrome_h_pt <= 0.0 {
        state.close_all_popups();
        return report;
    }

    let tokens = ctx_in.tokens;
    let _ = ctx_in.decision.modal_surface;
    let enabled = !ctx_in.decision.modal_backdrop_active;
    if !enabled {
        state.close_all_popups();
    }

    let show_menu_bar = !ctx_in.host_draws_menu_bar && ctx_in.layout.tier1_app_bar_h_pt > 0.0;
    let show_macos_top_strip = ctx_in.host_draws_menu_bar && ctx_in.layout.tier1_app_bar_h_pt > 0.0;
    let tier1_h = if show_menu_bar {
        ctx_in.layout.tier1_app_bar_h_pt.max(24.0)
    } else if show_macos_top_strip {
        ctx_in.layout.tier1_app_bar_h_pt.max(tokens.metrics.min_toolbar_target_pt)
    } else {
        0.0
    };
    let tier2_h = ctx_in.layout.tier2_action_strip_h_pt.max(tokens.metrics.min_toolbar_target_pt);
    let bar_input = Tier1BarInput { app, ctx_in, enabled };
    let mut tier1_anchors = Tier1Anchors::default();
    let mut tier2_overflow = Tier2OverflowState::default();

    let panel_resp = egui::Panel::top("egui_shell.top_chrome")
        .exact_size(tier1_h + tier2_h)
        .frame(egui::Frame::NONE.fill(tokens.surface_backdrop).inner_margin(egui::Margin::ZERO))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if show_menu_bar {
                let tier1_resp = ui.allocate_ui(Vec2::new(ui.available_width(), tier1_h), |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), tier1_h));
                    #[allow(clippy::cast_possible_truncation)]
                    let h_pad = tokens.metrics.space_md as i8;
                    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(h_pad, 0)).show(ui, |ui| {
                        render_tier1_menu_bar(ui, bar_input, state, meta, intents);
                    });
                });
                report.tier1_rect_pt = Some(tier1_resp.response.rect);
                paint_bar_bottom_divider(ui, tier1_resp.response.rect, tokens);
            } else if show_macos_top_strip {
                state.active_in_window_menu = None;
                let tier1_resp = ui.allocate_ui(Vec2::new(ui.available_width(), tier1_h), |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), tier1_h));
                    render_macos_top_strip(ui, bar_input, state, &mut tier1_anchors, meta, intents);
                });
                report.tier1_rect_pt = Some(tier1_resp.response.rect);
                paint_bar_bottom_divider(ui, tier1_resp.response.rect, tokens);
            } else {
                state.active_in_window_menu = None;
                report.tier1_rect_pt = None;
            }

            let tier2_resp = ui.allocate_ui(Vec2::new(ui.available_width(), tier2_h), |ui| {
                // V4.8 / Decision B: fixed 60 pt action card on a 4 pt backdrop margin above and below
                // (`3 pt` padding + `20 pt` icon + `2 pt` gap + `2 x 16 pt` label lines + `3 pt` padding).
                #[allow(clippy::cast_possible_truncation)]
                let outer_pad = tokens.metrics.card_margin as i8;
                #[allow(clippy::cast_possible_truncation)]
                let card_pad_x = tokens.metrics.space_xs as i8;
                let card_pad_y: i8 = 3;
                let inner_h = (tier2_h - f32::from(outer_pad) * 2.0 - f32::from(card_pad_y) * 2.0).max(tokens.metrics.min_toolbar_target_pt);
                egui::Frame::NONE.inner_margin(egui::Margin::same(outer_pad)).show(ui, |ui| {
                    let card_margin = egui::Margin::symmetric(card_pad_x, card_pad_y);
                    super::ui_kit::show_card_frame(
                        ui,
                        tokens,
                        card_margin,
                        CornerRadius::same(tokens.metrics.radius_lg),
                        tokens.elevation_strip,
                        |ui| {
                            ui.set_height(inner_h);
                            ui.set_min_height(inner_h);
                            render_unified_toolbar(ui, bar_input, state, &mut tier1_anchors, &mut tier2_overflow, meta, intents);
                        },
                    );
                });
            });
            report.tier2_rect_pt = Some(tier2_resp.response.rect);
        });

    report.total_height_pt = panel_resp.response.rect.height();
    report.overflow_item_count = tier2_overflow.items.len();
    if tier2_overflow.items.is_empty() {
        state.overflow_menu_open = false;
    }
    if detect_tier2_context(app) != Tier2SheetContext::GraphSheet {
        state.palette_gallery_open = false;
    }

    let popup_ctx = Tier1PopupsInput { app, tokens, enabled, search_recents: ctx_in.search_recents };
    if state.search_dropdown_open
        && enabled
        && let Some(anchor) = tier1_anchors.search_capsule
    {
        render_inline_search_dropdown(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
    }
    if state.split_menu_open
        && let Some(anchor) = tier1_anchors.split
    {
        render_split_preset_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
    }
    if state.palette_gallery_open && enabled {
        let anchor = tier1_anchors
            .palette_gallery
            .or_else(|| tier2_overflow.anchor.filter(|_| tier2_overflow.items.iter().any(|act| act.widget_id == "toolbar.graph_palette")));
        if let Some(anchor) = anchor {
            render_palette_gallery_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
        } else {
            state.palette_gallery_open = false;
        }
    }
    if state.overflow_menu_open
        && let Some(anchor) = tier2_overflow.anchor
        && !tier2_overflow.items.is_empty()
    {
        render_tier2_overflow_popup(ui.ctx(), &popup_ctx, state, &tier2_overflow.items, anchor, meta, intents);
    }

    report.menu_popup_open = state.active_in_window_menu.is_some()
        || state.split_menu_open
        || state.overflow_menu_open
        || state.palette_gallery_open
        || state.search_dropdown_open;
    report
}

fn render_tier1_menu_bar(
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
        let mut sections = collect_in_window_menu_sections(app);
        if ctx_in.has_pending_edit {
            fn override_pending_undo_redo(nodes: &mut [InWindowMenuNode]) {
                for node in nodes {
                    match node {
                        InWindowMenuNode::Action(item) => {
                            if item.command_id == "edit.undo" {
                                item.enabled = true;
                            } else if item.command_id == "edit.redo" {
                                item.enabled = false;
                            }
                        }
                        InWindowMenuNode::Submenu { children, .. } => override_pending_undo_redo(children),
                        InWindowMenuNode::Separator => {}
                    }
                }
            }
            for sec in &mut sections {
                for item in &mut sec.items {
                    if item.command_id == "edit.undo" {
                        item.enabled = true;
                    } else if item.command_id == "edit.redo" {
                        item.enabled = false;
                    }
                }
                override_pending_undo_redo(&mut sec.nodes);
            }
        }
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

fn render_inline_menu_bar(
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
    ui.allocate_ui(Vec2::new(actual_w, tokens.metrics.min_hit_target_pt), |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (sec, &sec_w) in sections.iter().take(visible_count).zip(measured_widths.iter()) {
                render_top_menu_button(ui, TopMenuButtonSpec { app, tokens, sec, sec_w, enabled }, state, meta, intents);
            }
            if visible_count < sections.len() {
                let ov_btn = egui::Button::new(overflow_lbl)
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::splat(tokens.metrics.min_hit_target_pt));
                let ov_resp = ui.add_enabled(enabled, ov_btn);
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
                    let mctx = MenuRenderCtx { app, tokens, locale: tokens.locale };
                    egui::Popup::menu(&ov_resp).show(|ui| {
                        state.active_in_window_menu = Some(String::from("menu.bar.overflow"));
                        for sec in &sections[visible_count..] {
                            ui.menu_button(&sec.title, |ui| {
                                render_section_menu_nodes(ui, mctx, &sec.nodes, meta, intents);
                            });
                        }
                    });
                }
            }
        });
    });
}

fn render_top_menu_button(
    ui: &mut egui::Ui,
    spec: TopMenuButtonSpec<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let TopMenuButtonSpec { app, tokens, sec, sec_w, enabled } = spec;
    let (galley, ellipsized) = layout_single_line_job(ui.painter(), &sec.title, (sec_w - 10.0).max(16.0), tokens.text_primary, 12.0);
    let resp = ui.add_enabled_ui(enabled, |ui| ui.allocate_response(Vec2::new(sec_w, 22.0), Sense::click())).inner;
    let is_open = enabled && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let bg = if is_open {
        tokens.active_bg
    } else if resp.hovered() && enabled {
        tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let r = CornerRadius::same(tokens.metrics.radius_md);
    if is_open || (resp.hovered() && enabled) {
        ui.painter().rect(resp.rect, r, bg, control_stroke(tokens, enabled, false, true), StrokeKind::Inside);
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
        let mctx = MenuRenderCtx { app, tokens, locale: tokens.locale };
        egui::Popup::menu(&resp).show(|ui| {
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

fn render_section_menu_nodes(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    nodes: &[InWindowMenuNode],
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    for node in nodes {
        match node {
            InWindowMenuNode::Action(item) => render_menu_leaf_item(ui, mctx, item, meta, intents),
            InWindowMenuNode::Separator => {
                ui.separator();
            }
            InWindowMenuNode::Submenu { id, title, children } => {
                let sub = ui.menu_button(title, |ui| {
                    render_section_menu_nodes(ui, mctx, children, meta, intents);
                });
                record_menu_popup_response(
                    ui,
                    &sub.response,
                    meta,
                    MenuPopupInspect { widget_id: id, label: title, command_id: None, selected: None, enabled: true },
                );
            }
        }
    }
}

fn render_menu_leaf_item(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    item: &InWindowMenuItemParity,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    // R20.21 Locked Decision #13: GUI tooltips surface CommandTooltip.summary only (preserving .beginner for MCP/docs).
    let plat_shortcut = (!item.shortcut.is_empty()).then(|| format_shortcut_for_platform(&item.shortcut));
    let summary = (!item.summary.trim().is_empty()).then_some(item.summary.as_str());
    let disabled_reason = (!item.enabled).then(|| command_disabled_reason_for_app(mctx.app, &item.command_id));
    if let Some(variants) = submenu_variants_for_command(&item.command_id) {
        let sub = ui
            .add_enabled_ui(item.enabled, |ui| {
                ui.menu_button(&item.label, |ui| {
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
                        let mut btn = egui_button(
                            ui,
                            v_label,
                            if is_selected == Some(true) { ButtonRole::Toggle } else { ButtonRole::Secondary },
                            is_selected == Some(true),
                        );
                        let opt_shortcut = (!item.shortcut.is_empty()
                            && ((item.command_id == "ui.canvas.applyPreset" && variant == "SingleColumn88mm")
                                || (item.command_id == "ui.split.toggle" && variant == "toggle")))
                            .then(|| format_shortcut_for_platform(&item.shortcut));
                        if let Some(sc) = opt_shortcut.as_deref() {
                            btn = btn.shortcut_text(sc);
                        }
                        let mut resp = ui.add_enabled(v_enabled, btn);
                        resp = show_tooltip_for_control(
                            &resp,
                            mctx.tokens,
                            v_label,
                            false,
                            TooltipSpec { title: v_label, shortcut: opt_shortcut.as_deref(), summary, disabled_reason },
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
        record_menu_popup_response(
            ui,
            &sub.response,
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
        let sub = ui
            .add_enabled_ui(item.enabled, |ui| {
                ui.menu_button(&item.label, |ui| {
                    let scroll_out = egui::ScrollArea::vertical().id_salt("popup.menu.ui.locale.set").max_height(240.0).show(ui, |ui| {
                        for (idx, &loc) in LOCALES.iter().enumerate() {
                            let canonical = normalize_locale(loc);
                            let caption = locale_picker_label(loc);
                            let mut opt_resp = ui.add_enabled(item.enabled, egui_button(ui, &caption, ButtonRole::Secondary, false));
                            opt_resp = show_tooltip_for_control(
                                &opt_resp,
                                mctx.tokens,
                                &caption,
                                false,
                                TooltipSpec { title: &caption, shortcut: None, summary, disabled_reason },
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

    let mut btn = egui_button(ui, &item.label, ButtonRole::Secondary, false);
    if let Some(sc) = plat_shortcut.as_deref() {
        btn = btn.shortcut_text(sc);
    }
    let mut resp = ui.add_enabled(item.enabled, btn);
    resp = show_tooltip_for_control(
        &resp,
        mctx.tokens,
        &item.label,
        false,
        TooltipSpec { title: &item.label, shortcut: plat_shortcut.as_deref(), summary, disabled_reason },
    );
    record_menu_popup_response(
        ui,
        &resp,
        meta,
        MenuPopupInspect {
            widget_id: &format!("menu.{}", item.command_id),
            label: &item.label,
            command_id: Some(&item.command_id),
            selected: None,
            enabled: item.enabled,
        },
    );
    if resp.clicked() {
        push_menu_command_intent(mctx.app, &item.command_id, None, intents);
        ui.close();
    }
}

fn push_menu_command_intent(app: &UiApp, command_id: &str, variant: Option<&str>, intents: &mut PendingUiIntents) {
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
    match super::command_palette::resolve_shell_command_route(app, command_id, is_ui) {
        Some(super::command_palette::PaletteCommandRoute::UiCommand { command_id, params }) => {
            intents.push_ui(command_id, params);
        }
        Some(super::command_palette::PaletteCommandRoute::EngineCommand { command_id, params }) => {
            intents.push_engine(command_id, params);
        }
        Some(super::command_palette::PaletteCommandRoute::DirectIntent(intent)) => {
            intents.push(intent);
        }
        None => {}
    }
}

#[derive(Clone, Copy)]
struct UnifiedRightGroupSpec<'a> {
    input: Tier1BarInput<'a>,
    search_vis: SearchVisibility,
    split_toggle: bool,
}

fn render_unified_right_group(
    ui: &mut egui::Ui,
    spec: UnifiedRightGroupSpec<'_>,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let UnifiedRightGroupSpec { input: Tier1BarInput { app, ctx_in, enabled }, search_vis, split_toggle } = spec;
    let tokens = ctx_in.tokens;
    if !matches!(search_vis, SearchVisibility::Hidden) {
        let base_label = tr(&app.locale, "toolbar.palette");
        let plat_shortcut = format_shortcut_for_platform(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"));
        let selected = matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
        let tip_text = command_tooltip(app, "ui.palette.open").map(|t| t.summary).unwrap_or("");
        match search_vis {
            SearchVisibility::Field => {
                let capsule_rect = render_inline_search_capsule(
                    ui,
                    InlineSearchCapsuleSpec {
                        app,
                        tokens,
                        search_recents: ctx_in.search_recents,
                        base_label,
                        plat_shortcut: &plat_shortcut,
                        tip_text,
                        selected,
                        enabled,
                    },
                    state,
                    meta,
                    intents,
                );
                anchors.search_capsule = Some(capsule_rect);
            }
            SearchVisibility::Icon | SearchVisibility::Hidden => {
                state.search_dropdown_open = false;
                let pal_resp = render_command_palette_icon_button(
                    ui,
                    tokens,
                    meta,
                    CommandPaletteIconSpec { label: base_label, shortcut: &plat_shortcut, summary: tip_text, selected, enabled },
                );
                if pal_resp.clicked() && enabled {
                    state.close_all_popups();
                    intents.push(UiIntent::SetPaletteOpen { open: true });
                }
            }
        }
    } else {
        state.search_dropdown_open = false;
    }

    if split_toggle {
        let split_sc = app.shortcuts.active_combo("ui.split.toggle").filter(|s| !s.trim().is_empty()).map(format_shortcut_for_platform);
        let selected = app.split.enabled || state.split_menu_open;
        let split_resp = render_split_icon_button(
            ui,
            tokens,
            meta,
            SplitIconSpec { shortcut: split_sc.as_deref(), summary: tr(&app.locale, "tooltip.split.summary"), selected, enabled },
        );
        anchors.split = Some(split_resp.rect);
        if split_resp.clicked() && enabled {
            let next = !state.split_menu_open;
            state.close_all_popups();
            state.split_menu_open = next;
        }
    }
}

#[derive(Clone, Copy)]
struct InlineSearchCapsuleSpec<'a> {
    app: &'a UiApp,
    tokens: &'a Tokens,
    search_recents: &'a SearchRecents,
    base_label: &'a str,
    plat_shortcut: &'a str,
    tip_text: &'a str,
    selected: bool,
    enabled: bool,
}

fn render_inline_search_capsule(
    ui: &mut egui::Ui,
    spec: InlineSearchCapsuleSpec<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> Rect {
    let InlineSearchCapsuleSpec { app, tokens, search_recents, base_label, plat_shortcut, tip_text, selected, enabled } = spec;
    let search_input_id = Id::unique("egui_shell.toolbar.search_input");
    let input_focused = ui.ctx().memory(|m| m.focused()) == Some(search_input_id);

    if enabled && (state.search_dropdown_open || input_focused) {
        consume_inline_search_keys(ui.ctx(), app, state, search_recents, search_input_id, intents);
    }

    let sc_font_pt = crate::egui_shell::fonts::SHORTCUT_PILL_FONT_PT;
    let (sc_galley, _) = layout_single_line_job(ui.painter(), plat_shortcut, 64.0, tokens.text_muted, sc_font_pt);
    let kbd_btn_w = (sc_galley.size().x + 12.0).clamp_or_lo(32.0, 68.0);
    let capsule_w = SEARCH_CAPSULE_W_PT;
    let capsule_h = tokens.metrics.min_toolbar_target_pt;
    let input_w = (capsule_w - kbd_btn_w - 10.0).max(72.0);

    let frame_stroke = if input_focused && enabled {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else {
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.input_border)
    };
    let frame_fill = if enabled { tokens.surface_card } else { tokens.panel_bg };

    let capsule_resp = egui::Frame::NONE
        .fill(frame_fill)
        .stroke(frame_stroke)
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.set_height(capsule_h - 4.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let prev_query = state.search_query.clone();
                let edit_resp = ui.add_enabled(
                    enabled,
                    super::ui_kit::singleline_text_edit(&mut state.search_query)
                        .id(search_input_id)
                        .frame(egui::Frame::NONE)
                        .hint_text("Search sheets, analyses, commands")
                        .desired_width(input_w)
                        .min_size(Vec2::new(input_w, (capsule_h - 4.0).max(tokens.metrics.min_hit_target_pt))),
                );
                if enabled && (edit_resp.gained_focus() || edit_resp.changed() || edit_resp.clicked()) {
                    state.close_menus_keep_search();
                    state.search_dropdown_open = true;
                }
                if state.search_query != prev_query {
                    state.search_selected_index = 0;
                }
                if enabled && !state.search_query.is_empty() && (edit_resp.has_focus() || state.search_dropdown_open) {
                    let top_hits = query_unified(app, &state.search_query, 1, search_recents);
                    if let Some(suffix) = compute_ghost_completion(&state.search_query, top_hits.first()) {
                        paint_inline_ghost_completion(ui, &edit_resp, &state.search_query, &suffix, tokens);
                    }
                }
                meta.record_response(
                    ui,
                    &edit_resp,
                    FrameInspectEntryInput {
                        widget_id: "toolbar.search_input",
                        role: "textbox",
                        label: "Search sheets, analyses, commands",
                        command_id: None,
                        value: Some(json!(state.search_query)),
                        enabled,
                        disabled_reason: modal_reason(enabled),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );

                let pill_h = (capsule_h - tokens.metrics.space_md).max(20.0);
                let (pal_rect, mut pal_resp) =
                    ui.allocate_exact_size(Vec2::new(kbd_btn_w, pill_h), if enabled { Sense::click() } else { Sense::hover() });
                if !enabled {
                    pal_resp = pal_resp.on_hover_cursor(egui::CursorIcon::Default);
                }
                let pill_radius = CornerRadius::same(tokens.metrics.radius_sm);
                paint_interactive_chrome_with_focus(
                    ui,
                    pal_rect,
                    tokens,
                    InteractiveChromeSpec {
                        radius: pill_radius,
                        base_bg: Color32::TRANSPARENT,
                        base_border: matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast).then_some(tokens.border),
                        hovered: pal_resp.hovered(),
                        selected,
                        pressed: pal_resp.is_pointer_button_down_on(),
                        enabled,
                    },
                    pal_resp.has_focus(),
                );
                let pill_fg = if !enabled {
                    tokens.text_disabled
                } else if selected {
                    tokens.text_strong
                } else {
                    tokens.text_muted
                };
                let (pill_galley, _) = layout_single_line_job(ui.painter(), plat_shortcut, (kbd_btn_w - 6.0).max(16.0), pill_fg, sc_font_pt);
                let pill_y = super::ui_kit::centered_singleline_text_y(pal_rect, &pill_galley);
                ui.painter().with_clip_rect(pal_rect.shrink(1.0)).galley(
                    Pos2::new(pal_rect.center().x - pill_galley.size().x * 0.5, pill_y),
                    pill_galley,
                    pill_fg,
                );
                let pal_resp = show_tooltip(
                    &pal_resp,
                    tokens,
                    TooltipSpec {
                        title: base_label,
                        shortcut: Some(plat_shortcut),
                        summary: (!tip_text.is_empty()).then_some(tip_text),
                        disabled_reason: modal_reason(enabled),
                    },
                );
                let ak_lbl = base_label.to_owned();
                pal_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_lbl.clone()));
                meta.record_response(
                    ui,
                    &pal_resp,
                    FrameInspectEntryInput {
                        widget_id: "toolbar.command_palette",
                        role: "button",
                        label: base_label,
                        command_id: Some("ui.palette.open"),
                        value: Some(json!(selected)),
                        enabled,
                        disabled_reason: modal_reason(enabled),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if pal_resp.clicked() && enabled {
                    let carry = state.search_query.clone();
                    state.close_all_popups();
                    if carry.is_empty() {
                        intents.push(UiIntent::SetPaletteOpen { open: true });
                    } else {
                        intents.push(UiIntent::OpenPaletteWithQuery { query: carry });
                    }
                }
            });
        });

    capsule_resp.response.rect
}

fn consume_inline_search_keys(
    ctx: &egui::Context,
    app: &UiApp,
    state: &mut TopChromeEguiState,
    search_recents: &SearchRecents,
    search_input_id: Id,
    intents: &mut PendingUiIntents,
) {
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.search_dropdown_open = false;
        ctx.memory_mut(|m| m.surrender_focus(search_input_id));
        return;
    }
    let items = query_unified(app, &state.search_query, 10, search_recents);
    if !items.is_empty() && state.search_selected_index >= items.len() {
        state.search_selected_index = items.len() - 1;
    }
    if let Some(suffix) = compute_ghost_completion(&state.search_query, items.first())
        && !suffix.is_empty()
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab))
    {
        state.search_query.push_str(&suffix);
        state.search_selected_index = 0;
        return;
    }
    if !items.is_empty() {
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
            state.search_selected_index = (state.search_selected_index + 1) % items.len();
            state.search_dropdown_open = true;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
            state.search_selected_index = if state.search_selected_index == 0 { items.len() - 1 } else { state.search_selected_index - 1 };
            state.search_dropdown_open = true;
        }
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        && let Some(item) = items.get(state.search_selected_index)
        && item.enabled
    {
        commit_unified_search_item(app, item, intents);
        state.search_dropdown_open = false;
        state.search_query.clear();
        ctx.memory_mut(|m| m.surrender_focus(search_input_id));
    }
}

fn render_inline_search_dropdown(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let items = query_unified(input.app, &state.search_query, 10, input.search_recents);
    if items.is_empty() {
        state.search_selected_index = 0;
    } else if state.search_selected_index >= items.len() {
        state.search_selected_index = items.len() - 1;
    }

    let screen = ctx.content_rect();
    let tokens = input.tokens;
    let plat_shortcut = format_shortcut_for_platform(input.app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"));
    let footer_label = format!("Open full search ({plat_shortcut})");
    let empty_label = "No matching sheets, analyses, or commands.";
    let measured_w = ctx.fonts_mut(|f| {
        let title_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
        let small_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let mut max_w = f.layout_no_wrap(footer_label.clone(), small_font.clone(), tokens.text_primary).size().x.ceil() + 24.0;
        if items.is_empty() {
            max_w = max_w.max(f.layout_no_wrap(empty_label.to_owned(), title_font.clone(), tokens.text_muted).size().x.ceil() + 24.0);
        } else {
            for item in &items {
                let bw =
                    (f.layout_no_wrap(item.category_badge.clone(), small_font.clone(), tokens.text_primary).size().x + 10.0).clamp_or_lo(42.0, 72.0);
                let tw = f.layout_no_wrap(item.title.clone(), title_font.clone(), tokens.text_strong).size().x.ceil();
                let sw = if item.subtitle.is_empty() {
                    0.0
                } else {
                    f.layout_no_wrap(format!("· {}", item.subtitle), small_font.clone(), tokens.text_muted).size().x.ceil() + 8.0
                };
                let scw = if item.shortcut.is_empty() {
                    0.0
                } else {
                    let psc = format_shortcut_for_platform(&item.shortcut);
                    f.layout_no_wrap(psc, small_font.clone(), tokens.text_muted).size().x.ceil() + 18.0
                };
                max_w = max_w.max(bw + tw + sw + scw + 36.0);
            }
        }
        max_w
    });
    let max_popup_w = (screen.width() - 16.0).clamp_or_lo(180.0, 420.0);
    let min_popup_w = 180.0_f32.min(max_popup_w);
    let popup_w = (measured_w + 14.0).ceil().clamp_or_lo(min_popup_w, max_popup_w);
    let inner_w = (popup_w - 14.0).max(120.0);
    let desired_y = (anchor.bottom() + 4.0).clamp_or_lo(screen.top() + 4.0, (screen.bottom() - 84.0).max(screen.top() + 4.0));
    let avail_below = (screen.bottom() - desired_y - 4.0).max(80.0);
    let est_h = (if items.is_empty() { 64.0 } else { (items.len() as f32) * 32.0 + 44.0 }).min(avail_below);
    let max_list_h = (avail_below - 48.0).max(48.0);
    let desired_x = (anchor.right() - popup_w).clamp_or_lo(screen.left() + 4.0, (screen.right() - popup_w - 4.0).max(screen.left() + 4.0));

    // popup-size-exempt: bounded live-search results popover with custom badge/subtitle rows and explicit set_width
    let area_resp = egui::Area::new(Id::unique("egui_shell.toolbar.search_dropdown"))
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .default_size(Vec2::new(popup_w, est_h))
        .fade_in(false)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            #[allow(clippy::cast_possible_truncation)]
            let pad = tokens.metrics.space_md as i8;
            let row_radius = super::ui_kit::nested_corner_radius(tokens.metrics.radius_lg, tokens.metrics.space_md, tokens);
            super::ui_kit::show_float_frame(ui, tokens, egui::Margin::same(pad), CornerRadius::same(tokens.metrics.radius_lg), |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                if items.is_empty() {
                    ui.colored_label(tokens.text_muted, empty_label);
                } else {
                    super::ui_kit::apply_platform_scroll_style(ui, tokens);
                    egui::ScrollArea::vertical().id_salt("toolbar.search_scroll").max_height(max_list_h).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(inner_w);
                        for (idx, item) in items.iter().enumerate() {
                            let is_selected = idx == state.search_selected_index;
                            let row_w = inner_w;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(row_w, 30.0), if item.enabled { Sense::click() } else { Sense::hover() });
                            let bg = if !item.enabled {
                                Color32::TRANSPARENT
                            } else if is_selected {
                                tokens.active_bg
                            } else if resp.hovered() {
                                tokens.hover_bg
                            } else {
                                Color32::TRANSPARENT
                            };
                            let border = if is_selected { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent) } else { Stroke::NONE };
                            super::ui_kit::paint_rect_snapped(ui.painter(), rect, row_radius, bg, border, StrokeKind::Inside);
                            let ellipsized = paint_unified_search_row_content(ui, rect, item, tokens);
                            let command_id_opt = match &item.action {
                                UnifiedSearchAction::RunCommand { command_id, .. } => Some(command_id.as_str()),
                                _ => None,
                            };
                            let wid = format!("toolbar.search_item.{idx}");
                            let disabled_reason = (!item.enabled).then(|| {
                                command_id_opt
                                    .map(|cid| command_disabled_reason_for_app(input.app, cid))
                                    .unwrap_or_else(|| tr(&input.app.locale, "tooltip.disabled.select_command_sheet"))
                            });
                            meta.record_ranked_response(
                                ui,
                                &resp,
                                FrameInspectEntryInput {
                                    widget_id: &wid,
                                    role: "button",
                                    label: &item.title,
                                    command_id: command_id_opt,
                                    value: Some(json!(item.enabled)),
                                    enabled: item.enabled,
                                    disabled_reason,
                                    z_layer: ZLayer::DropdownMenu,
                                    ellipsized,
                                    full_label: ellipsized.then_some(item.title.as_str()),
                                },
                                ActionRank::Secondary,
                            );
                            if resp.clicked() && item.enabled {
                                commit_unified_search_item(input.app, item, intents);
                                state.search_dropdown_open = false;
                                state.search_query.clear();
                            }
                        }
                    });
                }

                ui.separator();
                let footer_resp = link_button(
                    ui,
                    tokens,
                    meta,
                    LinkButtonSpec {
                        font_size: tokens.metrics.font_ui_small_pt,
                        command_id: Some("ui.palette.open"),
                        min_width: Some(inner_w),
                        center_text: true,
                        pad_x: 6.0,
                        ..LinkButtonSpec::new("toolbar.search_open_palette", &footer_label, ZLayer::DropdownMenu)
                    },
                );
                if footer_resp.clicked() {
                    let carry = state.search_query.clone();
                    state.search_dropdown_open = false;
                    intents.push(UiIntent::OpenPaletteWithQuery { query: carry });
                }
            });
        });

    let popup_rect = area_resp.response.rect;
    area_resp.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Menu, true, "Search Suggestions"));
    record_dropdown_menu_container(
        meta,
        DropdownMenuContainerSpec {
            egui_id: area_resp.response.id,
            widget_id: String::from("toolbar.search_dropdown"),
            label: String::from("Search Suggestions"),
            command_id: None,
            value: Some(json!({ "count": items.len(), "anchor_rect": [anchor.min.x, anchor.min.y, anchor.max.x, anchor.max.y] })),
            enabled: true,
            unclipped_rect: popup_rect,
            clipped_rect: meta.viewport_rect.intersect(popup_rect),
        },
    );

    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
    });
    if clicked_outside {
        state.search_dropdown_open = false;
    }
}

fn render_split_preset_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = input.app.document();
    let first_ds = doc.data_sheets.first().map(|s| s.id.as_str().to_owned());
    let first_gs = doc.graph_sheets.first().map(|s| s.id.as_str().to_owned());
    let first_rs = doc.result_sheets.first().map(|s| s.id.as_str().to_owned());
    let two_up_pair = collect_two_up_pair(doc, &input.app.split);
    let (cur_primary, cur_secondary) = input.app.split.resolve_sheets(doc);
    let tokens = input.tokens;

    let single_sel = !input.app.split.enabled;
    let dg_enabled = first_ds.is_some() && first_gs.is_some();
    let dr_enabled = first_ds.is_some() && first_rs.is_some();
    let two_enabled = two_up_pair.is_some();
    let two_sel = input.app.split.enabled;
    let swap_enabled = input.app.split.enabled && cur_primary.is_some() && cur_secondary.is_some();

    let entries = [
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.single", "Single Pane (Off)").selected(single_sel).value(Some(json!(single_sel))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.data_graph", "Data + Graph")
                .enabled(dg_enabled)
                .disabled_reason((!dg_enabled).then_some("Requires a DataSheet and a GraphSheet"))
                .value(Some(json!(false))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.data_results", "Data + Results")
                .enabled(dr_enabled)
                .disabled_reason((!dr_enabled).then_some("Requires a DataSheet and a ResultSheet"))
                .value(Some(json!(false))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.two_up", "2-Up (50 / 50)")
                .selected(two_sel)
                .enabled(two_enabled)
                .disabled_reason((!two_enabled).then_some("Open at least two sheets for 2-Up view"))
                .value(Some(json!(two_sel))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.swap", "Swap Panes")
                .enabled(swap_enabled)
                .disabled_reason((!swap_enabled).then_some("Enable split view with two sheets to swap"))
                .value(Some(json!(false))),
        ),
    ];

    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec::dropdown(
            Id::unique("egui_shell.split.preset_popup"),
            "popup.toolbar.split",
            "Split View Presets",
            ActionMenuAnchor::Trigger(anchor),
        ),
        &entries,
    );

    let split_payload = match out.clicked_entry {
        Some(0) => Some(json!({ "enabled": false })),
        Some(1) => first_ds
            .as_ref()
            .zip(first_gs.as_ref())
            .map(|(ds, gs)| json!({ "enabled": true, "primary_sheet_id": ds, "secondary_sheet_id": gs, "ratio": 0.4, "auto_pin_graph": true })),
        Some(2) => first_ds
            .as_ref()
            .zip(first_rs.as_ref())
            .map(|(ds, rs)| json!({ "enabled": true, "primary_sheet_id": ds, "secondary_sheet_id": rs, "ratio": 0.5, "auto_pin_graph": false })),
        Some(3) => two_up_pair
            .as_ref()
            .map(|(p, s)| json!({ "enabled": true, "primary_sheet_id": p, "secondary_sheet_id": s, "ratio": 0.5, "auto_pin_graph": false })),
        Some(4) => cur_primary
            .as_ref()
            .zip(cur_secondary.as_ref())
            .map(|(p, s)| json!({ "enabled": true, "primary_sheet_id": s.as_str(), "secondary_sheet_id": p.as_str() })),
        _ => None,
    };
    if let Some(payload) = split_payload {
        intents.push_ui("ui.split.toggle", payload);
        state.split_menu_open = false;
    } else if !input.enabled || out.dismissed {
        state.split_menu_open = false;
    }
}

fn render_tier2_overflow_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    items: &[Tier2ActionSpec],
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let wids: Vec<String> = (0..items.len()).map(|idx| format!("toolbar.overflow.item.{idx}")).collect();
    let shortcuts: Vec<String> = items
        .iter()
        .map(|act| {
            command_tooltip(input.app, &act.command_id)
                .filter(|t| !t.shortcut.is_empty())
                .map(|t| format_shortcut_for_platform(&t.shortcut))
                .unwrap_or_default()
        })
        .collect();
    let entries: Vec<ActionMenuEntry<'_>> = items
        .iter()
        .zip(wids.iter().zip(shortcuts.iter()))
        .map(|(act, (wid, sc))| {
            ActionMenuEntry::Item(
                ActionMenuItem::button_item(wid, &act.label)
                    .command_id((!act.command_id.is_empty()).then_some(act.command_id.as_str()))
                    .shortcut((!sc.is_empty()).then_some(sc.as_str()))
                    .tooltip((!act.tooltip.is_empty()).then_some(act.tooltip.as_str()))
                    .enabled(act.enabled)
                    .disabled_reason(act.disabled_reason.as_deref())
                    .value(Some(json!(false))),
            )
        })
        .collect();

    let out = action_menu_popup(
        ctx,
        input.tokens,
        Some(meta),
        ActionMenuSpec::dropdown(
            Id::unique("egui_shell.tier2.overflow_popup"),
            "popup.toolbar.overflow",
            tr(&input.app.locale, "toolbar.overflow"),
            ActionMenuAnchor::Trigger(anchor),
        ),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(act) = items.get(hit)
        && act.enabled
    {
        if act.widget_id == "toolbar.graph_palette" {
            state.palette_gallery_open = true;
        } else {
            emit_tier2_action_intent(act, intents);
        }
        state.overflow_menu_open = false;
    } else if !input.enabled || out.dismissed {
        state.overflow_menu_open = false;
    }
}

fn resolve_graph_type_gallery_options(app: &UiApp) -> Option<(SheetId, &'static str, Vec<&'static GraphTypeOption>)> {
    if detect_tier2_context(app) != Tier2SheetContext::GraphSheet {
        return None;
    }
    let doc = app.document();
    let gs_id = doc.active_sheet_id.as_ref()?;
    let gs = doc.graph_sheet(gs_id)?;
    let mut cgt = ChangeGraphTypeState::default();
    cgt.open_for_graph(gs, doc);
    let active_id = active_graph_type_option_id(gs);
    let options = cgt.recommended_options();
    if options.is_empty() {
        return None;
    }
    Some((gs.id.clone(), active_id, options))
}

fn visible_gallery_slice(options: &[&'static GraphTypeOption], active_id: &str, max_cards: usize) -> Vec<&'static GraphTypeOption> {
    let cap = max_cards.min(options.len());
    let mut shown: Vec<&'static GraphTypeOption> = options.iter().copied().take(cap).collect();
    if cap > 0
        && !shown.iter().any(|o| o.id == active_id)
        && let Some(active_opt) = options.iter().copied().find(|o| o.id == active_id)
        && let Some(last) = shown.last_mut()
    {
        *last = active_opt;
    }
    shown
}

fn palette_popover_caption(locale: &str, pal: PaletteId) -> &'static str {
    match pal {
        PaletteId::PaulTolHighContrast => "Tol HC",
        PaletteId::PaulTolVibrant => "Tol Vibrant",
        _ => graph_palette_short_label(locale, pal),
    }
}

fn render_palette_gallery_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = input.app.document();
    let Some(gs_id) = doc.active_sheet_id.as_ref() else {
        state.palette_gallery_open = false;
        return;
    };
    let Some(gs) = doc.graph_sheet(gs_id) else {
        state.palette_gallery_open = false;
        return;
    };
    let tokens = input.tokens;
    let m = tokens.metrics;
    let locale = tokens.locale;
    let wids: Vec<String> = PaletteId::ALL.iter().map(|pal| format!("toolbar.palette_gallery.card.{pal:?}")).collect();
    let items: Vec<GalleryItemSpec<'_>> = PaletteId::ALL
        .iter()
        .zip(wids.iter())
        .map(|(&pal, wid)| GalleryItemSpec {
            widget_id: wid.as_str(),
            accessible_name: pal.label(),
            caption: Some(palette_popover_caption(locale, pal)),
            tooltip: Some(pal.label()),
            selected: gs.spec.palette == pal,
            enabled: input.enabled,
            disabled_reason: modal_reason(input.enabled),
            command_id: Some("graph.setSpec"),
            value: Some(json!({ "sheet_id": gs.id.as_str(), "palette": pal })),
        })
        .collect();

    let card_w = m.min_toolbar_target_pt * 3.0 + m.space_md;
    let card_h = m.action_strip_h - m.space_xs;
    let out = popover_gallery(
        ctx,
        tokens,
        Some(meta),
        &PopoverGallerySpec {
            area_id: Id::unique("egui_shell.toolbar.palette_gallery_popup"),
            container_widget_id: "popup.toolbar.palette",
            container_label: tr(locale, "inspector.graph.palette"),
            anchor,
            well: GalleryWellSpec {
                gallery_id: "toolbar.palette_gallery",
                card_size: Vec2::new(card_w, card_h),
                max_columns: Some(3),
                z_layer: ZLayer::DropdownMenu,
                action_rank: None,
                well_height: None,
                well_padding: Vec2::new(m.space_xs, m.space_xs),
                card_gap: m.space_xs,
                outer_radius_pt: m.radius_lg,
                more: None,
                more_width: None,
            },
        },
        &items,
        |painter, rect, idx, _selected| {
            let Some(&pal) = PaletteId::ALL.get(idx) else {
                return;
            };
            let swatch_count = 5usize;
            let bar_gap = m.space_xxs;
            let bar_w = ((rect.width() - bar_gap * ((swatch_count - 1) as f32)) / (swatch_count as f32)).max(m.space_xs);
            for s_idx in 0..swatch_count {
                let x0 = rect.left() + (s_idx as f32) * (bar_w + bar_gap);
                let sw_rect = Rect::from_min_size(Pos2::new(x0, rect.top()), Vec2::new(bar_w, rect.height()));
                let col = rgba8_to_color32(pal.color_at(s_idx).with_alpha(255));
                paint_rect_snapped(painter, sw_rect, CornerRadius::same(m.radius_sm), col, Stroke::NONE, StrokeKind::Inside);
            }
        },
    );

    if let Some(hit) = out.clicked_index
        && let Some(&pal) = PaletteId::ALL.get(hit)
    {
        if gs.spec.palette != pal {
            apply_graph_palette_intent(gs, pal, intents);
        }
        state.palette_gallery_open = false;
    } else if !input.enabled || out.dismissed {
        state.palette_gallery_open = false;
    }
}

const GROUP_LEADING: u8 = 0;
const GROUP_CONTEXTUAL: u8 = 1;
const GROUP_OUTPUT: u8 = 2;
const SEARCH_CAPSULE_W_PT: f32 = 176.0;

#[derive(Clone, Copy)]
struct MacosTopStripFit {
    search: SearchVisibility,
    show_new_label: bool,
    split_toggle: bool,
}

pub(crate) fn viewport_command_for_titlebar_double_click(
    action: curvebook_platform::MacosTitlebarDoubleClickAction,
    is_maximized: bool,
) -> Option<egui::ViewportCommand> {
    match action {
        curvebook_platform::MacosTitlebarDoubleClickAction::Maximize => Some(egui::ViewportCommand::Maximized(!is_maximized)),
        curvebook_platform::MacosTitlebarDoubleClickAction::Minimize => Some(egui::ViewportCommand::Minimized(true)),
        curvebook_platform::MacosTitlebarDoubleClickAction::None => None,
    }
}

fn choose_macos_top_strip_fit(avail_between_pt: f32, leading_labelled_w: f32, leading_icon_w: f32, control_h: f32, gap: f32) -> MacosTopStripFit {
    let right_field_w = SEARCH_CAPSULE_W_PT + gap + control_h;
    let right_icon_w = control_h + gap + control_h;
    if avail_between_pt >= leading_labelled_w + right_field_w + 220.0 {
        MacosTopStripFit { search: SearchVisibility::Field, show_new_label: true, split_toggle: true }
    } else if avail_between_pt >= leading_labelled_w + right_icon_w + 120.0 {
        MacosTopStripFit { search: SearchVisibility::Icon, show_new_label: true, split_toggle: true }
    } else if avail_between_pt >= leading_icon_w + right_icon_w + 72.0 {
        MacosTopStripFit { search: SearchVisibility::Icon, show_new_label: false, split_toggle: true }
    } else if avail_between_pt >= leading_icon_w + control_h + 24.0 {
        MacosTopStripFit { search: SearchVisibility::Icon, show_new_label: false, split_toggle: false }
    } else {
        MacosTopStripFit { search: SearchVisibility::Hidden, show_new_label: false, split_toggle: false }
    }
}

fn handle_top_strip_drag_zone(ui: &mut egui::Ui, rect: Rect, salt: &str, state: &TopChromeEguiState, enabled: bool, is_maximized: bool) {
    if !rect.is_positive() {
        return;
    }
    let resp = ui.interact(rect, Id::unique(salt), if enabled { Sense::click_and_drag() } else { Sense::hover() });
    if !enabled {
        return;
    }
    if resp.double_clicked_by(egui::PointerButton::Primary) {
        let action = state.titlebar_double_click_override.unwrap_or_else(curvebook_platform::macos_titlebar_double_click_action);
        if let Some(cmd) = viewport_command_for_titlebar_double_click(action, is_maximized) {
            ui.ctx().send_viewport_cmd(cmd);
        }
    } else if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

fn measure_top_strip_new_width(painter: &egui::Painter, tokens: &Tokens, label: &str) -> f32 {
    let font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let galley = painter.layout_no_wrap(label.to_owned(), font, tokens.text_primary);
    let pad_x = tokens.metrics.space_md;
    (pad_x + ICON_TEXT_PT + tokens.metrics.space_xs + galley.size().x + pad_x).max(tokens.metrics.min_toolbar_target_pt)
}

fn render_top_strip_new_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    show_label: bool,
    width: f32,
) -> bool {
    let m = tokens.metrics;
    let h = m.min_toolbar_target_pt;
    let role = if act.rank == ActionRank::Primary && act.enabled { ButtonRole::Primary } else { ButtonRole::Ghost };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width.max(h), h), if act.enabled { Sense::click() } else { Sense::hover() });
    if !act.enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    }
    let hovered = act.enabled && resp.hovered();
    let pressed = act.enabled && resp.is_pointer_button_down_on();
    let (bg, mut stroke) = super::ui_kit::role_colors(tokens, role, act.primary, act.enabled, hovered, pressed, None);
    if act.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    let radius = CornerRadius::same(m.radius_md);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        super::ui_kit::paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }
    let fg = if !act.enabled {
        tokens.text_disabled
    } else if role == ButtonRole::Primary {
        tokens.on_accent
    } else {
        tokens.text_strong
    };
    if show_label {
        let icon_center = Pos2::new(rect.left() + m.space_md + ICON_TEXT_PT * 0.5, rect.center().y);
        paint_icon_at(ui.painter(), icon_center, ICON_TEXT_PT, act.icon, IconWeight::Regular, fg);
        let text_left = rect.left() + m.space_md + ICON_TEXT_PT + m.space_xs;
        let text_max = (rect.right() - m.space_md - text_left).max(8.0);
        let (galley, _) = super::ui_kit::elided_galley(ui.painter(), &act.label, FontId::proportional(m.font_ui_body_pt), fg, text_max, false);
        let text_y = super::ui_kit::centered_singleline_text_y(rect, &galley);
        ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(text_left, text_y), galley, fg);
    } else {
        paint_icon_at(ui.painter(), rect.center(), ICON_INLINE_PT, act.icon, IconWeight::Regular, fg);
    }

    let ak_label = act.label.clone();
    let ak_enabled = act.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ak_enabled, ak_label.clone()));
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
                command_id: Some(&act.command_id),
                value: None,
                enabled: act.enabled,
                disabled_reason: act.disabled_reason.as_deref(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
            act.rank,
        );
    }
    act.enabled && resp.clicked()
}

fn render_macos_top_strip_title(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    middle_rect: Rect,
    window_center_x: f32,
    project_title: &str,
    dirty: bool,
) {
    let m = tokens.metrics;
    let avail_w = (middle_rect.width() - m.space_md).max(0.0);
    if avail_w < 36.0 {
        return;
    }
    let font = crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens);
    let pad_x = m.space_xs;
    let dot_galley = ui.painter().layout_no_wrap(String::from(" •"), font.clone(), tokens.text_strong);
    let dot_w = dot_galley.size().x;
    let text_max = (avail_w - pad_x * 2.0 - dot_w).max(16.0);
    let (title_galley, ellipsized) = super::ui_kit::elided_galley(ui.painter(), project_title, font, tokens.text_strong, text_max, true);
    let slot_w = (title_galley.size().x + dot_w + pad_x * 2.0).min(avail_w).max(m.min_hit_target_pt);
    let min_left = middle_rect.left() + m.space_xs;
    let max_left = (middle_rect.right() - m.space_xs - slot_w).max(min_left);
    let left = (window_center_x - slot_w * 0.5).clamp_or_lo(min_left, max_left).round();
    let slot_h = m.min_toolbar_target_pt.min(middle_rect.height());
    let top = (middle_rect.center().y - slot_h * 0.5).round();
    let slot_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(slot_w, slot_h));

    let resp = ui.interact(slot_rect, Id::unique("egui_shell.toolbar.project_title"), Sense::hover());
    let title_y = super::ui_kit::centered_singleline_text_y(slot_rect, &title_galley);
    let text_x = slot_rect.left() + pad_x;
    let title_draw_w = title_galley.size().x;
    ui.painter().with_clip_rect(slot_rect.shrink(m.space_xxs)).galley(Pos2::new(text_x, title_y), title_galley, tokens.text_strong);
    if dirty {
        let dot_y = super::ui_kit::centered_singleline_text_y(slot_rect, &dot_galley);
        ui.painter().with_clip_rect(slot_rect.shrink(m.space_xxs)).galley(Pos2::new(text_x + title_draw_w, dot_y), dot_galley, tokens.text_strong);
    }

    let display_title = if dirty { format!("{project_title} •") } else { project_title.to_owned() };
    let ak_label = display_title.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TitleBar, true, ak_label.clone()));
    let resp = if ellipsized { show_tooltip(&resp, tokens, TooltipSpec::new(&display_title)) } else { resp };
    if slot_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.project_title",
                role: "titlebar",
                label: &display_title,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(display_title.as_str()),
            },
        );
    }
}

fn render_macos_top_strip(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Tier1BarInput { app, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    let m = tokens.metrics;
    let strip_rect = ui.available_rect_before_wrap();
    let control_h = m.min_toolbar_target_pt;
    let side_pad = m.space_md;
    let gap = m.space_xs;
    let traffic_inset =
        if ctx_in.is_fullscreen { 0.0 } else { state.traffic_light_inset_override_pt.unwrap_or(m.macos_traffic_lights_inset_w).max(0.0) };
    let leading_x = strip_rect.left() + if traffic_inset > 0.0 { traffic_inset } else { side_pad };

    let leading_actions = collect_leading_anchor_actions(app, enabled, ctx_in.has_pending_edit);
    let Some(new_act) = leading_actions.first() else {
        return;
    };
    let home_w = crate::egui_shell::brand::TOOLBAR_MARK_SIZE.x + m.space_md;
    let div_w = m.space_md;
    let new_labelled_w = measure_top_strip_new_width(ui.painter(), tokens, &new_act.label);
    let leading_labelled_w = home_w + gap + div_w + gap + new_labelled_w + gap + control_h + gap + control_h;
    let leading_icon_w = home_w + gap + div_w + gap + control_h + gap + control_h + gap + control_h;

    let prefix_w = if traffic_inset > 0.0 { traffic_inset } else { side_pad };
    let avail_between = (strip_rect.width() - prefix_w - side_pad).max(0.0);
    let fit = choose_macos_top_strip_fit(avail_between, leading_labelled_w, leading_icon_w, control_h, gap);

    let leading_w = if fit.show_new_label { leading_labelled_w } else { leading_icon_w };
    let new_w = if fit.show_new_label { new_labelled_w } else { control_h };
    let search_w = match fit.search {
        SearchVisibility::Field => SEARCH_CAPSULE_W_PT,
        SearchVisibility::Icon => control_h,
        SearchVisibility::Hidden => 0.0,
    };
    let trailing_w = match (search_w > 0.0, fit.split_toggle) {
        (true, true) => search_w + gap + control_h,
        (true, false) => search_w,
        (false, true) => control_h,
        (false, false) => 0.0,
    };

    let middle_left = (leading_x + leading_w + gap).min(strip_rect.right() - side_pad);
    let middle_right = (strip_rect.right() - side_pad - trailing_w - if trailing_w > 0.0 { gap } else { 0.0 }).max(middle_left);
    let middle_rect = Rect::from_min_max(Pos2::new(middle_left, strip_rect.top()), Pos2::new(middle_right, strip_rect.bottom()));

    if traffic_inset > 0.0 {
        let inset_rect =
            Rect::from_min_max(strip_rect.min, Pos2::new((strip_rect.left() + traffic_inset).min(strip_rect.right()), strip_rect.bottom()));
        handle_top_strip_drag_zone(ui, inset_rect, "egui_shell.top_strip.inset_drag", state, enabled, ctx_in.is_maximized);
    }
    handle_top_strip_drag_zone(ui, middle_rect, "egui_shell.top_strip.drag", state, enabled, ctx_in.is_maximized);

    let control_top = (strip_rect.center().y - control_h * 0.5).round();
    let leading_rect = Rect::from_min_size(Pos2::new(leading_x, control_top), Vec2::new(leading_w, control_h));
    ui.scope_builder(egui::UiBuilder::new().max_rect(leading_rect), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, control_h, meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_toolbar_divider(ui, tokens, control_h);
            if render_top_strip_new_button(ui, tokens, meta, new_act, fit.show_new_label, new_w) {
                state.close_all_popups();
                emit_tier2_action_intent(new_act, intents);
            }
            for act in leading_actions.iter().skip(1) {
                if render_undo_redo_icon_button(ui, tokens, meta, act, act.widget_id == "toolbar.redo").clicked() && act.enabled {
                    state.close_all_popups();
                    emit_tier2_action_intent(act, intents);
                }
            }
        });
    });

    render_macos_top_strip_title(ui, tokens, meta, middle_rect, strip_rect.center().x, ctx_in.project_title, ctx_in.dirty);

    if trailing_w > 0.0 {
        let trailing_rect = Rect::from_min_size(
            Pos2::new((strip_rect.right() - side_pad - trailing_w).max(middle_right), control_top),
            Vec2::new(trailing_w, control_h),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(trailing_rect), |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                render_unified_right_group(
                    ui,
                    UnifiedRightGroupSpec { input, search_vis: fit.search, split_toggle: fit.split_toggle },
                    state,
                    anchors,
                    meta,
                    intents,
                );
            });
        });
    }
}

struct InlineGraphGalleryCtx<'a> {
    act: &'a Tier2ActionSpec,
    gs_id: &'a curvebook_doc::SheetId,
    active_id: &'static str,
    all_opts: &'a [&'static GraphTypeOption],
    max_cards: usize,
    more_label: &'a str,
    tile_h: f32,
    card_w: f32,
    card_h: f32,
}

fn render_inline_graph_type_gallery(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    gal: InlineGraphGalleryCtx<'_>,
) {
    let Tier1BarInput { app, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    let shown = visible_gallery_slice(gal.all_opts, gal.active_id, gal.max_cards);
    let wids: Vec<String> = shown.iter().map(|opt| format!("toolbar.graph_type.card.{}", opt.id)).collect();
    let items: Vec<GalleryItemSpec<'_>> = shown
        .iter()
        .zip(wids.iter())
        .map(|(opt, wid)| GalleryItemSpec {
            widget_id: wid.as_str(),
            accessible_name: opt.label,
            caption: None,
            tooltip: Some(opt.subtitle),
            selected: opt.id == gal.active_id,
            enabled,
            disabled_reason: modal_reason(enabled),
            command_id: Some("graph.setKind"),
            value: Some(json!({ "sheet_id": gal.gs_id.as_str(), "option_id": opt.id })),
        })
        .collect();
    let gal_out = render_gallery_well(
        ui,
        tokens,
        Some(meta),
        &GalleryWellSpec {
            gallery_id: "toolbar.graph_type_gallery",
            card_size: Vec2::new(gal.card_w, gal.card_h),
            max_columns: None,
            z_layer: ZLayer::Workspace,
            action_rank: Some(gal.act.rank),
            well_height: Some(gal.tile_h),
            well_padding: Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xxs),
            card_gap: tokens.metrics.space_xxs,
            outer_radius_pt: tokens.metrics.radius_lg,
            more: Some(GalleryMoreSpec {
                widget_id: "toolbar.graph_type",
                label: gal.more_label,
                accessible_name: tr(&app.locale, "cmd.ui.changeGraphType.open"),
                tooltip: (!gal.act.tooltip.is_empty()).then_some(gal.act.tooltip.as_str()),
                command_id: Some("ui.changeGraphType.open"),
                enabled: gal.act.enabled,
                disabled_reason: gal.act.disabled_reason.as_deref(),
            }),
            more_width: None,
        },
        &items,
        |painter, rect, card_idx, _sel| {
            if let Some(opt) = shown.get(card_idx) {
                paint_graph_type_thumbnail(painter, rect, opt.thumbnail, tokens, false);
            }
        },
    );
    if let Some(hit) = gal_out.clicked_index
        && let Some(opt) = shown.get(hit)
    {
        state.close_all_popups();
        if opt.id != gal.active_id
            && let Some(gs) = app.document().graph_sheet(gal.gs_id)
        {
            let mut cgt = ChangeGraphTypeState::default();
            cgt.open_for_graph(gs, app.document());
            cgt.selected_option_id = opt.id.to_owned();
            for intent in cgt.commit_intents(app.document()) {
                intents.push_engine(&intent.command_id, intent.params);
            }
        }
    } else if gal_out.more_clicked {
        state.close_all_popups();
        emit_tier2_action_intent(gal.act, intents);
    }
}

fn render_unified_toolbar(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    overflow: &mut Tier2OverflowState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Tier1BarInput { app, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    let gap = tokens.metrics.space_xs;
    let icon_pt = tokens.metrics.min_toolbar_target_pt;
    let tile_h = ui.available_height().min(tokens.metrics.action_strip_h - 6.0).max(icon_pt);
    let icon_tile_w = (ICON_TOOLBAR_PT + tokens.metrics.space_xl).max(icon_pt);
    let overflow_btn_w = icon_tile_w;
    let anchors_in_action_card = !ctx_in.host_draws_menu_bar;
    let actions = collect_tier2_actions(app, enabled, ctx_in.has_pending_edit, ctx_in.layout, ctx_in.layout_dpi, anchors_in_action_card);
    let graph_gallery = resolve_graph_type_gallery_options(app);
    let more_label = tr(&app.locale, "toolbar.more_ellipsis");
    let gallery_card_w = icon_pt + tokens.metrics.space_xl;
    let gallery_card_h = (tile_h - tokens.metrics.space_xxs * 2.0).max(icon_pt);

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        if anchors_in_action_card {
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, tile_h, meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_toolbar_divider(ui, tokens, tile_h);
        }

        let total_room_pt = ui.available_width().max(40.0);
        let split_w = icon_pt;
        let field_w = SEARCH_CAPSULE_W_PT;
        let group_divider_w_pt = tokens.metrics.space_md;

        let mut slots = Vec::with_capacity(actions.len());
        let mut labelled_widths = Vec::with_capacity(actions.len());
        let mut gallery_slot_idx = None;
        for (idx, act) in actions.iter().enumerate() {
            if act.widget_id == "toolbar.graph_type" {
                gallery_slot_idx = Some(idx);
            }
            let is_anchor_icon = act.widget_id == "toolbar.undo" || act.widget_id == "toolbar.redo";
            let (labelled_width_pt, icon_only_width_pt) = if is_anchor_icon {
                (icon_pt, icon_pt)
            } else {
                let w = measure_toolbar_action_width(ui.painter(), tokens, &act.label);
                (w, icon_tile_w)
            };
            labelled_widths.push(labelled_width_pt);
            slots.push(ActionStripSlot { rank: act.rank, labelled_width_pt, icon_only_width_pt, group: act.group });
        }

        let (right_field_group_w_pt, right_icon_group_w_pt, right_icon_only_w_pt, flex_gap_pt) = if anchors_in_action_card {
            (field_w + gap + split_w, icon_pt + gap + split_w, icon_pt, tokens.metrics.space_lg)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let gallery_fit = graph_gallery.as_ref().zip(gallery_slot_idx).map(|((_, _, opts), slot_index)| {
            let six_count = opts.len().min(6);
            let three_count = opts.len().min(3);
            InlineGalleryFitSpec {
                slot_index,
                item_count: six_count,
                six_cards_width_pt: measure_inline_gallery_width(ui.painter(), tokens, six_count, gallery_card_w, Some(more_label)),
                three_cards_width_pt: measure_inline_gallery_width(ui.painter(), tokens, three_count, gallery_card_w, Some(more_label)),
                picker_labelled_width_pt: labelled_widths[slot_index],
                picker_icon_width_pt: icon_tile_w,
            }
        });

        let fit = fit_unified_toolbar_with_gallery(
            &UnifiedToolbarFitInput {
                total_room_pt,
                gap_pt: gap,
                overflow_btn_w_pt: overflow_btn_w,
                min_target_w_pt: icon_pt,
                max_visible: actions.len().max(12),
                right_field_group_w_pt,
                right_icon_group_w_pt,
                right_icon_only_w_pt,
                flex_gap_pt,
                group_divider_w_pt,
                slots: &slots,
            },
            gallery_fit,
        );

        let mut prev_group: Option<u8> = None;
        for &idx in &fit.ranked.visible_indices {
            let act = &actions[idx];
            if let Some(pg) = prev_group
                && pg != act.group
            {
                paint_toolbar_divider(ui, tokens, tile_h);
            }
            prev_group = Some(act.group);
            if act.widget_id == "toolbar.graph_type"
                && matches!(fit.gallery_mode, InlineGalleryMode::SixCards | InlineGalleryMode::ThreeCards)
                && let Some((gs_id, active_id, all_opts)) = graph_gallery.as_ref()
            {
                let max_cards = match fit.gallery_mode {
                    InlineGalleryMode::SixCards => 6,
                    InlineGalleryMode::ThreeCards => 3,
                    _ => 0,
                };
                render_inline_graph_type_gallery(
                    ui,
                    input,
                    state,
                    meta,
                    intents,
                    InlineGraphGalleryCtx {
                        act,
                        gs_id,
                        active_id,
                        all_opts,
                        max_cards,
                        more_label,
                        tile_h,
                        card_w: gallery_card_w,
                        card_h: gallery_card_h,
                    },
                );
                continue;
            }
            if act.widget_id == "toolbar.undo" || act.widget_id == "toolbar.redo" {
                let clicked = render_undo_redo_icon_button(ui, tokens, meta, act, act.widget_id == "toolbar.redo").clicked() && act.enabled;
                if clicked {
                    state.close_all_popups();
                    emit_tier2_action_intent(act, intents);
                }
                continue;
            }
            let is_palette = act.widget_id == "toolbar.graph_palette";
            let role = if act.rank == ActionRank::Primary && act.enabled { ButtonRole::Primary } else { ButtonRole::Ghost };
            let width = if fit.show_labels { labelled_widths[idx] } else { icon_tile_w };
            let selected = if is_palette { state.palette_gallery_open } else { act.primary };
            let (resp_opt, clicked) = toolbar_action_button(
                ui,
                tokens,
                Some(meta),
                ToolbarActionSpec {
                    widget_id: &act.widget_id,
                    command_id: (!act.command_id.is_empty()).then_some(act.command_id.as_str()),
                    icon: act.icon,
                    label: &act.label,
                    tooltip: (!act.tooltip.is_empty()).then_some(act.tooltip.as_str()),
                    tooltip_title: None,
                    shortcut: (!act.shortcut.is_empty()).then_some(act.shortcut.as_str()),
                    disabled_reason: act.disabled_reason.as_deref(),
                    role,
                    selected,
                    enabled: act.enabled,
                    show_label: fit.show_labels,
                    width,
                    height: tile_h,
                    action_rank: Some(act.rank),
                },
            );
            if is_palette {
                if let Some(resp) = resp_opt {
                    anchors.palette_gallery = Some(resp.rect);
                }
                if clicked {
                    let next = !state.palette_gallery_open;
                    state.close_all_popups();
                    state.palette_gallery_open = next;
                }
            } else if clicked {
                state.close_all_popups();
                emit_tier2_action_intent(act, intents);
            }
        }

        if !fit.ranked.overflow_indices.is_empty() {
            overflow.items = fit.ranked.overflow_indices.iter().map(|&i| actions[i].clone()).collect();
            let (ov_resp_opt, ov_clicked) = toolbar_action_button(
                ui,
                tokens,
                Some(meta),
                ToolbarActionSpec {
                    widget_id: "toolbar.overflow",
                    command_id: None,
                    icon: IconId::DotsThree,
                    label: "⋯",
                    tooltip: Some(tr(&app.locale, "tooltip.overflow.summary")),
                    tooltip_title: Some(tr(&app.locale, "toolbar.overflow")),
                    shortcut: None,
                    disabled_reason: modal_reason(enabled),
                    role: ButtonRole::Ghost,
                    selected: state.overflow_menu_open,
                    enabled,
                    show_label: false,
                    width: overflow_btn_w,
                    height: tile_h,
                    action_rank: Some(ActionRank::Secondary),
                },
            );
            if let Some(ov_resp) = ov_resp_opt {
                overflow.anchor = Some(ov_resp.rect);
            }
            if ov_clicked {
                let next = !state.overflow_menu_open;
                state.close_all_popups();
                state.overflow_menu_open = next;
            }
        }

        if anchors_in_action_card {
            let search_w = match fit.search {
                SearchVisibility::Field => field_w,
                SearchVisibility::Icon => icon_pt,
                SearchVisibility::Hidden => 0.0,
            };
            let right_w = match (search_w > 0.0, fit.split_toggle) {
                (true, true) => search_w + gap + split_w,
                (true, false) => search_w,
                (false, true) => split_w,
                (false, false) => 0.0,
            };
            let filler = (ui.available_width() - right_w).max(0.0);
            if filler > 0.0 {
                ui.add_space(filler);
            }
            render_unified_right_group(
                ui,
                UnifiedRightGroupSpec { input, search_vis: fit.search, split_toggle: fit.split_toggle },
                state,
                anchors,
                meta,
                intents,
            );
        }
    });
}

fn detect_tier2_context(app: &UiApp) -> Tier2SheetContext {
    let doc = app.document();
    if doc.total_sheet_count() == 0 {
        return Tier2SheetContext::EmptyWorkspace;
    }
    let Some(active_id) = doc.active_sheet_id.as_ref() else {
        return Tier2SheetContext::EmptyWorkspace;
    };
    if let Some(ds) = doc.data_sheet(active_id) {
        return if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
            Tier2SheetContext::DataMultipleVariables
        } else {
            Tier2SheetContext::DataStructured
        };
    }
    if doc.info_sheet(active_id).is_some() {
        return Tier2SheetContext::InfoSheet;
    }
    if doc.result_sheet(active_id).is_some() {
        return Tier2SheetContext::ResultSheet;
    }
    if doc.graph_sheet(active_id).is_some() {
        return Tier2SheetContext::GraphSheet;
    }
    if doc.layout_sheet(active_id).is_some() {
        return Tier2SheetContext::LayoutSheet;
    }
    Tier2SheetContext::EmptyWorkspace
}

impl<'a> Tier2ActionInput<'a> {
    fn new(widget_id: &'a str, icon: IconId, label: &'a str, command_id: &'a str, enabled: bool) -> Self {
        Self { widget_id, icon, group: GROUP_CONTEXTUAL, label, command_id, params: json!({}), enabled, disabled_reason: None, primary: false }
    }

    const fn group(mut self, group: u8) -> Self {
        self.group = group;
        self
    }

    fn params(mut self, params: Value) -> Self {
        self.params = params;
        self
    }

    const fn primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    const fn disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

fn make_overflow_analyze_action(app: &UiApp, enabled: bool, reason: Option<&str>) -> Tier2ActionSpec {
    let mut act = make_ui_action(
        app,
        Tier2ActionInput::new("toolbar.analyze", IconId::CurvePlus, tr(&app.locale, "menu.analyze.analyze"), "ui.analyze.open", enabled)
            .group(GROUP_OUTPUT)
            .disabled_reason(reason),
    );
    act.rank = ActionRank::Overflow;
    act
}

fn collect_leading_anchor_actions(app: &UiApp, modal_enabled: bool, has_pending_edit: bool) -> Vec<Tier2ActionSpec> {
    let doc = app.document();
    let locale = app.locale.as_str();
    let context = detect_tier2_context(app);
    let has_pending = has_pending_edit || app.egui_views.trailing_studio.has_effective_pending_edit(doc);
    let can_undo = app.session().undo_depth() > 0 || has_pending;
    let can_redo = !has_pending && app.session().redo_depth() > 0;
    let reason_if = |cond: bool, msg: &'static str| (!cond).then_some(if modal_enabled { msg } else { "modal dialog is active" });

    vec![
        make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.new", IconId::Plus, tr(locale, "toolbar.new_ellipsis"), "sheet.createData", modal_enabled)
                .group(GROUP_LEADING)
                .params(json!({ "kind": "column", "cols": 3, "rows": 8 }))
                .primary(matches!(context, Tier2SheetContext::EmptyWorkspace)),
            true,
        ),
        make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.undo", IconId::ArrowUUpLeft, tr(locale, "toolbar.undo"), "edit.undo", modal_enabled && can_undo)
                .group(GROUP_LEADING)
                .disabled_reason(reason_if(modal_enabled && can_undo, "Nothing to undo")),
            can_undo,
        ),
        make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.redo", IconId::ArrowUUpRight, tr(locale, "toolbar.redo"), "edit.redo", modal_enabled && can_redo)
                .group(GROUP_LEADING)
                .disabled_reason(reason_if(modal_enabled && can_redo, "Nothing to redo")),
            can_redo,
        ),
    ]
}

fn collect_tier2_actions(
    app: &UiApp,
    modal_enabled: bool,
    has_pending_edit: bool,
    layout: ResponsiveShellLayout,
    layout_dpi: u16,
    include_leading_anchors: bool,
) -> Vec<Tier2ActionSpec> {
    let doc = app.document();
    let locale = app.locale.as_str();
    let context = detect_tier2_context(app);
    let reason_if = |cond: bool, msg: &'static str| (!cond).then_some(if modal_enabled { msg } else { "modal dialog is active" });

    let mut actions = if include_leading_anchors { collect_leading_anchor_actions(app, modal_enabled, has_pending_edit) } else { Vec::new() };

    let active_ds_id = doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()).map(|id| id.as_str().to_owned());
    let fallback_graph_ds_id = active_ds_id.clone().or_else(|| doc.data_sheets.first().map(|s| s.id.as_str().to_owned()));
    let nav_graphs_header_reachable = layout.leading_visible && !layout.leading_collapsed_to_rail;
    let make_new_graph_action = |ds_id: String, overflow: bool| {
        let mut act = make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.new_graph", IconId::ScatterCurve, tr(locale, "menu.insert.new_graph"), "graph.create", modal_enabled)
                .group(GROUP_OUTPUT)
                .params(json!({ "data_sheet_id": ds_id })),
            true,
        );
        if overflow {
            act.rank = ActionRank::Overflow;
        }
        act
    };
    let analyze_ready = modal_enabled && can_analyze_active(app);
    let analyze_reason = reason_if(analyze_ready, "Select a DataSheet before analyzing");
    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();
    let rs_is_imported = rs_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(curvebook_doc::ResultSheet::is_imported);
    let res_en = modal_enabled && on_result_sheet;
    let res_reason = reason_if(res_en, "Open a ResultSheet to edit analysis parameters");
    let edit_en = res_en && !rs_is_imported;
    let edit_reason = if !modal_enabled {
        Some("modal dialog is active")
    } else if !on_result_sheet {
        Some("Open a ResultSheet to edit analysis parameters")
    } else if rs_is_imported {
        Some("imported result snapshots are read-only")
    } else {
        None
    };
    let ui_act = |wid, icon, grp, lbl, cmd, en, prim| make_ui_action(app, Tier2ActionInput::new(wid, icon, lbl, cmd, en).group(grp).primary(prim));

    match context {
        Tier2SheetContext::EmptyWorkspace => {
            actions.push(ui_act("toolbar.open", IconId::Folder, GROUP_CONTEXTUAL, tr(locale, "toolbar.open"), "project.open", modal_enabled, false));
            actions.push(ui_act(
                "toolbar.empty.import",
                IconId::DownloadSimple,
                GROUP_CONTEXTUAL,
                tr(locale, "cmd.ui.import.data.open"),
                "ui.import.data.open",
                modal_enabled,
                false,
            ));
            actions.push(make_overflow_analyze_action(app, analyze_ready, analyze_reason));
        }
        Tier2SheetContext::DataStructured => {
            actions.push(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze.analyze"), "ui.analyze.open", analyze_ready)
                    .disabled_reason(analyze_reason)
                    .primary(true),
            ));
            actions.push(ui_act(
                "toolbar.convert_archetype",
                IconId::Table,
                GROUP_CONTEXTUAL,
                tr(locale, "cmd.ui.table.convertArchetype.open"),
                "ui.table.convertArchetype.open",
                modal_enabled,
                false,
            ));
            if on_result_sheet {
                actions.push(make_ui_action(
                    app,
                    Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, tr(locale, "toolbar.parameters"), "ui.editParams.open", edit_en)
                        .disabled_reason(edit_reason),
                ));
            }
            if !nav_graphs_header_reachable && let Some(ds_id) = active_ds_id {
                actions.push(make_new_graph_action(ds_id, false));
            }
        }
        Tier2SheetContext::DataMultipleVariables => {
            actions.push(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze.analyze"), "ui.analyze.open", analyze_ready)
                    .disabled_reason(analyze_reason)
                    .primary(true),
            ));
            actions.push(ui_act(
                "toolbar.formula_bar",
                IconId::Function,
                GROUP_CONTEXTUAL,
                tr(locale, "cmd.ui.table.openFormulaBar"),
                "ui.table.openFormulaBar",
                modal_enabled,
                false,
            ));
            if let Some(ds_id) = active_ds_id.clone() {
                let mut extract_act = make_engine_action(
                    app,
                    Tier2ActionInput::new(
                        "toolbar.extract_rearrange",
                        IconId::Funnel,
                        tr(locale, "toolbar.extract_rearrange"),
                        "transform.run",
                        modal_enabled,
                    )
                    .params(json!({ "sheet_id": ds_id })),
                    true,
                );
                extract_act.rank = ActionRank::Secondary;
                actions.push(extract_act);
            }
            if !nav_graphs_header_reachable && let Some(ds_id) = active_ds_id {
                actions.push(make_new_graph_action(ds_id, false));
            }
        }
        Tier2SheetContext::ResultSheet => {
            actions.push(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, tr(locale, "toolbar.parameters"), "ui.editParams.open", edit_en)
                    .disabled_reason(edit_reason)
                    .primary(true),
            ));
            let mut change_data = make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.change_data", IconId::GitFork, tr(locale, "toolbar.data_analyzed"), "ui.analyze.open", res_en)
                    .disabled_reason(res_reason),
            );
            change_data.retarget_sheet_id = rs_id.clone();
            actions.push(change_data);
            // I4.7: Keep ResultSheet's action set fixed; disable Append Cluster Column with a reason when not clustering.
            let is_clustering = rs_id
                .as_ref()
                .and_then(|id| doc.result_sheet(id))
                .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })));
            let cluster_reason = reason_if(modal_enabled && is_clustering, tr(locale, "tooltip.disabled.need_clustering"));
            actions.push(make_ui_action(
                app,
                Tier2ActionInput::new(
                    "toolbar.append_cluster",
                    IconId::Table,
                    tr(locale, "cmd.ui.result.appendClusterColumn"),
                    "ui.result.appendClusterColumn",
                    modal_enabled && is_clustering,
                )
                .disabled_reason(cluster_reason),
            ));
            if !nav_graphs_header_reachable && let Some(ds_id) = fallback_graph_ds_id {
                actions.push(make_new_graph_action(ds_id, true));
            }
            actions.push(make_overflow_analyze_action(app, analyze_ready, analyze_reason));
        }
        Tier2SheetContext::GraphSheet => {
            actions.push(ui_act(
                "toolbar.graph_type",
                IconId::BarChart,
                GROUP_CONTEXTUAL,
                tr(locale, "toolbar.graph_type"),
                "ui.changeGraphType.open",
                modal_enabled,
                false,
            ));
            let mut palette_act = make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.graph_palette", IconId::Palette, tr(locale, "inspector.graph.palette"), "", modal_enabled)
                    .group(GROUP_CONTEXTUAL),
            );
            palette_act.rank = ActionRank::Secondary;
            palette_act.tooltip = tr(locale, "studio.tip.palette_choose").to_owned();
            actions.push(palette_act);
            // R27.3: Hide toolbar Format only while the expanded Graph Inspector is already showing
            // formatting for the active graph (keep it when collapsed/hidden, pinned elsewhere, or brushing).
            let inspector_shows_active_graph_format = layout.trailing_visible
                && !layout.trailing_collapsed_to_rail
                && app.split.effective_inspector_target(doc) == doc.active_sheet_id.as_ref()
                && crate::egui_shell::trailing_studio::resolve_studio_surface(app)
                    == crate::egui_shell::trailing_studio::StudioContextSurface::GraphInspector;
            if !inspector_shows_active_graph_format {
                actions.push(ui_act(
                    "toolbar.format",
                    IconId::SlidersHorizontal,
                    GROUP_CONTEXTUAL,
                    tr(locale, "toolbar.format"),
                    "ui.inspector.open",
                    modal_enabled,
                    false,
                ));
            }
            // I4.1: Export Figure… is primary on GraphSheet; Graph Type renders as inline gallery (`R29.13`).
            actions.push(ui_act(
                "toolbar.export_figure",
                IconId::Export,
                GROUP_OUTPUT,
                tr(locale, "cmd.ui.export.figure.open"),
                "ui.export.figure.open",
                modal_enabled,
                true,
            ));
            if !nav_graphs_header_reachable && let Some(ds_id) = fallback_graph_ds_id {
                actions.push(make_new_graph_action(ds_id, true));
            }
            actions.push(make_overflow_analyze_action(app, analyze_ready, analyze_reason));
        }
        Tier2SheetContext::LayoutSheet => {
            actions.push(ui_act(
                "toolbar.layout_composer",
                IconId::LayoutMosaic,
                GROUP_CONTEXTUAL,
                tr(locale, "cmd.ui.layout.composer.open"),
                "ui.layout.composer.open",
                modal_enabled,
                false,
            ));
            // I4.1: Export Figure… is primary on LayoutSheet.
            actions.push(make_ui_action(
                app,
                Tier2ActionInput::new(
                    "toolbar.export_figure",
                    IconId::Export,
                    tr(locale, "cmd.ui.export.figure.open"),
                    "ui.export.figure.open",
                    modal_enabled,
                )
                .group(GROUP_OUTPUT)
                .params(json!({ "dpi": layout_dpi }))
                .primary(true),
            ));
            if !nav_graphs_header_reachable && let Some(ds_id) = fallback_graph_ds_id {
                actions.push(make_new_graph_action(ds_id, true));
            }
            actions.push(make_overflow_analyze_action(app, analyze_ready, analyze_reason));
        }
        Tier2SheetContext::InfoSheet => {
            let info_opt = doc.active_sheet_id.as_ref().and_then(|id| doc.info_sheet(id));
            let info_id = info_opt.map(|s| s.id.as_str()).unwrap_or_default();
            let const_name = info_opt.map(next_unused_constant_name).unwrap_or_else(|| String::from("Constant 1"));
            actions.push(make_engine_action(
                app,
                Tier2ActionInput::new(
                    "toolbar.info_add_constant",
                    IconId::Plus,
                    "+ Constant",
                    "info.setConstant",
                    modal_enabled && info_opt.is_some(),
                )
                .params(json!({ "sheet_id": info_id, "name": const_name, "value": Value::Null }))
                .primary(true),
                true,
            ));
            if !nav_graphs_header_reachable && let Some(ds_id) = fallback_graph_ds_id {
                actions.push(make_new_graph_action(ds_id, false));
            }
            actions.push(make_overflow_analyze_action(app, analyze_ready, analyze_reason));
        }
    }

    if !matches!(context, Tier2SheetContext::EmptyWorkspace)
        && let Some(note_act) = make_add_floating_note_action(app, modal_enabled)
    {
        actions.push(note_act);
    }

    actions
}

fn make_add_floating_note_action(app: &UiApp, modal_enabled: bool) -> Option<Tier2ActionSpec> {
    let doc = app.document();
    let active_id = doc.active_sheet_id.as_ref()?;
    let _section = doc.sheet_section(active_id)?;
    let frozen = doc.data_sheet(active_id).is_some_and(|ds| ds.frozen);
    let disabled_reason = if !modal_enabled {
        Some("modal dialog is active")
    } else if frozen {
        Some("Data sheet is frozen (read-only).")
    } else {
        None
    };
    let mut act = make_engine_action(
        app,
        Tier2ActionInput {
            widget_id: "toolbar.add_floating_note",
            icon: IconId::Note,
            group: GROUP_OUTPUT,
            label: tr(&app.locale, "toolbar.add_note"),
            command_id: "sheet.addFloatingNote",
            params: json!({ "sheet_id": active_id.as_str() }),
            enabled: modal_enabled,
            disabled_reason,
            primary: false,
        },
        !frozen,
    );
    if act.tooltip.is_empty() {
        act.tooltip = String::from("Add a floating note to the active sheet.");
    }
    act.rank = ActionRank::Overflow;
    Some(act)
}

fn can_analyze_active(app: &UiApp) -> bool {
    let doc = app.document();
    doc.active_sheet_id.as_ref().is_some_and(|id| {
        doc.data_sheet(id).is_some()
            || doc.result_sheet(id).is_some_and(|rs| rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.rows.is_empty()))
    })
}

fn resolve_command_shortcut_for_platform(app: &UiApp, command_id: &str, tip: Option<&CommandTooltip>) -> String {
    tip.map(|t| t.shortcut.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| app.shortcuts.active_combo(command_id))
        .filter(|s| !s.trim().is_empty())
        .map(format_shortcut_for_platform)
        .unwrap_or_default()
}

fn format_command_tooltip(tip: Option<&CommandTooltip>) -> String {
    // R20.21 Locked Decision #13: render CommandTooltip.summary only in the GUI; leave .beginner for MCP/docs.
    match tip {
        Some(t) if !t.summary.trim().is_empty() => t.summary.to_owned(),
        _ => String::new(),
    }
}

fn slot_action_rank(command_id: &str, primary: bool) -> ActionRank {
    if primary { ActionRank::Primary } else { default_command_action_rank(command_id).max(ActionRank::Secondary) }
}

fn make_tier2_action(app: &UiApp, input: Tier2ActionInput<'_>, is_engine: bool, base_enabled: bool) -> Tier2ActionSpec {
    let Tier2ActionInput { widget_id, icon, group, label, command_id, params, enabled, disabled_reason, primary } = input;
    let eff_enabled = enabled && base_enabled;
    let rank = slot_action_rank(command_id, primary);
    let tip = command_tooltip(app, command_id);
    let shortcut = resolve_command_shortcut_for_platform(app, command_id, tip.as_ref());
    Tier2ActionSpec {
        widget_id: widget_id.to_owned(),
        icon,
        group,
        label: label.to_owned(),
        shortcut,
        tooltip: format_command_tooltip(tip.as_ref()),
        command_id: command_id.to_owned(),
        params,
        is_engine,
        enabled: eff_enabled,
        disabled_reason: (!eff_enabled).then(|| disabled_reason.unwrap_or("modal dialog is active").to_owned()),
        primary,
        rank,
        retarget_sheet_id: None,
    }
}

fn make_engine_action(app: &UiApp, input: Tier2ActionInput<'_>, base_enabled: bool) -> Tier2ActionSpec {
    make_tier2_action(app, input, true, base_enabled)
}

fn make_ui_action(app: &UiApp, input: Tier2ActionInput<'_>) -> Tier2ActionSpec {
    make_tier2_action(app, input, false, true)
}

fn emit_tier2_action_intent(act: &Tier2ActionSpec, intents: &mut PendingUiIntents) {
    if act.widget_id == "toolbar.new" {
        intents.push(UiIntent::SetLauncherOpen { open: true });
        return;
    }
    if act.widget_id == "toolbar.extract_rearrange" {
        if let Some(sid) = act.params.get("sheet_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            intents.push(UiIntent::OpenTransformModal {
                sheet_id: curvebook_doc::SheetId::new(sid),
                kind: crate::egui_shell::transform_modals::TransformModalKind::ExtractAndRearrange,
            });
        }
        return;
    }
    if let Some(rs_id) = act.retarget_sheet_id.as_ref() {
        intents.push(UiIntent::OpenRetargetDialog { result_sheet_id: rs_id.clone(), target_data_sheet_id: None });
        return;
    }
    if act.command_id == "ui.import.data.open" {
        intents.push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::from_command_params(
            &act.params,
            crate::SpreadsheetImportTrigger::MenuOrCommand,
        )));
        return;
    }
    if act.is_engine {
        intents.push_engine(&act.command_id, act.params.clone());
    } else {
        intents.push_ui(&act.command_id, act.params.clone());
    }
}

fn collect_two_up_pair(doc: &curvebook_doc::ProjectDocument, split: &SplitWorkspaceState) -> Option<(String, String)> {
    let ids: Vec<&str> = doc
        .data_sheets
        .iter()
        .map(|s| s.id.as_str())
        .chain(doc.result_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.graph_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.layout_sheets.iter().map(|s| s.id.as_str()))
        .collect();
    if ids.len() < 2 {
        return None;
    }
    let primary = doc.active_sheet_id.as_ref().or(split.primary_sheet_id.as_ref()).map_or(ids[0], SheetId::as_str);
    let secondary = ids.iter().copied().find(|&id| id != primary).unwrap_or(ids[1]);
    Some((primary.to_owned(), secondary.to_owned()))
}

fn localized_home_label(locale: &str) -> &'static str {
    match locale {
        "de" => "Start",
        "fr" => "Accueil",
        "es" => "Inicio",
        "it" => "Home",
        "pt-BR" => "Início",
        "nl" => "Start",
        "pl" => "Start",
        "ru" => "Главная",
        "tr" => "Giriş",
        "da" => "Start",
        "ja" => "ホーム",
        "ko" => "홈",
        "zh-CN" => "主页",
        "zh-TW" => "首頁",
        "ar" => "الرئيسية",
        "he" => "דף הבית",
        _ => "Home",
    }
}

fn paint_toolbar_divider(ui: &mut egui::Ui, tokens: &Tokens, height_pt: f32) {
    let div_w = tokens.metrics.space_md;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(div_w, height_pt), Sense::hover());
    let x = rect.center().x;
    let inset = tokens.metrics.space_xs;
    super::ui_kit::paint_vline_snapped(
        ui.painter(),
        x,
        rect.top() + inset,
        rect.bottom() - inset,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
}

fn render_brand_home_button(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    launcher_open: bool,
    enabled: bool,
    tile_h: f32,
    meta: &mut FrameInspectMeta,
) -> egui::Response {
    let home_label = localized_home_label(&app.locale);
    let mark_size = crate::egui_shell::brand::TOOLBAR_MARK_SIZE;
    let btn_size = Vec2::new(mark_size.x + tokens.metrics.space_md, tile_h);
    let (rect, mut resp) = ui.allocate_exact_size(btn_size, if enabled { Sense::click() } else { Sense::hover() });
    resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let radius = super::ui_kit::nested_corner_radius(tokens.metrics.radius_lg, 3.0, tokens);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected: launcher_open,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        resp.has_focus(),
    );

    let mark_rect = Rect::from_center_size(rect.center(), mark_size);
    crate::egui_shell::brand::paint_mark(ui, mark_rect);

    let ak_label = home_label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, launcher_open, ak_label.clone()));
    resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: home_label,
            shortcut: None,
            summary: Some(tr(&app.locale, "tooltip.home.summary")),
            disabled_reason: modal_reason(enabled),
        },
    );

    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.home",
                role: "button",
                label: home_label,
                command_id: None,
                value: Some(json!(launcher_open)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    resp
}

fn render_undo_redo_icon_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    act: &Tier2ActionSpec,
    is_redo: bool,
) -> egui::Response {
    let (rect, mut resp) =
        ui.allocate_exact_size(Vec2::splat(tokens.metrics.min_toolbar_target_pt), if act.enabled { Sense::click() } else { Sense::hover() });
    if !act.enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    }
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected: false,
            pressed: resp.is_pointer_button_down_on(),
            enabled: act.enabled,
        },
        resp.has_focus(),
    );

    let fg = if act.enabled { tokens.text_strong } else { tokens.text_disabled };
    let icon = if is_redo { super::icons::IconId::ArrowUUpRight } else { super::icons::IconId::ArrowUUpLeft };
    super::icons::paint_icon_at(ui.painter(), rect.center(), super::icons::ICON_INLINE_PT, icon, super::icons::IconWeight::Regular, fg);

    let ak_label = act.label.clone();
    let ak_enabled = act.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, ak_enabled, ak_label.clone()));
    resp = show_tooltip(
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
                command_id: Some(&act.command_id),
                value: None,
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

const fn modal_reason(enabled: bool) -> Option<&'static str> {
    if enabled { None } else { Some("modal dialog is active") }
}

fn layout_single_line_job(painter: &egui::Painter, text: &str, max_width: f32, color: Color32, font_size: f32) -> (Arc<egui::Galley>, bool) {
    super::ui_kit::elided_galley(painter, text, FontId::proportional(font_size), color, max_width, true)
}

fn render_single_line_title_badge(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, project_title: &str, dirty: bool, max_w: f32) {
    let text_max = (max_w - 8.0).max(16.0);
    let slot_title = format!("{project_title} •");
    let display_title = if dirty { slot_title.clone() } else { project_title.to_owned() };
    let (slot_galley, _) = layout_single_line_job(ui.painter(), &slot_title, text_max, tokens.text_strong, 12.0);
    let (galley, ellipsized) = layout_single_line_job(ui.painter(), &display_title, text_max, tokens.text_strong, 12.0);
    let w = (slot_galley.size().x + 8.0).min(max_w).max(24.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
    ui.painter().with_clip_rect(rect.shrink(2.0)).galley(
        Pos2::new(rect.left() + 4.0, rect.center().y - galley.size().y * 0.5),
        galley,
        tokens.text_strong,
    );
    let ak_label = display_title.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_label.clone()));
    let resp = if ellipsized { show_tooltip(&resp, tokens, TooltipSpec::new(&display_title)) } else { resp };
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.project_title",
                role: "label",
                label: &display_title,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(display_title.as_str()),
            },
        );
    }
}

struct SplitIconSpec<'a> {
    shortcut: Option<&'a str>,
    summary: &'a str,
    selected: bool,
    enabled: bool,
}

fn render_split_icon_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: SplitIconSpec<'_>) -> egui::Response {
    let SplitIconSpec { shortcut, summary, selected, enabled } = spec;
    let label = "Split";
    let (rect, mut resp) =
        ui.allocate_exact_size(Vec2::splat(tokens.metrics.min_toolbar_target_pt), if enabled { Sense::click() } else { Sense::hover() });
    if !enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    }
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        resp.has_focus(),
    );
    let fg = if !enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_strong
    };
    let weight = if selected { IconWeight::Fill } else { IconWeight::Regular };
    paint_icon_at(ui.painter(), rect.center(), ICON_INLINE_PT, IconId::SquareSplitHorizontal, weight, fg);

    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label.to_owned()));
    let resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec { title: label, shortcut, summary: (!summary.is_empty()).then_some(summary), disabled_reason: modal_reason(enabled) },
    );
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.split",
                role: "button",
                label,
                command_id: Some("ui.split.toggle"),
                value: Some(json!(selected)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    resp
}

struct CommandPaletteIconSpec<'a> {
    label: &'a str,
    shortcut: &'a str,
    summary: &'a str,
    selected: bool,
    enabled: bool,
}

fn render_command_palette_icon_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: CommandPaletteIconSpec<'_>,
) -> egui::Response {
    let CommandPaletteIconSpec { label, shortcut, summary, selected, enabled } = spec;
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::splat(tokens.metrics.min_toolbar_target_pt), if enabled { Sense::click() } else { Sense::hover() });
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        resp.has_focus(),
    );
    let fg = if !enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_strong
    };
    let weight = if selected { super::icons::IconWeight::Fill } else { super::icons::IconWeight::Regular };
    super::icons::paint_icon_at(ui.painter(), rect.center(), super::icons::ICON_INLINE_PT, super::icons::IconId::MagnifyingGlass, weight, fg);

    let ak_label = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_label.clone()));
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.command_palette",
                role: "button",
                label,
                command_id: Some("ui.palette.open"),
                value: Some(json!(selected)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: label,
            shortcut: (!shortcut.is_empty()).then_some(shortcut),
            summary: (!summary.is_empty()).then_some(summary),
            disabled_reason: modal_reason(enabled),
        },
    )
}

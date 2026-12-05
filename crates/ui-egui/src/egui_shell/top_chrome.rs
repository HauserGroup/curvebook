//! Unified Top Chrome (`28 pt` optional in-window 10-menu bar when `host_draws_menu_bar == false` or
//! `38 pt` merged macOS top strip when `host_draws_menu_bar == true`, plus `76 pt` two-row / `36 pt`
//! compact one-row captioned-group toolbar card on a `4 pt` margin, `V3.7`, `V4.8`, `R31.3`).

use curvebook_math::SafeClamp;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ChangeGraphTypeState, GraphTypeOption, SplitWorkspaceState};
use crate::egui_shell::command_palette::{commit_unified_search_item, paint_inline_ghost_completion, paint_unified_search_row_content};
use crate::egui_shell::graph_modals::{active_graph_type_option_id, paint_graph_type_thumbnail};
use crate::egui_shell::icons::{
    ICON_INLINE_PT, ICON_TOOLBAR_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_at, paint_icon_with_palette_at,
};
use crate::egui_shell::inspect_bridge::HybridCoexistenceDecision;
use crate::egui_shell::top_bar_fit::{
    CaptionedGroupId, CaptionedGroupSpec, CaptionedToolbarFitInput, GroupDisplayMode, SearchVisibility, fit_captioned_toolbar_groups,
};
use crate::egui_shell::trailing_studio::{apply_graph_palette_intent, graph_palette_short_label};
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, ButtonRole, GalleryItemSpec, GalleryMoreSpec, GalleryWellSpec,
    InteractiveChromeSpec, LinkButtonSpec, PopoverGallerySpec, TooltipSpec, action_menu_popup, control_stroke, egui_button, link_button,
    measure_gallery_more_width, paint_interactive_chrome_with_focus, paint_rect_snapped, popover_gallery, show_tooltip, show_tooltip_for_control,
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
    format_shortcut_for_platform, ui_command_enabled,
};
use crate::search_engine::{SearchRecents, UnifiedSearchAction, compute_ghost_completion, query_unified};
use crate::tr;
use curvebook_doc::{AnalysisKind, DataSheet, InfoSheet, MultivariateSpec, SheetId, TableArchetype, TableKind, VariableRole};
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
    pub graph_type_gallery_open: bool,
    pub graph_type_hover_option_id: Option<String>,
    gallery_anchor: Option<Rect>,
    pub open_dropdown_id: Option<String>,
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
        self.graph_type_gallery_open = false;
        self.graph_type_hover_option_id = None;
        self.gallery_anchor = None;
        self.open_dropdown_id = None;
        self.active_in_window_menu = None;
        self.search_dropdown_open = false;
    }

    fn close_menus_keep_search(&mut self) {
        self.split_menu_open = false;
        self.overflow_menu_open = false;
        self.palette_gallery_open = false;
        self.graph_type_gallery_open = false;
        self.graph_type_hover_option_id = None;
        self.gallery_anchor = None;
        self.open_dropdown_id = None;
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
    ink: ToolbarIconInk,
    active_fill: bool,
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
    graph_type_gallery: Option<Rect>,
    dropdown_trigger: Option<Rect>,
}

#[derive(Default)]
struct Tier2OverflowState {
    items: Vec<DropdownOptionSpec>,
    anchor: Option<Rect>,
}

struct ActiveDropdownState {
    id: String,
    title: String,
    items: Vec<DropdownOptionSpec>,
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
    let mut active_dropdown: Option<ActiveDropdownState> = None;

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
                    render_macos_top_strip(ui, bar_input, state, meta, intents);
                });
                report.tier1_rect_pt = Some(tier1_resp.response.rect);
                paint_bar_bottom_divider(ui, tier1_resp.response.rect, tokens);
            } else {
                state.active_in_window_menu = None;
                report.tier1_rect_pt = None;
            }

            let tier2_resp = ui.allocate_ui(Vec2::new(ui.available_width(), tier2_h), |ui| {
                #[allow(clippy::cast_possible_truncation)]
                let outer_pad = tokens.metrics.card_margin as i8;
                #[allow(clippy::cast_possible_truncation)]
                let card_pad_x = tokens.metrics.space_xs as i8;
                let card_pad_y = card_pad_x;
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
                            active_dropdown = render_captioned_toolbar(ui, bar_input, state, &mut tier1_anchors, &mut tier2_overflow, meta, intents);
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
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
    }

    let popup_ctx = Tier1PopupsInput { app, tokens, enabled, search_recents: ctx_in.search_recents };
    if state.search_dropdown_open
        && enabled
        && let Some(anchor) = tier1_anchors.search_capsule
    {
        render_inline_search_dropdown(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
    }
    if state.split_menu_open
        && let Some(anchor) = tier1_anchors.split.or(state.gallery_anchor)
    {
        render_split_preset_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
    }
    if state.palette_gallery_open && enabled {
        let anchor = tier1_anchors.palette_gallery.or(state.gallery_anchor);
        if let Some(anchor) = anchor {
            render_palette_gallery_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
        } else {
            state.palette_gallery_open = false;
        }
    }
    if state.graph_type_gallery_open && enabled {
        let anchor = tier1_anchors.graph_type_gallery.or(state.gallery_anchor);
        if let Some(anchor) = anchor {
            render_graph_type_gallery_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
        } else {
            state.graph_type_gallery_open = false;
            state.graph_type_hover_option_id = None;
        }
    }
    if state.overflow_menu_open
        && let Some(anchor) = tier2_overflow.anchor
        && !tier2_overflow.items.is_empty()
    {
        render_tier2_overflow_popup(ui.ctx(), &popup_ctx, state, &tier2_overflow.items, anchor, meta, intents);
    }
    if let Some(ref dd) = active_dropdown
        && let Some(anchor) = tier1_anchors.dropdown_trigger
        && state.open_dropdown_id.as_deref() == Some(dd.id.as_str())
    {
        render_toolbar_dropdown_popup(ui.ctx(), &popup_ctx, state, dd, anchor, meta, intents);
    } else if !enabled {
        state.open_dropdown_id = None;
    }

    report.menu_popup_open = state.active_in_window_menu.is_some()
        || state.split_menu_open
        || state.overflow_menu_open
        || state.palette_gallery_open
        || state.graph_type_gallery_open
        || state.open_dropdown_id.is_some()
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
                    CommandPaletteIconSpec {
                        label: base_label,
                        shortcut: &plat_shortcut,
                        summary: tip_text,
                        selected,
                        enabled,
                        in_grid: true,
                    },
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
        let split_enabled = enabled && app.document().total_sheet_count() > 0;
        let split_reason = if !enabled {
            Some("modal dialog is active")
        } else if app.document().total_sheet_count() == 0 {
            Some("Open or create a sheet to split the workspace")
        } else {
            None
        };
        let selected = app.split.enabled || state.split_menu_open;
        let split_resp = render_split_icon_button(
            ui,
            tokens,
            meta,
            SplitIconSpec {
                shortcut: split_sc.as_deref(),
                summary: tr(&app.locale, "tooltip.split.summary"),
                selected,
                enabled: split_enabled,
                disabled_reason: split_reason,
                in_grid: !ctx_in.host_draws_menu_bar,
            },
        );
        anchors.split = Some(split_resp.rect);
        if split_resp.clicked() && split_enabled {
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
    items: &[DropdownOptionSpec],
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    render_dropdown_options_popup(
        ctx,
        input,
        DropdownPopupRenderSpec {
            area_id: Id::unique("egui_shell.tier2.overflow_popup"),
            container_widget_id: "popup.toolbar.overflow",
            container_label: tr(&input.app.locale, "toolbar.overflow"),
            item_prefix: "toolbar.overflow.item",
        },
        items,
        anchor,
        meta,
        |hit_opt| {
            if let Some(opt) = hit_opt {
                if opt.widget_id == "toolbar.graph_palette" {
                    state.overflow_menu_open = false;
                    state.palette_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.graph_type" {
                    state.overflow_menu_open = false;
                    state.graph_type_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.split" {
                    state.overflow_menu_open = false;
                    state.split_menu_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                emit_dropdown_option_intent(input.app, opt, intents);
                state.overflow_menu_open = false;
            } else {
                state.overflow_menu_open = false;
            }
        },
    );
}

fn render_toolbar_dropdown_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    dd: &ActiveDropdownState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let container_wid = format!("popup.{}", dd.id);
    render_dropdown_options_popup(
        ctx,
        input,
        DropdownPopupRenderSpec {
            area_id: Id::unique(("egui_shell.toolbar.dropdown_popup", dd.id.as_str())),
            container_widget_id: &container_wid,
            container_label: &dd.title,
            item_prefix: &dd.id,
        },
        &dd.items,
        anchor,
        meta,
        |hit_opt| {
            if let Some(opt) = hit_opt {
                if opt.widget_id == "toolbar.graph_palette" {
                    state.open_dropdown_id = None;
                    state.palette_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.graph_type" {
                    state.open_dropdown_id = None;
                    state.graph_type_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.split" {
                    state.open_dropdown_id = None;
                    state.split_menu_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                emit_dropdown_option_intent(input.app, opt, intents);
                state.open_dropdown_id = None;
            } else {
                state.open_dropdown_id = None;
            }
        },
    );
}

struct DropdownPopupRenderSpec<'a> {
    area_id: Id,
    container_widget_id: &'a str,
    container_label: &'a str,
    item_prefix: &'a str,
}

fn render_dropdown_options_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    spec: DropdownPopupRenderSpec<'_>,
    items: &[DropdownOptionSpec],
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    on_finish: impl FnOnce(Option<&DropdownOptionSpec>),
) {
    let wids: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(idx, opt)| if opt.widget_id.is_empty() { format!("{}.item.{idx}", spec.item_prefix) } else { opt.widget_id.clone() })
        .collect();
    let entries: Vec<ActionMenuEntry<'_>> = items
        .iter()
        .zip(wids.iter())
        .map(|(opt, wid)| {
            ActionMenuEntry::Item(
                ActionMenuItem::button_item(wid, &opt.label)
                    .command_id((!opt.command_id.is_empty()).then_some(opt.command_id.as_str()))
                    .shortcut((!opt.shortcut.is_empty()).then_some(opt.shortcut.as_str()))
                    .tooltip((!opt.tooltip.is_empty()).then_some(opt.tooltip.as_str()))
                    .enabled(opt.enabled)
                    .disabled_reason(opt.disabled_reason.as_deref())
                    .value(Some(json!(false))),
            )
        })
        .collect();

    let out = action_menu_popup(
        ctx,
        input.tokens,
        Some(meta),
        ActionMenuSpec::dropdown(spec.area_id, spec.container_widget_id, spec.container_label, ActionMenuAnchor::Trigger(anchor)),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(opt) = items.get(hit)
        && opt.enabled
    {
        on_finish(Some(opt));
    } else if !input.enabled || out.dismissed {
        on_finish(None);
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

fn render_graph_type_gallery_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some((gs_id, active_id, all_opts)) = resolve_graph_type_gallery_options(input.app) else {
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
        return;
    };
    let tokens = input.tokens;
    let m = tokens.metrics;
    let locale = tokens.locale;
    let shown: Vec<&'static GraphTypeOption> = all_opts.iter().copied().take(9).collect();
    let preview_id = state.graph_type_hover_option_id.as_deref().unwrap_or(active_id);
    let wids: Vec<String> = shown.iter().map(|opt| format!("toolbar.graph_type.card.{}", opt.id)).collect();
    let items: Vec<GalleryItemSpec<'_>> = shown
        .iter()
        .zip(wids.iter())
        .map(|(opt, wid)| GalleryItemSpec {
            widget_id: wid.as_str(),
            accessible_name: opt.label,
            caption: Some(opt.label),
            tooltip: Some(opt.subtitle),
            selected: opt.id == preview_id,
            enabled: input.enabled,
            disabled_reason: modal_reason(input.enabled),
            command_id: Some("graph.setKind"),
            value: Some(json!({ "sheet_id": gs_id.as_str(), "option_id": opt.id })),
        })
        .collect();

    let more_label = tr(locale, "toolbar.more_ellipsis");
    let more_w = measure_gallery_more_width(&ctx.debug_painter(), tokens, more_label);
    let card_w = m.min_toolbar_target_pt * 3.0 + m.space_md;
    let card_h = m.action_strip_h - m.space_xs;
    let out = popover_gallery(
        ctx,
        tokens,
        Some(meta),
        &PopoverGallerySpec {
            area_id: Id::unique("egui_shell.toolbar.graph_type_gallery_popup"),
            container_widget_id: "popup.toolbar.graph_type",
            container_label: tr(locale, "toolbar.graph_type"),
            anchor,
            well: GalleryWellSpec {
                gallery_id: "toolbar.graph_type_gallery",
                card_size: Vec2::new(card_w, card_h),
                max_columns: Some(3),
                z_layer: ZLayer::DropdownMenu,
                action_rank: None,
                well_height: None,
                well_padding: Vec2::new(m.space_xs, m.space_xs),
                card_gap: m.space_xs,
                outer_radius_pt: m.radius_lg,
                more: Some(GalleryMoreSpec {
                    widget_id: "toolbar.graph_type.more",
                    label: more_label,
                    accessible_name: tr(locale, "cmd.ui.changeGraphType.open"),
                    tooltip: command_tooltip(input.app, "ui.changeGraphType.open").map(|t| t.summary),
                    command_id: Some("ui.changeGraphType.open"),
                    enabled: input.enabled,
                    disabled_reason: modal_reason(input.enabled),
                }),
                more_width: Some(more_w),
            },
        },
        &items,
        |painter, rect, card_idx, _selected| {
            if let Some(opt) = shown.get(card_idx) {
                paint_graph_type_thumbnail(painter, rect, opt.thumbnail, tokens, false);
            }
        },
    );

    state.graph_type_hover_option_id = out.hovered_index.and_then(|idx| shown.get(idx)).map(|opt| opt.id.to_owned());

    if let Some(hit) = out.clicked_index
        && let Some(opt) = shown.get(hit)
    {
        if opt.id != active_id
            && let Some(gs) = input.app.document().graph_sheet(&gs_id)
        {
            let mut cgt = ChangeGraphTypeState::default();
            cgt.open_for_graph(gs, input.app.document());
            cgt.selected_option_id = opt.id.to_owned();
            for intent in cgt.commit_intents(input.app.document()) {
                intents.push_engine(&intent.command_id, intent.params);
            }
        }
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
    } else if out.more_clicked {
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
        intents.push_ui("ui.changeGraphType.open", json!({}));
    } else if !input.enabled || out.dismissed {
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
    }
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

const SEARCH_CAPSULE_W_PT: f32 = 176.0;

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

    // V3.7: Merged macOS top strip carries traffic lights, Logo/Home, and centered title + dirty dot.
    // `New`, `Undo`, `Redo`, `Pane`, and `Search` live in the Tier-2 captioned toolbar band.
    let leading_w = crate::egui_shell::brand::TOOLBAR_MARK_SIZE.x + m.space_md;
    let middle_left = (leading_x + leading_w + gap).min(strip_rect.right() - side_pad);
    let middle_right = (strip_rect.right() - side_pad).max(middle_left);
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
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, control_h, meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
        });
    });

    render_macos_top_strip_title(ui, tokens, meta, middle_rect, strip_rect.center().x, ctx_in.project_title, ctx_in.dirty);
}

#[derive(Clone, Debug)]
struct DropdownOptionSpec {
    widget_id: String,
    label: String,
    command_id: String,
    variant: Option<String>,
    params: Value,
    is_engine: bool,
    enabled: bool,
    disabled_reason: Option<String>,
    tooltip: String,
    shortcut: String,
    retarget_sheet_id: Option<SheetId>,
}

#[derive(Clone, Debug)]
struct BandItemSpec {
    action: Tier2ActionSpec,
    dropdown_items: Vec<DropdownOptionSpec>,
    split_trigger: Option<Tier2ActionSpec>,
    opens_graph_type_gallery: bool,
    opens_palette_gallery: bool,
    opens_split_menu: bool,
}

impl BandItemSpec {
    fn flat(action: Tier2ActionSpec) -> Self {
        Self {
            action,
            dropdown_items: Vec::new(),
            split_trigger: None,
            opens_graph_type_gallery: false,
            opens_palette_gallery: false,
            opens_split_menu: false,
        }
    }

    const fn with_ink(mut self, ink: ToolbarIconInk) -> Self {
        self.action.ink = ink;
        self
    }

    const fn with_active_fill(mut self, active_fill: bool) -> Self {
        self.action.active_fill = active_fill;
        self
    }

    fn with_dropdown(mut self, items: Vec<DropdownOptionSpec>) -> Self {
        self.dropdown_items = items;
        self
    }

    fn split_with(mut self, trigger: BandItemSpec) -> Self {
        self.dropdown_items = trigger.dropdown_items;
        self.split_trigger = Some(trigger.action);
        self
    }
}

const SPLIT_CHEVRON_W_PT: f32 = 24.0;

#[derive(Clone, Debug)]
struct CaptionedGroupDef {
    id: CaptionedGroupId,
    widget_id: &'static str,
    caption: String,
    icon: IconId,
    ink: ToolbarIconInk,
    rows: [Vec<BandItemSpec>; 2],
}

fn band_item_to_dropdown_opt(item: &BandItemSpec) -> DropdownOptionSpec {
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

fn collect_group_dropdown_options(group: &CaptionedGroupDef) -> Vec<DropdownOptionSpec> {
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
    let rows_w = group.rows.iter().fold(0.0_f32, |w, row| w.max(band_row_width(row, cell, m.space_xs)));
    let width = caption_w.max(rows_w);
    CaptionedGroupSpec {
        id: group.id,
        full_labelled_w_pt: width,
        icon_only_w_pt: width,
        primary_only_w_pt: width,
        collapsed_dropdown_w_pt: cell.max(caption_w),
        compact_dropdown_w_pt: cell,
        compact_icon_dropdown_w_pt: cell,
    }
}

fn paint_chevron_down(painter: &egui::Painter, center: Pos2, color: Color32, size: f32) {
    let half_w = size * 0.5;
    let half_h = size * 0.28;
    painter.line_segment([Pos2::new(center.x - half_w, center.y - half_h), Pos2::new(center.x, center.y + half_h)], Stroke::new(1.3, color));
    painter.line_segment([Pos2::new(center.x, center.y + half_h), Pos2::new(center.x + half_w, center.y - half_h)], Stroke::new(1.3, color));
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

    let role = if act.rank == ActionRank::Primary && act.enabled { ButtonRole::Primary } else { ButtonRole::Ghost };
    let hovered = act.enabled && resp.hovered();
    let pressed = act.enabled && resp.is_pointer_button_down_on();
    let (mut bg, mut stroke) = super::ui_kit::role_colors(tokens, role, selected, act.enabled, hovered, pressed, None);
    if role == ButtonRole::Primary {
        bg = tokens.toolbar_cta_fill(act.ink, hovered, pressed);
    }
    if act.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    let radius = super::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let fg = if !act.enabled {
        tokens.text_disabled
    } else if role == ButtonRole::Primary {
        tokens.on_accent
    } else if selected {
        tokens.selected_accent_text()
    } else if hovered {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_pt));
    if chevron {
        let chev_center = Pos2::new(rect.center().x - 2.0, rect.center().y);
        paint_chevron_down(ui.painter(), chev_center, fg, 5.5);
    } else if act.active_fill && act.icon.has_fill() {
        paint_icon_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Fill, fg);
    } else {
        let palette = IconPalette::toolbar_duotone(tokens, act.ink, fg, act.enabled, role == ButtonRole::Primary);
        paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Duotone, palette);
    }
    if has_dropdown_indicator && !chevron {
        let ind_col = if role == ButtonRole::Primary { tokens.on_accent } else { tokens.text_muted };
        paint_chevron_down(ui.painter(), Pos2::new(rect.right() - 5.5, rect.bottom() - 5.0), ind_col, 4.5);
    }
    #[cfg(any(test, feature = "test-support"))]
    meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Cell { widget_id: act.widget_id.clone(), rect, icon: icon_rect });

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
    _meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Caption { group_id: group.widget_id, rect });
}

fn paint_toolbar_caption(ui: &egui::Ui, tokens: &Tokens, caption: &str, rect: Rect) {
    let galley = ui.painter().layout_no_wrap(caption.to_owned(), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    let pos = Pos2::new(rect.center().x - galley.size().x * 0.5, super::ui_kit::centered_singleline_text_y(rect, &galley));
    ui.painter().with_clip_rect(rect).galley(pos, galley, tokens.text_muted);
}

fn paint_band_divider(ui: &mut egui::Ui, tokens: &Tokens, height: f32, _meta: &mut FrameInspectMeta) {
    let m = tokens.metrics;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(m.space_lg, height), Sense::hover());
    super::ui_kit::paint_vline_snapped(
        ui.painter(),
        rect.center().x,
        rect.top() + m.space_xxs,
        rect.bottom() - m.space_xxs,
        Stroke::new(m.stroke_thin_pt, tokens.divider),
    );
    #[cfg(any(test, feature = "test-support"))]
    _meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Divider { rect });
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

    let mut left_resp = ui.interact(
        left_rect,
        ui.make_persistent_id(("split_main", &act.widget_id)),
        if act.enabled { Sense::click() } else { Sense::hover() },
    );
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

    let role = if act.rank == ActionRank::Primary && act.enabled { ButtonRole::Primary } else { ButtonRole::Ghost };
    let radius = super::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);

    // Unified outer frame: quiet at rest, one bounded control on hover/open/focus.
    let (mut outer_bg, mut outer_stroke) =
        super::ui_kit::role_colors(tokens, role, selected || trig_open, act.enabled || trigger.enabled, any_hov, left_press || right_press, None);
    if role == ButtonRole::Primary {
        outer_bg = tokens.toolbar_cta_fill(act.ink, any_hov, left_press || right_press);
    } else if any_hov && !selected && !trig_open {
        outer_bg = tokens.hover_bg.linear_multiply(0.55);
        outer_stroke = Stroke::new(m.stroke_thin_pt, tokens.border);
    }
    if any_focus {
        outer_stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    if outer_bg != Color32::TRANSPARENT || outer_stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), outer_rect, radius, outer_bg, outer_stroke, StrokeKind::Inside);
    }

    // Distinct half-highlight on the hovered or open segment.
    if role == ButtonRole::Ghost {
        if left_hov || left_press {
            let half_r = CornerRadius { nw: radius.nw, sw: radius.sw, ne: 0, se: 0 };
            let bg = if left_press { tokens.active_bg } else { tokens.hover_bg };
            paint_rect_snapped(ui.painter(), left_rect, half_r, bg, Stroke::NONE, StrokeKind::Inside);
        } else if right_hov || right_press || trig_open {
            let half_r = CornerRadius { nw: 0, sw: 0, ne: radius.ne, se: radius.se };
            let bg = if right_press || trig_open { tokens.active_bg } else { tokens.hover_bg };
            paint_rect_snapped(ui.painter(), right_rect, half_r, bg, Stroke::NONE, StrokeKind::Inside);
        }
    }

    // Hover/open-only hairline divider between halves (V7.6).
    if any_hov || trig_open || any_focus {
        let inset = m.space_sm;
        let div_col = if role == ButtonRole::Primary { tokens.on_accent.gamma_multiply(0.45) } else { tokens.divider };
        super::ui_kit::paint_vline_snapped(
            ui.painter(),
            left_rect.right(),
            outer_rect.top() + inset,
            outer_rect.bottom() - inset,
            Stroke::new(m.stroke_thin_pt, div_col),
        );
    }

    let left_fg = if !act.enabled {
        tokens.text_disabled
    } else if role == ButtonRole::Primary {
        tokens.on_accent
    } else if selected {
        tokens.selected_accent_text()
    } else if left_hov {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let right_fg = if !trigger.enabled {
        tokens.text_disabled
    } else if role == ButtonRole::Primary {
        tokens.on_accent
    } else if trig_open {
        tokens.selected_accent_text()
    } else if right_hov {
        tokens.text_strong
    } else {
        tokens.text_muted
    };

    let icon_rect = Rect::from_center_size(left_rect.center(), Vec2::splat(icon_pt));
    if act.active_fill && act.icon.has_fill() {
        paint_icon_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Fill, left_fg);
    } else {
        let palette = IconPalette::toolbar_duotone(tokens, act.ink, left_fg, act.enabled, role == ButtonRole::Primary);
        paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), act.icon, IconWeight::Duotone, palette);
    }
    #[cfg(any(test, feature = "test-support"))]
    let chev_icon_rect = Rect::from_center_size(right_rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
    paint_chevron_down(ui.painter(), Pos2::new(right_rect.center().x - 2.0, right_rect.center().y), right_fg, 5.5);

    #[cfg(any(test, feature = "test-support"))]
    {
        meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Cell { widget_id: act.widget_id.clone(), rect: left_rect, icon: icon_rect });
        meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Cell {
            widget_id: trigger.widget_id.clone(),
            rect: right_rect,
            icon: chev_icon_rect,
        });
        meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Split { rect: outer_rect });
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
        act.primary || act.active_fill || (normal_dropdown && state.open_dropdown_id.as_deref() == Some(act.widget_id.as_str()))
    };

    if let Some(trigger) = &item.split_trigger {
        let trig_open = state.open_dropdown_id.as_deref() == Some(trigger.widget_id.as_str());
        let (clicked, outer_rect, opt_activated) =
            render_split_band_button(ui, tokens, meta, act, trigger, selected, trig_open, size, icon_pt);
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
            ink: group.ink,
            active_fill: false,
            label: group.caption.clone(),
            shortcut: String::new(),
            tooltip: String::new(),
            command_id: String::new(),
            params: Value::Null,
            is_engine: false,
            enabled,
            disabled_reason: modal_reason(enabled).map(str::to_owned),
            primary: false,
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
        let width = measured.icon_only_w_pt;
        let rows_w = group.rows.iter().map(|row| band_row_width(row, cell, m.space_xs)).fold(0.0, f32::max);
        let body_h = cell * 2.0 + m.space_xs;
        ui.allocate_ui_with_layout(Vec2::new(width, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = m.space_xs;
            render_group_caption_row(ui, tokens, group, width, meta);
            ui.allocate_ui_with_layout(Vec2::new(rows_w, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                for row in &group.rows {
                    if row.is_empty() {
                        continue;
                    }
                    ui.allocate_ui_with_layout(Vec2::new(rows_w, cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = m.space_xs;
                        // If a single split button fills a 2-cell row (e.g. Clipboard Paste), widen its main cell to match the row width cleanly.
                        let row_w = band_row_width(row, cell, m.space_xs);
                        let extra_main = if row.len() == 1 && row[0].split_trigger.is_some() && rows_w > row_w {
                            rows_w - row_w
                        } else {
                            0.0
                        };
                        for item in row {
                            render_band_slot(
                                ui,
                                tokens,
                                item,
                                Vec2::new(cell + extra_main, cell),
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
        });
    }
}

fn render_captioned_toolbar(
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
    let gap = m.space_xs;
    let sep_w = m.space_lg;
    let cell = m.toolbar_cell_pt();
    let compact_mode = ctx_in.layout.compact_toolbar;
    let include_leading_home = !ctx_in.host_draws_menu_bar;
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
            .max(ui.painter().layout_no_wrap(utilities_title.to_owned(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x + gap * 2.0)
            .max(search_pill_min_w)
    };

    let groups: Vec<CaptionedGroupDef> = collect_captioned_groups(app, enabled, ctx_in.has_pending_edit, ctx_in.host_draws_menu_bar, ctx_in.layout_dpi)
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
        primary: false,
        rank: ActionRank::Secondary,
        retarget_sheet_id: None,
    };

    let mut active_dropdown: Option<ActiveDropdownState> = None;

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if include_leading_home {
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
                paint_band_divider(ui, tokens, band_h, meta);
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

        if include_trailing_utility {
            let show_sep = any_visible || fit.show_more_button;
            let filler = (ui.available_width() - utilities_width - if show_sep { sep_w } else { 0.0 }).max(0.0);
            ui.add_space(filler);
            if show_sep {
                paint_band_divider(ui, tokens, band_h, meta);
            }
            ui.allocate_ui_with_layout(Vec2::new(utilities_width, band_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                if !compact_mode {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(utilities_width, m.toolbar_caption_pt()), Sense::hover());
                    paint_toolbar_caption(ui, tokens, utilities_title, rect);
                    #[cfg(any(test, feature = "test-support"))]
                    meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Caption { group_id: "toolbar.group.workspace", rect });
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
                    let icon_fg = if !enabled {
                        tokens.text_disabled
                    } else if hovered {
                        tokens.text_strong
                    } else {
                        tokens.icon
                    };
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
                    let icon_pal = IconPalette::toolbar_duotone(tokens, ToolbarIconInk::Neutral, icon_fg, enabled, false);
                    paint_icon_with_palette_at(
                        &clip,
                        Pos2::new(start_x + icon_sz * 0.5, pill_rect.center().y),
                        icon_sz,
                        IconId::MagnifyingGlass,
                        IconWeight::Duotone,
                        icon_pal,
                    );
                    let text_pos = Pos2::new(
                        start_x + icon_sz + inner_gap,
                        super::ui_kit::centered_singleline_text_y(pill_rect, &text_galley),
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
                        ink: ToolbarIconInk::Create,
                        active_fill: false,
                        label: cite_lbl.to_owned(),
                        shortcut: String::new(),
                        tooltip: String::from("Copy BibTeX, RIS, CSL-JSON, or plain-text citation"),
                        command_id: String::from("app.cite"),
                        params: json!({}),
                        is_engine: false,
                        enabled,
                        disabled_reason: modal_reason(enabled).map(str::to_owned),
                        primary: false,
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
                        primary: false,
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
        Self { widget_id, icon, label, command_id, params: json!({}), enabled, disabled_reason: None, primary: false }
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

struct CommandDropdownBuilder<'a> {
    app: &'a UiApp,
    modal_enabled: bool,
}

fn quick_analysis_shortcuts_for_sheet(ds: &DataSheet) -> Vec<(&'static str, &'static str, &'static str, IconId)> {
    match ds.kind() {
        TableKind::Xy => {
            vec![("linear_reg", "Linear", "linear_regression", IconId::CurveFit), ("nonlinear", "Fit", "nonlinear", IconId::ScatterCurve)]
        }
        TableKind::Column => {
            if ds.archetype.column_count() == 2 {
                vec![("descriptive", "Desc", "descriptive_stats", IconId::Histogram), ("t_test", "t-Test", "unpaired_t", IconId::BarChart)]
            } else if ds.archetype.column_count() >= 3 {
                vec![("descriptive", "Desc", "descriptive_stats", IconId::Histogram), ("one_way_anova", "ANOVA", "one_way_anova", IconId::BarChart)]
            } else {
                vec![("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
            }
        }
        TableKind::Grouped => {
            vec![("two_way_anova", "2-Way", "two_way_anova", IconId::BarChart), ("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
        }
        TableKind::Contingency | TableKind::PartsOfWhole => {
            vec![("contingency", "Chi-Sq", "contingency", IconId::ContingencyGrid)]
        }
        TableKind::Survival => vec![("kaplan_meier", "Survival", "kaplan_meier", IconId::SurvivalSteps)],
        TableKind::Nested => {
            if ds.archetype.column_count() == 2 {
                vec![("nested_t", "Nested t", "nested_t", IconId::BoxWhisker)]
            } else {
                vec![("nested_anova", "Nested", "nested_anova", IconId::BoxWhisker)]
            }
        }
        TableKind::MultipleVariables => {
            let cont_count = match &ds.archetype {
                TableArchetype::MultipleVariables(mv) => mv.variables.iter().filter(|v| v.role == VariableRole::Continuous).count(),
                _ => 0,
            };
            if cont_count >= 2 {
                vec![("pca", "PCA", "pca", IconId::PcaBiplot), ("correlation", "Corr", "correlation_matrix", IconId::HeatmapGrid)]
            } else {
                vec![("pca", "PCA", "pca", IconId::PcaBiplot), ("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
            }
        }
    }
}

impl<'a> CommandDropdownBuilder<'a> {
    fn cmd_opt(&self, wid: &str, label: &str, command_id: &str, is_engine: bool, params: Value, variant: Option<&str>) -> DropdownOptionSpec {
        let doc_enabled = ui_command_enabled(self.app, command_id);
        let eff_enabled = self.modal_enabled && doc_enabled;
        let disabled_reason = if !self.modal_enabled {
            Some(String::from("modal dialog is active"))
        } else if !doc_enabled {
            Some(command_disabled_reason_for_app(self.app, command_id).to_owned())
        } else {
            None
        };
        let tip = command_tooltip(self.app, command_id);
        let shortcut = resolve_command_shortcut_for_platform(self.app, command_id, tip.as_ref());
        DropdownOptionSpec {
            widget_id: wid.to_owned(),
            label: label.to_owned(),
            command_id: command_id.to_owned(),
            variant: variant.map(str::to_owned),
            params,
            is_engine,
            enabled: eff_enabled,
            disabled_reason,
            tooltip: format_command_tooltip(tip.as_ref()),
            shortcut,
            retarget_sheet_id: None,
        }
    }

    fn ui_act(&self, wid: &str, icon: IconId, label: &str, cmd: &str, enabled: bool, primary: bool) -> BandItemSpec {
        self.ui_act_params(wid, icon, label, cmd, json!({}), enabled, primary, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_act_params(
        &self,
        wid: &str,
        icon: IconId,
        label: &str,
        cmd: &str,
        params: Value,
        enabled: bool,
        primary: bool,
        disabled_reason_override: Option<&'a str>,
    ) -> BandItemSpec {
        let doc_en = cmd.is_empty() || ui_command_enabled(self.app, cmd);
        let eff = self.modal_enabled && enabled && doc_en;
        let reason = (!eff).then(|| {
            if !self.modal_enabled {
                "modal dialog is active"
            } else if let Some(override_reason) = disabled_reason_override {
                override_reason
            } else if !cmd.is_empty() && !doc_en {
                command_disabled_reason_for_app(self.app, cmd)
            } else {
                "Command unavailable"
            }
        });
        BandItemSpec::flat(make_ui_action(
            self.app,
            Tier2ActionInput::new(wid, icon, label, cmd, eff).params(params).disabled_reason(reason).primary(primary),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn eng_act(&self, wid: &str, icon: IconId, label: &str, cmd: &str, enabled: bool, params: Value, primary: bool) -> BandItemSpec {
        let doc_en = cmd.is_empty() || ui_command_enabled(self.app, cmd);
        let eff = self.modal_enabled && enabled && doc_en;
        let reason = (!eff).then(|| {
            if !self.modal_enabled {
                "modal dialog is active"
            } else if !cmd.is_empty() && !doc_en {
                command_disabled_reason_for_app(self.app, cmd)
            } else {
                "Command unavailable"
            }
        });
        BandItemSpec::flat(make_engine_action(
            self.app,
            Tier2ActionInput::new(wid, icon, label, cmd, eff).params(params).disabled_reason(reason).primary(primary),
            true,
        ))
    }
}

fn collect_captioned_groups(
    app: &UiApp,
    modal_enabled: bool,
    has_pending_edit: bool,
    host_draws_menu_bar: bool,
    layout_dpi: u16,
) -> Vec<CaptionedGroupDef> {
    let doc = app.document();
    let locale = app.locale.as_str();
    let context = detect_tier2_context(app);
    let b = CommandDropdownBuilder { app, modal_enabled };
    let has_pending = has_pending_edit || app.egui_views.trailing_studio.has_effective_pending_edit(doc);
    let can_undo = app.session().undo_depth() > 0 || has_pending;
    let can_redo = !has_pending && app.session().redo_depth() > 0;
    let active_id_str = doc.active_sheet_id.as_ref().map_or("", SheetId::as_str);
    let active_frozen = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen);

    let file_group = || {
        let new_btn = b
            .eng_act(
                "toolbar.new",
                IconId::FilePlus,
                tr(locale, "toolbar.new"),
                "project.new",
                true,
                json!({}),
                matches!(context, Tier2SheetContext::EmptyWorkspace),
            )
            .with_ink(ToolbarIconInk::Create);
        let new_options = b.ui_act("toolbar.new.options", IconId::FilePlus, tr(locale, "toolbar.new_options"), "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.new.project", tr(locale, "toolbar.new"), "project.new", true, json!({}), None),
            b.cmd_opt("toolbar.new.template", tr(locale, "menu.file.new_from_template"), "project.instantiateTemplate", true, json!({}), None),
            b.cmd_opt("toolbar.new.example", tr(locale, "menu.file.open_example"), "ui.project.openExample", false, json!({}), None),
        ]);
        let open_btn = b.ui_act("toolbar.open", IconId::FolderOpen, tr(locale, "toolbar.open"), "project.open", true, false);
        let save_options =
            b.ui_act("toolbar.save.options", IconId::FloppyDisk, tr(locale, "toolbar.save_options"), "", true, false).with_dropdown(vec![
                b.cmd_opt("toolbar.save.default", tr(locale, "toolbar.save"), "project.save", false, json!({}), None),
                b.cmd_opt("toolbar.save_as", tr(locale, "menu.file.save_as"), "file.save_as", false, json!({}), None),
                b.cmd_opt("toolbar.save_template", tr(locale, "menu.file.save_template"), "project.saveTemplate", false, json!({}), None),
            ]);
        let save_btn = b.ui_act("toolbar.save", IconId::FloppyDisk, tr(locale, "toolbar.save"), "project.save", true, false).split_with(save_options);
        let example_btn = b
            .ui_act("toolbar.open_example", IconId::BookOpen, tr(locale, "menu.file.open_example"), "ui.project.openExample", true, false)
            .with_ink(ToolbarIconInk::Create);
        CaptionedGroupDef {
            id: CaptionedGroupId::File,
            widget_id: "toolbar.group.file",
            caption: tr(locale, "menu.file").to_owned(),
            icon: IconId::FolderOpen,
            ink: ToolbarIconInk::Neutral,
            rows: [vec![new_btn.split_with(new_options), open_btn], vec![save_btn, example_btn]],
        }
    };

    let sheet_group = || {
        let new_sheet_btn = b
            .ui_act("toolbar.new_sheet", IconId::StackPlus, tr(locale, "toolbar.group.sheet"), "", true, false)
            .with_ink(ToolbarIconInk::Create)
            .with_dropdown(vec![
                b.cmd_opt(
                    "toolbar.new_sheet.data",
                    tr(locale, "menu.insert.new_data_table"),
                    "sheet.createData",
                    true,
                    json!({ "kind": "column", "cols": 3, "rows": 8 }),
                    None,
                ),
                b.cmd_opt("toolbar.new_sheet.analysis", tr(locale, "menu.insert.new_analysis"), "ui.analyze.open", false, json!({}), None),
                b.cmd_opt("toolbar.new_sheet.graph", tr(locale, "menu.insert.new_graph"), "ui.graph.create.open", false, json!({}), None),
                b.cmd_opt("toolbar.new_sheet.layout", tr(locale, "menu.insert.new_layout"), "layout.create", true, json!({}), None),
            ]);
        let del_btn = b
            .eng_act(
                "toolbar.sheet_delete",
                IconId::Trash,
                "Delete",
                "sheet.delete",
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str }),
                false,
            )
            .with_ink(ToolbarIconInk::Destructive);
        let freeze_cmd = if active_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
        let freeze_lbl = if active_frozen { "Unfreeze" } else { "Freeze" };
        let freeze_btn = b
            .eng_act(
                "toolbar.sheet_freeze",
                IconId::Snowflake,
                freeze_lbl,
                freeze_cmd,
                doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()),
                json!({ "sheet_id": active_id_str }),
                false,
            )
            .with_ink(ToolbarIconInk::Data)
            .with_active_fill(active_frozen);
        let rename_btn = b
            .ui_act("toolbar.sheet_rename", IconId::PencilSimple, "Rename", "ui.sheet.rename.open", !active_id_str.is_empty(), false)
            .with_ink(ToolbarIconInk::Data);
        let reorder_btn = b
            .ui_act("toolbar.sheet_reorder", IconId::Stack, "Reorder", "ui.sheet.reorder.open", doc.total_sheet_count() > 1, false)
            .with_ink(ToolbarIconInk::Neutral);
        let note_btn = b
            .eng_act(
                "toolbar.add_floating_note",
                IconId::Sticker,
                "Note",
                "sheet.addFloatingNote",
                !active_id_str.is_empty() && !active_frozen,
                json!({ "sheet_id": active_id_str }),
                false,
            )
            .with_ink(ToolbarIconInk::Create);
        CaptionedGroupDef {
            id: CaptionedGroupId::Sheet,
            widget_id: "toolbar.group.sheet",
            caption: tr(locale, "toolbar.group.sheet").to_owned(),
            icon: IconId::StackPlus,
            ink: ToolbarIconInk::Create,
            rows: [vec![new_sheet_btn, rename_btn, note_btn], vec![del_btn, freeze_btn, reorder_btn]],
        }
    };

    let undo_group = || {
        let mut undo_spec = make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.undo", IconId::ArrowUUpLeft, tr(locale, "toolbar.undo"), "edit.undo", modal_enabled && can_undo)
                .disabled_reason((!(modal_enabled && can_undo)).then_some(if modal_enabled {
                    tr(locale, "tooltip.disabled.nothing_undo")
                } else {
                    "modal dialog is active"
                })),
            can_undo,
        );
        undo_spec.rank = ActionRank::Overflow;
        let mut redo_spec = make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.redo", IconId::ArrowUUpRight, tr(locale, "toolbar.redo"), "edit.redo", modal_enabled && can_redo)
                .disabled_reason((!(modal_enabled && can_redo)).then_some(if modal_enabled {
                    tr(locale, "tooltip.disabled.nothing_redo")
                } else {
                    "modal dialog is active"
                })),
            can_redo,
        );
        redo_spec.rank = ActionRank::Overflow;
        CaptionedGroupDef {
            id: CaptionedGroupId::Undo,
            widget_id: "toolbar.group.undo",
            caption: tr(locale, "menu.edit.undo").to_owned(),
            icon: IconId::ArrowUUpLeft,
            ink: ToolbarIconInk::Neutral,
            rows: [vec![BandItemSpec::flat(undo_spec)], vec![BandItemSpec::flat(redo_spec)]],
        }
    };

    let clipboard_group = || {
        let cut_btn = b.ui_act("toolbar.cut", IconId::Scissors, tr(locale, "menu.edit.cut"), "edit.cut", true, false);
        let copy_btn = b.ui_act("toolbar.copy", IconId::Copy, tr(locale, "menu.edit.copy"), "edit.copy", true, false);
        let paste_btn = b.ui_act("toolbar.paste", IconId::ClipboardText, tr(locale, "menu.edit.paste"), "edit.paste", true, false);
        let paste_sp_btn =
            b.ui_act("toolbar.paste_special", IconId::ClipboardText, tr(locale, "menu.edit.paste_special"), "", true, false).with_dropdown(vec![
                b.cmd_opt("toolbar.paste_special.default", tr(locale, "menu.edit.paste"), "edit.paste", false, json!({}), None),
                b.cmd_opt("toolbar.paste_special.paste", tr(locale, "menu.edit.paste_special"), "table.paste", false, json!({}), None),
                b.cmd_opt("toolbar.paste_special.transpose", tr(locale, "menu.edit.paste_transpose"), "table.pasteTranspose", false, json!({}), None),
                b.cmd_opt("toolbar.paste_special.link", tr(locale, "menu.edit.paste_link"), "table.pasteLink", true, json!({}), None),
                b.cmd_opt("toolbar.paste_special.result", "Paste Result Table", "edit.pasteResultTable", true, json!({}), None),
                b.cmd_opt("toolbar.paste_special.image", "Paste Image", "edit.pasteImage", true, json!({}), None),
            ]);
        CaptionedGroupDef {
            id: CaptionedGroupId::Clipboard,
            widget_id: "toolbar.group.clipboard",
            caption: tr(locale, "toolbar.group.clipboard").to_owned(),
            icon: IconId::ClipboardText,
            ink: ToolbarIconInk::Neutral,
            rows: [vec![cut_btn, copy_btn], vec![paste_btn.split_with(paste_sp_btn)]],
        }
    };

    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();
    let rs_is_imported = rs_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(curvebook_doc::ResultSheet::is_imported);
    let edit_en = modal_enabled && on_result_sheet && !rs_is_imported;
    let edit_reason = if !modal_enabled {
        Some("modal dialog is active")
    } else if !on_result_sheet {
        Some("Open a ResultSheet to edit analysis parameters")
    } else if rs_is_imported {
        Some("imported result snapshots are read-only")
    } else {
        None
    };

    let analysis_group = |primary_analyze: bool| {
        let analyze_btn = b
            .ui_act("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze"), "ui.analyze.open", true, primary_analyze)
            .with_ink(ToolbarIconInk::Analysis);
        if matches!(context, Tier2SheetContext::ResultSheet) {
            let params_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, "Parameters", "ui.editParams.open", edit_en)
                    .disabled_reason(edit_reason)
                    .primary(true),
            ))
            .with_ink(ToolbarIconInk::Analysis);
            let mut retarget_spec = make_ui_action(
                app,
                Tier2ActionInput::new(
                    "toolbar.change_data",
                    IconId::GitFork,
                    tr(locale, "toolbar.data_analyzed"),
                    "analysis.retargetData",
                    modal_enabled && on_result_sheet,
                ),
            );
            retarget_spec.retarget_sheet_id = rs_id.clone();
            let retarget_btn = BandItemSpec::flat(retarget_spec).with_ink(ToolbarIconInk::Analysis);
            let recalculate_btn = b
                .eng_act(
                    "toolbar.recalculate",
                    IconId::ArrowsClockwise,
                    tr(locale, "cmd.analysis.run"),
                    "analysis.run",
                    on_result_sheet && !rs_is_imported,
                    json!({ "sheet_id": rs_id.as_ref().map(SheetId::as_str) }),
                    false,
                )
                .with_ink(ToolbarIconInk::Analysis);
            let clone_btn = b
                .ui_act("toolbar.clone_pipeline", IconId::FlowArrow, "Clone", "ui.clonePipeline.open", true, false)
                .with_ink(ToolbarIconInk::Analysis);
            let power_btn = b
                .ui_act("toolbar.power_wizard", IconId::Sigma, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false)
                .with_ink(ToolbarIconInk::Analysis);
            CaptionedGroupDef {
                id: CaptionedGroupId::Analysis,
                widget_id: "toolbar.group.analysis",
                caption: tr(locale, "toolbar.group.analysis").to_owned(),
                icon: IconId::CurvePlus,
                ink: ToolbarIconInk::Analysis,
                rows: [vec![params_btn, retarget_btn, analyze_btn], vec![recalculate_btn, clone_btn, power_btn]],
            }
        } else {
            let params_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, "Params", "ui.editParams.open", edit_en).disabled_reason(edit_reason),
            ))
            .with_ink(ToolbarIconInk::Analysis);
            let clone_btn = b
                .ui_act("toolbar.clone_pipeline", IconId::FlowArrow, "Clone", "ui.clonePipeline.open", true, false)
                .with_ink(ToolbarIconInk::Analysis);
            let mut quick_btns: Vec<BandItemSpec> = if matches!(context, Tier2SheetContext::DataStructured | Tier2SheetContext::DataMultipleVariables)
                && let Some(active_ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id))
            {
                quick_analysis_shortcuts_for_sheet(active_ds)
                    .into_iter()
                    .map(|(suffix, label, preset, icon)| {
                        b.ui_act_params(
                            &format!("toolbar.quick_analyze.{suffix}"),
                            icon,
                            label,
                            "ui.analyze.quick",
                            json!({ "sheet_id": active_ds.id.as_str(), "preset": preset }),
                            true,
                            false,
                            None,
                        )
                        .with_ink(ToolbarIconInk::Analysis)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let transform_btn = b
                .eng_act(
                    "toolbar.transform_run",
                    IconId::Funnel,
                    tr(locale, "toolbar.extract_rearrange"),
                    "transform.run",
                    !active_id_str.is_empty(),
                    json!({ "sheet_id": active_id_str }),
                    false,
                )
                .with_ink(ToolbarIconInk::Analysis);
            let power_btn = b
                .ui_act("toolbar.power_wizard", IconId::Sigma, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false)
                .with_ink(ToolbarIconInk::Analysis);
            let _ = params_btn;
            let include_transform = primary_analyze && !matches!(context, Tier2SheetContext::DataMultipleVariables);
            let (top, bottom) = if primary_analyze && quick_btns.len() >= 2 {
                let mut top = vec![analyze_btn];
                top.extend(quick_btns.drain(..2));
                let mut bottom = Vec::new();
                if include_transform {
                    bottom.push(transform_btn);
                }
                bottom.push(clone_btn);
                bottom.push(power_btn);
                (top, bottom)
            } else if primary_analyze && quick_btns.len() == 1 {
                let mut top = vec![analyze_btn];
                top.append(&mut quick_btns);
                let mut bottom = Vec::new();
                if include_transform {
                    bottom.push(transform_btn);
                }
                bottom.push(clone_btn);
                if !include_transform {
                    bottom.push(power_btn);
                }
                (top, bottom)
            } else if primary_analyze {
                let mut bottom = Vec::new();
                if include_transform {
                    bottom.push(transform_btn);
                }
                bottom.push(clone_btn);
                (vec![analyze_btn, power_btn], bottom)
            } else {
                (vec![analyze_btn], vec![clone_btn])
            };
            CaptionedGroupDef {
                id: CaptionedGroupId::Analysis,
                widget_id: "toolbar.group.analysis",
                caption: tr(locale, "toolbar.group.analysis").to_owned(),
                icon: IconId::CurvePlus,
                ink: ToolbarIconInk::Analysis,
                rows: [top, bottom],
            }
        }
    };

    let import_export_group = || {
        let import_btn = b
            .ui_act("toolbar.import", IconId::ImportTable, tr(locale, "menu.file.import"), "", true, false)
            .with_ink(ToolbarIconInk::Data)
            .with_dropdown(vec![
                b.cmd_opt("toolbar.import.data", tr(locale, "cmd.ui.import.data.open"), "ui.import.data.open", false, json!({}), None),
                b.cmd_opt("toolbar.import.pzfx", tr(locale, "menu.file.import_pzfx"), "table.importPzfx", false, json!({}), None),
                b.cmd_opt("toolbar.import.prism", tr(locale, "menu.file.import_archive"), "table.importPrism", false, json!({}), None),
                b.cmd_opt("toolbar.import.reshape", tr(locale, "menu.file.import_reshape"), "ui.import.reshape.open", false, json!({}), None),
            ]);
        let mut opts = Vec::new();
        if matches!(context, Tier2SheetContext::ResultSheet) {
            opts.push(b.cmd_opt(
                "toolbar.export.res_csv",
                tr(locale, "menu.file.export_results_csv"),
                "ui.export.resultsCsv.open",
                false,
                json!({}),
                None,
            ));
            opts.push(b.cmd_opt(
                "toolbar.export.res_json",
                tr(locale, "menu.file.export_results_json"),
                "analysis.exportJson",
                false,
                json!({}),
                None,
            ));
            opts.push(b.cmd_opt(
                "toolbar.export.report",
                tr(locale, "menu.file.save_methods_report"),
                "result.generateReport",
                false,
                json!({}),
                None,
            ));
        } else {
            opts.push(b.cmd_opt(
                "toolbar.export.csv",
                tr(locale, "menu.file.export_data_table_csv"),
                "ui.export.tableCsv.open",
                false,
                json!({}),
                None,
            ));
        }
        opts.push(b.cmd_opt(
            "toolbar.export.all_csv",
            tr(locale, "menu.file.export_all_tables_csv"),
            "ui.export.allTablesCsv.open",
            false,
            json!({}),
            None,
        ));
        opts.push(b.cmd_opt("toolbar.export.pzfx", ".pzfx file…", "ui.export.pzfx.open", false, json!({}), None));
        opts.push(b.cmd_opt("toolbar.export.prism", ".prism file…", "ui.export.archive.open", false, json!({}), None));
        let export_btn = b
            .ui_act("toolbar.export", IconId::ExportTable, tr(locale, "menu.file.export"), "", true, false)
            .with_ink(ToolbarIconInk::Data)
            .with_dropdown(opts);
        let print_btn = b.ui_act("toolbar.print", IconId::Printer, tr(locale, "toolbar.print"), "ui.print.open", true, false);
        let (caption, row1, row2) = if matches!(context, Tier2SheetContext::ResultSheet) {
            (tr(locale, "menu.file.export").to_owned(), vec![export_btn], vec![print_btn])
        } else {
            (String::from("Transfer"), vec![import_btn], vec![export_btn])
        };
        CaptionedGroupDef {
            id: CaptionedGroupId::Export,
            widget_id: "toolbar.group.export",
            caption,
            icon: IconId::ExportTable,
            ink: ToolbarIconInk::Data,
            rows: [row1, row2],
        }
    };

    let export_figure_group = || {
        let export_fig = BandItemSpec::flat(make_ui_action(
            app,
            Tier2ActionInput::new("toolbar.export_figure", IconId::Export, tr(locale, "toolbar.export_svg"), "ui.export.figure.open", modal_enabled)
                .params(json!({ "dpi": layout_dpi }))
                .primary(true),
        ))
        .with_ink(ToolbarIconInk::Data);
        let preflight =
            b.ui_act("toolbar.preflight", IconId::SealCheck, "Preflight", "ui.canvas.preflight", true, false).with_ink(ToolbarIconInk::Data);
        let print_btn = b.ui_act("toolbar.print", IconId::Printer, tr(locale, "toolbar.print"), "ui.print.open", true, false);
        let cvd_btn = b
            .ui_act("toolbar.preview_filter", IconId::CheckCircle, "Color Vision Preview", "", true, false)
            .with_ink(ToolbarIconInk::Data)
            .with_dropdown(vec![
                b.cmd_opt("toolbar.cvd.normal", "Normal Vision", "ui.previewFilter.set", false, json!({ "filter": "normal" }), None),
                b.cmd_opt("toolbar.cvd.deut", "Deuteranopia", "ui.previewFilter.set", false, json!({ "filter": "deuteranopia" }), None),
                b.cmd_opt("toolbar.cvd.prot", "Protanopia", "ui.previewFilter.set", false, json!({ "filter": "protanopia" }), None),
                b.cmd_opt("toolbar.cvd.trit", "Tritanopia", "ui.previewFilter.set", false, json!({ "filter": "tritanopia" }), None),
                b.cmd_opt("toolbar.cvd.gray", "Grayscale Print", "ui.previewFilter.set", false, json!({ "filter": "grayscale" }), None),
            ]);
        CaptionedGroupDef {
            id: CaptionedGroupId::Export,
            widget_id: "toolbar.group.export",
            caption: tr(locale, "menu.file.export").to_owned(),
            icon: IconId::Export,
            ink: ToolbarIconInk::Data,
            rows: [vec![export_fig, preflight], vec![print_btn, cvd_btn]],
        }
    };

    let pane_group = || {
        let nav_open = app.nav.navigator_open && !app.egui_views.leading_collapsed_rail;
        let insp_open = app.nav.inspector_open && !app.egui_views.trailing_collapsed_rail;
        let family_open = app.family_open;
        let nav_btn = b
            .ui_act("toolbar.pane_navigator", IconId::SidebarSimple, tr(locale, "cmd.ui.navigator.toggle"), "ui.navigator.toggle", true, false)
            .with_active_fill(nav_open);
        let insp_btn = b
            .ui_act("toolbar.pane_inspector", IconId::SidebarRight, tr(locale, "cmd.ui.inspector.toggle"), "ui.inspector.toggle", true, false)
            .with_active_fill(insp_open);
        let split_enabled = doc.total_sheet_count() > 0;
        let split_reason = (!split_enabled).then_some("Open or create a sheet to split the workspace");
        let mut split_btn = b
            .ui_act_params(
                "toolbar.split",
                IconId::SquareSplitHorizontal,
                "Split",
                "ui.split.toggle",
                json!({}),
                split_enabled,
                false,
                split_reason,
            )
            .with_active_fill(app.split.enabled);
        split_btn.opens_split_menu = true;
        let family_btn = b
            .ui_act("toolbar.pane_family", IconId::TreeStructure, tr(locale, "cmd.ui.family.toggle"), "ui.family.toggle", true, false)
            .with_active_fill(family_open);
        CaptionedGroupDef {
            id: CaptionedGroupId::Pane,
            widget_id: "toolbar.group.pane",
            caption: tr(locale, "toolbar.group.pane").to_owned(),
            icon: IconId::SquareSplitHorizontal,
            ink: ToolbarIconInk::Neutral,
            rows: [vec![nav_btn, insp_btn], vec![split_btn, family_btn]],
        }
    };

    let help_group = || {
        let mut help_opts = vec![
            b.cmd_opt("toolbar.help.cite", tr(locale, "menu.help.cite"), "app.cite", false, json!({}), None),
            b.cmd_opt("toolbar.help.manual", tr(locale, "cmd.app.manual"), "app.manual", false, json!({}), None),
            b.cmd_opt("toolbar.help.feedback", tr(locale, "menu.help.feedback"), "app.feedback", false, json!({}), None),
        ];
        if !host_draws_menu_bar {
            help_opts.push(b.cmd_opt("toolbar.help.about", tr(locale, "menu.help.about"), "app.about", false, json!({}), None));
        }
        let help_btn = b.ui_act("toolbar.help", IconId::Question, tr(locale, "menu.help"), "", true, false).with_dropdown(help_opts);
        CaptionedGroupDef {
            id: CaptionedGroupId::Help,
            widget_id: "toolbar.group.help",
            caption: tr(locale, "menu.help").to_owned(),
            icon: IconId::Question,
            ink: ToolbarIconInk::Neutral,
            rows: [vec![help_btn], vec![]],
        }
    };

    let size_dropdown_btn = || {
        let preset_opts = submenu_variants_for_command("ui.canvas.applyPreset")
            .unwrap_or(&[])
            .iter()
            .map(|&(fallback, var)| {
                let lbl = localized_submenu_variant_label(locale, "ui.canvas.applyPreset", var, fallback);
                b.cmd_opt(&format!("toolbar.canvas_size.{var}"), lbl, "ui.canvas.applyPreset", false, json!({}), Some(var))
            })
            .collect();
        b.ui_act("toolbar.canvas_size", IconId::Ruler, "Size", "", true, false).with_ink(ToolbarIconInk::Graph).with_dropdown(preset_opts)
    };

    let sort_dropdown_btn = || {
        b.ui_act("toolbar.sort", IconId::SortAz, "Sort", "", true, false).with_ink(ToolbarIconInk::Data).with_dropdown(vec![
            b.cmd_opt("toolbar.sort.asc", "Sort Rows Ascending", "ui.table.sortRowsAsc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.desc", "Sort Rows Descending", "ui.table.sortRowsDesc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.titles", "Sort by Row Titles", "ui.table.sortByRowTitles", false, json!({}), None),
        ])
    };

    let text_group = || {
        let text_selected = crate::control_io::ui_commands::has_selected_text_annotation(app);
        let need_text_reason = tr(locale, "tooltip.disabled.need_text_selection");
        let font_btn = b
            .ui_act_params("toolbar.text_font", IconId::TextAa, "Font", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_font.sans", "Sans (ChartSans)", "ui.text.setFont", false, json!({ "font_family": "ChartSans" }), None),
                b.cmd_opt("toolbar.text_font.serif", "Serif (ChartSerif)", "ui.text.setFont", false, json!({ "font_family": "ChartSerif" }), None),
                b.cmd_opt("toolbar.text_font.mono", "Mono (ChartMono)", "ui.text.setFont", false, json!({ "font_family": "ChartMono" }), None),
            ]);
        let size_btn = b
            .ui_act_params("toolbar.text_size", IconId::TextAa, "Size", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_size.10", "10 pt", "ui.text.setSize", false, json!({ "font_size_pt": 10.0 }), None),
                b.cmd_opt("toolbar.text_size.14", "14 pt", "ui.text.setSize", false, json!({ "font_size_pt": 14.0 }), None),
            ]);
        let larger_btn = b.ui_act("toolbar.text_larger", IconId::Plus, "Larger", "ui.text.larger", text_selected, false);
        let smaller_btn = b.ui_act("toolbar.text_smaller", IconId::Minus, "Smaller", "ui.text.smaller", text_selected, false);
        let bold_btn = b.ui_act("toolbar.text_bold", IconId::TextB, "Bold", "ui.text.toggleBold", text_selected, false);
        let italic_btn = b.ui_act("toolbar.text_italic", IconId::TextItalic, "Italic", "ui.text.toggleItalic", text_selected, false);
        let underline_btn = b.ui_act("toolbar.text_underline", IconId::TextUnderline, "Underline", "ui.text.toggleUnderline", text_selected, false);
        let color_btn = b
            .ui_act_params("toolbar.text_color", IconId::Palette, "Color", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_color.black", "Black (#000000)", "ui.text.setColor", false, json!({ "color": "#000000" }), None),
                b.cmd_opt("toolbar.text_color.blue", "Blue (#0072B2)", "ui.text.setColor", false, json!({ "color": "#0072B2" }), None),
                b.cmd_opt("toolbar.text_color.vermilion", "Vermilion (#D55E00)", "ui.text.setColor", false, json!({ "color": "#D55E00" }), None),
            ]);
        let align_btn = b
            .ui_act_params("toolbar.text_align", IconId::TextAlignLeft, "Align", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_align.left", "Align Left", "ui.text.setAlign", false, json!({ "align": "left" }), None),
                b.cmd_opt("toolbar.text_align.center", "Align Center", "ui.text.setAlign", false, json!({ "align": "center" }), None),
                b.cmd_opt("toolbar.text_align.right", "Align Right", "ui.text.setAlign", false, json!({ "align": "right" }), None),
            ]);
        let text_options = b
            .ui_act_params(
                "toolbar.text_options",
                IconId::TextAa,
                tr(locale, "toolbar.overflow"),
                "",
                json!({}),
                text_selected,
                false,
                Some(need_text_reason),
            )
            .with_dropdown(
                font_btn
                    .dropdown_items
                    .into_iter()
                    .chain(size_btn.dropdown_items)
                    .chain([band_item_to_dropdown_opt(&larger_btn), band_item_to_dropdown_opt(&smaller_btn)])
                    .collect(),
            );
        CaptionedGroupDef {
            id: CaptionedGroupId::Text,
            widget_id: "toolbar.group.text",
            caption: tr(locale, "toolbar.group.text").to_owned(),
            icon: IconId::TextAa,
            ink: ToolbarIconInk::Neutral,
            rows: [vec![bold_btn, italic_btn, text_options], vec![underline_btn, align_btn, color_btn]],
        }
    };

    match context {
        Tier2SheetContext::EmptyWorkspace => vec![file_group(), undo_group(), pane_group(), help_group()],
        Tier2SheetContext::DataStructured => {
            let convert_btn = b
                .ui_act("toolbar.convert_archetype", IconId::Swap, "Convert", "ui.table.convertArchetype.open", true, false)
                .with_ink(ToolbarIconInk::Data);
            let insert_btn = b
                .ui_act("toolbar.insert_col_or_rows", IconId::ColumnsPlusRight, "Insert", "ui.table.insertColumnOrRows.open", true, false)
                .with_ink(ToolbarIconInk::Create);
            let clear_btn = b
                .ui_act("toolbar.table_clear", IconId::MinusCircle, "Clear Cells", "ui.table.clear", !active_id_str.is_empty(), false)
                .with_ink(ToolbarIconInk::Destructive);
            let simulate_btn = b
                .ui_act("toolbar.table_simulate", IconId::Histogram, "Simulate", "ui.table.simulateDistributions", true, false)
                .with_ink(ToolbarIconInk::Data);
            let decimal_btn = b
                .ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimal", "ui.table.decimalFormat.open", true, false)
                .with_ink(ToolbarIconInk::Data);
            let exclude_btn = b
                .ui_act("toolbar.exclude", IconId::ExcludeCell, "Exclude", "", true, false)
                .with_ink(ToolbarIconInk::Destructive)
                .with_dropdown(vec![
                    b.cmd_opt("toolbar.exclude.cells", "Exclude Cells", "table.excludeCells", true, json!({ "sheet_id": active_id_str }), None),
                    b.cmd_opt("toolbar.exclude.reason", "Exclude with Reason…", "ui.grid.excludeWithReason", false, json!({}), None),
                    b.cmd_opt(
                        "toolbar.exclude.audit",
                        "Exclusion Audit Report",
                        "table.exclusionAuditReport",
                        true,
                        json!({ "sheet_id": active_id_str }),
                        None,
                    ),
                ]);
            let format_points_btn =
                b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false).with_ink(ToolbarIconInk::Graph);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::Swap,
                ink: ToolbarIconInk::Data,
                rows: [
                    vec![insert_btn, clear_btn, sort_dropdown_btn(), simulate_btn],
                    vec![convert_btn, decimal_btn, exclude_btn, format_points_btn],
                ],
            };
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(true),
                change_group,
                import_export_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::DataMultipleVariables => {
            let insert_btn = b
                .ui_act("toolbar.insert_col_or_rows", IconId::ColumnsPlusRight, "Insert", "ui.table.insertColumnOrRows.open", true, false)
                .with_ink(ToolbarIconInk::Create);
            let decimal_btn = b
                .ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimal", "ui.table.decimalFormat.open", true, false)
                .with_ink(ToolbarIconInk::Data);
            let format_points_btn =
                b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false).with_ink(ToolbarIconInk::Graph);
            let clear_btn = b
                .ui_act("toolbar.table_clear", IconId::MinusCircle, "Clear Cells", "ui.table.clear", !active_id_str.is_empty(), false)
                .with_ink(ToolbarIconInk::Destructive);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::ColumnsPlusRight,
                ink: ToolbarIconInk::Data,
                rows: [vec![insert_btn, clear_btn], vec![format_points_btn, decimal_btn]],
            };
            let fx_btn =
                b.ui_act("toolbar.formula_bar", IconId::Function, "fx", "ui.table.openFormulaBar", true, false).with_ink(ToolbarIconInk::Data);
            let extract_btn = b
                .eng_act(
                    "toolbar.extract_rearrange",
                    IconId::Funnel,
                    tr(locale, "toolbar.extract_rearrange"),
                    "transform.run",
                    !active_id_str.is_empty(),
                    json!({ "sheet_id": active_id_str }),
                    false,
                )
                .with_ink(ToolbarIconInk::Data);
            let sample_btn =
                b.ui_act("toolbar.sample", IconId::Shuffle, "Sample", "", true, false).with_ink(ToolbarIconInk::Data).with_dropdown(vec![
                    b.cmd_opt(
                        "toolbar.sample.randomize",
                        tr(locale, "menu.data.randomize_groups"),
                        "ui.table.randomizeGroups",
                        false,
                        json!({}),
                        None,
                    ),
                    b.cmd_opt("toolbar.sample.rows", tr(locale, "menu.data.random_sample"), "ui.table.randomSampleRows", false, json!({}), None),
                ]);
            let recode_btn =
                b.ui_act("toolbar.recode_levels", IconId::Tag, "Recode", "ui.table.recodeLevels.open", true, false).with_ink(ToolbarIconInk::Data);
            let simulate_btn = b
                .ui_act("toolbar.table_simulate", IconId::Histogram, "Simulate", "ui.table.simulateDistributions", true, false)
                .with_ink(ToolbarIconInk::Data);
            let data_group = CaptionedGroupDef {
                id: CaptionedGroupId::Data,
                widget_id: "toolbar.group.data",
                caption: tr(locale, "menu.data").to_owned(),
                icon: IconId::Function,
                ink: ToolbarIconInk::Data,
                rows: [vec![fx_btn, sort_dropdown_btn(), recode_btn], vec![extract_btn, sample_btn, simulate_btn]],
            };
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(true),
                change_group,
                data_group,
                import_export_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::InfoSheet => {
            let info_opt = doc.active_sheet_id.as_ref().and_then(|id| doc.info_sheet(id));
            let info_id = info_opt.map(|s| s.id.as_str()).unwrap_or_default();
            let const_name = info_opt.map(next_unused_constant_name).unwrap_or_else(|| String::from("Constant 1"));
            let add_const = b
                .eng_act(
                    "toolbar.info_add_constant",
                    IconId::PlusCircle,
                    "+ Constant",
                    "info.setConstant",
                    info_opt.is_some(),
                    json!({ "sheet_id": info_id, "name": const_name, "value": Value::Null }),
                    true,
                )
                .with_ink(ToolbarIconInk::Create);
            let remove_const = b
                .ui_act("toolbar.info_remove_constant", IconId::MinusCircle, "- Constant", "ui.info.removeConstant", true, false)
                .with_ink(ToolbarIconInk::Destructive);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::PlusCircle,
                ink: ToolbarIconInk::Create,
                rows: [vec![add_const], vec![remove_const]],
            };
            vec![file_group(), sheet_group(), undo_group(), clipboard_group(), change_group, pane_group(), help_group()]
        }
        Tier2SheetContext::ResultSheet => {
            let interpret_btn = b
                .ui_act("toolbar.interpret", IconId::ListChecks, "Interpret", "ui.result.inspectDiagnostics", true, false)
                .with_ink(ToolbarIconInk::Analysis);
            let copy_report_btn = b
                .ui_act(
                    "toolbar.copy_methods_report",
                    IconId::FileText,
                    tr(locale, "cmd.ui.result.copyMethodsReport"),
                    "ui.result.copyMethodsReport",
                    true,
                    false,
                )
                .with_ink(ToolbarIconInk::Analysis);
            let interpret_group = CaptionedGroupDef {
                id: CaptionedGroupId::Interpret,
                widget_id: "toolbar.group.interpret",
                caption: tr(locale, "results.interpret").to_owned(),
                icon: IconId::ListChecks,
                ink: ToolbarIconInk::Analysis,
                rows: [vec![interpret_btn], vec![copy_report_btn]],
            };
            let decimal_btn = b
                .ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimals", "ui.table.decimalFormat.open", true, false)
                .with_ink(ToolbarIconInk::Data);
            let tab_btn = b
                .eng_act(
                    "toolbar.table_from_tab",
                    IconId::Table,
                    "Table from Tab",
                    "sheet.extractResultTab",
                    on_result_sheet,
                    json!({ "result_sheet_id": rs_id.as_ref().map_or("", SheetId::as_str) }),
                    false,
                )
                .with_ink(ToolbarIconInk::Data);
            let is_clustering = rs_id
                .as_ref()
                .and_then(|id| doc.result_sheet(id))
                .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })));
            let cluster_reason = (!(modal_enabled && is_clustering)).then_some(if modal_enabled {
                tr(locale, "tooltip.disabled.need_clustering")
            } else {
                "modal dialog is active"
            });
            let append_cluster = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new(
                    "toolbar.append_cluster",
                    IconId::CirclesThreePlus,
                    tr(locale, "cmd.ui.result.appendClusterColumn"),
                    "ui.result.appendClusterColumn",
                    modal_enabled && is_clustering,
                )
                .disabled_reason(cluster_reason),
            ))
            .with_ink(ToolbarIconInk::Create);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::Table,
                ink: ToolbarIconInk::Data,
                rows: [vec![tab_btn, decimal_btn], vec![sort_dropdown_btn(), append_cluster]],
            };
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(false),
                interpret_group,
                change_group,
                import_export_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::GraphSheet => {
            let mut graph_type_btn = b
                .ui_act("toolbar.graph_type", IconId::ChartLineUp, tr(locale, "toolbar.graph_type"), "ui.changeGraphType.open", true, false)
                .with_ink(ToolbarIconInk::Graph);
            graph_type_btn.opens_graph_type_gallery = true;

            let format_graph_btn = b
                .ui_act("toolbar.format", IconId::SlidersHorizontal, tr(locale, "toolbar.format"), "ui.inspector.open", true, false)
                .with_ink(ToolbarIconInk::Graph);
            let format_axes_btn =
                b.ui_act("toolbar.format_axes", IconId::Axes, "Format Axes", "ui.inspector.openAxes", true, false).with_ink(ToolbarIconInk::Graph);
            let format_points_btn =
                b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false).with_ink(ToolbarIconInk::Graph);
            let apply_style_btn = b.ui_act("toolbar.apply_style_from", IconId::Palette, "Style", "ui.applyStyleFrom.open", true, false);
            let go_source_btn = b.ui_act("toolbar.go_to_source_data", IconId::Table, "Source Data", "ui.graph.goToSourceData", true, false);
            let mut palette_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.graph_palette", IconId::Palette, tr(locale, "inspector.graph.palette"), "", modal_enabled),
            ))
            .with_ink(ToolbarIconInk::Graph);
            palette_btn.action.rank = ActionRank::Secondary;
            palette_btn.action.tooltip = tr(locale, "studio.tip.palette_choose").to_owned();
            palette_btn.opens_palette_gallery = true;
            let graph_options = b
                .ui_act("toolbar.graph_options", IconId::Ruler, tr(locale, "toolbar.overflow"), "", true, false)
                .with_ink(ToolbarIconInk::Graph)
                .with_dropdown(
                    size_dropdown_btn()
                        .dropdown_items
                        .into_iter()
                        .chain([band_item_to_dropdown_opt(&apply_style_btn), band_item_to_dropdown_opt(&go_source_btn)])
                        .collect(),
                );

            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::ChartLineUp,
                ink: ToolbarIconInk::Graph,
                rows: [vec![graph_type_btn, format_axes_btn, format_graph_btn], vec![format_points_btn, palette_btn, graph_options]],
            };

            let pairwise_btn = b
                .ui_act("toolbar.pairwise", IconId::PairwiseBrackets, "Pairwise", "ui.graph.pairwise.open", true, false)
                .with_ink(ToolbarIconInk::Create);
            let cld_btn = b.ui_act("toolbar.compact_letter_display", IconId::TextAa, "CLD", "ui.graph.compactLetterDisplay", true, false);
            let shape_btn = b
                .ui_act("toolbar.draw_shape", IconId::Shapes, tr(locale, "toolbar.group.draw"), "", !active_id_str.is_empty(), false)
                .with_ink(ToolbarIconInk::Create)
                .with_dropdown(vec![
                    b.cmd_opt(
                        "toolbar.draw_shape.line",
                        "Line",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "line" }),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.draw_shape.arrow",
                        "Arrow",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "arrow" }),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.draw_shape.rect",
                        "Rectangle",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "rect", "shape": "rectangle" }),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.draw_shape.ellipse",
                        "Ellipse",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "ellipse", "shape": "ellipse" }),
                        None,
                    ),
                    band_item_to_dropdown_opt(&cld_btn),
                ]);
            let draw_group = CaptionedGroupDef {
                id: CaptionedGroupId::Draw,
                widget_id: "toolbar.group.draw",
                caption: tr(locale, "toolbar.group.draw").to_owned(),
                icon: IconId::Shapes,
                ink: ToolbarIconInk::Create,
                rows: [vec![shape_btn], vec![pairwise_btn]],
            };

            let text_box_btn = b
                .eng_act(
                    "toolbar.write_text_box",
                    IconId::Textbox,
                    "Text Box",
                    "graph.addAnnotation",
                    !active_id_str.is_empty(),
                    json!({ "sheet_id": active_id_str, "kind": "text", "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 }),
                    false,
                )
                .with_ink(ToolbarIconInk::Create);
            let equation_btn = b
                .ui_act("toolbar.write_equation", IconId::Sigma, "Equation", "ui.graph.insertModelEquation", true, false)
                .with_ink(ToolbarIconInk::Analysis);
            let image_btn = b
                .eng_act("toolbar.write_image", IconId::Image, "Image", "graph.insertImage", !active_id_str.is_empty(), json!({}), false)
                .with_ink(ToolbarIconInk::Create);
            let link_const_btn = b
                .ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false)
                .with_ink(ToolbarIconInk::Data);
            let write_group = CaptionedGroupDef {
                id: CaptionedGroupId::Write,
                widget_id: "toolbar.group.write",
                caption: tr(locale, "toolbar.group.write").to_owned(),
                icon: IconId::Textbox,
                ink: ToolbarIconInk::Create,
                rows: [vec![text_box_btn, image_btn], vec![equation_btn, link_const_btn]],
            };

            // `Arrange` on GraphSheet remains omitted until annotation alignment/order commands exist.
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(false),
                change_group,
                draw_group,
                write_group,
                text_group(),
                export_figure_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::LayoutSheet => {
            let composer_btn = b
                .ui_act(
                    "toolbar.layout_composer",
                    IconId::LayoutMosaic,
                    tr(locale, "cmd.ui.layout.composer.open"),
                    "ui.layout.composer.open",
                    true,
                    false,
                )
                .with_ink(ToolbarIconInk::Graph);
            let eq_btn = b
                .ui_act("toolbar.layout_equalize", IconId::Scales, "Equalize", "ui.layout.equalizeScaling.open", true, false)
                .with_ink(ToolbarIconInk::Graph);
            let format_img_btn = b
                .ui_act("toolbar.layout_format_image", IconId::Crop, tr(locale, "cmd.ui.image.format.open"), "ui.image.format.open", true, false)
                .with_ink(ToolbarIconInk::Graph);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::LayoutMosaic,
                ink: ToolbarIconInk::Graph,
                rows: [vec![composer_btn, size_dropdown_btn()], vec![eq_btn, format_img_btn]],
            };

            let align_btn = b
                .eng_act(
                    "toolbar.layout_align",
                    IconId::AlignLeft,
                    "Align",
                    "layout.alignOrigins",
                    !active_id_str.is_empty(),
                    json!({ "sheet_id": active_id_str }),
                    false,
                )
                .with_ink(ToolbarIconInk::Graph);
            let order_btn = b
                .ui_act("toolbar.layout_order", IconId::Stack, "Order", "", !active_id_str.is_empty(), false)
                .with_ink(ToolbarIconInk::Graph)
                .with_dropdown(vec![
                    b.cmd_opt(
                        "toolbar.layout_order.front",
                        tr(locale, "cmd.ui.layout.bringToFront"),
                        "ui.layout.bringToFront",
                        false,
                        json!({}),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.layout_order.forward",
                        tr(locale, "cmd.ui.layout.bringForward"),
                        "ui.layout.bringForward",
                        false,
                        json!({}),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.layout_order.backward",
                        tr(locale, "cmd.ui.layout.sendBackward"),
                        "ui.layout.sendBackward",
                        false,
                        json!({}),
                        None,
                    ),
                    b.cmd_opt("toolbar.layout_order.back", tr(locale, "cmd.ui.layout.sendToBack"), "ui.layout.sendToBack", false, json!({}), None),
                ]);
            let arrange_group = CaptionedGroupDef {
                id: CaptionedGroupId::Arrange,
                widget_id: "toolbar.group.arrange",
                caption: tr(locale, "menu.arrange").to_owned(),
                icon: IconId::AlignLeft,
                ink: ToolbarIconInk::Graph,
                rows: [vec![align_btn], vec![order_btn]],
            };

            let text_box_btn = b
                .eng_act(
                    "toolbar.write_text_box",
                    IconId::Textbox,
                    "Text Box",
                    "layout.addPanel",
                    !active_id_str.is_empty(),
                    json!({ "sheet_id": active_id_str, "kind": "text", "markdown": "Annotation" }),
                    false,
                )
                .with_ink(ToolbarIconInk::Create);
            let image_btn = b
                .eng_act("toolbar.write_image", IconId::Image, "Image", "layout.insertImage", !active_id_str.is_empty(), json!({}), false)
                .with_ink(ToolbarIconInk::Create);
            let link_const_btn = b
                .ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false)
                .with_ink(ToolbarIconInk::Data);
            let write_group = CaptionedGroupDef {
                id: CaptionedGroupId::Write,
                widget_id: "toolbar.group.write",
                caption: tr(locale, "toolbar.group.write").to_owned(),
                icon: IconId::Textbox,
                ink: ToolbarIconInk::Create,
                rows: [vec![text_box_btn, image_btn], vec![link_const_btn]],
            };

            // `Draw` on LayoutSheet remains omitted until layout shape/annotation commands exist.
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                change_group,
                arrange_group,
                write_group,
                text_group(),
                export_figure_group(),
                pane_group(),
                help_group(),
            ]
        }
    }
}

fn emit_dropdown_option_intent(app: &UiApp, opt: &DropdownOptionSpec, intents: &mut PendingUiIntents) {
    if matches!(opt.command_id.as_str(), "table.excludeCells" | "table.paste" | "table.pasteLink" | "edit.pasteResultTable" | "edit.pasteImage") {
        push_menu_command_intent(app, &opt.command_id, None, intents);
        return;
    }
    if let Some(var) = opt.variant.as_deref() {
        if opt.command_id == "ui.canvas.applyPreset" {
            intents.push_ui("ui.canvas.applyPreset", json!({ "preset": var, "resize_mode": "KeepTypographyPt" }));
            return;
        }
        intents.push_ui(&opt.command_id, json!({ "value": var }));
        return;
    }
    emit_action_fields(&opt.widget_id, &opt.command_id, &opt.params, opt.is_engine, opt.retarget_sheet_id.as_ref(), intents);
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
    let Tier2ActionInput { widget_id, icon, label, command_id, params, enabled, disabled_reason, primary } = input;
    let eff_enabled = enabled && base_enabled;
    let rank = slot_action_rank(command_id, primary);
    let tip = command_tooltip(app, command_id);
    let shortcut = resolve_command_shortcut_for_platform(app, command_id, tip.as_ref());
    Tier2ActionSpec {
        widget_id: widget_id.to_owned(),
        icon,
        ink: ToolbarIconInk::Neutral,
        active_fill: false,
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
    emit_action_fields(&act.widget_id, &act.command_id, &act.params, act.is_engine, act.retarget_sheet_id.as_ref(), intents);
}

fn emit_action_fields(
    widget_id: &str,
    command_id: &str,
    params: &Value,
    is_engine: bool,
    retarget_sheet_id: Option<&SheetId>,
    intents: &mut PendingUiIntents,
) {
    if command_id == "sheet.delete" {
        if let Some(id) = params.get("sheet_id").and_then(Value::as_str).filter(|id| !id.is_empty()) {
            intents.push(UiIntent::RequestDeleteSheet { sheet_id: SheetId::new(id) });
        }
        return;
    }
    if widget_id == "toolbar.extract_rearrange" {
        if let Some(sid) = params.get("sheet_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            intents.push(UiIntent::OpenTransformModal {
                sheet_id: curvebook_doc::SheetId::new(sid),
                kind: crate::egui_shell::transform_modals::TransformModalKind::ExtractAndRearrange,
            });
        }
        return;
    }
    if let Some(rs_id) = retarget_sheet_id {
        intents.push(UiIntent::OpenRetargetDialog { result_sheet_id: rs_id.clone(), target_data_sheet_id: None });
        return;
    }
    if command_id == "ui.import.data.open" {
        intents.push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::from_command_params(
            params,
            crate::SpreadsheetImportTrigger::MenuOrCommand,
        )));
        return;
    }
    if crate::menus::is_desktop_host_routed_command(command_id) {
        intents.push_ui(command_id, params.clone());
        return;
    }
    if is_engine {
        intents.push_engine(command_id, params.clone());
    } else {
        intents.push_ui(command_id, params.clone());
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum BrandHomeGridAction {
    None,
    OpenAbout,
    ToggleLauncher,
}

fn render_brand_home_grid_column(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    launcher_open: bool,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) -> BrandHomeGridAction {
    let m = tokens.metrics;
    let cell = m.toolbar_cell_pt();
    let full_h = m.toolbar_caption_pt() + (cell + m.space_xs) * 2.0;
    let home_label = localized_home_label(&app.locale);
    let about_label = tr(&app.locale, "menu.help.about");
    let caption_w = ui.painter().layout_no_wrap(home_label.to_owned(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x;
    let col_w = cell.max(caption_w + m.space_xs * 2.0);
    let mut action = BrandHomeGridAction::None;

    ui.allocate_ui_with_layout(Vec2::new(col_w, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.y = m.space_xs;
        let (cap_rect, _) = ui.allocate_exact_size(Vec2::new(col_w, m.toolbar_caption_pt()), Sense::hover());
        paint_toolbar_caption(ui, tokens, home_label, cap_rect);
        #[cfg(any(test, feature = "test-support"))]
        meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Caption { group_id: "toolbar.group.home", rect: cap_rect });

        // Row 1: Warm Prism CurveBook mark (`toolbar.brand_mark`) — opens About CurveBook.
        let (logo_rect, logo_resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
        let logo_resp = logo_resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        let logo_radius = super::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
        paint_interactive_chrome_with_focus(
            ui,
            logo_rect,
            tokens,
            InteractiveChromeSpec {
                radius: logo_radius,
                base_bg: Color32::TRANSPARENT,
                base_border: None,
                hovered: logo_resp.hovered(),
                selected: false,
                pressed: logo_resp.is_pointer_button_down_on(),
                enabled,
            },
            logo_resp.has_focus(),
        );
        let logo_fg = if !enabled {
            tokens.text_disabled
        } else if logo_resp.hovered() {
            tokens.text_strong
        } else {
            tokens.text_primary
        };
        let logo_icon_rect = Rect::from_center_size(logo_rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
        let brand_pal = IconPalette::brand_duotone(tokens, logo_fg, enabled);
        paint_icon_with_palette_at(
            ui.painter(),
            logo_icon_rect.center(),
            logo_icon_rect.width(),
            IconId::CurveBookMark,
            IconWeight::Duotone,
            brand_pal,
        );
        let ak_about = about_label.to_owned();
        logo_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_about.clone()));
        let logo_resp = show_tooltip(
            &logo_resp,
            tokens,
            TooltipSpec {
                title: about_label,
                shortcut: None,
                summary: Some("Version, citation, GitHub, and contact"),
                disabled_reason: modal_reason(enabled),
            },
        );
        if logo_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
            meta.record_response(
                ui,
                &logo_resp,
                FrameInspectEntryInput {
                    widget_id: "toolbar.brand_mark",
                    role: "button",
                    label: about_label,
                    command_id: Some("app.about"),
                    value: None,
                    enabled,
                    disabled_reason: modal_reason(enabled),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
        #[cfg(any(test, feature = "test-support"))]
        meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Cell {
            widget_id: String::from("toolbar.brand_mark"),
            rect: logo_rect,
            icon: logo_icon_rect,
        });
        if logo_resp.clicked() && enabled {
            action = BrandHomeGridAction::OpenAbout;
        }

        // Row 2: Phosphor duotone House (`toolbar.home`) button aligned to the second grid row.
        let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
        resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        let radius = super::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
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
        let fg = if !enabled {
            tokens.text_disabled
        } else if launcher_open {
            tokens.selected_accent_text()
        } else if resp.hovered() {
            tokens.text_strong
        } else {
            tokens.text_primary
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
        if launcher_open {
            paint_icon_at(ui.painter(), icon_rect.center(), icon_rect.width(), IconId::House, IconWeight::Fill, fg);
        } else {
            let home_pal = IconPalette::toolbar_duotone(tokens, ToolbarIconInk::Neutral, fg, enabled, false);
            paint_icon_with_palette_at(ui.painter(), icon_rect.center(), icon_rect.width(), IconId::House, IconWeight::Duotone, home_pal);
        }
        #[cfg(any(test, feature = "test-support"))]
        meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Cell { widget_id: String::from("toolbar.home"), rect, icon: icon_rect });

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
        if resp.clicked() && enabled {
            action = BrandHomeGridAction::ToggleLauncher;
        }
    });
    action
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

    let fg = if !enabled {
        tokens.text_disabled
    } else if launcher_open {
        tokens.selected_accent_text()
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let icon_pt = (tile_h - tokens.metrics.space_xs).clamp_or_lo(ICON_TOOLBAR_PT, 30.0);
    let brand_pal = IconPalette::brand_duotone(tokens, fg, enabled);
    paint_icon_with_palette_at(ui.painter(), rect.center(), icon_pt, IconId::CurveBookMark, IconWeight::Duotone, brand_pal);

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

// (`Undo`/`Redo` render through `render_band_item_button` inside the `Undo` captioned group.)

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
    disabled_reason: Option<&'a str>,
    in_grid: bool,
}

#[allow(clippy::too_many_arguments)]
fn paint_grid_utility_icon(
    ui: &egui::Ui,
    tokens: &Tokens,
    _meta: &mut FrameInspectMeta,
    rect: Rect,
    _widget_id: &str,
    icon_id: IconId,
    selected: bool,
    enabled: bool,
    color: Color32,
    _in_grid: bool,
    icon_size_pt: f32,
) {
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(icon_size_pt));
    if selected {
        paint_icon_at(ui.painter(), icon.center(), icon.width(), icon_id, IconWeight::Fill, color);
    } else {
        let palette = IconPalette::toolbar_duotone(tokens, ToolbarIconInk::Neutral, color, enabled, false);
        paint_icon_with_palette_at(ui.painter(), icon.center(), icon.width(), icon_id, IconWeight::Duotone, palette);
    }
    #[cfg(any(test, feature = "test-support"))]
    if _in_grid {
        _meta.toolbar_grid.push(super::frame_meta::ToolbarGridMark::Cell { widget_id: _widget_id.to_owned(), rect, icon });
    }
}

fn render_split_icon_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: SplitIconSpec<'_>) -> egui::Response {
    let SplitIconSpec { shortcut, summary, selected, enabled, disabled_reason, in_grid } = spec;
    let label = "Split";
    let cell = if in_grid { tokens.metrics.toolbar_cell_pt() } else { tokens.metrics.min_toolbar_target_pt };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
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
    let icon_pt = if in_grid { ICON_TOOLBAR_PT } else { ICON_INLINE_PT };
    paint_grid_utility_icon(ui, tokens, meta, rect, "toolbar.split", IconId::SquareSplitHorizontal, selected, enabled, fg, in_grid, icon_pt);

    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label.to_owned()));
    let resp =
        show_tooltip(&resp, tokens, TooltipSpec { title: label, shortcut, summary: (!summary.is_empty()).then_some(summary), disabled_reason });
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
                disabled_reason,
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
    in_grid: bool,
}

fn render_command_palette_icon_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: CommandPaletteIconSpec<'_>,
) -> egui::Response {
    let CommandPaletteIconSpec { label, shortcut, summary, selected, enabled, in_grid } = spec;
    let cell = if in_grid { tokens.metrics.toolbar_cell_pt() } else { tokens.metrics.min_toolbar_target_pt };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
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
    let icon_pt = if in_grid { ICON_TOOLBAR_PT } else { ICON_INLINE_PT };
    paint_grid_utility_icon(ui, tokens, meta, rect, "toolbar.command_palette", IconId::MagnifyingGlass, selected, enabled, fg, in_grid, icon_pt);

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

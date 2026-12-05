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
use crate::egui_shell::icons::{ICON_INLINE_PT, ICON_TEXT_PT, ICON_TOOLBAR_PT, IconId, IconWeight, paint_icon_at};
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
                    render_macos_top_strip(ui, bar_input, state, &mut tier1_anchors, meta, intents);
                });
                report.tier1_rect_pt = Some(tier1_resp.response.rect);
                paint_bar_bottom_divider(ui, tier1_resp.response.rect, tokens);
            } else {
                state.active_in_window_menu = None;
                report.tier1_rect_pt = None;
            }

            let tier2_resp = ui.allocate_ui(Vec2::new(ui.available_width(), tier2_h), |ui| {
                // V4.8 / R31.3: fixed 76 pt two-row card (or 36 pt compact one-row card) on a 4 pt
                // backdrop margin above and below (`84 pt` / `44 pt` Tier 2 total).
                #[allow(clippy::cast_possible_truncation)]
                let outer_pad = tokens.metrics.card_margin as i8;
                #[allow(clippy::cast_possible_truncation)]
                let card_pad_x = tokens.metrics.space_xs as i8;
                let card_pad_y: i8 = if ctx_in.layout.compact_toolbar { 4 } else { 2 };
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
        && let Some(anchor) = tier1_anchors.split
    {
        render_split_preset_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
    }
    if state.palette_gallery_open && enabled {
        let anchor = tier1_anchors.palette_gallery.or(tier2_overflow.anchor).or(tier1_anchors.dropdown_trigger);
        if let Some(anchor) = anchor {
            render_palette_gallery_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
        } else {
            state.palette_gallery_open = false;
        }
    }
    if state.graph_type_gallery_open && enabled {
        let anchor = tier1_anchors.graph_type_gallery.or(tier2_overflow.anchor).or(tier1_anchors.dropdown_trigger);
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
                    return;
                }
                if opt.widget_id == "toolbar.graph_type" {
                    state.overflow_menu_open = false;
                    state.graph_type_gallery_open = true;
                    return;
                }
                emit_dropdown_option_intent(opt, intents);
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
                    return;
                }
                if opt.widget_id == "toolbar.graph_type" {
                    state.open_dropdown_id = None;
                    state.graph_type_gallery_open = true;
                    return;
                }
                emit_dropdown_option_intent(opt, intents);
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

#[derive(Clone, Copy)]
struct MacosTopStripFit {
    search: SearchVisibility,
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

fn choose_macos_top_strip_fit(avail_between_pt: f32, leading_w: f32, control_h: f32, gap: f32) -> MacosTopStripFit {
    let right_field_w = SEARCH_CAPSULE_W_PT + gap + control_h;
    let right_icon_w = control_h + gap + control_h;
    if avail_between_pt >= leading_w + right_field_w + 160.0 {
        MacosTopStripFit { search: SearchVisibility::Field, split_toggle: true }
    } else if avail_between_pt >= leading_w + right_icon_w + 72.0 {
        MacosTopStripFit { search: SearchVisibility::Icon, split_toggle: true }
    } else if avail_between_pt >= leading_w + control_h + 24.0 {
        MacosTopStripFit { search: SearchVisibility::Icon, split_toggle: false }
    } else {
        MacosTopStripFit { search: SearchVisibility::Hidden, split_toggle: false }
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

    // V3.7: Merged macOS top strip carries Logo/Home, centered title + dirty dot, Search, and Split.
    // `New`, `Undo`, and `Redo` live in the toolbar band's `File` and `Undo` groups.
    let leading_w = crate::egui_shell::brand::TOOLBAR_MARK_SIZE.x + m.space_md;
    let prefix_w = if traffic_inset > 0.0 { traffic_inset } else { side_pad };
    let avail_between = (strip_rect.width() - prefix_w - side_pad).max(0.0);
    let fit = choose_macos_top_strip_fit(avail_between, leading_w, control_h, gap);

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
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, control_h, meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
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
    tall: bool,
    force_icon_only: bool,
    opens_graph_type_gallery: bool,
    opens_palette_gallery: bool,
}

impl BandItemSpec {
    fn flat(action: Tier2ActionSpec) -> Self {
        Self {
            action,
            dropdown_items: Vec::new(),
            tall: false,
            force_icon_only: false,
            opens_graph_type_gallery: false,
            opens_palette_gallery: false,
        }
    }

    const fn tall(mut self) -> Self {
        self.tall = true;
        self
    }

    const fn icon_only(mut self) -> Self {
        self.force_icon_only = true;
        self
    }

    fn with_dropdown(mut self, items: Vec<DropdownOptionSpec>) -> Self {
        self.dropdown_items = items;
        self
    }

    fn has_chevron(&self) -> bool {
        !self.dropdown_items.is_empty() || self.opens_graph_type_gallery || self.opens_palette_gallery
    }
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum BandColumn {
    Tall(BandItemSpec),
    RowPair(BandItemSpec, BandItemSpec),
    SingleTop(BandItemSpec),
}

#[derive(Clone, Debug)]
struct CaptionedGroupDef {
    id: CaptionedGroupId,
    widget_id: &'static str,
    caption: String,
    icon: IconId,
    columns: Vec<BandColumn>,
}

struct MeasuredBandItem {
    full_w: f32,
    icon_w: f32,
}

enum MeasuredBandColumn {
    Tall(MeasuredBandItem),
    RowPair { full_col_w: f32, icon_col_w: f32, primary_only_col_w: f32 },
    SingleTop(MeasuredBandItem),
}

struct MeasuredCaptionedGroup {
    spec: CaptionedGroupSpec,
    cols: Vec<MeasuredBandColumn>,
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

fn push_group_column_options(col: &BandColumn, out: &mut Vec<DropdownOptionSpec>) {
    let mut push_item = |item: &BandItemSpec| {
        if item.opens_graph_type_gallery || item.opens_palette_gallery || item.dropdown_items.is_empty() {
            out.push(band_item_to_dropdown_opt(item));
        } else {
            out.extend(item.dropdown_items.iter().cloned());
        }
    };
    match col {
        BandColumn::Tall(item) | BandColumn::SingleTop(item) => push_item(item),
        BandColumn::RowPair(top, bot) => {
            push_item(top);
            push_item(bot);
        }
    }
}

fn collect_group_dropdown_options(group: &CaptionedGroupDef) -> Vec<DropdownOptionSpec> {
    let mut out = Vec::new();
    for col in &group.columns {
        push_group_column_options(col, &mut out);
    }
    out
}

fn measure_band_item(painter: &egui::Painter, tokens: &Tokens, item: &BandItemSpec, row_h: f32) -> MeasuredBandItem {
    let m = tokens.metrics;
    let min_w = m.min_toolbar_target_pt;
    let chev_w = if item.has_chevron() { m.space_xs + 4.0 } else { 0.0 };
    if item.tall {
        let icon_w = (m.min_toolbar_target_pt + m.space_md).max(min_w);
        if item.force_icon_only {
            return MeasuredBandItem { full_w: icon_w, icon_w };
        }
        let font = FontId::proportional(m.font_ui_small_pt);
        let galley = painter.layout_no_wrap(item.action.label.clone(), font, tokens.text_primary);
        let full_w = (galley.size().x.ceil() + chev_w + m.space_xs * 2.0 + 4.0).max(icon_w);
        MeasuredBandItem { full_w, icon_w }
    } else {
        let icon_w = (min_w + if item.has_chevron() { m.space_xs } else { 0.0 }).max(row_h);
        if item.force_icon_only {
            return MeasuredBandItem { full_w: icon_w, icon_w };
        }
        let font = FontId::proportional(m.font_ui_small_pt);
        let galley = painter.layout_no_wrap(item.action.label.clone(), font, tokens.text_primary);
        let full_w = (m.space_xxs + ICON_TEXT_PT + m.space_xxs + galley.size().x.ceil() + chev_w + m.space_xs + 2.0).max(icon_w);
        MeasuredBandItem { full_w, icon_w }
    }
}

fn measure_captioned_group(painter: &egui::Painter, tokens: &Tokens, group: &CaptionedGroupDef, row_h: f32) -> MeasuredCaptionedGroup {
    let m = tokens.metrics;
    let col_gap = m.space_xxs;
    let caption_galley = painter.layout_no_wrap(group.caption.clone(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted);
    let caption_w = caption_galley.size().x.ceil() + m.space_sm;
    let min_grp = (m.min_toolbar_target_pt + m.space_sm).max(caption_w);

    let mut cols = Vec::with_capacity(group.columns.len());
    let mut full_sum = 0.0_f32;
    let mut icon_sum = 0.0_f32;
    let mut primary_only_sum = 0.0_f32;

    for col in &group.columns {
        match col {
            BandColumn::Tall(item) => {
                let measured = measure_band_item(painter, tokens, item, row_h);
                let pw = if item.action.rank == ActionRank::Primary { measured.full_w } else { measured.icon_w };
                full_sum += measured.full_w;
                icon_sum += measured.icon_w;
                primary_only_sum += pw;
                cols.push(MeasuredBandColumn::Tall(measured));
            }
            BandColumn::SingleTop(item) => {
                let measured = measure_band_item(painter, tokens, item, row_h);
                let pw = if item.action.rank == ActionRank::Primary { measured.full_w } else { measured.icon_w };
                full_sum += measured.full_w;
                icon_sum += measured.icon_w;
                primary_only_sum += pw;
                cols.push(MeasuredBandColumn::SingleTop(measured));
            }
            BandColumn::RowPair(top, bot) => {
                let mt = measure_band_item(painter, tokens, top, row_h);
                let mb = measure_band_item(painter, tokens, bot, row_h);
                let full_col_w = mt.full_w.max(mb.full_w);
                let icon_col_w = mt.icon_w.max(mb.icon_w);
                let pt_w = if top.action.rank == ActionRank::Primary { mt.full_w } else { mt.icon_w };
                let pb_w = if bot.action.rank == ActionRank::Primary { mb.full_w } else { mb.icon_w };
                let primary_only_col_w = pt_w.max(pb_w);
                full_sum += full_col_w;
                icon_sum += icon_col_w;
                primary_only_sum += primary_only_col_w;
                cols.push(MeasuredBandColumn::RowPair { full_col_w, icon_col_w, primary_only_col_w });
            }
        }
    }

    let gaps = if group.columns.len() > 1 { col_gap * (group.columns.len() - 1) as f32 } else { 0.0 };
    let collapsed_w = (m.min_toolbar_target_pt + m.space_lg).max(caption_w);
    let compact_galley = painter.layout_no_wrap(group.caption.clone(), FontId::proportional(m.font_ui_body_pt), tokens.text_primary);
    let compact_dropdown_w_pt = (m.space_sm + ICON_TEXT_PT + m.space_xs + compact_galley.size().x.ceil() + m.space_md + m.space_sm + 4.0)
        .max(m.min_toolbar_target_pt + m.space_md);
    let compact_icon_dropdown_w_pt = m.min_toolbar_target_pt + m.space_sm;

    MeasuredCaptionedGroup {
        spec: CaptionedGroupSpec {
            id: group.id,
            full_labelled_w_pt: (full_sum + gaps).max(min_grp),
            icon_only_w_pt: (icon_sum + gaps).max(min_grp),
            primary_only_w_pt: (primary_only_sum + gaps).max(min_grp),
            collapsed_dropdown_w_pt: collapsed_w,
            compact_dropdown_w_pt,
            compact_icon_dropdown_w_pt,
        },
        cols,
    }
}

fn paint_chevron_down(painter: &egui::Painter, center: Pos2, color: Color32, size: f32) {
    let half_w = size * 0.5;
    let half_h = size * 0.28;
    painter.line_segment([Pos2::new(center.x - half_w, center.y - half_h), Pos2::new(center.x, center.y + half_h)], Stroke::new(1.3, color));
    painter.line_segment([Pos2::new(center.x, center.y + half_h), Pos2::new(center.x + half_w, center.y - half_h)], Stroke::new(1.3, color));
}

#[allow(clippy::too_many_arguments)]
fn render_band_item_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    item: &BandItemSpec,
    show_label: bool,
    selected: bool,
    width: f32,
    height: f32,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let act = &item.action;
    let w = width.max(m.min_toolbar_target_pt);
    let h = height.max(m.min_toolbar_target_pt);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), if act.enabled { Sense::click() } else { Sense::hover() });
    if !act.enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    } else {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let role = if act.rank == ActionRank::Primary && act.enabled { ButtonRole::Primary } else { ButtonRole::Ghost };
    let hovered = act.enabled && resp.hovered();
    let pressed = act.enabled && resp.is_pointer_button_down_on();
    let (bg, mut stroke) = super::ui_kit::role_colors(tokens, role, selected, act.enabled, hovered, pressed, None);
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

    if item.tall {
        let icon_y = if show_label { rect.top() + m.space_sm + ICON_TOOLBAR_PT * 0.5 } else { rect.center().y };
        paint_icon_at(ui.painter(), Pos2::new(rect.center().x, icon_y), ICON_TOOLBAR_PT, act.icon, IconWeight::Regular, fg);
        if show_label {
            let label_top = rect.top() + m.space_sm + ICON_TOOLBAR_PT + m.space_xxs;
            let chev_pad = if item.has_chevron() { m.space_sm + m.space_xxs } else { 0.0 };
            let text_max = (rect.width() - m.space_xs * 2.0 - chev_pad).max(12.0);
            let (galley, _) = super::ui_kit::elided_galley(ui.painter(), &act.label, FontId::proportional(m.font_ui_small_pt), fg, text_max, true);
            let gx = (rect.center().x - (galley.size().x + chev_pad) * 0.5).max(rect.left() + m.space_xs);
            let text_bottom = rect.bottom() - m.space_xxs;
            let gy = (label_top + ((text_bottom - label_top - galley.size().y).max(0.0) * 0.5)).round();
            let galley_w = galley.size().x;
            let galley_cy = gy + galley.size().y * 0.5;
            ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(gx, gy), galley, fg);
            if item.has_chevron() {
                paint_chevron_down(ui.painter(), Pos2::new((gx + galley_w + m.space_xxs + 3.0).min(rect.right() - m.space_xs), galley_cy), fg, 6.0);
            }
        } else if item.has_chevron() {
            paint_chevron_down(ui.painter(), Pos2::new(rect.right() - m.space_xs - 2.0, rect.bottom() - m.space_xs - 2.0), fg, 5.0);
        }
    } else if show_label {
        let icon_x = rect.left() + m.space_xxs + ICON_TEXT_PT * 0.5;
        paint_icon_at(ui.painter(), Pos2::new(icon_x, rect.center().y), ICON_TEXT_PT, act.icon, IconWeight::Regular, fg);
        let text_left = rect.left() + m.space_xxs + ICON_TEXT_PT + m.space_xxs;
        let chev_reserve = if item.has_chevron() { m.space_xs + 4.0 } else { m.space_xxs };
        let text_max = (rect.right() - chev_reserve - text_left).max(10.0);
        let (galley, _) = super::ui_kit::elided_galley(ui.painter(), &act.label, FontId::proportional(m.font_ui_small_pt), fg, text_max, true);
        let text_y = super::ui_kit::centered_singleline_text_y(rect, &galley);
        let galley_w = galley.size().x;
        ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(text_left, text_y), galley, fg);
        if item.has_chevron() {
            paint_chevron_down(
                ui.painter(),
                Pos2::new((text_left + galley_w + m.space_xxs + 2.5).min(rect.right() - m.space_xs), rect.center().y),
                fg,
                5.0,
            );
        }
    } else {
        let icon_x = if item.has_chevron() { rect.center().x - m.space_xxs } else { rect.center().x };
        paint_icon_at(ui.painter(), Pos2::new(icon_x, rect.center().y), ICON_INLINE_PT, act.icon, IconWeight::Regular, fg);
        if item.has_chevron() {
            paint_chevron_down(ui.painter(), Pos2::new(rect.right() - m.space_xs - 1.5, rect.center().y + 2.0), fg, 5.0);
        }
    }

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
fn render_group_dropdown_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    group: &CaptionedGroupDef,
    selected: bool,
    enabled: bool,
    width: f32,
    height: f32,
    compact_row: bool,
    show_compact_label: bool,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let w = width.max(m.min_toolbar_target_pt);
    let h = height.max(m.min_toolbar_target_pt);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), if enabled { Sense::click() } else { Sense::hover() });
    resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let (bg, mut stroke) = super::ui_kit::role_colors(tokens, ButtonRole::Ghost, selected, enabled, hovered, pressed, None);
    if enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    let radius = super::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let fg = if !enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else if hovered {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    if compact_row && show_compact_label {
        let icon_x = rect.left() + m.space_sm + ICON_TEXT_PT * 0.5;
        paint_icon_at(ui.painter(), Pos2::new(icon_x, rect.center().y), ICON_TEXT_PT, group.icon, IconWeight::Regular, fg);
        let text_left = rect.left() + m.space_sm + ICON_TEXT_PT + m.space_xs;
        let text_max = (rect.right() - m.space_md - m.space_xs - text_left).max(12.0);
        let (galley, _) = super::ui_kit::elided_galley(ui.painter(), &group.caption, FontId::proportional(m.font_ui_body_pt), fg, text_max, true);
        let text_y = super::ui_kit::centered_singleline_text_y(rect, &galley);
        let galley_w = galley.size().x;
        ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(text_left, text_y), galley, fg);
        paint_chevron_down(
            ui.painter(),
            Pos2::new((text_left + galley_w + m.space_xs + 2.0).min(rect.right() - m.space_sm), rect.center().y),
            fg,
            5.5,
        );
    } else if compact_row {
        let icon_x = rect.left() + m.space_xs + ICON_TEXT_PT * 0.5;
        paint_icon_at(ui.painter(), Pos2::new(icon_x, rect.center().y), ICON_TEXT_PT, group.icon, IconWeight::Regular, fg);
        paint_chevron_down(ui.painter(), Pos2::new(rect.right() - m.space_xs - 3.0, rect.center().y), fg, 5.5);
    } else {
        paint_icon_at(ui.painter(), Pos2::new(rect.center().x, rect.center().y - m.space_xs), ICON_TOOLBAR_PT, group.icon, IconWeight::Regular, fg);
        paint_chevron_down(ui.painter(), Pos2::new(rect.center().x, rect.bottom() - m.space_sm - 2.0), fg, 6.0);
    }

    let ak_label = group.caption.clone();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, ak_label.clone()));
    let resp =
        show_tooltip(&resp, tokens, TooltipSpec { title: &group.caption, shortcut: None, summary: None, disabled_reason: modal_reason(enabled) });

    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: group.widget_id,
                role: "button",
                label: &group.caption,
                command_id: None,
                value: Some(json!(selected)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    let clicked = enabled && resp.clicked();
    (resp, clicked)
}

fn render_group_caption_row(ui: &mut egui::Ui, tokens: &Tokens, caption: &str, width: f32, height: f32) {
    let m = tokens.metrics;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let (galley, _) = super::ui_kit::elided_galley(
        ui.painter(),
        caption,
        FontId::proportional(m.font_ui_small_pt),
        tokens.text_muted,
        (width - 2.0).max(8.0),
        true,
    );
    let tx = (rect.center().x - galley.size().x * 0.5).max(rect.left() + 1.0);
    let ty = super::ui_kit::centered_singleline_text_y(rect, &galley);
    ui.painter().with_clip_rect(rect).galley(Pos2::new(tx, ty), galley, tokens.text_muted);
}

#[allow(clippy::too_many_arguments)]
fn render_captioned_group_box(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    group: &CaptionedGroupDef,
    measured: &MeasuredCaptionedGroup,
    mode: GroupDisplayMode,
    enabled: bool,
    grid_h: f32,
    row_h: f32,
    caption_h: f32,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    active_dropdown: &mut Option<ActiveDropdownState>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let m = tokens.metrics;
    let row_gap = m.space_xxs;
    let col_gap = m.space_xxs;

    match mode {
        GroupDisplayMode::CompactDropdown | GroupDisplayMode::CompactIconDropdown => {
            let show_label = mode == GroupDisplayMode::CompactDropdown;
            let btn_w = if show_label { measured.spec.compact_dropdown_w_pt } else { measured.spec.compact_icon_dropdown_w_pt };
            let is_open = state.open_dropdown_id.as_deref() == Some(group.widget_id);
            let (resp, clicked) = render_group_dropdown_button(ui, tokens, meta, group, is_open, enabled, btn_w, row_h, true, show_label);
            let show_now = if clicked {
                let next = !is_open;
                state.close_all_popups();
                if next {
                    state.open_dropdown_id = Some(group.widget_id.to_owned());
                }
                next
            } else {
                is_open
            };
            if show_now {
                anchors.dropdown_trigger = Some(resp.rect);
                *active_dropdown = Some(ActiveDropdownState {
                    id: group.widget_id.to_owned(),
                    title: group.caption.clone(),
                    items: collect_group_dropdown_options(group),
                });
            }
        }
        GroupDisplayMode::CollapsedDropdown => {
            let box_w = measured.spec.collapsed_dropdown_w_pt;
            let is_open = state.open_dropdown_id.as_deref() == Some(group.widget_id);
            ui.allocate_ui_with_layout(Vec2::new(box_w, grid_h + caption_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let (resp, clicked) = render_group_dropdown_button(ui, tokens, meta, group, is_open, enabled, box_w, grid_h, false, false);
                let show_now = if clicked {
                    let next = !is_open;
                    state.close_all_popups();
                    if next {
                        state.open_dropdown_id = Some(group.widget_id.to_owned());
                    }
                    next
                } else {
                    is_open
                };
                if show_now {
                    anchors.dropdown_trigger = Some(resp.rect);
                    *active_dropdown = Some(ActiveDropdownState {
                        id: group.widget_id.to_owned(),
                        title: group.caption.clone(),
                        items: collect_group_dropdown_options(group),
                    });
                }
                render_group_caption_row(ui, tokens, &group.caption, box_w, caption_h);
            });
        }
        GroupDisplayMode::FullLabelled | GroupDisplayMode::IconOnly | GroupDisplayMode::PrimaryLabelOnly => {
            let box_w = match mode {
                GroupDisplayMode::FullLabelled => measured.spec.full_labelled_w_pt,
                GroupDisplayMode::IconOnly => measured.spec.icon_only_w_pt,
                GroupDisplayMode::PrimaryLabelOnly => measured.spec.primary_only_w_pt,
                _ => measured.spec.full_labelled_w_pt,
            };
            let show_for_item = |item: &BandItemSpec| {
                if item.force_icon_only {
                    return false;
                }
                match mode {
                    GroupDisplayMode::FullLabelled => true,
                    GroupDisplayMode::IconOnly => false,
                    GroupDisplayMode::PrimaryLabelOnly => item.action.rank == ActionRank::Primary,
                    _ => true,
                }
            };
            let mut handle_item_button = |ui: &mut egui::Ui, item: &BandItemSpec, w: f32, h: f32| {
                let is_dd = !item.dropdown_items.is_empty();
                let dd_open = is_dd && state.open_dropdown_id.as_deref() == Some(item.action.widget_id.as_str());
                let selected = if item.opens_palette_gallery {
                    state.palette_gallery_open
                } else if item.opens_graph_type_gallery {
                    state.graph_type_gallery_open
                } else if dd_open {
                    true
                } else {
                    item.action.primary
                };
                let (resp, clicked) = render_band_item_button(ui, tokens, meta, item, show_for_item(item), selected, w, h);
                if item.opens_palette_gallery {
                    anchors.palette_gallery = Some(resp.rect);
                    if clicked {
                        let next = !state.palette_gallery_open;
                        state.close_all_popups();
                        state.palette_gallery_open = next;
                    }
                } else if item.opens_graph_type_gallery {
                    anchors.graph_type_gallery = Some(resp.rect);
                    if clicked {
                        let next = !state.graph_type_gallery_open;
                        state.close_all_popups();
                        state.graph_type_gallery_open = next;
                        state.graph_type_hover_option_id = None;
                    }
                } else if is_dd {
                    let show_now = if clicked {
                        let next = !dd_open;
                        state.close_all_popups();
                        if next {
                            state.open_dropdown_id = Some(item.action.widget_id.clone());
                        }
                        next
                    } else {
                        dd_open
                    };
                    if show_now {
                        anchors.dropdown_trigger = Some(resp.rect);
                        *active_dropdown = Some(ActiveDropdownState {
                            id: item.action.widget_id.clone(),
                            title: item.action.label.clone(),
                            items: item.dropdown_items.clone(),
                        });
                    }
                } else if clicked {
                    state.close_all_popups();
                    emit_tier2_action_intent(&item.action, intents);
                }
            };

            ui.allocate_ui_with_layout(Vec2::new(box_w, grid_h + caption_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.allocate_ui_with_layout(Vec2::new(box_w, grid_h), egui::Layout::left_to_right(egui::Align::TOP), |ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    for (col, mcol) in group.columns.iter().zip(measured.cols.iter()) {
                        match (col, mcol) {
                            (BandColumn::Tall(item), MeasuredBandColumn::Tall(mi)) => {
                                let w = if show_for_item(item) { mi.full_w } else { mi.icon_w };
                                handle_item_button(ui, item, w, grid_h);
                            }
                            (BandColumn::SingleTop(item), MeasuredBandColumn::SingleTop(mi)) => {
                                let w = if show_for_item(item) { mi.full_w } else { mi.icon_w };
                                ui.allocate_ui_with_layout(Vec2::new(w, grid_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                                    handle_item_button(ui, item, w, row_h);
                                });
                            }
                            (BandColumn::RowPair(top, bot), MeasuredBandColumn::RowPair { full_col_w, icon_col_w, primary_only_col_w }) => {
                                let w = match mode {
                                    GroupDisplayMode::FullLabelled => *full_col_w,
                                    GroupDisplayMode::IconOnly => *icon_col_w,
                                    GroupDisplayMode::PrimaryLabelOnly => *primary_only_col_w,
                                    _ => *full_col_w,
                                };
                                ui.allocate_ui_with_layout(Vec2::new(w, grid_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.y = row_gap;
                                    handle_item_button(ui, top, w, row_h);
                                    handle_item_button(ui, bot, w, row_h);
                                });
                            }
                            _ => {}
                        }
                    }
                });
                render_group_caption_row(ui, tokens, &group.caption, box_w, caption_h);
            });
        }
        GroupDisplayMode::InMoreMenu => {}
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
    let sep_w = m.space_xs + m.space_xxs;
    let icon_pt = m.min_toolbar_target_pt;
    let compact_mode = ctx_in.layout.compact_toolbar;
    let include_trailing_utility = !ctx_in.host_draws_menu_bar;
    let band_h = ui.available_height().max(icon_pt);
    let row_h = icon_pt;
    let caption_h = (band_h - (row_h * 2.0 + m.space_xxs)).max(12.0);
    let grid_h = row_h * 2.0 + m.space_xxs;

    let groups = collect_captioned_groups(app, enabled, ctx_in.has_pending_edit, ctx_in.host_draws_menu_bar, ctx_in.layout_dpi);
    let measured_groups: Vec<MeasuredCaptionedGroup> = groups.iter().map(|g| measure_captioned_group(ui.painter(), tokens, g, row_h)).collect();
    let specs: Vec<CaptionedGroupSpec> = measured_groups.iter().map(|mg| mg.spec).collect();

    let more_label = tr(&app.locale, "toolbar.overflow");
    let more_act = BandItemSpec::flat(Tier2ActionSpec {
        widget_id: String::from("toolbar.overflow"),
        icon: IconId::DotsThree,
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
    });
    let more_btn_w = measure_band_item(ui.painter(), tokens, &more_act, row_h).full_w;

    let mut active_dropdown: Option<ActiveDropdownState> = None;

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if include_trailing_utility {
            let home_resp = render_brand_home_button(ui, app, tokens, ctx_in.launcher_open, enabled, band_h.min(m.action_strip_h - 8.0), meta);
            if home_resp.clicked() && enabled {
                state.close_all_popups();
                intents.push(UiIntent::SetLauncherOpen { open: !ctx_in.launcher_open });
            }
            paint_toolbar_divider(ui, tokens, band_h);
        }

        let avail_width_pt = ui.available_width().max(icon_pt);
        let fit = fit_captioned_toolbar_groups(&CaptionedToolbarFitInput {
            avail_width_pt,
            compact_mode,
            include_trailing_utility,
            group_sep_w_pt: sep_w,
            more_btn_w_pt: more_btn_w,
            search_field_w_pt: SEARCH_CAPSULE_W_PT,
            search_icon_w_pt: icon_pt,
            split_w_pt: icon_pt,
            utility_gap_pt: gap,
            groups: &specs,
        });

        let mut any_visible = false;
        let div_h = if compact_mode { row_h } else { band_h };
        for ((group, measured), &mode) in groups.iter().zip(measured_groups.iter()).zip(fit.modes.iter()) {
            if mode == GroupDisplayMode::InMoreMenu {
                for col in &group.columns {
                    push_group_column_options(col, &mut overflow.items);
                }
                continue;
            }
            if any_visible {
                let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(sep_w, div_h), Sense::hover());
                let inset = m.space_xs;
                super::ui_kit::paint_vline_snapped(
                    ui.painter(),
                    sep_rect.center().x,
                    sep_rect.top() + inset,
                    sep_rect.bottom() - inset,
                    Stroke::new(m.stroke_thin_pt, tokens.divider),
                );
            }
            any_visible = true;
            render_captioned_group_box(
                ui,
                tokens,
                group,
                measured,
                mode,
                enabled,
                grid_h,
                row_h,
                caption_h,
                state,
                anchors,
                &mut active_dropdown,
                meta,
                intents,
            );
        }

        if fit.show_more_button {
            if any_visible {
                ui.add_space(gap);
            }
            let more_h = if compact_mode { row_h } else { band_h };
            let (ov_resp, ov_clicked) = render_band_item_button(ui, tokens, meta, &more_act, true, state.overflow_menu_open, more_btn_w, more_h);
            overflow.anchor = Some(ov_resp.rect);
            if ov_clicked {
                let next = !state.overflow_menu_open;
                state.close_all_popups();
                state.overflow_menu_open = next;
            }
        }

        if include_trailing_utility {
            let search_w = match fit.search {
                SearchVisibility::Field => SEARCH_CAPSULE_W_PT,
                SearchVisibility::Icon => icon_pt,
                SearchVisibility::Hidden => 0.0,
            };
            let right_w = match (search_w > 0.0, fit.split_toggle) {
                (true, true) => search_w + gap + icon_pt,
                (true, false) => search_w,
                (false, true) => icon_pt,
                (false, false) => 0.0,
            };
            let filler = (ui.available_width() - right_w).max(0.0);
            if filler > 0.0 {
                ui.add_space(filler);
            }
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
            vec![("contingency", "Chi-Sq", "contingency", IconId::Table)]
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
                vec![("pca", "PCA", "pca", IconId::ScatterDots), ("correlation", "Corr", "correlation_matrix", IconId::HeatmapGrid)]
            } else {
                vec![("pca", "PCA", "pca", IconId::ScatterDots), ("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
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
                IconId::Plus,
                tr(locale, "toolbar.new"),
                "project.new",
                true,
                json!({}),
                matches!(context, Tier2SheetContext::EmptyWorkspace),
            )
            .with_dropdown(vec![
                b.cmd_opt("toolbar.new.project", tr(locale, "menu.file.new_project"), "project.new", true, json!({}), None),
                b.cmd_opt("toolbar.new.template", tr(locale, "menu.file.new_from_template"), "project.instantiateTemplate", true, json!({}), None),
                b.cmd_opt("toolbar.new.example", tr(locale, "menu.file.open_example"), "ui.project.openExample", false, json!({}), None),
            ]);
        let open_btn = b.ui_act("toolbar.open", IconId::Folder, tr(locale, "toolbar.open"), "project.open", true, false);
        let save_btn = b.ui_act("toolbar.save", IconId::FloppyDisk, tr(locale, "toolbar.save"), "project.save", true, false);
        let save_as_btn = b.ui_act("toolbar.save_as", IconId::FloppyDisk, "Save As", "file.save_as", true, false).icon_only();
        CaptionedGroupDef {
            id: CaptionedGroupId::File,
            widget_id: "toolbar.group.file",
            caption: tr(locale, "menu.file").to_owned(),
            icon: IconId::Folder,
            columns: vec![BandColumn::RowPair(new_btn, save_btn), BandColumn::RowPair(open_btn, save_as_btn)],
        }
    };

    let sheet_group = || {
        let new_sheet_btn = b.ui_act("toolbar.new_sheet", IconId::Plus, "Sheet", "", true, false).with_dropdown(vec![
            b.cmd_opt(
                "toolbar.new_sheet.data",
                tr(locale, "menu.insert.new_data_table"),
                "sheet.createData",
                true,
                json!({ "kind": "column", "cols": 3, "rows": 8 }),
                None,
            ),
            b.cmd_opt("toolbar.new_sheet.analysis", tr(locale, "menu.insert.new_analysis"), "analysis.add", true, json!({}), None),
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
            .icon_only();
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
            .icon_only();
        let note_btn = b
            .eng_act(
                "toolbar.add_floating_note",
                IconId::Note,
                "Note",
                "sheet.addFloatingNote",
                !active_id_str.is_empty() && !active_frozen,
                json!({ "sheet_id": active_id_str }),
                false,
            )
            .icon_only();
        CaptionedGroupDef {
            id: CaptionedGroupId::Sheet,
            widget_id: "toolbar.group.sheet",
            caption: String::from("Sheet"),
            icon: IconId::Table,
            columns: vec![BandColumn::RowPair(new_sheet_btn, del_btn), BandColumn::RowPair(freeze_btn, note_btn)],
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
            columns: vec![BandColumn::RowPair(BandItemSpec::flat(undo_spec).icon_only(), BandItemSpec::flat(redo_spec).icon_only())],
        }
    };

    let clipboard_group = || {
        let cut_btn = b.ui_act("toolbar.cut", IconId::CopySimple, tr(locale, "menu.edit.cut"), "edit.cut", true, false).icon_only();
        let copy_btn = b.ui_act("toolbar.copy", IconId::Copy, tr(locale, "menu.edit.copy"), "edit.copy", true, false).icon_only();
        let paste_btn = b.ui_act("toolbar.paste", IconId::ClipboardText, tr(locale, "menu.edit.paste"), "edit.paste", true, false);
        let paste_sp_btn = b.ui_act("toolbar.paste_special", IconId::ClipboardText, "Special", "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.paste_special.paste", tr(locale, "menu.edit.paste_special"), "table.paste", false, json!({}), None),
            b.cmd_opt("toolbar.paste_special.transpose", tr(locale, "menu.edit.paste_transpose"), "table.pasteTranspose", false, json!({}), None),
            b.cmd_opt("toolbar.paste_special.link", tr(locale, "menu.edit.paste_link"), "table.pasteLink", true, json!({}), None),
            b.cmd_opt("toolbar.paste_special.result", "Paste Result Table", "edit.pasteResultTable", true, json!({}), None),
            b.cmd_opt("toolbar.paste_special.image", "Paste Image", "edit.pasteImage", true, json!({}), None),
        ]);
        CaptionedGroupDef {
            id: CaptionedGroupId::Clipboard,
            widget_id: "toolbar.group.clipboard",
            caption: String::from("Clipboard"),
            icon: IconId::ClipboardText,
            columns: vec![BandColumn::RowPair(cut_btn, copy_btn), BandColumn::RowPair(paste_btn, paste_sp_btn)],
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
        if matches!(context, Tier2SheetContext::ResultSheet) {
            let params_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, "Parameters", "ui.editParams.open", edit_en)
                    .disabled_reason(edit_reason)
                    .primary(true),
            ))
            .tall();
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
            let analyze_btn = b.ui_act("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze"), "ui.analyze.open", true, false);
            let clone_btn = b.ui_act("toolbar.clone_pipeline", IconId::Copy, "Clone", "ui.clonePipeline.open", true, false);
            CaptionedGroupDef {
                id: CaptionedGroupId::Analysis,
                widget_id: "toolbar.group.analysis",
                caption: tr(locale, "menu.analyze").to_owned(),
                icon: IconId::CurvePlus,
                columns: vec![
                    BandColumn::Tall(params_btn),
                    BandColumn::RowPair(BandItemSpec::flat(retarget_spec), analyze_btn),
                    BandColumn::SingleTop(clone_btn),
                ],
            }
        } else {
            let analyze_btn =
                b.ui_act("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze"), "ui.analyze.open", true, primary_analyze).tall();
            let params_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, "Params", "ui.editParams.open", edit_en).disabled_reason(edit_reason),
            ));
            let clone_btn = b.ui_act("toolbar.clone_pipeline", IconId::Copy, "Clone", "ui.clonePipeline.open", true, false);
            let mut cols = vec![BandColumn::Tall(analyze_btn), BandColumn::RowPair(params_btn, clone_btn)];
            if matches!(context, Tier2SheetContext::DataStructured | Tier2SheetContext::DataMultipleVariables)
                && let Some(active_ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id))
            {
                let mut quick_btns: Vec<BandItemSpec> = quick_analysis_shortcuts_for_sheet(active_ds)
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
                        .icon_only()
                    })
                    .collect();
                match quick_btns.len() {
                    0 => {}
                    1 => {
                        if let Some(q1) = quick_btns.pop() {
                            cols.push(BandColumn::SingleTop(q1));
                        }
                    }
                    _ => {
                        let q2 = quick_btns.remove(1);
                        let q1 = quick_btns.remove(0);
                        cols.push(BandColumn::RowPair(q1, q2));
                    }
                }
            }
            CaptionedGroupDef {
                id: CaptionedGroupId::Analysis,
                widget_id: "toolbar.group.analysis",
                caption: tr(locale, "menu.analyze").to_owned(),
                icon: IconId::CurvePlus,
                columns: cols,
            }
        }
    };

    let import_group = || {
        let import_btn =
            b.ui_act("toolbar.import", IconId::DownloadSimple, tr(locale, "menu.file.import"), "", true, false).tall().icon_only().with_dropdown(
                vec![
                    b.cmd_opt("toolbar.import.data", tr(locale, "cmd.ui.import.data.open"), "ui.import.data.open", false, json!({}), None),
                    b.cmd_opt("toolbar.import.pzfx", tr(locale, "menu.file.import_pzfx"), "table.importPzfx", false, json!({}), None),
                    b.cmd_opt("toolbar.import.prism", tr(locale, "menu.file.import_archive"), "table.importPrism", false, json!({}), None),
                    b.cmd_opt("toolbar.import.reshape", tr(locale, "menu.file.import_reshape"), "ui.import.reshape.open", false, json!({}), None),
                ],
            );
        CaptionedGroupDef {
            id: CaptionedGroupId::Import,
            widget_id: "toolbar.group.import",
            caption: tr(locale, "menu.file.import").to_owned(),
            icon: IconId::DownloadSimple,
            columns: vec![BandColumn::Tall(import_btn)],
        }
    };

    let export_dropdown_group = || {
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
        let export_btn =
            b.ui_act("toolbar.export", IconId::Export, tr(locale, "menu.file.export"), "", true, false).tall().icon_only().with_dropdown(opts);
        CaptionedGroupDef {
            id: CaptionedGroupId::Export,
            widget_id: "toolbar.group.export",
            caption: tr(locale, "menu.file.export").to_owned(),
            icon: IconId::Export,
            columns: vec![BandColumn::Tall(export_btn)],
        }
    };

    let export_figure_group = || {
        let export_fig = BandItemSpec::flat(make_ui_action(
            app,
            Tier2ActionInput::new("toolbar.export_figure", IconId::Export, tr(locale, "toolbar.export_svg"), "ui.export.figure.open", modal_enabled)
                .params(json!({ "dpi": layout_dpi }))
                .primary(true),
        ))
        .tall();
        let preflight = b.ui_act("toolbar.preflight", IconId::CheckCircle, "Preflight", "ui.canvas.preflight", true, false);
        CaptionedGroupDef {
            id: CaptionedGroupId::Export,
            widget_id: "toolbar.group.export",
            caption: tr(locale, "menu.file.export").to_owned(),
            icon: IconId::Export,
            columns: vec![BandColumn::Tall(export_fig), BandColumn::SingleTop(preflight)],
        }
    };

    let print_group = || {
        let print_btn = b.ui_act("toolbar.print", IconId::Printer, tr(locale, "toolbar.print"), "ui.print.open", true, false).tall();
        CaptionedGroupDef {
            id: CaptionedGroupId::Print,
            widget_id: "toolbar.group.print",
            caption: tr(locale, "toolbar.print").to_owned(),
            icon: IconId::Printer,
            columns: vec![BandColumn::Tall(print_btn)],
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
        let help_btn =
            b.ui_act("toolbar.help", IconId::Question, tr(locale, "menu.help"), "", true, false).tall().icon_only().with_dropdown(help_opts);
        CaptionedGroupDef {
            id: CaptionedGroupId::Help,
            widget_id: "toolbar.group.help",
            caption: tr(locale, "menu.help").to_owned(),
            icon: IconId::Question,
            columns: vec![BandColumn::Tall(help_btn)],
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
        b.ui_act("toolbar.canvas_size", IconId::Ruler, "Size", "", true, false).with_dropdown(preset_opts)
    };

    let sort_dropdown_btn = || {
        b.ui_act("toolbar.sort", IconId::ListNumbers, "Sort", "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.sort.asc", "Sort Rows Ascending", "ui.table.sortRowsAsc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.desc", "Sort Rows Descending", "ui.table.sortRowsDesc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.titles", "Sort by Row Titles", "ui.table.sortByRowTitles", false, json!({}), None),
        ])
    };

    let text_group = || {
        let text_selected = crate::control_io::ui_commands::has_selected_text_annotation(app);
        let need_text_reason = tr(locale, "tooltip.disabled.need_text_selection");
        let font_btn = b
            .ui_act_params("toolbar.text_font", IconId::TextH, "Font", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_font.sans", "Sans (ChartSans)", "ui.text.setFont", false, json!({ "font_family": "ChartSans" }), None),
                b.cmd_opt("toolbar.text_font.serif", "Serif (ChartSerif)", "ui.text.setFont", false, json!({ "font_family": "ChartSerif" }), None),
                b.cmd_opt("toolbar.text_font.mono", "Mono (ChartMono)", "ui.text.setFont", false, json!({ "font_family": "ChartMono" }), None),
            ]);
        let size_btn = b
            .ui_act_params("toolbar.text_size", IconId::TextH, "Size", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_size.10", "10 pt", "ui.text.setSize", false, json!({ "font_size_pt": 10.0 }), None),
                b.cmd_opt("toolbar.text_size.14", "14 pt", "ui.text.setSize", false, json!({ "font_size_pt": 14.0 }), None),
            ]);
        let larger_btn = b.ui_act("toolbar.text_larger", IconId::Plus, "Larger", "ui.text.larger", text_selected, false).icon_only();
        let smaller_btn = b.ui_act("toolbar.text_smaller", IconId::Minus, "Smaller", "ui.text.smaller", text_selected, false).icon_only();
        let bold_btn = b.ui_act("toolbar.text_bold", IconId::TextB, "Bold", "ui.text.toggleBold", text_selected, false).icon_only();
        let italic_btn = b.ui_act("toolbar.text_italic", IconId::TextItalic, "Italic", "ui.text.toggleItalic", text_selected, false).icon_only();
        let underline_btn =
            b.ui_act("toolbar.text_underline", IconId::TextH, "Underline", "ui.text.toggleUnderline", text_selected, false).icon_only();
        let color_btn = b
            .ui_act_params("toolbar.text_color", IconId::Palette, "Color", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_color.black", "Black (#000000)", "ui.text.setColor", false, json!({ "color": "#000000" }), None),
                b.cmd_opt("toolbar.text_color.blue", "Blue (#0072B2)", "ui.text.setColor", false, json!({ "color": "#0072B2" }), None),
                b.cmd_opt("toolbar.text_color.vermilion", "Vermilion (#D55E00)", "ui.text.setColor", false, json!({ "color": "#D55E00" }), None),
            ]);
        let align_btn = b
            .ui_act_params("toolbar.text_align", IconId::ListBullets, "Align", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_align.left", "Align Left", "ui.text.setAlign", false, json!({ "align": "left" }), None),
                b.cmd_opt("toolbar.text_align.center", "Align Center", "ui.text.setAlign", false, json!({ "align": "center" }), None),
                b.cmd_opt("toolbar.text_align.right", "Align Right", "ui.text.setAlign", false, json!({ "align": "right" }), None),
            ]);
        CaptionedGroupDef {
            id: CaptionedGroupId::Text,
            widget_id: "toolbar.group.text",
            caption: String::from("Text"),
            icon: IconId::TextH,
            columns: vec![
                BandColumn::RowPair(font_btn, size_btn),
                BandColumn::RowPair(larger_btn, smaller_btn),
                BandColumn::RowPair(bold_btn, italic_btn),
                BandColumn::RowPair(underline_btn, color_btn),
                BandColumn::SingleTop(align_btn),
            ],
        }
    };

    match context {
        Tier2SheetContext::EmptyWorkspace => vec![file_group(), undo_group(), help_group()],
        Tier2SheetContext::DataStructured => {
            let convert_btn = b.ui_act("toolbar.convert_archetype", IconId::Table, "Convert", "ui.table.convertArchetype.open", true, false);
            let insert_btn =
                b.ui_act("toolbar.insert_col_or_rows", IconId::Plus, "Insert", "ui.table.insertColumnOrRows.open", true, false).icon_only();
            let decimal_btn =
                b.ui_act("toolbar.decimal_format", IconId::ListNumbers, "Decimal", "ui.table.decimalFormat.open", true, false).icon_only();
            let exclude_btn = b.ui_act("toolbar.exclude", IconId::XCircle, "Exclude", "", true, false).with_dropdown(vec![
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
            let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false).icon_only();
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::SlidersHorizontal,
                columns: vec![
                    BandColumn::RowPair(convert_btn, exclude_btn),
                    BandColumn::RowPair(sort_dropdown_btn(), format_points_btn),
                    BandColumn::RowPair(insert_btn, decimal_btn),
                ],
            };
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(true),
                change_group,
                import_group(),
                export_dropdown_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::DataMultipleVariables => {
            let insert_btn =
                b.ui_act("toolbar.insert_col_or_rows", IconId::Plus, "Insert", "ui.table.insertColumnOrRows.open", true, false).icon_only();
            let decimal_btn =
                b.ui_act("toolbar.decimal_format", IconId::ListNumbers, "Decimal", "ui.table.decimalFormat.open", true, false).icon_only();
            let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false).icon_only();
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::SlidersHorizontal,
                columns: vec![BandColumn::RowPair(insert_btn, decimal_btn), BandColumn::SingleTop(format_points_btn)],
            };
            let fx_btn = b.ui_act("toolbar.formula_bar", IconId::Function, "fx", "ui.table.openFormulaBar", true, false);
            let extract_btn = b.eng_act(
                "toolbar.extract_rearrange",
                IconId::Funnel,
                tr(locale, "toolbar.extract_rearrange"),
                "transform.run",
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str }),
                false,
            );
            let sample_btn = b.ui_act("toolbar.sample", IconId::SquaresFour, "Sample", "", true, false).with_dropdown(vec![
                b.cmd_opt("toolbar.sample.randomize", tr(locale, "menu.data.randomize_groups"), "ui.table.randomizeGroups", false, json!({}), None),
                b.cmd_opt("toolbar.sample.rows", tr(locale, "menu.data.random_sample"), "ui.table.randomSampleRows", false, json!({}), None),
            ]);
            let recode_btn = b.ui_act("toolbar.recode_levels", IconId::ListBullets, "Recode", "ui.table.recodeLevels.open", true, false);
            let data_group = CaptionedGroupDef {
                id: CaptionedGroupId::Data,
                widget_id: "toolbar.group.data",
                caption: tr(locale, "menu.data").to_owned(),
                icon: IconId::Function,
                columns: vec![
                    BandColumn::RowPair(fx_btn, extract_btn),
                    BandColumn::RowPair(sort_dropdown_btn(), sample_btn),
                    BandColumn::SingleTop(recode_btn),
                ],
            };
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(true),
                change_group,
                data_group,
                import_group(),
                export_dropdown_group(),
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
                    IconId::Plus,
                    "+ Constant",
                    "info.setConstant",
                    info_opt.is_some(),
                    json!({ "sheet_id": info_id, "name": const_name, "value": Value::Null }),
                    true,
                )
                .tall();
            let remove_const = b.ui_act("toolbar.info_remove_constant", IconId::Minus, "- Constant", "ui.info.removeConstant", true, false);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::Plus,
                columns: vec![BandColumn::Tall(add_const), BandColumn::SingleTop(remove_const)],
            };
            vec![file_group(), sheet_group(), undo_group(), clipboard_group(), change_group, help_group()]
        }
        Tier2SheetContext::ResultSheet => {
            let interpret_btn = b.ui_act("toolbar.interpret", IconId::ListChecks, "Interpret", "ui.result.inspectDiagnostics", true, false).tall();
            let interpret_group = CaptionedGroupDef {
                id: CaptionedGroupId::Interpret,
                widget_id: "toolbar.group.interpret",
                caption: String::from("Interpret"),
                icon: IconId::ListChecks,
                columns: vec![BandColumn::Tall(interpret_btn)],
            };
            let decimal_btn = b.ui_act("toolbar.decimal_format", IconId::ListNumbers, "Decimals", "ui.table.decimalFormat.open", true, false);
            let tab_btn = b.eng_act(
                "toolbar.table_from_tab",
                IconId::Table,
                "Table from Tab",
                "sheet.extractResultTab",
                on_result_sheet,
                json!({ "result_sheet_id": rs_id.as_ref().map_or("", SheetId::as_str) }),
                false,
            );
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
                    IconId::Table,
                    tr(locale, "cmd.ui.result.appendClusterColumn"),
                    "ui.result.appendClusterColumn",
                    modal_enabled && is_clustering,
                )
                .disabled_reason(cluster_reason),
            ));
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::Table,
                columns: vec![BandColumn::RowPair(decimal_btn, tab_btn), BandColumn::SingleTop(append_cluster)],
            };
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(false),
                interpret_group,
                change_group,
                export_dropdown_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::GraphSheet => {
            let mut graph_type_btn =
                b.ui_act("toolbar.graph_type", IconId::BarChart, tr(locale, "toolbar.graph_type"), "ui.changeGraphType.open", true, false).tall();
            graph_type_btn.opens_graph_type_gallery = true;

            let format_graph_btn =
                b.ui_act("toolbar.format", IconId::SlidersHorizontal, tr(locale, "toolbar.format"), "ui.inspector.open", true, false);
            let format_axes_btn = b.ui_act("toolbar.format_axes", IconId::Axes, "Format Axes", "ui.inspector.openAxes", true, false);
            let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false).icon_only();
            let apply_style_btn = b.ui_act("toolbar.apply_style_from", IconId::Palette, "Style", "ui.applyStyleFrom.open", true, false);
            let go_source_btn = b.ui_act("toolbar.go_to_source_data", IconId::Table, "Source Data", "ui.graph.goToSourceData", true, false);
            let mut palette_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.graph_palette", IconId::Palette, tr(locale, "inspector.graph.palette"), "", modal_enabled),
            ))
            .tall();
            palette_btn.action.rank = ActionRank::Secondary;
            palette_btn.action.tooltip = tr(locale, "studio.tip.palette_choose").to_owned();
            palette_btn.opens_palette_gallery = true;

            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::BarChart,
                columns: vec![
                    BandColumn::Tall(graph_type_btn),
                    BandColumn::RowPair(format_graph_btn, format_axes_btn),
                    BandColumn::RowPair(format_points_btn, apply_style_btn),
                    BandColumn::RowPair(size_dropdown_btn(), go_source_btn),
                    BandColumn::Tall(palette_btn),
                ],
            };

            let pairwise_btn = b.ui_act("toolbar.pairwise", IconId::PairwiseBrackets, "Pairwise", "ui.graph.pairwise.open", true, false);
            let cld_btn = b.ui_act("toolbar.compact_letter_display", IconId::TextH, "CLD", "ui.graph.compactLetterDisplay", true, false);
            let shape_btn = b.ui_act("toolbar.draw_shape", IconId::PencilSimple, "Shape", "", !active_id_str.is_empty(), false).with_dropdown(vec![
                b.cmd_opt("toolbar.draw_shape.line", "Line", "graph.addAnnotation", true, json!({ "sheet_id": active_id_str, "kind": "line" }), None),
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
            ]);
            let draw_group = CaptionedGroupDef {
                id: CaptionedGroupId::Draw,
                widget_id: "toolbar.group.draw",
                caption: String::from("Draw"),
                icon: IconId::PencilSimple,
                columns: vec![BandColumn::RowPair(pairwise_btn, cld_btn), BandColumn::SingleTop(shape_btn)],
            };

            let text_box_btn = b.eng_act(
                "toolbar.write_text_box",
                IconId::TextH,
                "Text Box",
                "graph.addAnnotation",
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str, "kind": "text", "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 }),
                false,
            );
            let equation_btn = b.ui_act("toolbar.write_equation", IconId::Sigma, "Equation", "ui.graph.insertModelEquation", true, false);
            let image_btn =
                b.eng_act("toolbar.write_image", IconId::PlateMap, "Image", "graph.insertImage", !active_id_str.is_empty(), json!({}), false);
            let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false);
            let write_group = CaptionedGroupDef {
                id: CaptionedGroupId::Write,
                widget_id: "toolbar.group.write",
                caption: String::from("Write"),
                icon: IconId::TextH,
                columns: vec![BandColumn::RowPair(text_box_btn, equation_btn), BandColumn::RowPair(image_btn, link_const_btn)],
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
                print_group(),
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
                .tall();
            let eq_btn = b.ui_act("toolbar.layout_equalize", IconId::Axes, "Equalize", "ui.layout.equalizeScaling.open", true, false);
            let change_group = CaptionedGroupDef {
                id: CaptionedGroupId::Change,
                widget_id: "toolbar.group.change",
                caption: tr(locale, "menu.change").to_owned(),
                icon: IconId::LayoutMosaic,
                columns: vec![BandColumn::Tall(composer_btn), BandColumn::RowPair(size_dropdown_btn(), eq_btn)],
            };

            let align_btn = b
                .eng_act(
                    "toolbar.layout_align",
                    IconId::LayoutMosaic,
                    "Align",
                    "layout.alignOrigins",
                    !active_id_str.is_empty(),
                    json!({ "sheet_id": active_id_str }),
                    false,
                )
                .tall();
            let order_btn = b.ui_act("toolbar.layout_order", IconId::SquaresFour, "Order", "", !active_id_str.is_empty(), false).with_dropdown(vec![
                b.cmd_opt("toolbar.layout_order.front", tr(locale, "cmd.ui.layout.bringToFront"), "ui.layout.bringToFront", false, json!({}), None),
                b.cmd_opt("toolbar.layout_order.forward", tr(locale, "cmd.ui.layout.bringForward"), "ui.layout.bringForward", false, json!({}), None),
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
                icon: IconId::LayoutMosaic,
                columns: vec![BandColumn::Tall(align_btn), BandColumn::SingleTop(order_btn)],
            };

            let text_box_btn = b.eng_act(
                "toolbar.write_text_box",
                IconId::TextH,
                "Text Box",
                "layout.addPanel",
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str, "kind": "text", "markdown": "Annotation" }),
                false,
            );
            let image_btn =
                b.eng_act("toolbar.write_image", IconId::PlateMap, "Image", "layout.insertImage", !active_id_str.is_empty(), json!({}), false);
            let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false);
            let write_group = CaptionedGroupDef {
                id: CaptionedGroupId::Write,
                widget_id: "toolbar.group.write",
                caption: String::from("Write"),
                icon: IconId::PlateMap,
                columns: vec![BandColumn::RowPair(text_box_btn, image_btn), BandColumn::SingleTop(link_const_btn)],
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
                print_group(),
                help_group(),
            ]
        }
    }
}

fn emit_dropdown_option_intent(opt: &DropdownOptionSpec, intents: &mut PendingUiIntents) {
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
}

fn render_split_icon_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: SplitIconSpec<'_>) -> egui::Response {
    let SplitIconSpec { shortcut, summary, selected, enabled, disabled_reason } = spec;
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

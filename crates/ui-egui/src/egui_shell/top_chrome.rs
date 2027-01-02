//! Unified Top Chrome (`28 pt` optional in-window 10-menu bar when `host_draws_menu_bar == false` or
//! `38 pt` merged macOS top strip when `host_draws_menu_bar == true`, plus `106 pt` two-row / `44 pt`
//! compact one-row captioned-group toolbar card on a `4 pt` margin, `V3.7`, `V4.8`, `R31.3`, `R31.7`).

mod dropdowns;
mod icons;
mod menu_parity;
mod preflight_popover;
mod right_group;
mod tier2_buttons;
mod tier2_groups;
mod tier2_ribbon;

use curvebook_doc::SheetId;
use egui::{CornerRadius, Id, Rect, Vec2};
use serde_json::Value;

use crate::UiApp;
use crate::egui_shell::icons::{IconId, ToolbarIconInk};
use crate::egui_shell::inspect_bridge::HybridCoexistenceDecision;
use crate::egui_shell::{ActionRank, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, ResponsiveShellLayout, Tokens};
use crate::inspect::ZLayer;
use crate::search_engine::SearchRecents;

pub use menu_parity::{
    InWindowMenuItemParity, InWindowMenuNode, InWindowMenuSectionParity, collect_in_window_menu_sections, effective_menu_item_enabled,
    flatten_nodes_for_overflow, is_menu_item_visible, max_menu_nesting_depth, submenu_variants_for_command,
};
#[cfg(test)]
pub(crate) use right_group::query_inline_search_items;
#[allow(unused_imports)]
pub(crate) use right_group::viewport_command_for_titlebar_double_click;

use dropdowns::{
    render_graph_type_gallery_popup, render_palette_gallery_popup, render_split_preset_popup, render_tier2_overflow_popup,
    render_toolbar_dropdown_popup,
};
use icons::paint_bar_bottom_divider;
use menu_parity::render_tier1_menu_bar;
use right_group::{render_inline_search_dropdown, render_macos_top_strip};
use tier2_groups::detect_tier2_context;
use tier2_ribbon::{DropdownOptionSpec, render_captioned_toolbar};

/// Persistent `egui_shell` top chrome state (split/overflow popups, inline search, and active in-window menu).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TopChromeEguiState {
    pub(crate) query_cache: crate::search_engine::UnifiedQueryCache,
    pub split_menu_open: bool,
    pub overflow_menu_open: bool,
    pub palette_gallery_open: bool,
    pub graph_type_gallery_open: bool,
    pub graph_type_hover_option_id: Option<String>,
    pub preflight_popover_open: bool,
    pub preflight_sheet_id: Option<SheetId>,
    gallery_anchor: Option<Rect>,
    pub open_dropdown_id: Option<String>,
    pub active_in_window_menu: Option<String>,
    pub search_query: String,
    pub search_dropdown_open: bool,
    pub search_selected_index: usize,
    pub traffic_light_inset_override_pt: Option<f32>,
    pub titlebar_double_click_override: Option<curvebook_platform::MacosTitlebarDoubleClickAction>,
    pub(crate) alt_tap_armed: bool,
    pub(crate) first_menu_button_id: Option<Id>,
    pub(crate) active_in_window_menu_opener: Option<Id>,
}

impl TopChromeEguiState {
    fn close_all_popups(&mut self) {
        self.split_menu_open = false;
        self.overflow_menu_open = false;
        self.palette_gallery_open = false;
        self.graph_type_gallery_open = false;
        self.graph_type_hover_option_id = None;
        self.preflight_popover_open = false;
        self.preflight_sheet_id = None;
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
        self.preflight_popover_open = false;
        self.preflight_sheet_id = None;
        self.gallery_anchor = None;
        self.open_dropdown_id = None;
        self.active_in_window_menu = None;
    }
}

/// Live `EguiShellViewState` projection passed into [`render_top_chrome`] so the toolbar and
/// in-window menus reflect live canvas selections, collapsed rails, and inline text sessions
/// even while `app.egui_views` is temporarily moved out during frame rendering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TopChromeLiveViews {
    pub(crate) text_selection: crate::control_io::ui_commands::SelectedTextToolbarState,
    pub layout_panel_reorder_enabled: bool,
    pub info_remove_constant_enabled: bool,
    pub has_pending_edit: bool,
    pub leading_collapsed_rail: bool,
    pub trailing_collapsed_rail: bool,
    pub row_titles_collapsed: bool,
    pub launcher_open: bool,
    pub decimal_format_popover_open: bool,
    pub insert_popover_open: bool,
    pub active_easter_egg: Option<crate::search_engine::SearchEasterEgg>,
}

impl TopChromeLiveViews {
    /// Capture live top-chrome view predicates from `(app, views)` before rendering top chrome.
    #[must_use]
    pub fn from_app_and_views(app: &UiApp, views: &crate::egui_shell::EguiShellViewState) -> Self {
        let focused_secondary = views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
        let doc = app.document();
        Self {
            text_selection: crate::control_io::ui_commands::selected_text_toolbar_state_with_views(
                doc,
                &app.split,
                &views.canvas_view,
                &views.center_stage.secondary_canvas_view,
                focused_secondary,
            ),
            layout_panel_reorder_enabled: crate::menus::layout_panel_reorder_enabled_with_views(
                doc,
                &app.split,
                &views.canvas_view,
                &views.center_stage.secondary_canvas_view,
                focused_secondary,
            ),
            info_remove_constant_enabled: crate::menus::tooltips::info_remove_constant_enabled_with_views(
                doc,
                &app.split,
                &views.info_view,
                &views.center_stage.secondary_info_view,
                focused_secondary,
            ),
            has_pending_edit: views.has_pending_edit(doc),
            leading_collapsed_rail: views.leading_collapsed_rail,
            trailing_collapsed_rail: views.trailing_collapsed_rail,
            row_titles_collapsed: views.column_grid.row_titles_collapsed,
            launcher_open: views.launcher_open,
            decimal_format_popover_open: views.app_modals.decimal_format_popover.is_some(),
            insert_popover_open: views.app_modals.insert_col_rows_popover.is_some(),
            active_easter_egg: views.active_easter_egg,
        }
    }

    #[must_use]
    pub(super) fn is_stage_hidden(&self, app: &UiApp) -> bool {
        self.launcher_open || crate::control_io::host_routing::is_stage_hidden_by_overlay(app)
    }

    #[must_use]
    pub(super) fn ui_command_enabled(&self, app: &UiApp, command_id: &str) -> bool {
        let stage_visible = !self.is_stage_hidden(app);
        if !stage_visible && crate::menus::tooltips::command_requires_visible_stage(command_id) {
            return false;
        }
        if let Some(clip_en) = crate::menus::tooltips::host_clipboard_command_enabled(app, command_id, stage_visible) {
            return clip_en;
        }
        match command_id {
            "edit.undo" => {
                let pending = self.has_pending_edit || app.egui_views.has_pending_edit(app.document());
                stage_visible
                    && (app.session().undo_depth() > 0 || pending)
                    && crate::menus::tooltips::engine_command_ui_enabled(app.document(), command_id)
            }
            "edit.redo" => {
                let pending = self.has_pending_edit || app.egui_views.has_pending_edit(app.document());
                stage_visible
                    && !pending
                    && app.session().redo_depth() > 0
                    && crate::menus::tooltips::engine_command_ui_enabled(app.document(), command_id)
            }
            "ui.text.setFont"
            | "ui.text.setSize"
            | "ui.text.larger"
            | "ui.text.smaller"
            | "ui.text.toggleBold"
            | "ui.text.toggleItalic"
            | "ui.text.toggleUnderline"
            | "ui.text.setColor" => stage_visible && self.text_selection.enabled,
            "ui.text.setAlign" => stage_visible && self.text_selection.align_enabled,
            "ui.layout.bringToFront" | "ui.layout.bringForward" | "ui.layout.sendBackward" | "ui.layout.sendToBack" => {
                stage_visible && self.layout_panel_reorder_enabled
            }
            "ui.info.removeConstant" => stage_visible && self.info_remove_constant_enabled,
            _ => {
                if let Some(spec) = curvebook_engine::cmd::registry().get(command_id) {
                    (spec.enabled)(app.session()) && crate::menus::tooltips::engine_command_ui_enabled(app.document(), command_id)
                } else {
                    crate::menus::ui_command_enabled(app, command_id)
                }
            }
        }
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
    pub live: TopChromeLiveViews,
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
pub(super) enum Tier2SheetContext {
    EmptyWorkspace,
    DataStructured,
    DataMultipleVariables,
    InfoSheet,
    ResultSheet,
    GraphSheet,
    LayoutSheet,
}

#[derive(Debug, Clone)]
pub(super) struct Tier2ActionSpec {
    pub(super) widget_id: String,
    pub(super) icon: IconId,
    pub(super) ink: ToolbarIconInk,
    pub(super) active_fill: bool,
    pub(super) label: String,
    pub(super) shortcut: String,
    pub(super) tooltip: String,
    pub(super) command_id: String,
    pub(super) params: Value,
    pub(super) is_engine: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<String>,
    pub(super) rank: ActionRank,
    pub(super) retarget_sheet_id: Option<SheetId>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Tier1PopupsInput<'a> {
    pub(super) app: &'a UiApp,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
    pub(super) search_recents: &'a SearchRecents,
    pub(super) live: TopChromeLiveViews,
}

#[derive(Clone, Copy)]
pub(super) struct Tier1BarInput<'a> {
    pub(super) app: &'a UiApp,
    pub(super) ctx_in: TopChromeContext<'a>,
    pub(super) enabled: bool,
}

#[derive(Default)]
pub(super) struct Tier1Anchors {
    pub(super) split: Option<Rect>,
    pub(super) search_capsule: Option<Rect>,
    pub(super) palette_gallery: Option<Rect>,
    pub(super) graph_type_gallery: Option<Rect>,
    pub(super) preflight: Option<Rect>,
    pub(super) dropdown_trigger: Option<Rect>,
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
pub(super) struct TopMenuButtonSpec<'a> {
    pub(super) app: &'a UiApp,
    pub(super) tokens: &'a Tokens,
    pub(super) sec: &'a InWindowMenuSectionParity,
    pub(super) sec_w: f32,
    pub(super) enabled: bool,
    pub(super) live: TopChromeLiveViews,
}

#[derive(Clone, Copy)]
pub(super) struct MenuRenderCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) tokens: &'a Tokens,
    pub(super) locale: &'a str,
    pub(super) live: TopChromeLiveViews,
}

pub(super) struct Tier2ActionInput<'a> {
    pub(super) widget_id: &'a str,
    pub(super) icon: IconId,
    pub(super) label: &'a str,
    pub(super) command_id: &'a str,
    pub(super) params: Value,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<&'a str>,
    pub(super) primary: bool,
}

pub(super) struct DropdownMenuContainerSpec {
    pub(super) egui_id: Id,
    pub(super) widget_id: String,
    pub(super) label: String,
    pub(super) command_id: Option<String>,
    pub(super) value: Option<Value>,
    pub(super) enabled: bool,
    pub(super) unclipped_rect: Rect,
    pub(super) clipped_rect: Rect,
}

pub(super) fn record_dropdown_menu_container(meta: &mut FrameInspectMeta, spec: DropdownMenuContainerSpec) {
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
                    render_macos_top_strip(ui, bar_input, state, meta);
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
                    crate::egui_shell::ui_kit::show_card_frame(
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
    if state.preflight_popover_open
        && (app.document().active_sheet_id.as_ref() != state.preflight_sheet_id.as_ref()
            || !matches!(detect_tier2_context(app), Tier2SheetContext::GraphSheet | Tier2SheetContext::LayoutSheet))
    {
        state.preflight_popover_open = false;
        state.preflight_sheet_id = None;
    }

    let popup_ctx = Tier1PopupsInput { app, tokens, enabled, search_recents: ctx_in.search_recents, live: ctx_in.live };
    if !enabled {
        state.split_menu_open = false;
        state.overflow_menu_open = false;
        state.open_dropdown_id = None;
        state.search_dropdown_open = false;
        state.palette_gallery_open = false;
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
        state.preflight_popover_open = false;
        state.preflight_sheet_id = None;
    } else {
        if state.search_dropdown_open
            && let Some(anchor) = tier1_anchors.search_capsule
        {
            render_inline_search_dropdown(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
        }
        if state.split_menu_open
            && let Some(anchor) = tier1_anchors.split.or(state.gallery_anchor)
        {
            render_split_preset_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
        }
        if state.palette_gallery_open {
            let anchor = tier1_anchors.palette_gallery.or(state.gallery_anchor);
            if let Some(anchor) = anchor {
                render_palette_gallery_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
            } else {
                state.palette_gallery_open = false;
            }
        }
        if state.graph_type_gallery_open {
            let anchor = tier1_anchors.graph_type_gallery.or(state.gallery_anchor);
            if let Some(anchor) = anchor {
                render_graph_type_gallery_popup(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
            } else {
                state.graph_type_gallery_open = false;
                state.graph_type_hover_option_id = None;
            }
        }
        if state.preflight_popover_open {
            let anchor = tier1_anchors.preflight.or(state.gallery_anchor).unwrap_or_else(|| {
                let fallback = report.tier2_rect_pt.or(report.tier1_rect_pt).unwrap_or_else(|| {
                    let scr = ui.ctx().content_rect();
                    Rect::from_min_size(egui::Pos2::new(scr.right() - 48.0, scr.top() + 4.0), Vec2::new(36.0, 28.0))
                });
                Rect::from_min_size(
                    egui::Pos2::new((fallback.right() - 48.0).max(fallback.left()), fallback.top()),
                    Vec2::new(36.0, fallback.height().min(36.0)),
                )
            });
            preflight_popover::render_preflight_popover(ui.ctx(), &popup_ctx, state, anchor, meta, intents);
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
        }
    }

    report.menu_popup_open = state.active_in_window_menu.is_some()
        || state.split_menu_open
        || state.overflow_menu_open
        || state.palette_gallery_open
        || state.graph_type_gallery_open
        || state.preflight_popover_open
        || state.open_dropdown_id.is_some()
        || state.search_dropdown_open;
    report
}

pub(super) const fn modal_reason(enabled: bool) -> Option<&'static str> {
    if enabled { None } else { Some("modal dialog is active") }
}

//! Pure menu-bar parity model, submenu variant definitions, overflow flattening, and cache keys.

use std::sync::Arc;

use curvebook_doc::InfoSheet;

use crate::UiApp;
use crate::menus::{CuratedMenuNode, command_disabled_reason_for_app, curated_menu_bar};
use crate::tr;

use super::super::TopChromeLiveViews;

pub(crate) fn next_unused_constant_name(info: &InfoSheet) -> String {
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
        "sheet.setColorTag" => Some(&[
            ("Yellow", "#FFE680"),
            ("Red", "#FFA8A8"),
            ("Green", "#A8E6B8"),
            ("Blue", "#A8D0FF"),
            ("Purple", "#D8B8FF"),
            ("Orange", "#FFC890"),
            ("Gray", "#D0D4DA"),
            ("Clear Tag", "clear"),
        ]),
        _ => None,
    }
}

pub(crate) fn localized_submenu_variant_label<'a>(locale: &str, command_id: &str, variant: &str, fallback: &'a str) -> &'a str {
    match command_id {
        "ui.theme.set" => match variant {
            "light" => tr(locale, "theme.light"),
            "dark" => tr(locale, "theme.dark"),
            "high_contrast" => tr(locale, "theme.high_contrast"),
            _ => fallback,
        },
        "ui.previewFilter.set" => match variant {
            "normal" => tr(locale, "status.preview_filter.item.normal"),
            "deuteranopia" => tr(locale, "status.preview_filter.item.deuteranopia"),
            "protanopia" => tr(locale, "status.preview_filter.item.protanopia"),
            "tritanopia" => tr(locale, "status.preview_filter.item.tritanopia"),
            "grayscale" => tr(locale, "status.preview_filter.item.grayscale"),
            _ => fallback,
        },
        "sheet.setColorTag" => match variant {
            "#FFE680" => tr(locale, "menu.highlight.yellow"),
            "#FFA8A8" => tr(locale, "menu.highlight.red"),
            "#A8E6B8" => tr(locale, "menu.highlight.green"),
            "#A8D0FF" => tr(locale, "menu.highlight.blue"),
            "#D8B8FF" => tr(locale, "menu.highlight.purple"),
            "#FFC890" => tr(locale, "menu.highlight.orange"),
            "#D0D4DA" => tr(locale, "menu.highlight.gray"),
            "clear" => tr(locale, "menu.highlight.clear"),
            _ => fallback,
        },
        "ui.canvas.applyPreset" | "graph.applyCanvasPreset" | "layout.applyCanvasPreset" => match variant {
            "SingleColumn88mm" => tr(locale, "inspector.canvas.preset.width_88mm"),
            "ColumnAndHalf130mm" => tr(locale, "inspector.canvas.preset.width_130mm"),
            "DoubleColumn180mm" => tr(locale, "inspector.canvas.preset.width_180mm"),
            "FullPagePortrait" => tr(locale, "inspector.canvas.preset.full_page_portrait"),
            "Slide16x9" => tr(locale, "inspector.canvas.preset.slide_16x9_full"),
            "PosterPanel" => tr(locale, "inspector.canvas.preset.poster_panel"),
            _ => fallback,
        },
        "ui.split.toggle" => match variant {
            "toggle" => tr(locale, "cmd.ui.split.toggle"),
            "data_graph" => tr(locale, "menu.window.split.data_graph"),
            "data_results" => tr(locale, "menu.window.split.data_results"),
            "two_up" => tr(locale, "menu.window.split.two_up"),
            _ => fallback,
        },
        "ui.workspace.preset" => match variant {
            "default" => tr(locale, "menu.window.preset.default"),
            "data_prep" => tr(locale, "menu.window.preset.data_prep"),
            "modeling" => tr(locale, "menu.window.preset.modeling"),
            "publication" => tr(locale, "menu.window.preset.publication"),
            "compact" => tr(locale, "menu.window.preset.compact"),
            _ => fallback,
        },
        _ => fallback,
    }
}

pub(super) fn is_menu_action_checked(app: &UiApp, live: TopChromeLiveViews, command_id: &str) -> Option<bool> {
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

pub(super) fn submenu_has_enabled_action(nodes: &[InWindowMenuNode]) -> bool {
    nodes.iter().any(|node| match node {
        InWindowMenuNode::Action(item) => item.enabled,
        InWindowMenuNode::SectionHeader(_) | InWindowMenuNode::Separator => false,
        InWindowMenuNode::Submenu { children, .. } => submenu_has_enabled_action(children),
    })
}

pub(super) fn submenu_disabled_reason(app: &UiApp, nodes: &[InWindowMenuNode]) -> Option<&'static str> {
    for node in nodes {
        match node {
            InWindowMenuNode::Action(item) if !item.enabled => {
                return Some(command_disabled_reason_for_app(app, &item.command_id));
            }
            InWindowMenuNode::Action(_) | InWindowMenuNode::SectionHeader(_) | InWindowMenuNode::Separator => {}
            InWindowMenuNode::Submenu { children, .. } => {
                if let Some(reason) = submenu_disabled_reason(app, children) {
                    return Some(reason);
                }
            }
        }
    }
    None
}

pub(super) fn split_variant_disabled_reason(locale: &str, variant: &str) -> Option<&'static str> {
    match variant {
        "data_graph" => Some(tr(locale, "menu.window.split.need_data_graph")),
        "data_results" => Some(tr(locale, "menu.window.split.need_data_results")),
        "two_up" => Some(tr(locale, "menu.window.split.need_two_sheets")),
        _ => None,
    }
}

pub(super) fn is_submenu_variant_selected(app: &UiApp, command_id: &str, variant: &str) -> Option<bool> {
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
        "ui.split.toggle" => {
            let doc = app.document();
            let (cur_primary, cur_secondary) = app.split.resolve_sheets(doc);
            let p_is_data = cur_primary.as_ref().is_some_and(|id| doc.data_sheet(id).is_some());
            let s_is_graph = cur_secondary.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
            let s_is_result = cur_secondary.as_ref().is_some_and(|id| doc.result_sheet(id).is_some());
            let dg_sel = app.split.enabled
                && p_is_data
                && s_is_graph
                && (app.split.ratio - crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO).abs() <= 0.05;
            let dr_sel = app.split.enabled && p_is_data && s_is_result && !dg_sel;
            let two_sel = app.split.enabled && !dg_sel && !dr_sel;
            match variant {
                "toggle" => Some(app.split.enabled),
                "data_graph" => Some(dg_sel),
                "data_results" => Some(dr_sel),
                "two_up" => Some(two_sel),
                _ => None,
            }
        }
        "sheet.setColorTag" => {
            let active_tag = app.document().active_sheet_id.as_ref().and_then(|id| app.document().sheet_color_tag(id)).flatten();
            if variant == "clear" {
                Some(active_tag.is_none())
            } else {
                let target = curvebook_doc::SHEET_COLOR_TAG_PRESETS
                    .iter()
                    .find(|(_, rgba)| format!("#{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b) == variant)
                    .map(|(_, rgba)| *rgba);
                Some(target.is_some() && active_tag == target)
            }
        }
        _ => None,
    }
}

/// Hierarchical node inside [`InWindowMenuSectionParity`] (`R15-GUI-34`, `R36.4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InWindowMenuNode {
    Action(InWindowMenuItemParity),
    SectionHeader(String),
    Separator,
    Submenu { id: String, title: String, children: Vec<Self> },
}

/// Flatten nested [`InWindowMenuNode::Submenu`] branches into inline
/// [`InWindowMenuNode::SectionHeader`] groups so overflowed top-level menus never exceed
/// nesting depth `2` (`I4.3`, `R36.4`).
#[must_use]
pub fn flatten_nodes_for_overflow(nodes: &[InWindowMenuNode]) -> Vec<InWindowMenuNode> {
    fn push_flattened(nodes: &[InWindowMenuNode], out: &mut Vec<InWindowMenuNode>) {
        for node in nodes {
            match node {
                InWindowMenuNode::Action(item) => out.push(InWindowMenuNode::Action(item.clone())),
                InWindowMenuNode::SectionHeader(title) => {
                    while matches!(out.last(), Some(InWindowMenuNode::Separator | InWindowMenuNode::SectionHeader(_))) {
                        out.pop();
                    }
                    out.push(InWindowMenuNode::SectionHeader(title.clone()));
                }
                InWindowMenuNode::Separator => {
                    if !out.is_empty() && !matches!(out.last(), Some(InWindowMenuNode::Separator | InWindowMenuNode::SectionHeader(_))) {
                        out.push(InWindowMenuNode::Separator);
                    }
                }
                InWindowMenuNode::Submenu { title, children, .. } => {
                    while matches!(out.last(), Some(InWindowMenuNode::Separator)) {
                        out.pop();
                    }
                    if !matches!(children.first(), Some(InWindowMenuNode::SectionHeader(_))) {
                        while matches!(out.last(), Some(InWindowMenuNode::SectionHeader(_))) {
                            out.pop();
                        }
                        out.push(InWindowMenuNode::SectionHeader(title.clone()));
                    }
                    push_flattened(children, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    push_flattened(nodes, &mut out);
    while matches!(out.last(), Some(InWindowMenuNode::Separator | InWindowMenuNode::SectionHeader(_))) {
        out.pop();
    }
    out
}

/// Compute the maximum popup nesting depth for a top-level menu's `nodes` (`I4.3`, `R36.4`).
///
/// Normal bar menus open at depth `1` (child submenus open at depth `2`). Overflowed menus inside
/// `menu.bar.overflow` (`⋯`) open at depth `2` with all submenus and variant lists flattened
/// inline under named section headers, keeping max depth `<= 2`.
#[must_use]
pub fn max_menu_nesting_depth(nodes: &[InWindowMenuNode], in_overflow: bool) -> usize {
    fn subtree_extra_depth(nodes: &[InWindowMenuNode]) -> usize {
        let mut max_extra = 0usize;
        for node in nodes {
            match node {
                InWindowMenuNode::Action(item) => {
                    if submenu_variants_for_command(&item.command_id).is_some() || item.command_id == "ui.locale.set" {
                        max_extra = max_extra.max(1);
                    }
                }
                InWindowMenuNode::SectionHeader(_) | InWindowMenuNode::Separator => {}
                InWindowMenuNode::Submenu { children, .. } => {
                    max_extra = max_extra.max(1 + subtree_extra_depth(children));
                }
            }
        }
        max_extra
    }
    if in_overflow {
        // Depth 1 (`⋯`) -> Depth 2 (overflowed section with flattened inline headers/items).
        let flattened = flatten_nodes_for_overflow(nodes);
        if flattened.iter().any(|n| matches!(n, InWindowMenuNode::Submenu { .. })) { 3 } else { 2 }
    } else {
        1 + subtree_extra_depth(nodes)
    }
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
                    label: item.localized_label.into_owned(),
                    shortcut: item.shortcut,
                    summary: item.summary.to_owned(),
                    beginner: item.beginner.to_owned(),
                    enabled: effective_menu_item_enabled(item.command_id, item.enabled),
                };
                flat.push(entry.clone());
                out.push(InWindowMenuNode::Action(entry));
            }
            CuratedMenuNode::Action(_) => {}
            CuratedMenuNode::SectionHeader(title) => out.push(InWindowMenuNode::SectionHeader(title.to_owned())),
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
pub(super) struct MenuBarCacheKey {
    mutation_seq: u64,
    active_sheet_id: Option<curvebook_doc::SheetId>,
    locale: String,
    shortcut_rev: u64,
    has_open_modal: bool,
    has_pending_edit: bool,
    live: TopChromeLiveViews,
    undo_depth: usize,
    redo_depth: usize,
    undo_action_label: Option<String>,
    redo_action_label: Option<String>,
    is_dirty: bool,
    navigator_open: bool,
    inspector_open: bool,
    gallery_open: bool,
    welcome_open: bool,
    launcher_open: bool,
    family_open: bool,
    split_enabled: bool,
    split_ratio_bits: u64,
    split_inspector_pinned: bool,
    split_primary: Option<curvebook_doc::SheetId>,
    split_secondary: Option<curvebook_doc::SheetId>,
    has_copied_graph_style: bool,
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
    info_selected_sheet: Option<curvebook_doc::SheetId>,
    secondary_info_selected_row: Option<usize>,
    secondary_info_selected_sheet: Option<curvebook_doc::SheetId>,
    gallery_selected_len: usize,
}

#[derive(Clone)]
pub(super) struct CachedMenuBarSections {
    pub(super) key: MenuBarCacheKey,
    pub(super) sections: Arc<Vec<InWindowMenuSectionParity>>,
}

impl MenuBarCacheKey {
    pub(super) fn from_app(app: &UiApp, has_pending_edit: bool, live: TopChromeLiveViews) -> Self {
        let doc = app.document();
        let active_id = doc.active_sheet_id.as_ref();
        Self {
            mutation_seq: app.mutation_seq(),
            active_sheet_id: active_id.cloned(),
            locale: app.locale.clone(),
            shortcut_rev: app.shortcuts.revision(),
            has_open_modal: app.has_open_modal(),
            has_pending_edit: has_pending_edit || app.egui_views.has_pending_edit(doc),
            live,
            undo_depth: app.session().undo_depth(),
            redo_depth: app.session().redo_depth(),
            undo_action_label: app.session().undo_action_label().map(str::to_owned),
            redo_action_label: app.session().redo_action_label().map(str::to_owned),
            is_dirty: app.session().is_dirty(),
            navigator_open: app.nav.navigator_open,
            inspector_open: app.nav.inspector_open,
            gallery_open: app.nav.gallery.open,
            welcome_open: app.nav.welcome.open,
            launcher_open: live.launcher_open || app.egui_views.launcher_open,
            family_open: app.family_open,
            split_enabled: app.split.enabled,
            split_ratio_bits: app.split.ratio.to_bits(),
            split_inspector_pinned: app.split.inspector_pinned,
            split_primary: app.split.primary_sheet_id.clone(),
            split_secondary: app.split.secondary_sheet_id.clone(),
            has_copied_graph_style: app.copied_graph_style.is_some(),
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
            info_selected_sheet: app.egui_views.info_view.selected_sheet_id.clone(),
            secondary_info_selected_row: app.egui_views.center_stage.secondary_info_view.selected_row,
            secondary_info_selected_sheet: app.egui_views.center_stage.secondary_info_view.selected_sheet_id.clone(),
            gallery_selected_len: app.nav.selected_gallery_ids().len(),
        }
    }
}

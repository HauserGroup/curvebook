//! Navigator filter chips, tree/row specs, visible-node collection, and keyboard navigation state.

use std::collections::BTreeSet;

use curvebook_doc::{ProjectDocument, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use egui::{Key, Modifiers, Pos2, Rect, Response};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::tr;
use crate::workspace_nav::{NavigatorEntry, NavigatorNestingMode};

use super::{LeadingDockContext, LeadingDockEguiState};

/// Quick kind filter chip in the Navigator filter header (`§4.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NavigatorKindChip {
    #[default]
    All,
    Data,
    Info,
    Results,
    Graphs,
    Layouts,
}

impl NavigatorKindChip {
    /// Ordered list of filter chips displayed in the Navigator header.
    pub const ALL: [Self; 6] = [Self::All, Self::Data, Self::Info, Self::Results, Self::Graphs, Self::Layouts];

    /// Whether entries in `section` pass this filter chip.
    #[must_use]
    pub const fn matches_section(self, section: SheetSection) -> bool {
        match self {
            Self::All => true,
            Self::Data => matches!(section, SheetSection::Data),
            Self::Info => matches!(section, SheetSection::Info),
            Self::Results => matches!(section, SheetSection::Analyses),
            Self::Graphs => matches!(section, SheetSection::Graphs),
            Self::Layouts => matches!(section, SheetSection::Layouts),
        }
    }

    /// Stable inspector widget suffix for this chip.
    #[must_use]
    pub const fn widget_id(self) -> &'static str {
        match self {
            Self::All => "nav.chip.all",
            Self::Data => "nav.chip.data",
            Self::Info => "nav.chip.info",
            Self::Results => "nav.chip.results",
            Self::Graphs => "nav.chip.graphs",
            Self::Layouts => "nav.chip.layouts",
        }
    }

    /// Concise localized or canonical chip label.
    #[must_use]
    pub fn label(self, locale: &str) -> &'static str {
        match self {
            Self::All => tr(locale, "nav.filter_all"),
            Self::Data => tr(locale, "nav.data_tables"),
            Self::Info => tr(locale, "nav.info"),
            Self::Results => tr(locale, "nav.results"),
            Self::Graphs => tr(locale, "nav.graphs"),
            Self::Layouts => tr(locale, "nav.layouts"),
        }
    }
}

/// Active right-click context menu target inside the Navigator tree (`R15-GUI-38`, `R20.12`).
#[derive(Debug, Clone, PartialEq)]
pub struct NavigatorContextMenuState {
    pub sheet_id: SheetId,
    pub selected_ids: Vec<SheetId>,
    pub section: SheetSection,
    pub is_frozen: bool,
    pub origin_source_label: Option<String>,
    pub anchor: Pos2,
}

/// Active cascade-delete confirmation modal target triggered from Navigator context menu (`R15-GUI-38`, `R20.12`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigatorDeleteConfirmState {
    pub sheet_id: SheetId,
    pub sheet_ids: Vec<SheetId>,
    pub selected_targets: Vec<SheetId>,
    pub title: String,
    pub titles: Vec<String>,
    pub dependents: Vec<(SheetId, String)>,
    pub affected_surviving: Vec<(SheetId, String)>,
    pub mutation_seq: u64,
}

/// Focusable node in the Project Navigator tree (folder section header or sheet row).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NavigatorTreeNode {
    Section(SheetSection),
    Sheet(SheetId),
}

/// Edge of the hovered navigator row where a dragged sheet will land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DropEdge {
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DragDropOutcome {
    None,
    ReorderCandidate { section: SheetSection, target_index: usize, edge: DropEdge },
    RetargetCompatible,
    RetargetIncompatible,
}

#[derive(Debug, Default)]
pub(super) struct NavFrameSignals {
    pub(super) any_row_hovered_family: Option<SheetId>,
    pub(super) drop_commit: Option<DropCommitAction>,
}

#[derive(Debug, Clone)]
pub(super) enum DropCommitAction {
    Reorder { sheet_id: SheetId, target_index: usize },
    Retarget { result_id: SheetId, target_data_id: SheetId },
}

#[derive(Clone, Copy)]
pub(super) enum RailIconKind {
    Expand { rtl_mirrored: bool },
    Section(SheetSection),
    FamilyTree,
}

#[derive(Clone, Copy)]
pub(super) struct RailIconButtonSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) icon: RailIconKind,
    pub(super) tooltip: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) selected: bool,
    pub(super) enabled: bool,
}

#[derive(Clone, Copy)]
pub(super) struct NavigatorTreeCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) dock: LeadingDockContext<'a>,
    pub(super) row_w: f32,
    pub(super) query: &'a str,
    pub(super) visible_ids: &'a [SheetId],
}

#[derive(Clone, Copy)]
pub(super) struct FolderHeaderSpec<'a> {
    pub(super) section: SheetSection,
    pub(super) count: usize,
    pub(super) collapsed: bool,
    pub(super) focused: bool,
    pub(super) show_top_divider: bool,
    pub(super) row_w: f32,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
}

#[derive(Clone)]
pub(super) struct NavigatorRowSpec<'a> {
    pub(super) app: &'a UiApp,
    pub(super) dock: LeadingDockContext<'a>,
    pub(super) entry: &'a NavigatorEntry,
    pub(super) parent_node: Option<NavigatorTreeNode>,
    pub(super) section_index: usize,
    pub(super) indent_depth: usize,
    pub(super) is_nested_parent: bool,
    pub(super) nested_collapsed: bool,
    pub(super) show_icon: bool,
    pub(super) row_w: f32,
    pub(super) visible_ids: &'a [SheetId],
}

pub(super) fn clear_inline_rename(state: &mut LeadingDockEguiState) {
    state.renaming_sheet_id = None;
    state.rename_draft.clear();
    state.rename_initial_title.clear();
    state.rename_just_started = false;
}

pub(super) fn sync_navigator_selection(app: &UiApp, state: &mut LeadingDockEguiState, intents: &mut PendingUiIntents) {
    let doc = app.document();
    state.selected_sheet_ids.retain(|id| doc_sheet_title(doc, id).is_some());
    if let Some(renaming_id) = state.renaming_sheet_id.as_ref()
        && doc_sheet_title(doc, renaming_id).is_none()
    {
        clear_inline_rename(state);
    }
    if let Some(anchor) = state.selection_anchor_sheet_id.as_ref()
        && doc_sheet_title(doc, anchor).is_none()
    {
        state.selection_anchor_sheet_id = doc.active_sheet_id.clone();
    }
    if let Some(NavigatorTreeNode::Sheet(focused_id)) = state.focus_cursor.as_ref()
        && doc_sheet_title(doc, focused_id).is_none()
    {
        state.focus_cursor = doc.active_sheet_id.clone().map(NavigatorTreeNode::Sheet);
    }
    if doc.active_sheet_id != state.last_synced_active_sheet_id {
        state.last_synced_active_sheet_id = doc.active_sheet_id.clone();
        state.selected_sheet_ids.clear();
        if let Some(active) = &doc.active_sheet_id {
            state.selected_sheet_ids.insert(active.clone());
            for upstream_id in doc.upstream_dependencies(active) {
                if app.nav.is_nested_parent_collapsed(&upstream_id) {
                    intents.push(UiIntent::SetNavigatorNestedParentCollapsed { sheet_id: upstream_id, collapsed: false });
                }
            }
        }
        state.selection_anchor_sheet_id = doc.active_sheet_id.clone();
        state.focus_cursor = doc.active_sheet_id.clone().map(NavigatorTreeNode::Sheet);
        state.scroll_to_sheet = doc.active_sheet_id.clone();
    } else if state.focus_cursor.is_none()
        && let Some(active) = &doc.active_sheet_id
    {
        state.focus_cursor = Some(NavigatorTreeNode::Sheet(active.clone()));
    }
}

#[derive(Clone, Copy)]
pub(super) struct InlineRenameRowSpec<'a> {
    pub(super) app: &'a UiApp,
    pub(super) entry: &'a NavigatorEntry,
    pub(super) rect: Rect,
    pub(super) enabled: bool,
}

pub(super) struct FamilyHoverPreviewInput<'a> {
    pub(super) hovered_family: Option<SheetId>,
    pub(super) tokens: &'a Tokens,
    pub(super) dock_rect: Rect,
    pub(super) rtl_mirrored: bool,
}

pub(super) fn is_sheet_frozen(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    doc.is_sheet_frozen(sheet_id)
}

pub(super) fn begin_inline_rename(app: &UiApp, state: &mut LeadingDockEguiState, sheet_id: SheetId) {
    if is_sheet_frozen(app.document(), &sheet_id) {
        return;
    }
    let title = doc_sheet_title(app.document(), &sheet_id).unwrap_or(sheet_id.as_str()).to_owned();
    state.renaming_sheet_id = Some(sheet_id);
    state.rename_draft = title.clone();
    state.rename_initial_title = title;
    state.rename_just_started = true;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VisibleNavNode {
    pub(super) node: NavigatorTreeNode,
    pub(super) parent: Option<NavigatorTreeNode>,
    pub(super) can_collapse: bool,
    pub(super) collapsed: bool,
    pub(super) first_child: Option<NavigatorTreeNode>,
    pub(super) is_two_line: bool,
}

pub(super) fn collect_visible_nav_nodes(ctx: Option<&egui::Context>, app: &UiApp, state: &LeadingDockEguiState) -> Vec<VisibleNavNode> {
    let q = state.search_draft.trim().to_lowercase();
    let mut nodes = Vec::new();
    if app.nav.nesting_mode == NavigatorNestingMode::NestedResultsUnderData {
        let doc = app.document();
        let adj_arc = ctx.map(|c| super::tree_rows::cached_nested_nav_adjacency(c, app));
        let adj_owned = if adj_arc.is_none() { Some(super::tree_rows::CachedNestedNavAdjacency::build(app)) } else { None };
        let Some(adj) = adj_arc.as_deref().or(adj_owned.as_ref()) else {
            return nodes;
        };
        let mut placed = BTreeSet::new();
        if state.kind_chip.matches_section(SheetSection::Data) || state.kind_chip == NavigatorKindChip::All {
            for (ds_idx, ds) in doc.data_sheets.iter().enumerate() {
                let Some((df_idx, de_idx)) = adj.data_entry_pos.get(ds_idx).copied().flatten() else {
                    continue;
                };
                let Some(data_entry) = app.nav.folders.get(df_idx).and_then(|f| f.entries.get(de_idx)) else {
                    continue;
                };
                let matching_children: Vec<&NavigatorEntry> = adj
                    .children_by_data
                    .get(ds_idx)
                    .into_iter()
                    .flatten()
                    .filter_map(|&(f_idx, e_idx, _depth)| app.nav.folders.get(f_idx).and_then(|f| f.entries.get(e_idx)))
                    .filter(|e| state.kind_chip.matches_section(e.section) && entry_matches_query(e, &q))
                    .collect();
                let parent_matches = state.kind_chip.matches_section(SheetSection::Data) && entry_matches_query(data_entry, &q);
                if !parent_matches && matching_children.is_empty() {
                    continue;
                }
                placed.insert(ds.id.clone());
                let has_children = !matching_children.is_empty();
                let collapsed = app.nav.is_nested_parent_collapsed(&ds.id);
                let first_child = matching_children.first().map(|c| NavigatorTreeNode::Sheet(c.sheet_id.clone()));
                nodes.push(VisibleNavNode {
                    node: NavigatorTreeNode::Sheet(ds.id.clone()),
                    parent: None,
                    can_collapse: has_children,
                    collapsed,
                    first_child,
                    is_two_line: data_entry.has_duplicate_title && data_entry.subtitle.is_some(),
                });
                for child in &matching_children {
                    placed.insert(child.sheet_id.clone());
                }
                if !collapsed {
                    for child in matching_children {
                        nodes.push(VisibleNavNode {
                            node: NavigatorTreeNode::Sheet(child.sheet_id.clone()),
                            parent: Some(NavigatorTreeNode::Sheet(ds.id.clone())),
                            can_collapse: false,
                            collapsed: false,
                            first_child: None,
                            is_two_line: child.has_duplicate_title && child.subtitle.is_some(),
                        });
                    }
                }
            }
        }
        for folder in &app.nav.folders {
            if !state.kind_chip.matches_section(folder.section) {
                continue;
            }
            for entry in &folder.entries {
                if !placed.contains(&entry.sheet_id) && entry_matches_query(entry, &q) {
                    nodes.push(VisibleNavNode {
                        node: NavigatorTreeNode::Sheet(entry.sheet_id.clone()),
                        parent: None,
                        can_collapse: false,
                        collapsed: false,
                        first_child: None,
                        is_two_line: entry.has_duplicate_title && entry.subtitle.is_some(),
                    });
                }
            }
        }
        return nodes;
    }
    for folder in &app.nav.folders {
        if !state.kind_chip.matches_section(folder.section) {
            continue;
        }
        let filtered: Vec<&NavigatorEntry> = folder.entries.iter().filter(|e| entry_matches_query(e, &q)).collect();
        let collapsed = app.nav.is_section_collapsed(folder.section);
        let first_child = filtered.first().map(|e| NavigatorTreeNode::Sheet(e.sheet_id.clone()));
        nodes.push(VisibleNavNode {
            node: NavigatorTreeNode::Section(folder.section),
            parent: None,
            can_collapse: true,
            collapsed,
            first_child,
            is_two_line: false,
        });
        if !collapsed {
            for entry in filtered {
                nodes.push(VisibleNavNode {
                    node: NavigatorTreeNode::Sheet(entry.sheet_id.clone()),
                    parent: Some(NavigatorTreeNode::Section(folder.section)),
                    can_collapse: false,
                    collapsed: false,
                    first_child: None,
                    is_two_line: entry.has_duplicate_title && entry.subtitle.is_some(),
                });
            }
        }
    }
    nodes
}

/// Collect sheet IDs in the exact visible top-to-bottom navigator order (respecting
/// `SeparateFolders` vs `NestedResultsUnderData`, collapsed folders/parents, kind chip, and search).
#[must_use]
pub fn collect_visible_sheet_ids(app: &UiApp, state: &LeadingDockEguiState) -> Vec<SheetId> {
    collect_visible_nav_nodes(None, app, state)
        .into_iter()
        .filter_map(|n| match n.node {
            NavigatorTreeNode::Sheet(id) => Some(id),
            NavigatorTreeNode::Section(_) => None,
        })
        .collect()
}

pub(super) fn lock_nav_tree_arrows(ui: &egui::Ui, id: egui::Id) {
    ui.ctx().memory_mut(|m| {
        m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() });
    });
}

pub(super) fn sync_nav_row_keyboard_focus(
    ui: &egui::Ui,
    resp: &Response,
    sheet_id: &SheetId,
    parent_node: Option<&NavigatorTreeNode>,
    enabled: bool,
    state: &mut LeadingDockEguiState,
) {
    if enabled
        && state.keyboard_focus_sync_pending
        && state.focus_cursor.as_ref().is_some_and(|c| matches!(c, NavigatorTreeNode::Sheet(id) if id == sheet_id))
        && (state.focus_cursor_parent.is_none() || state.focus_cursor_parent.as_ref() == parent_node)
    {
        state.keyboard_focus_sync_pending = false;
        focus_nav_tree_item(ui, resp, state);
    } else if resp.has_focus() {
        lock_nav_tree_arrows(ui, resp.id);
        state.last_focused_tree_item_id = Some(resp.id);
    }
}

pub(super) fn focus_nav_tree_item(ui: &egui::Ui, resp: &Response, state: &mut LeadingDockEguiState) {
    resp.request_focus();
    lock_nav_tree_arrows(ui, resp.id);
    state.last_focused_tree_item_id = Some(resp.id);
    ui.ctx().request_repaint();
}

pub(super) fn move_navigator_cursor(
    ui: &egui::Ui,
    target: NavigatorTreeNode,
    parent: Option<NavigatorTreeNode>,
    state: &mut LeadingDockEguiState,
    intents: &mut PendingUiIntents,
) {
    state.focus_cursor = Some(target.clone());
    state.focus_cursor_parent = parent;
    state.keyboard_focus_sync_pending = true;
    ui.ctx().request_repaint();
    match target {
        NavigatorTreeNode::Sheet(id) => {
            state.scroll_to_sheet = Some(id.clone());
            intents.push_engine("sheet.select", json!({ "sheet_id": id.as_str(), "mode": "navigator" }));
        }
        NavigatorTreeNode::Section(section) => {
            state.scroll_to_section = Some(section);
        }
    }
}

pub(super) fn handle_navigator_keyboard(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    visible_nodes: &[VisibleNavNode],
    intents: &mut PendingUiIntents,
) {
    let tree_item_has_egui_focus = state.last_focused_tree_item_id.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
    let blocked_by_text_input = ui.ctx().egui_wants_keyboard_input() && !tree_item_has_egui_focus;
    if !ctx_in.enabled || blocked_by_text_input || !(ctx_in.focused || tree_item_has_egui_focus) || visible_nodes.is_empty() {
        return;
    }
    let down = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::ArrowDown);
    let up = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::ArrowUp);
    let right = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::ArrowRight);
    let left = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::ArrowLeft);
    if !down && !up && !right && !left {
        return;
    }
    let cur_idx = state
        .focus_cursor
        .as_ref()
        .and_then(|cursor| {
            visible_nodes
                .iter()
                .position(|n| &n.node == cursor && n.parent == state.focus_cursor_parent)
                .or_else(|| visible_nodes.iter().position(|n| &n.node == cursor))
        })
        .or_else(|| {
            app.document()
                .active_sheet_id
                .as_ref()
                .and_then(|aid| visible_nodes.iter().position(|n| matches!(&n.node, NavigatorTreeNode::Sheet(id) if id == aid)))
        });

    if down || up {
        let next_idx = match (cur_idx, down) {
            (Some(i), true) => (i + 1) % visible_nodes.len(),
            (Some(i), false) => {
                if i == 0 {
                    visible_nodes.len() - 1
                } else {
                    i - 1
                }
            }
            (None, true) => 0,
            (None, false) => visible_nodes.len() - 1,
        };
        if let Some(target) = visible_nodes.get(next_idx) {
            move_navigator_cursor(ui, target.node.clone(), target.parent.clone(), state, intents);
        }
        return;
    }

    let Some(cur) = cur_idx.and_then(|i| visible_nodes.get(i)) else {
        return;
    };

    if right {
        if cur.can_collapse && cur.collapsed {
            state.focus_cursor = Some(cur.node.clone());
            state.focus_cursor_parent = cur.parent.clone();
            state.keyboard_focus_sync_pending = true;
            ui.ctx().request_repaint();
            match &cur.node {
                NavigatorTreeNode::Section(section) => {
                    intents.push(UiIntent::SetNavigatorSectionCollapsed { section: *section, collapsed: false });
                }
                NavigatorTreeNode::Sheet(id) => {
                    intents.push(UiIntent::SetNavigatorNestedParentCollapsed { sheet_id: id.clone(), collapsed: false });
                }
            }
        } else if cur.can_collapse
            && let Some(child) = cur.first_child.clone()
        {
            move_navigator_cursor(ui, child, Some(cur.node.clone()), state, intents);
        }
    } else if left {
        if cur.can_collapse && !cur.collapsed {
            state.focus_cursor = Some(cur.node.clone());
            state.focus_cursor_parent = cur.parent.clone();
            state.keyboard_focus_sync_pending = true;
            ui.ctx().request_repaint();
            match &cur.node {
                NavigatorTreeNode::Section(section) => {
                    intents.push(UiIntent::SetNavigatorSectionCollapsed { section: *section, collapsed: true });
                }
                NavigatorTreeNode::Sheet(id) => {
                    intents.push(UiIntent::SetNavigatorNestedParentCollapsed { sheet_id: id.clone(), collapsed: true });
                }
            }
        } else if let Some(parent) = cur.parent.clone() {
            let grand_parent = visible_nodes.iter().find(|n| n.node == parent).and_then(|n| n.parent.clone());
            move_navigator_cursor(ui, parent, grand_parent, state, intents);
        }
    }
}

pub(super) fn entry_matches_query(entry: &NavigatorEntry, query_lower: &str) -> bool {
    query_lower.is_empty()
        || entry.title.to_lowercase().contains(query_lower)
        || entry.sheet_id.as_str().to_lowercase().contains(query_lower)
        || entry.archetype_label.as_deref().is_some_and(|lbl| lbl.to_lowercase().contains(query_lower))
        || entry.subtitle.as_deref().is_some_and(|sub| sub.to_lowercase().contains(query_lower))
}

pub(super) const fn section_label_key(section: SheetSection) -> &'static str {
    match section {
        SheetSection::Data => "nav.data_tables",
        SheetSection::Info => "nav.info",
        SheetSection::Analyses => "nav.results",
        SheetSection::Graphs => "nav.graphs",
        SheetSection::Layouts => "nav.layouts",
    }
}

pub(super) const fn section_header_widget_id(section: SheetSection) -> &'static str {
    match section {
        SheetSection::Data => "nav.section.data",
        SheetSection::Info => "nav.section.info",
        SheetSection::Analyses => "nav.section.results",
        SheetSection::Graphs => "nav.section.graphs",
        SheetSection::Layouts => "nav.section.layouts",
    }
}

/// Estimate the natural content height of the upper Project Navigator pane so the Leading Dock
/// split can automatically hand unused vertical whitespace to `Family` without per-frame document scans.
#[must_use]
pub(super) fn estimate_navigator_needed_height(app: &UiApp, state: &LeadingDockEguiState, visible_nodes: &[VisibleNavNode], tokens: &Tokens) -> f32 {
    let m = tokens.metrics;
    let chrome_h = m.panel_header_h + m.space_xs * 2.0 + m.min_hit_target_pt + m.space_xxs;
    let row_gap = m.space_xxs;
    let folder_h = m.min_hit_target_pt + m.space_xxs;
    let single_row_h = m.min_hit_target_pt + m.space_xxs;
    let two_line_row_h = single_row_h + m.space_lg;
    let q = state.search_draft.trim().to_lowercase();

    if app.nav.nesting_mode == NavigatorNestingMode::NestedResultsUnderData {
        let mut content_h = 0.0_f32;
        let mut count = 0usize;
        for node in visible_nodes {
            if matches!(node.node, NavigatorTreeNode::Sheet(_)) {
                content_h += if node.is_two_line { two_line_row_h } else { single_row_h };
                count += 1;
            }
        }
        if count > 1 {
            content_h += (count - 1) as f32 * row_gap;
        }
        return (chrome_h + content_h).ceil();
    }

    let mut content_h = 0.0_f32;
    let mut item_count = 0usize;
    let mut seen_folder = false;
    for folder in &app.nav.folders {
        if !state.kind_chip.matches_section(folder.section) {
            continue;
        }
        if seen_folder {
            content_h += m.space_md;
            item_count += 1;
        }
        seen_folder = true;
        content_h += folder_h;
        item_count += 1;
        if !app.nav.is_section_collapsed(folder.section) {
            for entry in &folder.entries {
                if entry_matches_query(entry, &q) {
                    content_h += if entry.has_duplicate_title && entry.subtitle.is_some() { two_line_row_h } else { single_row_h };
                    item_count += 1;
                }
            }
        }
    }
    if item_count > 1 {
        content_h += (item_count - 1) as f32 * row_gap;
    }
    (chrome_h + content_h).ceil()
}

/// Solve the vertical height allocated to the expanded `Family` sub-pane.
///
/// Honors explicit `family_focused_expanded` (~70% height) and user-dragged `family_split_user_pinned`
/// ratios; otherwise applies a content-aware auto-split that stays comfortable (`~72 pt`) on standalone
/// single-sheet projects, fits both panes cleanly when their natural heights fit within `inner_h`, and
/// settles to a balanced `~55 / 45` split (`42%..=48%` for `Family`) when both panes overflow.
#[must_use]
pub(super) fn solve_family_pane_height(
    inner_h: f32,
    splitter_h: f32,
    nav_needed_h: f32,
    family_needed_h: f32,
    family_node_count: usize,
    state: &LeadingDockEguiState,
) -> f32 {
    let avail = (inner_h - splitter_h).max(60.0);
    let min_nav_h = 140.0_f32.min(avail * 0.5).max(60.0);
    let compact_min_h = 72.0_f32;
    let min_family_h = if family_node_count <= 1 { compact_min_h } else { 104.0_f32 };
    let max_family_h = (avail - min_nav_h).max(min_family_h);

    if state.family_focused_expanded {
        let target = inner_h * 0.70;
        return target.clamp_or_lo(min_family_h, max_family_h);
    }
    if state.family_split_user_pinned {
        let pinned = inner_h * (1.0 - state.nav_split_fraction.clamp_or_lo(0.30, 0.85));
        return pinned.clamp_or_lo(min_family_h, (avail - 116.0).max(min_family_h));
    }

    if family_node_count <= 1 {
        return family_needed_h.clamp_or_lo(compact_min_h, max_family_h);
    }
    if nav_needed_h + family_needed_h <= avail {
        return family_needed_h.clamp_or_lo(min_family_h, max_family_h);
    }
    if nav_needed_h < avail - (inner_h * 0.48) {
        let nav_h = nav_needed_h.max(min_nav_h);
        return family_needed_h.min(avail - nav_h).clamp_or_lo(min_family_h, max_family_h);
    }
    if family_needed_h <= inner_h * 0.42 {
        return family_needed_h.clamp_or_lo(min_family_h, max_family_h);
    }
    let balanced = family_needed_h.min(inner_h * 0.48).max(inner_h * 0.42);
    balanced.clamp_or_lo(min_family_h, max_family_h)
}

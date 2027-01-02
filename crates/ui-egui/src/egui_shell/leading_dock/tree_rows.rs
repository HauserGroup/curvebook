//! Navigator folder/nested tree rendering, row painting, inline rename row, badges, and compact chips.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use curvebook_doc::{LayoutItem, ProjectDocument, SheetId, SheetSection, TableKind};
use egui::{Align, Color32, CornerRadius, FontId, Id, Key, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{
    ICON_BADGE_PT, ICON_TEXT_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, graph_sheet_icon, paint_icon_at, paint_icon_with_palette,
    sheet_section_icon,
};
use crate::egui_shell::ui_kit::{TooltipSpec, show_domain_tooltip, show_tooltip_for_control};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::{ActiveWorkspacePane, NavigatorEntry, NavigatorNestingMode};

use super::LeadingDockEguiState;
use super::drag_drop::{
    NavRowDragPaintCtx, NavRowInteractionCtx, handle_navigator_row_interaction, ordered_selected_subset, paint_navigator_row_drag_drop,
};
use super::family_keyboard::consume_shift_f10;
use super::family_pane::build_sheet_hover_summary;
use super::section_headers::{draw_disclosure_triangle, render_folder_header};
use super::state::{
    FamilyFocusTarget, FolderHeaderSpec, InlineRenameRowSpec, NavFrameSignals, NavigatorContextMenuState, NavigatorKindChip, NavigatorRowSpec,
    NavigatorTreeCtx, NavigatorTreeNode, entry_matches_query, focus_nav_tree_item, section_sheet_move_target, sync_nav_row_keyboard_focus,
};

pub(super) fn render_folder_navigator_tree(
    ui: &mut egui::Ui,
    tree: NavigatorTreeCtx<'_>,
    state: &mut LeadingDockEguiState,
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let NavigatorTreeCtx { app, dock: ctx_in, row_w, query, visible_ids } = tree;
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = &app.locale;
    let mut rendered_any = false;

    for folder in &app.nav.folders {
        if !state.kind_chip.matches_section(folder.section) {
            continue;
        }
        let filtered: Vec<(usize, &NavigatorEntry)> = folder.entries.iter().enumerate().filter(|(_, e)| entry_matches_query(e, query)).collect();
        let show_top_divider = rendered_any;
        rendered_any = true;
        let collapsed = app.nav.is_section_collapsed(folder.section);
        let focused = ctx_in.focused && state.focus_cursor == Some(NavigatorTreeNode::Section(folder.section));
        render_folder_header(
            ui,
            app,
            FolderHeaderSpec { section: folder.section, count: filtered.len(), collapsed, focused, show_top_divider, row_w, tokens, enabled },
            state,
            meta,
            intents,
        );
        if !collapsed {
            let mixed_context = !query.is_empty();
            for (section_idx, entry) in filtered {
                render_navigator_row(
                    ui,
                    NavigatorRowSpec {
                        app,
                        dock: ctx_in,
                        entry,
                        parent_node: Some(NavigatorTreeNode::Section(folder.section)),
                        section_index: section_idx,
                        indent_depth: 1,
                        is_nested_parent: false,
                        nested_collapsed: false,
                        show_icon: should_show_nav_row_icon(entry.section, mixed_context),
                        row_w,
                        visible_ids,
                    },
                    state,
                    signals,
                    meta,
                    intents,
                );
            }
        }
    }

    if !rendered_any
        || (!query.is_empty()
            && app
                .nav
                .folders
                .iter()
                .filter(|f| state.kind_chip.matches_section(f.section))
                .all(|f| !f.entries.iter().any(|e| entry_matches_query(e, query))))
    {
        ui.label(egui::RichText::new(tr(locale, "nav.no_matches")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
    }
}

#[derive(Debug, Clone)]
pub(super) struct CachedNestedNavAdjacency {
    mutation_seq: u64,
    doc_counts: [usize; 5],
    nav_folder_count: usize,
    nav_entry_count: usize,
    search_query: String,
    nesting_mode: NavigatorNestingMode,
    first_data_id: Option<SheetId>,
    last_data_id: Option<SheetId>,
    first_result_id: Option<SheetId>,
    first_graph_id: Option<SheetId>,
    first_layout_id: Option<SheetId>,
    pub(super) data_entry_pos: Vec<Option<(usize, usize)>>,
    pub(super) children_by_data: Vec<Vec<(usize, usize, usize)>>,
}

impl CachedNestedNavAdjacency {
    fn doc_counts(doc: &ProjectDocument) -> [usize; 5] {
        [doc.data_sheets.len(), doc.info_sheets.len(), doc.result_sheets.len(), doc.graph_sheets.len(), doc.layout_sheets.len()]
    }

    fn nav_entry_count(app: &UiApp) -> usize {
        app.nav.folders.iter().map(|f| f.entries.len()).sum()
    }

    fn matches(&self, app: &UiApp) -> bool {
        let doc = app.document();
        self.mutation_seq == app.mutation_seq()
            && self.doc_counts == Self::doc_counts(doc)
            && self.nav_folder_count == app.nav.folders.len()
            && self.nav_entry_count == Self::nav_entry_count(app)
            && self.search_query == app.nav.search_query
            && self.nesting_mode == app.nav.nesting_mode
            && self.first_data_id.as_ref() == doc.data_sheets.first().map(|s| &s.id)
            && self.last_data_id.as_ref() == doc.data_sheets.last().map(|s| &s.id)
            && self.first_result_id.as_ref() == doc.result_sheets.first().map(|s| &s.id)
            && self.first_graph_id.as_ref() == doc.graph_sheets.first().map(|s| &s.id)
            && self.first_layout_id.as_ref() == doc.layout_sheets.first().map(|s| &s.id)
    }

    pub(super) fn build(app: &UiApp) -> Self {
        let doc = app.document();
        let data_count = doc.data_sheets.len();
        let nav_entry_count = Self::nav_entry_count(app);

        let mut entry_index_by_id: HashMap<&SheetId, (usize, usize)> = HashMap::with_capacity(nav_entry_count);
        for (folder_idx, folder) in app.nav.folders.iter().enumerate() {
            for (entry_idx, entry) in folder.entries.iter().enumerate() {
                entry_index_by_id.insert(&entry.sheet_id, (folder_idx, entry_idx));
            }
        }

        let mut data_index_by_id: HashMap<&SheetId, usize> = HashMap::with_capacity(data_count);
        let mut data_entry_pos: Vec<Option<(usize, usize)>> = Vec::with_capacity(data_count);
        for (idx, ds) in doc.data_sheets.iter().enumerate() {
            data_index_by_id.insert(&ds.id, idx);
            data_entry_pos.push(entry_index_by_id.get(&ds.id).copied());
        }

        let mut children_by_data: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); data_count];
        let mut seen_epoch: Vec<u32> = vec![0; data_count];
        let mut epoch: u32 = 0;

        for info in &doc.info_sheets {
            let Some(&(f_idx, e_idx)) = entry_index_by_id.get(&info.id) else {
                continue;
            };
            let cur_ep = advance_seen_epoch(&mut seen_epoch, &mut epoch);
            for linked_id in &info.linked_data_sheets {
                if let Some(&owner) = data_index_by_id.get(linked_id)
                    && mark_owner_seen(&mut seen_epoch, owner, cur_ep)
                    && let Some(bucket) = children_by_data.get_mut(owner)
                {
                    bucket.push((f_idx, e_idx, 1));
                }
            }
        }

        // `CB-630`: Resolve chained `ResultSheet` owners via cycle-safe DFS so reordering a
        // derived result ahead of its source result still attaches it to its owning data table.
        let result_source_by_id: HashMap<&SheetId, Option<&SheetId>> =
            doc.result_sheets.iter().map(|res| (&res.id, res.analysis.source_sheet_id.as_ref())).collect();
        let mut resolved_owner_memo: HashMap<&SheetId, Option<usize>> = HashMap::with_capacity(doc.result_sheets.len());
        let mut result_owner: HashMap<&SheetId, usize> = HashMap::with_capacity(doc.result_sheets.len());
        for res in &doc.result_sheets {
            let mut visiting: HashSet<&SheetId> = HashSet::new();
            if let Some(owner) = resolve_result_data_owner(&res.id, &data_index_by_id, &result_source_by_id, &mut resolved_owner_memo, &mut visiting)
            {
                result_owner.insert(&res.id, owner);
                if let Some(&(f_idx, e_idx)) = entry_index_by_id.get(&res.id)
                    && let Some(bucket) = children_by_data.get_mut(owner)
                {
                    bucket.push((f_idx, e_idx, 1));
                }
            }
        }

        let mut graph_owners: HashMap<&SheetId, Vec<usize>> = HashMap::with_capacity(doc.graph_sheets.len());
        for graph in &doc.graph_sheets {
            let cur_ep = advance_seen_epoch(&mut seen_epoch, &mut epoch);
            let entry_pos = entry_index_by_id.get(&graph.id).copied();
            let mut owners: Vec<usize> = Vec::new();
            for series in &graph.spec.series {
                if let Some(&owner) = data_index_by_id.get(&series.source_sheet_id).or_else(|| result_owner.get(&series.source_sheet_id))
                    && mark_owner_seen(&mut seen_epoch, owner, cur_ep)
                {
                    owners.push(owner);
                    if let Some((f_idx, e_idx)) = entry_pos
                        && let Some(bucket) = children_by_data.get_mut(owner)
                    {
                        bucket.push((f_idx, e_idx, 1));
                    }
                }
            }
            if !owners.is_empty() {
                graph_owners.insert(&graph.id, owners);
            }
        }

        for layout in &doc.layout_sheets {
            let Some(&(f_idx, e_idx)) = entry_index_by_id.get(&layout.id) else {
                continue;
            };
            let cur_ep = advance_seen_epoch(&mut seen_epoch, &mut epoch);
            for item in &layout.spec.items {
                match item {
                    LayoutItem::LiveGraph { graph_sheet_id, .. } => {
                        if let Some(owners) = graph_owners.get(graph_sheet_id) {
                            for &owner in owners {
                                if mark_owner_seen(&mut seen_epoch, owner, cur_ep)
                                    && let Some(bucket) = children_by_data.get_mut(owner)
                                {
                                    bucket.push((f_idx, e_idx, 2));
                                }
                            }
                        }
                    }
                    LayoutItem::LiveTable { source_sheet_id, .. } => {
                        if let Some(&owner) = data_index_by_id.get(source_sheet_id).or_else(|| result_owner.get(source_sheet_id))
                            && mark_owner_seen(&mut seen_epoch, owner, cur_ep)
                            && let Some(bucket) = children_by_data.get_mut(owner)
                        {
                            bucket.push((f_idx, e_idx, 2));
                        }
                    }
                    LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
                }
            }
        }

        Self {
            mutation_seq: app.mutation_seq(),
            doc_counts: Self::doc_counts(doc),
            nav_folder_count: app.nav.folders.len(),
            nav_entry_count,
            search_query: app.nav.search_query.clone(),
            nesting_mode: app.nav.nesting_mode,
            first_data_id: doc.data_sheets.first().map(|s| s.id.clone()),
            last_data_id: doc.data_sheets.last().map(|s| s.id.clone()),
            first_result_id: doc.result_sheets.first().map(|s| s.id.clone()),
            first_graph_id: doc.graph_sheets.first().map(|s| s.id.clone()),
            first_layout_id: doc.layout_sheets.first().map(|s| s.id.clone()),
            data_entry_pos,
            children_by_data,
        }
    }
}

pub(super) fn resolve_result_data_owner<'a>(
    res_id: &'a SheetId,
    data_index_by_id: &HashMap<&'a SheetId, usize>,
    result_source_by_id: &HashMap<&'a SheetId, Option<&'a SheetId>>,
    memo: &mut HashMap<&'a SheetId, Option<usize>>,
    visiting: &mut HashSet<&'a SheetId>,
) -> Option<usize> {
    if let Some(&cached) = memo.get(res_id) {
        return cached;
    }
    if !visiting.insert(res_id) {
        return None;
    }
    let owner = result_source_by_id.get(res_id).and_then(|opt| *opt).and_then(|src| {
        if let Some(&data_idx) = data_index_by_id.get(src) {
            Some(data_idx)
        } else {
            resolve_result_data_owner(src, data_index_by_id, result_source_by_id, memo, visiting)
        }
    });
    visiting.remove(res_id);
    memo.insert(res_id, owner);
    owner
}

fn advance_seen_epoch(seen_epoch: &mut [u32], epoch: &mut u32) -> u32 {
    *epoch = epoch.wrapping_add(1);
    if *epoch == 0 {
        seen_epoch.fill(0);
        *epoch = 1;
    }
    *epoch
}

fn mark_owner_seen(seen_epoch: &mut [u32], owner: usize, cur_ep: u32) -> bool {
    let Some(slot) = seen_epoch.get_mut(owner) else {
        return false;
    };
    if *slot == cur_ep {
        return false;
    }
    *slot = cur_ep;
    true
}

pub(super) fn cached_nested_nav_adjacency(ctx: &egui::Context, app: &UiApp) -> Arc<CachedNestedNavAdjacency> {
    let cache_id = Id::unique("curvebook_nested_nav_adjacency_cache");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Arc<CachedNestedNavAdjacency>>(cache_id))
        && cached.matches(app)
    {
        return cached;
    }
    let built = Arc::new(CachedNestedNavAdjacency::build(app));
    ctx.data_mut(|d| d.insert_temp(cache_id, Arc::clone(&built)));
    built
}

pub(super) fn render_nested_navigator_tree(
    ui: &mut egui::Ui,
    tree: NavigatorTreeCtx<'_>,
    state: &mut LeadingDockEguiState,
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let NavigatorTreeCtx { app, dock: ctx_in, row_w, query, visible_ids } = tree;
    let doc = app.document();
    let adjacency = cached_nested_nav_adjacency(ui.ctx(), app);

    let mut placed: HashSet<&SheetId> = HashSet::new();
    let mut any = false;

    if state.kind_chip.matches_section(SheetSection::Data) || state.kind_chip == NavigatorKindChip::All {
        for (data_idx, ds) in doc.data_sheets.iter().enumerate() {
            let Some((f_idx, e_idx)) = adjacency.data_entry_pos.get(data_idx).copied().flatten() else {
                continue;
            };
            let Some(data_entry) = app.nav.folders.get(f_idx).and_then(|f| f.entries.get(e_idx)).filter(|e| e.sheet_id == ds.id) else {
                continue;
            };
            let child_refs = adjacency.children_by_data.get(data_idx).map_or(&[][..], Vec::as_slice);
            let matching_children: Vec<(usize, &NavigatorEntry, usize)> = child_refs
                .iter()
                .filter_map(|&(cf_idx, ce_idx, depth)| {
                    let entry = app.nav.folders.get(cf_idx).and_then(|f| f.entries.get(ce_idx))?;
                    (state.kind_chip.matches_section(entry.section) && entry_matches_query(entry, query)).then_some((ce_idx, entry, depth))
                })
                .collect();
            let parent_matches = state.kind_chip.matches_section(SheetSection::Data) && entry_matches_query(data_entry, query);
            if !parent_matches && matching_children.is_empty() {
                continue;
            }
            any = true;
            placed.insert(&data_entry.sheet_id);
            let has_children = !matching_children.is_empty();
            let collapsed = app.nav.is_nested_parent_collapsed(&ds.id);
            render_navigator_row(
                ui,
                NavigatorRowSpec {
                    app,
                    dock: ctx_in,
                    entry: data_entry,
                    parent_node: None,
                    section_index: data_idx,
                    indent_depth: 0,
                    is_nested_parent: has_children,
                    nested_collapsed: collapsed,
                    show_icon: true,
                    row_w,
                    visible_ids,
                },
                state,
                signals,
                meta,
                intents,
            );
            for &(_, child, _) in &matching_children {
                placed.insert(&child.sheet_id);
            }
            if !collapsed {
                for (s_idx, child, depth) in matching_children {
                    render_navigator_row(
                        ui,
                        NavigatorRowSpec {
                            app,
                            dock: ctx_in,
                            entry: child,
                            parent_node: Some(NavigatorTreeNode::Sheet(ds.id.clone())),
                            section_index: s_idx,
                            indent_depth: depth,
                            is_nested_parent: false,
                            nested_collapsed: false,
                            show_icon: true,
                            row_w,
                            visible_ids,
                        },
                        state,
                        signals,
                        meta,
                        intents,
                    );
                }
            }
        }
    }

    // Show any remaining sheets (unattached or filtered outside Data parents)
    for folder in &app.nav.folders {
        if !state.kind_chip.matches_section(folder.section) {
            continue;
        }
        let leftovers: Vec<(usize, &NavigatorEntry)> =
            folder.entries.iter().enumerate().filter(|(_, e)| !placed.contains(&e.sheet_id) && entry_matches_query(e, query)).collect();
        if !leftovers.is_empty() || folder.section == SheetSection::Data {
            for (idx, entry) in leftovers {
                any = true;
                render_navigator_row(
                    ui,
                    NavigatorRowSpec {
                        app,
                        dock: ctx_in,
                        entry,
                        parent_node: None,
                        section_index: idx,
                        indent_depth: 0,
                        is_nested_parent: false,
                        nested_collapsed: false,
                        show_icon: true,
                        row_w,
                        visible_ids,
                    },
                    state,
                    signals,
                    meta,
                    intents,
                );
            }
        }
    }

    if !any && !query.is_empty() {
        ui.label(egui::RichText::new(tr(&app.locale, "nav.no_matches")).size(ctx_in.tokens.metrics.font_ui_small_pt).color(ctx_in.tokens.text_muted));
    }
}

pub(super) fn allocate_visible_slot(ui: &mut egui::Ui, size: Vec2, sense: Sense) -> Option<(Rect, Response)> {
    let predicted = Rect::from_min_size(ui.cursor().min, size);
    let visible = predicted.intersect(ui.clip_rect());
    if visible.height() < 4.0 || visible.width() < 4.0 {
        ui.allocate_space(size);
        return None;
    }
    Some(ui.allocate_exact_size(size, sense))
}

/// Visual ink tone for Navigator and Family sheet-type icons (`#2.2`, `#2.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NavIconTone {
    /// Resting row on backdrop (`ToolbarIconInk::Neutral`).
    Neutral,
    /// Quiet current-focus row inside `Family` on backdrop (`text_strong`, no `active_bg`).
    CurrentFocus,
    /// Primary selected row painted over `active_bg` (`selected_accent_text()`, `>= 4.5:1` / `>= 7:1`).
    SelectedOnAccent,
}

/// Whether a Navigator child row should paint a leading sheet-type icon (`#2.5`, `#4.3`, `V8.6`).
///
/// Single-type folders (`Data Tables`, `Info`, `Results`, `Layouts`) omit redundant repeated
/// category icons on child rows, while `Graphs` keeps per-plot icons and mixed-type views
/// (`Family`, active search results, Nested Pipeline mode) retain type icons.
#[must_use]
pub(super) const fn should_show_nav_row_icon(section: SheetSection, mixed_context: bool) -> bool {
    mixed_context || matches!(section, SheetSection::Graphs)
}

/// Map a data-table [`TableKind`] to its Navigator/Family icon (`R10.65`), matching the
/// Welcome Hub gallery (`welcome_hub/gallery/mod.rs`).
#[must_use]
pub const fn data_sheet_table_kind_icon(kind: TableKind) -> IconId {
    match kind {
        TableKind::Xy => IconId::ScatterCurve,
        TableKind::Column | TableKind::Grouped => IconId::BarChart,
        TableKind::Survival => IconId::SurvivalSteps,
        TableKind::PartsOfWhole => IconId::ChartDonut,
        TableKind::Contingency | TableKind::MultipleVariables | TableKind::Nested => IconId::Table,
    }
}

/// Resolve the Navigator/Family icon for a sheet row (`Graphs` use per-plot icons, `Data` uses
/// per-[`TableKind`] icons in mixed-type views, other sections use their section icon).
#[must_use]
pub(super) fn nav_sheet_icon_id(doc: &ProjectDocument, section: SheetSection, sheet_id: &SheetId) -> IconId {
    match section {
        SheetSection::Data => doc.data_sheet(sheet_id).map_or_else(|| sheet_section_icon(section), |ds| data_sheet_table_kind_icon(ds.kind())),
        SheetSection::Graphs => doc.graph_sheet(sheet_id).map_or(IconId::ScatterCurve, graph_sheet_icon),
        SheetSection::Info | SheetSection::Analyses | SheetSection::Layouts => sheet_section_icon(section),
    }
}

pub(super) struct NavSheetIconSpec<'a> {
    pub(super) section: SheetSection,
    pub(super) sheet_id: &'a SheetId,
    pub(super) enabled: bool,
    pub(super) tone: NavIconTone,
}

pub(super) fn paint_nav_sheet_icon(painter: &egui::Painter, icon_rect: Rect, doc: &ProjectDocument, tokens: &Tokens, spec: NavSheetIconSpec<'_>) {
    let NavSheetIconSpec { section, sheet_id, enabled, tone } = spec;
    let icon_id = nav_sheet_icon_id(doc, section, sheet_id);
    // Section colour lives on the group header and dock rail; rows use neutral ink at rest,
    // `text_strong` for quiet Family current-focus, and `selected_accent_text()` on primary
    // `active_bg` selection so icon contrast stays >= 4.5:1 Light/Dark and >= 7:1 HighContrast.
    let palette = if !enabled {
        IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, false, false)
    } else {
        match tone {
            NavIconTone::SelectedOnAccent => {
                let c = tokens.selected_accent_text();
                IconPalette::from_colors(c, c, c)
            }
            NavIconTone::CurrentFocus => {
                let c = tokens.text_strong;
                IconPalette::from_colors(c, c, c)
            }
            NavIconTone::Neutral => IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, true, false),
        }
    };
    paint_icon_with_palette(painter, icon_rect, icon_id, IconWeight::Toolbar, palette);
}

fn paint_navigator_row_background(
    ui: &egui::Ui,
    rect: Rect,
    is_active: bool,
    is_multi_secondary: bool,
    enabled: bool,
    hovered: bool,
    tokens: &Tokens,
) {
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    if is_active {
        if enabled {
            crate::egui_shell::widgets::paint_hover_row(ui, rect, radius, hovered, true, tokens);
        } else {
            ui.painter().rect_filled(rect, radius, tokens.active_bg);
            crate::egui_shell::widgets::paint_selection_bar(ui.painter(), rect, tokens);
        }
    } else if is_multi_secondary {
        ui.painter().rect_filled(rect, radius, tokens.selection_unemphasized_bg);
        if enabled && hovered {
            ui.painter().rect_filled(rect, radius, tokens.hover_bg.linear_multiply(0.5));
        }
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, tokens.border), StrokeKind::Inside);
    } else if enabled {
        crate::egui_shell::widgets::paint_hover_row(ui, rect, radius, hovered, false, tokens);
    }
}

const fn navigator_row_title_color(tokens: &Tokens, enabled: bool, is_active: bool, is_emphasized: bool) -> Color32 {
    if !enabled {
        tokens.text_disabled
    } else if is_active {
        tokens.selected_accent_text()
    } else if is_emphasized {
        tokens.text_strong
    } else {
        tokens.text_primary
    }
}

fn paint_navigator_row_subtitle(ui: &egui::Ui, rect: Rect, x_cur: f32, sub: &str, locale: &str, tokens: &Tokens, enabled: bool) {
    let sub_localized = localize_nav_subtitle(locale, sub);
    let sub_max_w = (rect.right() - x_cur - tokens.metrics.space_xs).max(tokens.metrics.space_xl);
    // Keep active-row secondary subtitle on verified >= 4.5:1 (Light/Dark) / >= 7:1 (HC) contrast (`#2.8`, `V5.4`).
    let sub_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let (sub_galley, _) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        &sub_localized,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        sub_fg,
        sub_max_w,
        true,
    );
    let sub_clip = Rect::from_min_max(Pos2::new(x_cur, rect.top() + 20.0), Pos2::new(rect.right() - tokens.metrics.space_xs, rect.bottom() - 2.0));
    ui.painter().with_clip_rect(sub_clip).galley(Pos2::new(x_cur, rect.top() + 21.0), sub_galley, sub_fg);
}

fn build_navigator_row_tooltip_summary(doc: &ProjectDocument, entry: &NavigatorEntry, locale: &str) -> String {
    let mut sheet_summary = build_sheet_hover_summary(doc, &entry.sheet_id, entry.subtitle.as_deref(), locale);
    if let Some(orig) = entry.origin.as_ref() {
        let origin_tip = format!("{} {} ({})", tr(locale, "nav.origin_badge_prefix"), orig.source_label, orig.source_format);
        if sheet_summary.is_empty() {
            sheet_summary = origin_tip;
        } else {
            sheet_summary.push('\n');
            sheet_summary.push_str(&origin_tip);
        }
    }
    sheet_summary
}

fn render_navigator_row(
    ui: &mut egui::Ui,
    row: NavigatorRowSpec<'_>,
    state: &mut LeadingDockEguiState,
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let NavigatorRowSpec {
        app,
        dock: ctx_in,
        entry,
        parent_node,
        section_index,
        indent_depth,
        is_nested_parent,
        nested_collapsed,
        show_icon,
        row_w,
        visible_ids,
    } = row;
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let doc = app.document();
    let title = if entry.title.trim().is_empty() { tr(&app.locale, "nav.untitled_sheet") } else { entry.title.as_str() };
    // Reserve 2-line disambiguation strictly for duplicate-title collisions (`#2.6`); unique
    // Results and Graphs rows stay single-line (`26 pt`) with full provenance in hover tooltips.
    let show_two_line = entry.has_duplicate_title && entry.subtitle.is_some();
    let row_h = if show_two_line { 38.0_f32 } else { 26.0_f32 };
    let is_folder_child = matches!(parent_node, Some(NavigatorTreeNode::Section(_))) && !is_nested_parent;
    let indent_px = (indent_depth.min(4) as f32) * 10.0;

    if state.scroll_to_sheet.as_ref() == Some(&entry.sheet_id) {
        const MAX_SCROLL_TO_SHEET_RETRIES: u8 = 3;
        let predicted = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, row_h));
        let clip = ui.clip_rect();
        let fully_visible = predicted.top() >= clip.top() - 1.0 && predicted.bottom() <= clip.bottom() + 1.0;
        if fully_visible {
            if !ui.ctx().will_discard() {
                state.clear_scroll_to_sheet();
            }
        } else {
            ui.scroll_to_rect(predicted, Some(egui::Align::Center));
            if !ui.ctx().will_discard() {
                state.scroll_to_sheet_retries = state.scroll_to_sheet_retries.saturating_add(1);
                if state.scroll_to_sheet_retries >= MAX_SCROLL_TO_SHEET_RETRIES {
                    state.clear_scroll_to_sheet();
                }
                ui.ctx().request_repaint();
            }
        }
    }

    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(row_w, row_h), if enabled { Sense::click_and_drag() } else { Sense::hover() })
    else {
        return;
    };
    let is_renaming = state.renaming_sheet_id.as_ref() == Some(&entry.sheet_id);

    if is_renaming {
        render_inline_rename_row(ui, InlineRenameRowSpec { app, entry, rect, enabled }, state, meta, intents);
        return;
    }

    let in_multi_select = state.selected_sheet_ids.contains(&entry.sheet_id);
    paint_navigator_row_background(ui, rect, entry.is_active, !entry.is_active && in_multi_select, enabled, resp.hovered(), tokens);

    if enabled {
        paint_navigator_row_drag_drop(ui, rect, NavRowDragPaintCtx { doc, entry, section_index, tokens }, state, signals);
    }

    let line1_y = if show_two_line { rect.top() + 13.0 } else { rect.center().y };
    // Align folder child content cleanly to rail 2 (`rect.left() + 18 pt`, matching section icons)
    // so icon-less rows and Graph per-plot icons share one vertical alignment stop (`V4.11`).
    let mut x_cur = if is_folder_child {
        rect.left() + tokens.metrics.space_xl + tokens.metrics.space_xxs
    } else {
        rect.left() + tokens.metrics.space_xs + 1.0 + indent_px
    };
    let mut tri_clicked = false;
    if is_nested_parent {
        let tri_sz = tokens.metrics.space_xl;
        let tri_rect = Rect::from_min_size(Pos2::new(x_cur, line1_y - tri_sz * 0.5), Vec2::splat(tri_sz));
        let tri_resp =
            ui.interact(tri_rect, ui.scope_id().with(("nested_tri", &entry.sheet_id)), if enabled { Sense::click() } else { Sense::hover() });
        draw_disclosure_triangle(ui.painter(), tri_rect.center(), nested_collapsed, tokens.text_muted);
        if tri_resp.clicked() && enabled {
            tri_clicked = true;
            state.focus_cursor = Some(NavigatorTreeNode::Sheet(entry.sheet_id.clone()));
            state.focus_cursor_parent = parent_node.clone();
            state.keyboard_focus_sync_pending = false;
            focus_nav_tree_item(ui, &resp, state);
            intents.push(UiIntent::SetNavigatorNestedParentCollapsed { sheet_id: entry.sheet_id.clone(), collapsed: !nested_collapsed });
            intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::Navigator });
        }
        x_cur += tri_sz;
    }

    if show_icon {
        let icon_rect = Rect::from_min_size(Pos2::new(x_cur, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
        let icon_tone = if entry.is_active { NavIconTone::SelectedOnAccent } else { NavIconTone::Neutral };
        paint_nav_sheet_icon(
            ui.painter(),
            icon_rect,
            doc,
            tokens,
            NavSheetIconSpec { section: entry.section, sheet_id: &entry.sheet_id, enabled, tone: icon_tone },
        );
        x_cur += ICON_TEXT_PT + tokens.metrics.space_xs;
    }

    // Reserve trailing badges on right of Line 1
    let badge_w = compute_badge_strip_width(entry);
    let title_max_w = (rect.right() - x_cur - badge_w - tokens.metrics.space_xs).max(tokens.metrics.space_xl);
    let fg = navigator_row_title_color(tokens, enabled, entry.is_active, entry.is_bold || in_multi_select);
    let title_font = if entry.is_active {
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens)
    } else {
        FontId::proportional(tokens.metrics.font_ui_body_pt)
    };
    let (galley, ellipsized) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), title, title_font, fg, title_max_w, true);
    let line1_top = rect.top() + tokens.metrics.space_xxs;
    let line1_bot = if show_two_line { rect.top() + 22.0 } else { rect.bottom() - tokens.metrics.space_xxs };
    let title_clip = Rect::from_min_max(Pos2::new(x_cur, line1_top), Pos2::new(x_cur + title_max_w, line1_bot));
    let title_y = if show_two_line {
        line1_y - galley.size().y * 0.5
    } else {
        crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)
    };
    ui.painter().with_clip_rect(title_clip).galley(Pos2::new(x_cur, title_y), galley, fg);

    paint_row_badges(ui.painter(), rect, line1_y, entry, tokens, &app.locale);

    if show_two_line && let Some(sub) = entry.subtitle.as_deref() {
        paint_navigator_row_subtitle(ui, rect, x_cur, sub, &app.locale, tokens, enabled);
    }
    let row_disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
    if resp.hovered() || resp.contains_pointer() || resp.has_focus() {
        let sheet_summary = build_navigator_row_tooltip_summary(doc, entry, &app.locale);
        let row_spec = TooltipSpec {
            title,
            shortcut: None,
            summary: (!sheet_summary.is_empty()).then_some(sheet_summary.as_str()),
            disabled_reason: row_disabled_reason,
        };
        resp = if entry.origin.is_some() || sheet_summary.contains("Sources (") {
            show_domain_tooltip(&resp, tokens, title, ellipsized, row_spec)
        } else {
            show_tooltip_for_control(&resp, tokens, title, ellipsized, row_spec)
        };
    }

    if !tri_clicked {
        handle_navigator_row_interaction(
            ui,
            &resp,
            rect,
            NavRowInteractionCtx { app, entry, parent_node: parent_node.as_ref(), visible_ids, enabled },
            state,
            intents,
        );
    }
    sync_nav_row_keyboard_focus(ui, &resp, &entry.sheet_id, parent_node.as_ref(), enabled, state);

    let nav_focused_this_row = enabled
        && state.context_menu.is_none()
        && state.renaming_sheet_id.is_none()
        && (ctx_in.focused || resp.has_focus())
        && state.focus_cursor.as_ref() == Some(&NavigatorTreeNode::Sheet(entry.sheet_id.clone()))
        && (state.focus_cursor_parent.is_none() || state.focus_cursor_parent.as_ref() == parent_node.as_ref());
    if nav_focused_this_row && consume_shift_f10(ui, true) {
        let selected_ids = if state.selected_sheet_ids.contains(&entry.sheet_id) && state.selected_sheet_ids.len() > 1 {
            ordered_selected_subset(visible_ids, &state.selected_sheet_ids)
        } else {
            vec![entry.sheet_id.clone()]
        };
        state.context_menu = Some(NavigatorContextMenuState {
            sheet_id: entry.sheet_id.clone(),
            selected_ids,
            section: entry.section,
            is_frozen: entry.is_frozen,
            origin_source_label: entry.origin.as_ref().map(|o| o.source_label.clone()),
            anchor: rect.center(),
            from_linked_sheets: false,
        });
    }

    if nav_focused_this_row {
        handle_nav_row_alt_reorder(ui, app, &resp, &entry.sheet_id, parent_node.as_ref(), state, intents);
    }

    let wid = format!("nav.sheet.{}", entry.sheet_id.as_str());
    let a11y_lbl = title.to_owned();
    let is_selected = entry.is_active || state.selected_sheet_ids.contains(&entry.sheet_id);
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::TreeItem, enabled, is_selected, a11y_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_selected(is_selected);
        if is_nested_parent {
            node.set_expanded(!nested_collapsed);
        }
    });
    let mut row_value = json!({
        "sheet_id": entry.sheet_id.as_str(),
        "selected": is_selected,
        "active": entry.is_active,
        "multi_selected": state.selected_sheet_ids.contains(&entry.sheet_id),
        "selected_count": state.selected_sheet_ids.len(),
        "bold": entry.is_bold,
        "has_icon": show_icon,
        "row_h": row_h,
    });
    if let Some(ref orig) = entry.origin
        && let Some(obj) = row_value.as_object_mut()
    {
        obj.insert(String::from("origin_source"), json!(orig.source_label));
        obj.insert(String::from("origin_format"), json!(orig.source_format));
    }
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: &wid,
            role: "treeitem",
            label: title,
            command_id: Some("sheet.select"),
            value: Some(row_value),
            enabled,
            disabled_reason: row_disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized,
            full_label: ellipsized.then_some(title),
        },
    );
}

fn handle_nav_row_alt_reorder(
    ui: &egui::Ui,
    app: &UiApp,
    resp: &Response,
    sheet_id: &SheetId,
    parent_node: Option<&NavigatorTreeNode>,
    state: &mut LeadingDockEguiState,
    intents: &mut PendingUiIntents,
) {
    let tree_item_has_egui_focus = resp.has_focus() || state.last_focused_tree_item_id.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
    let blocked_by_text_input =
        crate::egui_shell::ui_kit::is_text_edit_focused(ui.ctx()) || (ui.ctx().egui_wants_keyboard_input() && !tree_item_has_egui_focus);
    if app.active_modal_kind().is_some() || blocked_by_text_input {
        return;
    }
    let move_dir = if consume_alt_arrow(ui, true, Key::ArrowUp) {
        Some(false)
    } else if consume_alt_arrow(ui, true, Key::ArrowDown) {
        Some(true)
    } else {
        None
    };
    if let Some(move_down) = move_dir
        && let Some(target_index) = section_sheet_move_target(app.document(), sheet_id, move_down)
    {
        intents.push_engine("sheet.reorder", json!({ "sheet_id": sheet_id.as_str(), "index": target_index }));
        state.focus_cursor = Some(NavigatorTreeNode::Sheet(sheet_id.clone()));
        state.focus_cursor_parent = parent_node.cloned();
        state.keyboard_focus_sync_pending = true;
        state.request_scroll_to_sheet(sheet_id.clone());
        ui.ctx().request_repaint();
    }
}

fn consume_alt_arrow(ui: &egui::Ui, enabled: bool, key: Key) -> bool {
    if !enabled || !ui.is_enabled() {
        return false;
    }
    let has_alt_arrow = ui.ctx().input(|i| {
        i.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::Key { key: ev_key, pressed: true, modifiers, .. }
                    if *ev_key == key && modifiers.alt && !modifiers.ctrl && !modifiers.shift && !modifiers.command && !modifiers.mac_cmd
            )
        })
    });
    has_alt_arrow && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::ALT, key)
}

fn finish_inline_rename(ui: &egui::Ui, sheet_id: &SheetId, state: &mut LeadingDockEguiState, intents: &mut PendingUiIntents) {
    let return_pane = state.rename_return_pane.take();
    let return_target = state.rename_return_family_target.take();
    state.renaming_sheet_id = None;
    state.rename_draft.clear();
    state.rename_initial_title.clear();
    state.rename_just_started = false;
    state.rename_reveal_pending = false;

    if let Some(pane) = return_pane {
        intents.push(UiIntent::SetFocusPane { pane });
        match pane {
            ActiveWorkspacePane::FamilyStrip => {
                state.family_focus_cursor = return_target.or_else(|| Some(FamilyFocusTarget::Row(sheet_id.clone())));
                state.family_keyboard_focus_sync_pending = true;
                state.family_scroll_to_sheet = Some(sheet_id.clone());
            }
            ActiveWorkspacePane::Navigator => {
                state.focus_cursor = Some(NavigatorTreeNode::Sheet(sheet_id.clone()));
                state.keyboard_focus_sync_pending = true;
            }
            _ => {}
        }
        ui.ctx().request_repaint();
    }
}

fn render_inline_rename_row(
    ui: &mut egui::Ui,
    spec: InlineRenameRowSpec<'_>,
    state: &mut LeadingDockEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let InlineRenameRowSpec { app, entry, rect, enabled } = spec;
    state.rename_reveal_pending = false;
    let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(4.0, 2.0))).layout(Layout::left_to_right(Align::Center)));
    let id = Id::unique(("nav_inline_rename", &entry.sheet_id));
    let edit_resp = crate::egui_shell::ui_kit::input_border_scope(&mut child_ui, &Tokens::get(ui.ctx()), |ui| {
        ui.add_enabled(
            enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.rename_draft).id(id).desired_width((rect.width() - 12.0).max(48.0)),
        )
    });
    if enabled && state.rename_just_started {
        edit_resp.request_focus();
        if !ui.ctx().will_discard() {
            state.rename_just_started = false;
        }
    }

    if enabled {
        let active = edit_resp.has_focus() || edit_resp.lost_focus();
        let esc = active && crate::egui_shell::ui_kit::consume_key_if_ctx(ui.ctx(), true, egui::Modifiers::NONE, Key::Escape);
        let enter = active && crate::egui_shell::ui_kit::consume_key_if_ctx(ui.ctx(), true, egui::Modifiers::NONE, Key::Enter);
        let focus_away = edit_resp.lost_focus() && !enter && !esc;

        if esc {
            finish_inline_rename(ui, &entry.sheet_id, state, intents);
        } else if enter || focus_away {
            let trimmed = state.rename_draft.trim().to_owned();
            if !trimmed.is_empty() && trimmed != state.rename_initial_title {
                intents.push_engine("sheet.rename", json!({ "sheet_id": entry.sheet_id.as_str(), "title": trimmed }));
            }
            finish_inline_rename(ui, &entry.sheet_id, state, intents);
        }
    }

    meta.record_response(
        &child_ui,
        &edit_resp,
        FrameInspectEntryInput {
            widget_id: "nav.rename_input",
            role: "textbox",
            label: tr(&app.locale, "cmd.sheet.rename"),
            command_id: Some("sheet.rename"),
            value: Some(json!({ "sheet_id": entry.sheet_id.as_str(), "draft": state.rename_draft })),
            enabled,
            disabled_reason: (!enabled).then_some(tr(&app.locale, "studio.disabled.modal_dialog_active")),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Status and provenance badge inputs shared between Navigator and Linked sheets rows (`§7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowBadgesSpec {
    pub(super) color_tag: Option<curvebook_palette::Rgba8>,
    pub(super) has_origin: bool,
    pub(super) is_dirty: bool,
    pub(super) is_frozen: bool,
    pub(super) has_link_colors: bool,
}

impl RowBadgesSpec {
    #[must_use]
    pub(super) fn from_navigator_entry(entry: &NavigatorEntry) -> Self {
        Self {
            color_tag: entry.color_tag,
            has_origin: entry.origin.is_some(),
            is_dirty: entry.is_dirty,
            is_frozen: entry.is_frozen,
            has_link_colors: !entry.link_colors.is_empty(),
        }
    }
}

#[must_use]
pub(super) fn compute_badge_strip_width_for(spec: RowBadgesSpec) -> f32 {
    let mut w = 0.0;
    if spec.color_tag.is_some() {
        w += 8.0;
    }
    if spec.has_origin {
        w += 18.0;
    }
    if spec.is_frozen {
        w += 14.0;
    }
    if spec.is_dirty {
        w += 14.0;
    }
    if spec.has_link_colors {
        w += 10.0;
    }
    w
}

pub(super) fn compute_badge_strip_width(entry: &NavigatorEntry) -> f32 {
    compute_badge_strip_width_for(RowBadgesSpec::from_navigator_entry(entry))
}

pub(super) fn paint_row_badges_for(painter: &egui::Painter, rect: Rect, center_y: f32, spec: RowBadgesSpec, tokens: &Tokens) {
    let mut x_right = rect.right() - 4.0;
    if let Some(tag) = spec.color_tag {
        let tag_h = tokens.metrics.space_md + tokens.metrics.space_xxs;
        let r = Rect::from_min_size(Pos2::new(x_right - 4.0, center_y - tag_h * 0.5), Vec2::new(tokens.metrics.space_xs, tag_h));
        painter.rect_filled(r, CornerRadius::same(1), crate::egui_shell::rgba8_to_color32(tag));
        x_right -= 7.0;
    }
    if spec.has_origin {
        paint_icon_at(painter, Pos2::new(x_right - 7.0, center_y), ICON_BADGE_PT, IconId::Link, IconWeight::Regular, tokens.link_blue);
        x_right -= 17.0;
    }
    if spec.is_dirty {
        painter.circle_filled(Pos2::new(x_right - 4.0, center_y), 3.0, tokens.link_red);
        x_right -= 11.0;
    }
    if spec.is_frozen {
        paint_icon_at(painter, Pos2::new(x_right - 6.0, center_y), ICON_BADGE_PT, IconId::Snowflake, IconWeight::Regular, tokens.text_muted);
        x_right -= 14.0;
    }
    if spec.has_link_colors {
        painter.circle_stroke(Pos2::new(x_right - 4.0, center_y), 3.0, Stroke::new(1.2, tokens.link_green));
    }
}

pub(super) fn paint_row_badges(painter: &egui::Painter, rect: Rect, center_y: f32, entry: &NavigatorEntry, tokens: &Tokens, _locale: &str) {
    paint_row_badges_for(painter, rect, center_y, RowBadgesSpec::from_navigator_entry(entry), tokens);
}

pub(super) fn render_clipped_label(
    ui: &mut egui::Ui,
    widget_id: &str,
    label: &str,
    max_w: f32,
    font: FontId,
    color: Color32,
    meta: &mut FrameInspectMeta,
) {
    let _ = crate::egui_shell::ui_kit::clipped_label(
        ui,
        meta,
        crate::egui_shell::ui_kit::ClippedLabelSpec {
            widget_id,
            role: "label",
            text: label,
            max_w: max_w.max(16.0),
            fixed_width: true,
            min_h: 20.0,
            font,
            color,
            z_layer: ZLayer::Workspace,
            tooltip: None,
            record_meta: true,
            record_value: false,
            skip_offscreen: false,
        },
    );
}

fn localize_graph_kind_segment<'a>(locale: &str, kind: &'a str) -> &'a str {
    let norm = crate::i18n::normalize_locale(locale);
    if norm == "en" {
        return kind;
    }
    match kind {
        "Column" => tr(locale, "table.column"),
        "Grouped" => tr(locale, "table.grouped"),
        "Contingency" => tr(locale, "table.contingency"),
        "Parts of Whole" => tr(locale, "table.parts_of_whole"),
        "Survival" => tr(locale, "table.survival"),
        "Bar" => tr(locale, "nav.graph_kind.bar"),
        "Histogram" => tr(locale, "nav.graph_kind.histogram"),
        "Box Plot" => tr(locale, "nav.graph_kind.box_plot"),
        "Dot Plot" => tr(locale, "nav.graph_kind.dot_plot"),
        "Floating Bar" => tr(locale, "nav.graph_kind.floating_bar"),
        "Before\u{2013}After" => tr(locale, "nav.graph_kind.before_after"),
        _ => kind,
    }
}

pub(super) fn localize_nav_subtitle<'a>(locale: &str, sub: &'a str) -> std::borrow::Cow<'a, str> {
    if let Some(rest) = sub.strip_prefix("From ") {
        return std::borrow::Cow::Owned(format!("{} {rest}", tr(locale, "nav.origin_badge_prefix")));
    }
    let (prefix, tail) = match sub.rsplit_once(" \u{00B7} ") {
        Some((src, rest)) => (Some(src), rest),
        None => (None, sub),
    };
    let (kind_raw, analysis_suffix) = match tail.split_once(" + ") {
        Some((k, a)) => (k, Some(a)),
        None => (tail, None),
    };
    let kind_loc = localize_graph_kind_segment(locale, kind_raw);
    if kind_loc == kind_raw {
        return std::borrow::Cow::Borrowed(sub);
    }
    let localized_tail = match analysis_suffix {
        Some(a) => format!("{kind_loc} + {a}"),
        None => kind_loc.to_owned(),
    };
    match prefix {
        Some(src) => std::borrow::Cow::Owned(format!("{src} \u{00B7} {localized_tail}")),
        None => std::borrow::Cow::Owned(localized_tail),
    }
}

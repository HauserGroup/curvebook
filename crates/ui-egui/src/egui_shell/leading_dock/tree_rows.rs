//! Navigator folder/nested tree rendering, row painting, inline rename row, badges, and compact chips.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use curvebook_doc::{LayoutItem, ProjectDocument, SheetId, SheetSection};
use egui::{Align, Color32, CornerRadius, FontId, Id, Key, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{
    ICON_BADGE_PT, ICON_TEXT_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, graph_sheet_icon, paint_icon_at, paint_icon_with_palette,
    sheet_section_icon,
};
use crate::egui_shell::ui_kit::{TooltipSpec, show_domain_tooltip, show_tooltip, show_tooltip_for_control};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::command_tooltip;
use crate::tr;
use crate::workspace_nav::{ActiveWorkspacePane, NavigatorEntry, NavigatorNestingMode};

use super::drag_drop::{NavRowDragPaintCtx, NavRowInteractionCtx, handle_navigator_row_interaction, paint_navigator_row_drag_drop};
use super::family_pane::build_sheet_hover_summary;
use super::state::{
    FolderHeaderSpec, InlineRenameRowSpec, NavFrameSignals, NavigatorKindChip, NavigatorRowSpec, NavigatorTreeCtx, NavigatorTreeNode,
    entry_matches_query, focus_nav_tree_item, lock_nav_tree_arrows, section_header_widget_id, section_label_key, sync_nav_row_keyboard_focus,
};
use super::{LeadingDockEguiState, section_toolbar_ink};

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

        if rendered_any {
            ui.add_space(tokens.metrics.space_sm);
        }
        rendered_any = true;
        let collapsed = app.nav.is_section_collapsed(folder.section);
        let focused = ctx_in.focused && state.focus_cursor == Some(NavigatorTreeNode::Section(folder.section));
        render_folder_header(
            ui,
            app,
            FolderHeaderSpec { section: folder.section, count: folder.entries.len(), collapsed, focused, row_w, tokens, enabled },
            state,
            meta,
            intents,
        );
        if !collapsed {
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
        ui.add_space(2.0);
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

fn resolve_result_data_owner<'a>(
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

pub(super) fn draw_disclosure_triangle(painter: &egui::Painter, center: Pos2, collapsed: bool, color: Color32) {
    let r = 3.2_f32;
    let stroke = Stroke::new(1.5, color);
    if collapsed {
        let top = Pos2::new(center.x - r * 0.45, center.y - r);
        let tip = Pos2::new(center.x + r * 0.65, center.y);
        let bot = Pos2::new(center.x - r * 0.45, center.y + r);
        painter.line_segment([top, tip], stroke);
        painter.line_segment([tip, bot], stroke);
    } else {
        let left = Pos2::new(center.x - r, center.y - r * 0.45);
        let tip = Pos2::new(center.x, center.y + r * 0.65);
        let right = Pos2::new(center.x + r, center.y - r * 0.45);
        painter.line_segment([left, tip], stroke);
        painter.line_segment([tip, right], stroke);
    }
}

fn render_folder_header(
    ui: &mut egui::Ui,
    app: &UiApp,
    spec: FolderHeaderSpec<'_>,
    state: &mut LeadingDockEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FolderHeaderSpec { section, count, collapsed, focused, row_w, tokens, enabled } = spec;
    let folder_h = 26.0_f32;
    if state.scroll_to_section == Some(section) {
        let predicted = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, folder_h));
        ui.scroll_to_rect(predicted, Some(egui::Align::Center));
        if !ui.ctx().will_discard() {
            state.scroll_to_section = None;
            ui.ctx().request_repaint();
        }
    }
    let Some((rect, _)) = allocate_visible_slot(ui, Vec2::new(row_w, folder_h), Sense::hover()) else {
        return;
    };

    let doc = app.document();
    let locale = &app.locale;
    let header_action: Option<(&'static str, &str, &'static str, bool, Option<&str>)> = match section {
        SheetSection::Info => {
            let ok = !doc.info_sheets.is_empty();
            Some((
                "nav.new.info",
                tr(locale, "nav.duplicate_first_info"),
                "sheet.duplicate",
                enabled && ok,
                (!ok).then(|| tr(locale, "nav.disabled_need_info")),
            ))
        }
        SheetSection::Graphs => {
            let ok = !doc.data_sheets.is_empty();
            Some((
                "nav.new.graphs",
                tr(locale, "menu.insert.new_graph"),
                "graph.create",
                enabled && ok,
                (!ok).then(|| tr(locale, "nav.disabled_need_data")),
            ))
        }
        SheetSection::Layouts => {
            let ok = !doc.graph_sheets.is_empty() || !doc.result_sheets.is_empty() || !doc.data_sheets.is_empty();
            Some((
                "nav.new.layouts",
                tr(locale, "menu.insert.new_layout"),
                "layout.create",
                enabled && ok,
                (!ok).then(|| tr(locale, "nav.disabled_need_data_or_graph")),
            ))
        }
        SheetSection::Data | SheetSection::Analyses => None,
    };

    let btn_w = if header_action.is_some() { 24.0_f32 } else { 0.0 };
    let header_rect =
        if btn_w > 0.0 { Rect::from_min_max(rect.min, Pos2::new((rect.right() - btn_w - 2.0).max(rect.left() + 24.0), rect.bottom())) } else { rect };

    let mut resp = ui.interact(
        header_rect,
        ui.make_persistent_id(("nav_section_header", section_header_widget_id(section))),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let folder_name = tr(locale, section_label_key(section));
    let label = format!("{folder_name} ({count})");
    let pill_r = CornerRadius::same(tokens.metrics.radius_md);
    ui.painter().rect_filled(rect, pill_r, tokens.surface_recessed);
    if enabled {
        if resp.hovered() {
            ui.painter().rect_filled(header_rect, pill_r, tokens.hover_bg);
        }
        if focused {
            crate::egui_shell::ui_kit::paint_focus_ring_snapped(ui.painter(), header_rect, pill_r, tokens);
        }
    }
    let tri_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    draw_disclosure_triangle(ui.painter(), Pos2::new(header_rect.left() + 9.0, header_rect.center().y), collapsed, tri_fg);
    let icon_rect = Rect::from_min_size(Pos2::new(header_rect.left() + 18.0, header_rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let icon_palette = IconPalette::toolbar_solid(tokens, section_toolbar_ink(section), enabled, false);
    paint_icon_with_palette(ui.painter(), icon_rect, sheet_section_icon(section), IconWeight::Toolbar, icon_palette);
    let text_x = icon_rect.right() + tokens.metrics.space_sm;
    let count_str = count.to_string();
    let count_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let count_galley = ui.painter().layout_no_wrap(count_str, count_font, count_fg);
    let badge_w = (count_galley.size().x + 10.0).max(18.0);
    let badge_h = 16.0_f32;
    let action_slot_w = 26.0_f32;
    let badge_right = rect.right() - action_slot_w - tokens.metrics.space_xs;
    let text_max_w = (badge_right - badge_w - text_x - tokens.metrics.space_sm).max(16.0);
    let header_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        folder_name,
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        header_fg,
        text_max_w,
        false,
    );
    ui.painter().with_clip_rect(header_rect.shrink(tokens.metrics.space_xxs)).galley(
        Pos2::new(text_x, header_rect.center().y - galley.size().y * 0.5),
        galley,
        header_fg,
    );
    let badge_rect = Rect::from_min_size(Pos2::new(badge_right - badge_w, header_rect.center().y - badge_h * 0.5), Vec2::new(badge_w, badge_h));
    ui.painter().galley(
        Pos2::new(badge_rect.center().x - count_galley.size().x * 0.5, badge_rect.center().y - count_galley.size().y * 0.5),
        count_galley,
        count_fg,
    );

    if elided {
        resp = show_tooltip(&resp, tokens, TooltipSpec::new(&label));
    }
    if resp.clicked() && enabled {
        state.focus_cursor = Some(NavigatorTreeNode::Section(section));
        state.focus_cursor_parent = None;
        state.keyboard_focus_sync_pending = false;
        focus_nav_tree_item(ui, &resp, state);
        intents.push(UiIntent::ToggleNavigatorSection { section });
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::Navigator });
    } else if enabled && state.keyboard_focus_sync_pending && state.focus_cursor == Some(NavigatorTreeNode::Section(section)) {
        state.keyboard_focus_sync_pending = false;
        focus_nav_tree_item(ui, &resp, state);
    } else if resp.has_focus() {
        lock_nav_tree_arrows(ui, resp.id);
        state.last_focused_tree_item_id = Some(resp.id);
    }
    let wid = section_header_widget_id(section);
    let a11y_lbl = label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TreeItem, enabled, a11y_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!collapsed));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: wid,
            role: "treeitem",
            label: &label,
            command_id: None,
            value: Some(json!({ "collapsed": collapsed, "expanded": !collapsed, "focused": focused, "count": count })),
            enabled,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(&label),
        },
    );

    if let Some((btn_wid, btn_label, btn_cmd, btn_enabled, btn_reason)) = header_action {
        let btn_rect = Rect::from_min_max(Pos2::new(rect.right() - btn_w, rect.top()), rect.max);
        let mut btn_resp =
            ui.interact(btn_rect, ui.make_persistent_id(("nav_section_action", btn_wid)), if btn_enabled { Sense::click() } else { Sense::hover() });
        if btn_enabled {
            crate::egui_shell::widgets::paint_hover_row(
                ui,
                btn_rect,
                CornerRadius::same(tokens.metrics.radius_md),
                btn_resp.hovered(),
                false,
                tokens,
            );
        }
        let fg = if !btn_enabled {
            tokens.text_disabled
        } else if btn_resp.hovered() {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        paint_icon_at(ui.painter(), btn_rect.center(), ICON_TEXT_PT, IconId::Plus, IconWeight::Regular, fg);
        let disabled_reason = (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")).or(btn_reason);
        let summary = command_tooltip(app, btn_cmd).map(|t| t.summary).filter(|s| !s.trim().is_empty());
        btn_resp = show_tooltip(
            &btn_resp,
            tokens,
            TooltipSpec { title: btn_label, shortcut: None, summary, disabled_reason: (!btn_enabled).then_some(disabled_reason).flatten() },
        );
        if btn_resp.clicked() && btn_enabled {
            match section {
                SheetSection::Info => {
                    if let Some(first_info) = doc.info_sheets.first() {
                        intents.push_engine("sheet.duplicate", json!({ "sheet_id": first_info.id.as_str() }));
                    }
                }
                SheetSection::Graphs => {
                    let active_ds = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id));
                    if let Some(src) = active_ds.or_else(|| doc.data_sheets.first()) {
                        intents.push_engine("graph.create", json!({ "data_sheet_id": src.id.as_str() }));
                    }
                }
                SheetSection::Layouts => intents.push_engine("layout.create", json!({})),
                SheetSection::Data | SheetSection::Analyses => {}
            }
        }
        let a11y_btn_lbl = btn_label.to_owned();
        btn_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, btn_enabled, a11y_btn_lbl.clone()));
        meta.record_response(
            ui,
            &btn_resp,
            FrameInspectEntryInput {
                widget_id: btn_wid,
                role: "button",
                label: btn_label,
                command_id: Some(btn_cmd),
                value: None,
                enabled: btn_enabled,
                disabled_reason: (!btn_enabled).then_some(disabled_reason).flatten(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_nav_sheet_icon(
    painter: &egui::Painter,
    icon_rect: Rect,
    doc: &ProjectDocument,
    section: SheetSection,
    sheet_id: &SheetId,
    tokens: &Tokens,
    enabled: bool,
    active: bool,
) {
    let icon_id = if section == SheetSection::Graphs {
        doc.graph_sheet(sheet_id).map_or(IconId::ScatterCurve, graph_sheet_icon)
    } else {
        sheet_section_icon(section)
    };
    // Section colour lives on the group header and dock rail; rows use one quiet neutral ink so a
    // column of coloured glyphs never competes with the sheet titles. The active row follows the
    // selected-row text colour (never `on_accent`, which is for filled accent buttons and washes
    // out on the light selection fill). Family-chain membership is shown by the accent spine and
    // stronger title, not by recolouring the icon.
    let palette = if !enabled {
        IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, false, false)
    } else if active {
        let c = tokens.selected_accent_text();
        IconPalette::from_colors(c, c, c)
    } else {
        IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, true, false)
    };
    paint_icon_with_palette(painter, icon_rect, icon_id, IconWeight::Toolbar, palette);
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
        row_w,
        visible_ids,
    } = row;
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let doc = app.document();
    let title = if entry.title.trim().is_empty() { tr(&app.locale, "nav.untitled_sheet") } else { entry.title.as_str() };
    let show_two_line =
        entry.subtitle.is_some() && (matches!(entry.section, SheetSection::Graphs | SheetSection::Analyses) || entry.has_duplicate_title);
    let row_h = if show_two_line { 38.0_f32 } else { 26.0_f32 };
    let indent_px = (indent_depth.min(4) as f32) * 10.0;

    if state.scroll_to_sheet.as_ref() == Some(&entry.sheet_id) {
        let predicted = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, row_h));
        ui.scroll_to_rect(predicted, Some(egui::Align::Center));
        if !ui.ctx().will_discard() {
            state.scroll_to_sheet = None;
            ui.ctx().request_repaint();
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
    let is_multi_secondary = !entry.is_active && in_multi_select;
    let radius = CornerRadius::same(tokens.metrics.radius_md);

    if entry.is_active {
        if enabled {
            crate::egui_shell::widgets::paint_hover_row(ui, rect, radius, resp.hovered(), true, tokens);
        } else {
            ui.painter().rect_filled(rect, radius, tokens.active_bg);
            crate::egui_shell::widgets::paint_selection_bar(ui.painter(), rect, tokens);
        }
    } else if is_multi_secondary {
        ui.painter().rect_filled(rect, radius, tokens.selection_unemphasized_bg);
        if enabled && resp.hovered() {
            ui.painter().rect_filled(rect, radius, tokens.hover_bg.linear_multiply(0.5));
        }
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, tokens.border), StrokeKind::Inside);
    } else if enabled {
        crate::egui_shell::widgets::paint_hover_row(ui, rect, radius, resp.hovered(), false, tokens);
    }

    paint_navigator_row_drag_drop(ui, rect, NavRowDragPaintCtx { doc, entry, section_index, tokens }, state, signals);

    let line1_y = if show_two_line { rect.top() + 13.0 } else { rect.center().y };
    // Disclosure button if nested parent
    let mut x_cur = rect.left() + 5.0 + indent_px;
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

    let icon_rect = Rect::from_min_size(Pos2::new(x_cur, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    paint_nav_sheet_icon(ui.painter(), icon_rect, doc, entry.section, &entry.sheet_id, tokens, enabled, entry.is_active);
    x_cur += ICON_TEXT_PT + tokens.metrics.space_xs;

    // Reserve trailing badges on right of Line 1
    let badge_w = compute_badge_strip_width(entry);
    let title_max_w = (rect.right() - x_cur - badge_w - tokens.metrics.space_sm).max(20.0);
    let fg = if !enabled {
        tokens.text_disabled
    } else if entry.is_active {
        tokens.selected_accent_text()
    } else if entry.is_bold || in_multi_select {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let (galley, ellipsized) =
        crate::egui_shell::ui_kit::elided_galley(ui.painter(), title, FontId::proportional(tokens.metrics.font_ui_body_pt), fg, title_max_w, false);
    let line1_top = rect.top() + 2.0;
    let line1_bot = if show_two_line { rect.top() + 22.0 } else { rect.bottom() - 2.0 };
    let title_clip = Rect::from_min_max(Pos2::new(x_cur, line1_top), Pos2::new(x_cur + title_max_w, line1_bot));
    ui.painter().with_clip_rect(title_clip).galley(Pos2::new(x_cur, line1_y - galley.size().y * 0.5), galley, fg);

    paint_row_badges(ui.painter(), rect, line1_y, entry, tokens, &app.locale);

    if show_two_line && let Some(sub) = entry.subtitle.as_deref() {
        let sub_localized = localize_nav_subtitle(&app.locale, sub);
        let sub_max_w = (rect.right() - x_cur - tokens.metrics.space_sm).max(20.0);
        let sub_fg = if !enabled {
            tokens.text_disabled
        } else if entry.is_active {
            tokens.selected_accent_text().linear_multiply(0.88)
        } else {
            tokens.text_muted
        };
        let (sub_galley, _) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            &sub_localized,
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            sub_fg,
            sub_max_w,
            false,
        );
        let sub_clip =
            Rect::from_min_max(Pos2::new(x_cur, rect.top() + 20.0), Pos2::new(rect.right() - tokens.metrics.space_sm, rect.bottom() - 2.0));
        ui.painter().with_clip_rect(sub_clip).galley(Pos2::new(x_cur, rect.top() + 21.0), sub_galley, sub_fg);
    }
    let mut sheet_summary = build_sheet_hover_summary(doc, &entry.sheet_id, entry.subtitle.as_deref(), &app.locale);
    if let Some(orig) = entry.origin.as_ref() {
        let origin_tip = format!("{} {} ({})", tr(&app.locale, "nav.origin_badge_prefix"), orig.source_label, orig.source_format);
        if sheet_summary.is_empty() {
            sheet_summary = origin_tip;
        } else {
            sheet_summary.push('\n');
            sheet_summary.push_str(&origin_tip);
        }
    }
    let row_disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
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

    let wid = format!("nav.sheet.{}", entry.sheet_id.as_str());
    let a11y_lbl = title.to_owned();
    let is_selected = entry.is_active || state.selected_sheet_ids.contains(&entry.sheet_id);
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::TreeItem, enabled, is_selected, a11y_lbl.clone()));
    if is_nested_parent {
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!nested_collapsed));
    }
    let mut row_value = json!({
        "sheet_id": entry.sheet_id.as_str(),
        "selected": is_selected,
        "active": entry.is_active,
        "multi_selected": state.selected_sheet_ids.contains(&entry.sheet_id),
        "selected_count": state.selected_sheet_ids.len(),
        "bold": entry.is_bold,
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
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized,
            full_label: ellipsized.then_some(title),
        },
    );
}

fn render_inline_rename_row(
    ui: &mut egui::Ui,
    spec: InlineRenameRowSpec<'_>,
    state: &mut LeadingDockEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let InlineRenameRowSpec { app, entry, rect, enabled } = spec;
    let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(4.0, 2.0))).layout(Layout::left_to_right(Align::Center)));
    let id = Id::unique(("nav_inline_rename", &entry.sheet_id));
    let edit_resp = crate::egui_shell::ui_kit::input_border_scope(&mut child_ui, &Tokens::get(ui.ctx()), |ui| {
        ui.add_enabled(
            enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.rename_draft).id(id).desired_width((rect.width() - 12.0).max(48.0)),
        )
    });
    if state.rename_just_started {
        edit_resp.request_focus();
        state.rename_just_started = false;
    }

    let enter = edit_resp.lost_focus() && ui.ctx().input(|i| i.key_pressed(Key::Enter));
    let esc = ui.ctx().input(|i| i.key_pressed(Key::Escape));
    let focus_away = edit_resp.lost_focus() && !enter && !esc;

    if esc {
        state.renaming_sheet_id = None;
        state.rename_draft.clear();
        state.rename_initial_title.clear();
    } else if enter || focus_away {
        let trimmed = state.rename_draft.trim().to_owned();
        if !trimmed.is_empty() && trimmed != state.rename_initial_title {
            intents.push_engine("sheet.rename", json!({ "sheet_id": entry.sheet_id.as_str(), "title": trimmed }));
        }
        state.renaming_sheet_id = None;
        state.rename_draft.clear();
        state.rename_initial_title.clear();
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
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
}

pub(super) fn compute_badge_strip_width(entry: &NavigatorEntry) -> f32 {
    let mut w = 0.0;
    if entry.color_tag.is_some() {
        w += 8.0;
    }
    if entry.origin.is_some() {
        w += 18.0;
    }
    if entry.is_frozen {
        w += 14.0;
    }
    if entry.is_dirty {
        w += 14.0;
    }
    if !entry.link_colors.is_empty() {
        w += 10.0;
    }
    w
}

pub(super) fn paint_row_badges(painter: &egui::Painter, rect: Rect, center_y: f32, entry: &NavigatorEntry, tokens: &Tokens, _locale: &str) {
    let mut x_right = rect.right() - 4.0;
    if let Some(tag) = entry.color_tag {
        let tag_h = tokens.metrics.space_md + tokens.metrics.space_xxs;
        let r = Rect::from_min_size(Pos2::new(x_right - 4.0, center_y - tag_h * 0.5), Vec2::new(tokens.metrics.space_xs, tag_h));
        painter.rect_filled(r, CornerRadius::same(1), crate::egui_shell::rgba8_to_color32(tag));
        x_right -= 7.0;
    }
    if entry.origin.is_some() {
        paint_icon_at(painter, Pos2::new(x_right - 7.0, center_y), ICON_BADGE_PT, IconId::Link, IconWeight::Regular, tokens.link_blue);
        x_right -= 17.0;
    }
    if entry.is_dirty {
        painter.circle_filled(Pos2::new(x_right - 4.0, center_y), 3.0, tokens.link_red);
        x_right -= 11.0;
    }
    if entry.is_frozen {
        paint_icon_at(painter, Pos2::new(x_right - 6.0, center_y), ICON_BADGE_PT, IconId::Snowflake, IconWeight::Regular, tokens.text_muted);
        x_right -= 14.0;
    }
    if !entry.link_colors.is_empty() {
        painter.circle_stroke(Pos2::new(x_right - 4.0, center_y), 3.0, Stroke::new(1.2, tokens.link_green));
    }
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
        "Bar" => match norm {
            "de" => "Balken",
            "es" | "pt-BR" => "Barras",
            "fr" => "Barres",
            "ja" => "棒",
            "ko" => "막대",
            "zh-CN" => "柱状",
            "zh-TW" => "長條",
            "it" => "Barre",
            "nl" => "Staven",
            "pl" => "Słupki",
            "ru" => "Столбцы",
            "tr" => "Çubuk",
            "da" => "Søjler",
            "ar" => "أعمدة",
            "he" => "עמודות",
            _ => kind,
        },
        "Histogram" if norm == "de" => "Histogramm",
        "Box Plot" if norm == "de" => "Boxplot",
        "Dot Plot" if norm == "de" => "Punktdiagramm",
        "Floating Bar" if norm == "de" => "Schwebende Balken",
        "Before\u{2013}After" if norm == "de" => "Vorher\u{2013}Nachher",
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

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use curvebook_doc::{LayoutItem, ProjectDocument, SheetId};
    use serde_json::json;

    use super::cached_nested_nav_adjacency;
    use crate::UiApp;
    use crate::workspace_nav::NavigatorEntry;

    fn collect_data_sheet_children<'a>(
        doc: &ProjectDocument,
        data_id: &SheetId,
        entry_map: &BTreeMap<SheetId, (usize, &'a NavigatorEntry)>,
    ) -> Vec<(&'a NavigatorEntry, usize)> {
        let mut out = Vec::new();
        let mut owned_results = BTreeSet::new();
        let mut owned_graphs = BTreeSet::new();

        for info in &doc.info_sheets {
            if info.linked_data_sheets.contains(data_id)
                && let Some((_, e)) = entry_map.get(&info.id)
            {
                out.push((*e, 1));
            }
        }
        for res in &doc.result_sheets {
            if let Some(src) = res.analysis.source_sheet_id.as_ref()
                && (src == data_id || owned_results.contains(src))
            {
                owned_results.insert(res.id.clone());
                if let Some((_, e)) = entry_map.get(&res.id) {
                    out.push((*e, 1));
                }
            }
        }
        for graph in &doc.graph_sheets {
            let linked = graph.spec.series.iter().any(|s| &s.source_sheet_id == data_id || owned_results.contains(&s.source_sheet_id));
            if linked {
                owned_graphs.insert(graph.id.clone());
                if let Some((_, e)) = entry_map.get(&graph.id) {
                    out.push((*e, 1));
                }
            }
        }
        for layout in &doc.layout_sheets {
            let linked = layout.spec.items.iter().any(|item| match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => owned_graphs.contains(graph_sheet_id),
                LayoutItem::LiveTable { source_sheet_id, .. } => source_sheet_id == data_id || owned_results.contains(source_sheet_id),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => false,
            });
            if linked && let Some((_, e)) = entry_map.get(&layout.id) {
                out.push((*e, 2));
            }
        }
        out
    }

    fn created_sheet_id(outcome: &curvebook_engine::CommandOutcome) -> Result<SheetId, Box<dyn std::error::Error>> {
        let id = outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str).ok_or("missing sheet_id")?;
        Ok(SheetId::new(id))
    }

    #[test]
    fn nested_nav_adjacency_matches_reference_and_reuses_cache_until_mutation() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();
        let d1 = created_sheet_id(&app.execute_command("sheet.createData", json!({ "title": "Data A", "kind": "xy", "auto_graph": false }))?)?;
        let d2 = created_sheet_id(&app.execute_command("sheet.createData", json!({ "title": "Data B", "kind": "xy", "auto_graph": false }))?)?;
        let g1 = created_sheet_id(&app.execute_command("graph.create", json!({ "data_sheet_id": d1.as_str(), "title": "Graph A" }))?)?;
        let g2 = created_sheet_id(&app.execute_command("graph.create", json!({ "data_sheet_id": d2.as_str(), "title": "Graph B" }))?)?;
        let l1 = created_sheet_id(&app.execute_command("layout.create", json!({ "title": "Layout Shared" }))?)?;
        app.execute_command("layout.addPanel", json!({ "sheet_id": l1.as_str(), "graph_sheet_id": g1.as_str() }))?;
        app.execute_command("layout.addPanel", json!({ "sheet_id": l1.as_str(), "kind": "table", "source_sheet_id": d2.as_str() }))?;
        app.sync_views();

        let ctx = egui::Context::default();
        let first = cached_nested_nav_adjacency(&ctx, &app);
        let second = cached_nested_nav_adjacency(&ctx, &app);
        assert!(Arc::ptr_eq(&first, &second), "steady frames must reuse the cached Arc adjacency");

        let doc = app.document();
        let entry_map: BTreeMap<_, (usize, &NavigatorEntry)> =
            app.nav.folders.iter().flat_map(|f| f.entries.iter().enumerate()).map(|(i, e)| (e.sheet_id.clone(), (i, e))).collect();
        for (data_idx, ds) in doc.data_sheets.iter().enumerate() {
            let expected: Vec<(_, usize)> =
                collect_data_sheet_children(doc, &ds.id, &entry_map).into_iter().map(|(e, depth)| (e.sheet_id.clone(), depth)).collect();
            let actual: Vec<(_, usize)> = first.children_by_data[data_idx]
                .iter()
                .map(|&(f_idx, e_idx, depth)| (app.nav.folders[f_idx].entries[e_idx].sheet_id.clone(), depth))
                .collect();
            assert_eq!(actual, expected, "cached adjacency must match reference for {}", ds.id);
        }
        assert!(
            first.children_by_data.iter().any(|children| children.iter().any(|&(f, e, d)| app.nav.folders[f].entries[e].sheet_id == g1 && d == 1))
        );
        assert!(
            first.children_by_data.iter().any(|children| children.iter().any(|&(f, e, d)| app.nav.folders[f].entries[e].sheet_id == g2 && d == 1))
        );

        // Mutating the document bumps mutation_seq and invalidates the cached Arc.
        let _g3 = app.execute_command("graph.create", json!({ "data_sheet_id": d1.as_str(), "title": "Graph A2" }))?;
        app.sync_views();
        let third = cached_nested_nav_adjacency(&ctx, &app);
        assert!(!Arc::ptr_eq(&second, &third), "mutation_seq change must rebuild cached adjacency");

        // CB-630: Changing search_query with equal match count must invalidate the cached Arc.
        app.nav.search_query = String::from("Alpha");
        app.sync_views();
        let q1 = cached_nested_nav_adjacency(&ctx, &app);
        app.nav.search_query = String::from("Beta");
        app.sync_views();
        let q2 = cached_nested_nav_adjacency(&ctx, &app);
        assert!(!Arc::ptr_eq(&q1, &q2), "search_query change must invalidate cached adjacency even when entry counts match");

        // CB-630: resolve_result_data_owner handles out-of-order chains and cycles safely.
        let id_d = SheetId::new("d0");
        let id_r1 = SheetId::new("r1");
        let id_r2 = SheetId::new("r2");
        let id_cyc_a = SheetId::new("ca");
        let id_cyc_b = SheetId::new("cb");
        let data_idx = std::collections::HashMap::from([(&id_d, 0usize)]);
        let sources = std::collections::HashMap::from([
            (&id_r2, Some(&id_r1)),
            (&id_r1, Some(&id_d)),
            (&id_cyc_a, Some(&id_cyc_b)),
            (&id_cyc_b, Some(&id_cyc_a)),
        ]);
        let mut memo = std::collections::HashMap::new();
        let mut visiting = std::collections::HashSet::new();
        assert_eq!(super::resolve_result_data_owner(&id_r2, &data_idx, &sources, &mut memo, &mut visiting), Some(0));
        assert_eq!(super::resolve_result_data_owner(&id_cyc_a, &data_idx, &sources, &mut memo, &mut visiting), None);
        Ok(())
    }

    #[test]
    fn localize_nav_subtitle_translates_german_graph_kinds_and_preserves_english() {
        assert_eq!(super::localize_nav_subtitle("de", "Bar + One-Way ANOVA"), "Balken + One-Way ANOVA");
        assert_eq!(
            super::localize_nav_subtitle("de", "Cytokine Dose Screen \u{00B7} Bar + One-Way ANOVA"),
            "Cytokine Dose Screen \u{00B7} Balken + One-Way ANOVA"
        );
        assert_eq!(super::localize_nav_subtitle("de", "Bar"), "Balken");
        assert_eq!(super::localize_nav_subtitle("en", "Bar + One-Way ANOVA"), "Bar + One-Way ANOVA");
        assert_eq!(super::localize_nav_subtitle("de", "From Cohort A"), "Aus Cohort A");
    }
}

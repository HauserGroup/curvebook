//! Navigator folder/nested tree rendering, row painting, inline rename row, badges, and compact chips.

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{LayoutItem, ProjectDocument, SheetId, SheetSection};
use egui::{Align, Color32, CornerRadius, FontId, Id, Key, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{
    ICON_BADGE_PT, ICON_TEXT_PT, IconId, IconPalette, IconWeight, graph_sheet_icon, paint_icon_at, paint_icon_with_palette, sheet_section_icon,
};
use crate::egui_shell::ui_kit::{TooltipSpec, show_domain_tooltip, show_tooltip, show_tooltip_for_control};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::command_tooltip;
use crate::tr;
use crate::workspace_nav::{ActiveWorkspacePane, NavigatorEntry};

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
    let entry_map: BTreeMap<SheetId, (usize, &NavigatorEntry)> =
        app.nav.folders.iter().flat_map(|f| f.entries.iter().enumerate()).map(|(i, e)| (e.sheet_id.clone(), (i, e))).collect();

    let mut placed = BTreeSet::new();
    let mut any = false;

    if state.kind_chip.matches_section(SheetSection::Data) || state.kind_chip == NavigatorKindChip::All {
        for (data_idx, ds) in doc.data_sheets.iter().enumerate() {
            let Some((_, data_entry)) = entry_map.get(&ds.id) else {
                continue;
            };
            let children = collect_data_sheet_children(doc, &ds.id, &entry_map);
            let matching_children: Vec<(&NavigatorEntry, usize)> =
                children.into_iter().filter(|(e, _)| state.kind_chip.matches_section(e.section) && entry_matches_query(e, query)).collect();
            let parent_matches = state.kind_chip.matches_section(SheetSection::Data) && entry_matches_query(data_entry, query);
            if !parent_matches && matching_children.is_empty() {
                continue;
            }
            any = true;
            placed.insert(ds.id.clone());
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
            for (child, _) in &matching_children {
                placed.insert(child.sheet_id.clone());
            }
            if !collapsed {
                for (child, depth) in matching_children {
                    let s_idx = entry_map.get(&child.sheet_id).map_or(0, |(idx, _)| *idx);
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

pub(super) fn collect_data_sheet_children<'a>(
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

pub(super) const fn section_flexoki_ink(section: SheetSection, tokens: &Tokens) -> Color32 {
    match section {
        SheetSection::Data => tokens.icon_ink_blue,
        SheetSection::Info => tokens.icon_ink_cyan,
        SheetSection::Analyses => tokens.icon_ink_purple,
        SheetSection::Graphs | SheetSection::Layouts => tokens.icon_ink_orange,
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
    let section_ink = section_flexoki_ink(section, tokens);
    let tri_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let icon_fg = if enabled { section_ink } else { tokens.text_disabled };
    draw_disclosure_triangle(ui.painter(), Pos2::new(header_rect.left() + 9.0, header_rect.center().y), collapsed, tri_fg);
    let icon_rect = Rect::from_min_size(Pos2::new(header_rect.left() + 18.0, header_rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let icon_palette = IconPalette::toolbar_duotone(tokens, section_toolbar_ink(section), icon_fg, enabled, false);
    paint_icon_with_palette(ui.painter(), icon_rect, sheet_section_icon(section), IconWeight::Duotone, icon_palette);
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
    ui.painter().rect_filled(badge_rect, CornerRadius::same(8), tokens.surface_bg);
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
    in_chain: bool,
) {
    let ink = section_toolbar_ink(section);
    if section == SheetSection::Graphs {
        let icon_id = doc.graph_sheet(sheet_id).map_or(IconId::ScatterCurve, graph_sheet_icon);
        let icon_fg = if !enabled {
            tokens.text_disabled
        } else if active {
            tokens.selected_accent_text()
        } else {
            section_flexoki_ink(section, tokens)
        };
        let palette = IconPalette::toolbar_duotone(tokens, ink, icon_fg, enabled, false);
        paint_icon_with_palette(painter, icon_rect, icon_id, IconWeight::Duotone, palette);
    } else {
        let icon_fg = if !enabled {
            tokens.text_disabled
        } else if active {
            tokens.selected_accent_text()
        } else if in_chain {
            tokens.accent
        } else {
            section_flexoki_ink(section, tokens)
        };
        let palette = IconPalette::toolbar_duotone(tokens, ink, icon_fg, enabled, false);
        paint_icon_with_palette(painter, icon_rect, sheet_section_icon(section), IconWeight::Duotone, palette);
    }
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
    paint_nav_sheet_icon(ui.painter(), icon_rect, doc, entry.section, &entry.sheet_id, tokens, enabled, entry.is_active, false);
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
            sub,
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

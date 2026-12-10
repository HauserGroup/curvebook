//! Linked source/graph header pills, tab bar, overflow menus, and horizontal-line comparison popup.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use curvebook_doc::{ResultSheet, ResultTab, SheetId, resolve_result_excluded_cell_count};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, FontId, Id, Key, Modifiers, Rect, RichText, Sense, Stroke, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{build_auto_add_brackets_intent, resolve_bracket_target_graphs};
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, StatusBadgeSpec, StatusBadgeTone, TooltipSpec, action_menu_popup,
    paint_status_badge_in_rect, show_tooltip,
};
use crate::egui_shell::{ExcludedCellCountCache, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};
use crate::i18n::tr_or_fallback;
use crate::inspect::ZLayer;
use crate::tr;

use super::ghost_action_button;
use super::state::{HorizontalLineReadout, ResultsViewEguiState};

/// Resolve the ordered, deduplicated source sheets feeding `rs`.
///
/// Includes `rs.analysis.source_sheet_id` first (when present and resolvable), followed by any
/// additional upstream `DataSheet` or `ResultSheet` references from hooked sources or simulation
/// targets on `rs.analysis.kind`.
#[must_use]
pub fn resolve_linked_source_sheets(doc: &curvebook_doc::ProjectDocument, rs: &ResultSheet) -> Vec<SheetId> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut push_if_valid = |id: &SheetId| {
        if id != &rs.id && (doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some()) && seen.insert(id.clone()) {
            out.push(id.clone());
        }
    };
    if let Some(src) = rs.analysis.source_sheet_id.as_ref() {
        push_if_valid(src);
    }
    for up_id in rs.analysis.kind.upstream_sheet_ids() {
        push_if_valid(&up_id);
    }
    out
}

/// Resolve `(scoped, whole_source)` excluded source-cell counts for `rs` (`R10.54`).
///
/// Performs a cycle-safe BFS over [`resolve_linked_source_sheets`] so chained
/// `DataSheet -> ResultSheet -> ResultSheet` pipelines and multi-source analyses
/// aggregate excluded counts across every upstream `DataSheet` without double-counting.
#[must_use]
pub fn resolve_result_excluded_counts(
    doc: &curvebook_doc::ProjectDocument,
    rs: &ResultSheet,
    mutation_seq: u64,
    cache: &mut ExcludedCellCountCache,
) -> (usize, usize) {
    let mut visited_results = BTreeSet::new();
    visited_results.insert(rs.id.clone());
    let mut queue = VecDeque::new();
    queue.push_back(rs);

    let mut per_data_sheet_scoped: BTreeMap<SheetId, usize> = BTreeMap::new();
    let mut whole_source_by_sheet: BTreeMap<SheetId, usize> = BTreeMap::new();

    while let Some(curr_rs) = queue.pop_front() {
        for src_id in resolve_linked_source_sheets(doc, curr_rs) {
            if let Some(ds) = doc.data_sheet(&src_id) {
                let ds_whole = cache.data_sheet_excluded_count(doc, mutation_seq, &ds.id);
                whole_source_by_sheet.insert(ds.id.clone(), ds_whole);
                let ds_scoped = if curr_rs.analysis.source_sheet_id.as_ref() == Some(&ds.id) {
                    resolve_result_excluded_cell_count(ds, curr_rs)
                } else {
                    ds_whole
                };
                per_data_sheet_scoped.entry(ds.id.clone()).and_modify(|existing| *existing = (*existing).max(ds_scoped)).or_insert(ds_scoped);
            } else if let Some(up_rs) = doc.result_sheet(&src_id)
                && visited_results.insert(up_rs.id.clone())
            {
                queue.push_back(up_rs);
            }
        }
    }

    let scoped = per_data_sheet_scoped.values().copied().sum();
    let whole_source = whole_source_by_sheet.values().copied().sum();
    (scoped, whole_source)
}

/// Resolve ordered, deduplicated linked graphs for `rs` (`R10.41`).
///
/// Includes graphs that plot `rs` directly, graphs that carry an overlay/bracket/CLD/annotation/hook
/// referencing `rs` (e.g., plotting its source table with a fitted curve or comparison bracket from
/// `rs`), and graphs plotting a linked `DataSheet` extracted from one of `rs`'s result tabs.
#[must_use]
pub fn resolve_linked_graphs(doc: &curvebook_doc::ProjectDocument, rs: &ResultSheet) -> Vec<SheetId> {
    let extracted_data_ids: BTreeSet<&SheetId> = doc
        .data_sheets
        .iter()
        .filter(|ds| ds.linked_regions.iter().any(|reg| reg.spec.source.upstream_sheet_id() == Some(&rs.id)))
        .map(|ds| &ds.id)
        .collect();

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for gs in &doc.graph_sheets {
        let plots_result = gs.spec.primary_source_sheet_id == rs.id || gs.spec.series.iter().any(|s| s.source_sheet_id == rs.id);
        let plots_extracted = !extracted_data_ids.is_empty()
            && (extracted_data_ids.contains(&gs.spec.primary_source_sheet_id)
                || gs.spec.series.iter().any(|s| extracted_data_ids.contains(&s.source_sheet_id)));
        let references_result = plots_result || plots_extracted || doc.upstream_dependencies(&gs.id).contains(&rs.id);
        if references_result && seen.insert(gs.id.clone()) {
            out.push(gs.id.clone());
        }
    }
    out
}

pub(crate) fn disambiguated_sheet_choice_labels(doc: &curvebook_doc::ProjectDocument, ids: &[SheetId], locale: &str) -> Vec<String> {
    let base_titles: Vec<&str> = ids.iter().map(|id| crate::egui_shell::doc_sheet_title(doc, id).unwrap_or(id.as_str())).collect();
    let mut title_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for &t in &base_titles {
        *title_counts.entry(t).or_insert(0) += 1;
    }

    let mut stage1: Vec<String> = Vec::with_capacity(ids.len());
    for (id, &title) in ids.iter().zip(base_titles.iter()) {
        if title_counts.get(title).copied().unwrap_or(0) <= 1 {
            stage1.push(title.to_owned());
        } else if let Some(ds) = doc.data_sheet(id) {
            stage1.push(format!("{title} ({})", crate::i18n::table_kind_label(locale, ds.kind())));
        } else if let Some(gs) = doc.graph_sheet(id) {
            stage1.push(format!("{title} ({})", crate::workspace_nav::graph_kind_label(&gs.spec)));
        } else if let Some(r) = doc.result_sheet(id) {
            stage1.push(format!("{title} ({})", r.analysis.kind.descriptor().short_label));
        } else {
            stage1.push(format!("{title} ({})", id.as_str()));
        }
    }

    let mut stage1_counts: BTreeMap<String, usize> = BTreeMap::new();
    for lbl in &stage1 {
        *stage1_counts.entry(lbl.clone()).or_insert(0) += 1;
    }
    let mut seen_ord: BTreeMap<String, usize> = BTreeMap::new();
    stage1
        .into_iter()
        .map(|lbl| {
            if stage1_counts.get(&lbl).copied().unwrap_or(0) <= 1 {
                lbl
            } else {
                let ord = seen_ord.entry(lbl.clone()).or_insert(0);
                *ord += 1;
                format!("{lbl} (#{ord})")
            }
        })
        .collect()
}

struct ResultLinkChooserSpec<'a> {
    area_salt: &'a str,
    popup_widget_id: &'a str,
    opt_widget_prefix: &'a str,
    label: &'a str,
}

#[allow(clippy::too_many_arguments)]
fn render_result_link_chooser_popup(
    ctx: &egui::Context,
    doc: &curvebook_doc::ProjectDocument,
    rs_id: &SheetId,
    targets: &[SheetId],
    anchor: Rect,
    tokens: &Tokens,
    locale: &str,
    spec: ResultLinkChooserSpec<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let labels = disambiguated_sheet_choice_labels(doc, targets, locale);
    let wids: Vec<String> = targets.iter().map(|id| format!("{}.{}", spec.opt_widget_prefix, id.as_str())).collect();
    let entries: Vec<ActionMenuEntry<'_>> = targets
        .iter()
        .zip(labels.iter())
        .zip(wids.iter())
        .map(|((id, lbl), wid)| {
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(wid, lbl).command_id(Some("sheet.select")).value(Some(json!({ "sheet_id": id.as_str() }))),
            )
        })
        .collect();

    let max_h = tokens.metrics.min_hit_target_pt * 10.0;
    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec::dropdown(Id::unique((spec.area_salt, rs_id.as_str())), spec.popup_widget_id, spec.label, ActionMenuAnchor::Trigger(anchor))
            .max_height(max_h),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(target_id) = targets.get(hit)
    {
        intents.push_engine("sheet.select", json!({ "sheet_id": target_id.as_str() }));
        return true;
    }
    out.dismissed
}

struct ResultLinkButtonSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    tooltip_override: Option<&'a str>,
    targets: &'a [SheetId],
    natural_w: f32,
    slot_cap_w: f32,
    cursor_x: f32,
    left_rect: Rect,
    picker_open: bool,
    enabled: bool,
    locale: &'a str,
}

#[allow(clippy::too_many_arguments)]
fn render_result_link_button(
    ui: &mut egui::Ui,
    doc: &curvebook_doc::ProjectDocument,
    tokens: &Tokens,
    spec: ResultLinkButtonSpec<'_>,
    meta: &mut FrameInspectMeta,
) -> (Option<Rect>, bool) {
    let m = tokens.metrics;
    let rem_w = (spec.left_rect.right() - spec.cursor_x).max(m.min_hit_target_pt);
    let slot_w = spec.natural_w.min(spec.slot_cap_w).min(rem_w).max(m.min_hit_target_pt);
    let inner_w = if spec.natural_w > slot_w { (slot_w - m.space_lg).max(m.min_hit_target_pt) } else { slot_w };
    let slot_rect = Rect::from_min_size(pos2(spec.cursor_x, spec.left_rect.top()), vec2(inner_w, spec.left_rect.height()));
    let mut resp_opt = None;
    let mut clicked = false;
    let mut ellipsized = false;
    ui.scope_builder(egui::UiBuilder::new().max_rect(slot_rect).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.set_clip_rect(spec.left_rect);
        let (resp, was_clicked) =
            ghost_action_button(ui, tokens, meta, spec.widget_id, spec.label, spec.command_id, spec.picker_open, spec.enabled, ZLayer::Workspace);
        ellipsized = meta.entries.last().is_some_and(|e| e.widget_id == spec.widget_id && e.ellipsized);
        resp_opt = Some(resp);
        clicked = was_clicked;
    });
    let Some(resp) = resp_opt else {
        return (None, false);
    };
    if !ellipsized {
        let tip_summary = if let Some(custom) = spec.tooltip_override {
            custom.to_owned()
        } else if spec.targets.len() == 1 {
            let target_title = crate::egui_shell::doc_sheet_title(doc, &spec.targets[0]).unwrap_or(spec.targets[0].as_str());
            format!("{}: {target_title}", spec.label)
        } else {
            format!("{} ({})", spec.label, spec.targets.len())
        };
        let _ = show_tooltip(
            &resp,
            tokens,
            TooltipSpec {
                title: spec.label,
                shortcut: None,
                summary: Some(&tip_summary),
                disabled_reason: (!spec.enabled).then(|| tr(spec.locale, "tooltip.disabled.close_dialog")),
            },
        );
    }
    (Some(resp.rect), clicked && spec.enabled)
}

fn clear_stale_result_link_popups(
    rs: &ResultSheet,
    enabled: bool,
    linked_sources: &[SheetId],
    linked_graphs: &[SheetId],
    bracket_targets: &[SheetId],
    state: &mut ResultsViewEguiState,
) {
    if (!enabled || linked_sources.len() <= 1) && state.source_picker_open_sheet.as_ref() == Some(&rs.id) {
        state.source_picker_open_sheet = None;
    }
    if (!enabled || linked_graphs.len() <= 1) && state.graph_picker_open_sheet.as_ref() == Some(&rs.id) {
        state.graph_picker_open_sheet = None;
    }
    if (!enabled || bracket_targets.len() <= 1) && state.brackets_picker_open_sheet.as_ref() == Some(&rs.id) {
        state.brackets_picker_open_sheet = None;
    }
}

fn handle_result_brackets_click(
    doc: &curvebook_doc::ProjectDocument,
    rs: &ResultSheet,
    bracket_targets: &[SheetId],
    brackets_open: bool,
    state: &mut ResultsViewEguiState,
    intents: &mut PendingUiIntents,
) {
    state.tab_overflow_open = false;
    state.source_picker_open_sheet = None;
    state.graph_picker_open_sheet = None;
    if bracket_targets.len() == 1 {
        state.brackets_picker_open_sheet = None;
        let target_gs_id = &bracket_targets[0];
        if let Some(gs) = doc.graph_sheet(target_gs_id) {
            intents.push(build_auto_add_brackets_intent(gs, rs, false));
            intents.push_engine("sheet.select", json!({ "sheet_id": target_gs_id.as_str() }));
        }
    } else {
        state.brackets_picker_open_sheet = (!brackets_open).then(|| rs.id.clone());
    }
}

struct ExcludedSourcePillLayout<'a> {
    sheet_id: &'a str,
    locale: &'a str,
    title: &'a str,
    label: String,
    font: FontId,
    natural_w: f32,
    scoped: usize,
    whole_source: usize,
}

impl<'a> ExcludedSourcePillLayout<'a> {
    fn prepare(ctx: &egui::Context, tokens: &Tokens, sheet_id: &'a str, locale: &'a str, scoped: usize, whole_source: usize) -> Option<Self> {
        if scoped == 0 {
            return None;
        }
        let m = tokens.metrics;
        let title = tr(locale, "results.excluded_source_cells");
        let label = format!("{title}: {scoped}");
        let font = FontId::proportional(m.font_ui_small_pt);
        let natural_w = ctx.fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), tokens.text_primary)).size().x + m.space_sm * 2.0;
        Some(Self { sheet_id, locale, title, label, font, natural_w, scoped, whole_source })
    }

    fn render(self, ui: &mut egui::Ui, tokens: &Tokens, left_rect: Rect, cursor_x: f32, gap: f32, meta: &mut FrameInspectMeta) -> f32 {
        let m = tokens.metrics;
        let rem_for_pill = (left_rect.right() - cursor_x).max(0.0);
        let pill_w = self.natural_w.min(rem_for_pill);
        if pill_w < 24.0 {
            return cursor_x;
        }
        let galley = ui.ctx().fonts_mut(|f| f.layout_no_wrap(self.label.clone(), self.font, tokens.text_primary));
        let pill_h = (galley.size().y + m.space_xs).max(20.0).min((left_rect.height() - 4.0).max(16.0));
        let pill_rect = Rect::from_min_size(pos2(cursor_x, left_rect.center().y - pill_h * 0.5), vec2(pill_w, pill_h));
        let pill_resp = ui.interact(pill_rect, Id::unique(("result.excluded_source_indicator", self.sheet_id)), Sense::hover());
        let pill_a11y = self.label.clone();
        pill_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, pill_a11y.clone()));
        paint_status_badge_in_rect(ui.painter(), pill_rect, tokens, StatusBadgeSpec::new(&self.label, StatusBadgeTone::Neutral));
        let base_tip = tr(self.locale, "results.excluded_source_tooltip");
        let tip_summary = if self.whole_source != self.scoped {
            format!("{base_tip}\n{}: {}", tr(self.locale, "results.excluded_source_table_total"), self.whole_source)
        } else {
            base_tip.to_owned()
        };
        let _ =
            show_tooltip(&pill_resp, tokens, TooltipSpec { title: self.title, shortcut: None, summary: Some(&tip_summary), disabled_reason: None });
        meta.record_response(
            ui,
            &pill_resp,
            FrameInspectEntryInput {
                widget_id: "result.excluded_source_indicator",
                role: "status",
                label: &self.label,
                command_id: None,
                value: Some(json!({ "scoped": self.scoped, "whole_source": self.whole_source })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized: pill_w + 0.5 < self.natural_w,
                full_label: (pill_w + 0.5 < self.natural_w).then_some(self.label.as_str()),
            },
        );
        pill_rect.right() + gap
    }
}

#[allow(clippy::too_many_arguments)]
fn render_result_bar_right_action(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    plot_ready_tab: Option<&ResultTab>,
    can_chain_analyze: bool,
    right_rect: Rect,
    right_desired: f32,
    min_elided_slot: f32,
    new_graph_lbl: &str,
    analyze_derived_lbl: &str,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if right_rect.width() + 0.5 < right_desired.min(min_elided_slot) {
        return;
    }
    let right_action = if let Some(tab) = plot_ready_tab {
        (
            "result.new_graph_from_tab",
            new_graph_lbl,
            "sheet.extractResultTab",
            "sheet.extractResultTab",
            json!({ "result_sheet_id": rs.id.as_str(), "tab_id": tab.id, "auto_graph": true }),
            true,
        )
    } else if can_chain_analyze {
        ("result.analyze_derived", analyze_derived_lbl, "ui.analyze.open", "ui.analyze.open", json!({ "sheet_id": rs.id.as_str() }), false)
    } else {
        return;
    };
    let (widget_id, label, tip_cmd, cmd_id, payload, is_engine) = right_action;
    let m = tokens.metrics;
    let right_inner_w =
        if right_desired > right_rect.width() { (right_rect.width() - m.space_lg).max(m.min_hit_target_pt) } else { right_rect.width() };
    let right_inner_rect = Rect::from_min_max(pos2((right_rect.right() - right_inner_w).max(right_rect.left()), right_rect.top()), right_rect.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(right_inner_rect).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        ui.set_clip_rect(right_rect);
        let (_, clicked) = ghost_action_button(ui, tokens, meta, widget_id, label, Some(tip_cmd), false, enabled, ZLayer::Workspace);
        if clicked {
            if is_engine {
                intents.push_engine(cmd_id, payload);
            } else {
                intents.push_ui(cmd_id, payload);
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_result_links_and_tab_bar(
    ui: &mut egui::Ui,
    app: &UiApp,
    rs: &ResultSheet,
    plot_ready_tab: Option<&ResultTab>,
    state: &mut ResultsViewEguiState,
    excluded_cache: &mut ExcludedCellCountCache,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    let locale = app.locale.as_str();
    let linked_sources = resolve_linked_source_sheets(doc, rs);
    let linked_graphs = resolve_linked_graphs(doc, rs);
    let (scoped_excluded, whole_source_excluded) = resolve_result_excluded_counts(doc, rs, app.mutation_seq(), excluded_cache);
    let bracket_targets = if rs.pairwise_comparisons.is_empty() { Vec::new() } else { resolve_bracket_target_graphs(doc, rs) };

    clear_stale_result_link_popups(rs, enabled, &linked_sources, &linked_graphs, &bracket_targets, state);
    let can_chain_analyze = rs.analyzable_data.is_some();
    if linked_sources.is_empty()
        && linked_graphs.is_empty()
        && bracket_targets.is_empty()
        && plot_ready_tab.is_none()
        && !can_chain_analyze
        && scoped_excluded == 0
    {
        return;
    }

    let m = tokens.metrics;
    let bar_h = m.min_toolbar_target_pt.max(m.min_hit_target_pt);
    let bar_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), bar_h)).1;
    ui.painter().rect_filled(bar_rect, CornerRadius::ZERO, tokens.header_bg);
    ui.painter().line_segment(
        [pos2(bar_rect.left(), bar_rect.bottom()), pos2(bar_rect.right(), bar_rect.bottom())],
        Stroke::new(m.stroke_thin_pt, tokens.divider),
    );

    let pad_h = m.space_sm;
    let gap = m.space_xs;
    let inner_rect = Rect::from_min_max(pos2(bar_rect.left() + pad_h, bar_rect.top()), pos2(bar_rect.right() - pad_h, bar_rect.bottom()));
    let body_font = FontId::proportional(m.font_ui_body_pt);
    let measure_ghost_w = |ctx: &egui::Context, text: &str| -> f32 {
        let g = ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), body_font.clone(), tokens.text_primary));
        (g.size().x + m.space_lg).max(m.min_hit_target_pt)
    };

    let src_lbl = tr(locale, "results.view_source_data");
    let graph_lbl = tr(locale, "results.view_graph");
    let brackets_lbl = tr(locale, "results.add_brackets_to_graph");
    let brackets_tip = tr(locale, "results.add_brackets_to_graph.tooltip");
    let new_graph_lbl = tr_or_fallback(locale, "results.new_graph_from_tab", "New Graph from Tab");
    let analyze_derived_lbl = tr_or_fallback(locale, "menu.analyze.analyze", "Analyze\u{2026}");

    let has_left = !linked_sources.is_empty() || !linked_graphs.is_empty() || !bracket_targets.is_empty() || scoped_excluded > 0;
    let min_elided_slot = m.min_hit_target_pt + m.space_lg;
    let right_desired = if plot_ready_tab.is_some() {
        measure_ghost_w(ui.ctx(), new_graph_lbl)
    } else if can_chain_analyze {
        measure_ghost_w(ui.ctx(), analyze_derived_lbl)
    } else {
        0.0
    };
    let right_w = if plot_ready_tab.is_none() && !can_chain_analyze {
        0.0
    } else if has_left {
        right_desired.min((inner_rect.width() * 0.45).max(min_elided_slot).min(inner_rect.width()))
    } else {
        inner_rect.width()
    };
    let left_w = if has_left { (inner_rect.width() - right_w - if right_w > 0.0 { gap } else { 0.0 }).max(0.0) } else { 0.0 };
    let left_rect = Rect::from_min_size(inner_rect.min, vec2(left_w, inner_rect.height()));
    let right_rect = Rect::from_min_max(pos2((inner_rect.right() - right_w).max(inner_rect.left()), inner_rect.top()), inner_rect.max);

    let mut src_anchor: Option<Rect> = None;
    let mut graph_anchor: Option<Rect> = None;
    let mut brackets_anchor: Option<Rect> = None;

    if has_left && left_rect.width() >= m.min_hit_target_pt {
        let src_open = state.source_picker_open_sheet.as_ref() == Some(&rs.id);
        let graph_open = state.graph_picker_open_sheet.as_ref() == Some(&rs.id);
        let brackets_open = state.brackets_picker_open_sheet.as_ref() == Some(&rs.id);
        let src_nat = if linked_sources.is_empty() { 0.0 } else { measure_ghost_w(ui.ctx(), src_lbl) };
        let graph_nat = if linked_graphs.is_empty() { 0.0 } else { measure_ghost_w(ui.ctx(), graph_lbl) };
        let excluded_pill = ExcludedSourcePillLayout::prepare(ui.ctx(), tokens, rs.id.as_str(), locale, scoped_excluded, whole_source_excluded);
        let pill_reserve = excluded_pill.as_ref().map_or(0.0, |p| p.natural_w.min((left_rect.width() * 0.45).max(min_elided_slot)) + gap);
        let buttons_budget = (left_rect.width() - pill_reserve).max(min_elided_slot);
        let brackets_nat = if bracket_targets.is_empty() { 0.0 } else { measure_ghost_w(ui.ctx(), brackets_lbl) };
        let btn_count = usize::from(!linked_sources.is_empty()) + usize::from(!linked_graphs.is_empty()) + usize::from(!bracket_targets.is_empty());
        let total_gaps = if btn_count > 1 { gap * ((btn_count - 1) as f32) } else { 0.0 };
        let total_nat = src_nat + graph_nat + brackets_nat + total_gaps;
        let slot_cap = if btn_count > 1 && total_nat > buttons_budget {
            ((buttons_budget - total_gaps) / (btn_count as f32)).max(min_elided_slot).min(buttons_budget)
        } else {
            buttons_budget
        };

        let mut cursor_x = left_rect.left();
        if !linked_sources.is_empty() {
            let (rect_opt, clicked) = render_result_link_button(
                ui,
                doc,
                tokens,
                ResultLinkButtonSpec {
                    widget_id: "result.view_source_data",
                    label: src_lbl,
                    command_id: Some("sheet.select"),
                    tooltip_override: None,
                    targets: &linked_sources,
                    natural_w: src_nat,
                    slot_cap_w: slot_cap,
                    cursor_x,
                    left_rect,
                    picker_open: src_open,
                    enabled,
                    locale,
                },
                meta,
            );
            if let Some(rect) = rect_opt {
                cursor_x = rect.right() + gap;
                src_anchor = Some(rect);
            }
            if clicked {
                state.tab_overflow_open = false;
                state.graph_picker_open_sheet = None;
                state.brackets_picker_open_sheet = None;
                if linked_sources.len() == 1 {
                    state.source_picker_open_sheet = None;
                    intents.push_engine("sheet.select", json!({ "sheet_id": linked_sources[0].as_str() }));
                } else {
                    state.source_picker_open_sheet = (!src_open).then(|| rs.id.clone());
                }
            }
        }

        if let Some(pill) = excluded_pill {
            cursor_x = pill.render(ui, tokens, left_rect, cursor_x, gap, meta);
        }

        let rem_for_graph = (left_rect.right() - cursor_x).max(0.0);
        if !linked_graphs.is_empty() && rem_for_graph + 0.5 >= graph_nat.min(min_elided_slot) {
            let (rect_opt, clicked) = render_result_link_button(
                ui,
                doc,
                tokens,
                ResultLinkButtonSpec {
                    widget_id: "result.view_graph",
                    label: graph_lbl,
                    command_id: Some("sheet.select"),
                    tooltip_override: None,
                    targets: &linked_graphs,
                    natural_w: graph_nat,
                    slot_cap_w: slot_cap,
                    cursor_x,
                    left_rect,
                    picker_open: graph_open,
                    enabled,
                    locale,
                },
                meta,
            );
            if let Some(rect) = rect_opt {
                cursor_x = rect.right() + gap;
                graph_anchor = Some(rect);
            }
            if clicked {
                state.tab_overflow_open = false;
                state.source_picker_open_sheet = None;
                state.brackets_picker_open_sheet = None;
                if linked_graphs.len() == 1 {
                    state.graph_picker_open_sheet = None;
                    intents.push_engine("sheet.select", json!({ "sheet_id": linked_graphs[0].as_str() }));
                } else {
                    state.graph_picker_open_sheet = (!graph_open).then(|| rs.id.clone());
                }
            }
        }

        let rem_for_brackets = (left_rect.right() - cursor_x).max(0.0);
        if !bracket_targets.is_empty() && rem_for_brackets + 0.5 >= brackets_nat.min(min_elided_slot) {
            let (rect_opt, clicked) = render_result_link_button(
                ui,
                doc,
                tokens,
                ResultLinkButtonSpec {
                    widget_id: "result.add_brackets_to_graph",
                    label: brackets_lbl,
                    command_id: Some("graph.addComparisonBrackets"),
                    tooltip_override: Some(brackets_tip),
                    targets: &bracket_targets,
                    natural_w: brackets_nat,
                    slot_cap_w: slot_cap,
                    cursor_x,
                    left_rect,
                    picker_open: brackets_open,
                    enabled,
                    locale,
                },
                meta,
            );
            brackets_anchor = rect_opt;
            if clicked {
                handle_result_brackets_click(doc, rs, &bracket_targets, brackets_open, state, intents);
            }
        }
    }

    render_result_bar_right_action(
        ui,
        rs,
        plot_ready_tab,
        can_chain_analyze,
        right_rect,
        right_desired,
        min_elided_slot,
        new_graph_lbl,
        analyze_derived_lbl,
        tokens,
        enabled,
        meta,
        intents,
    );

    if enabled
        && state.source_picker_open_sheet.as_ref() == Some(&rs.id)
        && linked_sources.len() > 1
        && let Some(anchor) = src_anchor
        && render_result_link_chooser_popup(
            ui.ctx(),
            doc,
            &rs.id,
            &linked_sources,
            anchor,
            tokens,
            locale,
            ResultLinkChooserSpec {
                area_salt: "egui_shell.result_links.source_picker",
                popup_widget_id: "popup.result.view_source_data",
                opt_widget_prefix: "result.view_source_data.opt",
                label: src_lbl,
            },
            meta,
            intents,
        )
    {
        state.source_picker_open_sheet = None;
    }

    if enabled
        && state.graph_picker_open_sheet.as_ref() == Some(&rs.id)
        && linked_graphs.len() > 1
        && let Some(anchor) = graph_anchor
        && render_result_link_chooser_popup(
            ui.ctx(),
            doc,
            &rs.id,
            &linked_graphs,
            anchor,
            tokens,
            locale,
            ResultLinkChooserSpec {
                area_salt: "egui_shell.result_links.graph_picker",
                popup_widget_id: "popup.result.view_graph",
                opt_widget_prefix: "result.view_graph.opt",
                label: graph_lbl,
            },
            meta,
            intents,
        )
    {
        state.graph_picker_open_sheet = None;
    }

    if enabled
        && state.brackets_picker_open_sheet.as_ref() == Some(&rs.id)
        && bracket_targets.len() > 1
        && let Some(anchor) = brackets_anchor
    {
        render_result_brackets_chooser_popup(ui.ctx(), doc, rs, &bracket_targets, anchor, tokens, locale, brackets_lbl, state, meta, intents);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_result_brackets_chooser_popup(
    ctx: &egui::Context,
    doc: &curvebook_doc::ProjectDocument,
    rs: &ResultSheet,
    bracket_targets: &[SheetId],
    anchor: Rect,
    tokens: &Tokens,
    locale: &str,
    brackets_lbl: &str,
    state: &mut ResultsViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let labels = disambiguated_sheet_choice_labels(doc, bracket_targets, locale);
    let wids: Vec<String> = bracket_targets.iter().map(|id| format!("result.add_brackets_to_graph.opt.{}", id.as_str())).collect();
    let entries: Vec<ActionMenuEntry<'_>> = bracket_targets
        .iter()
        .zip(labels.iter())
        .zip(wids.iter())
        .map(|((id, lbl), wid)| {
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(wid, lbl).command_id(Some("graph.addComparisonBrackets")).value(Some(json!({ "sheet_id": id.as_str() }))),
            )
        })
        .collect();
    let max_h = tokens.metrics.min_hit_target_pt * 10.0;
    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec::dropdown(
            Id::unique(("egui_shell.result_links.brackets_picker", rs.id.as_str())),
            "popup.result.add_brackets_to_graph",
            brackets_lbl,
            ActionMenuAnchor::Trigger(anchor),
        )
        .max_height(max_h),
        &entries,
    );
    if let Some(hit) = out.clicked_entry
        && let Some(target_gs_id) = bracket_targets.get(hit)
    {
        state.brackets_picker_open_sheet = None;
        if let Some(gs) = doc.graph_sheet(target_gs_id) {
            intents.push(build_auto_add_brackets_intent(gs, rs, false));
            intents.push_engine("sheet.select", json!({ "sheet_id": target_gs_id.as_str() }));
        }
    } else if out.dismissed {
        state.brackets_picker_open_sheet = None;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_result_tabs_overflow_popup(
    ctx: &egui::Context,
    strip_id: Id,
    sheet_id: &str,
    tokens: &Tokens,
    state: &mut ResultsViewEguiState,
    hidden_tabs: &[(usize, String, String)],
    active_idx: usize,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
) -> Option<usize> {
    let wids: Vec<String> = hidden_tabs.iter().map(|(_, tab_id, _)| format!("result.tab.overflow.{tab_id}")).collect();
    let entries: Vec<ActionMenuEntry<'_>> = hidden_tabs
        .iter()
        .zip(wids.iter())
        .map(|((idx, tab_id, title), wid)| {
            let selected = *idx == active_idx;
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(wid, title)
                    .selected(selected)
                    .value(Some(json!({ "selected": selected, "index": *idx, "tab_id": tab_id }))),
            )
        })
        .collect();

    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec::dropdown(
            Id::unique(("egui_shell.result_tabs.overflow", strip_id, sheet_id)),
            "popup.result.tabs.overflow",
            "More Tabs",
            ActionMenuAnchor::Trigger(anchor),
        )
        .max_height(256.0),
        &entries,
    );

    let mut picked_tab: Option<usize> = None;
    if let Some(hit) = out.clicked_entry
        && let Some((idx, _, _)) = hidden_tabs.get(hit)
    {
        picked_tab = Some(*idx);
        state.tab_overflow_open = false;
    } else if out.dismissed {
        state.tab_overflow_open = false;
    }
    picked_tab
}

pub(in crate::egui_shell) fn trigger_horizontal_line_comparison(
    doc: &curvebook_doc::ProjectDocument,
    mutation_seq: u64,
    sheet_id: &SheetId,
    state: &mut ResultsViewEguiState,
    locale: &str,
) {
    if state.compare_horizontal_open_sheet.as_ref() == Some(sheet_id) {
        state.compare_horizontal_open_sheet = None;
        return;
    }
    state.compare_horizontal_open_sheet = Some(sheet_id.clone());
    let needs_refresh = state.compare_horizontal_cached.as_ref().is_none_or(|c| &c.sheet_id != sheet_id || c.mutation_seq != mutation_seq);
    if !needs_refresh {
        return;
    }
    let title = tr_or_fallback(locale, "results.banner.compare_horizontal_title", "Null-Model Comparison (Horizontal Line)").to_owned();
    let readout = match curvebook_engine::services::compare_result_vs_horizontal_line(doc, sheet_id) {
        Ok(report) => {
            let mut detail_lines = Vec::new();
            for ds in report.per_dataset.iter().take(6) {
                let tag = match ds.classification {
                    curvebook_fit::HorizontalLineClassification::NotDistinguishableFromHorizontalLine => "Horizontal line wins",
                    curvebook_fit::HorizontalLineClassification::DistinctFromHorizontalLine => "Distinct from horizontal line",
                    curvebook_fit::HorizontalLineClassification::IncompleteOrUnboundedCurve => "Real trend / unbounded",
                    curvebook_fit::HorizontalLineClassification::NotApplicableInRobustMode => "Not applicable (Robust)",
                    curvebook_fit::HorizontalLineClassification::NotApplicableInPredictedYIrls => "Not applicable (Predicted-Y IRLS)",
                    curvebook_fit::HorizontalLineClassification::PrimaryFitDidNotConverge => "Did not converge",
                };
                detail_lines.push(format!("{} — {}: {}", ds.label, tag, ds.summary));
            }
            if report.per_dataset.len() > 6 {
                detail_lines.push(format!("+{} additional dataset(s)", report.per_dataset.len() - 6));
            }
            HorizontalLineReadout {
                sheet_id: sheet_id.clone(),
                mutation_seq,
                title,
                overall_summary: report.overall_summary,
                detail_lines,
                error_message: None,
            }
        }
        Err(err) => HorizontalLineReadout {
            sheet_id: sheet_id.clone(),
            mutation_seq,
            title,
            overall_summary: String::new(),
            detail_lines: Vec::new(),
            error_message: Some(err.to_string()),
        },
    };
    state.compare_horizontal_cached = Some(readout);
}

#[allow(clippy::too_many_arguments)]
pub(in crate::egui_shell) fn render_horizontal_line_comparison_popup(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    anchor_rect: Rect,
    above: bool,
    sheet_id: &SheetId,
    state: &mut ResultsViewEguiState,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) {
    let open_pass_id = Id::unique(("cmp_horiz_open_pass", sheet_id.as_str()));
    if !enabled || state.compare_horizontal_open_sheet.as_ref() != Some(sheet_id) {
        if state.compare_horizontal_open_sheet.as_ref() != Some(sheet_id) {
            ui.ctx().data_mut(|d| d.remove::<u64>(open_pass_id));
        }
        return;
    }
    let Some(readout) = state.compare_horizontal_cached.as_ref().filter(|c| &c.sheet_id == sheet_id).cloned() else {
        return;
    };
    let pop_w = (anchor_rect.width() - 16.0).clamp_or_lo(240.0, 560.0);
    let pop_x = anchor_rect.left() + 8.0;
    let (pivot, pop_pos) = if above {
        (egui::Align2::LEFT_BOTTOM, pos2(pop_x, (anchor_rect.top() - 4.0).max(48.0)))
    } else {
        (egui::Align2::LEFT_TOP, pos2(pop_x, anchor_rect.bottom() + 2.0))
    };

    let mut close_clicked = false;
    // popup-size-exempt: bounded diagnostic readout card (width clamped 240..560pt, viewport-constrained, non-menu popover)
    let area_resp = egui::Area::new(Id::unique(("results_compare_horizontal", sheet_id.as_str())))
        .order(egui::Order::Foreground)
        .pivot(pivot)
        .fixed_pos(pop_pos)
        .constrain_to(ui.ctx().content_rect().shrink(4.0))
        .show(ui.ctx(), |pop_ui| {
            let _frame_resp = egui::Frame::popup(pop_ui.style())
                .fill(tokens.panel_bg)
                .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
                .show(pop_ui, |inner_ui| {
                    inner_ui.set_width(pop_w);
                    inner_ui.horizontal(|hdr| {
                        let title_resp = hdr.label(
                            RichText::new(&readout.title)
                                .font(crate::egui_shell::fonts::section_heading_font_id(hdr.ctx(), tokens))
                                .color(tokens.text_strong),
                        );
                        meta.record_response(
                            hdr,
                            &title_resp,
                            FrameInspectEntryInput {
                                widget_id: "result.diagnostic_banner.compare_horizontal.title",
                                role: "heading",
                                label: &readout.title,
                                command_id: None,
                                value: None,
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::DropdownMenu,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                        hdr.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r_ui| {
                            let close_lbl = tr(tokens.locale, "btn.close");
                            let (_, close_alloc) =
                                r_ui.allocate_exact_size(egui::Vec2::splat(tokens.metrics.min_hit_target_pt), egui::Sense::click());
                            let close_resp = crate::egui_shell::ui_kit::paint_icon_button_named(
                                r_ui,
                                close_alloc,
                                crate::egui_shell::icons::IconId::X,
                                close_lbl,
                                close_lbl,
                                false,
                            );
                            meta.record_response(
                                r_ui,
                                &close_resp,
                                FrameInspectEntryInput {
                                    widget_id: "result.diagnostic_banner.compare_horizontal.close",
                                    role: "button",
                                    label: close_lbl,
                                    command_id: None,
                                    value: None,
                                    enabled: true,
                                    disabled_reason: None,
                                    z_layer: ZLayer::DropdownMenu,
                                    ellipsized: false,
                                    full_label: None,
                                },
                            );
                            close_clicked = close_resp.clicked();
                        });
                    });
                    if let Some(err) = &readout.error_message {
                        let err_resp = inner_ui.add(
                            egui::Label::new(
                                RichText::new(err)
                                    .size(tokens.metrics.font_ui_body_pt)
                                    .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                    .color(tokens.warning),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        meta.record_response(
                            inner_ui,
                            &err_resp,
                            FrameInspectEntryInput {
                                widget_id: "result.diagnostic_banner.compare_horizontal.error",
                                role: "status",
                                label: err,
                                command_id: None,
                                value: None,
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::DropdownMenu,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                    } else {
                        let sum_resp = inner_ui.label(
                            RichText::new(&readout.overall_summary)
                                .size(tokens.metrics.font_ui_body_pt)
                                .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                .color(tokens.text_primary),
                        );
                        meta.record_response(
                            inner_ui,
                            &sum_resp,
                            FrameInspectEntryInput {
                                widget_id: "result.diagnostic_banner.compare_horizontal.summary",
                                role: "status",
                                label: &readout.overall_summary,
                                command_id: None,
                                value: None,
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::DropdownMenu,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                        for (idx, line) in readout.detail_lines.iter().enumerate() {
                            let line_resp = inner_ui.label(
                                RichText::new(line)
                                    .size(tokens.metrics.font_ui_body_pt)
                                    .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                    .color(tokens.text_muted),
                            );
                            meta.record_response(
                                inner_ui,
                                &line_resp,
                                FrameInspectEntryInput {
                                    widget_id: &format!("result.diagnostic_banner.compare_horizontal.detail.{idx}"),
                                    role: "note",
                                    label: line,
                                    command_id: None,
                                    value: None,
                                    enabled: true,
                                    disabled_reason: None,
                                    z_layer: ZLayer::DropdownMenu,
                                    ellipsized: false,
                                    full_label: None,
                                },
                            );
                        }
                    }
                });
        });
    let cur_pass = ui.ctx().cumulative_pass_nr();
    let opened_this_pass = ui.ctx().data_mut(|d| {
        if let Some(p) = d.get_temp::<u64>(open_pass_id) {
            return p == cur_pass;
        }
        d.insert_temp(open_pass_id, cur_pass);
        true
    });
    let esc_pressed = !ui.ctx().egui_wants_keyboard_input() && ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    let outside_clicked = !opened_this_pass && area_resp.response.clicked_elsewhere();
    if close_clicked || esc_pressed || outside_clicked {
        state.compare_horizontal_open_sheet = None;
        ui.ctx().data_mut(|d| d.remove::<u64>(open_pass_id));
    }
}

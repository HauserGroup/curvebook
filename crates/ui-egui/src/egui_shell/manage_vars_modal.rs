//! `Manage Variables...` master-detail modal in `egui 0.37` (`R15.4`, `gui-layout-spec.md` §8.3).
//!
//! Synchronizes against `app.grid.variables_dialog` (`VariablesDialogState`), exposing filter chips,
//! role overrides, title/unit metadata editing, categorical level inline rename/merge,
//! explicit/frequency/alpha/drag ordering, reference level pinning, and single-commit
//! `PendingUiIntents` settlement.

use curvebook_doc::{
    CategoricalLevelSummary, DataSheet, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, SheetId, TableArchetype, VariableColumn,
    VariableRole, VariableSource,
};
use curvebook_math::SafeClamp;
use egui::{Align, Context, Layout, RichText, Ui, vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use super::form_ctx::{FormCtx, RadioItem};
use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{ModalFrameCtx, ModalShellSpec, choice_pill, show_modal_shell};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};

#[path = "manage_vars_levels.rs"]
mod levels;

use levels::{MvBtnMeta, MvFieldMeta, OrderedLevelsCacheEntry, record_mv_btn, record_mv_input, render_levels_inspector};

/// Filter tabs exposed in the `Manage Variables...` upper master list (`gui-layout-spec.md` §8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ManageVarsFilter {
    #[default]
    All,
    Categorical,
    Continuous,
    Calculated,
    Labels,
}

impl ManageVarsFilter {
    const ALL_FILTERS: [(Self, &str, &str); 5] = [
        (Self::All, "all", "All"),
        (Self::Categorical, "cat", "Categorical"),
        (Self::Continuous, "num", "Continuous"),
        (Self::Calculated, "calc", "Calculated"),
        (Self::Labels, "lbl", "Labels"),
    ];

    fn matches(self, var: &VariableColumn) -> bool {
        match self {
            Self::All => true,
            Self::Categorical => var.role == VariableRole::Categorical,
            Self::Continuous => var.role == VariableRole::Continuous,
            Self::Calculated => var.role == VariableRole::Calculated || matches!(var.source, VariableSource::Calculated { .. }),
            Self::Labels => var.role == VariableRole::Label,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecodePreviewCacheEntry {
    sheet_id: SheetId,
    mutation_seq: u64,
    col: usize,
    mappings: Vec<(String, String)>,
    result: Option<(usize, usize)>,
}

/// Persistent transient UI state for `render_manage_vars_modal`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManageVarsModalEguiState {
    pub target_sheet_id: Option<SheetId>,
    pub filter: ManageVarsFilter,
    pub selected_level: Option<String>,
    pub rename_draft: String,
    pub search_query: String,
    pub recode_from_draft: String,
    pub recode_to_draft: String,
    pub title_draft: String,
    pub unit_draft: String,
    pub dragging_level: Option<usize>,
    pub synced_sheet_col: Option<(SheetId, usize)>,
    pub synced_var_title: Option<String>,
    pub synced_level_key: Option<String>,
    pub compact_detail_tab: usize,
    pub session_undo_depth: Option<usize>,
    pub session_mutation_seq: Option<u64>,
    pub staged_title_unit_drafts: std::collections::BTreeMap<(SheetId, usize), (String, String)>,
    pub staged_level_renames: std::collections::BTreeMap<(SheetId, usize), Vec<(String, String)>>,
    ordered_levels_cache: Option<OrderedLevelsCacheEntry>,
    missing_counts_cache: Option<(SheetId, u64, std::sync::Arc<Vec<usize>>)>,
    recode_preview_cache: Option<RecodePreviewCacheEntry>,
}

#[derive(Clone, Copy)]
struct ManageVarsSheetCtx<'a> {
    ds: &'a DataSheet,
    mv: &'a MultipleVariablesTable,
    col: usize,
    mutation_seq: u64,
    tokens: &'a Tokens,
    decimal_separator: char,
}

fn cached_missing_counts(state: &mut ManageVarsModalEguiState, sheet: ManageVarsSheetCtx<'_>) -> std::sync::Arc<Vec<usize>> {
    if let Some((sid, seq, counts)) = state.missing_counts_cache.as_ref()
        && *sid == sheet.ds.id
        && *seq == sheet.mutation_seq
        && counts.len() == sheet.mv.variables.len()
    {
        return std::sync::Arc::clone(counts);
    }
    let counts = std::sync::Arc::new(sheet.mv.variables.iter().map(|var| var.cells.iter().filter(|c| c.is_empty() || c.excluded).count()).collect());
    state.missing_counts_cache = Some((sheet.ds.id.clone(), sheet.mutation_seq, std::sync::Arc::clone(&counts)));
    counts
}

fn cached_ordered_levels_with_blanks(
    state: &mut ManageVarsModalEguiState,
    sheet: ManageVarsSheetCtx<'_>,
    var: &VariableColumn,
) -> (std::sync::Arc<Vec<CategoricalLevelSummary>>, usize) {
    OrderedLevelsCacheEntry::get_or_compute(&mut state.ordered_levels_cache, sheet, var)
}

fn cached_ordered_levels(
    state: &mut ManageVarsModalEguiState,
    sheet: ManageVarsSheetCtx<'_>,
    var: &VariableColumn,
) -> std::sync::Arc<Vec<CategoricalLevelSummary>> {
    cached_ordered_levels_with_blanks(state, sheet, var).0
}

fn preview_recode_from_levels(levels: &[CategoricalLevelSummary], mappings: &[(String, String)]) -> (usize, usize) {
    let mut map: std::collections::HashMap<&str, &str> = std::collections::HashMap::with_capacity(mappings.len());
    for (from, to) in mappings {
        let from_t = from.trim();
        let to_t = to.trim();
        if from_t != to_t {
            map.entry(from_t).or_insert(to_t);
        }
    }
    let mut changed = 0usize;
    let mut resulting: std::collections::HashSet<&str> = std::collections::HashSet::with_capacity(levels.len());
    for lvl in levels {
        if let Some(&to_t) = map.get(lvl.level.as_str()) {
            changed += lvl.included_count + lvl.excluded_count;
            if !to_t.is_empty() {
                resulting.insert(to_t);
            }
        } else if !lvl.level.is_empty() {
            resulting.insert(lvl.level.as_str());
        }
    }
    (changed, resulting.len())
}

fn cached_recode_preview(
    state: &mut ManageVarsModalEguiState,
    sheet: ManageVarsSheetCtx<'_>,
    mappings: &[(String, String)],
) -> Option<(usize, usize)> {
    if let Some(cached) = state.recode_preview_cache.as_ref()
        && cached.sheet_id == sheet.ds.id
        && cached.mutation_seq == sheet.mutation_seq
        && cached.col == sheet.col
        && cached.mappings.as_slice() == mappings
    {
        return cached.result;
    }
    let res = sheet.mv.variables.get(sheet.col).map(|var| {
        let lvls = cached_ordered_levels(state, sheet, var);
        preview_recode_from_levels(&lvls, mappings)
    });
    state.recode_preview_cache = Some(RecodePreviewCacheEntry {
        sheet_id: sheet.ds.id.clone(),
        mutation_seq: sheet.mutation_seq,
        col: sheet.col,
        mappings: mappings.to_vec(),
        result: res,
    });
    res
}

fn manage_vars_revert_steps(app: &UiApp, state: &mut ManageVarsModalEguiState, consume: bool) -> usize {
    let undo_d = if consume { state.session_undo_depth.take() } else { state.session_undo_depth };
    let mut_s = if consume { state.session_mutation_seq.take() } else { state.session_mutation_seq };
    let undo_delta = undo_d.map_or(0, |d| app.session().undo_depth().saturating_sub(d));
    let mut_delta = mut_s.and_then(|s| usize::try_from(app.mutation_seq().saturating_sub(s)).ok()).unwrap_or(0);
    undo_delta.max(mut_delta).min(app.session().undo_depth())
}

fn upsert_level_rename(entries: &mut Vec<(String, String)>, from: &str, to: &str) {
    if let Some(existing) = entries.iter_mut().find(|(src, _)| src == from) {
        existing.1 = to.to_owned();
    } else {
        entries.push((from.to_owned(), to.to_owned()));
    }
}

impl ManageVarsModalEguiState {
    /// Merge the typed level rename and From/To recode boxes into `pairs`.
    ///
    /// Typing a level's own name back cancels its pending rename. A recode without a target would
    /// blank the level, so it only counts once the user presses Stage.
    fn merge_typed_recodes(&self, pairs: &mut Vec<(String, String)>) {
        if let Some(level) = self.selected_level.as_deref() {
            let renamed = self.rename_draft.trim();
            if renamed == level {
                pairs.retain(|(from, _)| from != level);
            } else if !renamed.is_empty() {
                upsert_level_rename(pairs, level, renamed);
            }
        }
        if let Some((from, to)) = self.typed_recode() {
            upsert_level_rename(pairs, from, to);
        }
    }

    /// The From/To recode boxes, once both are filled with different names.
    fn typed_recode(&self) -> Option<(&str, &str)> {
        let (from, to) = (self.recode_from_draft.trim(), self.recode_to_draft.trim());
        (!from.is_empty() && !to.is_empty() && from != to).then_some((from, to))
    }

    /// Keep the typed recodes of variable `key` while another variable is shown.
    fn stage_typed_recodes(&mut self, key: (SheetId, usize)) {
        let mut pairs = self.staged_level_renames.remove(&key).unwrap_or_default();
        self.merge_typed_recodes(&mut pairs);
        if !pairs.is_empty() {
            self.staged_level_renames.insert(key, pairs);
        }
        self.recode_from_draft.clear();
        self.recode_to_draft.clear();
    }

    /// Select `level` for editing, showing the rename already pending for it, if any.
    fn begin_level_rename(&mut self, key: &(SheetId, usize), level: &str) {
        self.synced_level_key = Some(level.to_owned());
        self.rename_draft = self
            .staged_level_renames
            .get(key)
            .and_then(|pairs| pairs.iter().find(|(from, _)| from == level))
            .map_or_else(|| level.to_owned(), |(_, to)| to.clone());
    }

    /// Stage the active variable's title/unit draft, or cancel its staged entry if cleared or
    /// typed back to the variable's current live title.
    fn sync_staged_title_unit_draft(&mut self, key: (SheetId, usize), live_title: Option<&str>) {
        let unchanged = live_title.is_some_and(|live| title_unit_draft_matches(live, &self.title_draft, &self.unit_draft));
        if self.title_draft.trim().is_empty() || unchanged {
            self.staged_title_unit_drafts.remove(&key);
        } else {
            self.staged_title_unit_drafts.insert(key, (self.title_draft.clone(), self.unit_draft.clone()));
        }
    }

    /// Reset all transient edit drafts, recode inputs, and filter/search state when the modal
    /// closes or switches to a different sheet (`CB-1928`).
    pub(crate) fn clear_transient_drafts(&mut self) {
        self.synced_sheet_col = None;
        self.synced_var_title = None;
        self.selected_level = None;
        self.synced_level_key = None;
        self.title_draft.clear();
        self.unit_draft.clear();
        self.rename_draft.clear();
        self.recode_from_draft.clear();
        self.recode_to_draft.clear();
        self.search_query.clear();
        self.filter = ManageVarsFilter::All;
        self.dragging_level = None;
        self.session_undo_depth = None;
        self.session_mutation_seq = None;
        self.staged_title_unit_drafts.clear();
        self.staged_level_renames.clear();
    }
}

fn stage_active_manage_var_title_draft(app: &UiApp, mv_ctx: Option<(&DataSheet, &MultipleVariablesTable)>, state: &mut ManageVarsModalEguiState) {
    let Some((ds, mv)) = mv_ctx else {
        return;
    };
    if ds.frozen {
        return;
    }
    let col = app.grid.variables_dialog.selected_column.unwrap_or(0).min(mv.variables.len().saturating_sub(1));
    state.sync_staged_title_unit_draft((ds.id.clone(), col), mv.variables.get(col).map(|v| v.title.as_str()));
    state.stage_typed_recodes((ds.id.clone(), col));
}

/// Build atomic commit commands for `Manage Variables` (`OK` / `Enter`) (`AUD-10-22`, `AUD-10-43`, `CB-1838`).
pub(super) fn build_manage_vars_ok_commands(app: &UiApp) -> Vec<(String, serde_json::Value)> {
    let mut cmds = Vec::new();
    let state = &app.egui_views.manage_vars_modal;
    let Some((ds, mv)) = active_mv_sheet(app, state) else {
        return cmds;
    };
    if ds.frozen {
        return cmds;
    }
    let col = app.grid.variables_dialog.selected_column.unwrap_or(0).min(mv.variables.len().saturating_sub(1));
    for ((sid, staged_col), (title_draft, unit_draft)) in &state.staged_title_unit_drafts {
        if sid != &ds.id || title_draft.trim().is_empty() {
            continue;
        }
        let next_title = combine_title_and_unit(title_draft, unit_draft);
        if mv.variables.get(*staged_col).is_some_and(|v| v.title != next_title && !title_unit_draft_matches(&v.title, title_draft, unit_draft)) {
            cmds.push((String::from("table.setTitles"), json!({ "sheet_id": ds.id.as_str(), "col": staged_col, "title": next_title })));
        }
    }
    let mut recodes_by_col: std::collections::BTreeMap<usize, Vec<(String, String)>> = std::collections::BTreeMap::new();
    for ((sid, staged_col), pairs) in &state.staged_level_renames {
        if sid != &ds.id {
            continue;
        }
        let target = recodes_by_col.entry(*staged_col).or_default();
        for (from, to) in pairs {
            upsert_level_rename(target, from, to);
        }
    }
    state.merge_typed_recodes(recodes_by_col.entry(col).or_default());
    for (staged_col, pairs) in app.grid.variables_dialog.all_staged_recodes_by_col() {
        let target = recodes_by_col.entry(staged_col).or_default();
        for (from, to) in pairs {
            upsert_level_rename(target, &from, &to);
        }
    }
    for (target_col, pairs) in recodes_by_col {
        if target_col >= mv.variables.len() || pairs.is_empty() {
            continue;
        }
        let mappings: Vec<serde_json::Value> = pairs.into_iter().map(|(from, to)| json!({ "from": from, "to": to })).collect();
        cmds.push((String::from("table.recodeLevels"), json!({ "sheet_id": ds.id.as_str(), "col": target_col, "mappings": mappings })));
    }
    cmds
}

fn split_title_and_unit(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_suffix(')')
        && let Some((name, unit)) = inner.rsplit_once(" (")
        && !name.is_empty()
    {
        return (name.trim().to_owned(), unit.trim().to_owned());
    }
    (trimmed.to_owned(), String::new())
}

/// Whether the name and unit fields still say what `live` shows in them, so spacing and empty brackets the
/// fields cannot show are left alone.
fn title_unit_draft_matches(live: &str, title_draft: &str, unit_draft: &str) -> bool {
    let (name, unit) = split_title_and_unit(live);
    name == title_draft.trim() && unit == unit_draft.trim()
}

fn combine_title_and_unit(name: &str, unit: &str) -> String {
    let n = name.trim();
    let u = unit.trim();
    if u.is_empty() { n.to_owned() } else { format!("{n} ({u})") }
}

fn active_mv_sheet<'a>(app: &'a UiApp, state: &ManageVarsModalEguiState) -> Option<(&'a DataSheet, &'a MultipleVariablesTable)> {
    let doc = app.document();
    let ds = state
        .target_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id))
        .filter(|s| matches!(s.archetype, TableArchetype::MultipleVariables(_)))
        .or_else(|| {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).filter(|s| matches!(s.archetype, TableArchetype::MultipleVariables(_)))
        })
        .or_else(|| doc.data_sheets.iter().find(|s| matches!(s.archetype, TableArchetype::MultipleVariables(_))))?;
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => Some((ds, mv)),
        _ => None,
    }
}

/// Render the master-detail `Manage Variables...` modal when `app.grid.variables_dialog.open` is true.
pub fn render_manage_vars_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut ManageVarsModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    if !app.grid.variables_dialog.open {
        state.target_sheet_id = None;
        state.clear_transient_drafts();
        return ModalCaptureReport::default();
    }
    if state.session_undo_depth.is_none() {
        state.session_undo_depth = Some(app.session().undo_depth());
    }
    if state.session_mutation_seq.is_none() {
        state.session_mutation_seq = Some(app.mutation_seq());
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape) {
        let steps = manage_vars_revert_steps(app, state, true);
        state.staged_title_unit_drafts.clear();
        state.staged_level_renames.clear();
        intents.push(UiIntent::CancelManageVariables { revert_steps: steps });
    }

    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "mv.vars.title");
    let viewport = ctx.content_rect();
    let max_w = (viewport.width() - 24.0).clamp_or_lo(300.0, 780.0);
    let max_h = (viewport.height() - 24.0).clamp_or_lo(240.0, 560.0);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let mv_ctx = active_mv_sheet(app, state);
    let inner_w = (max_w - 24.0).max(260.0);
    let mut spec = ModalShellSpec::new(egui::Id::unique("egui_shell_manage_vars_dialog"), "dialog.manage_variables", title);
    spec.min_size = egui::Vec2::new(inner_w, 0.0);
    spec.max_size = egui::Vec2::new(inner_w, max_h);
    spec.render_default_title = false;
    spec.header_bottom_space = 0.0;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |ui, meta, (state, intents)| {
            ui.set_width(inner_w);
            ui.horizontal(|hdr| {
                hdr.label(RichText::new(title).font(crate::egui_shell::fonts::title_font_id(hdr.ctx(), tokens)).color(tokens.text_strong));
                hdr.with_layout(Layout::right_to_left(Align::Center), |rhs| {
                    let close_lbl = tr(locale, "btn.close");
                    let (_, close_alloc) = rhs.allocate_exact_size(egui::Vec2::splat(tokens.metrics.min_hit_target_pt), egui::Sense::click());
                    let close_resp = super::ui_kit::paint_icon_button_named(
                        rhs,
                        close_alloc,
                        super::icons::IconId::X,
                        close_lbl,
                        "Close dialog (keeps already-applied live edits; use Cancel or Esc to revert)",
                        false,
                    );
                    FormCtx::modal(rhs, tokens, meta).record_modal_button(&close_resp, "mv_formula.vars.close", close_lbl, true);
                    if close_resp.clicked() {
                        state.session_undo_depth = None;
                        state.session_mutation_seq = None;
                        state.staged_title_unit_drafts.clear();
                        state.staged_level_renames.clear();
                        intents.push(UiIntent::CloseManageVariables);
                    }
                });
            });
            widgets::divider(ui);
        },
        |ui, _w, _h, meta, (state, intents)| {
            let body_h = (max_h - 92.0).max(120.0);
            if let Some((ds, mv)) = mv_ctx {
                let sel_col = app.grid.variables_dialog.selected_column.unwrap_or(0).min(mv.variables.len().saturating_sub(1));
                let col_changed = state.synced_sheet_col.as_ref() != Some(&(ds.id.clone(), sel_col));
                let live_title = mv.variables.get(sel_col).map(|v| v.title.as_str());
                if col_changed {
                    let sheet_changed = state.synced_sheet_col.as_ref().is_some_and(|(prev_sid, _)| prev_sid != &ds.id);
                    if sheet_changed {
                        state.clear_transient_drafts();
                    } else if let Some((prev_sid, prev_col)) = state.synced_sheet_col.clone()
                        && !ds.frozen
                    {
                        let prev_live = state.synced_var_title.clone();
                        state.sync_staged_title_unit_draft((prev_sid.clone(), prev_col), prev_live.as_deref());
                        state.stage_typed_recodes((prev_sid, prev_col));
                    }
                    state.synced_sheet_col = Some((ds.id.clone(), sel_col));
                    state.selected_level = None;
                    state.synced_level_key = None;
                    state.rename_draft.clear();
                    state.recode_from_draft.clear();
                    state.recode_to_draft.clear();
                    state.dragging_level = None;
                }
                if col_changed || state.synced_var_title.as_deref() != live_title {
                    state.synced_var_title = live_title.map(str::to_owned);
                    if let Some((staged_title, staged_unit)) = state.staged_title_unit_drafts.get(&(ds.id.clone(), sel_col)) {
                        state.title_draft.clone_from(staged_title);
                        state.unit_draft.clone_from(staged_unit);
                    } else if let Some(title) = live_title {
                        let (n, u) = split_title_and_unit(title);
                        state.title_draft = n;
                        state.unit_draft = u;
                    }
                }

                let sheet = ManageVarsSheetCtx {
                    ds,
                    mv,
                    col: sel_col,
                    mutation_seq: app.mutation_seq(),
                    tokens,
                    decimal_separator: app.locale_preset.decimal_separator,
                };
                let compact = inner_w < 540.0;
                if compact {
                    egui::ScrollArea::vertical()
                        .id_salt("mv_vars_compact_scroll")
                        .max_width(inner_w)
                        .max_height(body_h)
                        .auto_shrink([false, false])
                        .show(ui, |scroll_ui| {
                            let content_w = (inner_w - 18.0).max(200.0);
                            scroll_ui.set_max_width(content_w);
                            render_master_pane(scroll_ui, sheet, content_w, state, meta, intents);
                            scroll_ui.add_space(6.0);
                            widgets::divider(scroll_ui);
                            scroll_ui.add_space(6.0);
                            render_detail_pane(scroll_ui, app, sheet, body_h, state, meta, intents);
                        });
                } else {
                    let left_w = (inner_w * 0.35).clamp_or_lo(170.0, 240.0);
                    let right_w = (inner_w - left_w - 20.0).max(220.0);
                    ui.allocate_ui_with_layout(vec2(inner_w, body_h), Layout::left_to_right(Align::Min), |split_ui| {
                        split_ui.allocate_ui_with_layout(vec2(left_w, body_h), Layout::top_down(Align::Min), |left_ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("mv_vars_left_scroll")
                                .max_width(left_w)
                                .max_height(body_h)
                                .auto_shrink([false, false])
                                .show(left_ui, |inner| {
                                    let lw = (left_w - 16.0).max(140.0);
                                    inner.set_max_width(lw);
                                    render_master_pane(inner, sheet, lw, state, meta, intents);
                                });
                        });
                        split_ui.separator();
                        split_ui.allocate_ui_with_layout(vec2(right_w, body_h), Layout::top_down(Align::Min), |right_ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("mv_vars_right_scroll")
                                .max_width(right_w)
                                .max_height(body_h)
                                .auto_shrink([false, false])
                                .show(right_ui, |inner| {
                                    let rw = (right_w - 16.0).max(180.0);
                                    inner.set_max_width(rw);
                                    render_detail_pane(inner, app, sheet, body_h, state, meta, intents);
                                });
                        });
                    });
                }
            } else {
                ui.add_space(12.0);
                ui.label(RichText::new("Select a Multiple Variables sheet to inspect variables and categorical levels.").color(tokens.text_muted));
            }
        },
        |ui, meta, (state, intents)| {
            ui.add_space(6.0);
            widgets::divider(ui);
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |footer| {
                let ok_lbl = tr(locale, "btn.ok");
                let (ok_resp, ok_clicked) =
                    crate::egui_shell::ui_kit::primary_button(footer, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(ok_lbl));
                if let Some(r) = ok_resp.as_ref() {
                    FormCtx::modal(footer, tokens, meta).record_modal_button(r, "modal.ok", ok_lbl, true);
                }
                if ok_clicked {
                    stage_active_manage_var_title_draft(app, mv_ctx, state);
                    intents.push(UiIntent::DialogButtonAction { action: String::from("__manage_vars_ok") });
                }
                footer.add_space(tokens.metrics.space_md);
                let cancel_lbl = tr(locale, "btn.cancel");
                let (cancel_resp, cancel_clicked) =
                    crate::egui_shell::ui_kit::secondary_button(footer, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
                if let Some(r) = cancel_resp.as_ref() {
                    FormCtx::modal(footer, tokens, meta).record_modal_button(r, "modal.cancel", cancel_lbl, true);
                }
                if cancel_clicked {
                    let steps = manage_vars_revert_steps(app, state, true);
                    state.staged_title_unit_drafts.clear();
                    state.staged_level_renames.clear();
                    intents.push(UiIntent::CancelManageVariables { revert_steps: steps });
                }
            });
        },
    );

    let (state, intents) = shared;
    let cur_var =
        mv_ctx.and_then(|(_, mv)| mv.variables.get(app.grid.variables_dialog.selected_column.unwrap_or(0).min(mv.variables.len().saturating_sub(1))));
    let manage_vars_clean = manage_vars_revert_steps(app, state, false) == 0
        && state.staged_title_unit_drafts.is_empty()
        && state.staged_level_renames.is_empty()
        && [state.recode_from_draft.as_str(), state.recode_to_draft.as_str(), state.rename_draft.as_str()].iter().all(|s| s.trim().is_empty())
        && cur_var.is_none_or(|var| title_unit_draft_matches(&var.title, &state.title_draft, &state.unit_draft));
    if out.backdrop_clicked && manage_vars_clean && !egui::Popup::is_any_open(ctx) {
        let _ = manage_vars_revert_steps(app, state, true);
        let _ = super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents);
        intents.push(UiIntent::CancelManageVariables { revert_steps: 0 });
    } else if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Enter)
    {
        stage_active_manage_var_title_draft(app, mv_ctx, state);
        intents.push(UiIntent::DialogButtonAction { action: String::from("__manage_vars_ok") });
    }
    out.capture
}

fn render_master_pane(
    ui: &mut Ui,
    sheet: ManageVarsSheetCtx<'_>,
    avail_w: f32,
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { ds, mv, col: sel_col, tokens, .. } = sheet;
    ui.label(RichText::new("Variables").strong().color(tokens.text_primary));
    let sr = super::ui_kit::input_border_scope(ui, tokens, |ui| {
        ui.add(super::ui_kit::singleline_text_edit(&mut state.search_query).hint_text("Search variables").desired_width(avail_w))
    });
    sr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SearchInput, true, "Search variables"));
    FormCtx::modal(ui, tokens, meta).record_modal(
        &sr,
        "mv_formula.vars.search",
        "searchbox",
        "Search variables",
        Some(state.search_query.clone()),
        true,
    );

    ui.add_space(tokens.metrics.space_xs);
    let filter_items = ManageVarsFilter::ALL_FILTERS
        .into_iter()
        .map(|(filter_kind, slug, label)| RadioItem::new(format!("mv_formula.vars.filter.{slug}"), label, filter_kind));
    if let Some(picked) = FormCtx::modal(ui, tokens, meta).radio_grid(filter_items, |f| *f == state.filter) {
        state.filter = picked;
    }
    ui.add_space(tokens.metrics.space_xs);

    let missing_counts = cached_missing_counts(state, sheet);
    let q_low = state.search_query.trim().to_lowercase();
    let filtered_indices: Vec<usize> = mv
        .variables
        .iter()
        .enumerate()
        .filter(|(_, var)| state.filter.matches(var) && (q_low.is_empty() || var.title.to_lowercase().contains(&q_low)))
        .map(|(idx, _)| idx)
        .collect();

    egui::ScrollArea::vertical().id_salt("mv_vars_master_list").auto_shrink([false, false]).show_rows(
        ui,
        24.0,
        filtered_indices.len(),
        |ui, row_range| {
            for &idx in &filtered_indices[row_range] {
                let Some(var) = mv.variables.get(idx) else {
                    continue;
                };
                let selected = idx == sel_col;
                let role_tag = match (&var.source, var.role) {
                    (VariableSource::Calculated { .. }, _) => "FX=",
                    (_, VariableRole::Continuous) => "NUM",
                    (_, VariableRole::Categorical) => "CAT",
                    (_, VariableRole::Label) => "LBL",
                    (_, VariableRole::Calculated) => "FX=",
                };
                let missing = missing_counts.get(idx).copied().unwrap_or(0);
                let text = if var.role_inferred && !matches!(var.source, VariableSource::Calculated { .. }) {
                    format!("[Auto·{role_tag}] {} ({missing} miss)", var.title)
                } else {
                    format!("[{role_tag}] {} ({missing} miss)", var.title)
                };
                let resp = ui.add_sized(
                    vec2(avail_w, 24.0),
                    crate::egui_shell::ui_kit::egui_button(
                        ui,
                        RichText::new(&text).color(if selected { tokens.text_strong } else { tokens.text_primary }),
                        crate::egui_shell::ui_kit::ButtonRole::Toggle,
                        selected,
                    ),
                );
                let wid = format!("mv_formula.vars.col.{idx}");
                FormCtx::modal(ui, tokens, meta).record_modal_button(&resp, &wid, &text, true);
                if resp.clicked() {
                    intents.push(UiIntent::SelectManageVarColumn { sheet_id: ds.id.clone(), column: idx });
                }
            }
        },
    );
}

fn render_detail_pane(
    ui: &mut Ui,
    app: &UiApp,
    sheet: ManageVarsSheetCtx<'_>,
    body_h: f32,
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { mv, col, tokens, .. } = sheet;
    let Some(var) = mv.variables.get(col) else {
        ui.label(tr(normalize_locale(&app.locale), "mv.vars.none_selected"));
        return;
    };
    let vd = &app.grid.variables_dialog;
    let tight_h = body_h < 380.0;

    ui.label(RichText::new(format!("Variable Detail · {}", var.title)).strong().color(tokens.text_primary));
    if tight_h {
        ui.horizontal_wrapped(|trow| {
            for (idx, slug, lbl) in [(0usize, "levels", "Role & Levels"), (1, "recode", "Bulk Recode")] {
                let r = choice_pill(trow, tokens, lbl, state.compact_detail_tab == idx, true);
                FormCtx::modal(trow, tokens, meta).record_modal_button(&r, &format!("mv_formula.vars.detail_tab.{slug}"), lbl, true);
                if r.clicked() {
                    state.compact_detail_tab = idx;
                }
            }
        });
    }
    ui.add_space(if tight_h { tokens.metrics.space_xxs } else { tokens.metrics.space_xs });

    let show_primary = !tight_h || state.compact_detail_tab == 0;
    let show_recode = !tight_h || state.compact_detail_tab == 1;

    if show_primary {
        render_detail_metadata_and_role_section(ui, sheet, var, tight_h, state, meta, intents);

        ui.add_space(if tight_h { tokens.metrics.space_xs } else { tokens.metrics.space_md });
        widgets::divider(ui);
        ui.add_space(if tight_h { tokens.metrics.space_xxs } else { tokens.metrics.space_sm });

        render_detail_level_ordering_section(ui, LevelOrderingDetailCtx { sheet, var, vd, tight_h }, state, meta, intents);

        if !tight_h {
            ui.add_space(8.0);
            widgets::divider(ui);
            ui.add_space(6.0);
        }
    }

    if show_recode {
        render_detail_bulk_recode_section(ui, sheet, vd, state, meta, intents);
    }
}

fn render_detail_metadata_and_role_section(
    ui: &mut Ui,
    sheet: ManageVarsSheetCtx<'_>,
    var: &curvebook_doc::VariableColumn,
    tight_h: bool,
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { ds, mv, col, tokens, decimal_separator, .. } = sheet;
    let is_calc = matches!(var.source, VariableSource::Calculated { .. });

    // Title & Unit metadata editing.
    let name_w = if tight_h { 92.0 } else { 120.0 };
    let unit_w = if tight_h { 64.0 } else { 82.0 };
    let frozen_reason = ds.frozen.then_some("Table is frozen");
    ui.horizontal_wrapped(|row| {
        row.label("Name:");
        let nr = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.title_draft).hint_text("Variable name").desired_width(name_w))
        });
        record_mv_input(
            row,
            &nr,
            tokens,
            meta,
            MvFieldMeta {
                wid: "mv_formula.vars.title_input",
                label: "Variable Name",
                text: &state.title_draft,
                enabled: !ds.frozen,
                disabled_reason: frozen_reason,
            },
        );
        row.label("Unit:");
        let ur = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.unit_draft).hint_text("e.g. uM, mg/kg").desired_width(unit_w))
        });
        record_mv_input(
            row,
            &ur,
            tokens,
            meta,
            MvFieldMeta {
                wid: "mv_formula.vars.unit_input",
                label: "Variable Unit",
                text: &state.unit_draft,
                enabled: !ds.frozen,
                disabled_reason: frozen_reason,
            },
        );
        if !ds.frozen && (nr.changed() || ur.changed()) {
            state.sync_staged_title_unit_draft((ds.id.clone(), col), mv.variables.get(col).map(|v| v.title.as_str()));
        }
        let apply_lbl = "Save";
        let can_save = !ds.frozen && !state.title_draft.trim().is_empty();
        let save_reason = frozen_reason.or_else(|| (!can_save).then_some("Enter a variable name"));
        let ar = row
            .add_enabled(can_save, crate::egui_shell::ui_kit::egui_button(row, apply_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        record_mv_btn(
            row,
            &ar,
            tokens,
            meta,
            MvBtnMeta { wid: "mv_formula.vars.meta.apply", label: apply_lbl, enabled: can_save, disabled_reason: save_reason },
        );
        if ar.clicked() {
            let next_title = combine_title_and_unit(&state.title_draft, &state.unit_draft);
            state.staged_title_unit_drafts.remove(&(ds.id.clone(), col));
            if !next_title.is_empty() && !title_unit_draft_matches(&var.title, &state.title_draft, &state.unit_draft) {
                intents.push_exec(curvebook_engine::EngineCommand::TableSetTitles(curvebook_engine::cmd::table::SetTitlesParams {
                    sheet_id: ds.id.as_str().to_owned(),
                    x_title: None,
                    row_factor_title: None,
                    column_factor_title: None,
                    titles: None,
                    start_col: None,
                    title: Some(next_title),
                    col: Some(col),
                    row_titles: None,
                }));
            }
        }
    });

    ui.add_space(if tight_h { tokens.metrics.space_xxs } else { tokens.metrics.space_sm });
    // Role + Auto checkbox (`table.setVariableRole`).
    ui.horizontal_wrapped(|row| {
        row.label("Role:");
        let auto_checked = var.role_inferred && !is_calc;
        let auto_en = if ds.frozen {
            ControlEnablement::disabled("Table is frozen.")
        } else if is_calc {
            ControlEnablement::disabled("Calculated variables always use the Calculated role.")
        } else {
            ControlEnablement::enabled()
        };
        if FormCtx::modal(row, tokens, meta).modal_checkbox("mv_formula.vars.lock_toggle", "Auto", auto_checked, &auto_en) {
            let target_role = if !auto_checked {
                "auto"
            } else {
                match var.role {
                    VariableRole::Categorical => "categorical",
                    VariableRole::Label => "label",
                    VariableRole::Continuous | VariableRole::Calculated => "continuous",
                }
            };
            intents.push_variable_role(&ds.id, col, target_role, decimal_separator);
        }
        let role_reason = frozen_reason.or_else(|| is_calc.then_some("Calculated variables always use the Calculated role"));
        for (role_kind, slug, label) in [
            (VariableRole::Continuous, "continuous", "Continuous (NUM)"),
            (VariableRole::Categorical, "categorical", "Categorical (CAT)"),
            (VariableRole::Label, "label", "Label (LBL)"),
        ] {
            let active = var.role == role_kind;
            let role_en = !ds.frozen && !is_calc;
            let rr = choice_pill(row, tokens, label, active, role_en);
            let wid = format!("mv_formula.vars.role.{slug}");
            record_mv_btn(row, &rr, tokens, meta, MvBtnMeta { wid: &wid, label, enabled: role_en, disabled_reason: role_reason });
            if rr.clicked() {
                intents.push_variable_role(&ds.id, col, slug, decimal_separator);
            }
        }
    });

    if let VariableSource::Calculated { formula, .. } = &var.source {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|row| {
            row.label(RichText::new(format!("FX= {formula}")).monospace().color(tokens.role_fx));
            let (fr, fr_clicked) =
                crate::egui_shell::ui_kit::secondary_button(row, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new("Edit Formula"));
            if let Some(r) = fr.as_ref() {
                FormCtx::modal(row, tokens, meta).record_modal_button(r, "mv_formula.vars.edit_formula", "Edit Formula", true);
            }
            if fr_clicked {
                intents.push(UiIntent::CloseManageVariables);
                intents.push_ui("ui.table.openFormulaBar", json!({ "sheet_id": ds.id.as_str(), "col": col }));
            }
        });
    }
}

struct LevelOrderingDetailCtx<'a> {
    sheet: ManageVarsSheetCtx<'a>,
    var: &'a curvebook_doc::VariableColumn,
    vd: &'a crate::grid_view::VariablesDialogState,
    tight_h: bool,
}

fn render_detail_level_ordering_section(
    ui: &mut Ui,
    ctx: LevelOrderingDetailCtx<'_>,
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let LevelOrderingDetailCtx { sheet, var, vd, tight_h } = ctx;
    let ManageVarsSheetCtx { ds, col, tokens, .. } = sheet;
    let frozen_reason = ds.frozen.then_some("Table is frozen");
    // Level Ordering & Reference Level Controls.
    ui.label(RichText::new("Categorical Level Ordering & Reference Pin").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (slug, kind, label) in [
            ("entry", LevelOrderKind::EntryOrder, "Entry Order"),
            ("alpha", LevelOrderKind::Alphabetical, "A–Z"),
            ("freq_desc", LevelOrderKind::FrequencyDescending, "Freq ↓"),
            ("freq_asc", LevelOrderKind::FrequencyAscending, "Freq ↑"),
        ] {
            let active = std::mem::discriminant(&vd.level_order.order) == std::mem::discriminant(&kind);
            let r = choice_pill(row, tokens, label, active, !ds.frozen);
            let wid = format!("mv_formula.vars.order.{slug}");
            record_mv_btn(row, &r, tokens, meta, MvBtnMeta { wid: &wid, label, enabled: !ds.frozen, disabled_reason: frozen_reason });
            if r.clicked() {
                intents.push(UiIntent::ApplyManageVarOrder {
                    sheet_id: ds.id.clone(),
                    column: col,
                    order: LevelOrderSpec { order: kind, reversed: vd.level_order.reversed },
                    reference_level: None,
                });
            }
        }
        let rev_lbl = tr(tokens.locale, "mv.vars.reverse_order");
        let rev_en = if ds.frozen { ControlEnablement::disabled("Table is frozen.") } else { ControlEnablement::enabled() };
        if FormCtx::modal(row, tokens, meta).modal_checkbox("mv_formula.vars.order.reversed", rev_lbl, vd.level_order.reversed, &rev_en) {
            intents.push(UiIntent::ApplyManageVarOrder {
                sheet_id: ds.id.clone(),
                column: col,
                order: LevelOrderSpec { order: vd.level_order.order.clone(), reversed: !vd.level_order.reversed },
                reference_level: None,
            });
        }
        let apply_ord_lbl = tr(tokens.locale, "mv.vars.apply_order");
        let apply_ord = row.add_enabled(
            !ds.frozen,
            crate::egui_shell::ui_kit::egui_button(row, apply_ord_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
        );
        record_mv_btn(
            row,
            &apply_ord,
            tokens,
            meta,
            MvBtnMeta { wid: "mv_formula.vars.order.apply", label: apply_ord_lbl, enabled: !ds.frozen, disabled_reason: frozen_reason },
        );
        if apply_ord.clicked() {
            intents.push(UiIntent::ApplyManageVarOrder {
                sheet_id: ds.id.clone(),
                column: col,
                order: vd.level_order.clone(),
                reference_level: None,
            });
        }
    });

    ui.add_space(if tight_h { tokens.metrics.space_xxs } else { tokens.metrics.space_xs });
    let (live_levels, blank_count) = cached_ordered_levels_with_blanks(state, sheet, var);
    render_levels_inspector(ui, sheet, &live_levels, blank_count, state, meta, intents);
}

fn render_detail_bulk_recode_section(
    ui: &mut Ui,
    sheet: ManageVarsSheetCtx<'_>,
    vd: &crate::grid_view::VariablesDialogState,
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { ds, tokens, .. } = sheet;
    let frozen_reason = ds.frozen.then_some("Table is frozen");
    // Bulk Recode & Merge staging.
    ui.label(RichText::new("Stage Level Rename / Merge").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        row.label("From:");
        let rf = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.recode_from_draft).hint_text("Old level").desired_width(92.0))
        });
        record_mv_input(
            row,
            &rf,
            tokens,
            meta,
            MvFieldMeta {
                wid: "mv_formula.vars.recode_from.input",
                label: "Recode From",
                text: &state.recode_from_draft,
                enabled: !ds.frozen,
                disabled_reason: frozen_reason,
            },
        );
        row.label("To:");
        let rt = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.recode_to_draft).hint_text("New level").desired_width(92.0))
        });
        record_mv_input(
            row,
            &rt,
            tokens,
            meta,
            MvFieldMeta {
                wid: "mv_formula.vars.recode_to.input",
                label: "Recode To",
                text: &state.recode_to_draft,
                enabled: !ds.frozen,
                disabled_reason: frozen_reason,
            },
        );
        let stage_lbl = tr(tokens.locale, "mv.vars.stage_btn");
        let can_stage = !ds.frozen && !state.recode_from_draft.trim().is_empty();
        let stage_reason = frozen_reason.or_else(|| (!can_stage).then_some("Enter an existing level name to recode"));
        let stage_r = row
            .add_enabled(can_stage, crate::egui_shell::ui_kit::egui_button(row, stage_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        record_mv_btn(
            row,
            &stage_r,
            tokens,
            meta,
            MvBtnMeta { wid: "mv_formula.vars.recode_stage", label: stage_lbl, enabled: can_stage, disabled_reason: stage_reason },
        );
        if stage_r.clicked() {
            intents.push(UiIntent::StageManageVarRecode { from: (state.recode_from_draft.trim()).into(), to: (state.recode_to_draft.trim()).into() });
            state.recode_from_draft.clear();
            state.recode_to_draft.clear();
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        let pending_draft_from = state.recode_from_draft.trim().to_owned();
        let pending_draft_to = state.recode_to_draft.trim().to_owned();
        let has_pending_draft = state.typed_recode().is_some();
        // Recodes typed earlier and kept while another variable was shown (`stage_typed_recodes`).
        let key = (ds.id.clone(), sheet.col);
        let has_staged = !vd.recode_mappings.is_empty() || state.staged_level_renames.get(&key).is_some_and(|pairs| !pairs.is_empty());
        let can_apply = !ds.frozen && (has_staged || has_pending_draft);
        let can_clear = !ds.frozen && (has_staged || !pending_draft_from.is_empty() || !pending_draft_to.is_empty());
        let apply_reason = frozen_reason.or_else(|| (!can_apply).then_some("Stage or enter at least one recode mapping first"));
        let clear_reason = frozen_reason.or_else(|| (!can_clear).then_some("No staged or typed recode mapping to clear"));
        let clear_r =
            row.add_enabled(can_clear, crate::egui_shell::ui_kit::egui_button(row, "Clear", crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        record_mv_btn(
            row,
            &clear_r,
            tokens,
            meta,
            MvBtnMeta { wid: "mv_formula.vars.recode_clear", label: "Clear", enabled: can_clear, disabled_reason: clear_reason },
        );
        if clear_r.clicked() {
            state.recode_from_draft.clear();
            state.recode_to_draft.clear();
            if state.staged_level_renames.remove(&key).is_some() {
                state.synced_level_key = None;
            }
            intents.push(UiIntent::ClearManageVarRecodes);
        }
        let mut apply_spec = crate::egui_shell::ui_kit::ButtonSpec::new("Apply Recodes").with_enabled(can_apply);
        apply_spec.disabled_reason = apply_reason;
        apply_spec.z_layer = crate::inspect::ZLayer::ModalDialog;
        apply_spec.tooltip_mode = crate::egui_shell::ui_kit::TooltipMode::ModalAlwaysOpen;
        let (apply_r, apply_clicked) = crate::egui_shell::ui_kit::secondary_button(row, tokens, None, apply_spec);
        if let Some(r) = apply_r.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal_entry(
                r,
                crate::egui_shell::FrameInspectEntryInput::new("mv_formula.vars.recode_apply", "button", "Apply Recodes")
                    .enabled(can_apply)
                    .disabled_reason(apply_reason),
            );
        }
        if apply_clicked {
            for (from, to) in state.staged_level_renames.remove(&key).unwrap_or_default() {
                if !vd.recode_mappings.iter().any(|(staged, _)| *staged == from) {
                    intents.push(UiIntent::StageManageVarRecode { from, to });
                }
            }
            if has_pending_draft {
                intents.push(UiIntent::StageManageVarRecode { from: pending_draft_from, to: pending_draft_to });
                state.recode_from_draft.clear();
                state.recode_to_draft.clear();
            }
            intents.push(UiIntent::ApplyManageVarRecodes { sheet_id: ds.id.clone() });
        }
        let mut preview_mappings = state.staged_level_renames.get(&key).cloned().unwrap_or_default();
        for (from, to) in &vd.recode_mappings {
            upsert_level_rename(&mut preview_mappings, from, to);
        }
        if let Some((from, to)) = state.typed_recode() {
            upsert_level_rename(&mut preview_mappings, from, to);
        }
        let preview_txt = if preview_mappings.is_empty() {
            String::from("No staged recodes")
        } else {
            let summary = preview_mappings.iter().map(|(f, t)| format!("{f} -> {t}")).collect::<Vec<_>>().join(", ");
            match cached_recode_preview(state, sheet, &preview_mappings) {
                Some((n, lvl_count)) => format!("{summary} ({n} cells, {lvl_count} levels)"),
                None => summary,
            }
        };
        let pr = row.label(RichText::new(&preview_txt).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        FormCtx::modal(row, tokens, meta).record_modal(&pr, "mv_formula.vars.recode_preview", "label", &preview_txt, Some(preview_txt.clone()), true);
    });
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableRole};

    use super::*;

    #[test]
    fn switching_variables_retains_single_level_rename_and_ok_emits_recodes_for_both_cb1838() {
        let mut mv = MultipleVariablesTable::new(2, 2).expect("mv");
        mv.variables[0].title = String::from("Sex");
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[0].cells = vec![Cell::text("M"), Cell::text("F")].into();
        mv.variables[1].title = String::from("Arm");
        mv.variables[1].lock_role(VariableRole::Categorical);
        mv.variables[1].cells = vec![Cell::text("Ctrl"), Cell::text("Drug")].into();
        let mut doc = ProjectDocument::new("ManageVars").expect("doc");
        let sid = SheetId::new("mv-1");
        doc.add_data_sheet(DataSheet::new(sid.clone(), "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");
        doc.active_sheet_id = Some(sid.clone());
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let ds_snapshot = app.document().data_sheet(&sid).expect("ds").clone();
        app.grid.variables_dialog.open_for_column(&ds_snapshot, 0);

        // Rename "M" -> "Male" on variable 0, stage on switch to variable 1, then rename "Ctrl" -> "Control" on variable 1.
        let mut state = ManageVarsModalEguiState {
            target_sheet_id: Some(sid.clone()),
            selected_level: Some(String::from("M")),
            rename_draft: String::from("Male"),
            ..Default::default()
        };
        let mv_ref = active_mv_sheet(&app, &state);
        stage_active_manage_var_title_draft(&app, mv_ref, &mut state);
        app.grid.variables_dialog.open_for_column(&ds_snapshot, 1);
        state.selected_level = Some(String::from("Ctrl"));
        state.rename_draft = String::from("Control");
        app.egui_views.manage_vars_modal = state;

        let cmds = build_manage_vars_ok_commands(&app);
        assert!(
            cmds.iter().any(|(id, p)| id == "table.recodeLevels" && p["col"] == 0 && p["mappings"] == json!([{ "from": "M", "to": "Male" }])),
            "expected recodeLevels for previously edited variable 0; got {cmds:?}"
        );
        assert!(
            cmds.iter().any(|(id, p)| id == "table.recodeLevels" && p["col"] == 1 && p["mappings"] == json!([{ "from": "Ctrl", "to": "Control" }])),
            "expected recodeLevels for active variable 1; got {cmds:?}"
        );
        for (cmd_id, params) in cmds {
            app.execute_command(&cmd_id, params).expect("apply recode");
        }
        let ds_after = app.document().data_sheet(&sid).expect("ds after");
        assert_eq!(ds_after.cell(curvebook_doc::CellCoord::new(0, 0, 0)), Some(&Cell::text("Male")));
        assert_eq!(ds_after.cell(curvebook_doc::CellCoord::new(0, 1, 0)), Some(&Cell::text("Control")));
    }

    #[test]
    fn cb_1928_uncommitted_recode_draft_commits_on_ok_and_clears_on_sheet_change() {
        let mut mv1 = MultipleVariablesTable::new(1, 2).expect("mv1");
        mv1.variables[0].title = String::from("Group");
        mv1.variables[0].lock_role(VariableRole::Categorical);
        mv1.variables[0].cells = vec![Cell::text("Old"), Cell::text("Keep")].into();
        let mut mv2 = MultipleVariablesTable::new(1, 2).expect("mv2");
        mv2.variables[0].title = String::from("Dose");
        mv2.variables[0].lock_role(VariableRole::Categorical);
        mv2.variables[0].cells = vec![Cell::text("Low"), Cell::text("High")].into();
        let mut doc = ProjectDocument::new("CB1928").expect("doc");
        let sid1 = SheetId::new("mv-1");
        let sid2 = SheetId::new("mv-2");
        doc.add_data_sheet(DataSheet::new(sid1.clone(), "MV1", TableArchetype::MultipleVariables(mv1)).unwrap()).unwrap();
        doc.add_data_sheet(DataSheet::new(sid2.clone(), "MV2", TableArchetype::MultipleVariables(mv2)).unwrap()).unwrap();
        doc.active_sheet_id = Some(sid1.clone());
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let ds1 = app.document().data_sheet(&sid1).unwrap().clone();
        app.grid.variables_dialog.open_for_column(&ds1, 0);
        app.egui_views.manage_vars_modal.target_sheet_id = Some(sid1.clone());
        app.egui_views.manage_vars_modal.recode_from_draft = String::from("Old");
        app.egui_views.manage_vars_modal.recode_to_draft = String::from("New");
        app.egui_views.manage_vars_modal.search_query = String::from("Gro");

        // Typing into recode_from_draft/recode_to_draft without clicking Stage must still commit on OK.
        let cmds = build_manage_vars_ok_commands(&app);
        assert!(
            cmds.iter().any(|(id, p)| id == "table.recodeLevels" && p["mappings"] == json!([{ "from": "Old", "to": "New" }])),
            "CB-1928: typed recode draft must commit on OK, got {cmds:?}"
        );

        // Opening Manage Variables for another sheet clears stale recode drafts and search query.
        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::OpenManageVariables { sheet_id: sid2, column: Some(0) });
        intents.commit_if_settled(&mut app, false).expect("open on mv-2");
        assert!(app.egui_views.manage_vars_modal.recode_from_draft.is_empty());
        assert!(app.egui_views.manage_vars_modal.recode_to_draft.is_empty());
        assert!(app.egui_views.manage_vars_modal.search_query.is_empty());
    }
}

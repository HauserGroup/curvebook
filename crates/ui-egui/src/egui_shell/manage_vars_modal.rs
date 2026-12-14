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
use egui::{Align, Context, Layout, Rect, RichText, Stroke, Ui, vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use super::form_ctx::FormCtx;
use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{ModalShellSpec, choice_pill, show_modal_shell};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};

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
    ordered_levels_cache: Option<(SheetId, u64, usize, std::sync::Arc<Vec<CategoricalLevelSummary>>)>,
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
}

fn cached_missing_counts(state: &mut ManageVarsModalEguiState, sheet: ManageVarsSheetCtx<'_>) -> std::sync::Arc<Vec<usize>> {
    if let Some((sid, seq, counts)) = state.missing_counts_cache.as_ref()
        && *sid == sheet.ds.id
        && *seq == sheet.mutation_seq
        && counts.len() == sheet.mv.variables.len()
    {
        return std::sync::Arc::clone(counts);
    }
    let counts = std::sync::Arc::new(
        sheet.mv.variables.iter().map(|var| var.cells.iter().filter(|c| c.is_empty() || c.excluded).count()).collect(),
    );
    state.missing_counts_cache = Some((sheet.ds.id.clone(), sheet.mutation_seq, std::sync::Arc::clone(&counts)));
    counts
}

fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    !needle_lower.is_empty() && haystack.as_bytes().windows(needle_lower.len()).any(|w| w.eq_ignore_ascii_case(needle_lower))
}

fn cached_ordered_levels(
    state: &mut ManageVarsModalEguiState,
    sheet: ManageVarsSheetCtx<'_>,
    var: &VariableColumn,
) -> std::sync::Arc<Vec<CategoricalLevelSummary>> {
    if let Some((sid, seq, c, lvls)) = state.ordered_levels_cache.as_ref()
        && *sid == sheet.ds.id
        && *seq == sheet.mutation_seq
        && *c == sheet.col
    {
        return std::sync::Arc::clone(lvls);
    }
    let lvls = std::sync::Arc::new(var.ordered_levels());
    state.ordered_levels_cache = Some((sheet.ds.id.clone(), sheet.mutation_seq, sheet.col, std::sync::Arc::clone(&lvls)));
    lvls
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

fn compute_manage_vars_revert_steps(app: &UiApp, state: &mut ManageVarsModalEguiState) -> usize {
    let undo_delta = state.session_undo_depth.take().map_or(0, |d| app.session().undo_depth().saturating_sub(d));
    let mut_delta = state.session_mutation_seq.take().and_then(|s| usize::try_from(app.mutation_seq().saturating_sub(s)).ok()).unwrap_or(0);
    undo_delta.max(mut_delta).min(app.session().undo_depth())
}

fn stage_active_manage_var_title_draft(app: &UiApp, mv_ctx: Option<(&DataSheet, &MultipleVariablesTable)>, state: &mut ManageVarsModalEguiState) {
    let Some((ds, mv)) = mv_ctx else {
        return;
    };
    if ds.frozen || state.title_draft.trim().is_empty() {
        return;
    }
    let col = app.grid.variables_dialog.selected_column.unwrap_or(0).min(mv.variables.len().saturating_sub(1));
    let next_title = combine_title_and_unit(&state.title_draft, &state.unit_draft);
    if !next_title.is_empty() && mv.variables.get(col).is_some_and(|v| v.title != next_title) {
        state.staged_title_unit_drafts.insert((ds.id.clone(), col), (state.title_draft.clone(), state.unit_draft.clone()));
    }
}

/// Build atomic commit commands for `Manage Variables` (`OK` / `Enter`) (`AUD-10-22`, `AUD-10-43`).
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
        if !next_title.is_empty() && mv.variables.get(*staged_col).is_some_and(|v| v.title != next_title) {
            cmds.push((String::from("table.setTitles"), json!({ "sheet_id": ds.id.as_str(), "col": staged_col, "title": next_title })));
        }
    }
    if let Some(sel_lvl) = state.selected_level.as_deref() {
        let trimmed = state.rename_draft.trim();
        if !trimmed.is_empty() && trimmed != sel_lvl {
            cmds.push((
                String::from("table.recodeLevels"),
                json!({ "sheet_id": ds.id.as_str(), "col": col, "mappings": [{ "from": sel_lvl, "to": trimmed }] }),
            ));
        }
    }
    if !app.grid.variables_dialog.recode_mappings.is_empty() {
        let mappings: Vec<serde_json::Value> =
            app.grid.variables_dialog.recode_mappings.iter().map(|(from, to)| json!({ "from": from, "to": to })).collect();
        cmds.push((String::from("table.recodeLevels"), json!({ "sheet_id": ds.id.as_str(), "col": col, "mappings": mappings })));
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
        state.synced_sheet_col = None;
        state.synced_var_title = None;
        state.selected_level = None;
        state.synced_level_key = None;
        state.title_draft.clear();
        state.unit_draft.clear();
        state.rename_draft.clear();
        state.session_undo_depth = None;
        state.session_mutation_seq = None;
        state.staged_title_unit_drafts.clear();
        return ModalCaptureReport::default();
    }
    if state.session_undo_depth.is_none() {
        state.session_undo_depth = Some(app.session().undo_depth());
    }
    if state.session_mutation_seq.is_none() {
        state.session_mutation_seq = Some(app.mutation_seq());
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape) {
        let steps = compute_manage_vars_revert_steps(app, state);
        state.staged_title_unit_drafts.clear();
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
        ctx,
        tokens,
        meta,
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
                    if let Some((prev_sid, prev_col)) = state.synced_sheet_col.clone()
                        && !ds.frozen
                        && !state.title_draft.trim().is_empty()
                    {
                        let combined = combine_title_and_unit(&state.title_draft, &state.unit_draft);
                        if !combined.is_empty() && state.synced_var_title.as_deref() != Some(combined.as_str()) {
                            state.staged_title_unit_drafts.insert((prev_sid, prev_col), (state.title_draft.clone(), state.unit_draft.clone()));
                        }
                    }
                    state.synced_sheet_col = Some((ds.id.clone(), sel_col));
                    state.selected_level = None;
                    state.synced_level_key = None;
                    state.rename_draft.clear();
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

                let sheet = ManageVarsSheetCtx { ds, mv, col: sel_col, mutation_seq: app.mutation_seq(), tokens };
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
            ui.horizontal(|footer| {
                let cancel_lbl = tr(locale, "btn.cancel");
                let (cancel_resp, cancel_clicked) =
                    crate::egui_shell::ui_kit::secondary_button(footer, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
                if let Some(r) = cancel_resp.as_ref() {
                    FormCtx::modal(footer, tokens, meta).record_modal_button(r, "modal.cancel", cancel_lbl, true);
                }
                if cancel_clicked {
                    let steps = compute_manage_vars_revert_steps(app, state);
                    state.staged_title_unit_drafts.clear();
                    intents.push(UiIntent::CancelManageVariables { revert_steps: steps });
                }

                footer.with_layout(Layout::right_to_left(Align::Center), |rhs| {
                    let ok_lbl = tr(locale, "btn.ok");
                    let (ok_resp, ok_clicked) =
                        crate::egui_shell::ui_kit::primary_button(rhs, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(ok_lbl));
                    if let Some(r) = ok_resp.as_ref() {
                        FormCtx::modal(rhs, tokens, meta).record_modal_button(r, "modal.ok", ok_lbl, true);
                    }
                    if ok_clicked {
                        stage_active_manage_var_title_draft(app, mv_ctx, state);
                        intents.push(UiIntent::DialogButtonAction { action: String::from("__manage_vars_ok") });
                    }
                });
            });
        },
    );

    let (state, intents) = shared;
    if !wants_kb_before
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
    FormCtx::modal(ui, tokens, meta).record_modal(
        &sr,
        "mv_formula.vars.search",
        "searchbox",
        "Search variables",
        Some(state.search_query.clone()),
        true,
    );

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        for (filter_kind, slug, label) in ManageVarsFilter::ALL_FILTERS {
            let active = state.filter == filter_kind;
            let resp = choice_pill(row, tokens, label, active, true);
            let wid = format!("mv_formula.vars.filter.{slug}");
            FormCtx::modal(row, tokens, meta).record_modal_button(&resp, &wid, label, true);
            if resp.clicked() {
                state.filter = filter_kind;
            }
        }
    });
    ui.add_space(4.0);

    let missing_counts = cached_missing_counts(state, sheet);
    let q_low = state.search_query.trim().to_ascii_lowercase();
    let q_bytes = q_low.as_bytes();
    let filtered_indices: Vec<usize> = mv
        .variables
        .iter()
        .enumerate()
        .filter(|(_, var)| state.filter.matches(var) && (q_bytes.is_empty() || contains_ascii_ci(&var.title, q_bytes)))
        .map(|(idx, _)| idx)
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("mv_vars_master_list")
        .auto_shrink([false, false])
        .show_rows(ui, 24.0, filtered_indices.len(), |ui, row_range| {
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
        });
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

        render_detail_level_ordering_section(ui, sheet, var, vd, tight_h, state, meta, intents);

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
    let ManageVarsSheetCtx { ds, col, tokens, .. } = sheet;
    let is_calc = matches!(var.source, VariableSource::Calculated { .. });

    // Title & Unit metadata editing.
    let name_w = if tight_h { 92.0 } else { 120.0 };
    let unit_w = if tight_h { 64.0 } else { 82.0 };
    ui.horizontal_wrapped(|row| {
        row.label("Name:");
        let nr = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.title_draft).hint_text("Variable name").desired_width(name_w))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &nr,
            "mv_formula.vars.title_input",
            "textbox",
            "Variable Name",
            Some(state.title_draft.clone()),
            !ds.frozen,
        );
        row.label("Unit:");
        let ur = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.unit_draft).hint_text("e.g. uM, mg/kg").desired_width(unit_w))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &ur,
            "mv_formula.vars.unit_input",
            "textbox",
            "Variable Unit",
            Some(state.unit_draft.clone()),
            !ds.frozen,
        );
        if !ds.frozen && (nr.changed() || ur.changed()) {
            state.staged_title_unit_drafts.insert((ds.id.clone(), col), (state.title_draft.clone(), state.unit_draft.clone()));
        }
        let apply_lbl = "Save";
        let can_save = !ds.frozen && !state.title_draft.trim().is_empty();
        let ar = row
            .add_enabled(can_save, crate::egui_shell::ui_kit::egui_button(row, apply_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        FormCtx::modal(row, tokens, meta).record_modal_button(&ar, "mv_formula.vars.meta.apply", apply_lbl, can_save);
        if ar.clicked() {
            let next_title = combine_title_and_unit(&state.title_draft, &state.unit_draft);
            state.staged_title_unit_drafts.remove(&(ds.id.clone(), col));
            if !next_title.is_empty() {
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
            intents.push_exec(curvebook_engine::EngineCommand::TableSetVariableRole(curvebook_engine::cmd::table::SetVariableRoleParams {
                sheet_id: ds.id.as_str().to_owned(),
                col: Some(curvebook_engine::cmd::table::ColRef::Index(col)),
                title: None,
                role: target_role.to_owned(),
            }));
        }
        for (role_kind, slug, label) in [
            (VariableRole::Continuous, "continuous", "Continuous (NUM)"),
            (VariableRole::Categorical, "categorical", "Categorical (CAT)"),
            (VariableRole::Label, "label", "Label (LBL)"),
        ] {
            let active = var.role == role_kind;
            let rr = choice_pill(row, tokens, label, active, !ds.frozen && !is_calc);
            let wid = format!("mv_formula.vars.role.{slug}");
            FormCtx::modal(row, tokens, meta).record_modal_button(&rr, &wid, label, !ds.frozen && !is_calc);
            if rr.clicked() {
                intents.push_exec(curvebook_engine::EngineCommand::TableSetVariableRole(curvebook_engine::cmd::table::SetVariableRoleParams {
                    sheet_id: ds.id.as_str().to_owned(),
                    col: Some(curvebook_engine::cmd::table::ColRef::Index(col)),
                    title: None,
                    role: slug.to_owned(),
                }));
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

#[allow(clippy::too_many_arguments)]
fn render_detail_level_ordering_section(
    ui: &mut Ui,
    sheet: ManageVarsSheetCtx<'_>,
    var: &curvebook_doc::VariableColumn,
    vd: &crate::grid_view::VariablesDialogState,
    tight_h: bool,
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { ds, col, tokens, .. } = sheet;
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
            FormCtx::modal(row, tokens, meta).record_modal_button(&r, &wid, label, !ds.frozen);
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
        FormCtx::modal(row, tokens, meta).record_modal_button(&apply_ord, "mv_formula.vars.order.apply", apply_ord_lbl, !ds.frozen);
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
    let live_levels = cached_ordered_levels(state, sheet, var);
    render_levels_inspector(ui, sheet, &live_levels, state, meta, intents);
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
    // Bulk Recode & Merge staging.
    ui.label(RichText::new("Stage Level Rename / Merge").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        row.label("From:");
        let rf = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.recode_from_draft).hint_text("Old level").desired_width(92.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &rf,
            "mv_formula.vars.recode_from.input",
            "textbox",
            "Recode From",
            Some(state.recode_from_draft.clone()),
            !ds.frozen,
        );
        row.label("To:");
        let rt = super::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(!ds.frozen, super::ui_kit::singleline_text_edit(&mut state.recode_to_draft).hint_text("New level").desired_width(92.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &rt,
            "mv_formula.vars.recode_to.input",
            "textbox",
            "Recode To",
            Some(state.recode_to_draft.clone()),
            !ds.frozen,
        );
        let stage_lbl = tr(tokens.locale, "mv.vars.stage_btn");
        let can_stage = !ds.frozen && !state.recode_from_draft.trim().is_empty();
        let stage_r = row
            .add_enabled(can_stage, crate::egui_shell::ui_kit::egui_button(row, stage_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        FormCtx::modal(row, tokens, meta).record_modal_button(&stage_r, "mv_formula.vars.recode_stage", stage_lbl, can_stage);
        if stage_r.clicked() {
            intents.push(UiIntent::StageManageVarRecode { from: (state.recode_from_draft.trim()).into(), to: (state.recode_to_draft.trim()).into() });
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        let can_apply = !ds.frozen && !vd.recode_mappings.is_empty();
        let clear_r =
            row.add_enabled(can_apply, crate::egui_shell::ui_kit::egui_button(row, "Clear", crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        FormCtx::modal(row, tokens, meta).record_modal_button(&clear_r, "mv_formula.vars.recode_clear", "Clear", can_apply);
        if clear_r.clicked() {
            intents.push(UiIntent::ClearManageVarRecodes);
        }
        let (apply_r, apply_clicked) = crate::egui_shell::ui_kit::secondary_button(
            row,
            tokens,
            None,
            crate::egui_shell::ui_kit::ButtonSpec::new("Apply Recodes").with_enabled(can_apply),
        );
        if let Some(r) = apply_r.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal_button(r, "mv_formula.vars.recode_apply", "Apply Recodes", can_apply);
        }
        if apply_clicked {
            intents.push(UiIntent::ApplyManageVarRecodes { sheet_id: ds.id.clone() });
        }
        let preview_txt = if vd.recode_mappings.is_empty() {
            String::from("No staged recodes")
        } else {
            let summary = vd.recode_mappings.iter().map(|(f, t)| format!("{f} -> {t}")).collect::<Vec<_>>().join(", ");
            match cached_recode_preview(state, sheet, &vd.recode_mappings) {
                Some((n, lvl_count)) => format!("{summary} ({n} cells, {lvl_count} levels)"),
                None => summary,
            }
        };
        let pr = row.label(RichText::new(&preview_txt).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        FormCtx::modal(row, tokens, meta).record_modal(&pr, "mv_formula.vars.recode_preview", "label", &preview_txt, Some(preview_txt.clone()), true);
    });
}

fn render_levels_inspector(
    ui: &mut Ui,
    sheet: ManageVarsSheetCtx<'_>,
    levels: &[CategoricalLevelSummary],
    state: &mut ManageVarsModalEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ManageVarsSheetCtx { ds, col, tokens, .. } = sheet;
    let mut explicit_names: Vec<String> = levels.iter().map(|l| l.level.clone()).collect();
    let sel_idx = state.selected_level.as_ref().and_then(|s| explicit_names.iter().position(|x| x == s));

    // Toolbar Move Top / Up / Down / End.
    ui.horizontal_wrapped(|bar| {
        let can_up = !ds.frozen && sel_idx.is_some_and(|i| i > 0);
        let can_dn = !ds.frozen && sel_idx.is_some_and(|i| i + 1 < explicit_names.len());
        let top_lbl = tr(tokens.locale, "w7.mv.move_to_top");
        let up_lbl = tr(tokens.locale, "w7.mv.move_up");
        let dn_lbl = tr(tokens.locale, "w7.mv.move_down");
        let end_lbl = tr(tokens.locale, "w7.mv.move_to_end");

        for (wid, lbl, en, target_pos) in [
            ("mv_formula.vars.move_top", top_lbl, can_up, 0usize),
            ("mv_formula.vars.move_up", up_lbl, can_up, sel_idx.unwrap_or(0).saturating_sub(1)),
            ("mv_formula.vars.move_down", dn_lbl, can_dn, (sel_idx.unwrap_or(0) + 1).min(explicit_names.len().saturating_sub(1))),
            ("mv_formula.vars.move_end", end_lbl, can_dn, explicit_names.len().saturating_sub(1)),
        ] {
            let r = choice_pill(bar, tokens, lbl, false, en);
            FormCtx::modal(bar, tokens, meta).record_modal_button(&r, wid, lbl, en);
            if r.clicked()
                && let Some(i) = sel_idx
                && i < explicit_names.len()
            {
                let item = explicit_names.remove(i);
                explicit_names.insert(target_pos.min(explicit_names.len()), item);
                intents.push(UiIntent::ApplyManageVarOrder {
                    sheet_id: ds.id.clone(),
                    column: col,
                    order: LevelOrderSpec { order: LevelOrderKind::Explicit(explicit_names.clone()), reversed: false },
                    reference_level: None,
                });
                break;
            }
        }
    });

    if levels.is_empty() {
        ui.label(RichText::new("No categorical levels in this variable.").color(tokens.text_muted));
        return;
    }

    let mut row_rects: Vec<(usize, Rect)> = Vec::new();
    let mut commit_reorder: Option<(usize, usize)> = None;
    const LEVEL_ROW_H: f32 = 34.0;
    const VIRTUALIZE_LEVELS_THRESHOLD: usize = 25;

    let mut render_level_rows = |ui: &mut Ui, row_range: std::ops::Range<usize>| {
        for idx in row_range {
            let Some(item) = levels.get(idx) else {
                continue;
            };
            let is_selected = state.selected_level.as_deref() == Some(item.level.as_str());
            if is_selected && state.synced_level_key.as_deref() != Some(item.level.as_str()) {
                state.synced_level_key = Some(item.level.clone());
                state.rename_draft = item.level.clone();
            }
            let frame_fill = if is_selected { tokens.accent.linear_multiply(0.14) } else { tokens.panel_bg };
            let resp_frame = egui::Frame::new()
                .fill(frame_fill)
                .stroke(Stroke::new(1.0, if idx == 0 { tokens.accent } else { tokens.border }))
                .corner_radius(4.0)
                .inner_margin(vec2(6.0, 3.0))
                .show(ui, |row| {
                    row.horizontal(|h| {
                        let drag_lbl = "::";
                        let dr =
                            h.add_enabled(!ds.frozen, egui::Label::new(RichText::new(drag_lbl).color(tokens.text_muted)).sense(egui::Sense::drag()));
                        if dr.drag_started() {
                            state.dragging_level = Some(idx);
                            state.selected_level = Some(item.level.clone());
                        }

                        let title_lbl = if idx == 0 { format!("{} [Ref]", item.level) } else { item.level.clone() };
                        let lvl_r = choice_pill(h, tokens, &title_lbl, is_selected, true);
                        FormCtx::modal(h, tokens, meta).record_modal_button(&lvl_r, &format!("mv_formula.vars.level.{idx}"), &title_lbl, true);
                        if lvl_r.clicked() {
                            state.selected_level = Some(item.level.clone());
                            state.synced_level_key = Some(item.level.clone());
                            state.rename_draft = item.level.clone();
                        }

                        h.label(
                            RichText::new(format!("{} incl / {} excl", item.included_count, item.excluded_count))
                                .size(tokens.metrics.font_ui_small_pt)
                                .color(tokens.text_muted),
                        );

                        let up_r = choice_pill(h, tokens, "Up", false, !ds.frozen && idx > 0);
                        FormCtx::modal(h, tokens, meta).record_modal_button(
                            &up_r,
                            &format!("mv_formula.vars.level_up.{idx}"),
                            "Move Level Up",
                            !ds.frozen && idx > 0,
                        );
                        if up_r.clicked() {
                            commit_reorder = Some((idx, idx.saturating_sub(1)));
                        }

                        let dn_r = choice_pill(h, tokens, "Dn", false, !ds.frozen && idx + 1 < levels.len());
                        FormCtx::modal(h, tokens, meta).record_modal_button(
                            &dn_r,
                            &format!("mv_formula.vars.level_dn.{idx}"),
                            "Move Level Down",
                            !ds.frozen && idx + 1 < levels.len(),
                        );
                        if dn_r.clicked() {
                            commit_reorder = Some((idx, idx + 1));
                        }

                        let ref_r = choice_pill(h, tokens, "Pin Ref", idx == 0, !ds.frozen);
                        FormCtx::modal(h, tokens, meta).record_modal_button(
                            &ref_r,
                            &format!("mv_formula.vars.level_ref.{idx}"),
                            "Pin Ref",
                            !ds.frozen,
                        );
                        if ref_r.clicked() {
                            intents.push(UiIntent::ApplyManageVarOrder {
                                sheet_id: ds.id.clone(),
                                column: col,
                                order: LevelOrderSpec { order: LevelOrderKind::Explicit(explicit_names.clone()), reversed: false },
                                reference_level: Some(item.level.clone()),
                            });
                        }
                    });
                });
            row_rects.push((idx, resp_frame.response.rect));
        }
    };

    if levels.len() > VIRTUALIZE_LEVELS_THRESHOLD {
        egui::ScrollArea::vertical().id_salt(("mv_vars_levels_scroll", ds.id.as_str(), col)).max_height(220.0).auto_shrink([false, true]).show_rows(
            ui,
            LEVEL_ROW_H,
            levels.len(),
            |ui, row_range| {
                render_level_rows(ui, row_range);
            },
        );
    } else {
        render_level_rows(ui, 0..levels.len());
    }

    if let Some(idx) = sel_idx
        && let Some(item) = levels.get(idx)
    {
        if state.synced_level_key.as_deref() != Some(item.level.as_str()) {
            state.synced_level_key = Some(item.level.clone());
            state.rename_draft = item.level.clone();
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|edit_row| {
            edit_row.label("Rename/Merge to:");
            let er = super::ui_kit::input_border_scope(edit_row, tokens, |ui| {
                ui.add_enabled(
                    !ds.frozen,
                    super::ui_kit::singleline_text_edit(&mut state.rename_draft).hint_text("New level name").desired_width(105.0),
                )
            });
            FormCtx::modal(edit_row, tokens, meta).record_modal(
                &er,
                &format!("mv_formula.vars.level_rename.{idx}"),
                "textbox",
                "Inline Level Rename",
                Some(state.rename_draft.clone()),
                !ds.frozen,
            );
            let mr_lbl = tr(tokens.locale, "mv.vars.apply_rename_merge");
            let trimmed = state.rename_draft.trim();
            let can_recode = !ds.frozen && !trimmed.is_empty() && trimmed != item.level;
            let mr = edit_row.add_enabled(
                can_recode,
                crate::egui_shell::ui_kit::egui_button(edit_row, mr_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
            );
            FormCtx::modal(edit_row, tokens, meta).record_modal_button(&mr, &format!("mv_formula.vars.level_merge.{idx}"), mr_lbl, can_recode);
            if mr.clicked() || (er.lost_focus() && er.ctx.input(|i| i.key_pressed(egui::Key::Enter)) && can_recode) {
                intents.push_exec(curvebook_engine::EngineCommand::TableRecodeLevels(curvebook_engine::cmd::table::RecodeLevelsParams {
                    sheet_id: ds.id.as_str().to_owned(),
                    col: Some(curvebook_engine::cmd::table::ColRef::Index(col)),
                    title: None,
                    mappings: curvebook_engine::cmd::table::RecodeMappingsInput::Pairs(vec![curvebook_engine::cmd::table::RecodeEntryInput {
                        from: item.level.clone(),
                        to: trimmed.to_owned(),
                    }]),
                }));
                state.selected_level = Some(trimmed.to_owned());
                state.synced_level_key = None;
            }
        });
    }

    // Complete pointer drag-to-reorder on pointer release.
    if let Some(drag_src) = state.dragging_level
        && ui.input(|i| i.pointer.any_released())
    {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos())
            && let Some(&(dst, _)) = row_rects.iter().find(|(_, r)| r.contains(pos))
            && dst != drag_src
        {
            commit_reorder = Some((drag_src, dst));
        }
        state.dragging_level = None;
    }

    if let Some((src, dst)) = commit_reorder
        && src < explicit_names.len()
        && dst < explicit_names.len()
        && src != dst
    {
        let moved = explicit_names.remove(src);
        explicit_names.insert(dst.min(explicit_names.len()), moved);
        intents.push(UiIntent::ApplyManageVarOrder {
            sheet_id: ds.id.clone(),
            column: col,
            order: LevelOrderSpec { order: LevelOrderKind::Explicit(explicit_names), reversed: false },
            reference_level: None,
        });
    }
}

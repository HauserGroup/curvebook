//! Shell action modals for external live-link authorization (`Authorize & Refresh…`) and
//! external source relinking (`Relink External Source…`, CSV/TSV and `.xlsx`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use curvebook_doc::{LinkSource, ProjectDocument, SheetId, XlsxLinkTarget};
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, XlsxDefinedNameInfo, XlsxTableInfo, inspect_xlsx_targets};
use egui::{RichText, Ui};
use serde_json::json;

use crate::UiApp;
use crate::i18n::tr_or_fallback;
use crate::import_state::XlsxTargetMode;

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::{choice_pill, input_border_scope, record_modal_input, singleline_text_edit};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::helpers::{AppBtn, AppBtnRole, app_button};
use super::shell_actions::ShellActionModal;

/// Pending unauthorized external link paths queued for explicit session approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeExternalLinksState {
    /// `(resolved_path, description)` pairs awaiting approval.
    pub entries: Vec<(String, String)>,
}

/// Interactive state for `Edit › Linked Data › Relink External Source…`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelinkExternalSourceState {
    pub sheet_id: SheetId,
    pub region_id: String,
    pub is_xlsx: bool,
    pub path_draft: String,
    pub target_mode: XlsxTargetMode,
    pub selected_table: Option<String>,
    pub selected_defined_name: Option<String>,
    /// Worksheet that scopes [`Self::selected_defined_name`]; `None` for a workbook-wide name.
    pub selected_defined_name_scope: Option<String>,
    pub selected_sheet: String,
    pub cell_range_draft: String,
    pub include_totals_row: bool,
    pub discovered_sheets: Vec<String>,
    pub discovered_tables: Vec<XlsxTableInfo>,
    pub discovered_names: Vec<XlsxDefinedNameInfo>,
    pub inspect_error: Option<String>,
}

fn join_relative_candidate(project_dir: &Path, relative_path: &str) -> Option<PathBuf> {
    let trimmed = relative_path.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return None;
    }
    let mut acc = project_dir.to_path_buf();
    let mut hops = 0_usize;
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                hops = hops.saturating_add(1);
                if hops > 3 || !acc.pop() {
                    return None;
                }
            }
            part => acc.push(part),
        }
    }
    Some(acc)
}

/// Resolve the display/approval path for an external link, preferring an existing project-relative
/// file when the enclosing folder moved.
#[must_use]
pub fn resolve_external_link_display_path(app: &UiApp, source: &LinkSource) -> Option<String> {
    let raw = source.external_path()?;
    if let Some(proj_dir) = app.session().file_path().and_then(|fp| fp.parent())
        && let Some(rel) = source.external_relative_path()
        && let Some(cand) = join_relative_candidate(proj_dir, rel)
        && cand.is_file()
    {
        return Some(cand.to_string_lossy().into_owned());
    }
    Some(raw.to_owned())
}

/// How long a cached authorization answer may outlive a file being moved outside the app.
const LINK_AUTH_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(2);

/// Per-frame memo for [`is_external_link_authorized`], valid for one document revision, project
/// file and set of grants.
#[derive(Debug, Default)]
pub struct LinkAuthCache {
    mutation_seq: u64,
    project_file: Option<PathBuf>,
    granted: BTreeSet<PathBuf>,
    computed_at: Option<std::time::Instant>,
    answers: std::collections::BTreeMap<(String, Option<String>), bool>,
}

/// Return `true` when `source` is an external link whose resolved path is already authorized in `app`.
///
/// Called while painting, so the filesystem lookups behind the answer are memoized.
#[must_use]
pub fn is_external_link_authorized(app: &UiApp, source: &LinkSource) -> bool {
    let Some(raw) = source.external_path() else {
        return false;
    };
    let Ok(mut cache) = app.external_link_watch.0.auth_cache.lock() else {
        return probe_external_link_authorized(app, source);
    };
    let granted = app.session().authorized_external_link_paths();
    let fresh = cache.mutation_seq == app.mutation_seq()
        && cache.project_file.as_deref() == app.session().file_path()
        && cache.granted == *granted
        && cache.computed_at.is_some_and(|at| at.elapsed() < LINK_AUTH_CACHE_TTL);
    if !fresh {
        *cache = LinkAuthCache {
            mutation_seq: app.mutation_seq(),
            project_file: app.session().file_path().map(Path::to_path_buf),
            granted: granted.clone(),
            computed_at: Some(std::time::Instant::now()),
            answers: std::collections::BTreeMap::new(),
        };
    }
    let key = (raw.to_owned(), source.external_relative_path().map(str::to_owned));
    *cache.answers.entry(key).or_insert_with(|| probe_external_link_authorized(app, source))
}

fn probe_external_link_authorized(app: &UiApp, source: &LinkSource) -> bool {
    let Some(path_str) = resolve_external_link_display_path(app, source) else {
        return false;
    };
    let candidate = Path::new(&path_str);
    let auth = app.session().authorized_external_link_paths();
    if auth.contains(candidate) {
        return true;
    }
    auth.iter().any(|granted| curvebook_platform::fs::paths_refer_to_same_file(granted, candidate))
}

/// Collect all unauthorized external link `(path, context_label)` entries in the open project.
#[must_use]
pub fn collect_unauthorized_external_links(app: &UiApp) -> Vec<(String, String)> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for ds in &app.document().data_sheets {
        for reg in &ds.linked_regions {
            if !reg.spec.source.is_external() || is_external_link_authorized(app, &reg.spec.source) {
                continue;
            }
            if let Some(path) = resolve_external_link_display_path(app, &reg.spec.source)
                && seen.insert(path.clone())
            {
                let target_tag = match &reg.spec.source {
                    LinkSource::ExternalXlsx { target, .. } => format!(" ({})", target.display_label()),
                    _ => String::new(),
                };
                out.push((path, format!("{} · {}{target_tag}", ds.title, reg.id)));
            }
        }
    }
    out
}

/// Build [`ShellActionModal::AuthorizeExternalLinks`] when at least one external link needs approval.
#[must_use]
pub fn build_authorize_external_links_modal(app: &UiApp) -> Option<ShellActionModal> {
    let entries = collect_unauthorized_external_links(app);
    (!entries.is_empty()).then_some(ShellActionModal::AuthorizeExternalLinks(AuthorizeExternalLinksState { entries }))
}

/// Build [`ShellActionModal::RelinkExternalSource`] for the chosen or first external linked region.
#[must_use]
pub fn build_relink_external_source_modal(doc: &ProjectDocument, sheet_id: &SheetId, region_id: Option<&str>) -> Option<ShellActionModal> {
    let ds = doc.data_sheet(sheet_id)?;
    let reg = match region_id {
        Some(rid) => ds.linked_regions.iter().find(|r| r.id == rid && r.spec.source.is_external()),
        None => ds.linked_regions.iter().find(|r| r.spec.source.is_external()),
    }?;
    let state = match &reg.spec.source {
        LinkSource::ExternalXlsx { path, target, .. } => {
            let (target_mode, selected_table, selected_defined_name, selected_sheet, cell_range_draft, include_totals_row) = match target {
                XlsxLinkTarget::Table { table_name, include_totals_row } => {
                    (XlsxTargetMode::Table, Some(table_name.clone()), None, String::new(), String::new(), *include_totals_row)
                }
                XlsxLinkTarget::DefinedName { name, .. } => {
                    (XlsxTargetMode::DefinedName, None, Some(name.clone()), String::new(), String::new(), false)
                }
                XlsxLinkTarget::WorksheetRange { sheet_name, cell_range } => {
                    (XlsxTargetMode::WorksheetRange, None, None, sheet_name.clone(), cell_range.clone().unwrap_or_default(), false)
                }
            };
            let selected_defined_name_scope = match target {
                XlsxLinkTarget::DefinedName { scope_sheet, .. } => scope_sheet.clone(),
                XlsxLinkTarget::Table { .. } | XlsxLinkTarget::WorksheetRange { .. } => None,
            };
            RelinkExternalSourceState {
                sheet_id: ds.id.clone(),
                region_id: reg.id.clone(),
                is_xlsx: true,
                path_draft: path.clone(),
                target_mode,
                selected_table,
                selected_defined_name,
                selected_defined_name_scope,
                selected_sheet,
                cell_range_draft,
                include_totals_row,
                discovered_sheets: Vec::new(),
                discovered_tables: Vec::new(),
                discovered_names: Vec::new(),
                inspect_error: None,
            }
        }
        LinkSource::ExternalDelimitedFile { path, .. } => RelinkExternalSourceState {
            sheet_id: ds.id.clone(),
            region_id: reg.id.clone(),
            is_xlsx: false,
            path_draft: path.clone(),
            target_mode: XlsxTargetMode::WorksheetRange,
            selected_table: None,
            selected_defined_name: None,
            selected_defined_name_scope: None,
            selected_sheet: String::new(),
            cell_range_draft: String::new(),
            include_totals_row: false,
            discovered_sheets: Vec::new(),
            discovered_tables: Vec::new(),
            discovered_names: Vec::new(),
            inspect_error: None,
        },
        LinkSource::Clipboard | LinkSource::InternalSheet { .. } => return None,
    };
    Some(ShellActionModal::RelinkExternalSource(state))
}

pub(super) fn render_authorize_external_links_body(ui: &mut Ui, tokens: &Tokens, locale: &str, state: &AuthorizeExternalLinksState) -> bool {
    let intro = tr_or_fallback(
        locale,
        "dialog.external_links.authorize_intro",
        "External links stay cached and offline until approved for this session. Confirm the exact local file path(s) below to authorize and refresh.",
    );
    ui.add(egui::Label::new(RichText::new(intro).color(tokens.text_primary)).wrap());
    ui.add_space(8.0);
    for (path, context) in &state.entries {
        egui::Frame::NONE
            .fill(tokens.panel_bg)
            .stroke(egui::Stroke::new(1.0, tokens.border))
            .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
            .inner_margin(8.0)
            .show(ui, |card| {
                card.label(RichText::new(context).small().strong().color(tokens.text_strong));
                card.add(egui::Label::new(RichText::new(path).small().monospace().color(tokens.text_primary)).wrap());
            });
        ui.add_space(4.0);
    }
    !state.entries.is_empty()
}

pub(super) fn render_relink_external_source_body(
    ui: &mut Ui,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    state: &mut RelinkExternalSourceState,
) -> bool {
    let path_lbl = tr_or_fallback(locale, "dialog.external_links.path_label", "Source file path");
    ui.label(RichText::new(path_lbl).strong().color(tokens.text_primary));
    ui.horizontal(|row| {
        let resp = input_border_scope(row, tokens, |ui| {
            ui.add(singleline_text_edit(&mut state.path_draft).desired_width((ui.available_width() - 126.0).max(160.0)))
        });
        record_modal_input(row, &resp, meta, "dialog.relink.path", path_lbl, &state.path_draft, true);
        if state.is_xlsx {
            let inspect_lbl = tr_or_fallback(locale, "dialog.external_links.inspect_workbook", "Inspect…");
            if app_button(
                row,
                meta,
                AppBtn {
                    widget_id: "dialog.relink.inspect",
                    label: inspect_lbl,
                    command_id: None,
                    selected: false,
                    enabled: !state.path_draft.trim().is_empty(),
                    disabled_reason: state.path_draft.trim().is_empty().then_some("Enter an .xlsx path first"),
                    role: AppBtnRole::Ghost,
                },
                tokens,
            )
            .clicked()
            {
                match app.session().path_policy().read_binary_file(state.path_draft.trim(), "workbook", MAX_ARCHIVE_FILE_BYTES) {
                    Ok(bytes) => match inspect_xlsx_targets(&bytes) {
                        Ok(targets) => {
                            state.discovered_sheets = targets.sheets.into_iter().map(|s| s.name).collect();
                            state.discovered_tables = targets.tables;
                            state.discovered_names = targets.defined_names;
                            state.inspect_error = None;
                            if state.selected_sheet.is_empty()
                                && let Some(first) = state.discovered_sheets.first()
                            {
                                state.selected_sheet = first.clone();
                            }
                            if state.selected_table.is_none()
                                && let Some(first) = state.discovered_tables.first()
                            {
                                state.selected_table = Some(first.display_name.clone());
                            }
                            if state.selected_defined_name.is_none()
                                && let Some(first) = state.discovered_names.first()
                            {
                                state.selected_defined_name = Some(first.name.clone());
                                state.selected_defined_name_scope = first.scope_sheet.clone();
                            }
                        }
                        Err(err) => state.inspect_error = Some(err.to_string()),
                    },
                    Err(err) => state.inspect_error = Some(err.to_string()),
                }
            }
        }
    });

    if let Some(ref err) = state.inspect_error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(err).small().color(tokens.link_red)).wrap());
    }

    if state.is_xlsx {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|row| {
            let mode_lbl = tr_or_fallback(locale, "import_preview.xlsx_target.heading", "Excel target");
            row.label(RichText::new(mode_lbl).strong().color(tokens.text_primary));
            for (mode, wid, key, fallback) in [
                (XlsxTargetMode::Table, "dialog.relink.mode.table", "import_preview.xlsx_target.tables", "Tables"),
                (XlsxTargetMode::DefinedName, "dialog.relink.mode.defined_name", "import_preview.xlsx_target.defined_names", "Defined Names"),
                (XlsxTargetMode::WorksheetRange, "dialog.relink.mode.worksheet", "import_preview.xlsx_target.worksheet_range", "Worksheet + Range"),
            ] {
                let lbl = tr_or_fallback(locale, key, fallback);
                let active = state.target_mode == mode;
                let resp = choice_pill(row, tokens, lbl, active, true);
                FormCtx::modal(row, tokens, meta).record_modal(&resp, wid, "radio", lbl, Some(active.to_string()), true);
                if resp.clicked() {
                    state.target_mode = mode;
                }
            }
        });

        ui.add_space(6.0);
        match state.target_mode {
            XlsxTargetMode::Table => {
                if !state.discovered_tables.is_empty() {
                    let tables = state.discovered_tables.clone();
                    ui.horizontal_wrapped(|row| {
                        for (idx, tbl) in tables.iter().enumerate() {
                            let active = state.selected_table.as_deref() == Some(tbl.display_name.as_str());
                            let lbl = format!("{} ({}!{})", tbl.display_name, tbl.sheet_name, tbl.ref_range);
                            let resp = choice_pill(row, tokens, &lbl, active, true);
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &resp,
                                &format!("dialog.relink.table.{idx}"),
                                "radio",
                                &lbl,
                                Some(active.to_string()),
                                true,
                            );
                            if resp.clicked() {
                                state.selected_table = Some(tbl.display_name.clone());
                            }
                        }
                    });
                }
                let mut draft = state.selected_table.clone().unwrap_or_default();
                let lbl = tr_or_fallback(locale, "dialog.external_links.table_name", "Excel Table name");
                ui.label(RichText::new(lbl).small().color(tokens.text_muted));
                let resp = input_border_scope(ui, tokens, |ui| ui.add(singleline_text_edit(&mut draft).desired_width(240.0)));
                record_modal_input(ui, &resp, meta, "dialog.relink.table_name", lbl, &draft, true);
                if resp.changed() {
                    state.selected_table = (!draft.trim().is_empty()).then_some(draft);
                }
            }
            XlsxTargetMode::DefinedName => {
                if !state.discovered_names.is_empty() {
                    let names = state.discovered_names.clone();
                    ui.horizontal_wrapped(|row| {
                        for (idx, dn) in names.iter().enumerate() {
                            let active = state.selected_defined_name.as_deref() == Some(dn.name.as_str())
                                && state.selected_defined_name_scope == dn.scope_sheet;
                            let lbl = format!("{} ({}!{})", dn.name, dn.sheet_name, dn.ref_range);
                            let resp = choice_pill(row, tokens, &lbl, active, true);
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &resp,
                                &format!("dialog.relink.name.{idx}"),
                                "radio",
                                &lbl,
                                Some(active.to_string()),
                                true,
                            );
                            if resp.clicked() {
                                state.selected_defined_name = Some(dn.name.clone());
                                state.selected_defined_name_scope = dn.scope_sheet.clone();
                            }
                        }
                    });
                }
                let mut draft = state.selected_defined_name.clone().unwrap_or_default();
                let lbl = tr_or_fallback(locale, "dialog.external_links.defined_name", "Defined Name");
                ui.label(RichText::new(lbl).small().color(tokens.text_muted));
                let resp = input_border_scope(ui, tokens, |ui| ui.add(singleline_text_edit(&mut draft).desired_width(240.0)));
                record_modal_input(ui, &resp, meta, "dialog.relink.defined_name", lbl, &draft, true);
                if resp.changed() {
                    state.selected_defined_name = (!draft.trim().is_empty()).then_some(draft);
                    state.selected_defined_name_scope = None;
                }
            }
            XlsxTargetMode::WorksheetRange => {
                if !state.discovered_sheets.is_empty() {
                    let sheets = state.discovered_sheets.clone();
                    ui.horizontal_wrapped(|row| {
                        for (idx, name) in sheets.iter().enumerate() {
                            let active = state.selected_sheet == *name;
                            let resp = choice_pill(row, tokens, name, active, true);
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &resp,
                                &format!("dialog.relink.sheet.{idx}"),
                                "radio",
                                name,
                                Some(active.to_string()),
                                true,
                            );
                            if resp.clicked() {
                                state.selected_sheet = name.clone();
                            }
                        }
                    });
                }
                let ws_lbl = tr_or_fallback(locale, "import_preview.worksheet", "Worksheet");
                ui.label(RichText::new(ws_lbl).small().color(tokens.text_muted));
                let ws_resp = input_border_scope(ui, tokens, |ui| ui.add(singleline_text_edit(&mut state.selected_sheet).desired_width(220.0)));
                record_modal_input(ui, &ws_resp, meta, "dialog.relink.sheet_name", ws_lbl, &state.selected_sheet, true);
                let rng_lbl = tr_or_fallback(locale, "dialog.external_links.cell_range", "Cell range (optional, e.g. B4:F24)");
                ui.label(RichText::new(rng_lbl).small().color(tokens.text_muted));
                let rng_resp = input_border_scope(ui, tokens, |ui| ui.add(singleline_text_edit(&mut state.cell_range_draft).desired_width(180.0)));
                record_modal_input(ui, &rng_resp, meta, "dialog.relink.cell_range", rng_lbl, &state.cell_range_draft, true);
            }
        }
    }

    let path_ok = !state.path_draft.trim().is_empty();
    if !state.is_xlsx {
        return path_ok;
    }
    let target_ok = match state.target_mode {
        XlsxTargetMode::Table => state.selected_table.as_deref().is_some_and(|s| !s.trim().is_empty()),
        XlsxTargetMode::DefinedName => state.selected_defined_name.as_deref().is_some_and(|s| !s.trim().is_empty()),
        XlsxTargetMode::WorksheetRange => !state.selected_sheet.trim().is_empty(),
    };
    path_ok && target_ok
}

pub(super) fn emit_authorize_external_links_commit(state: &AuthorizeExternalLinksState, intents: &mut PendingUiIntents) {
    let paths: Vec<String> = state.entries.iter().map(|(p, _)| p.clone()).collect();
    if !paths.is_empty() {
        intents.push_engine("project.recalculate", json!({ "include_external_links": true, "authorized_external_paths": paths }));
    }
}

fn relink_source_is_unchanged(state: &RelinkExternalSourceState, doc: &ProjectDocument) -> bool {
    let Some(reg) = doc.data_sheet(&state.sheet_id).and_then(|ds| ds.linked_regions.iter().find(|r| r.id == state.region_id)) else {
        return false;
    };
    let trimmed_path = state.path_draft.trim();
    match &reg.spec.source {
        LinkSource::ExternalDelimitedFile { path, .. } => !state.is_xlsx && path.trim() == trimmed_path,
        LinkSource::ExternalXlsx { path, target, .. } => {
            if !state.is_xlsx || path.trim() != trimmed_path {
                return false;
            }
            match (state.target_mode, target) {
                (XlsxTargetMode::Table, XlsxLinkTarget::Table { table_name, include_totals_row }) => {
                    state.selected_table.as_deref().map(str::trim) == Some(table_name.trim()) && state.include_totals_row == *include_totals_row
                }
                (XlsxTargetMode::DefinedName, XlsxLinkTarget::DefinedName { name, scope_sheet }) => {
                    state.selected_defined_name.as_deref().map(str::trim) == Some(name.trim())
                        && state.selected_defined_name_scope.as_deref() == scope_sheet.as_deref()
                }
                (XlsxTargetMode::WorksheetRange, XlsxLinkTarget::WorksheetRange { sheet_name, cell_range }) => {
                    let rng = state.cell_range_draft.trim();
                    let next_rng = (!rng.is_empty()).then_some(rng);
                    state.selected_sheet.trim() == sheet_name.trim() && next_rng == cell_range.as_deref().map(str::trim)
                }
                _ => false,
            }
        }
        LinkSource::Clipboard | LinkSource::InternalSheet { .. } => false,
    }
}

pub(super) fn emit_relink_external_source_commit(state: &RelinkExternalSourceState, doc: &ProjectDocument, intents: &mut PendingUiIntents) {
    if relink_source_is_unchanged(state, doc) {
        return;
    }
    let mut params = serde_json::Map::new();
    params.insert(String::from("sheet_id"), json!(state.sheet_id.as_str()));
    params.insert(String::from("region_id"), json!(state.region_id));
    let trimmed_path = state.path_draft.trim();
    if !trimmed_path.is_empty() {
        params.insert(String::from("path"), json!(trimmed_path));
    }
    if state.is_xlsx {
        match state.target_mode {
            XlsxTargetMode::Table => {
                if let Some(ref tbl) = state.selected_table {
                    params.insert(String::from("xlsx_table_name"), json!(tbl.trim()));
                    if state.include_totals_row {
                        params.insert(String::from("xlsx_include_totals_row"), json!(true));
                    }
                }
            }
            XlsxTargetMode::DefinedName => {
                if let Some(ref name) = state.selected_defined_name {
                    params.insert(String::from("xlsx_defined_name"), json!(name.trim()));
                    if let Some(ref scope) = state.selected_defined_name_scope {
                        params.insert(String::from("xlsx_defined_name_scope"), json!(scope));
                    }
                }
            }
            XlsxTargetMode::WorksheetRange => {
                params.insert(String::from("xlsx_sheet"), json!(state.selected_sheet.trim()));
                let rng = state.cell_range_draft.trim();
                if !rng.is_empty() {
                    params.insert(String::from("xlsx_cell_range"), json!(rng));
                }
            }
        }
    }
    intents.push_engine("table.relinkSource", serde_json::Value::Object(params));
}

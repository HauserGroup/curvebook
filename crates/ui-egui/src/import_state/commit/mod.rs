//! Single unified import commit pipeline (`R16.33`) powering:
//! - File › Import spreadsheet preview (`ImportCommitMode::DataPreview`)
//! - Five-stage Paste Special / Paste Link wizard (`ImportCommitMode::Wizard`)
//! - Plate Map / Tidy Long Reshape & programmatic paste (`ImportCommitMode::Reshape`)

mod extract;
mod paste;
mod preview;

use curvebook_doc::{ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, PlacementMode, SheetId};
use curvebook_engine::EngineError;
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::egui_shell::UiIntentOutcome;

use super::{ImportOriginKind, SpreadsheetFileKind, SpreadsheetImportDestination, SpreadsheetReshapeKind};

pub(crate) use extract::{extract_datasheet_grid, extract_resultsheet_grid};
pub use paste::commit_import_paste_dialog;
pub(crate) use paste::serialize_delimited_rows;
#[cfg(test)]
pub(super) use preview::compute_reshape_preview;

pub(super) fn import_source_label(state: &super::ImportState) -> String {
    if !state.file_name.trim().is_empty() {
        state.file_name.clone()
    } else if !state.file_path.trim().is_empty() {
        state.file_path.clone()
    } else {
        String::from("clipboard")
    }
}

pub(super) fn append_import_warnings(app: &mut UiApp, command_id: &str, source_label: &str, extra: &[String]) {
    if extra.is_empty() {
        return;
    }
    if app.import_warnings.warnings.is_empty() {
        app.import_warnings.source_label = source_label.to_owned();
        app.import_warnings.command_id = command_id.to_owned();
    }
    for msg in extra {
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            app.import_warnings.warnings.push(crate::shell_state::ImportWarningItem {
                kind: String::from("warning"),
                source: source_label.to_owned(),
                message: trimmed.to_owned(),
            });
        }
    }
}

/// Which import surface is committing the unified [`super::ImportState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportCommitMode {
    /// Unified single-screen File › Import preview (`ActiveDialog::ImportDataPreview`).
    DataPreview,
    /// Five-stage Import & Paste Special / Paste Link wizard (`app.grid.import.open`).
    Wizard,
    /// Plate Map / Tidy Long Reshape modal (`ActiveDialog::ImportReshape`) or programmatic paste.
    Reshape,
}

/// Execute any import commit mode through one unified pipeline.
///
/// # Errors
/// Returns an [`EngineError`] if inputs are incomplete or the engine rejects the command.
pub fn commit_import(app: &mut UiApp, mode: ImportCommitMode) -> Result<Value, EngineError> {
    match mode {
        ImportCommitMode::DataPreview => {
            let outcome = commit_spreadsheet_import_preview(app)?;
            let payload = match outcome {
                UiIntentOutcome::Engine { outcome, .. } => outcome.payload,
                _ => json!({ "mutated": true }),
            };
            Ok(payload)
        }
        ImportCommitMode::Wizard => commit_wizard(app),
        ImportCommitMode::Reshape => commit_import_paste_dialog(app).map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg)),
    }
}

fn select_first_imported_sheet(app: &mut UiApp, payload: &Value) {
    let first_id = payload
        .get("sheet_id")
        .and_then(Value::as_str)
        .or_else(|| payload.get("imported_sheet_ids").and_then(Value::as_array).and_then(|arr| arr.first()).and_then(Value::as_str));
    if let Some(sid) = first_id {
        let _ = app.execute_typed(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
            sheet_id: sid.to_owned(),
            mode: None,
        }));
    }
}

/// Execute the configured unified spreadsheet import preview against `app.session` (`R10.38`).
///
/// # Errors
/// Returns an [`EngineError`] if no file is loaded, worksheet/filter validation fails, or the
/// underlying engine command returns an error.
pub fn commit_spreadsheet_import_preview(app: &mut UiApp) -> Result<UiIntentOutcome, EngineError> {
    let st = app.grid.import.clone();
    if !st.has_loaded_source() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "choose a .xlsx, .csv, or .tsv file before importing"));
    }
    let merge = st.destination == SpreadsheetImportDestination::AddToCurrentProject;
    let source_label = import_source_label(&st);

    let (command_id, outcome, extra_warnings) = match st.file_kind {
        SpreadsheetFileKind::Xlsx => {
            let is_named = matches!(st.xlsx_target_mode, super::XlsxTargetMode::Table | super::XlsxTargetMode::DefinedName);
            if !is_named && !st.xlsx_sheets.is_empty() && st.selected_xlsx_sheet_names().is_empty() {
                return Err(EngineError::with_code(ErrorCode::BadInput, "select at least one worksheet before importing"));
            }
            let Some(params) = st.build_xlsx_import_params() else {
                return Err(EngineError::with_code(ErrorCode::BadInput, "choose a valid .xlsx workbook before importing"));
            };
            let out = app.execute_session_ui_cmd("table.importXlsx", params)?;
            if !merge {
                app.session_mut().set_file_path(None, false);
            }
            select_first_imported_sheet(app, &out.payload);
            (String::from("table.importXlsx"), out, Vec::new())
        }
        SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
            let prepared = st.prepare_delimited_for_import().map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
            let title = st.default_title_stem();
            let archetype_str = prepared.resolved_kind.as_wire_name();
            let delim_str = prepared.csv_opts.delimiter.to_string();
            let dec_str = prepared.csv_opts.decimal_separator.to_string();
            let use_live_link = st.is_live_link && st.supports_live_link();

            app.execute_atomic_group(|a| {
                if !merge {
                    a.execute_session_typed_cmd(curvebook_engine::EngineCommand::ProjectNew(curvebook_engine::cmd::project::NewProjectParams {
                        title: Some(title.clone()),
                        discard_unsaved: None,
                    }))?;
                }
                let (cmd_id, out, extra_warnings) = if use_live_link {
                    let created = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::SheetCreateData(
                        curvebook_engine::cmd::sheet::CreateDataParams {
                            kind: Some(archetype_str.to_owned()),
                            title: Some(title.clone()),
                            auto_graph: Some(false),
                            ..Default::default()
                        },
                    ))?;
                    let target_id = created
                        .payload
                        .get("sheet_id")
                        .and_then(Value::as_str)
                        .and_then(|s| SheetId::try_new(s).ok())
                        .or_else(|| a.session().document().data_sheets.last().map(|s| s.id.clone()))
                        .ok_or_else(|| EngineError::with_code(ErrorCode::Conflict, "failed to create target data sheet for linked import"))?;
                    let link_spec = ImportLinkSpec {
                        source: LinkSource::ExternalDelimitedFile {
                            path: st.file_path.trim().to_owned(),
                            relative_path: None,
                            delimiter: prepared.csv_opts.delimiter,
                            decimal_separator: prepared.csv_opts.decimal_separator,
                        },
                        filter: prepared.raw_filter.clone(),
                        placement: ImportPlacementSpec {
                            mode: PlacementMode::Overwrite,
                            transpose: st.reshape.kind == SpreadsheetReshapeKind::Transpose,
                            propagate_title_header: st.header_rows > 0,
                            skip_contiguous_blanks: st.reshape.skip_blank_rows,
                            reshape: if st.reshape.kind == SpreadsheetReshapeKind::RowWrapBlock {
                                curvebook_doc::ImportReshapeMode::ByRows { values_per_row: st.reshape.values_per_row.max(1), wrap_after_rows: None }
                            } else {
                                curvebook_doc::ImportReshapeMode::None
                            },
                            ..ImportPlacementSpec::default()
                        },
                    };
                    let link_id = (!st.link_id.trim().is_empty()).then(|| st.link_id.trim().to_owned());
                    let out = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::TablePasteLink(
                        curvebook_engine::cmd::table::PasteLinkParams {
                            target_sheet_id: target_id.as_str().to_owned(),
                            link_id,
                            link_spec: Some(json!(link_spec)),
                            record_source_constants: Some(st.record_source_constants),
                            ..Default::default()
                        },
                    ))?;
                    let _ = a.execute_typed(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
                        sheet_id: target_id.as_str().to_owned(),
                        mode: None,
                    }));
                    (String::from("table.pasteLink"), out, Vec::new())
                } else {
                    let thousands_param = if !st.thousands_separator.conflicts_with_decimal(st.decimal_separator) {
                        st.thousands_separator.wire_param().map(str::to_owned)
                    } else {
                        None
                    };
                    let column_roles_param = if prepared.resolved_kind == curvebook_doc::TableKind::MultipleVariables && !st.column_roles.is_empty() {
                        let mut m = std::collections::BTreeMap::new();
                        for (&col_idx, &role) in &st.column_roles {
                            let role_str = match role {
                                curvebook_doc::VariableRole::Continuous => "continuous",
                                curvebook_doc::VariableRole::Categorical => "categorical",
                                curvebook_doc::VariableRole::Label => "label",
                                curvebook_doc::VariableRole::Calculated => continue,
                            };
                            m.insert(col_idx.to_string(), role_str.to_owned());
                        }
                        (!m.is_empty()).then_some(m)
                    } else {
                        None
                    };
                    let mut csv_params = curvebook_engine::cmd::table::ImportCsvParams {
                        title: Some(title.clone()),
                        archetype: Some(archetype_str.to_owned()),
                        delimiter: Some(delim_str.clone()),
                        decimal_separator: Some(dec_str.clone()),
                        thousands_separator: thousands_param,
                        has_header: Some(st.header_rows > 0),
                        header_rows: Some(st.header_rows),
                        has_row_titles: Some(st.has_row_titles),
                        split_by_column: prepared.split_by_column,
                        extract_preamble_info: prepared.extract_preamble_info.then_some(true),
                        record_source_constants: st.record_source_constants.then_some(true),
                        column_roles: column_roles_param,
                        ..Default::default()
                    };
                    if prepared.use_disk_path {
                        csv_params.path = Some(st.file_path.trim().to_owned());
                    } else {
                        csv_params.csv = Some(prepared.csv_text.clone());
                    }
                    let mut csv_filter = prepared.filter.clone();
                    let extra_filter_warnings = super::command_params::ignored_non_live_filter_warnings(&csv_filter);
                    csv_filter.missing_sentinels.clear();
                    csv_filter.filter_pattern = None;
                    if csv_filter != ImportFilterSpec::default() {
                        csv_params.filter = Some(json!(csv_filter));
                    }
                    let out = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::TableImportCsv(csv_params))?;
                    select_first_imported_sheet(a, &out.payload);
                    (String::from("table.importCsv"), out, extra_filter_warnings)
                };
                Ok::<_, EngineError>((cmd_id, out, extra_warnings))
            })?
        }
    };

    app.record_import_warnings_with_modal(&command_id, &source_label, &outcome, false);
    append_import_warnings(app, &command_id, &source_label, &extra_warnings);
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    app.nav.welcome.open = false;
    app.sync_views();
    Ok(UiIntentOutcome::Engine { command_id, outcome })
}

fn validate_wizard_internal_source(app: &UiApp, target_id: &SheetId) -> Result<(), EngineError> {
    if matches!(app.grid.import.origin_kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet) {
        let Some(src_id) = app.grid.import.source_sheet_id.as_ref() else {
            return Err(EngineError::with_code(ErrorCode::Conflict, "select a source sheet before committing an internal link or import"));
        };
        if src_id == target_id {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("cannot link or import sheet `{}` onto itself; choose a different source or target sheet", target_id.as_str()),
            ));
        }
    }
    Ok(())
}

fn commit_wizard(app: &mut UiApp) -> Result<Value, EngineError> {
    // Keep the user's pre-commit wizard settings intact if commit fails (`CB-1822`).
    let saved_import = app
        .egui_views
        .import_wizard
        .wizard
        .pending_commit
        .as_mut()
        .and_then(|p| p.commit_state.take())
        .map(|commit_wiz| std::mem::replace(&mut app.grid.import, *commit_wiz));
    let res = commit_wizard_inner(app);
    if res.is_err()
        && let Some(prev) = saved_import
    {
        app.grid.import = prev;
    }
    res
}

fn commit_wizard_inner(app: &mut UiApp) -> Result<Value, EngineError> {
    let source_label = import_source_label(&app.grid.import);
    if app.grid.import.origin_kind == ImportOriginKind::XlsxWorkbook {
        if !app.grid.import.xlsx_sheets.is_empty() && app.grid.import.selected_xlsx_sheet_names().is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "select at least one worksheet before importing the .xlsx workbook"));
        }
        let Some(params) = app.grid.import.build_xlsx_import_params() else {
            return Err(EngineError::with_code(ErrorCode::BadInput, "choose an .xlsx file path or load workbook bytes before importing"));
        };
        let outcome = app.execute_command("table.importXlsx", params)?;
        app.record_import_warnings_with_modal("table.importXlsx", &source_label, &outcome, false);
        app.egui_views.import_wizard.wizard.pending_commit = None;
        app.grid.import.close_wizard();
        return Ok(
            json!({ "action": "ok", "command_id": "table.importXlsx", "closed": true, "mutated": outcome.mutated, "payload": outcome.payload }),
        );
    }
    if matches!(app.grid.import.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile)
        && !app.grid.import.is_live_link
        && app.grid.import.effective_split_by_column().is_some()
    {
        let Some(params) = app.grid.import.build_csv_import_params("Imported Data") else {
            return Err(EngineError::with_code(ErrorCode::BadInput, "enter delimited text or a CSV file path before splitting by column"));
        };
        let mut extra_warnings = super::command_params::ignored_non_live_filter_warnings(&app.grid.import.filter);
        if !app.grid.import.filter.parse_asterisk_exclusions {
            extra_warnings.push(String::from(
                "split_by_column import with parse_asterisk_exclusions=false cannot post-restore pre-excluded cells across split sheets.",
            ));
        }
        let outcome = app.execute_command("table.importCsv", params)?;
        app.record_import_warnings_with_modal("table.importCsv", &source_label, &outcome, false);
        append_import_warnings(app, "table.importCsv", &source_label, &extra_warnings);
        app.egui_views.import_wizard.wizard.pending_commit = None;
        app.grid.import.close_wizard();
        return Ok(
            json!({ "action": "ok", "command_id": "table.importCsv", "closed": true, "mutated": outcome.mutated, "payload": outcome.payload }),
        );
    }

    let pending_meta = app.egui_views.import_wizard.wizard.pending_commit.clone().unwrap_or_default();
    let result = app.execute_atomic_group(|app| {
        let (target_id, primary_cmd, primary_outcome) = {
            let doc = app.document();
            let existing_target = app
                .grid
                .import
                .target_sheet_id
                .as_ref()
                .filter(|id| doc.data_sheet(id).is_some())
                .cloned()
                .or_else(|| doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()).cloned());
            if let Some(id) = existing_target {
                validate_wizard_internal_source(app, &id)?;
                let tool_intent = app.grid.import.build_command_intent(&id, Some(app.document()));
                let outcome = app.execute_command(&tool_intent.command_id, tool_intent.params)?;
                (id, tool_intent.command_id, outcome)
            } else if doc.data_sheets.is_empty()
                && matches!(app.grid.import.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile)
            {
                if app.grid.import.origin_kind == ImportOriginKind::ExternalDelimitedFile
                    && !app.grid.import.is_live_link
                    && app.grid.import.raw_text.trim().is_empty()
                    && !app.grid.import.file_path.trim().is_empty()
                {
                    let Some(params) = app.grid.import.build_csv_import_params("Imported Data") else {
                        return Err(EngineError::with_code(ErrorCode::BadInput, "choose a CSV file path before importing"));
                    };
                    let outcome = app.execute_command("table.importCsv", params)?;
                    let created_id = outcome
                        .payload
                        .get("sheet_id")
                        .and_then(Value::as_str)
                        .and_then(|s| SheetId::try_new(s).ok())
                        .or_else(|| app.document().data_sheets.last().map(|s| s.id.clone()))
                        .ok_or_else(|| EngineError::with_code(ErrorCode::Conflict, "failed to resolve imported data sheet"))?;
                    (created_id, String::from("table.importCsv"), outcome)
                } else {
                    let created =
                        app.execute_typed(curvebook_engine::EngineCommand::SheetCreateData(curvebook_engine::cmd::sheet::CreateDataParams {
                            kind: Some(String::from("Column")),
                            title: Some(String::from("Imported Data")),
                            auto_info: Some(true),
                            ..Default::default()
                        }))?;
                    let created_id = created
                        .payload
                        .get("sheet_id")
                        .and_then(Value::as_str)
                        .and_then(|s| SheetId::try_new(s).ok())
                        .or_else(|| app.document().data_sheets.last().map(|s| s.id.clone()))
                        .ok_or_else(|| EngineError::with_code(ErrorCode::Conflict, "failed to create target data sheet for import wizard"))?;
                    let tool_intent = app.grid.import.build_command_intent(&created_id, Some(app.document()));
                    let outcome = app.execute_command(&tool_intent.command_id, tool_intent.params)?;
                    (created_id, tool_intent.command_id, outcome)
                }
            } else {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    "no target data sheet available for import wizard; activate or select a target data sheet first",
                ));
            }
        };

        let info_target_id = app
            .document()
            .data_sheet(&target_id)
            .and_then(|d| d.info_sheet_id.clone())
            .filter(|iid| app.document().info_sheet(iid).is_some())
            .or_else(|| app.document().info_sheets.first().map(|i| i.id.clone()));

        if let Some(info_id) = info_target_id {
            for (key, val_json) in &pending_meta.extracted_kv_json {
                if let Ok(val) = serde_json::from_str::<Value>(val_json) {
                    let _ = app.execute_typed(curvebook_engine::EngineCommand::InfoSetConstant(curvebook_engine::cmd::info::SetConstantParams {
                        sheet_id: Some(info_id.as_str().to_owned()),
                        name: key.clone(),
                        value: val,
                        units: None,
                        kind: None,
                    }))?;
                }
            }
            if let Some(note_text) = &pending_meta.info_note_text {
                let _ = app.execute_typed(curvebook_engine::EngineCommand::InfoSetNote(curvebook_engine::cmd::info::SetNoteParams {
                    sheet_id: Some(info_id.as_str().to_owned()),
                    text: note_text.clone(),
                    append: Some(true),
                }))?;
            }
        }
        Ok::<(String, curvebook_engine::CommandOutcome), EngineError>((primary_cmd, primary_outcome))
    })?;

    let extra_warnings =
        if result.0 == "table.pasteLink" { Vec::new() } else { super::command_params::ignored_non_live_filter_warnings(&app.grid.import.filter) };
    app.record_import_warnings_with_modal(&result.0, &source_label, &result.1, false);
    append_import_warnings(app, &result.0, &source_label, &extra_warnings);
    app.egui_views.import_wizard.wizard.pending_commit = None;
    app.grid.import.close_wizard();
    Ok(json!({ "action": "ok", "command_id": result.0, "closed": true, "mutated": result.1.mutated, "payload": result.1.payload }))
}

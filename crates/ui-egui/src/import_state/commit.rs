//! Single unified import commit pipeline (`R16.33`) powering:
//! - File › Import spreadsheet preview (`ImportCommitMode::DataPreview`)
//! - Five-stage Paste Special / Paste Link wizard (`ImportCommitMode::Wizard`)
//! - Plate Map / Tidy Long Reshape & programmatic paste (`ImportCommitMode::Reshape`)

use curvebook_doc::{
    Cell, CellValue, CiBound, DataSheet, ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, PlacementMode, ResultCell,
    SheetId, TableArchetype, TableKind, default_column_label, infer_number_separators,
};
use curvebook_engine::EngineError;
use curvebook_format::{CsvOptions, collapse_merged_header_rows, parse_delimited_records, write_delimited_records};
use curvebook_transform::{TargetArchetypeKind, pivot_tidy_long_to_datasheet};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::egui_shell::UiIntentOutcome;
use crate::grid_view::format_cell_display;
use crate::i18n::LocalePreset;

use super::{
    ImportOriginKind, ImportReshapeMode, ImportState, SpreadsheetFileKind, SpreadsheetImportDestination, SpreadsheetReshapeKind,
    sync_text_buffers_into_state, table_kind_param_name,
};

/// Which import surface is committing the unified [`ImportState`].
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
    let source_label = if !st.file_name.trim().is_empty() { st.file_name.clone() } else { st.file_path.clone() };

    let (command_id, outcome) = match st.file_kind {
        SpreadsheetFileKind::Xlsx => {
            if !st.xlsx_sheets.is_empty() && st.selected_xlsx_sheet_names().is_empty() {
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
            (String::from("table.importXlsx"), out)
        }
        SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
            let prepared = st.prepare_delimited_for_import().map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
            let title = st.default_title_stem();
            let archetype_str = table_kind_param_name(prepared.resolved_kind);
            let delim_str = prepared.csv_opts.delimiter.to_string();
            let dec_str = prepared.csv_opts.decimal_separator.to_string();
            let use_live_link = st.is_live_link && st.supports_live_link();

            app.execute_atomic_group(|a| {
                if !merge {
                    a.execute_session_typed_cmd(curvebook_engine::EngineCommand::ProjectNew(curvebook_engine::cmd::project::NewProjectParams {
                        title: Some(title.clone()),
                    }))?;
                }
                let (cmd_id, out) = if use_live_link {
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
                            ..Default::default()
                        },
                    ))?;
                    let _ = a.execute_typed(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
                        sheet_id: target_id.as_str().to_owned(),
                        mode: None,
                    }));
                    (String::from("table.pasteLink"), out)
                } else {
                    let mut csv_params = curvebook_engine::cmd::table::ImportCsvParams {
                        title: Some(title.clone()),
                        archetype: Some(archetype_str.to_owned()),
                        delimiter: Some(delim_str.clone()),
                        decimal_separator: Some(dec_str.clone()),
                        has_header: Some(st.header_rows > 0),
                        header_rows: Some(st.header_rows),
                        has_row_titles: Some(st.has_row_titles),
                        split_by_column: prepared.split_by_column,
                        extract_preamble_info: prepared.extract_preamble_info.then_some(true),
                        ..Default::default()
                    };
                    if prepared.use_disk_path {
                        csv_params.path = Some(st.file_path.trim().to_owned());
                    } else {
                        csv_params.csv = Some(prepared.csv_text.clone());
                    }
                    if prepared.filter != ImportFilterSpec::default() {
                        csv_params.filter = Some(json!(prepared.filter));
                    }
                    let out = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::TableImportCsv(csv_params))?;
                    select_first_imported_sheet(a, &out.payload);
                    (String::from("table.importCsv"), out)
                };
                Ok::<_, EngineError>((cmd_id, out))
            })?
        }
    };

    app.record_import_warnings_with_modal(&command_id, &source_label, &outcome, false);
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
    if app.grid.import.origin_kind == ImportOriginKind::XlsxWorkbook {
        if !app.grid.import.xlsx_sheets.is_empty() && app.grid.import.selected_xlsx_sheet_names().is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "select at least one worksheet before importing the .xlsx workbook"));
        }
        let Some(params) = app.grid.import.build_xlsx_import_params() else {
            return Err(EngineError::with_code(ErrorCode::BadInput, "choose an .xlsx file path or load workbook bytes before importing"));
        };
        let outcome = app.execute_command("table.importXlsx", params)?;
        app.egui_views.import_wizard.pending_commit = None;
        app.grid.import.open = false;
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
        let outcome = app.execute_command("table.importCsv", params)?;
        app.egui_views.import_wizard.pending_commit = None;
        app.grid.import.open = false;
        return Ok(
            json!({ "action": "ok", "command_id": "table.importCsv", "closed": true, "mutated": outcome.mutated, "payload": outcome.payload }),
        );
    }

    let pending_meta = app.egui_views.import_wizard.pending_commit.clone().unwrap_or_default();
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
                        sheet_id: info_id.as_str().to_owned(),
                        name: key.clone(),
                        value: val,
                        units: None,
                        kind: None,
                    }))?;
                }
            }
            if let Some(note_text) = &pending_meta.info_note_text {
                let _ = app.execute_typed(curvebook_engine::EngineCommand::InfoSetNote(curvebook_engine::cmd::info::SetNoteParams {
                    sheet_id: info_id.as_str().to_owned(),
                    text: note_text.clone(),
                    append: Some(true),
                }))?;
            }
        }
        Ok::<(String, curvebook_engine::CommandOutcome), EngineError>((primary_cmd, primary_outcome))
    })?;

    app.egui_views.import_wizard.pending_commit = None;
    app.grid.import.open = false;
    Ok(json!({ "action": "ok", "command_id": result.0, "closed": true, "mutated": result.1.mutated, "payload": result.1.payload }))
}

/// Execute the configured `ImportReshape` / programmatic paste operation via unified [`ImportState`].
///
/// # Errors
/// Returns a descriptive error string when inputs are incomplete or the engine rejects the command.
pub fn commit_import_paste_dialog(app: &mut UiApp) -> Result<Value, String> {
    sync_text_buffers_into_state(app);
    let state = app.grid.import.clone();
    execute_reshape_or_paste_commit(app, &state)
}

fn effective_text(app: &UiApp, wid: &str, fallback: &str) -> String {
    app.interaction.text_field_buffers.get(wid).map_or_else(|| fallback.to_owned(), |b| b.text.clone())
}

fn effective_source_text(app: &UiApp, state: &ImportState) -> String {
    let fallback = if !app.grid.import_reshape.tidy_csv.is_empty() { app.grid.import_reshape.tidy_csv.as_str() } else { state.raw_text.as_str() };
    effective_text(app, "import_paste.input.csv", fallback)
}

fn is_fast_path_tidy_pivot(app: &UiApp, state: &ImportState) -> bool {
    let st = &app.grid.import_reshape;
    state.row_wrap_width == 0
        && state.filter.row_window.is_none()
        && state.filter.col_window.is_none()
        && state.filter.decimate_every_k.is_none_or(|k| k <= 1)
        && state.filter_pattern.trim().is_empty()
        && state.exclude_predicate.trim().is_empty()
        && !state.placement.transpose
        && state.filter.unstack_group_column.is_none()
        && !state.has_row_titles
        && !state.placement.skip_contiguous_blanks
        && state.header_rows > 0
        && state.filter.parse_asterisk_exclusions
        && state.encoding.eq_ignore_ascii_case("utf-8")
        && !state.target_existing_sheet
        && effective_source_text(app, state) == st.tidy_csv
        && effective_text(app, "import_paste.input.group_col", &st.group_col) == st.group_col
        && effective_text(app, "import_paste.input.value_col", &st.value_col) == st.value_col
}

fn placement_mode_wire_name(mode: PlacementMode) -> &'static str {
    match mode {
        PlacementMode::Overwrite => "overwrite",
        PlacementMode::InsertRows => "insert_rows",
        PlacementMode::AppendRows => "append_rows",
        PlacementMode::AppendColumns => "append_columns",
    }
}

fn table_kind_wire_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Column => "Column",
        TableKind::Grouped => "Grouped",
        TableKind::Xy => "XY",
        TableKind::MultipleVariables => "MultipleVariables",
        TableKind::Contingency => "Contingency",
        TableKind::Survival => "Survival",
        TableKind::PartsOfWhole => "PartsOfWhole",
        TableKind::Nested => "Nested",
    }
}

fn execute_reshape_or_paste_commit(app: &mut UiApp, state: &ImportState) -> Result<Value, String> {
    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape) || state.origin_kind == ImportOriginKind::Reshape {
        if matches!(app.grid.import_reshape.mode, ImportReshapeMode::Plate96 | ImportReshapeMode::Plate384) {
            let intent = app.grid.import_reshape.build_import_intent()?;
            return app.execute_atomic_group(|a| {
                let out = a.execute_command(&intent.command_id, intent.params).map_err(|e| e.to_string())?;
                maybe_append_provenance_to_info(a, state, out.payload.get("sheet_id").and_then(Value::as_str))?;
                Ok(out.payload)
            });
        }
        if is_fast_path_tidy_pivot(app, state) {
            let intent = app.grid.import_reshape.build_import_intent()?;
            return app.execute_atomic_group(|a| {
                let out = a.execute_command(&intent.command_id, intent.params).map_err(|e| e.to_string())?;
                maybe_append_provenance_to_info(a, state, out.payload.get("sheet_id").and_then(Value::as_str))?;
                Ok(out.payload)
            });
        }
    }

    if state.origin_kind == ImportOriginKind::XlsxWorkbook {
        let Some(params) = state.build_xlsx_import_params() else {
            return Err(String::from("XLSX import requires a workbook path or bytes payload"));
        };
        return app.execute_atomic_group(|a| {
            let out = a.execute_command("table.importXlsx", params).map_err(|e| e.to_string())?;
            let first_sid = out.payload.get("imported_sheet_ids").and_then(Value::as_array).and_then(|arr| arr.first()).and_then(Value::as_str);
            maybe_append_provenance_to_info(a, state, first_sid)?;
            Ok(out.payload)
        });
    }

    if state.origin_kind == ImportOriginKind::ExternalDelimitedFile && effective_source_text(app, state).trim().is_empty() {
        let path = effective_text(app, "import_paste.input.path", &state.file_path);
        if path.trim().is_empty() {
            return Err(String::from(if state.is_live_link {
                "live external CSV link requires a file path"
            } else {
                "external CSV import requires a file path or CSV text"
            }));
        }
        if state.is_live_link {
            return commit_external_csv_live(app, state, &path);
        }
        return commit_external_csv_non_live(app, state, &path);
    }

    let preview = compute_reshape_preview(app, state);
    if let Some(err) = preview.validation_error {
        return Err(err);
    }

    if state.is_live_link
        && matches!(
            state.origin_kind,
            ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet | ImportOriginKind::ExternalDelimitedFile
        )
    {
        let target_id = resolve_existing_target_sheet(app, state)?;
        let mut params = serde_json::Map::new();
        params.insert(String::from("target_sheet_id"), json!(target_id.as_str()));
        params.insert(String::from("filter"), json!(state.filter));
        params.insert(String::from("anchor"), json!(state.placement.anchor));
        params.insert(String::from("mode"), json!(placement_mode_wire_name(state.placement.mode)));
        params.insert(String::from("transpose"), json!(state.placement.transpose));
        params.insert(String::from("propagate_title_header"), json!(state.placement.propagate_title_header));
        params.insert(String::from("skip_contiguous_blanks"), json!(state.placement.skip_contiguous_blanks));
        if !state.link_id.trim().is_empty() {
            params.insert(String::from("link_id"), json!(state.link_id.trim()));
        }
        if !state.provenance_note.trim().is_empty() {
            params.insert(String::from("provenance"), json!(state.provenance_note.trim()));
        }
        if !state.exclude_predicate.trim().is_empty() {
            params.insert(String::from("exclude_row_predicate"), json!(state.exclude_predicate.trim()));
        }
        if matches!(state.origin_kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet) {
            let src = state.source_sheet_id.as_ref().ok_or_else(|| String::from("select an internal source sheet first"))?;
            params.insert(String::from("source_sheet_id"), json!(src.as_str()));
        } else {
            let path = effective_text(app, "import_paste.input.path", &state.file_path);
            if path.trim().is_empty() {
                return Err(String::from("live external CSV link requires a file path"));
            }
            params.insert(String::from("source_path"), json!(path.trim()));
            params.insert(String::from("delimiter"), json!(app.grid.import_reshape.tidy_delimiter.to_string()));
            params.insert(String::from("decimal_separator"), json!(app.grid.import_reshape.decimal_separator.to_string()));
        }
        return app.execute_atomic_group(|a| {
            let out = a.execute_command("table.pasteLink", Value::Object(params)).map_err(|e| e.to_string())?;
            maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
            Ok(out.payload)
        });
    }

    if state.target_existing_sheet {
        let target_id = resolve_existing_target_sheet(app, state)?;
        let tsv = serialize_preview_as_tsv(&preview, state.placement.propagate_title_header);
        if tsv.trim().is_empty() {
            return Err(String::from("no data rows available to paste after filtering"));
        }
        return app.execute_atomic_group(|a| {
            let out = a
                .execute_command(
                    "table.paste",
                    json!({
                        "sheet_id": target_id.as_str(),
                        "text": tsv,
                        "delimiter": "\t",
                        "decimal_separator": ".",
                        "start_row": state.placement.anchor.row,
                        "start_col": state.placement.anchor.col,
                        "start_subcol": state.placement.anchor.subcol,
                        "mode": placement_mode_wire_name(state.placement.mode),
                        "propagate_title_header": state.placement.propagate_title_header,
                        "skip_contiguous_blanks": false,
                        "transpose": false,
                    }),
                )
                .map_err(|e| e.to_string())?;
            let placed_start_row = out
                .payload
                .pointer("/target_range/start/row")
                .and_then(Value::as_u64)
                .and_then(|r| usize::try_from(r).ok())
                .unwrap_or(state.placement.anchor.row);
            if !state.filter.parse_asterisk_exclusions {
                let placed_start_col = out
                    .payload
                    .pointer("/target_range/start/col")
                    .and_then(Value::as_u64)
                    .and_then(|c| usize::try_from(c).ok())
                    .unwrap_or(state.placement.anchor.col);
                let placed_start_sub = out
                    .payload
                    .pointer("/target_range/start/subcol")
                    .and_then(Value::as_u64)
                    .and_then(|s| usize::try_from(s).ok())
                    .unwrap_or(state.placement.anchor.subcol);
                restore_unexcluded_asterisk_cells(a, target_id.as_str(), &preview.rows, placed_start_row, placed_start_col, placed_start_sub, false)?;
            }
            if (state.has_row_titles
                || state.placement.transpose
                || matches!(state.origin_kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet))
                && !preview.row_labels.is_empty()
                && !preview.rows.is_empty()
            {
                let titles: Vec<Option<String>> = preview
                    .row_labels
                    .iter()
                    .take(preview.rows.len())
                    .map(|lbl| {
                        let trimmed = lbl.trim();
                        (!trimmed.is_empty()).then(|| trimmed.to_owned())
                    })
                    .collect();
                if titles.iter().any(Option::is_some) {
                    a.execute_command(
                        "table.setRowTitles",
                        json!({
                            "sheet_id": target_id.as_str(),
                            "start_row": placed_start_row,
                            "titles": titles,
                        }),
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
            Ok(out.payload)
        });
    }

    let csv_text = serialize_preview_as_csv_with_headers(&preview);
    if csv_text.trim().is_empty() {
        return Err(String::from("no rows available to import"));
    }
    let title = {
        let raw = app.grid.import_reshape.title.trim();
        if raw.is_empty() { String::from("Imported Table") } else { raw.to_owned() }
    };
    let target_kind = app.grid.import_reshape.target_kind;
    let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
    app.execute_atomic_group(|a| {
        let out = a
            .execute_command(
                "table.importCsv",
                json!({
                    "title": title,
                    "archetype": table_kind_wire_name(target_kind),
                    "subcolumn_mode": subcol_wire,
                    "replicates": 1,
                    "csv": csv_text,
                    "delimiter": "\t",
                    "decimal_separator": ".",
                    "has_header": true,
                    "header_rows": 1,
                    "has_row_titles": !preview.row_labels.is_empty(),
                }),
            )
            .map_err(|e| e.to_string())?;
        let new_sid = out.payload.get("sheet_id").and_then(Value::as_str);
        if !state.filter.parse_asterisk_exclusions
            && let Some(sid) = new_sid
        {
            restore_unexcluded_asterisk_cells(a, sid, &preview.rows, 0, 0, 0, target_kind == TableKind::Xy)?;
        }
        maybe_append_provenance_to_info(a, state, new_sid)?;
        Ok(out.payload)
    })
}

fn commit_external_csv_live(app: &mut UiApp, state: &ImportState, path: &str) -> Result<Value, String> {
    let target_id = resolve_existing_target_sheet(app, state)?;
    let mut params = serde_json::Map::new();
    params.insert(String::from("target_sheet_id"), json!(target_id.as_str()));
    params.insert(String::from("filter"), json!(state.filter));
    params.insert(String::from("anchor"), json!(state.placement.anchor));
    params.insert(String::from("mode"), json!(placement_mode_wire_name(state.placement.mode)));
    params.insert(String::from("transpose"), json!(state.placement.transpose));
    params.insert(String::from("propagate_title_header"), json!(state.placement.propagate_title_header));
    params.insert(String::from("skip_contiguous_blanks"), json!(state.placement.skip_contiguous_blanks));
    if !state.link_id.trim().is_empty() {
        params.insert(String::from("link_id"), json!(state.link_id.trim()));
    }
    if !state.provenance_note.trim().is_empty() {
        params.insert(String::from("provenance"), json!(state.provenance_note.trim()));
    }
    if !state.exclude_predicate.trim().is_empty() {
        params.insert(String::from("exclude_row_predicate"), json!(state.exclude_predicate.trim()));
    }
    params.insert(String::from("source_path"), json!(path.trim()));
    params.insert(String::from("delimiter"), json!(app.grid.import_reshape.tidy_delimiter.to_string()));
    params.insert(String::from("decimal_separator"), json!(app.grid.import_reshape.decimal_separator.to_string()));
    app.execute_atomic_group(|a| {
        let out = a.execute_command("table.pasteLink", Value::Object(params)).map_err(|e| e.to_string())?;
        maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
        Ok(out.payload)
    })
}

fn commit_external_csv_non_live(app: &mut UiApp, state: &ImportState, path: &str) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    params.insert(String::from("path"), json!(path.trim()));
    params.insert(String::from("link"), json!(false));
    params.insert(String::from("delimiter"), json!(app.grid.import_reshape.tidy_delimiter.to_string()));
    params.insert(String::from("decimal_separator"), json!(app.grid.import_reshape.decimal_separator.to_string()));
    params.insert(String::from("has_header"), json!(state.header_rows > 0));
    params.insert(String::from("header_rows"), json!(state.header_rows));
    params.insert(String::from("has_row_titles"), json!(state.has_row_titles));
    let target_id_opt = if state.target_existing_sheet {
        let target_id = resolve_existing_target_sheet(app, state)?;
        params.insert(String::from("sheet_id"), json!(target_id.as_str()));
        params.insert(String::from("filter"), json!(state.filter));
        params.insert(String::from("anchor"), json!(state.placement.anchor));
        params.insert(String::from("mode"), json!(placement_mode_wire_name(state.placement.mode)));
        params.insert(String::from("propagate_title_header"), json!(state.placement.propagate_title_header));
        params.insert(String::from("skip_contiguous_blanks"), json!(state.placement.skip_contiguous_blanks));
        params.insert(String::from("transpose"), json!(state.placement.transpose));
        Some(target_id)
    } else {
        let raw_title = app.grid.import_reshape.title.trim();
        let title = if raw_title.is_empty() { "Imported Table" } else { raw_title };
        let target_kind = app.grid.import_reshape.target_kind;
        let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
        params.insert(String::from("title"), json!(title));
        params.insert(String::from("archetype"), json!(table_kind_wire_name(target_kind)));
        params.insert(String::from("subcolumn_mode"), json!(subcol_wire));
        params.insert(String::from("replicates"), json!(1));
        None
    };
    app.execute_atomic_group(|a| {
        let out = a.execute_command("table.importCsv", Value::Object(params)).map_err(|e| e.to_string())?;
        let resolved_sid = target_id_opt.as_ref().map_or_else(|| out.payload.get("sheet_id").and_then(Value::as_str), |id| Some(id.as_str()));
        maybe_append_provenance_to_info(a, state, resolved_sid)?;
        Ok(out.payload)
    })
}

fn restore_unexcluded_asterisk_cells(
    app: &mut UiApp,
    sheet_id: &str,
    rows: &[Vec<Cell>],
    start_row: usize,
    start_col: usize,
    start_subcol: usize,
    first_col_is_x: bool,
) -> Result<(), String> {
    let ds_opt = app.document().data_sheet(&SheetId::new(sheet_id)).cloned();
    let x_subs = if first_col_is_x {
        match ds_opt.as_ref().map(|d| &d.archetype) {
            Some(TableArchetype::Xy(xy)) => xy.x_mode.subcolumn_count().max(1),
            _ => 1,
        }
    } else {
        0
    };
    let base_flat = ds_opt.as_ref().map_or(start_col, |ds| crate::grid_view::flat_index_for_coord(&ds.archetype, start_col, start_subcol));
    let mut cell_edits = Vec::new();
    let mut x_edits = Vec::new();
    for (r_off, row) in rows.iter().enumerate() {
        for (c_off, cell) in row.iter().enumerate() {
            if !cell.excluded
                && let CellValue::Text(s) = &cell.value
                && (s.starts_with('*') || s.ends_with('*'))
            {
                let target_row = start_row + r_off;
                if first_col_is_x && c_off < x_subs {
                    x_edits.push(json!({
                        "row": target_row,
                        "subcol": c_off,
                        "value": s,
                        "excluded": false,
                        "parse_asterisk_exclusion": false,
                    }));
                } else {
                    let data_c_off = c_off.saturating_sub(x_subs);
                    let (target_col, target_subcol) = ds_opt
                        .as_ref()
                        .and_then(|ds| crate::grid_view::resolve_flat_coord(&ds.archetype, base_flat + data_c_off))
                        .unwrap_or((start_col + data_c_off, start_subcol));
                    cell_edits.push(json!({
                        "row": target_row,
                        "col": target_col,
                        "subcol": target_subcol,
                        "value": s,
                        "excluded": false,
                        "parse_asterisk_exclusion": false,
                    }));
                }
            }
        }
    }
    if !x_edits.is_empty() {
        app.execute_command("table.setXCells", json!({ "sheet_id": sheet_id, "edits": x_edits })).map_err(|e| e.to_string())?;
    }
    if !cell_edits.is_empty() {
        app.execute_command("table.setCells", json!({ "sheet_id": sheet_id, "edits": cell_edits })).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn resolve_existing_target_sheet(app: &UiApp, state: &ImportState) -> Result<SheetId, String> {
    if let Some(id) = &state.target_sheet_id
        && app.document().data_sheet(id).is_some()
    {
        return Ok(id.clone());
    }
    if let Some(active) = app.document().active_sheet_id.as_ref().filter(|id| app.document().data_sheet(id).is_some()) {
        return Ok(active.clone());
    }
    app.document().data_sheets.first().map(|d| d.id.clone()).ok_or_else(|| String::from("no target data sheet exists"))
}

fn maybe_append_provenance_to_info(app: &mut UiApp, state: &ImportState, target_sheet_id: Option<&str>) -> Result<(), String> {
    if !state.record_in_info_sheet || state.provenance_note.trim().is_empty() {
        return Ok(());
    }
    let info_id = target_sheet_id
        .and_then(|sid| app.document().data_sheet(&SheetId::new(sid)).and_then(|d| d.info_sheet_id.clone()))
        .or_else(|| app.document().info_sheets.first().map(|i| i.id.clone()));
    let Some(iid) = info_id else {
        return Ok(());
    };
    let line = format!("- [Import {}] {}", state.link_id.trim(), state.provenance_note.trim());
    let _ = app.execute_typed(curvebook_engine::EngineCommand::InfoSetNote(curvebook_engine::cmd::info::SetNoteParams {
        sheet_id: iid.as_str().to_owned(),
        text: line,
        append: Some(true),
    }));
    Ok(())
}

fn format_preview_cell_preserving_newlines(cell: &Cell) -> String {
    let base = match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) => v.to_string(),
        CellValue::Text(s) => s.clone(),
    };
    if cell.excluded && !base.is_empty() && !base.ends_with('*') { format!("{base}*") } else { base }
}

fn serialize_preview_as_tsv(preview: &ReshapePreviewGrid, include_headers: bool) -> String {
    let mut records: Vec<Vec<String>> = Vec::new();
    if include_headers && !preview.headers.is_empty() {
        records.push(preview.headers.clone());
    }
    for row in &preview.rows {
        records.push(row.iter().map(format_preview_cell_preserving_newlines).collect());
    }
    let opts = CsvOptions::tsv();
    let mut out = String::new();
    for (r_idx, row) in records.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        if row.is_empty() || (row.len() == 1 && row[0].is_empty()) {
            out.push_str("\"\"");
        } else {
            out.push_str(&write_delimited_records(std::slice::from_ref(row), &opts));
        }
    }
    out
}

fn serialize_preview_as_csv_with_headers(preview: &ReshapePreviewGrid) -> String {
    let mut records: Vec<Vec<String>> = Vec::new();
    let has_rows_col = !preview.row_labels.is_empty();
    if !preview.headers.is_empty() {
        let mut hdr_toks = Vec::with_capacity(preview.headers.len() + usize::from(has_rows_col));
        if has_rows_col {
            hdr_toks.push(String::from("Row"));
        }
        hdr_toks.extend(preview.headers.iter().cloned());
        records.push(hdr_toks);
    } else if let Some(first) = preview.rows.first() {
        let mut hdr_toks = Vec::with_capacity(first.len() + usize::from(has_rows_col));
        if has_rows_col {
            hdr_toks.push(String::from("Row"));
        }
        hdr_toks.extend((0..first.len()).map(default_column_label));
        records.push(hdr_toks);
    }
    for (r_idx, row) in preview.rows.iter().enumerate() {
        let mut toks = Vec::new();
        if has_rows_col {
            toks.push(preview.row_labels.get(r_idx).cloned().unwrap_or_default());
        }
        toks.extend(row.iter().map(format_preview_cell_preserving_newlines));
        records.push(toks);
    }
    write_delimited_records(&records, &CsvOptions::tsv())
}

struct ReshapePreviewGrid {
    headers: Vec<String>,
    row_labels: Vec<String>,
    rows: Vec<Vec<Cell>>,
    validation_error: Option<String>,
}

fn normalize_text_for_encoding(raw: &str, encoding: &str) -> String {
    let stripped = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    match encoding {
        "utf-16le" | "utf-16be" => stripped.chars().filter(|&c| c != '\0').collect(),
        _ => stripped.to_owned(),
    }
}

fn compute_reshape_preview(app: &UiApp, state: &ImportState) -> ReshapePreviewGrid {
    let st = &app.grid.import_reshape;
    let delim = st.tidy_delimiter;
    let dec = st.decimal_separator;

    if matches!(state.origin_kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet) {
        return compute_internal_sheet_preview(app, state);
    }

    let raw = effective_source_text(app, state);
    let clean = normalize_text_for_encoding(&raw, &state.encoding);
    if clean.trim().is_empty() {
        return ReshapePreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Enter or paste CSV/TSV data in Source tab.")),
        };
    }

    let header_rows = state.header_rows;
    let opts = CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: dec,
        thousands_separator: None,
        header_rows,
        has_row_titles: state.has_row_titles,
        parse_asterisk_exclusions: state.filter.parse_asterisk_exclusions,
        missing_sentinels: Vec::new(),
    };
    let mut records = match parse_delimited_records(&clean, &opts) {
        Ok(r) => r,
        Err(err) => {
            return ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err.to_string()) };
        }
    };
    if records.is_empty() {
        return ReshapePreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Parsed 0 non-empty rows.")),
        };
    }

    if state.origin_kind == ImportOriginKind::Reshape && st.mode == ImportReshapeMode::TidyLongPivot {
        return compute_tidy_pivot_preview(app, state, records);
    }

    let mut headers = if header_rows > 0 && !records.is_empty() {
        let n = header_rows.min(records.len());
        let raw_hdr: Vec<Vec<String>> = records.drain(..n).collect();
        if raw_hdr.len() > 1 { collapse_merged_header_rows(&raw_hdr) } else { raw_hdr.into_iter().next().unwrap_or_default() }
    } else {
        Vec::new()
    };
    let (_, detected_thousands) = infer_number_separators(records.iter().flatten().map(String::as_str), delim);
    let thousands_sep = crate::i18n::effective_thousands_separator(dec, detected_thousands);
    let mut row_labels = Vec::new();
    let mut grid: Vec<Vec<Cell>> = Vec::with_capacity(records.len());
    for row in records {
        let mut iter = row.into_iter();
        if state.has_row_titles {
            row_labels.push(iter.next().unwrap_or_default());
        }
        let cells: Vec<Cell> =
            iter.map(|tok| Cell::parse_import_token_with_thousands(&tok, dec, thousands_sep, state.filter.parse_asterisk_exclusions)).collect();
        grid.push(cells);
    }
    if state.has_row_titles && !headers.is_empty() {
        let _ = headers.remove(0);
    }

    match apply_filter_and_placement_to_grid(headers, row_labels, grid, state, &app.locale_preset) {
        Ok((headers, row_labels, rows)) => ReshapePreviewGrid { headers, row_labels, rows, validation_error: None },
        Err(err) => ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
    }
}

const TIDY_LITERAL_STAR_PREFIX: &str = "\u{E000}cb_star_";
const TIDY_LITERAL_STAR_SUFFIX: &str = "\u{E000}";

fn sanitize_tidy_asterisk_tokens(rows: &mut [Vec<String>], value_col: usize, x_col: Option<usize>) -> Vec<String> {
    let mut originals = Vec::new();
    for row in rows {
        for col_idx in std::iter::once(value_col).chain(x_col) {
            if let Some(tok) = row.get_mut(col_idx) {
                let trimmed = tok.trim();
                if (trimmed.starts_with('*') || trimmed.ends_with('*')) && trimmed.len() > 1 {
                    let marker = format!("{TIDY_LITERAL_STAR_PREFIX}{}{TIDY_LITERAL_STAR_SUFFIX}", originals.len());
                    originals.push(trimmed.to_owned());
                    *tok = marker;
                }
            }
        }
    }
    originals
}

fn restore_tidy_asterisk_cells(grid: &mut [Vec<Cell>], originals: &[String]) {
    if originals.is_empty() {
        return;
    }
    for row in grid {
        for cell in row {
            if let CellValue::Text(s) = &cell.value
                && let Some(inner) = s.strip_prefix(TIDY_LITERAL_STAR_PREFIX).and_then(|rest| rest.strip_suffix(TIDY_LITERAL_STAR_SUFFIX))
                && let Ok(idx) = inner.parse::<usize>()
                && let Some(orig) = originals.get(idx)
            {
                cell.value = CellValue::Text(orig.clone());
            }
        }
    }
}

fn compute_tidy_pivot_preview(app: &UiApp, state: &ImportState, mut records: Vec<Vec<String>>) -> ReshapePreviewGrid {
    let st = &app.grid.import_reshape;
    let headers = if state.header_rows > 0 {
        if records.len() < 2 {
            return ReshapePreviewGrid {
                headers: records.first().cloned().unwrap_or_default(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                validation_error: Some(String::from("Tidy CSV needs a header row and at least 1 data row.")),
            };
        }
        records.remove(0)
    } else {
        let col_count = records.iter().map(Vec::len).max().unwrap_or(0);
        if records.is_empty() || col_count == 0 {
            return ReshapePreviewGrid {
                headers: Vec::new(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                validation_error: Some(String::from("Tidy CSV needs at least 1 data row.")),
            };
        }
        (0..col_count).map(default_column_label).collect()
    };
    let find_col = |name: &str| -> Option<usize> {
        let needle = name.trim().to_ascii_lowercase();
        headers.iter().position(|h| h.trim().to_ascii_lowercase() == needle)
    };
    let group_name = effective_text(app, "import_paste.input.group_col", &st.group_col);
    let value_name = effective_text(app, "import_paste.input.value_col", &st.value_col);
    let x_name = effective_text(app, "import_paste.input.x_col", st.x_col.as_deref().unwrap_or(""));
    let rep_name = effective_text(app, "import_paste.input.replicate_col", st.replicate_col.as_deref().unwrap_or(""));
    let excl_name = effective_text(app, "import_paste.input.excluded_col", st.excluded_col.as_deref().unwrap_or(""));

    let (Some(group_col), Some(value_col)) = (find_col(&group_name), find_col(&value_name)) else {
        return ReshapePreviewGrid {
            headers,
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(format!("Column `{group_name}` or `{value_name}` not found in headers.")),
        };
    };

    let mapping = curvebook_transform::TidyColumnMapping {
        x_col: (!x_name.trim().is_empty()).then(|| find_col(&x_name)).flatten(),
        group_col,
        replicate_col: (!rep_name.trim().is_empty()).then(|| find_col(&rep_name)).flatten(),
        value_col,
        excluded_col: (!excl_name.trim().is_empty()).then(|| find_col(&excl_name)).flatten(),
    };
    let target = match st.target_kind {
        TableKind::Column => TargetArchetypeKind::Column,
        TableKind::Xy => TargetArchetypeKind::Xy,
        TableKind::MultipleVariables => TargetArchetypeKind::MultipleVariables,
        _ => TargetArchetypeKind::Grouped,
    };
    let mut sliced_rows = slice_raw_records(records, &state.filter);
    let asterisk_originals = if state.filter.parse_asterisk_exclusions {
        Vec::new()
    } else {
        sanitize_tidy_asterisk_tokens(&mut sliced_rows, mapping.value_col, mapping.x_col)
    };
    match pivot_tidy_long_to_datasheet(
        if st.title.trim().is_empty() { "Tidy Import" } else { st.title.trim() },
        &headers,
        &sliced_rows,
        &mapping,
        target,
        st.decimal_separator,
    ) {
        Ok(ds) => match extract_datasheet_grid(&ds, None, None, &[]) {
            Ok((hdrs, r_labels, mut grid)) => {
                restore_tidy_asterisk_cells(&mut grid, &asterisk_originals);
                let mut post_state = state.clone();
                post_state.filter.row_window = None;
                post_state.filter.col_window = None;
                post_state.filter.decimate_every_k = None;
                post_state.filter.unstack_group_column = None;
                match apply_filter_and_placement_to_grid(hdrs, r_labels, grid, &post_state, &app.locale_preset) {
                    Ok((hdrs, r_labels, rows)) => ReshapePreviewGrid { headers: hdrs, row_labels: r_labels, rows, validation_error: None },
                    Err(err) => ReshapePreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
                }
            }
            Err(err) => ReshapePreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        },
        Err(err) => ReshapePreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err.to_string()) },
    }
}

fn slice_raw_records(mut out: Vec<Vec<String>>, filter: &ImportFilterSpec) -> Vec<Vec<String>> {
    if let Some((r0, r1)) = filter.row_window {
        out = out.get(r0..=r1.min(out.len().saturating_sub(1))).map_or_else(Vec::new, <[Vec<String>]>::to_vec);
    }
    if let Some(k) = filter.decimate_every_k
        && k > 1
    {
        out = out.into_iter().step_by(k).collect();
    }
    out
}

fn compute_internal_sheet_preview(app: &UiApp, state: &ImportState) -> ReshapePreviewGrid {
    let Some(sid) = state.source_sheet_id.as_ref() else {
        return ReshapePreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Select an internal DataSheet or ResultSheet in Source tab.")),
        };
    };
    let doc = app.document();
    if let Some(ds) = doc.data_sheet(sid) {
        return match extract_datasheet_grid(ds, None, None, &[])
            .and_then(|(h, rl, g)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
        {
            Ok((headers, row_labels, rows)) => ReshapePreviewGrid { headers, row_labels, rows, validation_error: None },
            Err(err) => ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        };
    }
    if let Some(rs) = doc.result_sheet(sid) {
        let active_tab_idx =
            (app.canvas_dialogs.result_view.result_sheet_id.as_ref() == Some(sid)).then_some(app.canvas_dialogs.result_view.active_tab_index);
        return match extract_resultsheet_grid(rs, state.source_tab_id.as_deref(), active_tab_idx, None, None, &[])
            .and_then(|(h, rl, g)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
        {
            Ok((headers, row_labels, rows)) => ReshapePreviewGrid { headers, row_labels, rows, validation_error: None },
            Err(err) => ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        };
    }
    ReshapePreviewGrid {
        headers: Vec::new(),
        row_labels: Vec::new(),
        rows: Vec::new(),
        validation_error: Some(format!("Sheet `{}` not found.", sid.as_str())),
    }
}

pub(crate) type ExtractedGrid = (Vec<String>, Vec<String>, Vec<Vec<Cell>>);

fn apply_filter_and_placement_to_grid(
    mut headers: Vec<String>,
    mut row_labels: Vec<String>,
    mut grid: Vec<Vec<Cell>>,
    state: &ImportState,
    preset: &LocalePreset,
) -> Result<ExtractedGrid, String> {
    let filter = &state.filter;
    if let Some((r0, r1)) = filter.row_window {
        if r0 < grid.len() {
            let end = r1.min(grid.len() - 1);
            grid = grid.get(r0..=end).map_or_else(Vec::new, <[Vec<Cell>]>::to_vec);
            if r0 < row_labels.len() {
                let lbl_end = end.min(row_labels.len() - 1);
                row_labels = row_labels.get(r0..=lbl_end).map_or_else(Vec::new, <[String]>::to_vec);
            } else {
                row_labels.clear();
            }
        } else {
            grid.clear();
            row_labels.clear();
        }
    }
    if let Some((c0, c1)) = filter.col_window {
        for row in &mut grid {
            if c0 < row.len() {
                let end = c1.min(row.len() - 1);
                *row = row.get(c0..=end).map_or_else(Vec::new, <[Cell]>::to_vec);
            } else {
                row.clear();
            }
        }
        if c0 < headers.len() {
            let end = c1.min(headers.len() - 1);
            headers = headers.get(c0..=end).map_or_else(Vec::new, <[String]>::to_vec);
        } else {
            headers.clear();
        }
    }
    if let Some(k) = filter.decimate_every_k
        && k > 1
    {
        grid = grid.into_iter().step_by(k).collect();
        if !row_labels.is_empty() {
            row_labels = row_labels.into_iter().step_by(k).collect();
        }
    }
    if let Some(gcol) = filter.unstack_group_column
        && !grid.is_empty()
    {
        let (unstacked, new_headers) = unstack_preview_grid(&grid, gcol, preset)?;
        grid = unstacked;
        headers = new_headers;
        row_labels.clear();
    }
    if state.placement.skip_contiguous_blanks {
        let mut prev_blank = false;
        let mut kept = Vec::with_capacity(grid.len());
        let mut kept_labels = Vec::with_capacity(row_labels.len());
        for (idx, row) in grid.into_iter().enumerate() {
            let blank = row.iter().all(Cell::is_empty);
            if blank && prev_blank {
                continue;
            }
            prev_blank = blank;
            kept.push(row);
            if let Some(lbl) = row_labels.get(idx) {
                kept_labels.push(lbl.clone());
            }
        }
        grid = kept;
        row_labels = kept_labels;
    }

    let pat = state.filter_pattern.trim().to_ascii_lowercase();
    let effective_col_count = grid.iter().map(Vec::len).max().unwrap_or(0).max(headers.len());
    let pred = parse_simple_row_predicate(&state.exclude_predicate, &headers, effective_col_count)?;
    for row in &mut grid {
        let row_matches_pred = pred.as_ref().is_some_and(|p| p.matches_row(row));
        for cell in row.iter_mut() {
            if row_matches_pred && !cell.is_empty() {
                cell.excluded = true;
            }
            if !pat.is_empty() {
                let disp = format_cell_display(cell, preset).to_ascii_lowercase();
                if disp.contains(&pat) {
                    cell.excluded = true;
                }
            }
        }
    }

    if state.placement.transpose {
        grid = curvebook_doc::transpose_cell_grid(&grid);
        let old_headers = std::mem::take(&mut headers);
        let old_labels = std::mem::take(&mut row_labels);
        row_labels = old_headers;
        headers = old_labels;
    }

    if state.row_wrap_width > 0 {
        if state.row_wrap_width > curvebook_doc::MAX_DATA_SETS {
            return Err(format!("row wrap width {} exceeds maximum of {} columns", state.row_wrap_width, curvebook_doc::MAX_DATA_SETS));
        }
        let flat_len: usize = grid.iter().map(Vec::len).sum();
        if flat_len > curvebook_doc::MAX_SHEET_CELLS {
            return Err(format!("wrapped grid ({flat_len} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
        }
        let flat: Vec<Cell> = grid.into_iter().flatten().collect();
        grid = flat.chunks(state.row_wrap_width).map(<[Cell]>::to_vec).collect();
        headers = (0..state.row_wrap_width).map(default_column_label).collect();
        row_labels.clear();
    }

    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0).max(headers.len());
    if headers.is_empty() && max_cols > 0 {
        headers = (0..max_cols).map(default_column_label).collect();
    }
    Ok((headers, row_labels, grid))
}

fn unstack_preview_grid(grid: &[Vec<Cell>], group_col: usize, preset: &LocalePreset) -> Result<(Vec<Vec<Cell>>, Vec<String>), String> {
    let mut order: Vec<String> = Vec::new();
    let mut buckets: std::collections::BTreeMap<String, Vec<Cell>> = std::collections::BTreeMap::new();
    for row in grid {
        let Some(g_cell) = row.get(group_col) else {
            continue;
        };
        let key = format_cell_display(g_cell, preset).trim().to_owned();
        if key.is_empty() {
            continue;
        }
        let val_cell = row.iter().enumerate().find(|&(i, _)| i != group_col).map_or_else(Cell::empty, |(_, c)| c.clone());
        if !buckets.contains_key(&key) {
            if order.len() >= curvebook_doc::MAX_DATA_SETS {
                return Err(format!("unstack produced more than {} distinct groups", curvebook_doc::MAX_DATA_SETS));
            }
            order.push(key.clone());
        }
        buckets.entry(key).or_default().push(val_cell);
    }
    let max_rows = buckets.values().map(Vec::len).max().unwrap_or(0);
    let cols = order.len();
    let total_cells = max_rows.checked_mul(cols).ok_or_else(|| String::from("unstack output dimensions overflow cell limit"))?;
    if total_cells > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("unstack output ({max_rows}x{cols} = {total_cells} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
    }
    let mut out = vec![vec![Cell::empty(); cols]; max_rows];
    for (c, k) in order.iter().enumerate() {
        if let Some(vals) = buckets.get(k) {
            for (r, cell) in vals.iter().enumerate() {
                if let Some(slot) = out.get_mut(r).and_then(|row| row.get_mut(c)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok((out, order))
}

struct SimpleRowPred {
    col_idx: Option<usize>,
    op: &'static str,
    threshold: f64,
}

impl SimpleRowPred {
    fn matches_row(&self, row: &[Cell]) -> bool {
        let vals: Vec<f64> = match self.col_idx {
            Some(c) => row.get(c).and_then(Cell::active_number).into_iter().collect(),
            None => row.iter().filter_map(Cell::active_number).collect(),
        };
        vals.into_iter().any(|v| match self.op {
            "<" => v < self.threshold,
            "<=" => v <= self.threshold,
            ">" => v > self.threshold,
            ">=" => v >= self.threshold,
            "==" => (v - self.threshold).abs() < 1e-12,
            "!=" => (v - self.threshold).abs() >= 1e-12,
            _ => false,
        })
    }
}

fn parse_excel_column_label(label: &str) -> Option<usize> {
    if label.is_empty() || !label.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut acc: usize = 0;
    for ch in label.bytes() {
        let digit = usize::from(ch.to_ascii_uppercase().checked_sub(b'A')?) + 1;
        acc = acc.checked_mul(26)?.checked_add(digit)?;
    }
    acc.checked_sub(1)
}

fn parse_simple_row_predicate(raw: &str, headers: &[String], col_count: usize) -> Result<Option<SimpleRowPred>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let Some((op, lhs, rhs)) = ["<=", ">=", "==", "!=", "<", ">"].into_iter().find_map(|op| s.split_once(op).map(|(l, r)| (op, l, r))) else {
        return Err(format!("invalid exclude predicate `{s}`: expected `<column> <op> <number>` with op in <, <=, >, >=, ==, !="));
    };
    let threshold = rhs
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("invalid numeric threshold `{}` in exclude predicate `{s}`", rhs.trim()))?;
    let l = lhs.trim();
    if l.is_empty() || l == "*" || l.eq_ignore_ascii_case("any") {
        return Ok(Some(SimpleRowPred { col_idx: None, op, threshold }));
    }
    let unquoted =
        l.strip_prefix('[').and_then(|t| t.strip_suffix(']')).or_else(|| l.strip_prefix('"').and_then(|t| t.strip_suffix('"'))).map_or(l, str::trim);
    if let Some(pos) = headers.iter().position(|h| !h.trim().is_empty() && h.trim().eq_ignore_ascii_case(unquoted)) {
        return Ok(Some(SimpleRowPred { col_idx: Some(pos), op, threshold }));
    }
    if let Ok(idx) = unquoted.parse::<usize>() {
        if idx < col_count {
            return Ok(Some(SimpleRowPred { col_idx: Some(idx), op, threshold }));
        }
        return Err(format!("exclude predicate column index `{idx}` out of bounds (table has {col_count} columns)"));
    }
    if let Some(idx) = parse_excel_column_label(unquoted) {
        if idx < col_count {
            return Ok(Some(SimpleRowPred { col_idx: Some(idx), op, threshold }));
        }
        return Err(format!("exclude predicate column `{unquoted}` not found in headers or column range (0..{col_count})"));
    }
    Err(format!("unknown exclude predicate column `{l}`"))
}

fn check_extract_cell_budget(rows: usize, cols: usize, label: &str) -> Result<(), String> {
    let total = rows.checked_mul(cols).ok_or_else(|| format!("{label} dimensions ({rows}x{cols}) overflow cell limit"))?;
    if total > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("{label} ({rows}x{cols} = {total} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
    }
    Ok(())
}

fn apply_missing_tokens_to_cell(cell: Cell, missing_tokens: &[&str]) -> Cell {
    if !missing_tokens.is_empty()
        && let CellValue::Text(ref s) = cell.value
        && missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(s.trim()))
    {
        return Cell::empty();
    }
    cell
}

fn append_subcolumn_datasets_capped(
    data_sets: &[curvebook_doc::DataSetColumn],
    subs: usize,
    col_cap: Option<usize>,
    missing_tokens: &[&str],
    headers: &mut Vec<String>,
    grid: &mut [Vec<Cell>],
) {
    let subs = subs.max(1);
    let max_cols = col_cap.unwrap_or(usize::MAX);
    'hdr: for dcol in data_sets {
        for s in 0..subs {
            if headers.len() >= max_cols {
                break 'hdr;
            }
            headers.push(if subs == 1 { dcol.title.clone() } else { format!("{}:{}", dcol.title, s + 1) });
        }
    }
    for (r, row_slot) in grid.iter_mut().enumerate() {
        'row: for dcol in data_sets {
            for s in 0..subs {
                if row_slot.len() >= max_cols {
                    break 'row;
                }
                let cell = dcol.cells.get(r).and_then(|rc| rc.get(s)).cloned().unwrap_or_default();
                row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
            }
        }
    }
}

/// Canonical internal `DataSheet` grid extractor shared by `import_state` and `import_wizard`
/// (`CB-497`, `CB-424`), honoring all 8 archetypes, optional row/column preview caps, cell budgets,
/// and missing-value sentinels.
pub(crate) fn extract_datasheet_grid(
    ds: &DataSheet,
    row_cap: Option<usize>,
    col_cap: Option<usize>,
    missing_tokens: &[&str],
) -> Result<ExtractedGrid, String> {
    let full_rows = ds.archetype.row_count();
    let row_count = row_cap.map_or(full_rows, |cap| full_rows.min(cap));
    let full_flat_cols = match &ds.archetype {
        TableArchetype::Xy(xy) => {
            xy.x_mode.subcolumn_count().max(1).saturating_add(xy.data_sets.len().saturating_mul(xy.y_subcolumn_mode.subcolumn_count().max(1)))
        }
        TableArchetype::Column(col) => col.data_sets.len().saturating_mul(col.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Grouped(grp) => grp.data_sets.len().saturating_mul(grp.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::MultipleVariables(mv) => mv.variables.len(),
        TableArchetype::Contingency(ct) => ct.data_sets.len(),
        TableArchetype::Survival(surv) => 1usize.saturating_add(surv.cohorts.len()),
        TableArchetype::PartsOfWhole(pow) => pow.data_sets.len(),
        TableArchetype::Nested(nst) => nst.groups.iter().map(|g| g.biological_unit_count().max(1)).sum(),
    };
    let flat_cols = col_cap.map_or(full_flat_cols, |cap| full_flat_cols.min(cap));
    check_extract_cell_budget(row_count, flat_cols, "internal data sheet extraction")?;
    let max_cols = col_cap.unwrap_or(usize::MAX);

    let mut headers = Vec::with_capacity(flat_cols);
    let mut grid = vec![Vec::with_capacity(flat_cols); row_count];
    let row_labels = match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x_base = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() };
            let x_subs = xy.x_mode.subcolumn_count();
            if x_subs <= 1 {
                if headers.len() < max_cols {
                    headers.push(x_base);
                }
            } else {
                for s in 0..x_subs {
                    if headers.len() >= max_cols {
                        break;
                    }
                    headers.push(if s == 0 { x_base.clone() } else { format!("{x_base}:{}", s + 1) });
                }
            }
            for (r, row_slot) in grid.iter_mut().enumerate() {
                if x_subs == 0 {
                    if row_slot.len() < max_cols {
                        row_slot.push(apply_missing_tokens_to_cell(xy.materialized_x_cell_at(r), missing_tokens));
                    }
                } else {
                    for s in 0..x_subs {
                        if row_slot.len() >= max_cols {
                            break;
                        }
                        let cell = xy.x_cells.get(r).and_then(|x| x.get(s)).cloned().unwrap_or_default();
                        row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
                    }
                }
            }
            append_subcolumn_datasets_capped(&xy.data_sets, xy.y_subcolumn_mode.subcolumn_count(), col_cap, missing_tokens, &mut headers, &mut grid);
            xy.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Column(col) => {
            append_subcolumn_datasets_capped(&col.data_sets, col.subcolumn_mode.subcolumn_count(), col_cap, missing_tokens, &mut headers, &mut grid);
            col.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Grouped(grp) => {
            append_subcolumn_datasets_capped(&grp.data_sets, grp.subcolumn_mode.subcolumn_count(), col_cap, missing_tokens, &mut headers, &mut grid);
            grp.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::MultipleVariables(mv) => {
            headers.extend(mv.variables.iter().take(max_cols).map(|v| v.title.clone()));
            for (r, row_slot) in grid.iter_mut().enumerate() {
                row_slot.extend(
                    mv.variables
                        .iter()
                        .take(max_cols)
                        .map(|v| apply_missing_tokens_to_cell(v.cells.get(r).cloned().unwrap_or_default(), missing_tokens)),
                );
            }
            mv.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Contingency(ct) => {
            append_subcolumn_datasets_capped(&ct.data_sets, 1, col_cap, missing_tokens, &mut headers, &mut grid);
            ct.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Survival(surv) => {
            if headers.len() < max_cols {
                headers.push(if surv.time_title.trim().is_empty() { String::from("Elapsed Time") } else { surv.time_title.clone() });
            }
            for (r, row_slot) in grid.iter_mut().enumerate() {
                if row_slot.len() < max_cols {
                    let cell = surv.times.get(r).cloned().unwrap_or_default();
                    row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
                }
            }
            append_subcolumn_datasets_capped(&surv.cohorts, 1, col_cap, missing_tokens, &mut headers, &mut grid);
            surv.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::PartsOfWhole(pow) => {
            append_subcolumn_datasets_capped(&pow.data_sets, 1, col_cap, missing_tokens, &mut headers, &mut grid);
            pow.slice_labels.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Nested(nst) => {
            'hdr: for grp in &nst.groups {
                let units = grp.biological_unit_count().max(1);
                for u in 0..units {
                    if headers.len() >= max_cols {
                        break 'hdr;
                    }
                    let sub_title = grp.subcolumn_titles.get(u).map(String::as_str).unwrap_or("").trim();
                    headers.push(if sub_title.is_empty() { format!("{}:{}", grp.title, u + 1) } else { sub_title.to_owned() });
                }
            }
            for (r, row_slot) in grid.iter_mut().enumerate() {
                'row: for grp in &nst.groups {
                    let units = grp.biological_unit_count().max(1);
                    for u in 0..units {
                        if row_slot.len() >= max_cols {
                            break 'row;
                        }
                        let cell = grp.cells.get(r).and_then(|rc| rc.get(u)).cloned().unwrap_or_default();
                        row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
                    }
                }
            }
            nst.row_titles.iter().take(row_count).cloned().collect()
        }
    };
    Ok((headers, row_labels, grid))
}

/// Canonical internal `ResultSheet` grid extractor shared by `import_state` and `import_wizard`
/// (`CB-497`, `CB-424`), honoring `rs.analyzable_data`, `source_tab_id`, `active_tab_index`,
/// optional row/column preview caps, cell budgets, and missing-value sentinels.
pub(crate) fn extract_resultsheet_grid(
    rs: &curvebook_doc::ResultSheet,
    source_tab_id: Option<&str>,
    active_tab_index: Option<usize>,
    row_cap: Option<usize>,
    col_cap: Option<usize>,
    missing_tokens: &[&str],
) -> Result<ExtractedGrid, String> {
    if let Some(ds) = rs.analyzable_data.as_ref() {
        return extract_datasheet_grid(ds, row_cap, col_cap, missing_tokens);
    }
    let Some(tab) = source_tab_id
        .and_then(|tid| rs.tabs.iter().find(|t| t.id == tid))
        .or_else(|| active_tab_index.and_then(|idx| rs.tabs.get(idx)))
        .or_else(|| rs.tabs.first())
    else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };
    let row_count = row_cap.map_or(tab.rows.len(), |cap| tab.rows.len().min(cap));
    let raw_col_count = tab.column_headers.len().max(tab.rows.iter().take(row_count).map(Vec::len).max().unwrap_or(0));
    let col_count = col_cap.map_or(raw_col_count, |cap| raw_col_count.min(cap));
    check_extract_cell_budget(row_count, col_count, "internal result sheet extraction")?;
    let max_cols = col_cap.unwrap_or(usize::MAX);
    let headers: Vec<String> = tab.column_headers.iter().take(max_cols).cloned().collect();
    let row_labels: Vec<String> = tab.row_labels.iter().take(row_count).cloned().collect();
    let rows = tab
        .rows
        .iter()
        .take(row_count)
        .map(|r| {
            r.iter()
                .take(max_cols)
                .map(|rc| {
                    let cell = match rc {
                        ResultCell::Empty => Cell::empty(),
                        ResultCell::Number { value, .. } => Cell::number(*value),
                        ResultCell::Integer(n) => Cell::number(*n as f64),
                        ResultCell::PValue { raw, .. } => Cell::number(*raw),
                        ResultCell::Text(s) => Cell::text(s.clone()),
                        ResultCell::Boolean(b) => Cell::number(if *b { 1.0 } else { 0.0 }),
                        ResultCell::ConfidenceInterval { lower, upper } => {
                            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                                Cell::text("Unavailable")
                            } else {
                                let lo = match lower {
                                    CiBound::Finite(v) => v.to_string(),
                                    CiBound::Open => String::from("-inf"),
                                    CiBound::Unavailable => String::from("Unavailable"),
                                };
                                let hi = match upper {
                                    CiBound::Finite(v) => v.to_string(),
                                    CiBound::Open => String::from("+inf"),
                                    CiBound::Unavailable => String::from("Unavailable"),
                                };
                                Cell::text(format!("[{lo}, {hi}]"))
                            }
                        }
                    };
                    apply_missing_tokens_to_cell(cell, missing_tokens)
                })
                .collect()
        })
        .collect();
    Ok((headers, row_labels, rows))
}

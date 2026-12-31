//! Reshape, paste-special, and external CSV commit helpers.

use curvebook_doc::{Cell, CellValue, PlacementMode, SheetId, TableArchetype, TableKind, default_column_label};
use curvebook_format::{CsvOptions, write_delimited_records};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;

use super::super::command_params::{ignored_non_live_filter_warnings, insert_placement_anchor_fields};
use super::super::{ImportOriginKind, ImportReshapeMode, ImportState, canonical_encoding_id, sync_text_buffers_into_state};
use super::preview::{ReshapePreviewGrid, compute_reshape_preview, live_row_predicate};
use super::{append_import_warnings, import_source_label};

/// Execute the configured `ImportReshape` / programmatic paste operation via unified [`ImportState`].
///
/// # Errors
/// Returns a descriptive error string when inputs are incomplete or the engine rejects the command.
pub fn commit_import_paste_dialog(app: &mut UiApp) -> Result<Value, String> {
    sync_text_buffers_into_state(app);
    let state = app.grid.import.clone();
    execute_reshape_or_paste_commit(app, &state)
}

pub(super) fn effective_text(app: &UiApp, wid: &str, fallback: &str) -> String {
    app.interaction.text_field_buffers.get(wid).map_or_else(|| fallback.to_owned(), |b| b.text.clone())
}

pub(super) fn is_reshape_context(app: &UiApp, state: &ImportState) -> bool {
    matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape) || state.origin_kind == ImportOriginKind::Reshape
}

pub(super) fn effective_delimiter_and_decimal(app: &UiApp, state: &ImportState) -> (char, char) {
    if is_reshape_context(app, state) {
        (app.grid.import_reshape.tidy_delimiter, app.grid.import_reshape.decimal_separator)
    } else {
        let delim = if state.delimiter == '\0' { '\t' } else { state.delimiter };
        (delim, state.decimal_separator)
    }
}

pub(super) fn effective_source_text(app: &UiApp, state: &ImportState) -> String {
    let fallback = if is_reshape_context(app, state) && !app.grid.import_reshape.tidy_csv.is_empty() {
        app.grid.import_reshape.tidy_csv.as_str()
    } else {
        state.raw_text.as_str()
    };
    effective_text(app, "import_paste.input.csv", fallback)
}

fn is_fast_path_tidy_pivot(app: &UiApp, state: &ImportState) -> bool {
    let st = &app.grid.import_reshape;
    state.row_wrap_width == 0
        && state.filter.row_window.is_none()
        && state.filter.col_window.is_none()
        && state.filter.decimate_every_k.is_none_or(|k| k <= 1)
        && state.filter.row_match.is_none()
        && state.filter.missing_sentinels.is_empty()
        && state.filter.excluded_sentinels.is_empty()
        && state.filter.filter_pattern.as_deref().is_none_or(|p| p.trim().is_empty())
        && state.filter_pattern.trim().is_empty()
        && state.exclude_predicate.trim().is_empty()
        && !state.placement.transpose
        && state.filter.unstack_group_column.is_none()
        && !state.has_row_titles
        && !state.placement.skip_contiguous_blanks
        && state.header_rows == 1
        && state.filter.parse_asterisk_exclusions
        && canonical_encoding_id(&state.encoding) == "utf-8"
        && !state.target_existing_sheet
        && effective_source_text(app, state) == st.tidy_csv
        && effective_text(app, "import_paste.input.group_col", &st.group_col) == st.group_col
        && effective_text(app, "import_paste.input.value_col", &st.value_col) == st.value_col
        && effective_text(app, "import_paste.input.x_col", st.x_col.as_deref().unwrap_or("")).trim() == st.x_col.as_deref().unwrap_or("").trim()
        && effective_text(app, "import_paste.input.replicate_col", st.replicate_col.as_deref().unwrap_or("")).trim()
            == st.replicate_col.as_deref().unwrap_or("").trim()
        && effective_text(app, "import_paste.input.excluded_col", st.excluded_col.as_deref().unwrap_or("")).trim()
            == st.excluded_col.as_deref().unwrap_or("").trim()
}

fn placement_mode_wire_name(mode: PlacementMode) -> &'static str {
    match mode {
        PlacementMode::Overwrite => "overwrite",
        PlacementMode::InsertRows => "insert_rows",
        PlacementMode::AppendRows => "append_rows",
        PlacementMode::AppendColumns => "append_columns",
    }
}

fn execute_reshape_or_paste_commit(app: &mut UiApp, state: &ImportState) -> Result<Value, String> {
    let source_label = import_source_label(state);
    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape) || state.origin_kind == ImportOriginKind::Reshape {
        if matches!(app.grid.import_reshape.mode, ImportReshapeMode::Plate96 | ImportReshapeMode::Plate384) {
            let intent = app.grid.import_reshape.build_import_intent()?;
            let out = app.execute_atomic_group(|a| {
                let out = a.execute_command(&intent.command_id, intent.params).map_err(|e| e.to_string())?;
                maybe_append_provenance_to_info(a, state, out.payload.get("sheet_id").and_then(Value::as_str))?;
                Ok::<_, String>(out)
            })?;
            app.record_import_warnings_with_modal(&intent.command_id, &source_label, &out, false);
            return Ok(out.payload);
        }
        if is_fast_path_tidy_pivot(app, state) {
            let intent = app.grid.import_reshape.build_import_intent()?;
            let out = app.execute_atomic_group(|a| {
                let out = a.execute_command(&intent.command_id, intent.params).map_err(|e| e.to_string())?;
                maybe_append_provenance_to_info(a, state, out.payload.get("sheet_id").and_then(Value::as_str))?;
                Ok::<_, String>(out)
            })?;
            app.record_import_warnings_with_modal(&intent.command_id, &source_label, &out, false);
            return Ok(out.payload);
        }
    }

    if state.origin_kind == ImportOriginKind::XlsxWorkbook {
        let Some(params) = state.build_xlsx_import_params() else {
            return Err(String::from("XLSX import requires a workbook path or bytes payload"));
        };
        let out = app.execute_atomic_group(|a| {
            let out = a.execute_command("table.importXlsx", params).map_err(|e| e.to_string())?;
            let first_sid = out.payload.get("imported_sheet_ids").and_then(Value::as_array).and_then(|arr| arr.first()).and_then(Value::as_str);
            maybe_append_provenance_to_info(a, state, first_sid)?;
            Ok::<_, String>(out)
        })?;
        app.record_import_warnings_with_modal("table.importXlsx", &source_label, &out, false);
        return Ok(out.payload);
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
        let params = build_live_link_params(app, state, &target_id, None)?;
        let out = app.execute_atomic_group(|a| {
            let out = a.execute_command("table.pasteLink", Value::Object(params)).map_err(|e| e.to_string())?;
            maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
            Ok::<_, String>(out)
        })?;
        app.record_import_warnings_with_modal("table.pasteLink", &source_label, &out, false);
        return Ok(out.payload);
    }

    if state.target_existing_sheet {
        let target_id = resolve_existing_target_sheet(app, state)?;
        let has_header = state.has_header_row();
        let non_finite_count = count_non_finite_cells(&preview.rows);
        let tsv = serialize_preview_as_tsv(&preview, has_header, state.filter.parse_asterisk_exclusions);
        if tsv.trim().is_empty() {
            return Err(String::from("no data rows available to paste after filtering"));
        }
        let mut paste_params = serde_json::Map::new();
        paste_params.insert(String::from("sheet_id"), json!(target_id.as_str()));
        paste_params.insert(String::from("text"), json!(tsv));
        paste_params.insert(String::from("delimiter"), json!("\t"));
        paste_params.insert(String::from("decimal_separator"), json!("."));
        insert_placement_anchor_fields(&mut paste_params, state.placement.mode, state.placement.anchor);
        paste_params.insert(String::from("mode"), json!(placement_mode_wire_name(state.placement.mode)));
        paste_params.insert(String::from("propagate_title_header"), json!(has_header));
        paste_params.insert(String::from("skip_contiguous_blanks"), json!(false));
        paste_params.insert(String::from("transpose"), json!(false));
        paste_params.insert(String::from("filter"), json!({ "parse_asterisk_exclusions": state.filter.parse_asterisk_exclusions }));
        let out = app.execute_atomic_group(|a| {
            let out = a.execute_command("table.paste", Value::Object(paste_params.clone())).map_err(|e| e.to_string())?;
            let placed_start_row = out
                .payload
                .pointer("/target_range/start/row")
                .and_then(Value::as_u64)
                .and_then(|r| usize::try_from(r).ok())
                .unwrap_or(state.placement.anchor.row);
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
            // `table.paste` leaves `import_layout = false`, so leading columns always target data
            // columns (`first_col_is_x = false`), even when pasting onto an existing `Xy` sheet.
            if !state.filter.parse_asterisk_exclusions {
                restore_post_parse_cells(
                    a,
                    target_id.as_str(),
                    &preview.rows,
                    PostParseRestore {
                        start_row: placed_start_row,
                        start_col: placed_start_col,
                        start_subcol: placed_start_sub,
                        first_col_is_x: false,
                        restore_exclusions: true,
                        preserve_formula_guards: false,
                    },
                )?;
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
            Ok::<_, String>(out)
        })?;
        app.record_import_warnings_with_modal("table.paste", &source_label, &out, false);
        if non_finite_count > 0 {
            append_import_warnings(app, "table.paste", &source_label, &[non_finite_warning(non_finite_count)]);
        }
        return Ok(out.payload);
    }

    let non_finite_count = count_non_finite_cells(&preview.rows);
    let csv_text = serialize_preview_as_csv_with_headers(&preview, state.filter.parse_asterisk_exclusions);
    if csv_text.trim().is_empty() {
        return Err(String::from("no rows available to import"));
    }
    let title = {
        let raw = app.grid.import_reshape.title.trim();
        if raw.is_empty() { String::from("Imported Table") } else { raw.to_owned() }
    };
    let target_kind = app.grid.import_reshape.target_kind;
    let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
    let mut import_params = json!({
        "title": title,
        "archetype": target_kind.as_wire_name(),
        "subcolumn_mode": subcol_wire,
        "csv": csv_text,
        "delimiter": "\t",
        "decimal_separator": ".",
        "has_header": true,
        "header_rows": 1,
        "has_row_titles": !preview.row_labels.is_empty(),
        "filter": {
            "parse_asterisk_exclusions": state.filter.parse_asterisk_exclusions,
        },
    });
    if subcol_wire == "raw_replicates"
        && let Some(obj) = import_params.as_object_mut()
    {
        obj.insert(String::from("replicates"), json!(1));
    }
    let out = app.execute_atomic_group(|a| {
        let out = a.execute_command("table.importCsv", import_params.clone()).map_err(|e| e.to_string())?;
        let new_sid = out.payload.get("sheet_id").and_then(Value::as_str);
        if let Some(sid) = new_sid {
            restore_post_parse_cells(
                a,
                sid,
                &preview.rows,
                PostParseRestore {
                    start_row: 0,
                    start_col: 0,
                    start_subcol: 0,
                    first_col_is_x: target_kind == TableKind::Xy,
                    restore_exclusions: !state.filter.parse_asterisk_exclusions,
                    preserve_formula_guards: true,
                },
            )?;
        }
        maybe_append_provenance_to_info(a, state, new_sid)?;
        Ok::<_, String>(out)
    })?;
    app.record_import_warnings_with_modal("table.importCsv", &source_label, &out, false);
    if non_finite_count > 0 {
        append_import_warnings(app, "table.importCsv", &source_label, &[non_finite_warning(non_finite_count)]);
    }
    Ok(out.payload)
}

fn build_live_link_params(
    app: &UiApp,
    state: &ImportState,
    target_id: &SheetId,
    external_path_override: Option<&str>,
) -> Result<serde_json::Map<String, Value>, String> {
    let mut link_spec = state.to_link_spec(Some(app.document()));
    if matches!(state.origin_kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet) {
        if state.source_sheet_id.is_none() {
            return Err(String::from("select an internal source sheet first"));
        }
    } else {
        let resolved_path = match external_path_override {
            Some(p) => p.to_owned(),
            None => effective_text(app, "import_paste.input.path", &state.file_path),
        };
        if resolved_path.trim().is_empty() {
            return Err(String::from("live external CSV link requires a file path"));
        }
        let (delim, dec) = effective_delimiter_and_decimal(app, state);
        link_spec.source = curvebook_doc::LinkSource::ExternalDelimitedFile {
            path: resolved_path.trim().to_owned(),
            relative_path: None,
            delimiter: delim,
            decimal_separator: dec,
        };
    }
    if let Some(pred) = live_row_predicate(&state.exclude_predicate, &app.locale_preset) {
        link_spec.filter.exclude_row_predicate = Some(pred);
    }
    let mut params = serde_json::Map::new();
    params.insert(String::from("target_sheet_id"), json!(target_id.as_str()));
    params.insert(String::from("link_spec"), json!(link_spec));
    if !state.link_id.trim().is_empty() {
        params.insert(String::from("link_id"), json!(state.link_id.trim()));
    }
    if !state.provenance_note.trim().is_empty() {
        params.insert(String::from("provenance"), json!(state.provenance_note.trim()));
    }
    Ok(params)
}

fn commit_external_csv_live(app: &mut UiApp, state: &ImportState, path: &str) -> Result<Value, String> {
    let target_id = resolve_existing_target_sheet(app, state)?;
    let params = build_live_link_params(app, state, &target_id, Some(path))?;
    let out = app.execute_atomic_group(|a| {
        let out = a.execute_command("table.pasteLink", Value::Object(params)).map_err(|e| e.to_string())?;
        maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
        Ok::<_, String>(out)
    })?;
    app.record_import_warnings_with_modal("table.pasteLink", path.trim(), &out, false);
    Ok(out.payload)
}

fn commit_external_csv_non_live(app: &mut UiApp, state: &ImportState, path: &str) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    let (delim, dec) = effective_delimiter_and_decimal(app, state);
    params.insert(String::from("path"), json!(path.trim()));
    params.insert(String::from("link"), json!(false));
    params.insert(String::from("delimiter"), json!(delim.to_string()));
    params.insert(String::from("decimal_separator"), json!(dec.to_string()));
    params.insert(String::from("has_header"), json!(state.has_header_row()));
    params.insert(String::from("header_rows"), json!(state.header_rows));
    let extra_filter_warnings = ignored_non_live_filter_warnings(&state.filter);
    let mut csv_filter = state.filter.clone();
    csv_filter.filter_pattern = None;
    if csv_filter != curvebook_doc::ImportFilterSpec::default() {
        params.insert(String::from("filter"), json!(csv_filter));
    }
    let target_id_opt = if state.target_existing_sheet {
        let target_id = resolve_existing_target_sheet(app, state)?;
        params.insert(String::from("sheet_id"), json!(target_id.as_str()));
        insert_placement_anchor_fields(&mut params, state.placement.mode, state.placement.anchor);
        params.insert(String::from("mode"), json!(placement_mode_wire_name(state.placement.mode)));
        params.insert(String::from("propagate_title_header"), json!(state.has_header_row()));
        params.insert(String::from("skip_contiguous_blanks"), json!(state.placement.skip_contiguous_blanks));
        params.insert(String::from("transpose"), json!(state.placement.transpose));
        Some(target_id)
    } else {
        let raw_title = app.grid.import_reshape.title.trim();
        let title = if raw_title.is_empty() { "Imported Table" } else { raw_title };
        let target_kind = app.grid.import_reshape.target_kind;
        let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
        params.insert(String::from("title"), json!(title));
        params.insert(String::from("archetype"), json!(target_kind.as_wire_name()));
        params.insert(String::from("subcolumn_mode"), json!(subcol_wire));
        params.insert(String::from("has_row_titles"), json!(state.has_row_titles));
        if subcol_wire != "single" {
            params.insert(String::from("replicates"), json!(1));
        }
        None
    };
    let out = app.execute_atomic_group(|a| {
        let out = a.execute_command("table.importCsv", Value::Object(params)).map_err(|e| e.to_string())?;
        let resolved_sid = target_id_opt.as_ref().map_or_else(|| out.payload.get("sheet_id").and_then(Value::as_str), |id| Some(id.as_str()));
        maybe_append_provenance_to_info(a, state, resolved_sid)?;
        Ok::<_, String>(out)
    })?;
    app.record_import_warnings_with_modal("table.importCsv", path.trim(), &out, false);
    append_import_warnings(app, "table.importCsv", path.trim(), &extra_filter_warnings);
    Ok(out.payload)
}

fn has_formula_guard_prefix(text: &str) -> bool {
    text.strip_prefix('\'').is_some_and(|rest| rest.starts_with(['=', '+', '-', '@', '\t', '\r']))
}

fn count_non_finite_cells(rows: &[Vec<Cell>]) -> usize {
    rows.iter().flatten().filter(|c| matches!(c.value, CellValue::Number(v) if !v.is_finite())).count()
}

fn non_finite_warning(count: usize) -> String {
    format!("{count} non-finite numeric cell(s) (NaN/Inf) were preserved as text labels because data tables store only finite numbers.")
}

struct PostParseRestore {
    start_row: usize,
    start_col: usize,
    start_subcol: usize,
    first_col_is_x: bool,
    restore_exclusions: bool,
    preserve_formula_guards: bool,
}

fn restore_post_parse_cells(app: &mut UiApp, sheet_id: &str, rows: &[Vec<Cell>], opts: PostParseRestore) -> Result<(), String> {
    let PostParseRestore { start_row, start_col, start_subcol, first_col_is_x, restore_exclusions, preserve_formula_guards } = opts;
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
    let mut excl_x_coords = Vec::new();
    let mut excl_data_coords = Vec::new();
    for (r_off, row) in rows.iter().enumerate() {
        let target_row = start_row + r_off;
        for (c_off, cell) in row.iter().enumerate() {
            let is_x = first_col_is_x && c_off < x_subs;
            let (target_col, target_subcol) = if is_x {
                (0, c_off)
            } else {
                let data_c_off = c_off.saturating_sub(x_subs);
                ds_opt
                    .as_ref()
                    .and_then(|ds| crate::grid_view::resolve_flat_coord(&ds.archetype, base_flat + data_c_off))
                    .unwrap_or((start_col + data_c_off, start_subcol))
            };
            let needs_text_restore = match &cell.value {
                CellValue::Text(s) => {
                    (restore_exclusions && !cell.excluded && (s.starts_with('*') || s.ends_with('*')))
                        || (preserve_formula_guards && has_formula_guard_prefix(s))
                }
                _ => false,
            };
            if needs_text_restore && let CellValue::Text(s) = &cell.value {
                if is_x {
                    x_edits.push(json!({
                        "row": target_row,
                        "subcol": target_subcol,
                        "value": s,
                        "excluded": cell.excluded,
                        "parse_asterisk_exclusion": false,
                    }));
                } else {
                    cell_edits.push(json!({
                        "row": target_row,
                        "col": target_col,
                        "subcol": target_subcol,
                        "value": s,
                        "excluded": cell.excluded,
                        "parse_asterisk_exclusion": false,
                    }));
                }
            }
            if restore_exclusions && cell.excluded {
                if is_x {
                    excl_x_coords.push(json!({ "row": target_row, "subcol": target_subcol }));
                } else {
                    excl_data_coords.push(json!({ "row": target_row, "col": target_col, "subcol": target_subcol }));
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
    if !excl_x_coords.is_empty() {
        app.execute_command("table.excludeCells", json!({ "sheet_id": sheet_id, "target": "x", "excluded": true, "cells": excl_x_coords }))
            .map_err(|e| e.to_string())?;
    }
    if !excl_data_coords.is_empty() {
        app.execute_command("table.excludeCells", json!({ "sheet_id": sheet_id, "target": "data", "excluded": true, "cells": excl_data_coords }))
            .map_err(|e| e.to_string())?;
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
        sheet_id: Some(iid.as_str().to_owned()),
        text: line,
        append: Some(true),
    }));
    Ok(())
}

fn quote_delimited_field(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

fn needs_delimited_quoting(text: &str, delim: char) -> bool {
    text.contains(delim) || text.contains('"') || text.contains('\r') || text.contains('\n')
}

fn encode_delimited_text_field(text: &str, delim: char) -> String {
    if needs_delimited_quoting(text, delim) { quote_delimited_field(text) } else { text.to_owned() }
}

fn encode_delimited_cell_field(cell: &Cell, delim: char, decimal_sep: char, preserve_asterisk: bool) -> String {
    match &cell.value {
        CellValue::Empty => {
            if preserve_asterisk && cell.excluded {
                String::from("*")
            } else {
                String::new()
            }
        }
        CellValue::Number(v) if v.is_finite() => {
            let n = if *v == 0.0 { 0.0 } else { *v };
            let mut s = format!("{n}");
            if decimal_sep != '.' {
                s = s.replace('.', &decimal_sep.to_string());
            }
            if preserve_asterisk && cell.excluded {
                s.push('*');
            }
            encode_delimited_text_field(&s, delim)
        }
        CellValue::Number(v) => {
            let label = if v.is_nan() {
                "NaN"
            } else if v.is_sign_positive() {
                "Inf"
            } else {
                "-Inf"
            };
            if preserve_asterisk && cell.excluded {
                quote_delimited_field(&curvebook_doc::encode_quoted_excluded_text(label))
            } else {
                quote_delimited_field(label)
            }
        }
        CellValue::Text(t) => {
            if preserve_asterisk && cell.excluded {
                quote_delimited_field(&curvebook_doc::encode_quoted_excluded_text(t))
            } else if preserve_asterisk && let Some(escaped) = curvebook_doc::escape_quoted_active_text(t) {
                quote_delimited_field(&escaped)
            } else if t != t.trim()
                || curvebook_doc::is_delimited_missing_sentinel(t, &curvebook_doc::default_missing_sentinels())
                || (preserve_asterisk && (t == "*" || t.starts_with('*') || t.ends_with('*')))
                || needs_delimited_quoting(t, delim)
            {
                quote_delimited_field(t)
            } else {
                t.clone()
            }
        }
    }
}

pub(crate) fn serialize_delimited_rows(grid: &[Vec<Cell>], delimiter: char, decimal_sep: char, preserve_asterisk: bool) -> String {
    let delim = if delimiter == '\0' { '\t' } else { delimiter };
    let mut out = String::new();
    for (r_idx, row) in grid.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        if row.is_empty() || (row.len() == 1 && matches!(row[0], Cell { value: CellValue::Empty, excluded: false })) {
            out.push_str("\"\"");
            continue;
        }
        for (c_idx, cell) in row.iter().enumerate() {
            if c_idx > 0 {
                out.push(delim);
            }
            out.push_str(&encode_delimited_cell_field(cell, delim, decimal_sep, preserve_asterisk));
        }
    }
    out
}

fn serialize_preview_as_tsv(preview: &ReshapePreviewGrid, include_headers: bool, preserve_asterisk: bool) -> String {
    let opts = CsvOptions::tsv();
    let mut out = String::new();
    let mut first = true;
    if include_headers && !preview.headers.is_empty() {
        out.push_str(&write_delimited_records(std::slice::from_ref(&preview.headers), &opts));
        first = false;
    }
    for row in &preview.rows {
        if !first {
            out.push('\n');
        }
        first = false;
        out.push_str(&serialize_delimited_rows(std::slice::from_ref(row), '\t', '.', preserve_asterisk));
    }
    out
}

fn serialize_preview_as_csv_with_headers(preview: &ReshapePreviewGrid, preserve_asterisk: bool) -> String {
    let has_rows_col = !preview.row_labels.is_empty();
    let mut header = Vec::new();
    if !preview.headers.is_empty() {
        header.reserve(preview.headers.len() + usize::from(has_rows_col));
        if has_rows_col {
            header.push(String::from("Row"));
        }
        header.extend(preview.headers.iter().cloned());
    } else if let Some(first) = preview.rows.first() {
        header.reserve(first.len() + usize::from(has_rows_col));
        if has_rows_col {
            header.push(String::from("Row"));
        }
        header.extend((0..first.len()).map(default_column_label));
    }
    let mut out = String::new();
    if !header.is_empty() {
        out.push_str(&write_delimited_records(&[header], &CsvOptions::tsv()));
    }
    for (r_idx, row) in preview.rows.iter().enumerate() {
        if !out.is_empty() {
            out.push('\n');
        }
        if has_rows_col {
            let lbl = preview.row_labels.get(r_idx).map_or("", String::as_str);
            out.push_str(&encode_delimited_text_field(lbl, '\t'));
            if !row.is_empty() {
                out.push('\t');
            }
        }
        for (c_idx, cell) in row.iter().enumerate() {
            if c_idx > 0 {
                out.push('\t');
            }
            out.push_str(&encode_delimited_cell_field(cell, '\t', '.', preserve_asterisk));
        }
    }
    out
}

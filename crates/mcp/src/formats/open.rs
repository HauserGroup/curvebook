//! `open_file` MCP tool handler and FormatRegistry import dispatch.

use std::path::Path;

use curvebook_doc::{DataSheet, ErrorCode, MAX_SUBCOLUMNS, ProjectDocument, SheetId, SubcolumnMode, TableKind, validate_project_cells};
use curvebook_engine::services::{
    finalize_import_report, import_registered_path_with_policy, inspect_delimited_import_warnings, parse_csv_delimiter_opt,
    resolve_open_importer_with_policy, serialized_json_len_bounded,
};
use curvebook_engine::{EngineError, Session};
use curvebook_format::list_xlsx_sheets;
use curvebook_format::{
    CsvOptions, FormatRegistry, ImportOptions, ImportPayload, XlsxImportOptions, decode_delimited_text_bytes, strip_project_data_for_template,
};
use curvebook_platform::base64::encode as encode_base64;
use serde_json::{Map, Value, json};

use super::{MAX_LIVE_INLINE_ARCHIVE_BYTES, MAX_LIVE_INLINE_CSV_BYTES, check_not_cancelled, emit_warning_log_from_result, resolve_mcp_read_path};
use crate::errors::{self, StructuredErrorPayload};
use crate::gui_tools::reject_unknown_args;
use crate::tools::{McpServerState, ToolCallError, ToolCallResult, optional_bool, optional_non_empty_str, required_non_empty_str};

/// Handle `open_file` dispatched via [`FormatRegistry`] with `ExternalPathPolicy` / `WorkdirGuard` enforcement.
pub(crate) fn handle_open_file(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    if let Some(cancelled) = check_not_cancelled(state, "open_file") {
        return Ok(cancelled);
    }
    reject_unknown_args(
        "open_file",
        args,
        &[
            "path",
            "format",
            "target_kind",
            "subcolumn_mode",
            "delimiter",
            "sheet_id",
            "title",
            "append",
            "sheets",
            "sheet_indices",
            "list_sheets",
            "has_header",
            "header_rows",
            "has_row_titles",
        ],
    )?;
    let raw_path = required_non_empty_str(args, "path")?;
    let explicit_format = optional_non_empty_str(args, "format")?.map(|s| s.to_ascii_lowercase());
    let title_override = optional_non_empty_str(args, "title")?;
    let append = optional_bool(args, "append")?.unwrap_or(false);
    let list_sheets_only = optional_bool(args, "list_sheets")?.unwrap_or(false);

    let policy = state.effective_path_policy();
    let resolved_path = match resolve_mcp_read_path(state, &raw_path) {
        Ok(p) => p,
        Err(err) => return Ok(errors::result_from_engine_error(&err)),
    };
    let resolved_str = resolved_path.to_string_lossy();

    let reg = FormatRegistry::default_registry();
    let importer = match resolve_open_importer_with_policy(&policy, &reg, explicit_format.as_deref(), &resolved_str, true) {
        Ok(imp) => imp,
        Err(err) if err.code == ErrorCode::PathEscape => return Ok(errors::result_from_engine_error(&err)),
        Err(err) => return Err(ToolCallError::InvalidParams(err.message().to_owned())),
    };
    let format_id = importer.descriptor().id;
    validate_open_file_format_options(format_id, list_sheets_only, append, args)?;
    let import_opts = build_import_options(&resolved_path, format_id, args)?;

    if list_sheets_only && format_id != "xlsx" {
        return Err(ToolCallError::InvalidParams(format!("`list_sheets` is only supported for `.xlsx` workbooks (got `{format_id}`)")));
    }
    if title_override.is_some() {
        let title_supported = if list_sheets_only {
            false
        } else if append {
            matches!(format_id, "csv" | "tsv")
        } else {
            matches!(format_id, "csv" | "tsv" | "cbtemplate" | "xlsx" | "pzfx" | "prism")
        };
        if !title_supported {
            return Err(ToolCallError::InvalidParams(format!(
                "`title` is not supported when opening `{format_id}` with append={append}, list_sheets={list_sheets_only}; `title` overrides the imported sheet title for CSV/TSV or the new project title for `.cbtemplate`, `.xlsx`, `.pzfx`, and `.prism` when `append` is false"
            )));
        }
    }
    if format_id == "xlsx" && list_sheets_only {
        let raw_bytes = match policy.read_binary_file(&resolved_str, "file", importer.max_input_bytes()) {
            Ok(bytes) => bytes,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        let sheets = match list_xlsx_sheets(&raw_bytes) {
            Ok(s) => s,
            Err(err) => return Ok(errors::result_from_engine_error(&EngineError::from(err))),
        };
        return ToolCallResult::ok_json(&json!({
            "opened": false,
            "format": "xlsx",
            "path": resolved_path.display().to_string(),
            "sheet_count": sheets.len(),
            "sheets": sheets,
        }));
    }

    // In live-attach mode, send `.prism`/`.pzfx`/`.xlsx` directly by path without pre-parsing
    // locally, and for `.csv`/`.tsv` read raw bytes once without a discarded DataSheet parse.
    let is_live_attached = state.control_port().is_some();
    let result = if let Some(port) = state.control_port()
        && matches!(format_id, "curvebook" | "curvebook.d" | "cbtemplate")
    {
        apply_native_project_live(state, port, &resolved_path, format_id, title_override.as_deref(), append)?
    } else if let Some(port) = state.control_port()
        && matches!(format_id, "prism" | "pzfx" | "xlsx")
    {
        apply_report_import_live(state, port, &resolved_path, format_id, title_override.as_deref(), &import_opts, append)?
    } else if matches!(format_id, "csv" | "tsv") {
        let raw_bytes = match policy.read_binary_file(&resolved_str, "file", importer.max_input_bytes()) {
            Ok(bytes) => bytes,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        if let Some(port) = state.control_port() {
            apply_csv_import_live(state, port, &resolved_path, format_id, &raw_bytes, &import_opts, append)?
        } else {
            apply_csv_import(state, &resolved_path, format_id, raw_bytes, &import_opts, append)?
        }
    } else if !is_live_attached && append && matches!(format_id, "curvebook" | "curvebook.d" | "cbtemplate") {
        apply_project_merge_append_via_path(state, &resolved_path, format_id)?
    } else if !is_live_attached && matches!(format_id, "curvebook" | "curvebook.d") {
        apply_native_project_open_headless(state, &resolved_path, format_id)?
    } else if !is_live_attached && append && matches!(format_id, "prism" | "pzfx" | "xlsx") {
        apply_report_import_append_via_path(state, &resolved_path, format_id, &import_opts)?
    } else {
        let (payload, _raw_bytes) = match import_registered_path_with_policy(&policy, importer, &resolved_str, &import_opts) {
            Ok(res) => res,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        apply_imported_payload(
            state,
            ImportedPayloadApplyCtx { resolved_path: &resolved_path, format_id, payload, title_override: title_override.as_deref(), append },
        )?
    };
    emit_warning_log_from_result(state, "curvebook.import", "open_file", Some(format_id), &result);
    Ok(result)
}

/// Open a native `.curvebook` / `.curvebook.d` project headlessly through the engine's
/// `project.open`, so the session's [`FileFingerprint`](curvebook_platform::fs::FileFingerprint)
/// is the one captured together with the bytes that were parsed. Parsing first and then calling
/// `set_file_path` re-read the file afterwards, so a concurrent external save during the parse was
/// fingerprinted as "ours" and later overwritten by `save_file` without a conflict (`CB-1111`).
fn apply_native_project_open_headless(state: &mut McpServerState, resolved_path: &Path, format_id: &str) -> Result<ToolCallResult, ToolCallError> {
    let mut scratch = Session::new_without_undo();
    scratch.set_path_policy(state.effective_path_policy());
    let params = json!({
        "path": resolved_path.display().to_string(),
        "unpacked": format_id == "curvebook.d",
    });
    let cancel = state.current_cancel_token();
    let outcome = match scratch.execute_with_caller("project.open", params, curvebook_engine::Caller::Mcp, &cancel) {
        Ok(out) => out,
        Err(err) => return Ok(errors::result_from_engine_error(&err)),
    };
    let opened_path = scratch.file_path().map(Path::to_path_buf);
    let opened_fingerprint = scratch.file_fingerprint().cloned();
    // Move the opened document out without deep-cloning (`CB-1187`) so the new session starts
    // with empty undo/redo history, then install the fingerprint captured with the parsed bytes.
    let doc = scratch.into_document();
    let mut next_session = Session::from_document(doc);
    next_session.set_path_policy(state.effective_path_policy());
    next_session.set_file_path_with_fingerprint(opened_path, opened_fingerprint, true);
    let sheets = next_session.document().total_sheet_count();
    let title = next_session.document().title.clone();
    state.install_session(next_session);
    let mut out = json!({
        "opened": true,
        "format": format_id,
        "path": resolved_path.display().to_string(),
        "title": title,
        "total_sheet_count": sheets,
    });
    if !outcome.warnings.is_empty()
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert(String::from("warnings"), json!(outcome.warnings));
    }
    ToolCallResult::ok_json(&out)
}

fn apply_native_project_live(
    state: &mut McpServerState,
    port: u16,
    resolved_path: &Path,
    format_id: &str,
    title_override: Option<&str>,
    append: bool,
) -> Result<ToolCallResult, ToolCallError> {
    if append {
        let mut params = Map::new();
        params.insert(String::from("path"), json!(resolved_path.display().to_string()));
        if format_id == "curvebook.d" {
            params.insert(String::from("unpacked"), json!(true));
        }
        let res = match state.send_live_control("engine.execute", json!({ "command_id": "project.merge", "params": Value::Object(params) })) {
            Ok(v) => v,
            Err(err) => return Ok(live_attach_import_error(err)),
        };
        let title = res.pointer("/payload/title").and_then(Value::as_str).unwrap_or("");
        let sheet_count = res.pointer("/payload/sheet_count").and_then(Value::as_u64).unwrap_or(0);
        let added_sheets = res.pointer("/payload/added_sheets").and_then(Value::as_u64).unwrap_or(0);
        let merged_sheet_ids = res.pointer("/payload/merged_sheet_ids").cloned().unwrap_or_else(|| json!([]));
        let source_label = res.pointer("/payload/source_label").and_then(Value::as_str).unwrap_or("");
        let warnings = res.get("warnings").cloned().unwrap_or_else(|| json!([]));
        return ToolCallResult::ok_json(&json!({
            "opened": true,
            "merged": true,
            "mode": "live_attach",
            "control_port": port,
            "format": format_id,
            "path": resolved_path.display().to_string(),
            "title": title,
            "total_sheet_count": sheet_count,
            "added_sheets": added_sheets,
            "merged_sheet_ids": merged_sheet_ids,
            "source_label": source_label,
            "warnings": warnings,
        }));
    }
    if format_id == "cbtemplate" {
        let mut params = Map::new();
        params.insert(String::from("path"), json!(resolved_path.display().to_string()));
        if let Some(title) = title_override {
            params.insert(String::from("title"), json!(title));
        }
        let res = match state
            .send_live_control("engine.execute", json!({ "command_id": "project.instantiateTemplate", "params": Value::Object(params) }))
        {
            Ok(v) => v,
            Err(err) => return Ok(live_attach_import_error(err)),
        };
        let title = res.pointer("/payload/title").and_then(Value::as_str).unwrap_or("");
        let sheet_count = res.pointer("/payload/sheet_count").and_then(Value::as_u64).unwrap_or(0);
        let warnings = res.get("warnings").cloned().unwrap_or_else(|| json!([]));
        return ToolCallResult::ok_json(&json!({
            "opened": true,
            "mode": "live_attach",
            "control_port": port,
            "format": "cbtemplate",
            "path": resolved_path.display().to_string(),
            "title": title,
            "total_sheet_count": sheet_count,
            "warnings": warnings,
        }));
    }
    let params = json!({
        "path": resolved_path.display().to_string(),
        "unpacked": format_id == "curvebook.d",
    });
    let res = match state.send_live_control("engine.execute", json!({ "command_id": "project.open", "params": params })) {
        Ok(v) => v,
        Err(err) => return Ok(live_attach_import_error(err)),
    };
    let title = res.pointer("/payload/title").and_then(Value::as_str).unwrap_or("");
    let sheet_count = res.pointer("/payload/sheet_count").and_then(Value::as_u64).unwrap_or(0);
    let warnings = res.get("warnings").cloned().unwrap_or_else(|| json!([]));
    ToolCallResult::ok_json(&json!({
        "opened": true,
        "mode": "live_attach",
        "control_port": port,
        "format": format_id,
        "path": resolved_path.display().to_string(),
        "title": title,
        "total_sheet_count": sheet_count,
        "warnings": warnings,
    }))
}

fn live_attach_import_error(payload: StructuredErrorPayload) -> ToolCallResult {
    errors::result_from_payload(&payload)
}

fn build_csv_import_params(
    resolved_path: &Path,
    format_id: &str,
    raw_bytes: &[u8],
    import_opts: &ImportOptions,
    prefer_path: bool,
) -> Result<Value, ToolCallResult> {
    let csv_text = match decode_delimited_text_bytes(raw_bytes, format_id) {
        Ok(text) => text,
        Err(err) => return Err(errors::result_from_engine_error(&EngineError::from(err))),
    };
    let subcolumn_mode = match serde_json::to_value(import_opts.subcolumn_mode) {
        Ok(v) => v,
        Err(err) => {
            return Err(errors::result_from_code(ErrorCode::InternalError, format!("failed to serialize subcolumn mode: {err}")));
        }
    };
    let mut map = Map::new();
    map.insert(String::from("sheet_id"), json!(import_opts.sheet_id.as_str()));
    if prefer_path {
        map.insert(String::from("path"), json!(resolved_path.display().to_string()));
    } else {
        map.insert(String::from("csv"), json!(csv_text));
    }
    map.insert(String::from("title"), json!(import_opts.title));
    map.insert(String::from("archetype"), json!(import_opts.table_kind.label()));
    map.insert(String::from("subcolumn_mode"), subcolumn_mode);
    if let Some(ref explicit_csv) = import_opts.csv {
        // Explicit `delimiter` override (`CB-1931`): forward only `delimiter` and omit
        // `decimal_separator` so `table.importCsv` infers decimal and thousands separators
        // against the overridden delimiter instead of forcing `'.'`.
        map.insert(String::from("delimiter"), json!(explicit_csv.delimiter.to_string()));
    } else {
        let csv_opts = if format_id == "tsv" { CsvOptions::detect_tsv(&csv_text) } else { CsvOptions::detect(&csv_text) };
        map.insert(String::from("delimiter"), json!(csv_opts.delimiter.to_string()));
        map.insert(String::from("decimal_separator"), json!(csv_opts.decimal_separator.to_string()));
    }
    Ok(Value::Object(map))
}

fn validate_open_file_format_options(format_id: &str, list_sheets_only: bool, append: bool, args: &Map<String, Value>) -> Result<(), ToolCallError> {
    let has_arg = |key: &str| args.get(key).is_some_and(|v| !v.is_null());

    if format_id != "xlsx" {
        for key in ["sheets", "sheet_indices", "has_header", "header_rows", "has_row_titles"] {
            if has_arg(key) {
                let hint = if matches!(format_id, "csv" | "tsv") && matches!(key, "has_header" | "header_rows" | "has_row_titles") {
                    "; use `run_command` (`table.importCsv`) for custom CSV/TSV header or row-title options"
                } else {
                    ""
                };
                return Err(ToolCallError::InvalidParams(format!("`{key}` is only supported for `.xlsx` workbooks (got `{format_id}`){hint}")));
            }
        }
    }

    if !matches!(format_id, "csv" | "tsv") {
        for key in ["delimiter", "sheet_id"] {
            if has_arg(key) {
                return Err(ToolCallError::InvalidParams(format!("`{key}` is only supported for `.csv` and `.tsv` imports (got `{format_id}`)")));
            }
        }
    }

    if !matches!(format_id, "csv" | "tsv" | "xlsx") {
        for key in ["target_kind", "subcolumn_mode"] {
            if has_arg(key) {
                return Err(ToolCallError::InvalidParams(format!(
                    "`{key}` is only supported for `.csv`, `.tsv`, and `.xlsx` imports (got `{format_id}`)"
                )));
            }
        }
    }

    if list_sheets_only && format_id == "xlsx" {
        if append {
            return Err(ToolCallError::InvalidParams(String::from("`append` is not supported when `list_sheets` is true")));
        }
        for key in ["sheets", "sheet_indices", "target_kind", "subcolumn_mode", "has_header", "header_rows", "has_row_titles"] {
            if has_arg(key) {
                return Err(ToolCallError::InvalidParams(format!("`{key}` is not supported when `list_sheets` is true")));
            }
        }
    }

    Ok(())
}

fn build_import_options(path: &Path, format_id: &str, args: &Map<String, Value>) -> Result<ImportOptions, ToolCallError> {
    let explicit_kind = optional_non_empty_str(args, "target_kind")?.map(|raw| parse_table_kind(&raw)).transpose()?;
    let target_kind = explicit_kind.unwrap_or(TableKind::Xy);
    let subcolumn_mode = match optional_non_empty_str(args, "subcolumn_mode")? {
        Some(raw) => parse_subcolumn_mode(&raw)?,
        None => SubcolumnMode::Single,
    };

    let delim_raw = optional_non_empty_str(args, "delimiter")?;
    let csv_override =
        parse_csv_delimiter_opt(delim_raw.as_deref(), "delimiter").map_err(|err| ToolCallError::InvalidParams(err.message().to_owned()))?;

    let stem = path.file_stem().and_then(|s| s.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or("Imported Data");
    let explicit_title = optional_non_empty_str(args, "title")?;
    let sheet_title = explicit_title.clone().unwrap_or_else(|| stem.to_owned());
    let sheet_id_str = optional_non_empty_str(args, "sheet_id")?.unwrap_or_else(|| sanitize_sheet_id(stem, "data-1"));

    let xlsx_opts = if format_id == "xlsx" {
        let sheet_names = parse_optional_string_array(args, "sheets")?;
        let sheet_indices = parse_optional_usize_array(args, "sheet_indices")?;
        let explicit_has_header = optional_bool(args, "has_header")?;
        let explicit_header_rows = match args.get("header_rows") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                usize::try_from(
                    v.as_u64()
                        .filter(|&n| n <= 16)
                        .ok_or_else(|| ToolCallError::InvalidParams(String::from("`header_rows` must be an integer in 0..=16")))?,
                )
                .map_err(|_| ToolCallError::InvalidParams(String::from("`header_rows` out of range")))?,
            ),
        };
        let (has_header, header_rows) = match (explicit_has_header, explicit_header_rows) {
            (Some(false), Some(n @ 1..)) => {
                return Err(ToolCallError::InvalidParams(format!(
                    "conflicting `has_header: false` and `header_rows: {n}`; set `header_rows: 0` or omit `header_rows` when `has_header` is false"
                )));
            }
            (Some(true), Some(0)) => {
                return Err(ToolCallError::InvalidParams(String::from(
                    "conflicting `has_header: true` and `header_rows: 0`; set `has_header: false` or `header_rows >= 1`",
                )));
            }
            (Some(false), None | Some(0)) | (None, Some(0)) => (false, 0),
            (None | Some(true), Some(n)) => (true, n),
            (None | Some(true), None) => (true, 1),
        };
        let has_row_titles = optional_bool(args, "has_row_titles")?.unwrap_or(false);
        Some(XlsxImportOptions {
            sheet_names,
            sheet_indices,
            has_header,
            header_rows,
            has_row_titles,
            table_kind: explicit_kind,
            subcolumn_mode,
            include_hidden: false,
            title: Some(explicit_title.unwrap_or_else(|| stem.to_owned())),
            ..XlsxImportOptions::default()
        })
    } else {
        None
    };

    Ok(ImportOptions {
        sheet_id: SheetId::new(sheet_id_str),
        title: sheet_title,
        table_kind: target_kind,
        subcolumn_mode,
        csv: csv_override,
        xlsx: xlsx_opts,
    })
}

fn parse_optional_string_array(args: &Map<String, Value>, key: &str) -> Result<Option<Vec<String>>, ToolCallError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let s = item.as_str().ok_or_else(|| ToolCallError::InvalidParams(format!("`{key}` entries must be strings")))?;
                out.push(s.to_owned());
            }
            Ok(Some(out))
        }
        Some(_) => Err(ToolCallError::InvalidParams(format!("`{key}` must be an array of strings"))),
    }
}

fn parse_optional_usize_array(args: &Map<String, Value>, key: &str) -> Result<Option<Vec<usize>>, ToolCallError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let n = item
                    .as_u64()
                    .and_then(|u| usize::try_from(u).ok())
                    .ok_or_else(|| ToolCallError::InvalidParams(format!("`{key}` entries must be non-negative integers")))?;
                out.push(n);
            }
            Ok(Some(out))
        }
        Some(_) => Err(ToolCallError::InvalidParams(format!("`{key}` must be an array of integers"))),
    }
}

struct ImportedPayloadApplyCtx<'a> {
    resolved_path: &'a Path,
    format_id: &'a str,
    payload: ImportPayload,
    title_override: Option<&'a str>,
    append: bool,
}

fn apply_imported_payload(state: &mut McpServerState, ctx: ImportedPayloadApplyCtx<'_>) -> Result<ToolCallResult, ToolCallError> {
    let ImportedPayloadApplyCtx { resolved_path, format_id, payload, title_override, append } = ctx;
    if state.control_port().is_some() {
        return Ok(errors::result_from_code(ErrorCode::UnsupportedFormat, format!("unexpected live payload for importer '{format_id}'")));
    }

    match (format_id, payload) {
        ("curvebook" | "curvebook.d" | "cbtemplate", ImportPayload::Document(_) | ImportPayload::Report(_)) if append => {
            apply_project_merge_append_via_path(state, resolved_path, format_id)
        }
        ("cbtemplate", payload @ (ImportPayload::Document(_) | ImportPayload::Report(_))) => {
            let Some((raw_doc, loader_warnings)) = payload.into_document_and_warnings() else {
                return Ok(errors::result_from_code(ErrorCode::UnsupportedFormat, format!("unexpected payload returned by importer '{format_id}'")));
            };
            let mut doc = match strip_project_data_for_template(&raw_doc) {
                Ok(d) => d,
                Err(err) => return Ok(errors::result_from_engine_error(&EngineError::from(err))),
            };
            let mut all_warnings: Vec<String> = loader_warnings.into_iter().map(|w| w.message).collect();
            all_warnings.extend(curvebook_engine::normalize_loaded_document(&mut doc));
            if let Some(new_title) = title_override {
                if let Err(err) = ProjectDocument::new(new_title.to_owned()) {
                    return Ok(errors::result_from_engine_error(&EngineError::from(err)));
                }
                doc.title = new_title.to_owned();
            }
            let sheets = doc.total_sheet_count();
            let title = doc.title.clone();
            state.install_session(Session::from_document(doc));
            state.session_mut().set_file_path(None, true);
            let mut out = json!({
                "opened": true,
                "format": "cbtemplate",
                "path": resolved_path.display().to_string(),
                "title": title,
                "total_sheet_count": sheets,
            });
            if !all_warnings.is_empty()
                && let Some(obj) = out.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(all_warnings));
            }
            ToolCallResult::ok_json(&out)
        }
        ("prism" | "pzfx" | "xlsx", ImportPayload::Report(report)) => {
            let (mut doc, finalized_warnings) = match finalize_import_report(report) {
                Ok(pair) => pair,
                Err(err) => return Ok(errors::result_from_engine_error(&err)),
            };
            if let Some(new_title) = title_override {
                if let Err(err) = ProjectDocument::new(new_title.to_owned()) {
                    return Ok(errors::result_from_engine_error(&EngineError::from(err)));
                }
                doc.title = new_title.to_owned();
            }
            let warnings = match serde_json::to_value(&finalized_warnings) {
                Ok(v) => v,
                Err(err) => {
                    return Ok(errors::result_from_code(ErrorCode::InternalError, format!("failed to serialize import warnings: {err}")));
                }
            };
            apply_report_import_direct(state, resolved_path, format_id, doc, warnings)
        }
        _ => Ok(errors::result_from_code(ErrorCode::UnsupportedFormat, format!("unexpected payload returned by importer '{format_id}'"))),
    }
}

pub(super) fn build_live_report_import_params(
    resolved_path: Option<&Path>,
    raw_bytes: Option<&[u8]>,
    format_id: &str,
    import_opts: &ImportOptions,
    append: bool,
) -> Result<Value, StructuredErrorPayload> {
    let mut map = Map::new();
    let has_path = if let Some(path) = resolved_path {
        let path_str = path.display().to_string();
        if !path_str.trim().is_empty() {
            map.insert(String::from("path"), json!(path_str));
            true
        } else {
            false
        }
    } else {
        false
    };
    if !has_path {
        let Some(bytes) = raw_bytes else {
            return Err(StructuredErrorPayload::new(ErrorCode::InternalError, "missing buffered bytes for live archive import"));
        };
        if bytes.len() > MAX_LIVE_INLINE_ARCHIVE_BYTES {
            return Err(StructuredErrorPayload::new(
                ErrorCode::ResourceLimit,
                format!(
                    "inline live-control payload ({} bytes) exceeds maximum {MAX_LIVE_INLINE_ARCHIVE_BYTES} bytes before base64 encoding",
                    bytes.len()
                ),
            )
            .with_remediation("Open the archive from a filesystem path accessible to the desktop host."));
        }
        map.insert(String::from("bytes_base64"), json!(encode_base64(bytes)));
    }
    map.insert(String::from("merge"), json!(append));
    if format_id == "xlsx"
        && let Some(xopts) = import_opts.xlsx.as_ref()
    {
        attach_xlsx_command_params(&mut map, xopts);
    }
    Ok(Value::Object(map))
}

fn attach_xlsx_command_params(map: &mut Map<String, Value>, xopts: &XlsxImportOptions) {
    if let Some(ref names) = xopts.sheet_names {
        map.insert(String::from("sheets"), json!(names));
    }
    if let Some(ref indices) = xopts.sheet_indices {
        map.insert(String::from("sheet_indices"), json!(indices));
    }
    map.insert(String::from("has_header"), json!(xopts.has_header));
    map.insert(String::from("header_rows"), json!(xopts.header_rows));
    map.insert(String::from("has_row_titles"), json!(xopts.has_row_titles));
    if let Some(kind) = xopts.table_kind {
        map.insert(String::from("archetype"), json!(kind.label()));
    }
    if xopts.subcolumn_mode != SubcolumnMode::Single
        && let Ok(val) = serde_json::to_value(xopts.subcolumn_mode)
    {
        map.insert(String::from("subcolumn_mode"), val);
    }
    if let Some(ref cell_range) = xopts.cell_range {
        map.insert(String::from("cell_range"), json!(cell_range));
    }
    if xopts.skip_rows > 0 {
        map.insert(String::from("skip_rows"), json!(xopts.skip_rows));
    }
    if xopts.fill_merged_cells {
        map.insert(String::from("fill_merged_cells"), json!(true));
    }
    if let Some(split_col) = xopts.split_by_column {
        map.insert(String::from("split_by_column"), json!(split_col));
    }
    if let Some(ref rm) = xopts.row_match {
        map.insert(String::from("row_match"), json!({ "column": rm.column, "equals": rm.equals, "drop_column": rm.drop_column }));
    }
    if xopts.extract_preamble_info {
        map.insert(String::from("extract_preamble_info"), json!(true));
    }
}

fn extract_live_import_warnings(send_res: &Value, append: bool) -> Option<Value> {
    let candidate = if append {
        send_res.pointer("/payload/warnings")
    } else {
        send_res.pointer("/results/1/result/payload/warnings").or_else(|| send_res.pointer("/results/1/payload/warnings"))
    };
    candidate.filter(|v| v.is_array()).cloned()
}

fn apply_report_import_live(
    state: &mut McpServerState,
    port: u16,
    resolved_path: &Path,
    format_id: &str,
    title_override: Option<&str>,
    import_opts: &ImportOptions,
    append: bool,
) -> Result<ToolCallResult, ToolCallError> {
    let cmd_id = report_import_command_id(format_id);
    let preserve_title_override = !append && title_override.is_some();
    let effective_merge = append || preserve_title_override;
    let import_params = match build_live_report_import_params(Some(resolved_path), None, format_id, import_opts, effective_merge) {
        Ok(p) => p,
        Err(err) => return Ok(live_attach_import_error(err)),
    };
    let send_res = if append {
        state.send_live_control("engine.execute", json!({ "command_id": cmd_id, "params": import_params }))
    } else {
        let file_new_params = if let Some(explicit_title) = title_override { json!({ "title": explicit_title }) } else { json!({}) };
        state.send_live_control(
            "command.batch",
            json!({
                "atomic": true,
                "commands": [
                    { "command": "file.new", "params": file_new_params },
                    { "command": cmd_id, "params": import_params },
                ]
            }),
        )
    };
    let send_val = match send_res {
        Ok(v) => v,
        Err(err) => return Ok(live_attach_import_error(err)),
    };
    let warnings = extract_live_import_warnings(&send_val, append).unwrap_or_else(|| json!([]));
    let snap = state.send_live_control("doc.inspect", json!({})).ok();
    let title = snap.as_ref().and_then(|v| v.get("title")).and_then(Value::as_str).unwrap_or("");
    let sheet_count = snap.as_ref().and_then(|v| v.pointer("/counts/total")).and_then(Value::as_u64).unwrap_or(0);
    ToolCallResult::ok_json(&json!({
        "opened": true,
        "mode": "live_attach",
        "control_port": port,
        "format": format_id,
        "path": resolved_path.display().to_string(),
        "title": title,
        "total_sheet_count": sheet_count,
        "warnings": warnings,
    }))
}

fn apply_csv_import_live(
    state: &mut McpServerState,
    port: u16,
    resolved_path: &Path,
    format_id: &str,
    raw_bytes: &[u8],
    import_opts: &ImportOptions,
    append: bool,
) -> Result<ToolCallResult, ToolCallError> {
    let (live_method, live_payload) = match build_live_csv_control_envelope(resolved_path, format_id, raw_bytes, import_opts, append) {
        Ok(pair) => pair,
        Err(err_res) => return Ok(err_res),
    };
    let send_val = match state.send_live_control(live_method, live_payload) {
        Ok(v) => v,
        Err(err) => return Ok(live_attach_import_error(err)),
    };
    // `CB-1665`: the import has already succeeded on the desktop; a failure of the follow-up
    // inspection must not turn a committed import into a retryable error.
    let inspect = state.send_live_control("doc.inspect", json!({ "sheet_id": import_opts.sheet_id.as_str() })).ok();
    let import_payload = if append {
        send_val.get("payload").or_else(|| send_val.get("result"))
    } else {
        send_val.get("results").and_then(Value::as_array).and_then(|arr| arr.get(1)).and_then(|step| step.pointer("/result/payload"))
    };
    let live_warnings = if append {
        send_val.get("warnings")
    } else {
        send_val.pointer("/results/1/result/warnings").or_else(|| send_val.pointer("/results/1/warnings"))
    }
    .and_then(Value::as_array)
    .filter(|arr| !arr.is_empty())
    .cloned();
    let mut out = json!({
        "opened": true,
        "mode": "live_attach",
        "control_port": port,
        "format": format_id,
        "path": resolved_path.display().to_string(),
        "sheet_id": import_opts.sheet_id.as_str(),
        "title": inspect.as_ref().and_then(|v| v.get("title")).and_then(Value::as_str).unwrap_or(&import_opts.title),
        "table_kind": inspect.as_ref().and_then(|v| v.get("kind")).and_then(Value::as_str).unwrap_or(import_opts.table_kind.label()),
    });
    if let Some(obj) = out.as_object_mut() {
        if let Some(rows) = inspect
            .as_ref()
            .and_then(|v| v.get("rows"))
            .and_then(Value::as_u64)
            .or_else(|| import_payload.and_then(|p| p.get("rows")).and_then(Value::as_u64))
        {
            obj.insert(String::from("rows"), json!(rows));
        }
        if let Some(cols) = inspect
            .as_ref()
            .and_then(|v| v.get("cols"))
            .and_then(Value::as_u64)
            .or_else(|| import_payload.and_then(|p| p.get("cols")).and_then(Value::as_u64))
        {
            obj.insert(String::from("columns"), json!(cols));
        }
        if let Some(warnings) = live_warnings {
            obj.insert(String::from("warnings"), Value::Array(warnings));
        }
        if inspect.is_none() {
            obj.insert(String::from("inspect_unavailable"), json!(true));
        }
    }
    ToolCallResult::ok_json(&out)
}

const LIVE_CSV_ENVELOPE_OVERHEAD_BYTES: usize = 4096;

fn build_live_csv_control_envelope(
    resolved_path: &Path,
    format_id: &str,
    raw_bytes: &[u8],
    import_opts: &ImportOptions,
    append: bool,
) -> Result<(&'static str, Value), ToolCallResult> {
    let wrap = |params: Value| -> (&'static str, Value) {
        if append {
            ("engine.execute", json!({ "command_id": "table.importCsv", "params": params }))
        } else {
            (
                "command.batch",
                json!({
                    "atomic": true,
                    "commands": [
                        { "command": "file.new", "params": { "title": import_opts.title } },
                        { "command": "table.importCsv", "params": params },
                    ]
                }),
            )
        }
    };

    let budget = crate::tools::MAX_CONTROL_RESPONSE_BYTES.saturating_sub(LIVE_CSV_ENVELOPE_OVERHEAD_BYTES);
    if raw_bytes.len() <= MAX_LIVE_INLINE_CSV_BYTES {
        let inline_params = build_csv_import_params(resolved_path, format_id, raw_bytes, import_opts, false)?;
        let (method, mut envelope) = wrap(inline_params);
        if serialized_json_len_bounded(&envelope, budget).is_some() {
            return Ok((method, envelope));
        }
        // Automatically fall back to `"path"` mode when JSON string escaping pushes the serialized
        // control frame over the 16 MiB budget without re-decoding or cloning `raw_bytes` (`AUD-13-14`).
        let target_params = if append {
            envelope.get_mut("params")
        } else {
            envelope.get_mut("commands").and_then(Value::as_array_mut).and_then(|arr| arr.get_mut(1)).and_then(|cmd| cmd.get_mut("params"))
        };
        if let Some(obj) = target_params.and_then(Value::as_object_mut) {
            obj.remove("csv");
            obj.insert(String::from("path"), json!(resolved_path.display().to_string()));
            return Ok((method, envelope));
        }
    }

    // Automatically fall back to `"path"` mode when `raw_bytes` exceeds `MAX_LIVE_INLINE_CSV_BYTES` (`AUD-13-14`).
    let path_params = build_csv_import_params(resolved_path, format_id, raw_bytes, import_opts, true)?;
    Ok(wrap(path_params))
}

fn report_import_command_id(format_id: &str) -> &'static str {
    match format_id {
        "pzfx" => "table.importPzfx",
        "xlsx" => "table.importXlsx",
        _ => "table.importPrism",
    }
}

fn apply_report_import_direct(
    state: &mut McpServerState,
    resolved_path: &Path,
    format_id: &str,
    document: ProjectDocument,
    warnings: Value,
) -> Result<ToolCallResult, ToolCallError> {
    // Install the already-parsed `ImportReport.document` directly without base64-encoding or
    // re-parsing the archive, preserving `XlsxImportOptions.title` (override or filename stem)
    // (`AUD-13-14`).
    let total_cells = match document.total_allocated_cells() {
        Ok(n) => n,
        Err(err) => return Ok(errors::result_from_engine_error(&EngineError::from(err))),
    };
    if let Err(err) = validate_project_cells(0, total_cells) {
        return Ok(errors::result_from_engine_error(&EngineError::from(err)));
    }
    let sheets = document.total_sheet_count();
    let title = document.title.clone();
    let mut next_session = Session::from_document(document);
    next_session.set_file_path(None, false);
    if !next_session.is_dirty() {
        let _ = next_session.collapse_atomic_group(Session::new());
    }
    state.install_session(next_session);
    ToolCallResult::ok_json(&json!({
        "opened": true,
        "format": format_id,
        "path": resolved_path.display().to_string(),
        "title": title,
        "total_sheet_count": sheets,
        "warnings": warnings,
    }))
}

fn apply_project_merge_append_via_path(state: &mut McpServerState, resolved_path: &Path, format_id: &str) -> Result<ToolCallResult, ToolCallError> {
    let mut map = Map::new();
    map.insert(String::from("path"), json!(resolved_path.display().to_string()));
    if format_id == "curvebook.d" {
        map.insert(String::from("unpacked"), json!(true));
    }
    let params = Value::Object(map);
    let cancel = state.current_cancel_token();
    match state.try_mutate_active_session(true, |session| {
        let outcome = session.execute_with_caller("project.merge", params, curvebook_engine::Caller::Mcp, &cancel)?;
        let sheets = session.document().total_sheet_count();
        let title = session.document().title.clone();
        Ok::<_, EngineError>((outcome, sheets, title))
    }) {
        Ok((outcome, sheets, title)) => {
            let added_sheets = outcome.payload.get("added_sheets").and_then(Value::as_u64).unwrap_or(0);
            let merged_sheet_ids = outcome.payload.get("merged_sheet_ids").cloned().unwrap_or_else(|| json!([]));
            let source_label = outcome.payload.get("source_label").and_then(Value::as_str).unwrap_or("");
            ToolCallResult::ok_json(&json!({
                "opened": true,
                "merged": true,
                "format": format_id,
                "path": resolved_path.display().to_string(),
                "title": title,
                "total_sheet_count": sheets,
                "added_sheets": added_sheets,
                "merged_sheet_ids": merged_sheet_ids,
                "source_label": source_label,
                "warnings": outcome.warnings,
            }))
        }
        Err(err) => Ok(errors::result_from_engine_error(&err)),
    }
}

fn apply_report_import_append_via_path(
    state: &mut McpServerState,
    resolved_path: &Path,
    format_id: &str,
    import_opts: &ImportOptions,
) -> Result<ToolCallResult, ToolCallError> {
    let command_id = report_import_command_id(format_id);
    let mut map = Map::new();
    map.insert(String::from("path"), json!(resolved_path.display().to_string()));
    map.insert(String::from("merge"), json!(true));
    if format_id == "xlsx"
        && let Some(xopts) = import_opts.xlsx.as_ref()
    {
        attach_xlsx_command_params(&mut map, xopts);
    }
    let params = Value::Object(map);
    let cancel = state.current_cancel_token();
    match state.try_mutate_active_session(true, |session| {
        let outcome = session.execute_with_caller(command_id, params, curvebook_engine::Caller::Mcp, &cancel)?;
        let warnings = outcome.payload.get("warnings").cloned().unwrap_or_else(|| json!([]));
        let sheets = session.document().total_sheet_count();
        let title = session.document().title.clone();
        Ok::<_, EngineError>((warnings, sheets, title))
    }) {
        Ok((warnings, sheets, title)) => ToolCallResult::ok_json(&json!({
            "opened": true,
            "format": format_id,
            "path": resolved_path.display().to_string(),
            "title": title,
            "total_sheet_count": sheets,
            "warnings": warnings,
        })),
        Err(err) => Ok(errors::result_from_engine_error(&err)),
    }
}

fn apply_csv_import(
    state: &mut McpServerState,
    resolved_path: &Path,
    format_id: &str,
    raw_bytes: Vec<u8>,
    import_opts: &ImportOptions,
    append: bool,
) -> Result<ToolCallResult, ToolCallError> {
    if append && state.session().document().sheet_section(&import_opts.sheet_id).is_some() {
        return Ok(errors::result_from_engine_error(&EngineError::from(curvebook_doc::DocError::DuplicateSheetId {
            sheet_id: import_opts.sheet_id.clone(),
        })));
    }

    let params = match build_csv_import_params(resolved_path, format_id, &raw_bytes, import_opts, false) {
        Ok(p) => p,
        Err(err_res) => return Ok(err_res),
    };

    let cancel = state.current_cancel_token();
    if append {
        return match state.try_mutate_active_session(true, |session| {
            execute_csv_import_on_session_result(session, format_id, resolved_path, &import_opts.sheet_id, params, &cancel)
        }) {
            Ok(res) => res,
            Err(err_res) => Ok(err_res),
        };
    }

    let doc = match ProjectDocument::new(import_opts.title.clone()) {
        Ok(d) => d,
        Err(err) => return Ok(errors::result_from_engine_error(&EngineError::from(err))),
    };
    let mut next_session = Session::from_document(doc);
    let result = match execute_csv_import_on_session_result(&mut next_session, format_id, resolved_path, &import_opts.sheet_id, params, &cancel) {
        Ok(res) => res?,
        Err(err_res) => err_res,
    };
    if !result.is_error {
        state.install_session(next_session);
    }
    Ok(result)
}

fn execute_csv_import_on_session_result(
    session: &mut Session,
    format_id: &str,
    resolved_path: &Path,
    sheet_id: &SheetId,
    params: Value,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Result<ToolCallResult, ToolCallError>, ToolCallResult> {
    let outcome = match session.execute_with_caller("table.importCsv", params, curvebook_engine::Caller::Mcp, cancel) {
        Ok(out) => out,
        Err(err) => return Err(errors::result_from_engine_error(&err)),
    };
    let Some(ds) = session.document().data_sheet(sheet_id) else {
        return Err(errors::result_from_code(ErrorCode::InternalError, format!("imported sheet '{}' missing after import", sheet_id.as_str())));
    };
    Ok(sheet_summary_json(format_id, resolved_path, ds, &outcome.warnings))
}

fn sheet_summary_json(format_id: &str, resolved_path: &Path, ds: &DataSheet, command_warnings: &[String]) -> Result<ToolCallResult, ToolCallError> {
    let mut payload = json!({
        "opened": true,
        "format": format_id,
        "path": resolved_path.display().to_string(),
        "sheet_id": ds.id.as_str(),
        "title": ds.title,
        "table_kind": ds.kind().label(),
        "rows": ds.archetype.row_count(),
        "columns": ds.archetype.column_count(),
    });
    let text_warnings = inspect_delimited_import_warnings(ds);
    let mut all_warnings = command_warnings.to_vec();
    for warning in &text_warnings {
        if !all_warnings.iter().any(|existing| existing == warning) {
            all_warnings.push(warning.clone());
        }
    }
    if let Some(obj) = payload.as_object_mut() {
        if !all_warnings.is_empty() {
            obj.insert(String::from("warnings"), json!(all_warnings));
        }
        if !text_warnings.is_empty() {
            obj.insert(
                String::from("next_step_hint"),
                json!(format!(
                    "Inspect cells with `inspect_project({{\"sheet_id\":\"{}\",\"include_cells\":true,\"max_rows\":20}})` and clean placeholders/preamble rows via `table.clearCells`, `table.setCells`, or `table.excludeCells`.",
                    ds.id.as_str()
                )),
            );
        }
    }
    ToolCallResult::ok_json(&payload)
}

fn parse_table_kind(raw: &str) -> Result<TableKind, ToolCallError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "xy" => Ok(TableKind::Xy),
        "column" => Ok(TableKind::Column),
        "grouped" => Ok(TableKind::Grouped),
        "contingency" => Ok(TableKind::Contingency),
        "survival" => Ok(TableKind::Survival),
        "parts_of_whole" | "partsofwhole" => Ok(TableKind::PartsOfWhole),
        "multiple_variables" | "multiplevariables" => Ok(TableKind::MultipleVariables),
        "nested" => Ok(TableKind::Nested),
        _ => Err(ToolCallError::InvalidParams(format!("unknown table kind '{raw}'"))),
    }
}

fn parse_subcolumn_mode(raw: &str) -> Result<SubcolumnMode, ToolCallError> {
    let normalized = raw.trim().to_ascii_lowercase();
    if let Some(rest) = normalized.strip_prefix("replicates:") {
        let count =
            rest.trim().parse::<usize>().ok().filter(|&n| (1..=MAX_SUBCOLUMNS).contains(&n)).ok_or_else(|| {
                ToolCallError::InvalidParams(format!("invalid replicate subcolumn count in '{raw}' (expected 1..={MAX_SUBCOLUMNS})"))
            })?;
        return Ok(SubcolumnMode::RawReplicates(count));
    }
    match normalized.as_str() {
        "single" | "none" => Ok(SubcolumnMode::Single),
        "mean_sd" => Ok(SubcolumnMode::MeanSd),
        "mean_sem" => Ok(SubcolumnMode::MeanSem),
        "mean_sd_n" => Ok(SubcolumnMode::MeanSdN),
        "mean_sem_n" => Ok(SubcolumnMode::MeanSemN),
        "mean_cv_n" => Ok(SubcolumnMode::MeanCvN),
        "mean_low_high" => Ok(SubcolumnMode::MeanLowHigh),
        "upper_lower_limits" => Ok(SubcolumnMode::UpperLowerLimits),
        "median_iqr" => Ok(SubcolumnMode::MedianIqr),
        _ => Err(ToolCallError::InvalidParams(format!(
            "unknown subcolumn_mode '{raw}'; expected 'single' (or 'none'), 'replicates:<1..={MAX_SUBCOLUMNS}>', 'mean_sd', 'mean_sem', 'mean_sd_n', 'mean_sem_n', 'mean_cv_n', 'mean_low_high', 'upper_lower_limits', or 'median_iqr'"
        ))),
    }
}

fn sanitize_sheet_id(stem: &str, fallback: &str) -> String {
    let cleaned: String = stem.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '-' }).collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() { fallback.to_owned() } else { trimmed.to_owned() }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, GroupedTable, SubcolumnMode, TableArchetype, TableKind};

    use super::{inspect_delimited_import_warnings, parse_table_kind};

    #[test]
    fn inspect_delimited_import_warnings_detects_text_in_column_and_grouped_tables() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("column table");
        if let Some(ds_col) = col.data_sets.first_mut()
            && let Some(row) = ds_col.cells.first_mut()
            && let Some(cell) = row.first_mut()
        {
            *cell = Cell::text("N/A");
        }
        let col_ds = DataSheet::new("col-1", "Column Import", TableArchetype::Column(col)).expect("column sheet");
        let col_warnings = inspect_delimited_import_warnings(&col_ds);
        assert_eq!(col_warnings.len(), 1, "expected warning for text in column table");
        assert!(col_warnings.first().is_some_and(|w| w.contains("N/A")), "warning should include sample: {col_warnings:?}");

        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 2).expect("grouped table");
        if let Some(ds_col) = grp.data_sets.first_mut()
            && let Some(row) = ds_col.cells.first_mut()
            && let Some(cell) = row.first_mut()
        {
            *cell = Cell::text("ND");
        }
        let grp_ds = DataSheet::new("grp-1", "Grouped Import", TableArchetype::Grouped(grp)).expect("grouped sheet");
        let grp_warnings = inspect_delimited_import_warnings(&grp_ds);
        assert_eq!(grp_warnings.len(), 1, "expected warning for text in grouped table");
        assert!(grp_warnings.first().is_some_and(|w| w.contains("ND")), "warning should include sample: {grp_warnings:?}");
    }

    #[test]
    fn parse_table_kind_recognizes_all_canonical_table_kinds() {
        let cases = [
            ("xy", TableKind::Xy),
            ("column", TableKind::Column),
            ("grouped", TableKind::Grouped),
            ("contingency", TableKind::Contingency),
            ("survival", TableKind::Survival),
            ("parts_of_whole", TableKind::PartsOfWhole),
            ("partsofwhole", TableKind::PartsOfWhole),
            ("multiple_variables", TableKind::MultipleVariables),
            ("multiplevariables", TableKind::MultipleVariables),
            ("nested", TableKind::Nested),
        ];
        for (raw, expected) in cases {
            assert_eq!(parse_table_kind(raw).expect("valid table kind"), expected, "raw={raw}");
        }
        assert!(parse_table_kind("unknown_kind").is_err());
    }

    #[test]
    fn cb_1854_parse_subcolumn_mode_uses_document_max_subcolumns() {
        use super::parse_subcolumn_mode;
        use curvebook_doc::MAX_SUBCOLUMNS;

        assert_eq!(parse_subcolumn_mode("replicates:384").expect("384 replicates"), SubcolumnMode::RawReplicates(384));
        assert_eq!(
            parse_subcolumn_mode(&format!("replicates:{MAX_SUBCOLUMNS}")).expect("MAX_SUBCOLUMNS replicates"),
            SubcolumnMode::RawReplicates(MAX_SUBCOLUMNS)
        );
        assert!(parse_subcolumn_mode("replicates:0").is_err());
        assert!(parse_subcolumn_mode(&format!("replicates:{}", MAX_SUBCOLUMNS + 1)).is_err());
    }
}

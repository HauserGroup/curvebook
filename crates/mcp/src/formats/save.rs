//! `save_file` MCP tool handler and foreign `.pzfx`/`.prism` project export helpers.

use std::path::{Path, PathBuf};

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_engine::services::{
    ARCHIVE_EXPORT_DATA_ONLY_NOTICE, ARCHIVE_EXPORT_STRUCTURE_NOTICE, PZFX_EXPORT_DATA_ONLY_NOTICE, PZFX_EXPORT_STRUCTURE_NOTICE,
    resolve_project_save_exporter_with_policy,
};
use curvebook_format::registry::DESC_PRISM;
use curvebook_format::{FormatRegistry, export_prism_bytes, export_pzfx_bytes};
use curvebook_platform::base64::{decode_allowing_empty as decode_base64, encode as encode_base64};
use serde_json::{Map, Value, json};

use super::{
    MAX_INLINE_EXPORT_BYTES, check_not_cancelled, guard_non_project_write_target, resolve_mcp_write_path, validate_extension_matches_format,
    validate_inferred_save_extension,
};
use crate::errors::{self, StructuredErrorPayload};
use crate::gui_tools::reject_unknown_args;
use crate::tools::{MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult, optional_bool, optional_non_empty_str};

pub(super) fn detect_foreign_export_format(explicit_format: Option<&str>, path: Option<&Path>) -> Option<&'static str> {
    if let Some(fmt) = explicit_format {
        let norm = fmt.trim().trim_start_matches('.').to_ascii_lowercase();
        if norm == "pzfx" {
            return Some("pzfx");
        }
        if norm == DESC_PRISM.id {
            return Some(DESC_PRISM.id);
        }
        return None;
    }
    let ext = path?.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "pzfx" {
        Some("pzfx")
    } else if ext == DESC_PRISM.id {
        Some(DESC_PRISM.id)
    } else {
        None
    }
}

fn write_guarded_foreign_bytes(state: &McpServerState, dest: &Path, bytes: &[u8], format_id: &'static str) -> Result<(), ToolCallResult> {
    let dest_str = dest.display().to_string();
    if let Err(err) = state.session().write_guarded_export(&dest_str, bytes, format_id) {
        return Err(errors::result_from_engine_error(&err));
    }
    Ok(())
}

pub(super) fn handle_foreign_project_export(
    state: &mut McpServerState,
    format_id: &'static str,
    resolved_path: Option<&Path>,
    experimental: bool,
    as_save_file: bool,
) -> Result<ToolCallResult, ToolCallError> {
    let is_pzfx = format_id == "pzfx";

    if let Some(dest) = resolved_path
        && let Err(err_res) = guard_non_project_write_target(state, dest, format_id, None)
    {
        return Ok(err_res);
    }

    if let Some(port) = state.control_port() {
        let cmd_id = if is_pzfx { "project.exportPzfx" } else { "project.exportPrism" };
        let mut cmd_params = json!({ "return_bytes": resolved_path.is_none() });
        if let Some(obj) = cmd_params.as_object_mut() {
            if let Some(dest) = resolved_path {
                obj.insert(String::from("path"), json!(dest.display().to_string()));
            }
            let _ = experimental;
        }
        let remote = match state.send_live_control("engine.execute", json!({ "command_id": cmd_id, "params": cmd_params })) {
            Ok(v) => v,
            Err(err) => return Ok(errors::result_from_payload(&err)),
        };
        let payload = remote.get("payload").or_else(|| remote.get("result")).unwrap_or(&remote);
        let bytes_len = payload.get("bytes_len").and_then(Value::as_u64).unwrap_or(0);
        let warnings = payload.get("warnings").cloned().unwrap_or_else(|| json!([]));
        let mut out = if as_save_file {
            json!({
                "saved": true,
                "mode": "live_attach",
                "control_port": port,
                "format": format_id,
                "path": resolved_path.map(|p| p.display().to_string()),
                "bytes_written": bytes_len,
                "warnings": warnings,
            })
        } else {
            let mut obj = json!({
                "exported": true,
                "mode": "live_attach",
                "control_port": port,
                "format": format_id,
                "sheet_id": "project",
                "warnings": warnings,
            });
            if let Some(dest) = resolved_path {
                if let Some(map) = obj.as_object_mut() {
                    map.insert(String::from("path"), json!(dest.display().to_string()));
                    map.insert(String::from("bytes_written"), json!(bytes_len));
                }
            } else if let Some(b64) = payload.get("bytes_base64").and_then(Value::as_str)
                && let Some(map) = obj.as_object_mut()
            {
                let reported_len = usize::try_from(bytes_len).unwrap_or(usize::MAX);
                if let Some(err_res) = check_inline_foreign_export_raw_budget(format_id, reported_len) {
                    return Ok(err_res);
                }
                if let Some(err_res) = check_inline_foreign_export_b64_budget(format_id, b64) {
                    return Ok(err_res);
                }
                map.insert(String::from("bytes_len"), json!(bytes_len));
                if is_pzfx {
                    let bytes = match decode_base64(b64) {
                        Ok(b) => b,
                        Err(err) => {
                            return Ok(errors::result_from_code(
                                ErrorCode::InternalError,
                                format!("invalid base64 from live project.exportPzfx: {err}"),
                            ));
                        }
                    };
                    if let Some(err_res) = check_inline_foreign_export_raw_budget(format_id, bytes.len()) {
                        return Ok(err_res);
                    }
                    let xml = String::from_utf8(bytes).map_err(|err| ToolCallError::Execution(format!("UTF-8 .pzfx export decode failed: {err}")))?;
                    map.insert(String::from("xml"), json!(xml));
                } else {
                    map.insert(String::from("encoding"), json!("base64"));
                    map.insert(String::from("data"), json!(b64));
                }
            }
            obj
        };
        if let Some(map) = out.as_object_mut() {
            if let Some(preflight) = payload.get("preflight") {
                map.insert(String::from("preflight"), preflight.clone());
            }
            if let Some(c) = payload.get("data_sheet_count") {
                map.insert(String::from("data_sheet_count"), c.clone());
            }
            if let Some(c) = payload.get("info_sheet_count") {
                map.insert(String::from("info_sheet_count"), c.clone());
            }
            if let Some(c) = payload.get("total_dropped_count") {
                map.insert(String::from("total_dropped_count"), c.clone());
            }
            if is_pzfx {
                map.insert(String::from("data_only_notice"), json!(PZFX_EXPORT_DATA_ONLY_NOTICE));
                map.insert(String::from("notice"), json!(PZFX_EXPORT_STRUCTURE_NOTICE));
            } else {
                map.insert(String::from("data_only_notice"), json!(ARCHIVE_EXPORT_DATA_ONLY_NOTICE));
                map.insert(String::from("notice"), json!(ARCHIVE_EXPORT_STRUCTURE_NOTICE));
            }
        }
        return encode_bounded_foreign_export_result(format_id, out);
    }

    let doc = state.session().document();
    if is_pzfx {
        let report = match export_pzfx_bytes(doc) {
            Ok(rep) => rep,
            Err(err) => return Ok(errors::result_from_engine_error(&EngineError::from(err))),
        };
        if let Some(dest) = resolved_path {
            if let Err(err_res) = write_guarded_foreign_bytes(state, dest, &report.bytes, "pzfx") {
                return Ok(err_res);
            }
            let status_key = if as_save_file { "saved" } else { "exported" };
            let mut out = json!({
                status_key: true,
                "format": "pzfx",
                "path": dest.display().to_string(),
                "bytes_written": report.bytes.len(),
                "data_sheet_count": report.preflight.data_sheet_count,
                "info_sheet_count": report.preflight.info_sheet_count,
                "total_dropped_count": report.preflight.total_dropped_count(),
                "preflight": report.preflight,
                "warnings": report.warnings,
                "data_only_notice": PZFX_EXPORT_DATA_ONLY_NOTICE,
                "notice": PZFX_EXPORT_STRUCTURE_NOTICE,
            });
            if !as_save_file && let Some(map) = out.as_object_mut() {
                map.insert(String::from("sheet_id"), json!("project"));
            }
            return ToolCallResult::ok_json_value(out);
        }
        if let Some(err_res) = check_inline_foreign_export_raw_budget("pzfx", report.bytes.len()) {
            return Ok(err_res);
        }
        let xml = String::from_utf8(report.bytes).map_err(|err| ToolCallError::Execution(format!("UTF-8 .pzfx export decode failed: {err}")))?;
        return encode_bounded_foreign_export_result(
            "pzfx",
            json!({
                "exported": true,
                "format": "pzfx",
                "sheet_id": "project",
                "bytes_len": xml.len(),
                "xml": xml,
                "data_sheet_count": report.preflight.data_sheet_count,
                "info_sheet_count": report.preflight.info_sheet_count,
                "total_dropped_count": report.preflight.total_dropped_count(),
                "preflight": report.preflight,
                "warnings": report.warnings,
                "data_only_notice": PZFX_EXPORT_DATA_ONLY_NOTICE,
                "notice": PZFX_EXPORT_STRUCTURE_NOTICE,
            }),
        );
    }

    let _ = experimental;
    let report = match export_prism_bytes(doc) {
        Ok(rep) => rep,
        Err(err) => return Ok(errors::result_from_engine_error(&EngineError::from(err))),
    };
    if let Some(dest) = resolved_path {
        if let Err(err_res) = write_guarded_foreign_bytes(state, dest, &report.bytes, DESC_PRISM.id) {
            return Ok(err_res);
        }
        let status_key = if as_save_file { "saved" } else { "exported" };
        let mut out = json!({
            status_key: true,
            "format": DESC_PRISM.id,
            "path": dest.display().to_string(),
            "bytes_written": report.bytes.len(),
            "data_sheet_count": report.preflight.data_sheet_count,
            "info_sheet_count": report.preflight.info_sheet_count,
            "total_dropped_count": report.preflight.total_dropped_count(),
            "preflight": report.preflight,
            "warnings": report.warnings,
            "data_only_notice": ARCHIVE_EXPORT_DATA_ONLY_NOTICE,
            "notice": ARCHIVE_EXPORT_STRUCTURE_NOTICE,
        });
        if !as_save_file && let Some(map) = out.as_object_mut() {
            map.insert(String::from("sheet_id"), json!("project"));
        }
        return ToolCallResult::ok_json_value(out);
    }
    if let Some(err_res) = check_inline_foreign_export_raw_budget(DESC_PRISM.id, report.bytes.len()) {
        return Ok(err_res);
    }
    encode_bounded_foreign_export_result(
        DESC_PRISM.id,
        json!({
            "exported": true,
            "format": DESC_PRISM.id,
            "sheet_id": "project",
            "encoding": "base64",
            "bytes_len": report.bytes.len(),
            "data": encode_base64(&report.bytes),
            "data_sheet_count": report.preflight.data_sheet_count,
            "info_sheet_count": report.preflight.info_sheet_count,
            "total_dropped_count": report.preflight.total_dropped_count(),
            "preflight": report.preflight,
            "warnings": report.warnings,
            "data_only_notice": ARCHIVE_EXPORT_DATA_ONLY_NOTICE,
            "notice": ARCHIVE_EXPORT_STRUCTURE_NOTICE,
        }),
    )
}

fn inline_foreign_export_budget_error(format_id: &str, message: String) -> ToolCallResult {
    let payload = StructuredErrorPayload::new(ErrorCode::ResourceLimit, message)
        .with_remediation("Pass `output_path` (or `path`) to write the export to disk instead of returning inline bytes.")
        .with_details(json!({
            "format": format_id,
            "max_inline_bytes": MAX_INLINE_EXPORT_BYTES,
            "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
        }));
    errors::result_from_payload(&payload)
}

fn check_inline_foreign_export_raw_budget(format_id: &str, raw_bytes_len: usize) -> Option<ToolCallResult> {
    if raw_bytes_len > MAX_INLINE_EXPORT_BYTES {
        return Some(inline_foreign_export_budget_error(
            format_id,
            format!("inline `{format_id}` export ({raw_bytes_len} bytes) exceeds maximum inline budget of {MAX_INLINE_EXPORT_BYTES} bytes"),
        ));
    }
    None
}

fn check_inline_foreign_export_b64_budget(format_id: &str, b64: &str) -> Option<ToolCallResult> {
    let trimmed_b64_len = b64.trim().len();
    let max_inline_b64_len = (MAX_INLINE_EXPORT_BYTES / 3 + 2) * 4;
    if trimmed_b64_len > max_inline_b64_len {
        return Some(inline_foreign_export_budget_error(
            format_id,
            format!(
                "inline `{format_id}` export base64 payload ({trimmed_b64_len} chars) exceeds maximum inline budget of {MAX_INLINE_EXPORT_BYTES} raw bytes"
            ),
        ));
    }
    None
}

fn encode_bounded_foreign_export_result(format_id: &str, out: Value) -> Result<ToolCallResult, ToolCallError> {
    if let Some(res) = ToolCallResult::ok_json_bounded(out, MAX_TOOL_RESULT_WIRE_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
        return Ok(res);
    }
    Ok(inline_foreign_export_budget_error(
        format_id,
        format!("inline `{format_id}` export wire-serialized response exceeds maximum {MAX_TOOL_RESULT_WIRE_BYTES} byte budget"),
    ))
}

/// Handle `save_file` dispatched via [`FormatRegistry`] (which persists atomically via `write_atomic`).
pub(crate) fn handle_save_file(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    if let Some(cancelled) = check_not_cancelled(state, "save_file") {
        return Ok(cancelled);
    }
    reject_unknown_args("save_file", args, &["path", "format", "overwrite"])?;
    let explicit_format = optional_non_empty_str(args, "format")?.map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase());
    let overwrite = optional_bool(args, "overwrite")?;
    let explicit_path = optional_non_empty_str(args, "path")?;

    if let Some(foreign_fmt) = detect_foreign_export_format(explicit_format.as_deref(), explicit_path.as_deref().map(Path::new)) {
        if overwrite.is_some() {
            return Err(ToolCallError::InvalidParams(format!(
                "`overwrite` is only supported for native `.curvebook` and `.curvebook.d` project saves (got `{foreign_fmt}`)"
            )));
        }
        let Some(raw_path) = explicit_path else {
            return Err(ToolCallError::InvalidParams(String::from("save_file requires an explicit \"path\" when exporting .pzfx or .prism files")));
        };
        let resolved_path = match resolve_mcp_write_path(state, &raw_path) {
            Ok(p) => p,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        if let Some(fmt) = explicit_format.as_deref() {
            validate_extension_matches_format("save_file", &resolved_path, fmt)?;
        }
        return handle_foreign_project_export(state, foreign_fmt, Some(&resolved_path), false, true);
    }

    if let Some(port) = state.control_port() {
        let mut cached_live_file_path: Option<PathBuf> = None;
        let raw_path = match explicit_path {
            Some(p) => p,
            None => {
                let snap = match state.send_live_control("doc.inspect", json!({})) {
                    Ok(v) => v,
                    Err(err) => return Ok(errors::result_from_payload(&err)),
                };
                match snap.get("file_path").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    Some(p) => {
                        cached_live_file_path = Some(PathBuf::from(p));
                        p.to_owned()
                    }
                    None => {
                        return Err(ToolCallError::InvalidParams(String::from(
                            "save_file requires \"path\" when live session has no associated file_path",
                        )));
                    }
                }
            }
        };
        let prep = match prepare_native_save_command(state, &raw_path, explicit_format.as_deref(), overwrite, cached_live_file_path.as_deref())? {
            NativeSavePrep::Ready(p) => p,
            NativeSavePrep::ErrorResult(res) => return Ok(res),
        };
        let remote = match state.send_live_control("engine.execute", json!({ "command_id": prep.cmd_id, "params": prep.cmd_params })) {
            Ok(v) => v,
            Err(err) => return Ok(errors::result_from_payload(&err)),
        };
        let snap = state.send_live_control("doc.inspect", json!({})).ok();
        let schema_version = snap.as_ref().and_then(|v| v.get("schema_version")).and_then(Value::as_u64).unwrap_or(0);
        let total_sheet_count = snap.as_ref().and_then(|v| v.pointer("/counts/total")).and_then(Value::as_u64).unwrap_or(0);
        let mut out = json!({
            "saved": true,
            "mode": "live_attach",
            "control_port": port,
            "format": prep.format_id,
            "path": prep.resolved_path.display().to_string(),
            "schema_version": schema_version,
            "total_sheet_count": total_sheet_count,
        });
        if let Some(warnings) = remote.get("warnings").and_then(Value::as_array)
            && !warnings.is_empty()
            && let Some(obj) = out.as_object_mut()
        {
            obj.insert(String::from("warnings"), Value::Array(warnings.clone()));
        }
        return ToolCallResult::ok_json(&out);
    }

    let raw_path = match explicit_path {
        Some(p) => p,
        None => match state.session().file_path() {
            Some(existing) => existing.display().to_string(),
            None => {
                return Err(ToolCallError::InvalidParams(String::from("save_file requires \"path\" when session has no associated file_path")));
            }
        },
    };
    let prep = match prepare_native_save_command(state, &raw_path, explicit_format.as_deref(), overwrite, None)? {
        NativeSavePrep::Ready(p) => p,
        NativeSavePrep::ErrorResult(res) => return Ok(res),
    };
    let outcome = match state.try_mutate_active_session(false, |session| session.execute(prep.cmd_id, prep.cmd_params)) {
        Ok(outcome) => outcome,
        Err(err) => return Ok(errors::result_from_engine_error(&err)),
    };
    let doc = state.session().document();

    let mut out = json!({
        "saved": true,
        "format": prep.format_id,
        "path": prep.resolved_path.display().to_string(),
        "schema_version": doc.schema_version,
        "total_sheet_count": doc.total_sheet_count(),
    });
    if !outcome.warnings.is_empty()
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert(String::from("warnings"), json!(outcome.warnings));
    }
    ToolCallResult::ok_json(&out)
}

struct PreparedNativeSave {
    resolved_path: PathBuf,
    format_id: &'static str,
    cmd_id: &'static str,
    cmd_params: Value,
}

enum NativeSavePrep {
    Ready(PreparedNativeSave),
    ErrorResult(ToolCallResult),
}

/// Shared validation, target guarding, and engine command assembly for `save_file` (`CB-641`).
fn prepare_native_save_command(
    state: &McpServerState,
    raw_path: &str,
    explicit_format: Option<&str>,
    overwrite: Option<bool>,
    cached_live_file_path: Option<&Path>,
) -> Result<NativeSavePrep, ToolCallError> {
    let policy = state.effective_path_policy();
    let resolved_path = match resolve_mcp_write_path(state, raw_path) {
        Ok(p) => p,
        Err(err) => return Ok(NativeSavePrep::ErrorResult(errors::result_from_engine_error(&err))),
    };
    let resolved_str = resolved_path.to_string_lossy();
    if let Some(fmt) = explicit_format {
        validate_extension_matches_format("save_file", &resolved_path, fmt)?;
    } else if let Err(err_res) = validate_inferred_save_extension(&policy, &resolved_path)? {
        return Ok(NativeSavePrep::ErrorResult(err_res));
    }
    let reg = FormatRegistry::default_registry();
    let exporter = match resolve_project_save_exporter_with_policy(&policy, &reg, explicit_format, &resolved_str) {
        Ok(exp) => exp,
        Err(err) if err.code == ErrorCode::PathEscape => return Ok(NativeSavePrep::ErrorResult(errors::result_from_engine_error(&err))),
        Err(err) => return Err(ToolCallError::InvalidParams(err.message().to_owned())),
    };
    let format_id = exporter.descriptor().id;
    if format_id == "cbtemplate" && overwrite.is_some() {
        return Err(ToolCallError::InvalidParams(String::from(
            "`overwrite` is only supported for native `.curvebook` and `.curvebook.d` project saves (got `cbtemplate`)",
        )));
    }
    if format_id == "cbtemplate"
        && let Err(err_res) = guard_non_project_write_target(state, &resolved_path, format_id, cached_live_file_path)
    {
        return Ok(NativeSavePrep::ErrorResult(err_res));
    }
    if let Err(err) = policy.ensure_existing_native_target_not_newer(&resolved_str, format_id == "curvebook.d") {
        return Ok(NativeSavePrep::ErrorResult(errors::result_from_engine_error(&err)));
    }
    let cmd_id = if format_id == "cbtemplate" { "project.saveTemplate" } else { "project.save" };
    let mut cmd_params = json!({
        "path": resolved_path.display().to_string(),
        "return_bytes": false,
    });
    if format_id == "curvebook.d"
        && let Some(obj) = cmd_params.as_object_mut()
    {
        obj.insert(String::from("unpacked"), json!(true));
    }
    if cmd_id == "project.save"
        && overwrite == Some(true)
        && let Some(obj) = cmd_params.as_object_mut()
    {
        obj.insert(String::from("overwrite"), json!(true));
    }
    Ok(NativeSavePrep::Ready(PreparedNativeSave { resolved_path, format_id, cmd_id, cmd_params }))
}

#[cfg(test)]
mod guard_tests {
    use serde_json::json;

    use super::{MAX_INLINE_EXPORT_BYTES, check_inline_foreign_export_b64_budget};

    #[test]
    fn check_inline_foreign_export_b64_budget_enforces_limit() {
        let max_b64_len = (MAX_INLINE_EXPORT_BYTES / 3 + 2) * 4;
        assert!(check_inline_foreign_export_b64_budget("pzfx", "AAAA").is_none());
        assert!(check_inline_foreign_export_b64_budget("pzfx", &"A".repeat(max_b64_len)).is_none());

        let over = "A".repeat(max_b64_len + 1);
        let res = check_inline_foreign_export_b64_budget("pzfx", &over).expect("oversized base64 must be rejected");
        assert!(res.is_error);
        assert_eq!(res.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));
    }
}

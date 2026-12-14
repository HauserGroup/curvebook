//! Project `.pzfx` and `.prism` interchange export commands.

use curvebook_format::registry::DESC_PRISM;
use curvebook_format::{export_prism_bytes, export_pzfx_bytes};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input_ptr, check_mcp_inline_return_budget, encode_base64};
use crate::services::{
    ARCHIVE_EXPORT_DATA_ONLY_NOTICE, ARCHIVE_EXPORT_STRUCTURE_NOTICE, PZFX_EXPORT_DATA_ONLY_NOTICE, PZFX_EXPORT_STRUCTURE_NOTICE,
    format_import_or_archive_warning, format_pzfx_export_warning,
};
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPzfxParams {
    /// Optional destination `.pzfx` file path written atomically without changing the session's active `file_path` or unsaved state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Include base64-encoded `.pzfx` XML bytes in response (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
}

pub(crate) fn exec_project_export_pzfx(ctx: &mut Ctx<'_>, parsed: ExportPzfxParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref path) = parsed.path
        && path.trim().is_empty()
    {
        return Err(bad_input_ptr("/path", "project.exportPzfx `path` must not be empty"));
    }
    let return_bytes = parsed.return_bytes.unwrap_or(parsed.path.is_none());
    let report = export_pzfx_bytes(&ctx.session.doc)?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "project.exportPzfx", report.bytes.len())?;
    if let Some(ref path) = parsed.path {
        let _ = ctx.session.write_guarded_export(path, &report.bytes, "pzfx")?;
    }
    let encoded = if return_bytes { Some(encode_base64(&report.bytes)) } else { None };
    let warning_lines: Vec<String> = report.warnings.iter().map(format_pzfx_export_warning).collect();
    let mut outcome = CommandOutcome::read_only(
        "project.exportPzfx",
        "exported .pzfx data file",
        json!({
            "format": "pzfx",
            "title": ctx.session.doc.title,
            "path": parsed.path,
            "bytes_len": report.bytes.len(),
            "bytes_base64": encoded,
            "data_sheet_count": report.preflight.data_sheet_count,
            "info_sheet_count": report.preflight.info_sheet_count,
            "total_dropped_count": report.preflight.total_dropped_count(),
            "preflight": report.preflight,
            "warnings": report.warnings,
            "data_only_notice": PZFX_EXPORT_DATA_ONLY_NOTICE,
            "notice": PZFX_EXPORT_STRUCTURE_NOTICE,
        }),
    );
    outcome.warnings = warning_lines;
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPrismParams {
    /// Optional destination `.prism` file path written atomically without changing the session's active `file_path` or unsaved state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Include base64-encoded `.prism` archive bytes in response (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Optional legacy boolean kept for backwards compatibility (no longer required; `.prism` data-only export is enabled by default).
    #[allow(dead_code)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experimental: Option<bool>,
}

pub(crate) fn exec_project_export_prism(ctx: &mut Ctx<'_>, parsed: ExportPrismParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref path) = parsed.path
        && path.trim().is_empty()
    {
        return Err(bad_input_ptr("/path", "project.exportPrism `path` must not be empty"));
    }
    let _ = parsed.experimental;
    let report = export_prism_bytes(&ctx.session.doc)?;
    let return_bytes = parsed.return_bytes.unwrap_or(parsed.path.is_none());
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "project.exportPrism", report.bytes.len())?;
    if let Some(ref path) = parsed.path {
        let _ = ctx.session.write_guarded_export(path, &report.bytes, DESC_PRISM.id)?;
    }
    let encoded = if return_bytes { Some(encode_base64(&report.bytes)) } else { None };
    let warning_lines: Vec<String> = report.warnings.iter().map(format_import_or_archive_warning).collect();
    let mut outcome = CommandOutcome::read_only(
        "project.exportPrism",
        "exported .prism data archive",
        json!({
            "format": DESC_PRISM.id,
            "title": ctx.session.doc.title,
            "path": parsed.path,
            "bytes_len": report.bytes.len(),
            "bytes_base64": encoded,
            "data_sheet_count": report.preflight.data_sheet_count,
            "info_sheet_count": report.preflight.info_sheet_count,
            "total_dropped_count": report.preflight.total_dropped_count(),
            "preflight": report.preflight,
            "warnings": report.warnings,
            "data_only_notice": ARCHIVE_EXPORT_DATA_ONLY_NOTICE,
            "notice": ARCHIVE_EXPORT_STRUCTURE_NOTICE,
        }),
    );
    outcome.warnings = warning_lines;
    Ok(outcome)
}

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

struct ExternalDataExportSpec<'a, W: Serialize> {
    command_id: &'static str,
    summary: &'static str,
    format_id: &'static str,
    path: Option<&'a str>,
    return_bytes: Option<bool>,
    bytes: &'a [u8],
    preflight: &'a curvebook_format::PzfxExportPreflight,
    warnings: &'a [W],
    warning_lines: Vec<String>,
    data_only_notice: &'static str,
    structure_notice: &'static str,
}

fn finalize_external_data_export<W: Serialize>(ctx: &mut Ctx<'_>, spec: ExternalDataExportSpec<'_, W>) -> Result<CommandOutcome, EngineError> {
    let return_bytes = spec.return_bytes.unwrap_or(spec.path.is_none());
    check_mcp_inline_return_budget(ctx.caller, return_bytes, spec.command_id, spec.bytes.len())?;
    if let Some(path) = spec.path {
        let _ = ctx.session.write_guarded_export(path, spec.bytes, spec.format_id)?;
    }
    let encoded = if return_bytes { Some(encode_base64(spec.bytes)) } else { None };
    let mut outcome = CommandOutcome::read_only(
        spec.command_id,
        spec.summary,
        json!({
            "format": spec.format_id,
            "title": ctx.session.doc.title,
            "path": spec.path,
            "bytes_len": spec.bytes.len(),
            "bytes_base64": encoded,
            "data_sheet_count": spec.preflight.data_sheet_count,
            "info_sheet_count": spec.preflight.info_sheet_count,
            "total_dropped_count": spec.preflight.total_dropped_count(),
            "preflight": spec.preflight,
            "warnings": spec.warnings,
            "data_only_notice": spec.data_only_notice,
            "notice": spec.structure_notice,
        }),
    );
    outcome.warnings = spec.warning_lines;
    Ok(outcome)
}

pub(crate) fn exec_project_export_pzfx(ctx: &mut Ctx<'_>, parsed: ExportPzfxParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref path) = parsed.path
        && path.trim().is_empty()
    {
        return Err(bad_input_ptr("/path", "project.exportPzfx `path` must not be empty"));
    }
    let report = export_pzfx_bytes(&ctx.session.doc)?;
    let warning_lines: Vec<String> = report.warnings.iter().map(format_pzfx_export_warning).collect();
    finalize_external_data_export(
        ctx,
        ExternalDataExportSpec {
            command_id: "project.exportPzfx",
            summary: "exported .pzfx data file",
            format_id: "pzfx",
            path: parsed.path.as_deref(),
            return_bytes: parsed.return_bytes,
            bytes: &report.bytes,
            preflight: &report.preflight,
            warnings: &report.warnings,
            warning_lines,
            data_only_notice: PZFX_EXPORT_DATA_ONLY_NOTICE,
            structure_notice: PZFX_EXPORT_STRUCTURE_NOTICE,
        },
    )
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
    let warning_lines: Vec<String> = report.warnings.iter().map(format_import_or_archive_warning).collect();
    finalize_external_data_export(
        ctx,
        ExternalDataExportSpec {
            command_id: "project.exportPrism",
            summary: "exported .prism data archive",
            format_id: DESC_PRISM.id,
            path: parsed.path.as_deref(),
            return_bytes: parsed.return_bytes,
            bytes: &report.bytes,
            preflight: &report.preflight,
            warnings: &report.warnings,
            warning_lines,
            data_only_notice: ARCHIVE_EXPORT_DATA_ONLY_NOTICE,
            structure_notice: ARCHIVE_EXPORT_STRUCTURE_NOTICE,
        },
    )
}

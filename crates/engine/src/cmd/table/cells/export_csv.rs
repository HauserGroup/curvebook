//! CSV export command (`table.exportCsv`).

use curvebook_format::{
    CsvOptions, ExcludedExportMode, count_excluded_cells, export_datasheet_to_csv_with_neutralization,
    try_export_result_sheet_tidy_csv_with_warnings_and_neutralization,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::super::schema::{parse_delimiter_char, parse_explicit_decimal_opt};
use crate::cmd::Ctx;
use crate::cmd::helpers::{check_mcp_inline_return_budget, parse_sheet_id};
use crate::{CommandOutcome, EngineError, ErrorCode};

/// Schema-typed representation of how excluded cells are serialized in delimited CSV/TSV exports (`EW-A04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CsvExcludedMode {
    /// Emit numeric values with trailing `*` and text values with `[excluded]:...` (default, backwards-compatible).
    #[default]
    Marked,
    /// Emit excluded cells as empty delimited fields.
    Blank,
    /// Emit excluded cells as raw full-precision underlying numbers or text without exclusion markers.
    #[serde(alias = "plain")]
    PlainValue,
}

impl From<CsvExcludedMode> for ExcludedExportMode {
    fn from(value: CsvExcludedMode) -> Self {
        match value {
            CsvExcludedMode::Marked => Self::Marked,
            CsvExcludedMode::Blank => Self::Blank,
            CsvExcludedMode::PlainValue => Self::PlainValue,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportCsvParams {
    /// Data or Result sheet identifier to export.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional output file path.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Delimiter character (`,`, `\\t`/`tab`, `;`, or 1 char).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Explicit decimal separator (`.`, `,`, `dot`, `comma`, or `period`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Prefix formula-like text (`=`, `+`, `-`, `@`, `\t`, `\r`) with `'` for spreadsheet safety (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neutralize_formulas: Option<bool>,
    /// How excluded cells are emitted: `marked` (default), `blank`, or `plain_value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded_mode: Option<CsvExcludedMode>,
    /// Include column header titles row (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_column_titles: Option<bool>,
    /// Whether to return the exported CSV text inline in the result payload (defaults to `true` when `path` is omitted, `false` when `path` is provided).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
}

pub(crate) fn exec_export_csv(ctx: &mut Ctx<'_>, p: ExportCsvParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&p.sheet_id)?;
    let mut csv_opts = CsvOptions::csv();
    if let Some(delim) = p.delimiter.as_deref() {
        csv_opts.delimiter = parse_delimiter_char(delim)?;
    }
    if let Some(dec) = parse_explicit_decimal_opt(p.decimal_separator.as_deref())? {
        csv_opts.decimal_separator = dec;
    }
    if let Some(mode) = p.excluded_mode {
        csv_opts.excluded_mode = mode.into();
    }
    if let Some(include_titles) = p.include_column_titles {
        csv_opts.include_column_titles = include_titles;
    }
    let neutralize_formulas = p.neutralize_formulas.unwrap_or(true);
    let return_bytes = p.return_bytes.unwrap_or(p.path.is_none());

    let doc = ctx.session.document();
    let (csv_text, warnings, excluded_cells_count) = if let Some(ds) = doc.data_sheet(&id) {
        let excluded_count = count_excluded_cells(ds);
        let mut warns = Vec::new();
        if excluded_count > 0 && csv_opts.excluded_mode.omits_exclusion_flags() {
            warns.push(format!(
                "excluded_flags_dropped: {excluded_count} excluded cell(s) exported with excluded_mode `{}`; exclusion flags are not embedded in the output",
                csv_opts.excluded_mode.as_str()
            ));
        }
        (export_datasheet_to_csv_with_neutralization(ds, &csv_opts, neutralize_formulas)?, warns, excluded_count)
    } else if let Some(res) = doc.result_sheet(&id) {
        if p.excluded_mode.is_some() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "`excluded_mode` applies only to data sheets, not result sheets",
            )
            .with_details(json!({ "pointer": "/excluded_mode", "sheet_id": id.as_str() })));
        }
        if p.include_column_titles == Some(false) {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "`include_column_titles: false` is not supported when exporting a result sheet to tidy CSV",
            )
            .with_details(json!({ "pointer": "/include_column_titles", "sheet_id": id.as_str() })));
        }
        let (text, mut warns) = try_export_result_sheet_tidy_csv_with_warnings_and_neutralization(res, &csv_opts, neutralize_formulas)?;
        if let Some(w) = crate::services::pending_result_sheet_warning(res) {
            warns.push(format!("{}: {}", w.code, w.message));
        }
        (text, warns, 0_usize)
    } else {
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("data or result sheet `{id}` not found"))
            .with_remediation("Provide an existing data or result sheet ID."));
    };

    check_mcp_inline_return_budget(ctx.caller, return_bytes, "table.exportCsv", csv_text.len())?;

    if let Some(path) = p.path.as_deref() {
        let _ = ctx.session.write_guarded_export(path, csv_text.as_bytes(), "csv")?;
    }
    let mut payload = json!({
        "sheet_id": id.as_str(),
        "path": p.path,
        "byte_len": csv_text.len(),
        "excluded_mode": csv_opts.excluded_mode.as_str(),
        "excluded_cells_count": excluded_cells_count,
        "include_column_titles": csv_opts.include_column_titles,
    });
    if return_bytes && let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("csv"), json!(csv_text));
    }
    let mut outcome = CommandOutcome::read_only("table.exportCsv", "exported CSV", payload);
    outcome.warnings = warnings;
    Ok(outcome)
}

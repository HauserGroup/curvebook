//! `table.importTidyLong` command handler and tidy-long pivot helpers.

use curvebook_doc::validate_title;
use curvebook_format::{CsvOptions, MAX_CSV_FILE_BYTES, parse_delimited_records};
use curvebook_transform::{TargetArchetypeKind, TidyColumnMapping, pivot_tidy_long_to_datasheet_with_warnings};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandOutcome, EngineError, ErrorCode, ExternalPathPolicy};

use super::super::{parse_target_archetype_kind, resolve_decimal_char, resolve_delimiter};
use crate::cmd::Ctx;

use super::{assign_and_add_imported_sheet, check_inline_payload_len};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TidyColRef {
    Index(usize),
    Name(#[schemars(length(min = 1))] String),
}

impl TidyColRef {
    pub(super) fn resolve(&self, headers: &[String], key_label: &str) -> Result<usize, EngineError> {
        match self {
            Self::Index(idx) => Ok(*idx),
            Self::Name(name) => {
                if let Some(pos) = headers.iter().position(|h| h == name) {
                    return Ok(pos);
                }
                let needle = name.trim().to_lowercase();
                headers
                    .iter()
                    .position(|h| h.trim().to_lowercase() == needle)
                    .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("column header `{name}` for `{key_label}` not found")))
            }
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TidyMappingInput {
    /// Zero-based header index or header name for X values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_col: Option<TidyColRef>,
    /// Zero-based header index or header name for group/series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_col: Option<TidyColRef>,
    /// Zero-based header index or header name for replicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicate_col: Option<TidyColRef>,
    /// Zero-based header index or header name for Y value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_col: Option<TidyColRef>,
    /// Zero-based header index or header name for exclusion flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded_col: Option<TidyColRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportTidyLongParams {
    /// Optional target sheet ID.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Imported sheet title (default `Tidy Import`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Target archetype (Grouped, Column, XY, MultipleVariables).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<String>,
    /// Column header names when using `rows`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<String>>,
    /// 2D tidy record rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Inline delimited tidy table text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv: Option<String>,
    /// Filesystem path to delimited tidy file.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_sep: Option<String>,
    /// Infer European decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Column role mapping object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapping: Option<TidyMappingInput>,
    #[serde(flatten)]
    pub flat_mapping: TidyMappingInput,
}

pub(super) fn json_scalar_to_string(val: &Value, decimal_sep: char) -> Result<String, EngineError> {
    if let Some(s) = val.as_str() {
        return Ok(s.to_owned());
    }
    if val.is_number() {
        let formatted = val.to_string();
        return Ok(if decimal_sep == ',' { formatted.replace('.', ",") } else { formatted });
    }
    if let Some(b) = val.as_bool() {
        return Ok(b.to_string());
    }
    if val.is_null() {
        return Ok(String::new());
    }
    Err(EngineError::with_code(ErrorCode::BadInput, "tidy table cell values must be JSON scalars"))
}

pub(super) fn parse_explicit_tidy_decimal(raw: Option<&str>) -> Result<Option<char>, EngineError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    match s.trim().to_ascii_lowercase().as_str() {
        "." | "dot" | "period" => Ok(Some('.')),
        "," | "comma" => Ok(Some(',')),
        "auto" => Ok(None),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported decimal separator `{s}` (expected `.` or `,`)"))),
    }
}

pub(super) struct TidyInputData {
    pub(super) headers: Vec<String>,
    pub(super) rows: Vec<Vec<String>>,
    pub(super) decimal_sep: char,
}

pub(super) fn extract_tidy_data(p: &ImportTidyLongParams, policy: &ExternalPathPolicy) -> Result<TidyInputData, EngineError> {
    let source_count = usize::from(p.rows.is_some()) + usize::from(p.csv.is_some()) + usize::from(p.path.is_some());
    if source_count > 1 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importTidyLong accepts only one of `rows`, `csv`, or `path`"));
    }
    let explicit_dec = parse_explicit_tidy_decimal(p.decimal_sep.as_deref())?;
    if let Some(rows_arr) = &p.rows {
        if p.delimiter.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/delimiter", "`delimiter` applies only to `csv` or `path`, not `rows`"));
        }
        if p.normalize_decimal.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/normalize_decimal", "`normalize_decimal` applies only to `csv` or `path`, not `rows`"));
        }
        if p.decimal_sep.as_deref().is_some_and(|s| s.trim().eq_ignore_ascii_case("auto")) {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/decimal_sep",
                "`decimal_sep: \"auto\"` is not supported with 2D `rows`; pass `.` or `,`, or omit it",
            ));
        }
        let decimal_sep = explicit_dec.unwrap_or('.');
        let mut rows = Vec::with_capacity(rows_arr.len());
        for row_val in rows_arr {
            let parsed_row: Vec<String> = row_val.iter().map(|val| json_scalar_to_string(val, decimal_sep)).collect::<Result<_, _>>()?;
            rows.push(parsed_row);
        }
        let headers = if let Some(h) = &p.headers {
            h.clone()
        } else if let Some(first_row) = rows.first() {
            (0..first_row.len()).map(|i| format!("col_{i}")).collect()
        } else {
            return Err(EngineError::with_code(ErrorCode::BadInput, "table.importTidyLong requires `headers` when `rows` is empty"));
        };
        return Ok(TidyInputData { headers, rows, decimal_sep });
    }
    if p.headers.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/headers", "`headers` applies only with `rows`, not `csv` or `path`"));
    }

    let text = if let Some(inline) = &p.csv {
        check_inline_payload_len(inline.len(), MAX_CSV_FILE_BYTES, "CSV")?;
        inline.clone()
    } else if let Some(path) = &p.path {
        policy.read_delimited_text_file(path, "tidy file", MAX_CSV_FILE_BYTES)?
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importTidyLong requires `rows` or `csv`")
            .with_remediation("Supply `rows`, inline `csv` text, or a file `path`."));
    };

    let delimiter = resolve_delimiter(p.delimiter.as_deref(), p.decimal_sep.as_deref(), &text)?;
    let decimal_sep = match explicit_dec {
        Some(c) => c,
        None => resolve_decimal_char(p.decimal_sep.as_deref(), p.normalize_decimal.unwrap_or(false), &text, delimiter)?,
    };
    let opts = CsvOptions {
        delimiter,
        quote_char: '"',
        decimal_separator: decimal_sep,
        thousands_separator: None,
        header_rows: 1,
        has_row_titles: false,
        parse_asterisk_exclusions: false,
        missing_sentinels: Vec::new(),
        excluded_sentinels: Vec::new(),
        ..CsvOptions::csv()
    };
    let mut records = parse_delimited_records(&text, &opts)?;
    if records.len() < 2 {
        return Err(EngineError::with_code(ErrorCode::InsufficientData, "tidy CSV input must contain a header row and at least one data row"));
    }
    let Some(headers) = records.try_remove(0) else {
        return Err(EngineError::with_code(ErrorCode::InsufficientData, "tidy CSV input must contain a header row and at least one data row"));
    };
    Ok(TidyInputData { headers, rows: records, decimal_sep })
}

pub(super) fn resolve_tidy_mapping(p: &ImportTidyLongParams, headers: &[String]) -> Result<TidyColumnMapping, EngineError> {
    let has_flat = p.flat_mapping.x_col.is_some()
        || p.flat_mapping.group_col.is_some()
        || p.flat_mapping.replicate_col.is_some()
        || p.flat_mapping.value_col.is_some()
        || p.flat_mapping.excluded_col.is_some();
    if p.mapping.is_some() && has_flat {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "table.importTidyLong cannot combine nested `mapping` with top-level column mapping fields",
        )
        .with_remediation("Supply either `mapping: { ... }` or top-level column mapping fields, not both."));
    }
    let m = p.mapping.as_ref().unwrap_or(&p.flat_mapping);
    let group_col = m
        .group_col
        .as_ref()
        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "missing required tidy column `group_col`"))?
        .resolve(headers, "group_col")?;
    let value_col = m
        .value_col
        .as_ref()
        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "missing required tidy column `value_col`"))?
        .resolve(headers, "value_col")?;
    Ok(TidyColumnMapping {
        x_col: m.x_col.as_ref().map(|c| c.resolve(headers, "x_col")).transpose()?,
        group_col,
        replicate_col: m.replicate_col.as_ref().map(|c| c.resolve(headers, "replicate_col")).transpose()?,
        value_col,
        excluded_col: m.excluded_col.as_ref().map(|c| c.resolve(headers, "excluded_col")).transpose()?,
    })
}

pub(crate) fn exec_import_tidy_long(ctx: &mut Ctx<'_>, p: ImportTidyLongParams) -> Result<CommandOutcome, EngineError> {
    let title = p.title.as_deref().unwrap_or("Tidy Import");
    validate_title(title)?;
    let target_kind = match p.target_kind.as_deref() {
        Some(raw_kind) => parse_target_archetype_kind(raw_kind)?,
        None => TargetArchetypeKind::Grouped,
    };
    let tidy = extract_tidy_data(&p, &ctx.session.path_policy)?;
    let mapping = resolve_tidy_mapping(&p, &tidy.headers)?;

    let (imported, warnings) = pivot_tidy_long_to_datasheet_with_warnings(title, &tidy.headers, &tidy.rows, &mapping, target_kind, tidy.decimal_sep)?;
    let doc = &mut ctx.session.doc;
    let (sheet_id, sheet_title, sheet_rows, sheet_cols) = assign_and_add_imported_sheet(doc, imported, p.sheet_id.as_deref())?;

    let mut outcome = CommandOutcome::mutated(
        "table.importTidyLong",
        format!("imported tidy long table into `{}`", sheet_id.as_str()),
        json!({
            "sheet_id": sheet_id.as_str(),
            "title": sheet_title,
            "target_kind": target_kind,
            "rows": sheet_rows,
            "cols": sheet_cols,
            "mapping": mapping,
        }),
    );
    if !warnings.is_empty() {
        outcome = outcome.with_warnings(warnings);
    }
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// 26–28. table.randomizeGroups, table.randomSampleRows, table.simulateDistributions
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use curvebook_doc::{CellValue, SheetId, TableArchetype};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f34_import_tidy_long_json_numbers_respect_comma_decimal_separator() {
        let mut session = Session::new();
        session
            .execute(
                "table.importTidyLong",
                json!({
                    "sheet_id": "tidy-eu",
                    "target_kind": "Column",
                    "decimal_sep": ",",
                    "headers": ["Group", "Value"],
                    "rows": [
                        ["Ctrl", 1.5],
                        ["Ctrl", 1.234],
                        ["Ctrl", -2.5e-4],
                        ["Ctrl", 1e-5],
                        ["Ctrl", "3,75"]
                    ],
                    "group_col": "Group",
                    "value_col": "Value"
                }),
            )
            .unwrap();

        let ds = session.document().data_sheet(&SheetId::new("tidy-eu")).unwrap();
        let TableArchetype::Column(col) = &ds.archetype else { panic!("expected Column archetype") };
        let vals: Vec<&CellValue> = col.data_sets[0].cells.iter().map(|r| &r[0].value).collect();
        assert_eq!(vals[0], &CellValue::Number(1.5), "JSON 1.5 with decimal_sep=',' must remain 1.5");
        assert_eq!(vals[1], &CellValue::Number(1.234), "JSON 1.234 with decimal_sep=',' must not become 1234.0");
        assert_eq!(vals[2], &CellValue::Number(-2.5e-4), "JSON -2.5e-4 with decimal_sep=','");
        assert_eq!(vals[3], &CellValue::Number(1e-5), "JSON 1e-5 with decimal_sep=','");
        assert_eq!(vals[4], &CellValue::Number(3.75), "locale string '3,75' with decimal_sep=','");

        // In MultipleVariables, `replicate_col` strictly requires `decimal_sep` (F29 `parse_replicate_number`).
        // JSON number 1.5 must format as "1,5" under decimal_sep="," instead of becoming Text("1.5").
        let mut s_mv = Session::new();
        s_mv.execute(
            "table.importTidyLong",
            json!({
                "sheet_id": "tidy-mv-eu",
                "target_kind": "MultipleVariables",
                "decimal_sep": ",",
                "headers": ["Group", "Rep", "Value"],
                "rows": [
                    ["Ctrl", 1.5, 1.5],
                    ["Ctrl", 2.5, 1.234],
                    ["Ctrl", "1.5", -2.5e-4]
                ],
                "group_col": "Group",
                "replicate_col": "Rep",
                "value_col": "Value"
            }),
        )
        .unwrap();
        let ds_mv = s_mv.document().data_sheet(&SheetId::new("tidy-mv-eu")).unwrap();
        let TableArchetype::MultipleVariables(mv) = &ds_mv.archetype else { panic!("expected MultipleVariables archetype") };
        let rep_var = mv.variables.iter().find(|v| v.title == "Rep").expect("Rep variable");
        assert_eq!(rep_var.cells[0].value, CellValue::Number(1.5), "JSON replicate 1.5 with decimal_sep=','");
        assert_eq!(rep_var.cells[1].value, CellValue::Number(2.5), "JSON replicate 2.5 with decimal_sep=','");
        assert_eq!(rep_var.cells[2].value, CellValue::Text(String::from("1.5")), "string replicate '1.5' stays verbatim under decimal_sep=','");
    }

    #[test]
    fn f34_import_tidy_long_json_numbers_default_dot_decimal() {
        let mut session = Session::new();
        session
            .execute(
                "table.importTidyLong",
                json!({
                    "sheet_id": "tidy-us",
                    "target_kind": "Column",
                    "headers": ["Group", "Value"],
                    "rows": [["Ctrl", 1.5], ["Ctrl", 1.234], ["Ctrl", -2.5e-4]],
                    "group_col": "Group",
                    "value_col": "Value"
                }),
            )
            .unwrap();

        let ds = session.document().data_sheet(&SheetId::new("tidy-us")).unwrap();
        let TableArchetype::Column(col) = &ds.archetype else { panic!("expected Column archetype") };
        assert_eq!(col.data_sets[0].cells[0][0].value, CellValue::Number(1.5));
        assert_eq!(col.data_sets[0].cells[1][0].value, CellValue::Number(1.234));
        assert_eq!(col.data_sets[0].cells[2][0].value, CellValue::Number(-2.5e-4));
    }
}

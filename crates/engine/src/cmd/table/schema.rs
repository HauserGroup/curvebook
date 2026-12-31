//! Shared parameter schemas, cell/delimiter parsers, cell-budget validators, and linked-region guards.

use std::collections::HashSet;

use curvebook_doc::{
    BaselineOperation, Cell, CellCoord, CellParseMode, ColumnEqualsFilter, DataSheet, ImportFilterSpec, LinkedDataRegion, PlacementMode,
    ProjectDocument, SheetCellRange, SheetId, parse_import_number, validate_project_cells,
};
use curvebook_format::CsvOptions;
use curvebook_transform::TargetArchetypeKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cmd::params::deserialize_strict;
use crate::{EngineError, ErrorCode};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[allow(dead_code)]
pub(super) struct FlatCoordInput {
    /// Zero-based row index.
    row: Option<usize>,
    /// Zero-based dataset/column index.
    col: Option<usize>,
    /// Zero-based replicate subcolumn index (default 0).
    subcol: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CoordInput {
    /// Nested coordinate object `{ row, col, subcol? }`.
    #[schemars(with = "Option<FlatCoordInput>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord: Option<Box<CoordInput>>,
    /// Zero-based row index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Zero-based dataset/column index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Zero-based replicate subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
}

impl CoordInput {
    pub(super) fn resolve(&self) -> Result<CellCoord, EngineError> {
        if let Some(inner) = &self.coord {
            if self.row.is_some() || self.col.is_some() || self.subcol.is_some() {
                return Err(crate::cmd::helpers::bad_input_ptr("/coord", "`coord` cannot be combined with top-level `row`, `col`, or `subcol`"));
            }
            return inner.resolve();
        }
        let row = self.row.ok_or_else(|| {
            EngineError::with_code(ErrorCode::BadInput, "missing required coordinate `row`")
                .with_remediation("Provide `{ row, col, subcol? }` or `coord`.")
        })?;
        let col = self.col.ok_or_else(|| {
            EngineError::with_code(ErrorCode::BadInput, "missing required coordinate `col`")
                .with_remediation("Provide `{ row, col, subcol? }` or `coord`.")
        })?;
        Ok(CellCoord::new(row, col, self.subcol.unwrap_or(0)))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FlexibleCoordInput {
    /// Anchor row index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Anchor column index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Anchor subcolumn index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
}

impl FlexibleCoordInput {
    pub(super) fn resolve(&self) -> CellCoord {
        CellCoord::new(self.row.unwrap_or(0), self.col.unwrap_or(0), self.subcol.unwrap_or(0))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CellRangeInput {
    /// Range start coordinate `{ row, col, subcol? }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<CoordInput>,
    /// Range end coordinate `{ row, col, subcol? }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<CoordInput>,
}

impl CellRangeInput {
    pub(super) fn resolve(&self) -> Result<SheetCellRange, EngineError> {
        let start_in = self.start.as_ref().ok_or_else(|| {
            EngineError::with_code(ErrorCode::BadInput, "range requires `start`").with_remediation("Specify `{ start: { row, col }, end? }`.")
        })?;
        let end_in = self.end.as_ref().unwrap_or(start_in);
        let a = start_in.resolve()?;
        let b = end_in.resolve()?;
        Ok(SheetCellRange::new(
            CellCoord::new(a.row.min(b.row), a.col.min(b.col), a.subcol.min(b.subcol)),
            CellCoord::new(a.row.max(b.row), a.col.max(b.col), a.subcol.max(b.subcol)),
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ColRef {
    Index(usize),
    Title(#[schemars(length(min = 1))] String),
}

pub(super) struct CellValueSchema;

impl JsonSchema for CellValueSchema {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("CellValue")
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "Cell scalar value: finite number, text/numeric string, boolean, cell object, or null to clear",
            "anyOf": [
                { "type": "number", "description": "Finite numeric cell value" },
                { "type": "string", "description": "String or numeric token (trailing `*` sets excluded when enabled)" },
                { "type": "boolean", "description": "Boolean text cell" },
                {
                    "type": "object",
                    "properties": {
                        "value": { "description": "Cell scalar value: finite number, text/numeric string, boolean, or null" },
                        "excluded": { "type": ["boolean", "null"], "description": "Optional explicit exclusion flag" },
                        "decimal_separator": { "type": ["string", "null"], "description": "Explicit decimal separator (`.`, `,`, `dot`, `comma`, or `period`)" },
                        "parse_asterisk_exclusion": { "type": ["boolean", "null"], "description": "Interpret trailing `*` in string tokens as excluded (default true)" }
                    },
                    "additionalProperties": false
                },
                { "type": "null" }
            ]
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CellPayloadFields {
    /// Cell scalar value: finite number, text/numeric string, boolean, cell object, or null to clear.
    #[serde(default)]
    #[schemars(with = "CellValueSchema")]
    pub value: Value,
    /// Explicit decimal separator (`.`, `,`, `dot`, `comma`, or `period`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Interpret trailing `*` in string tokens as excluded (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_asterisk_exclusion: Option<bool>,
    /// Optional explicit exclusion flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<bool>,
}

impl CellPayloadFields {
    pub(super) fn into_cell(self) -> Result<Cell, EngineError> {
        self.into_cell_with_mode(CellParseMode::Numeric)
    }

    pub(super) fn into_cell_with_mode(self, mode: CellParseMode) -> Result<Cell, EngineError> {
        let explicit_dec = parse_explicit_decimal_opt(self.decimal_separator.as_deref())?;
        let dec = explicit_dec.unwrap_or('.');
        let parse_asterisk = self.parse_asterisk_exclusion.unwrap_or(true);
        if self.value.is_object() {
            let nested: CellPayloadFields = deserialize_strict(&self.value, "/value")?;
            let nested_dec = parse_explicit_decimal_opt(nested.decimal_separator.as_deref())?;
            if let (Some(a), Some(b)) = (explicit_dec, nested_dec)
                && a != b
            {
                return Err(crate::cmd::helpers::bad_input_ptr("/decimal_separator", "conflicting outer and nested `decimal_separator`"));
            }
            if let (Some(a), Some(b)) = (self.parse_asterisk_exclusion, nested.parse_asterisk_exclusion)
                && a != b
            {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/parse_asterisk_exclusion",
                    "conflicting outer and nested `parse_asterisk_exclusion`",
                ));
            }
            if let (Some(a), Some(b)) = (self.excluded, nested.excluded)
                && a != b
            {
                return Err(crate::cmd::helpers::bad_input_ptr("/excluded", "conflicting outer and nested `excluded`"));
            }
            let eff_dec = nested_dec.or(explicit_dec).unwrap_or('.');
            let eff_asterisk = nested.parse_asterisk_exclusion.or(self.parse_asterisk_exclusion).unwrap_or(true);
            let mut cell = parse_cell_value_with_mode(&nested.value, eff_dec, eff_asterisk, mode)?;
            if let Some(ex) = nested.excluded.or(self.excluded) {
                cell.excluded = ex;
            }
            return Ok(cell);
        }
        let mut cell = parse_cell_value_with_mode(&self.value, dec, parse_asterisk, mode)?;
        if let Some(ex) = self.excluded {
            cell.excluded = ex;
        }
        Ok(cell)
    }
}

pub(super) fn parse_cell_value_with_mode(val: &Value, dec: char, parse_asterisk: bool, mode: CellParseMode) -> Result<Cell, EngineError> {
    parse_cell_value_with_mode_and_thousands(val, dec, (dec == ',').then_some('.'), parse_asterisk, mode)
}

pub(super) fn parse_cell_value_with_mode_and_thousands(
    val: &Value,
    dec: char,
    thousands: Option<char>,
    parse_asterisk: bool,
    mode: CellParseMode,
) -> Result<Cell, EngineError> {
    let eff_thousands = thousands.filter(|&sep| sep != dec);
    match val {
        Value::Null => Ok(Cell::empty()),
        Value::Bool(b) => Ok(Cell::text(if *b { "true" } else { "false" })),
        Value::Number(n) => {
            let f = n.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                EngineError::with_code(ErrorCode::BadInput, "cell numeric value must be finite")
                    .with_remediation("Provide a finite number, string, or null.")
            })?;
            Ok(Cell::number(f))
        }
        Value::String(s) => match mode {
            CellParseMode::Numeric => Ok(Cell::parse_import_token_with_thousands(s, dec, eff_thousands, parse_asterisk)),
            CellParseMode::InferredText
                if !curvebook_doc::is_leading_zero_integer_token(s, false)
                    && let Some(num) = parse_import_number(s, dec, eff_thousands) =>
            {
                Ok(Cell::number(num))
            }
            CellParseMode::LiteralText | CellParseMode::InferredText => Ok(Cell::parse_inline_text_literal(s)),
        },
        Value::Object(_) => {
            let nested: CellPayloadFields = deserialize_strict(val, "/value")?;
            let eff_dec = parse_explicit_decimal_opt(nested.decimal_separator.as_deref())?.unwrap_or(dec);
            let eff_asterisk = nested.parse_asterisk_exclusion.unwrap_or(parse_asterisk);
            let mut cell = parse_cell_value_with_mode(&nested.value, eff_dec, eff_asterisk, mode)?;
            if let Some(ex) = nested.excluded {
                cell.excluded = ex;
            }
            Ok(cell)
        }
        Value::Array(_) => Err(EngineError::with_code(ErrorCode::BadInput, "cell value cannot be a JSON array")
            .with_remediation("Provide a scalar number, string, boolean, or null.")),
    }
}

pub(super) fn parse_cell_from_grid_value_with_mode(val: &Value, mode: CellParseMode) -> Result<Cell, EngineError> {
    parse_cell_value_with_mode(val, '.', true, mode)
}

pub(super) fn parse_explicit_decimal_opt(raw: Option<&str>) -> Result<Option<char>, EngineError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    match s.trim().to_ascii_lowercase().as_str() {
        "." | "dot" | "period" => Ok(Some('.')),
        "," | "comma" => Ok(Some(',')),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported decimal separator `{s}` (expected `.` or `,`)"))
            .with_remediation("Supply an explicit `.`/`dot`/`period` or `,`/`comma`.")),
    }
}

/// Parse an optional one-off `thousands_separator` parameter (`auto`, `none`, `,`, `.`, or ` `).
///
/// Returns `Ok(None)` for automatic inference (`None` or `"auto"`), `Ok(Some(None))` when
/// grouping is explicitly disabled (`"none"`), or `Ok(Some(Some(ch)))` for an explicit grouping
/// separator. Rejects unknown tokens and any separator equal to `decimal_separator`.
pub(super) fn parse_thousands_separator_opt(raw: Option<&str>, decimal_separator: char) -> Result<Option<Option<char>>, EngineError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let parsed = if s == " " {
        Some(Some(' '))
    } else {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => None,
            "none" | "" => Some(None),
            "," | "comma" => Some(Some(',')),
            "." | "dot" | "period" => Some(Some('.')),
            "space" => Some(Some(' ')),
            other => {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("unsupported thousands separator `{other}` (expected `auto`, `none`, `,`, `.`, or `space`)"),
                )
                .with_remediation("Use `auto`, `none`, `,`/`comma`, `.`/`period`, or ` `/`space`.")
                .with_details(json!({ "pointer": "/thousands_separator" })));
            }
        }
    };
    if let Some(Some(ch)) = parsed
        && ch == decimal_separator
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`thousands_separator` (`{ch}`) cannot match `decimal_separator` (`{decimal_separator}`)"),
        )
        .with_remediation("Choose a thousands separator different from the decimal separator, or use `none`/`auto`.")
        .with_details(json!({ "pointer": "/thousands_separator" })));
    }
    Ok(parsed)
}

pub(super) fn parse_delimiter_char(raw: &str) -> Result<char, EngineError> {
    match raw {
        "," | "comma" => Ok(','),
        "\t" | "\\t" | "tab" | "tsv" => Ok('\t'),
        ";" | "semicolon" => Ok(';'),
        _ if raw.chars().count() == 1 => raw.chars().next().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "invalid delimiter")),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported delimiter `{raw}`"))
            .with_remediation("Use `,`, `\\t`/`tab`, `;`, `auto`, or a single delimiter character.")),
    }
}

/// Resolve the column delimiter, detecting it around an explicitly requested decimal separator.
pub(super) fn resolve_delimiter(delimiter: Option<&str>, decimal: Option<&str>, sample_text: &str) -> Result<char, EngineError> {
    if let Some(raw) = delimiter
        && !raw.eq_ignore_ascii_case("auto")
    {
        return parse_delimiter_char(raw);
    }
    let decimal_comma = decimal.is_some_and(|raw| matches!(raw.trim().to_ascii_lowercase().as_str(), "," | "comma"));
    Ok(CsvOptions::detect_delimiter_for_decimal(sample_text, if decimal_comma { ',' } else { '.' }))
}

pub(super) fn resolve_decimal_char(
    decimal_opt: Option<&str>,
    normalize_decimal: bool,
    sample_text: &str,
    delimiter: char,
) -> Result<char, EngineError> {
    if let Some(raw) = decimal_opt {
        if raw.eq_ignore_ascii_case("auto") {
            return Ok(infer_decimal_char(sample_text, delimiter));
        }
        return match raw.to_ascii_lowercase().as_str() {
            "." | "dot" | "period" => Ok('.'),
            "," | "comma" => Ok(','),
            _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown decimal separator `{raw}`"))
                .with_remediation("Use `.` (`dot`), `,` (`comma`), or `auto`.")),
        };
    }
    if normalize_decimal || delimiter != ',' {
        return Ok(infer_decimal_char(sample_text, delimiter));
    }
    Ok('.')
}

pub(super) fn infer_number_separators_for_delimiter(sample_text: &str, delimiter: char) -> (char, Option<char>) {
    if delimiter == '\t' {
        let detected = CsvOptions::detect_tsv(sample_text);
        return (detected.decimal_separator, detected.thousands_separator);
    }
    if delimiter == ',' {
        let detected = CsvOptions::detect(sample_text);
        let thousands = (detected.delimiter == ',' && detected.decimal_separator == '.').then_some(detected.thousands_separator).flatten();
        return ('.', thousands);
    }
    let detected = CsvOptions::detect(sample_text);
    if detected.delimiter == delimiter {
        return (detected.decimal_separator, detected.thousands_separator);
    }
    let tokens: Vec<&str> = sample_text.lines().take(32).flat_map(|line| line.split(delimiter)).map(|tok| tok.trim().trim_matches('"')).collect();
    curvebook_doc::infer_number_separators(tokens, delimiter)
}

pub(super) fn infer_decimal_char(sample_text: &str, delimiter: char) -> char {
    infer_number_separators_for_delimiter(sample_text, delimiter).0
}

pub(super) fn parse_placement_mode(raw: &str) -> Result<PlacementMode, EngineError> {
    let norm: String = raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match norm.as_str() {
        "overwrite" => Ok(PlacementMode::Overwrite),
        "insert" | "insertrows" => Ok(PlacementMode::InsertRows),
        "append" | "appendrows" => Ok(PlacementMode::AppendRows),
        "appendcolumns" | "appendcols" => Ok(PlacementMode::AppendColumns),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown placement mode `{raw}`"))
            .with_remediation("Use `overwrite`, `insert_rows`, `append_rows`, or `append_columns`.")),
    }
}

pub(super) use crate::cmd::helpers::parse_table_kind;

pub(super) fn parse_target_archetype_kind(raw: &str) -> Result<TargetArchetypeKind, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "column" | "columnar" => Ok(TargetArchetypeKind::Column),
        "grouped" => Ok(TargetArchetypeKind::Grouped),
        "xy" => Ok(TargetArchetypeKind::Xy),
        "contingency" => Ok(TargetArchetypeKind::Contingency),
        "multiplevariables" | "multiple_variables" | "multiple-variables" | "multivariate" => Ok(TargetArchetypeKind::MultipleVariables),
        _ => Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("unsupported target_kind `{raw}` (expected Column, Grouped, XY, Contingency, or MultipleVariables)"),
        )
        .with_remediation("Choose one of Column, Grouped, XY, Contingency, or MultipleVariables.")),
    }
}

pub(super) fn parse_import_filter_val(val: Option<&Value>) -> Result<ImportFilterSpec, EngineError> {
    let Some(v) = val else {
        return Ok(ImportFilterSpec::default());
    };
    if v.is_null() {
        return Ok(ImportFilterSpec::default());
    }
    let obj: ImportFilterSchema = deserialize_strict(v, "/filter")?;
    if obj.row_window.is_some() && (obj.row_start.is_some() || obj.row_end.is_some()) {
        return Err(crate::cmd::helpers::bad_input_ptr(
            "/filter/row_window",
            "cannot combine `filter.row_window` with `filter.row_start`/`filter.row_end`",
        ));
    }
    if obj.col_window.is_some() && (obj.col_start.is_some() || obj.col_end.is_some()) {
        return Err(crate::cmd::helpers::bad_input_ptr(
            "/filter/col_window",
            "cannot combine `filter.col_window` with `filter.col_start`/`filter.col_end`",
        ));
    }
    let mut filter = ImportFilterSpec::default();
    if let Some(rw) = obj.row_window {
        filter.row_window = Some((rw[0], rw[1]));
    } else if obj.row_start.is_some() || obj.row_end.is_some() {
        filter.row_window = Some((obj.row_start.unwrap_or(0), obj.row_end.unwrap_or(usize::MAX)));
    }
    if let Some(cw) = obj.col_window {
        filter.col_window = Some((cw[0], cw[1]));
    } else if obj.col_start.is_some() || obj.col_end.is_some() {
        filter.col_window = Some((obj.col_start.unwrap_or(0), obj.col_end.unwrap_or(usize::MAX)));
    }
    if let Some(k) = obj.decimate_every_k {
        if k == 0 {
            return Err(EngineError::with_code(ErrorCode::BadInput, "`filter.decimate_every_k` must be >= 1")
                .with_details(json!({ "pointer": "/filter/decimate_every_k" })));
        }
        filter.decimate_every_k = Some(k);
    }
    filter.unstack_group_column = obj.unstack_group_column;
    filter.parse_asterisk_exclusions = obj.parse_asterisk_exclusions.unwrap_or(true);
    filter.baseline = obj.baseline;
    filter.exclude_row_predicate = obj.exclude_row_predicate;
    filter.row_match = obj.row_match.map(ColumnEqualsFilterSchema::into_doc);
    if let Some(ms) = obj.missing_sentinels {
        filter.missing_sentinels = ms;
    }
    if let Some(es) = obj.excluded_sentinels {
        filter.excluded_sentinels = es;
    }
    filter.filter_pattern = obj.filter_pattern;
    let conflicts = curvebook_doc::find_conflicting_sentinels(&filter.missing_sentinels, &filter.excluded_sentinels);
    if !conflicts.is_empty() {
        return Err(crate::cmd::helpers::bad_input_ptr(
            "/filter/excluded_sentinels",
            format!("conflicting missing and excluded sentinel token(s): {}", conflicts.join(", ")),
        ));
    }
    Ok(filter)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BaselineInput {
    /// Zero-based reference baseline column index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Baseline operation: difference, ratio, percent_change, or fractional_change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
}

pub(super) fn resolve_baseline_adjustment(baseline: Option<BaselineInput>) -> Result<Option<(usize, BaselineOperation)>, EngineError> {
    let Some(b) = baseline else {
        return Ok(None);
    };
    let op_str = b.op.as_deref().ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, "baseline adjustment requires `op`")
            .with_remediation("Set `op` to subtract/difference, divide/ratio, percent_change, or fractional_change.")
    })?;
    let norm: String = op_str.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let op = match norm.as_str() {
        "subtract" | "difference" => BaselineOperation::Difference,
        "divide" | "ratio" => BaselineOperation::Ratio,
        "percentchange" | "pctchange" => BaselineOperation::PercentChange,
        "fractionalchange" => BaselineOperation::FractionalChange,
        _ => {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown baseline operation `{op_str}`")));
        }
    };
    Ok(Some((b.col.unwrap_or(0), op)))
}

// ---------------------------------------------------------------------------
// Schema Reusable Types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColumnEqualsFilterSchema {
    /// Zero-based column index whose trimmed text value is matched.
    pub column: usize,
    /// Exact trimmed text value required to retain a row.
    pub equals: String,
    /// Remove the matched discriminator column from the output table (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_column: Option<bool>,
}

impl ColumnEqualsFilterSchema {
    pub(super) fn into_doc(self) -> ColumnEqualsFilter {
        ColumnEqualsFilter { column: self.column, equals: self.equals, drop_column: self.drop_column.unwrap_or(true) }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportFilterSchema {
    /// First zero-based source row to include.
    row_start: Option<usize>,
    /// Last zero-based source row to include.
    row_end: Option<usize>,
    /// First zero-based source column to include.
    col_start: Option<usize>,
    /// Last zero-based source column to include.
    col_end: Option<usize>,
    /// Inclusive zero-based [start_row, end_row] slice.
    row_window: Option<[usize; 2]>,
    /// Inclusive zero-based [start_col, end_col] slice.
    col_window: Option<[usize; 2]>,
    /// Keep every k-th source row (>= 1).
    #[schemars(range(min = 1))]
    decimate_every_k: Option<usize>,
    /// Optional grouping column index for unstacking.
    unstack_group_column: Option<usize>,
    /// Interpret `*` suffix tokens as excluded cells.
    parse_asterisk_exclusions: Option<bool>,
    /// Optional ImportFilterSpec baseline tuple `[col, operation]`.
    #[schemars(with = "Option<Value>")]
    baseline: Option<(usize, BaselineOperation)>,
    /// Optional row-level exclusion predicate formula.
    exclude_row_predicate: Option<String>,
    /// Optional exact trimmed text-equality row filter targeting one zero-based column.
    row_match: Option<ColumnEqualsFilterSchema>,
    /// Optional custom missing-value sentinel tokens (e.g. `["ND", "NA"]`).
    missing_sentinels: Option<Vec<String>>,
    /// Optional custom excluded-value sentinel tokens (e.g. `["BAD", "QC_FAIL"]`).
    excluded_sentinels: Option<Vec<String>>,
    /// Optional case-insensitive substring pattern marking matching cells excluded.
    filter_pattern: Option<String>,
}

pub(crate) fn validate_project_cell_budget(doc: &ProjectDocument) -> Result<(), EngineError> {
    let total = doc.total_allocated_cells()?;
    validate_project_cells(total, 0)?;
    Ok(())
}

pub(crate) fn validate_project_cell_budget_after_change(
    doc: &ProjectDocument,
    replaced_sheet_id: Option<&SheetId>,
    replacement_or_added_cells: usize,
) -> Result<(), EngineError> {
    let mut existing = doc.total_allocated_cells()?;
    if let Some(target_id) = replaced_sheet_id
        && let Some(existing_ds) = doc.data_sheet(target_id)
    {
        existing = existing.saturating_sub(existing_ds.archetype.allocated_cell_slots());
    }
    validate_project_cells(existing, replacement_or_added_cells)?;
    Ok(())
}

pub(super) struct NormalizedRangeBounds {
    pub(super) min_row: usize,
    pub(super) max_row: usize,
    pub(super) min_cs: (usize, usize),
    pub(super) max_cs: (usize, usize),
}

pub(super) fn normalize_range_bounds(range: curvebook_doc::SheetCellRange) -> NormalizedRangeBounds {
    let min_row = range.start.row.min(range.end.row);
    let max_row = range.start.row.max(range.end.row);
    let a = (range.start.col, range.start.subcol);
    let b = (range.end.col, range.end.subcol);
    NormalizedRangeBounds { min_row, max_row, min_cs: a.min(b), max_cs: a.max(b) }
}

pub(super) fn coord_in_sheet_range(range: curvebook_doc::SheetCellRange, coord: CellCoord) -> bool {
    let bounds = normalize_range_bounds(range);
    let cs = (coord.col, coord.subcol);
    coord.row >= bounds.min_row && coord.row <= bounds.max_row && cs >= bounds.min_cs && cs <= bounds.max_cs
}

pub(super) fn ranges_overlap(a: curvebook_doc::SheetCellRange, b: curvebook_doc::SheetCellRange) -> bool {
    let ab = normalize_range_bounds(a);
    let bb = normalize_range_bounds(b);
    ab.min_row <= bb.max_row && bb.min_row <= ab.max_row && ab.min_cs <= bb.max_cs && bb.min_cs <= ab.max_cs
}

pub(super) fn linked_region_conflict_error(
    sheet_id: &SheetId,
    region: &curvebook_doc::LinkedDataRegion,
    action: &str,
    coord: Option<CellCoord>,
) -> EngineError {
    let detail = match coord {
        Some(c) => json!({
            "sheet_id": sheet_id.as_str(),
            "region_id": region.id,
            "row": c.row,
            "col": c.col,
            "subcol": c.subcol,
        }),
        None => json!({
            "sheet_id": sheet_id.as_str(),
            "region_id": region.id,
        }),
    };
    EngineError::with_code(
        ErrorCode::Conflict,
        format!("cannot {action} cells inside live linked region `{}` on `{sheet_id}`", region.id),
    )
    .with_remediation("Detach the link first (`table.clearCells` with `unlink: true` or re-import with `link: false`) before editing cells inside the linked region.")
    .with_details(detail)
}

pub(super) fn ensure_coord_outside_linked_regions_except(
    ds: &DataSheet,
    coord: CellCoord,
    action: &str,
    skip_region_id: Option<&str>,
) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if skip_region_id == Some(region.id.as_str()) {
            continue;
        }
        if region.owns_coord(coord) {
            return Err(linked_region_conflict_error(&ds.id, region, action, Some(coord)));
        }
    }
    Ok(())
}

pub(super) fn ensure_coord_outside_linked_regions(ds: &DataSheet, coord: CellCoord, action: &str) -> Result<(), EngineError> {
    ensure_coord_outside_linked_regions_except(ds, coord, action, None)
}

pub(super) fn ensure_coords_outside_linked_regions_except(
    ds: &DataSheet,
    coords: impl IntoIterator<Item = CellCoord>,
    action: &str,
    skip_region_id: Option<&str>,
) -> Result<(), EngineError> {
    let active_regions: Vec<(&LinkedDataRegion, Option<HashSet<CellCoord>>)> = ds
        .linked_regions
        .iter()
        .filter(|region| !region.is_empty_footprint() && skip_region_id != Some(region.id.as_str()))
        .map(|region| (region, region.owned_cells_set()))
        .collect();
    if active_regions.is_empty() {
        return Ok(());
    }
    for coord in coords {
        for (region, owned_set) in &active_regions {
            if region.owns_coord_with_set(coord, owned_set.as_ref()) {
                return Err(linked_region_conflict_error(&ds.id, region, action, Some(coord)));
            }
        }
    }
    Ok(())
}

pub(super) fn ensure_coords_outside_linked_regions(
    ds: &DataSheet,
    coords: impl IntoIterator<Item = CellCoord>,
    action: &str,
) -> Result<(), EngineError> {
    ensure_coords_outside_linked_regions_except(ds, coords, action, None)
}

pub(crate) fn ensure_insert_rows_does_not_split_linked_regions(ds: &DataSheet, anchor_row: usize) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let bounds = normalize_range_bounds(region.target_range);
        if bounds.min_row < anchor_row && anchor_row <= bounds.max_row {
            return Err(linked_region_conflict_error(&ds.id, region, "insert rows across", None));
        }
    }
    Ok(())
}

pub(super) fn ensure_range_outside_linked_regions_except(
    ds: &DataSheet,
    range: curvebook_doc::SheetCellRange,
    action: &str,
    skip_region_id: Option<&str>,
) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() || skip_region_id == Some(region.id.as_str()) {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|&coord| coord_in_sheet_range(range, coord)),
            None => ranges_overlap(region.target_range, range),
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, action, None));
        }
    }
    Ok(())
}

pub(super) fn ensure_range_outside_linked_regions(ds: &DataSheet, range: curvebook_doc::SheetCellRange, action: &str) -> Result<(), EngineError> {
    ensure_range_outside_linked_regions_except(ds, range, action, None)
}

pub(super) fn ensure_cell_box_outside_linked_regions_except(
    ds: &DataSheet,
    range: curvebook_doc::SheetCellRange,
    action: &str,
    skip_region_id: Option<&str>,
) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() || skip_region_id == Some(region.id.as_str()) {
            continue;
        }
        if region.overlaps_cell_box(range) {
            return Err(linked_region_conflict_error(&ds.id, region, action, None));
        }
    }
    Ok(())
}

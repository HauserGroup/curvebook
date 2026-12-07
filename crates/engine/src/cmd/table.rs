//! Data-table cell, title, exclusion, paste/link, CSV/project import, and archetype commands (Wave 9B).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    AnalysisKind, BaselineOperation, Cell, CellCoord, CellExclusionNote, CellValue, ColumnEqualsFilter, DataSetColumn, DataSheet, DocError,
    ExtractColumnRef, GraphKind, GraphSpec, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InternalLinkKind, LevelOrderKind, LevelOrderSpec,
    LinkSource, MAX_PROJECT_CELLS, MAX_SHEET_CELLS, MultipleVariablesTable, NestedGroupColumn, NestedTable, PlacementMode, ProjectDocument,
    ResultSheet, SheetCellRange, SheetId, SubcolumnMode, SurvivalAnalysisSpec, TableArchetype, TableKind, TransformAnalysisSpec, VariableColumn,
    VariableRole, VariableSource, XColumnMode, default_column_label, validate_project_cells, validate_rows, validate_title,
};
use curvebook_format::{CsvOptions, export_datasheet_to_csv_with_neutralization, try_export_result_sheet_tidy_csv_with_warnings_and_neutralization};
use curvebook_transform::formula::{DependencyTarget, extract_dependencies, parse_formula};
use curvebook_transform::{
    ImportPipelineOptions, ImportPipelineReport, ImportSourcePayload, TargetArchetypeKind, apply_import_link_pipeline,
    evaluate_data_sheet_calculated_variables, unlink_calculated_variable, validate_no_formula_cycle,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::helpers::{
    bad_input, bad_input_ptr, column_subcolumn_count, ensure_sheet_not_frozen, parse_sheet_id, prune_shortened_series_overrides,
    remap_point_overrides_on_permute_rows, require_data_sheet, require_unfrozen_data_sheet_mut, shift_point_overrides_on_insert_rows,
    snapshot_active_series_lengths, x_subcolumn_count,
};
use super::params::deserialize_strict;
use super::project::{RecalcSummary, recalculate_dirty_with_links_and_warnings};
use super::{CommandSpec, Ctx};
use crate::{CommandOutcome, EngineError, ErrorCode};

pub mod convert;
pub mod import;
pub mod simulate;
pub mod subcolumn_mode;

pub use convert::ConvertArchetypeParams;
pub use import::{
    ImportCsvParams, ImportPlateMapParams, ImportPrismParams, ImportPzfxParams, ImportTidyLongParams, ImportXlsxParams, PasteLinkParams,
    PlateGeometryInput, PlateSourceInput, PlateValuesInput, TidyMappingInput,
};
pub use simulate::{
    GroupSpecInput, RandomSampleRowsParams, RandomizeGroupsParams, SimParametersInput, SimulateDistributionsParams, SimulateXyParams,
};
pub use subcolumn_mode::SetSubcolumnModeParams;

/// Registered command specifications for the `table` group.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::TABLE_SPECS
}

// ---------------------------------------------------------------------------
// Initial Link Payload Loading & Title Propagation Helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[allow(dead_code)]
struct FlatCoordInput {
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
    fn resolve(&self) -> Result<CellCoord, EngineError> {
        if let Some(inner) = &self.coord {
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
    fn resolve(&self) -> CellCoord {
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
    fn resolve(&self) -> Result<SheetCellRange, EngineError> {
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

struct CellValueSchema;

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
    fn into_cell(self) -> Result<Cell, EngineError> {
        let dec = parse_explicit_decimal_opt(self.decimal_separator.as_deref())?.unwrap_or('.');
        let parse_asterisk = self.parse_asterisk_exclusion.unwrap_or(true);
        let mut cell = parse_cell_value_with_options(&self.value, dec, parse_asterisk)?;
        if let Some(ex) = self.excluded {
            cell.excluded = ex;
        }
        Ok(cell)
    }
}

fn parse_cell_value_with_options(val: &Value, dec: char, parse_asterisk: bool) -> Result<Cell, EngineError> {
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
        Value::String(s) => Ok(Cell::parse_import_token_with_thousands(s, dec, (dec == ',').then_some('.'), parse_asterisk)),
        Value::Object(_) => {
            let nested: CellPayloadFields = deserialize_strict(val, "/value")?;
            nested.into_cell()
        }
        Value::Array(_) => Err(EngineError::with_code(ErrorCode::BadInput, "cell value cannot be a JSON array")
            .with_remediation("Provide a scalar number, string, boolean, or null.")),
    }
}

fn parse_cell_from_grid_value(val: &Value) -> Result<Cell, EngineError> {
    parse_cell_value_with_options(val, '.', true)
}

fn parse_explicit_decimal_opt(raw: Option<&str>) -> Result<Option<char>, EngineError> {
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

fn parse_delimiter_char(raw: &str) -> Result<char, EngineError> {
    match raw {
        "," | "comma" => Ok(','),
        "\t" | "\\t" | "tab" | "tsv" => Ok('\t'),
        ";" | "semicolon" => Ok(';'),
        _ if raw.chars().count() == 1 => raw.chars().next().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "invalid delimiter")),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported delimiter `{raw}`"))
            .with_remediation("Use `,`, `\\t`/`tab`, `;`, `auto`, or a single delimiter character.")),
    }
}

fn resolve_delimiter(delimiter: Option<&str>, sample_text: &str) -> Result<char, EngineError> {
    if let Some(raw) = delimiter
        && !raw.eq_ignore_ascii_case("auto")
    {
        return parse_delimiter_char(raw);
    }
    Ok(CsvOptions::detect(sample_text).delimiter)
}

fn resolve_decimal_char(decimal_opt: Option<&str>, normalize_decimal: bool, sample_text: &str, delimiter: char) -> Result<char, EngineError> {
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

fn infer_decimal_char(sample_text: &str, delimiter: char) -> char {
    if delimiter == '\t' {
        return CsvOptions::detect_tsv(sample_text).decimal_separator;
    }
    if delimiter == ',' {
        return '.';
    }
    let detected = CsvOptions::detect(sample_text);
    if detected.delimiter == delimiter {
        return detected.decimal_separator;
    }
    let tokens: Vec<&str> = sample_text.lines().take(32).flat_map(|line| line.split(delimiter)).collect();
    curvebook_doc::infer_number_separators(tokens, delimiter).0
}

fn parse_placement_mode(raw: &str) -> Result<PlacementMode, EngineError> {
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

fn parse_table_kind(raw: &str) -> Result<TableKind, EngineError> {
    let norm: String = raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match norm.as_str() {
        "xy" => Ok(TableKind::Xy),
        "column" | "col" => Ok(TableKind::Column),
        "grouped" | "twoway" => Ok(TableKind::Grouped),
        "contingency" => Ok(TableKind::Contingency),
        "survival" => Ok(TableKind::Survival),
        "partsofwhole" | "pie" => Ok(TableKind::PartsOfWhole),
        "multiplevariables" | "multivar" => Ok(TableKind::MultipleVariables),
        "nested" => Ok(TableKind::Nested),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown table archetype `{raw}`"))
            .with_remediation("Use XY, Column, Grouped, Contingency, Survival, PartsOfWhole, MultipleVariables, or Nested.")),
    }
}

fn parse_target_archetype_kind(raw: &str) -> Result<TargetArchetypeKind, EngineError> {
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

fn parse_import_filter_val(val: Option<&Value>) -> Result<ImportFilterSpec, EngineError> {
    let Some(v) = val else {
        return Ok(ImportFilterSpec::default());
    };
    if v.is_null() {
        return Ok(ImportFilterSpec::default());
    }
    if let Ok(parsed) = deserialize_strict::<ImportFilterSpec>(v, "/filter") {
        return Ok(parsed);
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FilterObj {
        row_start: Option<usize>,
        row_end: Option<usize>,
        col_start: Option<usize>,
        col_end: Option<usize>,
        row_window: Option<(usize, usize)>,
        col_window: Option<(usize, usize)>,
        decimate_every_k: Option<usize>,
        unstack_group_column: Option<usize>,
        parse_asterisk_exclusions: Option<bool>,
        baseline: Option<(usize, BaselineOperation)>,
        exclude_row_predicate: Option<String>,
        row_match: Option<ColumnEqualsFilterSchema>,
    }
    let obj: FilterObj = deserialize_strict(v, "/filter")?;
    let mut filter = ImportFilterSpec::default();
    if let Some(rw) = obj.row_window {
        filter.row_window = Some(rw);
    } else if obj.row_start.is_some() || obj.row_end.is_some() {
        filter.row_window = Some((obj.row_start.unwrap_or(0), obj.row_end.unwrap_or(usize::MAX)));
    }
    if let Some(cw) = obj.col_window {
        filter.col_window = Some(cw);
    } else if obj.col_start.is_some() || obj.col_end.is_some() {
        filter.col_window = Some((obj.col_start.unwrap_or(0), obj.col_end.unwrap_or(usize::MAX)));
    }
    if let Some(k) = obj.decimate_every_k {
        filter.decimate_every_k = Some(k.max(1));
    }
    filter.unstack_group_column = obj.unstack_group_column;
    filter.parse_asterisk_exclusions = obj.parse_asterisk_exclusions.unwrap_or(true);
    filter.baseline = obj.baseline;
    filter.exclude_row_predicate = obj.exclude_row_predicate;
    filter.row_match = obj.row_match.map(ColumnEqualsFilterSchema::into_doc);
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

fn resolve_baseline_adjustment(baseline: Option<BaselineInput>) -> Result<Option<(usize, BaselineOperation)>, EngineError> {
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

#[derive(Debug, JsonSchema)]
#[allow(dead_code)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportFilterSchema {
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
    baseline: Option<Value>,
    /// Optional row-level exclusion predicate formula.
    exclude_row_predicate: Option<String>,
    /// Optional exact trimmed text-equality row filter targeting one zero-based column.
    row_match: Option<ColumnEqualsFilterSchema>,
}

pub(super) fn validate_project_cell_budget(doc: &ProjectDocument) -> Result<(), EngineError> {
    let total = doc.total_allocated_cells()?;
    validate_project_cells(total, 0)?;
    Ok(())
}

pub(super) fn validate_project_cell_budget_after_change(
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

// ---------------------------------------------------------------------------
// Cell & Title Helpers
// ---------------------------------------------------------------------------

fn set_row_title(arch: &mut TableArchetype, row: usize, title: Option<String>) -> Result<(), EngineError> {
    let row_count = arch.row_count();
    let val = title.unwrap_or_default();
    match arch {
        TableArchetype::Xy(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Column(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Grouped(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Contingency(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Survival(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::PartsOfWhole(t) => set_row_title_vec(&mut t.slice_labels, row_count, row, val),
        TableArchetype::MultipleVariables(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Nested(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
    }
}

fn set_row_title_vec(titles: &mut Vec<String>, row_count: usize, row: usize, val: String) -> Result<(), EngineError> {
    if row >= row_count {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("row {row} out of range (row count {row_count})"))
            .with_remediation(format!("Choose a row index in 0..{row_count}.")));
    }
    let needed = row.checked_add(1).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "row index overflow"))?;
    validate_rows(needed)?;
    validate_title(&val)?;
    if titles.len() < needed {
        titles.resize(needed, String::new());
    }
    if let Some(slot) = titles.get_mut(row) {
        *slot = val;
    }
    Ok(())
}

fn validate_row_title_batch(arch: &TableArchetype, start_row: usize, titles: &[Option<String>]) -> Result<(), EngineError> {
    let row_count = arch.row_count();
    if !titles.is_empty() {
        let end_exclusive =
            start_row.checked_add(titles.len()).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "row title range overflow"))?;
        if end_exclusive > row_count {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("row title range {start_row}..{end_exclusive} exceeds row count {row_count}"),
            ));
        }
    }
    for s in titles.iter().flatten() {
        validate_title(s)?;
    }
    Ok(())
}

fn set_group_title(arch: &mut TableArchetype, col: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    match arch {
        TableArchetype::Xy(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Column(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Grouped(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Contingency(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::PartsOfWhole(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Survival(t) => set_ds_title(&mut t.cohorts, col, title),
        TableArchetype::MultipleVariables(t) => {
            let var = t.variables.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("variable {col} out of range")))?;
            var.title = title.to_owned();
            Ok(())
        }
        TableArchetype::Nested(t) => {
            let grp = t.groups.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("group {col} out of range")))?;
            grp.title = title.to_owned();
            Ok(())
        }
    }
}

fn set_ds_title(sets: &mut [DataSetColumn], col: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    let ds = sets.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("column {col} out of range")))?;
    ds.title = title.to_owned();
    Ok(())
}

fn set_nested_subcol_title(nested: &mut NestedTable, col_opt: Option<usize>, subcol: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    if let Some(col) = col_opt {
        let grp = nested.groups.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("group {col} out of range")))?;
        assign_nested_group_subcol_title(grp, subcol, title)?;
    } else {
        for grp in &mut nested.groups {
            assign_nested_group_subcol_title(grp, subcol, title)?;
        }
    }
    Ok(())
}

fn assign_nested_group_subcol_title(grp: &mut NestedGroupColumn, subcol: usize, title: &str) -> Result<(), EngineError> {
    let width = grp.cells.first().map_or(grp.subcolumn_titles.len(), Vec::len);
    assign_subcol_title(&mut grp.subcolumn_titles, width, subcol, title)
}

fn assign_subcol_title(titles: &mut Vec<String>, width: usize, subcol: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    if subcol >= width {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("subcolumn {subcol} out of range (width {width})")));
    }
    if titles.len() < width {
        titles.resize(width, String::new());
    }
    if let Some(slot) = titles.get_mut(subcol) {
        *slot = title.to_owned();
    }
    Ok(())
}

fn set_x_or_factor_title(
    arch: &mut TableArchetype,
    x_title: Option<&str>,
    row_factor: Option<&str>,
    col_factor: Option<&str>,
) -> Result<(), EngineError> {
    if let Some(xt) = x_title {
        validate_title(xt)?;
    }
    if let Some(rf) = row_factor {
        validate_title(rf)?;
    }
    if let Some(cf) = col_factor {
        validate_title(cf)?;
    }
    if let Some(xt) = x_title {
        match arch {
            TableArchetype::Xy(t) => t.x_title = xt.to_owned(),
            TableArchetype::Survival(t) => t.time_title = xt.to_owned(),
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, "x_title/time_title applies only to XY or Survival tables")),
        }
    }
    if row_factor.is_some() || col_factor.is_some() {
        match arch {
            TableArchetype::Grouped(t) => {
                if let Some(rf) = row_factor {
                    t.row_factor_title = rf.to_owned();
                }
                if let Some(cf) = col_factor {
                    t.column_factor_title = cf.to_owned();
                }
            }
            TableArchetype::Contingency(t) => {
                if let Some(rf) = row_factor {
                    t.row_factor_title = rf.to_owned();
                }
                if let Some(cf) = col_factor {
                    t.column_factor_title = cf.to_owned();
                }
            }
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, "factor titles apply only to Grouped or Contingency tables")),
        }
    }
    Ok(())
}

fn validate_cell_range_bounds(ds: &DataSheet, range: SheetCellRange, target_x: bool) -> Result<(), EngineError> {
    let rows = ds.archetype.row_count();
    if range.end.row >= rows {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("range end row {} out of range (row count {rows})", range.end.row)));
    }
    if target_x {
        if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
            return Err(EngineError::with_code(ErrorCode::BadInput, "target=`x` requires an XY or Survival sheet"));
        }
        if range.start.col != 0 || range.end.col != 0 {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("range column {}..={} must be 0 when target=`x`", range.start.col, range.end.col),
            )
            .with_remediation("Omit `col`/`col_start`/`col_end` or set them to 0 when targeting the X/time column."));
        }
        let x_subcols = x_subcolumn_count(&ds.archetype);
        if range.end.subcol >= x_subcols {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("range end X subcolumn {} out of range (width {x_subcols})", range.end.subcol),
            ));
        }
        return Ok(());
    }
    let cols = ds.archetype.column_count();
    if range.end.col >= cols {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("range end column {} out of range (column count {cols})", range.end.col)));
    }
    for col in range.start.col..=range.end.col {
        let subcols = column_subcolumn_count(&ds.archetype, col);
        if range.end.subcol >= subcols {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("range end subcolumn {} out of range on column {col} (width {subcols})", range.end.subcol),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 1. table.setCell
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SetCellParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    #[serde(flatten)]
    pub coord: CoordInput,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

fn ensure_mv_edit_preserves_calculated(
    before: &DataSheet,
    after: &DataSheet,
    cols_placed: usize,
    target_range: curvebook_doc::SheetCellRange,
) -> Result<(), EngineError> {
    let TableArchetype::MultipleVariables(before_mv) = &before.archetype else {
        return Ok(());
    };
    if cols_placed > 0 {
        ensure_mv_columns_editable(before, target_range.start.col..=target_range.end.col)?;
    }
    if let TableArchetype::MultipleVariables(after_mv) = &after.archetype {
        let max_len = before_mv.variables.len().max(after_mv.variables.len());
        let touched = (0..max_len).filter(|&col| match (before_mv.variables.get(col), after_mv.variables.get(col)) {
            (Some(b), Some(a)) => matches!(b.source, VariableSource::Calculated { .. }) && (b.title != a.title || b.cells != a.cells),
            _ => false,
        });
        ensure_mv_columns_editable(before, touched)?;
    }
    Ok(())
}

fn ensure_mv_columns_editable<I>(ds: &DataSheet, cols: I) -> Result<(), EngineError>
where
    I: IntoIterator<Item = usize>,
{
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Ok(());
    };
    for col in cols {
        if let Some(var) = mv.variables.get(col)
            && let VariableSource::Calculated { formula } = &var.source
        {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("column {} (`{}`) is a formula-driven calculated variable and cannot be edited manually", col, var.title),
            )
            .with_details(json!({
                "sheet_id": ds.id.as_str(),
                "column": col,
                "title": var.title,
                "formula": formula,
            }))
            .with_remediation("Edit the formula via `table.setCalculatedVariable` or target an entered column."));
        }
    }
    Ok(())
}

pub(crate) struct FastSetCellPrep {
    pub(crate) sheet_id: SheetId,
    pub(crate) coord: CellCoord,
    pub(crate) cell: Cell,
}

/// Parse and pre-validate `table.setCell` when it can execute safely as an O(1) in-place delta
/// without whole-document cloning, DAG recalculation, or checkpoint re-deserialization.
///
/// Returns `Ok(None)` whenever the mutation must use the full general path (row auto-expansion,
/// linked regions, calculated variables, downstream dependents, active graph point overrides,
/// dirty analyses, or non-finite values whose structured error format expects full validation).
pub(crate) fn prepare_fast_set_cell_typed(doc: &ProjectDocument, p: &SetCellParams) -> Result<Option<FastSetCellPrep>, EngineError> {
    if !doc.graph_sheets.iter().all(|g| g.spec.point_overrides.is_empty()) {
        return Ok(None);
    }
    if doc.result_sheets.iter().any(|r| matches!(r.status, curvebook_doc::ResultStatus::Dirty)) {
        return Ok(None);
    }
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let coord = p.coord.resolve()?;
    let cell = p.cell.clone().into_cell()?;
    if matches!(cell.value, CellValue::Number(v) if !v.is_finite()) {
        return Ok(None);
    }
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{sheet_id}` not found")))?;
    ensure_sheet_not_frozen(ds)?;
    ensure_mv_columns_editable(ds, std::iter::once(coord.col))?;
    ensure_coord_outside_linked_regions(ds, coord, "edit")?;

    // Only use O(1) delta when slot already exists, table has no links/formulas, and no other
    // sheet has a dependency edge pointing to `sheet_id`.
    if !ds.linked_regions.is_empty()
        || crate::dag::data_sheet_has_calculated_variables(ds)
        || ds.archetype.data_cell(coord).is_none()
        || doc.data_sheets.iter().any(|other| other.linked_regions.iter().any(|r| r.spec.source.upstream_sheet_id() == Some(&sheet_id)))
        || doc.result_sheets.iter().any(|res| doc.upstream_dependencies(&res.id).contains(&sheet_id))
    {
        return Ok(None);
    }
    Ok(Some(FastSetCellPrep { sheet_id, coord, cell }))
}

pub(crate) fn fast_set_cell_outcome(id: &SheetId, coord: CellCoord) -> CommandOutcome {
    CommandOutcome::mutated(
        "table.setCell",
        "updated cell",
        json!({
            "sheet_id": id.as_str(),
            "row": coord.row,
            "col": coord.col,
            "subcol": coord.subcol,
            "recalculated_sheets": 0_usize,
            "refreshed_links": 0_usize,
        }),
    )
}

struct TableRecalcOutcome {
    recalculated_sheets: usize,
    refreshed_links: usize,
    failed_result_sheets: Vec<crate::dag::FailedResultSheet>,
    link_warnings: Vec<String>,
}

impl TableRecalcOutcome {
    fn from_recalc(recalc: RecalcSummary, link_warnings: Vec<String>) -> Self {
        Self {
            recalculated_sheets: recalc.recalculated_sheets,
            refreshed_links: recalc.refreshed_links,
            failed_result_sheets: recalc.failed_result_sheets,
            link_warnings,
        }
    }

    fn outcome(self, command_id: impl Into<String>, message: &str, payload: Value) -> CommandOutcome {
        self.outcome_with_warnings(command_id, message, payload, Vec::new())
    }

    fn outcome_with_warnings(
        self,
        command_id: impl Into<String>,
        message: &str,
        mut payload: Value,
        mut extra_warnings: Vec<String>,
    ) -> CommandOutcome {
        let failed_count = self.failed_result_sheets.len();
        let failed_json: Vec<Value> = self.failed_result_sheets.iter().map(crate::dag::FailedResultSheet::to_json).collect();
        let full_msg = if let Some(first) = self.failed_result_sheets.first() {
            let ids: Vec<&str> = self.failed_result_sheets.iter().map(|f| f.sheet_id.as_str()).collect();
            extra_warnings.push(format!("dependent result sheet(s) failed ({}): {}: {}", ids.join(", "), first.code, first.message));
            format!("{message} with {failed_count} failed result sheet(s): {}", ids.join(", "))
        } else {
            message.to_owned()
        };
        extra_warnings.extend(self.link_warnings);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(String::from("recalculated_sheets"), json!(self.recalculated_sheets));
            obj.insert(String::from("refreshed_links"), json!(self.refreshed_links));
            obj.insert(String::from("failed_count"), json!(failed_count));
            obj.insert(String::from("failed_result_sheets"), json!(failed_json));
        }
        CommandOutcome::mutated(command_id, full_msg, payload).with_warnings(extra_warnings)
    }
}

fn mutate_doc_data_sheet_and_recalc<T>(
    ctx: &mut Ctx<'_>,
    raw_id: &str,
    prune_overrides: bool,
    f: impl FnOnce(&mut ProjectDocument, &SheetId) -> Result<T, EngineError>,
) -> Result<(SheetId, T, TableRecalcOutcome), EngineError> {
    let id = parse_sheet_id(raw_id)?;
    let doc = &mut ctx.session.doc;
    let before_active = prune_overrides.then(|| snapshot_active_series_lengths(doc, &id));
    let _ = require_unfrozen_data_sheet_mut(doc, &id)?;
    let out = f(doc, &id)?;
    let (recalc, link_warnings) = recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&id), None, Some(ctx.cancelled))?;
    if let Some(before) = before_active.as_ref() {
        prune_shortened_series_overrides(doc, &id, before);
    }
    Ok((id, out, TableRecalcOutcome::from_recalc(recalc, link_warnings)))
}

fn mutate_data_sheet_and_recalc<T>(
    ctx: &mut Ctx<'_>,
    raw_id: &str,
    prune_overrides: bool,
    f: impl FnOnce(&mut DataSheet) -> Result<T, EngineError>,
) -> Result<(SheetId, T, TableRecalcOutcome), EngineError> {
    mutate_doc_data_sheet_and_recalc(ctx, raw_id, prune_overrides, |doc, id| {
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        f(ds)
    })
}

pub(crate) fn exec_set_cell(ctx: &mut Ctx<'_>, p: SetCellParams) -> Result<CommandOutcome, EngineError> {
    let coord = p.coord.resolve()?;
    let cell = p.cell.into_cell()?;
    let (id, (), recalc) = mutate_data_sheet_and_recalc(ctx, &p.sheet_id, true, |ds| {
        ensure_mv_columns_editable(ds, std::iter::once(coord.col))?;
        ensure_coord_outside_linked_regions(ds, coord, "edit")?;
        ds.set_cell(coord, cell)?;
        Ok(())
    })?;
    Ok(recalc.outcome(
        "table.setCell",
        "updated cell",
        json!({
            "sheet_id": id.as_str(),
            "row": coord.row,
            "col": coord.col,
            "subcol": coord.subcol,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 2. table.setCells
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CellEditItem {
    #[serde(flatten)]
    pub coord: CoordInput,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCellsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// List of explicit cell edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Vec<CellEditItem>>,
    /// 2D array of cell values or objects.
    #[schemars(with = "Option<Vec<Vec<CellValueSchema>>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Starting row for `rows` grid (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Starting column for `rows` grid (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Subcolumn index for `rows` grid (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
}

fn collect_set_cells_edits(p: SetCellsParams) -> Result<Vec<(CellCoord, Cell)>, EngineError> {
    if let Some(items) = p.edits {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push((item.coord.resolve()?, item.cell.into_cell()?));
        }
        return Ok(out);
    }
    if let Some(rows_arr) = p.rows {
        let start_row = p.start_row.unwrap_or(0);
        let start_col = p.start_col.unwrap_or(0);
        let start_subcol = p.start_subcol.unwrap_or(0);
        let mut out = Vec::new();
        for (r_off, row_cells) in rows_arr.iter().enumerate() {
            let row = start_row.checked_add(r_off).ok_or_else(|| bad_input("row index overflow"))?;
            for (c_off, cell_val) in row_cells.iter().enumerate() {
                let col = start_col.checked_add(c_off).ok_or_else(|| bad_input("column index overflow"))?;
                out.push((CellCoord::new(row, col, start_subcol), parse_cell_from_grid_value(cell_val)?));
            }
        }
        return Ok(out);
    }
    Err(bad_input("table.setCells requires `edits` or `rows`").with_remediation("Supply either an `edits` array or a 2D `rows` array."))
}

pub(crate) fn exec_set_cells(ctx: &mut Ctx<'_>, p: SetCellsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let edits = collect_set_cells_edits(p)?;
    let (id, edited_count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
        ensure_mv_columns_editable(ds, edits.iter().map(|(c, _)| c.col))?;
        ensure_coords_outside_linked_regions(ds, edits.iter().map(|(c, _)| *c), "edit")?;
        for (coord, cell) in &edits {
            ds.set_cell(*coord, cell.clone())?;
        }
        Ok(edits.len())
    })?;
    Ok(recalc.outcome(
        "table.setCells",
        "updated cells",
        json!({
            "sheet_id": id.as_str(),
            "edited_count": edited_count,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 3. table.setXCells
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct XCellEditItem {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based X subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SetXCellsParams {
    /// Target XY or Survival sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// List of X/time cell edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Vec<XCellEditItem>>,
    /// Sequential X/time values starting at `start_row`.
    #[schemars(with = "Option<Vec<CellValueSchema>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Value>>,
    /// Starting row for `values` batch (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Single row index when editing one X cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// X subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

fn collect_set_x_updates(p: SetXCellsParams) -> Result<Vec<(usize, usize, Cell)>, EngineError> {
    if let Some(items) = p.edits {
        let mut updates = Vec::with_capacity(items.len());
        for item in items {
            updates.push((item.row, item.subcol.unwrap_or(0), item.cell.into_cell()?));
        }
        return Ok(updates);
    }
    if let Some(vals) = p.values {
        let start_row = p.start_row.unwrap_or(0);
        let subcol = p.subcol.unwrap_or(0);
        let mut updates = Vec::with_capacity(vals.len());
        for (idx, val) in vals.iter().enumerate() {
            let row = start_row.checked_add(idx).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "row index overflow"))?;
            updates.push((row, subcol, parse_cell_from_grid_value(val)?));
        }
        return Ok(updates);
    }
    let row = p.row.ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, "table.setXCells requires `edits`, `values`, or `row`")
            .with_remediation("Provide `values`, `edits`, or a single `{ row, value }`.")
    })?;
    Ok(vec![(row, p.subcol.unwrap_or(0), p.cell.into_cell()?)])
}

pub(crate) fn exec_set_x_cells(ctx: &mut Ctx<'_>, p: SetXCellsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let updates = collect_set_x_updates(p)?;
    let (id, edited_count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
        if let TableArchetype::Xy(xy) = &ds.archetype
            && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
        {
            let row = updates.first().map_or(0, |(r, _, _)| *r);
            return Err(EngineError::from(DocError::InvalidCellValue {
                archetype: TableKind::Xy,
                row,
                col: 0,
                reason: "generated X sequence cannot be edited directly; switch X mode to explicit values first",
            }));
        }
        for (row, subcol, cell) in &updates {
            ds.set_x_or_time_cell(*row, *subcol, cell.clone())?;
        }
        Ok(updates.len())
    })?;
    Ok(recalc.outcome(
        "table.setXCells",
        "updated X/time cells",
        json!({
            "sheet_id": id.as_str(),
            "edited_count": edited_count,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 4. table.setRowTitles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetRowTitlesParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Batch of row titles (null clears a title).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<Vec<Option<String>>>,
    /// Starting row for `titles` batch (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Single row index when `titles` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Single row title (omit or null to clear).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub(crate) fn exec_set_row_titles(ctx: &mut Ctx<'_>, p: SetRowTitlesParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &p.sheet_id, false, |ds| {
        let mut updated = 0usize;
        if let Some(titles) = p.titles {
            let start_row = p.start_row.unwrap_or(0);
            validate_row_title_batch(&ds.archetype, start_row, &titles)?;
            for (offset, title) in titles.into_iter().enumerate() {
                set_row_title(&mut ds.archetype, start_row.saturating_add(offset), title)?;
                updated = updated.saturating_add(1);
            }
        } else {
            let row = p.row.ok_or_else(|| {
                bad_input("table.setRowTitles requires `titles` or `row`").with_remediation("Supply a `titles` array or a single `row` index.")
            })?;
            set_row_title(&mut ds.archetype, row, p.title)?;
            updated = 1;
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.setRowTitles",
        "updated row titles",
        json!({
            "sheet_id": id.as_str(),
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 5 & 6. table.setGroupTitles / table.setTitles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTitlesParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// X or Survival time axis title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_title: Option<String>,
    /// Row factor title (Grouped/Contingency).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_factor_title: Option<String>,
    /// Column factor title (Grouped/Contingency).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_factor_title: Option<String>,
    /// Batch of dataset/column/group titles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<Vec<String>>,
    /// Starting column index for `titles` batch (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Single dataset/column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Column index for single `title` update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Batch of row titles starting at row 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_titles: Option<Vec<Option<String>>>,
}

pub(crate) fn exec_set_group_titles(ctx: &mut Ctx<'_>, p: SetTitlesParams) -> Result<CommandOutcome, EngineError> {
    exec_set_titles_with_id("table.setGroupTitles", ctx, p)
}

pub(crate) fn exec_set_titles(ctx: &mut Ctx<'_>, p: SetTitlesParams) -> Result<CommandOutcome, EngineError> {
    exec_set_titles_with_id("table.setTitles", ctx, p)
}

fn resolve_mv_title_index(titles: &[String], name: &str) -> Option<usize> {
    let needle = name.trim();
    if let Some(pos) = titles.iter().position(|t| t.trim() == needle) {
        return Some(pos);
    }
    if let Some(pos) = titles.iter().position(|t| t.trim().eq_ignore_ascii_case(needle)) {
        return Some(pos);
    }
    (0..titles.len()).find(|&i| default_column_label(i).eq_ignore_ascii_case(needle))
}

pub(crate) fn resolve_mv_role_title_index(titles: &[String], name: &str) -> Option<usize> {
    let needle = name.trim();
    if needle.is_empty() {
        return None;
    }
    let exact: Vec<usize> = titles.iter().enumerate().filter(|(_, t)| t.trim() == needle).map(|(i, _)| i).collect();
    if let [only] = exact.as_slice() {
        return Some(*only);
    }
    if exact.len() > 1 {
        return None;
    }
    let ci: Vec<usize> = titles.iter().enumerate().filter(|(_, t)| t.trim().eq_ignore_ascii_case(needle)).map(|(i, _)| i).collect();
    match ci.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

pub(crate) fn collect_downstream_mv_formulas(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<String> {
    let mut out = Vec::new();
    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) = &rs.analysis.kind
        {
            if let Some(f) = filter_formula {
                out.push(f.clone());
            }
            for dc in derived_columns {
                out.push(dc.formula.clone());
            }
        }
    }
    out
}

// Match the source column that derived-column assignment would replace.
fn is_derived_extract_role(name: &str, derived_columns: &[curvebook_doc::DerivedColumnFormula], source_titles: &[String]) -> bool {
    let Some(bound_col) = resolve_mv_role_title_index(source_titles, name) else {
        return false;
    };
    derived_columns.iter().any(|column| {
        let title = column.title.trim();
        source_titles
            .iter()
            .position(|source| source.trim() == title)
            .or_else(|| source_titles.iter().position(|source| source.trim().eq_ignore_ascii_case(title)))
            == Some(bound_col)
    })
}

pub(crate) fn collect_downstream_mv_role_names(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<String> {
    let Some(DataSheet { archetype: TableArchetype::MultipleVariables(mv), .. }) = doc.data_sheet(sheet_id) else {
        return Vec::new();
    };
    let source_titles: Vec<_> = mv.variables.iter().map(|variable| variable.title.clone()).collect();
    let mut out = Vec::new();
    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(bindings), derived_columns, .. }) =
                &rs.analysis.kind
        {
            for (_, col_ref) in bindings.iter_refs() {
                if let ExtractColumnRef::Name(name) = col_ref
                    && !is_derived_extract_role(name, derived_columns, &source_titles)
                {
                    out.push(name.clone());
                }
            }
        }
    }
    out
}

pub(crate) fn validate_mv_title_edits_no_formula_collision(
    mv: &MultipleVariablesTable,
    downstream_formulas: &[String],
    downstream_role_names: &[String],
    old_titles: &[String],
    proposed_titles: &[String],
) -> Result<(), EngineError> {
    if old_titles == proposed_titles {
        return Ok(());
    }
    let mut formulas: Vec<&str> = mv
        .variables
        .iter()
        .filter_map(|v| match &v.source {
            VariableSource::Calculated { formula } => Some(formula.as_str()),
            VariableSource::Entered => None,
        })
        .collect();
    formulas.extend(downstream_formulas.iter().map(String::as_str));
    if formulas.is_empty() && downstream_role_names.is_empty() {
        return Ok(());
    }

    let mut referenced_cols = BTreeSet::new();
    let mut role_cols = BTreeSet::new();
    let mut resolved_refs: Vec<(String, usize, bool)> = Vec::new();
    for formula in formulas {
        if let Ok(expr) = parse_formula(formula) {
            for dep in extract_dependencies(&expr) {
                if let DependencyTarget::ColumnName(name) = dep
                    && let Some(col_idx) = resolve_mv_title_index(old_titles, &name)
                {
                    referenced_cols.insert(col_idx);
                    resolved_refs.push((name, col_idx, false));
                }
            }
        }
    }
    for role_name in downstream_role_names {
        if let Some(col_idx) = resolve_mv_role_title_index(old_titles, role_name) {
            referenced_cols.insert(col_idx);
            role_cols.insert(col_idx);
            resolved_refs.push((role_name.clone(), col_idx, true));
        }
    }

    for &dep_col in &referenced_cols {
        let Some(old_raw) = old_titles.get(dep_col) else {
            continue;
        };
        let Some(new_raw) = proposed_titles.get(dep_col) else {
            continue;
        };
        let old_trimmed = old_raw.trim();
        let new_trimmed = new_raw.trim();
        let usage_kind = if role_cols.contains(&dep_col) { "an active Extract & Rearrange role binding" } else { "a calculated formula" };
        if !old_trimmed.is_empty() && new_trimmed.is_empty() {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("cannot clear title of variable `{old_trimmed}` (column {dep_col}) because it is referenced by {usage_kind}"),
            )
            .with_remediation("Provide a non-empty, unique variable title."));
        }
        let effective_name = if new_trimmed.is_empty() { default_column_label(dep_col) } else { new_trimmed.to_owned() };
        for (other_col, other_raw) in proposed_titles.iter().enumerate() {
            if other_col == dep_col {
                continue;
            }
            let other_trimmed = other_raw.trim();
            let collides = if other_trimmed.is_empty() {
                default_column_label(other_col).eq_ignore_ascii_case(&effective_name)
            } else {
                other_trimmed.eq_ignore_ascii_case(&effective_name)
            };
            if collides {
                let target_desc = if role_cols.contains(&dep_col) { "role-bound" } else { "formula-referenced" };
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("variable title `{effective_name}` would collide between column {other_col} and {target_desc} column {dep_col}"),
                )
                .with_remediation("Choose unique variable titles for columns referenced by calculated formulas or Extract & Rearrange roles."));
            }
        }
    }

    for (ref_name, orig_col, is_role) in resolved_refs {
        let ref_trimmed = ref_name.trim();
        let old_trimmed = old_titles.get(orig_col).map_or("", |s| s.trim());
        let new_trimmed = proposed_titles.get(orig_col).map_or("", |s| s.trim());
        let matches_old = if is_role {
            old_trimmed == ref_trimmed
                || (old_trimmed.eq_ignore_ascii_case(ref_trimmed)
                    && old_titles.iter().filter(|t| t.trim().eq_ignore_ascii_case(old_trimmed)).count() == 1)
        } else {
            old_trimmed == ref_trimmed
        };
        let is_rewritten_by_propagate = !old_trimmed.is_empty()
            && !new_trimmed.is_empty()
            && matches_old
            && !old_titles.get(..orig_col).is_some_and(|prevs| prevs.iter().any(|prev| prev.trim() == old_trimmed));
        let post_rename_token = if is_rewritten_by_propagate { new_trimmed } else { ref_trimmed };
        let rebounds_to = if is_role {
            resolve_mv_role_title_index(proposed_titles, post_rename_token)
        } else {
            resolve_mv_title_index(proposed_titles, post_rename_token)
        };
        if rebounds_to != Some(orig_col) {
            let ref_kind = if is_role { "an Extract & Rearrange role binding" } else { "a calculated formula" };
            let msg = match rebounds_to {
                Some(other_col) => {
                    format!("variable reference `{ref_trimmed}` in {ref_kind} would silently rebind from column {orig_col} to column {other_col}")
                }
                None => format!("variable reference `{ref_trimmed}` in {ref_kind} would no longer resolve to column {orig_col}"),
            };
            return Err(EngineError::with_code(ErrorCode::Conflict, msg)
                .with_remediation("Choose unique variable titles that do not shadow formula or role references."));
        }
    }
    Ok(())
}

fn propagate_mv_variable_renames(doc: &mut ProjectDocument, sheet_id: &SheetId, old_titles: &[String]) {
    let renames: Vec<(String, String)> = {
        let Some(ds) = doc.data_sheet(sheet_id) else {
            return;
        };
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return;
        };
        let mut pairs = Vec::new();
        for (idx, old_title) in old_titles.iter().enumerate() {
            let old_t = old_title.trim();
            if old_t.is_empty() || old_titles.get(..idx).is_some_and(|prevs| prevs.iter().any(|prev| prev.trim() == old_t)) {
                continue;
            }
            if let Some(var) = mv.variables.get(idx) {
                let new_t = var.title.trim();
                if !new_t.is_empty() && old_t != new_t {
                    pairs.push((old_t.to_owned(), new_t.to_owned()));
                }
            }
        }
        pairs
    };
    if renames.is_empty() {
        return;
    }
    let rename_refs: Vec<(&str, &str)> = renames.iter().map(|(o, n)| (o.as_str(), n.as_str())).collect();
    if let Some(ds) = doc.data_sheet_mut(sheet_id)
        && let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
    {
        for var in &mut mv.variables {
            if let VariableSource::Calculated { formula } = &mut var.source
                && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_column_refs(formula, &rename_refs)
            {
                *formula = rewritten;
            }
        }
    }
    for rs in &mut doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, roles, .. }) =
                &mut rs.analysis.kind
        {
            if let Some(f) = filter_formula.as_mut()
                && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_column_refs(f, &rename_refs)
            {
                *f = rewritten;
            }
            for dc in derived_columns.iter_mut() {
                if let Some(rewritten) = curvebook_transform::formula::rewrite_formula_column_refs(&dc.formula, &rename_refs) {
                    dc.formula = rewritten;
                }
            }
            if let Some(bindings) = roles.as_mut() {
                for (_, col_ref) in bindings.iter_refs_mut() {
                    if let ExtractColumnRef::Name(name) = col_ref
                        && !is_derived_extract_role(name, derived_columns, old_titles)
                    {
                        let needle = name.trim();
                        if let Some((_, new_t)) = renames.iter().find(|(old_t, _)| old_t == needle).or_else(|| {
                            renames.iter().find(|(old_t, _)| {
                                old_t.eq_ignore_ascii_case(needle) && old_titles.iter().filter(|t| t.trim().eq_ignore_ascii_case(old_t)).count() == 1
                            })
                        }) {
                            *name = new_t.clone();
                        }
                    }
                }
            }
        }
    }
}

fn exec_set_titles_with_id(command_id: &str, ctx: &mut Ctx<'_>, p: SetTitlesParams) -> Result<CommandOutcome, EngineError> {
    if p.titles.is_some() && p.title.is_some() {
        return Err(bad_input(format!("cannot combine `titles` with single `title` in `{command_id}`"))
            .with_remediation("Supply either `titles` (with optional `start_col`) or single `title` with `col`, not both.")
            .with_details(json!({ "pointer": "/titles" })));
    }
    if p.title.is_some() && p.col.is_none() {
        return Err(bad_input("missing required `col` for single `title` update")
            .with_remediation("Provide `col` (or pass a `titles` array).")
            .with_details(json!({ "pointer": "/col" })));
    }
    if p.x_title.is_none()
        && p.row_factor_title.is_none()
        && p.column_factor_title.is_none()
        && p.titles.as_ref().is_none_or(Vec::is_empty)
        && p.title.is_none()
        && p.row_titles.as_ref().is_none_or(Vec::is_empty)
    {
        return Err(bad_input(format!(
            "{command_id} requires at least one title update (`title`/`col`, `titles`, `x_title`, `row_factor_title`, `column_factor_title`, or `row_titles`)"
        )));
    }
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let raw_id = p.sheet_id.clone();
    let (id, updated, recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let downstream_formulas = collect_downstream_mv_formulas(doc, id);
        let downstream_role_names = collect_downstream_mv_role_names(doc, id);
        let (old_mv_titles, updated): (Option<Vec<String>>, usize) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let old: Option<Vec<String>> = match &ds.archetype {
                TableArchetype::MultipleVariables(mv) => Some(mv.variables.iter().map(|v| v.title.clone()).collect()),
                _ => None,
            };
            if let Some(xt) = p.x_title.as_deref() {
                validate_title(xt)?;
            }
            if let Some(rf) = p.row_factor_title.as_deref() {
                validate_title(rf)?;
            }
            if let Some(cf) = p.column_factor_title.as_deref() {
                validate_title(cf)?;
            }
            if let Some(titles) = p.titles.as_deref() {
                for title in titles {
                    validate_title(title)?;
                }
            }
            if let Some(row_titles) = p.row_titles.as_deref() {
                validate_row_title_batch(&ds.archetype, 0, row_titles)?;
            }

            if let TableArchetype::MultipleVariables(mv) = &ds.archetype
                && let Some(ref old_titles) = old
                && (p.titles.is_some() || p.title.is_some())
            {
                let mut proposed_titles = old_titles.clone();
                if let Some(ref titles) = p.titles {
                    let start_col = p.start_col.unwrap_or(0);
                    for (offset, title) in titles.iter().enumerate() {
                        let col = start_col.checked_add(offset).ok_or_else(|| bad_input("column index overflow"))?;
                        let slot = proposed_titles.get_mut(col).ok_or_else(|| bad_input(format!("variable {col} out of range")))?;
                        *slot = title.clone();
                    }
                } else if let Some(ref title) = p.title {
                    let col = p.col.ok_or_else(|| {
                        bad_input("missing required `col` for single `title` update").with_remediation("Provide `col` (or pass a `titles` array).")
                    })?;
                    let slot = proposed_titles.get_mut(col).ok_or_else(|| bad_input(format!("variable {col} out of range")))?;
                    *slot = title.clone();
                }
                validate_mv_title_edits_no_formula_collision(mv, &downstream_formulas, &downstream_role_names, old_titles, &proposed_titles)?;
            }

            let mut updated = 0usize;
            if let Some(xt) = p.x_title.as_deref() {
                set_x_or_factor_title(&mut ds.archetype, Some(xt), None, None)?;
                updated = updated.saturating_add(1);
            }
            if p.row_factor_title.is_some() || p.column_factor_title.is_some() {
                set_x_or_factor_title(&mut ds.archetype, None, p.row_factor_title.as_deref(), p.column_factor_title.as_deref())?;
                updated = updated.saturating_add(1);
            }
            if let Some(titles) = p.titles {
                let start_col = p.start_col.unwrap_or(0);
                for (offset, title) in titles.iter().enumerate() {
                    let col = start_col.checked_add(offset).ok_or_else(|| bad_input("column index overflow"))?;
                    set_group_title(&mut ds.archetype, col, title)?;
                    updated = updated.saturating_add(1);
                }
            } else if let Some(title) = p.title.as_deref() {
                let col = p.col.ok_or_else(|| {
                    bad_input("missing required `col` for single `title` update").with_remediation("Provide `col` (or pass a `titles` array).")
                })?;
                set_group_title(&mut ds.archetype, col, title)?;
                updated = updated.saturating_add(1);
            }
            if let Some(row_titles) = p.row_titles {
                for (idx, title) in row_titles.into_iter().enumerate() {
                    set_row_title(&mut ds.archetype, idx, title)?;
                    updated = updated.saturating_add(1);
                }
            }
            if updated == 0 {
                return Err(bad_input(format!("{command_id} applied zero title updates")));
            }
            (old, updated)
        };
        if let Some(old_titles) = old_mv_titles.as_deref() {
            propagate_mv_variable_renames(doc, id, old_titles);
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        command_id,
        "updated group titles",
        json!({
            "sheet_id": id.as_str(),
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 7. table.setSubcolumnTitles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSubcolumnTitlesParams {
    /// Target Nested data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional group index (omit to update all groups).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Batch of subcolumn titles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<Vec<String>>,
    /// Starting subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
    /// Single subcolumn index when `titles` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Single subcolumn title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub(crate) fn exec_set_subcolumn_titles(ctx: &mut Ctx<'_>, p: SetSubcolumnTitlesParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    if let Some(ref titles) = p.titles {
        for title in titles {
            validate_title(title)?;
        }
    }
    let raw_id = p.sheet_id.clone();
    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let TableArchetype::Nested(nested) = &mut ds.archetype else {
            return Err(bad_input(format!("sheet `{}` does not store explicit subcolumn titles (only Nested tables store subcolumn_titles)", ds.id))
                .with_remediation("Select a Nested data table."));
        };

        let mut updated = 0usize;
        if let Some(titles) = p.titles {
            let start_subcol = p.start_subcol.unwrap_or(0);
            for (offset, title) in titles.iter().enumerate() {
                let subcol = start_subcol.checked_add(offset).ok_or_else(|| bad_input("subcolumn index overflow"))?;
                set_nested_subcol_title(nested, p.col, subcol, title)?;
                updated = updated.saturating_add(1);
            }
        } else {
            let subcol = p.subcol.ok_or_else(|| bad_input("missing required `subcol`"))?;
            let title = p.title.as_deref().ok_or_else(|| bad_input("missing required `title`"))?;
            set_nested_subcol_title(nested, p.col, subcol, title)?;
            updated = 1;
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.setSubcolumnTitles",
        "updated subcolumn titles",
        json!({
            "sheet_id": id.as_str(),
            "updated_count": updated,
        }),
    ))
}

/// Parameters for `table.setDisplayDecimals`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetDisplayDecimalsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based dataset/column index to update, or omit to update all columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Fixed decimal places (`0..=15`) for grid/export formatting, or `null` to restore automatic formatting.
    #[schemars(range(min = 0, max = 15))]
    #[serde(default)]
    pub decimals: Option<u8>,
    /// Whether to update the XY table's X column (`x_display_decimals`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_column: Option<bool>,
}

fn assign_ds_display_decimals(sets: &mut [curvebook_doc::DataSetColumn], col: Option<usize>, decimals: Option<u8>) -> Result<usize, EngineError> {
    if let Some(c) = col {
        let ds = sets.get_mut(c).ok_or_else(|| bad_input(format!("column {c} out of range")))?;
        ds.display_decimals = decimals;
        Ok(1)
    } else {
        for ds in sets.iter_mut() {
            ds.display_decimals = decimals;
        }
        Ok(sets.len())
    }
}

pub(crate) fn exec_set_display_decimals(ctx: &mut Ctx<'_>, p: SetDisplayDecimalsParams) -> Result<CommandOutcome, EngineError> {
    if let Some(d) = p.decimals
        && d > curvebook_doc::MAX_DISPLAY_DECIMALS
    {
        return Err(bad_input(format!("`decimals` ({d}) must be in 0..={}", curvebook_doc::MAX_DISPLAY_DECIMALS))
            .with_details(json!({ "pointer": "/decimals" })));
    }
    let raw_id = p.sheet_id.clone();
    let decimals = p.decimals;
    let col = p.col;
    let x_column = p.x_column;
    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        if x_column == Some(true) && !matches!(ds.archetype, TableArchetype::Xy(_)) {
            return Err(bad_input("`x_column: true` is only supported on XY tables")
                .with_remediation("Omit `x_column` or select an XY data table.")
                .with_details(json!({ "pointer": "/x_column" })));
        }
        let mut updated = 0_usize;
        match &mut ds.archetype {
            TableArchetype::Xy(t) => {
                if x_column == Some(true) || (col.is_none() && x_column != Some(false)) {
                    t.x_display_decimals = decimals;
                    updated = updated.saturating_add(1);
                }
                if col.is_some() || x_column != Some(true) {
                    updated = updated.saturating_add(assign_ds_display_decimals(&mut t.data_sets, col, decimals)?);
                }
            }
            TableArchetype::Column(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::Grouped(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::Contingency(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::PartsOfWhole(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::Survival(t) => {
                updated = assign_ds_display_decimals(&mut t.cohorts, col, decimals)?;
            }
            TableArchetype::MultipleVariables(t) => {
                if let Some(c) = col {
                    let var = t.variables.get_mut(c).ok_or_else(|| bad_input(format!("variable {c} out of range")))?;
                    var.display_decimals = decimals;
                    updated = 1;
                } else {
                    for var in &mut t.variables {
                        var.display_decimals = decimals;
                    }
                    updated = t.variables.len();
                }
            }
            TableArchetype::Nested(_) => {
                return Err(bad_input("Nested tables do not store per-column `display_decimals`")
                    .with_remediation("Select an XY, Column, Grouped, Contingency, Survival, PartsOfWhole, or MultipleVariables table."));
            }
        }
        if updated == 0 {
            return Err(bad_input("table.setDisplayDecimals applied zero updates"));
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.setDisplayDecimals",
        "updated display decimal places",
        json!({
            "sheet_id": id.as_str(),
            "decimals": decimals,
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 8. table.excludeCells & 11. table.clearCells Range Helper
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FlatRangeBounds {
    /// Explicit start/end cell range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<CellRangeInput>,
    /// Range start row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_start: Option<usize>,
    /// Range end row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_end: Option<usize>,
    /// Range start column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_start: Option<usize>,
    /// Range end column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_end: Option<usize>,
    /// Range start subcolumn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol_start: Option<usize>,
    /// Range end subcolumn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol_end: Option<usize>,
    /// Single cell row index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Single cell column index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Single cell subcolumn index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
}

impl FlatRangeBounds {
    fn resolve_range(&self) -> Result<Option<SheetCellRange>, EngineError> {
        if let Some(r) = &self.range {
            return r.resolve().map(Some);
        }
        if self.row_start.is_none() && self.row_end.is_none() && self.col_start.is_none() && self.col_end.is_none() {
            return Ok(None);
        }
        let r0 = self.row_start.or(self.row).unwrap_or(0);
        let r1 = self.row_end.unwrap_or(r0);
        let c0 = self.col_start.or(self.col).unwrap_or(0);
        let c1 = self.col_end.unwrap_or(c0);
        let s0 = self.subcol_start.or(self.subcol).unwrap_or(0);
        let s1 = self.subcol_end.unwrap_or(s0);
        Ok(Some(SheetCellRange::new(CellCoord::new(r0.min(r1), c0.min(c1), s0.min(s1)), CellCoord::new(r0.max(r1), c0.max(c1), s0.max(s1)))))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ExcludeCellCoordItem {
    #[serde(flatten)]
    pub coord: CoordInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ExcludeCellsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Whether to exclude (true) or include (false); default true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<bool>,
    /// Set to `x` to target X/time column cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(flatten)]
    pub bounds: FlatRangeBounds,
    /// List of cell coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<ExcludeCellCoordItem>>,
    /// Single coordinate object `{ row, col, subcol? }`.
    #[schemars(with = "Option<FlatCoordInput>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord: Option<Box<CoordInput>>,
}

pub(crate) fn exec_exclude_cells(ctx: &mut Ctx<'_>, p: ExcludeCellsParams) -> Result<CommandOutcome, EngineError> {
    let excluded = p.excluded.unwrap_or(true);
    let target_x = p.target.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("x"));
    let range_opt = p.bounds.resolve_range()?;
    let raw_id = p.sheet_id.clone();

    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let mut updated = 0usize;
        let action = if excluded { "exclude" } else { "unexclude" };
        if let Some(range) = range_opt {
            validate_cell_range_bounds(ds, range, target_x)?;
            if target_x {
                for r in range.start.row..=range.end.row {
                    for s in range.start.subcol..=range.end.subcol {
                        ds.set_x_or_time_excluded(r, s, excluded)?;
                        updated = updated.saturating_add(1);
                    }
                }
            } else {
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        for s in range.start.subcol..=range.end.subcol {
                            ensure_coord_outside_linked_regions(ds, CellCoord::new(r, c, s), action)?;
                        }
                    }
                }
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        for s in range.start.subcol..=range.end.subcol {
                            ds.set_excluded(CellCoord::new(r, c, s), excluded)?;
                            updated = updated.saturating_add(1);
                        }
                    }
                }
            }
        } else if let Some(coords) = p.cells {
            if target_x {
                let mut x_coords = Vec::with_capacity(coords.len());
                for item in coords {
                    let row = item.coord.row.ok_or_else(|| bad_input("missing required X cell `row`"))?;
                    x_coords.push((row, item.coord.subcol.unwrap_or(0)));
                }
                for (row, subcol) in x_coords {
                    ds.set_x_or_time_excluded(row, subcol, excluded)?;
                    updated = updated.saturating_add(1);
                }
            } else {
                let resolved: Vec<CellCoord> = coords.iter().map(|item| item.coord.resolve()).collect::<Result<_, _>>()?;
                ensure_coords_outside_linked_regions(ds, resolved.iter().copied(), action)?;
                for coord in resolved {
                    ds.set_excluded(coord, excluded)?;
                    updated = updated.saturating_add(1);
                }
            }
        } else if target_x {
            let row = p.bounds.row.ok_or_else(|| bad_input("missing required X cell `row`"))?;
            ds.set_x_or_time_excluded(row, p.bounds.subcol.unwrap_or(0), excluded)?;
            updated = 1;
        } else {
            let coord = CoordInput { coord: p.coord, row: p.bounds.row, col: p.bounds.col, subcol: p.bounds.subcol }.resolve()?;
            ensure_coord_outside_linked_regions(ds, coord, action)?;
            ds.set_excluded(coord, excluded)?;
            updated = 1;
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.excludeCells",
        "updated exclusion mask",
        json!({
            "sheet_id": id.as_str(),
            "excluded": excluded,
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 9. table.excludeCellsWithReason
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TupleOrObjCoord {
    Tuple(#[schemars(length(min = 2, max = 3))] Vec<usize>),
    Obj(CoordInput),
}

impl TupleOrObjCoord {
    fn resolve(&self) -> Result<CellCoord, EngineError> {
        match self {
            Self::Tuple(arr) => match arr.as_slice() {
                [row, col] => Ok(CellCoord::new(*row, *col, 0)),
                [row, col, subcol] => Ok(CellCoord::new(*row, *col, *subcol)),
                _ => Err(EngineError::with_code(ErrorCode::BadInput, "coordinate tuple must be `[row, col]` or `[row, col, subcol]`")),
            },
            Self::Obj(obj) => obj.resolve(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ExcludeCellsWithReasonParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Short non-empty audit reason tag.
    #[schemars(length(min = 1))]
    pub reason_tag: String,
    /// Optional explanatory audit note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Optional explicit UTC timestamp string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_utc: Option<String>,
    /// List of coordinates to exclude.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coords: Option<Vec<TupleOrObjCoord>>,
    /// Explicit cell range to exclude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<CellRangeInput>,
    #[serde(flatten)]
    pub coord: CoordInput,
}

fn current_utc_timestamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |dur| dur.as_secs());
    format!("unix:{secs}")
}

fn expand_exclusion_range(range: SheetCellRange, arch: &TableArchetype) -> Result<Vec<CellCoord>, EngineError> {
    let max_row = arch.row_count();
    let max_col = arch.column_count();
    if range.end.row >= max_row || range.end.col >= max_col {
        return Err(EngineError::with_code(ErrorCode::BadInput, "exclusion range exceeds table bounds"));
    }
    let mut coords = Vec::new();
    for row in range.start.row..=range.end.row {
        for col in range.start.col..=range.end.col {
            let max_sub = column_subcolumn_count(arch, col);
            if range.end.subcol >= max_sub {
                return Err(EngineError::with_code(ErrorCode::BadInput, "exclusion range subcolumn exceeds table bounds"));
            }
            for subcol in range.start.subcol..=range.end.subcol {
                coords.push(CellCoord::new(row, col, subcol));
            }
        }
    }
    Ok(coords)
}

fn resolve_exclusion_targets(p: &ExcludeCellsWithReasonParams, arch: &TableArchetype) -> Result<Vec<CellCoord>, EngineError> {
    if let Some(arr) = &p.coords {
        if arr.is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "table.excludeCellsWithReason `coords` cannot be empty"));
        }
        return arr.iter().map(TupleOrObjCoord::resolve).collect();
    }
    if let Some(r) = &p.range {
        return expand_exclusion_range(r.resolve()?, arch);
    }
    if p.coord.row.is_some() || p.coord.coord.is_some() {
        return Ok(vec![p.coord.resolve()?]);
    }
    Err(EngineError::with_code(ErrorCode::BadInput, "table.excludeCellsWithReason requires `coords`, `range`, or `row`/`col`")
        .with_remediation("Provide target cell coordinates via `coords`, `range`, or `row`/`col`."))
}

pub(crate) fn exec_exclude_cells_with_reason(ctx: &mut Ctx<'_>, p: ExcludeCellsWithReasonParams) -> Result<CommandOutcome, EngineError> {
    let _ = parse_sheet_id(&p.sheet_id)?;
    if p.reason_tag.trim().is_empty() {
        return Err(bad_input("table.excludeCellsWithReason `reason_tag` cannot be empty")
            .with_remediation("Supply a non-empty `reason_tag` (e.g. `outlier` or `pipetting_error`)."));
    }
    let timestamp_utc = match &p.timestamp_utc {
        Some(ts) if ts.trim().is_empty() => {
            return Err(bad_input("`timestamp_utc` cannot be empty"));
        }
        Some(ts) => ts.clone(),
        None => current_utc_timestamp(),
    };
    let note = p.note.clone().unwrap_or_default();
    validate_title(&p.reason_tag)?;
    validate_title(&note)?;
    validate_title(&timestamp_utc)?;
    let raw_id = p.sheet_id.clone();

    let (sheet_id, count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let coords = resolve_exclusion_targets(&p, &ds.archetype)?;
        for coord in &coords {
            if ds.archetype.data_cell(*coord).is_none() {
                return Err(bad_input(format!("cell ({}, {}, {}) is out of bounds for `{}`", coord.row, coord.col, coord.subcol, ds.id.as_str())));
            }
        }
        ensure_coords_outside_linked_regions(ds, coords.iter().copied(), "exclude")?;
        let mut notes_by_coord: BTreeMap<CellCoord, CellExclusionNote> =
            std::mem::take(&mut ds.exclusion_notes).into_iter().map(|entry| (entry.coord, entry)).collect();
        for &coord in &coords {
            ds.set_excluded(coord, true)?;
            notes_by_coord.insert(
                coord,
                CellExclusionNote { coord, reason_tag: p.reason_tag.clone(), note: note.clone(), timestamp_utc: timestamp_utc.clone() },
            );
        }
        ds.exclusion_notes = notes_by_coord.into_values().collect();
        Ok(coords.len())
    })?;
    let msg = format!("excluded {count} cell(s) with reason `{}`", p.reason_tag);
    Ok(recalc.outcome(
        "table.excludeCellsWithReason",
        &msg,
        json!({
            "sheet_id": sheet_id.as_str(),
            "count": count,
            "reason_tag": p.reason_tag,
            "note": note,
            "timestamp_utc": timestamp_utc,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 10. table.exclusionAuditReport
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExclusionAuditReportParams {
    /// Optional sheet ID to filter report.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
}

fn collect_sheet_exclusions(ds: &DataSheet, entries: &mut Vec<Value>, annotated_count: &mut usize) {
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            for (row, sub_cells) in xy.x_cells.iter().enumerate() {
                for (subcol, cell) in sub_cells.iter().enumerate() {
                    if cell.excluded {
                        entries.push(json!({
                            "sheet_id": ds.id.as_str(),
                            "sheet_title": ds.title,
                            "target": "x",
                            "row": row,
                            "col": Value::Null,
                            "subcol": subcol,
                            "coord": { "row": row, "subcol": subcol, "target": "x" },
                            "has_reason": false,
                            "reason_tag": Value::Null,
                            "note": Value::Null,
                            "timestamp_utc": Value::Null,
                        }));
                    }
                }
            }
        }
        TableArchetype::Survival(surv) => {
            for (row, cell) in surv.times.iter().enumerate() {
                if cell.excluded {
                    entries.push(json!({
                        "sheet_id": ds.id.as_str(),
                        "sheet_title": ds.title,
                        "target": "x",
                        "row": row,
                        "col": Value::Null,
                        "subcol": 0,
                        "coord": { "row": row, "subcol": 0, "target": "x" },
                        "has_reason": false,
                        "reason_tag": Value::Null,
                        "note": Value::Null,
                        "timestamp_utc": Value::Null,
                    }));
                }
            }
        }
        _ => {}
    }

    let rows = ds.archetype.row_count();
    let cols = ds.archetype.column_count();
    for row in 0..rows {
        for col in 0..cols {
            let subcols = column_subcolumn_count(&ds.archetype, col);
            for subcol in 0..subcols {
                let coord = CellCoord::new(row, col, subcol);
                if !ds.archetype.data_cell(coord).is_some_and(|cell| cell.excluded) {
                    continue;
                }
                let note_opt = ds.exclusion_note(coord);
                if note_opt.is_some() {
                    *annotated_count += 1;
                }
                entries.push(json!({
                    "sheet_id": ds.id.as_str(),
                    "sheet_title": ds.title,
                    "row": row,
                    "col": col,
                    "subcol": subcol,
                    "coord": { "row": row, "col": col, "subcol": subcol },
                    "has_reason": note_opt.is_some(),
                    "reason_tag": note_opt.map(|n| n.reason_tag.as_str()),
                    "note": note_opt.map(|n| n.note.as_str()),
                    "timestamp_utc": note_opt.map(|n| n.timestamp_utc.as_str()),
                }));
            }
        }
    }
}

pub(crate) fn exec_exclusion_audit_report(ctx: &mut Ctx<'_>, p: ExclusionAuditReportParams) -> Result<CommandOutcome, EngineError> {
    let target_id = p.sheet_id.as_deref().map(parse_sheet_id).transpose()?;
    let doc = ctx.session.document();
    let mut entries = Vec::new();
    let mut annotated_count = 0usize;

    if let Some(ref sid) = target_id {
        let ds = require_data_sheet(doc, sid)?;
        collect_sheet_exclusions(ds, &mut entries, &mut annotated_count);
    } else {
        for ds in &doc.data_sheets {
            collect_sheet_exclusions(ds, &mut entries, &mut annotated_count);
        }
    }

    let total_excluded = entries.len();
    Ok(CommandOutcome::read_only(
        "table.exclusionAuditReport",
        format!("audited {total_excluded} excluded cell(s)"),
        json!({
            "sheet_id": target_id.as_ref().map(SheetId::as_str),
            "total_excluded": total_excluded,
            "annotated_count": annotated_count,
            "unannotated_count": total_excluded - annotated_count,
            "exclusions": entries,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 11. table.clearCells
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClearCellsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Clear all data cells across the sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<bool>,
    /// When `all` is true, also clear X/time cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_x: Option<bool>,
    /// Detach live linked regions on this sheet (all regions unless `region_id` is supplied).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlink: Option<bool>,
    /// When `unlink` is true, detach only the linked region matching this identifier.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_id: Option<String>,
    #[serde(flatten)]
    pub bounds: FlatRangeBounds,
    /// List of cell coordinates to clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<CoordInput>>,
    /// Single cell coordinate `{ row, col, subcol? }`.
    #[schemars(with = "Option<FlatCoordInput>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord: Option<Box<CoordInput>>,
}

fn clear_all_cells_in_sheet(ds: &mut DataSheet, clear_x: bool) -> Result<usize, EngineError> {
    let rows = ds.archetype.row_count();
    let cols = ds.archetype.column_count();
    let mut cleared = 0usize;
    for r in 0..rows {
        if clear_x && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
            if let TableArchetype::Xy(xy) = &mut ds.archetype
                && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
            {
                if let Some(slot) = xy.x_cells.get_mut(r).and_then(|v| v.first_mut())
                    && slot.excluded
                {
                    slot.excluded = false;
                    cleared = cleared.saturating_add(1);
                }
            } else {
                let x_subcols = x_subcolumn_count(&ds.archetype);
                for s in 0..x_subcols {
                    ds.set_x_or_time_cell(r, s, Cell::empty())?;
                    cleared = cleared.saturating_add(1);
                }
            }
        }
        for c in 0..cols {
            let is_calc_mv = matches!(
                &ds.archetype,
                TableArchetype::MultipleVariables(mv)
                    if mv.variables.get(c).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }))
            );
            if is_calc_mv {
                continue;
            }
            let subcols = column_subcolumn_count(&ds.archetype, c);
            for s in 0..subcols {
                ds.set_cell(CellCoord::new(r, c, s), Cell::empty())?;
                cleared = cleared.saturating_add(1);
            }
        }
    }
    Ok(cleared)
}

pub(crate) fn exec_clear_cells(ctx: &mut Ctx<'_>, p: ClearCellsParams) -> Result<CommandOutcome, EngineError> {
    let range_opt = p.bounds.resolve_range()?;
    let raw_id = p.sheet_id.clone();

    let (id, cleared, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
        let unlink = p.unlink.unwrap_or(false);
        let target_region_id = p.region_id.as_deref();
        if unlink
            && let Some(rid) = target_region_id
            && !ds.linked_regions.iter().any(|r| r.id == rid)
        {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("linked region `{rid}` not found on `{}`", ds.id)));
        }
        let check_remaining_links = !unlink || target_region_id.is_some();
        let skip_region_id = if unlink { target_region_id } else { None };
        let mut cleared = 0usize;
        if p.all.unwrap_or(false) {
            if check_remaining_links && let Some(region) = ds.linked_regions.iter().find(|r| skip_region_id != Some(r.id.as_str())) {
                return Err(linked_region_conflict_error(&ds.id, region, "clear", None));
            }
            cleared = clear_all_cells_in_sheet(ds, p.clear_x.unwrap_or(false))?;
        } else if let Some(range) = range_opt {
            validate_cell_range_bounds(ds, range, false)?;
            ensure_mv_columns_editable(ds, range.start.col..=range.end.col)?;
            if check_remaining_links {
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        for s in range.start.subcol..=range.end.subcol {
                            ensure_coord_outside_linked_regions_except(ds, CellCoord::new(r, c, s), "clear", skip_region_id)?;
                        }
                    }
                }
            }
            for r in range.start.row..=range.end.row {
                for c in range.start.col..=range.end.col {
                    for s in range.start.subcol..=range.end.subcol {
                        ds.set_cell(CellCoord::new(r, c, s), Cell::empty())?;
                        cleared = cleared.saturating_add(1);
                    }
                }
            }
        } else if let Some(coords) = p.cells {
            let resolved: Vec<CellCoord> = coords.iter().map(CoordInput::resolve).collect::<Result<_, _>>()?;
            ensure_mv_columns_editable(ds, resolved.iter().map(|c| c.col))?;
            if check_remaining_links {
                for coord in resolved.iter().copied() {
                    ensure_coord_outside_linked_regions_except(ds, coord, "clear", skip_region_id)?;
                }
            }
            for coord in resolved {
                ds.set_cell(coord, Cell::empty())?;
                cleared = cleared.saturating_add(1);
            }
        } else {
            let coord = CoordInput { coord: p.coord, row: p.bounds.row, col: p.bounds.col, subcol: p.bounds.subcol }.resolve()?;
            ensure_mv_columns_editable(ds, std::iter::once(coord.col))?;
            if check_remaining_links {
                ensure_coord_outside_linked_regions_except(ds, coord, "clear", skip_region_id)?;
            }
            ds.set_cell(coord, Cell::empty())?;
            cleared = 1;
        }

        if unlink {
            match target_region_id {
                Some(rid) => ds.linked_regions.retain(|r| r.id != rid),
                None => ds.linked_regions.clear(),
            }
        }
        Ok(cleared)
    })?;
    Ok(recalc.outcome(
        "table.clearCells",
        "cleared cells",
        json!({
            "sheet_id": id.as_str(),
            "cleared_count": cleared,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 11b. table.insertRows & table.insertColumn
// ---------------------------------------------------------------------------

/// Parameters for `table.insertRows`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertRowsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based row index at which blank rows are inserted (defaults to appending at the end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_row: Option<usize>,
    /// Number of blank rows to insert (`>= 1`, default `1`).
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
}

/// Parameters for `table.insertColumn`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertColumnParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based column index at which to insert (defaults to appending at the end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_col: Option<usize>,
    /// Optional header title for the inserted column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional role when inserting into a MultipleVariables table (`continuous`, `categorical`, `label`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

fn grow_archetype_rows(ds: &mut DataSheet, new_rows: usize) -> Result<(), DocError> {
    let cur_rows = ds.archetype.row_count();
    if new_rows <= cur_rows {
        return Ok(());
    }
    match &mut ds.archetype {
        TableArchetype::Xy(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            let x_subs = if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) {
                t.x_cells.first().map_or(0, Vec::len)
            } else {
                t.x_mode.subcolumn_count()
            };
            t.x_cells.resize_with(new_rows, || vec![Cell::empty(); x_subs]);
            let y_subs = t.y_subcolumn_mode.subcolumn_count();
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, y_subs)?;
            }
        }
        TableArchetype::Column(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, subs)?;
            }
        }
        TableArchetype::Grouped(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            if let Some(spacing) = &mut t.row_numeric_spacing {
                spacing.resize_with(new_rows, || None);
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, subs)?;
            }
        }
        TableArchetype::Contingency(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, 1)?;
            }
        }
        TableArchetype::Survival(t) => {
            t.times.resize_with(new_rows, Cell::empty);
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            for cohort in &mut t.cohorts {
                cohort.ensure_rows(new_rows, 1)?;
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            if !t.slice_labels.is_empty() {
                t.slice_labels.resize_with(new_rows, String::new);
            }
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, 1)?;
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if !mv.row_titles.is_empty() {
                mv.row_titles.resize_with(new_rows, String::new);
            }
            for var in &mut mv.variables {
                var.cells.resize_with(new_rows, Cell::empty);
            }
        }
        TableArchetype::Nested(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            for grp in &mut t.groups {
                let units = grp.biological_unit_count();
                grp.cells.resize_with(new_rows, || vec![Cell::empty(); units]);
            }
        }
    }
    Ok(())
}

fn per_row_slot_stride(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(t) => {
            let x_w = t.x_cells.first().map_or(0, Vec::len);
            x_w.saturating_add(t.data_sets.len().saturating_mul(t.y_subcolumn_mode.subcolumn_count()))
        }
        TableArchetype::Column(t) => t.data_sets.len().saturating_mul(t.subcolumn_mode.subcolumn_count()),
        TableArchetype::Grouped(t) => t.data_sets.len().saturating_mul(t.subcolumn_mode.subcolumn_count()),
        TableArchetype::Contingency(t) => t.data_sets.len(),
        TableArchetype::Survival(t) => t.cohorts.len().saturating_add(1),
        TableArchetype::PartsOfWhole(t) => t.data_sets.len(),
        TableArchetype::MultipleVariables(mv) => mv.variables.len(),
        TableArchetype::Nested(t) => t.groups.iter().map(curvebook_doc::NestedGroupColumn::biological_unit_count).sum(),
    }
}

pub(super) fn validate_outbound_live_links_on_insert_rows(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    start_row: usize,
) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == *source_sheet_id
            {
                let min_row = range.start.row.min(range.end.row);
                let max_row = range.start.row.max(range.end.row);
                if min_row < start_row && start_row <= max_row {
                    return Err(bad_input(format!(
                        "cannot insert rows inside the middle of live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Insert rows before or after the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && min_row >= start_row {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn shift_outbound_live_links_on_insert_rows(doc: &mut ProjectDocument, source_sheet_id: &SheetId, start_row: usize, count: usize) {
    for other in &mut doc.data_sheets {
        for region in &mut other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source
                && *sheet_id == *source_sheet_id
                && range.start.row.min(range.end.row) >= start_row
            {
                range.start.row = range.start.row.saturating_add(count);
                range.end.row = range.end.row.saturating_add(count);
            }
        }
    }
}

pub(super) fn remap_after_insert_rows(doc: &mut ProjectDocument, source_sheet_id: &SheetId, start_row: usize, count: usize) {
    shift_outbound_live_links_on_insert_rows(doc, source_sheet_id, start_row, count);
    shift_point_overrides_on_insert_rows(doc, source_sheet_id, start_row, count);
}

fn remap_after_insert_columns(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    insert_idx: usize,
    existing_cols: usize,
) -> Result<(), EngineError> {
    if insert_idx >= existing_cols {
        return Ok(());
    }
    let ds = require_unfrozen_data_sheet_mut(doc, target_sheet_id)?;
    for note in &mut ds.exclusion_notes {
        if note.coord.col >= insert_idx {
            note.coord.col = note.coord.col.saturating_add(1);
        }
    }
    for origin in &mut ds.plate_well_origins {
        if origin.coord.col >= insert_idx {
            origin.coord.col = origin.coord.col.saturating_add(1);
        }
    }
    for region in &mut ds.linked_regions {
        if region.target_range.start.col >= insert_idx {
            region.target_range.start.col = region.target_range.start.col.saturating_add(1);
        }
        if region.target_range.end.col >= insert_idx {
            region.target_range.end.col = region.target_range.end.col.saturating_add(1);
        }
        if region.spec.placement.anchor.col >= insert_idx {
            region.spec.placement.anchor.col = region.spec.placement.anchor.col.saturating_add(1);
        }
        if let Some(coords) = &mut region.owned_cells {
            for coord in coords {
                if coord.col >= insert_idx {
                    coord.col = coord.col.saturating_add(1);
                }
            }
        }
    }
    shift_outbound_live_links_on_insert_column(doc, target_sheet_id, insert_idx);
    convert::remap_dependents_on_insert_column(doc, target_sheet_id, table_kind, insert_idx, existing_cols);
    Ok(())
}

fn validate_outbound_live_links_on_insert_column(doc: &ProjectDocument, source_sheet_id: &SheetId, insert_idx: usize) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == *source_sheet_id
            {
                let min_col = range.start.col.min(range.end.col);
                let max_col = range.start.col.max(range.end.col);
                if min_col < insert_idx && insert_idx <= max_col {
                    return Err(bad_input(format!(
                        "cannot insert a column inside the middle of live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Insert the column before or after the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && min_col >= insert_idx {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

fn shift_outbound_live_links_on_insert_column(doc: &mut ProjectDocument, source_sheet_id: &SheetId, insert_idx: usize) {
    for other in &mut doc.data_sheets {
        for region in &mut other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source
                && *sheet_id == *source_sheet_id
                && range.start.col.min(range.end.col) >= insert_idx
            {
                range.start.col = range.start.col.saturating_add(1);
                range.end.col = range.end.col.saturating_add(1);
            }
        }
    }
}

struct PendingMvInsertFormulaRewrites {
    calc_var_rewrites: Vec<(usize, String)>,
    result_filter_rewrites: Vec<(usize, String)>,
    result_derived_rewrites: Vec<(usize, usize, String)>,
}

fn apply_mv_insert_formula_rewrites(doc: &mut ProjectDocument, sheet_id: &SheetId, rewrites: PendingMvInsertFormulaRewrites) {
    if let Some(ds) = doc.data_sheet_mut(sheet_id)
        && let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
    {
        for (dest_idx, new_formula) in rewrites.calc_var_rewrites {
            if let Some(var) = mv.variables.get_mut(dest_idx)
                && let VariableSource::Calculated { formula } = &mut var.source
            {
                *formula = new_formula;
            }
        }
    }
    for (rs_idx, new_formula) in rewrites.result_filter_rewrites {
        if let Some(rs) = doc.result_sheets.get_mut(rs_idx)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, .. }) = &mut rs.analysis.kind
        {
            *filter_formula = Some(new_formula);
        }
    }
    for (rs_idx, dc_idx, new_formula) in rewrites.result_derived_rewrites {
        if let Some(rs) = doc.result_sheets.get_mut(rs_idx)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { derived_columns, .. }) = &mut rs.analysis.kind
            && let Some(dc) = derived_columns.get_mut(dc_idx)
        {
            dc.formula = new_formula;
        }
    }
}

fn validate_mv_insert_column_no_role_conflict(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    old_titles: &[String],
    insert_idx: usize,
    inserted_title: &str,
) -> Result<(), EngineError> {
    let clamped_idx = insert_idx.min(old_titles.len());
    let mut new_titles = Vec::with_capacity(old_titles.len().saturating_add(1));
    new_titles.extend_from_slice(old_titles.get(..clamped_idx).unwrap_or(&[]));
    new_titles.push(inserted_title.to_owned());
    new_titles.extend_from_slice(old_titles.get(clamped_idx..).unwrap_or(&[]));

    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { derived_columns, roles: Some(bindings), .. }) =
                &rs.analysis.kind
        {
            for (_, col_ref) in bindings.iter_refs() {
                if let ExtractColumnRef::Name(role_name) = col_ref
                    && !is_derived_extract_role(role_name, derived_columns, old_titles)
                    && let Some(orig_col) = resolve_mv_role_title_index(old_titles, role_name)
                {
                    let expected_new_col = if orig_col >= clamped_idx { orig_col.saturating_add(1) } else { orig_col };
                    let after_col = resolve_mv_role_title_index(&new_titles, role_name);
                    if after_col != Some(expected_new_col) {
                        let msg = match after_col {
                            Some(other_col) => format!(
                                "inserting variable `{}` at column {clamped_idx} would silently rebind Extract & Rearrange role `{}` from column {orig_col} to column {other_col}",
                                inserted_title.trim(),
                                role_name.trim(),
                            ),
                            None => format!(
                                "inserting variable `{}` at column {clamped_idx} would make Extract & Rearrange role `{}` ambiguous",
                                inserted_title.trim(),
                                role_name.trim(),
                            ),
                        };
                        return Err(EngineError::with_code(ErrorCode::Conflict, msg).with_remediation(
                            "Choose a variable title that does not shadow or collide with active Extract & Rearrange role bindings.",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn plan_mv_formula_rewrites_on_insert_column(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    mv: &MultipleVariablesTable,
    insert_idx: usize,
    inserted_title: &str,
) -> Result<PendingMvInsertFormulaRewrites, EngineError> {
    let old_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
    validate_mv_insert_column_no_role_conflict(doc, sheet_id, &old_titles, insert_idx, inserted_title)?;
    let mut calc_var_rewrites = Vec::new();
    for (var_idx, var) in mv.variables.iter().enumerate() {
        if let VariableSource::Calculated { formula } = &var.source {
            let rewritten = curvebook_transform::formula::rewrite_formula_on_mv_insert_column(formula, &old_titles, insert_idx, inserted_title)
                .map_err(|msg| {
                    EngineError::with_code(ErrorCode::Conflict, msg)
                        .with_remediation("Choose a variable title that does not shadow existing calculated-column references.")
                })?;
            if let Some(new_formula) = rewritten {
                let dest_idx = if var_idx >= insert_idx { var_idx.saturating_add(1) } else { var_idx };
                calc_var_rewrites.push((dest_idx, new_formula));
            }
        }
    }
    let mut result_filter_rewrites = Vec::new();
    let mut result_derived_rewrites = Vec::new();
    for (rs_idx, rs) in doc.result_sheets.iter().enumerate() {
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) = &rs.analysis.kind
        {
            if let Some(f) = filter_formula.as_deref() {
                let rewritten = curvebook_transform::formula::rewrite_formula_on_mv_insert_column(f, &old_titles, insert_idx, inserted_title)
                    .map_err(|msg| {
                        EngineError::with_code(ErrorCode::Conflict, msg)
                            .with_remediation("Choose a variable title that does not shadow Select & Transform formula references.")
                    })?;
                if let Some(new_formula) = rewritten {
                    result_filter_rewrites.push((rs_idx, new_formula));
                }
            }
            for (dc_idx, dc) in derived_columns.iter().enumerate() {
                let rewritten =
                    curvebook_transform::formula::rewrite_formula_on_mv_insert_column(&dc.formula, &old_titles, insert_idx, inserted_title).map_err(
                        |msg| {
                            EngineError::with_code(ErrorCode::Conflict, msg)
                                .with_remediation("Choose a variable title that does not shadow Select & Transform formula references.")
                        },
                    )?;
                if let Some(new_formula) = rewritten {
                    result_derived_rewrites.push((rs_idx, dc_idx, new_formula));
                }
            }
        }
    }
    Ok(PendingMvInsertFormulaRewrites { calc_var_rewrites, result_filter_rewrites, result_derived_rewrites })
}

pub(crate) fn exec_insert_rows(ctx: &mut Ctx<'_>, p: InsertRowsParams) -> Result<CommandOutcome, EngineError> {
    let count = p.count.unwrap_or(1);
    if count == 0 {
        return Err(bad_input("`count` must be >= 1").with_details(json!({ "pointer": "/count" })));
    }
    let raw_id = p.sheet_id.clone();
    let at_row_opt = p.at_row;
    let (id, (start_row, new_rows), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let info_snapshot = doc.info_sheets.first().cloned();
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
        let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
        let (existing_rows, start_row, new_rows) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let existing_rows = ds.archetype.row_count();
            let start_row = at_row_opt.unwrap_or(existing_rows);
            if start_row > existing_rows {
                return Err(bad_input(format!("`at_row` ({start_row}) exceeds table row count ({existing_rows})"))
                    .with_remediation("Supply `at_row <= row_count` or omit `at_row` to append rows at the end.")
                    .with_details(json!({ "pointer": "/at_row" })));
            }
            if start_row < existing_rows
                && ds.linked_regions.iter().any(|r| r.target_range.start.row < start_row && start_row <= r.target_range.end.row)
            {
                return Err(bad_input("cannot insert rows inside the middle of a live linked range")
                    .with_remediation("Insert rows before or after the linked range, or unlink the range first."));
            }
            let new_rows =
                existing_rows.checked_add(count).ok_or_else(|| bad_input("row count overflow").with_details(json!({ "pointer": "/count" })))?;
            validate_rows(new_rows)?;
            let added_slots = count.checked_mul(per_row_slot_stride(&ds.archetype)).unwrap_or(MAX_PROJECT_CELLS + 1);
            let next_sheet_slots = cur_slots.saturating_add(added_slots);
            if next_sheet_slots > MAX_SHEET_CELLS {
                return Err(DocError::TooManyCells { count: next_sheet_slots, max: MAX_SHEET_CELLS }.into());
            }
            validate_project_cells(other_cells, next_sheet_slots)?;
            (existing_rows, start_row, new_rows)
        };
        if start_row < existing_rows {
            validate_outbound_live_links_on_insert_rows(doc, id, start_row)?;
        }

        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        grow_archetype_rows(ds, new_rows)?;
        if start_row < existing_rows {
            ds.shift_rows_down(start_row, count, existing_rows);
        }
        if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
            evaluate_data_sheet_calculated_variables(ds, info_snapshot.as_ref())?;
        }
        if start_row < existing_rows {
            remap_after_insert_rows(doc, id, start_row, count);
        }
        Ok((start_row, new_rows))
    })?;
    Ok(recalc.outcome(
        "table.insertRows",
        "inserted rows",
        json!({
            "sheet_id": id.as_str(),
            "at_row": start_row,
            "rows_inserted": count,
            "row_count": new_rows,
        }),
    ))
}

pub(crate) fn exec_insert_column(ctx: &mut Ctx<'_>, p: InsertColumnParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let at_col_opt = p.at_col;
    let requested_title = p.title.clone();
    let requested_role = match p.role.as_deref() {
        Some(raw) => {
            let parsed = parse_variable_role(raw)?;
            if parsed == VariableRole::Calculated {
                return Err(bad_input("cannot assign role `Calculated` directly on `table.insertColumn`; use `table.setCalculatedVariable`")
                    .with_remediation("Choose `continuous`, `categorical`, or `label`, or use `table.setCalculatedVariable`.")
                    .with_details(json!({ "pointer": "/role" })));
            }
            Some(parsed)
        }
        None => None,
    };
    if let Some(ref title) = requested_title {
        validate_title(title)?;
    }

    let (id, (insert_idx, resolved_title, new_col_count), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
        let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
        let (table_kind, existing_cols, insert_idx, next_cols, row_count, title) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let table_kind = ds.kind();
            let existing_cols = ds.archetype.column_count();
            let insert_idx = at_col_opt.unwrap_or(existing_cols);
            if insert_idx > existing_cols {
                return Err(bad_input(format!("`at_col` ({insert_idx}) exceeds column count ({existing_cols})"))
                    .with_remediation("Supply `at_col <= column_count` or omit `at_col` to append at the end.")
                    .with_details(json!({ "pointer": "/at_col" })));
            }
            if requested_role.is_some() && !matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
                return Err(bad_input("`role` is only supported on MultipleVariables tables")
                    .with_remediation("Omit `role` or target a MultipleVariables data sheet.")
                    .with_details(json!({ "pointer": "/role" })));
            }
            if insert_idx < existing_cols
                && ds.linked_regions.iter().any(|r| r.target_range.start.col < insert_idx && insert_idx <= r.target_range.end.col)
            {
                return Err(bad_input("cannot insert a column inside the middle of a live linked range")
                    .with_remediation("Insert the column before or after the linked range, or unlink it first."));
            }
            let next_cols = existing_cols.saturating_add(1);
            curvebook_doc::validate_data_sets(next_cols)?;

            let row_count = ds.archetype.row_count();
            let added_slots = match &ds.archetype {
                TableArchetype::Xy(t) => row_count.saturating_mul(t.y_subcolumn_mode.subcolumn_count()),
                TableArchetype::Column(t) => row_count.saturating_mul(t.subcolumn_mode.subcolumn_count()),
                TableArchetype::Grouped(t) => row_count.saturating_mul(t.subcolumn_mode.subcolumn_count()),
                TableArchetype::Nested(t) => {
                    row_count.saturating_mul(t.groups.first().map_or(2, curvebook_doc::NestedGroupColumn::biological_unit_count))
                }
                TableArchetype::Contingency(_)
                | TableArchetype::Survival(_)
                | TableArchetype::PartsOfWhole(_)
                | TableArchetype::MultipleVariables(_) => row_count,
            };
            let next_sheet_slots = cur_slots.saturating_add(added_slots);
            if next_sheet_slots > MAX_SHEET_CELLS {
                return Err(DocError::TooManyCells { count: next_sheet_slots, max: MAX_SHEET_CELLS }.into());
            }
            validate_project_cells(other_cells, next_sheet_slots)?;

            let default_label = if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
                format!("Variable {}", default_column_label(existing_cols))
            } else {
                default_column_label(existing_cols)
            };
            let title = requested_title.unwrap_or(default_label);
            validate_title(&title)?;
            (table_kind, existing_cols, insert_idx, next_cols, row_count, title)
        };
        if insert_idx < existing_cols {
            validate_outbound_live_links_on_insert_column(doc, id, insert_idx)?;
        }
        let pending_mv_rewrites = if let Some(ds) = doc.data_sheet(id)
            && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
        {
            Some(plan_mv_formula_rewrites_on_insert_column(doc, id, mv, insert_idx, &title)?)
        } else {
            None
        };

        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        match &mut ds.archetype {
            TableArchetype::Xy(t) => {
                let col = DataSetColumn::new(title.clone(), row_count, t.y_subcolumn_mode.subcolumn_count())?;
                t.data_sets.insert(insert_idx, col);
            }
            TableArchetype::Column(t) => {
                let col = DataSetColumn::new(title.clone(), row_count, t.subcolumn_mode.subcolumn_count())?;
                t.data_sets.insert(insert_idx, col);
            }
            TableArchetype::Grouped(t) => {
                let col = DataSetColumn::new(title.clone(), row_count, t.subcolumn_mode.subcolumn_count())?;
                t.data_sets.insert(insert_idx, col);
            }
            TableArchetype::Contingency(t) => {
                let col = DataSetColumn::new(title.clone(), row_count, 1)?;
                t.data_sets.insert(insert_idx, col);
            }
            TableArchetype::PartsOfWhole(t) => {
                let col = DataSetColumn::new(title.clone(), row_count, 1)?;
                t.data_sets.insert(insert_idx, col);
            }
            TableArchetype::Survival(t) => {
                let col = DataSetColumn::new(title.clone(), row_count, 1)?;
                t.cohorts.insert(insert_idx, col);
            }
            TableArchetype::MultipleVariables(mv) => {
                let mut col = VariableColumn::new(title.clone(), row_count)?;
                if let Some(role) = requested_role {
                    col.role = role;
                }
                mv.variables.insert(insert_idx, col);
            }
            TableArchetype::Nested(t) => {
                let units = t.groups.first().map_or(2, curvebook_doc::NestedGroupColumn::biological_unit_count);
                let grp = curvebook_doc::NestedGroupColumn::new(title.clone(), units, row_count)?;
                t.groups.insert(insert_idx, grp);
            }
        }

        if let Some(rewrites) = pending_mv_rewrites {
            apply_mv_insert_formula_rewrites(doc, id, rewrites);
        }

        if insert_idx < existing_cols {
            remap_after_insert_columns(doc, id, table_kind, insert_idx, existing_cols)?;
        } else {
            let updated_ds = doc.data_sheet(id).cloned();
            if let Some(updated_ds) = updated_ds {
                let default_spec = GraphSpec::default_for_data_sheet(&updated_ds);
                for g in &mut doc.graph_sheets {
                    if g.spec.primary_source_sheet_id == *id
                        && matches!(g.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Survival)
                        && g.spec.series.len() == existing_cols
                        && g.spec.series.iter().enumerate().all(|(i, s)| s.data_set_index == i)
                        && let Some(new_series) = default_spec.series.get(existing_cols..next_cols)
                    {
                        g.spec.series.extend(new_series.iter().cloned());
                    }
                }
            }
        }
        Ok((insert_idx, title, next_cols))
    })?;
    Ok(recalc.outcome(
        "table.insertColumn",
        "inserted column",
        json!({
            "sheet_id": id.as_str(),
            "at_col": insert_idx,
            "title": resolved_title,
            "column_count": new_col_count,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 12. table.paste
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PlacementFields {
    /// Target anchor coordinate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<FlexibleCoordInput>,
    /// Anchor row index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Anchor column index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Anchor subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
    /// Placement mode: overwrite, insert_rows, append_rows, append_columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Propagate source titles to target headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propagate_title_header: Option<bool>,
    /// Skip empty runs when placing cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_contiguous_blanks: Option<bool>,
    /// Transpose rows and columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<bool>,
}

impl PlacementFields {
    fn resolve_anchor(&self) -> CellCoord {
        if let Some(a) = &self.anchor {
            return a.resolve();
        }
        CellCoord::new(self.start_row.unwrap_or(0), self.start_col.unwrap_or(0), self.start_subcol.unwrap_or(0))
    }

    fn to_placement_spec(&self, default_propagate: bool) -> Result<ImportPlacementSpec, EngineError> {
        let transpose = self.transpose.unwrap_or(false);
        Ok(ImportPlacementSpec {
            mode: parse_placement_mode(self.mode.as_deref().unwrap_or("overwrite"))?,
            anchor: self.resolve_anchor(),
            propagate_title_header: self.propagate_title_header.unwrap_or(default_propagate),
            skip_contiguous_blanks: self.skip_contiguous_blanks.unwrap_or(false),
            transpose,
            ..ImportPlacementSpec::default()
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PasteParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Delimited clipboard text (TSV/CSV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 2D array of pasted cell values.
    #[schemars(with = "Option<Vec<Vec<CellValueSchema>>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Infer European comma decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Optional import filter specification.
    #[schemars(with = "Option<ImportFilterSchema>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Value>,
    #[serde(flatten)]
    pub placement: PlacementFields,
}

fn parse_2d_rows_as_grid(rows_arr: &[Vec<Value>], decimal_separator: char, parse_asterisk_exclusions: bool) -> Result<Vec<Vec<Cell>>, EngineError> {
    let mut grid = Vec::with_capacity(rows_arr.len());
    for row_cells in rows_arr {
        let mut row = Vec::with_capacity(row_cells.len());
        for cell_val in row_cells {
            row.push(parse_cell_value_with_options(cell_val, decimal_separator, parse_asterisk_exclusions)?);
        }
        grid.push(row);
    }
    Ok(grid)
}

fn apply_paste_payload(
    ds: &mut DataSheet,
    spec: &ImportLinkSpec,
    payload: ImportSourcePayload<'_>,
    opts: &ImportPipelineOptions,
    other_project_cells: usize,
) -> Result<ImportPipelineReport, EngineError> {
    let has_calc_mv = matches!(
        &ds.archetype,
        TableArchetype::MultipleVariables(mv) if mv.variables.iter().any(|v| matches!(v.source, VariableSource::Calculated { .. }))
    );
    let needs_budget_stage = other_project_cells > MAX_PROJECT_CELLS.saturating_sub(MAX_SHEET_CELLS);
    if !has_calc_mv && ds.linked_regions.is_empty() && !needs_budget_stage {
        let report = apply_import_link_pipeline(ds, spec, payload, opts, None)?;
        ds.prune_stale_exclusion_notes();
        ds.prune_stale_plate_well_origins();
        return Ok(report);
    }
    let mut staged = ds.clone();
    let report = apply_import_link_pipeline(&mut staged, spec, payload, opts, None)?;
    staged.prune_stale_exclusion_notes();
    staged.prune_stale_plate_well_origins();
    validate_project_cells(other_project_cells, staged.archetype.allocated_cell_slots())?;
    if has_calc_mv {
        ensure_mv_edit_preserves_calculated(ds, &staged, report.cols_placed, report.target_range)?;
    }
    if report.rows_placed > 0 && report.cols_placed > 0 {
        ensure_range_outside_linked_regions(ds, report.target_range, "paste")?;
    }
    if matches!(spec.placement.mode, curvebook_doc::PlacementMode::InsertRows) && report.rows_placed > 0 {
        ensure_insert_rows_does_not_split_linked_regions(ds, spec.placement.anchor.row)?;
    }
    *ds = staged;
    Ok(report)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PasteTransposePlacementFields {
    /// Target anchor coordinate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<FlexibleCoordInput>,
    /// Anchor row index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Anchor column index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Anchor subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
    /// Placement mode: overwrite, insert_rows, append_rows, append_columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Propagate source titles to target headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propagate_title_header: Option<bool>,
    /// Skip empty runs when placing cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_contiguous_blanks: Option<bool>,
}

impl PasteTransposePlacementFields {
    fn into_transposed_placement(self) -> PlacementFields {
        PlacementFields {
            anchor: self.anchor,
            start_row: self.start_row,
            start_col: self.start_col,
            start_subcol: self.start_subcol,
            mode: self.mode,
            propagate_title_header: self.propagate_title_header,
            skip_contiguous_blanks: self.skip_contiguous_blanks,
            transpose: Some(true),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PasteTransposeParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Delimited clipboard text (TSV/CSV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 2D array of pasted cell values.
    #[schemars(with = "Option<Vec<Vec<CellValueSchema>>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Infer European comma decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Optional import filter specification.
    #[schemars(with = "Option<ImportFilterSchema>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Value>,
    #[serde(flatten)]
    pub placement: PasteTransposePlacementFields,
}

fn run_paste_common(ctx: &mut Ctx<'_>, command_id: &'static str, p: PasteParams, force_transposed: bool) -> Result<CommandOutcome, EngineError> {
    let filter = parse_import_filter_val(p.filter.as_ref())?;
    let mut placement = p.placement.to_placement_spec(false)?;
    if force_transposed {
        placement.transpose = true;
    }
    let spec = ImportLinkSpec { source: LinkSource::Clipboard, filter, placement };
    let raw_id = p.sheet_id.clone();

    let (id, report, recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, true, |doc, id| {
        let existing_rows_before = doc.data_sheet(id).map_or(0, |d| d.archetype.row_count());
        let other_project_cells = doc.total_allocated_cells()?.saturating_sub(doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots()));
        let outbound_insert_check = if spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before {
            validate_outbound_live_links_on_insert_rows(doc, id, spec.placement.anchor.row)
        } else {
            Ok(())
        };
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        let prev_ds_for_rollback = outbound_insert_check.is_err().then(|| ds.clone());
        let old_cols = ds.archetype.column_count();
        let existing_links = ds.linked_regions.len();
        let opts = ImportPipelineOptions::default();

        let report = if let Some(text) = p.text.as_deref() {
            let delimiter = resolve_delimiter(p.delimiter.as_deref(), text)?;
            let decimal_separator = resolve_decimal_char(p.decimal_separator.as_deref(), p.normalize_decimal.unwrap_or(false), text, delimiter)?;
            let payload = ImportSourcePayload::DelimitedText { text, delimiter, decimal_separator };
            apply_paste_payload(ds, &spec, payload, &opts, other_project_cells)?
        } else if let Some(rows_arr) = p.rows.as_ref() {
            let dec = parse_explicit_decimal_opt(p.decimal_separator.as_deref())?.unwrap_or('.');
            let grid = parse_2d_rows_as_grid(rows_arr, dec, spec.filter.parse_asterisk_exclusions)?;
            let payload = ImportSourcePayload::TypedGrid(&grid);
            apply_paste_payload(ds, &spec, payload, &opts, other_project_cells)?
        } else {
            return Err(
                bad_input(format!("{command_id} requires `text` or `rows`")).with_remediation("Supply delimited `text` or a 2D `rows` array.")
            );
        };

        if let Err(err) = outbound_insert_check
            && report.rows_placed > 0
        {
            if let Some(prev) = prev_ds_for_rollback {
                *ds = prev;
            }
            return Err(err);
        }

        ds.linked_regions.truncate(existing_links);
        let new_cols = ds.archetype.column_count();
        let appended_ds = (spec.placement.mode == PlacementMode::AppendColumns && new_cols > old_cols).then(|| ds.clone());
        if let Some(updated_ds) = appended_ds {
            let default_spec = GraphSpec::default_for_data_sheet(&updated_ds);
            for g in &mut doc.graph_sheets {
                if g.spec.primary_source_sheet_id == *id
                    && matches!(g.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Survival)
                    && g.spec.series.len() == old_cols
                    && g.spec.series.iter().enumerate().all(|(i, s)| s.data_set_index == i)
                    && let Some(new_series) = default_spec.series.get(old_cols..new_cols)
                {
                    g.spec.series.extend(new_series.iter().cloned());
                }
            }
        }
        if spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before && report.rows_placed > 0 {
            remap_after_insert_rows(doc, id, spec.placement.anchor.row, report.rows_placed);
        }
        Ok(report)
    })?;
    let payload = if force_transposed {
        json!({
            "sheet_id": id.as_str(),
            "rows_placed": report.rows_placed,
            "cols_placed": report.cols_placed,
            "target_range": &report.target_range,
            "transposed": true,
        })
    } else {
        json!({
            "sheet_id": id.as_str(),
            "rows_placed": report.rows_placed,
            "cols_placed": report.cols_placed,
            "target_range": &report.target_range,
        })
    };
    let message = if force_transposed { "pasted transposed table data" } else { "pasted table data" };
    Ok(recalc.outcome(command_id, message, payload))
}

pub(crate) fn exec_paste(ctx: &mut Ctx<'_>, p: PasteParams) -> Result<CommandOutcome, EngineError> {
    run_paste_common(ctx, "table.paste", p, false)
}

pub(crate) fn exec_paste_transpose(ctx: &mut Ctx<'_>, p: PasteTransposeParams) -> Result<CommandOutcome, EngineError> {
    let paste_params = PasteParams {
        sheet_id: p.sheet_id,
        text: p.text,
        rows: p.rows,
        delimiter: p.delimiter,
        decimal_separator: p.decimal_separator,
        normalize_decimal: p.normalize_decimal,
        filter: p.filter,
        placement: p.placement.into_transposed_placement(),
    };
    run_paste_common(ctx, "table.pasteTranspose", paste_params, true)
}

// ---------------------------------------------------------------------------
// 12b. table.sortRows
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SortRowsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Sort key source: `column` (default), `x`, or `row_title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Zero-based data column index when `by` is `column` (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Optional zero-based subcolumn index (omit on multi-replicate columns to sort by mean of finite cells; uses subcol 0 on pre-summarized modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Sort direction: `asc` (default) or `desc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// Placement of empty or NaN sort keys: `last` (default) or `first`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_placement: Option<String>,
    /// Optional inclusive zero-based start row of the range to sort (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_start: Option<usize>,
    /// Optional inclusive zero-based end row of the range to sort (default last row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_end: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortTarget {
    Column,
    X,
    RowTitle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmptyPlacement {
    Last,
    First,
}

#[derive(Debug, Clone)]
enum SortKey {
    Empty,
    Number(f64),
    Text(String),
}

fn parse_sort_target(raw: Option<&str>) -> Result<SortTarget, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("column") => Ok(SortTarget::Column),
        Some("x") => Ok(SortTarget::X),
        Some("row_title") => Ok(SortTarget::RowTitle),
        Some(other) => Err(bad_input_ptr("/by", format!("unsupported sort `by` target `{other}` (expected `column`, `x`, or `row_title`)"))
            .with_remediation("Use `column`, `x`, or `row_title`.")),
    }
}

fn parse_sort_direction(raw: Option<&str>) -> Result<SortDirection, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("asc" | "ascending") => Ok(SortDirection::Asc),
        Some("desc" | "descending") => Ok(SortDirection::Desc),
        Some(other) => Err(bad_input_ptr("/direction", format!("unsupported sort `direction` `{other}` (expected `asc` or `desc`)"))
            .with_remediation("Use `asc` or `desc`.")),
    }
}

fn parse_empty_placement(raw: Option<&str>) -> Result<EmptyPlacement, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("last") => Ok(EmptyPlacement::Last),
        Some("first") => Ok(EmptyPlacement::First),
        Some(other) => Err(bad_input_ptr("/empty_placement", format!("unsupported `empty_placement` `{other}` (expected `last` or `first`)"))
            .with_remediation("Use `last` or `first`.")),
    }
}

fn validate_sort_target(
    ds: &DataSheet,
    target: SortTarget,
    col: Option<usize>,
    subcol: Option<usize>,
) -> Result<(usize, Option<usize>), EngineError> {
    match target {
        SortTarget::RowTitle => Ok((0, None)),
        SortTarget::X => {
            if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
                return Err(bad_input_ptr("/by", "sorting by `x` requires an XY or Survival data sheet")
                    .with_remediation("Use `by: \"column\"` or `by: \"row_title\"` on this table archetype."));
            }
            if col.is_some_and(|c| c != 0) {
                return Err(bad_input_ptr("/col", "`col` must be omitted or 0 when sorting by `x`"));
            }
            let width = match &ds.archetype {
                TableArchetype::Xy(xy) => match &xy.x_mode {
                    XColumnMode::GeneratedSequence { .. } => 1,
                    _ => xy.x_mode.subcolumn_count().max(1),
                },
                TableArchetype::Survival(_) => 1,
                _ => 0,
            };
            if let Some(sc) = subcol
                && sc >= width
            {
                return Err(bad_input_ptr("/subcol", format!("X/time subcolumn {sc} out of range (width {width})")));
            }
            Ok((0, subcol))
        }
        SortTarget::Column => {
            let col_idx = col.unwrap_or(0);
            let cols = ds.archetype.column_count();
            if col_idx >= cols {
                return Err(bad_input_ptr("/col", format!("column {col_idx} out of range (column count {cols})")));
            }
            let width = column_subcolumn_count(&ds.archetype, col_idx);
            if let Some(sc) = subcol
                && sc >= width
            {
                return Err(bad_input_ptr("/subcol", format!("subcolumn {sc} out of range on column {col_idx} (width {width})")));
            }
            Ok((col_idx, subcol))
        }
    }
}

fn resolve_sort_row_bounds(total_rows: usize, row_start: Option<usize>, row_end: Option<usize>) -> Result<Option<(usize, usize)>, EngineError> {
    if total_rows == 0 {
        if row_start.is_some() {
            return Err(bad_input_ptr("/row_start", "row_start out of bounds for empty table"));
        }
        if row_end.is_some() {
            return Err(bad_input_ptr("/row_end", "row_end out of bounds for empty table"));
        }
        return Ok(None);
    }
    let start = row_start.unwrap_or(0);
    let end = row_end.unwrap_or(total_rows - 1);
    if start >= total_rows {
        return Err(bad_input_ptr("/row_start", format!("row_start {start} out of range (row count {total_rows})")));
    }
    if end >= total_rows {
        return Err(bad_input_ptr("/row_end", format!("row_end {end} out of range (row count {total_rows})")));
    }
    if start > end {
        return Err(bad_input_ptr("/row_start", format!("row_start ({start}) must be <= row_end ({end})")));
    }
    Ok(Some((start, end)))
}

fn ensure_rows_outside_linked_regions(ds: &DataSheet, r_start: usize, r_end: usize) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|c| c.row >= r_start && c.row <= r_end),
            None => {
                let bounds = normalize_range_bounds(region.target_range);
                bounds.min_row <= r_end && r_start <= bounds.max_row
            }
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, "sort rows overlapping", None));
        }
    }
    Ok(())
}

fn normalize_sort_f64(v: f64) -> SortKey {
    if v.is_finite() { SortKey::Number(if v == 0.0 { 0.0 } else { v }) } else { SortKey::Empty }
}

fn sort_key_from_cell(cell: &Cell) -> SortKey {
    // Excluded cells retain their underlying value for sorting.
    match &cell.value {
        CellValue::Empty => SortKey::Empty,
        CellValue::Number(v) => normalize_sort_f64(*v),
        CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { SortKey::Empty } else { SortKey::Text(trimmed.to_owned()) }
        }
    }
}

fn sort_key_from_replicates(cells: &[Cell]) -> SortKey {
    let nums: Vec<f64> = cells.iter().filter_map(|c| c.value.finite_f64()).collect();
    if !nums.is_empty() {
        return curvebook_math::sum::mean(&nums).ok().map_or(SortKey::Empty, normalize_sort_f64);
    }
    for cell in cells {
        if let CellValue::Text(s) = &cell.value {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return SortKey::Text(trimmed.to_owned());
            }
        }
    }
    SortKey::Empty
}

fn extract_row_title_key(arch: &TableArchetype, row: usize) -> SortKey {
    let raw = match arch {
        TableArchetype::Xy(t) => t.row_titles.get(row),
        TableArchetype::Column(t) => t.row_titles.get(row),
        TableArchetype::Grouped(t) => t.row_titles.get(row),
        TableArchetype::Contingency(t) => t.row_titles.get(row),
        TableArchetype::Survival(t) => t.row_titles.get(row),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row),
        TableArchetype::MultipleVariables(t) => t.row_titles.get(row),
        TableArchetype::Nested(t) => t.row_titles.get(row),
    };
    match raw.map(|s| s.trim()) {
        Some(s) if !s.is_empty() => SortKey::Text(s.to_owned()),
        _ => SortKey::Empty,
    }
}

fn extract_x_sort_key(arch: &TableArchetype, subcol: Option<usize>, row: usize) -> SortKey {
    match arch {
        TableArchetype::Xy(xy) => match &xy.x_mode {
            XColumnMode::GeneratedSequence { .. } => xy.raw_x_value_at(row).map_or(SortKey::Empty, normalize_sort_f64),
            XColumnMode::DateOrElapsedTime { .. } => xy.x_cells.get(row).and_then(|r| r.first()).map_or(SortKey::Empty, sort_key_from_cell),
            XColumnMode::Numbers { subcolumn_mode } => {
                if let Some(sc) = subcol {
                    xy.x_cells.get(row).and_then(|r| r.get(sc)).map_or(SortKey::Empty, sort_key_from_cell)
                } else if matches!(subcolumn_mode, SubcolumnMode::RawReplicates(_)) {
                    xy.x_cells.get(row).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
                } else {
                    xy.x_cells.get(row).and_then(|r| r.first()).map_or(SortKey::Empty, sort_key_from_cell)
                }
            }
        },
        TableArchetype::Survival(sv) => sv.times.get(row).map_or(SortKey::Empty, sort_key_from_cell),
        _ => SortKey::Empty,
    }
}

fn extract_column_sort_key(arch: &TableArchetype, col: usize, subcol: Option<usize>, row: usize) -> SortKey {
    if let Some(sc) = subcol {
        return arch.data_cell(CellCoord::new(row, col, sc)).map_or(SortKey::Empty, sort_key_from_cell);
    }
    match arch {
        TableArchetype::Xy(t) if matches!(t.y_subcolumn_mode, SubcolumnMode::RawReplicates(_)) => {
            t.data_sets.get(col).and_then(|ds| ds.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
        }
        TableArchetype::Grouped(t) if matches!(t.subcolumn_mode, SubcolumnMode::RawReplicates(_)) => {
            t.data_sets.get(col).and_then(|ds| ds.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
        }
        TableArchetype::Nested(t) => t.groups.get(col).and_then(|g| g.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r)),
        _ => arch.data_cell(CellCoord::new(row, col, 0)).map_or(SortKey::Empty, sort_key_from_cell),
    }
}

fn take_ascii_digits<I: Iterator<Item = char>>(iter: &mut std::iter::Peekable<I>) -> String {
    let mut s = String::new();
    while let Some(&ch) = iter.peek() {
        if ch.is_ascii_digit() {
            s.push(ch);
            let _ = iter.next();
        } else {
            break;
        }
    }
    s
}

fn natural_case_insensitive_cmp_str(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let na = take_ascii_digits(&mut ia);
                let nb = take_ascii_digits(&mut ib);
                let sa = na.trim_start_matches('0');
                let sb = nb.trim_start_matches('0');
                let ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(&ca), Some(&cb)) => {
                let _ = ia.next();
                let _ = ib.next();
                let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn compare_sort_keys(a: &SortKey, b: &SortKey, direction: SortDirection, empty: EmptyPlacement) -> Ordering {
    match (a, b) {
        (SortKey::Empty, SortKey::Empty) => Ordering::Equal,
        (SortKey::Empty, _) => match empty {
            EmptyPlacement::Last => Ordering::Greater,
            EmptyPlacement::First => Ordering::Less,
        },
        (_, SortKey::Empty) => match empty {
            EmptyPlacement::Last => Ordering::Less,
            EmptyPlacement::First => Ordering::Greater,
        },
        _ => {
            let asc = match (a, b) {
                (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
                (SortKey::Number(_), SortKey::Text(_)) => Ordering::Less,
                (SortKey::Text(_), SortKey::Number(_)) => Ordering::Greater,
                (SortKey::Text(x), SortKey::Text(y)) => natural_case_insensitive_cmp_str(x, y),
                _ => Ordering::Equal,
            };
            match direction {
                SortDirection::Asc => asc,
                SortDirection::Desc => asc.reverse(),
            }
        }
    }
}

fn compute_sort_permutation(
    arch: &TableArchetype,
    target: SortTarget,
    col: usize,
    subcol: Option<usize>,
    direction: SortDirection,
    empty: EmptyPlacement,
    range: (usize, usize),
) -> (Vec<usize>, bool) {
    let total_rows = arch.row_count();
    let (r_start, r_end) = range;
    let keys: Vec<SortKey> = (r_start..=r_end)
        .map(|row| match target {
            SortTarget::RowTitle => extract_row_title_key(arch, row),
            SortTarget::X => extract_x_sort_key(arch, subcol, row),
            SortTarget::Column => extract_column_sort_key(arch, col, subcol, row),
        })
        .collect();
    let mut slice_perm: Vec<usize> = (r_start..=r_end).collect();
    slice_perm.sort_by(|&a, &b| {
        let ka = keys.get(a.saturating_sub(r_start)).unwrap_or(&SortKey::Empty);
        let kb = keys.get(b.saturating_sub(r_start)).unwrap_or(&SortKey::Empty);
        compare_sort_keys(ka, kb, direction, empty)
    });
    let mut perm: Vec<usize> = (0..total_rows).collect();
    for (offset, &old_row) in slice_perm.iter().enumerate() {
        if let Some(slot) = perm.get_mut(r_start.saturating_add(offset)) {
            *slot = old_row;
        }
    }
    let changed = perm.iter().enumerate().any(|(new_row, &old_row)| new_row != old_row);
    (perm, changed)
}

pub(crate) fn exec_sort_rows(ctx: &mut Ctx<'_>, p: SortRowsParams) -> Result<CommandOutcome, EngineError> {
    let target = parse_sort_target(p.by.as_deref())?;
    let direction = parse_sort_direction(p.direction.as_deref())?;
    let empty_placement = parse_empty_placement(p.empty_placement.as_deref())?;
    let sheet_id = parse_sheet_id(&p.sheet_id)?;

    let (perm, rows_sorted, changed) = {
        let ds = require_data_sheet(&ctx.session.doc, &sheet_id)?;
        ensure_sheet_not_frozen(ds)?;
        let (col, subcol) = validate_sort_target(ds, target, p.col, p.subcol)?;
        let Some((r_start, r_end)) = resolve_sort_row_bounds(ds.archetype.row_count(), p.row_start, p.row_end)? else {
            return Ok(CommandOutcome::read_only(
                "table.sortRows",
                "no rows to sort",
                json!({
                    "sheet_id": sheet_id.as_str(),
                    "rows_sorted": 0_usize,
                    "changed": false,
                    "direction": direction.as_str(),
                    "recalculated_sheets": 0_usize,
                    "refreshed_links": 0_usize,
                }),
            ));
        };
        ensure_rows_outside_linked_regions(ds, r_start, r_end)?;
        let rows_sorted = r_end - r_start + 1;
        let (perm, changed) = compute_sort_permutation(&ds.archetype, target, col, subcol, direction, empty_placement, (r_start, r_end));
        if changed
            && target == SortTarget::Column
            && let TableArchetype::MultipleVariables(mv) = &ds.archetype
            && let Some(var) = mv.variables.get(col)
            && matches!(var.source, VariableSource::Calculated { .. })
        {
            let info_snapshot = ds.info_sheet_id.as_ref().and_then(|iid| ctx.session.doc.info_sheet(iid)).cloned();
            let mut probe = ds.clone();
            probe.permute_rows(&perm)?;
            evaluate_data_sheet_calculated_variables(&mut probe, info_snapshot.as_ref())?;
            let (_, post_changed) = compute_sort_permutation(&probe.archetype, target, col, subcol, direction, empty_placement, (r_start, r_end));
            if post_changed {
                return Err(bad_input(format!(
                    "cannot sort `{sheet_id}` by calculated column `{}` because row-dependent recalculation invalidates the requested sort order",
                    var.title
                ))
                .with_remediation("Freeze or copy values before sorting, or sort by an independent raw column instead."));
            }
        }
        (perm, rows_sorted, changed)
    };

    if !changed {
        return Ok(CommandOutcome::read_only(
            "table.sortRows",
            "rows already in sorted order",
            json!({
                "sheet_id": sheet_id.as_str(),
                "rows_sorted": rows_sorted,
                "changed": false,
                "direction": direction.as_str(),
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    let mut inv_perm = vec![0usize; perm.len()];
    for (new_row, &old_row) in perm.iter().enumerate() {
        if let Some(slot) = inv_perm.get_mut(old_row) {
            *slot = new_row;
        }
    }

    let raw_id = p.sheet_id.clone();
    let mut materialized_generated_x = false;
    let mut pinned_entry_order_cols: Vec<String> = Vec::new();
    let (id, (), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let info_snapshot = doc.data_sheet(id).and_then(|ds| ds.info_sheet_id.as_ref()).and_then(|iid| doc.info_sheet(iid)).cloned();
        let extra_x_cells = doc.data_sheet(id).map_or(0, |ds| match &ds.archetype {
            TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) && xy.x_cells.first().map_or(0, Vec::len) == 0 => {
                xy.row_count()
            }
            _ => 0,
        });
        if extra_x_cells > 0 {
            let total_cells = doc.total_allocated_cells()?;
            validate_project_cells(total_cells, extra_x_cells)?;
        }
        {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            materialized_generated_x = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }));
            if let TableArchetype::MultipleVariables(mv) = &mut ds.archetype {
                for var in &mut mv.variables {
                    if var.role == VariableRole::Categorical && var.level_order.order == LevelOrderKind::EntryOrder {
                        let pre_levels: Vec<String> = var.ordered_levels_with(&var.level_order).into_iter().map(|s| s.level).collect();
                        if pre_levels.len() > 1 {
                            var.level_order.order = LevelOrderKind::Explicit(pre_levels);
                            pinned_entry_order_cols.push(var.title.clone());
                        }
                    }
                }
            }
            ds.permute_rows(&perm)?;
            evaluate_data_sheet_calculated_variables(ds, info_snapshot.as_ref())?;
        }
        remap_point_overrides_on_permute_rows(doc, id, &inv_perm);
        Ok(())
    })?;

    let mut warnings = Vec::new();
    if materialized_generated_x {
        warnings.push(format!("materialized generated X sequence into explicit Numbers column on `{id}` so row order stays preserved"));
    }
    if !pinned_entry_order_cols.is_empty() {
        warnings.push(format!(
            "pinned EntryOrder categorical level order to pre-sort sequence on column(s) [{}] of `{id}`",
            pinned_entry_order_cols.join(", ")
        ));
    }
    Ok(recalc.outcome_with_warnings(
        "table.sortRows",
        "sorted table rows",
        json!({
            "sheet_id": id.as_str(),
            "rows_sorted": rows_sorted,
            "changed": true,
            "direction": direction.as_str(),
            "materialized_generated_x": materialized_generated_x,
        }),
        warnings,
    ))
}

// ---------------------------------------------------------------------------
// 13. table.pasteLink
// ---------------------------------------------------------------------------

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
    let neutralize_formulas = p.neutralize_formulas.unwrap_or(true);

    let doc = ctx.session.document();
    let csv_text = if let Some(ds) = doc.data_sheet(&id) {
        export_datasheet_to_csv_with_neutralization(ds, &csv_opts, neutralize_formulas)?
    } else if let Some(res) = doc.result_sheet(&id) {
        try_export_result_sheet_tidy_csv_with_warnings_and_neutralization(res, &csv_opts, neutralize_formulas)?.0
    } else {
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("data or result sheet `{id}` not found"))
            .with_remediation("Provide an existing data or result sheet ID."));
    };

    if let Some(path) = p.path.as_deref() {
        let _ = ctx.session.write_guarded_export(path, csv_text.as_bytes(), "csv")?;
    }
    Ok(CommandOutcome::read_only("table.exportCsv", "exported CSV", json!({ "sheet_id": id.as_str(), "path": p.path, "csv": csv_text })))
}

// ---------------------------------------------------------------------------
// 16. table.importPrism
// ---------------------------------------------------------------------------

fn resolve_mv_variable_index(mv: &MultipleVariablesTable, col_ref: Option<&ColRef>, fallback_title: Option<&str>) -> Result<usize, EngineError> {
    match col_ref {
        Some(ColRef::Index(idx)) => Ok(*idx),
        Some(ColRef::Title(title)) => {
            mv.find_variable(title).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("variable `{title}` not found")))
        }
        None => {
            if let Some(title) = fallback_title {
                mv.find_variable(title).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("variable `{title}` not found")))
            } else {
                Err(bad_input("missing required `col` variable index or title")
                    .with_remediation("Identify the variable by zero-based index or title."))
            }
        }
    }
}

fn require_mv_table_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut MultipleVariablesTable, EngineError> {
    let ds = require_unfrozen_data_sheet_mut(doc, id)?;
    ds_mv_table_mut(ds)
}

fn ds_mv_table_mut(ds: &mut DataSheet) -> Result<&mut MultipleVariablesTable, EngineError> {
    match &mut ds.archetype {
        TableArchetype::MultipleVariables(mv) => Ok(mv),
        _ => Err(bad_input(format!("sheet `{}` is not a MultipleVariables table", ds.id)).with_remediation("Select a MultipleVariables data sheet.")),
    }
}

fn parse_variable_role(raw: &str) -> Result<VariableRole, EngineError> {
    let norm: String = raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match norm.as_str() {
        "continuous" | "numeric" => Ok(VariableRole::Continuous),
        "categorical" | "category" | "factor" => Ok(VariableRole::Categorical),
        "label" | "identifier" | "id" | "text" => Ok(VariableRole::Label),
        "calculated" | "formula" => Ok(VariableRole::Calculated),
        _ => Err(bad_input(format!("unknown variable role `{raw}`")).with_remediation("Use continuous, categorical, label, calculated, or auto.")),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetVariableRoleParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Role: continuous, categorical, label, calculated, or auto.
    #[schemars(length(min = 1))]
    pub role: String,
}

pub(crate) fn exec_set_variable_role(ctx: &mut Ctx<'_>, p: SetVariableRoleParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let (id, (col_idx, final_role, role_inferred), recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let col_idx = {
            let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("sheet `{}` is `{}` rather than MultipleVariables", ds.id.as_str(), ds.kind().label()),
                ));
            };
            let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
            ensure_mv_columns_editable(ds, std::iter::once(col_idx))?;
            col_idx
        };
        let is_auto = p.role.eq_ignore_ascii_case("auto") || p.role.eq_ignore_ascii_case("inferred");
        let requested_role = if is_auto {
            None
        } else {
            let parsed_role = parse_variable_role(&p.role)?;
            if parsed_role == VariableRole::Calculated {
                return Err(bad_input("cannot assign role `Calculated` directly on an entered variable; use `table.setCalculatedVariable`")
                    .with_remediation(
                        "Set a calculated formula via `table.setCalculatedVariable`, or choose `continuous`, `categorical`, `label`, or `auto`.",
                    ));
            }
            Some(parsed_role)
        };
        let mv = ds_mv_table_mut(ds)?;
        let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;

        if let Some(role) = requested_role {
            var.lock_role(role);
        } else {
            var.role_inferred = true;
            var.refresh_inferred_role();
        }
        Ok((col_idx, var.role, var.role_inferred))
    })?;
    Ok(recalc.outcome(
        "table.setVariableRole",
        "updated variable role",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "role": format!("{final_role:?}"),
            "role_inferred": role_inferred,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecodeEntryInput {
    /// Existing level text.
    pub from: String,
    /// Replacement level text.
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RecodeMappingsInput {
    Pairs(Vec<RecodeEntryInput>),
    Map(BTreeMap<String, String>),
}

impl RecodeMappingsInput {
    fn into_pairs(self) -> Vec<(String, String)> {
        match self {
            Self::Pairs(items) => items.into_iter().map(|i| (i.from, i.to)).collect(),
            Self::Map(map) => map.into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecodeLevelsParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Recode mapping: object `{ old: new }` or array of `{ from, to }`.
    pub mappings: RecodeMappingsInput,
}

struct NormalizedRangeBounds {
    min_row: usize,
    max_row: usize,
    min_cs: (usize, usize),
    max_cs: (usize, usize),
}

fn normalize_range_bounds(range: curvebook_doc::SheetCellRange) -> NormalizedRangeBounds {
    let min_row = range.start.row.min(range.end.row);
    let max_row = range.start.row.max(range.end.row);
    let a = (range.start.col, range.start.subcol);
    let b = (range.end.col, range.end.subcol);
    NormalizedRangeBounds { min_row, max_row, min_cs: a.min(b), max_cs: a.max(b) }
}

fn coord_in_sheet_range(range: curvebook_doc::SheetCellRange, coord: CellCoord) -> bool {
    let bounds = normalize_range_bounds(range);
    let cs = (coord.col, coord.subcol);
    coord.row >= bounds.min_row && coord.row <= bounds.max_row && cs >= bounds.min_cs && cs <= bounds.max_cs
}

fn ranges_overlap(a: curvebook_doc::SheetCellRange, b: curvebook_doc::SheetCellRange) -> bool {
    let ab = normalize_range_bounds(a);
    let bb = normalize_range_bounds(b);
    ab.min_row <= bb.max_row && bb.min_row <= ab.max_row && ab.min_cs <= bb.max_cs && bb.min_cs <= ab.max_cs
}

fn linked_region_conflict_error(sheet_id: &SheetId, region: &curvebook_doc::LinkedDataRegion, action: &str, coord: Option<CellCoord>) -> EngineError {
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

fn ensure_coord_outside_linked_regions_except(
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

fn ensure_coord_outside_linked_regions(ds: &DataSheet, coord: CellCoord, action: &str) -> Result<(), EngineError> {
    ensure_coord_outside_linked_regions_except(ds, coord, action, None)
}

fn ensure_coords_outside_linked_regions(ds: &DataSheet, coords: impl IntoIterator<Item = CellCoord>, action: &str) -> Result<(), EngineError> {
    if ds.linked_regions.is_empty() {
        return Ok(());
    }
    for coord in coords {
        ensure_coord_outside_linked_regions(ds, coord, action)?;
    }
    Ok(())
}

pub(super) fn ensure_insert_rows_does_not_split_linked_regions(ds: &DataSheet, anchor_row: usize) -> Result<(), EngineError> {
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

fn ensure_range_outside_linked_regions(ds: &DataSheet, range: curvebook_doc::SheetCellRange, action: &str) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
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

pub(crate) fn exec_recode_levels(ctx: &mut Ctx<'_>, p: RecodeLevelsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let pairs = p.mappings.into_pairs();
    let (id, (col_idx, recoded_count, updated_reference_levels, updated_formula_literals), recalc) =
        mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
            if let Some(ds) = doc.data_sheet(id)
                && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
                && let Ok(col_idx) = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())
            {
                ensure_mv_columns_editable(ds, std::iter::once(col_idx))?;
                let rows = ds.archetype.row_count();
                if rows > 0 {
                    let col_range = curvebook_doc::SheetCellRange::new(CellCoord::new(0, col_idx, 0), CellCoord::new(rows - 1, col_idx, 0));
                    ensure_range_outside_linked_regions(ds, col_range, "recode")?;
                }
            }
            let mv = require_mv_table_mut(doc, id)?;
            let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
            let col_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
            let (observed_levels_before, recoded_count) = {
                let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;
                let mut observed: Vec<String> = Vec::new();
                for cell in &var.cells {
                    let token = match &cell.value {
                        CellValue::Text(s) => {
                            let t = s.trim();
                            (!t.is_empty()).then(|| t.to_string())
                        }
                        CellValue::Number(v) if v.is_finite() => Some(v.to_string()),
                        _ => None,
                    };
                    if let Some(tok) = token
                        && !observed.iter().any(|existing| existing == &tok)
                    {
                        observed.push(tok);
                    }
                }
                (observed, var.recode_levels(&pairs))
            };
            let mut updated_formula_literals = 0_usize;
            for var in &mut mv.variables {
                if let VariableSource::Calculated { formula } = &mut var.source
                    && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                        formula,
                        &col_titles,
                        col_idx,
                        &observed_levels_before,
                        &pairs,
                    )
                {
                    *formula = rewritten;
                    updated_formula_literals += 1;
                }
            }
            for gs in &mut doc.graph_sheets {
                gs.spec.recode_variable_levels(id, col_idx, &pairs);
            }
            for rs in &mut doc.result_sheets {
                if rs.analysis.source_sheet_id.as_ref() == Some(id)
                    && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) =
                        &mut rs.analysis.kind
                {
                    if let Some(f) = filter_formula.as_mut()
                        && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                            f,
                            &col_titles,
                            col_idx,
                            &observed_levels_before,
                            &pairs,
                        )
                    {
                        *f = rewritten;
                        updated_formula_literals += 1;
                    }
                    for dc in derived_columns {
                        if let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                            &dc.formula,
                            &col_titles,
                            col_idx,
                            &observed_levels_before,
                            &pairs,
                        ) {
                            dc.formula = rewritten;
                            updated_formula_literals += 1;
                        }
                    }
                }
            }
            let updated_reference_levels = recode_analysis_reference_levels(&mut doc.result_sheets, id, col_idx, &pairs);
            Ok((col_idx, recoded_count, updated_reference_levels, updated_formula_literals))
        })?;
    Ok(CommandOutcome::mutated(
        "table.recodeLevels",
        "recoded variable levels",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "recoded_count": recoded_count,
            "updated_reference_levels": updated_reference_levels,
            "updated_formula_literals": updated_formula_literals,
            "recalculated_sheets": recalc.recalculated_sheets,
        }),
    )
    .with_warnings(recalc.link_warnings))
}

fn recode_reference_pairs(reference_levels: &mut [(usize, String)], col_idx: usize, mappings: &[(String, String)]) -> usize {
    let mut updated = 0;
    for (ref_col, level) in reference_levels.iter_mut() {
        if *ref_col != col_idx {
            continue;
        }
        for (from, to) in mappings {
            if (*level == *from || level.trim() == from.trim()) && from != to {
                let canonical = to.trim();
                *level = if canonical.is_empty() { to.clone() } else { canonical.to_owned() };
                updated += 1;
                break;
            }
        }
    }
    updated
}

fn recode_analysis_reference_levels(
    result_sheets: &mut [ResultSheet],
    source_sheet_id: &SheetId,
    col_idx: usize,
    mappings: &[(String, String)],
) -> usize {
    if mappings.is_empty() {
        return 0;
    }
    let mut updated = 0;
    for rs in result_sheets {
        if rs.analysis.source_sheet_id.as_ref() != Some(source_sheet_id) {
            continue;
        }
        match &mut rs.analysis.kind {
            AnalysisKind::GeneralizedLinearModel(spec) => {
                updated += recode_reference_pairs(&mut spec.reference_levels, col_idx, mappings);
            }
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) => {
                updated += recode_reference_pairs(reference_levels, col_idx, mappings);
            }
            _ => {}
        }
    }
    updated
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum OrderParamValue {
    Explicit(Vec<String>),
    Kind(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCategoricalOrderParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Serialized LevelOrderSpec.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_spec: Option<Value>,
    /// Explicit category order list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<String>>,
    /// Explicit array of levels or order mode (`entry_order`, `alphabetical`, `frequency_descending`, `frequency_ascending`, `explicit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<OrderParamValue>,
    /// Reverse resulting level ordering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversed: Option<bool>,
    /// Optional reference category label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_level: Option<String>,
}

fn parse_level_order_from_params(p: &SetCategoricalOrderParams) -> Result<LevelOrderSpec, EngineError> {
    if let Some(spec_val) = &p.order_spec {
        if let Ok(parsed) = serde_json::from_value::<LevelOrderSpec>(spec_val.clone()) {
            return Ok(parsed);
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct NestedOrderSpec {
            levels: Option<Vec<String>>,
            order: Option<OrderParamValue>,
            reversed: Option<bool>,
        }
        let nested: NestedOrderSpec = serde_json::from_value(spec_val.clone()).map_err(|err| bad_input(format!("invalid `order_spec`: {err}")))?;
        return resolve_level_order_fields(nested.levels.as_deref(), nested.order.as_ref(), nested.reversed.unwrap_or(false));
    }
    resolve_level_order_fields(p.levels.as_deref(), p.order.as_ref(), p.reversed.unwrap_or(false))
}

fn resolve_level_order_fields(levels: Option<&[String]>, order: Option<&OrderParamValue>, reversed: bool) -> Result<LevelOrderSpec, EngineError> {
    if let Some(arr) = levels {
        return Ok(LevelOrderSpec { order: LevelOrderKind::Explicit(arr.to_vec()), reversed });
    }
    if let Some(OrderParamValue::Explicit(arr)) = order {
        return Ok(LevelOrderSpec { order: LevelOrderKind::Explicit(arr.clone()), reversed });
    }
    let Some(OrderParamValue::Kind(kind_str)) = order else {
        return Err(bad_input("table.setCategoricalOrder requires `order`, `levels`, or `order_spec`")
            .with_remediation("Provide an explicit `order` array or an order mode string."));
    };
    let norm: String = kind_str.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let kind = match norm.as_str() {
        "entryorder" | "entry" => LevelOrderKind::EntryOrder,
        "alphabetical" | "alpha" => LevelOrderKind::Alphabetical,
        "frequencydescending" | "freqdesc" => LevelOrderKind::FrequencyDescending,
        "frequencyascending" | "freqasc" => LevelOrderKind::FrequencyAscending,
        "explicit" => {
            return Err(bad_input("explicit categorical order requires `levels` array"));
        }
        _ => {
            return Err(bad_input(format!("unknown level order `{kind_str}`")));
        }
    };
    Ok(LevelOrderSpec { order: kind, reversed })
}

pub(crate) fn exec_set_categorical_order(ctx: &mut Ctx<'_>, p: SetCategoricalOrderParams) -> Result<CommandOutcome, EngineError> {
    let _ = parse_sheet_id(&p.sheet_id)?;
    let ref_level = match p.reference_level.as_deref() {
        Some(raw_ref) => {
            let trimmed = raw_ref.trim();
            if trimmed.is_empty() {
                return Err(bad_input("`reference_level` cannot be empty"));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    let explicit_spec = if p.order_spec.is_some() || p.levels.is_some() || p.order.is_some() {
        Some(parse_level_order_from_params(&p)?)
    } else {
        if ref_level.is_none() {
            return Err(bad_input("table.setCategoricalOrder requires `order`, `levels`, `order_spec`, or `reference_level`")
                .with_remediation("Provide an explicit `order`, `levels`, `order_spec`, or `reference_level`."));
        }
        None
    };

    let raw_id = p.sheet_id.clone();
    let (id, (col_idx, applied_levels), recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let mv = ds_mv_table_mut(ds)?;
        let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
        let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;

        let base_spec = match explicit_spec {
            Some(spec) => spec,
            None => {
                let mut spec = var.level_order.clone();
                if let Some(rev) = p.reversed {
                    spec.reversed = rev;
                }
                spec
            }
        };
        var.level_order = if let Some(ref_lvl) = ref_level {
            let mut levels: Vec<String> = match base_spec.order {
                LevelOrderKind::Explicit(mut list) => {
                    if base_spec.reversed {
                        list.reverse();
                    }
                    for seen in var.ordered_levels_with(&LevelOrderSpec::default()) {
                        if !list.contains(&seen.level) {
                            list.push(seen.level);
                        }
                    }
                    list
                }
                _ => var.ordered_levels_with(&base_spec).into_iter().map(|s| s.level).collect(),
            };
            levels.retain(|lvl| lvl != &ref_lvl);
            levels.insert(0, ref_lvl);
            LevelOrderSpec { order: LevelOrderKind::Explicit(levels), reversed: false }
        } else {
            base_spec
        };

        let applied_levels: Vec<String> = var.ordered_levels().into_iter().map(|s| s.level).collect();
        Ok((col_idx, applied_levels))
    })?;
    Ok(recalc.outcome(
        "table.setCategoricalOrder",
        "updated categorical level order",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "levels": applied_levels,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCalculatedVariableParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Existing variable index or name (optional when `title` creates or matches a column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Variable column title (creates a new column if not found and `col` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Formula expression, e.g. `= log10([Dose])` or `log10(ConcRaw)`.
    pub formula: String,
}

pub(crate) fn exec_set_calculated_variable(ctx: &mut Ctx<'_>, p: SetCalculatedVariableParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let raw_id = p.sheet_id.clone();
    let formula = p.formula.clone();

    let (id, col_idx, recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let other_cells = doc.total_allocated_cells()?.saturating_sub(doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots()));
        let info_snapshot = doc.data_sheet(id).and_then(|ds| ds.info_sheet_id.as_ref()).and_then(|iid| doc.info_sheet(iid)).cloned();
        let (resolved_col_idx, created_new, row_count, cur_slots, old_titles) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let cur_slots = ds.archetype.allocated_cell_slots();
            let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
                return Err(
                    bad_input(format!("sheet `{id}` is not a MultipleVariables table")).with_remediation("Select a MultipleVariables data sheet.")
                );
            };
            let old_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
            if let Some(ref col_ref) = p.col {
                (resolve_mv_variable_index(mv, Some(col_ref), None)?, false, mv.row_count(), cur_slots, old_titles)
            } else if let Some(ref title) = p.title {
                if let Some(existing) = mv.find_variable(title) {
                    (existing, false, mv.row_count(), cur_slots, old_titles)
                } else {
                    (mv.variables.len(), true, mv.row_count(), cur_slots, old_titles)
                }
            } else {
                return Err(bad_input("table.setCalculatedVariable requires `col` or `title`")
                    .with_remediation("Specify a target column index or a `title` for the calculated variable."));
            }
        };
        if created_new {
            if let Some(ref new_title) = p.title {
                validate_mv_insert_column_no_role_conflict(doc, id, &old_titles, old_titles.len(), new_title)?;
            }
        } else if let Some(ref new_title) = p.title
            && old_titles.get(resolved_col_idx).is_some_and(|old| old != new_title)
        {
            let mut proposed_titles = old_titles.clone();
            if let Some(slot) = proposed_titles.get_mut(resolved_col_idx) {
                *slot = new_title.clone();
            }
            let downstream_formulas = collect_downstream_mv_formulas(doc, id);
            let downstream_role_names = collect_downstream_mv_role_names(doc, id);
            if let Some(ds) = doc.data_sheet(id)
                && let TableArchetype::MultipleVariables(mv) = &ds.archetype
            {
                validate_mv_title_edits_no_formula_collision(mv, &downstream_formulas, &downstream_role_names, &old_titles, &proposed_titles)?;
            }
        }
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        if !created_new {
            ensure_range_outside_linked_regions(
                ds,
                SheetCellRange::new(CellCoord::new(0, resolved_col_idx, 0), CellCoord::new(row_count.saturating_sub(1), resolved_col_idx, 0)),
                "convert to calculated variable",
            )?;
        } else {
            validate_project_cells(other_cells, cur_slots.saturating_add(row_count))?;
        }

        let TableArchetype::MultipleVariables(mv) = &mut ds.archetype else {
            return Err(bad_input(format!("sheet `{id}` is not a MultipleVariables table")));
        };
        let col_idx = if created_new {
            let title = p.title.as_deref().ok_or_else(|| bad_input("missing `title` for new calculated variable"))?;
            let col = VariableColumn::new(title, row_count)?;
            mv.variables.push(col);
            mv.variables.len().saturating_sub(1)
        } else {
            resolved_col_idx
        };

        if col_idx >= mv.variables.len() {
            return Err(bad_input(format!("variable column {col_idx} out of range")));
        }
        let prev_title = if let Some(title) = &p.title {
            let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;
            let old = var.title.clone();
            var.title = title.clone();
            Some(old)
        } else {
            None
        };
        if let Err(err) = validate_no_formula_cycle(mv, col_idx, &p.formula) {
            if created_new {
                mv.variables.pop();
            } else if let Some(old) = prev_title
                && let Some(var) = mv.variables.get_mut(col_idx)
            {
                var.title = old;
            }
            return Err(err.into());
        }
        if let Some(var) = mv.variables.get_mut(col_idx) {
            var.set_calculated_formula(&p.formula);
        }
        ds.plate_well_origins.retain(|o| o.coord.col != col_idx);

        evaluate_data_sheet_calculated_variables(ds, info_snapshot.as_ref())?;
        ds.prune_stale_plate_well_origins();
        if !created_new && p.title.is_some() {
            propagate_mv_variable_renames(doc, id, &old_titles);
        }
        Ok(col_idx)
    })?;
    Ok(recalc.outcome(
        "table.setCalculatedVariable",
        "updated calculated variable",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "formula": formula,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnlinkCalculatedVariableParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title when `col` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub(crate) fn exec_unlink_calculated_variable(ctx: &mut Ctx<'_>, p: UnlinkCalculatedVariableParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();

    // Validate target sheet, frozen guard, and column index before mutating so an already-entered column is a clean no-op.
    {
        let id = parse_sheet_id(&raw_id)?;
        let ds = require_data_sheet(&ctx.session.doc, &id)?;
        ensure_sheet_not_frozen(ds)?;
        let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
            return Err(
                bad_input(format!("sheet `{id}` is not a MultipleVariables table")).with_remediation("Select a MultipleVariables data sheet.")
            );
        };
        let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
        if let Some(var) = mv.variables.get(col_idx)
            && !matches!(var.source, VariableSource::Calculated { .. })
        {
            return Ok(CommandOutcome::read_only(
                "table.unlinkCalculatedVariable",
                "variable was already unlinked (entered)",
                json!({
                    "sheet_id": id.as_str(),
                    "column": col_idx,
                    "title": var.title,
                    "unlinked": false,
                    "previous_formula": Value::Null,
                    "role": format!("{:?}", var.role),
                    "recalculated_sheets": 0,
                }),
            ));
        }
    }

    let (id, (col_idx, col_title, previous_formula, final_role), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let info_snapshot = doc.data_sheet(id).and_then(|ds| ds.info_sheet_id.as_ref()).and_then(|iid| doc.info_sheet(iid)).cloned();
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        let col_idx = {
            let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
                return Err(
                    bad_input(format!("sheet `{id}` is not a MultipleVariables table")).with_remediation("Select a MultipleVariables data sheet.")
                );
            };
            resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?
        };
        let previous = unlink_calculated_variable(ds, col_idx)?;
        // Re-evaluate any remaining calculated columns that might reference this column.
        evaluate_data_sheet_calculated_variables(ds, info_snapshot.as_ref())?;
        let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
            return Err(bad_input(format!("sheet `{id}` is not a MultipleVariables table")));
        };
        let var = mv.variables.get(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;
        Ok((col_idx, var.title.clone(), previous, var.role))
    })?;

    let msg = if previous_formula.is_some() {
        "unlinked calculated variable into static entered values"
    } else {
        "variable was already unlinked (entered)"
    };
    Ok(recalc.outcome(
        "table.unlinkCalculatedVariable",
        msg,
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "title": col_title,
            "unlinked": previous_formula.is_some(),
            "previous_formula": previous_formula,
            "role": format!("{final_role:?}"),
        }),
    ))
}

// ---------------------------------------------------------------------------
// 22. table.simulateXy
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::Session;
    use crate::cmd::{Caller, build_registry};

    fn seeded_session() -> Session {
        let mut s = Session::new();
        for p in [
            json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 2, "rows": 4 }),
            json!({ "sheet_id": "col-1", "kind": "column", "cols": 2, "rows": 4 }),
            json!({ "sheet_id": "nest-1", "kind": "nested", "cols": 2, "rows": 3, "replicates": 3 }),
            json!({
                "sheet_id": "mv-1", "kind": "multiple_variables", "cols": 2, "rows": 3,
                "variables": [{ "title": "Arm", "role": "Categorical" }, { "title": "Dose", "role": "Continuous" }]
            }),
        ] {
            s.execute("sheet.createData", p).expect("seed sheet");
        }
        s
    }

    #[test]
    fn enabled_predicates_gate_empty_and_typed_sessions() {
        let (empty, rich) = (Session::new(), seeded_session());
        let reg = build_registry().expect("registry");
        for (id, empty_ok, rich_ok) in [
            ("table.setCell", false, true),
            ("table.exportCsv", false, true),
            ("table.importCsv", true, true),
            ("table.exclusionAuditReport", true, true),
            ("table.setSubcolumnTitles", false, true),
            ("table.setVariableRole", false, true),
        ] {
            let pred = reg.get(id).expect("spec").enabled;
            assert_eq!((pred(&empty), pred(&rich)), (empty_ok, rich_ok), "{id}");
        }
    }

    #[test]
    fn schema_validation_returns_bad_input_and_pointer_on_bad_params() {
        let mut s = seeded_session();
        let cancel = AtomicBool::new(false);
        let err =
            s.execute_with_caller("table.setCell", json!({ "row": 0, "col": 0, "value": 1 }), Caller::Mcp, &cancel).expect_err("missing sheet_id");
        assert_eq!(err.code, ErrorCode::BadInput);
        assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/sheet_id"));

        let err2 = s
            .execute_with_caller(
                "table.excludeCellsWithReason",
                json!({ "sheet_id": "xy-1", "reason_tag": "   ", "row": 0, "col": 0 }),
                Caller::Mcp,
                &cancel,
            )
            .expect_err("blank reason_tag");
        assert_eq!(err2.code, ErrorCode::BadInput);
        assert!(err2.remediation.is_some() && err2.to_string().contains("reason_tag"));
    }

    #[test]
    fn frozen_sheet_returns_frozen_error_and_preview_convert_is_read_only() {
        let mut s = seeded_session();
        s.execute("sheet.freeze", json!({ "sheet_id": "xy-1" })).expect("freeze");
        assert_eq!(
            s.execute("table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 10.0 })).expect_err("frozen").code,
            ErrorCode::FrozenSheet
        );

        let depth_before = s.undo_depth();
        let preview = s
            .execute("table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": true, "preview_only": true }))
            .expect("preview on frozen");
        assert!(!preview.mutated && s.undo_depth() == depth_before);
        assert_eq!(
            s.execute("table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": true }))
                .expect_err("mutating convert on frozen")
                .code,
            ErrorCode::FrozenSheet
        );
    }

    #[test]
    fn nested_subcolumn_titles_preserve_biological_unit_width_and_checkpoint_roundtrip() -> Result<(), String> {
        let mut s = Session::new();
        for (cmd, p) in [
            ("sheet.createData", json!({ "sheet_id": "nest-tall", "kind": "nested", "cols": 2, "rows": 4, "replicates": 2 })),
            ("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "titles": ["Unit 1", "Unit 2"] })),
            ("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "subcol": 1, "title": "Shared Bio 2" })),
        ] {
            s.execute(cmd, p).map_err(|e| e.to_string())?;
        }

        let oob = s.execute("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "subcol": 2, "title": "Bad" }));
        assert!(oob.as_ref().is_err_and(|e| e.code == ErrorCode::BadInput));
        let oversized = "T".repeat(curvebook_doc::MAX_TITLE_BYTES + 1);
        assert!(s.execute("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "subcol": 0, "title": oversized })).is_err());

        fn nested_of<'a>(sess: &'a Session, id: &str) -> Result<&'a curvebook_doc::NestedTable, String> {
            match &sess.document().data_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing {id}"))?.archetype {
                TableArchetype::Nested(nt) => Ok(nt),
                _ => Err(String::from("expected Nested")),
            }
        }
        let nt = nested_of(&s, "nest-tall")?;
        nt.validate().map_err(|e| e.to_string())?;
        assert_eq!(nt.groups[0].subcolumn_titles, vec!["Unit 1", "Shared Bio 2"]);
        assert_eq!((nt.groups[1].subcolumn_titles.len(), nt.groups[1].subcolumn_titles[1].as_str()), (2, "Shared Bio 2"));

        for (cmd, p) in [
            ("project.createCheckpoint", json!({ "name": "cp-nested" })),
            ("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "subcol": 0, "title": "Temp" })),
            ("project.restoreCheckpoint", json!({ "name": "cp-nested" })),
        ] {
            s.execute(cmd, p).map_err(|e| e.to_string())?;
        }
        assert_eq!(nested_of(&s, "nest-tall")?.groups[0].subcolumn_titles, vec!["Unit 1", "Shared Bio 2"]);

        s.execute("sheet.createData", json!({ "sheet_id": "nest-wide", "kind": "nested", "cols": 1, "rows": 2, "replicates": 4 }))
            .map_err(|e| e.to_string())?;
        s.execute("table.setSubcolumnTitles", json!({ "sheet_id": "nest-wide", "col": 0, "subcol": 3, "title": "Unit 4" }))
            .map_err(|e| e.to_string())?;
        let nt_wide = nested_of(&s, "nest-wide")?;
        nt_wide.validate().map_err(|e| e.to_string())?;
        assert_eq!((nt_wide.groups[0].subcolumn_titles.len(), nt_wide.groups[0].subcolumn_titles[3].as_str()), (4, "Unit 4"));
        Ok(())
    }

    #[test]
    fn mv_set_titles_rewrites_calculated_formulas_reevaluates_and_undoes_atomically() -> Result<(), String> {
        let mut s = Session::new();
        for (cmd, p) in [
            ("sheet.createData", json!({ "sheet_id": "mv-1", "kind": "multiple_variables", "cols": 3, "rows": 3 })),
            ("table.setTitles", json!({ "sheet_id": "mv-1", "titles": ["Dose", "Weight", "Ratio"] })),
            (
                "table.setCells",
                json!({
                    "sheet_id": "mv-1",
                    "edits": [
                        { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 },
                        { "row": 0, "col": 1, "value": 2.0 }, { "row": 1, "col": 1, "value": 4.0 }, { "row": 2, "col": 1, "value": 5.0 },
                    ]
                }),
            ),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2, "formula": "[Dose] / [Weight]" })),
        ] {
            s.execute(cmd, p).map_err(|e| e.to_string())?;
        }

        fn mv_of(sess: &Session) -> Result<&curvebook_doc::MultipleVariablesTable, String> {
            match &sess.document().data_sheet(&SheetId::new("mv-1")).ok_or("missing mv-1")?.archetype {
                TableArchetype::MultipleVariables(mv) => Ok(mv),
                _ => Err(String::from("expected MultipleVariables")),
            }
        }

        let undo_before = s.undo_depth();
        s.execute("table.setTitles", json!({ "sheet_id": "mv-1", "col": 0, "title": "Dose (mg/kg)" })).map_err(|e| e.to_string())?;
        assert_eq!(s.undo_depth(), undo_before + 1);
        let mv = mv_of(&s)?;
        assert_eq!(mv.variables[0].title, "Dose (mg/kg)");
        assert_eq!(mv.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose (mg/kg)] / [Weight]") });
        let vals: Vec<Option<f64>> = mv.variables[2].cells.iter().map(Cell::active_number).collect();
        assert_eq!(vals, vec![Some(5.0), Some(5.0), Some(6.0)]);

        s.execute("table.setCell", json!({ "sheet_id": "mv-1", "row": 0, "col": 0, "value": 14.0 })).map_err(|e| e.to_string())?;
        assert_eq!(mv_of(&s)?.variables[2].cells[0].active_number(), Some(7.0));

        s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
        s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
        let mv_u = mv_of(&s)?;
        assert_eq!(mv_u.variables[0].title, "Dose");
        assert_eq!(mv_u.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose] / [Weight]") });
        assert_eq!(mv_u.variables[2].cells[0].active_number(), Some(5.0));
        Ok(())
    }

    #[test]
    fn clear_cells_unlink_region_id_detaches_only_target_and_validates_before_mutating() -> Result<(), String> {
        let mut s = Session::new();
        for (cmd, p) in [
            ("sheet.createData", json!({ "sheet_id": "src-a", "kind": "column", "cols": 1, "rows": 2 })),
            ("sheet.createData", json!({ "sheet_id": "src-b", "kind": "column", "cols": 1, "rows": 2 })),
            (
                "table.setCells",
                json!({ "sheet_id": "src-a", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 11.0 }] }),
            ),
            (
                "table.setCells",
                json!({ "sheet_id": "src-b", "edits": [{ "row": 0, "col": 0, "value": 20.0 }, { "row": 1, "col": 0, "value": 21.0 }] }),
            ),
            ("sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 2, "rows": 2 })),
            ("table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src-a", "anchor": { "row": 0, "col": 0 } })),
            ("table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src-b", "anchor": { "row": 0, "col": 1 } })),
        ] {
            s.execute(cmd, p).map_err(|e| e.to_string())?;
        }

        let region_ids: Vec<String> =
            s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?.linked_regions.iter().map(|r| r.id.clone()).collect();
        assert_eq!(region_ids.len(), 2);

        let missing_err = s
            .execute("table.clearCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "unlink": true, "region_id": "missing-region" }))
            .expect_err("unknown region_id must fail");
        assert_eq!(missing_err.code, ErrorCode::NotFound);
        let dst = s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?;
        assert_eq!(dst.linked_regions.len(), 2);
        assert_eq!(dst.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(10.0));

        s.execute("table.clearCells", json!({ "sheet_id": "dst", "cells": [], "unlink": true, "region_id": region_ids[0] }))
            .map_err(|e| e.to_string())?;
        let dst = s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?;
        assert_eq!((dst.linked_regions.len(), dst.linked_regions[0].id.as_str()), (1, region_ids[1].as_str()));

        s.execute("table.clearCells", json!({ "sheet_id": "dst", "cells": [], "unlink": true })).map_err(|e| e.to_string())?;
        assert!(s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?.linked_regions.is_empty());
        Ok(())
    }
}

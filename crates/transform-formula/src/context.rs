//! Formula evaluation budgets, value representation, and [`FormulaContext`] table adapters.

use std::collections::HashMap;

use curvebook_doc::{Cell, CellValue, DataSheet, InfoSheet, MultipleVariablesTable, TableArchetype, VariableRole};
use curvebook_math::sum;

use super::builtins::{is_math_constant, reserved_literal};
use curvebook_transform_core::TransformError;

use crate::parser::{Expr, VarRef};

/// Upper memory budget (64 MiB) for materialized text values across calculated-column formula evaluations.
pub const MAX_MATERIALIZED_TEXT_BYTES: usize = 64 * 1024 * 1024;
/// Upper retained memory budget (64 MiB) across deduplicated window `PARTITION BY` and `ORDER BY` key columns.
pub(super) const MAX_WINDOW_KEY_BYTES: usize = 64 * 1024 * 1024;
/// Batched key-comparison flush stride for metering and cancellation inside `sort_partitions`.
pub(super) const SORT_OP_CHARGE_BATCH: usize = 512;
/// Default deterministic seed for formula `gauss(...)` and `rnd(...)` calls without an explicit seed.
pub(super) const DEFAULT_FORMULA_RNG_SEED: u64 = 0x4355_5256_4542_4F4B;
/// Hard aggregate row-operation ceiling for a single calculated-column formula evaluation.
pub const MAX_FORMULA_ROW_OPS: usize = 50_000_000;
/// Cooperative cancellation polling stride inside formula row loops.
pub const FORMULA_CANCEL_CHECK_INTERVAL: usize = 4_096;

/// Shared aggregate row-operation and retained text-byte budget across one or more
/// calculated-column formula evaluations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormulaEvalBudget {
    /// Maximum cumulative row-level operations allowed across evaluations sharing this budget.
    pub max_row_ops: usize,
    /// Maximum cumulative UTF-8 text bytes allowed across evaluations sharing this budget.
    pub max_text_bytes: usize,
    ops_used: usize,
    text_bytes_used: usize,
}

impl FormulaEvalBudget {
    /// Construct a fresh [`FormulaEvalBudget`] with explicit operation and text-byte ceilings.
    #[must_use]
    pub const fn new(max_row_ops: usize, max_text_bytes: usize) -> Self {
        Self { max_row_ops, max_text_bytes, ops_used: 0, text_bytes_used: 0 }
    }

    /// Cumulative row-level operations charged so far.
    #[must_use]
    pub const fn ops_used(&self) -> usize {
        self.ops_used
    }

    /// Remaining row-level operations available before hitting [`Self::max_row_ops`].
    #[must_use]
    pub const fn remaining_ops(&self) -> usize {
        self.max_row_ops.saturating_sub(self.ops_used)
    }

    /// Cumulative retained UTF-8 text bytes charged so far.
    #[must_use]
    pub const fn text_bytes_used(&self) -> usize {
        self.text_bytes_used
    }

    /// Charge `ops` row-level operations against [`Self::max_row_ops`].
    pub fn charge_ops(&mut self, ops: usize) -> Result<(), TransformError> {
        let next = self.ops_used.saturating_add(ops);
        self.ops_used = next;
        if next > self.max_row_ops {
            return Err(TransformError::FormulaWorkLimitExceeded { ops: next, limit: self.max_row_ops });
        }
        Ok(())
    }

    /// Charge `bytes` UTF-8 bytes of retained formula text output against [`Self::max_text_bytes`].
    pub fn charge_text_bytes(&mut self, bytes: usize) -> Result<(), TransformError> {
        let next = self.text_bytes_used.saturating_add(bytes);
        if next > self.max_text_bytes {
            return Err(TransformError::InvalidSpec {
                message: format!("formula text output ({next} cumulative bytes) exceeds maximum text memory budget ({} bytes)", self.max_text_bytes),
            });
        }
        self.text_bytes_used = next;
        Ok(())
    }
}

impl Default for FormulaEvalBudget {
    fn default() -> Self {
        Self::new(MAX_FORMULA_ROW_OPS, MAX_MATERIALIZED_TEXT_BYTES)
    }
}

/// Evaluated value for one row of a formula expression.
#[derive(Debug, Clone, PartialEq)]
pub enum FormulaValue {
    /// Finite IEEE-754 floating-point number (non-finite `NaN`/`±Inf` results map to [`Self::Missing`] via [`Self::from_f64`]).
    Number(f64),
    /// Non-empty string value.
    Text(String),
    /// Propagated missing/null value produced by empty cells, excluded cells, domain errors (`ln(-1)`), or division by zero.
    Missing,
}

impl FormulaValue {
    /// Construct from an `f64`, mapping `NaN` or `±Inf` to [`Self::Missing`].
    #[must_use]
    pub fn from_f64(value: f64) -> Self {
        if value.is_finite() { Self::Number(value) } else { Self::Missing }
    }

    /// Construct from a spreadsheet [`Cell`], treating excluded or empty cells as [`Self::Missing`].
    #[must_use]
    pub fn from_cell(cell: &Cell) -> Self {
        if cell.excluded {
            return Self::Missing;
        }
        match &cell.value {
            CellValue::Empty => Self::Missing,
            CellValue::Number(v) => Self::from_f64(*v),
            CellValue::Text(s) if s.trim().is_empty() => Self::Missing,
            CellValue::Text(s) => Self::Text(s.clone()),
        }
    }

    /// Convert back into an unexcluded [`Cell`].
    #[must_use]
    pub fn into_cell(self) -> Cell {
        match self {
            Self::Number(v) => Cell::number(v),
            Self::Text(s) => Cell::text(s),
            Self::Missing => Cell::empty(),
        }
    }

    /// Extract finite `f64` when numeric.
    #[must_use]
    pub fn as_finite_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) if v.is_finite() => Some(*v),
            _ => None,
        }
    }

    /// Extract truthiness (`None` if missing or non-numeric).
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Number(v) if v.is_finite() => Some(*v != 0.0),
            Self::Text(s) => {
                if s.eq_ignore_ascii_case("true") {
                    Some(true)
                } else if s.eq_ignore_ascii_case("false") {
                    Some(false)
                } else {
                    None
                }
            }
            Self::Number(_) | Self::Missing => None,
        }
    }

    /// True if value is non-missing (finite number or non-whitespace text).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Number(x) => x.is_finite(),
            Self::Text(s) => !s.trim().is_empty(),
            Self::Missing => false,
        }
    }
}

/// Read-only table & constant environment exposed to the formula evaluator.
pub trait FormulaContext {
    /// Validate structural invariants of the underlying table before evaluating expressions.
    fn validate_context(&self) -> Result<(), TransformError> {
        Ok(())
    }
    /// Number of logical rows in the evaluation domain.
    fn row_count(&self) -> usize;
    /// Resolve a case-insensitive or alias column reference (`name` or `"value"`) to a zero-based column index.
    fn resolve_column_index(&self, name: &str) -> Option<usize>;
    /// Resolve an identifier strictly against exact/trimmed column titles without fallback aliases.
    fn resolve_column_index_exact(&self, name: &str) -> Option<usize> {
        self.resolve_column_index(name)
    }
    /// Total number of addressable data/variable columns.
    fn column_count(&self) -> usize;
    /// Extract a `row_count()`-length vector of [`FormulaValue`]s for zero-based `col_idx` (mapping excluded/empty cells to [`FormulaValue::Missing`]).
    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>>;
    /// Extract the independent *X* or elapsed-time vector when the backing table has one (`Xy` or `Survival`).
    fn resolve_x_column(&self) -> Option<Vec<FormulaValue>> {
        None
    }
    /// Extract the independent *X* or elapsed-time vector, propagating summary reconstruction errors.
    fn resolve_x_column_checked(&self) -> Result<Option<Vec<FormulaValue>>, TransformError> {
        Ok(self.resolve_x_column())
    }
    /// Look up a named constant from the paired [`InfoSheet`], if available.
    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue>;
    /// Look up a scalar variable binding (such as `"x"`, `"y"`, or parameter names in scalar expressions).
    fn resolve_scalar(&self, _name: &str) -> Option<FormulaValue> {
        None
    }
}

/// Scalar-only environment for `UserExpression` or custom `Simulate` formulas (`x`, `y`, params).
#[derive(Debug, Clone, Default)]
pub struct ScalarEnv<'a> {
    /// Case-insensitive `(name, value)` scalar variable bindings.
    pub bindings: Vec<(&'a str, f64)>,
    /// Optional paired [`InfoSheet`] for `Info("Key")` constant lookups.
    pub info_sheet: Option<&'a InfoSheet>,
}

impl<'a> ScalarEnv<'a> {
    /// Construct a scalar evaluation environment from `(name, value)` bindings and an optional [`InfoSheet`].
    #[must_use]
    pub fn new(bindings: Vec<(&'a str, f64)>, info_sheet: Option<&'a InfoSheet>) -> Self {
        Self { bindings, info_sheet }
    }
}

impl FormulaContext for ScalarEnv<'_> {
    fn row_count(&self) -> usize {
        1
    }

    fn resolve_column_index(&self, _name: &str) -> Option<usize> {
        None
    }

    fn column_count(&self) -> usize {
        0
    }

    fn column_values(&self, _col_idx: usize) -> Option<Vec<FormulaValue>> {
        None
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        lookup_info_value(self.info_sheet, name)
    }

    fn resolve_scalar(&self, name: &str) -> Option<FormulaValue> {
        let needle = name.trim();
        self.bindings.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(needle)).map(|(_, v)| FormulaValue::from_f64(*v))
    }
}

/// Full table context wrapping any [`DataSheet`] and optional [`InfoSheet`] + scalar bindings.
#[derive(Debug, Clone)]
pub struct TableEvalContext<'a> {
    /// Borrowed [`DataSheet`] whose columns and *X* values are exposed to formulas.
    pub sheet: &'a DataSheet,
    /// Optional paired [`InfoSheet`] for `Info("Key")` lookups.
    pub info_sheet: Option<&'a InfoSheet>,
    /// Additional case-insensitive scalar `(name, value)` bindings overriding or supplementing columns.
    pub extra_scalars: Vec<(&'a str, f64)>,
}

impl<'a> TableEvalContext<'a> {
    /// Construct a `TableEvalContext` over `sheet` and optional `info_sheet` with empty `extra_scalars`.
    #[must_use]
    pub fn new(sheet: &'a DataSheet, info_sheet: Option<&'a InfoSheet>) -> Self {
        Self { sheet, info_sheet, extra_scalars: Vec::new() }
    }
}

impl FormulaContext for TableEvalContext<'_> {
    fn validate_context(&self) -> Result<(), TransformError> {
        Ok(self.sheet.archetype.validate()?)
    }

    fn row_count(&self) -> usize {
        self.sheet.archetype.row_count()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        resolve_archetype_column(&self.sheet.archetype, name).or_else(|| resolve_value_alias(&self.sheet.archetype, name))
    }

    fn resolve_column_index_exact(&self, name: &str) -> Option<usize> {
        resolve_archetype_column_exact(&self.sheet.archetype, name)
    }

    fn column_count(&self) -> usize {
        self.sheet.archetype.column_count()
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        archetype_column_values(&self.sheet.archetype, col_idx)
    }

    fn resolve_x_column(&self) -> Option<Vec<FormulaValue>> {
        archetype_x_values(&self.sheet.archetype)
    }

    fn resolve_x_column_checked(&self) -> Result<Option<Vec<FormulaValue>>, TransformError> {
        archetype_x_values_checked(&self.sheet.archetype)
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        lookup_info_value(self.info_sheet, name)
    }

    fn resolve_scalar(&self, name: &str) -> Option<FormulaValue> {
        let needle = name.trim();
        self.extra_scalars.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(needle)).map(|(_, v)| FormulaValue::from_f64(*v))
    }
}

/// Context wrapping a [`MultipleVariablesTable`] directly (used during DAG column updates).
#[derive(Debug, Clone)]
pub struct MultipleVariablesContext<'a> {
    /// Borrowed [`MultipleVariablesTable`] whose variable columns are evaluated.
    pub table: &'a MultipleVariablesTable,
    /// Optional paired [`InfoSheet`] for `Info("Key")` constant lookups.
    pub info_sheet: Option<&'a InfoSheet>,
}

impl FormulaContext for MultipleVariablesContext<'_> {
    fn validate_context(&self) -> Result<(), TransformError> {
        Ok(self.table.validate()?)
    }

    fn row_count(&self) -> usize {
        self.table.row_count()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        resolve_mv_column(self.table, name)
    }

    fn resolve_column_index_exact(&self, name: &str) -> Option<usize> {
        resolve_ident_mv_column(self.table, name)
    }

    fn column_count(&self) -> usize {
        self.table.variables.len()
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        let var = self.table.variables.get(col_idx)?;
        Some(var.cells.iter().map(FormulaValue::from_cell).collect())
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        lookup_info_value(self.info_sheet, name)
    }
}

fn lookup_info_value(info_sheet: Option<&InfoSheet>, name: &str) -> Option<FormulaValue> {
    let info = info_sheet?;
    let c = info.get_constant(name)?;
    match &c.value {
        curvebook_doc::ConstantValue::Empty => Some(FormulaValue::Missing),
        curvebook_doc::ConstantValue::Number(v) => Some(FormulaValue::from_f64(*v)),
        curvebook_doc::ConstantValue::Text(s) | curvebook_doc::ConstantValue::Date(s) => {
            if let Ok(num) = s.trim().parse::<f64>()
                && num.is_finite()
            {
                Some(FormulaValue::Number(num))
            } else if s.trim().is_empty() {
                Some(FormulaValue::Missing)
            } else {
                Some(FormulaValue::Text(s.clone()))
            }
        }
    }
}

/// Parse a spreadsheet-style bijective base-26 column label (`A`..`Z`, `AA`..`ZZ`, ...) into its
/// zero-based column index in `O(label.len())` time without allocating.
///
/// When `case_sensitive` is `true`, only uppercase ASCII letters `A..=Z` match (matching
/// `default_column_label(i) == label`); when `false`, ASCII letters `A..=Z` and `a..=z` match
/// (matching `default_column_label(i).eq_ignore_ascii_case(label)`).
pub(crate) fn parse_default_column_label(label: &str, case_sensitive: bool) -> Option<usize> {
    if label.is_empty() {
        return None;
    }
    let mut acc = 0_usize;
    for byte in label.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => usize::from(byte - b'A') + 1,
            b'a'..=b'z' if !case_sensitive => usize::from(byte - b'a') + 1,
            _ => return None,
        };
        acc = acc.checked_mul(26)?.checked_add(digit)?;
    }
    acc.checked_sub(1)
}

/// Pre-indexed column title lookup table providing `O(1)` exact and ASCII case-insensitive title
/// matching (preserving first-match order) plus `O(len(needle))` bijective base-26 fallback.
pub(crate) struct ColumnTitleIndex<'a> {
    exact: HashMap<&'a str, usize>,
    ascii_lower: HashMap<String, usize>,
    len: usize,
}

impl<'a> ColumnTitleIndex<'a> {
    pub(crate) fn from_mv(mv: &'a MultipleVariablesTable) -> Self {
        Self::from_titles(mv.variables.iter().map(|v| v.title.as_str()))
    }

    pub(crate) fn from_archetype(arch: &'a TableArchetype) -> Self {
        match arch {
            TableArchetype::MultipleVariables(mv) => Self::from_mv(mv),
            TableArchetype::Xy(t) => Self::from_titles(t.data_sets.iter().map(|d| d.title.as_str())),
            TableArchetype::Column(t) => Self::from_titles(t.data_sets.iter().map(|d| d.title.as_str())),
            TableArchetype::Grouped(t) => Self::from_titles(t.data_sets.iter().map(|d| d.title.as_str())),
            TableArchetype::Contingency(t) => Self::from_titles(t.data_sets.iter().map(|d| d.title.as_str())),
            TableArchetype::Survival(t) => Self::from_titles(t.cohorts.iter().map(|d| d.title.as_str())),
            TableArchetype::PartsOfWhole(t) => Self::from_titles(t.data_sets.iter().map(|d| d.title.as_str())),
            TableArchetype::Nested(t) => Self::from_titles(t.groups.iter().map(|g| g.title.as_str())),
        }
    }

    pub(crate) fn from_titles<I>(titles: I) -> Self
    where
        I: ExactSizeIterator<Item = &'a str>,
    {
        let len = titles.len();
        let mut exact = HashMap::with_capacity(len);
        let mut ascii_lower = HashMap::with_capacity(len);
        for (idx, title) in titles.enumerate() {
            let trimmed = title.trim();
            exact.entry(trimmed).or_insert(idx);
            ascii_lower.entry(trimmed.to_ascii_lowercase()).or_insert(idx);
        }
        Self { exact, ascii_lower, len }
    }

    fn lookup_ascii_lower(&self, needle: &str) -> Option<usize> {
        if needle.bytes().any(|b| b.is_ascii_uppercase()) {
            self.ascii_lower.get(&needle.to_ascii_lowercase()).copied()
        } else {
            self.ascii_lower.get(needle).copied()
        }
    }

    pub(crate) fn resolve(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        if let Some(&pos) = self.exact.get(needle) {
            return Some(pos);
        }
        if let Some(pos) = self.lookup_ascii_lower(needle) {
            return Some(pos);
        }
        parse_default_column_label(needle, false).filter(|&i| i < self.len)
    }

    pub(crate) fn resolve_ident(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        if !is_math_constant(needle) {
            return self.resolve(needle);
        }
        if let Some(&pos) = self.exact.get(needle) {
            return Some(pos);
        }
        if !needle.eq_ignore_ascii_case("e")
            && let Some(pos) = self.lookup_ascii_lower(needle)
        {
            return Some(pos);
        }
        parse_default_column_label(needle, true).filter(|&i| i < self.len)
    }
}

pub(super) struct IndexedTableEvalContext<'a> {
    inner: TableEvalContext<'a>,
    title_index: ColumnTitleIndex<'a>,
}

impl<'a> IndexedTableEvalContext<'a> {
    pub(super) fn new(sheet: &'a DataSheet, info_sheet: Option<&'a InfoSheet>) -> Self {
        Self { inner: TableEvalContext::new(sheet, info_sheet), title_index: ColumnTitleIndex::from_archetype(&sheet.archetype) }
    }
}

impl FormulaContext for IndexedTableEvalContext<'_> {
    fn validate_context(&self) -> Result<(), TransformError> {
        self.inner.validate_context()
    }

    fn row_count(&self) -> usize {
        self.inner.row_count()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        self.title_index
            .resolve(name)
            .or_else(|| resolve_xy_y_alias(&self.inner.sheet.archetype, name))
            .or_else(|| resolve_value_alias(&self.inner.sheet.archetype, name))
    }

    fn resolve_column_index_exact(&self, name: &str) -> Option<usize> {
        self.title_index.resolve_ident(name).or_else(|| resolve_xy_y_alias(&self.inner.sheet.archetype, name))
    }

    fn column_count(&self) -> usize {
        self.inner.column_count()
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        self.inner.column_values(col_idx)
    }

    fn resolve_x_column(&self) -> Option<Vec<FormulaValue>> {
        self.inner.resolve_x_column()
    }

    fn resolve_x_column_checked(&self) -> Result<Option<Vec<FormulaValue>>, TransformError> {
        self.inner.resolve_x_column_checked()
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        self.inner.resolve_info_constant(name)
    }

    fn resolve_scalar(&self, name: &str) -> Option<FormulaValue> {
        self.inner.resolve_scalar(name)
    }
}

fn resolve_xy_y_alias(arch: &TableArchetype, name: &str) -> Option<usize> {
    match arch {
        TableArchetype::Xy(t) if !t.data_sets.is_empty() && name.trim().eq_ignore_ascii_case("y") => Some(0),
        _ => None,
    }
}

fn resolve_value_alias(arch: &TableArchetype, name: &str) -> Option<usize> {
    if !name.trim().eq_ignore_ascii_case("value") {
        return None;
    }
    match arch {
        TableArchetype::MultipleVariables(mv) => mv
            .variables
            .iter()
            .position(|v| {
                matches!(v.role, VariableRole::Continuous | VariableRole::Calculated) && v.cells.iter().any(|c| c.active_number().is_some())
            })
            .or_else(|| mv.variables.iter().position(|v| v.cells.iter().any(|c| c.active_number().is_some())))
            .or_else(|| (!mv.variables.is_empty()).then_some(0)),
        _ => (arch.column_count() > 0).then_some(0),
    }
}

fn resolve_titles_linear<'a>(titles: impl ExactSizeIterator<Item = &'a str> + Clone, name: &str) -> Option<usize> {
    let needle = name.trim();
    if let Some(pos) = titles.clone().position(|t| t.trim() == needle) {
        return Some(pos);
    }
    if let Some(pos) = titles.clone().position(|t| t.trim().eq_ignore_ascii_case(needle)) {
        return Some(pos);
    }
    parse_default_column_label(needle, false).filter(|&i| i < titles.len())
}

fn resolve_ident_titles_linear<'a>(titles: impl ExactSizeIterator<Item = &'a str> + Clone, name: &str) -> Option<usize> {
    let needle = name.trim();
    if !is_math_constant(needle) {
        return resolve_titles_linear(titles, needle);
    }
    if let Some(pos) = titles.clone().position(|t| t.trim() == needle) {
        return Some(pos);
    }
    if !needle.eq_ignore_ascii_case("e")
        && let Some(pos) = titles.clone().position(|t| t.trim().eq_ignore_ascii_case(needle))
    {
        return Some(pos);
    }
    parse_default_column_label(needle, true).filter(|&i| i < titles.len())
}

pub(crate) fn resolve_mv_titles(titles: &[&str], name: &str) -> Option<usize> {
    resolve_titles_linear(titles.iter().copied(), name)
}

pub(crate) fn resolve_ident_mv_titles(titles: &[&str], name: &str) -> Option<usize> {
    resolve_ident_titles_linear(titles.iter().copied(), name)
}

fn resolve_mv_column(mv: &MultipleVariablesTable, name: &str) -> Option<usize> {
    resolve_titles_linear(mv.variables.iter().map(|v| v.title.as_str()), name)
}

fn resolve_ident_mv_column(mv: &MultipleVariablesTable, name: &str) -> Option<usize> {
    resolve_ident_titles_linear(mv.variables.iter().map(|v| v.title.as_str()), name)
}

fn resolve_archetype_column_exact(arch: &TableArchetype, name: &str) -> Option<usize> {
    match arch {
        TableArchetype::MultipleVariables(mv) => resolve_ident_mv_column(mv, name),
        TableArchetype::Xy(t) => {
            resolve_ident_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name).or_else(|| resolve_xy_y_alias(arch, name))
        }
        TableArchetype::Column(t) => resolve_ident_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Grouped(t) => resolve_ident_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Contingency(t) => resolve_ident_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Survival(t) => resolve_ident_titles_linear(t.cohorts.iter().map(|d| d.title.as_str()), name),
        TableArchetype::PartsOfWhole(t) => resolve_ident_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Nested(t) => resolve_ident_titles_linear(t.groups.iter().map(|g| g.title.as_str()), name),
    }
}

fn resolve_archetype_column(arch: &TableArchetype, name: &str) -> Option<usize> {
    match arch {
        TableArchetype::MultipleVariables(mv) => resolve_mv_column(mv, name),
        TableArchetype::Xy(t) => resolve_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name).or_else(|| resolve_xy_y_alias(arch, name)),
        TableArchetype::Column(t) => resolve_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Grouped(t) => resolve_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Contingency(t) => resolve_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Survival(t) => resolve_titles_linear(t.cohorts.iter().map(|d| d.title.as_str()), name),
        TableArchetype::PartsOfWhole(t) => resolve_titles_linear(t.data_sets.iter().map(|d| d.title.as_str()), name),
        TableArchetype::Nested(t) => resolve_titles_linear(t.groups.iter().map(|g| g.title.as_str()), name),
    }
}

fn dataset_row_value(cells: &[Vec<Cell>], row: usize) -> FormulaValue {
    let Some(subcells) = cells.get(row) else {
        return FormulaValue::Missing;
    };
    if subcells.len() <= 1 {
        return subcells.first().map_or(FormulaValue::Missing, FormulaValue::from_cell);
    }
    let active: Vec<f64> = subcells.iter().filter_map(Cell::active_number).collect();
    if active.is_empty() {
        subcells.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)
    } else {
        sum::mean(&active).map_or(FormulaValue::Missing, FormulaValue::from_f64)
    }
}

fn archetype_column_values(arch: &TableArchetype, col_idx: usize) -> Option<Vec<FormulaValue>> {
    match arch {
        TableArchetype::MultipleVariables(mv) => {
            let var = mv.variables.get(col_idx)?;
            Some(var.cells.iter().map(FormulaValue::from_cell).collect())
        }
        TableArchetype::Xy(t) => {
            let ds = t.data_sets.get(col_idx)?;
            if t.y_subcolumn_mode.is_pre_summarized() {
                Some(ds.cells.iter().map(|r| r.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
            } else {
                Some((0..ds.cells.len()).map(|r| dataset_row_value(&ds.cells, r)).collect())
            }
        }
        TableArchetype::Column(t) => {
            let ds = t.data_sets.get(col_idx)?;
            Some(ds.cells.iter().map(|r| r.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
        }
        TableArchetype::Grouped(t) => {
            let ds = t.data_sets.get(col_idx)?;
            if t.subcolumn_mode.is_pre_summarized() {
                Some(ds.cells.iter().map(|r| r.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
            } else {
                Some((0..ds.cells.len()).map(|r| dataset_row_value(&ds.cells, r)).collect())
            }
        }
        TableArchetype::Contingency(t) => {
            let ds = t.data_sets.get(col_idx)?;
            Some(ds.cells.iter().map(|r| r.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
        }
        TableArchetype::Survival(t) => {
            let ds = t.cohorts.get(col_idx)?;
            Some(ds.cells.iter().map(|r| r.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
        }
        TableArchetype::PartsOfWhole(t) => {
            let ds = t.data_sets.get(col_idx)?;
            Some(ds.cells.iter().map(|r| r.first().map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
        }
        TableArchetype::Nested(t) => {
            let grp = t.groups.get(col_idx)?;
            Some((0..grp.cells.len()).map(|r| dataset_row_value(&grp.cells, r)).collect())
        }
    }
}

fn archetype_x_values(arch: &TableArchetype) -> Option<Vec<FormulaValue>> {
    match arch {
        TableArchetype::Xy(t) => {
            Some((0..t.row_count()).map(|r| t.x_summary_at(r).ok().flatten().map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect())
        }
        TableArchetype::Survival(t) => Some(t.times.iter().map(FormulaValue::from_cell).collect()),
        _ => None,
    }
}

fn archetype_x_values_checked(arch: &TableArchetype) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    match arch {
        TableArchetype::Xy(t) => {
            let mut out = Vec::with_capacity(t.row_count());
            for r in 0..t.row_count() {
                let v = t.x_summary_at(r)?;
                out.push(v.map_or(FormulaValue::Missing, FormulaValue::from_f64));
            }
            Ok(Some(out))
        }
        TableArchetype::Survival(t) => Ok(Some(t.times.iter().map(FormulaValue::from_cell).collect())),
        _ => Ok(None),
    }
}

pub(super) struct ScalarOnlyContext<'a> {
    pub(super) inner: &'a dyn FormulaContext,
}

impl FormulaContext for ScalarOnlyContext<'_> {
    fn row_count(&self) -> usize {
        1
    }

    fn column_count(&self) -> usize {
        0
    }

    fn resolve_column_index(&self, _name: &str) -> Option<usize> {
        None
    }

    fn column_values(&self, _idx: usize) -> Option<Vec<FormulaValue>> {
        None
    }

    fn resolve_x_column(&self) -> Option<Vec<FormulaValue>> {
        None
    }

    fn resolve_info_constant(&self, key: &str) -> Option<FormulaValue> {
        self.inner.resolve_info_constant(key)
    }

    fn resolve_scalar(&self, name: &str) -> Option<FormulaValue> {
        self.inner.resolve_scalar(name)
    }
}

fn is_scalar_disallowed_column_ident(name: &str, ctx: &dyn FormulaContext) -> bool {
    let trimmed = name.trim();
    if reserved_literal(trimmed).is_some() {
        return false;
    }
    if is_math_constant(trimmed) {
        return ctx.resolve_column_index_exact(trimmed).is_some();
    }
    ctx.resolve_scalar(trimmed).is_none()
        && (ctx.resolve_column_index(trimmed).is_some() || (trimmed.eq_ignore_ascii_case("x") && ctx.resolve_x_column().is_some()))
}

/// Return `true` if `expr` invokes any column-wide aggregate or window/series function
/// whose output on one row depends on other rows in the column.
#[must_use]
pub fn expr_uses_column_or_window_ops(expr: &Expr) -> bool {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Number(_) | Expr::Text(_) | Expr::Var(_) => {}
            Expr::Unary { expr: inner, .. } => stack.push(inner),
            Expr::Binary { left, right, .. } => {
                stack.push(left);
                stack.push(right);
            }
            Expr::WindowCall { .. } => return true,
            Expr::Call { name, args } => {
                let lower = name.to_ascii_lowercase();
                let is_agg = matches!(
                    lower.as_str(),
                    "count"
                        | "counta"
                        | "sd"
                        | "stdev"
                        | "sem"
                        | "stderr"
                        | "var"
                        | "median"
                        | "min_col"
                        | "col_min"
                        | "max_col"
                        | "col_max"
                        | "geo_mean"
                        | "iqr"
                        | "percentile"
                        | "quantile"
                        | "countif"
                        | "countaif"
                        | "sumif"
                        | "meanif"
                        | "minif"
                        | "maxif"
                        | "stdevif"
                        | "sdif"
                        | "stderrif"
                        | "semif"
                ) || (args.len() == 1 && matches!(lower.as_str(), "sum" | "mean" | "min" | "max"));
                if is_agg || is_window_or_series_function_name(&lower) {
                    return true;
                }
                for arg in args {
                    stack.push(arg);
                }
            }
        }
    }
    false
}

fn is_window_or_series_function_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "row_number"
            | "rank"
            | "dense_rank"
            | "lag"
            | "lead"
            | "diff"
            | "cumsum"
            | "cumprod"
            | "cummean"
            | "center"
            | "standardize"
            | "zscore"
            | "rolling_mean"
            | "moving_avg"
            | "rolling_sum"
    )
}

pub(super) fn ensure_scalar_only_expr(expr: &Expr, ctx: &dyn FormulaContext) -> Result<(), TransformError> {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Number(_) | Expr::Text(_) => {}
            Expr::Unary { expr: inner, .. } => stack.push(inner),
            Expr::Binary { left, right, .. } => {
                stack.push(left);
                stack.push(right);
            }
            Expr::Call { name, args } => {
                if is_window_or_series_function_name(name) {
                    return Err(TransformError::InvalidSpec { message: format!("function `{name}` is not allowed in scalar parameter expression") });
                }
                for arg in args {
                    stack.push(arg);
                }
            }
            Expr::WindowCall { name, .. } => {
                return Err(TransformError::InvalidSpec {
                    message: format!("window expression `{name}` is not allowed in scalar parameter expression"),
                });
            }
            Expr::Var(VarRef::InfoConstant(_)) => {}
            Expr::Var(VarRef::RowOneBased | VarRef::IndexZeroBased) => {
                return Err(TransformError::InvalidSpec {
                    message: String::from("row index variable is not allowed in scalar parameter expression"),
                });
            }
            Expr::Var(VarRef::ColumnByIndex(_) | VarRef::ColumnByName(_) | VarRef::Bracketed(_)) => {
                return Err(TransformError::InvalidSpec { message: String::from("column reference is not allowed in scalar parameter expression") });
            }
            Expr::Var(VarRef::Ident(name)) => {
                if is_scalar_disallowed_column_ident(name, ctx) {
                    return Err(TransformError::InvalidSpec { message: format!("column `{name}` is not allowed in scalar parameter expression") });
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod guard_tests {
    use curvebook_doc::{Cell, MultipleVariablesTable};

    use super::{FormulaContext, MultipleVariablesContext, is_scalar_disallowed_column_ident};
    use curvebook_transform_core::TransformError;

    #[test]
    fn mv_context_validate_context_rejects_ragged_table() {
        let mut mv = MultipleVariablesTable::new(2, 2).unwrap();
        mv.variables[0].title = String::from("A");
        mv.variables[1].title = String::from("B");
        mv.variables[1].cells = vec![Cell::number(1.0)].into();
        let ctx = MultipleVariablesContext { table: &mv, info_sheet: None };
        assert!(matches!(ctx.validate_context(), Err(TransformError::Doc(_))));
    }

    #[test]
    fn is_scalar_disallowed_column_ident_allows_constants_and_rejects_columns() {
        let mut mv = MultipleVariablesTable::new(1, 2).unwrap();
        mv.variables[0].title = String::from("Dose");
        let ctx = MultipleVariablesContext { table: &mv, info_sheet: None };

        assert!(!is_scalar_disallowed_column_ident("true", &ctx));
        assert!(!is_scalar_disallowed_column_ident("pi", &ctx));
        assert!(!is_scalar_disallowed_column_ident("UnknownScalar", &ctx));
        assert!(is_scalar_disallowed_column_ident("Dose", &ctx));
    }
}

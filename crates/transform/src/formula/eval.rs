//! Vectorized and scalar formula evaluation over `DataSheet`, `MultipleVariablesTable`, and
//! `InfoSheet` constants (`docs/implementation/data-tables-and-transforms.md` §4.1).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use curvebook_doc::{Cell, CellValue, DataSheet, InfoSheet, MultipleVariablesTable, TableArchetype, VariableRole};
use curvebook_math::{DeterministicRng, SafeClamp, dist, normalize_zero, special, sum};

use crate::error::TransformError;
use crate::formula::parser::{
    BinaryOp, Expr, FrameBound, NullsOrder, OrderByExpr, SortDirection, UnaryOp, VarRef, WindowFrame, WindowSpec, parse_formula,
};

/// Upper memory budget (64 MiB) for materialized text values across calculated-column formula evaluations.
pub const MAX_MATERIALIZED_TEXT_BYTES: usize = 64 * 1024 * 1024;
/// Upper retained memory budget (64 MiB) across deduplicated window `PARTITION BY` and `ORDER BY` key columns.
const MAX_WINDOW_KEY_BYTES: usize = 64 * 1024 * 1024;
/// Batched key-comparison flush stride for metering and cancellation inside `sort_partitions`.
const SORT_OP_CHARGE_BATCH: usize = 512;
/// Default deterministic seed for formula `gauss(...)` and `rnd(...)` calls without an explicit seed.
const DEFAULT_FORMULA_RNG_SEED: u64 = 0x4355_5256_4542_4F4B;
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

fn eq_text_case_insensitive(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(b) } else { a.to_lowercase() == b.to_lowercase() }
}

fn cmp_text_case_insensitive(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
    } else {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

fn is_non_empty_value(v: &FormulaValue) -> bool {
    match v {
        FormulaValue::Number(x) => x.is_finite(),
        FormulaValue::Text(s) => !s.is_empty(),
        FormulaValue::Missing => false,
    }
}

fn seed_from_f64(v: f64) -> u64 {
    let norm = normalize_zero(v);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    if norm >= 0.0 && norm.fract() == 0.0 && norm <= (u64::MAX as f64) { norm as u64 } else { norm.to_bits() }
}

fn next_rng_seed(base_seed: u64, counter: &mut u64) -> u64 {
    let idx = *counter;
    *counter = counter.wrapping_add(1);
    if idx == 0 { base_seed } else { base_seed ^ idx.wrapping_mul(0x9E37_79B9_7F4A_7C15) }
}

fn broadcast_formula_value(
    val: FormulaValue,
    n: usize,
    charge_broadcast_ops: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    if let FormulaValue::Text(ref s) = val {
        let total_bytes = s.len().saturating_mul(n);
        if total_bytes > 0 {
            let remaining_bytes = rt.remaining_text_bytes();
            if total_bytes > remaining_bytes {
                return Err(TransformError::InvalidSpec {
                    message: format!(
                        "formula text broadcast ({} bytes across {n} rows = {total_bytes} bytes) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                        s.len(),
                        rt.max_text_bytes()
                    ),
                });
            }
            rt.charge_text_bytes(total_bytes)?;
        }
    }
    if charge_broadcast_ops && n > 1 {
        rt.charge_ops(n)?;
    }
    Ok(vec![val; n])
}

/// Typed runtime value produced by evaluating a formula expression.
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

    /// True if value is non-missing.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !matches!(self, Self::Missing)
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

struct IndexedTableEvalContext<'a> {
    inner: TableEvalContext<'a>,
    title_index: ColumnTitleIndex<'a>,
}

impl<'a> IndexedTableEvalContext<'a> {
    fn new(sheet: &'a DataSheet, info_sheet: Option<&'a InfoSheet>) -> Self {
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

/// Parse and evaluate a formula string against a [`DataSheet`] (and optional [`InfoSheet`]).
pub fn evaluate_formula_for_sheet(formula: &str, sheet: &DataSheet, info_sheet: Option<&InfoSheet>) -> Result<Vec<FormulaValue>, TransformError> {
    let expr = parse_formula(formula)?;
    let ctx = IndexedTableEvalContext::new(sheet, info_sheet);
    eval_column_expr(&expr, &ctx)
}

/// Evaluate a parsed [`Expr`] in a scalar (`row_count = 1`) environment.
pub fn eval_scalar_expr(expr: &Expr, ctx: &dyn FormulaContext) -> Result<FormulaValue, TransformError> {
    let vals = eval_column_expr(expr, ctx)?;
    Ok(vals.into_iter().next().unwrap_or(FormulaValue::Missing))
}

fn normalize_col_len(mut vals: Vec<FormulaValue>, n: usize) -> Vec<FormulaValue> {
    vals.resize(n, FormulaValue::Missing);
    vals
}

/// Conservatively estimate aggregate row-level operations for evaluating `expr` over `row_count` rows.
///
/// Counts every column-producing or column-consuming AST operation (`Unary`, `Binary`, `Call`,
/// `WindowCall`, and non-scalar `Var` references) iteratively, multiplies by `row_count`, and adds
/// `O(N * ceil(log2(N)))` sort work for 1-argument `rank`/`dense_rank` calls and
/// `O(N * ceil(log2(N)) * K)` key-comparison work for every `WindowCall` carrying `K` `ORDER BY`
/// keys using saturating arithmetic so oversized formulas can be rejected before allocation.
#[must_use]
pub fn estimate_formula_row_ops(expr: &Expr, row_count: usize) -> usize {
    if row_count == 0 {
        return 0;
    }
    let mut op_nodes = 0_usize;
    let mut extra_ops = 0_usize;
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Number(_) | Expr::Text(_) => {}
            Expr::Var(vref) => {
                let is_non_scalar = match vref {
                    VarRef::InfoConstant(_) => false,
                    VarRef::Ident(name) => !is_builtin_constant(name),
                    VarRef::RowOneBased | VarRef::IndexZeroBased | VarRef::ColumnByIndex(_) | VarRef::ColumnByName(_) | VarRef::Bracketed(_) => true,
                };
                if is_non_scalar {
                    op_nodes = op_nodes.saturating_add(1);
                }
            }
            Expr::Unary { expr: inner, .. } => {
                op_nodes = op_nodes.saturating_add(1);
                stack.push(inner);
            }
            Expr::Binary { left, right, .. } => {
                op_nodes = op_nodes.saturating_add(1);
                stack.push(left);
                stack.push(right);
            }
            Expr::Call { name, args } => {
                op_nodes = op_nodes.saturating_add(1);
                if args.len() == 1 && row_count > 1 && (name.eq_ignore_ascii_case("rank") || name.eq_ignore_ascii_case("dense_rank")) {
                    let log2_ceil = (usize::BITS - (row_count - 1).leading_zeros()) as usize;
                    extra_ops = extra_ops.saturating_add(row_count.saturating_mul(log2_ceil));
                }
                for arg in args {
                    stack.push(arg);
                }
            }
            Expr::WindowCall { name, args, filter, window } => {
                op_nodes = op_nodes.saturating_add(1);
                if args.len() == 1 && row_count > 1 && (name.eq_ignore_ascii_case("rank") || name.eq_ignore_ascii_case("dense_rank")) {
                    let log2_ceil = (usize::BITS - (row_count - 1).leading_zeros()) as usize;
                    extra_ops = extra_ops.saturating_add(row_count.saturating_mul(log2_ceil));
                }
                for arg in args {
                    stack.push(arg);
                }
                if let Some(f) = filter {
                    stack.push(f);
                }
                if let Some(w) = window {
                    if !w.order_by.is_empty() && row_count > 1 {
                        let log2_ceil = (usize::BITS - (row_count - 1).leading_zeros()) as usize;
                        let sort_ops = row_count.saturating_mul(log2_ceil).saturating_mul(w.order_by.len());
                        extra_ops = extra_ops.saturating_add(sort_ops);
                    }
                    for p in &w.partition_by {
                        stack.push(p);
                    }
                    for o in &w.order_by {
                        stack.push(&o.expr);
                    }
                    if let Some(frame) = &w.frame {
                        if let FrameBound::Preceding(e) | FrameBound::Following(e) = &frame.start {
                            stack.push(e);
                        }
                        if let FrameBound::Preceding(e) | FrameBound::Following(e) = &frame.end {
                            stack.push(e);
                        }
                    }
                }
            }
        }
    }
    op_nodes.saturating_mul(row_count).saturating_add(extra_ops)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()` in `O(N)` vectorized passes.
pub fn eval_column_expr(expr: &Expr, ctx: &dyn FormulaContext) -> Result<Vec<FormulaValue>, TransformError> {
    eval_column_expr_cancellable(expr, ctx, None)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()` with aggregate work-budget
/// enforcement, per-evaluation source-column caching, and cooperative cancellation polling.
pub fn eval_column_expr_cancellable(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let mut budget = FormulaEvalBudget::default();
    eval_column_expr_with_budget(expr, ctx, cancelled, &mut budget)
}

#[cfg(test)]
fn eval_column_expr_with_limit(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    max_ops: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let mut budget = FormulaEvalBudget::new(max_ops, MAX_MATERIALIZED_TEXT_BYTES);
    eval_column_expr_with_budget(expr, ctx, cancelled, &mut budget)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()` against a shared
/// [`FormulaEvalBudget`], enforcing cumulative row-operation and retained text-byte limits
/// alongside cooperative cancellation polling.
pub fn eval_column_expr_with_budget(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    cancelled: Option<&AtomicBool>,
    budget: &mut FormulaEvalBudget,
) -> Result<Vec<FormulaValue>, TransformError> {
    ctx.validate_context()?;
    if cancelled.is_some_and(|flag| flag.load(AtomicOrdering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    let estimated = estimate_formula_row_ops(expr, ctx.row_count());
    let projected_ops = budget.ops_used().saturating_add(estimated);
    if projected_ops > budget.max_row_ops {
        return Err(TransformError::FormulaWorkLimitExceeded { ops: projected_ops, limit: budget.max_row_ops });
    }
    let (rc, expr_charged_text_bytes) = {
        let mut rt = EvalRuntime::new(cancelled, budget);
        rt.check_cancelled()?;
        let rc = eval_column_expr_shared_with_runtime(expr, ctx, &mut rt)?;
        let charged = rt.expr_charged_text_bytes;
        (rc, charged)
    };
    let values = Rc::try_unwrap(rc).unwrap_or_else(|shared| (*shared).clone());
    let retained_text_bytes = values.iter().fold(0usize, |acc, v| match v {
        FormulaValue::Text(s) => acc.saturating_add(s.len()),
        _ => acc,
    });
    budget.charge_text_bytes(retained_text_bytes.saturating_sub(expr_charged_text_bytes))?;
    Ok(values)
}

type SharedValues = Rc<Vec<FormulaValue>>;

struct EvalRuntime<'a> {
    rng_counter: u64,
    col_cache: HashMap<usize, SharedValues>,
    x_col_cache: Option<SharedValues>,
    budget: &'a mut FormulaEvalBudget,
    expr_charged_text_bytes: usize,
    cancelled: Option<&'a AtomicBool>,
}

impl<'a> EvalRuntime<'a> {
    fn new(cancelled: Option<&'a AtomicBool>, budget: &'a mut FormulaEvalBudget) -> Self {
        Self { rng_counter: 0, col_cache: HashMap::new(), x_col_cache: None, budget, expr_charged_text_bytes: 0, cancelled }
    }

    fn remaining_ops(&self) -> usize {
        self.budget.remaining_ops()
    }

    fn check_cancelled(&self) -> Result<(), TransformError> {
        if self.cancelled.is_some_and(|flag| flag.load(AtomicOrdering::Relaxed)) {
            return Err(TransformError::Cancelled);
        }
        Ok(())
    }

    fn check_cancelled_periodic(&self, idx: usize) -> Result<(), TransformError> {
        if idx.is_multiple_of(FORMULA_CANCEL_CHECK_INTERVAL) {
            self.check_cancelled()?;
        }
        Ok(())
    }

    fn charge_ops(&mut self, ops: usize) -> Result<(), TransformError> {
        self.check_cancelled()?;
        self.budget.charge_ops(ops)
    }

    fn charge_text_bytes(&mut self, bytes: usize) -> Result<(), TransformError> {
        if bytes == 0 {
            return Ok(());
        }
        self.budget.charge_text_bytes(bytes)?;
        self.expr_charged_text_bytes = self.expr_charged_text_bytes.saturating_add(bytes);
        Ok(())
    }

    fn remaining_text_bytes(&self) -> usize {
        self.budget.max_text_bytes.saturating_sub(self.budget.text_bytes_used())
    }

    fn max_text_bytes(&self) -> usize {
        self.budget.max_text_bytes
    }

    fn load_column(&mut self, col_idx: usize, n: usize, ctx: &dyn FormulaContext) -> Result<Option<Rc<Vec<FormulaValue>>>, TransformError> {
        if let Some(cached) = self.col_cache.get(&col_idx) {
            return Ok(Some(Rc::clone(cached)));
        }
        self.charge_ops(n)?;
        let Some(vals) = ctx.column_values(col_idx) else {
            return Ok(None);
        };
        let rc = Rc::new(normalize_col_len(vals, n));
        self.col_cache.insert(col_idx, Rc::clone(&rc));
        Ok(Some(rc))
    }

    fn load_x_column(&mut self, n: usize, ctx: &dyn FormulaContext) -> Result<Option<Rc<Vec<FormulaValue>>>, TransformError> {
        if let Some(cached) = &self.x_col_cache
            && cached.len() == n
        {
            return Ok(Some(Rc::clone(cached)));
        }
        let Some(xs) = ctx.resolve_x_column_checked()? else {
            return Ok(None);
        };
        self.charge_ops(n)?;
        let rc = Rc::new(normalize_col_len(xs, n));
        self.x_col_cache = Some(Rc::clone(&rc));
        Ok(Some(rc))
    }
}

enum EvalSlot {
    Scalar(FormulaValue),
    Column(Vec<FormulaValue>),
    SharedColumn(Rc<Vec<FormulaValue>>),
}

impl EvalSlot {
    fn into_shared_column(self, n: usize, rt: &mut EvalRuntime<'_>) -> Result<Rc<Vec<FormulaValue>>, TransformError> {
        match self {
            Self::SharedColumn(rc) if rc.len() == n => Ok(rc),
            Self::SharedColumn(rc) => Ok(Rc::new(normalize_col_len((*rc).clone(), n))),
            Self::Column(col) => Ok(Rc::new(normalize_col_len(col, n))),
            Self::Scalar(v) => Ok(Rc::new(broadcast_formula_value(v, n, true, rt)?)),
        }
    }
}

enum EvalStep<'a> {
    Visit(&'a Expr),
    ApplyUnary(UnaryOp),
    ApplyBinary(BinaryOp),
}

fn eval_column_expr_shared_with_runtime(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Rc<Vec<FormulaValue>>, TransformError> {
    let n = ctx.row_count();
    eval_expr_slot_with_runtime(expr, ctx, rt)?.into_shared_column(n, rt)
}

fn eval_expr_slot_with_runtime(expr: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<EvalSlot, TransformError> {
    let n = ctx.row_count();
    let mut steps = vec![EvalStep::Visit(expr)];
    let mut stack: Vec<EvalSlot> = Vec::new();
    while let Some(step) = steps.pop() {
        rt.check_cancelled()?;
        match step {
            EvalStep::Visit(node) => match node {
                Expr::Number(v) => stack.push(EvalSlot::Scalar(FormulaValue::from_f64(*v))),
                Expr::Text(s) => stack.push(EvalSlot::Scalar(FormulaValue::Text(s.clone()))),
                Expr::Var(vref) => stack.push(eval_var_ref(vref, ctx, rt)?),
                Expr::Unary { op, expr: inner } => {
                    steps.push(EvalStep::ApplyUnary(*op));
                    steps.push(EvalStep::Visit(inner));
                }
                Expr::Binary { op, left, right } => {
                    steps.push(EvalStep::ApplyBinary(*op));
                    steps.push(EvalStep::Visit(right));
                    steps.push(EvalStep::Visit(left));
                }
                Expr::Call { name, args } => stack.push(EvalSlot::Column(eval_windowed_call(name, args, None, None, ctx, rt)?)),
                Expr::WindowCall { name, args, filter, window } => {
                    stack.push(EvalSlot::Column(eval_windowed_call(name, args, filter.as_deref(), window.as_ref(), ctx, rt)?));
                }
            },
            EvalStep::ApplyUnary(op) => {
                let slot = stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation stack underflow") })?;
                match slot {
                    EvalSlot::Scalar(v) => {
                        rt.charge_ops(1)?;
                        stack.push(EvalSlot::Scalar(apply_unary(op, &v)));
                    }
                    EvalSlot::Column(mut col) => {
                        col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, v) in col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            *v = apply_unary(op, v);
                        }
                        stack.push(EvalSlot::Column(col));
                    }
                    EvalSlot::SharedColumn(rc) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let v = rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_unary(op, v));
                        }
                        stack.push(EvalSlot::Column(out));
                    }
                }
            }
            EvalStep::ApplyBinary(op) => {
                let rhs = stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation stack underflow") })?;
                let lhs = stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation stack underflow") })?;
                let out = match (lhs, rhs) {
                    (EvalSlot::Scalar(a), EvalSlot::Scalar(b)) => {
                        rt.charge_ops(1)?;
                        EvalSlot::Scalar(apply_binary(op, &a, &b))
                    }
                    (EvalSlot::Column(mut col), EvalSlot::Scalar(b)) => {
                        col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, a) in col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            *a = apply_binary(op, a, &b);
                        }
                        EvalSlot::Column(col)
                    }
                    (EvalSlot::SharedColumn(rc), EvalSlot::Scalar(b)) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let a = rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_binary(op, a, &b));
                        }
                        EvalSlot::Column(out)
                    }
                    (EvalSlot::Scalar(a), EvalSlot::Column(mut col)) => {
                        col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, b) in col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            *b = apply_binary(op, &a, b);
                        }
                        EvalSlot::Column(col)
                    }
                    (EvalSlot::Scalar(a), EvalSlot::SharedColumn(rc)) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let b = rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_binary(op, &a, b));
                        }
                        EvalSlot::Column(out)
                    }
                    (EvalSlot::Column(mut lhs_col), EvalSlot::Column(rhs_col)) => {
                        lhs_col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, a) in lhs_col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            let b = rhs_col.get(r).unwrap_or(&FormulaValue::Missing);
                            *a = apply_binary(op, a, b);
                        }
                        EvalSlot::Column(lhs_col)
                    }
                    (EvalSlot::Column(mut lhs_col), EvalSlot::SharedColumn(rhs_rc)) => {
                        lhs_col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, a) in lhs_col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            let b = rhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            *a = apply_binary(op, a, b);
                        }
                        EvalSlot::Column(lhs_col)
                    }
                    (EvalSlot::SharedColumn(lhs_rc), EvalSlot::Column(mut rhs_col)) => {
                        rhs_col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, b) in rhs_col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            let a = lhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            *b = apply_binary(op, a, b);
                        }
                        EvalSlot::Column(rhs_col)
                    }
                    (EvalSlot::SharedColumn(lhs_rc), EvalSlot::SharedColumn(rhs_rc)) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let a = lhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            let b = rhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_binary(op, a, b));
                        }
                        EvalSlot::Column(out)
                    }
                };
                stack.push(out);
            }
        }
    }
    stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation produced no result") })
}

fn eval_var_ref(vref: &VarRef, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<EvalSlot, TransformError> {
    let n = ctx.row_count();
    match vref {
        VarRef::RowOneBased => {
            if n == 1
                && let Some(v) = ctx.resolve_scalar("$row")
            {
                return Ok(EvalSlot::Scalar(v));
            }
            rt.charge_ops(n)?;
            let mut out = Vec::with_capacity(n);
            for r in 1..=n {
                rt.check_cancelled_periodic(r)?;
                #[allow(clippy::cast_precision_loss)]
                out.push(FormulaValue::Number(r as f64));
            }
            Ok(EvalSlot::Column(out))
        }
        VarRef::IndexZeroBased => {
            if n == 1
                && let Some(v) = ctx.resolve_scalar("$index")
            {
                return Ok(EvalSlot::Scalar(v));
            }
            rt.charge_ops(n)?;
            let mut out = Vec::with_capacity(n);
            for r in 0..n {
                rt.check_cancelled_periodic(r)?;
                #[allow(clippy::cast_precision_loss)]
                out.push(FormulaValue::Number(r as f64));
            }
            Ok(EvalSlot::Column(out))
        }
        VarRef::ColumnByIndex(idx) => {
            rt.load_column(*idx, n, ctx)?.map(EvalSlot::SharedColumn).ok_or_else(|| TransformError::UnknownVariable { name: format!("col({idx})") })
        }
        VarRef::ColumnByName(name) => {
            if name.trim().eq_ignore_ascii_case("x")
                && let Some(xs) = rt.load_x_column(n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(xs));
            }
            if let Some(idx) = ctx.resolve_column_index(name)
                && let Some(vals) = rt.load_column(idx, n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(vals));
            }
            Err(TransformError::UnknownVariable { name: name.clone() })
        }
        VarRef::InfoConstant(key) => {
            let v = ctx.resolve_info_constant(key).ok_or_else(|| TransformError::UnknownVariable { name: format!("Info(\"{key}\")") })?;
            Ok(EvalSlot::Scalar(v))
        }
        VarRef::Bracketed(name) => {
            if let Some(idx) = ctx.resolve_column_index(name)
                && let Some(vals) = rt.load_column(idx, n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(vals));
            }
            if name.trim().eq_ignore_ascii_case("x")
                && let Some(xs) = rt.load_x_column(n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(xs));
            }
            if let Some(v) = ctx.resolve_info_constant(name) {
                return Ok(EvalSlot::Scalar(v));
            }
            if let Some(v) = ctx.resolve_scalar(name) {
                return Ok(EvalSlot::Scalar(v));
            }
            Err(TransformError::UnknownVariable { name: name.clone() })
        }
        VarRef::Ident(name) => resolve_ident_var(name, ctx, rt),
    }
}

fn resolve_ident_var(name: &str, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<EvalSlot, TransformError> {
    let n = ctx.row_count();
    let trimmed = name.trim();
    if let Some(v) = ctx.resolve_scalar(trimmed) {
        return Ok(EvalSlot::Scalar(v));
    }
    if let Some(c) = reserved_literal(trimmed) {
        return Ok(EvalSlot::Scalar(c));
    }
    if trimmed.eq_ignore_ascii_case("null") {
        if let Some(idx) = ctx.resolve_column_index_exact(trimmed)
            && let Some(vals) = rt.load_column(idx, n, ctx)?
        {
            return Ok(EvalSlot::SharedColumn(vals));
        }
        return Ok(EvalSlot::Scalar(FormulaValue::Missing));
    }
    if is_math_constant(trimmed) {
        if let Some(idx) = ctx.resolve_column_index_exact(trimmed)
            && let Some(vals) = rt.load_column(idx, n, ctx)?
        {
            return Ok(EvalSlot::SharedColumn(vals));
        }
        if let Some(c) = math_constant(trimmed) {
            return Ok(EvalSlot::Scalar(c));
        }
        if let Some(v) = ctx.resolve_info_constant(trimmed) {
            return Ok(EvalSlot::Scalar(v));
        }
        return Err(TransformError::UnknownVariable { name: name.to_owned() });
    }
    if trimmed.eq_ignore_ascii_case("x")
        && let Some(xs) = rt.load_x_column(n, ctx)?
    {
        return Ok(EvalSlot::SharedColumn(xs));
    }
    if let Some(idx) = ctx.resolve_column_index(trimmed)
        && let Some(vals) = rt.load_column(idx, n, ctx)?
    {
        return Ok(EvalSlot::SharedColumn(vals));
    }
    if let Some(v) = ctx.resolve_info_constant(trimmed) {
        return Ok(EvalSlot::Scalar(v));
    }
    Err(TransformError::UnknownVariable { name: name.to_owned() })
}

/// Returns `true` only for reserved non-column keyword literals (`true`, `false`, `nan`)
/// so static dependency extraction never skips column names such as `Null`, `E`, `e`, `pi`, or `tau`.
pub(crate) fn is_builtin_constant(name: &str) -> bool {
    reserved_literal(name.trim()).is_some()
}

pub(crate) fn is_math_constant(name: &str) -> bool {
    math_constant(name).is_some()
}

fn reserved_literal(name: &str) -> Option<FormulaValue> {
    if name.eq_ignore_ascii_case("true") {
        Some(FormulaValue::Number(1.0))
    } else if name.eq_ignore_ascii_case("false") {
        Some(FormulaValue::Number(0.0))
    } else if name.eq_ignore_ascii_case("nan") {
        Some(FormulaValue::Missing)
    } else {
        None
    }
}

fn math_constant(name: &str) -> Option<FormulaValue> {
    if name.eq_ignore_ascii_case("pi") {
        Some(FormulaValue::Number(std::f64::consts::PI))
    } else if name.eq_ignore_ascii_case("e") {
        Some(FormulaValue::Number(std::f64::consts::E))
    } else if name.eq_ignore_ascii_case("tau") {
        Some(FormulaValue::Number(std::f64::consts::TAU))
    } else {
        None
    }
}

fn apply_unary(op: UnaryOp, val: &FormulaValue) -> FormulaValue {
    match op {
        UnaryOp::Pos => val.as_finite_f64().map_or(FormulaValue::Missing, FormulaValue::from_f64),
        UnaryOp::Neg => val.as_finite_f64().map_or(FormulaValue::Missing, |x| FormulaValue::from_f64(-x)),
        UnaryOp::Not => val.as_bool().map_or(FormulaValue::Missing, |b| FormulaValue::Number(if b { 0.0 } else { 1.0 })),
    }
}

fn apply_binary(op: BinaryOp, lhs: &FormulaValue, rhs: &FormulaValue) -> FormulaValue {
    match op {
        // Strong Kleene three-valued logic (Kleene, *Introduction to Metamathematics*, 1952, §64):
        // `false and Missing -> false`, `true or Missing -> true`, otherwise `Missing`.
        BinaryOp::And => match (lhs.as_bool(), rhs.as_bool()) {
            (Some(false), _) | (_, Some(false)) => FormulaValue::Number(0.0),
            (Some(true), Some(true)) => FormulaValue::Number(1.0),
            _ => FormulaValue::Missing,
        },
        BinaryOp::Or => match (lhs.as_bool(), rhs.as_bool()) {
            (Some(true), _) | (_, Some(true)) => FormulaValue::Number(1.0),
            (Some(false), Some(false)) => FormulaValue::Number(0.0),
            _ => FormulaValue::Missing,
        },
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => apply_comparison(op, lhs, rhs),
        _ => {
            let (Some(a), Some(b)) = (lhs.as_finite_f64(), rhs.as_finite_f64()) else {
                return FormulaValue::Missing;
            };
            let out = match op {
                BinaryOp::Add => a + b,
                BinaryOp::Sub => a - b,
                BinaryOp::Mul => a * b,
                BinaryOp::Div => a / b,
                BinaryOp::Mod => {
                    if b == 0.0 {
                        f64::NAN
                    } else {
                        normalize_zero(a % b)
                    }
                }
                BinaryOp::Pow => a.powf(b),
                BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::And | BinaryOp::Or => f64::NAN,
            };
            FormulaValue::from_f64(out)
        }
    }
}

fn apply_comparison(op: BinaryOp, lhs: &FormulaValue, rhs: &FormulaValue) -> FormulaValue {
    match (lhs, rhs) {
        (FormulaValue::Number(a), FormulaValue::Number(b)) if a.is_finite() && b.is_finite() => {
            let Some(ordering) = a.partial_cmp(b) else {
                return FormulaValue::Missing;
            };
            FormulaValue::Number(if cmp_ordering_matches(op, ordering) { 1.0 } else { 0.0 })
        }
        (FormulaValue::Text(a), FormulaValue::Text(b)) => {
            let flag = match op {
                BinaryOp::Eq => eq_text_case_insensitive(a, b),
                BinaryOp::Ne => !eq_text_case_insensitive(a, b),
                _ => cmp_ordering_matches(op, cmp_text_case_insensitive(a, b)),
            };
            FormulaValue::Number(if flag { 1.0 } else { 0.0 })
        }
        _ => FormulaValue::Missing,
    }
}

fn cmp_ordering_matches(op: BinaryOp, ordering: Ordering) -> bool {
    match op {
        BinaryOp::Eq => ordering == Ordering::Equal,
        BinaryOp::Ne => ordering != Ordering::Equal,
        BinaryOp::Lt => ordering == Ordering::Less,
        BinaryOp::Le => ordering != Ordering::Greater,
        BinaryOp::Gt => ordering == Ordering::Greater,
        BinaryOp::Ge => ordering != Ordering::Less,
        _ => false,
    }
}

fn eval_windowed_call(
    name: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    rt.check_cancelled()?;
    let lower = name.to_ascii_lowercase();
    let has_clauses = filter.is_some() || window.is_some();

    if !has_clauses && let Some(res) = try_eval_special_call(&lower, args, ctx, rt)? {
        return Ok(res);
    }
    if let Some(res) = try_eval_aggregate_call(&lower, args, filter, window, ctx, rt)? {
        return Ok(res);
    }
    if let Some(res) = try_eval_window_call(&lower, args, filter, window, ctx, rt)? {
        return Ok(res);
    }
    if has_clauses {
        return Err(TransformError::InvalidSpec { message: format!("function `{lower}` does not support `OVER` or `WHERE`/`FILTER` clauses") });
    }
    eval_scalar_call(&lower, args, ctx, rt)
}

fn check_arity(name: &str, args: &[Expr], expected: usize) -> Result<(), TransformError> {
    if args.len() != expected {
        return Err(TransformError::ArityMismatch { function: name.to_owned(), expected: expected.to_string(), actual: args.len() });
    }
    Ok(())
}

fn check_min_arity(name: &str, args: &[Expr], min: usize) -> Result<(), TransformError> {
    if args.len() < min {
        return Err(TransformError::ArityMismatch { function: name.to_owned(), expected: format!("at least {min}"), actual: args.len() });
    }
    Ok(())
}

fn take_or_clone_slot_value(
    slot: &mut EvalSlot,
    row: usize,
    fn_name: &str,
    n: usize,
    charged_so_far: &mut usize,
    rt: &EvalRuntime<'_>,
) -> Result<FormulaValue, TransformError> {
    match slot {
        EvalSlot::Column(col) => Ok(col.get_mut(row).map_or(FormulaValue::Missing, |v| std::mem::replace(v, FormulaValue::Missing))),
        EvalSlot::Scalar(val) => {
            if let FormulaValue::Text(s) = val {
                *charged_so_far = charged_so_far.saturating_add(s.len());
                let remaining_bytes = rt.remaining_text_bytes();
                if *charged_so_far > remaining_bytes {
                    return Err(TransformError::InvalidSpec {
                        message: format!(
                            "`{fn_name}` text output ({charged_so_far} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                            rt.max_text_bytes()
                        ),
                    });
                }
            }
            Ok(val.clone())
        }
        EvalSlot::SharedColumn(rc) => {
            let Some(val) = rc.get(row) else {
                return Ok(FormulaValue::Missing);
            };
            if let FormulaValue::Text(s) = val {
                *charged_so_far = charged_so_far.saturating_add(s.len());
                let remaining_bytes = rt.remaining_text_bytes();
                if *charged_so_far > remaining_bytes {
                    return Err(TransformError::InvalidSpec {
                        message: format!(
                            "`{fn_name}` text output ({charged_so_far} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                            rt.max_text_bytes()
                        ),
                    });
                }
            }
            Ok(val.clone())
        }
    }
}

fn eval_if_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let [cond_expr, t_expr, f_expr] = args else {
        return Err(TransformError::ArityMismatch { function: String::from("if"), expected: String::from("3"), actual: args.len() });
    };
    let n = ctx.row_count();
    let cond = eval_column_expr_shared_with_runtime(cond_expr, ctx, rt)?;
    let mut bools = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        bools.push(cond.get(r).and_then(FormulaValue::as_bool));
    }
    let mut t_slot = if bools.contains(&Some(true)) { Some(eval_expr_slot_with_runtime(t_expr, ctx, rt)?) } else { None };
    let mut f_slot = if bools.contains(&Some(false)) { Some(eval_expr_slot_with_runtime(f_expr, ctx, rt)?) } else { None };
    rt.charge_ops(n)?;
    let mut out = Vec::with_capacity(n);
    let mut text_bytes = 0_usize;
    for (r, b) in bools.into_iter().enumerate() {
        rt.check_cancelled_periodic(r)?;
        let val = match b {
            Some(true) => match t_slot.as_mut() {
                Some(slot) => take_or_clone_slot_value(slot, r, "if", n, &mut text_bytes, rt)?,
                None => FormulaValue::Missing,
            },
            Some(false) => match f_slot.as_mut() {
                Some(slot) => take_or_clone_slot_value(slot, r, "if", n, &mut text_bytes, rt)?,
                None => FormulaValue::Missing,
            },
            None => FormulaValue::Missing,
        };
        out.push(val);
    }
    rt.charge_text_bytes(text_bytes)?;
    Ok(out)
}

fn eval_coalesce_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    check_min_arity("coalesce", args, 1)?;
    let n = ctx.row_count();
    let mut out = vec![FormulaValue::Missing; n];
    for arg in args {
        let mut slot = eval_expr_slot_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        let mut text_bytes = 0_usize;
        for (r, out_val) in out.iter_mut().enumerate() {
            rt.check_cancelled_periodic(r)?;
            if out_val.is_valid() {
                continue;
            }
            let is_valid = match &slot {
                EvalSlot::Scalar(v) => v.is_valid(),
                EvalSlot::Column(c) => c.get(r).is_some_and(FormulaValue::is_valid),
                EvalSlot::SharedColumn(rc) => rc.get(r).is_some_and(FormulaValue::is_valid),
            };
            if is_valid {
                *out_val = take_or_clone_slot_value(&mut slot, r, "coalesce", n, &mut text_bytes, rt)?;
            }
        }
        rt.charge_text_bytes(text_bytes)?;
    }
    Ok(out)
}

fn try_eval_special_call(
    lower: &str,
    args: &[Expr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    match lower {
        "if" => eval_if_call(args, ctx, rt).map(Some),
        "isnan" => {
            let [arg0] = args else {
                return Err(TransformError::ArityMismatch { function: String::from("isnan"), expected: String::from("1"), actual: args.len() });
            };
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            rt.charge_ops(vals.len())?;
            let mut out = Vec::with_capacity(vals.len());
            for (r, v) in vals.iter().enumerate() {
                rt.check_cancelled_periodic(r)?;
                out.push(FormulaValue::Number(if v.as_finite_f64().is_none() { 1.0 } else { 0.0 }));
            }
            Ok(Some(out))
        }
        "isvalid" | "is_defined" => {
            let [arg0] = args else {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1"), actual: args.len() });
            };
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            rt.charge_ops(vals.len())?;
            let mut out = Vec::with_capacity(vals.len());
            for (r, v) in vals.iter().enumerate() {
                rt.check_cancelled_periodic(r)?;
                out.push(FormulaValue::Number(if v.is_valid() { 1.0 } else { 0.0 }));
            }
            Ok(Some(out))
        }
        "coalesce" => eval_coalesce_call(args, ctx, rt).map(Some),
        "pi" => eval_pi_call(args, ctx, rt).map(Some),
        "concatenate" | "concat" => eval_concatenate_call(lower, args, ctx, rt).map(Some),
        "gauss" => eval_gauss_call(args, ctx, rt).map(Some),
        "rnd" => eval_rnd_call(args, ctx, rt).map(Some),
        _ => Ok(None),
    }
}

fn eval_pi_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    match args {
        [] => {
            rt.charge_ops(n)?;
            Ok(vec![FormulaValue::Number(std::f64::consts::PI); n])
        }
        [arg0] => {
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            rt.charge_ops(vals.len())?;
            let mut out = Vec::with_capacity(vals.len());
            for (r, v) in vals.iter().enumerate() {
                rt.check_cancelled_periodic(r)?;
                out.push(v.as_finite_f64().map_or(FormulaValue::Missing, |x| FormulaValue::from_f64(x * std::f64::consts::PI)));
            }
            Ok(out)
        }
        _ => Err(TransformError::ArityMismatch { function: String::from("pi"), expected: String::from("0 or 1"), actual: args.len() }),
    }
}

fn format_concat_piece(val: &FormulaValue) -> Option<Cow<'_, str>> {
    match val {
        FormulaValue::Number(v) if v.is_finite() => Some(Cow::Owned(normalize_zero(*v).to_string())),
        FormulaValue::Text(s) => Some(Cow::Borrowed(s.as_str())),
        FormulaValue::Number(_) | FormulaValue::Missing => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn append_concat_value(
    lower: &str,
    n: usize,
    buf: &mut String,
    has_any: &mut bool,
    val: &FormulaValue,
    total_bytes: &mut usize,
    arg_bytes: &mut usize,
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    if let Some(s) = format_concat_piece(val) {
        *has_any = true;
        *total_bytes = total_bytes.saturating_add(s.len());
        *arg_bytes = arg_bytes.saturating_add(s.len());
        let remaining_bytes = rt.remaining_text_bytes();
        if *arg_bytes > remaining_bytes {
            return Err(TransformError::InvalidSpec {
                message: format!(
                    "`{lower}` output ({total_bytes} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                    rt.max_text_bytes()
                ),
            });
        }
        buf.push_str(&s);
    }
    Ok(())
}

fn stream_concat_arg(
    lower: &str,
    arg_idx: usize,
    slot: EvalSlot,
    bufs: &mut [String],
    has_any: &mut [bool],
    total_bytes: &mut usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let n = bufs.len();
    let mut arg_bytes = 0_usize;
    match slot {
        EvalSlot::Scalar(val) => {
            if let Some(s) = format_concat_piece(&val) {
                let added = s.len().saturating_mul(n);
                *total_bytes = total_bytes.saturating_add(added);
                let remaining_bytes = rt.remaining_text_bytes();
                if added > remaining_bytes {
                    return Err(TransformError::InvalidSpec {
                        message: format!(
                            "`{lower}` output ({total_bytes} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                            rt.max_text_bytes()
                        ),
                    });
                }
                rt.charge_text_bytes(added)?;
                for r in 0..n {
                    rt.check_cancelled_periodic(r)?;
                    has_any[r] = true;
                    bufs[r].push_str(&s);
                }
            }
        }
        EvalSlot::Column(col) if arg_idx == 0 => {
            for (r, val) in col.into_iter().take(n).enumerate() {
                rt.check_cancelled_periodic(r)?;
                match val {
                    FormulaValue::Text(s) => {
                        has_any[r] = true;
                        *total_bytes = total_bytes.saturating_add(s.len());
                        bufs[r] = s;
                    }
                    other => append_concat_value(lower, n, &mut bufs[r], &mut has_any[r], &other, total_bytes, &mut arg_bytes, rt)?,
                }
            }
            rt.charge_text_bytes(arg_bytes)?;
        }
        EvalSlot::Column(col) => {
            for r in 0..n {
                rt.check_cancelled_periodic(r)?;
                let val = col.get(r).unwrap_or(&FormulaValue::Missing);
                append_concat_value(lower, n, &mut bufs[r], &mut has_any[r], val, total_bytes, &mut arg_bytes, rt)?;
            }
            rt.charge_text_bytes(arg_bytes)?;
        }
        EvalSlot::SharedColumn(rc) => {
            for r in 0..n {
                rt.check_cancelled_periodic(r)?;
                let val = rc.get(r).unwrap_or(&FormulaValue::Missing);
                append_concat_value(lower, n, &mut bufs[r], &mut has_any[r], val, total_bytes, &mut arg_bytes, rt)?;
            }
            rt.charge_text_bytes(arg_bytes)?;
        }
    }
    Ok(())
}

fn eval_concatenate_call(
    lower: &str,
    args: &[Expr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    check_min_arity(lower, args, 1)?;
    let n = ctx.row_count();
    if n == 0 {
        for arg in args {
            let _ = eval_expr_slot_with_runtime(arg, ctx, rt)?;
        }
        return Ok(Vec::new());
    }
    let mut bufs: Vec<String> = vec![String::new(); n];
    let mut has_any: Vec<bool> = vec![false; n];
    let mut total_bytes = 0_usize;
    for (arg_idx, arg) in args.iter().enumerate() {
        let slot = eval_expr_slot_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        stream_concat_arg(lower, arg_idx, slot, &mut bufs, &mut has_any, &mut total_bytes, rt)?;
    }
    Ok(bufs.into_iter().zip(has_any).map(|(buf, any)| if any { FormulaValue::Text(buf) } else { FormulaValue::Missing }).collect())
}

fn eval_gauss_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let (means, sds, base_seed): (Option<SharedValues>, Option<SharedValues>, u64) = match args {
        [] => (None, None, DEFAULT_FORMULA_RNG_SEED),
        [mean_e, sd_e] => (
            Some(eval_column_expr_shared_with_runtime(mean_e, ctx, rt)?),
            Some(eval_column_expr_shared_with_runtime(sd_e, ctx, rt)?),
            DEFAULT_FORMULA_RNG_SEED,
        ),
        [mean_e, sd_e, seed_e] => {
            let means = eval_column_expr_shared_with_runtime(mean_e, ctx, rt)?;
            let sds = eval_column_expr_shared_with_runtime(sd_e, ctx, rt)?;
            let seed_val = eval_scalar_const_arg(seed_e, ctx, rt)?;
            (Some(means), Some(sds), seed_from_f64(seed_val))
        }
        _ => return Err(TransformError::ArityMismatch { function: String::from("gauss"), expected: String::from("0, 2, or 3"), actual: args.len() }),
    };
    rt.charge_ops(n)?;
    let mut rng = DeterministicRng::from_seed(next_rng_seed(base_seed, &mut rt.rng_counter));
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        let mu = means.as_ref().map_or(Some(0.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let sd = sds.as_ref().map_or(Some(1.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let val = match (mu, sd) {
            (Some(mu), Some(sd)) if sd > 0.0 => rng.normal(mu, sd).map_or(FormulaValue::Missing, FormulaValue::from_f64),
            (Some(mu), Some(0.0)) => FormulaValue::from_f64(mu),
            _ => FormulaValue::Missing,
        };
        out.push(val);
    }
    Ok(out)
}

fn eval_rnd_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let (lows, highs, base_seed): (Option<SharedValues>, Option<SharedValues>, u64) = match args {
        [] => (None, None, DEFAULT_FORMULA_RNG_SEED),
        [hi_e] => (None, Some(eval_column_expr_shared_with_runtime(hi_e, ctx, rt)?), DEFAULT_FORMULA_RNG_SEED),
        [lo_e, hi_e] => (
            Some(eval_column_expr_shared_with_runtime(lo_e, ctx, rt)?),
            Some(eval_column_expr_shared_with_runtime(hi_e, ctx, rt)?),
            DEFAULT_FORMULA_RNG_SEED,
        ),
        [lo_e, hi_e, seed_e] => {
            let lows = eval_column_expr_shared_with_runtime(lo_e, ctx, rt)?;
            let highs = eval_column_expr_shared_with_runtime(hi_e, ctx, rt)?;
            let seed_val = eval_scalar_const_arg(seed_e, ctx, rt)?;
            (Some(lows), Some(highs), seed_from_f64(seed_val))
        }
        _ => {
            return Err(TransformError::ArityMismatch { function: String::from("rnd"), expected: String::from("0, 1, 2, or 3"), actual: args.len() });
        }
    };
    rt.charge_ops(n)?;
    let mut rng = DeterministicRng::from_seed(next_rng_seed(base_seed, &mut rt.rng_counter));
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        let lo = lows.as_ref().map_or(Some(0.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let hi = highs.as_ref().map_or(Some(1.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let val = match (lo, hi) {
            (Some(lo), Some(hi)) if lo < hi => {
                let u = rng.next_f64();
                let span = hi - lo;
                let drawn = if span.is_finite() { lo + u * span } else { lo * (1.0 - u) + hi * u };
                FormulaValue::from_f64(drawn)
            }
            (Some(lo), Some(hi)) if lo == hi => FormulaValue::from_f64(lo),
            _ => FormulaValue::Missing,
        };
        out.push(val);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PartitionKeyPart {
    Number(u64),
    Text(String),
}

impl PartitionKeyPart {
    fn from_value(v: &FormulaValue) -> Option<Self> {
        match v {
            FormulaValue::Number(x) if x.is_finite() => {
                let norm = normalize_zero(*x);
                Some(Self::Number(norm.to_bits()))
            }
            FormulaValue::Text(s) if !s.trim().is_empty() => Some(Self::Text(s.to_lowercase())),
            _ => None,
        }
    }
}

struct OrderKeyColumn {
    values: Rc<Vec<FormulaValue>>,
    direction: SortDirection,
    nulls: NullsOrder,
}

#[derive(Default)]
struct WindowKeyBudget {
    // Hold `Rc` clones for the duration of key materialization so temporary key buffers cannot be
    // freed and have their heap addresses reused before deduplication finishes.
    seen: HashMap<usize, Rc<Vec<FormulaValue>>>,
    retained_bytes: usize,
}

impl WindowKeyBudget {
    fn record(&mut self, rc: &Rc<Vec<FormulaValue>>, rt: &EvalRuntime<'_>) -> Result<(), TransformError> {
        self.retained_bytes = self.retained_bytes.saturating_add(std::mem::size_of::<Rc<Vec<FormulaValue>>>());
        let ptr = Rc::as_ptr(rc) as usize;
        if let std::collections::hash_map::Entry::Vacant(entry) = self.seen.entry(ptr) {
            let elem_bytes = rc.len().saturating_mul(std::mem::size_of::<FormulaValue>());
            let mut text_bytes = 0_usize;
            for (r, v) in rc.iter().enumerate() {
                if r > 0 {
                    rt.check_cancelled_periodic(r)?;
                }
                if let FormulaValue::Text(s) = v {
                    text_bytes = text_bytes.saturating_add(s.len());
                }
            }
            self.retained_bytes = self.retained_bytes.saturating_add(elem_bytes).saturating_add(text_bytes);
            entry.insert(Rc::clone(rc));
        }
        if self.retained_bytes > MAX_WINDOW_KEY_BYTES {
            return Err(TransformError::InvalidSpec {
                message: format!("window key columns ({} bytes) exceed maximum memory budget ({MAX_WINDOW_KEY_BYTES} bytes)", self.retained_bytes),
            });
        }
        Ok(())
    }
}

fn eval_where_mask(filter: Option<&Expr>, n: usize, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Option<Vec<bool>>, TransformError> {
    let Some(fexpr) = filter else {
        return Ok(None);
    };
    let vals = eval_column_expr_shared_with_runtime(fexpr, ctx, rt)?;
    let mut mask = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        mask.push(vals.get(r).and_then(FormulaValue::as_bool) == Some(true));
    }
    Ok(Some(mask))
}

fn eval_window_key_column(expr: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Rc<Vec<FormulaValue>>, TransformError> {
    eval_column_expr_shared_with_runtime(expr, ctx, rt).map_err(|err| match err {
        TransformError::InvalidSpec { message } if message.contains("text memory budget") => {
            TransformError::InvalidSpec { message: format!("window key columns: {message}") }
        }
        other => other,
    })
}

fn build_partitions(
    partition_by: &[Expr],
    where_mask: Option<&[bool]>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
    key_budget: &mut WindowKeyBudget,
) -> Result<Vec<Vec<usize>>, TransformError> {
    if partition_by.is_empty() {
        let rows: Vec<usize> = match where_mask {
            Some(mask) => (0..n).filter(|&r| mask.get(r).copied().unwrap_or(false)).collect(),
            None => (0..n).collect(),
        };
        return Ok(if rows.is_empty() && n == 0 { Vec::new() } else { vec![rows] });
    }

    let mut key_cols: Vec<Rc<Vec<FormulaValue>>> = Vec::with_capacity(partition_by.len());
    for expr in partition_by {
        let col = eval_window_key_column(expr, ctx, rt)?;
        key_budget.record(&col, rt)?;
        key_cols.push(col);
    }

    let mut groups: Vec<Vec<usize>> = Vec::new();
    if let [col0] = key_cols.as_slice() {
        let mut index_by_key: HashMap<PartitionKeyPart, usize> = HashMap::new();
        for r in 0..n {
            rt.check_cancelled_periodic(r)?;
            if let Some(mask) = where_mask
                && !mask.get(r).copied().unwrap_or(false)
            {
                continue;
            }
            let Some(key) = PartitionKeyPart::from_value(col0.get(r).unwrap_or(&FormulaValue::Missing)) else {
                continue;
            };
            if let Some(&gid) = index_by_key.get(&key) {
                if let Some(grp) = groups.get_mut(gid) {
                    grp.push(r);
                }
            } else {
                let gid = groups.len();
                index_by_key.insert(key, gid);
                groups.push(vec![r]);
            }
        }
    } else {
        let mut index_by_key: HashMap<Vec<PartitionKeyPart>, usize> = HashMap::new();
        for r in 0..n {
            rt.check_cancelled_periodic(r)?;
            if let Some(mask) = where_mask
                && !mask.get(r).copied().unwrap_or(false)
            {
                continue;
            }
            let Some(key): Option<Vec<PartitionKeyPart>> =
                key_cols.iter().map(|col| PartitionKeyPart::from_value(col.get(r).unwrap_or(&FormulaValue::Missing))).collect()
            else {
                continue;
            };
            if let Some(&gid) = index_by_key.get(&key) {
                if let Some(grp) = groups.get_mut(gid) {
                    grp.push(r);
                }
            } else {
                let gid = groups.len();
                index_by_key.insert(key, gid);
                groups.push(vec![r]);
            }
        }
    }
    Ok(groups)
}

fn eval_order_columns(
    order_by: &[OrderByExpr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
    key_budget: &mut WindowKeyBudget,
) -> Result<Vec<OrderKeyColumn>, TransformError> {
    let mut cols = Vec::with_capacity(order_by.len());
    for o in order_by {
        let values = eval_window_key_column(&o.expr, ctx, rt)?;
        key_budget.record(&values, rt)?;
        cols.push(OrderKeyColumn { values, direction: o.direction, nulls: o.nulls });
    }
    Ok(cols)
}

fn is_missing_for_order(v: &FormulaValue) -> bool {
    match v {
        FormulaValue::Number(x) => !x.is_finite(),
        FormulaValue::Text(_) => false,
        FormulaValue::Missing => true,
    }
}

fn cmp_formula_value_for_order(a: &FormulaValue, b: &FormulaValue, dir: SortDirection, nulls: NullsOrder) -> Ordering {
    let a_missing = is_missing_for_order(a);
    let b_missing = is_missing_for_order(b);
    match (a_missing, b_missing) {
        (true, true) => return Ordering::Equal,
        (true, false) => return if nulls == NullsOrder::First { Ordering::Less } else { Ordering::Greater },
        (false, true) => return if nulls == NullsOrder::First { Ordering::Greater } else { Ordering::Less },
        (false, false) => {}
    }
    let base = match (a, b) {
        (FormulaValue::Number(x), FormulaValue::Number(y)) => {
            let xn = if *x == 0.0 { 0.0 } else { *x };
            let yn = if *y == 0.0 { 0.0 } else { *y };
            xn.total_cmp(&yn)
        }
        (FormulaValue::Text(x), FormulaValue::Text(y)) => cmp_text_case_insensitive(x, y),
        (FormulaValue::Number(_), FormulaValue::Text(_)) => Ordering::Less,
        (FormulaValue::Text(_), FormulaValue::Number(_)) => Ordering::Greater,
        _ => Ordering::Equal,
    };
    match dir {
        SortDirection::Asc => base,
        SortDirection::Desc => base.reverse(),
    }
}

fn cmp_row_order_metered(
    r_a: usize,
    r_b: usize,
    order_cols: &[OrderKeyColumn],
    pending_ops: &mut usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<Ordering, TransformError> {
    for col in order_cols {
        *pending_ops = pending_ops.saturating_add(1);
        if *pending_ops >= SORT_OP_CHARGE_BATCH {
            let charge = *pending_ops;
            *pending_ops = 0;
            rt.charge_ops(charge)?;
        }
        let va = col.values.get(r_a).unwrap_or(&FormulaValue::Missing);
        let vb = col.values.get(r_b).unwrap_or(&FormulaValue::Missing);
        let ord = cmp_formula_value_for_order(va, vb, col.direction, col.nulls);
        if ord != Ordering::Equal {
            return Ok(ord);
        }
    }
    Ok(Ordering::Equal)
}

fn merge_pass(
    src: &[usize],
    dst: &mut [usize],
    width: usize,
    order_cols: &[OrderKeyColumn],
    pending_ops: &mut usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let m = src.len();
    let mut left = 0_usize;
    while left < m {
        let mid = left.saturating_add(width).min(m);
        let right = mid.saturating_add(width).min(m);
        if mid >= right {
            if let (Some(s_tail), Some(d_tail)) = (src.get(left..right), dst.get_mut(left..right)) {
                d_tail.copy_from_slice(s_tail);
            }
            left = right;
            continue;
        }
        let (mut i, mut j, mut out_idx) = (left, mid, left);
        while i < mid && j < right {
            let (&r_a, &r_b) = match (src.get(i), src.get(j)) {
                (Some(a), Some(b)) => (a, b),
                _ => break,
            };
            let cmp = cmp_row_order_metered(r_a, r_b, order_cols, pending_ops, rt)?;
            if cmp != Ordering::Greater {
                if let Some(slot) = dst.get_mut(out_idx) {
                    *slot = r_a;
                }
                i += 1;
            } else {
                if let Some(slot) = dst.get_mut(out_idx) {
                    *slot = r_b;
                }
                j += 1;
            }
            out_idx += 1;
        }
        if i < mid
            && let (Some(s_rem), Some(d_rem)) = (src.get(i..mid), dst.get_mut(out_idx..right))
        {
            d_rem.copy_from_slice(s_rem);
        } else if j < right
            && let (Some(s_rem), Some(d_rem)) = (src.get(j..right), dst.get_mut(out_idx..right))
        {
            d_rem.copy_from_slice(s_rem);
        }
        left = right;
    }
    Ok(())
}

/// Stably sort each window partition in place by `order_cols` using an iterative bottom-up
/// two-way merge sort with per-key comparison metering and cooperative cancellation polling.
///
/// # Reference
/// Knuth, D. E. (1998), *The Art of Computer Programming*, Vol. 3: *Sorting and Searching*,
/// 2nd ed., Addison-Wesley, §5.2.4 (*Sorting by Merging*).
fn sort_partitions(partitions: &mut [Vec<usize>], order_cols: &[OrderKeyColumn], rt: &mut EvalRuntime<'_>) -> Result<(), TransformError> {
    if order_cols.is_empty() {
        return Ok(());
    }
    let max_len = partitions.iter().map(Vec::len).max().unwrap_or(0);
    if max_len < 2 {
        rt.check_cancelled()?;
        return Ok(());
    }
    let mut scratch = vec![0_usize; max_len];
    for part in partitions {
        let m = part.len();
        if m < 2 {
            rt.check_cancelled()?;
            continue;
        }
        let Some(buf) = scratch.get_mut(..m) else {
            continue;
        };
        let mut pending_ops = 0_usize;
        let mut width = 1_usize;
        let mut in_scratch = false;
        while width < m {
            if in_scratch {
                merge_pass(buf, part.as_mut_slice(), width, order_cols, &mut pending_ops, rt)?;
            } else {
                merge_pass(part.as_slice(), buf, width, order_cols, &mut pending_ops, rt)?;
            }
            in_scratch = !in_scratch;
            width = width.saturating_mul(2);
        }
        if in_scratch {
            part.as_mut_slice().copy_from_slice(buf);
        }
        if pending_ops > 0 {
            rt.charge_ops(pending_ops)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum ResolvedBound {
    UnboundedPreceding,
    Preceding(usize),
    CurrentRow,
    Following(usize),
    UnboundedFollowing,
}

#[derive(Debug, Clone, Copy)]
struct ResolvedFrame {
    start: ResolvedBound,
    end: ResolvedBound,
}

impl ResolvedFrame {
    fn resolve(frame: &WindowFrame, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Self, TransformError> {
        let start = resolve_bound(&frame.start, ctx, rt)?;
        let end = resolve_bound(&frame.end, ctx, rt)?;
        validate_resolved_frame(start, end)?;
        Ok(Self { start, end })
    }

    fn bounds_for(self, pos: usize, part_len: usize) -> Option<(usize, usize)> {
        if part_len == 0 || pos >= part_len {
            return None;
        }
        let max_idx = (part_len - 1) as isize;
        let p = pos as isize;
        let lo_raw = match self.start {
            ResolvedBound::UnboundedPreceding => 0,
            ResolvedBound::Preceding(k) => p.saturating_sub(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::CurrentRow => p,
            ResolvedBound::Following(k) => p.saturating_add(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::UnboundedFollowing => max_idx,
        };
        let hi_raw = match self.end {
            ResolvedBound::UnboundedPreceding => 0,
            ResolvedBound::Preceding(k) => p.saturating_sub(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::CurrentRow => p,
            ResolvedBound::Following(k) => p.saturating_add(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::UnboundedFollowing => max_idx,
        };
        if hi_raw < 0 || lo_raw > max_idx || lo_raw > hi_raw {
            return None;
        }
        #[allow(clippy::cast_sign_loss)]
        let lo = lo_raw.max(0) as usize;
        #[allow(clippy::cast_sign_loss)]
        let hi = hi_raw.min(max_idx) as usize;
        (lo <= hi).then_some((lo, hi))
    }
}

fn resolve_bound(bound: &FrameBound, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<ResolvedBound, TransformError> {
    match bound {
        FrameBound::UnboundedPreceding => Ok(ResolvedBound::UnboundedPreceding),
        FrameBound::CurrentRow => Ok(ResolvedBound::CurrentRow),
        FrameBound::UnboundedFollowing => Ok(ResolvedBound::UnboundedFollowing),
        FrameBound::Preceding(expr) => Ok(ResolvedBound::Preceding(eval_nonneg_int_arg(expr, ctx, "ROWS PRECEDING", rt)?)),
        FrameBound::Following(expr) => Ok(ResolvedBound::Following(eval_nonneg_int_arg(expr, ctx, "ROWS FOLLOWING", rt)?)),
    }
}

fn validate_resolved_frame(start: ResolvedBound, end: ResolvedBound) -> Result<(), TransformError> {
    match (start, end) {
        (ResolvedBound::UnboundedFollowing, _) => {
            Err(TransformError::InvalidSpec { message: String::from("`UNBOUNDED FOLLOWING` cannot be used as `ROWS` frame start") })
        }
        (_, ResolvedBound::UnboundedPreceding) => {
            Err(TransformError::InvalidSpec { message: String::from("`UNBOUNDED PRECEDING` cannot be used as `ROWS` frame end") })
        }
        (ResolvedBound::CurrentRow, ResolvedBound::Preceding(_)) => {
            Err(TransformError::InvalidSpec { message: String::from("`ROWS` frame start `CURRENT ROW` cannot follow `PRECEDING`") })
        }
        (ResolvedBound::Following(_), ResolvedBound::Preceding(_) | ResolvedBound::CurrentRow) => {
            Err(TransformError::InvalidSpec { message: String::from("`ROWS` frame start `FOLLOWING` cannot precede `PRECEDING` or `CURRENT ROW`") })
        }
        (ResolvedBound::Preceding(a), ResolvedBound::Preceding(b)) if a < b => {
            Err(TransformError::InvalidSpec { message: format!("invalid `ROWS` frame: `{a} PRECEDING` cannot follow `{b} PRECEDING`") })
        }
        (ResolvedBound::Following(a), ResolvedBound::Following(b)) if a > b => {
            Err(TransformError::InvalidSpec { message: format!("invalid `ROWS` frame: `{a} FOLLOWING` cannot precede `{b} FOLLOWING`") })
        }
        _ => Ok(()),
    }
}

fn is_condition_ast(expr: &Expr) -> bool {
    match expr {
        Expr::Binary { op, .. } => {
            matches!(op, BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::And | BinaryOp::Or)
        }
        Expr::Unary { op: UnaryOp::Not, .. } => true,
        Expr::Var(VarRef::Ident(name)) => {
            let t = name.trim();
            t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false")
        }
        Expr::Call { name, .. } | Expr::WindowCall { name, .. } => {
            let lower = name.to_ascii_lowercase();
            matches!(lower.as_str(), "not" | "and" | "or" | "isnan" | "isvalid" | "is_defined")
        }
        _ => false,
    }
}

/// Resolve a 2-argument conditional aggregate `(arg0, arg1)` into `(condition_values, value_column)`.
///
/// Enforces the documented canonical `(values, condition)` order regardless of evaluated cell
/// contents, while preserving backwards compatibility only when `arg0` is syntactically an explicit
/// boolean/comparison expression and `arg1` is not (legacy `(condition, values)` syntax).
fn resolve_cond_val_pair(
    arg0: &Expr,
    arg1: &Expr,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<(SharedValues, SharedValues), TransformError> {
    let v0 = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
    let v1 = eval_column_expr_shared_with_runtime(arg1, ctx, rt)?;
    let a0_cond = is_condition_ast(arg0);
    let a1_cond = is_condition_ast(arg1);
    if a0_cond && !a1_cond { Ok((v0, v1)) } else { Ok((v1, v0)) }
}

#[derive(Clone, Copy)]
enum QuantileMethod {
    Type6,
    Type7,
}

enum AggOp {
    Sum,
    Count,
    CountA,
    Mean,
    Sd,
    Sem,
    Var,
    Median,
    Iqr(QuantileMethod),
    MinCol,
    MaxCol,
    GeoMean,
    Percentile { p_pct: f64, method: QuantileMethod },
    CountIf { has_value_expr: bool },
    CountAIf,
    SumIf,
    MeanIf,
    MinIf,
    MaxIf,
    SdIf,
    SemIf,
}

impl AggOp {
    fn empty_frame_value(&self) -> FormulaValue {
        match self {
            Self::Count | Self::CountA | Self::CountIf { .. } | Self::CountAIf => FormulaValue::Number(0.0),
            _ => FormulaValue::Missing,
        }
    }
}

fn eval_quantile_method_arg(arg: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<QuantileMethod, TransformError> {
    let raw = eval_scalar_const_arg(arg, ctx, rt)?;
    if raw == 6.0 {
        Ok(QuantileMethod::Type6)
    } else if raw == 7.0 {
        Ok(QuantileMethod::Type7)
    } else {
        Err(TransformError::InvalidSpec { message: format!("quantile method must be 6 or 7, got {raw}") })
    }
}

fn formula_percentile(sorted: &[f64], p_percent: f64, method: QuantileMethod) -> FormulaValue {
    if !p_percent.is_finite() || !(0.0..=100.0).contains(&p_percent) {
        return FormulaValue::Missing;
    }
    let p = p_percent / 100.0;
    let res = match method {
        QuantileMethod::Type6 => curvebook_math::quantile_type6_sorted(sorted, p),
        QuantileMethod::Type7 => curvebook_math::quantile_type7_sorted(sorted, p),
    };
    res.map_or(FormulaValue::Missing, FormulaValue::from_f64)
}

fn compute_agg_over_rows(
    op: &AggOp,
    rows: &[usize],
    where_mask: Option<&[bool]>,
    vals: &[FormulaValue],
    conds: Option<&[FormulaValue]>,
) -> FormulaValue {
    let row_active = |r: usize| -> bool { where_mask.is_none_or(|m| m.get(r).copied().unwrap_or(false)) };
    match op {
        AggOp::Count => {
            let cnt = rows.iter().filter(|&&r| row_active(r) && vals.get(r).and_then(FormulaValue::as_finite_f64).is_some()).count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        AggOp::CountA => {
            let cnt = rows.iter().filter(|&&r| row_active(r) && vals.get(r).is_some_and(is_non_empty_value)).count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        AggOp::CountIf { has_value_expr } => {
            let cnt = rows
                .iter()
                .filter(|&&r| {
                    row_active(r)
                        && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true)
                        && (!has_value_expr || vals.get(r).and_then(FormulaValue::as_finite_f64).is_some())
                })
                .count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        AggOp::CountAIf => {
            let cnt = rows
                .iter()
                .filter(|&&r| {
                    row_active(r)
                        && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true)
                        && vals.get(r).is_some_and(is_non_empty_value)
                })
                .count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        _ => {
            let is_cond = matches!(op, AggOp::SumIf | AggOp::MeanIf | AggOp::MinIf | AggOp::MaxIf | AggOp::SdIf | AggOp::SemIf);
            let mut nums: Vec<f64> = Vec::new();
            for &r in rows {
                if !row_active(r) {
                    continue;
                }
                if is_cond && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) != Some(true) {
                    continue;
                }
                if let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) {
                    nums.push(x);
                }
            }
            match op {
                AggOp::Sum | AggOp::SumIf => FormulaValue::from_f64(sum::sum(&nums)),
                AggOp::Mean | AggOp::MeanIf => sum::mean(&nums).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::Sd | AggOp::SdIf => sum::sample_sd(&nums).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::Sem | AggOp::SemIf => {
                    sum::SummaryMoments::from_slice(&nums).and_then(|m| m.sem()).map_or(FormulaValue::Missing, FormulaValue::from_f64)
                }
                AggOp::Var => sum::sample_variance(&nums).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::MinCol | AggOp::MinIf => nums.into_iter().reduce(f64::min).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::MaxCol | AggOp::MaxIf => nums.into_iter().reduce(f64::max).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::GeoMean => {
                    if nums.is_empty() || nums.iter().any(|&v| v <= 0.0) {
                        FormulaValue::Missing
                    } else {
                        let logs: Vec<f64> = nums.iter().map(|v| v.ln()).collect();
                        FormulaValue::from_f64((sum::sum(&logs) / (logs.len() as f64)).exp())
                    }
                }
                AggOp::Median => {
                    nums.sort_by(f64::total_cmp);
                    formula_percentile(&nums, 50.0, QuantileMethod::Type6)
                }
                AggOp::Iqr(method) => {
                    nums.sort_by(f64::total_cmp);
                    match (formula_percentile(&nums, 75.0, *method).as_finite_f64(), formula_percentile(&nums, 25.0, *method).as_finite_f64()) {
                        (Some(q3), Some(q1)) => FormulaValue::from_f64(q3 - q1),
                        _ => FormulaValue::Missing,
                    }
                }
                AggOp::Percentile { p_pct, method } => {
                    nums.sort_by(f64::total_cmp);
                    formula_percentile(&nums, *p_pct, *method)
                }
                AggOp::Count | AggOp::CountA | AggOp::CountIf { .. } | AggOp::CountAIf => FormulaValue::Missing,
            }
        }
    }
}

fn try_eval_aggregate_call(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    let n = ctx.row_count();
    let has_clauses = filter.is_some() || window.is_some();

    let (op, vals, conds): (AggOp, Option<SharedValues>, Option<SharedValues>) = match lower {
        "sum" => {
            if args.len() != 1 {
                if has_clauses {
                    return Err(TransformError::ArityMismatch { function: String::from("sum"), expected: String::from("1"), actual: args.len() });
                }
                return Ok(None);
            }
            (AggOp::Sum, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "mean" => {
            if args.len() != 1 {
                if has_clauses {
                    return Err(TransformError::ArityMismatch { function: String::from("mean"), expected: String::from("1"), actual: args.len() });
                }
                return Ok(None);
            }
            (AggOp::Mean, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "min" => {
            if args.len() != 1 {
                if has_clauses {
                    return Err(TransformError::ArityMismatch { function: String::from("min"), expected: String::from("1"), actual: args.len() });
                }
                return Ok(None);
            }
            (AggOp::MinCol, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "max" => {
            if args.len() != 1 {
                if has_clauses {
                    return Err(TransformError::ArityMismatch { function: String::from("max"), expected: String::from("1"), actual: args.len() });
                }
                return Ok(None);
            }
            (AggOp::MaxCol, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "count" => {
            check_arity(lower, args, 1)?;
            (AggOp::Count, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "counta" => {
            check_arity(lower, args, 1)?;
            (AggOp::CountA, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "sd" | "stdev" => {
            check_arity(lower, args, 1)?;
            (AggOp::Sd, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "sem" | "stderr" => {
            check_arity(lower, args, 1)?;
            (AggOp::Sem, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "var" => {
            check_arity("var", args, 1)?;
            (AggOp::Var, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "median" => {
            check_arity("median", args, 1)?;
            (AggOp::Median, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "iqr" => {
            if args.is_empty() || args.len() > 2 {
                return Err(TransformError::ArityMismatch { function: String::from("iqr"), expected: String::from("1 or 2"), actual: args.len() });
            }
            let vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
            let method = if let Some(arg1) = args.get(1) { eval_quantile_method_arg(arg1, ctx, rt)? } else { QuantileMethod::Type6 };
            (AggOp::Iqr(method), Some(vals), None)
        }
        "min_col" | "col_min" => {
            check_arity(lower, args, 1)?;
            (AggOp::MinCol, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "max_col" | "col_max" => {
            check_arity(lower, args, 1)?;
            (AggOp::MaxCol, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "geo_mean" => {
            check_arity("geo_mean", args, 1)?;
            (AggOp::GeoMean, Some(eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?), None)
        }
        "percentile" | "quantile" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2 or 3"), actual: args.len() });
            }
            let vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
            let p_val = eval_scalar_const_arg(&args[1], ctx, rt)?;
            let p_pct = if lower == "quantile" { p_val * 100.0 } else { p_val };
            let method = if let Some(arg2) = args.get(2) { eval_quantile_method_arg(arg2, ctx, rt)? } else { QuantileMethod::Type6 };
            (AggOp::Percentile { p_pct, method }, Some(vals), None)
        }
        "countif" => {
            if args.len() == 1 {
                let cond_vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
                (AggOp::CountIf { has_value_expr: false }, None, Some(cond_vals))
            } else if args.len() == 2 {
                if let Expr::Text(lit) = &args[1]
                    && !is_condition_ast(&args[0])
                {
                    let val_col = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
                    let cond_vals: Vec<FormulaValue> = val_col
                        .iter()
                        .map(|v| match v {
                            FormulaValue::Text(s) => FormulaValue::Number(if eq_text_case_insensitive(s, lit) { 1.0 } else { 0.0 }),
                            _ => FormulaValue::Number(0.0),
                        })
                        .collect();
                    (AggOp::CountIf { has_value_expr: false }, None, Some(Rc::new(cond_vals)))
                } else {
                    let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
                    (AggOp::CountIf { has_value_expr: true }, Some(val_col), Some(cond_vals))
                }
            } else {
                return Err(TransformError::ArityMismatch {
                    function: String::from("countif"),
                    expected: String::from("1 or 2"),
                    actual: args.len(),
                });
            }
        }
        "countaif" => {
            check_arity("countaif", args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::CountAIf, Some(val_col), Some(cond_vals))
        }
        "sumif" => {
            check_arity("sumif", args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::SumIf, Some(val_col), Some(cond_vals))
        }
        "meanif" => {
            check_arity("meanif", args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::MeanIf, Some(val_col), Some(cond_vals))
        }
        "minif" => {
            check_arity("minif", args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::MinIf, Some(val_col), Some(cond_vals))
        }
        "maxif" => {
            check_arity("maxif", args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::MaxIf, Some(val_col), Some(cond_vals))
        }
        "stdevif" | "sdif" => {
            check_arity(lower, args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::SdIf, Some(val_col), Some(cond_vals))
        }
        "stderrif" | "semif" => {
            check_arity(lower, args, 2)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(&args[0], &args[1], ctx, rt)?;
            (AggOp::SemIf, Some(val_col), Some(cond_vals))
        }
        _ => return Ok(None),
    };

    let vals_slice = vals.as_deref().map_or(&[][..], Vec::as_slice);
    let conds_slice = conds.as_deref().map(Vec::as_slice);
    rt.charge_ops(n)?;
    let where_mask = eval_where_mask(filter, n, ctx, rt)?;
    let Some(wspec) = window else {
        let all_rows: Vec<usize> = (0..n).collect();
        let val = compute_agg_over_rows(&op, &all_rows, where_mask.as_deref(), vals_slice, conds_slice);
        return Ok(Some(broadcast_formula_value(val, n, false, rt)?));
    };

    let resolved_frame = wspec.frame.as_ref().map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    // Under explicit `ROWS` framing, `WHERE`/`FILTER` excludes non-matching rows before sorting and
    // framing so excluded rows evaluate to `Missing` rather than participating in positional offsets.
    // Without `ROWS`, `WHERE` remains non-destructive and broadcasts the filtered partition aggregate.
    let partition_mask = if resolved_frame.is_some() { where_mask.as_deref() } else { None };
    let prep = prepare_partitions_and_order(&wspec.partition_by, &wspec.order_by, partition_mask, n, ctx, rt)?;

    let mut out = vec![FormulaValue::Missing; n];
    for part in &prep.partitions {
        rt.check_cancelled()?;
        let Some(frame) = resolved_frame else {
            // `ORDER BY` without an explicit `ROWS` clause evaluates over the full partition.
            let agg_val = compute_agg_over_rows(&op, part, where_mask.as_deref(), vals_slice, conds_slice);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val.clone();
                }
            }
            continue;
        };
        eval_framed_agg_partition(&op, part, frame, where_mask.as_deref(), vals_slice, conds_slice, &mut out, rt)?;
    }
    Ok(Some(out))
}

/// Amortized `O(1)`-per-step two-stack sliding-window aggregator for any associative semigroup.
///
/// Maintains monotonic window ranges `[lo, hi_excl)` without subtraction, avoiding catastrophic
/// cancellation and `Inf - Inf` overflow while bounding total work to `<= 3 * m` combines (`O(m)`).
struct SwagWindow<T: Copy, F: Fn(T, T) -> T> {
    front: Vec<(T, T)>,
    back: Vec<(T, T)>,
    combine: F,
}

impl<T: Copy, F: Fn(T, T) -> T> SwagWindow<T, F> {
    fn new(combine: F) -> Self {
        Self { front: Vec::new(), back: Vec::new(), combine }
    }

    fn clear(&mut self) {
        self.front.clear();
        self.back.clear();
    }

    fn push(&mut self, val: T) {
        let agg = match self.back.last() {
            Some(&(_, prev)) => (self.combine)(prev, val),
            None => val,
        };
        self.back.push((val, agg));
    }

    fn pop(&mut self) {
        if self.front.is_empty() {
            while let Some((v, _)) = self.back.pop() {
                let agg = match self.front.last() {
                    Some(&(_, prev)) => (self.combine)(v, prev),
                    None => v,
                };
                self.front.push((v, agg));
            }
        }
        let _ = self.front.pop();
    }

    fn query(&self) -> Option<T> {
        match (self.front.last(), self.back.last()) {
            (Some(&(_, f)), Some(&(_, b))) => Some((self.combine)(f, b)),
            (Some(&(_, f)), None) => Some(f),
            (None, Some(&(_, b))) => Some(b),
            (None, None) => None,
        }
    }

    fn advance_to<G: Fn(usize) -> T>(&mut self, cur_lo: &mut usize, cur_hi: &mut usize, lo: usize, hi_excl: usize, elem: G) {
        if *cur_hi <= lo {
            self.clear();
            *cur_lo = lo;
            *cur_hi = lo;
        }
        while *cur_hi < hi_excl {
            self.push(elem(*cur_hi));
            *cur_hi += 1;
        }
        while *cur_lo < lo {
            self.pop();
            *cur_lo += 1;
        }
    }
}

/// Associative parallel summary moments (Chan, Golub, & LeVeque 1979) with Neumaier sum
/// and exact power-of-two `M2` rescaling so neither `mean([1e308, 1e308])` nor `sd([-1e160, 1e160])` overflows.
#[derive(Clone, Copy)]
struct MomentsAgg {
    count: usize,
    sum: sum::NeumaierSum,
    mean: f64,
    scale: f64,
    m2_scaled: f64,
}

impl MomentsAgg {
    const fn empty() -> Self {
        Self { count: 0, sum: sum::NeumaierSum::new(), mean: 0.0, scale: 0.0, m2_scaled: 0.0 }
    }

    fn single(x: f64) -> Self {
        let mut s = sum::NeumaierSum::new();
        s.add(x);
        Self { count: 1, sum: s, mean: x, scale: 0.0, m2_scaled: 0.0 }
    }

    fn combine(a: Self, b: Self) -> Self {
        if a.count == 0 {
            return b;
        }
        if b.count == 0 {
            return a;
        }
        let count = a.count + b.count;
        let mut s = a.sum;
        s.add(b.sum.total());
        #[allow(clippy::cast_precision_loss)]
        let na = a.count as f64;
        #[allow(clippy::cast_precision_loss)]
        let nb = b.count as f64;
        #[allow(clippy::cast_precision_loss)]
        let n_f = count as f64;
        let total = s.total();
        let mean = if total.is_finite() { total / n_f } else { (na / n_f) * a.mean + (nb / n_f) * b.mean };

        let raw_delta = b.mean - a.mean;
        let ref_mag = a.scale.max(b.scale).max(if raw_delta.is_finite() { raw_delta.abs() } else { a.mean.abs().max(b.mean.abs()) });
        if ref_mag == 0.0 {
            return Self { count, sum: s, mean, scale: 0.0, m2_scaled: 0.0 };
        }
        let new_scale = if ref_mag > 1e130 || ref_mag < 1e-140 {
            #[allow(clippy::cast_possible_truncation)]
            let shift = (ref_mag.log2().floor() as i32).clamp_or_lo(-1000, 1000);
            2.0_f64.powi(shift)
        } else {
            a.scale.max(b.scale).max(1.0)
        };
        let fa = a.scale / new_scale;
        let fb = b.scale / new_scale;
        let delta_s = if raw_delta.is_finite() { raw_delta / new_scale } else { (b.mean / new_scale) - (a.mean / new_scale) };
        let weight = na * (nb / n_f);
        let m2_scaled = a.m2_scaled * (fa * fa) + b.m2_scaled * (fb * fb) + delta_s * delta_s * weight;
        Self { count, sum: s, mean, scale: new_scale, m2_scaled }
    }

    fn sum_val(self, empty_as_zero: bool) -> FormulaValue {
        if self.count == 0 {
            return if empty_as_zero { FormulaValue::Number(0.0) } else { FormulaValue::Missing };
        }
        FormulaValue::from_f64(self.sum.total())
    }

    fn mean_val(self) -> FormulaValue {
        if self.count == 0 { FormulaValue::Missing } else { FormulaValue::from_f64(self.mean) }
    }

    fn sd_val(self) -> FormulaValue {
        if self.count < 2 {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let denom = (self.count - 1) as f64;
        FormulaValue::from_f64(self.scale * (self.m2_scaled / denom).max(0.0).sqrt())
    }

    fn sem_val(self) -> FormulaValue {
        if self.count < 2 {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let denom = ((self.count - 1) as f64) * (self.count as f64);
        FormulaValue::from_f64(self.scale * (self.m2_scaled / denom).max(0.0).sqrt())
    }

    fn var_val(self) -> FormulaValue {
        if self.count < 2 {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let denom = (self.count - 1) as f64;
        let v = (self.m2_scaled / denom).max(0.0);
        FormulaValue::from_f64((v * self.scale) * self.scale)
    }
}

#[derive(Clone, Copy)]
struct GeoMeanAgg {
    count: usize,
    has_non_pos: bool,
    log_sum: sum::NeumaierSum,
}

impl GeoMeanAgg {
    const fn empty() -> Self {
        Self { count: 0, has_non_pos: false, log_sum: sum::NeumaierSum::new() }
    }

    fn single(x: f64) -> Self {
        if x <= 0.0 {
            Self { count: 1, has_non_pos: true, log_sum: sum::NeumaierSum::new() }
        } else {
            let mut s = sum::NeumaierSum::new();
            s.add(x.ln());
            Self { count: 1, has_non_pos: false, log_sum: s }
        }
    }

    fn combine(a: Self, b: Self) -> Self {
        let mut s = a.log_sum;
        s.add(b.log_sum.total());
        Self { count: a.count + b.count, has_non_pos: a.has_non_pos || b.has_non_pos, log_sum: s }
    }

    fn finish(self) -> FormulaValue {
        if self.count == 0 || self.has_non_pos {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let mean_ln = self.log_sum.total() / (self.count as f64);
        FormulaValue::from_f64(mean_ln.exp())
    }
}

/// Coordinate-compressed Fenwick tree supporting `O(log m)` multiset insert/remove and Type-7
/// quantile queries (`Median`, `Iqr`, `Percentile`) over sliding/cumulative window frames.
struct OrderStatWindow {
    unique: Vec<f64>,
    bit: Vec<usize>,
    count: usize,
    highest_pow2: usize,
}

impl OrderStatWindow {
    fn from_values(active: &[Option<f64>]) -> (Self, Vec<Option<usize>>) {
        let mut unique: Vec<f64> = active.iter().copied().flatten().collect();
        unique.sort_by(f64::total_cmp);
        unique.dedup();
        let ranks: Vec<Option<usize>> = active.iter().map(|opt| opt.map(|x| unique.partition_point(|&v| v < x))).collect();
        let len = unique.len();
        let highest_pow2 = if len == 0 { 0 } else { 1_usize << (usize::BITS - 1 - len.leading_zeros()) };
        let bit = vec![0_usize; len + 1];
        (Self { unique, bit, count: 0, highest_pow2 }, ranks)
    }

    fn insert(&mut self, rank: usize) {
        self.count += 1;
        let mut i = rank + 1;
        while i < self.bit.len() {
            self.bit[i] += 1;
            i += i.isolate_lowest_one();
        }
    }

    fn remove(&mut self, rank: usize) {
        self.count = self.count.saturating_sub(1);
        let mut i = rank + 1;
        while i < self.bit.len() {
            self.bit[i] = self.bit[i].saturating_sub(1);
            i += i.isolate_lowest_one();
        }
    }

    fn kth(&self, k: usize) -> Option<f64> {
        if k >= self.count || self.unique.is_empty() {
            return None;
        }
        let mut idx = 0_usize;
        let mut rem = k;
        let mut step = self.highest_pow2;
        while step > 0 {
            let next = idx + step;
            if next < self.bit.len() && self.bit[next] <= rem {
                rem -= self.bit[next];
                idx = next;
            }
            step >>= 1;
        }
        self.unique.get(idx).copied()
    }

    fn percentile(&self, p_percent: f64, method: QuantileMethod) -> FormulaValue {
        if self.count == 0 || !p_percent.is_finite() || !(0.0..=100.0).contains(&p_percent) {
            return FormulaValue::Missing;
        }
        if self.count == 1 {
            return self.kth(0).map_or(FormulaValue::Missing, FormulaValue::from_f64);
        }
        let pc = (p_percent / 100.0).clamp_or_lo(0.0, 1.0);
        #[allow(clippy::cast_precision_loss)]
        let idx = match method {
            QuantileMethod::Type6 => (pc * ((self.count + 1) as f64) - 1.0).clamp_or_lo(0.0, (self.count - 1) as f64),
            QuantileMethod::Type7 => pc * ((self.count - 1) as f64),
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let lo = (idx.floor() as usize).min(self.count - 1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let hi = (idx.ceil() as usize).min(self.count - 1);
        let Some(lo_v) = self.kth(lo) else {
            return FormulaValue::Missing;
        };
        if lo == hi {
            return FormulaValue::from_f64(lo_v);
        }
        let Some(hi_v) = self.kth(hi) else {
            return FormulaValue::Missing;
        };
        #[allow(clippy::cast_precision_loss)]
        let frac = idx - (lo as f64);
        let diff = hi_v - lo_v;
        let out = if diff.is_finite() { lo_v + frac * diff } else { (1.0 - frac) * lo_v + frac * hi_v };
        FormulaValue::from_f64(out)
    }
}

fn active_numeric_for_agg(
    op: &AggOp,
    part: &[usize],
    where_mask: Option<&[bool]>,
    vals: &[FormulaValue],
    conds: Option<&[FormulaValue]>,
) -> Vec<Option<f64>> {
    let is_cond = matches!(op, AggOp::SumIf | AggOp::MeanIf | AggOp::MinIf | AggOp::MaxIf | AggOp::SdIf | AggOp::SemIf);
    part.iter()
        .map(|&r| {
            if where_mask.is_some_and(|m| !m.get(r).copied().unwrap_or(false)) {
                return None;
            }
            if is_cond && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) != Some(true) {
                return None;
            }
            vals.get(r).and_then(FormulaValue::as_finite_f64)
        })
        .collect()
}

fn active_count_flags(op: &AggOp, part: &[usize], where_mask: Option<&[bool]>, vals: &[FormulaValue], conds: Option<&[FormulaValue]>) -> Vec<usize> {
    part.iter()
        .map(|&r| {
            if where_mask.is_some_and(|m| !m.get(r).copied().unwrap_or(false)) {
                return 0;
            }
            let keep = match op {
                AggOp::Count => vals.get(r).and_then(FormulaValue::as_finite_f64).is_some(),
                AggOp::CountA => vals.get(r).is_some_and(is_non_empty_value),
                AggOp::CountIf { has_value_expr } => {
                    conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true)
                        && (!has_value_expr || vals.get(r).and_then(FormulaValue::as_finite_f64).is_some())
                }
                AggOp::CountAIf => {
                    conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true) && vals.get(r).is_some_and(is_non_empty_value)
                }
                _ => false,
            };
            usize::from(keep)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn eval_framed_agg_partition(
    op: &AggOp,
    part: &[usize],
    resolved_frame: ResolvedFrame,
    where_mask: Option<&[bool]>,
    vals: &[FormulaValue],
    conds: Option<&[FormulaValue]>,
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let m = part.len();
    if m == 0 {
        return Ok(());
    }
    match op {
        AggOp::Count | AggOp::CountA | AggOp::CountIf { .. } | AggOp::CountAIf => {
            let flags = active_count_flags(op, part, where_mask, vals, conds);
            let mut prefix = Vec::with_capacity(m + 1);
            prefix.push(0_usize);
            let mut acc = 0_usize;
            for f in flags {
                acc += f;
                prefix.push(acc);
            }
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) =>
                    {
                        #[allow(clippy::cast_precision_loss)]
                        FormulaValue::Number((prefix[hi + 1] - prefix[lo]) as f64)
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::MinCol | AggOp::MinIf | AggOp::MaxCol | AggOp::MaxIf => {
            let is_min = matches!(op, AggOp::MinCol | AggOp::MinIf);
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let mut swag = SwagWindow::new(|a: Option<f64>, b: Option<f64>| match (a, b) {
                (Some(x), Some(y)) => Some(if is_min { x.min(y) } else { x.max(y) }),
                (Some(x), None) | (None, Some(x)) => Some(x),
                (None, None) => None,
            });
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| active[i]);
                        swag.query().flatten().map_or(FormulaValue::Missing, FormulaValue::from_f64)
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::GeoMean => {
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let mut swag = SwagWindow::new(GeoMeanAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| active[i].map_or(GeoMeanAgg::empty(), GeoMeanAgg::single));
                        swag.query().map_or(FormulaValue::Missing, GeoMeanAgg::finish)
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::Median | AggOp::Iqr(_) | AggOp::Percentile { .. } => {
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let (mut tree, ranks) = OrderStatWindow::from_values(&active);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        let hi_excl = hi + 1;
                        if cur_hi <= lo {
                            for rk in ranks[cur_lo..cur_hi].iter().flatten() {
                                tree.remove(*rk);
                            }
                            cur_lo = lo;
                            cur_hi = lo;
                        }
                        while cur_hi < hi_excl {
                            if let Some(rk) = ranks[cur_hi] {
                                tree.insert(rk);
                            }
                            cur_hi += 1;
                        }
                        while cur_lo < lo {
                            if let Some(rk) = ranks[cur_lo] {
                                tree.remove(rk);
                            }
                            cur_lo += 1;
                        }
                        match op {
                            AggOp::Median => tree.percentile(50.0, QuantileMethod::Type6),
                            AggOp::Percentile { p_pct, method } => tree.percentile(*p_pct, *method),
                            AggOp::Iqr(method) => {
                                match (tree.percentile(75.0, *method).as_finite_f64(), tree.percentile(25.0, *method).as_finite_f64()) {
                                    (Some(q3), Some(q1)) => FormulaValue::from_f64(q3 - q1),
                                    _ => FormulaValue::Missing,
                                }
                            }
                            _ => FormulaValue::Missing,
                        }
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::Sum | AggOp::SumIf | AggOp::Mean | AggOp::MeanIf | AggOp::Sd | AggOp::SdIf | AggOp::Sem | AggOp::SemIf | AggOp::Var => {
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let mut swag = SwagWindow::new(MomentsAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| active[i].map_or(MomentsAgg::empty(), MomentsAgg::single));
                        let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
                        match op {
                            AggOp::Sum | AggOp::SumIf => agg.sum_val(true),
                            AggOp::Mean | AggOp::MeanIf => agg.mean_val(),
                            AggOp::Sd | AggOp::SdIf => agg.sd_val(),
                            AggOp::Sem | AggOp::SemIf => agg.sem_val(),
                            AggOp::Var => agg.var_val(),
                            _ => FormulaValue::Missing,
                        }
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
    }
    Ok(())
}

struct ScalarOnlyContext<'a> {
    inner: &'a dyn FormulaContext,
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

fn ensure_scalar_only_expr(expr: &Expr, ctx: &dyn FormulaContext) -> Result<(), TransformError> {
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

fn eval_scalar_const_arg(expr: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<f64, TransformError> {
    ensure_scalar_only_expr(expr, ctx)?;
    let scalar_ctx = ScalarOnlyContext { inner: ctx };
    let vals = eval_column_expr_shared_with_runtime(expr, &scalar_ctx, rt)?;
    vals.first()
        .and_then(FormulaValue::as_finite_f64)
        .ok_or_else(|| TransformError::EvalError { message: String::from("expected finite numeric parameter") })
}

fn eval_nonneg_int_arg(expr: &Expr, ctx: &dyn FormulaContext, fn_name: &str, rt: &mut EvalRuntime<'_>) -> Result<usize, TransformError> {
    let v = eval_scalar_const_arg(expr, ctx, rt)?;
    if v < 0.0 || v.fract() != 0.0 || v > (usize::MAX as f64) {
        return Err(TransformError::InvalidSpec { message: format!("`{fn_name}` requires a non-negative integer argument, got {v}") });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(v as usize)
}

fn var_ref_name(v: &VarRef) -> Option<&str> {
    match v {
        VarRef::Ident(s) | VarRef::Bracketed(s) | VarRef::ColumnByName(s) => Some(s.trim()),
        _ => None,
    }
}

fn expr_matches_primary_order(expr: &Expr, order_by: &[OrderByExpr]) -> Option<SortDirection> {
    let ord = order_by.first()?;
    if &ord.expr == expr {
        return Some(ord.direction);
    }
    if let (Expr::Var(va), Expr::Var(vb)) = (expr, &ord.expr)
        && let (Some(na), Some(nb)) = (var_ref_name(va), var_ref_name(vb))
        && na.eq_ignore_ascii_case(nb)
    {
        return Some(ord.direction);
    }
    None
}

struct PreparedPartitions {
    partitions: Vec<Vec<usize>>,
    order_cols: Vec<OrderKeyColumn>,
}

fn prepare_partitions_and_order(
    partition_by: &[Expr],
    order_by: &[OrderByExpr],
    partition_mask: Option<&[bool]>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<PreparedPartitions, TransformError> {
    let mut key_budget = WindowKeyBudget::default();
    let mut partitions = build_partitions(partition_by, partition_mask, n, ctx, rt, &mut key_budget)?;
    let order_cols = eval_order_columns(order_by, ctx, rt, &mut key_budget)?;
    drop(key_budget);
    sort_partitions(&mut partitions, &order_cols, rt)?;
    Ok(PreparedPartitions { partitions, order_cols })
}

fn prepare_filtered_partitions(
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<PreparedPartitions, TransformError> {
    let where_mask = eval_where_mask(filter, n, ctx, rt)?;
    let partition_by = window.map_or(&[][..], |w| w.partition_by.as_slice());
    let order_by = window.map_or(&[][..], |w| w.order_by.as_slice());
    prepare_partitions_and_order(partition_by, order_by, where_mask.as_deref(), n, ctx, rt)
}

fn try_eval_window_call(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    match lower {
        "row_number" => eval_window_row_number(args, filter, window, ctx, rt).map(Some),
        "rank" | "dense_rank" => eval_window_rank(lower, args, filter, window, ctx, rt).map(Some),
        "center" | "standardize" | "zscore" => eval_window_standardize(lower, args, filter, window, ctx, rt).map(Some),
        "cumsum" | "cumprod" | "cummean" => eval_window_cumulative(lower, args, filter, window, ctx, rt).map(Some),
        "lag" | "lead" => eval_window_shift(lower, args, filter, window, ctx, rt).map(Some),
        "diff" => eval_window_diff(args, filter, window, ctx, rt).map(Some),
        "rolling_mean" | "moving_avg" | "rolling_sum" => eval_window_rolling(lower, args, filter, window, ctx, rt).map(Some),
        _ => Ok(None),
    }
}

fn eval_window_row_number(
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    check_arity("row_number", args, 0)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    for part in &prep.partitions {
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            if let Some(slot) = out.get_mut(r) {
                #[allow(clippy::cast_precision_loss)]
                {
                    *slot = FormulaValue::Number((pos + 1) as f64);
                }
            }
        }
    }
    Ok(out)
}

/// Evaluate `rank(...)` and `dense_rank(...)` in both statistical 1-argument and SQL 0-argument modes:
///
/// - **1-argument `rank(expr)` / `dense_rank(expr)`**: ranks all non-missing values (both numeric
///   and text) within each partition, honoring the primary `ORDER BY` key direction when `order_by.first()`
///   matches `expr` (even when secondary tie-breaker keys follow). `rank(expr)` assigns statistical
///   average midranks (`1.5, 1.5, 3`) and `dense_rank(expr)` assigns consecutive dense ranks (`1, 1, 2`);
///   `Missing` inputs propagate as `FormulaValue::Missing`.
/// - **0-argument `rank() OVER (ORDER BY ...)` / `dense_rank() OVER (ORDER BY ...)`**: evaluates
///   standard SQL competition ranking (`1, 1, 3`) / dense ranking (`1, 1, 2`) across the full
///   `ORDER BY` tuple, honoring explicit `NULLS FIRST` / `NULLS LAST` ordering on every key.
fn eval_window_rank(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let dense = lower == "dense_rank";
    if args.len() > 1 {
        return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("0 or 1"), actual: args.len() });
    }
    let order_by_slice = window.map_or(&[][..], |w| w.order_by.as_slice());
    if args.is_empty() && order_by_slice.is_empty() {
        return Err(TransformError::InvalidSpec { message: format!("`{lower}()` with 0 arguments requires an `OVER (... ORDER BY ...)` clause") });
    }
    let vals = if let Some(arg0) = args.first() { Some(eval_column_expr_shared_with_runtime(arg0, ctx, rt)?) } else { None };
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let mut prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    if let (Some(val_rc), Some(arg0)) = (vals, args.first()) {
        let dir =
            if expr_matches_primary_order(arg0, order_by_slice) == Some(SortDirection::Desc) { SortDirection::Desc } else { SortDirection::Asc };
        for part in &mut prep.partitions {
            let mut write = 0_usize;
            for read in 0..part.len() {
                rt.check_cancelled_periodic(read)?;
                let r = part[read];
                if val_rc.get(r).is_some_and(FormulaValue::is_valid) {
                    part[write] = r;
                    write += 1;
                }
            }
            part.truncate(write);
        }
        let rank_key = [OrderKeyColumn { values: val_rc, direction: dir, nulls: NullsOrder::Last }];
        sort_partitions(&mut prep.partitions, &rank_key, rt)?;
        for part in &prep.partitions {
            rt.check_cancelled()?;
            eval_order_rank_into(part, &rank_key, dense, true, &mut out, rt)?;
        }
    } else {
        for part in &prep.partitions {
            rt.check_cancelled()?;
            eval_order_rank_into(part, &prep.order_cols, dense, false, &mut out, rt)?;
        }
    }
    Ok(out)
}

fn eval_window_standardize(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    check_arity(lower, args, 1)?;
    let standardize = lower != "center";
    let vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let resolved_frame = window.and_then(|w| w.frame.as_ref()).map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    let mut out = vec![FormulaValue::Missing; n];

    for part in &prep.partitions {
        rt.check_cancelled()?;
        if let Some(frame) = resolved_frame {
            let mut swag = SwagWindow::new(MomentsAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
                    continue;
                };
                swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                    part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
                });
                let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) else {
                    continue;
                };
                let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
                if let Some(slot) = out.get_mut(r) {
                    *slot = compute_center_or_z_from_agg(x, agg, standardize);
                }
            }
        } else {
            let mut nums = Vec::with_capacity(part.len());
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                if let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) {
                    nums.push(x);
                }
            }
            let Ok(moments) = sum::SummaryMoments::from_slice(&nums) else {
                continue;
            };
            let sd = if standardize {
                let Ok(s) = moments.sample_sd() else {
                    continue;
                };
                if s == 0.0 || !s.is_finite() {
                    continue;
                }
                Some(s)
            } else {
                None
            };
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                if let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64)
                    && let Some(slot) = out.get_mut(r)
                {
                    *slot = match sd {
                        Some(s) => FormulaValue::from_f64((x - moments.mean) / s),
                        None => FormulaValue::from_f64(x - moments.mean),
                    };
                }
            }
        }
    }
    Ok(out)
}

fn eval_window_cumulative(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    check_arity(lower, args, 1)?;
    let vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let resolved_frame = window.and_then(|w| w.frame.as_ref()).map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    let mut out = vec![FormulaValue::Missing; n];

    for part in &prep.partitions {
        rt.check_cancelled()?;
        if let Some(frame) = resolved_frame {
            eval_framed_cumulative_partition(lower, part, frame, &vals, &mut out, rt)?;
        } else {
            eval_cum_partition(lower, part, &vals, &mut out, rt)?;
        }
    }
    Ok(out)
}

fn eval_framed_cumulative_partition(
    lower: &str,
    part: &[usize],
    frame: ResolvedFrame,
    vals: &[FormulaValue],
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    if lower == "cumprod" {
        let mut swag = SwagWindow::new(|a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(x), Some(y)) => Some(x * y),
            (Some(x), None) | (None, Some(x)) => Some(x),
            (None, None) => None,
        });
        let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
                continue;
            };
            swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64)
            });
            if let Some(prod) = swag.query().flatten()
                && let Some(slot) = out.get_mut(r)
            {
                *slot = FormulaValue::from_f64(prod);
            }
        }
        return Ok(());
    }

    let as_mean = lower == "cummean";
    let mut swag = SwagWindow::new(MomentsAgg::combine);
    let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
    for (pos, &r) in part.iter().enumerate() {
        rt.check_cancelled_periodic(pos)?;
        let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
            continue;
        };
        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
            part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
        });
        let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
        if agg.count > 0
            && let Some(slot) = out.get_mut(r)
        {
            *slot = if as_mean { agg.mean_val() } else { agg.sum_val(false) };
        }
    }
    Ok(())
}

fn eval_shift_or_diff_k(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    fn_name: &str,
    max_args: usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<usize, TransformError> {
    if args.is_empty() || args.len() > max_args {
        let expected = if max_args == 3 { "1, 2, or 3" } else { "1 or 2" };
        return Err(TransformError::ArityMismatch { function: fn_name.to_owned(), expected: expected.to_owned(), actual: args.len() });
    }
    if let Some(arg1) = args.get(1) { eval_nonneg_int_arg(arg1, ctx, fn_name, rt) } else { Ok(1) }
}

fn eval_window_shift(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let k = eval_shift_or_diff_k(args, ctx, lower, 3, rt)?;
    let mut vals = eval_expr_slot_with_runtime(&args[0], ctx, rt)?;
    let mut default_vals = args.get(2).map(|arg2| eval_expr_slot_with_runtime(arg2, ctx, rt)).transpose()?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    let is_lag = lower == "lag";
    let mut text_bytes = 0_usize;
    for part in &prep.partitions {
        let m = part.len();
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            let src_pos = if is_lag { pos.checked_sub(k) } else { pos.checked_add(k).filter(|&idx| idx < m) };
            let val = match src_pos.and_then(|sp| part.get(sp)).copied() {
                Some(sr) => take_or_clone_slot_value(&mut vals, sr, lower, n, &mut text_bytes, rt)?,
                None => match default_vals.as_mut() {
                    Some(dv) => take_or_clone_slot_value(dv, r, lower, n, &mut text_bytes, rt)?,
                    None => FormulaValue::Missing,
                },
            };
            if let Some(slot) = out.get_mut(r) {
                *slot = val;
            }
        }
    }
    rt.charge_text_bytes(text_bytes)?;
    Ok(out)
}

fn eval_window_diff(
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let k = eval_shift_or_diff_k(args, ctx, "diff", 2, rt)?;
    let vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    for part in &prep.partitions {
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            let Some(prev_r) = pos.checked_sub(k).and_then(|pp| part.get(pp)).copied() else {
                continue;
            };
            if let (Some(cur), Some(prev)) =
                (vals.get(r).and_then(FormulaValue::as_finite_f64), vals.get(prev_r).and_then(FormulaValue::as_finite_f64))
                && let Some(slot) = out.get_mut(r)
            {
                *slot = FormulaValue::from_f64(cur - prev);
            }
        }
    }
    Ok(out)
}

fn eval_window_rolling(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let resolved_frame = window.and_then(|w| w.frame.as_ref()).map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    let as_mean = lower != "rolling_sum";
    let w = if args.len() == 2 {
        let width = eval_nonneg_int_arg(&args[1], ctx, lower, rt)?;
        if width == 0 {
            return Err(TransformError::InvalidSpec { message: format!("`{lower}` window width must be >= 1") });
        }
        Some(width)
    } else if args.len() == 1 && resolved_frame.is_some() {
        None
    } else {
        return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2"), actual: args.len() });
    };
    let vals = eval_column_expr_shared_with_runtime(&args[0], ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];

    for part in &prep.partitions {
        rt.check_cancelled()?;
        if let Some(frame) = resolved_frame {
            let mut swag = SwagWindow::new(MomentsAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
                    continue;
                };
                swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                    part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
                });
                let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
                if agg.count > 0
                    && let Some(slot) = out.get_mut(r)
                {
                    *slot = if as_mean { agg.mean_val() } else { agg.sum_val(false) };
                }
            }
        } else if let Some(width) = w {
            eval_rolling_partition(part, &vals, width, as_mean, &mut out, rt)?;
        }
    }
    Ok(out)
}

fn compute_center_or_z_from_agg(x: f64, agg: MomentsAgg, standardize: bool) -> FormulaValue {
    if agg.count == 0 || !agg.mean.is_finite() {
        return FormulaValue::Missing;
    }
    if !standardize {
        return FormulaValue::from_f64(x - agg.mean);
    }
    let Some(sd) = agg.sd_val().as_finite_f64() else {
        return FormulaValue::Missing;
    };
    if sd == 0.0 { FormulaValue::Missing } else { FormulaValue::from_f64((x - agg.mean) / sd) }
}

fn eval_cum_partition(
    lower: &str,
    part: &[usize],
    vals: &[FormulaValue],
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let mut acc = sum::NeumaierSum::new();
    let mut mean_est = 0.0_f64;
    let mut prod = 1.0_f64;
    let mut count = 0_usize;
    for (pos, &r) in part.iter().enumerate() {
        rt.check_cancelled_periodic(pos)?;
        let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) else {
            continue;
        };
        let res = match lower {
            "cumsum" => {
                acc.add(x);
                FormulaValue::from_f64(acc.total())
            }
            "cumprod" => {
                prod *= x;
                FormulaValue::from_f64(prod)
            }
            _ => {
                acc.add(x);
                count += 1;
                #[allow(clippy::cast_precision_loss)]
                let c = count as f64;
                mean_est += (x / c) - (mean_est / c);
                let total = acc.total();
                FormulaValue::from_f64(if total.is_finite() { total / c } else { mean_est })
            }
        };
        if let Some(slot) = out.get_mut(r) {
            *slot = res;
        }
    }
    Ok(())
}

fn eval_order_rank_into(
    part: &[usize],
    order_cols: &[OrderKeyColumn],
    dense: bool,
    midrank: bool,
    out: &mut [FormulaValue],
    rt: &mut EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let m = part.len();
    let mut pos = 0;
    let mut dense_level = 1_usize;
    let mut pending_ops = 0_usize;
    while pos < m {
        rt.check_cancelled_periodic(pos)?;
        let mut end = pos + 1;
        while end < m && cmp_row_order_metered(part[pos], part[end], order_cols, &mut pending_ops, rt)? == Ordering::Equal {
            end += 1;
        }
        #[allow(clippy::cast_precision_loss)]
        let rank_val = if dense {
            dense_level as f64
        } else if midrank {
            ((pos + 1 + end) as f64) * 0.5
        } else {
            (pos + 1) as f64
        };
        for (offset, &r) in part[pos..end].iter().enumerate() {
            rt.check_cancelled_periodic(pos + offset)?;
            if let Some(slot) = out.get_mut(r) {
                *slot = FormulaValue::Number(rank_val);
            }
        }
        pos = end;
        dense_level += 1;
    }
    if pending_ops > 0 {
        rt.charge_ops(pending_ops)?;
    }
    Ok(())
}

fn eval_rolling_partition(
    part: &[usize],
    vals: &[FormulaValue],
    window: usize,
    as_mean: bool,
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let mut swag = SwagWindow::new(MomentsAgg::combine);
    let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
    for (pos, &r) in part.iter().enumerate() {
        rt.check_cancelled_periodic(pos)?;
        if pos + 1 < window {
            continue;
        }
        let start = pos + 1 - window;
        swag.advance_to(&mut cur_lo, &mut cur_hi, start, pos + 1, |idx| {
            part.get(idx).and_then(|&row| vals.get(row)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
        });
        let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
        if agg.count > 0
            && let Some(slot) = out.get_mut(r)
        {
            *slot = if as_mean { agg.mean_val() } else { agg.sum_val(false) };
        }
    }
    Ok(())
}

fn is_iterative_special_fn(lower: &str) -> bool {
    matches!(
        lower,
        "ibeta"
            | "igamma"
            | "igammac"
            | "besselj"
            | "bessely"
            | "besseli"
            | "besselk"
            | "hypgeometricm"
            | "hyp1f1"
            | "hypgeometricu"
            | "confluent_u"
            | "hypgeometricf"
            | "hyp2f1"
    )
}

fn eval_scalar_call(lower: &str, args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    validate_scalar_call_arity(lower, args.len())?;
    match lower {
        "min" | "max" => return eval_streaming_minmax(args, ctx, lower == "min", rt),
        "sum" | "mean" => return eval_streaming_sum_or_mean(args, ctx, lower == "mean", rt),
        "and" | "or" => return eval_streaming_logic(args, ctx, lower == "and", rt),
        _ => {}
    }

    let n = ctx.row_count();
    let evaled: Vec<Rc<Vec<FormulaValue>>> = args.iter().map(|a| eval_column_expr_shared_with_runtime(a, ctx, rt)).collect::<Result<_, _>>()?;
    if is_iterative_special_fn(lower) {
        let mut out = Vec::with_capacity(n);
        for row in 0..n {
            rt.check_cancelled()?;
            let remaining = rt.remaining_ops();
            if remaining == 0 {
                return Err(TransformError::FormulaWorkLimitExceeded { ops: rt.budget.ops_used().saturating_add(1), limit: rt.budget.max_row_ops });
            }
            let (val_res, work, exceeded) = special::with_math_work_budget(remaining, || eval_scalar_row(lower, &evaled, row));
            let charged = if exceeded { remaining.saturating_add(1) } else { work.max(1) };
            rt.charge_ops(charged)?;
            out.push(val_res?);
        }
        return Ok(out);
    }
    rt.charge_ops(n)?;
    let mut out = Vec::with_capacity(n);
    for row in 0..n {
        rt.check_cancelled_periodic(row)?;
        let val = eval_scalar_row(lower, &evaled, row)?;
        out.push(val);
    }
    Ok(out)
}

fn eval_streaming_minmax(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    is_min: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let mut acc: Vec<Option<f64>> = vec![None; n];
    for arg in args {
        let col = eval_column_expr_shared_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        for (r, (slot, val)) in acc.iter_mut().zip(col.iter()).enumerate() {
            rt.check_cancelled_periodic(r)?;
            if let Some(v) = val.as_finite_f64() {
                *slot = Some(match *slot {
                    None => v,
                    Some(cur) if is_min => cur.min(v),
                    Some(cur) => cur.max(v),
                });
            }
        }
    }
    Ok(acc.into_iter().map(|opt| opt.map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect())
}

#[derive(Clone, Copy)]
struct StreamingMean {
    sum: sum::NeumaierSum,
    mean_est: f64,
    count: usize,
}

impl StreamingMean {
    const fn new() -> Self {
        Self { sum: sum::NeumaierSum::new(), mean_est: 0.0, count: 0 }
    }

    fn add(&mut self, v: f64) {
        self.count += 1;
        self.sum.add(v);
        #[allow(clippy::cast_precision_loss)]
        let c = self.count as f64;
        self.mean_est += (v / c) - (self.mean_est / c);
    }

    fn finish(self, is_mean: bool) -> FormulaValue {
        if self.count == 0 {
            return FormulaValue::Missing;
        }
        let total = self.sum.total();
        if !is_mean {
            return FormulaValue::from_f64(total);
        }
        #[allow(clippy::cast_precision_loss)]
        let c = self.count as f64;
        FormulaValue::from_f64(if total.is_finite() { total / c } else { self.mean_est })
    }
}

fn eval_streaming_sum_or_mean(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    is_mean: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let mut accs = vec![StreamingMean::new(); n];
    for arg in args {
        let col = eval_column_expr_shared_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        for (r, (acc, val)) in accs.iter_mut().zip(col.iter()).enumerate() {
            rt.check_cancelled_periodic(r)?;
            if let Some(v) = val.as_finite_f64() {
                acc.add(v);
            }
        }
    }
    Ok(accs.into_iter().map(|acc| acc.finish(is_mean)).collect())
}

fn eval_streaming_logic(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    is_and: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    // 0 = neutral (true for AND, false for OR), 1 = saw Missing, 2 = absorbing (false for AND, true for OR)
    let n = ctx.row_count();
    let mut states = vec![0_u8; n];
    for arg in args {
        let col = eval_column_expr_shared_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        for (r, (state, val)) in states.iter_mut().zip(col.iter()).enumerate() {
            rt.check_cancelled_periodic(r)?;
            if *state == 2 {
                continue;
            }
            match val.as_bool() {
                Some(false) if is_and => *state = 2,
                Some(true) if !is_and => *state = 2,
                Some(_) => {}
                None => *state = 1,
            }
        }
    }
    Ok(states
        .into_iter()
        .map(|s| match s {
            1 => FormulaValue::Missing,
            2 => FormulaValue::Number(if is_and { 0.0 } else { 1.0 }),
            _ => FormulaValue::Number(if is_and { 1.0 } else { 0.0 }),
        })
        .collect())
}

fn validate_scalar_call_arity(lower: &str, argc: usize) -> Result<(), TransformError> {
    match lower {
        "abs" | "sqrt" | "cbrt" | "sqr" | "ln" | "log10" | "log2" | "exp" | "exp10" | "sin" | "cos" | "tan" | "asin" | "arcsin" | "acos"
        | "arccos" | "atan" | "arctan" | "sinh" | "cosh" | "tanh" | "asinh" | "arcsinh" | "acosh" | "arccosh" | "atanh" | "arctanh" | "rad"
        | "deg" | "perc" | "fact" | "floor" | "ceil" | "trunc" | "int" | "sign" | "sgn" | "erf" | "erfc" | "gamma" | "lgamma" | "gammaln"
        | "lngamma" | "psi" | "digamma" | "logit" | "probit" | "norm_ppf" | "norm_inv" | "qnorm" | "inv_norm" | "arcsin_sqrt" | "not" => {
            if argc != 1 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1"), actual: argc });
            }
        }
        "log" | "round" => {
            if argc != 1 && argc != 2 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1 or 2"), actual: argc });
            }
        }
        "pow" | "mod" | "atan2" | "arctan2" | "igamma" | "igammac" | "beta" | "besselj" | "bessely" | "besseli" | "besselk" => {
            if argc != 2 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2"), actual: argc });
            }
        }
        "clamp" | "ibeta" | "hypgeometricm" | "hyp1f1" | "hypgeometricu" | "confluent_u" => {
            if argc != 3 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("3"), actual: argc });
            }
        }
        "hypgeometricf" | "hyp2f1" => {
            if argc != 4 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("4"), actual: argc });
            }
        }
        "min" | "max" | "sum" | "mean" | "and" | "or" => {
            if argc == 0 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("at least 1"), actual: argc });
            }
        }
        _ => return Err(TransformError::UnknownFunction { name: lower.to_owned() }),
    }
    Ok(())
}

fn eval_scalar_row(lower: &str, cols: &[Rc<Vec<FormulaValue>>], row: usize) -> Result<FormulaValue, TransformError> {
    if lower == "not" {
        let b = cols.first().and_then(|c| c.get(row)).and_then(FormulaValue::as_bool);
        return Ok(b.map_or(FormulaValue::Missing, |flag| FormulaValue::Number(if flag { 0.0 } else { 1.0 })));
    }

    let Some(x) = cols.first().and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 1 {
        return Ok(FormulaValue::from_f64(eval_unary_math(lower, x)));
    }
    let Some(y) = cols.get(1).and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 2 {
        return Ok(FormulaValue::from_f64(eval_binary_math(lower, x, y)));
    }
    let Some(z) = cols.get(2).and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 3 {
        return Ok(FormulaValue::from_f64(eval_ternary_math(lower, x, y, z)));
    }
    let Some(w) = cols.get(3).and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 4 {
        return Ok(FormulaValue::from_f64(eval_quaternary_math(lower, x, y, z, w)));
    }
    Ok(FormulaValue::Missing)
}

fn as_exact_i32(x: f64) -> Option<i32> {
    if !x.is_finite() || x.fract() != 0.0 || x < f64::from(i32::MIN) || x > f64::from(i32::MAX) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(x as i32)
}

fn eval_factorial(x: f64) -> f64 {
    if !x.is_finite() || x < 0.0 || x.fract() != 0.0 || x > 170.0 {
        return f64::NAN;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = x as u32;
    let mut acc = 1.0_f64;
    for k in 2..=n {
        acc *= f64::from(k);
    }
    acc
}

/// Maximum absolute Bessel order `|n|` accepted by Formula Studio `BESSEL{J,Y,I,K}` functions
/// so per-row recurrence cost remains strictly bounded across multi-thousand-row tables.
const MAX_FORMULA_BESSEL_ORDER: u32 = 1_000;

fn as_exact_bessel_order(x: f64) -> Option<i32> {
    as_exact_i32(x).filter(|n| n.unsigned_abs() <= MAX_FORMULA_BESSEL_ORDER)
}

fn eval_binary_math(lower: &str, x: f64, y: f64) -> f64 {
    match lower {
        "pow" => x.powf(y),
        "mod" => {
            if y == 0.0 {
                f64::NAN
            } else {
                normalize_zero(x % y)
            }
        }
        "log" => {
            if x > 0.0 && y > 0.0 && y != 1.0 {
                x.ln() / y.ln()
            } else {
                f64::NAN
            }
        }
        "round" => eval_round_digits(x, y),
        "atan2" | "arctan2" => x.atan2(y),
        "igamma" => special::igamma(x, y).unwrap_or(f64::NAN),
        "igammac" => special::igammac(x, y).unwrap_or(f64::NAN),
        "beta" => special::beta(x, y).unwrap_or(f64::NAN),
        "besselj" => as_exact_bessel_order(x).and_then(|n| special::bessel_j(n, y).ok()).unwrap_or(f64::NAN),
        "bessely" => as_exact_bessel_order(x).and_then(|n| special::bessel_y(n, y).ok()).unwrap_or(f64::NAN),
        "besseli" => as_exact_bessel_order(x).and_then(|n| special::bessel_i(n, y).ok()).unwrap_or(f64::NAN),
        "besselk" => as_exact_bessel_order(x).and_then(|n| special::bessel_k(n, y).ok()).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn eval_ternary_math(lower: &str, x: f64, y: f64, z: f64) -> f64 {
    match lower {
        "clamp" => {
            if y.is_nan() || z.is_nan() || y > z {
                f64::NAN
            } else {
                x.clamp_or_lo(y, z)
            }
        }
        // Formula order is `ibeta(a, b, x)` = I_x(a, b); `curvebook_math::special::ibeta` takes `(x, a, b)`.
        "ibeta" => special::ibeta(z, x, y).unwrap_or(f64::NAN),
        "hypgeometricm" | "hyp1f1" => special::hyp1f1(x, y, z).unwrap_or(f64::NAN),
        "hypgeometricu" | "confluent_u" => special::confluent_u(x, y, z).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn eval_quaternary_math(lower: &str, a: f64, b: f64, c: f64, x: f64) -> f64 {
    match lower {
        "hypgeometricf" | "hyp2f1" => special::hyp2f1(a, b, c, x).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn eval_round_digits(x: f64, digits: f64) -> f64 {
    if !x.is_finite() || !digits.is_finite() {
        return f64::NAN;
    }
    let d = digits.trunc();
    if !(-308.0..=308.0).contains(&d) {
        return if d > 0.0 { x } else { 0.0 };
    }
    #[allow(clippy::cast_possible_truncation)]
    let d_i32 = d as i32;
    if d_i32 == 0 {
        return x.round();
    }
    if d_i32 > 0 {
        let factor = 10.0_f64.powi(d_i32);
        let scaled = x * factor;
        if scaled.is_finite() && factor.is_finite() { scaled.round() / factor } else { x }
    } else {
        let factor = 10.0_f64.powi(-d_i32);
        if factor.is_finite() { (x / factor).round() * factor } else { 0.0 }
    }
}

fn eval_unary_math(lower: &str, x: f64) -> f64 {
    match lower {
        "abs" => x.abs(),
        "sqrt" => x.sqrt(),
        "cbrt" => x.cbrt(),
        "sqr" => x * x,
        "ln" => x.ln(),
        "log" | "log10" => x.log10(),
        "log2" => x.log2(),
        "exp" => x.exp(),
        "exp10" => 10.0_f64.powf(x),
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "asin" | "arcsin" => x.asin(),
        "acos" | "arccos" => x.acos(),
        "atan" | "arctan" => x.atan(),
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "asinh" | "arcsinh" => x.asinh(),
        "acosh" | "arccosh" => {
            if x >= 1.0 {
                x.acosh()
            } else {
                f64::NAN
            }
        }
        "atanh" | "arctanh" => {
            if x > -1.0 && x < 1.0 {
                x.atanh()
            } else {
                f64::NAN
            }
        }
        "rad" => x.to_radians(),
        "deg" => x.to_degrees(),
        "perc" => x / 100.0,
        "fact" => eval_factorial(x),
        "floor" => x.floor(),
        "ceil" => x.ceil(),
        "round" => x.round(),
        "trunc" | "int" => normalize_zero(x.trunc()),
        "sign" | "sgn" => {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        "erf" => special::erf(x),
        "erfc" => special::erfc(x),
        "gamma" => special::gamma(x).unwrap_or(f64::NAN),
        "lgamma" | "gammaln" | "lngamma" => special::ln_gamma(x).unwrap_or(f64::NAN),
        "psi" | "digamma" => special::digamma(x).unwrap_or(f64::NAN),
        "logit" => {
            if x > 0.0 && x < 1.0 {
                x.ln() - (-x).ln_1p()
            } else {
                f64::NAN
            }
        }
        "probit" => {
            if x > 0.0 && x < 1.0 {
                dist::norm_ppf(x).map_or(f64::NAN, |z| 5.0 + z)
            } else {
                f64::NAN
            }
        }
        "norm_ppf" | "norm_inv" | "qnorm" | "inv_norm" => {
            if x > 0.0 && x < 1.0 {
                dist::norm_ppf(x).unwrap_or(f64::NAN)
            } else {
                f64::NAN
            }
        }
        "arcsin_sqrt" => {
            if (0.0..=1.0).contains(&x) {
                x.sqrt().asin()
            } else {
                f64::NAN
            }
        }
        _ => f64::NAN,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use curvebook_doc::{Cell, DataSheet};

    use super::{
        FormulaContext, FormulaValue, ScalarEnv, TableEvalContext, eval_column_expr, eval_column_expr_with_limit, eval_scalar_expr,
        evaluate_formula_for_sheet,
    };
    use crate::error::TransformError;
    use crate::formula::parser::parse_formula;
    use crate::test_helpers as th;

    fn eval_s(expr: &str, s: &DataSheet) -> Vec<FormulaValue> {
        evaluate_formula_for_sheet(expr, s, None).unwrap()
    }

    fn eval_sc(expr: &str) -> Result<FormulaValue, TransformError> {
        eval_scalar_expr(&parse_formula(expr).unwrap(), &ScalarEnv::default())
    }

    #[test]
    fn ternary_clamp_returns_nan_for_inverted_or_nan_bounds_without_panicking() {
        use super::eval_ternary_math;
        assert_eq!(eval_ternary_math("clamp", 15.0, 0.0, 10.0), 10.0);
        assert_eq!(eval_ternary_math("clamp", -2.0, 0.0, 10.0), 0.0);
        assert!(eval_ternary_math("clamp", f64::NAN, 0.0, 10.0).is_nan());
        // `f64::clamp` panicked on each of these; the formula surface reports `NaN` instead.
        assert!(eval_ternary_math("clamp", 5.0, 10.0, 0.0).is_nan());
        assert!(eval_ternary_math("clamp", 5.0, f64::NAN, 10.0).is_nan());
        assert!(eval_ternary_math("clamp", 5.0, 0.0, f64::NAN).is_nan());
        assert!(eval_ternary_math("clamp", 5.0, f64::NAN, f64::NAN).is_nan());
    }

    #[test]
    fn aud_04_07_two_arg_log_rejects_invalid_base_and_nonpositive_input() {
        for bad in ["log(100, 0)", "log(100, 1)", "log(100, -2)", "log(0, 10)", "log(-5, 10)"] {
            assert_eq!(eval_sc(bad).unwrap(), FormulaValue::Missing, "{bad}");
        }
        for (expr, exp) in [("log(100, 10)", 2.0), ("log(8, 2)", 3.0)] {
            th::assert_close(eval_sc(expr).unwrap().as_finite_f64().unwrap(), exp, 1e-12);
        }
    }

    #[test]
    fn aud_04_20_arity_before_eval_streaming_variadics_text_budget_and_fast_windows() {
        assert!(matches!(eval_sc("bogus(NoSuchCol, 1, 2)"), Err(TransformError::UnknownFunction { .. })));
        assert!(matches!(eval_sc("sqrt(NoSuchCol, 2)"), Err(TransformError::ArityMismatch { .. })));

        let s = th::mv_sheet("eval-test", &[("A", None, vec![Cell::number(1e308), Cell::empty()]), ("B", None, th::nums(&[1e308, 5.0]))]);
        let mv = eval_s("mean(A, B)", &s);
        assert!((mv[0].as_finite_f64().unwrap() - 1e308).abs() <= 1e295 && mv[1] == FormulaValue::Number(5.0));

        struct VirtualRowsContext(usize);
        impl FormulaContext for VirtualRowsContext {
            fn row_count(&self) -> usize {
                self.0
            }
            fn resolve_column_index(&self, _: &str) -> Option<usize> {
                None
            }
            fn column_count(&self) -> usize {
                0
            }
            fn column_values(&self, _: usize) -> Option<Vec<FormulaValue>> {
                None
            }
            fn resolve_info_constant(&self, _: &str) -> Option<FormulaValue> {
                None
            }
        }
        let ast = parse_formula(&format!("\"{}\"", "x".repeat(4_000))).unwrap();
        assert!(matches!(eval_column_expr(&ast, &VirtualRowsContext(50_000)), Err(TransformError::InvalidSpec { .. })));

        let n = 20_000_usize;
        let big = th::mv_sheet("eval-big", &[("X", None, (1..=n).map(|i| Cell::number(i as f64)).collect())]);
        for (expr, exp, tol) in [
            ("sum(X) OVER (ORDER BY X ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", ((n * (n + 1)) as f64) * 0.5, 1e-3),
            ("median(X) OVER (ORDER BY X ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", ((n + 1) as f64) * 0.5, 1e-12),
            ("rolling_mean(X, 500)", (n as f64) - 249.5, 1e-9),
        ] {
            th::assert_close(eval_s(expr, &big)[n - 1].as_finite_f64().unwrap(), exp, tol);
        }
    }

    #[test]
    fn aud_04_27_rank_multikey_desc_text_keys_and_deep_expr_equality() {
        let cols = [
            ("Grp", None, th::texts(&["G1", "G1", "G1", "G1"])),
            ("Score", None, vec![Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::empty()]),
            ("Id", None, th::nums(&[1.0, 2.0, 3.0, 4.0])),
            ("Label", None, th::texts(&["B", "A", "A", "C"])),
        ];
        let s = th::mv_sheet("eval-rank", &cols);
        let fv = FormulaValue::Number;
        for (expr, exp) in [
            ("rank(Score) OVER (PARTITION BY Grp ORDER BY Score DESC, Id ASC)", vec![fv(3.0), fv(2.0), fv(1.0), FormulaValue::Missing]),
            ("rank(Label)", vec![fv(3.0), fv(1.5), fv(1.5), fv(4.0)]),
            ("dense_rank(Label) OVER (ORDER BY Label DESC, Id ASC)", vec![fv(2.0), fv(3.0), fv(3.0), fv(1.0)]),
        ] {
            assert_eq!(eval_s(expr, &s), exp, "{expr}");
        }
        let deep = vec!["1"; 4_000].join("+");
        let formula = format!("rank({deep}) OVER (ORDER BY {deep} DESC)");
        let res = std::thread::Builder::new().stack_size(1024 * 1024).spawn(move || eval_s(&formula, &s)).unwrap().join().unwrap();
        assert_eq!(res.len(), 4);
    }

    #[test]
    fn aud_04_28_explicit_rows_frames_and_rolling_aggregate_over_missing_current_row_and_large_mean() {
        let y = vec![Cell::number(10.0), Cell::number(20.0), Cell::empty(), Cell::number(40.0)];
        let big = vec![Cell::number(1e308), Cell::number(1e308), Cell::empty(), Cell::number(1e308)];
        let s = th::mv_sheet("eval-rows", &[("Y", None, y), ("Big", None, big)]);
        for (expr, exp) in [
            ("rolling_mean(Y) OVER (ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING)", 30.0),
            ("cumsum(Y) OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", 30.0),
            ("cummean(Y) OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", 15.0),
            ("rolling_mean(Y, 3)", 15.0),
        ] {
            assert_eq!(eval_s(expr, &s)[2], FormulaValue::Number(exp), "{expr}");
        }
        for expr in ["rolling_mean(Big, 2)", "rolling_mean(Big) OVER (ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)"] {
            assert!((eval_s(expr, &s)[1].as_finite_f64().unwrap() - 1e308).abs() <= 1e295, "{expr}");
        }
    }

    #[test]
    fn aud_04_20_moments_agg_tiny_scale_sd_sem_and_zscore_do_not_underflow() {
        let s = th::mv_sheet("eval-tiny", &[("Tiny", None, th::nums(&[1e-200, 2e-200])), ("Const", None, th::nums(&[5.0, 5.0]))]);
        let frame = "OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING)";
        for (fn_name, exp) in [("sd", std::f64::consts::FRAC_1_SQRT_2 * 1e-200), ("sem", 0.5e-200)] {
            let v = eval_s(&format!("{fn_name}(Tiny) {frame}"), &s)[0].as_finite_f64().unwrap();
            assert!((v - exp).abs() <= 1e-214, "{fn_name}: expected {exp:e}, got {v:e}");
        }
        let z = eval_s(&format!("zscore(Tiny) {frame}"), &s);
        th::assert_close(z[0].as_finite_f64().unwrap(), -std::f64::consts::FRAC_1_SQRT_2, 1e-12);
        th::assert_close(z[1].as_finite_f64().unwrap(), std::f64::consts::FRAC_1_SQRT_2, 1e-12);
        assert_eq!(eval_s(&format!("sd(Const) {frame}"), &s)[0], FormulaValue::Number(0.0));
    }

    #[test]
    fn formula_bessel_caps_extreme_orders_without_hanging() {
        let s = th::mv_sheet("eval-bessel-cap", &[("X", None, th::nums(&[15.0, 60.0]))]);
        for expr in [
            "bessely(1000000000, 1e10)",
            "bessely(-1000000000, 1e10)",
            "besselk(1000000000, 1e10)",
            "besselk(-1000000000, 1e10)",
            "besselj(1001, 100.0)",
            "besseli(1001, 10.0)",
            "bessely(1001, 100.0)",
            "besselk(1001, 100.0)",
        ] {
            assert_eq!(eval_s(expr, &s)[0], FormulaValue::Missing, "{expr} should be rejected by order cap");
        }
        // Valid orders within cap remain accurate.
        th::assert_close(eval_s("besselj(10, X)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_j(10, 15.0).unwrap(), 1e-14);
        th::assert_close(eval_s("bessely(10, X)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_y(10, 15.0).unwrap(), 1e-14);
        th::assert_close(eval_s("besseli(10, 5.0)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_i(10, 5.0).unwrap(), 1e-12);
        th::assert_close(eval_s("besselk(10, X)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_k(10, 15.0).unwrap(), 1e-14);
    }

    #[test]
    fn iterative_special_functions_enforce_metered_work_budget_and_boundary_accuracy() {
        let rows = 20_usize;
        let xs_beta: Vec<f64> = (0..rows).map(|i| 0.45 + 0.005 * (i as f64)).collect();
        let xs_gamma: Vec<f64> = (0..rows).map(|i| 480.0 + 2.0 * (i as f64)).collect();
        let xs_hyp1f1: Vec<f64> = (0..rows).map(|i| 25.0 + (i as f64)).collect();
        let xs_hyp2f1: Vec<f64> = (0..rows).map(|i| 0.70 + 0.01 * (i as f64)).collect();
        let xs_bessel: Vec<f64> = (0..rows).map(|i| 90.0 + (i as f64)).collect();

        type FormulaBudgetCase<'a> = (&'static str, &'a [f64], fn(f64) -> f64);
        let cases: &[FormulaBudgetCase<'_>] = &[
            ("ibeta(500, 500, X)", &xs_beta, |x| curvebook_math::special::ibeta(x, 500.0, 500.0).unwrap()),
            ("igamma(500, X)", &xs_gamma, |x| curvebook_math::special::igamma(500.0, x).unwrap()),
            ("igammac(500, X)", &xs_gamma, |x| curvebook_math::special::igammac(500.0, x).unwrap()),
            ("hyp1f1(10, 20, X)", &xs_hyp1f1, |x| curvebook_math::special::hyp1f1(10.0, 20.0, x).unwrap()),
            ("hyp2f1(5, 5, 10, X)", &xs_hyp2f1, |x| curvebook_math::special::hyp2f1(5.0, 5.0, 10.0, x).unwrap()),
            ("besselj(100, X)", &xs_bessel, |x| curvebook_math::special::bessel_j(100, x).unwrap()),
        ];

        for &(formula, xs, reference_fn) in cases {
            let sheet = th::mv_sheet("special-budget", &[("X", None, th::nums(xs))]);
            let ctx = TableEvalContext::new(&sheet, None);
            let expr = parse_formula(formula).unwrap();

            // Tight budget (200 ops = 10x row count): flat 1 op/row would pass, metered work must reject.
            let tight = eval_column_expr_with_limit(&expr, &ctx, 200, None);
            assert!(
                matches!(tight, Err(TransformError::FormulaWorkLimitExceeded { limit: 200, .. })),
                "{formula} must exceed tight 200-op budget, got {tight:?}"
            );

            // Measure exact special-function work across all 20 rows + ops for evaluating arguments
            // (each scalar argument broadcast and column load charges `rows` ops under FormulaEvalBudget).
            let arg_count = match &expr {
                super::Expr::Call { args, .. } => args.len(),
                _ => 1,
            };
            let mut exact_work = arg_count * rows;
            let mut expected = Vec::with_capacity(rows);
            for &x in xs {
                let (val, work, exceeded) = curvebook_math::special::with_math_work_budget(100_000, || reference_fn(x));
                assert!(!exceeded);
                exact_work += work.max(1);
                expected.push(val);
            }

            // One op below the exact metered total must still fail.
            let just_under = eval_column_expr_with_limit(&expr, &ctx, exact_work - 1, None);
            assert!(
                matches!(just_under, Err(TransformError::FormulaWorkLimitExceeded { .. })),
                "{formula} must fail at exact_work - 1 ({}), got {just_under:?}",
                exact_work - 1
            );

            // At the exact metered total, evaluation succeeds and matches the unbudgeted reference to 1e-12.
            let actual = eval_column_expr_with_limit(&expr, &ctx, exact_work, None).unwrap();
            assert_eq!(actual.len(), rows);
            for (row, (got, exp)) in actual.iter().zip(&expected).enumerate() {
                let got_v = got.as_finite_f64().unwrap();
                let scale = exp.abs().max(1.0);
                assert!((got_v - exp).abs() <= 1e-12 * scale, "{formula} row {row}: got {got_v} vs expected {exp}");
            }
        }
    }

    #[test]
    fn iterative_special_functions_poll_cancellation_on_every_row() {
        struct CancelOnColumnLoad<'a> {
            xs: Vec<FormulaValue>,
            ys: Vec<FormulaValue>,
            cancel_on_col: usize,
            cancelled: &'a AtomicBool,
        }

        impl FormulaContext for CancelOnColumnLoad<'_> {
            fn row_count(&self) -> usize {
                self.xs.len()
            }
            fn resolve_column_index(&self, name: &str) -> Option<usize> {
                match name.trim() {
                    "X" | "x" => Some(0),
                    "Y" | "y" => Some(1),
                    _ => None,
                }
            }
            fn column_count(&self) -> usize {
                2
            }
            fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
                if col_idx == self.cancel_on_col {
                    self.cancelled.store(true, Ordering::Relaxed);
                }
                match col_idx {
                    0 => Some(self.xs.clone()),
                    1 => Some(self.ys.clone()),
                    _ => None,
                }
            }
            fn resolve_info_constant(&self, _: &str) -> Option<FormulaValue> {
                None
            }
        }

        // Flip cancellation immediately after loading column X (well below FORMULA_CANCEL_CHECK_INTERVAL = 4096)
        // with a tight max_ops = 20 (3 args * 5 rows = 15 ops for arg evaluation, leaving 5 ops, which would
        // otherwise trip FormulaWorkLimitExceeded on row 0's ibeta call).
        // Because iterative special functions check cancellation on every row before running the kernel,
        // row 0 must abort with TransformError::Cancelled rather than executing ibeta.
        let cancelled = AtomicBool::new(false);
        let ctx = CancelOnColumnLoad {
            xs: vec![FormulaValue::Number(0.5); 5],
            ys: vec![FormulaValue::Number(0.5); 5],
            cancel_on_col: 0,
            cancelled: &cancelled,
        };
        let expr = parse_formula("ibeta(500, 500, X)").unwrap();
        let res = eval_column_expr_with_limit(&expr, &ctx, 20, Some(&cancelled));
        assert!(matches!(res, Err(TransformError::Cancelled)), "expected immediate row-level cancellation, got {res:?}");

        // Also verify mid-formula cancellation: first ibeta(500, 500, X) finishes all 4 rows,
        // loading Y flips the flag, and the second ibeta aborts immediately on row 0.
        let cancelled2 = AtomicBool::new(false);
        let ctx2 = CancelOnColumnLoad {
            xs: vec![FormulaValue::Number(0.5); 4],
            ys: vec![FormulaValue::Number(0.5); 4],
            cancel_on_col: 1,
            cancelled: &cancelled2,
        };
        let expr2 = parse_formula("ibeta(500, 500, X) + ibeta(500, 500, Y)").unwrap();
        let res2 = eval_column_expr_with_limit(&expr2, &ctx2, 50_000, Some(&cancelled2));
        assert!(matches!(res2, Err(TransformError::Cancelled)), "expected mid-formula cancellation, got {res2:?}");
    }

    #[test]
    fn unframed_center_standardize_zscore_are_linear_and_accurate() {
        let n = 100_000_usize;
        let x_cells: Vec<Cell> = (1..=n).map(|i| Cell::number(i as f64)).collect();
        let g_cells: Vec<Cell> = (0..n).map(|i| Cell::text(if i < n / 2 { "A" } else { "B" })).collect();
        let big = th::mv_sheet("eval-std-linear", &[("X", None, x_cells), ("G", None, g_cells)]);

        let mean = ((n + 1) as f64) * 0.5;
        let sd = (((n as f64) * ((n + 1) as f64)) / 12.0).sqrt();

        let centered = eval_s("center(X)", &big);
        let standardized = eval_s("standardize(X)", &big);
        let zscored = eval_s("zscore(X)", &big);

        for idx in [0, n / 2 - 1, n / 2, n - 1] {
            let x = (idx + 1) as f64;
            th::assert_close(centered[idx].as_finite_f64().unwrap(), x - mean, 1e-12);
            th::assert_close(standardized[idx].as_finite_f64().unwrap(), (x - mean) / sd, 1e-12);
            th::assert_close(zscored[idx].as_finite_f64().unwrap(), (x - mean) / sd, 1e-12);
        }

        // Partitioned unframed variant: two equal halves [1..=50_000] and [50_001..=100_000].
        let half = n / 2;
        let half_sd = (((half as f64) * ((half + 1) as f64)) / 12.0).sqrt();
        let mean_a = ((half + 1) as f64) * 0.5;
        let mean_b = (half as f64) + mean_a;
        let part_c = eval_s("center(X) OVER (PARTITION BY G)", &big);
        let part_z = eval_s("standardize(X) OVER (PARTITION BY G)", &big);
        th::assert_close(part_c[0].as_finite_f64().unwrap(), 1.0 - mean_a, 1e-12);
        th::assert_close(part_z[0].as_finite_f64().unwrap(), (1.0 - mean_a) / half_sd, 1e-12);
        th::assert_close(part_c[half].as_finite_f64().unwrap(), ((half + 1) as f64) - mean_b, 1e-12);
        th::assert_close(part_z[half].as_finite_f64().unwrap(), (((half + 1) as f64) - mean_b) / half_sd, 1e-12);

        // Edge cases: constant column, single-element partition, and missing values.
        let edge = th::mv_sheet(
            "eval-std-edge",
            &[
                ("Const", None, th::nums(&[5.0, 5.0, 5.0, 5.0])),
                ("Val", None, vec![Cell::number(10.0), Cell::number(20.0), Cell::empty(), Cell::number(42.0)]),
                ("Grp", None, th::texts(&["A", "A", "A", "Solo"])),
            ],
        );
        assert_eq!(eval_s("center(Const)", &edge), vec![FormulaValue::Number(0.0); 4]);
        assert_eq!(eval_s("standardize(Const)", &edge), vec![FormulaValue::Missing; 4]);
        assert_eq!(eval_s("zscore(Const)", &edge), vec![FormulaValue::Missing; 4]);

        let c_edge = eval_s("center(Val) OVER (PARTITION BY Grp)", &edge);
        th::assert_close(c_edge[0].as_finite_f64().unwrap(), -5.0, 1e-12);
        th::assert_close(c_edge[1].as_finite_f64().unwrap(), 5.0, 1e-12);
        assert_eq!(c_edge[2], FormulaValue::Missing);
        th::assert_close(c_edge[3].as_finite_f64().unwrap(), 0.0, 1e-12);

        let z_edge = eval_s("standardize(Val) OVER (PARTITION BY Grp)", &edge);
        let sd_a = 50.0_f64.sqrt();
        th::assert_close(z_edge[0].as_finite_f64().unwrap(), -5.0 / sd_a, 1e-12);
        th::assert_close(z_edge[1].as_finite_f64().unwrap(), 5.0 / sd_a, 1e-12);
        assert_eq!(z_edge[2], FormulaValue::Missing);
        assert_eq!(z_edge[3], FormulaValue::Missing);
    }

    #[test]
    fn unframed_standardize_and_center_cancel_promptly() {
        use std::sync::atomic::AtomicBool;

        use super::{TableEvalContext, eval_column_expr_cancellable};

        let n = 100_000_usize;
        let big = th::mv_sheet("eval-std-cancel", &[("X", None, (1..=n).map(|i| Cell::number(i as f64)).collect())]);
        let ctx = TableEvalContext::new(&big, None);
        let cancelled = AtomicBool::new(true);

        for expr in ["standardize(X)", "center(X)", "zscore(X)"] {
            let ast = parse_formula(expr).unwrap();
            let err = eval_column_expr_cancellable(&ast, &ctx, Some(&cancelled));
            assert!(matches!(err, Err(TransformError::Cancelled)), "{expr}: expected Cancelled, got {err:?}");
        }
    }
}

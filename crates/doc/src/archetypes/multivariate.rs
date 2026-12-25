//! Archetype 7: Multivariate tidy observation dataframe ([`MultipleVariablesTable`]).

use std::cmp::Ordering;

use super::common::{default_column_label, validate_display_decimals, validate_title_vec};
use crate::TableKind;
use crate::cell::{Cell, CellValue};
use crate::error::{DocError, validate_cell_grid, validate_data_sets, validate_rows, validate_title};

/// Hard ceiling on UTF-8 byte length of a [`VariableSource::Calculated`] formula expression (`64 KiB`).
pub const MAX_CALCULATED_FORMULA_BYTES: usize = 65_536;

// ============================================================================
// 7. Multiple Variables Table
// ============================================================================

/// Typed semantic role of a column in a [`MultipleVariablesTable`] (`docs/implementation/data-tables-and-transforms.md` §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum VariableRole {
    /// Quantitative real-valued variable eligible for regression predictors/outcomes, PCA, correlation, and continuous graph axes.
    #[default]
    Continuous,
    /// Nominal or ordinal factor encoded into design-matrix dummy contrasts (first ordered level = reference level) and categorical color/symbol channels.
    Categorical,
    /// Subject/case identifier text used for point callouts and audit tables without entering numerical models.
    Label,
    /// Read-only column dynamically evaluated from [`VariableSource::Calculated`] formula expressions.
    Calculated,
}

/// Origin of values in a [`VariableColumn`] (`docs/implementation/data-tables-and-transforms.md` §4).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum VariableSource {
    /// Directly entered or imported cell values.
    #[default]
    Entered,
    /// Formula stored normalized without a leading `=` character.
    Calculated {
        /// Normalized expression string evaluated across rows by `curvebook-transform::formula`.
        formula: String,
    },
}

/// Ordering rule for distinct levels of a `Categorical` variable (`docs/implementation/data-tables-and-transforms.md` §2.3).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum LevelOrderKind {
    /// Order of first appearance in the column.
    #[default]
    EntryOrder,
    /// Natural case-insensitive alphanumeric sort (`"Group 2" < "Group 10"`).
    Alphabetical,
    /// Count of non-excluded rows descending (ties broken by entry order).
    FrequencyDescending,
    /// Count of non-excluded rows ascending (ties broken by entry order).
    FrequencyAscending,
    /// Manual sequence; levels absent from the explicit list append deterministically in entry order.
    Explicit(Vec<String>),
}

/// Complete categorical level-ordering specification (`LevelOrderKind` + `reversed` modifier).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct LevelOrderSpec {
    /// Base sorting rule for distinct factor levels (the first resulting level serves as the GLM/regression reference level).
    pub order: LevelOrderKind,
    /// When `true`, reverses the level sequence produced by `order`.
    pub reversed: bool,
}

impl LevelOrderSpec {
    /// Rewrite explicit level-order tokens using `(from, to)` recode rules, deduplicating while
    /// preserving first-occurrence order when multiple old levels map to the same token.
    pub fn recode_levels(&mut self, mappings: &[(String, String)]) {
        if mappings.is_empty() {
            return;
        }
        let LevelOrderKind::Explicit(order_list) = &mut self.order else {
            return;
        };
        let mut map: std::collections::HashMap<&str, &str> = std::collections::HashMap::with_capacity(mappings.len());
        for (from, to) in mappings {
            if from != to {
                map.entry(from.trim()).or_insert(to.trim());
            }
        }
        if map.is_empty() {
            return;
        }
        let mut updated = Vec::with_capacity(order_list.len());
        let mut seen = std::collections::HashSet::with_capacity(order_list.len());
        for level in order_list.drain(..) {
            let target = if let Some(&mapped) = map.get(level.trim()) { mapped.to_owned() } else { level };
            let canonical = target.trim();
            if !canonical.is_empty() && seen.insert(canonical.to_owned()) {
                updated.push(if target.len() == canonical.len() { target } else { canonical.to_owned() });
            }
        }
        *order_list = updated;
    }
}

/// Frequency summary for a single categorical level in a [`VariableColumn`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CategoricalLevelSummary {
    /// Canonical trimmed level token.
    pub level: String,
    /// Number of active (`!excluded`) rows carrying `level`.
    pub included_count: usize,
    /// Number of masked (`excluded == true`) rows carrying `level`.
    pub excluded_count: usize,
}

/// Single named variable column in a [`MultipleVariablesTable`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VariableColumn {
    /// Column variable name (`<= MAX_TITLE_BYTES` UTF-8 bytes; addressable by `[Title]` in calculated formulas).
    pub title: String,
    /// Semantic variable role (`Continuous`, `Categorical`, `Label`, or `Calculated`).
    pub role: VariableRole,
    /// `true` when `role` was auto-inferred from entered tokens (muted badge); `false` once
    /// explicitly confirmed by the user (accented badge).
    pub role_inferred: bool,
    /// Whether `cells` are user-entered or derived from a calculated-variable formula.
    pub source: VariableSource,
    /// Ordering specification for distinct categorical levels when `role == VariableRole::Categorical`.
    pub level_order: LevelOrderSpec,
    /// Optional fixed decimal places for grid display formatting (`0..=15`; `None` uses automatic formatting).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_decimals: Option<u8>,
    /// Per-subject cells (`len() == row_count()`).
    pub cells: crate::SharedVec<Cell>,
}

impl VariableColumn {
    /// Construct an empty `VariableColumn` with auto-inferred `Continuous` role.
    pub fn new(title: impl Into<String>, row_count: usize) -> Result<Self, DocError> {
        let title = title.into();
        validate_title(&title)?;
        validate_rows(row_count)?;
        Ok(Self {
            title,
            role: VariableRole::Continuous,
            role_inferred: true,
            source: VariableSource::Entered,
            level_order: LevelOrderSpec::default(),
            display_decimals: None,
            cells: crate::SharedVec::from_vec(vec![Cell::empty(); row_count]),
        })
    }

    /// Explicitly assign `role` and lock `role_inferred = false` (`table.setVariableRole`).
    pub fn lock_role(&mut self, role: VariableRole) {
        self.role = role;
        self.role_inferred = false;
    }

    /// Configure this column as an in-table Calculated Variable (`=formula`), stripping any leading `=`.
    pub fn set_calculated_formula(&mut self, raw_formula: &str) {
        let normalized = raw_formula.trim().strip_prefix('=').unwrap_or(raw_formula.trim()).trim().to_owned();
        self.role = VariableRole::Calculated;
        self.role_inferred = false;
        self.source = VariableSource::Calculated { formula: normalized };
    }

    /// Re-infer `Continuous` vs `Categorical` from non-empty cells iff `role_inferred` is `true`
    /// and the column is not `Calculated`.
    pub fn refresh_inferred_role(&mut self) {
        if !self.role_inferred || matches!(self.source, VariableSource::Calculated { .. }) {
            return;
        }
        let mut saw_any = false;
        let mut saw_text = false;
        for cell in &self.cells {
            if cell.is_empty() {
                continue;
            }
            saw_any = true;
            if matches!(cell.value, CellValue::Text(_)) {
                saw_text = true;
                break;
            }
        }
        if saw_any {
            self.role = if saw_text { VariableRole::Categorical } else { VariableRole::Continuous };
        }
    }

    /// Re-parse [`CellValue::Text`] cells that contain valid finite numbers (or inline `*`-excluded
    /// finite numbers such as `"45.6*"` / `"*12.5"`) into [`CellValue::Number`] while preserving
    /// existing `excluded` flags and leaving non-numeric text (`"Na"`, `"NA"`, `"*tag"`, free-form
    /// notes) untouched (`R36.8`). The separators are those of the locale the text was typed in.
    pub fn reparse_numeric_text_cells(&mut self, decimal_separator: char, thousands_separator: Option<char>) -> usize {
        let mut converted = 0usize;
        for cell in &mut self.cells {
            let CellValue::Text(raw) = &cell.value else {
                continue;
            };
            if let Some((num, starred)) = crate::cell::parse_numeric_text_cell(raw, decimal_separator, thousands_separator) {
                cell.value = CellValue::Number(num);
                cell.excluded |= starred;
                converted += 1;
            }
        }
        converted
    }

    /// Atomically recode categorical tokens across both included and excluded cells
    /// (`table.recodeLevels`; `docs/implementation/data-tables-and-transforms.md` §2.3), returning the number of
    /// rewritten cells.
    pub fn recode_levels(&mut self, mappings: &[(String, String)]) -> usize {
        if mappings.is_empty() {
            return 0;
        }
        let mut map: std::collections::HashMap<&str, &str> = std::collections::HashMap::with_capacity(mappings.len());
        for (from, to) in mappings {
            let from_trimmed = from.trim();
            let to_trimmed = to.trim();
            if from_trimmed != to_trimmed {
                map.entry(from_trimmed).or_insert(to_trimmed);
            }
        }
        self.level_order.recode_levels(mappings);
        if map.is_empty() {
            return 0;
        }
        let mut changed = 0;
        for cell in &mut self.cells {
            let replacement = cell.value.categorical_token().and_then(|cur| map.get(cur.as_ref()).copied());
            if let Some(to_trimmed) = replacement {
                cell.value = CellValue::Text(to_trimmed.to_owned());
                changed += 1;
            }
        }
        self.refresh_inferred_role();
        changed
    }

    /// Compute distinct categorical levels ordered by this column's [`LevelOrderSpec`].
    #[must_use]
    pub fn ordered_levels(&self) -> Vec<CategoricalLevelSummary> {
        self.ordered_levels_with(&self.level_order)
    }

    /// Compute distinct categorical levels ordered by an arbitrary [`LevelOrderSpec`] (allowing
    /// graphs to override display order without mutating the source table's contrast reference level).
    #[must_use]
    pub fn ordered_levels_with(&self, spec: &LevelOrderSpec) -> Vec<CategoricalLevelSummary> {
        let mut entries: Vec<(usize, CategoricalLevelSummary)> = Vec::new();
        let mut index_by_level: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for cell in &self.cells {
            let Some(tok) = cell.value.categorical_token() else {
                continue;
            };
            if let Some(&idx) = index_by_level.get(tok.as_ref())
                && let Some((_, existing)) = entries.get_mut(idx)
            {
                if cell.excluded {
                    existing.excluded_count += 1;
                } else {
                    existing.included_count += 1;
                }
            } else {
                let rank = entries.len();
                let owned = tok.into_owned();
                index_by_level.insert(owned.clone(), rank);
                entries.push((
                    rank,
                    CategoricalLevelSummary { level: owned, included_count: usize::from(!cell.excluded), excluded_count: usize::from(cell.excluded) },
                ));
            }
        }

        match &spec.order {
            LevelOrderKind::EntryOrder => {}
            LevelOrderKind::Alphabetical => {
                entries.sort_by(|(ra, a), (rb, b)| natural_case_insensitive_cmp(&a.level, &b.level).then_with(|| ra.cmp(rb)));
            }
            LevelOrderKind::FrequencyDescending => {
                entries.sort_by(|(ra, a), (rb, b)| b.included_count.cmp(&a.included_count).then_with(|| ra.cmp(rb)));
            }
            LevelOrderKind::FrequencyAscending => {
                entries.sort_by(|(ra, a), (rb, b)| a.included_count.cmp(&b.included_count).then_with(|| ra.cmp(rb)));
            }
            LevelOrderKind::Explicit(order_list) => {
                let mut rank_by_level: std::collections::HashMap<&str, usize> = std::collections::HashMap::with_capacity(order_list.len());
                for (pos, level) in order_list.iter().enumerate() {
                    rank_by_level.entry(level.trim()).or_insert(pos);
                }
                entries.sort_by(|(ra, a), (rb, b)| {
                    let pa = rank_by_level.get(a.level.as_str()).copied();
                    let pb = rank_by_level.get(b.level.as_str()).copied();
                    match (pa, pb) {
                        (Some(ia), Some(ib)) => ia.cmp(&ib),
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => ra.cmp(rb),
                    }
                });
            }
        }

        let mut out: Vec<CategoricalLevelSummary> = entries.into_iter().map(|(_, s)| s).collect();
        if spec.reversed {
            out.reverse();
        }
        out
    }
}

fn take_digit_prefix<'a>(rest: &mut &'a str) -> &'a str {
    let end = rest.bytes().take_while(u8::is_ascii_digit).count();
    let digits = rest.get(..end).unwrap_or("");
    *rest = rest.get(end..).unwrap_or("");
    digits
}

/// Natural Unicode case-insensitive alphanumeric comparison (`"Group 2" < "Group 10"`,
/// folding non-ASCII letters via `char::to_lowercase` with raw lexicographical tie-breaking).
#[must_use]
pub fn natural_case_insensitive_cmp(a: &str, b: &str) -> Ordering {
    let mut ra = a;
    let mut rb = b;
    loop {
        match (ra.chars().next(), rb.chars().next()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let na = take_digit_prefix(&mut ra);
                let nb = take_digit_prefix(&mut rb);
                let sa = na.trim_start_matches('0');
                let sb = nb.trim_start_matches('0');
                let ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                ra = ra.get(ca.len_utf8()..).unwrap_or("");
                rb = rb.get(cb.len_utf8()..).unwrap_or("");
                let ord = ca.to_lowercase().cmp(cb.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

validated_serde_struct! {
    /// Archetype 7: Tidy observational dataframe (`rows = observational units`, `columns = typed variables`).
    pub struct MultipleVariablesTable {
        /// Optional per-subject row stub labels (`empty` or `len() == row_count()`).
        pub row_titles: Vec<String>,
        /// Whether the `Row Titles` stub column is visibly expanded in the spreadsheet UI.
        pub row_titles_expanded: bool,
        /// Ordered typed variable columns.
        pub variables: Vec<VariableColumn>,
    }
    validate = |table| table.validate();
}

impl MultipleVariablesTable {
    /// Construct a `MultipleVariablesTable` with `variable_count` columns (`"Variable A"`, `"Variable B"`, ...) and `row_count` rows.
    pub fn new(variable_count: usize, row_count: usize) -> Result<Self, DocError> {
        validate_data_sets(variable_count)?;
        validate_rows(row_count)?;
        validate_cell_grid(row_count, variable_count, 1, 0)?;
        let mut variables = Vec::with_capacity(variable_count);
        for idx in 0..variable_count {
            variables.push(VariableColumn::new(format!("Variable {}", default_column_label(idx)), row_count)?);
        }
        Ok(Self { row_titles: vec![String::new(); row_count], row_titles_expanded: false, variables })
    }

    /// Number of observational rows in the table.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.variables.first().map_or(self.row_titles.len(), |v| v.cells.len())
    }

    /// Find variable index by exact or trimmed title.
    #[must_use]
    pub fn find_variable(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        self.variables.iter().position(|v| v.title.trim() == needle)
    }

    /// Validate rectangular row invariants across variables, row titles, and dimension caps.
    pub fn validate(&self) -> Result<(), DocError> {
        let row_count = self.row_count();
        validate_rows(row_count)?;
        validate_data_sets(self.variables.len())?;
        validate_cell_grid(row_count, self.variables.len(), 1, 0)?;
        validate_title_vec(TableKind::MultipleVariables, &self.row_titles, row_count, "row title count does not match table row count")?;
        for (col_idx, var) in self.variables.iter().enumerate() {
            validate_title(&var.title)?;
            if let VariableSource::Calculated { formula } = &var.source
                && formula.len() > MAX_CALCULATED_FORMULA_BYTES
            {
                return Err(DocError::TitleTooLong { byte_len: formula.len(), max: MAX_CALCULATED_FORMULA_BYTES });
            }
            if let LevelOrderKind::Explicit(levels) = &var.level_order.order {
                validate_rows(levels.len())?;
                for level in levels {
                    validate_title(level)?;
                }
            }
            validate_display_decimals(TableKind::MultipleVariables, col_idx, var.display_decimals)?;
            validate_rows(var.cells.len())?;
            if var.cells.len() != row_count {
                return Err(DocError::InvalidCellValue {
                    archetype: TableKind::MultipleVariables,
                    row: var.cells.len(),
                    col: col_idx,
                    reason: "variable row count does not match table row count",
                });
            }
        }
        Ok(())
    }
}

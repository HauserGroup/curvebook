//! Per-column data-quality profiling summaries across all eight [`TableArchetype`] variants
//! (`docs/design-philosophy.md` §1.1, `DP4`, `R36.8`).
//!
//! Pure, OS-free computation intended to be invoked strictly on document-revision cache misses
//! (never per UI frame; see `docs/pitfalls.md` #20).

use crate::archetypes::{TableArchetype, VariableRole, VariableSource, XColumnMode};
use crate::cell::{Cell, CellValue};
use crate::links::DataSheet;

/// Semantic column type/role surfaced by column profiling summaries (`R36.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColumnProfileKind {
    /// Quantitative numeric column (`Column`, `XY`, `Grouped`, `Nested`, `MultipleVariables::Continuous`).
    #[default]
    Numeric,
    /// Non-negative integer count column (`Contingency`).
    Count,
    /// Survival status code column (`Survival`).
    SurvivalCode,
    /// Non-negative slice proportion/value column (`PartsOfWhole`).
    SliceValue,
    /// Categorical factor column (`MultipleVariables::Categorical`).
    Categorical,
    /// Text / subject / gene identifier column (`MultipleVariables::Label`).
    Label,
    /// Formula-driven calculated column (`MultipleVariables::Calculated`).
    Calculated,
    /// Independent `X` or elapsed `Time` column (`XY`, `Survival`).
    IndependentX,
}

/// Visual severity tier for column header and inspector profiling cues (`DP3`, `R36.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ColumnProfileSeverity {
    /// Clean column: zero mixed types, zero anomalies, zero missing slots, and zero exclusions.
    #[default]
    Clean,
    /// Informational cue only (missing values and/or non-destructive exclusions).
    Info,
    /// Attention/warning cue (mixed types or non-finite / out-of-domain anomalous values).
    Warning,
}

/// Concise per-column data-quality profiling summary (`docs/design-philosophy.md` §1.1, `R36.8`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ColumnProfile {
    /// Semantic type/role of this column.
    pub kind: ColumnProfileKind,
    /// `true` when the role was auto-inferred (`MultipleVariables` only).
    pub role_inferred: bool,
    /// Total cell slots inspected across the sheet's populated row extent (`used_rows * subcols`).
    pub total_slots: usize,
    /// Total non-empty cells (including excluded non-empty cells).
    pub non_empty_count: usize,
    /// Count of active (`!excluded`) observations conforming to the column's semantic type.
    pub valid_count: usize,
    /// Count of missing (`Cell::is_empty()` and `!excluded`) slots within `0..used_rows`.
    pub missing_count: usize,
    /// Count of non-destructively excluded cells (`cell.excluded == true`).
    pub excluded_count: usize,
    /// Count of active cells with conflicting type (e.g., text entries inside a numeric column,
    /// numeric entries inside a `Label` column, or numeric values mixed into a text `Categorical` column).
    pub mixed_type_count: usize,
    /// Count of active anomalous values (non-finite `NaN`/`±Inf`, negative/fractional contingency
    /// counts, negative slice values, or unrecognized survival status codes).
    pub anomaly_count: usize,
    /// Count of active finite numeric cells.
    pub numeric_count: usize,
    /// Count of active non-empty text cells.
    pub text_count: usize,
}

impl ColumnProfile {
    /// Severity tier driving subtle header cues (clean columns render zero visual chrome).
    #[must_use]
    pub const fn severity(&self) -> ColumnProfileSeverity {
        if self.mixed_type_count > 0 || self.anomaly_count > 0 {
            ColumnProfileSeverity::Warning
        } else if self.missing_count > 0 || self.excluded_count > 0 {
            ColumnProfileSeverity::Info
        } else {
            ColumnProfileSeverity::Clean
        }
    }

    /// `true` iff this column has at least one notable cue (mixed types, anomalies, missingness, or exclusions).
    #[must_use]
    pub const fn has_notable_cue(&self) -> bool {
        !matches!(self.severity(), ColumnProfileSeverity::Clean)
    }
}

/// Complete revision-cacheable column profiling snapshot for one [`DataSheet`] (`R36.8`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetColumnProfiles {
    /// Populated row extent (`last_populated_row + 1`, or `0` when the entire sheet is empty).
    pub used_rows: usize,
    /// Profiles for independent `X` or elapsed `Time` subcolumns (`XY`, `Survival`; empty otherwise).
    pub x_columns: Vec<ColumnProfile>,
    /// Profiles for each primary data column (`len() == ds.archetype.column_count()`).
    pub data_columns: Vec<ColumnProfile>,
}

impl SheetColumnProfiles {
    /// Compute per-column profiling summaries for `ds` in a single pass over populated rows.
    #[must_use]
    pub fn compute(ds: &DataSheet) -> Self {
        profile_data_sheet(ds)
    }

    /// Borrow the profile for data column `col`, if in bounds.
    #[must_use]
    pub fn data_column(&self, col: usize) -> Option<&ColumnProfile> {
        self.data_columns.get(col)
    }

    /// Borrow the profile for X/time subcolumn `subcol`, if in bounds.
    #[must_use]
    pub fn x_column(&self, subcol: usize) -> Option<&ColumnProfile> {
        self.x_columns.get(subcol)
    }

    /// Count of columns (X + data) carrying any notable cue (`has_notable_cue()`).
    #[must_use]
    pub fn notable_column_count(&self) -> usize {
        self.x_columns.iter().chain(self.data_columns.iter()).filter(|p| p.has_notable_cue()).count()
    }
}

#[derive(Clone, Copy)]
enum CellDomainRule {
    Standard,
    NonNegativeInteger,
    NonNegativeReal,
    SurvivalCodes { event: i64, censored: i64 },
}

fn cell_is_populated(cell: &Cell) -> bool {
    cell.excluded || !cell.is_empty()
}

fn accumulate_cell(profile: &mut ColumnProfile, cell: &Cell, rule: CellDomainRule) {
    profile.total_slots = profile.total_slots.saturating_add(1);
    if cell.excluded {
        profile.excluded_count = profile.excluded_count.saturating_add(1);
        if !cell.is_empty() {
            profile.non_empty_count = profile.non_empty_count.saturating_add(1);
        }
        return;
    }
    if cell.is_empty() {
        profile.missing_count = profile.missing_count.saturating_add(1);
        return;
    }
    profile.non_empty_count = profile.non_empty_count.saturating_add(1);
    match &cell.value {
        CellValue::Empty => {}
        CellValue::Number(v) if !v.is_finite() => {
            profile.anomaly_count = profile.anomaly_count.saturating_add(1);
        }
        CellValue::Number(v) => {
            profile.numeric_count = profile.numeric_count.saturating_add(1);
            match profile.kind {
                ColumnProfileKind::Categorical => {
                    profile.valid_count = profile.valid_count.saturating_add(1);
                }
                ColumnProfileKind::Label => {
                    profile.mixed_type_count = profile.mixed_type_count.saturating_add(1);
                }
                ColumnProfileKind::Numeric
                | ColumnProfileKind::Count
                | ColumnProfileKind::SurvivalCode
                | ColumnProfileKind::SliceValue
                | ColumnProfileKind::Calculated
                | ColumnProfileKind::IndependentX => {
                    let domain_ok = match rule {
                        CellDomainRule::Standard => true,
                        CellDomainRule::NonNegativeInteger => *v >= 0.0 && v.fract() == 0.0,
                        CellDomainRule::NonNegativeReal => *v >= 0.0,
                        CellDomainRule::SurvivalCodes { event, censored } => {
                            #[allow(clippy::cast_precision_loss)]
                            let is_ev = (*v - (event as f64)).abs() <= 1e-9;
                            #[allow(clippy::cast_precision_loss)]
                            let is_cens = (*v - (censored as f64)).abs() <= 1e-9;
                            is_ev || is_cens
                        }
                    };
                    if domain_ok {
                        profile.valid_count = profile.valid_count.saturating_add(1);
                    } else {
                        profile.anomaly_count = profile.anomaly_count.saturating_add(1);
                    }
                }
            }
        }
        CellValue::Text(_) => {
            profile.text_count = profile.text_count.saturating_add(1);
            match profile.kind {
                ColumnProfileKind::Categorical | ColumnProfileKind::Label => {
                    profile.valid_count = profile.valid_count.saturating_add(1);
                }
                ColumnProfileKind::Numeric
                | ColumnProfileKind::Count
                | ColumnProfileKind::SurvivalCode
                | ColumnProfileKind::SliceValue
                | ColumnProfileKind::Calculated
                | ColumnProfileKind::IndependentX => {
                    profile.mixed_type_count = profile.mixed_type_count.saturating_add(1);
                }
            }
        }
    }
}

fn finalize_categorical_mixed(profile: &mut ColumnProfile) {
    if profile.kind == ColumnProfileKind::Categorical && profile.numeric_count > 0 && profile.text_count > 0 {
        profile.mixed_type_count = profile.numeric_count;
        profile.valid_count = profile.valid_count.saturating_sub(profile.numeric_count);
    }
}

fn used_rows_for_slice_above_by(rows: &[Vec<Cell>], current_max: usize, pred: impl Fn(&Cell) -> bool) -> usize {
    let Some(tail) = rows.get(current_max..) else {
        return current_max;
    };
    tail.iter().rposition(|row| row.iter().any(&pred)).map_or(current_max, |off| current_max + off + 1)
}

fn used_rows_for_slice_above(rows: &[Vec<Cell>], current_max: usize) -> usize {
    used_rows_for_slice_above_by(rows, current_max, cell_is_populated)
}

fn used_rows_for_flat_above(cells: &[Cell], current_max: usize) -> usize {
    let Some(tail) = cells.get(current_max..) else {
        return current_max;
    };
    tail.iter().rposition(cell_is_populated).map_or(current_max, |off| current_max + off + 1)
}

fn sheet_used_rows(arch: &TableArchetype) -> usize {
    let cap = arch.row_count();
    let mut max_rows = 0_usize;
    if let Some(cols) = arch.data_set_columns() {
        for col in cols {
            max_rows = used_rows_for_slice_above(&col.cells, max_rows);
            if max_rows >= cap {
                return cap;
            }
        }
    }
    match arch {
        TableArchetype::Xy(xy) => {
            if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
                max_rows = used_rows_for_slice_above_by(&xy.x_cells, max_rows, |cell| cell.excluded);
            } else {
                max_rows = used_rows_for_slice_above(&xy.x_cells, max_rows);
            }
        }
        TableArchetype::Survival(surv) => {
            max_rows = used_rows_for_flat_above(&surv.times, max_rows);
        }
        TableArchetype::MultipleVariables(mv) => {
            for var in &mv.variables {
                max_rows = used_rows_for_flat_above(&var.cells, max_rows);
                if max_rows >= cap {
                    return cap;
                }
            }
        }
        TableArchetype::Nested(nested) => {
            for grp in &nested.groups {
                max_rows = used_rows_for_slice_above(&grp.cells, max_rows);
                if max_rows >= cap {
                    return cap;
                }
            }
        }
        TableArchetype::Column(_) | TableArchetype::Grouped(_) | TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => {}
    }
    max_rows.min(cap)
}

/// Compute the populated row extent (`last_populated_row + 1`, or `0` when empty) for `ds`,
/// scanning backwards from the tail with early termination (`R36.8`).
#[must_use]
pub fn sheet_populated_row_count(ds: &DataSheet) -> usize {
    sheet_used_rows(&ds.archetype)
}

fn profile_dataset_column(cells: &[Vec<Cell>], used_rows: usize, kind: ColumnProfileKind, rule: CellDomainRule) -> ColumnProfile {
    let mut profile = ColumnProfile { kind, ..ColumnProfile::default() };
    for row in cells.iter().take(used_rows) {
        for cell in row {
            accumulate_cell(&mut profile, cell, rule);
        }
    }
    profile
}

/// Compute the profiling summary for a single independent `X`/time subcolumn `subcol` using
/// a precomputed `used_rows` extent (`R36.8`).
#[must_use]
pub fn profile_x_column(ds: &DataSheet, used_rows: usize, subcol: usize) -> Option<ColumnProfile> {
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
                if subcol != 0 {
                    return None;
                }
                let mut profile = ColumnProfile { kind: ColumnProfileKind::IndependentX, ..ColumnProfile::default() };
                for row in 0..used_rows.min(xy.row_count()) {
                    let cell = xy.materialized_x_cell_at(row);
                    if !cell.excluded && cell.is_empty() {
                        // Under GeneratedSequence, materialized_x_cell_at returns Empty iff the
                        // generated recurrence overflowed to non-finite.
                        let overflow = Cell { value: CellValue::Number(f64::INFINITY), excluded: false };
                        accumulate_cell(&mut profile, &overflow, CellDomainRule::Standard);
                    } else {
                        accumulate_cell(&mut profile, &cell, CellDomainRule::Standard);
                    }
                }
                return Some(profile);
            }
            let x_subs = xy.x_mode.subcolumn_count();
            if subcol >= x_subs {
                return None;
            }
            let mut profile = ColumnProfile { kind: ColumnProfileKind::IndependentX, ..ColumnProfile::default() };
            let empty = Cell { value: CellValue::Empty, excluded: false };
            for row in xy.x_cells.iter().take(used_rows) {
                accumulate_cell(&mut profile, row.get(subcol).unwrap_or(&empty), CellDomainRule::Standard);
            }
            Some(profile)
        }
        TableArchetype::Survival(surv) => {
            if subcol != 0 {
                return None;
            }
            let mut p = ColumnProfile { kind: ColumnProfileKind::IndependentX, ..ColumnProfile::default() };
            for cell in surv.times.iter().take(used_rows) {
                accumulate_cell(&mut p, cell, CellDomainRule::NonNegativeReal);
            }
            Some(p)
        }
        TableArchetype::Column(_)
        | TableArchetype::Grouped(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::MultipleVariables(_)
        | TableArchetype::Nested(_) => None,
    }
}

/// Compute the profiling summary for a single primary data column `col` using a precomputed
/// `used_rows` extent (`R36.8`, lazy O(rows) per visible column on million-cell tables).
#[must_use]
pub fn profile_data_column(ds: &DataSheet, used_rows: usize, col: usize) -> Option<ColumnProfile> {
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            t.data_sets.get(col).map(|c| profile_dataset_column(&c.cells, used_rows, ColumnProfileKind::Numeric, CellDomainRule::Standard))
        }
        TableArchetype::Column(t) => {
            t.data_sets.get(col).map(|c| profile_dataset_column(&c.cells, used_rows, ColumnProfileKind::Numeric, CellDomainRule::Standard))
        }
        TableArchetype::Grouped(t) => {
            t.data_sets.get(col).map(|c| profile_dataset_column(&c.cells, used_rows, ColumnProfileKind::Numeric, CellDomainRule::Standard))
        }
        TableArchetype::Contingency(t) => {
            t.data_sets.get(col).map(|c| profile_dataset_column(&c.cells, used_rows, ColumnProfileKind::Count, CellDomainRule::NonNegativeInteger))
        }
        TableArchetype::PartsOfWhole(t) => {
            t.data_sets.get(col).map(|c| profile_dataset_column(&c.cells, used_rows, ColumnProfileKind::SliceValue, CellDomainRule::NonNegativeReal))
        }
        TableArchetype::Survival(t) => {
            let rule = CellDomainRule::SurvivalCodes { event: t.event_code, censored: t.censored_code };
            t.cohorts.get(col).map(|c| profile_dataset_column(&c.cells, used_rows, ColumnProfileKind::SurvivalCode, rule))
        }
        TableArchetype::MultipleVariables(mv) => mv.variables.get(col).map(|var| {
            let is_calc = matches!(var.source, VariableSource::Calculated { .. });
            let kind = if is_calc {
                ColumnProfileKind::Calculated
            } else {
                match var.role {
                    VariableRole::Continuous => ColumnProfileKind::Numeric,
                    VariableRole::Categorical => ColumnProfileKind::Categorical,
                    VariableRole::Label => ColumnProfileKind::Label,
                    VariableRole::Calculated => ColumnProfileKind::Calculated,
                }
            };
            let mut profile = ColumnProfile { kind, role_inferred: !is_calc && var.role_inferred, ..ColumnProfile::default() };
            for cell in var.cells.iter().take(used_rows) {
                accumulate_cell(&mut profile, cell, CellDomainRule::Standard);
            }
            finalize_categorical_mixed(&mut profile);
            profile
        }),
        TableArchetype::Nested(t) => {
            t.groups.get(col).map(|g| profile_dataset_column(&g.cells, used_rows, ColumnProfileKind::Numeric, CellDomainRule::Standard))
        }
    }
}

/// Compute per-column data-quality profiling summaries for every column of `ds` (`R36.8`).
#[must_use]
pub fn profile_data_sheet(ds: &DataSheet) -> SheetColumnProfiles {
    let used_rows = sheet_populated_row_count(ds);
    let x_count = match &ds.archetype {
        TableArchetype::Xy(xy) => match xy.x_mode {
            XColumnMode::GeneratedSequence { .. } => 1,
            _ => xy.x_mode.subcolumn_count(),
        },
        TableArchetype::Survival(_) => 1,
        _ => 0,
    };
    let x_columns = (0..x_count).filter_map(|sx| profile_x_column(ds, used_rows, sx)).collect();
    let data_columns = (0..ds.archetype.column_count()).filter_map(|col| profile_data_column(ds, used_rows, col)).collect();
    SheetColumnProfiles { used_rows, x_columns, data_columns }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        CellParseMode, ColumnDesignHint, ColumnTable, ContingencyTable, MultipleVariablesTable, SheetId, SurvivalTable, TableArchetype,
        default_missing_sentinels, parse_delimited_field_cell_with_mode, parse_delimited_token_with_mode,
    };

    #[test]
    fn literal_text_parse_mode_preserves_scientific_tokens_verbatim() {
        let sentinels = default_missing_sentinels();
        let literals = ["Na", "NA", "N/A", "nan", "1e2", "1.5", "2024-01-02", "MARCH1", "OCT4", "SEPT2", "*tag", "tag*", "*"];
        for tok in literals {
            assert_eq!(
                Cell::parse_import_token_with_mode(tok, '.', None, true, CellParseMode::LiteralText),
                Cell::text(tok),
                "parse_import_token_with_mode must preserve `{tok}`"
            );
            assert_eq!(Cell::parse_inline_text_literal(tok), Cell::text(tok), "parse_inline_text_literal must preserve `{tok}`");
            assert_eq!(
                parse_delimited_token_with_mode(tok, '.', None, true, &sentinels, CellParseMode::LiteralText),
                Cell::text(tok),
                "parse_delimited_token_with_mode must preserve `{tok}`"
            );
            assert_eq!(
                parse_delimited_field_cell_with_mode(tok, false, '.', None, true, &sentinels, CellParseMode::LiteralText),
                Cell::text(tok),
                "unquoted delimited literal must preserve `{tok}`"
            );
            assert_eq!(
                parse_delimited_field_cell_with_mode(tok, true, '.', None, true, &sentinels, CellParseMode::LiteralText),
                Cell::text(tok),
                "quoted delimited literal must preserve `{tok}`"
            );
        }
        assert_eq!(Cell::parse_import_token_with_mode("   ", '.', None, true, CellParseMode::LiteralText), Cell::empty());
        assert_eq!(Cell::parse_inline_text_literal("   "), Cell::empty());
        // Numeric mode still parses numbers, missing sentinels, and `*` exclusions normally.
        assert_eq!(Cell::parse_import_token_with_mode("NA", '.', None, true, CellParseMode::Numeric), Cell::empty());
        assert_eq!(Cell::parse_import_token_with_mode("1e2", '.', None, true, CellParseMode::Numeric), Cell::number(100.0));
        assert_eq!(Cell::parse_import_token_with_mode("45.6*", '.', None, true, CellParseMode::Numeric), Cell::excluded_number(45.6));
        assert_eq!(Cell::parse_import_token_with_mode("*12,5", ',', None, true, CellParseMode::Numeric), Cell::excluded_number(12.5));
    }

    #[test]
    fn clean_columns_with_trailing_blank_rows_report_clean_severity() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 10).unwrap();
        for r in 0..4 {
            col.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64));
            col.data_sets[1].cells[r][0] = Cell::number(20.0 + (r as f64));
        }
        let ds = DataSheet::new(SheetId::new("c1"), "Clean", TableArchetype::Column(col)).unwrap();
        let snap = profile_data_sheet(&ds);
        assert_eq!(snap.used_rows, 4);
        assert_eq!(snap.notable_column_count(), 0);
        for p in &snap.data_columns {
            assert_eq!(p.valid_count, 4);
            assert_eq!(p.missing_count, 0);
            assert_eq!(p.excluded_count, 0);
            assert_eq!(p.mixed_type_count, 0);
            assert_eq!(p.anomaly_count, 0);
            assert_eq!(p.severity(), ColumnProfileSeverity::Clean);
            assert!(!p.has_notable_cue());
        }
    }

    #[test]
    fn profiles_missing_excluded_mixed_and_non_finite_anomalies() {
        let mut mv = MultipleVariablesTable::new(4, 6).unwrap();
        mv.variables[0].lock_role(VariableRole::Label);
        mv.variables[1].lock_role(VariableRole::Categorical);
        mv.variables[2].lock_role(VariableRole::Continuous);
        mv.variables[3].lock_role(VariableRole::Continuous);

        // Col 0 (Label): all literal text -> Clean
        for (r, s) in ["MARCH1", "OCT4", "SEPT2", "*tag"].into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::text(s);
        }
        // Col 1 (Categorical): all literal text including "Na", "1e2" -> Clean
        for (r, s) in ["Na", "NA", "1e2", "*tag"].into_iter().enumerate() {
            mv.variables[1].cells[r] = Cell::text(s);
        }
        // Col 2 (Continuous): 1 valid, 1 missing, 1 excluded, 1 text-in-numeric -> Warning
        mv.variables[2].cells[0] = Cell::number(1.5);
        mv.variables[2].cells[1] = Cell::empty();
        mv.variables[2].cells[2] = Cell::excluded_number(9.9);
        mv.variables[2].cells[3] = Cell::text("oops");
        // Col 3 (Continuous): includes raw NaN + Inf anomaly -> Warning
        mv.variables[3].cells[0] = Cell::number(10.0);
        mv.variables[3].cells[1] = Cell { value: CellValue::Number(f64::NAN), excluded: false };
        mv.variables[3].cells[2] = Cell { value: CellValue::Number(f64::INFINITY), excluded: false };
        mv.variables[3].cells[3] = Cell::number(12.0);

        let ds = DataSheet::new(SheetId::new("mv1"), "MV", TableArchetype::MultipleVariables(mv)).unwrap();
        let snap = profile_data_sheet(&ds);
        assert_eq!(snap.used_rows, 4);
        assert_eq!(snap.data_columns[0].severity(), ColumnProfileSeverity::Clean);
        assert_eq!(snap.data_columns[0].valid_count, 4);
        assert_eq!(snap.data_columns[1].severity(), ColumnProfileSeverity::Clean);
        assert_eq!(snap.data_columns[1].valid_count, 4);

        let p2 = &snap.data_columns[2];
        assert_eq!(p2.valid_count, 1);
        assert_eq!(p2.missing_count, 1);
        assert_eq!(p2.excluded_count, 1);
        assert_eq!(p2.mixed_type_count, 1);
        assert_eq!(p2.anomaly_count, 0);
        assert_eq!(p2.severity(), ColumnProfileSeverity::Warning);

        let p3 = &snap.data_columns[3];
        assert_eq!(p3.valid_count, 2);
        assert_eq!(p3.anomaly_count, 2);
        assert_eq!(p3.severity(), ColumnProfileSeverity::Warning);
    }

    #[test]
    fn profiles_contingency_and_survival_domain_anomalies() {
        let mut cont = ContingencyTable::new(1, 3).unwrap();
        cont.data_sets[0].cells[0][0] = Cell::number(5.0);
        cont.data_sets[0].cells[1][0] = Cell::number(-2.0);
        cont.data_sets[0].cells[2][0] = Cell::number(3.5);
        let ds_c = DataSheet::new(SheetId::new("ct"), "Cont", TableArchetype::Contingency(cont)).unwrap();
        let sc = profile_data_sheet(&ds_c);
        assert_eq!(sc.data_columns[0].valid_count, 1);
        assert_eq!(sc.data_columns[0].anomaly_count, 2);
        assert_eq!(sc.data_columns[0].severity(), ColumnProfileSeverity::Warning);

        let mut surv = SurvivalTable::new(1, 3).unwrap();
        surv.times[0] = Cell::number(1.0);
        surv.times[1] = Cell::number(-5.0);
        surv.times[2] = Cell::number(3.0);
        surv.cohorts[0].cells[0][0] = Cell::number(1.0);
        surv.cohorts[0].cells[1][0] = Cell::number(0.0);
        surv.cohorts[0].cells[2][0] = Cell::number(9.0);
        let ds_s = DataSheet::new(SheetId::new("sv"), "Surv", TableArchetype::Survival(surv)).unwrap();
        let ss = profile_data_sheet(&ds_s);
        assert_eq!(ss.x_columns[0].anomaly_count, 1);
        assert_eq!(ss.data_columns[0].valid_count, 2);
        assert_eq!(ss.data_columns[0].anomaly_count, 1);
    }

    #[test]
    fn mixed_categorical_column_excludes_numeric_cells_from_valid_count() {
        let mut mv = MultipleVariablesTable::new(1, 4).unwrap();
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[0].cells[0] = Cell::text("Ctrl");
        mv.variables[0].cells[1] = Cell::text("Treat");
        mv.variables[0].cells[2] = Cell::number(1.0);
        mv.variables[0].cells[3] = Cell::number(2.0);
        let ds = DataSheet::new(SheetId::new("mv-mix"), "Mix", TableArchetype::MultipleVariables(mv)).unwrap();
        let snap = profile_data_sheet(&ds);
        let p = &snap.data_columns[0];
        assert_eq!(p.total_slots, 4);
        assert_eq!(p.mixed_type_count, 2);
        assert_eq!(p.valid_count, 2, "numeric cells in mixed categorical column must not double-count as valid");
        assert_eq!(p.valid_count + p.mixed_type_count, p.total_slots);
    }

    #[test]
    fn generated_sequence_x_profile_and_used_rows_honor_exclusions_and_overflows() {
        use crate::{SequenceProgression, SubcolumnMode, XyTable};

        let mut xy = XyTable::new_with_x_mode(
            XColumnMode::GeneratedSequence { start: 1.0, step: 1e200, progression: SequenceProgression::Geometric },
            SubcolumnMode::Single,
            1,
            6,
        )
        .unwrap();
        // Only rows 0..3 have Y data; row 4 has an excluded X cell beyond the last populated Y row.
        xy.data_sets[0].cells[0][0] = Cell::number(10.0);
        xy.data_sets[0].cells[1][0] = Cell::number(20.0);
        xy.data_sets[0].cells[2][0] = Cell::number(30.0);
        let mut ds = DataSheet::new(SheetId::new("xy-gen-prof"), "GenProf", TableArchetype::Xy(xy)).unwrap();
        ds.set_x_or_time_excluded(1, 0, true).unwrap();
        ds.set_x_or_time_excluded(4, 0, true).unwrap();

        let snap = profile_data_sheet(&ds);
        // Row 4 is excluded in X, so used_rows must be 5 (rows 0..=4), not 3.
        assert_eq!(snap.used_rows, 5);
        assert_eq!(snap.x_columns.len(), 1);
        let xp = &snap.x_columns[0];
        // Row 0: finite (1.0) -> valid
        // Row 1: excluded (1e200) -> excluded
        // Row 2: overflow (Inf) -> anomaly
        // Row 3: overflow (Inf) -> anomaly
        // Row 4: excluded overflow -> excluded
        assert_eq!(xp.total_slots, 5);
        assert_eq!(xp.valid_count, 1);
        assert_eq!(xp.numeric_count, 1);
        assert_eq!(xp.excluded_count, 2);
        assert_eq!(xp.anomaly_count, 2);
        assert_eq!(xp.missing_count, 0);
        assert_eq!(xp.severity(), ColumnProfileSeverity::Warning);
        assert_eq!(profile_x_column(&ds, 5, 1), None);
    }
}

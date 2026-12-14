//! `DataSheet` metamorphic transforms, scalar relation checks, `ResultSheet` coherence checks,
//! and strict `xfail` ledger enforcement.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisKindId, AnalysisSpec, Cell, CellValue, ColumnTable, DataSetColumn, DataSheet, ErrorCode, GroupedTable,
    MultipleVariablesTable, NestedGroupColumn, ResultCell, ResultSheet, ResultStatus, ResultTabKind, RuntimePValueMethod, SubcolumnMode,
    SurvivalTable, TableArchetype, TwoGroupMethod, XyTable,
};
use curvebook_math::rng::DeterministicRng;

use crate::metrics::approx_eq;

// ---------------------------------------------------------------------------
// DataSheet metamorphic transforms
// ---------------------------------------------------------------------------

fn map_cell_number(cell: &mut Cell, f: impl Fn(f64) -> f64) {
    if let CellValue::Number(v) = cell.value
        && v.is_finite()
    {
        cell.value = CellValue::Number(f(v));
    }
}

fn map_datasets_y(data_sets: &mut [DataSetColumn], f: impl Fn(f64) -> f64 + Copy) {
    for ds in data_sets {
        for row in &mut ds.cells {
            for cell in row {
                map_cell_number(cell, f);
            }
        }
    }
}

fn map_nested_groups_y(groups: &mut [NestedGroupColumn], f: impl Fn(f64) -> f64 + Copy) {
    for grp in groups {
        for row in &mut grp.cells {
            for cell in row {
                map_cell_number(cell, f);
            }
        }
    }
}

/// Apply an additive Y shift `y -> y + shift` across numeric Y cells of `sheet`.
///
/// For `MultipleVariables` tables, pass `target_cols` (or empty slice to shift all numeric columns).
#[must_use]
pub fn transform_shift_y(sheet: &DataSheet, shift: f64, target_cols: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Column(t) => map_datasets_y(&mut t.data_sets, |v| v + shift),
        TableArchetype::Xy(t) => map_datasets_y(&mut t.data_sets, |v| v + shift),
        TableArchetype::Grouped(t) => map_datasets_y(&mut t.data_sets, |v| v + shift),
        TableArchetype::Nested(t) => map_nested_groups_y(&mut t.groups, |v| v + shift),
        TableArchetype::MultipleVariables(t) => {
            for (idx, col) in t.variables.iter_mut().enumerate() {
                if target_cols.is_empty() || target_cols.contains(&idx) {
                    for cell in &mut col.cells {
                        map_cell_number(cell, |v| v + shift);
                    }
                }
            }
        }
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) => {}
    }
    out
}

/// Apply a positive multiplicative Y scale `y -> y * scale` across numeric Y cells of `sheet`.
///
/// For `Survival` tables, scales the survival time column (`times`).
#[must_use]
pub fn transform_scale_y(sheet: &DataSheet, scale: f64, target_cols: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Column(t) => map_datasets_y(&mut t.data_sets, |v| v * scale),
        TableArchetype::Xy(t) => map_datasets_y(&mut t.data_sets, |v| v * scale),
        TableArchetype::Grouped(t) => map_datasets_y(&mut t.data_sets, |v| v * scale),
        TableArchetype::Nested(t) => map_nested_groups_y(&mut t.groups, |v| v * scale),
        TableArchetype::Survival(t) => {
            for cell in &mut t.times {
                map_cell_number(cell, |v| v * scale);
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for (idx, col) in t.variables.iter_mut().enumerate() {
                if target_cols.is_empty() || target_cols.contains(&idx) {
                    for cell in &mut col.cells {
                        map_cell_number(cell, |v| v * scale);
                    }
                }
            }
        }
        TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => {}
    }
    out
}

/// Apply an additive X shift `x -> x + shift` on `Xy` tables (or specified columns of `MultipleVariables`).
#[must_use]
pub fn transform_shift_x(sheet: &DataSheet, shift: f64, target_cols: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Xy(t) => {
            for row in &mut t.x_cells {
                for cell in row {
                    map_cell_number(cell, |v| v + shift);
                }
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for (idx, col) in t.variables.iter_mut().enumerate() {
                if target_cols.contains(&idx) {
                    for cell in &mut col.cells {
                        map_cell_number(cell, |v| v + shift);
                    }
                }
            }
        }
        TableArchetype::Column(_)
        | TableArchetype::Grouped(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::Nested(_) => {}
    }
    out
}

fn permute_vec<T: Clone>(items: &mut [T], order: &[usize]) {
    if items.len() != order.len() {
        return;
    }
    let snapshot = items.to_vec();
    for (dst, &src_idx) in items.iter_mut().zip(order.iter()) {
        if let Some(val) = snapshot.get(src_idx) {
            *dst = val.clone();
        }
    }
}

/// Deterministically permute rows of `sheet` using `seed`, preserving row-wise alignment across columns.
#[must_use]
pub fn transform_permute_rows(sheet: &DataSheet, seed: u64) -> DataSheet {
    let mut out = sheet.clone();
    let row_count = out.archetype.row_count();
    if row_count <= 1 {
        return out;
    }
    let mut order: Vec<usize> = (0..row_count).collect();
    let mut rng = DeterministicRng::from_seed(seed);
    rng.shuffle(&mut order);
    if order.iter().enumerate().all(|(i, &v)| i == v) {
        order.reverse();
    }
    match &mut out.archetype {
        TableArchetype::Column(t) => {
            permute_vec(&mut t.row_titles, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Xy(t) => {
            permute_vec(&mut t.row_titles, &order);
            permute_vec(&mut t.x_cells, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Grouped(t) => {
            permute_vec(&mut t.row_titles, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Contingency(t) => {
            permute_vec(&mut t.row_titles, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::Survival(t) => {
            permute_vec(&mut t.row_titles, &order);
            permute_vec(&mut t.times, &order);
            for ds in &mut t.cohorts {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            permute_vec(&mut t.slice_labels, &order);
            for ds in &mut t.data_sets {
                permute_vec(&mut ds.cells, &order);
            }
        }
        TableArchetype::MultipleVariables(t) => {
            permute_vec(&mut t.row_titles, &order);
            for col in &mut t.variables {
                permute_vec(&mut col.cells, &order);
            }
        }
        TableArchetype::Nested(t) => {
            permute_vec(&mut t.row_titles, &order);
            for grp in &mut t.groups {
                permute_vec(&mut grp.cells, &order);
            }
        }
    }
    out
}

/// Swap two data-set / group columns (`idx_a` and `idx_b`) inside `sheet`.
#[must_use]
pub fn transform_swap_groups(sheet: &DataSheet, idx_a: usize, idx_b: usize) -> DataSheet {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Column(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Xy(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Grouped(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Contingency(t) if idx_a < t.data_sets.len() && idx_b < t.data_sets.len() => t.data_sets.swap(idx_a, idx_b),
        TableArchetype::Survival(t) if idx_a < t.cohorts.len() && idx_b < t.cohorts.len() => t.cohorts.swap(idx_a, idx_b),
        TableArchetype::MultipleVariables(t) if idx_a < t.variables.len() && idx_b < t.variables.len() => t.variables.swap(idx_a, idx_b),
        TableArchetype::Nested(t) if idx_a < t.groups.len() && idx_b < t.groups.len() => t.groups.swap(idx_a, idx_b),
        _ => {}
    }
    out
}

fn insert_empty_into_datasets(data_sets: &mut [DataSetColumn], pos: usize) {
    for ds in data_sets {
        let width = ds.cells.first().map_or(1, Vec::len);
        let at = pos.min(ds.cells.len());
        ds.cells.insert(at, vec![Cell::empty(); width]);
    }
}

fn insert_empty_into_nested(groups: &mut [NestedGroupColumn], pos: usize) {
    for grp in groups {
        let width = grp.cells.first().map_or(1, Vec::len);
        let at = pos.min(grp.cells.len());
        grp.cells.insert(at, vec![Cell::empty(); width]);
    }
}

/// Insert completely empty rows at each index in `positions` (sorted ascending internally).
///
/// For non-AR(1) analyses, empty rows must be a mathematical no-op.
#[must_use]
pub fn transform_insert_empty_rows(sheet: &DataSheet, positions: &[usize]) -> DataSheet {
    let mut out = sheet.clone();
    let mut sorted = positions.to_vec();
    sorted.sort_unstable();
    for (offset, raw_pos) in sorted.into_iter().enumerate() {
        let pos = raw_pos.saturating_add(offset);
        match &mut out.archetype {
            TableArchetype::Column(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Xy(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                let x_width = t.x_cells.first().map_or(1, Vec::len);
                let x_at = pos.min(t.x_cells.len());
                t.x_cells.insert(x_at, vec![Cell::empty(); x_width]);
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Grouped(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Contingency(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::Survival(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                let t_at = pos.min(t.times.len());
                t.times.insert(t_at, Cell::empty());
                insert_empty_into_datasets(&mut t.cohorts, pos);
            }
            TableArchetype::PartsOfWhole(t) => {
                if !t.slice_labels.is_empty() {
                    let at = pos.min(t.slice_labels.len());
                    t.slice_labels.insert(at, String::new());
                }
                insert_empty_into_datasets(&mut t.data_sets, pos);
            }
            TableArchetype::MultipleVariables(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                for col in &mut t.variables {
                    let c_at = pos.min(col.cells.len());
                    col.cells.insert(c_at, Cell::empty());
                }
            }
            TableArchetype::Nested(t) => {
                if !t.row_titles.is_empty() {
                    let at = pos.min(t.row_titles.len());
                    t.row_titles.insert(at, String::new());
                }
                insert_empty_into_nested(&mut t.groups, pos);
            }
        }
    }
    out
}

/// Insert an empty interior timepoint into a repeated-measures `Grouped` table (inserting an
/// all-missing interior timepoint row, matching `CB-002`) or `Column` table (inserting an
/// all-missing interior timepoint column).
///
/// Unlike [`transform_insert_empty_rows`] on non-AR(1) tables, inserting an empty interior
/// timepoint in a Grouped AR(1) repeated-measures design increases the lag `|i - j|` across the
/// gap and must alter the AR(1) fit.
///
/// # Errors
/// Returns an error if `sheet` is neither `Grouped` nor `Column`, or `insert_at` is not strictly interior.
pub fn transform_insert_empty_interior_ar1_timepoint(sheet: &DataSheet, insert_at: usize, title: &str) -> Result<DataSheet, String> {
    let mut out = sheet.clone();
    match &mut out.archetype {
        TableArchetype::Grouped(t) => {
            let rows = t.row_count();
            if insert_at == 0 || insert_at >= rows {
                return Err(format!("insert_at={insert_at} must be strictly interior in 1..{rows}"));
            }
            if !t.row_titles.is_empty() {
                t.row_titles.insert(insert_at, title.to_owned());
            }
            insert_empty_into_datasets(&mut t.data_sets, insert_at);
            Ok(out)
        }
        TableArchetype::Column(t) => {
            if insert_at == 0 || insert_at >= t.data_sets.len() {
                return Err(format!("insert_at={insert_at} must be strictly interior in 1..{}", t.data_sets.len()));
            }
            let rows = t.row_count();
            let empty_ds = DataSetColumn::new(title, rows, 1).map_err(|e| e.to_string())?;
            t.data_sets.insert(insert_at, empty_ds);
            Ok(out)
        }
        _ => Err("empty interior AR(1) timepoint transform requires a Grouped or Column table".to_owned()),
    }
}

fn sample_mean_sd_n(vals: &[f64]) -> Option<(f64, f64, usize)> {
    let n = vals.len();
    if n == 0 {
        return None;
    }
    let mean = vals.iter().sum::<f64>() / (n as f64);
    let sd = if n >= 2 {
        let ss: f64 = vals.iter().map(|&x| (x - mean).powi(2)).sum();
        (ss / ((n - 1) as f64)).sqrt()
    } else {
        0.0
    };
    Some((mean, sd, n))
}

/// Convert a raw-replicate `Xy`, `Grouped`, or `Column` [`DataSheet`] into an equivalent
/// [`SubcolumnMode::MeanSdN`] summary table (`CB-070`, `CB-071`).
///
/// # Errors
/// Returns an error if the table archetype does not support `MeanSdN` conversion or fails validation.
pub fn raw_replicates_to_mean_sd_n(sheet: &DataSheet) -> Result<DataSheet, String> {
    match &sheet.archetype {
        TableArchetype::Xy(src) => {
            let mut dst = XyTable::new(SubcolumnMode::MeanSdN, src.data_sets.len(), src.row_count()).map_err(|e| e.to_string())?;
            dst.x_title = src.x_title.clone();
            dst.x_mode = src.x_mode.clone();
            dst.x_cells = src.x_cells.clone();
            dst.row_titles = src.row_titles.clone();
            for (d_dst, d_src) in dst.data_sets.iter_mut().zip(src.data_sets.iter()) {
                d_dst.title = d_src.title.clone();
                for (r_dst, r_src) in d_dst.cells.iter_mut().zip(d_src.cells.iter()) {
                    let vals: Vec<f64> = r_src
                        .iter()
                        .filter(|c| !c.excluded)
                        .filter_map(|c| match c.value {
                            CellValue::Number(v) if v.is_finite() => Some(v),
                            _ => None,
                        })
                        .collect();
                    if let Some((mean, sd, n)) = sample_mean_sd_n(&vals) {
                        r_dst[0] = Cell::number(mean);
                        r_dst[1] = Cell::number(sd);
                        r_dst[2] = Cell::number(n as f64);
                    }
                }
            }
            DataSheet::new(sheet.id.clone(), &sheet.title, TableArchetype::Xy(dst)).map_err(|e| e.to_string())
        }
        TableArchetype::Grouped(src) => {
            let mut dst = GroupedTable::new(SubcolumnMode::MeanSdN, src.data_sets.len(), src.row_count()).map_err(|e| e.to_string())?;
            dst.row_titles = src.row_titles.clone();
            for (d_dst, d_src) in dst.data_sets.iter_mut().zip(src.data_sets.iter()) {
                d_dst.title = d_src.title.clone();
                for (r_dst, r_src) in d_dst.cells.iter_mut().zip(d_src.cells.iter()) {
                    let vals: Vec<f64> = r_src
                        .iter()
                        .filter(|c| !c.excluded)
                        .filter_map(|c| match c.value {
                            CellValue::Number(v) if v.is_finite() => Some(v),
                            _ => None,
                        })
                        .collect();
                    if let Some((mean, sd, n)) = sample_mean_sd_n(&vals) {
                        r_dst[0] = Cell::number(mean);
                        r_dst[1] = Cell::number(sd);
                        r_dst[2] = Cell::number(n as f64);
                    }
                }
            }
            DataSheet::new(sheet.id.clone(), &sheet.title, TableArchetype::Grouped(dst)).map_err(|e| e.to_string())
        }
        TableArchetype::Column(src) => {
            let mut dst = ColumnTable::new(curvebook_doc::ColumnDesignHint::PrecomputedError, src.data_sets.len(), 1).map_err(|e| e.to_string())?;
            if !dst.row_titles.is_empty() {
                dst.row_titles[0] = "Summary".to_owned();
            }
            for (d_dst, d_src) in dst.data_sets.iter_mut().zip(src.data_sets.iter()) {
                d_dst.title = d_src.title.clone();
                let vals: Vec<f64> = d_src
                    .cells
                    .iter()
                    .filter_map(|r| r.first())
                    .filter(|c| !c.excluded)
                    .filter_map(|c| match c.value {
                        CellValue::Number(v) if v.is_finite() => Some(v),
                        _ => None,
                    })
                    .collect();
                if let Some((mean, sd, n)) = sample_mean_sd_n(&vals) {
                    d_dst.cells[0][0] = Cell::number(mean);
                    d_dst.cells[0][1] = Cell::number(sd);
                    d_dst.cells[0][2] = Cell::number(n as f64);
                }
            }
            DataSheet::new(sheet.id.clone(), &sheet.title, TableArchetype::Column(dst)).map_err(|e| e.to_string())
        }
        _ => Err("raw_replicates_to_mean_sd_n supports Column, Xy, and Grouped tables".to_owned()),
    }
}

/// Build a simple `Column` table directly from `(title, values)` pairs without panicking.
///
/// # Errors
/// Returns a string error if constructing the [`ColumnTable`] or [`DataSheet`] fails.
pub fn build_column_sheet(id: &str, title: &str, hint: curvebook_doc::ColumnDesignHint, cols: &[(&str, &[f64])]) -> Result<DataSheet, String> {
    let rows = cols.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1).max(1);
    let mut table = ColumnTable::new(hint, cols.len().max(1), rows).map_err(|e| e.to_string())?;
    for (ds, (name, vals)) in table.data_sets.iter_mut().zip(cols.iter()) {
        ds.title = (*name).to_owned();
        for (row, &v) in ds.cells.iter_mut().zip(vals.iter()) {
            row[0] = Cell::number(v);
        }
    }
    DataSheet::new(curvebook_doc::SheetId::new(id), title, TableArchetype::Column(table)).map_err(|e| e.to_string())
}

/// Build a `MultipleVariables` table from `(name, values)` numeric columns.
///
/// # Errors
/// Returns a string error if constructing the [`MultipleVariablesTable`] or [`DataSheet`] fails.
pub fn build_mv_numeric_sheet(id: &str, title: &str, cols: &[(&str, &[f64])]) -> Result<DataSheet, String> {
    let rows = cols.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1).max(1);
    let mut table = MultipleVariablesTable::new(cols.len().max(1), rows).map_err(|e| e.to_string())?;
    for (var, (name, vals)) in table.variables.iter_mut().zip(cols.iter()) {
        var.title = (*name).to_owned();
        for (cell, &v) in var.cells.iter_mut().zip(vals.iter()) {
            *cell = Cell::number(v);
        }
    }
    DataSheet::new(curvebook_doc::SheetId::new(id), title, TableArchetype::MultipleVariables(table)).map_err(|e| e.to_string())
}

/// Build a two-group `Survival` table from `(time, event_group_a, event_group_b)` triples.
///
/// # Errors
/// Returns a string error if constructing the [`SurvivalTable`] or [`DataSheet`] fails.
pub fn build_survival_sheet(
    id: &str,
    title: &str,
    group_a: &str,
    group_b: &str,
    rows_data: &[(f64, Option<f64>, Option<f64>)],
) -> Result<DataSheet, String> {
    let mut table = SurvivalTable::new(2, rows_data.len().max(1)).map_err(|e| e.to_string())?;
    table.cohorts[0].title = group_a.to_owned();
    table.cohorts[1].title = group_b.to_owned();
    for (idx, &(t, ev_a, ev_b)) in rows_data.iter().enumerate() {
        table.times[idx] = Cell::number(t);
        if let Some(a) = ev_a {
            table.cohorts[0].cells[idx][0] = Cell::number(a);
        }
        if let Some(b) = ev_b {
            table.cohorts[1].cells[idx][0] = Cell::number(b);
        }
    }
    DataSheet::new(curvebook_doc::SheetId::new(id), title, TableArchetype::Survival(table)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Typed ResultSheet::lookup_scalar relation assertions
// ---------------------------------------------------------------------------

/// Expected mathematical relationship between a baseline and transformed scalar looked up via
/// [`ResultSheet::lookup_scalar`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalarExpectation {
    /// `actual == base`.
    Invariant,
    /// `actual == base + delta`.
    ShiftedBy(f64),
    /// `actual == base * factor`.
    ScaledBy(f64),
    /// `actual == -base`.
    Negated,
    /// `actual == 1.0 / base`.
    Reciprocal,
    /// `|actual - base| >= min_delta` (used for AR(1) interior empty timepoint lag change).
    DiffersByAtLeast(f64),
}

/// Specification for one typed [`ResultSheet::lookup_scalar`] metamorphic comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScalarCheck {
    /// Exact scalar key passed to [`ResultSheet::lookup_scalar`].
    pub key: &'static str,
    /// Optional dataset index passed to [`ResultSheet::lookup_scalar`].
    pub data_set_index: Option<usize>,
    /// Expected mathematical relationship.
    pub expectation: ScalarExpectation,
    /// Absolute tolerance.
    pub abs_tol: f64,
    /// Relative tolerance.
    pub rel_tol: f64,
}

impl ScalarCheck {
    /// Construct an invariant scalar check (`actual == base`).
    #[must_use]
    pub const fn invariant(key: &'static str, data_set_index: Option<usize>, abs_tol: f64, rel_tol: f64) -> Self {
        Self { key, data_set_index, expectation: ScalarExpectation::Invariant, abs_tol, rel_tol }
    }
}

/// Verify a single metamorphic relation using strictly typed [`ResultSheet::lookup_scalar`] lookups.
///
/// # Errors
/// Returns a descriptive error if either sheet is not `UpToDate`, if the scalar key is missing,
/// or if the transformed value violates [`ScalarCheck::expectation`].
pub fn check_scalar_relation(base: &ResultSheet, transformed: &ResultSheet, check: &ScalarCheck, label: &str) -> Result<(), String> {
    if !base.is_computed_up_to_date() {
        return Err(format!("{label}: baseline sheet `{}` is not UpToDate ({:?})", base.id.as_str(), base.status));
    }
    if !transformed.is_computed_up_to_date() {
        return Err(format!("{label}: transformed sheet `{}` is not UpToDate ({:?})", transformed.id.as_str(), transformed.status));
    }
    let Some(base_val) = base.lookup_scalar(check.key, check.data_set_index) else {
        return Err(format!("{label}: baseline sheet missing scalar {:?} (ds={:?})", check.key, check.data_set_index));
    };
    let Some(actual) = transformed.lookup_scalar(check.key, check.data_set_index) else {
        return Err(format!("{label}: transformed sheet missing scalar {:?} (ds={:?})", check.key, check.data_set_index));
    };

    match check.expectation {
        ScalarExpectation::Invariant => {
            if !approx_eq(actual, base_val, check.abs_tol, check.rel_tol) {
                return Err(format!(
                    "{label}: scalar {:?} expected invariant base={base_val:.12e}, got actual={actual:.12e} (abs_tol={:.2e}, rel_tol={:.2e})",
                    check.key, check.abs_tol, check.rel_tol
                ));
            }
        }
        ScalarExpectation::ShiftedBy(delta) => {
            let expected = base_val + delta;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected base+({delta:+.3e})={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::ScaledBy(factor) => {
            let expected = base_val * factor;
            // The absolute tolerance is stated in base units, so it scales with the quantity: an unscaled
            // `abs_tol` would accept any value near zero once `|factor|` is tiny (`CB-1105`).
            if !approx_eq(actual, expected, check.abs_tol * factor.abs(), check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected base*({factor:.3e})={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::Negated => {
            let expected = -base_val;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected -base={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::Reciprocal => {
            if base_val == 0.0 || !base_val.is_finite() {
                return Err(format!("{label}: scalar {:?} cannot invert base={base_val}", check.key));
            }
            let expected = 1.0 / base_val;
            if !approx_eq(actual, expected, check.abs_tol, check.rel_tol) {
                return Err(format!("{label}: scalar {:?} expected 1/base={expected:.12e}, got {actual:.12e}", check.key));
            }
        }
        ScalarExpectation::DiffersByAtLeast(min_delta) => {
            let diff = (actual - base_val).abs();
            if !diff.is_finite() || diff < min_delta {
                return Err(format!(
                    "{label}: scalar {:?} expected |actual - base| >= {min_delta:.3e}, got base={base_val:.12e}, actual={actual:.12e} (diff={diff:.3e})",
                    check.key
                ));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Universal ResultSheet internal-coherence pass
// ---------------------------------------------------------------------------

/// A single internal-coherence violation discovered on a [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoherenceViolation {
    /// Machine-readable violation category code.
    pub code: &'static str,
    /// Human-readable diagnostic details.
    pub detail: String,
}

impl CoherenceViolation {
    fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into() }
    }
}

/// Run the universal internal-coherence pass over `sheet`:
/// 1. Status & scalar-hook hygiene (`lookup_scalar` returns `None` when not `UpToDate` or imported; all scalars finite).
/// 2. Tab cell finiteness, `PValue` bounds `[0, 1]`, and ordered `ConfidenceInterval` bounds.
/// 3. `P < alpha` vs matching CI agreement (TOST scalars, two-group CIs, pairwise comparisons, Cohen's kappa).
/// 4. `AIC`/`BIC` vs reported log-likelihood and `k` (`CB-135`).
/// 5. Finite-sample rank/permutation `P > 0` (`CB-171`).
/// 6. Self-correlation diagonal sanity (`CB-172`).
#[must_use]
pub fn check_result_sheet_coherence(sheet: &ResultSheet) -> Vec<CoherenceViolation> {
    let mut violations = Vec::new();
    check_status_and_scalars(sheet, &mut violations);
    if !sheet.is_computed_up_to_date() {
        return violations;
    }
    check_tab_cells(sheet, &mut violations);
    check_ci_pvalue_agreement(sheet, &mut violations);
    check_aic_bic_loglik_coherence(sheet, &mut violations);
    check_finite_sample_rank_p_positive(sheet, &mut violations);
    check_correlation_diagonal_sanity(sheet, &mut violations);
    violations
}

fn check_status_and_scalars(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    if !sheet.is_computed_up_to_date() {
        if let Some(first) = sheet.scalars.first()
            && sheet.lookup_scalar(&first.key, first.data_set_index).is_some()
        {
            violations.push(CoherenceViolation::new(
                "status_scalar_leak",
                format!("non-UpToDate/imported sheet `{}` leaked scalar `{}` via lookup_scalar", sheet.id.as_str(), first.key),
            ));
        }
        return;
    }
    for s in &sheet.scalars {
        if !s.value.is_finite() {
            violations.push(CoherenceViolation::new(
                "scalar_non_finite",
                format!("sheet `{}` scalar `{}` is non-finite ({})", sheet.id.as_str(), s.key, s.value),
            ));
        }
    }
}

fn check_tab_cells(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    for tab in &sheet.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                match cell {
                    ResultCell::Number { value, .. } if !value.is_finite() => {
                        violations.push(CoherenceViolation::new(
                            "cell_non_finite",
                            format!("tab `{}`[{r_idx},{c_idx}] has non-finite number {value}", tab.id),
                        ));
                    }
                    ResultCell::PValue { raw, .. } if !raw.is_finite() || !(0.0..=1.0).contains(raw) => {
                        violations.push(CoherenceViolation::new(
                            "pvalue_out_of_range",
                            format!("tab `{}`[{r_idx},{c_idx}] has invalid p-value {raw}", tab.id),
                        ));
                    }
                    ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) }
                        if !lo.is_finite() || !hi.is_finite() || *lo > *hi + 1e-12 * lo.abs().max(hi.abs()) =>
                    {
                        violations
                            .push(CoherenceViolation::new("ci_inverted", format!("tab `{}`[{r_idx},{c_idx}] has invalid CI [{lo}, {hi}]", tab.id)));
                    }
                    _ => {}
                }
            }
        }
    }
}

fn check_ci_pvalue_agreement(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    let alpha = sheet.analysis.confidence_level.alpha();

    // 1. TOST equivalence duality via typed scalars.
    if let (Some(p_tost), Some(ci_lo), Some(ci_hi), Some(b_lo), Some(b_hi)) = (
        sheet.lookup_scalar("TostPValue", None),
        sheet.lookup_scalar("TostCiLower", None),
        sheet.lookup_scalar("TostCiUpper", None),
        sheet.lookup_scalar("TostBoundLowerRaw", None),
        sheet.lookup_scalar("TostBoundUpperRaw", None),
    ) && (p_tost - alpha).abs() > 1e-8
    {
        let p_equiv = p_tost < alpha;
        let ci_inside = ci_lo > b_lo && ci_hi < b_hi;
        if p_equiv != ci_inside {
            violations.push(CoherenceViolation::new(
                "ci_pvalue_disagreement",
                format!("TOST p={p_tost:.6e} (< alpha={alpha}) disagrees with CI [{ci_lo}, {ci_hi}] vs bounds [{b_lo}, {b_hi}]"),
            ));
        }
    }

    // 2. Parametric two-sided TwoGroupComparison: PValue vs MainSummary CI around null (0.0 or 1.0 or hypothetical).
    if let AnalysisKind::TwoGroupComparison(spec) = &sheet.analysis.kind
        && spec.effective_alternative() == AlternativeHypothesis::TwoSided
        && let Some(null_val) = two_group_exact_dual_null(spec.method)
        && let Some(p_val) = sheet.lookup_scalar("PValue", None)
        && (p_val - alpha).abs() > 1e-8
        && let Some((lo, hi)) = find_primary_ci_in_main_summary(sheet)
    {
        let rejects = p_val < alpha;
        let excludes_null = lo > null_val || hi < null_val;
        if rejects != excludes_null {
            violations.push(CoherenceViolation::new(
                "ci_pvalue_disagreement",
                format!("TwoGroup {:?}: p={p_val:.6e} (alpha={alpha}) disagrees with CI [{lo:.6e}, {hi:.6e}] around null={null_val}", spec.method),
            ));
        }
    }

    // 3. Pairwise comparison records: non-FDR significance flag must agree with raw_p_or_q < alpha.
    for pw in &sheet.pairwise_comparisons {
        if !pw.raw_p_or_q.is_finite() || !(0.0..=1.0).contains(&pw.raw_p_or_q) {
            violations.push(CoherenceViolation::new(
                "pvalue_out_of_range",
                format!("pairwise `{}` vs `{}` has invalid raw_p_or_q={}", pw.label_a, pw.label_b, pw.raw_p_or_q),
            ));
            continue;
        }
        if !pw.is_fdr_q && (pw.raw_p_or_q - alpha).abs() > 1e-8 {
            let expected_sig = pw.raw_p_or_q < alpha;
            if pw.significant != expected_sig {
                violations.push(CoherenceViolation::new(
                    "ci_pvalue_disagreement",
                    format!(
                        "pairwise `{}` vs `{}`: significant={} disagrees with raw_p={:.6e} vs alpha={alpha}",
                        pw.label_a, pw.label_b, pw.significant, pw.raw_p_or_q
                    ),
                ));
            }
        }
    }
}

fn two_group_exact_dual_null(method: TwoGroupMethod) -> Option<f64> {
    match method {
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT | TwoGroupMethod::PairedT | TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT => {
            Some(0.0)
        }
        TwoGroupMethod::RatioPairedT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => Some(1.0),
        TwoGroupMethod::OneSampleT { hypothetical } | TwoGroupMethod::OneSampleRatioT { hypothetical } => Some(hypothetical),
        TwoGroupMethod::MannWhitneyU
        | TwoGroupMethod::BrunnerMunzel
        | TwoGroupMethod::WilcoxonSignedRank
        | TwoGroupMethod::KolmogorovSmirnov
        | TwoGroupMethod::OneSampleWilcoxon { .. }
        | TwoGroupMethod::PairedSignTest
        | TwoGroupMethod::ShiftFunction => None,
    }
}

fn find_primary_ci_in_main_summary(sheet: &ResultSheet) -> Option<(f64, f64)> {
    let tab = sheet.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary)?;
    for row in &tab.rows {
        for cell in row {
            if let ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } = *cell {
                return Some((lo, hi));
            }
        }
    }
    None
}

fn check_aic_bic_loglik_coherence(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    // 1. REML mixed models (CB-135): AIC = -2 * ll_full + 2 * k with integer k >= 1.
    if let (Some(ll_full), Some(aic)) = (sheet.lookup_scalar("REML log-likelihood (full)", None), sheet.lookup_scalar("REML AIC", None)) {
        let implied_k = 0.5 * (aic + 2.0 * ll_full);
        let rounded_k = implied_k.round();
        if !implied_k.is_finite() || rounded_k < 1.0 || (implied_k - rounded_k).abs() > 1e-3 {
            violations.push(CoherenceViolation::new(
                "aic_bic_ll_mismatch",
                format!(
                    "REML AIC ({aic:.6}) and REML log-likelihood (full) ({ll_full:.6}) imply non-integer parameter count k={implied_k:.6} (CB-135)"
                ),
            ));
        } else if let Some(bic) = sheet.lookup_scalar("REML BIC", None) {
            // BIC = -2 * ll_full + k * ln(n_eff) => ln(n_eff) = (BIC + 2 * ll_full) / k >= 0 (for n_eff >= 1).
            let ln_n = (bic + 2.0 * ll_full) / rounded_k;
            if !ln_n.is_finite() || ln_n < -1e-6 {
                violations.push(CoherenceViolation::new(
                    "aic_bic_ll_mismatch",
                    format!("REML BIC ({bic:.6}) inconsistent with ll_full ({ll_full:.6}) and k={rounded_k} (implied ln(n)={ln_n:.6})"),
                ));
            }
        }
    }

    // 2. GLM / Cox models: Log-likelihood (model) vs AIC.
    if let (Some(ll), Some(aic)) = (sheet.lookup_scalar("Log-likelihood (model)", None), sheet.lookup_scalar("AIC", None)) {
        let implied_k = 0.5 * (aic + 2.0 * ll);
        let rounded_k = implied_k.round();
        if !implied_k.is_finite() || rounded_k < 1.0 || (implied_k - rounded_k).abs() > 1e-3 {
            violations.push(CoherenceViolation::new(
                "aic_bic_ll_mismatch",
                format!("AIC ({aic:.6}) and Log-likelihood (model) ({ll:.6}) imply non-integer parameter count k={implied_k:.6}"),
            ));
        }
    }
}

fn check_finite_sample_rank_p_positive(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    let Some(method) = sheet.runtime_p_value_method() else {
        return;
    };
    let must_be_strictly_positive = matches!(
        method,
        RuntimePValueMethod::ExactConditionalPermutation
            | RuntimePValueMethod::ExactSignedRank
            | RuntimePValueMethod::ExactSmirnov
            | RuntimePValueMethod::ExactHypergeometric
            | RuntimePValueMethod::ExactPermutation { .. }
            | RuntimePValueMethod::MonteCarloPermutation { .. }
            | RuntimePValueMethod::ExactMannWhitneyRank
    );
    if !must_be_strictly_positive {
        return;
    }
    for s in &sheet.scalars {
        let k = s.key.to_ascii_lowercase();
        if (k == "pvalue" || k == "p_value" || k == "p value" || k.ends_with(" p") || k.ends_with(" p value")) && s.value <= 0.0 {
            violations.push(CoherenceViolation::new(
                "finite_sample_zero_p",
                format!("exact/permutation method {method:?} reported non-positive scalar `{}`={} (CB-171)", s.key, s.value),
            ));
        }
    }
    for tab in &sheet.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                if let ResultCell::PValue { raw, .. } = *cell
                    && raw <= 0.0
                {
                    violations.push(CoherenceViolation::new(
                        "finite_sample_zero_p",
                        format!("exact/permutation method {method:?} reported PValue={raw} in tab `{}`[{r_idx},{c_idx}] (CB-171)", tab.id),
                    ));
                }
            }
        }
    }
}

fn check_correlation_diagonal_sanity(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    if let Some(tab_r) = sheet.tabs.iter().find(|t| t.id == "corr-matrix-r") {
        let n = tab_r.rows.len();
        // Check every row's length first: the symmetry pass reads `rows[j][i]` for later rows, so a ragged
        // matrix is reported as a violation instead of indexing out of bounds (`CB-1107`).
        let mut ragged = false;
        for (i, row) in tab_r.rows.iter().enumerate() {
            if row.len() != n {
                ragged = true;
                violations
                    .push(CoherenceViolation::new("corr_matrix_not_square", format!("corr-matrix-r row {i} has len {}, expected {n}", row.len())));
            }
        }
        for i in 0..if ragged { 0 } else { n } {
            if let Some(diag) = tab_r.rows[i][i].as_f64()
                && (diag - 1.0).abs() > 1e-12
            {
                violations.push(CoherenceViolation::new(
                    "corr_diagonal_sanity",
                    format!("corr-matrix-r diagonal [{i},{i}] is {diag}, expected 1.0 (CB-172)"),
                ));
            }
            for j in (i + 1)..n {
                if let (Some(rij), Some(rji)) = (tab_r.rows[i][j].as_f64(), tab_r.rows[j][i].as_f64()) {
                    if !approx_eq(rij, rji, 1e-12, 1e-12) {
                        violations
                            .push(CoherenceViolation::new("corr_matrix_asymmetric", format!("corr-matrix-r [{i},{j}]={rij} != [{j},{i}]={rji}")));
                    }
                    if rij.abs() > 1.0 + 1e-12 {
                        violations.push(CoherenceViolation::new("corr_out_of_bounds", format!("corr-matrix-r [{i},{j}]={rij} outside [-1, 1]")));
                    }
                }
            }
        }
    }

    for tab_id in ["corr-matrix-p", "corr-matrix-fdr"] {
        if let Some(tab_p) = sheet.tabs.iter().find(|t| t.id == tab_id) {
            for (i, row) in tab_p.rows.iter().enumerate() {
                if let Some(diag_cell) = row.get(i)
                    && !matches!(diag_cell, ResultCell::Empty)
                {
                    violations.push(CoherenceViolation::new(
                        "corr_diagonal_sanity",
                        format!("{tab_id} diagonal [{i},{i}] must be Empty, got {diag_cell:?} (CB-172)"),
                    ));
                }
            }
        }
    }
}

/// Check `methods_report` honesty for `Failed` (`CB-112`) and `Imported` (`CB-113`) result sheets.
#[must_use]
pub fn check_methods_report_honesty(sheet: &ResultSheet, report_text: &str) -> Vec<CoherenceViolation> {
    let mut violations = Vec::new();
    let lower = report_text.to_ascii_lowercase();

    if matches!(sheet.status, ResultStatus::Failed { .. }) {
        let discloses_failure = lower.contains("failed") || lower.contains("did not complete") || lower.contains("could not");
        if !discloses_failure {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Failed sheet `{}` does not disclose failure (CB-112)", sheet.id.as_str()),
            ));
        }
        if lower.contains("was performed") || lower.contains("were computed") {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Failed sheet `{}` falsely claims analysis was performed/computed (CB-112)", sheet.id.as_str()),
            ));
        }
    }

    let is_imported = sheet.provenance.is_imported()
        || matches!(sheet.status, ResultStatus::Imported | ResultStatus::ImportedStale)
        || matches!(sheet.analysis.kind, AnalysisKind::ImportedSnapshot(_));
    if is_imported {
        let discloses_imported = lower.contains("imported") || lower.contains("snapshot");
        if !discloses_imported {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Imported sheet `{}` does not disclose imported provenance (CB-113)", sheet.id.as_str()),
            ));
        }
        let falsely_claims_computed =
            lower.contains("was performed in curvebook") || (lower.contains("computed by curvebook") && !lower.contains("not computed by curvebook"));
        if falsely_claims_computed {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Imported sheet `{}` falsely claims CurveBook performed it (CB-113)", sheet.id.as_str()),
            ));
        }
    }

    violations
}

/// Verify that a `Failed` [`ResultSheet`] carries the expected typed [`ErrorCode`] (`CB-104`, `CB-178`).
///
/// # Errors
/// Returns a [`CoherenceViolation`] if the sheet is not `Failed` or carries the wrong [`ErrorCode`].
pub fn check_failed_error_classification(sheet: &ResultSheet, expected: ErrorCode) -> Result<(), CoherenceViolation> {
    match &sheet.status {
        ResultStatus::Failed { code, message } => {
            if *code == expected {
                Ok(())
            } else {
                Err(CoherenceViolation::new(
                    "error_classification_mismatch",
                    format!("sheet `{}` failed with code {:?} (expected {:?}): {message}", sheet.id.as_str(), code, expected),
                ))
            }
        }
        other => Err(CoherenceViolation::new(
            "error_classification_mismatch",
            format!("sheet `{}` expected Failed({expected:?}), got {other:?}", sheet.id.as_str()),
        )),
    }
}

/// Assert that `sheet` has zero internal-coherence violations.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_result_sheet_coherent(sheet: &ResultSheet, label: &str) {
    let violations = check_result_sheet_coherence(sheet);
    if !violations.is_empty() {
        let summary: Vec<String> = violations.iter().map(|v| format!("[{}] {}", v.code, v.detail)).collect();
        panic!("{label}: ResultSheet internal-coherence failure(s):\n{}", summary.join("\n"));
    }
}

/// Extract a canonical [`AnalysisKindId`] from an [`AnalysisSpec`].
#[must_use]
pub const fn spec_kind_id(spec: &AnalysisSpec) -> AnalysisKindId {
    AnalysisKindId::from_kind(&spec.kind)
}

// ---------------------------------------------------------------------------
// Strict xfail ledger (turns red as soon as a tracked CB-* bug is fixed)
// ---------------------------------------------------------------------------

/// One tracked expected failure in the strict `xfail` ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XfailEntry {
    /// Audit ledger identifier (e.g. `"CB-179"`).
    pub id: &'static str,
    /// Stable case key matching the driver's case identifier.
    pub case_key: &'static str,
    /// Concise explanation of the open defect.
    pub reason: &'static str,
}

/// Outcome of evaluating a single test case against an [`XfailLedger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XfailOutcome {
    /// Case was not in the ledger and passed.
    Passed,
    /// Case was in the ledger and failed as expected.
    ExpectedFailure {
        /// Audit ledger identifier.
        id: &'static str,
        /// Captured failure message.
        detail: String,
    },
    /// Case was not in the ledger and failed.
    UnexpectedFailure {
        /// Captured failure message.
        detail: String,
    },
    /// Case was in the ledger but passed — strict xfail turns red so the ledger stays clean.
    UnexpectedPass {
        /// Audit ledger identifier that can now be removed.
        id: &'static str,
    },
}

/// Strict `xfail` ledger that treats unexpected passes as test failures.
#[derive(Debug, Clone, Copy)]
pub struct XfailLedger {
    entries: &'static [XfailEntry],
}

impl XfailLedger {
    /// Construct a new strict ledger from a static slice of [`XfailEntry`] items.
    #[must_use]
    pub const fn new(entries: &'static [XfailEntry]) -> Self {
        Self { entries }
    }

    /// Look up an entry by `case_key`.
    #[must_use]
    pub fn find(&self, case_key: &str) -> Option<&'static XfailEntry> {
        self.entries.iter().find(|e| e.case_key == case_key)
    }

    /// Evaluate a case result against the ledger.
    #[must_use]
    pub fn evaluate(&self, case_key: &str, result: Result<(), String>) -> XfailOutcome {
        match (self.find(case_key), result) {
            (None, Ok(())) => XfailOutcome::Passed,
            (None, Err(detail)) => XfailOutcome::UnexpectedFailure { detail },
            (Some(entry), Err(detail)) => XfailOutcome::ExpectedFailure { id: entry.id, detail },
            (Some(entry), Ok(())) => XfailOutcome::UnexpectedPass { id: entry.id },
        }
    }

    /// Collect strict-xfail errors for one suite: every `UnexpectedFailure` or `UnexpectedPass`, every
    /// ledger entry under `case_prefix` that no evaluated outcome matched (a renamed or retired case would
    /// otherwise leave its entry unchecked forever, `CB-1108`), and every duplicated ledger `case_key`.
    #[must_use]
    pub fn outcome_errors(&self, outcomes: &[(&str, XfailOutcome)], case_prefix: &str) -> Vec<String> {
        let mut errors = Vec::new();
        for (idx, entry) in self.entries.iter().enumerate() {
            if self.entries.iter().take(idx).any(|e| e.case_key == entry.case_key) {
                errors.push(format!("DUPLICATE XFAIL [{}] ({}): each case_key may appear in the ledger once", entry.case_key, entry.id));
            }
            if entry.case_key.starts_with(case_prefix) && !outcomes.iter().any(|(key, _)| *key == entry.case_key) {
                errors.push(format!(
                    "STALE XFAIL [{}] ({}): no case with this key was evaluated; update the key or remove the entry",
                    entry.case_key, entry.id
                ));
            }
        }
        for (case_key, outcome) in outcomes {
            match outcome {
                XfailOutcome::Passed | XfailOutcome::ExpectedFailure { .. } => {}
                XfailOutcome::UnexpectedFailure { detail } => {
                    errors.push(format!("FAIL [{case_key}]: {detail}"));
                }
                XfailOutcome::UnexpectedPass { id } => {
                    errors.push(format!("STRICT XFAIL PASSED [{case_key}] ({id}): remove `{id}` from xfail ledger now that it is fixed"));
                }
            }
        }
        errors
    }

    /// Assert that the suite whose case keys start with `case_prefix` has no [`Self::outcome_errors`]:
    /// every outcome is `Passed` or `ExpectedFailure` and every ledger entry under the prefix was evaluated.
    #[track_caller]
    #[allow(clippy::panic)]
    pub fn assert_outcomes(&self, outcomes: &[(&str, XfailOutcome)], case_prefix: &str, suite_label: &str) {
        let errors = self.outcome_errors(outcomes, case_prefix);
        if !errors.is_empty() {
            panic!("{suite_label}: {} failure(s):\n{}", errors.len(), errors.join("\n"));
        }
    }
}

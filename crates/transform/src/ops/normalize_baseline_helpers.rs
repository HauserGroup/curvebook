//! Private cell-level, anchor, and baseline-estimation helpers shared by `ops::normalize_baseline`
//! (Motulsky, 2018, *Intuitive Biostatistics*, 4th ed.; Draper & Smith, 1998, *Applied Regression
//! Analysis*, 3rd ed.).

use curvebook_doc::{BaselineOperation, Cell, CellValue, DataSetColumn, SubcolumnMode, TableArchetype, VariableRole};
use curvebook_math::sum;

use crate::error::TransformError;
use crate::ops::{WarningAggregator, swap_error_bound_cells};

pub(super) fn column_display_name(arch: &TableArchetype, col: usize) -> String {
    match arch.column_title(col).map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("`{title}` (column {})", col + 1),
        None => format!("column {}", col + 1),
    }
}

fn row_label(arch: &TableArchetype, row: usize) -> String {
    arch.row_title(row).map(str::trim).filter(|t| !t.is_empty()).map_or_else(|| format!("row {}", row + 1), |t| format!("`{t}` (row {})", row + 1))
}

pub(super) fn row_display_name(arch: &TableArchetype, row: usize, position: &str) -> String {
    arch.row_title(row)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map_or_else(|| format!("{position} row (row {})", row + 1), |t| format!("{position} row `{t}` (row {})", row + 1))
}

pub(super) fn collect_active_primary_values(arch: &TableArchetype, cols: &[usize]) -> Vec<f64> {
    let mut out = Vec::new();
    let rows = arch.row_count();
    for &c in cols {
        for r in 0..rows {
            collect_row_active_numbers(arch, c, r, &mut out);
        }
    }
    out
}

pub(super) fn collect_row_active_numbers(arch: &TableArchetype, col: usize, row: usize, out: &mut Vec<f64>) {
    if let Some(ds_cols) = arch.data_set_columns() {
        let mode = arch.primary_subcolumn_mode().unwrap_or(SubcolumnMode::Single);
        collect_subcells(ds_cols, col, row, mode, out);
        return;
    }
    match arch {
        TableArchetype::MultipleVariables(mv) => {
            if let Some(v) = mv.variables.get(col).and_then(|v| v.cells.get(row)).and_then(Cell::active_number) {
                out.push(v);
            }
        }
        TableArchetype::Nested(t) => {
            if let Some(row_cells) = t.groups.get(col).and_then(|g| g.cells.get(row)) {
                out.extend(row_cells.iter().filter_map(Cell::active_number));
            }
        }
        _ => {}
    }
}

fn collect_subcells(data_sets: &[DataSetColumn], col: usize, row: usize, mode: SubcolumnMode, out: &mut Vec<f64>) {
    let Some(row_cells) = data_sets.get(col).and_then(|ds| ds.cells.get(row)) else {
        return;
    };
    if mode.is_pre_summarized() {
        if let Some(v) = row_cells.first().and_then(Cell::active_number) {
            out.push(v);
        }
    } else {
        for cell in row_cells {
            if let Some(v) = cell.active_number() {
                out.push(v);
            }
        }
    }
}

pub(super) fn any_excluded_non_empty_in_row(arch: &TableArchetype, col: usize, row: usize) -> bool {
    if let Some(ds_cols) = arch.data_set_columns() {
        return ds_cols.get(col).and_then(|c| c.cells.get(row)).is_some_and(|cells| cells.iter().any(|x| x.excluded && !x.is_empty()));
    }
    match arch {
        TableArchetype::Nested(t) => {
            t.groups.get(col).and_then(|g| g.cells.get(row)).is_some_and(|cells| cells.iter().any(|x| x.excluded && !x.is_empty()))
        }
        TableArchetype::MultipleVariables(mv) => mv.variables.get(col).and_then(|v| v.cells.get(row)).is_some_and(|x| x.excluded && !x.is_empty()),
        _ => false,
    }
}

pub(super) fn any_excluded_in_rows(arch: &TableArchetype, cols: &[usize], rows: std::ops::RangeInclusive<usize>) -> bool {
    if let Some(ds_cols) = arch.data_set_columns() {
        return cols
            .iter()
            .any(|&c| ds_cols.get(c).is_some_and(|col| rows.clone().any(|r| col.cells.get(r).is_some_and(|row| row.iter().any(|x| x.excluded)))));
    }
    match arch {
        TableArchetype::Nested(t) => cols
            .iter()
            .any(|&c| t.groups.get(c).is_some_and(|g| rows.clone().any(|r| g.cells.get(r).is_some_and(|row| row.iter().any(|x| x.excluded))))),
        TableArchetype::MultipleVariables(mv) => {
            cols.iter().any(|&c| mv.variables.get(c).is_some_and(|v| rows.clone().any(|r| v.cells.get(r).is_some_and(|x| x.excluded))))
        }
        _ => false,
    }
}

fn any_excluded_in_row_list(arch: &TableArchetype, cols: &[usize], rows: &[usize]) -> bool {
    if let Some(ds_cols) = arch.data_set_columns() {
        return cols
            .iter()
            .any(|&c| ds_cols.get(c).is_some_and(|col| rows.iter().any(|&r| col.cells.get(r).is_some_and(|row| row.iter().any(|x| x.excluded)))));
    }
    match arch {
        TableArchetype::Nested(t) => cols
            .iter()
            .any(|&c| t.groups.get(c).is_some_and(|g| rows.iter().any(|&r| g.cells.get(r).is_some_and(|row| row.iter().any(|x| x.excluded))))),
        TableArchetype::MultipleVariables(mv) => {
            cols.iter().any(|&c| mv.variables.get(c).is_some_and(|v| rows.iter().any(|&r| v.cells.get(r).is_some_and(|x| x.excluded))))
        }
        _ => false,
    }
}

fn any_excluded_in_row_list_or_x(arch: &TableArchetype, cols: &[usize], rows: &[usize]) -> bool {
    if any_excluded_in_row_list(arch, cols, rows) {
        return true;
    }
    if let TableArchetype::Xy(xy) = arch {
        return rows.iter().any(|&r| xy.x_cells.get(r).is_some_and(|row| row.iter().any(|x| x.excluded)));
    }
    false
}

fn all_window_rows_excluded(arch: &TableArchetype, col: usize, rows: &[usize]) -> bool {
    !rows.is_empty() && rows.iter().all(|&r| any_excluded_in_row_list(arch, &[col], &[r]))
}

fn format_row_list(arch: &TableArchetype, rows: &[usize]) -> String {
    rows.iter().map(|&r| row_label(arch, r)).collect::<Vec<_>>().join(", ")
}

/// Scope empty-baseline tolerance strictly to unexcluded pre-summarized tables or
/// `MultipleVariables` categorical/label columns (`F51`).
pub(super) fn is_empty_baseline_exempt(arch: &TableArchetype, cols: &[usize]) -> bool {
    if arch.primary_subcolumn_mode().is_some_and(SubcolumnMode::is_pre_summarized) {
        return true;
    }
    matches!(
        arch,
        TableArchetype::MultipleVariables(mv)
            if !cols.is_empty()
                && cols.iter().all(|&c| mv.variables.get(c).is_some_and(|v| matches!(v.role, VariableRole::Categorical | VariableRole::Label)))
    )
}

fn assign_norm_cell(cell: &mut Cell, out: f64, row: usize, col_title: &str, label: &str, warnings: &mut WarningAggregator) {
    if out.is_finite() {
        cell.value = CellValue::Number(out);
    } else {
        cell.value = CellValue::Empty;
        if !cell.excluded {
            warnings.push_cell(row, col_title, "normalized value overflowed finite f64 range; blanked", || {
                format!("normalized {label} overflowed finite f64 range; cell blanked")
            });
        }
    }
}

pub(super) fn apply_linear_norm_column(
    arch: &mut TableArchetype,
    col: usize,
    zero: f64,
    hundred: f64,
    scale: f64,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let col_title = crate::ops::column_display_title(arch, col);
    let span = hundred - zero;
    let factor_opt = span.is_finite().then_some(scale / span).filter(|f| f.is_finite());
    let half_span = 0.5 * hundred - 0.5 * zero;
    let reverses = hundred < zero;
    let map_val = |v: f64| -> f64 {
        if let Some(factor) = factor_opt
            && (v - zero).is_finite()
        {
            return (v - zero) * factor;
        }
        if span.is_finite() && (v - zero).is_finite() {
            return ((v - zero) / span) * scale;
        }
        ((0.5 * v - 0.5 * zero) / half_span) * scale
    };
    let map_spread = |s: f64| -> f64 {
        if let Some(factor) = factor_opt {
            return s * factor.abs();
        }
        if span.is_finite() {
            return (s / span.abs()) * scale;
        }
        ((0.5 * s) / half_span.abs()) * scale
    };

    match arch {
        TableArchetype::Xy(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, t.y_subcolumn_mode, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Column(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, t.subcolumn_mode, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Grouped(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, t.subcolumn_mode, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Contingency(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, SubcolumnMode::Single, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Survival(t) => {
            normalize_dataset_col(t.cohorts.get_mut(col), &col_title, SubcolumnMode::Single, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::PartsOfWhole(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, SubcolumnMode::Single, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get_mut(col) {
                for (r, cell) in var.cells.iter_mut().enumerate() {
                    if let Some(v) = cell.value.finite_f64() {
                        assign_norm_cell(cell, map_val(v), r, &col_title, "cell", warnings);
                    }
                }
            }
            Vec::new()
        }
        TableArchetype::Nested(t) => {
            if let Some(grp) = t.groups.get_mut(col) {
                for (r, row_cells) in grp.cells.iter_mut().enumerate() {
                    for cell in row_cells {
                        if let Some(v) = cell.value.finite_f64() {
                            assign_norm_cell(cell, map_val(v), r, &col_title, "cell", warnings);
                        }
                    }
                }
            }
            Vec::new()
        }
    }
}

fn normalize_mean_cv_row(
    row_cells: &mut [Cell],
    r: usize,
    col_title: &str,
    map_val: &impl Fn(f64) -> f64,
    map_spread: &impl Fn(f64) -> f64,
    warnings: &mut WarningAggregator,
) {
    let Some((first, rest)) = row_cells.split_first_mut() else {
        return;
    };
    let Some(m) = first.value.finite_f64() else {
        return;
    };
    let m_out = map_val(m);
    assign_norm_cell(first, m_out, r, col_title, "mean", warnings);
    let Some(cv_cell) = rest.first_mut() else {
        return;
    };
    let Some(cv) = cv_cell.value.finite_f64() else {
        return;
    };
    if m == 0.0 {
        cv_cell.value = CellValue::Empty;
        if !cv_cell.excluded {
            warnings.push_cell(r, col_title, "input mean is zero; CV% spread is undefined and blanked", || {
                String::from("input mean is zero; CV% spread is undefined and blanked")
            });
        }
        return;
    }
    if m_out.is_finite() && m_out != 0.0 {
        let sd_in = (cv / 100.0) * m.abs();
        let sd_out = map_spread(sd_in);
        let cv_out = (sd_out / m_out.abs()) * 100.0;
        if cv_out.is_finite() {
            cv_cell.value = CellValue::Number(cv_out);
        } else {
            cv_cell.value = CellValue::Empty;
            if !cv_cell.excluded {
                warnings.push_cell(r, col_title, "normalized CV% overflowed; spread blanked", || {
                    String::from("normalized CV% overflowed; spread blanked")
                });
            }
        }
    } else {
        cv_cell.value = CellValue::Empty;
        if !cv_cell.excluded {
            let reason = if m_out == 0.0 { "normalized mean is zero; CV% spread blanked" } else { "normalized mean overflowed; CV% spread blanked" };
            warnings.push_cell(r, col_title, reason, || String::from(reason));
        }
    }
}

fn normalize_dataset_col(
    ds: Option<&mut DataSetColumn>,
    col_title: &str,
    mode: SubcolumnMode,
    reverses: bool,
    map_val: impl Fn(f64) -> f64,
    map_spread: impl Fn(f64) -> f64,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let Some(ds) = ds else {
        return Vec::new();
    };
    let mut swapped_rows = Vec::new();
    for (r, row_cells) in ds.cells.iter_mut().enumerate() {
        match mode {
            SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => {
                for cell in row_cells {
                    if let Some(v) = cell.value.finite_f64() {
                        assign_norm_cell(cell, map_val(v), r, col_title, "cell", warnings);
                    }
                }
            }
            SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanSd | SubcolumnMode::MeanSem => {
                if let Some(cell) = row_cells.first_mut()
                    && let Some(m) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_val(m), r, col_title, "mean", warnings);
                }
                if let Some(cell) = row_cells.get_mut(1)
                    && let Some(s) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_spread(s), r, col_title, "spread", warnings);
                }
            }
            SubcolumnMode::MeanCvN => {
                normalize_mean_cv_row(row_cells, r, col_title, &map_val, &map_spread, warnings);
            }
            SubcolumnMode::MeanLowHigh => {
                if let Some(cell) = row_cells.first_mut()
                    && let Some(m) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_val(m), r, col_title, "mean", warnings);
                }
                if let [_, lo_cell, hi_cell, ..] = row_cells.as_mut_slice() {
                    if let Some(lo) = lo_cell.value.finite_f64() {
                        assign_norm_cell(lo_cell, map_spread(lo), r, col_title, "lower bound", warnings);
                    }
                    if let Some(hi) = hi_cell.value.finite_f64() {
                        assign_norm_cell(hi_cell, map_spread(hi), r, col_title, "upper bound", warnings);
                    }
                    // Decreasing linear normalization (zero > hundred) reverses -Error and +Error.
                    if reverses && swap_error_bound_cells(row_cells) {
                        swapped_rows.push(r);
                    }
                }
            }
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                if let Some(cell) = row_cells.first_mut()
                    && let Some(m) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_val(m), r, col_title, "center", warnings);
                }
                if let [_, lo_cell, hi_cell, ..] = row_cells.as_mut_slice() {
                    if let Some(v1) = lo_cell.value.finite_f64() {
                        assign_norm_cell(lo_cell, map_val(v1), r, col_title, "lower limit", warnings);
                    }
                    if let Some(v2) = hi_cell.value.finite_f64() {
                        assign_norm_cell(hi_cell, map_val(v2), r, col_title, "upper limit", warnings);
                    }
                    let should_swap = match (lo_cell.value.finite_f64(), hi_cell.value.finite_f64()) {
                        (Some(a), Some(b)) => a > b || (a == b && reverses),
                        _ => reverses,
                    };
                    if should_swap && swap_error_bound_cells(row_cells) {
                        swapped_rows.push(r);
                    }
                }
            }
        }
    }
    swapped_rows
}

/// Compact representation of per-column / shared / constant baselines (`CB-1230`),
/// avoiding `selected.len() * row_count` replication when a baseline is constant or shared.
pub(super) enum Baselines {
    Constant(Option<f64>),
    PerColumnConstant(Vec<Option<f64>>),
    Shared(Vec<Option<f64>>),
    PerColumn(Vec<Vec<Option<f64>>>),
}

#[derive(Clone, Copy)]
pub(super) enum ColumnBaseline<'a> {
    Constant(Option<f64>),
    Rows(&'a [Option<f64>]),
}

impl ColumnBaseline<'_> {
    #[inline]
    fn at(self, row: usize) -> Option<f64> {
        match self {
            Self::Constant(v) => v,
            Self::Rows(rows) => rows.get(row).copied().flatten(),
        }
    }
}

impl Baselines {
    pub(super) fn for_selected(&self, sel_idx: usize) -> ColumnBaseline<'_> {
        match self {
            Self::Constant(v) => ColumnBaseline::Constant(*v),
            Self::PerColumnConstant(vals) => ColumnBaseline::Constant(vals.get(sel_idx).copied().flatten()),
            Self::Shared(rows) => ColumnBaseline::Rows(rows.as_slice()),
            Self::PerColumn(cols) => ColumnBaseline::Rows(cols.get(sel_idx).map_or(&[][..], Vec::as_slice)),
        }
    }
}

pub(super) enum LinearBaselineOutcome {
    Valid(Vec<Option<f64>>),
    SoftMissing(TransformError),
    HardMissing(TransformError),
}

#[allow(clippy::cast_precision_loss)]
fn window_centroid_rows(arch: &TableArchetype, col: usize, rows: &[usize]) -> Option<(f64, f64)> {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut row_vals = Vec::new();
    for &r in rows {
        row_vals.clear();
        collect_row_active_numbers(arch, col, r, &mut row_vals);
        for &v in &row_vals {
            xs.push(r as f64);
            ys.push(v);
        }
    }
    match (sum::mean(&xs), sum::mean(&ys)) {
        (Ok(x), Ok(y)) => Some((x, y)),
        _ => None,
    }
}

fn table_row_is_blank(arch: &TableArchetype, r: usize) -> bool {
    let ds_row_blank = |ds: &curvebook_doc::DataSetColumn| ds.cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty));
    match arch {
        TableArchetype::Xy(t) => {
            t.x_cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty)) && t.data_sets.iter().all(ds_row_blank)
        }
        TableArchetype::Column(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Grouped(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Contingency(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::MultipleVariables(t) => t.variables.iter().all(|v| v.cells.get(r).is_none_or(curvebook_doc::Cell::is_empty)),
        TableArchetype::Survival(t) => t.times.get(r).is_none_or(curvebook_doc::Cell::is_empty) && t.cohorts.iter().all(ds_row_blank),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Nested(t) => t.groups.iter().all(|g| g.cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty))),
    }
}

fn non_blank_table_rows(arch: &TableArchetype, row_count: usize) -> Vec<usize> {
    (0..row_count).filter(|&r| !table_row_is_blank(arch, r)).collect()
}

fn missing_boundary_window_error(arch: &TableArchetype, col: usize, edge: &str, k: usize, rows: &[usize], excluded: bool) -> TransformError {
    let suffix = if excluded { " (excluded)" } else { "" };
    TransformError::InvalidInput {
        message: format!(
            "{edge} {k} baseline row(s) ({}) for {} have no active numeric values{suffix}",
            format_row_list(arch, rows),
            column_display_name(arch, col),
        ),
    }
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn linear_baseline_for_col(arch: &TableArchetype, col: usize, row_count: usize, first_k: usize, last_k: usize) -> LinearBaselineOutcome {
    let active = non_blank_table_rows(arch, row_count);
    if active.is_empty() {
        if !is_empty_baseline_exempt(arch, &[col]) {
            return LinearBaselineOutcome::SoftMissing(TransformError::InvalidInput {
                message: format!("baseline boundary rows for {} have no active numeric values", column_display_name(arch, col)),
            });
        }
        return LinearBaselineOutcome::Valid(vec![None; row_count]);
    }
    let first_rows = active.get(..first_k.min(active.len())).unwrap_or(&[]);
    let last_rows = active.get(active.len().saturating_sub(last_k)..).unwrap_or(&[]);
    let Some((x_start, y_start)) = window_centroid_rows(arch, col, first_rows) else {
        let any_excl = any_excluded_in_row_list(arch, &[col], first_rows);
        if any_excl || !is_empty_baseline_exempt(arch, &[col]) {
            let err = missing_boundary_window_error(arch, col, "first", first_k, first_rows, any_excl);
            return if all_window_rows_excluded(arch, col, first_rows) {
                LinearBaselineOutcome::HardMissing(err)
            } else {
                LinearBaselineOutcome::SoftMissing(err)
            };
        }
        return LinearBaselineOutcome::Valid(vec![None; row_count]);
    };
    let Some((x_end, y_end)) = window_centroid_rows(arch, col, last_rows) else {
        let any_excl = any_excluded_in_row_list(arch, &[col], last_rows);
        if any_excl || !is_empty_baseline_exempt(arch, &[col]) {
            let err = missing_boundary_window_error(arch, col, "last", last_k, last_rows, any_excl);
            return if all_window_rows_excluded(arch, col, last_rows) {
                LinearBaselineOutcome::HardMissing(err)
            } else {
                LinearBaselineOutcome::SoftMissing(err)
            };
        }
        return LinearBaselineOutcome::Valid(vec![None; row_count]);
    };
    let span = x_end - x_start;
    LinearBaselineOutcome::Valid(
        (0..row_count)
            .map(|r| {
                let val = if span == 0.0 {
                    0.5 * y_start + 0.5 * y_end
                } else {
                    let t = ((r as f64) - x_start) / span;
                    if t == 0.0 {
                        y_start
                    } else if t == 1.0 {
                        y_end
                    } else {
                        let convex = (1.0 - t) * y_start + t * y_end;
                        if convex.is_finite() { convex } else { y_start + t * (y_end - y_start) }
                    }
                };
                val.is_finite().then_some(val)
            })
            .collect(),
    )
}

#[allow(clippy::cast_precision_loss)]
fn row_x_coord(arch: &TableArchetype, row: usize) -> Option<f64> {
    match arch {
        TableArchetype::Xy(xy) => xy.x_summary_at(row).ok().flatten().filter(|x| x.is_finite()),
        _ => Some(row as f64),
    }
}

fn has_active_xy_in_rows(arch: &TableArchetype, col: usize, rows: &[usize]) -> bool {
    let mut row_vals = Vec::new();
    for &r in rows {
        if row_x_coord(arch, r).is_none() {
            continue;
        }
        row_vals.clear();
        collect_row_active_numbers(arch, col, r, &mut row_vals);
        if !row_vals.is_empty() {
            return true;
        }
    }
    false
}

pub(super) fn ols_linear_baseline_for_col(
    arch: &TableArchetype,
    col: usize,
    row_count: usize,
    first_k: usize,
    last_k: usize,
) -> Result<Vec<Option<f64>>, TransformError> {
    let active = non_blank_table_rows(arch, row_count);
    if active.is_empty() {
        if !is_empty_baseline_exempt(arch, &[col]) {
            return Err(TransformError::InvalidInput {
                message: format!("baseline boundary rows for {} have no active numeric values", column_display_name(arch, col)),
            });
        }
        return Ok(vec![None; row_count]);
    }
    let first_rows = active.get(..first_k.min(active.len())).unwrap_or(&[]);
    let last_rows = active.get(active.len().saturating_sub(last_k)..).unwrap_or(&[]);
    if !has_active_xy_in_rows(arch, col, first_rows) {
        let excluded = any_excluded_in_row_list_or_x(arch, &[col], first_rows);
        if excluded || !is_empty_baseline_exempt(arch, &[col]) {
            return Err(missing_boundary_window_error(arch, col, "first", first_k, first_rows, excluded));
        }
        return Ok(vec![None; row_count]);
    }
    if !has_active_xy_in_rows(arch, col, last_rows) {
        let excluded = any_excluded_in_row_list_or_x(arch, &[col], last_rows);
        if excluded || !is_empty_baseline_exempt(arch, &[col]) {
            return Err(missing_boundary_window_error(arch, col, "last", last_k, last_rows, excluded));
        }
        return Ok(vec![None; row_count]);
    }

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut row_vals = Vec::new();
    let tail_start = active.len().saturating_sub(last_k);
    for (pos, &r) in active.iter().enumerate() {
        if pos >= first_k && pos < tail_start {
            continue;
        }
        let Some(xr) = row_x_coord(arch, r) else {
            continue;
        };
        row_vals.clear();
        collect_row_active_numbers(arch, col, r, &mut row_vals);
        for &yv in &row_vals {
            xs.push(xr);
            ys.push(yv);
        }
    }
    if xs.is_empty() {
        return Ok(vec![None; row_count]);
    }
    #[allow(clippy::cast_precision_loss)]
    let nf = xs.len() as f64;
    let mx_scale = xs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let my_scale = ys.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let x_mean = if mx_scale == 0.0 { 0.0 } else { mx_scale * (sum::sum_iter(xs.iter().map(|&x| x / mx_scale)) / nf) };
    let y_mean = if my_scale == 0.0 { 0.0 } else { my_scale * (sum::sum_iter(ys.iter().map(|&y| y / my_scale)) / nf) };
    if !x_mean.is_finite() || !y_mean.is_finite() {
        return Ok(vec![None; row_count]);
    }
    let x_scale = xs.iter().map(|&x| (x - x_mean).abs()).fold(0.0_f64, f64::max);
    let y_scale = ys.iter().map(|&y| (y - y_mean).abs()).fold(0.0_f64, f64::max);
    if !x_scale.is_finite() || !y_scale.is_finite() {
        return Ok(vec![None; row_count]);
    }
    let slope = if x_scale == 0.0 || y_scale == 0.0 {
        0.0
    } else {
        let mut sxx = sum::NeumaierSum::new();
        let mut sxy = sum::NeumaierSum::new();
        for (&x, &y) in xs.iter().zip(ys.iter()) {
            let u = (x - x_mean) / x_scale;
            let v = (y - y_mean) / y_scale;
            sxx.add(u * u);
            sxy.add(u * v);
        }
        let sxx_tot = sxx.total();
        if sxx_tot > 0.0 && sxx_tot.is_finite() { (sxy.total() / sxx_tot) * (y_scale / x_scale) } else { 0.0 }
    };
    if !slope.is_finite() {
        return Ok(vec![None; row_count]);
    }
    Ok((0..row_count)
        .map(|r| {
            let xr = row_x_coord(arch, r)?;
            let val = y_mean + slope * (xr - x_mean);
            val.is_finite().then_some(val)
        })
        .collect())
}

pub(super) fn apply_baseline_to_column(
    arch: &mut TableArchetype,
    col: usize,
    baselines: ColumnBaseline<'_>,
    operation: BaselineOperation,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let col_title = crate::ops::column_display_title(arch, col);
    match arch {
        TableArchetype::Xy(t) => apply_baseline_datasets(&mut t.data_sets, col, &col_title, t.y_subcolumn_mode, baselines, operation, warnings),
        TableArchetype::Column(t) => apply_baseline_datasets(&mut t.data_sets, col, &col_title, t.subcolumn_mode, baselines, operation, warnings),
        TableArchetype::Grouped(t) => apply_baseline_datasets(&mut t.data_sets, col, &col_title, t.subcolumn_mode, baselines, operation, warnings),
        TableArchetype::Contingency(t) => {
            apply_baseline_datasets(&mut t.data_sets, col, &col_title, SubcolumnMode::Single, baselines, operation, warnings)
        }
        TableArchetype::Survival(t) => {
            apply_baseline_datasets(&mut t.cohorts, col, &col_title, SubcolumnMode::Single, baselines, operation, warnings)
        }
        TableArchetype::PartsOfWhole(t) => {
            apply_baseline_datasets(&mut t.data_sets, col, &col_title, SubcolumnMode::Single, baselines, operation, warnings)
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get_mut(col) {
                for (r, cell) in var.cells.iter_mut().enumerate() {
                    apply_baseline_cell(cell, baselines.at(r), operation, r, &col_title, warnings);
                }
            }
            Vec::new()
        }
        TableArchetype::Nested(t) => {
            if let Some(grp) = t.groups.get_mut(col) {
                for (r, row_cells) in grp.cells.iter_mut().enumerate() {
                    let b = baselines.at(r);
                    for cell in row_cells {
                        apply_baseline_cell(cell, b, operation, r, &col_title, warnings);
                    }
                }
            }
            Vec::new()
        }
    }
}

fn apply_baseline_datasets(
    data_sets: &mut [DataSetColumn],
    col: usize,
    col_title: &str,
    mode: SubcolumnMode,
    baselines: ColumnBaseline<'_>,
    operation: BaselineOperation,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let Some(ds) = data_sets.get_mut(col) else {
        return Vec::new();
    };
    let mut swapped_rows = Vec::new();
    for (r, row_cells) in ds.cells.iter_mut().enumerate() {
        let b_opt = baselines.at(r);
        match mode {
            SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => {
                for cell in row_cells {
                    apply_baseline_cell(cell, b_opt, operation, r, col_title, warnings);
                }
            }
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                for cell in row_cells.iter_mut() {
                    apply_baseline_cell(cell, b_opt, operation, r, col_title, warnings);
                }
                let reverses = b_opt.is_some_and(|b| b < 0.0)
                    && matches!(
                        operation,
                        BaselineOperation::Ratio
                            | BaselineOperation::PercentChange
                            | BaselineOperation::FractionalChange
                            | BaselineOperation::Multiply
                    );
                let should_swap = match (row_cells.get(1).and_then(|c| c.value.finite_f64()), row_cells.get(2).and_then(|c| c.value.finite_f64())) {
                    (Some(lo), Some(hi)) => lo > hi || (lo == hi && reverses),
                    _ => reverses,
                };
                if should_swap && swap_error_bound_cells(row_cells) {
                    swapped_rows.push(r);
                }
            }
            SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanSd | SubcolumnMode::MeanSem => {
                if let Some(mean_cell) = row_cells.first_mut() {
                    apply_baseline_cell(mean_cell, b_opt, operation, r, col_title, warnings);
                }
                if let Some(spread_cell) = row_cells.get_mut(1) {
                    apply_baseline_spread_cell(spread_cell, b_opt, operation, r, col_title, warnings);
                }
            }
            SubcolumnMode::MeanCvN => {
                apply_baseline_mean_cv_row(row_cells, b_opt, operation, r, col_title, warnings);
            }
            SubcolumnMode::MeanLowHigh => {
                if let Some(mean_cell) = row_cells.first_mut() {
                    apply_baseline_cell(mean_cell, b_opt, operation, r, col_title, warnings);
                }
                for idx in 1..3 {
                    if let Some(spread_cell) = row_cells.get_mut(idx) {
                        apply_baseline_spread_cell(spread_cell, b_opt, operation, r, col_title, warnings);
                    }
                }
                if b_opt.is_some_and(|b| b < 0.0)
                    && matches!(
                        operation,
                        BaselineOperation::Ratio
                            | BaselineOperation::PercentChange
                            | BaselineOperation::FractionalChange
                            | BaselineOperation::Multiply
                    )
                    && swap_error_bound_cells(row_cells)
                {
                    swapped_rows.push(r);
                }
            }
        }
    }
    swapped_rows
}

fn apply_baseline_mean_cv_row(
    row_cells: &mut [Cell],
    b_opt: Option<f64>,
    operation: BaselineOperation,
    row: usize,
    col_title: &str,
    warnings: &mut WarningAggregator,
) {
    let m_opt = row_cells.first().and_then(|c| c.value.finite_f64());
    let Some(b) = b_opt else {
        if let Some(mean_cell) = row_cells.first_mut() {
            apply_baseline_cell(mean_cell, None, operation, row, col_title, warnings);
        }
        if let Some(cv_cell) = row_cells.get_mut(1) {
            apply_baseline_spread_cell(cv_cell, None, operation, row, col_title, warnings);
        }
        return;
    };

    let m_out = if let Some(mean_cell) = row_cells.first_mut() {
        apply_baseline_cell(mean_cell, Some(b), operation, row, col_title, warnings);
        mean_cell.value.finite_f64()
    } else {
        None
    };

    if let Some(cv_cell) = row_cells.get_mut(1)
        && let Some(cv) = cv_cell.value.finite_f64()
    {
        let cv_new = match (m_opt, m_out, baseline_spread_scale(b, operation)) {
            (Some(m), Some(mo), Some(sc)) if m != 0.0 && mo != 0.0 => {
                let sd_in = (cv / 100.0) * m.abs();
                let sd_out = sd_in * sc;
                let cv_val = if sd_out.is_finite() { (sd_out / mo.abs()) * 100.0 } else { ((sd_in / mo.abs()) * sc) * 100.0 };
                cv_val.is_finite().then_some(cv_val)
            }
            _ => None,
        };
        if let Some(v) = cv_new {
            cv_cell.value = CellValue::Number(v);
        } else {
            cv_cell.value = CellValue::Empty;
            if !cv_cell.excluded {
                if m_opt == Some(0.0) {
                    warnings.push_cell(row, col_title, "input mean is zero; baseline %CV is undefined and blanked", || {
                        String::from("input mean is zero; baseline %CV is undefined and blanked")
                    });
                } else {
                    warnings.push_cell(row, col_title, "baseline %CV undefined; blanked", || format!("baseline %CV undefined for baseline={b}"));
                }
            }
        }
    }
}

fn apply_baseline_transform<F>(cell: &mut Cell, b_opt: Option<f64>, row: usize, col_title: &str, label: &str, warnings: &mut WarningAggregator, op: F)
where
    F: FnOnce(f64, f64) -> Option<f64>,
{
    let Some(v) = cell.value.finite_f64() else {
        return;
    };
    let Some(b) = b_opt else {
        cell.value = CellValue::Empty;
        if !cell.excluded {
            warnings.push_cell(row, col_title, "missing baseline; blanked", || format!("missing baseline; {label} blanked"));
        }
        return;
    };
    if let Some(out) = op(v, b).filter(|x| x.is_finite()) {
        cell.value = CellValue::Number(out);
    } else {
        cell.value = CellValue::Empty;
        if !cell.excluded {
            warnings.push_cell(row, col_title, "baseline operation undefined; blanked", || format!("baseline {label} undefined for baseline={b}"));
        }
    }
}

fn apply_baseline_cell(
    cell: &mut Cell,
    b_opt: Option<f64>,
    operation: BaselineOperation,
    row: usize,
    col_title: &str,
    warnings: &mut WarningAggregator,
) {
    apply_baseline_transform(cell, b_opt, row, col_title, "cell", warnings, |v, b| apply_baseline_op(v, b, operation));
}

fn apply_baseline_spread_cell(
    cell: &mut Cell,
    b_opt: Option<f64>,
    operation: BaselineOperation,
    row: usize,
    col_title: &str,
    warnings: &mut WarningAggregator,
) {
    apply_baseline_transform(cell, b_opt, row, col_title, "spread", warnings, |s, b| baseline_spread_scale(b, operation).map(|sc| s * sc));
}

pub(crate) fn apply_baseline_op(v: f64, b: f64, op: BaselineOperation) -> Option<f64> {
    if !v.is_finite() || !b.is_finite() {
        return None;
    }
    let out = match op {
        BaselineOperation::Difference => v - b,
        BaselineOperation::Add => v + b,
        BaselineOperation::Multiply => v * b,
        BaselineOperation::Ratio => (b != 0.0).then_some(v / b)?,
        BaselineOperation::PercentChange | BaselineOperation::FractionalChange => {
            if b == 0.0 {
                return None;
            }
            let diff = v - b;
            let frac = if diff.is_finite() { diff / b } else { v / b - 1.0 };
            if op == BaselineOperation::PercentChange { frac * 100.0 } else { frac }
        }
    };
    out.is_finite().then_some(out)
}

fn baseline_spread_scale(b: f64, op: BaselineOperation) -> Option<f64> {
    if !b.is_finite() {
        return None;
    }
    let sc = match op {
        BaselineOperation::Difference | BaselineOperation::Add => 1.0,
        BaselineOperation::Multiply => b.abs(),
        BaselineOperation::Ratio | BaselineOperation::FractionalChange => (b != 0.0).then(|| 1.0 / b.abs())?,
        BaselineOperation::PercentChange => (b != 0.0).then(|| 100.0 / b.abs())?,
    };
    sc.is_finite().then_some(sc)
}

//! Row decimation, sliding-window aggregation, and min/max envelope downsampling (`PruneRows`).

use std::collections::{BTreeSet, HashSet};

use curvebook_doc::{
    Cell, CellCoord, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, GroupedTable, MultipleVariablesTable, NestedGroupColumn, NestedTable,
    PartsOfWholeTable, ResultCell, SheetId, SubcolumnMode, SummarizedPoint, SurvivalTable, TableArchetype, TableKind, VariableColumn, VariableRole,
    VariableSource, XColumnMode, XyTable, validate_cell_grid,
};
use curvebook_math::sum;

use super::{TransformContext, TransformOutput, build_summary_tab, resolve_selected_columns, snapshot_calculated_variables};
use crate::error::TransformError;
use crate::sheet_helpers::remap_rows;

/// Decimation strategy for [`execute_prune`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PruneMethod {
    /// Retain every `k`-th row (`k >= 1`) without averaging intermediate rows.
    EveryNth(usize),
    /// Select approximately `target_points` rows spaced uniformly in `log10(X)` across strictly positive *X* coordinates.
    LogarithmicSpacing {
        /// Desired approximate number of retained *X* grid points (`>= 2`).
        target_points: usize,
    },
    /// Partition rows into consecutive windows of width `k` (`k >= 1`) and emit the mean *X* and *Y* per window.
    AverageBins(usize),
    /// Partition rows into consecutive windows of width `k` (`k >= 1`) and retain both the minimum-*Y* and maximum-*Y* envelope points per bin (preserving sharp peaks during downsampling).
    MinMaxBins(usize),
}

/// Decimate or bin rows of a [`DataSheet`] according to [`PruneMethod`].
pub fn execute_prune(source: &DataSheet, method: PruneMethod, ctx: &TransformContext<'_>) -> Result<TransformOutput, TransformError> {
    source.archetype.validate()?;
    let row_count = source.archetype.row_count();
    let (id, title) = ctx.derived_ids(source, "prune", "Pruned");

    let (out, kept_rows, warnings) = match method {
        PruneMethod::EveryNth(k) => {
            if k == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("EveryNth step k must be >= 1") });
            }
            let idxs: Vec<usize> = (0..row_count).step_by(k).collect();
            let mut out = clone_sheet_subset_rows(source, SheetId::new(id), title, &idxs)?;
            snapshot_calculated_variables(&mut out.archetype);
            out.prune_stale_exclusion_notes();
            (out, idxs.len(), Vec::new())
        }
        PruneMethod::LogarithmicSpacing { target_points } => {
            if target_points == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("LogarithmicSpacing target_points must be >= 1") });
            }
            let idxs = select_log_spaced_indices(&source.archetype, target_points)?;
            let mut out = clone_sheet_subset_rows(source, SheetId::new(id), title, &idxs)?;
            snapshot_calculated_variables(&mut out.archetype);
            out.prune_stale_exclusion_notes();
            (out, idxs.len(), Vec::new())
        }
        PruneMethod::AverageBins(k) => {
            if k == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("AverageBins width k must be >= 1") });
            }
            let mut out = source.clone();
            out.id = SheetId::new(id);
            out.title = title;
            out.frozen = false;
            out.linked_regions.clear();
            let (kept_rows, warnings) = average_bins_archetype(&mut out.archetype, k)?;
            remap_binned_exclusion_notes(&mut out, k);
            out.plate_well_origins.clear();
            // A bin has no single source row, so per-row labels, X errors and cell attributes go.
            out.update_format_metadata(|fmt| fmt.clear_row_values(true));
            (out, kept_rows, warnings)
        }
        PruneMethod::MinMaxBins(k) => {
            if k == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("MinMaxBins width k must be >= 1") });
            }
            let idxs = select_minmax_bin_indices(&source.archetype, k, &ctx.selected_data_sets)?;
            let mut out = clone_sheet_subset_rows(source, SheetId::new(id), title, &idxs)?;
            snapshot_calculated_variables(&mut out.archetype);
            out.prune_stale_exclusion_notes();
            (out, idxs.len(), Vec::new())
        }
    };

    out.validate()?;

    let summary_tab = build_summary_tab(
        "Prune summary",
        vec![
            ("Original rows", ResultCell::Number { value: row_count as f64, prefix: None, units: None }),
            ("Kept rows", ResultCell::Number { value: kept_rows as f64, prefix: None, units: None }),
        ],
        warnings.clone(),
    );

    Ok(TransformOutput { data_sheet: out, summary_tab, scalars: Vec::new(), warnings })
}

fn remap_binned_exclusion_notes(sheet: &mut DataSheet, k: usize) {
    if sheet.exclusion_notes.is_empty() {
        return;
    }
    let mut seen: HashSet<CellCoord> = HashSet::new();
    let mut mapped = Vec::with_capacity(sheet.exclusion_notes.len());
    let mut notes = std::mem::take(&mut sheet.exclusion_notes);
    notes.sort_by_key(|n| n.coord);
    for mut note in notes {
        note.coord.row /= k;
        if seen.insert(note.coord) {
            mapped.push(note);
        }
    }
    sheet.exclusion_notes = mapped;
    sheet.prune_stale_exclusion_notes();
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn select_log_spaced_indices(arch: &TableArchetype, target_points: usize) -> Result<Vec<usize>, TransformError> {
    let n = arch.row_count();
    if n <= target_points || n <= 1 {
        return Ok((0..n).collect());
    }
    if target_points == 1 {
        return Ok(vec![0]);
    }

    if let TableArchetype::Xy(xy) = arch {
        let mut xs: Vec<(usize, f64)> = Vec::with_capacity(n);
        for r in 0..n {
            if let Some(x) = xy.x_summary_at(r)?
                && x.is_finite()
                && x > 0.0
            {
                xs.push((r, x.ln()));
            }
        }
        xs.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        if let (Some(&(_, log_min)), Some(&(_, log_max))) = (xs.first(), xs.last())
            && xs.len() >= 2
            && log_max > log_min
        {
            let mut selected = BTreeSet::new();
            for step in 0..target_points {
                let target_ln = log_min + ((step as f64) / ((target_points - 1) as f64)) * (log_max - log_min);
                let pos = xs.partition_point(|&(_, lx)| lx < target_ln);
                let best_r = match (pos.checked_sub(1).and_then(|i| xs.get(i)), xs.get(pos)) {
                    (Some(&(r_lo, l_lo)), Some(&(r_hi, l_hi))) => {
                        if (target_ln - l_lo) <= (l_hi - target_ln) {
                            r_lo
                        } else {
                            r_hi
                        }
                    }
                    (Some(&(r_lo, _)), None) => r_lo,
                    (None, Some(&(r_hi, _))) => r_hi,
                    (None, None) => continue,
                };
                selected.insert(best_r);
            }
            return Ok(selected.into_iter().collect());
        }
    }

    let mut out = BTreeSet::new();
    for step in 0..target_points {
        let frac = (step as f64) / ((target_points - 1) as f64);
        let log_pos = ((n as f64).powf(frac) - 1.0).round() as usize;
        out.insert(log_pos.min(n - 1));
    }
    Ok(out.into_iter().collect())
}

fn resolve_minmax_column(arch: &TableArchetype, selected_data_sets: &[usize]) -> Result<Option<usize>, TransformError> {
    let col_count = arch.column_count();
    let candidates = if selected_data_sets.is_empty() {
        (0..col_count).collect::<Vec<_>>()
    } else {
        resolve_selected_columns(col_count, selected_data_sets, &[])?
    };
    let n = arch.row_count();
    for &col in &candidates {
        if (0..n).any(|r| row_scalar_for_column(arch, col, r).is_some()) {
            return Ok(Some(col));
        }
    }
    Ok(candidates.first().copied())
}

fn select_minmax_bin_indices(arch: &TableArchetype, bin_width: usize, selected_data_sets: &[usize]) -> Result<Vec<usize>, TransformError> {
    let n = arch.row_count();
    let target_col = resolve_minmax_column(arch, selected_data_sets)?;
    let mut out = Vec::new();
    let mut start = 0;
    while start < n {
        let end = (start + bin_width).min(n);
        let mut min_pair: Option<(usize, f64)> = None;
        let mut max_pair: Option<(usize, f64)> = None;
        if let Some(col) = target_col {
            for r in start..end {
                let Some(v) = row_scalar_for_column(arch, col, r) else {
                    continue;
                };
                if min_pair.is_none_or(|(_, cur)| v < cur) {
                    min_pair = Some((r, v));
                }
                if max_pair.is_none_or(|(_, cur)| v > cur) {
                    max_pair = Some((r, v));
                }
            }
        }
        match (min_pair, max_pair) {
            (Some((r_min, _)), Some((r_max, _))) => {
                if r_min == r_max {
                    out.push(r_min);
                } else if r_min < r_max {
                    out.push(r_min);
                    out.push(r_max);
                } else {
                    out.push(r_max);
                    out.push(r_min);
                }
            }
            _ => out.push(start),
        }
        start = end;
    }
    Ok(out)
}

pub(super) fn dataset_row_active_scalar(data_sets: &[DataSetColumn], col: usize, row: usize, mode: SubcolumnMode) -> Option<f64> {
    let subs = data_sets.get(col)?.cells.get(row)?;
    if mode.is_pre_summarized() || mode == SubcolumnMode::Single {
        subs.first()?.active_number()
    } else {
        let active: Vec<f64> = subs.iter().filter_map(Cell::active_number).collect();
        sum::mean(&active).ok()
    }
}

pub(super) fn dataset_row_has_active(data_sets: &[DataSetColumn], col: usize, row: usize, mode: SubcolumnMode) -> bool {
    let Some(subs) = data_sets.get(col).and_then(|d| d.cells.get(row)) else {
        return false;
    };
    if mode.is_pre_summarized() {
        subs.first().is_some_and(|c| !c.excluded && !c.is_empty())
    } else {
        subs.iter().any(|c| !c.excluded && !c.is_empty())
    }
}

fn row_scalar_for_column(arch: &TableArchetype, col: usize, row: usize) -> Option<f64> {
    match arch {
        TableArchetype::Xy(t) => dataset_row_active_scalar(&t.data_sets, col, row, t.y_subcolumn_mode),
        TableArchetype::Column(t) => dataset_row_active_scalar(&t.data_sets, col, row, t.subcolumn_mode),
        TableArchetype::Grouped(t) => dataset_row_active_scalar(&t.data_sets, col, row, t.subcolumn_mode),
        TableArchetype::Contingency(t) => t.data_sets.get(col)?.cells.get(row)?.first()?.active_number(),
        TableArchetype::Survival(t) => t.cohorts.get(col)?.cells.get(row)?.first()?.active_number(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col)?.cells.get(row)?.first()?.active_number(),
        TableArchetype::MultipleVariables(mv) => mv.variables.get(col)?.cells.get(row)?.active_number(),
        TableArchetype::Nested(t) => {
            let active: Vec<f64> = t.groups.get(col)?.cells.get(row)?.iter().filter_map(Cell::active_number).collect();
            sum::mean(&active).ok()
        }
    }
}

fn average_bins_archetype(arch: &mut TableArchetype, k: usize) -> Result<(usize, Vec<String>), TransformError> {
    if matches!(arch, TableArchetype::Survival(_) | TableArchetype::Contingency(_)) {
        return Err(TransformError::IncompatibleTable { operation: "PruneRows (AverageBins)", kind: arch.kind() });
    }
    let n = arch.row_count();
    let mut warnings = Vec::new();
    if n == 0 {
        return Ok((0, warnings));
    }
    let bin_count = n.div_ceil(k);
    match arch {
        TableArchetype::Xy(t) => {
            let x_mode = match &t.x_mode {
                XColumnMode::Numbers { subcolumn_mode } => *subcolumn_mode,
                _ => {
                    validate_cell_grid(bin_count, t.data_sets.len(), t.y_subcolumn_mode.subcolumn_count(), 1)?;
                    let mut warned_mixed = false;
                    let mut warned_text_conflict = false;
                    let mut binned_x = Vec::with_capacity(bin_count);
                    let mut start = 0;
                    while start < n {
                        let end = (start + k).min(n);
                        let chunk: Vec<Vec<Cell>> = (start..end).map(|r| vec![t.materialized_x_cell_at(r)]).collect();
                        binned_x.push(vec![average_single_bin_subcol(
                            &chunk,
                            0,
                            &t.x_title,
                            &mut warned_mixed,
                            &mut warned_text_conflict,
                            &mut warnings,
                        )]);
                        start = end;
                    }
                    t.x_cells = binned_x.into();
                    t.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
                    t.row_titles = bin_titles(&t.row_titles, k);
                    for ds in &mut t.data_sets {
                        ds.cells = average_cell_grid_bins_with_mode(&ds.cells, k, t.y_subcolumn_mode, &ds.title, &mut warnings).into();
                    }
                    return Ok((bin_count, warnings));
                }
            };
            t.x_cells = average_cell_grid_bins_with_mode(&t.x_cells, k, x_mode, &t.x_title, &mut warnings).into();
            t.row_titles = bin_titles(&t.row_titles, k);
            for ds in &mut t.data_sets {
                ds.cells = average_cell_grid_bins_with_mode(&ds.cells, k, t.y_subcolumn_mode, &ds.title, &mut warnings).into();
            }
        }
        TableArchetype::Column(t) => {
            t.row_titles = bin_titles(&t.row_titles, k);
            for ds in &mut t.data_sets {
                ds.cells = average_cell_grid_bins_with_mode(&ds.cells, k, t.subcolumn_mode, &ds.title, &mut warnings).into();
            }
        }
        TableArchetype::Grouped(t) => {
            t.row_titles = bin_titles(&t.row_titles, k);
            if let Some(spacing) = &mut t.row_numeric_spacing {
                *spacing = spacing
                    .chunks(k)
                    .map(|chunk| {
                        let nums: Vec<f64> = chunk.iter().filter_map(|v| v.filter(|x| x.is_finite())).collect();
                        sum::mean(&nums).ok()
                    })
                    .collect();
            }
            for ds in &mut t.data_sets {
                ds.cells = average_cell_grid_bins_with_mode(&ds.cells, k, t.subcolumn_mode, &ds.title, &mut warnings).into();
            }
        }
        TableArchetype::Contingency(_) => {
            return Err(TransformError::IncompatibleTable { operation: "PruneRows (AverageBins)", kind: TableKind::Contingency });
        }
        TableArchetype::PartsOfWhole(t) => {
            t.slice_labels = bin_titles(&t.slice_labels, k);
            for ds in &mut t.data_sets {
                ds.cells = average_cell_grid_bins_with_mode(&ds.cells, k, SubcolumnMode::Single, &ds.title, &mut warnings).into();
            }
        }
        TableArchetype::Survival(_) => {
            return Err(TransformError::IncompatibleTable { operation: "PruneRows (AverageBins)", kind: TableKind::Survival });
        }
        TableArchetype::MultipleVariables(mv) => {
            mv.row_titles = bin_titles(&mv.row_titles, k);
            for var in &mut mv.variables {
                if matches!(var.source, VariableSource::Calculated { .. }) || var.role == VariableRole::Calculated {
                    var.source = VariableSource::Entered;
                    var.role = VariableRole::Continuous;
                    var.role_inferred = true;
                }
                let grid: Vec<Vec<Cell>> = var.cells.iter().map(|c| vec![c.clone()]).collect();
                var.cells = average_cell_grid_bins_with_mode(&grid, k, SubcolumnMode::Single, &var.title, &mut warnings)
                    .into_iter()
                    .map(|r| r.into_iter().next().unwrap_or_default())
                    .collect();
                var.refresh_inferred_role();
            }
        }
        TableArchetype::Nested(t) => {
            t.row_titles = bin_titles(&t.row_titles, k);
            for grp in &mut t.groups {
                grp.cells = average_cell_grid_bins_with_mode(&grp.cells, k, SubcolumnMode::Single, &grp.title, &mut warnings).into();
            }
        }
    }
    Ok((bin_count, warnings))
}

fn bin_titles(titles: &[String], k: usize) -> Vec<String> {
    titles.chunks(k).map(|chunk| chunk.first().cloned().unwrap_or_default()).collect()
}

fn pooled_parametric_moments(points: &[SummarizedPoint]) -> Option<(f64, f64, f64)> {
    let n_vals: Vec<f64> = points.iter().map(|p| p.n).collect();
    let n_tot = sum::sum(&n_vals);
    if n_tot <= 0.0 || !n_tot.is_finite() {
        return None;
    }

    let max_abs_mean = points.iter().map(|p| p.mean.abs()).fold(0.0_f64, f64::max);
    let mean_p = if max_abs_mean == 0.0 {
        0.0
    } else {
        let weighted_terms: Vec<f64> = points.iter().map(|p| (p.n / n_tot) * (p.mean / max_abs_mean)).collect();
        sum::sum(&weighted_terms) * max_abs_mean
    };
    if !mean_p.is_finite() {
        return None;
    }

    let sd_p = if n_tot <= 1.0 {
        0.0
    } else {
        let df = n_tot - 1.0;
        let diff_overflows = points.iter().any(|p| !(p.mean - mean_p).is_finite());
        let sd_scale = if diff_overflows {
            max_abs_mean
        } else {
            let max_diff = points.iter().map(|p| (p.mean - mean_p).abs()).fold(0.0_f64, f64::max);
            let max_within_rms = points.iter().map(|p| p.sd.abs() * (p.df_within.max(0.0) / df).sqrt()).fold(0.0_f64, f64::max);
            max_diff.max(max_within_rms)
        };
        if sd_scale == 0.0 {
            0.0
        } else {
            let mut scaled_terms = Vec::with_capacity(points.len() * 2);
            for pt in points {
                let d_scaled = if diff_overflows { (pt.mean / sd_scale) - (mean_p / sd_scale) } else { (pt.mean - mean_p) / sd_scale };
                scaled_terms.push((pt.n / df) * d_scaled * d_scaled);
                let w_scaled = (pt.sd.abs() / sd_scale) * (pt.df_within.max(0.0) / df).sqrt();
                scaled_terms.push(w_scaled * w_scaled);
            }
            sd_scale * sum::sum(&scaled_terms).max(0.0).sqrt()
        }
    };
    if !sd_p.is_finite() {
        return None;
    }
    Some((mean_p, sd_p, n_tot))
}

fn pool_parametric_bin(
    chunk: &[Vec<Cell>],
    mode: SubcolumnMode,
    subcols: usize,
    col_label: &str,
    warned_incomplete: &mut bool,
    warnings: &mut Vec<String>,
) -> Vec<Cell> {
    let active_rows: Vec<&[Cell]> = chunk.iter().filter_map(|row| row.first().and_then(Cell::active_number).map(|_| row.as_slice())).collect();
    if active_rows.is_empty() {
        return vec![Cell::empty(); subcols];
    }

    let mut points = Vec::with_capacity(active_rows.len());
    for row in &active_rows {
        match SummarizedPoint::reconstruct(mode, row) {
            Ok(Some(pt)) => points.push(pt),
            _ => {
                if !*warned_incomplete {
                    warnings.push(format!(
                        "could not pool incomplete pre-summarized {mode:?} rows in `{col_label}`; averaged primary means and cleared spread/N subcolumns"
                    ));
                    *warned_incomplete = true;
                }
                let means: Vec<f64> = active_rows.iter().filter_map(|r| r.first().and_then(Cell::active_number)).collect();
                let mut out = vec![Cell::empty(); subcols];
                if let Ok(avg) = sum::mean(&means)
                    && let Some(slot) = out.first_mut()
                {
                    *slot = Cell::number(avg);
                }
                return out;
            }
        }
    }

    let Some((mean_p, sd_p, n_tot)) = pooled_parametric_moments(&points) else {
        if !*warned_incomplete {
            warnings.push(format!("pooled parametric moments overflowed finite f64 range in `{col_label}`; cleared binned summary row"));
            *warned_incomplete = true;
        }
        return vec![Cell::empty(); subcols];
    };

    let spread_cell = match mode {
        SubcolumnMode::MeanSdN => Cell::number(sd_p),
        SubcolumnMode::MeanSemN => Cell::number(sd_p / n_tot.sqrt()),
        SubcolumnMode::MeanCvN => {
            if mean_p.abs() > 0.0 {
                let cv = (sd_p / mean_p.abs()) * 100.0;
                if cv.is_finite() {
                    Cell::number(cv)
                } else {
                    if !*warned_incomplete {
                        warnings.push(format!("pooled %CV overflowed in `{col_label}`; %CV subcolumn left empty"));
                        *warned_incomplete = true;
                    }
                    Cell::empty()
                }
            } else if sd_p == 0.0 {
                Cell::number(0.0)
            } else {
                if !*warned_incomplete {
                    warnings.push(format!("pooled mean is zero in `{col_label}`; %CV subcolumn is undefined and left empty"));
                    *warned_incomplete = true;
                }
                Cell::empty()
            }
        }
        _ => Cell::empty(),
    };

    vec![Cell::number(mean_p), spread_cell, Cell::number(n_tot)]
}

fn average_cell_grid_bins_with_mode(
    rows: &[Vec<Cell>],
    k: usize,
    mode: SubcolumnMode,
    col_label: &str,
    warnings: &mut Vec<String>,
) -> Vec<Vec<Cell>> {
    let subcols = rows.first().map_or(0, Vec::len);
    if mode.supports_parametric_moments() && subcols == 3 {
        let mut warned_incomplete = false;
        return rows.chunks(k).map(|chunk| pool_parametric_bin(chunk, mode, subcols, col_label, &mut warned_incomplete, warnings)).collect();
    }
    if mode.is_pre_summarized() {
        warnings.push(format!(
            "cannot pool non-parametric summary mode {mode:?} in `{col_label}`; averaged primary subcolumn 0 and cleared unpoolable interval subcolumns"
        ));
        return rows
            .chunks(k)
            .map(|chunk| {
                let mut out = vec![Cell::empty(); subcols];
                let nums: Vec<f64> = chunk.iter().filter_map(|r| r.first().and_then(Cell::active_number)).collect();
                if let Ok(avg) = sum::mean(&nums)
                    && let Some(slot) = out.first_mut()
                {
                    *slot = Cell::number(avg);
                }
                out
            })
            .collect();
    }

    let mut warned_mixed = false;
    let mut warned_text_conflict = false;
    rows.chunks(k)
        .map(|chunk| {
            (0..subcols).map(|s| average_single_bin_subcol(chunk, s, col_label, &mut warned_mixed, &mut warned_text_conflict, warnings)).collect()
        })
        .collect()
}

fn average_single_bin_subcol(
    chunk: &[Vec<Cell>],
    subcol: usize,
    col_label: &str,
    warned_mixed: &mut bool,
    warned_text_conflict: &mut bool,
    warnings: &mut Vec<String>,
) -> Cell {
    let nums: Vec<f64> = chunk.iter().filter_map(|r| r.get(subcol).and_then(Cell::active_number)).collect();
    let texts: Vec<&str> = chunk.iter().filter_map(|r| r.get(subcol).and_then(Cell::active_text)).collect();
    if !nums.is_empty() {
        if !texts.is_empty() && !*warned_mixed {
            warnings.push(format!("column `{col_label}` contains mixed text and numeric cells in binned rows; ignored text values"));
            *warned_mixed = true;
        }
        return sum::mean(&nums).map_or_else(|_| Cell::empty(), Cell::number);
    }
    if let Some(&first_text) = texts.first() {
        if texts.iter().all(|&t| t == first_text) {
            return Cell::text(first_text);
        }
        if !*warned_text_conflict {
            warnings.push(format!("column `{col_label}` contains conflicting non-numeric/text values in binned rows; cleared ambiguous binned cell"));
            *warned_text_conflict = true;
        }
        return Cell::empty();
    }
    fallback_excluded_bin_cell(chunk, subcol)
}

fn fallback_excluded_bin_cell(chunk: &[Vec<Cell>], subcol: usize) -> Cell {
    let excl_nums: Vec<f64> = chunk.iter().filter_map(|r| r.get(subcol)).filter(|c| c.excluded).filter_map(|c| c.value.finite_f64()).collect();
    if !excl_nums.is_empty() {
        return sum::mean(&excl_nums).map_or_else(|_| Cell::empty(), Cell::excluded_number);
    }
    let excl_texts: Vec<&str> = chunk
        .iter()
        .filter_map(|r| r.get(subcol))
        .filter(|c| c.excluded)
        .filter_map(|c| match &c.value {
            curvebook_doc::CellValue::Text(s) if !s.trim().is_empty() => Some(s.as_str()),
            _ => None,
        })
        .collect();
    if let Some(&first_text) = excl_texts.first()
        && excl_texts.iter().all(|&t| t == first_text)
    {
        return Cell::excluded_text(first_text);
    }
    Cell::empty()
}

fn subset_dataset_column(ds: &DataSetColumn, indices: &[usize]) -> DataSetColumn {
    DataSetColumn {
        title: ds.title.clone(),
        subcolumn_titles: ds.subcolumn_titles.clone(),
        display_decimals: ds.display_decimals,
        cells: indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect(),
    }
}

pub(crate) fn subset_archetype_rows(arch: &TableArchetype, indices: &[usize]) -> Result<TableArchetype, TransformError> {
    match arch {
        TableArchetype::Xy(t) => {
            let (x_mode, x_cells) = if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) {
                let rows = t.row_count();
                let kept_rows = indices.iter().filter(|&&r| r < rows).count();
                validate_cell_grid(kept_rows, t.data_sets.len(), t.y_subcolumn_mode.subcolumn_count(), 1)?;
                let mat: Vec<Vec<Cell>> = indices.iter().filter(|&&r| r < rows).map(|&r| vec![t.materialized_x_cell_at(r)]).collect();
                (XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, mat.into())
            } else {
                (t.x_mode.clone(), indices.iter().filter_map(|&r| t.x_cells.get(r).cloned()).collect())
            };
            Ok(TableArchetype::Xy(XyTable {
                x_title: t.x_title.clone(),
                x_subcolumn_titles: t.x_subcolumn_titles.clone(),
                x_display_decimals: t.x_display_decimals,
                x_mode,
                x_cells,
                row_titles: retain_strings(&t.row_titles, indices),
                row_titles_expanded: t.row_titles_expanded,
                y_subcolumn_mode: t.y_subcolumn_mode,
                data_sets: t.data_sets.iter().map(|ds| subset_dataset_column(ds, indices)).collect(),
            }))
        }
        TableArchetype::Column(t) => Ok(TableArchetype::Column(ColumnTable {
            design_hint: t.design_hint,
            subcolumn_mode: t.subcolumn_mode,
            row_titles: retain_strings(&t.row_titles, indices),
            row_titles_expanded: t.row_titles_expanded,
            data_sets: t.data_sets.iter().map(|ds| subset_dataset_column(ds, indices)).collect(),
        })),
        TableArchetype::Grouped(t) => Ok(TableArchetype::Grouped(GroupedTable {
            row_factor_title: t.row_factor_title.clone(),
            column_factor_title: t.column_factor_title.clone(),
            row_titles: retain_strings(&t.row_titles, indices),
            row_numeric_spacing: t.row_numeric_spacing.as_ref().map(|spacing| indices.iter().map(|&r| spacing.get(r).copied().flatten()).collect()),
            subcolumn_mode: t.subcolumn_mode,
            replicate_stacking: t.replicate_stacking,
            three_way_grouping: t.three_way_grouping.clone(),
            data_sets: t.data_sets.iter().map(|ds| subset_dataset_column(ds, indices)).collect(),
        })),
        TableArchetype::Contingency(t) => Ok(TableArchetype::Contingency(ContingencyTable {
            row_factor_title: t.row_factor_title.clone(),
            column_factor_title: t.column_factor_title.clone(),
            row_titles: retain_strings(&t.row_titles, indices),
            data_sets: t.data_sets.iter().map(|ds| subset_dataset_column(ds, indices)).collect(),
        })),
        TableArchetype::Survival(t) => Ok(TableArchetype::Survival(SurvivalTable {
            time_title: t.time_title.clone(),
            times: indices.iter().filter_map(|&r| t.times.get(r).cloned()).collect(),
            event_code: t.event_code,
            censored_code: t.censored_code,
            row_titles: retain_strings(&t.row_titles, indices),
            row_titles_expanded: t.row_titles_expanded,
            cohorts: t.cohorts.iter().map(|ds| subset_dataset_column(ds, indices)).collect(),
        })),
        TableArchetype::PartsOfWhole(t) => Ok(TableArchetype::PartsOfWhole(PartsOfWholeTable {
            slice_labels: retain_strings(&t.slice_labels, indices),
            data_sets: t.data_sets.iter().map(|ds| subset_dataset_column(ds, indices)).collect(),
        })),
        TableArchetype::MultipleVariables(mv) => Ok(TableArchetype::MultipleVariables(MultipleVariablesTable {
            row_titles: retain_strings(&mv.row_titles, indices),
            row_titles_expanded: mv.row_titles_expanded,
            variables: mv
                .variables
                .iter()
                .map(|var| VariableColumn {
                    title: var.title.clone(),
                    role: var.role,
                    role_inferred: var.role_inferred,
                    source: var.source.clone(),
                    level_order: var.level_order.clone(),
                    display_decimals: var.display_decimals,
                    cells: indices.iter().filter_map(|&r| var.cells.get(r).cloned()).collect(),
                })
                .collect(),
        })),
        TableArchetype::Nested(t) => Ok(TableArchetype::Nested(NestedTable {
            row_titles: retain_strings(&t.row_titles, indices),
            row_titles_expanded: t.row_titles_expanded,
            groups: t
                .groups
                .iter()
                .map(|grp| NestedGroupColumn {
                    title: grp.title.clone(),
                    subcolumn_titles: grp.subcolumn_titles.clone(),
                    cells: indices.iter().filter_map(|&r| grp.cells.get(r).cloned()).collect(),
                })
                .collect(),
        })),
    }
}

pub(crate) fn clone_sheet_subset_rows(source: &DataSheet, id: SheetId, title: String, indices: &[usize]) -> Result<DataSheet, TransformError> {
    let archetype = subset_archetype_rows(&source.archetype, indices)?;
    let mut out = DataSheet::new(id, title, archetype)?;
    out.frozen = false;
    out.info_sheet_id = source.info_sheet_id.clone();
    out.floating_notes = source.floating_notes.clone();
    out.color_tag = source.color_tag;
    out.exclusion_notes = remap_rows(&source.exclusion_notes, indices);
    out.plate_well_origins = remap_rows(&source.plate_well_origins, indices);
    out.format_metadata = source.format_metadata.clone();
    out.update_format_metadata(|fmt| fmt.select_rows(indices));
    out.prune_stale_cell_metadata();
    Ok(out)
}

pub(crate) fn try_retain_rows(arch: &mut TableArchetype, indices: &[usize]) -> Result<(), TransformError> {
    if let TableArchetype::Xy(t) = arch
        && matches!(t.x_mode, XColumnMode::GeneratedSequence { .. })
    {
        let rows = t.row_count();
        let kept_rows = indices.iter().filter(|&&r| r < rows).count();
        validate_cell_grid(kept_rows, t.data_sets.len(), t.y_subcolumn_mode.subcolumn_count(), 1)?;
    }
    retain_rows(arch, indices);
    Ok(())
}

fn retain_strings_in_place(items: &mut Vec<String>, indices: &[usize]) {
    if indices.windows(2).all(|w| matches!(w, [a, b] if a < b)) {
        let mut out = Vec::with_capacity(indices.len());
        for &r in indices {
            out.push(items.get_mut(r).map(std::mem::take).unwrap_or_default());
        }
        *items = out;
    } else {
        *items = retain_strings(items, indices);
    }
}

pub(crate) fn retain_rows(arch: &mut TableArchetype, indices: &[usize]) {
    match arch {
        TableArchetype::Xy(t) => {
            if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) {
                let rows = t.row_count();
                let mat: Vec<Vec<Cell>> = indices.iter().filter(|&&r| r < rows).map(|&r| vec![t.materialized_x_cell_at(r)]).collect();
                t.x_cells = mat.into();
                t.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
            } else {
                t.x_cells = indices.iter().filter_map(|&r| t.x_cells.get(r).cloned()).collect();
            }
            retain_strings_in_place(&mut t.row_titles, indices);
            for ds in &mut t.data_sets {
                ds.cells = indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::Column(t) => {
            retain_strings_in_place(&mut t.row_titles, indices);
            for ds in &mut t.data_sets {
                ds.cells = indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::Grouped(t) => {
            retain_strings_in_place(&mut t.row_titles, indices);
            if let Some(spacing) = &mut t.row_numeric_spacing {
                *spacing = indices.iter().map(|&r| spacing.get(r).copied().flatten()).collect();
            }
            for ds in &mut t.data_sets {
                ds.cells = indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::Contingency(t) => {
            retain_strings_in_place(&mut t.row_titles, indices);
            for ds in &mut t.data_sets {
                ds.cells = indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::Survival(t) => {
            t.times = indices.iter().filter_map(|&r| t.times.get(r).cloned()).collect();
            retain_strings_in_place(&mut t.row_titles, indices);
            for ds in &mut t.cohorts {
                ds.cells = indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            retain_strings_in_place(&mut t.slice_labels, indices);
            for ds in &mut t.data_sets {
                ds.cells = indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            retain_strings_in_place(&mut mv.row_titles, indices);
            for var in &mut mv.variables {
                var.cells = indices.iter().filter_map(|&r| var.cells.get(r).cloned()).collect();
            }
        }
        TableArchetype::Nested(t) => {
            retain_strings_in_place(&mut t.row_titles, indices);
            for grp in &mut t.groups {
                grp.cells = indices.iter().filter_map(|&r| grp.cells.get(r).cloned()).collect();
            }
        }
    }
}

fn retain_strings(items: &[String], indices: &[usize]) -> Vec<String> {
    indices.iter().map(|&r| items.get(r).cloned().unwrap_or_default()).collect()
}

#[cfg(test)]
mod tests {
    use super::{PruneMethod, execute_prune};
    use crate::ops::TransformContext;
    use curvebook_doc::{
        Cell, DataSheet, MultipleVariablesTable, SubcolumnMode, TableArchetype, TableFormatMetadata, VariableRole, XColumnMode, XyTable,
    };

    #[test]
    fn minmax_bins_skips_label_first_column_and_respects_selected_data_sets() {
        // Label-first MultipleVariables table must find the first numeric column instead of degenerating to EveryNth.
        let mut mv = MultipleVariablesTable::new(2, 6).unwrap();
        mv.variables[0].lock_role(VariableRole::Label);
        mv.variables[1].lock_role(VariableRole::Continuous);
        let vals = [5.0, 1.0, 9.0, 5.0, 8.0, 2.0];
        for (r, &v) in vals.iter().enumerate() {
            mv.variables[0].cells[r] = Cell::text(format!("L{r}"));
            mv.variables[1].cells[r] = Cell::number(v);
        }
        let mv_sheet = DataSheet::new("mv-mm", "MV", TableArchetype::MultipleVariables(mv)).unwrap();
        let out = execute_prune(&mv_sheet, PruneMethod::MinMaxBins(3), &TransformContext::default()).unwrap();
        let TableArchetype::MultipleVariables(out_mv) = &out.data_sheet.archetype else { panic!("expected MV") };
        let kept: Vec<f64> = out_mv.variables[1].cells.iter().filter_map(Cell::active_number).collect();
        // Bin 0 [5, 1, 9] -> min=1 (r=1), max=9 (r=2); Bin 1 [5, 8, 2] -> max=8 (r=4), min=2 (r=5).
        assert_eq!(kept, vec![1.0, 9.0, 8.0, 2.0]);

        // Respect ctx.selected_data_sets on multi-series XY table.
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
        for (r, (y0, y1)) in [(1.0, 5.0), (2.0, 100.0), (3.0, -50.0), (4.0, 5.0)].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
            xy.data_sets[0].cells[r][0] = Cell::number(y0);
            xy.data_sets[1].cells[r][0] = Cell::number(y1);
        }
        let xy_sheet = DataSheet::new("xy-mm", "XY", TableArchetype::Xy(xy)).unwrap();
        let ctx = TransformContext { selected_data_sets: vec![1], ..TransformContext::default() };
        let out_xy = execute_prune(&xy_sheet, PruneMethod::MinMaxBins(4), &ctx).unwrap();
        let TableArchetype::Xy(res_xy) = &out_xy.data_sheet.archetype else { panic!("expected XY") };
        let kept_x: Vec<f64> = (0..res_xy.row_count()).filter_map(|r| res_xy.x_value_at(r)).collect();
        // Column 1 has max at row 1 (100.0) and min at row 2 (-50.0).
        assert_eq!(kept_x, vec![1.0, 2.0]);
    }

    #[test]
    fn log_spaced_prune_uses_x_summary_at_for_replicate_x_subcolumns() {
        // RawReplicates(2) X where subcol 0 is empty/excluded must still use x_summary_at(r).
        let mut xy =
            XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::Single, 1, 5).unwrap();
        let xs = [1.0_f64, 10.0, 100.0, 1000.0, 10_000.0];
        for (r, &x) in xs.iter().enumerate() {
            // Put empty/excluded in subcol 0 and the real X in subcol 1!
            xy.set_x_subcell(r, 0, Cell::empty()).unwrap();
            xy.set_x_subcell(r, 1, Cell::number(x)).unwrap();
            xy.data_sets[0].cells[r][0] = Cell::number(r as f64);
        }
        let sheet = DataSheet::new("xy-log-x", "LogX", TableArchetype::Xy(xy)).unwrap();
        let out = execute_prune(&sheet, PruneMethod::LogarithmicSpacing { target_points: 3 }, &TransformContext::default()).unwrap();
        let TableArchetype::Xy(res_xy) = &out.data_sheet.archetype else { panic!("expected XY") };
        let kept_x: Vec<f64> = (0..res_xy.row_count()).filter_map(|r| res_xy.x_summary_at(r).ok().flatten()).collect();
        // Uniform in log10(X) over [1, 1e4] with 3 points -> 1, 100, 10000 (rows 0, 2, 4).
        assert_eq!(kept_x, vec![1.0, 100.0, 10_000.0]);
    }

    #[test]
    fn pruning_a_table_with_imported_format_metadata_keeps_it_on_the_kept_rows() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
        for r in 0..6 {
            xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
            xy.data_sets[0].cells[r][0] = Cell::number(r as f64);
        }
        let mut sheet = DataSheet::new("xy-fmt", "Imported", TableArchetype::Xy(xy)).unwrap();
        sheet.format_metadata = Some(TableFormatMetadata {
            x_error_cells: (0..6).map(|r| Cell::number(f64::from(r) * 0.1)).collect(),
            scientific_columns: vec![0],
            ..TableFormatMetadata::default()
        });

        let binned = execute_prune(&sheet, PruneMethod::AverageBins(3), &TransformContext::default()).unwrap().data_sheet;
        let fmt = binned.format_metadata.unwrap();
        assert!(fmt.x_error_cells.is_empty(), "a bin mean has no single source error");
        assert_eq!(fmt.scientific_columns, vec![0]);

        let thinned = execute_prune(&sheet, PruneMethod::EveryNth(2), &TransformContext::default()).unwrap().data_sheet;
        let kept: Vec<f64> = thinned.format_metadata.unwrap().x_error_cells.iter().filter_map(Cell::active_number).collect();
        assert_eq!(kept, vec![0.0, 2.0 * 0.1, 4.0 * 0.1]);
    }
}

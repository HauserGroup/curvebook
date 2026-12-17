//! `DataSheet` extraction helpers for descriptive and frequency-distribution analyses.

use curvebook_doc::{DataSheet, SubcolumnAggregation, SubcolumnMode, SummarizedPoint, SummaryPointError, TableArchetype, VariableRole};
use curvebook_math::sum::SummaryMoments;

use crate::common::{is_ignored_non_numeric_cell, try_resolve_selected_indices};
use crate::error::StatsError;

/// Raw replicate series extracted from one table dataset/variable, preserving source index and row mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedRawSeries {
    /// Zero-based source dataset or variable column index on the originating `DataSheet`.
    pub data_set_index: usize,
    /// Display title of the dataset or subcolumn.
    pub label: String,
    /// Active finite numeric observations extracted in row order.
    pub values: Vec<f64>,
    /// Count of explicitly excluded cells encountered in this series.
    pub excluded_count: usize,
    /// Original 0-based table row index for each active observation in `values`.
    pub row_indices: Vec<usize>,
}

/// Pre-summarized `(Mean, SD/SEM/%CV, N)` series extracted from a summary subcolumn table.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedPooledSeries {
    /// Zero-based source dataset column index on the originating `DataSheet`.
    pub data_set_index: usize,
    /// Display title of the dataset.
    pub label: String,
    /// Reconstructed [`SummarizedPoint`] entries per active row.
    pub points: Vec<SummarizedPoint>,
}

/// Spread-only (`MeanSd` or `MeanSem`) summary rows lacking sample size `N`.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedSpreadOnlySeries {
    /// Zero-based source dataset column index on the originating `DataSheet`.
    pub data_set_index: usize,
    /// Display title of the dataset.
    pub label: String,
    /// Pre-summarized subcolumn mode (`MeanSd` or `MeanSem`).
    pub mode: SubcolumnMode,
    /// `(entered_mean, entered_spread)` pairs from `MeanSd` or `MeanSem` (no sample size `N`).
    pub rows: Vec<(f64, Option<f64>)>,
}

/// Interval or quartile summary rows (`MeanLowHigh`, `UpperLowerLimits`, or `MedianIqr`).
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedIntervalSummarySeries {
    /// Zero-based source dataset column index on the originating `DataSheet`.
    pub data_set_index: usize,
    /// Display title of the dataset.
    pub label: String,
    /// Pre-summarized subcolumn mode.
    pub mode: SubcolumnMode,
    /// `(center, sub1, sub2)` tuples from `MeanLowHigh` (`[Mean, -Error, +Error]`),
    /// `UpperLowerLimits` (`[Mean, Lower, Upper]`), or `MedianIqr` (`[Median, Q1, Q3]`).
    pub rows: Vec<(f64, Option<f64>, Option<f64>)>,
}

/// Extracted descriptive series across raw and pre-summarized subcolumn modes, plus cell accounting.
#[derive(Debug, Clone, PartialEq)]
pub struct DescriptiveSeriesExtraction {
    /// Extracted raw replicate series.
    pub raw: Vec<IndexedRawSeries>,
    /// Extracted pooled `(Mean, Spread, N)` summary series.
    pub pooled: Vec<IndexedPooledSeries>,
    /// Extracted spread-only (`MeanSd` / `MeanSem`) summary series.
    pub no_n_summary: Vec<IndexedSpreadOnlySeries>,
    /// Extracted interval/quartile (`MeanLowHigh` / `UpperLowerLimits` / `MedianIqr`) series.
    pub interval_summary: Vec<IndexedIntervalSummarySeries>,
    /// Per-series counts of ignored non-numeric cells `(series_label, count)`.
    pub ignored_non_numeric: Vec<(String, usize)>,
    /// Total count of excluded cells across all selected series.
    pub total_excluded_cells: usize,
}

impl DescriptiveSeriesExtraction {
    fn empty(total_excluded_cells: usize, ignored_non_numeric: Vec<(String, usize)>) -> Self {
        Self {
            raw: Vec::new(),
            pooled: Vec::new(),
            no_n_summary: Vec::new(),
            interval_summary: Vec::new(),
            ignored_non_numeric,
            total_excluded_cells,
        }
    }
}

fn count_dataset_cell_flags(data_sets: &[curvebook_doc::DataSetColumn], indices: &[usize]) -> (usize, Vec<(String, usize)>) {
    let mut excluded = 0_usize;
    let mut ignored = Vec::new();
    for &idx in indices {
        let ds = &data_sets[idx];
        let mut non_num = 0_usize;
        for row in &ds.cells {
            for c in row {
                if c.excluded {
                    excluded += 1;
                } else if is_ignored_non_numeric_cell(c) {
                    non_num += 1;
                }
            }
        }
        if non_num > 0 {
            ignored.push((ds.title.clone(), non_num));
        }
    }
    (excluded, ignored)
}

fn extract_spread_only_series(
    data_sets: &[curvebook_doc::DataSetColumn],
    indices: &[usize],
    mode: SubcolumnMode,
) -> Result<Vec<IndexedSpreadOnlySeries>, StatsError> {
    let mut out = Vec::new();
    for &idx in indices {
        let ds = &data_sets[idx];
        let mut rows = Vec::new();
        for row in &ds.cells {
            let Some(mean) = row.first().and_then(|c| c.active_number()) else {
                continue;
            };
            let spread = row.get(1).and_then(|c| c.active_number());
            if let Some(s) = spread
                && s < 0.0
            {
                return Err(StatsError::SummaryPoint(SummaryPointError::NegativeSpread { spread: s }));
            }
            rows.push((mean, spread));
        }
        if !rows.is_empty() {
            out.push(IndexedSpreadOnlySeries { data_set_index: idx, label: ds.title.clone(), mode, rows });
        }
    }
    Ok(out)
}

fn extract_interval_summary_series(
    data_sets: &[curvebook_doc::DataSetColumn],
    indices: &[usize],
    mode: SubcolumnMode,
) -> Result<Vec<IndexedIntervalSummarySeries>, StatsError> {
    let mut out = Vec::new();
    for &idx in indices {
        let ds = &data_sets[idx];
        let mut rows = Vec::new();
        for row in &ds.cells {
            let Some(center) = row.first().and_then(|c| c.active_number()) else {
                continue;
            };
            let sub1 = row.get(1).and_then(|c| c.active_number());
            let sub2 = row.get(2).and_then(|c| c.active_number());
            if mode == SubcolumnMode::MeanLowHigh {
                if let Some(down) = sub1
                    && down < 0.0
                {
                    return Err(StatsError::SummaryPoint(SummaryPointError::NegativeSpread { spread: down }));
                }
                if let Some(up) = sub2
                    && up < 0.0
                {
                    return Err(StatsError::SummaryPoint(SummaryPointError::NegativeSpread { spread: up }));
                }
            }
            rows.push((center, sub1, sub2));
        }
        if !rows.is_empty() {
            out.push(IndexedIntervalSummarySeries { data_set_index: idx, label: ds.title.clone(), mode, rows });
        }
    }
    Ok(out)
}

fn collect_single_cell_series<'a>(
    indices: &[usize],
    mut get_col: impl FnMut(usize) -> (&'a str, Box<dyn Iterator<Item = Option<&'a curvebook_doc::Cell>> + 'a>),
) -> DescriptiveSeriesExtraction {
    let mut raw = Vec::new();
    let mut ignored = Vec::new();
    let mut total_excluded_cells = 0_usize;
    for &idx in indices {
        let (title, cells) = get_col(idx);
        let mut vals = Vec::new();
        let mut row_indices = Vec::new();
        let mut ex = 0_usize;
        let mut non_num = 0_usize;
        for (r_idx, cell_opt) in cells.enumerate() {
            if let Some(c) = cell_opt {
                if c.excluded {
                    ex += 1;
                } else if let Some(v) = c.active_number() {
                    vals.push(v);
                    row_indices.push(r_idx);
                } else if is_ignored_non_numeric_cell(c) {
                    non_num += 1;
                }
            }
        }
        total_excluded_cells += ex;
        if non_num > 0 {
            ignored.push((title.to_owned(), non_num));
        }
        if !vals.is_empty() {
            raw.push(IndexedRawSeries { data_set_index: idx, label: title.to_owned(), values: vals, excluded_count: ex, row_indices });
        }
    }
    let mut out = DescriptiveSeriesExtraction::empty(total_excluded_cells, ignored);
    out.raw = raw;
    out
}

fn extract_indexed_series_for_descriptive_mv(
    t: &curvebook_doc::MultipleVariablesTable,
    selected: &[usize],
) -> Result<DescriptiveSeriesExtraction, StatsError> {
    let mut indices = try_resolve_selected_indices(selected, t.variables.len())?;
    if selected.is_empty() {
        indices.retain(|&idx| !matches!(t.variables[idx].role, VariableRole::Categorical | VariableRole::Label));
    }
    Ok(collect_single_cell_series(&indices, |idx| {
        let var = &t.variables[idx];
        (var.title.as_str(), Box::new(var.cells.iter().map(Some)))
    }))
}

fn extract_subcolumn_datasets_for_desc(
    data_sets: &[curvebook_doc::DataSetColumn],
    mode: SubcolumnMode,
    selected: &[usize],
    mut reconstruct_pooled: impl FnMut(usize, usize) -> Result<Option<SummarizedPoint>, SummaryPointError>,
    extract_raw: impl FnOnce(&[usize]) -> DescriptiveSeriesExtraction,
) -> Result<DescriptiveSeriesExtraction, StatsError> {
    let indices = try_resolve_selected_indices(selected, data_sets.len())?;
    if mode.supports_parametric_moments() {
        let mut pooled = Vec::new();
        for &idx in &indices {
            let ds = &data_sets[idx];
            let mut pts = Vec::new();
            for r in 0..ds.row_count() {
                if let Some(pt) = reconstruct_pooled(r, idx)? {
                    pts.push(pt);
                }
            }
            if !pts.is_empty() {
                pooled.push(IndexedPooledSeries { data_set_index: idx, label: ds.title.clone(), points: pts });
            }
        }
        let (total_excluded_cells, ignored_non_numeric) = count_dataset_cell_flags(data_sets, &indices);
        let mut out = DescriptiveSeriesExtraction::empty(total_excluded_cells, ignored_non_numeric);
        out.pooled = pooled;
        return Ok(out);
    }
    if matches!(mode, SubcolumnMode::MeanSd | SubcolumnMode::MeanSem) {
        let no_n_summary = extract_spread_only_series(data_sets, &indices, mode)?;
        let (total_excluded_cells, ignored_non_numeric) = count_dataset_cell_flags(data_sets, &indices);
        let mut out = DescriptiveSeriesExtraction::empty(total_excluded_cells, ignored_non_numeric);
        out.no_n_summary = no_n_summary;
        return Ok(out);
    }
    if matches!(mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
        let interval_summary = extract_interval_summary_series(data_sets, &indices, mode)?;
        let (total_excluded_cells, ignored_non_numeric) = count_dataset_cell_flags(data_sets, &indices);
        let mut out = DescriptiveSeriesExtraction::empty(total_excluded_cells, ignored_non_numeric);
        out.interval_summary = interval_summary;
        return Ok(out);
    }
    Ok(extract_raw(&indices))
}

/// Extract indexed raw or pre-summarized series from `sheet` under the configured [`SubcolumnAggregation`] mode.
pub fn extract_indexed_series_for_descriptive(
    sheet: &DataSheet,
    selected: &[usize],
    aggregation: SubcolumnAggregation,
) -> Result<DescriptiveSeriesExtraction, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(t) => extract_subcolumn_datasets_for_desc(
            &t.data_sets,
            t.subcolumn_mode,
            selected,
            |r, idx| t.summarized_point(r, idx),
            |indices| {
                collect_single_cell_series(indices, |idx| {
                    let ds = &t.data_sets[idx];
                    (ds.title.as_str(), Box::new(ds.cells.iter().map(|row| row.first())))
                })
            },
        ),
        TableArchetype::Xy(t) => extract_subcolumn_datasets_for_desc(
            &t.data_sets,
            t.y_subcolumn_mode,
            selected,
            |r, idx| t.summarized_y_point(r, idx),
            |indices| {
                let (raw, total_excluded_cells, ignored_non_numeric) = aggregate_replicate_datasets(&t.data_sets, indices, aggregation);
                let mut out = DescriptiveSeriesExtraction::empty(total_excluded_cells, ignored_non_numeric);
                out.raw = raw;
                out
            },
        ),
        TableArchetype::Grouped(t) => extract_subcolumn_datasets_for_desc(
            &t.data_sets,
            t.subcolumn_mode,
            selected,
            |r, idx| SummarizedPoint::reconstruct(t.subcolumn_mode, &t.data_sets[idx].cells[r]),
            |indices| {
                let (raw, total_excluded_cells, ignored_non_numeric) = aggregate_replicate_datasets(&t.data_sets, indices, aggregation);
                let mut out = DescriptiveSeriesExtraction::empty(total_excluded_cells, ignored_non_numeric);
                out.raw = raw;
                out
            },
        ),
        TableArchetype::MultipleVariables(t) => extract_indexed_series_for_descriptive_mv(t, selected),
        other => Err(StatsError::IncompatibleTable { analysis: "descriptive statistics", actual: other.kind() }),
    }
}

fn aggregate_replicate_datasets(
    data_sets: &[curvebook_doc::DataSetColumn],
    indices: &[usize],
    aggregation: SubcolumnAggregation,
) -> (Vec<IndexedRawSeries>, usize, Vec<(String, usize)>) {
    let mut out = Vec::new();
    let mut total_excluded_cells = 0_usize;
    let mut ignored = Vec::new();
    for &idx in indices {
        let ds = &data_sets[idx];
        let subs = ds.subcolumn_count();
        match aggregation {
            SubcolumnAggregation::RowMeans => {
                let mut vals = Vec::new();
                let mut row_indices = Vec::new();
                let mut ex = 0_usize;
                let mut non_num = 0_usize;
                for (r_idx, row) in ds.cells.iter().enumerate() {
                    let mut row_vals = Vec::new();
                    for c in row {
                        if c.excluded {
                            ex += 1;
                        } else if let Some(v) = c.active_number() {
                            row_vals.push(v);
                        } else if is_ignored_non_numeric_cell(c) {
                            non_num += 1;
                        }
                    }
                    if let Ok(m) = SummaryMoments::from_slice(&row_vals) {
                        vals.push(m.mean);
                        row_indices.push(r_idx);
                    }
                }
                total_excluded_cells += ex;
                if non_num > 0 {
                    ignored.push((ds.title.clone(), non_num));
                }
                if !vals.is_empty() {
                    out.push(IndexedRawSeries { data_set_index: idx, label: ds.title.clone(), values: vals, excluded_count: ex, row_indices });
                }
            }
            SubcolumnAggregation::PerSubcolumn => {
                for s in 0..subs {
                    let mut vals = Vec::new();
                    let mut row_indices = Vec::new();
                    let mut ex = 0_usize;
                    let mut non_num = 0_usize;
                    for (r_idx, row) in ds.cells.iter().enumerate() {
                        if let Some(c) = row.get(s) {
                            if c.excluded {
                                ex += 1;
                            } else if let Some(v) = c.active_number() {
                                vals.push(v);
                                row_indices.push(r_idx);
                            } else if is_ignored_non_numeric_cell(c) {
                                non_num += 1;
                            }
                        }
                    }
                    let lbl = if subs > 1 { format!("{}:{}", ds.title, s + 1) } else { ds.title.clone() };
                    total_excluded_cells += ex;
                    if non_num > 0 {
                        ignored.push((lbl.clone(), non_num));
                    }
                    if !vals.is_empty() {
                        out.push(IndexedRawSeries { data_set_index: idx, label: lbl, values: vals, excluded_count: ex, row_indices });
                    }
                }
            }
            SubcolumnAggregation::PooledGrandSample => {
                let mut vals = Vec::new();
                let mut row_indices = Vec::new();
                let mut ex = 0_usize;
                let mut non_num = 0_usize;
                for (r_idx, row) in ds.cells.iter().enumerate() {
                    for c in row {
                        if c.excluded {
                            ex += 1;
                        } else if let Some(v) = c.active_number() {
                            vals.push(v);
                            row_indices.push(r_idx);
                        } else if is_ignored_non_numeric_cell(c) {
                            non_num += 1;
                        }
                    }
                }
                total_excluded_cells += ex;
                if non_num > 0 {
                    ignored.push((ds.title.clone(), non_num));
                }
                if !vals.is_empty() {
                    out.push(IndexedRawSeries { data_set_index: idx, label: ds.title.clone(), values: vals, excluded_count: ex, row_indices });
                }
            }
        }
    }
    (out, total_excluded_cells, ignored)
}

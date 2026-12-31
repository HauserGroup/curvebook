//! `DataSheet` extraction helpers for descriptive and frequency-distribution analyses.

use curvebook_doc::{
    DataSheet, SubcolumnAggregation, SubcolumnMode, SummarizedPoint, SummaryPointError, TableArchetype, VariableRole, XColumnMode, XyTable,
};
use curvebook_math::sum::SummaryMoments;

use crate::common::{is_ignored_non_numeric_cell, try_resolve_selected_indices};
use crate::error::StatsError;

/// Raw replicate series extracted from one table dataset/variable, preserving source index and row mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedRawSeries {
    /// Zero-based source dataset or variable column index on the originating `DataSheet`.
    pub data_set_index: usize,
    /// `true` when this series was extracted from an [`XyTable`]'s independent *X* column.
    pub is_x_column: bool,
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
    /// `true` when this series was extracted from an [`XyTable`]'s independent *X* column.
    pub is_x_column: bool,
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
    /// `true` when this series was extracted from an [`XyTable`]'s independent *X* column.
    pub is_x_column: bool,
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
    /// `true` when this series was extracted from an [`XyTable`]'s independent *X* column.
    pub is_x_column: bool,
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
            out.push(IndexedSpreadOnlySeries { data_set_index: idx, is_x_column: false, label: ds.title.clone(), mode, rows });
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
            out.push(IndexedIntervalSummarySeries { data_set_index: idx, is_x_column: false, label: ds.title.clone(), mode, rows });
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
            raw.push(IndexedRawSeries {
                data_set_index: idx,
                is_x_column: false,
                label: title.to_owned(),
                values: vals,
                excluded_count: ex,
                row_indices,
            });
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
                pooled.push(IndexedPooledSeries { data_set_index: idx, is_x_column: false, label: ds.title.clone(), points: pts });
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
    extract_indexed_series_for_descriptive_with_options(sheet, selected, aggregation, false)
}

/// Extract indexed raw or pre-summarized series from `sheet`, optionally prepending the independent
/// *X* column on [`TableArchetype::Xy`] tables when `include_xy_x` is `true`.
pub fn extract_indexed_series_for_descriptive_with_options(
    sheet: &DataSheet,
    selected: &[usize],
    aggregation: SubcolumnAggregation,
    include_xy_x: bool,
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
        TableArchetype::Xy(t) => {
            let mut extracted = extract_subcolumn_datasets_for_desc(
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
            )?;
            if include_xy_x {
                prepend_xy_x_series(t, aggregation, &mut extracted)?;
            }
            Ok(extracted)
        }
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

fn count_xy_x_cell_flags(t: &XyTable, label: &str) -> (usize, Option<(String, usize)>) {
    let mut excluded = 0_usize;
    let mut non_num = 0_usize;
    match &t.x_mode {
        XColumnMode::GeneratedSequence { .. } => {
            for r in 0..t.row_count() {
                if t.x_cells.get(r).and_then(|s| s.first()).is_some_and(|c| c.excluded) {
                    excluded += 1;
                }
            }
        }
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
            for row in t.x_cells.iter() {
                for c in row {
                    if c.excluded {
                        excluded += 1;
                    } else if is_ignored_non_numeric_cell(c) {
                        non_num += 1;
                    }
                }
            }
        }
    }
    (excluded, (non_num > 0).then(|| (label.to_owned(), non_num)))
}

fn record_xy_x_flags(t: &XyTable, label: &str, out: &mut DescriptiveSeriesExtraction) -> usize {
    let (ex, ign) = count_xy_x_cell_flags(t, label);
    out.total_excluded_cells += ex;
    if let Some(entry) = ign {
        out.ignored_non_numeric.insert(0, entry);
    }
    ex
}

fn prepend_xy_x_pooled(t: &XyTable, label: String, out: &mut DescriptiveSeriesExtraction) -> Result<(), StatsError> {
    let mut pts = Vec::new();
    let x_parametric = matches!(t.x_mode, XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.supports_parametric_moments());
    for r in 0..t.row_count() {
        if x_parametric {
            if let Some(pt) = t.summarized_x_point(r)? {
                pts.push(pt);
            }
        } else if let Some(x) = t.x_summary_at(r)? {
            pts.push(SummarizedPoint { mean: x, sd: 0.0, n: 1.0, df_within: 0.0, ss_within: 0.0 });
        }
    }
    let _ = record_xy_x_flags(t, &label, out);
    if !pts.is_empty() {
        out.pooled.insert(0, IndexedPooledSeries { data_set_index: 0, is_x_column: true, label, points: pts });
    }
    Ok(())
}

fn prepend_xy_x_spread_only(t: &XyTable, label: String, y_mode: SubcolumnMode, out: &mut DescriptiveSeriesExtraction) -> Result<(), StatsError> {
    let x_same_spread = matches!(t.x_mode, XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode == y_mode);
    let mut rows = Vec::new();
    for r in 0..t.row_count() {
        let Some(mean) = t.x_summary_at(r)? else { continue };
        let spread = if x_same_spread { t.x_cells.get(r).and_then(|s| s.get(1)).and_then(|c| c.active_number()) } else { None };
        if let Some(s) = spread
            && s < 0.0
        {
            return Err(StatsError::SummaryPoint(SummaryPointError::NegativeSpread { spread: s }));
        }
        rows.push((mean, spread));
    }
    let _ = record_xy_x_flags(t, &label, out);
    if !rows.is_empty() {
        out.no_n_summary.insert(0, IndexedSpreadOnlySeries { data_set_index: 0, is_x_column: true, label, mode: y_mode, rows });
    }
    Ok(())
}

fn prepend_xy_x_interval(t: &XyTable, label: String, y_mode: SubcolumnMode, out: &mut DescriptiveSeriesExtraction) -> Result<(), StatsError> {
    let x_same_interval = matches!(t.x_mode, XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode == y_mode);
    let mut rows = Vec::new();
    for r in 0..t.row_count() {
        let Some(center) = t.x_summary_at(r)? else { continue };
        let (sub1, sub2) = if x_same_interval {
            let s1 = t.x_cells.get(r).and_then(|s| s.get(1)).and_then(|c| c.active_number());
            let s2 = t.x_cells.get(r).and_then(|s| s.get(2)).and_then(|c| c.active_number());
            (s1, s2)
        } else {
            (None, None)
        };
        rows.push((center, sub1, sub2));
    }
    let _ = record_xy_x_flags(t, &label, out);
    if !rows.is_empty() {
        out.interval_summary.insert(0, IndexedIntervalSummarySeries { data_set_index: 0, is_x_column: true, label, mode: y_mode, rows });
    }
    Ok(())
}

fn prepend_xy_x_raw(t: &XyTable, label: String, aggregation: SubcolumnAggregation, out: &mut DescriptiveSeriesExtraction) -> Result<(), StatsError> {
    if let XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(k) } = &t.x_mode
        && *k > 1
    {
        let x_col = curvebook_doc::DataSetColumn {
            title: label,
            subcolumn_titles: t.x_subcolumn_titles.clone(),
            display_decimals: t.x_display_decimals,
            cells: t.x_cells.clone(),
        };
        let (mut x_raw, ex, ign) = aggregate_replicate_datasets(&[x_col], &[0], aggregation);
        for s in &mut x_raw {
            s.is_x_column = true;
        }
        out.total_excluded_cells += ex;
        for (pos, entry) in ign.into_iter().enumerate() {
            out.ignored_non_numeric.insert(pos, entry);
        }
        for (pos, s) in x_raw.into_iter().enumerate() {
            out.raw.insert(pos, s);
        }
        return Ok(());
    }
    let mut vals = Vec::new();
    let mut row_indices = Vec::new();
    let ex = match &t.x_mode {
        XColumnMode::GeneratedSequence { .. } => {
            let mut ex = 0_usize;
            for r in 0..t.row_count() {
                let c = t.materialized_x_cell_at(r);
                if c.excluded {
                    ex += 1;
                } else if let Some(v) = c.active_number() {
                    vals.push(v);
                    row_indices.push(r);
                }
            }
            out.total_excluded_cells += ex;
            ex
        }
        XColumnMode::DateOrElapsedTime { .. } | XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) } => {
            for r in 0..t.row_count() {
                if let Some(v) = t.x_cells.get(r).and_then(|s| s.first()).and_then(|c| c.active_number()) {
                    vals.push(v);
                    row_indices.push(r);
                }
            }
            record_xy_x_flags(t, &label, out)
        }
        XColumnMode::Numbers { .. } => {
            for r in 0..t.row_count() {
                if let Some(v) = t.x_summary_at(r)? {
                    vals.push(v);
                    row_indices.push(r);
                }
            }
            record_xy_x_flags(t, &label, out)
        }
    };
    if !vals.is_empty() {
        out.raw.insert(0, IndexedRawSeries { data_set_index: 0, is_x_column: true, label, values: vals, excluded_count: ex, row_indices });
    }
    Ok(())
}

fn prepend_xy_x_series(t: &XyTable, aggregation: SubcolumnAggregation, out: &mut DescriptiveSeriesExtraction) -> Result<(), StatsError> {
    let label = if t.x_title.trim().is_empty() { String::from("X") } else { t.x_title.clone() };
    let y_mode = t.y_subcolumn_mode;
    if y_mode.supports_parametric_moments() {
        prepend_xy_x_pooled(t, label, out)
    } else if matches!(y_mode, SubcolumnMode::MeanSd | SubcolumnMode::MeanSem) {
        prepend_xy_x_spread_only(t, label, y_mode, out)
    } else if matches!(y_mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
        prepend_xy_x_interval(t, label, y_mode, out)
    } else {
        prepend_xy_x_raw(t, label, aggregation, out)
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
                    out.push(IndexedRawSeries {
                        data_set_index: idx,
                        is_x_column: false,
                        label: ds.title.clone(),
                        values: vals,
                        excluded_count: ex,
                        row_indices,
                    });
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
                        out.push(IndexedRawSeries {
                            data_set_index: idx,
                            is_x_column: false,
                            label: lbl,
                            values: vals,
                            excluded_count: ex,
                            row_indices,
                        });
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
                    out.push(IndexedRawSeries {
                        data_set_index: idx,
                        is_x_column: false,
                        label: ds.title.clone(),
                        values: vals,
                        excluded_count: ex,
                        row_indices,
                    });
                }
            }
        }
    }
    (out, total_excluded_cells, ignored)
}

/// Resolve an optional [`curvebook_doc::StableGroupRef`] against `(column_or_cohort_index, label)`
/// pairs without clamping missing targets to `0` (`R39.7`, `docs/pitfalls.md` #35).
///
/// Returns `Ok(None)` when `reference` is `None`, `Ok(Some(position))` when matched, or a typed
/// [`StatsError`] naming the missing column index or level label.
pub fn resolve_stable_group_ref(reference: Option<&curvebook_doc::StableGroupRef>, groups: &[(usize, &str)]) -> Result<Option<usize>, StatsError> {
    let Some(ref_target) = reference else {
        return Ok(None);
    };
    match ref_target {
        curvebook_doc::StableGroupRef::Column { index } => {
            groups.iter().position(|(idx, _)| idx == index).map(Some).ok_or(StatsError::MissingColumn { index: *index })
        }
        curvebook_doc::StableGroupRef::Level { label } => groups
            .iter()
            .position(|(_, lbl)| *lbl == label.as_str())
            .map(Some)
            .ok_or_else(|| StatsError::ReferenceLevelWithoutData { level: label.clone() }),
    }
}

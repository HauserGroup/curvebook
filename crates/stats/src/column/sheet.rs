//! `DataSheet` extraction and `ResultSheet` builders for column descriptive statistics
//! and outlier analyses.
//!
//! References:
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Stephens, M. A. (1986). Tests based on EDF statistics. In R. B. D'Agostino & M. A. Stephens
//!   (Eds.), *Goodness-of-Fit Techniques*, Ch. 4, pp. 97-193. Marcel Dekker.
//! - Grubbs, F. E. (1969). Procedures for detecting outlying observations in samples.
//!   *Technometrics*, 11(1), 1-21. `doi:10.1080/00401706.1969.10490657`.
//! - Motulsky, H. J., & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear
//!   regression – a new method based on robust nonlinear regression and the false discovery rate.
//!   *BMC Bioinformatics*, 7, 123. `doi:10.1186/1471-2105-7-123`.

use std::collections::HashMap;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, ChecklistItem, ChecklistStatus, DataSheet, DescriptiveMetricVisibility,
    DescriptiveSpec, OutlierSpec, PValueFormat, QuantileEstimator, ResultCell, ResultSheet, ResultTab, ResultTabKind, SubcolumnAggregation,
    SubcolumnMode, SummarizedPoint, SummaryPointError, TableArchetype, VariableRole,
};
use curvebook_math::dist::student_t_two_sided_p;
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use curvebook_math::{ConfidenceLevel, normalize_zero};

use crate::bootstrap::{bootstrap_one_sample_harrell_davis_quantiles_sorted, bootstrap_one_sample_median, validate_bootstrap_spec};
use crate::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, checklist_item, count_cell, enforce_summary_mode_matrix, init_result_sheet,
    is_ignored_non_numeric_cell, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_opt_scalar, push_scalar, quartiles_hinge,
    sanitize_result_sheet_floats, sorted_finite, text_cell, try_resolve_selected_indices, unpaired_observation_accounting, validate_finite_slice,
};
use crate::error::StatsError;

use super::moments::{
    DescriptiveSummary, NormalityBatteryResult, NormalityTestOutcome, blom_normal_quantiles, normality_battery_with_sorted,
    qq_pairs_from_sorted_and_z, summarize_column_with_sorted, summarize_pre_summarized_points, summarize_trimmed_mean_sorted,
    validate_trim_proportion,
};
use super::outliers::{grubbs_outliers, rout_outliers};
use super::wilcoxon::{one_sample_t_test, one_sample_wilcoxon};

type ExtractedSeriesPair = (Vec<(String, Vec<f64>, usize)>, Vec<(String, Vec<SummarizedPoint>)>);

pub(crate) struct IndexedRawSeries {
    pub(crate) data_set_index: usize,
    pub(crate) label: String,
    pub(crate) values: Vec<f64>,
    pub(crate) excluded_count: usize,
    /// Original 0-based table row index for each active observation in `values`.
    pub(crate) row_indices: Vec<usize>,
}

pub(crate) struct IndexedPooledSeries {
    data_set_index: usize,
    label: String,
    points: Vec<SummarizedPoint>,
}

pub(crate) struct IndexedSpreadOnlySeries {
    data_set_index: usize,
    label: String,
    mode: SubcolumnMode,
    /// `(entered_mean, entered_spread)` pairs from `MeanSd` or `MeanSem` (no sample size `N`).
    rows: Vec<(f64, Option<f64>)>,
}

pub(crate) struct IndexedIntervalSummarySeries {
    data_set_index: usize,
    label: String,
    mode: SubcolumnMode,
    /// `(center, sub1, sub2)` tuples from `MeanLowHigh` (`[Mean, -Error, +Error]`),
    /// `UpperLowerLimits` (`[Mean, Lower, Upper]`), or `MedianIqr` (`[Median, Q1, Q3]`).
    rows: Vec<(f64, Option<f64>, Option<f64>)>,
}

pub(crate) struct DescriptiveSeriesExtraction {
    pub(crate) raw: Vec<IndexedRawSeries>,
    pub(crate) pooled: Vec<IndexedPooledSeries>,
    pub(crate) no_n_summary: Vec<IndexedSpreadOnlySeries>,
    pub(crate) interval_summary: Vec<IndexedIntervalSummarySeries>,
    pub(crate) ignored_non_numeric: Vec<(String, usize)>,
    pub(crate) total_excluded_cells: usize,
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

/// Extract series from `DataSheet` under the configured [`SubcolumnAggregation`] mode.
pub fn extract_series_for_descriptive(
    sheet: &DataSheet,
    selected: &[usize],
    aggregation: SubcolumnAggregation,
) -> Result<ExtractedSeriesPair, StatsError> {
    let extracted = extract_indexed_series_for_descriptive(sheet, selected, aggregation)?;
    let raw_out = extracted.raw.into_iter().map(|s| (s.label, s.values, s.excluded_count)).collect();
    let pooled_out = extracted.pooled.into_iter().map(|p| (p.label, p.points)).collect();
    Ok((raw_out, pooled_out))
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

pub(crate) fn extract_indexed_series_for_descriptive(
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

// ============================================================================
// ResultSheet Builders
// ============================================================================

/// Execute [`DescriptiveSpec`] on a [`DataSheet`] and emit a complete [`ResultSheet`].
pub fn run_descriptive_analysis(sheet: &DataSheet, spec: &AnalysisSpec, desc: &DescriptiveSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::DescriptiveStats(desc.clone()))?;
    if let Some(mu0) = desc.hypothetical_value
        && !mu0.is_finite()
    {
        return Err(StatsError::InvalidParameter { name: "hypothetical_value", value: mu0 });
    }
    if let Some(d) = desc.significant_digits
        && !(1..=15).contains(&d)
    {
        return Err(StatsError::InvalidParameter { name: "significant_digits", value: f64::from(d) });
    }
    if let Some(boot_spec) = desc.bootstrap_ci {
        validate_bootstrap_spec(boot_spec)?;
    }
    let mut res = init_result_sheet(spec)?;
    let extracted = extract_indexed_series_for_descriptive(sheet, &spec.selected_data_sets, desc.aggregation)?;
    let raw_series = extracted.raw;
    let pooled_series = extracted.pooled;
    let no_n_series = extracted.no_n_summary;
    let interval_series = extracted.interval_summary;
    if raw_series.is_empty() && pooled_series.is_empty() && no_n_series.is_empty() && interval_series.is_empty() {
        return Err(StatsError::EmptyInput);
    }

    append_xy_trapezoidal_auc(&mut res, sheet, &spec.selected_data_sets)?;

    let p_fmt = spec.p_value_format;
    let conf = spec.confidence_level;
    let ignored_total: usize = extracted.ignored_non_numeric.iter().map(|(_, c)| *c).sum();
    let finalize = |mut res: ResultSheet, analyzed_rows: usize| -> Result<ResultSheet, StatsError> {
        res.observation_accounting = Some(unpaired_observation_accounting(analyzed_rows, ignored_total, extracted.total_excluded_cells));
        append_ignored_text_checklist_and_footnote(&mut res, "descriptive statistics", &extracted.ignored_non_numeric);
        sanitize_result_sheet_floats(&mut res)?;
        Ok(res)
    };
    if !pooled_series.is_empty() {
        if desc.normality_only || desc.bootstrap_ci.is_some() || desc.visible_metrics.trimmed_mean {
            return Err(StatsError::RequiresRawReplicates);
        }
        populate_pooled_descriptive_sheet(&mut res, &pooled_series, conf, desc, p_fmt)?;
        return finalize(res, pooled_series.iter().map(|p| p.points.len()).sum());
    }
    if !no_n_series.is_empty() {
        if desc.normality_only || desc.bootstrap_ci.is_some() || desc.visible_metrics.trimmed_mean {
            return Err(StatsError::RequiresRawReplicates);
        }
        populate_spread_only_descriptive_sheet(&mut res, &no_n_series, desc)?;
        return finalize(res, no_n_series.iter().map(|s| s.rows.len()).sum());
    }
    if !interval_series.is_empty() {
        if desc.normality_only || desc.bootstrap_ci.is_some() || desc.visible_metrics.trimmed_mean {
            return Err(StatsError::RequiresRawReplicates);
        }
        populate_interval_summary_descriptive_sheet(&mut res, &interval_series, desc)?;
        return finalize(res, interval_series.iter().map(|s| s.rows.len()).sum());
    }

    validate_trim_proportion(desc.trim_proportion)?;

    let mut sorted_series = Vec::with_capacity(raw_series.len());
    for series in &raw_series {
        validate_finite_slice(&series.values)?;
        sorted_series.push(sorted_finite(&series.values));
    }

    let mut summaries = Vec::with_capacity(raw_series.len());
    for (series, sorted) in raw_series.iter().zip(&sorted_series) {
        let mut s = summarize_column_with_sorted(
            &series.label,
            &series.values,
            sorted,
            series.excluded_count,
            conf,
            desc.custom_upper_percentile,
            desc.quantile_estimator,
        )?;
        if !desc.normality_only && desc.visible_metrics.trimmed_mean {
            s.trimmed_mean_summary = Some(summarize_trimmed_mean_sorted(sorted, desc.trim_proportion, conf)?);
        }
        if !desc.normality_only
            && let Some(boot_spec) = desc.bootstrap_ci
        {
            match desc.quantile_estimator {
                QuantileEstimator::HyndmanFanType6 => match bootstrap_one_sample_median(&series.values, conf, boot_spec) {
                    Ok(ci) => s.median_bootstrap_ci = Some(ci),
                    Err(err) => s.median_bootstrap_ci_error = Some(err.to_string()),
                },
                QuantileEstimator::HarrellDavis => {
                    match bootstrap_one_sample_harrell_davis_quantiles_sorted(&series.values, sorted, &[0.5, 0.25, 0.75], conf, boot_spec) {
                        Ok(mut results) => {
                            let mut iter = results.drain(..);
                            if let Some(med_res) = iter.next() {
                                match med_res {
                                    Ok(ci) => s.median_bootstrap_ci = Some(ci),
                                    Err(err) => s.median_bootstrap_ci_error = Some(err.to_string()),
                                }
                            }
                            s.q1_bootstrap_ci = iter.next().and_then(Result::ok);
                            s.q3_bootstrap_ci = iter.next().and_then(Result::ok);
                        }
                        Err(err) => s.median_bootstrap_ci_error = Some(err.to_string()),
                    }
                }
            }
        }
        summaries.push(s);
    }
    if !desc.normality_only {
        res.tabs.push(build_descriptive_tab(
            &summaries,
            conf,
            &desc.visible_metrics,
            desc.bootstrap_ci,
            desc.quantile_estimator,
            desc.trim_proportion,
        ));
    }

    for (series, s) in raw_series.iter().zip(&summaries) {
        let ds_idx = Some(series.data_set_index);
        push_scalar(&mut res, "N", ds_idx, s.n as f64);
        if !desc.normality_only {
            push_scalar(&mut res, "Mean", ds_idx, s.mean);
            push_scalar(&mut res, "Median", ds_idx, s.median);
            push_scalar(&mut res, "Q1", ds_idx, s.q1);
            push_scalar(&mut res, "Q3", ds_idx, s.q3);
            push_scalar(&mut res, "IQR", ds_idx, s.iqr);
            push_opt_scalar(&mut res, "SD", ds_idx, s.sd);
            push_opt_scalar(&mut res, "SEM", ds_idx, s.sem);
            if desc.visible_metrics.robust_spread
                && let Some(rs) = s.robust_spread
            {
                push_scalar(&mut res, "MadUnscaled", ds_idx, rs.mad_unscaled);
                push_scalar(&mut res, "MadScaled", ds_idx, rs.mad_scaled);
                push_opt_scalar(&mut res, "RobustSn", ds_idx, rs.sn);
                push_opt_scalar(&mut res, "RobustQn", ds_idx, rs.qn);
            }
            if let Some(tm) = s.trimmed_mean_summary {
                push_scalar(&mut res, "TrimmedMean", ds_idx, tm.trimmed_mean);
                push_opt_scalar(&mut res, "WinsorizedVariance", ds_idx, tm.winsorized_variance);
                push_opt_scalar(&mut res, "WinsorizedSD", ds_idx, tm.winsorized_sd);
                push_opt_scalar(&mut res, "TrimmedMeanSE", ds_idx, tm.trimmed_se);
                push_scalar(&mut res, "TrimmedPerTail", ds_idx, tm.trimmed_per_tail as f64);
                push_scalar(&mut res, "TrimmedEffectiveN", ds_idx, tm.effective_n as f64);
                push_scalar(&mut res, "TrimProportion", ds_idx, tm.trim_proportion);
            }
            if let Some(boot) = s.median_bootstrap_ci {
                push_scalar(&mut res, "BootstrapMedianLower", ds_idx, boot.lower);
                push_scalar(&mut res, "BootstrapMedianUpper", ds_idx, boot.upper);
                push_scalar(&mut res, "BootstrapMedianSe", ds_idx, boot.bootstrap_se);
            }
            if let Some(q1_b) = s.q1_bootstrap_ci {
                push_scalar(&mut res, "BootstrapQ1Lower", ds_idx, q1_b.lower);
                push_scalar(&mut res, "BootstrapQ1Upper", ds_idx, q1_b.upper);
            }
            if let Some(q3_b) = s.q3_bootstrap_ci {
                push_scalar(&mut res, "BootstrapQ3Lower", ds_idx, q3_b.lower);
                push_scalar(&mut res, "BootstrapQ3Upper", ds_idx, q3_b.upper);
            }
            if let Some(boot_spec) = desc.bootstrap_ci {
                push_scalar(&mut res, "BootstrapResamples", ds_idx, f64::from(boot_spec.resamples));
                if boot_spec.seed <= BootstrapCiSpec::MAX_SEED {
                    push_scalar(&mut res, "BootstrapSeed", ds_idx, boot_spec.seed as f64);
                }
            }
        }
    }

    if desc.run_normality_battery || desc.normality_only {
        let mut batteries = Vec::with_capacity(raw_series.len());
        for (series, sorted) in raw_series.iter().zip(&sorted_series) {
            batteries.push(normality_battery_with_sorted(&series.values, sorted, conf.alpha())?);
        }
        for (series, bat) in raw_series.iter().zip(&batteries) {
            push_normality_battery_scalars(&mut res, Some(series.data_set_index), bat);
        }
        res.tabs.push(build_normality_tab(&summaries, &batteries, p_fmt, conf.alpha()));
        append_normality_checklist(&mut res.checklist, &summaries, &batteries, conf.alpha());
    }

    if !desc.normality_only
        && let Some(mu0) = desc.hypothetical_value
    {
        append_one_sample_tab(&mut res, &raw_series, mu0, conf, p_fmt)?;
    }

    let want_normal_qq = desc.run_normality_battery || desc.normality_only || desc.emit_qq_tabs;
    let want_lognormal_qq = desc.emit_qq_tabs || desc.normality_only;
    if want_normal_qq || want_lognormal_qq {
        let qq_series = compute_shared_qq_series(&raw_series, &sorted_series, want_normal_qq)?;
        if want_normal_qq && let Some(qq_tab) = build_normal_qq_tab(&qq_series) {
            res.tabs.push(qq_tab);
        }
        if want_lognormal_qq && let Some(ln_qq_tab) = build_lognormal_qq_tab(&qq_series) {
            res.tabs.push(ln_qq_tab);
        }
    }

    if !desc.normality_only {
        append_row_descriptive_stats(&mut res, sheet, &spec.selected_data_sets, desc.aggregation)?;
    }

    if summaries.iter().all(|s| s.n < 3) {
        res.checklist.push(checklist_item(
            "Sample size adequacy",
            ChecklistStatus::Warn,
            Some(format!("min n = {}", summaries.iter().map(|s| s.n).min().unwrap_or(0))),
            "Columns with fewer than 3 values cannot support exact median CIs or normality tests.",
        ));
    } else {
        res.checklist.push(checklist_item(
            "Descriptive summary completed",
            ChecklistStatus::Pass,
            Some(format!("{} column(s)", summaries.len())),
            "Compensated moments, quantiles, and exact binomial median confidence intervals computed.",
        ));
    }

    finalize(res, raw_series.iter().map(|s| s.values.len()).sum())
}

/// Compute per-dataset linear trapezoidal area under curve (Yeh & Kwan 1978)
/// (`sum_i 0.5 * (x_{i+1} - x_i) * (y_i + y_{i+1})`)
/// for [`TableArchetype::Xy`] when at least 2 distinct sorted finite `(x, mean_y)` knots exist.
/// Tied `X` rows are collapsed to their replicate-weighted mean `Y` before integration.
fn append_xy_trapezoidal_auc(res: &mut ResultSheet, sheet: &DataSheet, selected: &[usize]) -> Result<(), StatsError> {
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Ok(());
    };
    let ds_indices = try_resolve_selected_indices(selected, xy.data_sets.len())?;
    for ds_idx in ds_indices {
        let ds = &xy.data_sets[ds_idx];
        let mut raw_pts: Vec<(f64, f64, f64)> = Vec::new();
        for r in 0..xy.row_count() {
            let Some(x_raw) = xy.x_summary_at(r)? else { continue };
            if !x_raw.is_finite() {
                continue;
            }
            let x = normalize_zero(x_raw);
            if xy.y_subcolumn_mode.supports_parametric_moments() {
                if let Some(pt) = xy.summarized_y_point(r, ds_idx)?
                    && pt.mean.is_finite()
                    && pt.n.is_finite()
                    && pt.n > 0.0
                {
                    raw_pts.push((x, pt.mean, pt.n));
                }
            } else if xy.y_subcolumn_mode.is_pre_summarized() {
                if let Some(center) = ds.cells.get(r).and_then(|row| row.first()).and_then(|c| c.active_number())
                    && center.is_finite()
                {
                    raw_pts.push((x, center, 1.0));
                }
            } else if let Some(row) = ds.cells.get(r) {
                for y in row.iter().filter_map(|c| c.active_number()) {
                    raw_pts.push((x, y, 1.0));
                }
            }
        }
        raw_pts.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut knots: Vec<(f64, f64)> = Vec::new();
        let mut i = 0_usize;
        while i < raw_pts.len() {
            let x_k = raw_pts[i].0;
            let mut j = i + 1;
            while j < raw_pts.len() && raw_pts[j].0 == x_k {
                j += 1;
            }
            let mut w_acc = NeumaierSum::new();
            for &(_, _, w) in &raw_pts[i..j] {
                w_acc.add(w);
            }
            let tot_w = w_acc.total();
            let mut y_acc = NeumaierSum::new();
            if tot_w > 0.0 && tot_w.is_finite() {
                for &(_, y, w) in &raw_pts[i..j] {
                    y_acc.add((w / tot_w) * y);
                }
            }
            knots.push((x_k, y_acc.total()));
            i = j;
        }

        if knots.len() >= 2 {
            let mut auc_acc = NeumaierSum::new();
            for w in knots.windows(2) {
                auc_acc.add(0.5 * (w[1].0 - w[0].0) * (w[0].1 + w[1].1));
            }
            push_scalar(res, "Trapezoidal AUC", Some(ds_idx), auc_acc.total());
        }
    }
    Ok(())
}

/// Emit per-row `N`, `Mean`, `SD`, `Min`, `Max` in `"row-descriptive-stats"` when `>= 2`
/// active numeric columns exist on `MultipleVariables`, `Column`, or `Grouped` tables.
fn append_row_descriptive_stats(
    res: &mut ResultSheet,
    sheet: &DataSheet,
    selected: &[usize],
    aggregation: SubcolumnAggregation,
) -> Result<(), StatsError> {
    let row_entries: Vec<(String, Vec<f64>)> = match &sheet.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let indices = try_resolve_selected_indices(selected, mv.variables.len())?;
            let active_cols: Vec<usize> = indices
                .into_iter()
                .filter(|&idx| {
                    let var = &mv.variables[idx];
                    !matches!(var.role, VariableRole::Categorical | VariableRole::Label) && var.cells.iter().any(|c| c.active_number().is_some())
                })
                .collect();
            if active_cols.len() < 2 {
                return Ok(());
            }
            (0..mv.row_count())
                .map(|r| {
                    let label = mv
                        .row_titles
                        .get(r)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Row {}", r + 1));
                    let vals: Vec<f64> =
                        active_cols.iter().filter_map(|&c_idx| mv.variables[c_idx].cells.get(r).and_then(|c| c.active_number())).collect();
                    (label, vals)
                })
                .collect()
        }
        TableArchetype::Column(col_tbl) => {
            if col_tbl.subcolumn_mode.is_pre_summarized() {
                return Ok(());
            }
            collect_dataset_rows_for_desc(&col_tbl.data_sets, &col_tbl.row_titles, selected, aggregation)?
        }
        TableArchetype::Grouped(grp_tbl) => {
            if grp_tbl.subcolumn_mode.is_pre_summarized() {
                return Ok(());
            }
            collect_dataset_rows_for_desc(&grp_tbl.data_sets, &grp_tbl.row_titles, selected, aggregation)?
        }
        _ => return Ok(()),
    };

    let mut tab = TabBuilder::new("row-descriptive-stats", "Row-wise descriptive statistics", ResultTabKind::Diagnostics)
        .headers(["N", "Mean", "SD", "Min", "Max"]);
    let mut row_count = 0_usize;
    for (label, vals) in row_entries {
        if vals.is_empty() {
            continue;
        }
        let moments = SummaryMoments::from_slice(&vals)?;
        let sd = if vals.len() >= 2 { moments.sample_sd().ok() } else { None };
        let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        tab.push_row(label, [count_cell(vals.len()), num_cell(moments.mean), opt_num_cell(sd), num_cell(min_v), num_cell(max_v)]);
        row_count += 1;
    }

    if row_count > 0 {
        res.tabs.push(tab.build());
    }
    Ok(())
}

fn collect_dataset_rows_for_desc(
    data_sets: &[curvebook_doc::DataSetColumn],
    row_titles: &[String],
    selected: &[usize],
    aggregation: SubcolumnAggregation,
) -> Result<Vec<(String, Vec<f64>)>, StatsError> {
    let indices = try_resolve_selected_indices(selected, data_sets.len())?;
    let active_cols: Vec<usize> =
        indices.into_iter().filter(|&idx| data_sets[idx].cells.iter().any(|row| row.iter().any(|c| c.active_number().is_some()))).collect();
    if active_cols.len() < 2 {
        return Ok(Vec::new());
    }
    let n_rows = active_cols.iter().map(|&idx| data_sets[idx].row_count()).max().unwrap_or(0);
    let mut out = Vec::with_capacity(n_rows);
    for r in 0..n_rows {
        let label = row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or_else(|| format!("Row {}", r + 1));
        let mut vals = Vec::new();
        for &c_idx in &active_cols {
            let Some(cell_row) = data_sets[c_idx].cells.get(r) else { continue };
            let nums: Vec<f64> = cell_row.iter().filter_map(|c| c.active_number()).collect();
            if nums.is_empty() {
                continue;
            }
            if matches!(aggregation, SubcolumnAggregation::RowMeans) {
                vals.push(SummaryMoments::from_slice(&nums)?.mean);
            } else {
                vals.extend_from_slice(&nums);
            }
        }
        out.push((label, vals));
    }
    Ok(out)
}

struct SharedQqSeries<'a> {
    label: &'a str,
    normal_pairs: Option<Vec<(f64, f64)>>,
    lognormal_pairs: Option<Vec<(f64, f64)>>,
}

fn compute_shared_qq_series<'a>(
    raw_series: &'a [IndexedRawSeries],
    sorted_series: &[Vec<f64>],
    need_normal: bool,
) -> Result<Vec<SharedQqSeries<'a>>, StatsError> {
    let mut z_cache: HashMap<usize, Vec<f64>> = HashMap::new();
    let mut out = Vec::with_capacity(raw_series.len());
    for (series, sorted) in raw_series.iter().zip(sorted_series) {
        if sorted.is_empty() {
            continue;
        }
        let n = sorted.len();
        if let std::collections::hash_map::Entry::Vacant(entry) = z_cache.entry(n) {
            entry.insert(blom_normal_quantiles(n)?);
        }
        let Some(blom_z) = z_cache.get(&n) else {
            return Err(StatsError::EmptyInput);
        };
        let normal_pairs = if need_normal { Some(qq_pairs_from_sorted_and_z(sorted, blom_z)?) } else { None };
        let lognormal_pairs = if sorted[0] > 0.0 {
            let sorted_logs: Vec<f64> = sorted.iter().map(|v| v.ln()).collect();
            qq_pairs_from_sorted_and_z(&sorted_logs, blom_z).ok()
        } else {
            None
        };
        out.push(SharedQqSeries { label: &series.label, normal_pairs, lognormal_pairs });
    }
    Ok(out)
}

fn build_normal_qq_tab(qq_series: &[SharedQqSeries<'_>]) -> Option<ResultTab> {
    if qq_series.is_empty() {
        return None;
    }
    let mut tab = TabBuilder::new("normal-qq", "Normal & Lognormal Q-Q Quantiles", ResultTabKind::NormalQq).headers([
        "Data Set",
        "Order Index",
        "Normal Expected",
        "Normal Observed",
        "Lognormal Expected (ln)",
        "Lognormal Observed ln(Y)",
    ]);
    let mut row_count = 0_usize;

    for series in qq_series {
        let Some(normal_pairs) = series.normal_pairs.as_ref() else {
            continue;
        };
        let label = series.label;
        if series.lognormal_pairs.is_none() {
            tab.push_footnote(format!("{label}: lognormal Q-Q coordinates omitted because one or more values are <= 0."));
        }
        for (idx, &(exp_n, obs_n)) in normal_pairs.iter().enumerate() {
            let (exp_ln, obs_ln) = match series.lognormal_pairs.as_ref().and_then(|v| v.get(idx)) {
                Some(&(e, o)) => (Some(e), Some(o)),
                None => (None, None),
            };
            tab.push_row(
                format!("{label} #{}", idx + 1),
                [text_cell(label.to_owned()), count_cell(idx + 1), num_cell(exp_n), num_cell(obs_n), opt_num_cell(exp_ln), opt_num_cell(obs_ln)],
            );
            row_count += 1;
        }
    }

    (row_count > 0).then(|| tab.build())
}

fn build_lognormal_qq_tab(qq_series: &[SharedQqSeries<'_>]) -> Option<ResultTab> {
    if qq_series.is_empty() {
        return None;
    }
    let mut tab = TabBuilder::new("lognormal-qq", "Lognormal Q-Q Quantiles", ResultTabKind::NormalQq).headers([
        "Data Set",
        "Order Index",
        "Lognormal Expected (ln)",
        "Lognormal Observed ln(Y)",
        "Lognormal Expected (original scale)",
        "Observed Y",
    ]);
    let mut row_count = 0_usize;

    for series in qq_series {
        let label = series.label;
        let Some(lognormal_pairs) = series.lognormal_pairs.as_ref() else {
            tab.push_footnote(format!("{label}: lognormal Q-Q coordinates omitted because one or more values are <= 0."));
            continue;
        };
        for (idx, &(exp_ln, obs_ln)) in lognormal_pairs.iter().enumerate() {
            let exp_orig = exp_ln.exp();
            let obs_orig = obs_ln.exp();
            tab.push_row(
                format!("{label} #{}", idx + 1),
                [
                    text_cell(label.to_owned()),
                    count_cell(idx + 1),
                    num_cell(exp_ln),
                    num_cell(obs_ln),
                    if exp_orig.is_finite() { num_cell(exp_orig) } else { ResultCell::Empty },
                    if obs_orig.is_finite() { num_cell(obs_orig) } else { ResultCell::Empty },
                ],
            );
            row_count += 1;
        }
    }

    (row_count > 0).then(|| tab.build())
}

fn append_summary_mode_omitted_options_warnings(res: &mut ResultSheet, desc: &DescriptiveSpec, allow_one_sample_t: bool) {
    if desc.run_normality_battery || desc.emit_qq_tabs {
        let msg = "Normality tests and Q-Q coordinate plots require raw replicate observations and were omitted for pre-summarized input.";
        res.checklist.push(checklist_item(
            "Normality battery & Q-Q plots skipped",
            ChecklistStatus::Warn,
            Some(String::from("Pre-summarized input")),
            msg,
        ));
        if let Some(tab) = res.tabs.first_mut() {
            tab.footnotes.push(String::from(msg));
        }
    }
    if !allow_one_sample_t && desc.hypothetical_value.is_some() {
        let msg = "One-sample hypothesis tests (t and Wilcoxon signed-rank) require sample size N with parametric spread or raw replicate observations and were omitted.";
        res.checklist.push(checklist_item(
            "One-sample hypothesis test skipped",
            ChecklistStatus::Warn,
            Some(String::from("No N / interval summary")),
            msg,
        ));
        if let Some(tab) = res.tabs.first_mut() {
            tab.footnotes.push(String::from(msg));
        }
    }
    if desc.visible_metrics.robust_spread || desc.quantile_estimator == QuantileEstimator::HarrellDavis {
        let msg = "Robust spread estimators (MAD, Sn, Qn) and Harrell-Davis quantiles require raw replicate observations and were omitted for pre-summarized input.";
        res.checklist.push(checklist_item(
            "Robust spread / Harrell-Davis quantiles skipped",
            ChecklistStatus::Warn,
            Some(String::from("Pre-summarized input")),
            msg,
        ));
        if let Some(tab) = res.tabs.first_mut() {
            tab.footnotes.push(String::from(msg));
        }
    }
}

fn populate_pooled_descriptive_sheet(
    res: &mut ResultSheet,
    pooled_series: &[IndexedPooledSeries],
    conf: ConfidenceLevel,
    desc: &DescriptiveSpec,
    p_fmt: PValueFormat,
) -> Result<(), StatsError> {
    let visible = &desc.visible_metrics;
    let mut pooled = Vec::with_capacity(pooled_series.len());
    for ps in pooled_series {
        let p = summarize_pre_summarized_points(&ps.label, &ps.points, conf)?;
        let ds_idx = Some(ps.data_set_index);
        push_scalar(res, "Mean", ds_idx, p.mean);
        if let Some(sd) = p.sd {
            push_scalar(res, "SD", ds_idx, sd);
        }
        pooled.push(p);
    }
    let mut tab = TabBuilder::new("desc-pooled", "Descriptive Statistics (Pooled)", ResultTabKind::DescriptiveSummary)
        .headers(pooled.iter().map(|p| p.label.as_str()))
        .row("Entered summary rows", pooled.iter().map(|p| count_cell(p.point_count)))
        .row("Total N", pooled.iter().map(|p| num_cell(p.total_n)));
    if visible.mean_sd_sem {
        tab.push_row("Pooled Mean", pooled.iter().map(|p| num_cell(p.mean))).push_row("Pooled SD", pooled.iter().map(|p| opt_num_cell(p.sd)));
    }
    if visible.ci_of_sd {
        tab.push_row(format!("{}% CI of SD", conf.percent()), pooled.iter().map(|p| opt_ci_cell(p.sd_ci)));
    }
    if visible.mean_sd_sem {
        tab.push_row("Pooled SEM", pooled.iter().map(|p| opt_num_cell(p.sem)));
    }
    if visible.ci_of_mean {
        tab.push_row(format!("{}% CI of Mean", conf.percent()), pooled.iter().map(|p| opt_ci_cell(p.mean_ci)));
    }
    res.tabs.push(tab.build());

    if let Some(mu0) = desc.hypothetical_value {
        let alpha = conf.alpha();
        let mut t_stats = Vec::with_capacity(pooled.len());
        let mut dfs = Vec::with_capacity(pooled.len());
        let mut p_vals = Vec::with_capacity(pooled.len());
        for p in &pooled {
            if p.total_n > 1.0
                && let Some(sem) = p.sem
                && sem.is_finite()
                && sem > 0.0
            {
                let df = p.total_n - 1.0;
                let t = (p.mean - mu0) / sem;
                let pv = student_t_two_sided_p(t, df)?;
                t_stats.push(Some(t));
                dfs.push(Some(df));
                p_vals.push(Some(pv));
            } else {
                t_stats.push(None);
                dfs.push(None);
                p_vals.push(None);
            }
        }
        res.tabs.push(
            TabBuilder::new("one-sample", "One-Sample Tests (Pooled)", ResultTabKind::MainSummary)
                .headers(pooled.iter().map(|p| p.label.as_str()))
                .row("Hypothetical value", pooled.iter().map(|_| num_cell(mu0)))
                .row("t statistic", t_stats.iter().map(|&v| opt_num_cell(v)))
                .row("df", dfs.iter().map(|&v| opt_num_cell(v)))
                .row("One-sample t P", p_vals.iter().map(|&v| v.map_or(ResultCell::Empty, |pv| p_cell_at_alpha(pv, p_fmt, alpha))))
                .footnote(
                    "Parametric one-sample t-test computed from pooled (Mean, SD, N); Wilcoxon signed-rank test requires raw replicate observations.",
                )
                .build(),
        );
    }

    res.checklist.push(checklist_item(
        "Pre-summarized input mode",
        ChecklistStatus::Info,
        None,
        "Moments were reconstructed from entered Mean, Spread, and N; quantiles and normality tests require raw replicates.",
    ));
    append_summary_mode_omitted_options_warnings(res, desc, true);
    Ok(())
}

fn populate_spread_only_descriptive_sheet(
    res: &mut ResultSheet,
    series: &[IndexedSpreadOnlySeries],
    desc: &DescriptiveSpec,
) -> Result<(), StatsError> {
    let visible = &desc.visible_metrics;
    let mode = series.first().map_or(SubcolumnMode::MeanSd, |s| s.mode);
    let spread_row_label = match mode {
        SubcolumnMode::MeanSem => "Entered SEM (single row)",
        _ => "Entered SD (single row)",
    };
    let spread_scalar_key = match mode {
        SubcolumnMode::MeanSem => "SEM",
        _ => "SD",
    };

    struct SpreadOnlySummary {
        label: String,
        row_count: usize,
        min_mean: f64,
        median_mean: f64,
        max_mean: f64,
        mean_of_means: f64,
        single_row_spread: Option<f64>,
    }

    let mut summaries = Vec::with_capacity(series.len());
    for s in series {
        let means: Vec<f64> = s.rows.iter().map(|(m, _)| *m).collect();
        validate_finite_slice(&means)?;
        let sorted = sorted_finite(&means);
        let (_, median_mean, _) = quartiles_hinge(&sorted).ok_or(StatsError::EmptyInput)?;
        let moments = SummaryMoments::from_slice(&means)?;
        let single_row_spread = if s.rows.len() == 1 { s.rows[0].1 } else { None };
        let ds_idx = Some(s.data_set_index);
        push_scalar(res, "Mean", ds_idx, moments.mean);
        if let Some(sp) = single_row_spread {
            push_scalar(res, spread_scalar_key, ds_idx, sp);
        }
        summaries.push(SpreadOnlySummary {
            label: s.label.clone(),
            row_count: s.rows.len(),
            min_mean: sorted[0],
            median_mean,
            max_mean: sorted[sorted.len() - 1],
            mean_of_means: moments.mean,
            single_row_spread,
        });
    }

    let mut tab = TabBuilder::new("desc-summary-no-n", "Descriptive Statistics (No N)", ResultTabKind::DescriptiveSummary)
        .headers(summaries.iter().map(|s| s.label.as_str()))
        .row("Entered summary rows", summaries.iter().map(|s| count_cell(s.row_count)));
    if visible.min_max_range {
        tab.push_row("Minimum (entered means)", summaries.iter().map(|s| num_cell(s.min_mean)));
    }
    if visible.quartiles {
        tab.push_row("Median (entered means)", summaries.iter().map(|s| num_cell(s.median_mean)));
    }
    if visible.min_max_range {
        tab.push_row("Maximum (entered means)", summaries.iter().map(|s| num_cell(s.max_mean)));
    }
    if visible.mean_sd_sem {
        tab.push_row("Mean (entered / unweighted)", summaries.iter().map(|s| num_cell(s.mean_of_means)))
            .push_row(spread_row_label, summaries.iter().map(|s| opt_num_cell(s.single_row_spread)));
    }
    tab.push_footnote(
        "Sample size N is not recorded in MeanSd/MeanSem subcolumns; pooled variance across multiple rows, SD/SEM conversion, confidence intervals, quantiles, and normality tests require N or raw replicates.",
    );
    res.tabs.push(tab.build());
    res.checklist.push(checklist_item(
        "Pre-summarized input without N",
        ChecklistStatus::Info,
        Some(format!("{mode:?}")),
        "Reported entered means and single-row spread without fabricating N; pooled variance, CIs, and inferential tests require N or raw replicates.",
    ));
    append_summary_mode_omitted_options_warnings(res, desc, false);
    Ok(())
}

struct IntervalSummaryRow {
    label: String,
    row_count: usize,
    min_center: f64,
    median_center: f64,
    max_center: f64,
    mean_center: f64,
    single_center: Option<f64>,
    single_sub1: Option<f64>,
    single_sub2: Option<f64>,
    single_lower: Option<f64>,
    single_upper: Option<f64>,
    single_width: Option<f64>,
}

fn summarize_interval_series(res: &mut ResultSheet, s: &IndexedIntervalSummarySeries, mode: SubcolumnMode) -> Result<IntervalSummaryRow, StatsError> {
    let centers: Vec<f64> = s.rows.iter().map(|(c, _, _)| *c).collect();
    validate_finite_slice(&centers)?;
    let sorted = sorted_finite(&centers);
    let (_, median_center, _) = quartiles_hinge(&sorted).ok_or(StatsError::EmptyInput)?;
    let moments = SummaryMoments::from_slice(&centers)?;
    let ds_idx = Some(s.data_set_index);

    let (single_center, single_sub1, single_sub2, single_lower, single_upper, single_width) = if s.rows.len() == 1 {
        let (c, a, b) = s.rows[0];
        match mode {
            SubcolumnMode::MeanLowHigh => {
                let lo = a.map(|down| c - down).filter(|v| v.is_finite());
                let hi = b.map(|up| c + up).filter(|v| v.is_finite());
                let width = match (a, b) {
                    (Some(down), Some(up)) if (down + up).is_finite() => Some(down + up),
                    _ => None,
                };
                (Some(c), a, b, lo, hi, width)
            }
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                let (lo, hi) = match (a, b) {
                    (Some(v1), Some(v2)) => (Some(v1.min(v2)), Some(v1.max(v2))),
                    other => other,
                };
                let width = match (lo, hi) {
                    (Some(v1), Some(v2)) if (v2 - v1).is_finite() => Some(v2 - v1),
                    _ => None,
                };
                (Some(c), lo, hi, lo, hi, width)
            }
            _ => (Some(c), a, b, None, None, None),
        }
    } else {
        (None, None, None, None, None, None)
    };

    let (center_key, center_val, lo_key, hi_key, width_key) = match mode {
        SubcolumnMode::MedianIqr => ("Median", single_center.unwrap_or(median_center), "Q1", "Q3", "IQR"),
        SubcolumnMode::UpperLowerLimits => ("Mean", moments.mean, "LowerLimit", "UpperLimit", "IntervalWidth"),
        _ => ("Mean", moments.mean, "LowerBound", "UpperBound", "IntervalWidth"),
    };
    push_scalar(res, center_key, ds_idx, center_val);
    push_opt_scalar(res, lo_key, ds_idx, single_lower);
    push_opt_scalar(res, hi_key, ds_idx, single_upper);
    push_opt_scalar(res, width_key, ds_idx, single_width);

    Ok(IntervalSummaryRow {
        label: s.label.clone(),
        row_count: s.rows.len(),
        min_center: sorted[0],
        median_center,
        max_center: sorted[sorted.len() - 1],
        mean_center: moments.mean,
        single_center,
        single_sub1,
        single_sub2,
        single_lower,
        single_upper,
        single_width,
    })
}

/// Populate descriptive statistics for pre-summarized interval/limit/quartile columns
/// (`MeanLowHigh`, `UpperLowerLimits`, and `MedianIqr`; Zar 2010, Ch. 3–4; Tukey 1977).
///
/// Never fabricates sample size `N`, `SD`, `SEM`, or parametric confidence intervals; for
/// `MedianIqr` the entered central value is reported strictly as a median rather than a mean.
fn populate_interval_summary_descriptive_sheet(
    res: &mut ResultSheet,
    series: &[IndexedIntervalSummarySeries],
    desc: &DescriptiveSpec,
) -> Result<(), StatsError> {
    let visible = &desc.visible_metrics;
    let mode = series.first().map_or(SubcolumnMode::MeanLowHigh, |s| s.mode);
    let mut summaries = Vec::with_capacity(series.len());
    for s in series {
        summaries.push(summarize_interval_series(res, s, mode)?);
    }

    let (tab_id, tab_title, entered_noun, footnote) = match mode {
        SubcolumnMode::MedianIqr => (
            "desc-summary-median-iqr",
            "Descriptive Statistics (Median & IQR)",
            "entered medians",
            "MedianIqr subcolumns store nonparametric quartiles [Median, Q1, Q3] without sample size N; arithmetic mean, SD, SEM, confidence intervals, normality tests, and inferential hypothesis tests require raw replicates or parametric Mean/SD/N summaries.",
        ),
        SubcolumnMode::UpperLowerLimits => (
            "desc-summary-limits",
            "Descriptive Statistics (Upper / Lower Limits)",
            "entered means",
            "UpperLowerLimits subcolumns store explicit bounds [Mean, Lower, Upper] without sample size N or parametric SD; pooled variance, CIs, and inferential tests require N and SD/SEM/%CV or raw replicates.",
        ),
        _ => (
            "desc-summary-interval",
            "Descriptive Statistics (Asymmetric Error Bounds)",
            "entered means",
            "MeanLowHigh subcolumns store asymmetric offsets [Mean, -Error, +Error] without sample size N or parametric SD; pooled variance, CIs, and inferential tests require N and SD/SEM/%CV or raw replicates.",
        ),
    };
    let mut tab = TabBuilder::new(tab_id, tab_title, ResultTabKind::DescriptiveSummary)
        .headers(summaries.iter().map(|s| s.label.as_str()))
        .row("Entered summary rows", summaries.iter().map(|s| count_cell(s.row_count)));
    if visible.min_max_range {
        tab.push_row(format!("Minimum ({entered_noun})"), summaries.iter().map(|s| num_cell(s.min_center)));
    }
    if visible.quartiles {
        tab.push_row(format!("Median ({entered_noun})"), summaries.iter().map(|s| num_cell(s.median_center)));
    }
    if visible.min_max_range {
        tab.push_row(format!("Maximum ({entered_noun})"), summaries.iter().map(|s| num_cell(s.max_center)));
    }
    match mode {
        SubcolumnMode::MedianIqr => {
            if visible.quartiles {
                tab.push_row("Entered Median (single row)", summaries.iter().map(|s| opt_num_cell(s.single_center)))
                    .push_row("Entered 25% Percentile / Q1 (single row)", summaries.iter().map(|s| opt_num_cell(s.single_lower)))
                    .push_row("Entered 75% Percentile / Q3 (single row)", summaries.iter().map(|s| opt_num_cell(s.single_upper)))
                    .push_row("Interquartile Range (IQR, single row)", summaries.iter().map(|s| opt_num_cell(s.single_width)));
            }
        }
        SubcolumnMode::UpperLowerLimits => {
            if visible.mean_sd_sem {
                tab.push_row("Mean (entered / unweighted)", summaries.iter().map(|s| num_cell(s.mean_center)));
            }
            if visible.min_max_range {
                tab.push_row("Entered Lower limit (single row)", summaries.iter().map(|s| opt_num_cell(s.single_lower)))
                    .push_row("Entered Upper limit (single row)", summaries.iter().map(|s| opt_num_cell(s.single_upper)))
                    .push_row("Interval width (single row)", summaries.iter().map(|s| opt_num_cell(s.single_width)));
            }
        }
        _ => {
            if visible.mean_sd_sem {
                tab.push_row("Mean (entered / unweighted)", summaries.iter().map(|s| num_cell(s.mean_center)))
                    .push_row("Entered -Error (single row)", summaries.iter().map(|s| opt_num_cell(s.single_sub1)))
                    .push_row("Entered +Error (single row)", summaries.iter().map(|s| opt_num_cell(s.single_sub2)));
            }
            if visible.min_max_range {
                tab.push_row("Lower bound (single row)", summaries.iter().map(|s| opt_num_cell(s.single_lower)))
                    .push_row("Upper bound (single row)", summaries.iter().map(|s| opt_num_cell(s.single_upper)))
                    .push_row("Interval width (single row)", summaries.iter().map(|s| opt_num_cell(s.single_width)));
            }
        }
    }
    tab.push_footnote(footnote);
    res.tabs.push(tab.build());

    res.checklist.push(checklist_item(
        "Pre-summarized interval/quartile input",
        ChecklistStatus::Info,
        Some(format!("{mode:?}")),
        "Reported entered central location and explicit interval/quartile bounds without fabricating N, SD, SEM, or inferential tests.",
    ));
    append_summary_mode_omitted_options_warnings(res, desc, false);
    Ok(())
}

fn build_descriptive_tab(
    summaries: &[DescriptiveSummary],
    conf: ConfidenceLevel,
    visible: &DescriptiveMetricVisibility,
    bootstrap_ci: Option<BootstrapCiSpec>,
    quantile_estimator: QuantileEstimator,
    trim_proportion: f64,
) -> ResultTab {
    let custom_pair = summaries.iter().find_map(|s| match (s.custom_lower_percentile, s.custom_upper_percentile) {
        (Some((p_lo, _)), Some((p_hi, _))) => Some((p_lo, p_hi)),
        _ => None,
    });
    let pct = conf.percent();
    let mut tab = TabBuilder::new("desc-summary", "Descriptive Statistics", ResultTabKind::DescriptiveSummary)
        .headers(summaries.iter().map(|s| s.label.as_str()))
        .row("Number of values", summaries.iter().map(|s| count_cell(s.n)))
        .row("Excluded values", summaries.iter().map(|s| count_cell(s.excluded_count)));
    if visible.min_max_range {
        tab.push_row("Minimum", summaries.iter().map(|s| num_cell(s.min)));
    }
    if visible.quartiles {
        tab.push_row("25% Percentile", summaries.iter().map(|s| num_cell(s.q1)))
            .push_row("Median", summaries.iter().map(|s| num_cell(s.median)))
            .push_row("75% Percentile", summaries.iter().map(|s| num_cell(s.q3)));
    }
    if visible.min_max_range {
        tab.push_row("Maximum", summaries.iter().map(|s| num_cell(s.max))).push_row("Range", summaries.iter().map(|s| num_cell(s.range)));
    }
    if visible.quartiles {
        tab.push_row("IQR", summaries.iter().map(|s| num_cell(s.iqr)));
    }
    if visible.robust_spread {
        tab.push_row("MAD (unscaled, data spread)", summaries.iter().map(|s| opt_num_cell(s.robust_spread.map(|r| r.mad_unscaled))))
            .push_row("MAD (scaled to σ, data spread)", summaries.iter().map(|s| opt_num_cell(s.robust_spread.map(|r| r.mad_scaled))))
            .push_row("Rousseeuw–Croux Sn (data spread)", summaries.iter().map(|s| opt_num_cell(s.robust_spread.and_then(|r| r.sn))))
            .push_row("Rousseeuw–Croux Qn (data spread)", summaries.iter().map(|s| opt_num_cell(s.robust_spread.and_then(|r| r.qn))));
    }
    if visible.mean_sd_sem {
        tab.push_row("Mean", summaries.iter().map(|s| num_cell(s.mean))).push_row("Std. Deviation", summaries.iter().map(|s| opt_num_cell(s.sd)));
    }
    if visible.ci_of_sd {
        tab.push_row("CI of SD", summaries.iter().map(|s| opt_ci_cell(s.sd_ci)));
    }
    if visible.mean_sd_sem {
        tab.push_row("Std. Error of Mean", summaries.iter().map(|s| opt_num_cell(s.sem)));
    }
    if visible.ci_of_mean {
        tab.push_row(format!("{pct}% CI of Mean"), summaries.iter().map(|s| opt_ci_cell(s.mean_ci)));
    }
    if visible.trimmed_mean {
        append_trimmed_mean_rows(&mut tab, summaries, pct, trim_proportion);
    }
    if visible.ci_of_median {
        tab.push_row(format!("{pct}% CI of Median"), summaries.iter().map(|s| opt_ci_cell(s.median_ci.map(|m| (m.lower, m.upper)))))
            .push_row("Median CI actual confidence (%)", summaries.iter().map(|s| opt_num_cell(s.median_ci.map(|m| m.actual_confidence_percent))));
    }
    if let Some(boot_spec) = bootstrap_ci {
        append_descriptive_bootstrap_rows(&mut tab, summaries, pct, visible.quartiles, boot_spec, quantile_estimator);
    }
    if visible.cv_percent {
        tab.push_row("Coefficient of variation (%)", summaries.iter().map(|s| opt_num_cell(s.cv_percent)));
    }
    if visible.geometric_mean {
        tab.push_row("Geometric mean", summaries.iter().map(|s| opt_num_cell(s.geometric_mean)))
            .push_row("Geometric SD factor", summaries.iter().map(|s| opt_num_cell(s.geometric_sd_factor)))
            .push_row(format!("{pct}% CI of Geometric mean"), summaries.iter().map(|s| opt_ci_cell(s.geometric_mean_ci)));
    }
    if visible.harmonic_mean {
        tab.push_row("Harmonic mean", summaries.iter().map(|s| opt_num_cell(s.harmonic_mean)))
            .push_row(format!("{pct}% CI of Harmonic mean"), summaries.iter().map(|s| opt_ci_cell(s.harmonic_mean_ci)));
    }
    if visible.quadratic_mean {
        tab.push_row("Quadratic mean (RMS)", summaries.iter().map(|s| num_cell(s.quadratic_mean)))
            .push_row(format!("{pct}% CI of Quadratic mean (RMS)"), summaries.iter().map(|s| opt_ci_cell(s.quadratic_mean_ci)));
    }
    if visible.skewness_kurtosis {
        tab.push_row("Skewness", summaries.iter().map(|s| opt_num_cell(s.skewness)))
            .push_row("Excess kurtosis", summaries.iter().map(|s| opt_num_cell(s.excess_kurtosis)));
    }
    if visible.sum {
        tab.push_row("Sum", summaries.iter().map(|s| num_cell(s.sum)));
    }
    if let Some((p_lo, p_hi)) = custom_pair {
        let est_tag = match quantile_estimator {
            QuantileEstimator::HyndmanFanType6 => "Type 6",
            QuantileEstimator::HarrellDavis => "Harrell-Davis",
        };
        tab.push_row(format!("{p_lo}% Percentile ({est_tag})"), summaries.iter().map(|s| opt_num_cell(s.custom_lower_percentile.map(|(_, v)| v))))
            .push_row(format!("{p_hi}% Percentile ({est_tag})"), summaries.iter().map(|s| opt_num_cell(s.custom_upper_percentile.map(|(_, v)| v))));
        if quantile_estimator == QuantileEstimator::HyndmanFanType6 {
            tab.push_footnote(format!(
                "Standard quartiles (25%, Median, 75%) and custom percentiles ({p_lo}%, {p_hi}%) use Hyndman & Fan (1996) Type 6 (p(n + 1) linear interpolation)."
            ));
        }
    }
    if quantile_estimator == QuantileEstimator::HarrellDavis {
        tab.push_footnote(
            "Quartiles (25% Percentile, Median, 75% Percentile) and any custom percentiles use the Harrell-Davis (1982) regularized-incomplete-beta weighted order-statistic quantile estimator.",
        );
    }
    if visible.robust_spread {
        tab.push_footnote(
            "Robust spread estimators (unscaled MAD, consistency-scaled MAD = 1.4826 * MAD [Hampel 1974], and Rousseeuw & Croux [1993] Sn and Qn with finite-sample corrections) describe the spread of the data in original units, not the precision (standard error) of a location estimate.",
        );
    }
    if visible.ci_of_sd {
        tab.push_footnote(format!(
            "{pct}% CI of SD uses exact chi-square variance bounds under a normal-theory Gaussian assumption; skewed or heavy-tailed distributions are sensitive to non-normality."
        ));
    }
    tab.build()
}

fn append_trimmed_mean_rows(tab: &mut TabBuilder, summaries: &[DescriptiveSummary], pct: f64, trim_proportion: f64) {
    let trim_pct = trim_proportion * 100.0;
    tab.push_row(
        format!("Trimmed mean ({trim_pct:.0}% per tail)"),
        summaries.iter().map(|s| opt_num_cell(s.trimmed_mean_summary.map(|t| t.trimmed_mean))),
    )
    .push_row("Winsorized variance", summaries.iter().map(|s| opt_num_cell(s.trimmed_mean_summary.and_then(|t| t.winsorized_variance))))
    .push_row("Winsorized SD", summaries.iter().map(|s| opt_num_cell(s.trimmed_mean_summary.and_then(|t| t.winsorized_sd))))
    .push_row("Std. Error of Trimmed mean", summaries.iter().map(|s| opt_num_cell(s.trimmed_mean_summary.and_then(|t| t.trimmed_se))))
    .push_row(
        format!("{pct}% CI of Trimmed mean"),
        summaries.iter().map(|s| opt_ci_cell(s.trimmed_mean_summary.and_then(|t| t.trimmed_mean_ci))),
    )
    .push_row(
        "Values trimmed per tail",
        summaries.iter().map(|s| match s.trimmed_mean_summary {
            Some(t) => count_cell(t.trimmed_per_tail),
            None => opt_num_cell(None),
        }),
    )
    .push_row(
        "Effective N (after trimming)",
        summaries.iter().map(|s| match s.trimmed_mean_summary {
            Some(t) => count_cell(t.effective_n),
            None => opt_num_cell(None),
        }),
    )
    .push_footnote(format!(
        "Trimmed mean trims {trim_pct:.1}% (g = floor({trim_proportion:.4} * n)) from each tail; Winsorized variance and SE of the trimmed mean follow Tukey & McLaughlin (1963) and Wilcox (2017, §3.3)."
    ));
}

fn append_descriptive_bootstrap_rows(
    tab: &mut TabBuilder,
    summaries: &[DescriptiveSummary],
    pct: f64,
    show_quartiles: bool,
    boot_spec: BootstrapCiSpec,
    quantile_estimator: QuantileEstimator,
) {
    let method_label = match boot_spec.method {
        BootstrapCiMethod::Bca => "BCa",
        BootstrapCiMethod::Percentile => "Percentile",
    };
    let quant_suffix = match quantile_estimator {
        QuantileEstimator::HyndmanFanType6 => String::from(method_label),
        QuantileEstimator::HarrellDavis => format!("Harrell-Davis, {method_label}"),
    };
    tab.push_row(
        format!("{pct}% Bootstrap CI of Median ({quant_suffix})"),
        summaries.iter().map(|s| match (&s.median_bootstrap_ci, &s.median_bootstrap_ci_error) {
            (Some(b), _) => opt_ci_cell(Some((b.lower, b.upper))),
            (None, Some(reason)) => text_cell(format!("N/A ({reason})")),
            (None, None) => opt_ci_cell(None),
        }),
    )
    .push_row("Bootstrap SE of Median", summaries.iter().map(|s| opt_num_cell(s.median_bootstrap_ci.map(|b| b.bootstrap_se))));
    if quantile_estimator == QuantileEstimator::HarrellDavis && show_quartiles {
        tab.push_row(
            format!("{pct}% Bootstrap CI of 25% Percentile ({quant_suffix})"),
            summaries.iter().map(|s| opt_ci_cell(s.q1_bootstrap_ci.map(|b| (b.lower, b.upper)))),
        )
        .push_row(
            format!("{pct}% Bootstrap CI of 75% Percentile ({quant_suffix})"),
            summaries.iter().map(|s| opt_ci_cell(s.q3_bootstrap_ci.map(|b| (b.lower, b.upper)))),
        );
    }
    tab.push_row("Bootstrap resamples (B)", summaries.iter().map(|_| count_cell(boot_spec.resamples as usize)))
        .push_row("Bootstrap seed", summaries.iter().map(|_| text_cell(boot_spec.seed.to_string())))
        .push_footnote(format!(
            "{pct}% Bootstrap CI of Median uses deterministic nonparametric resampling ({quant_suffix}, B = {}, seed = {}; Efron 1987; Efron & Tibshirani 1993).",
            boot_spec.resamples, boot_spec.seed
        ));
    for s in summaries {
        if let Some(ref reason) = s.median_bootstrap_ci_error {
            tab.push_footnote(format!("{}: Bootstrap CI of median unavailable ({reason}).", s.label));
        } else if let Some(b) = s.median_bootstrap_ci
            && b.dropped_resamples > 0
        {
            tab.push_footnote(format!("{}: {} degenerate bootstrap resample(s) out of {} were omitted.", s.label, b.dropped_resamples, b.resamples));
        }
    }
}

fn finite_ratio_cell(val: Option<f64>) -> ResultCell {
    match val {
        Some(v) if v.is_finite() => num_cell(v),
        Some(v) if v.is_infinite() && v.is_sign_positive() => text_cell("> 1e308"),
        _ => ResultCell::Empty,
    }
}

/// Stephens (1974) / D'Agostino & Stephens (1986) Case 3 finite-sample factor
/// `1 + 0.75/n + 2.25/n^2` relating unadjusted Anderson–Darling `A^2` (Anderson & Darling 1954)
/// to small-sample-modified `A^{2*} = A^2 * (1 + 0.75/n + 2.25/n^2)`.
fn stephens_ad_case3_factor(n: usize) -> f64 {
    let nf = n as f64;
    1.0 + 0.75 / nf + 2.25 / (nf * nf)
}

fn push_normality_outcome_scalars(res: &mut ResultSheet, ds_idx: Option<usize>, keys: (&str, &str), outcome: Option<&NormalityTestOutcome>) {
    if let Some(o) = outcome {
        push_scalar(res, keys.0, ds_idx, o.statistic);
        push_scalar(res, keys.1, ds_idx, o.p_value);
    }
}

fn push_anderson_darling_scalars(
    res: &mut ResultSheet,
    ds_idx: Option<usize>,
    keys: (&str, &str, &str),
    n: usize,
    outcome: Option<&NormalityTestOutcome>,
) {
    if let Some(o) = outcome {
        if n > 0 {
            push_scalar(res, keys.0, ds_idx, o.statistic / stephens_ad_case3_factor(n));
        }
        push_scalar(res, keys.1, ds_idx, o.statistic);
        push_scalar(res, keys.2, ds_idx, o.p_value);
    }
}

/// Publish per-data-set normality and lognormality test statistics and *p*-values as
/// [`ResultScalarEntry`](curvebook_doc::ResultScalarEntry) values.
///
/// Emits:
/// - Gaussian normality tests: `DAgostinoPearsonK2`, `DAgostinoPearsonP`, `ShapiroWilkW`,
///   `ShapiroWilkP`, `AndersonDarlingA2` (Anderson & Darling 1954 unadjusted $A^2$),
///   `AndersonDarlingA2Star` (Stephens 1974 / D'Agostino & Stephens 1986 modified $A^{2*}$),
///   `AndersonDarlingP`, `KolmogorovSmirnovD`, `KolmogorovSmirnovP`.
/// - Lognormal tests (strictly positive data): `LognormalDAgostinoPearsonK2`,
///   `LognormalDAgostinoPearsonP`, `LognormalShapiroWilkW`, `LognormalShapiroWilkP`,
///   `LognormalAndersonDarlingA2`, `LognormalAndersonDarlingA2Star`, `LognormalAndersonDarlingP`,
///   `LognormalKolmogorovSmirnovD`, `LognormalKolmogorovSmirnovP`.
/// - Relative likelihood comparison: `ImpossibleNonPositiveCount`, `NormalVsLognormalLogLR`,
///   `PNormal`, `PLognormal`.
fn push_normality_battery_scalars(res: &mut ResultSheet, ds_idx: Option<usize>, bat: &NormalityBatteryResult) {
    push_scalar(res, "ImpossibleNonPositiveCount", ds_idx, bat.n_impossible_nonpositive as f64);
    push_normality_outcome_scalars(res, ds_idx, ("DAgostinoPearsonK2", "DAgostinoPearsonP"), bat.dagostino_pearson.as_ref());
    push_normality_outcome_scalars(res, ds_idx, ("ShapiroWilkW", "ShapiroWilkP"), bat.shapiro_wilk.as_ref());
    push_anderson_darling_scalars(
        res,
        ds_idx,
        ("AndersonDarlingA2", "AndersonDarlingA2Star", "AndersonDarlingP"),
        bat.n,
        bat.anderson_darling.as_ref(),
    );
    push_normality_outcome_scalars(res, ds_idx, ("KolmogorovSmirnovD", "KolmogorovSmirnovP"), bat.kolmogorov_smirnov.as_ref());
    push_normality_outcome_scalars(
        res,
        ds_idx,
        ("LognormalDAgostinoPearsonK2", "LognormalDAgostinoPearsonP"),
        bat.lognormal_dagostino_pearson.as_ref(),
    );
    push_normality_outcome_scalars(res, ds_idx, ("LognormalShapiroWilkW", "LognormalShapiroWilkP"), bat.lognormal_shapiro_wilk.as_ref());
    push_anderson_darling_scalars(
        res,
        ds_idx,
        ("LognormalAndersonDarlingA2", "LognormalAndersonDarlingA2Star", "LognormalAndersonDarlingP"),
        bat.n,
        bat.lognormal_anderson_darling.as_ref(),
    );
    push_normality_outcome_scalars(
        res,
        ds_idx,
        ("LognormalKolmogorovSmirnovD", "LognormalKolmogorovSmirnovP"),
        bat.lognormal_kolmogorov_smirnov.as_ref(),
    );
    push_opt_scalar(res, "NormalVsLognormalLogLR", ds_idx, bat.normal_vs_lognormal_log_lr);
    push_opt_scalar(res, "PNormal", ds_idx, bat.prob_normal);
    push_opt_scalar(res, "PLognormal", ds_idx, bat.prob_lognormal);
}

fn build_normality_tab(summaries: &[DescriptiveSummary], batteries: &[NormalityBatteryResult], p_fmt: PValueFormat, alpha: f64) -> ResultTab {
    type OutcomeAccessor = fn(&NormalityBatteryResult) -> Option<&NormalityTestOutcome>;
    const TESTS: &[(&str, &str, OutcomeAccessor)] = &[
        ("D'Agostino-Pearson K2", "D'Agostino-Pearson P", |b| b.dagostino_pearson.as_ref()),
        ("Shapiro-Wilk W", "Shapiro-Wilk P", |b| b.shapiro_wilk.as_ref()),
        ("Anderson-Darling A2*", "Anderson-Darling P", |b| b.anderson_darling.as_ref()),
        ("Kolmogorov-Smirnov D", "Kolmogorov-Smirnov P", |b| b.kolmogorov_smirnov.as_ref()),
        ("Lognormal D'Agostino-Pearson K2", "Lognormal D'Agostino-Pearson P", |b| b.lognormal_dagostino_pearson.as_ref()),
        ("Lognormal Shapiro-Wilk W", "Lognormal Shapiro-Wilk P", |b| b.lognormal_shapiro_wilk.as_ref()),
        ("Lognormal Anderson-Darling A2*", "Lognormal Anderson-Darling P", |b| b.lognormal_anderson_darling.as_ref()),
        ("Lognormal Kolmogorov-Smirnov D", "Lognormal Kolmogorov-Smirnov P", |b| b.lognormal_kolmogorov_smirnov.as_ref()),
    ];
    let mut tab = TabBuilder::new("normality", "Normality & Lognormality Tests", ResultTabKind::Diagnostics)
        .headers(summaries.iter().map(|s| s.label.as_str()))
        .row("Number of impossible (<=0)", batteries.iter().map(|b| count_cell(b.n_impossible_nonpositive)));
    for &(stat_lbl, p_lbl, get) in TESTS {
        tab.push_row(stat_lbl, batteries.iter().map(|b| get(b).map_or(ResultCell::Empty, |o| num_cell(o.statistic))))
            .push_row(p_lbl, batteries.iter().map(|b| get(b).map_or(ResultCell::Empty, |o| p_cell_at_alpha(o.p_value, p_fmt, alpha))));
    }
    tab.row("Normal vs. Lognormal log-LR", batteries.iter().map(|b| opt_num_cell(b.normal_vs_lognormal_log_lr)))
        .row("Likelihood ratio (Normal/Lognormal)", batteries.iter().map(|b| finite_ratio_cell(b.normal_vs_lognormal_lr)))
        .row("Likelihood ratio (Lognormal/Normal)", batteries.iter().map(|b| finite_ratio_cell(b.lognormal_vs_normal_lr)))
        .row("P(Normal)", batteries.iter().map(|b| opt_num_cell(b.prob_normal)))
        .row("P(Lognormal)", batteries.iter().map(|b| opt_num_cell(b.prob_lognormal)))
        .row("Preferred distribution", batteries.iter().map(|b| b.preferred_distribution.map_or(ResultCell::Empty, |p| text_cell(p.label()))))
        .build()
}

fn append_normality_checklist(
    checklist: &mut Vec<ChecklistItem>,
    summaries: &[DescriptiveSummary],
    batteries: &[NormalityBatteryResult],
    alpha: f64,
) {
    for (s, b) in summaries.iter().zip(batteries.iter()) {
        if let Some(sw) = &b.shapiro_wilk {
            if sw.p_value <= alpha {
                checklist.push(checklist_item(
                    format!("Normality ({})", s.label),
                    ChecklistStatus::Warn,
                    Some(format!("Shapiro-Wilk W = {:.4}, p = {:.4}", sw.statistic, sw.p_value)),
                    format!(
                        "Shapiro-Wilk W = {:.4}, p = {:.4} indicates significant departure from Gaussian normality; inspect the Normal Q-Q and Normality & Lognormality Tests tabs.",
                        sw.statistic, sw.p_value
                    ),
                ));
            } else {
                checklist.push(checklist_item(
                    format!("Normality ({})", s.label),
                    ChecklistStatus::Info,
                    Some(format!("Shapiro-Wilk W = {:.4}, p = {:.4}", sw.statistic, sw.p_value)),
                    "No violation detected by Shapiro-Wilk. Small samples can give this check low power.",
                ));
            }
        }
    }
}

fn append_one_sample_tab(
    res: &mut ResultSheet,
    raw_series: &[IndexedRawSeries],
    mu0: f64,
    conf: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<(), StatsError> {
    if !mu0.is_finite() {
        return Err(StatsError::InvalidParameter { name: "hypothetical_value", value: mu0 });
    }
    let t_results: Vec<_> = raw_series.iter().map(|s| one_sample_t_test(&s.values, mu0, true, conf).ok()).collect();
    let w_results: Vec<_> = raw_series.iter().map(|s| one_sample_wilcoxon(&s.values, mu0, true, conf).ok()).collect();
    let alpha = conf.alpha();
    res.tabs.push(
        TabBuilder::new("one-sample", "One-Sample Tests", ResultTabKind::MainSummary)
            .headers(raw_series.iter().map(|s| s.label.as_str()))
            .row("Hypothetical value", raw_series.iter().map(|_| num_cell(mu0)))
            .row("t statistic", t_results.iter().map(|r| r.as_ref().map_or(ResultCell::Empty, |t| num_cell(t.t_statistic))))
            .row("df", t_results.iter().map(|r| r.as_ref().map_or(ResultCell::Empty, |t| num_cell(t.df))))
            .row("One-sample t P", t_results.iter().map(|r| r.as_ref().map_or(ResultCell::Empty, |t| p_cell_at_alpha(t.p_value, p_fmt, alpha))))
            .row("Wilcoxon signed-rank W", w_results.iter().map(|r| r.as_ref().map_or(ResultCell::Empty, |w| num_cell(w.w_stat))))
            .row("Wilcoxon P", w_results.iter().map(|r| r.as_ref().map_or(ResultCell::Empty, |w| p_cell_at_alpha(w.p_value, p_fmt, alpha))))
            .build(),
    );
    Ok(())
}

/// Execute [`OutlierSpec`] on a [`DataSheet`] and emit a [`ResultSheet`].
pub fn run_outlier_analysis(sheet: &DataSheet, spec: &AnalysisSpec, outlier_spec: OutlierSpec) -> Result<ResultSheet, StatsError> {
    let mut res = init_result_sheet(spec)?;
    let extracted = extract_indexed_series_for_descriptive(sheet, &spec.selected_data_sets, SubcolumnAggregation::PooledGrandSample)?;
    let raw_series = extracted.raw;
    if raw_series.is_empty() {
        if !extracted.pooled.is_empty() || !extracted.no_n_summary.is_empty() || !extracted.interval_summary.is_empty() {
            enforce_summary_mode_matrix(sheet, &AnalysisKind::OutlierDetection(outlier_spec))?;
            return Err(StatsError::RequiresRawReplicates);
        }
        return Err(StatsError::EmptyInput);
    }
    enforce_summary_mode_matrix(sheet, &AnalysisKind::OutlierDetection(outlier_spec))?;
    let mut tab = TabBuilder::new("outliers", "Identified Outliers", ResultTabKind::MainSummary).headers([
        "Column",
        "Row Index (1-based)",
        "Value",
        "Statistic",
        "Threshold / P",
    ]);
    let mut total_flagged = 0_usize;

    for series in &raw_series {
        let ds_idx = Some(series.data_set_index);
        let vals = &series.values;
        let flags = match outlier_spec {
            OutlierSpec::Grubbs { alpha, iterative } => grubbs_outliers(vals, alpha, iterative)?.outliers,
            OutlierSpec::Rout { fdr_q_percent } => {
                let r = rout_outliers(vals, fdr_q_percent)?;
                push_scalar(&mut res, "RobustCenter", ds_idx, r.robust_center);
                push_scalar(&mut res, "RSDR", ds_idx, r.rsdr);
                r.outliers
            }
        };
        push_scalar(&mut res, "OutlierCount", ds_idx, flags.len() as f64);
        for f in flags {
            total_flagged += 1;
            let table_row_1based = series.row_indices.get(f.index).copied().unwrap_or(f.index) + 1;
            let stat_cell = if f.score.is_infinite() { text_cell("∞") } else { num_cell(f.score) };
            tab.push_row(
                format!("Outlier {total_flagged}"),
                [text_cell(series.label.clone()), count_cell(table_row_1based), num_cell(f.value), stat_cell, num_cell(f.threshold_or_p)],
            );
        }
    }

    res.tabs.push(tab.build());
    res.checklist.push(checklist_item(
        "Outlier scan",
        if total_flagged > 0 { ChecklistStatus::Info } else { ChecklistStatus::Pass },
        Some(format!("{total_flagged} flagged")),
        if total_flagged > 0 {
            "Observations exceeded the configured outlier threshold and are listed in the Identified Outliers tab; experimental provenance determines data validity."
        } else {
            "No observations exceeded the configured outlier threshold."
        },
    ));
    let analyzed_total: usize = raw_series.iter().map(|s| s.values.len()).sum();
    let excluded_total: usize = extracted.total_excluded_cells;
    let ignored_total: usize = extracted.ignored_non_numeric.iter().map(|(_, c)| *c).sum();
    res.observation_accounting = Some(unpaired_observation_accounting(analyzed_total, ignored_total, excluded_total));
    append_ignored_text_checklist_and_footnote(&mut res, "outlier analysis", &extracted.ignored_non_numeric);
    sanitize_result_sheet_floats(&mut res)?;
    Ok(res)
}

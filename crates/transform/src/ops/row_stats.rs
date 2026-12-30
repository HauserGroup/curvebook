//! Per-row replicate summary statistics (`AnalysisKind::RowStatistics`, `R23.3`).
//!
//! Computes row-wise totals, arithmetic means (with SD, SEM, `%CV`, Student-*t* CI, or Min/Max),
//! medians (with Type-6 quartiles/IQR, Min/Max, or Type-7 custom percentiles), and geometric means
//! (with geometric SD factor or back-transformed *t*-CI over strictly positive replicates) across
//! `Xy`, `Grouped`, `Column`, and `MultipleVariables` tables, emitting both structured result tabs
//! and a validated downstream-analyzable [`DataSheet`].
//!
//! References:
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages.
//!   *The American Statistician*, 50(4), 361–365. `doi:10.1080/00031305.1996.10473566`.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Prentice Hall.
//! - Motulsky, H. (2018). *Intuitive Biostatistics: A Nonmathematical Guide to Statistical Thinking*
//!   (4th ed.). Oxford University Press.

use std::collections::HashMap;

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSetColumn, DataSheet, GroupedTable, MAX_TITLE_BYTES, MultipleVariablesTable, ResultCell,
    ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, RowStatisticsSpec, RowSummaryKind, SubcolumnMode, SummarizedPoint,
    TableArchetype, VariableColumn, VariableRole, XyTable,
};
use curvebook_math::{dist, quantile_type7_sorted, sum};

use crate::error::TransformError;
use crate::ops::{TransformContext, bounded_suffixed_str, fallback_row_labels, resolve_selected_columns};
use crate::sheet_helpers::{AnalyzableShellSpec, clone_analyzable_shell};

/// Default upper percentile (`90%`, paired with symmetric `10%`) for [`RowSummaryKind::MedianPercentiles`].
const DEFAULT_UPPER_PERCENTILE: f64 = 90.0;

/// Re-exported canonical Hyndman & Fan (1996) Type-6 sample quantile from [`curvebook_math`].
pub use curvebook_math::quantile_type6_sorted;

#[derive(Debug, Clone, Copy, Default)]
struct RowMetrics {
    n: usize,
    n_unknown: bool,
    total: Option<f64>,
    mean: Option<f64>,
    sd: Option<f64>,
    sem: Option<f64>,
    cv_percent: Option<f64>,
    mean_ci: Option<(f64, f64)>,
    min: Option<f64>,
    max: Option<f64>,
    range: Option<f64>,
    q1: Option<f64>,
    median: Option<f64>,
    q3: Option<f64>,
    iqr: Option<f64>,
    p_low: Option<f64>,
    p_high: Option<f64>,
    geo_mean: Option<f64>,
    geo_sd_factor: Option<f64>,
    geo_ci: Option<(f64, f64)>,
    has_non_positive: bool,
    mean_zero_var_ci_omitted: bool,
    geo_zero_var_ci_omitted: bool,
    geo_range_omitted: bool,
}

#[derive(Default)]
struct RowStatsScratch {
    active: Vec<f64>,
    sorted: Vec<f64>,
    logs: Vec<f64>,
    t_cache: HashMap<u64, Option<f64>>,
}

impl RowStatsScratch {
    fn t_crit(&mut self, alpha: f64, df: f64) -> Option<f64> {
        *self.t_cache.entry(df.to_bits()).or_insert_with(|| dist::student_t_two_sided_isf(alpha, df).ok().filter(|v| v.is_finite()))
    }
}

impl RowMetrics {
    fn from_raw_replicates(values: &[f64], alpha: f64, upper_p: f64, scratch: &mut RowStatsScratch) -> Self {
        let n = values.len();
        if n == 0 {
            return Self::default();
        }
        let total = Some(sum::sum(values)).filter(|v| v.is_finite());
        let moments = sum::SummaryMoments::from_slice(values).ok();
        let mean = moments.as_ref().map(|m| m.mean).filter(|v| v.is_finite());
        let sd = moments.as_ref().and_then(|m| m.sample_sd().ok()).filter(|v| v.is_finite());
        let sem = moments.as_ref().and_then(|m| m.sem().ok()).filter(|v| v.is_finite());
        let cv_percent = match (mean, sd) {
            (Some(m), Some(s)) if m != 0.0 => {
                let cv = (100.0 * s) / m.abs();
                cv.is_finite().then_some(cv)
            }
            _ => None,
        };
        #[allow(clippy::cast_precision_loss)]
        let t_crit = if n >= 2 { scratch.t_crit(alpha, (n - 1) as f64) } else { None };
        let row_is_constant = n >= 2 && sum::varies_only_by_rounding(values);
        let mut mean_zero_var_ci_omitted = false;
        let mean_ci = match (mean, sem, t_crit) {
            (Some(_), Some(se), Some(_)) if se == 0.0 || row_is_constant => {
                mean_zero_var_ci_omitted = true;
                None
            }
            (Some(m), Some(se), Some(t)) => {
                let lo = m - t * se;
                let hi = m + t * se;
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }
            _ => None,
        };

        scratch.sorted.clear();
        scratch.sorted.extend_from_slice(values);
        scratch.sorted.sort_unstable_by(f64::total_cmp);
        let min = scratch.sorted.first().copied().filter(|v| v.is_finite());
        let max = scratch.sorted.last().copied().filter(|v| v.is_finite());
        let range = match (min, max) {
            (Some(lo), Some(hi)) => {
                let r = hi - lo;
                r.is_finite().then_some(r)
            }
            _ => None,
        };
        let q1 = quantile_type6_sorted(&scratch.sorted, 0.25);
        let median = quantile_type6_sorted(&scratch.sorted, 0.50);
        let q3 = quantile_type6_sorted(&scratch.sorted, 0.75);
        let iqr = match (q1, q3) {
            (Some(a), Some(b)) => {
                let d = b - a;
                d.is_finite().then_some(d)
            }
            _ => None,
        };
        let lower_p = 100.0 - upper_p;
        let p_low = quantile_type7_sorted(&scratch.sorted, lower_p / 100.0).filter(|v| v.is_finite());
        let p_high = quantile_type7_sorted(&scratch.sorted, upper_p / 100.0).filter(|v| v.is_finite());

        let has_non_positive = values.iter().any(|&v| v <= 0.0);
        let mut geo_zero_var_ci_omitted = false;
        let mut geo_range_omitted = false;
        let (geo_mean, geo_sd_factor, geo_ci) = if has_non_positive {
            (None, None, None)
        } else if let Some(&first) = values.first()
            && values.iter().all(|&v| v == first)
        {
            if n >= 2 {
                geo_zero_var_ci_omitted = true;
            }
            (first.is_finite().then_some(first), (n >= 2).then_some(1.0), None)
        } else {
            scratch.logs.clear();
            scratch.logs.extend(values.iter().map(|v| v.ln()));
            let log_moments = sum::SummaryMoments::from_slice(&scratch.logs).ok();
            let ml = log_moments.as_ref().map(|m| m.mean).filter(|v| v.is_finite());
            let sl = log_moments.as_ref().and_then(|m| m.sample_sd().ok()).filter(|v| v.is_finite());
            let seml = log_moments.as_ref().and_then(|m| m.sem().ok()).filter(|v| v.is_finite());
            let gm = ml.map(f64::exp).filter(|v| v.is_finite() && *v > 0.0);
            if ml.is_some() && gm.is_none() {
                geo_range_omitted = true;
            }
            let gsd = sl.map(f64::exp).filter(|v| v.is_finite() && *v > 0.0);
            let logs_constant = n >= 2 && sum::varies_only_by_rounding(&scratch.logs);
            let gci = match (ml, seml, t_crit) {
                (Some(_), Some(se), Some(_)) if se == 0.0 || logs_constant => {
                    geo_zero_var_ci_omitted = true;
                    None
                }
                (Some(m), Some(se), Some(t)) => {
                    let lo = (m - t * se).exp();
                    let hi = (m + t * se).exp();
                    if lo.is_finite() && lo > 0.0 && hi.is_finite() && hi > 0.0 {
                        Some((lo, hi))
                    } else {
                        geo_range_omitted = true;
                        None
                    }
                }
                _ => None,
            };
            (gm, gsd, gci)
        };

        Self {
            n,
            n_unknown: false,
            total,
            mean,
            sd,
            sem,
            cv_percent,
            mean_ci,
            min,
            max,
            range,
            q1,
            median,
            q3,
            iqr,
            p_low,
            p_high,
            geo_mean,
            geo_sd_factor,
            geo_ci,
            has_non_positive,
            mean_zero_var_ci_omitted,
            geo_zero_var_ci_omitted,
            geo_range_omitted,
        }
    }

    fn from_pre_summarized_no_n(mode: SubcolumnMode, subcells: &[Cell]) -> Self {
        let mut m = Self { n_unknown: true, ..Self::default() };
        match mode {
            SubcolumnMode::MeanSd => {
                m.mean = subcells.first().and_then(Cell::active_number);
                m.sd = subcells.get(1).and_then(Cell::active_number).filter(|&s| s >= 0.0);
                if let (Some(mean), Some(sd)) = (m.mean, m.sd)
                    && mean != 0.0
                {
                    let cv = (100.0 * sd) / mean.abs();
                    m.cv_percent = cv.is_finite().then_some(cv);
                }
            }
            SubcolumnMode::MeanSem => {
                m.mean = subcells.first().and_then(Cell::active_number);
                m.sem = subcells.get(1).and_then(Cell::active_number).filter(|&s| s >= 0.0);
            }
            SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits => {
                // Error-bar offsets and CI/error limits are not raw sample extrema, so Min/Max/Range stay blank.
                m.mean = subcells.first().and_then(Cell::active_number);
            }
            SubcolumnMode::MedianIqr => {
                m.median = subcells.first().and_then(Cell::active_number);
                m.q1 = subcells.get(1).and_then(Cell::active_number);
                m.q3 = subcells.get(2).and_then(Cell::active_number);
                if let (Some(q1), Some(q3)) = (m.q1, m.q3)
                    && q3 >= q1
                {
                    let iqr = q3 - q1;
                    m.iqr = iqr.is_finite().then_some(iqr);
                }
            }
            _ => {}
        }
        m
    }

    fn from_summarized_point(pt: SummarizedPoint, alpha: f64, scratch: &mut RowStatsScratch) -> Self {
        if !pt.mean.is_finite() || !pt.n.is_finite() || pt.n <= 0.0 {
            return Self::default();
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n_usize = pt.n.round().max(1.0) as usize;
        let mean = Some(pt.mean);
        let total = (pt.mean * pt.n).is_finite().then_some(pt.mean * pt.n);
        let sd = (pt.n >= 2.0 && pt.sd.is_finite()).then_some(pt.sd);
        let sem = sd.map(|s| s / pt.n.sqrt()).filter(|v| v.is_finite());
        let cv_percent = match (mean, sd) {
            (Some(m), Some(s)) if m != 0.0 => {
                let cv = (100.0 * s) / m.abs();
                cv.is_finite().then_some(cv)
            }
            _ => None,
        };
        let mut mean_zero_var_ci_omitted = false;
        let mean_ci = match (mean, sem) {
            (Some(_), Some(se)) if pt.n >= 2.0 && se == 0.0 => {
                mean_zero_var_ci_omitted = true;
                None
            }
            (Some(m), Some(se)) if pt.n >= 2.0 => scratch.t_crit(alpha, pt.n - 1.0).and_then(|t| {
                let lo = m - t * se;
                let hi = m + t * se;
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }),
            _ => None,
        };
        Self { n: n_usize, total, mean, sd, sem, cv_percent, mean_ci, mean_zero_var_ci_omitted, ..Self::default() }
    }
}

struct SeriesRowStats {
    title: String,
    rows: Vec<RowMetrics>,
}

/// Execute [`AnalysisKind::RowStatistics`](curvebook_doc::AnalysisKind::RowStatistics) against a
/// compatible [`DataSheet`] (`Column`, `Xy`, `Grouped`, or `MultipleVariables`) and return a
/// populated [`ResultSheet`] with structured summary tables and `analyzable_data`.
pub fn execute_row_statistics(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &RowStatisticsSpec,
    ctx: &TransformContext<'_>,
) -> Result<ResultSheet, TransformError> {
    source.archetype.validate()?;
    let upper_p = validate_upper_percentile(spec.upper_percentile)?;
    let conf = analysis.confidence_level.percent() / 100.0;
    let alpha = analysis.confidence_level.alpha();
    if !alpha.is_finite() || !(0.0 < alpha && alpha < 1.0) {
        return Err(TransformError::InvalidSpec { message: format!("confidence alpha must be in (0, 1), got {alpha}") });
    }

    let col_count = source.archetype.column_count();
    let selected = resolve_selected_columns(col_count, &ctx.selected_data_sets, &analysis.selected_data_sets)?;
    if selected.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("table has no data columns for Row Statistics") });
    }

    let (series_list, row_labels, non_pos_rows, pre_summarized_note) = match &source.archetype {
        TableArchetype::Xy(xy) => extract_xy_row_stats(xy, &selected, alpha, upper_p)?,
        TableArchetype::Grouped(g) => extract_grouped_row_stats(g, &selected, alpha, upper_p)?,
        TableArchetype::Column(c) => extract_column_row_stats(c, &selected, alpha, upper_p)?,
        TableArchetype::MultipleVariables(mv) => extract_mv_row_stats(mv, &selected, alpha, upper_p),
        _ => {
            return Err(TransformError::IncompatibleTable { operation: "Row Statistics", kind: source.kind() });
        }
    };

    let tab = build_row_stats_tab(&series_list, &row_labels, spec.summary, conf, upper_p, non_pos_rows, pre_summarized_note);
    let analyzable = build_analyzable_sheet(&RowStatsAnalyzableInput {
        source,
        analysis,
        summary: spec.summary,
        selected: &selected,
        series_list: &series_list,
        row_labels: &row_labels,
        upper_p,
        ctx,
    })?;

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;
    sheet.tabs.push(tab);
    #[allow(clippy::cast_precision_loss)]
    sheet.scalars.push(ResultScalarEntry { key: String::from("RowCount"), data_set_index: None, value: row_labels.len() as f64, units: None });
    #[allow(clippy::cast_precision_loss)]
    sheet.scalars.push(ResultScalarEntry { key: String::from("SeriesCount"), data_set_index: None, value: series_list.len() as f64, units: None });
    sheet.analyzable_data = Some(analyzable);
    Ok(sheet)
}

fn validate_upper_percentile(upper: Option<f64>) -> Result<f64, TransformError> {
    let p = upper.unwrap_or(DEFAULT_UPPER_PERCENTILE);
    if !p.is_finite() || !(p > 50.0 && p < 100.0) {
        return Err(TransformError::InvalidSpec { message: format!("RowStatistics upper_percentile must be finite and in (50, 100), got {p}") });
    }
    Ok(p)
}

fn extract_dataset_series(
    data_sets: &[DataSetColumn],
    mode: SubcolumnMode,
    row_count: usize,
    selected: &[usize],
    alpha: f64,
    upper_p: f64,
) -> Result<(Vec<SeriesRowStats>, usize, bool), TransformError> {
    let mut series = Vec::with_capacity(selected.len());
    let mut non_pos_rows = 0_usize;
    let is_pre_sum = mode.is_pre_summarized();
    let mut scratch = RowStatsScratch::default();

    for &col in selected {
        let Some(ds) = data_sets.get(col) else {
            continue;
        };
        let mut rows = Vec::with_capacity(row_count);
        for r in 0..row_count {
            let subcells = ds.cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
            let metrics = if mode.supports_parametric_moments() {
                match SummarizedPoint::reconstruct(mode, subcells)? {
                    Some(pt) => RowMetrics::from_summarized_point(pt, alpha, &mut scratch),
                    None => RowMetrics::default(),
                }
            } else if is_pre_sum {
                RowMetrics::from_pre_summarized_no_n(mode, subcells)
            } else {
                scratch.active.clear();
                scratch.active.extend(subcells.iter().filter_map(Cell::active_number));
                let active = std::mem::take(&mut scratch.active);
                let m = RowMetrics::from_raw_replicates(&active, alpha, upper_p, &mut scratch);
                scratch.active = active;
                m
            };
            if metrics.has_non_positive {
                non_pos_rows += 1;
            }
            rows.push(metrics);
        }
        series.push(SeriesRowStats { title: ds.title.clone(), rows });
    }
    Ok((series, non_pos_rows, is_pre_sum))
}

fn extract_xy_row_stats(
    xy: &XyTable,
    selected: &[usize],
    alpha: f64,
    upper_p: f64,
) -> Result<(Vec<SeriesRowStats>, Vec<String>, usize, bool), TransformError> {
    let row_count = xy.row_count();
    let (series, non_pos, pre_sum) = extract_dataset_series(&xy.data_sets, xy.y_subcolumn_mode, row_count, selected, alpha, upper_p)?;
    let mut labels = Vec::with_capacity(row_count);
    for r in 0..row_count {
        let rt = xy.row_titles.get(r).map(String::as_str).unwrap_or("").trim();
        if !rt.is_empty() {
            labels.push(rt.to_owned());
        } else if let Ok(Some(x)) = xy.x_summary_at(r)
            && x.is_finite()
        {
            let norm = if x == 0.0 { 0.0 } else { x };
            labels.push(format!("{norm}"));
        } else {
            labels.push(format!("Row {}", r + 1));
        }
    }
    Ok((series, labels, non_pos, pre_sum))
}

fn extract_grouped_row_stats(
    g: &GroupedTable,
    selected: &[usize],
    alpha: f64,
    upper_p: f64,
) -> Result<(Vec<SeriesRowStats>, Vec<String>, usize, bool), TransformError> {
    let row_count = g.row_count();
    let (series, non_pos, pre_sum) = extract_dataset_series(&g.data_sets, g.subcolumn_mode, row_count, selected, alpha, upper_p)?;
    let labels = fallback_row_labels(&g.row_titles, row_count);
    Ok((series, labels, non_pos, pre_sum))
}

fn extract_column_row_stats(
    col: &ColumnTable,
    selected: &[usize],
    alpha: f64,
    upper_p: f64,
) -> Result<(Vec<SeriesRowStats>, Vec<String>, usize, bool), TransformError> {
    let row_count = col.row_count();
    let mut rows = Vec::with_capacity(row_count);
    let mut non_pos = 0_usize;
    let is_pre_sum = col.subcolumn_mode.is_pre_summarized();
    let supports_parametric = col.subcolumn_mode.supports_parametric_moments();
    let mut read_any_pre_sum = false;
    let mut scratch = RowStatsScratch { active: Vec::with_capacity(selected.len()), ..RowStatsScratch::default() };

    for r in 0..row_count {
        scratch.active.clear();
        for &c in selected {
            if let Some(subcells) = col.data_sets.get(c).and_then(|ds| ds.cells.get(r)) {
                if supports_parametric {
                    if let Some(pt) = SummarizedPoint::reconstruct(col.subcolumn_mode, subcells)? {
                        scratch.active.push(pt.mean);
                        read_any_pre_sum = true;
                    }
                } else if is_pre_sum {
                    if let Some(v) = subcells.first().and_then(Cell::active_number) {
                        scratch.active.push(v);
                        read_any_pre_sum = true;
                    }
                } else {
                    for cell in subcells {
                        if let Some(v) = cell.active_number() {
                            scratch.active.push(v);
                        }
                    }
                }
            }
        }
        let active = std::mem::take(&mut scratch.active);
        let m = RowMetrics::from_raw_replicates(&active, alpha, upper_p, &mut scratch);
        scratch.active = active;
        if m.has_non_positive {
            non_pos += 1;
        }
        rows.push(m);
    }
    let labels = fallback_row_labels(&col.row_titles, row_count);
    Ok((vec![SeriesRowStats { title: String::from("Row Summary"), rows }], labels, non_pos, read_any_pre_sum))
}

fn extract_mv_row_stats(
    mv: &MultipleVariablesTable,
    selected: &[usize],
    alpha: f64,
    upper_p: f64,
) -> (Vec<SeriesRowStats>, Vec<String>, usize, bool) {
    let row_count = mv.row_count();
    let mut rows = Vec::with_capacity(row_count);
    let mut non_pos = 0_usize;
    let mut scratch = RowStatsScratch { active: Vec::with_capacity(selected.len()), ..RowStatsScratch::default() };
    for r in 0..row_count {
        scratch.active.clear();
        for &c in selected {
            if let Some(v) = mv.variables.get(c).and_then(|var| var.cells.get(r)).and_then(Cell::active_number) {
                scratch.active.push(v);
            }
        }
        let active = std::mem::take(&mut scratch.active);
        let m = RowMetrics::from_raw_replicates(&active, alpha, upper_p, &mut scratch);
        scratch.active = active;
        if m.has_non_positive {
            non_pos += 1;
        }
        rows.push(m);
    }
    let labels = fallback_row_labels(&mv.row_titles, row_count);
    (vec![SeriesRowStats { title: String::from("Row Summary"), rows }], labels, non_pos, false)
}

fn num_or_empty(val: Option<f64>) -> ResultCell {
    match val {
        Some(v) if v.is_finite() => ResultCell::Number { value: v, prefix: None, units: None },
        _ => ResultCell::Empty,
    }
}

fn cell_or_empty(val: Option<f64>) -> Cell {
    match val {
        Some(v) if v.is_finite() => Cell::number(v),
        _ => Cell::empty(),
    }
}

fn summary_field_headers_clean(summary: RowSummaryKind, upper_p: f64) -> Vec<String> {
    let lower_p = 100.0 - upper_p;
    match summary {
        RowSummaryKind::Total => vec![String::from("Total"), String::from("N")],
        RowSummaryKind::MeanSd => vec![String::from("Mean"), String::from("SD"), String::from("N")],
        RowSummaryKind::MeanSem => vec![String::from("Mean"), String::from("SEM"), String::from("N")],
        RowSummaryKind::MeanCv => vec![String::from("Mean"), String::from("%CV"), String::from("N")],
        RowSummaryKind::MeanCi => vec![String::from("Mean"), String::from("Lower CI"), String::from("Upper CI"), String::from("N")],
        RowSummaryKind::MeanMinMax => vec![String::from("Mean"), String::from("Min"), String::from("Max"), String::from("Range"), String::from("N")],
        RowSummaryKind::MedianQuartiles => {
            vec![String::from("Median"), String::from("Q1"), String::from("Q3"), String::from("IQR"), String::from("N")]
        }
        RowSummaryKind::MedianMinMax => {
            vec![String::from("Median"), String::from("Min"), String::from("Max"), String::from("Range"), String::from("N")]
        }
        RowSummaryKind::MedianPercentiles => {
            vec![String::from("Median"), format_percentile_label(lower_p), format_percentile_label(upper_p), String::from("N")]
        }
        RowSummaryKind::GeometricMeanSd => vec![String::from("Geometric Mean"), String::from("Geometric SD Factor"), String::from("N")],
        RowSummaryKind::GeometricMeanCi => {
            vec![String::from("Geometric Mean"), String::from("Lower CI"), String::from("Upper CI"), String::from("N")]
        }
    }
}

fn format_percentile_label(p: f64) -> String {
    if (p - p.round()).abs() < 1e-9 {
        #[allow(clippy::cast_possible_truncation)]
        let int_p = p.round() as i64;
        format!("P{int_p}")
    } else {
        format!("P{p:.2}")
    }
}

fn push_metrics_cells(m: &RowMetrics, summary: RowSummaryKind, out: &mut Vec<ResultCell>) {
    #[allow(clippy::cast_precision_loss)]
    let n_cell = if m.n_unknown { ResultCell::Empty } else { ResultCell::Number { value: m.n as f64, prefix: None, units: None } };
    match summary {
        RowSummaryKind::Total => {
            out.push(num_or_empty(m.total));
            out.push(n_cell);
        }
        RowSummaryKind::MeanSd => {
            out.push(num_or_empty(m.mean));
            out.push(num_or_empty(m.sd));
            out.push(n_cell);
        }
        RowSummaryKind::MeanSem => {
            out.push(num_or_empty(m.mean));
            out.push(num_or_empty(m.sem));
            out.push(n_cell);
        }
        RowSummaryKind::MeanCv => {
            out.push(num_or_empty(m.mean));
            out.push(num_or_empty(m.cv_percent));
            out.push(n_cell);
        }
        RowSummaryKind::MeanCi => {
            out.push(num_or_empty(m.mean));
            out.push(num_or_empty(m.mean_ci.map(|(lo, _)| lo)));
            out.push(num_or_empty(m.mean_ci.map(|(_, hi)| hi)));
            out.push(n_cell);
        }
        RowSummaryKind::MeanMinMax => {
            out.push(num_or_empty(m.mean));
            out.push(num_or_empty(m.min));
            out.push(num_or_empty(m.max));
            out.push(num_or_empty(m.range));
            out.push(n_cell);
        }
        RowSummaryKind::MedianQuartiles => {
            out.push(num_or_empty(m.median));
            out.push(num_or_empty(m.q1));
            out.push(num_or_empty(m.q3));
            out.push(num_or_empty(m.iqr));
            out.push(n_cell);
        }
        RowSummaryKind::MedianMinMax => {
            out.push(num_or_empty(m.median));
            out.push(num_or_empty(m.min));
            out.push(num_or_empty(m.max));
            out.push(num_or_empty(m.range));
            out.push(n_cell);
        }
        RowSummaryKind::MedianPercentiles => {
            out.push(num_or_empty(m.median));
            out.push(num_or_empty(m.p_low));
            out.push(num_or_empty(m.p_high));
            out.push(n_cell);
        }
        RowSummaryKind::GeometricMeanSd => {
            out.push(num_or_empty(m.geo_mean));
            out.push(num_or_empty(m.geo_sd_factor));
            out.push(n_cell);
        }
        RowSummaryKind::GeometricMeanCi => {
            out.push(num_or_empty(m.geo_mean));
            out.push(num_or_empty(m.geo_ci.map(|(lo, _)| lo)));
            out.push(num_or_empty(m.geo_ci.map(|(_, hi)| hi)));
            out.push(n_cell);
        }
    }
}

fn build_row_stats_tab(
    series_list: &[SeriesRowStats],
    row_labels: &[String],
    summary: RowSummaryKind,
    conf: f64,
    upper_p: f64,
    non_pos_rows: usize,
    pre_summarized_note: bool,
) -> ResultTab {
    let fields = summary_field_headers_clean(summary, upper_p);
    let multi = series_list.len() > 1;
    let mut column_headers = Vec::with_capacity(series_list.len() * fields.len());
    for s in series_list {
        for f in &fields {
            if multi {
                column_headers.push(format!("{}: {f}", s.title));
            } else {
                column_headers.push(f.clone());
            }
        }
    }

    let row_count = row_labels.len();
    let mut rows = Vec::with_capacity(row_count);
    for r in 0..row_count {
        let mut row_cells = Vec::with_capacity(column_headers.len());
        for s in series_list {
            let m = s.rows.get(r).copied().unwrap_or_default();
            push_metrics_cells(&m, summary, &mut row_cells);
        }
        rows.push(row_cells);
    }

    let mut footnotes = Vec::new();
    match summary {
        RowSummaryKind::MedianQuartiles => {
            footnotes.push(String::from("Quartiles Q1 and Q3 use Hyndman & Fan (1996) Type-6 interpolation; IQR = Q3 - Q1."));
        }
        RowSummaryKind::MedianPercentiles => {
            let lower_p = 100.0 - upper_p;
            footnotes.push(format!(
                "Custom symmetric percentiles ({} and {}) use Hyndman & Fan (1996) Type-7 linear interpolation.",
                format_percentile_label(lower_p),
                format_percentile_label(upper_p)
            ));
        }
        RowSummaryKind::MeanCi | RowSummaryKind::GeometricMeanCi => {
            footnotes.push(format!("Two-sided Student-t confidence intervals computed at {:.1}% confidence (df = N - 1).", conf * 100.0));
        }
        _ => {}
    }
    if matches!(summary, RowSummaryKind::GeometricMeanSd | RowSummaryKind::GeometricMeanCi) && non_pos_rows > 0 {
        footnotes.push(format!(
            "Geometric statistics left blank for {non_pos_rows} row(s) containing zero or negative observations (strict positivity required)."
        ));
    }
    let zero_var_ci_rows: usize = match summary {
        RowSummaryKind::MeanCi => series_list.iter().flat_map(|s| s.rows.iter()).filter(|m| m.mean_zero_var_ci_omitted).count(),
        RowSummaryKind::GeometricMeanCi => series_list.iter().flat_map(|s| s.rows.iter()).filter(|m| m.geo_zero_var_ci_omitted).count(),
        _ => 0,
    };
    if zero_var_ci_rows > 0 {
        footnotes.push(format!(
            "Confidence intervals left blank for {zero_var_ci_rows} row(s) with zero within-row variance (degenerate Student-t interval)."
        ));
    }
    let geo_range_rows: usize = series_list.iter().flat_map(|s| s.rows.iter()).filter(|m| m.geo_range_omitted).count();
    if matches!(summary, RowSummaryKind::GeometricMeanSd | RowSummaryKind::GeometricMeanCi) && geo_range_rows > 0 {
        footnotes.push(format!(
            "Geometric summary or confidence bounds left blank for {geo_range_rows} row(s) whose back-transformed values underflowed or overflowed positive finite f64 range."
        ));
    }
    if pre_summarized_note {
        footnotes.push(String::from(
            "Input table is pre-summarized; Min/Max/Range, order-statistic, and geometric summaries require raw replicate subcolumns and are not inferred from error-bar or confidence limits.",
        ));
    }

    ResultTab {
        id: String::from("row-statistics"),
        title: String::from("Row statistics"),
        kind: ResultTabKind::MainSummary,
        column_headers,
        row_labels: row_labels.to_vec(),
        rows,
        footnotes,
    }
}

fn target_subcolumn_mode(summary: RowSummaryKind, for_grouped: bool) -> SubcolumnMode {
    match summary {
        RowSummaryKind::MeanSd => SubcolumnMode::MeanSdN,
        RowSummaryKind::MeanSem => SubcolumnMode::MeanSemN,
        RowSummaryKind::MeanCv => SubcolumnMode::MeanCvN,
        RowSummaryKind::MeanCi
        | RowSummaryKind::MeanMinMax
        | RowSummaryKind::MedianMinMax
        | RowSummaryKind::MedianPercentiles
        | RowSummaryKind::GeometricMeanSd
        | RowSummaryKind::GeometricMeanCi => SubcolumnMode::UpperLowerLimits,
        RowSummaryKind::MedianQuartiles => SubcolumnMode::MedianIqr,
        RowSummaryKind::Total => {
            if for_grouped {
                SubcolumnMode::RawReplicates(1)
            } else {
                SubcolumnMode::Single
            }
        }
    }
}

fn metrics_to_subcells(m: &RowMetrics, summary: RowSummaryKind) -> Vec<Cell> {
    #[allow(clippy::cast_precision_loss)]
    let n_cell = if !m.n_unknown && m.n > 0 { Cell::number(m.n as f64) } else { Cell::empty() };
    match summary {
        RowSummaryKind::Total => vec![cell_or_empty(m.total)],
        RowSummaryKind::MeanSd => vec![cell_or_empty(m.mean), cell_or_empty(m.sd), n_cell],
        RowSummaryKind::MeanSem => vec![cell_or_empty(m.mean), cell_or_empty(m.sem), n_cell],
        RowSummaryKind::MeanCv => vec![cell_or_empty(m.mean), cell_or_empty(m.cv_percent), n_cell],
        RowSummaryKind::MeanCi => vec![cell_or_empty(m.mean), cell_or_empty(m.mean_ci.map(|(lo, _)| lo)), cell_or_empty(m.mean_ci.map(|(_, hi)| hi))],
        RowSummaryKind::MeanMinMax => vec![cell_or_empty(m.mean), cell_or_empty(m.min), cell_or_empty(m.max)],
        RowSummaryKind::MedianQuartiles => vec![cell_or_empty(m.median), cell_or_empty(m.q1), cell_or_empty(m.q3)],
        RowSummaryKind::MedianMinMax => vec![cell_or_empty(m.median), cell_or_empty(m.min), cell_or_empty(m.max)],
        RowSummaryKind::MedianPercentiles => vec![cell_or_empty(m.median), cell_or_empty(m.p_low), cell_or_empty(m.p_high)],
        RowSummaryKind::GeometricMeanSd => {
            // Encode multiplicative geometric SD bounds `[GM / GSD, GM * GSD]` in `UpperLowerLimits`
            // so downstream plots/analyses never treat the dimensionless factor as an additive SD.
            let (lo, hi) = match (m.geo_mean, m.geo_sd_factor) {
                (Some(gm), Some(gsd)) if gm.is_finite() && gm > 0.0 && gsd.is_finite() && gsd > 0.0 => {
                    let lo_v = gm / gsd;
                    let hi_v = gm * gsd;
                    if lo_v.is_finite() && lo_v > 0.0 && hi_v.is_finite() && hi_v > 0.0 { (Some(lo_v), Some(hi_v)) } else { (None, None) }
                }
                _ => (None, None),
            };
            vec![cell_or_empty(m.geo_mean), cell_or_empty(lo), cell_or_empty(hi)]
        }
        RowSummaryKind::GeometricMeanCi => {
            vec![cell_or_empty(m.geo_mean), cell_or_empty(m.geo_ci.map(|(lo, _)| lo)), cell_or_empty(m.geo_ci.map(|(_, hi)| hi))]
        }
    }
}

struct RowStatsAnalyzableInput<'a> {
    source: &'a DataSheet,
    analysis: &'a AnalysisSpec,
    summary: RowSummaryKind,
    selected: &'a [usize],
    series_list: &'a [SeriesRowStats],
    row_labels: &'a [String],
    upper_p: f64,
    ctx: &'a TransformContext<'a>,
}

fn build_analyzable_sheet(input: &RowStatsAnalyzableInput<'_>) -> Result<DataSheet, TransformError> {
    let RowStatsAnalyzableInput { source, analysis, summary, selected, series_list, row_labels, upper_p, ctx } = *input;
    let data_id = ctx.output_id.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.id.as_str(), "-row-stats", MAX_SHEET_ID_BYTES));
    let data_title =
        ctx.output_title.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.effective_title(), " (Row Statistics)", MAX_TITLE_BYTES));

    let xy_sub_mode = target_subcolumn_mode(summary, false);
    let grouped_sub_mode = target_subcolumn_mode(summary, true);
    let column_target =
        matches!(summary, RowSummaryKind::Total | RowSummaryKind::MeanSd | RowSummaryKind::MeanSem | RowSummaryKind::MeanCv).then(|| {
            let design_hint =
                if xy_sub_mode == SubcolumnMode::Single { ColumnDesignHint::UnpairedReplicates } else { ColumnDesignHint::PrecomputedError };
            (design_hint, xy_sub_mode, 1)
        });
    let archetype = if let Some(mut shell) = clone_analyzable_shell(
        &source.archetype,
        AnalyzableShellSpec { n_cols: selected.len(), n_rows: source.archetype.row_count(), xy_sub_mode, grouped_sub_mode, column_target },
    )? {
        match &mut shell {
            TableArchetype::Xy(t) => populate_row_stats_datasets(&mut t.data_sets, series_list, summary, None),
            TableArchetype::Grouped(t) => populate_row_stats_datasets(&mut t.data_sets, series_list, summary, None),
            TableArchetype::Column(t) => populate_row_stats_datasets(&mut t.data_sets, series_list, summary, Some("Row Summary")),
            _ => {}
        }
        shell
    } else if matches!(source.archetype, TableArchetype::Column(_) | TableArchetype::MultipleVariables(_)) {
        build_mv_row_stats_archetype(series_list, row_labels, summary, upper_p)?
    } else {
        return Err(TransformError::IncompatibleTable { operation: "Row Statistics", kind: source.kind() });
    };

    let sheet = DataSheet::new(data_id, data_title, archetype)?;
    sheet.validate()?;
    Ok(sheet)
}

fn populate_row_stats_datasets(
    data_sets: &mut [DataSetColumn],
    series_list: &[SeriesRowStats],
    summary: RowSummaryKind,
    override_title: Option<&str>,
) {
    for (dst_idx, series) in series_list.iter().enumerate() {
        if let Some(ds) = data_sets.get_mut(dst_idx) {
            ds.title = override_title.map_or_else(|| series.title.clone(), String::from);
            for (r, m) in series.rows.iter().enumerate() {
                if let Some(slot) = ds.cells.get_mut(r) {
                    *slot = metrics_to_subcells(m, summary);
                }
            }
        }
    }
}

fn build_mv_row_stats_archetype(
    series_list: &[SeriesRowStats],
    row_labels: &[String],
    summary: RowSummaryKind,
    upper_p: f64,
) -> Result<TableArchetype, TransformError> {
    let row_count = row_labels.len();
    let fields = summary_field_headers_clean(summary, upper_p);
    let series = series_list.first();
    let mut variables = Vec::with_capacity(fields.len());
    for title in &fields {
        let mut col = VariableColumn::new(title.clone(), row_count)?;
        col.lock_role(VariableRole::Continuous);
        variables.push(col);
    }
    if let Some(s) = series {
        for (r, m) in s.rows.iter().enumerate() {
            let mut cells = Vec::with_capacity(fields.len());
            push_metrics_cells(m, summary, &mut cells);
            for (c_idx, rcell) in cells.into_iter().enumerate() {
                if let Some(var) = variables.get_mut(c_idx)
                    && let Some(slot) = var.cells.get_mut(r)
                {
                    *slot = match rcell {
                        ResultCell::Number { value, .. } => Cell::number(value),
                        _ => Cell::empty(),
                    };
                }
            }
        }
    }
    let mv = MultipleVariablesTable { row_titles: row_labels.to_vec(), row_titles_expanded: !row_labels.is_empty(), variables };
    Ok(TableArchetype::MultipleVariables(mv))
}

#[cfg(test)]
mod tests {
    use super::execute_row_statistics;
    use crate::error::TransformError;
    use crate::ops::TransformContext;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, RowStatisticsSpec, RowSummaryKind, SubcolumnMode, TableArchetype,
    };

    #[test]
    fn column_row_stats_validates_parametric_summary_and_emits_pre_summarized_note() {
        // pre-summarized ColumnTable must validate via SummarizedPoint::reconstruct and emit footnote.
        let mut bad_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::default(), SubcolumnMode::MeanSdN, 2, 2).unwrap();
        bad_col.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(-1.0), Cell::number(3.0)];
        bad_col.data_sets[1].cells[0] = vec![Cell::number(12.0), Cell::number(1.0), Cell::number(3.0)];
        let bad_sheet = DataSheet::new("col-rs-bad", "Bad", TableArchetype::Column(bad_col)).unwrap();
        let spec = RowStatisticsSpec { summary: RowSummaryKind::MeanSd, upper_percentile: None };
        let an_bad = AnalysisSpec::new("an-rs-bad", bad_sheet.id.clone(), AnalysisKind::RowStatistics(spec.clone())).unwrap();
        let err = execute_row_statistics(&bad_sheet, &an_bad, &spec, &TransformContext::default()).unwrap_err();
        assert!(matches!(err, TransformError::SummaryPoint(_)), "expected SummaryPoint error, got {err:?}");

        let mut ok_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::default(), SubcolumnMode::MeanSdN, 2, 2).unwrap();
        ok_col.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(1.0), Cell::number(3.0)];
        ok_col.data_sets[1].cells[0] = vec![Cell::number(14.0), Cell::number(2.0), Cell::number(3.0)];
        let ok_sheet = DataSheet::new("col-rs-ok", "Ok", TableArchetype::Column(ok_col)).unwrap();
        let an_ok = AnalysisSpec::new("an-rs-ok", ok_sheet.id.clone(), AnalysisKind::RowStatistics(spec.clone())).unwrap();
        let res = execute_row_statistics(&ok_sheet, &an_ok, &spec, &TransformContext::default()).unwrap();
        assert!(
            res.tabs[0].footnotes.iter().any(|f| f.contains("pre-summarized")),
            "expected pre-summarized provenance footnote, got {:?}",
            res.tabs[0].footnotes
        );
    }

    #[test]
    fn row_stats_omits_zero_variance_ci_and_subnormal_geometric_underflow() {
        use curvebook_doc::{ResultCell, XyTable};

        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 3).unwrap();
        xy.x_cells[0] = vec![Cell::number(1.0)];
        xy.x_cells[1] = vec![Cell::number(2.0)];
        xy.x_cells[2] = vec![Cell::number(3.0)];
        // Row 0: exact constant; Row 1: 1-ULP rounding dust; Row 2: subnormal wide-range positive inputs.
        xy.data_sets[0].cells[0] = vec![Cell::number(5.0), Cell::number(5.0), Cell::number(5.0)];
        xy.data_sets[0].cells[1] = vec![Cell::number(0.3), Cell::number(0.1 + 0.2), Cell::number(0.3)];
        xy.data_sets[0].cells[2] = vec![Cell::number(1e-320), Cell::number(1e-310), Cell::empty()];
        let sheet = DataSheet::new("xy-rs-deg", "Deg", TableArchetype::Xy(xy)).unwrap();

        let ci_spec = RowStatisticsSpec { summary: RowSummaryKind::MeanCi, upper_percentile: None };
        let ci_an = AnalysisSpec::new("an-ci", sheet.id.clone(), AnalysisKind::RowStatistics(ci_spec.clone())).unwrap();
        let ci_res = execute_row_statistics(&sheet, &ci_an, &ci_spec, &TransformContext::default()).unwrap();
        assert_eq!(ci_res.tabs[0].rows[0][1], ResultCell::Empty, "constant row lower CI must be blank");
        assert_eq!(ci_res.tabs[0].rows[0][2], ResultCell::Empty, "constant row upper CI must be blank");
        assert_eq!(ci_res.tabs[0].rows[1][1], ResultCell::Empty, "1-ULP constant row lower CI must be blank");
        assert_eq!(ci_res.tabs[0].rows[1][2], ResultCell::Empty, "1-ULP constant row upper CI must be blank");
        assert!(ci_res.tabs[0].footnotes.iter().any(|f| f.contains("zero within-row variance")), "{:?}", ci_res.tabs[0].footnotes);

        let gci_spec = RowStatisticsSpec { summary: RowSummaryKind::GeometricMeanCi, upper_percentile: None };
        let gci_an = AnalysisSpec::new("an-gci", sheet.id.clone(), AnalysisKind::RowStatistics(gci_spec.clone())).unwrap();
        let gci_res = execute_row_statistics(&sheet, &gci_an, &gci_spec, &TransformContext::default()).unwrap();
        // Row 2 ([1e-320, 1e-310]): geometric mean is positive finite (~1e-315), lower CI underflows to 0 -> omitted.
        assert!(matches!(gci_res.tabs[0].rows[2][0], ResultCell::Number { value, .. } if value > 0.0 && value.is_finite()));
        assert_eq!(gci_res.tabs[0].rows[2][1], ResultCell::Empty, "subnormal underflowed lower CI must not emit 0.0");
        assert_eq!(gci_res.tabs[0].rows[2][2], ResultCell::Empty, "paired upper CI must be blank when lower CI underflows");
        assert!(gci_res.tabs[0].footnotes.iter().any(|f| f.contains("underflowed or overflowed")), "{:?}", gci_res.tabs[0].footnotes);

        // Constant subnormal geometric mean retains exact value without log-exp underflow.
        let mut sub_xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 1).unwrap();
        sub_xy.x_cells[0] = vec![Cell::number(1.0)];
        sub_xy.data_sets[0].cells[0] = vec![Cell::number(5e-324), Cell::number(5e-324)];
        let sub_sheet = DataSheet::new("xy-sub", "Sub", TableArchetype::Xy(sub_xy)).unwrap();
        let gsd_spec = RowStatisticsSpec { summary: RowSummaryKind::GeometricMeanSd, upper_percentile: None };
        let gsd_an = AnalysisSpec::new("an-gsd", sub_sheet.id.clone(), AnalysisKind::RowStatistics(gsd_spec.clone())).unwrap();
        let gsd_res = execute_row_statistics(&sub_sheet, &gsd_an, &gsd_spec, &TransformContext::default()).unwrap();
        assert_eq!(gsd_res.tabs[0].rows[0][0], ResultCell::Number { value: 5e-324, prefix: None, units: None });
        assert_eq!(gsd_res.tabs[0].rows[0][1], ResultCell::Number { value: 1.0, prefix: None, units: None });

        // Negative constant row under GeometricMeanCi must emit positivity footnote only, NOT zero-variance CI footnote.
        let mut neg_xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 1).unwrap();
        neg_xy.x_cells[0] = vec![Cell::number(1.0)];
        neg_xy.data_sets[0].cells[0] = vec![Cell::number(-5.0), Cell::number(-5.0), Cell::number(-5.0)];
        let neg_sheet = DataSheet::new("xy-neg", "Neg", TableArchetype::Xy(neg_xy)).unwrap();
        let neg_an = AnalysisSpec::new("an-neg", neg_sheet.id.clone(), AnalysisKind::RowStatistics(gci_spec.clone())).unwrap();
        let neg_res = execute_row_statistics(&neg_sheet, &neg_an, &gci_spec, &TransformContext::default()).unwrap();
        assert!(neg_res.tabs[0].footnotes.iter().any(|f| f.contains("strict positivity")), "{:?}", neg_res.tabs[0].footnotes);
        assert!(
            !neg_res.tabs[0].footnotes.iter().any(|f| f.contains("zero within-row variance")),
            "spurious zero-variance footnote on non-positive geometric row: {:?}",
            neg_res.tabs[0].footnotes
        );
    }
}

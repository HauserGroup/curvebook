//! Curve calculus: Area Under the Curve (AUC) with peak detection and SE propagation,
//! Savitzky-Golay / moving-average / LOWESS smoothing, differentiation, and integration.
//!
//! References (D1 citation pass 2026-11-18; Savitzky–Golay sources are cited inline):
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using destructive
//!   measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*, 16(3), 303-309.
//!   `doi:10.1007/bf01062139`.
//! - Cleveland, W. S. (1979). Robust locally weighted regression and smoothing scatterplots.
//!   *Journal of the American Statistical Association*, 74(368), 829-836.
//!   `doi:10.1080/01621459.1979.10481038`.

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, AreaUnderCurveSpec, AucBaseline, Cell, ChecklistItem, ChecklistStatus, CurveCalculusOp, CurveCalculusSpec, DataSheet,
    MAX_TITLE_BYTES, MultipleVariablesTable, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SplineLowessSpec,
    SubcolumnMode, SummarizedPoint, TableArchetype, VariableColumn, VariableRole, XColumnMode, XyTable,
};
use curvebook_math::{DenseMatrix, PivotedQr, PivotedQrWorkspace, SafeClamp, normalize_zero, qr_col_pivoted, qr_col_pivoted_into, sum};

use crate::error::TransformError;
use crate::ops::{TransformContext, bounded_suffixed_str};
use crate::spline::fit_lowess_sorted_values;

/// Options controlling Area Under the Curve and peak detection.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AucOptions {
    /// Horizontal baseline threshold (default `0.0`).
    pub baseline: f64,
    /// Minimum peak height above baseline required to report a peak (default `0.0`).
    pub min_peak_height: f64,
    /// Minimum fraction of total positive area required to retain a peak (default `0.0`).
    pub min_area_fraction: f64,
}

impl Default for AucOptions {
    fn default() -> Self {
        Self { baseline: 0.0, min_peak_height: 0.0, min_area_fraction: 0.0 }
    }
}

/// Extended Area Under the Curve options supporting [`AucBaseline`], partial-window integration,
/// and design-gated Bailer (1988) standard-error propagation (`R17.7` / `R19.2`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AucWindowOptions {
    /// Horizontal reference baseline policy (`Fixed { value }` or `FirstPoint`).
    pub baseline: AucBaseline,
    /// Optional inclusive lower *X* integration bound (linearly interpolated when falling between knots).
    pub x_min: Option<f64>,
    /// Optional inclusive upper *X* integration bound (linearly interpolated when falling between knots).
    pub x_max: Option<f64>,
    /// Whether time-point means come from independent cohorts/subjects (Bailer 1988).
    /// When `false`, `standard_error` is suppressed (`None`).
    pub compute_bailer_se: bool,
    /// Minimum peak height above the resolved baseline required to retain a peak (`>= 0.0`).
    pub min_peak_height: f64,
    /// Minimum fraction of total positive area in `[0.0, 1.0]` required to retain a peak.
    pub min_area_fraction: f64,
}

impl Default for AucWindowOptions {
    fn default() -> Self {
        Self { baseline: AucBaseline::default(), x_min: None, x_max: None, compute_bailer_se: false, min_peak_height: 0.0, min_area_fraction: 0.0 }
    }
}

impl From<&AucOptions> for AucWindowOptions {
    fn from(opts: &AucOptions) -> Self {
        Self {
            baseline: AucBaseline::Fixed { value: opts.baseline },
            x_min: None,
            x_max: None,
            compute_bailer_se: true,
            min_peak_height: opts.min_peak_height,
            min_area_fraction: opts.min_area_fraction,
        }
    }
}

impl From<&AreaUnderCurveSpec> for AucWindowOptions {
    fn from(spec: &AreaUnderCurveSpec) -> Self {
        Self {
            baseline: spec.baseline,
            x_min: spec.x_min,
            x_max: spec.x_max,
            compute_bailer_se: spec.independent_time_points,
            min_peak_height: spec.min_peak_height,
            min_area_fraction: spec.min_area_fraction,
        }
    }
}

/// Partial-window Area Under the Curve result with resolved bounds, baseline, linear-functional
/// knot weights, and missing-SE diagnostics (`R17.7` / `R19.2`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowedAucResult {
    /// Core trapezoidal area decomposition, clipped peak list, and design-gated Bailer SE (`standard_error`).
    pub auc: AucResult,
    /// Effective lower *X* coordinate of the integrated interval.
    pub start_x: f64,
    /// Effective upper *X* coordinate of the integrated interval.
    pub end_x: f64,
    /// Effective integration width `end_x - start_x > 0.0`.
    pub span: f64,
    /// Number of distinct sampled knots contributing to the clipped integration window.
    pub n_points: usize,
    /// Resolved numeric baseline *Y* used for area partitioning and peak detection.
    pub resolved_baseline: f64,
    /// *X* coordinates of contributing knots that lacked a finite point SE (for example `n = 1` replicate).
    pub missing_se_x: Vec<f64>,
    /// Linear-functional weights `(x_k, weight_k)` on contributing knots for `net_area`
    /// (sum equals `span` under `Fixed` baseline and `0.0` under `FirstPoint`).
    pub knot_weights: Vec<(f64, f64)>,
}

/// Summary of a single detected peak excursion above the baseline.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PeakSummary {
    /// Independent *X* coordinate at the maximum height of the excursion.
    pub peak_x: f64,
    /// Raw *Y* coordinate at the peak apex (`peak_x`).
    pub peak_y: f64,
    /// Vertical amplitude above baseline (`peak_y - baseline >= 0.0`).
    pub height_above_baseline: f64,
    /// Interpolated *X* coordinate where the curve crosses upward above `baseline` (or first sample *X* if already above `baseline`).
    pub start_x: f64,
    /// Interpolated *X* coordinate where the curve crosses back down to `baseline` (or last sample *X* if still above `baseline`).
    pub end_x: f64,
    /// Positive trapezoidal area (`>= 0.0`, in `X * Y` units) enclosed between `[start_x, end_x]` and `baseline`.
    pub area: f64,
    /// Share `area / positive_area` in `[0.0, 1.0]` (`0.0` when `positive_area == 0.0`).
    pub area_fraction: f64,
}

/// Complete Area Under the Curve result with baseline partitioning, peak list, and optional SE.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AucResult {
    /// Total unsigned excursion area `positive_area + negative_area >= 0.0` relative to `baseline` (`X * Y` units).
    pub total_area: f64,
    /// Cumulative trapezoidal area (`>= 0.0`) of all curve segments lying above `baseline` (`Y > baseline`).
    pub positive_area: f64,
    /// Cumulative unsigned trapezoidal area (`>= 0.0`) of all curve segments lying below `baseline` (`Y < baseline`).
    pub negative_area: f64,
    /// Signed net trapezoidal integral `positive_area - negative_area = integral (Y(x) - baseline) dx`.
    pub net_area: f64,
    /// Sum of `area` across all retained [`Self::peaks`] passing `min_peak_height` and `min_area_fraction`.
    pub total_peak_area: f64,
    /// Analytical Bailer (1988) standard error `sqrt(sum_i w_i^2 SE_i^2)` of `net_area` assuming independent point estimates; `None` when point SEs were not supplied (`compute_auc` or single-replicate series) or when `compute_bailer_se` is `false`.
    pub standard_error: Option<f64>,
    /// Chronologically ordered (`start_x` ascending) positive excursions above `baseline` meeting height and area-fraction filters.
    pub peaks: Vec<PeakSummary>,
}

/// Smoothing algorithm selection.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SmoothMethod {
    /// 5-point quadratic/cubic Savitzky–Golay local polynomial filter (Savitzky & Golay 1964).
    SavitzkyGolay5,
    /// 7-point quadratic/cubic Savitzky–Golay local polynomial filter (Savitzky & Golay 1964).
    SavitzkyGolay7,
    /// 9-point quadratic/cubic Savitzky–Golay local polynomial filter (Savitzky & Golay 1964).
    SavitzkyGolay9,
    /// Generalized Savitzky–Golay local polynomial filter of odd `window` (`3..=MAX_SAVITZKY_GOLAY_WINDOW`)
    /// and polynomial `order < window` with Gorry (1990) boundary polynomial fitting.
    SavitzkyGolayGeneral {
        /// Odd smoothing neighborhood width (`3..=MAX_SAVITZKY_GOLAY_WINDOW`).
        window: usize,
        /// Polynomial degree (`< window`, `<= 12`).
        order: usize,
    },
    /// Symmetric unweighted sliding-window arithmetic mean.
    MovingAverage {
        /// Odd/positive window width (`>= 1` points).
        window: usize,
    },
    /// Locally weighted linear regression smoother with tricube kernel and optional bisquare robustness iterations (Cleveland 1979).
    Lowess {
        /// Fraction of sample points in `(0.0, 1.0]` included in each local neighborhood fit.
        span: f64,
        /// Number of Tukey bisquare outlier-downweighting iterations (`0` for standard unweighted LOESS, `2`–`3` for robust LOWESS).
        robustness_iters: usize,
    },
}

/// Numerical differentiation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DerivativeOrder {
    /// First derivative `dY / dX` via non-uniform three-point Lagrange finite differences (`Y / X` units).
    First,
    /// Second derivative `d^2Y / dX^2` (`Y / X^2` units).
    Second,
}

#[derive(Debug, Clone, Copy)]
struct CurvePoint {
    x: f64,
    y: f64,
    se: Option<f64>,
}

/// Compute linear trapezoidal Area Under the Curve (Yeh & Kwan 1978) and peak summaries from
/// `(x, y)` pairs.
pub fn compute_auc(points: &[(f64, f64)], opts: &AucOptions) -> Result<AucResult, TransformError> {
    let pts: Vec<(f64, f64, Option<f64>)> = points.iter().map(|&(x, y)| (x, y, None)).collect();
    let window_opts = AucWindowOptions::from(opts);
    compute_windowed_auc(&pts, &window_opts).map(|res| res.auc)
}

/// Compute trapezoidal AUC with analytical standard-error propagation from `(x, y, se)` tuples.
///
/// `Var(AUC) = sum_i w_i^2 SE_i^2` with trapezoid weights `w_i` (Bailer 1988). This assumes the
/// point estimates are independent (separate cohorts/subjects per time point); omitting
/// within-subject or within-well covariance on repeated measurements can bias the SE in either
/// direction.
pub fn compute_auc_with_se(points: &[(f64, f64, f64)], opts: &AucOptions) -> Result<AucResult, TransformError> {
    let pts: Vec<(f64, f64, Option<f64>)> = points.iter().map(|&(x, y, se)| (x, y, Some(se))).collect();
    let window_opts = AucWindowOptions::from(opts);
    compute_windowed_auc(&pts, &window_opts).map(|res| res.auc)
}

/// Compute partial-window trapezoidal AUC (Yeh & Kwan 1978), clipped peak summaries, and
/// design-gated Bailer (1988) standard error from `(x, y, optional_se)` tuples (`R17.7` / `R19.2`).
pub fn compute_windowed_auc(points: &[(f64, f64, Option<f64>)], opts: &AucWindowOptions) -> Result<WindowedAucResult, TransformError> {
    validate_window_options(opts)?;
    let sorted = prepare_sorted_points(points)?;
    let knots = collapse_tied_auc_points(&sorted)?;
    compute_windowed_auc_on_knots(knots, opts).map(|internal| internal.result).map_err(|message| TransformError::InvalidInput { message })
}

/// Compute AUC for a single dataset in an `XyTable` [`DataSheet`].
pub fn compute_sheet_auc(sheet: &DataSheet, data_set: usize, opts: &AucOptions) -> Result<AucResult, TransformError> {
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "AUC", kind: sheet.kind() });
    };
    if data_set >= xy.data_sets.len() {
        return Err(TransformError::InvalidInput { message: format!("dataset index {data_set} out of bounds") });
    }
    let window_opts = AucWindowOptions::from(opts);
    validate_window_options(&window_opts)?;
    let extracted = collect_sheet_auc_series(xy, data_set)?;
    compute_windowed_auc_on_knots(extracted.knots, &window_opts)
        .map(|internal| internal.result.auc)
        .map_err(|message| TransformError::InvalidInput { message })
}

/// Execute a first-class [`AreaUnderCurveSpec`] analysis against an `XY` [`DataSheet`] and return
/// a populated [`ResultSheet`] with `auc-summary`, optional `auc-peaks`, hookable scalars,
/// `analyzable_data`, and `QOL-7` checklist diagnostics (`R17.7` / `R19.2`).
pub fn execute_area_under_curve(source: &DataSheet, analysis: &AnalysisSpec, spec: &AreaUnderCurveSpec) -> Result<ResultSheet, TransformError> {
    let TableArchetype::Xy(xy) = &source.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "Area Under the Curve", kind: source.kind() });
    };
    let window_opts = AucWindowOptions::from(spec);
    validate_window_options(&window_opts)?;

    let active_cols = resolve_auc_columns(xy.data_sets.len(), &analysis.selected_data_sets)?;
    if active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets for Area Under the Curve") });
    }

    let non_numeric_x_rows = count_non_numeric_x_rows(xy);
    let mut outcomes = Vec::with_capacity(active_cols.len());
    let mut succeeded = 0_usize;

    for &ds_idx in &active_cols {
        let title = xy.data_sets.get(ds_idx).map_or_else(String::new, |ds| ds.title.clone());
        let extracted = match collect_sheet_auc_series(xy, ds_idx) {
            Ok(extracted) => extracted,
            Err(err) => {
                outcomes.push(SeriesAucOutcome { ds_idx, title, outcome: Err(err.to_string()) });
                continue;
            }
        };
        let orig_knot_xs: Vec<f64> = extracted.knots.iter().map(|p| p.x).collect();
        let outcome = if extracted.knots.len() < 2 {
            let reason = if non_numeric_x_rows > 0 {
                String::from("Fewer than 2 distinct finite numeric X points (non-numeric X cells were ignored)")
            } else {
                String::from("Fewer than 2 distinct finite X points")
            };
            Err(reason)
        } else {
            match compute_windowed_auc_on_knots(extracted.knots, &window_opts) {
                Ok(internal) => {
                    succeeded += 1;
                    let bridged_interior_rows =
                        count_bridged_interior_rows(xy, &extracted.active_rows, &orig_knot_xs, internal.first_contrib_idx, internal.last_contrib_idx);
                    Ok(EvaluatedSeriesAuc { result: internal.result, bridged_interior_rows })
                }
                Err(reason) => Err(reason),
            }
        };
        outcomes.push(SeriesAucOutcome { ds_idx, title, outcome });
    }

    if succeeded == 0 {
        let first_reason = outcomes
            .iter()
            .find_map(|o| o.outcome.as_ref().err().cloned())
            .unwrap_or_else(|| String::from("no selected series produced a valid AUC"));
        let hint = if non_numeric_x_rows > 0 {
            " Area Under the Curve requires numeric X coordinates (for example seconds or minutes rather than text timestamps)."
        } else {
            ""
        };
        return Err(TransformError::InvalidInput {
            message: format!("Area Under the Curve failed for all {} selected series: {first_reason}.{hint}", outcomes.len()),
        });
    }

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;
    sheet.tabs.push(build_auc_summary_tab(&outcomes, spec));
    if let Some(peaks_tab) = build_auc_peaks_tab(&outcomes, spec) {
        sheet.tabs.push(peaks_tab);
    }
    push_auc_scalars(&mut sheet.scalars, &outcomes);
    sheet.analyzable_data = Some(build_auc_analyzable_sheet(analysis, &outcomes)?);
    sheet.checklist = build_auc_checklist(&outcomes, spec, non_numeric_x_rows);
    Ok(sheet)
}

struct ExtractedSheetAucSeries {
    knots: Vec<CurvePoint>,
    active_rows: Vec<bool>,
}

fn collect_sheet_auc_series(xy: &XyTable, data_set: usize) -> Result<ExtractedSheetAucSeries, TransformError> {
    let Some(ds) = xy.data_sets.get(data_set) else {
        return Err(TransformError::InvalidInput { message: format!("dataset index {data_set} out of bounds") });
    };
    let mut active_rows = vec![false; xy.row_count()];
    let raw = if xy.y_subcolumn_mode.supports_parametric_moments() {
        collect_parametric_auc_points(xy, data_set, &mut active_rows)?
    } else if xy.y_subcolumn_mode.is_pre_summarized() {
        let mut central = Vec::new();
        for row in 0..xy.row_count() {
            let Some(x_raw) = xy.x_summary_at(row)?.filter(|v| v.is_finite()) else {
                continue;
            };
            let Some(subcells) = ds.cells.get(row) else {
                continue;
            };
            if let Some(center) = subcells.first().and_then(Cell::active_number) {
                if let Some(flag) = active_rows.get_mut(row) {
                    *flag = true;
                }
                central.push((normalize_zero(x_raw), center, None));
            }
        }
        central
    } else {
        collect_replicate_auc_points(xy, ds, &mut active_rows)?
    };
    let sorted = prepare_sorted_points(&raw)?;
    let knots = collapse_tied_auc_points(&sorted)?;
    Ok(ExtractedSheetAucSeries { knots, active_rows })
}

fn collect_parametric_auc_points(xy: &XyTable, data_set: usize, active_rows: &mut [bool]) -> Result<Vec<(f64, f64, Option<f64>)>, TransformError> {
    let mut rows: Vec<(f64, SummarizedPoint)> = Vec::new();
    for row in 0..xy.row_count() {
        let Some(x_raw) = xy.x_summary_at(row)? else {
            continue;
        };
        if !x_raw.is_finite() {
            continue;
        }
        if let Some(pt) = xy.summarized_y_point(row, data_set)?
            && pt.mean.is_finite()
            && pt.n.is_finite()
            && pt.n > 0.0
        {
            if let Some(flag) = active_rows.get_mut(row) {
                *flag = true;
            }
            rows.push((normalize_zero(x_raw), pt));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut out = Vec::new();
    let mut i = 0_usize;
    while let Some(&(x_k, first_pt)) = rows.get(i) {
        let mut j = i + 1;
        while rows.get(j).is_some_and(|&(x, _)| x == x_k) {
            j += 1;
        }
        if j - i == 1 {
            let se = (first_pt.n >= 2.0).then(|| first_pt.sd / first_pt.n.sqrt());
            out.push((x_k, first_pt.mean, se));
        } else if let Some(group) = rows.get(i..j) {
            let mut n_acc = sum::NeumaierSum::new();
            let mut wmean_acc = sum::NeumaierSum::new();
            let mut ssw_acc = sum::NeumaierSum::new();
            for &(_, pt) in group {
                n_acc.add(pt.n);
                wmean_acc.add(pt.n * pt.mean);
                ssw_acc.add(pt.ss_within);
            }
            let n_tot = n_acc.total();
            let mean_p = wmean_acc.total() / n_tot;
            let mut ssb_acc = sum::NeumaierSum::new();
            for &(_, pt) in group {
                let d = pt.mean - mean_p;
                ssb_acc.add(pt.n * d * d);
            }
            let se = if n_tot >= 2.0 {
                let sd_p = ((ssw_acc.total() + ssb_acc.total()) / (n_tot - 1.0)).max(0.0).sqrt();
                Some(sd_p / n_tot.sqrt())
            } else {
                None
            };
            out.push((x_k, mean_p, se));
        }
        i = j;
    }
    Ok(out)
}

fn collect_replicate_auc_points(
    xy: &XyTable,
    ds: &curvebook_doc::DataSetColumn,
    active_rows: &mut [bool],
) -> Result<Vec<(f64, f64, Option<f64>)>, TransformError> {
    let mut obs: Vec<(f64, f64)> = Vec::new();
    for row in 0..xy.row_count() {
        let Some(x_raw) = xy.x_summary_at(row)?.filter(|v| v.is_finite()) else {
            continue;
        };
        let Some(subcells) = ds.cells.get(row) else {
            continue;
        };
        let x = normalize_zero(x_raw);
        let mut saw_y = false;
        for y in subcells.iter().filter_map(Cell::active_number) {
            obs.push((x, y));
            saw_y = true;
        }
        if saw_y && let Some(flag) = active_rows.get_mut(row) {
            *flag = true;
        }
    }
    obs.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut out = Vec::new();
    let mut i = 0_usize;
    while let Some(&(x_k, _)) = obs.get(i) {
        let mut j = i + 1;
        while obs.get(j).is_some_and(|&(x, _)| x == x_k) {
            j += 1;
        }
        let ys: Vec<f64> = obs.get(i..j).unwrap_or_default().iter().map(|&(_, y)| y).collect();
        let mean = sum::mean(&ys)?;
        let se = if ys.len() >= 2 { Some(sum::SummaryMoments::from_slice(&ys)?.sem()?) } else { None };
        out.push((x_k, mean, se));
        i = j;
    }
    Ok(out)
}

fn boundary_tol(bound: f64) -> f64 {
    1e-12 * bound.abs().max(1.0)
}

fn validate_window_options(opts: &AucWindowOptions) -> Result<(), TransformError> {
    if let AucBaseline::Fixed { value } = opts.baseline
        && !value.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("AUC baseline must be finite") });
    }
    if let Some(lo) = opts.x_min
        && !lo.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("AUC x_min must be finite") });
    }
    if let Some(hi) = opts.x_max
        && !hi.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("AUC x_max must be finite") });
    }
    if let (Some(lo), Some(hi)) = (opts.x_min, opts.x_max)
        && lo >= hi
    {
        return Err(TransformError::InvalidSpec { message: format!("AUC x_min ({lo}) must be strictly less than x_max ({hi})") });
    }
    if !opts.min_peak_height.is_finite() || opts.min_peak_height < 0.0 {
        return Err(TransformError::InvalidSpec { message: format!("AUC min_peak_height must be finite and >= 0, got {}", opts.min_peak_height) });
    }
    if !opts.min_area_fraction.is_finite() || !(0.0..=1.0).contains(&opts.min_area_fraction) {
        return Err(TransformError::InvalidSpec {
            message: format!("AUC min_area_fraction must be finite and in [0, 1], got {}", opts.min_area_fraction),
        });
    }
    Ok(())
}

struct WindowedAucInternal {
    result: WindowedAucResult,
    first_contrib_idx: usize,
    last_contrib_idx: usize,
}

fn resolve_window_bounds(pts: &mut [CurvePoint], x_min: Option<f64>, x_max: Option<f64>) -> Result<(f64, f64), String> {
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        return Err(String::from("AUC requires at least 2 distinct finite X points"));
    };
    let data_min = first.x;
    let data_max = last.x;

    let start_x = match x_min {
        Some(req_min) => {
            let tol = boundary_tol(req_min);
            if data_min > req_min + tol {
                return Err(format!(
                    "lower X coverage failed: data starts at {}, requires <= {}",
                    format_compact_f64(data_min),
                    format_compact_f64(req_min)
                ));
            }
            if data_min > req_min
                && let Some(p0) = pts.first_mut()
            {
                p0.x = normalize_zero(req_min);
            }
            normalize_zero(req_min)
        }
        None => data_min,
    };

    let end_x = match x_max {
        Some(req_max) => {
            let tol = boundary_tol(req_max);
            if data_max < req_max - tol {
                return Err(format!(
                    "upper X coverage failed: data ends at {}, requires >= {}",
                    format_compact_f64(data_max),
                    format_compact_f64(req_max)
                ));
            }
            if data_max < req_max
                && let Some(p_last) = pts.last_mut()
            {
                p_last.x = normalize_zero(req_max);
            }
            normalize_zero(req_max)
        }
        None => data_max,
    };

    if !(end_x > start_x && (end_x - start_x).is_finite()) {
        return Err(format!(
            "empty integration window: effective range [{}, {}] has non-positive width",
            format_compact_f64(start_x),
            format_compact_f64(end_x)
        ));
    }
    Ok((start_x, end_x))
}

fn compute_windowed_auc_on_knots(mut pts: Vec<CurvePoint>, opts: &AucWindowOptions) -> Result<WindowedAucInternal, String> {
    if pts.len() < 2 {
        return Err(String::from("AUC requires at least 2 distinct finite X points"));
    }
    let (start_x, end_x) = resolve_window_bounds(&mut pts, opts.x_min, opts.x_max)?;
    let span = normalize_zero(end_x - start_x);

    let n = pts.len();
    let mut weight_acc = vec![sum::NeumaierSum::new(); n];
    let mut contributing = vec![false; n];
    let mut clipped: Vec<CurvePoint> = Vec::with_capacity(n + 2);
    let mut first_active: Option<(usize, f64, f64)> = None;

    for (i, pair) in pts.windows(2).enumerate() {
        let &[p0, p1] = pair else { continue };
        let dx = p1.x - p0.x;
        if dx <= 0.0 {
            continue;
        }
        let a = p0.x.max(start_x);
        let b = p1.x.min(end_x);
        if b <= a {
            continue;
        }
        let seg_len = b - a;
        let t_a = if a == p0.x { 0.0 } else { ((a - p0.x) / dx).clamp_or_lo(0.0, 1.0) };
        let t_b = if b == p1.x { 1.0 } else { ((b - p0.x) / dx).clamp_or_lo(0.0, 1.0) };
        let y_a = if a == p0.x { p0.y } else { (1.0 - t_a) * p0.y + t_a * p1.y };
        let y_b = if b == p1.x { p1.y } else { (1.0 - t_b) * p0.y + t_b * p1.y };
        let mid = 0.5 * (t_a + t_b);

        if let Some([w0, w1]) = weight_acc.get_mut(i..=i + 1) {
            w0.add(seg_len * (1.0 - mid));
            w1.add(seg_len * mid);
        }
        if let Some([c0, c1]) = contributing.get_mut(i..=i + 1) {
            *c0 = true;
            *c1 = true;
        }

        if first_active.is_none() {
            first_active = Some((i, t_a, y_a));
            clipped.push(CurvePoint { x: a, y: y_a, se: None });
        }
        clipped.push(CurvePoint { x: b, y: y_b, se: None });
    }

    let Some((k0, t0, y_start)) = first_active else {
        return Err(String::from("no curve segments overlap the requested X window"));
    };

    let resolved_baseline = match opts.baseline {
        AucBaseline::Fixed { value } => normalize_zero(value),
        AucBaseline::FirstPoint => {
            if let Some([w0, w1]) = weight_acc.get_mut(k0..=k0 + 1) {
                w0.add(-span * (1.0 - t0));
                w1.add(-span * t0);
            }
            normalize_zero(y_start)
        }
    };

    let (pos_area, neg_area, raw_peaks) = integrate_segments_and_peaks(&clipped, resolved_baseline);
    let net_area = normalize_zero(pos_area - neg_area);
    let total_area = normalize_zero(pos_area + neg_area);

    let mut missing_se_x = Vec::new();
    let mut knot_weights = Vec::new();
    let mut first_contrib_idx = n;
    let mut last_contrib_idx = 0_usize;
    let mut var_acc = sum::NeumaierSum::new();

    for (idx, ((pt, &is_contrib), w_acc)) in pts.iter().zip(contributing.iter()).zip(weight_acc.iter()).enumerate() {
        if !is_contrib {
            continue;
        }
        first_contrib_idx = first_contrib_idx.min(idx);
        last_contrib_idx = last_contrib_idx.max(idx);
        let w = normalize_zero(w_acc.total());
        knot_weights.push((pt.x, w));
        match pt.se {
            Some(se) => var_acc.add((w * se) * (w * se)),
            None => missing_se_x.push(pt.x),
        }
    }

    let standard_error = if opts.compute_bailer_se && missing_se_x.is_empty() { Some(normalize_zero(var_acc.total().max(0.0).sqrt())) } else { None };

    let qualifying: Vec<PeakSummary> = raw_peaks
        .into_iter()
        .filter(|p| p.height_above_baseline >= opts.min_peak_height)
        .filter(|p| if pos_area > 0.0 { (p.area / pos_area) >= opts.min_area_fraction } else { opts.min_area_fraction == 0.0 })
        .map(|mut p| {
            p.area_fraction = if pos_area > 0.0 { p.area / pos_area } else { 0.0 };
            p
        })
        .collect();
    let total_peak_area = normalize_zero(sum::sum(&qualifying.iter().map(|p| p.area).collect::<Vec<_>>()));
    let n_points = knot_weights.len();

    Ok(WindowedAucInternal {
        result: WindowedAucResult {
            auc: AucResult {
                total_area,
                positive_area: normalize_zero(pos_area),
                negative_area: normalize_zero(neg_area),
                net_area,
                total_peak_area,
                standard_error,
                peaks: qualifying,
            },
            start_x,
            end_x,
            span,
            n_points,
            resolved_baseline,
            missing_se_x,
            knot_weights,
        },
        first_contrib_idx,
        last_contrib_idx,
    })
}

fn collapse_tied_auc_points(pts: &[CurvePoint]) -> Result<Vec<CurvePoint>, TransformError> {
    let mut knots = Vec::with_capacity(pts.len());
    let mut i = 0_usize;
    while let Some(&first_pt) = pts.get(i) {
        let x_k = first_pt.x;
        let mut j = i + 1;
        while pts.get(j).is_some_and(|p| p.x == x_k) {
            j += 1;
        }
        if j - i == 1 {
            knots.push(first_pt);
        } else if let Some(slice) = pts.get(i..j) {
            let ys: Vec<f64> = slice.iter().map(|p| p.y).collect();
            let mean_y = sum::mean(&ys)?;
            let se = if slice.iter().all(|p| p.se.is_some()) {
                let mut var_acc = sum::NeumaierSum::new();
                for p in slice {
                    let s = p.se.unwrap_or(0.0);
                    var_acc.add(s * s);
                }
                #[allow(clippy::cast_precision_loss)]
                let m = slice.len() as f64;
                Some(var_acc.total().max(0.0).sqrt() / m)
            } else {
                None
            };
            knots.push(CurvePoint { x: x_k, y: mean_y, se });
        }
        i = j;
    }
    Ok(knots)
}

fn prepare_sorted_points(raw: &[(f64, f64, Option<f64>)]) -> Result<Vec<CurvePoint>, TransformError> {
    let mut pts = Vec::with_capacity(raw.len());
    for &(x_raw, y, se) in raw {
        if !x_raw.is_finite() || !y.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("curve points must have finite x and y") });
        }
        if let Some(s) = se
            && (!s.is_finite() || s < 0.0)
        {
            return Err(TransformError::InvalidInput { message: format!("curve standard error must be finite and >= 0, got {s}") });
        }
        pts.push(CurvePoint { x: normalize_zero(x_raw), y, se });
    }
    pts.sort_by(|a, b| a.x.total_cmp(&b.x));
    Ok(pts)
}

struct ActivePeak {
    start_x: f64,
    peak_x: f64,
    peak_y: f64,
    area_acc: sum::NeumaierSum,
}

fn integrate_segments_and_peaks(pts: &[CurvePoint], baseline: f64) -> (f64, f64, Vec<PeakSummary>) {
    let mut pos_acc = sum::NeumaierSum::new();
    let mut neg_acc = sum::NeumaierSum::new();
    let mut peaks = Vec::new();
    let mut active: Option<ActivePeak> = pts.first().filter(|p0| p0.y > baseline).map(|p0| ActivePeak {
        start_x: p0.x,
        peak_x: p0.x,
        peak_y: p0.y,
        area_acc: sum::NeumaierSum::new(),
    });

    for pair in pts.windows(2) {
        let &[p0, p1] = pair else { continue };
        let dx = p1.x - p0.x;
        if dx <= 0.0 {
            continue;
        }
        let d0 = p0.y - baseline;
        let d1 = p1.y - baseline;

        if d0 >= 0.0 && d1 >= 0.0 {
            let area = 0.5 * (d0 + d1) * dx;
            pos_acc.add(area);
            if d0 > 0.0 || d1 > 0.0 {
                let pk = active.get_or_insert_with(|| ActivePeak { start_x: p0.x, peak_x: p0.x, peak_y: p0.y, area_acc: sum::NeumaierSum::new() });
                pk.area_acc.add(area);
                if p1.y > pk.peak_y {
                    pk.peak_x = p1.x;
                    pk.peak_y = p1.y;
                }
            }
            if d1 == 0.0
                && let Some(finished) = active.take()
            {
                peaks.push(finish_peak(finished, p1.x, baseline));
            }
        } else if d0 <= 0.0 && d1 <= 0.0 {
            neg_acc.add(-0.5 * (d0 + d1) * dx);
            if let Some(finished) = active.take() {
                peaks.push(finish_peak(finished, p0.x, baseline));
            }
        } else {
            let scale = d0.abs().max(d1.abs());
            let frac = if scale > 0.0 && scale.is_finite() {
                let s0 = d0 / scale;
                let s1 = d1 / scale;
                (s0.abs() / (s0 - s1).abs()).clamp_or_lo(0.0, 1.0)
            } else {
                0.5
            };
            let x_cross = (p0.x + frac * dx).clamp_or_lo(p0.x, p1.x);
            if d0 > 0.0 {
                let area = 0.5 * d0 * (x_cross - p0.x);
                pos_acc.add(area);
                neg_acc.add(-0.5 * d1 * (p1.x - x_cross));
                if let Some(mut pk) = active.take() {
                    pk.area_acc.add(area);
                    peaks.push(finish_peak(pk, x_cross, baseline));
                }
            } else {
                neg_acc.add(-0.5 * d0 * (x_cross - p0.x));
                let area = 0.5 * d1 * (p1.x - x_cross);
                pos_acc.add(area);
                let mut pk = ActivePeak { start_x: x_cross, peak_x: p1.x, peak_y: p1.y, area_acc: sum::NeumaierSum::new() };
                pk.area_acc.add(area);
                active = Some(pk);
            }
        }
    }

    if let Some(finished) = active.take() {
        let end_x = pts.last().map_or(finished.start_x, |p| p.x);
        peaks.push(finish_peak(finished, end_x, baseline));
    }

    (pos_acc.total(), neg_acc.total(), peaks)
}

fn finish_peak(pk: ActivePeak, end_x: f64, baseline: f64) -> PeakSummary {
    PeakSummary {
        peak_x: pk.peak_x,
        peak_y: pk.peak_y,
        height_above_baseline: pk.peak_y - baseline,
        start_x: pk.start_x,
        end_x,
        area: pk.area_acc.total(),
        area_fraction: 0.0,
    }
}

struct EvaluatedSeriesAuc {
    result: WindowedAucResult,
    bridged_interior_rows: usize,
}

struct SeriesAucOutcome {
    ds_idx: usize,
    title: String,
    outcome: Result<EvaluatedSeriesAuc, String>,
}

fn resolve_auc_columns(total_cols: usize, selected: &[usize]) -> Result<Vec<usize>, TransformError> {
    crate::ops::resolve_selected_columns(total_cols, selected, &[])
}

fn count_non_numeric_x_rows(xy: &XyTable) -> usize {
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        return 0;
    }
    let mut count = 0_usize;
    for row in 0..xy.row_count() {
        let Some(subcells) = xy.x_cells.get(row) else {
            continue;
        };
        let has_non_numeric_text = subcells.iter().any(|cell| !cell.excluded && cell.active_text().is_some());
        if has_non_numeric_text && xy.x_summary_at(row).ok().flatten().is_none() {
            count += 1;
        }
    }
    count
}

fn row_raw_finite_x(xy: &XyTable, row: usize) -> Option<f64> {
    if let Ok(Some(x)) = xy.x_summary_at(row)
        && x.is_finite()
    {
        return Some(normalize_zero(x));
    }
    if let Some(x) = xy.raw_x_value_at(row)
        && x.is_finite()
    {
        return Some(normalize_zero(x));
    }
    if let XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(_) } = xy.x_mode
        && let Some(subcells) = xy.x_cells.get(row)
    {
        let vals: Vec<f64> = subcells.iter().filter_map(|c| c.value.finite_f64()).collect();
        if !vals.is_empty()
            && let Ok(mean) = sum::mean(&vals)
            && mean.is_finite()
        {
            return Some(normalize_zero(mean));
        }
    }
    None
}

fn count_bridged_interior_rows(xy: &XyTable, active_rows: &[bool], orig_knot_xs: &[f64], first_contrib_idx: usize, last_contrib_idx: usize) -> usize {
    let (Some(&min_x), Some(&max_x)) = (orig_knot_xs.get(first_contrib_idx), orig_knot_xs.get(last_contrib_idx)) else {
        return 0;
    };
    let mut bridged = 0_usize;
    for row in 0..xy.row_count() {
        if active_rows.get(row).copied().unwrap_or(false) {
            continue;
        }
        let Some(x) = row_raw_finite_x(xy, row) else {
            continue;
        };
        if x > min_x && x < max_x && orig_knot_xs.binary_search_by(|k| k.total_cmp(&x)).is_err() {
            bridged += 1;
        }
    }
    bridged
}

fn auc_num_cell(value: f64) -> ResultCell {
    ResultCell::Number { value, prefix: None, units: None }
}

fn dominant_peak(peaks: &[PeakSummary]) -> Option<&PeakSummary> {
    peaks.iter().max_by(|a, b| {
        a.height_above_baseline
            .total_cmp(&b.height_above_baseline)
            .then_with(|| a.area.total_cmp(&b.area))
            .then_with(|| b.peak_x.total_cmp(&a.peak_x))
    })
}

fn build_auc_summary_tab(outcomes: &[SeriesAucOutcome], spec: &AreaUnderCurveSpec) -> ResultTab {
    let column_headers = vec![
        String::from("Start X"),
        String::from("End X"),
        String::from("Span"),
        String::from("N Points"),
        String::from("Baseline"),
        String::from("Positive Area"),
        String::from("Negative Area"),
        String::from("Net Area"),
        String::from("Total Area"),
        String::from("Net Area SE (Bailer, indep.)"),
        String::from("Peak Count"),
        String::from("Peak X"),
        String::from("Peak Y"),
        String::from("Status"),
    ];
    let mut row_labels = Vec::with_capacity(outcomes.len());
    let mut rows = Vec::with_capacity(outcomes.len());

    for entry in outcomes {
        row_labels.push(entry.title.clone());
        match &entry.outcome {
            Ok(eval) => {
                let r = &eval.result;
                let primary = dominant_peak(&r.auc.peaks);
                #[allow(clippy::cast_precision_loss)]
                let n_pts = r.n_points as f64;
                #[allow(clippy::cast_precision_loss)]
                let pk_cnt = r.auc.peaks.len() as f64;
                rows.push(vec![
                    auc_num_cell(r.start_x),
                    auc_num_cell(r.end_x),
                    auc_num_cell(r.span),
                    auc_num_cell(n_pts),
                    auc_num_cell(r.resolved_baseline),
                    auc_num_cell(r.auc.positive_area),
                    auc_num_cell(r.auc.negative_area),
                    auc_num_cell(r.auc.net_area),
                    auc_num_cell(r.auc.total_area),
                    r.auc.standard_error.map_or(ResultCell::Empty, auc_num_cell),
                    auc_num_cell(pk_cnt),
                    primary.map_or(ResultCell::Empty, |p| auc_num_cell(p.peak_x)),
                    primary.map_or(ResultCell::Empty, |p| auc_num_cell(p.peak_y)),
                    ResultCell::Text(String::from("OK")),
                ]);
            }
            Err(reason) => {
                rows.push(vec![
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Text(format!("Unavailable: {reason}")),
                ]);
            }
        }
    }

    let baseline_note = match spec.baseline {
        AucBaseline::Fixed { value } => format!("Fixed baseline Y = {}.", format_compact_f64(value)),
        AucBaseline::FirstPoint => String::from(
            "First-point baseline Y(Start X) resolved on each series's clipped curve (linearly interpolated when Start X lies between knots).",
        ),
    };
    let se_note = if spec.independent_time_points {
        "Net Area SE uses Bailer (1988) analytical propagation assuming independent time-point estimates; blank if any contributing knot lacks a finite point SE (for example n = 1)."
    } else {
        "Net Area SE is blank because independent_time_points is false (Bailer 1988 requires independent time-point cohorts)."
    };

    ResultTab {
        id: String::from("auc-summary"),
        title: String::from("Area under the curve"),
        kind: ResultTabKind::MainSummary,
        column_headers,
        row_labels,
        rows,
        footnotes: vec![format!("Linear trapezoidal integration (Yeh & Kwan 1978). {baseline_note}"), String::from(se_note)],
    }
}

fn build_auc_peaks_tab(outcomes: &[SeriesAucOutcome], spec: &AreaUnderCurveSpec) -> Option<ResultTab> {
    let mut row_labels = Vec::new();
    let mut rows = Vec::new();

    for entry in outcomes {
        let Ok(eval) = &entry.outcome else {
            continue;
        };
        for (idx, pk) in eval.result.auc.peaks.iter().enumerate() {
            let peak_num = idx + 1;
            row_labels.push(format!("{} #{peak_num}", entry.title));
            #[allow(clippy::cast_precision_loss)]
            let peak_num_f = peak_num as f64;
            rows.push(vec![
                ResultCell::Text(entry.title.clone()),
                auc_num_cell(peak_num_f),
                auc_num_cell(pk.peak_x),
                auc_num_cell(pk.peak_y),
                auc_num_cell(pk.height_above_baseline),
                auc_num_cell(pk.start_x),
                auc_num_cell(pk.end_x),
                auc_num_cell(pk.area),
                auc_num_cell(pk.area_fraction),
            ]);
        }
    }

    if rows.is_empty() {
        return None;
    }

    Some(ResultTab {
        id: String::from("auc-peaks"),
        title: String::from("Peaks"),
        kind: ResultTabKind::DescriptiveSummary,
        column_headers: vec![
            String::from("Series"),
            String::from("Peak #"),
            String::from("Peak X"),
            String::from("Peak Y"),
            String::from("Height Above Baseline"),
            String::from("Start X"),
            String::from("End X"),
            String::from("Area"),
            String::from("Area Fraction"),
        ],
        row_labels,
        rows,
        footnotes: vec![format!(
            "Positive excursions above the resolved baseline clipped to each series's [Start X, End X] window (min_peak_height = {}, min_area_fraction = {}).",
            format_compact_f64(spec.min_peak_height),
            format_compact_f64(spec.min_area_fraction)
        )],
    })
}

fn push_auc_scalars(scalars: &mut Vec<ResultScalarEntry>, outcomes: &[SeriesAucOutcome]) {
    for entry in outcomes {
        let Ok(eval) = &entry.outcome else {
            continue;
        };
        let auc = &eval.result.auc;
        for (key, value) in
            [("PositiveArea", auc.positive_area), ("NegativeArea", auc.negative_area), ("NetArea", auc.net_area), ("TotalArea", auc.total_area)]
        {
            if value.is_finite() {
                scalars.push(ResultScalarEntry { key: String::from(key), data_set_index: Some(entry.ds_idx), value, units: None });
            }
        }
        if let Some(se) = auc.standard_error
            && se.is_finite()
        {
            scalars.push(ResultScalarEntry { key: String::from("NetAreaSe"), data_set_index: Some(entry.ds_idx), value: se, units: None });
        }
    }
}

fn build_auc_analyzable_sheet(analysis: &AnalysisSpec, outcomes: &[SeriesAucOutcome]) -> Result<DataSheet, TransformError> {
    let row_count = outcomes.len();
    let specs: [(&str, VariableRole); 11] = [
        ("Series", VariableRole::Label),
        ("Start X", VariableRole::Continuous),
        ("End X", VariableRole::Continuous),
        ("Span", VariableRole::Continuous),
        ("N Points", VariableRole::Continuous),
        ("Baseline", VariableRole::Continuous),
        ("Positive Area", VariableRole::Continuous),
        ("Negative Area", VariableRole::Continuous),
        ("Net Area", VariableRole::Continuous),
        ("Total Area", VariableRole::Continuous),
        ("Net Area SE", VariableRole::Continuous),
    ];

    let mut variables = Vec::with_capacity(specs.len());
    for (title, role) in specs {
        let mut col = VariableColumn::new(title, row_count)?;
        col.lock_role(role);
        variables.push(col);
    }

    let mut row_titles = Vec::with_capacity(row_count);
    if let [v0, v1, v2, v3, v4, v5, v6, v7, v8, v9, v10] = variables.as_mut_slice() {
        for (row, entry) in outcomes.iter().enumerate() {
            row_titles.push(entry.title.clone());
            if let Some(c) = v0.cells.get_mut(row) {
                *c = Cell::text(entry.title.clone());
            }
            if let Ok(eval) = &entry.outcome {
                let r = &eval.result;
                #[allow(clippy::cast_precision_loss)]
                let n_pts = r.n_points as f64;
                let vals = [
                    Cell::number(r.start_x),
                    Cell::number(r.end_x),
                    Cell::number(r.span),
                    Cell::number(n_pts),
                    Cell::number(r.resolved_baseline),
                    Cell::number(r.auc.positive_area),
                    Cell::number(r.auc.negative_area),
                    Cell::number(r.auc.net_area),
                    Cell::number(r.auc.total_area),
                    r.auc.standard_error.map_or_else(Cell::empty, Cell::number),
                ];
                for (var, val) in
                    [&mut *v1, &mut *v2, &mut *v3, &mut *v4, &mut *v5, &mut *v6, &mut *v7, &mut *v8, &mut *v9, &mut *v10].into_iter().zip(vals)
                {
                    if let Some(c) = var.cells.get_mut(row) {
                        *c = val;
                    }
                }
            }
        }
    }

    let mv = MultipleVariablesTable { row_titles, row_titles_expanded: false, variables };
    let data_id = format!("{}-data", analysis.id.as_str());
    let data_title = format!("{} (data)", analysis.effective_title());
    let sheet = match DataSheet::new(data_id, data_title.clone(), TableArchetype::MultipleVariables(mv.clone())) {
        Ok(s) => s,
        Err(_) => DataSheet::new(analysis.id.as_str(), analysis.effective_title(), TableArchetype::MultipleVariables(mv))?,
    };
    Ok(sheet)
}

fn build_auc_checklist(outcomes: &[SeriesAucOutcome], spec: &AreaUnderCurveSpec, non_numeric_x_rows: usize) -> Vec<ChecklistItem> {
    let mut items = Vec::new();

    if !spec.independent_time_points {
        items.push(ChecklistItem {
            assumption: String::from("Time-point independence (Bailer SE)"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("independent_time_points = false")),
            explanation: String::from(
                "Net Area SE is left blank because Bailer's (1988) analytical SE assumes independent time-point estimates (separate cohorts or subjects per time point). On longitudinal or repeated-measures curves, omitting within-well/within-subject covariance can bias SE in either direction (especially under FirstPoint baseline, where adjusted knot weights have opposite signs).",
            ),
            remediation: None,
        });
    } else {
        push_missing_se_checklist_item(&mut items, outcomes);
    }

    if spec.x_min.is_none() || spec.x_max.is_none() {
        push_window_comparability_checklist_item(&mut items, outcomes);
    }

    push_unavailable_series_checklist_item(&mut items, outcomes);
    push_bridged_rows_checklist_item(&mut items, outcomes);

    if non_numeric_x_rows > 0 {
        items.push(ChecklistItem {
            assumption: String::from("Numeric X coordinates"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("{non_numeric_x_rows} non-numeric X row(s) ignored")),
            explanation: format!(
                "Ignored {non_numeric_x_rows} row(s) with non-numeric text in the X column. Area Under the Curve requires numeric X coordinates in the desired integration units (for example seconds or minutes rather than text timestamps)."
            ),
            remediation: None,
        });
    }

    items
}

fn push_missing_se_checklist_item(items: &mut Vec<ChecklistItem>, outcomes: &[SeriesAucOutcome]) {
    let affected: Vec<(&str, &[f64])> = outcomes
        .iter()
        .filter_map(|entry| {
            let eval = entry.outcome.as_ref().ok()?;
            (!eval.result.missing_se_x.is_empty()).then_some((entry.title.as_str(), eval.result.missing_se_x.as_slice()))
        })
        .collect();
    if affected.is_empty() {
        return;
    }

    const MAX_LISTED_SERIES: usize = 12;
    const MAX_LISTED_KNOTS: usize = 8;
    let mut parts = Vec::with_capacity(affected.len().min(MAX_LISTED_SERIES));
    for &(title, xs) in affected.iter().take(MAX_LISTED_SERIES) {
        let mut x_strs: Vec<String> = xs.iter().take(MAX_LISTED_KNOTS).map(|&x| format_compact_f64(x)).collect();
        if xs.len() > MAX_LISTED_KNOTS {
            x_strs.push(format!("... ({} knots total)", xs.len()));
        }
        parts.push(format!("{title} (X = {})", x_strs.join(", ")));
    }
    let overflow =
        if affected.len() > MAX_LISTED_SERIES { format!("; ... and {} more series", affected.len() - MAX_LISTED_SERIES) } else { String::new() };
    let summary = format!("{}{overflow}", parts.join("; "));
    items.push(ChecklistItem {
        assumption: String::from("Point SE availability (n = 1 knots)"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(summary.clone()),
        explanation: format!(
            "Net Area SE was left blank for {} series because at least one contributing knot lacked a finite point SE (for example n = 1 replicate or non-parametric summary): {summary}.",
            affected.len()
        ),
        remediation: None,
    });
}

fn push_window_comparability_checklist_item(items: &mut Vec<ChecklistItem>, outcomes: &[SeriesAucOutcome]) {
    let available: Vec<(&str, f64, f64, f64)> = outcomes
        .iter()
        .filter_map(|entry| {
            let r = &entry.outcome.as_ref().ok()?.result;
            Some((entry.title.as_str(), r.start_x, r.end_x, r.span))
        })
        .collect();
    let Some(&(_, ref_start, ref_end, _)) = available.first() else {
        return;
    };
    let differs = available.iter().skip(1).any(|&(_, start_x, end_x, _)| {
        let tol_start = boundary_tol(ref_start.abs().max(start_x.abs()));
        let tol_end = boundary_tol(ref_end.abs().max(end_x.abs()));
        (start_x - ref_start).abs() > tol_start || (end_x - ref_end).abs() > tol_end
    });
    if !differs {
        return;
    }

    const MAX_LISTED: usize = 12;
    let mut parts = Vec::with_capacity(available.len().min(MAX_LISTED));
    for &(title, start_x, end_x, span) in available.iter().take(MAX_LISTED) {
        parts.push(format!("{title}: [{}, {}] (span {})", format_compact_f64(start_x), format_compact_f64(end_x), format_compact_f64(span)));
    }
    let overflow = if available.len() > MAX_LISTED { format!("; ... and {} more series", available.len() - MAX_LISTED) } else { String::new() };
    let detail = format!("{}{overflow}", parts.join("; "));
    items.push(ChecklistItem {
        assumption: String::from("Comparable integration windows"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(detail.clone()),
        explanation: format!(
            "Evaluated series integrate over different effective [Start X, End X] windows because at least one integration bound was omitted: {detail}. Raw AUC values over unequal spans are not directly comparable; specify both x_min and x_max to enforce a common integration window."
        ),
        remediation: None,
    });
}

fn push_unavailable_series_checklist_item(items: &mut Vec<ChecklistItem>, outcomes: &[SeriesAucOutcome]) {
    let unavailable: Vec<(&str, &str)> =
        outcomes.iter().filter_map(|entry| Some((entry.title.as_str(), entry.outcome.as_ref().err()?.as_str()))).collect();
    if unavailable.is_empty() {
        return;
    }

    const MAX_LISTED: usize = 12;
    let mut parts = Vec::with_capacity(unavailable.len().min(MAX_LISTED));
    for &(title, reason) in unavailable.iter().take(MAX_LISTED) {
        parts.push(format!("{title} ({reason})"));
    }
    let overflow = if unavailable.len() > MAX_LISTED { format!("; ... and {} more series", unavailable.len() - MAX_LISTED) } else { String::new() };
    items.push(ChecklistItem {
        assumption: String::from("Series coverage and point count"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(format!("{} of {} selected series unavailable", unavailable.len(), outcomes.len())),
        explanation: format!(
            "Marked {} series unavailable (retained with empty numeric cells in auc-summary and analyzable_data): {}{overflow}.",
            unavailable.len(),
            parts.join("; ")
        ),
        remediation: None,
    });
}

fn push_bridged_rows_checklist_item(items: &mut Vec<ChecklistItem>, outcomes: &[SeriesAucOutcome]) {
    let bridged: Vec<(&str, usize)> = outcomes
        .iter()
        .filter_map(|entry| {
            let count = entry.outcome.as_ref().ok()?.bridged_interior_rows;
            (count > 0).then_some((entry.title.as_str(), count))
        })
        .collect();
    if bridged.is_empty() {
        return;
    }

    const MAX_LISTED: usize = 12;
    let mut parts = Vec::with_capacity(bridged.len().min(MAX_LISTED));
    for &(title, count) in bridged.iter().take(MAX_LISTED) {
        let noun = if count == 1 { "row" } else { "rows" };
        parts.push(format!("{title}: {count} bridged {noun}"));
    }
    let overflow = if bridged.len() > MAX_LISTED { format!("; ... and {} more series", bridged.len() - MAX_LISTED) } else { String::new() };
    let detail = format!("{}{overflow}", parts.join("; "));
    items.push(ChecklistItem {
        assumption: String::from("Interior missing or excluded points"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(detail.clone()),
        explanation: format!(
            "Linearly bridged interior missing or excluded rows between consecutive valid active observations under the trapezoidal rule (Yeh & Kwan 1978): {detail}."
        ),
        remediation: None,
    });
}

fn format_compact_f64(value: f64) -> String {
    let v = normalize_zero(value);
    if !v.is_finite() {
        return format!("{v}");
    }
    if v == 0.0 {
        return String::from("0");
    }
    let abs = v.abs();
    if abs < 1e-4 || abs >= 1e9 {
        return format!("{v:.4e}");
    }
    let s = format!("{v:.6}");
    let trimmed = curvebook_math::trim_decimal_trailing_zeros(&s);
    if trimmed.is_empty() || trimmed == "-0" { String::from("0") } else { trimmed.to_owned() }
}

/// Maximum odd window width accepted by generalized Savitzky–Golay smoothing and differentiation.
pub const MAX_SAVITZKY_GOLAY_WINDOW: usize = 501;

/// Maximum polynomial degree accepted by generalized Savitzky–Golay smoothing/differentiation.
const MAX_SAVITZKY_GOLAY_ORDER: usize = 12;

/// Number of output points processed between cooperative cancellation polls in fast loops.
const CANCEL_POLL_STRIDE: usize = 64;

#[inline]
fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), TransformError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    Ok(())
}

fn validate_savitzky_golay_params(window: usize, order: usize) -> Result<(), TransformError> {
    if window < 3 || window.is_multiple_of(2) {
        return Err(TransformError::InvalidSpec { message: format!("Savitzky-Golay window must be an odd integer >= 3, got {window}") });
    }
    if window > MAX_SAVITZKY_GOLAY_WINDOW {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay window ({window}) exceeds maximum supported width ({MAX_SAVITZKY_GOLAY_WINDOW})"),
        });
    }
    if order >= window {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay polynomial order ({order}) must be strictly less than window ({window})"),
        });
    }
    if order > MAX_SAVITZKY_GOLAY_ORDER {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay polynomial order ({order}) exceeds maximum supported degree ({MAX_SAVITZKY_GOLAY_ORDER})"),
        });
    }
    Ok(())
}

fn validate_smooth_method(method: SmoothMethod) -> Result<(), TransformError> {
    match method {
        SmoothMethod::SavitzkyGolay5 | SmoothMethod::SavitzkyGolay7 | SmoothMethod::SavitzkyGolay9 => Ok(()),
        SmoothMethod::SavitzkyGolayGeneral { window, order } => validate_savitzky_golay_params(window, order),
        SmoothMethod::MovingAverage { window } => {
            if window == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("moving average window must be >= 1") });
            }
            Ok(())
        }
        SmoothMethod::Lowess { span, robustness_iters } => {
            if !span.is_finite() || span <= 0.0 || span > 1.0 {
                return Err(TransformError::InvalidSpec { message: format!("LOWESS span must be finite and in (0, 1], got {span}") });
            }
            if robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
                return Err(TransformError::InvalidSpec {
                    message: format!("LOWESS robustness_iters must be <= {}, got {robustness_iters}", SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS),
                });
            }
            Ok(())
        }
    }
}

/// Smooth an `(x, y)` series using Savitzky-Golay, moving average, or LOWESS.
pub fn smooth_xy(points: &[(f64, f64)], method: SmoothMethod) -> Result<Vec<(f64, f64)>, TransformError> {
    smooth_xy_cancellable(points, method, None)
}

/// Smooth an `(x, y)` series using Savitzky-Golay, moving average, or LOWESS with cooperative
/// cancellation via `cancelled`.
pub fn smooth_xy_cancellable(points: &[(f64, f64)], method: SmoothMethod, cancelled: Option<&AtomicBool>) -> Result<Vec<(f64, f64)>, TransformError> {
    validate_smooth_method(method)?;
    check_cancelled(cancelled)?;
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let sorted = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let xs: Vec<f64> = sorted.iter().map(|p| p.x).collect();
    let ys: Vec<f64> = sorted.iter().map(|p| p.y).collect();

    let smoothed_y = match method {
        SmoothMethod::SavitzkyGolay5 => savitzky_golay(&xs, &ys, 5, cancelled)?,
        SmoothMethod::SavitzkyGolay7 => savitzky_golay(&xs, &ys, 7, cancelled)?,
        SmoothMethod::SavitzkyGolay9 => savitzky_golay(&xs, &ys, 9, cancelled)?,
        SmoothMethod::SavitzkyGolayGeneral { window, order } => savitzky_golay_general(&xs, &ys, window, order, cancelled)?,
        SmoothMethod::MovingAverage { window } => moving_average(&ys, window, cancelled)?,
        SmoothMethod::Lowess { span, robustness_iters } => lowess(&xs, &ys, span, robustness_iters, cancelled)?,
    };

    if smoothed_y.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("curve smoothing produced non-finite value") });
    }
    Ok(xs.into_iter().zip(smoothed_y).collect())
}

/// Compute a Savitzky–Golay local polynomial smoother (`deriv == 0`) or `deriv`-th derivative
/// (`deriv <= order`) of an `(x, y)` curve with Gorry (1990) boundary polynomial handling.
pub fn savitzky_golay_derivative(points: &[(f64, f64)], window: usize, order: usize, deriv: usize) -> Result<Vec<(f64, f64)>, TransformError> {
    savitzky_golay_derivative_cancellable(points, window, order, deriv, None)
}

/// Compute a Savitzky–Golay local polynomial smoother (`deriv == 0`) or `deriv`-th derivative
/// (`deriv <= order`) of an `(x, y)` curve with Gorry (1990) boundary polynomial handling and
/// cooperative cancellation via `cancelled`.
pub fn savitzky_golay_derivative_cancellable(
    points: &[(f64, f64)],
    window: usize,
    order: usize,
    deriv: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<(f64, f64)>, TransformError> {
    validate_savitzky_golay_params(window, order)?;
    if deriv > order {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay derivative order ({deriv}) cannot exceed polynomial order ({order})"),
        });
    }
    check_cancelled(cancelled)?;
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let sorted = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let xs: Vec<f64> = sorted.iter().map(|p| p.x).collect();
    let ys: Vec<f64> = sorted.iter().map(|p| p.y).collect();
    let vals = savitzky_golay_local_poly(&xs, &ys, window, order, deriv, cancelled)?;
    if vals.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative produced non-finite value") });
    }
    Ok(xs.into_iter().zip(vals).collect())
}

fn is_uniform_grid(xs: &[f64]) -> bool {
    let &[x0, x1, _, ..] = xs else {
        return true;
    };
    let h0 = x1 - x0;
    if !h0.is_finite() || h0 <= 0.0 {
        return false;
    }
    xs.windows(2).all(|w| {
        let &[a, b] = w else { return false };
        let h = b - a;
        h.is_finite() && (h - h0).abs() <= 1e-7 * h0.abs()
    })
}

fn uniform_grid_step(xs: &[f64]) -> Option<f64> {
    let n = xs.len();
    if n < 3 {
        return None;
    }
    let (&x0, &x_last) = (xs.first()?, xs.last()?);
    let span = x_last - x0;
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let h0 = span / ((n - 1) as f64);
    if !h0.is_finite() || h0 <= 0.0 {
        return None;
    }
    let step_tol = 1e-10 * h0;
    let pos_tol = 1e-9 * h0;
    for (idx, w) in xs.windows(2).enumerate() {
        let &[prev, cur] = w else { return None };
        let i = idx + 1;
        let h = cur - prev;
        if !h.is_finite() || (h - h0).abs() > step_tol {
            return None;
        }
        #[allow(clippy::cast_precision_loss)]
        let expected_x = x0 + (i as f64) * h0;
        if (cur - expected_x).abs() > pos_tol {
            return None;
        }
    }
    Some(h0)
}

/// Polynomial order (`d = 3`, quadratic/cubic family) for Savitzky–Golay smoothing.
///
/// At the midpoint (`t = 0`) of a symmetric uniform stencil of width `2m + 1` (`5`, `7`, `9`),
/// odd monomials (`t`, `t^3`) are orthogonal to even monomials (`1`, `t^2`) because
/// `sum_{k=-m}^{m} k^{2p+1} = 0`, so quadratic (`d = 2`) and cubic (`d = 3`) least-squares fits
/// share identical central convolution weights (Savitzky & Golay, *Anal. Chem.*, 1964, 36(8),
/// 1627–1639, Table I). Evaluating local degree-3 (`SAVITZKY_GOLAY_DEGREE`) least-squares
/// polynomials at boundary offsets, short series (`n < width`), and non-uniform abscissas
/// matches the interior filter's exact cubic reproduction order across the entire domain
/// (Gorry, *Anal. Chem.*, 1990, 62(6), 570–573).
const SAVITZKY_GOLAY_DEGREE: usize = 3;

fn savitzky_golay(xs: &[f64], ys: &[f64], width: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    check_cancelled(cancelled)?;
    let n = ys.len();
    if n < width {
        let deg = n.saturating_sub(1).min(SAVITZKY_GOLAY_DEGREE);
        let mut scratch = WindowPolyScratch::with_capacity(n, deg + 1);
        let fit = fit_window_poly(xs, ys, 0..n, deg, &mut scratch);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&fit, xs, ys, 0..n, i, 0)?);
        }
        return Ok(out);
    }

    let half = width / 2;
    let uniform = is_uniform_grid(xs);
    let weights: &[f64] = match width {
        5 => &[-3.0 / 35.0, 12.0 / 35.0, 17.0 / 35.0, 12.0 / 35.0, -3.0 / 35.0],
        7 => &[-2.0 / 21.0, 3.0 / 21.0, 6.0 / 21.0, 7.0 / 21.0, 6.0 / 21.0, 3.0 / 21.0, -2.0 / 21.0],
        9 => &[-21.0 / 231.0, 14.0 / 231.0, 39.0 / 231.0, 54.0 / 231.0, 59.0 / 231.0, 54.0 / 231.0, 39.0 / 231.0, 14.0 / 231.0, -21.0 / 231.0],
        _ => return Err(TransformError::InvalidSpec { message: format!("unsupported Savitzky-Golay width {width}") }),
    };

    let mut scratch = WindowPolyScratch::with_capacity(width, SAVITZKY_GOLAY_DEGREE + 1);
    let left_fit = fit_window_poly(xs, ys, 0..width, SAVITZKY_GOLAY_DEGREE, &mut scratch);
    let right_range = (n - width)..n;
    let right_fit = fit_window_poly(xs, ys, right_range.clone(), SAVITZKY_GOLAY_DEGREE, &mut scratch);

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        if i < half {
            out.push(eval_window_fit(&left_fit, xs, ys, 0..width, i, 0)?);
        } else if i + half >= n {
            out.push(eval_window_fit(&right_fit, xs, ys, right_range.clone(), i, 0)?);
        } else if uniform {
            let fallback = ys.get(i).copied().unwrap_or(0.0);
            let val = ys.get(i - half..=i + half).and_then(|win| weighted_dot_rescaled(weights, win)).unwrap_or(fallback);
            out.push(val);
        } else {
            let start = i - half;
            let end = start + width;
            out.push(fit_and_eval_window_poly(xs, ys, start..end, SAVITZKY_GOLAY_DEGREE, i, 0, &mut scratch)?);
        }
    }
    Ok(out)
}

fn savitzky_golay_general(xs: &[f64], ys: &[f64], window: usize, order: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    validate_savitzky_golay_params(window, order)?;
    if order == SAVITZKY_GOLAY_DEGREE && matches!(window, 5 | 7 | 9) {
        return savitzky_golay(xs, ys, window, cancelled);
    }
    savitzky_golay_local_poly(xs, ys, window, order, 0, cancelled)
}

fn duplicate_x_deriv_error() -> TransformError {
    TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative requires distinct x coordinates within the smoothing window") }
}

fn savitzky_golay_local_poly(
    xs: &[f64],
    ys: &[f64],
    window: usize,
    order: usize,
    deriv: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<f64>, TransformError> {
    check_cancelled(cancelled)?;
    let n = ys.len();
    if n < window {
        let deg = n.saturating_sub(1).min(order);
        let mut scratch = WindowPolyScratch::with_capacity(n, deg + 1);
        let fit = fit_window_poly(xs, ys, 0..n, deg, &mut scratch);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&fit, xs, ys, 0..n, i, deriv)?);
        }
        return Ok(out);
    }

    if let Some(h0) = uniform_grid_step(xs)
        && let Some(fast) = savitzky_golay_uniform_local_poly(xs, ys, window, order, deriv, h0, cancelled)?
    {
        return Ok(fast);
    }

    let half = window / 2;
    let mut scratch = WindowPolyScratch::with_capacity(window, order + 1);
    let left_fit = fit_window_poly(xs, ys, 0..window, order, &mut scratch);
    let right_range = (n - window)..n;
    let right_fit = fit_window_poly(xs, ys, right_range.clone(), order, &mut scratch);

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i < half {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&left_fit, xs, ys, 0..window, i, deriv)?);
        } else if i + half >= n {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&right_fit, xs, ys, right_range.clone(), i, deriv)?);
        } else {
            check_cancelled(cancelled)?;
            let start = i - half;
            let end = start + window;
            out.push(fit_and_eval_window_poly(xs, ys, start..end, order, i, deriv, &mut scratch)?);
        }
    }
    Ok(out)
}

/// Uniform-grid Savitzky–Golay local polynomial evaluation that factors the normalized
/// `window x (order + 1)` Vandermonde matrix once via column-pivoted QR, extracts the interior
/// convolution weights in `O(window * order)`, and reuses the same QR for both boundary windows.
fn savitzky_golay_uniform_local_poly(
    _xs: &[f64],
    ys: &[f64],
    window: usize,
    order: usize,
    deriv: usize,
    h0: f64,
    cancelled: Option<&AtomicBool>,
) -> Result<Option<Vec<f64>>, TransformError> {
    let n = ys.len();
    let half = window / 2;
    let p = order + 1;
    if deriv >= p {
        return Ok(Some(vec![0.0; n]));
    }
    #[allow(clippy::cast_precision_loss)]
    let half_f = half as f64;
    let scale = half_f * h0;
    if !scale.is_finite() || scale <= 0.0 {
        return Ok(None);
    }

    let mut ts = Vec::with_capacity(window);
    let mut v_data = Vec::with_capacity(window * p);
    for j in 0..window {
        #[allow(clippy::cast_precision_loss)]
        let t = (j as f64 - half_f) / half_f;
        ts.push(t);
        let mut pow = 1.0_f64;
        for _ in 0..p {
            v_data.push(pow);
            pow *= t;
        }
    }
    let Ok(v_mat) = DenseMatrix::from_row_major(window, p, v_data) else {
        return Ok(None);
    };
    let Ok(pqr) = qr_col_pivoted(&v_mat) else {
        return Ok(None);
    };
    if pqr.rank() < p {
        return Ok(None);
    }

    let Some(piv_idx) = pqr.permutation().iter().position(|&col| col == deriv) else {
        return Ok(None);
    };
    let (Ok(r_mat), Ok(q_thin)) = (pqr.r(), pqr.thin_q()) else {
        return Ok(None);
    };

    // Solve lower-triangular `R^T z = e_{piv_idx}` so `w_raw = Q_1 z` extracts `c_deriv = w_raw^T y`.
    let mut z = vec![0.0_f64; p];
    let Some(diag0) = r_mat.get(piv_idx, piv_idx) else {
        return Ok(None);
    };
    if !diag0.is_finite() || diag0 == 0.0 {
        return Ok(None);
    }
    let Some(z_piv) = z.get_mut(piv_idx) else {
        return Ok(None);
    };
    *z_piv = 1.0 / diag0;
    for r in (piv_idx + 1)..p {
        let mut acc = sum::NeumaierSum::new();
        for (k, &zk) in z.iter().enumerate().take(r).skip(piv_idx) {
            let Some(r_kr) = r_mat.get(k, r) else {
                return Ok(None);
            };
            acc.add(-r_kr * zk);
        }
        let Some(diag) = r_mat.get(r, r) else {
            return Ok(None);
        };
        if !diag.is_finite() || diag == 0.0 {
            return Ok(None);
        }
        let zr = acc.total() / diag;
        if !zr.is_finite() {
            return Ok(None);
        }
        if let Some(slot) = z.get_mut(r) {
            *slot = zr;
        }
    }

    let mut w_raw = Vec::with_capacity(window);
    for j in 0..window {
        let mut acc = sum::NeumaierSum::new();
        for (r, &zr) in z.iter().enumerate().skip(piv_idx) {
            let Some(q_jr) = q_thin.get(j, r) else {
                return Ok(None);
            };
            acc.add(q_jr * zr);
        }
        let wj = acc.total();
        if !wj.is_finite() {
            return Ok(None);
        }
        w_raw.push(wj);
    }

    let mut scratch = Vec::with_capacity(window);
    let Some(ys_left) = ys.get(0..window) else {
        return Ok(None);
    };
    let Some((c_left, y_scale_left)) = solve_qr_rescaled(&pqr, ys_left, &mut scratch) else {
        return Ok(None);
    };
    let Some(ys_right) = ys.get(n - window..n) else {
        return Ok(None);
    };
    let Some((c_right, y_scale_right)) = solve_qr_rescaled(&pqr, ys_right, &mut scratch) else {
        return Ok(None);
    };

    let fact = factorial_f64(deriv);
    let mut out = Vec::with_capacity(n);
    for (i, &ti) in ts.iter().enumerate().take(half) {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let Some(v) = eval_poly_deriv(&c_left, ti, deriv, scale, y_scale_left) else {
            return Ok(None);
        };
        out.push(v);
    }
    for i in half..(n - half) {
        if (i - half).is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let Some(dot) = ys.get(i - half..=i + half).and_then(|win| weighted_dot_rescaled(&w_raw, win)) else {
            return Ok(None);
        };
        let v = scale_by_inv_power(dot, scale, deriv) * fact;
        let val = if v.is_finite() {
            v
        } else {
            let alt = scale_by_inv_power(dot * fact, scale, deriv);
            if alt.is_finite() { alt } else { return Ok(None) }
        };
        out.push(val);
    }
    for i in (n - half)..n {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let local_idx = i - (n - window);
        let Some(&t_local) = ts.get(local_idx) else {
            return Ok(None);
        };
        let Some(v) = eval_poly_deriv(&c_right, t_local, deriv, scale, y_scale_right) else {
            return Ok(None);
        };
        out.push(v);
    }
    Ok(Some(out))
}

struct WindowPolyScratch {
    v_data: Vec<f64>,
    qr: PivotedQrWorkspace,
    b_buf: Vec<f64>,
    coeffs: Vec<f64>,
}

impl WindowPolyScratch {
    fn with_capacity(max_window: usize, max_cols: usize) -> Self {
        Self {
            v_data: Vec::with_capacity(max_window.saturating_mul(max_cols)),
            qr: PivotedQrWorkspace::with_capacity(max_window, max_cols),
            b_buf: Vec::with_capacity(max_window),
            coeffs: Vec::with_capacity(max_cols),
        }
    }
}

enum WindowFit {
    ConstantX,
    Poly { coeffs: Vec<f64>, x_mid: f64, half_span: f64, y_scale: f64 },
    Failed,
}

enum WindowFitRef {
    ConstantX,
    Poly { x_mid: f64, half_span: f64, y_scale: f64 },
    Failed,
}

fn fit_window_poly_into_scratch(
    xs: &[f64],
    ys: &[f64],
    range: std::ops::Range<usize>,
    degree: usize,
    scratch: &mut WindowPolyScratch,
) -> WindowFitRef {
    let m = range.len();
    let (Some(xs_win), Some(ys_win)) = (xs.get(range.clone()), ys.get(range)) else {
        return WindowFitRef::Failed;
    };
    let (Some(&x_lo), Some(&x_hi)) = (xs_win.first(), xs_win.last()) else {
        return WindowFitRef::Failed;
    };
    let x_mid = 0.5 * x_lo + 0.5 * x_hi;
    let half_span = 0.5 * x_hi - 0.5 * x_lo;
    if !x_mid.is_finite() || !half_span.is_finite() {
        return WindowFitRef::Failed;
    }
    if half_span == 0.0 {
        return WindowFitRef::ConstantX;
    }
    let p = degree.min(m - 1) + 1;
    scratch.v_data.clear();
    for &x_val in xs_win {
        let diff = x_val - x_mid;
        let dt = if diff.is_finite() { diff / half_span } else { (0.5 * x_val - 0.5 * x_mid) / (0.5 * half_span) };
        if !dt.is_finite() {
            return WindowFitRef::Failed;
        }
        let mut pow = 1.0_f64;
        for _ in 0..p {
            scratch.v_data.push(pow);
            pow *= dt;
        }
    }
    if qr_col_pivoted_into(m, p, &scratch.v_data, &mut scratch.qr).is_err() || scratch.qr.rank() == 0 {
        return WindowFitRef::Failed;
    }
    let Some(y_scale) = solve_qr_rescaled_into(&mut scratch.qr, ys_win, &mut scratch.b_buf, &mut scratch.coeffs) else {
        return WindowFitRef::Failed;
    };
    WindowFitRef::Poly { x_mid, half_span, y_scale }
}

fn fit_window_poly(xs: &[f64], ys: &[f64], range: std::ops::Range<usize>, degree: usize, scratch: &mut WindowPolyScratch) -> WindowFit {
    match fit_window_poly_into_scratch(xs, ys, range, degree, scratch) {
        WindowFitRef::ConstantX => WindowFit::ConstantX,
        WindowFitRef::Poly { x_mid, half_span, y_scale } => WindowFit::Poly { coeffs: scratch.coeffs.clone(), x_mid, half_span, y_scale },
        WindowFitRef::Failed => WindowFit::Failed,
    }
}

fn fit_and_eval_window_poly(
    xs: &[f64],
    ys: &[f64],
    range: std::ops::Range<usize>,
    degree: usize,
    target_idx: usize,
    deriv: usize,
    scratch: &mut WindowPolyScratch,
) -> Result<f64, TransformError> {
    match fit_window_poly_into_scratch(xs, ys, range.clone(), degree, scratch) {
        WindowFitRef::ConstantX => eval_window_fit(&WindowFit::ConstantX, xs, ys, range, target_idx, deriv),
        WindowFitRef::Poly { x_mid, half_span, y_scale } => {
            let (Some(&x_t), Some(&y_t)) = (xs.get(target_idx), ys.get(target_idx)) else {
                return Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay target index out of bounds") });
            };
            eval_poly_window_target(&scratch.coeffs, x_mid, half_span, y_scale, x_t, y_t, deriv)
        }
        WindowFitRef::Failed => eval_window_fit(&WindowFit::Failed, xs, ys, range, target_idx, deriv),
    }
}

fn eval_poly_window_target(
    coeffs: &[f64],
    x_mid: f64,
    half_span: f64,
    y_scale: f64,
    x_target: f64,
    y_target: f64,
    deriv: usize,
) -> Result<f64, TransformError> {
    let diff = x_target - x_mid;
    let u = if diff.is_finite() { diff / half_span } else { (0.5 * x_target - 0.5 * x_mid) / (0.5 * half_span) };
    if let Some(val) = u.is_finite().then(|| eval_poly_deriv(coeffs, u, deriv, half_span, y_scale)).flatten() {
        Ok(val)
    } else if deriv == 0 {
        Ok(y_target)
    } else {
        Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative produced non-finite value") })
    }
}

fn eval_window_fit(
    fit: &WindowFit,
    xs: &[f64],
    ys: &[f64],
    range: std::ops::Range<usize>,
    target_idx: usize,
    deriv: usize,
) -> Result<f64, TransformError> {
    let (Some(&x_t), Some(&y_t)) = (xs.get(target_idx), ys.get(target_idx)) else {
        return Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay target index out of bounds") });
    };
    match fit {
        WindowFit::ConstantX => {
            if deriv == 0 {
                Ok(ys.get(range).and_then(rescaled_mean).unwrap_or(y_t))
            } else {
                Err(duplicate_x_deriv_error())
            }
        }
        WindowFit::Poly { coeffs, x_mid, half_span, y_scale } => eval_poly_window_target(coeffs, *x_mid, *half_span, *y_scale, x_t, y_t, deriv),
        WindowFit::Failed => {
            if deriv == 0 {
                Ok(y_t)
            } else {
                Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative fit failed on degenerate x coordinates") })
            }
        }
    }
}

fn factorial_f64(n: usize) -> f64 {
    let mut fact = 1.0_f64;
    for k in 2..=n {
        #[allow(clippy::cast_precision_loss)]
        {
            fact *= k as f64;
        }
    }
    fact
}

fn scale_by_inv_power(mut val: f64, scale: f64, deriv: usize) -> f64 {
    if deriv == 0 {
        return val;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let denom = scale.powi(deriv as i32);
    if denom.is_finite() && denom != 0.0 {
        let direct = val / denom;
        if direct.is_finite() {
            return direct;
        }
    }
    for _ in 0..deriv {
        val /= scale;
    }
    val
}

fn eval_poly_deriv(coeffs: &[f64], u: f64, deriv: usize, half_span: f64, y_scale: f64) -> Option<f64> {
    if deriv >= coeffs.len() {
        return Some(0.0);
    }
    let mut acc = 0.0_f64;
    for (r, &coeff) in coeffs.iter().enumerate().skip(deriv).rev() {
        let mut falling = 1.0_f64;
        for k in 0..deriv {
            #[allow(clippy::cast_precision_loss)]
            {
                falling *= (r - k) as f64;
            }
        }
        acc = acc * u + coeff * falling;
    }
    let scaled = scale_by_inv_power(acc, half_span, deriv);
    let val = scaled * y_scale;
    if val.is_finite() {
        Some(val)
    } else {
        let alt = scale_by_inv_power(acc * y_scale, half_span, deriv);
        alt.is_finite().then_some(alt)
    }
}

fn solve_qr_rescaled_into(pqr: &mut PivotedQrWorkspace, ys: &[f64], scratch: &mut Vec<f64>, coeffs: &mut Vec<f64>) -> Option<f64> {
    let max_abs = ys.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !max_abs.is_finite() {
        return None;
    }
    let y_scale = if max_abs > 1e150 || (max_abs > 0.0 && max_abs < 1e-150) { max_abs } else { 1.0 };
    if y_scale == 1.0 {
        pqr.solve_basic_into(ys, coeffs).ok()?;
    } else {
        scratch.clear();
        scratch.extend(ys.iter().map(|&v| v / y_scale));
        pqr.solve_basic_into(scratch, coeffs).ok()?;
    }
    coeffs.iter().all(|c| c.is_finite()).then_some(y_scale)
}

fn solve_qr_rescaled(pqr: &PivotedQr, ys: &[f64], scratch: &mut Vec<f64>) -> Option<(Vec<f64>, f64)> {
    let max_abs = ys.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !max_abs.is_finite() {
        return None;
    }
    let y_scale = if max_abs > 1e150 || (max_abs > 0.0 && max_abs < 1e-150) { max_abs } else { 1.0 };
    let coeffs = if y_scale == 1.0 {
        pqr.solve_basic(ys).ok()?
    } else {
        scratch.clear();
        scratch.extend(ys.iter().map(|&v| v / y_scale));
        pqr.solve_basic(scratch).ok()?
    };
    coeffs.iter().all(|c| c.is_finite()).then_some((coeffs, y_scale))
}

fn rescaled_mean(ys: &[f64]) -> Option<f64> {
    if let Ok(m) = sum::mean(ys)
        && m.is_finite()
    {
        return Some(m);
    }
    let scale = ys.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let mut acc = sum::NeumaierSum::new();
    for &v in ys {
        acc.add(v / scale);
    }
    #[allow(clippy::cast_precision_loss)]
    let val = (acc.total() / (ys.len() as f64)) * scale;
    val.is_finite().then_some(val)
}

fn weighted_dot_rescaled(weights: &[f64], window: &[f64]) -> Option<f64> {
    let mut acc = sum::NeumaierSum::new();
    for (&w, &yv) in weights.iter().zip(window.iter()) {
        acc.add(w * yv);
    }
    let val = acc.total();
    if val.is_finite() {
        return Some(val);
    }
    let scale = window.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let mut scaled = sum::NeumaierSum::new();
    for (&w, &yv) in weights.iter().zip(window.iter()) {
        scaled.add(w * (yv / scale));
    }
    let res = scaled.total() * scale;
    res.is_finite().then_some(res)
}

/// Two-stack sliding-window aggregation (SWAG) queue over [`sum::NeumaierSum`].
///
/// Computes exact compensated window sums in amortized `O(1)` per slide (strictly `O(n)` total)
/// without subtraction cancellation drift from outlier-spiked series.
struct NeumaierSwag {
    front: Vec<sum::NeumaierSum>,
    back_vals: Vec<f64>,
    back_agg: sum::NeumaierSum,
}

impl NeumaierSwag {
    fn with_capacity(cap: usize) -> Self {
        Self { front: Vec::with_capacity(cap), back_vals: Vec::with_capacity(cap), back_agg: sum::NeumaierSum::new() }
    }

    fn push(&mut self, value: f64) {
        self.back_vals.push(value);
        self.back_agg.add(value);
    }

    fn pop(&mut self, cancelled: Option<&AtomicBool>) -> Result<(), TransformError> {
        if self.front.is_empty() {
            let mut acc = sum::NeumaierSum::new();
            let mut steps = 0_usize;
            while let Some(v) = self.back_vals.pop() {
                if steps.is_multiple_of(CANCEL_POLL_STRIDE) {
                    check_cancelled(cancelled)?;
                }
                steps += 1;
                acc.add(v);
                self.front.push(acc);
            }
            self.back_agg = sum::NeumaierSum::new();
        }
        self.front.pop();
        Ok(())
    }

    fn total(&self) -> f64 {
        let mut combined = self.front.last().copied().unwrap_or_else(sum::NeumaierSum::new);
        combined.merge(self.back_agg);
        combined.total()
    }
}

fn moving_average(ys: &[f64], window: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    if window == 0 {
        return Err(TransformError::InvalidSpec { message: String::from("moving average window must be >= 1") });
    }
    let n = ys.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    let mut max_abs = 0.0_f64;
    for (i, &v) in ys.iter().enumerate() {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        if !v.is_finite() {
            return Err(curvebook_math::MathError::DomainError { name: "moving_average", value: v }.into());
        }
        max_abs = max_abs.max(v.abs());
    }
    // Only upscale globally when the entire series is subnormal/tiny (`|v| < 1e-150`);
    // global downscaling for large spikes (`max_abs > 1e150`) would flush unrelated small
    // windows to zero or subnormals. Overflowing windows fall back to `sum::mean` below.
    let scale = if max_abs > 0.0 && max_abs < 1e-150 { max_abs } else { 1.0 };
    let half_left = (window - 1) / 2;
    let half_right = window / 2;
    let mut swag = NeumaierSwag::with_capacity(window.min(n));
    let mut cur_start = 0_usize;
    let mut cur_end = 0_usize;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let target_start = i.saturating_sub(half_left);
        let target_end = i.saturating_add(half_right).saturating_add(1).min(n);
        while cur_end < target_end {
            if cur_end.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            if let Some(&y_val) = ys.get(cur_end) {
                let v = if scale == 1.0 { y_val } else { y_val / scale };
                swag.push(v);
            }
            cur_end += 1;
        }
        while cur_start < target_start {
            swag.pop(cancelled)?;
            cur_start += 1;
        }
        let count = (target_end - target_start) as f64;
        let total = swag.total();
        let avg = if total.is_finite() { (total / count) * scale } else { sum::mean(ys.get(target_start..target_end).unwrap_or_default())? };
        out.push(avg);
    }
    Ok(out)
}

/// LOWESS of Cleveland (1979): tricube-weighted local linear fits over the nearest
/// `round(span * n)` points, with bisquare robustness weights from residuals scaled by `6 * MAD`.
fn lowess(xs: &[f64], ys: &[f64], span: f64, robustness_iters: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    if !span.is_finite() || span <= 0.0 || span > 1.0 {
        return Err(TransformError::InvalidSpec { message: format!("LOWESS span must be in (0, 1], got {span}") });
    }
    if robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
        return Err(TransformError::InvalidSpec {
            message: format!("LOWESS robustness_iters must be <= {}, got {robustness_iters}", SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS),
        });
    }
    check_cancelled(cancelled)?;
    let n = xs.len();
    if n <= 2 {
        return Ok(ys.to_vec());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let q = ((span * (n as f64)).round() as usize).clamp_or_lo(2, n);
    let (fitted, _) = fit_lowess_sorted_values(xs, ys, q, robustness_iters, cancelled)?;
    check_cancelled(cancelled)?;
    Ok(fitted)
}

/// Compute numerical first (`dy/dx`) or second (`d2y/dx2`) derivative of an `(x, y)` curve.
///
/// Uses exact shifted-step 3-point Newton/Lagrange quadratic divided differences on both uniform
/// and non-uniform grids, eliminating coordinate-offset cancellation and `h^2` underflow/overflow.
pub fn differentiate_xy(points: &[(f64, f64)], order: DerivativeOrder) -> Result<Vec<(f64, f64)>, TransformError> {
    let pts = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let n = pts.len();
    if n < 2 {
        return Err(TransformError::InvalidInput { message: String::from("differentiation requires at least 2 points") });
    }
    if let &[p0, p1] = pts.as_slice() {
        let dx = p1.x - p0.x;
        if dx == 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("duplicate x coordinates in differentiation") });
        }
        let slope = match order {
            DerivativeOrder::First => (p1.y - p0.y) / dx,
            DerivativeOrder::Second => 0.0,
        };
        if !slope.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("derivative overflowed to non-finite value") });
        }
        return Ok(vec![(p0.x, slope), (p1.x, slope)]);
    }

    let mut out = Vec::with_capacity(n);
    for (i, pt_i) in pts.iter().enumerate() {
        let (i0, i1, i2) = if i == 0 {
            (0, 1, 2)
        } else if i + 1 == n {
            (n - 3, n - 2, n - 1)
        } else {
            (i - 1, i, i + 1)
        };
        let (Some(&p0), Some(&p1), Some(&p2)) = (pts.get(i0), pts.get(i1), pts.get(i2)) else {
            return Err(TransformError::InvalidInput { message: String::from("differentiation requires at least 3 points") });
        };
        let (x0, y0) = (p0.x, p0.y);
        let (x1, y1) = (p1.x, p1.y);
        let (x2, y2) = (p2.x, p2.y);
        let h1 = x1 - x0;
        let h2 = x2 - x1;
        if h1 <= 0.0 || h2 <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("duplicate x coordinates in differentiation") });
        }
        let s1 = (y1 - y0) / h1;
        let s2 = (y2 - y1) / h2;
        let h_max = h1.max(h2);
        let u1 = h1 / h_max;
        let u2 = h2 / h_max;
        let u_sum = u1 + u2;
        let r1 = u1 / u_sum;
        let r2 = u2 / u_sum;
        let val = match order {
            DerivativeOrder::First => {
                if i == 0 {
                    s1 - r1 * (s2 - s1)
                } else if i + 1 == n {
                    s2 + r2 * (s2 - s1)
                } else {
                    r2 * s1 + r1 * s2
                }
            }
            DerivativeOrder::Second => {
                let h_sum = h1 + h2;
                if h_sum.is_finite() { 2.0 * ((s2 - s1) / h_sum) } else { (s2 - s1) / (0.5 * h1 + 0.5 * h2) }
            }
        };
        if !val.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("derivative overflowed to non-finite value") });
        }
        out.push((pt_i.x, val));
    }
    Ok(out)
}

/// Compute the cumulative trapezoidal integral curve relative to `baseline`, starting at `(x_0, 0.0)`.
pub fn integrate_xy(points: &[(f64, f64)], baseline: f64) -> Result<Vec<(f64, f64)>, TransformError> {
    if !baseline.is_finite() {
        return Err(TransformError::InvalidSpec { message: String::from("integration baseline must be finite") });
    }
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let sorted = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let pts = collapse_tied_auc_points(&sorted)?;
    let Some(first_pt) = pts.first() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(pts.len());
    let mut acc = sum::NeumaierSum::new();
    out.push((first_pt.x, 0.0));
    for pair in pts.windows(2) {
        let &[p0, p1] = pair else { continue };
        let dx = p1.x - p0.x;
        let y0 = p0.y - baseline;
        let y1 = p1.y - baseline;
        let avg_y = 0.5 * y0 + 0.5 * y1;
        let seg = dx * avg_y;
        if !dx.is_finite() || !avg_y.is_finite() || !seg.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("cumulative integral overflowed to non-finite value") });
        }
        acc.add(seg);
        let total = acc.total();
        if !total.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("cumulative integral overflowed to non-finite value") });
        }
        out.push((p1.x, total));
    }
    Ok(out)
}

/// Execute a first-class [`CurveCalculusSpec`] analysis against an `XY` [`DataSheet`] and return a
/// populated [`ResultSheet`] with summary diagnostics, transformed coordinates, hookable scalars,
/// and `analyzable_data`.
pub fn execute_curve_calculus(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &CurveCalculusSpec,
    ctx: &TransformContext<'_>,
) -> Result<ResultSheet, TransformError> {
    execute_curve_calculus_cancellable(source, analysis, spec, ctx, None)
}

/// Execute a first-class [`CurveCalculusSpec`] analysis against an `XY` [`DataSheet`] with
/// cooperative cancellation via `cancelled`.
pub fn execute_curve_calculus_cancellable(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &CurveCalculusSpec,
    ctx: &TransformContext<'_>,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, TransformError> {
    check_cancelled(cancelled)?;
    let TableArchetype::Xy(xy) = &source.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "Curve Calculus", kind: source.kind() });
    };
    let chosen_slice = if !ctx.selected_data_sets.is_empty() { &ctx.selected_data_sets } else { &analysis.selected_data_sets };
    let active_cols = resolve_auc_columns(xy.data_sets.len(), chosen_slice)?;
    if active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets for Curve Calculus") });
    }

    let op = match spec.operation {
        CurveCalculusOp::FirstDerivative => CurveSheetOp::Differentiate(DerivativeOrder::First),
        CurveCalculusOp::SecondDerivative => CurveSheetOp::Differentiate(DerivativeOrder::Second),
        CurveCalculusOp::CumulativeIntegral { baseline } => CurveSheetOp::Integrate { baseline },
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => CurveSheetOp::Smooth(SmoothMethod::SavitzkyGolayGeneral { window, order }),
        CurveCalculusOp::SmoothMovingAverage { window } => CurveSheetOp::Smooth(SmoothMethod::MovingAverage { window }),
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => CurveSheetOp::Smooth(SmoothMethod::Lowess { span, robustness_iters }),
    };

    let data_id = ctx.output_id.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.id.as_str(), "-curve", MAX_SHEET_ID_BYTES));
    let data_title =
        ctx.output_title.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.effective_title(), " (Curve Calculus)", MAX_TITLE_BYTES));
    let (derived_sheet, series_curves) = apply_curve_calculus_selected(xy, &active_cols, op, &data_id, &data_title, cancelled)?;

    let op_label = curve_calculus_op_label(spec.operation);
    let summary_tab = build_curve_calculus_summary_tab(xy, &active_cols, &series_curves, &op_label);
    let values_tab = build_curve_calculus_values_tab(&derived_sheet, &op_label);

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;
    sheet.tabs.push(summary_tab);
    sheet.tabs.push(values_tab);
    for (&ds_idx, curve) in active_cols.iter().zip(series_curves.iter()) {
        #[allow(clippy::cast_precision_loss)]
        sheet.scalars.push(ResultScalarEntry {
            key: String::from("PointCount"),
            data_set_index: Some(ds_idx),
            value: curve.len() as f64,
            units: None,
        });
        if let Some(min_y) = curve.iter().map(|&(_, _, y)| y).reduce(f64::min) {
            sheet.scalars.push(ResultScalarEntry { key: String::from("MinY"), data_set_index: Some(ds_idx), value: min_y, units: None });
        }
        if let Some(max_y) = curve.iter().map(|&(_, _, y)| y).reduce(f64::max) {
            sheet.scalars.push(ResultScalarEntry { key: String::from("MaxY"), data_set_index: Some(ds_idx), value: max_y, units: None });
        }
        if let Some(&(_, _, end_y)) = curve.last() {
            sheet.scalars.push(ResultScalarEntry { key: String::from("EndY"), data_set_index: Some(ds_idx), value: end_y, units: None });
        }
    }
    sheet.analyzable_data = Some(derived_sheet);
    Ok(sheet)
}

fn curve_calculus_op_label(op: CurveCalculusOp) -> String {
    match op {
        CurveCalculusOp::FirstDerivative => String::from("First derivative (dY/dX)"),
        CurveCalculusOp::SecondDerivative => String::from("Second derivative (d2Y/dX2)"),
        CurveCalculusOp::CumulativeIntegral { baseline } => format!("Cumulative integral (baseline = {})", format_compact_f64(baseline)),
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => format!("Savitzky-Golay smooth (window = {window}, order = {order})"),
        CurveCalculusOp::SmoothMovingAverage { window } => format!("Moving average smooth (window = {window})"),
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => {
            format!("LOWESS smooth (span = {}, iters = {robustness_iters})", format_compact_f64(span))
        }
    }
}

fn build_curve_calculus_summary_tab(xy: &XyTable, active_cols: &[usize], series_curves: &[Vec<(usize, f64, f64)>], op_label: &str) -> ResultTab {
    let mut row_labels = Vec::with_capacity(active_cols.len());
    let mut rows = Vec::with_capacity(active_cols.len());
    for (&ds_idx, curve) in active_cols.iter().zip(series_curves.iter()) {
        let title = xy.data_sets.get(ds_idx).map_or_else(String::new, |ds| ds.title.clone());
        row_labels.push(title);
        #[allow(clippy::cast_precision_loss)]
        let n_pts = curve.len() as f64;
        let start_x = curve.first().map(|&(_, x, _)| x);
        let end_x = curve.last().map(|&(_, x, _)| x);
        let min_y = curve.iter().map(|&(_, _, y)| y).reduce(f64::min);
        let max_y = curve.iter().map(|&(_, _, y)| y).reduce(f64::max);
        let end_y = curve.last().map(|&(_, _, y)| y);
        rows.push(vec![
            ResultCell::Text(op_label.to_owned()),
            auc_num_cell(n_pts),
            start_x.map_or(ResultCell::Empty, auc_num_cell),
            end_x.map_or(ResultCell::Empty, auc_num_cell),
            min_y.map_or(ResultCell::Empty, auc_num_cell),
            max_y.map_or(ResultCell::Empty, auc_num_cell),
            end_y.map_or(ResultCell::Empty, auc_num_cell),
        ]);
    }
    ResultTab {
        id: String::from("curve-calculus-summary"),
        title: String::from("Curve calculus summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![
            String::from("Operation"),
            String::from("N Points"),
            String::from("Start X"),
            String::from("End X"),
            String::from("Min Y"),
            String::from("Max Y"),
            String::from("End Y"),
        ],
        row_labels,
        rows,
        footnotes: vec![format!("Applied {op_label} independently to {} selected XY series.", active_cols.len())],
    }
}

fn build_curve_calculus_values_tab(derived_sheet: &DataSheet, op_label: &str) -> ResultTab {
    const MAX_PREVIEW_ROWS: usize = 10_000;
    let TableArchetype::Xy(xy) = &derived_sheet.archetype else {
        return ResultTab {
            id: String::from("curve-calculus-values"),
            title: String::from("Transformed curve"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        };
    };
    let total_rows = xy.row_count();
    let shown_rows = total_rows.min(MAX_PREVIEW_ROWS);
    let mut column_headers = Vec::with_capacity(1 + xy.data_sets.len());
    column_headers.push(if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() });
    for ds in &xy.data_sets {
        column_headers.push(ds.title.clone());
    }
    let mut row_labels = Vec::with_capacity(shown_rows);
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        row_labels.push(format!("{}", r + 1));
        let mut row_cells = Vec::with_capacity(column_headers.len());
        let x_cell = xy.x_summary_at(r).ok().flatten().map_or(ResultCell::Empty, auc_num_cell);
        row_cells.push(x_cell);
        for ds in &xy.data_sets {
            let y_cell = ds.cells.get(r).and_then(|sub| sub.first()).and_then(Cell::active_number).map_or(ResultCell::Empty, auc_num_cell);
            row_cells.push(y_cell);
        }
        rows.push(row_cells);
    }
    let mut footnotes = vec![format!("Curve calculus output ({op_label}).")];
    if total_rows > MAX_PREVIEW_ROWS {
        footnotes.push(format!("Preview truncated to first {MAX_PREVIEW_ROWS} of {total_rows} rows; full curve is stored in analyzable_data."));
    }
    ResultTab {
        id: String::from("curve-calculus-values"),
        title: String::from("Transformed curve"),
        kind: ResultTabKind::DescriptiveSummary,
        column_headers,
        row_labels,
        rows,
        footnotes,
    }
}

/// Curve-calculus transform wrapper producing a derived `XyTable` [`DataSheet`].
pub fn apply_curve_calculus_to_sheet(sheet: &DataSheet, op: CurveSheetOp) -> Result<DataSheet, TransformError> {
    apply_curve_calculus_to_sheet_cancellable(sheet, op, None)
}

/// Curve-calculus transform wrapper producing a derived `XyTable` [`DataSheet`] with cooperative
/// cancellation via `cancelled`.
pub fn apply_curve_calculus_to_sheet_cancellable(
    sheet: &DataSheet,
    op: CurveSheetOp,
    cancelled: Option<&AtomicBool>,
) -> Result<DataSheet, TransformError> {
    check_cancelled(cancelled)?;
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "curve calculus", kind: sheet.kind() });
    };
    if xy.data_sets.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets") });
    }
    let all_cols: Vec<usize> = (0..xy.data_sets.len()).collect();
    let data_id = bounded_suffixed_str(sheet.id.as_str(), "-curve", MAX_SHEET_ID_BYTES);
    let data_title = bounded_suffixed_str(&sheet.title, " (Curve)", MAX_TITLE_BYTES);
    let (out, _) = apply_curve_calculus_selected(xy, &all_cols, op, &data_id, &data_title, cancelled)?;
    Ok(out)
}

type IndexedCurveSeries = Vec<(usize, f64, f64)>;

fn apply_curve_calculus_selected(
    xy: &XyTable,
    active_cols: &[usize],
    op: CurveSheetOp,
    data_id: &str,
    data_title: &str,
    cancelled: Option<&AtomicBool>,
) -> Result<(DataSheet, Vec<IndexedCurveSeries>), TransformError> {
    let mut series_curves = Vec::with_capacity(active_cols.len());
    for &ds_idx in active_cols {
        check_cancelled(cancelled)?;
        series_curves.push(transform_dataset_curve(xy, ds_idx, op, cancelled)?);
    }

    let (x_grid, row_map) = build_aligned_x_grid(&series_curves);
    let mut out_xy = XyTable::new_with_x_mode(
        XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
        SubcolumnMode::Single,
        active_cols.len(),
        x_grid.len(),
    )?;
    out_xy.x_title = xy.x_title.clone();
    for (out_row, &(_, x)) in x_grid.iter().enumerate() {
        out_xy.set_x_cell(out_row, Cell::number(x))?;
    }
    for (dst_idx, (&src_ds_idx, curve)) in active_cols.iter().zip(series_curves.iter()).enumerate() {
        if let (Some(src_ds), Some(dst_ds)) = (xy.data_sets.get(src_ds_idx), out_xy.data_sets.get_mut(dst_idx)) {
            dst_ds.title = src_ds.title.clone();
            for &(src_row, _, y) in curve {
                if let Some(&out_row) = row_map.get(&src_row)
                    && let Some(cell) = dst_ds.cells.get_mut(out_row).and_then(|sub| sub.first_mut())
                {
                    *cell = Cell::number(y);
                }
            }
        }
    }

    let out_sheet = DataSheet::new(data_id, data_title, TableArchetype::Xy(out_xy))?;
    out_sheet.validate()?;
    Ok((out_sheet, series_curves))
}

/// Curve-calculus operation applicable to an entire `XyTable`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CurveSheetOp {
    /// Smooth each series using [`SmoothMethod`].
    Smooth(SmoothMethod),
    /// Compute numerical [`DerivativeOrder::First`] (`dY/dX`) or [`DerivativeOrder::Second`] (`d^2Y/dX^2`).
    Differentiate(DerivativeOrder),
    /// Compute running cumulative trapezoidal integral `integral_{x_0}^x (Y(u) - baseline) du`.
    Integrate {
        /// Horizontal baseline subtracted from *Y* prior to cumulative integration.
        baseline: f64,
    },
}

fn transform_dataset_curve(
    xy: &XyTable,
    ds_idx: usize,
    op: CurveSheetOp,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<(usize, f64, f64)>, TransformError> {
    check_cancelled(cancelled)?;
    let entries = extract_xy_mean_entries(xy, ds_idx)?;
    let pairs: Vec<(f64, f64)> = entries.iter().map(|&(_, x, y)| (x, y)).collect();
    let transformed = match op {
        CurveSheetOp::Smooth(m) => smooth_xy_cancellable(&pairs, m, cancelled)?,
        CurveSheetOp::Differentiate(order) => differentiate_xy(&pairs, order)?,
        CurveSheetOp::Integrate { baseline } => {
            let collapsed = integrate_xy(&pairs, baseline)?;
            let mut out = Vec::with_capacity(entries.len());
            let mut k = 0_usize;
            for (row, x, _) in entries {
                let x_norm = normalize_zero(x);
                while k + 1 < collapsed.len() && collapsed.get(k).is_some_and(|&(cx, _)| cx < x_norm) {
                    k += 1;
                }
                let Some(&(tx, ty)) = collapsed.get(k) else {
                    return Err(TransformError::InvalidInput { message: String::from("curve calculus integral produced empty output") });
                };
                if tx != x_norm {
                    return Err(TransformError::InvalidInput { message: format!("curve calculus integral x mismatch: expected {x_norm}, got {tx}") });
                }
                out.push((row, tx, ty));
            }
            return Ok(out);
        }
    };
    if transformed.len() != entries.len() {
        return Err(TransformError::InvalidInput {
            message: format!("curve calculus point count mismatch: expected {}, got {}", entries.len(), transformed.len()),
        });
    }
    Ok(entries.into_iter().zip(transformed).map(|((row, _, _), (tx, ty))| (row, tx, ty)).collect())
}

fn build_aligned_x_grid(curves: &[Vec<(usize, f64, f64)>]) -> (Vec<(usize, f64)>, std::collections::HashMap<usize, usize>) {
    let mut all_rows: Vec<(usize, f64)> = curves.iter().flat_map(|c| c.iter().map(|&(row, x, _)| (row, x))).collect();
    all_rows.sort_by_key(|&(row, _)| row);
    all_rows.dedup_by_key(|&mut (row, _)| row);
    all_rows.sort_by(|&(r_a, x_a), &(r_b, x_b)| x_a.total_cmp(&x_b).then_with(|| r_a.cmp(&r_b)));
    let mut row_map = std::collections::HashMap::with_capacity(all_rows.len());
    for (out_row, &(src_row, _)) in all_rows.iter().enumerate() {
        row_map.insert(src_row, out_row);
    }
    (all_rows, row_map)
}

fn extract_xy_mean_entries(xy: &XyTable, ds_idx: usize) -> Result<Vec<(usize, f64, f64)>, TransformError> {
    let Some(ds) = xy.data_sets.get(ds_idx) else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for (row, subcells) in ds.cells.iter().enumerate() {
        let Some(x) = xy.x_summary_at(row)? else {
            continue;
        };
        if xy.y_subcolumn_mode.is_pre_summarized() {
            if let Some(m) = subcells.first().and_then(Cell::active_number) {
                entries.push((row, x, m));
            }
        } else {
            let active: Vec<f64> = subcells.iter().filter_map(Cell::active_number).collect();
            if !active.is_empty()
                && let Ok(m) = sum::mean(&active)
            {
                entries.push((row, x, m));
            }
        }
    }
    // Match `prepare_sorted_points` ordering so `transformed` aligns 1:1 with `entries`.
    entries.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::SplineLowessSpec;

    use super::{AucOptions, DerivativeOrder, SmoothMethod, compute_auc, differentiate_xy, smooth_xy};
    use crate::error::TransformError;
    use crate::test_helpers as th;

    #[test]
    fn aud_04_04_and_19_curve_lowess_no_collapse_and_caps_robustness_iters() {
        for (pts, method) in [
            (&[][..], SmoothMethod::Lowess { span: 0.5, robustness_iters: SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS + 1 }),
            (&[(0.0, 1.0), (1.0, 2.0)][..], SmoothMethod::Lowess { span: 0.5, robustness_iters: usize::MAX }),
            (&[][..], SmoothMethod::MovingAverage { window: 0 }),
        ] {
            assert!(matches!(smooth_xy(pts, method), Err(TransformError::InvalidSpec { .. })));
        }
        let mut peak_pts: Vec<(f64, f64)> = (0..21).map(|i| (i as f64, 50.0)).collect();
        (peak_pts[10].1, peak_pts[11].1) = (200.0, 200.0);
        for &(x, y) in &smooth_xy(&peak_pts, SmoothMethod::Lowess { span: 0.15, robustness_iters: 3 }).unwrap() {
            assert!(y.is_finite() && y >= 49.0, "collapsed at x={x}: {y}");
        }
    }

    #[test]
    fn aud_04_41_shifted_lagrange_derivative_scaled_auc_crossing_and_zero_area_filter() {
        let (x0, x1, x2) = (1e9_f64, 1e9 + 0.001, 1e9 + 0.002);
        let x_offset = [(x0, 0.0), (x1, (x1 - x0).powi(2)), (x2, (x2 - x0).powi(2))];
        th::assert_close(differentiate_xy(&x_offset, DerivativeOrder::First).unwrap()[1].1, 2.0 * (x1 - x0), 1e-12);
        th::assert_close(differentiate_xy(&x_offset, DerivativeOrder::Second).unwrap()[1].1, 2.0, 1e-10);

        let (xb1, xb2) = (x0 + 0.3, x0 + 0.6);
        let y_base = [(x0, 1e12), (xb1, 1e12 + (xb1 - x0).powi(2)), (xb2, 1e12 + (xb2 - x0).powi(2))];
        th::assert_close(differentiate_xy(&y_base, DerivativeOrder::Second).unwrap()[1].1, 2.0, 1e-3);

        let dx = 1e-162_f64;
        for &(_, v) in &differentiate_xy(&[(0.0, 0.0), (dx, dx), (2.0 * dx, 2.0 * dx)], DerivativeOrder::First).unwrap() {
            th::assert_close(v, 1.0, 1e-12);
        }

        let auc_ext = compute_auc(&[(0.0, 1e308), (2.0, -1e308)], &AucOptions::default()).unwrap();
        assert_eq!(auc_ext.peaks.len(), 1);
        th::assert_close(auc_ext.peaks[0].end_x, 1.0, 1e-12);

        let tiny_peak = [(0.0, 0.0), (1e-200, 1e-200), (2e-200, 0.0)];
        assert!(compute_auc(&tiny_peak, &AucOptions { min_area_fraction: 0.1, ..AucOptions::default() }).unwrap().peaks.is_empty());
        assert_eq!(compute_auc(&tiny_peak, &AucOptions::default()).unwrap().peaks.len(), 1);
        assert!((smooth_xy(&[(0.0, 1e308), (1.0, 1e308)], SmoothMethod::MovingAverage { window: 2 }).unwrap()[0].1 - 1e308).abs() <= 1e295);
    }

    #[test]
    fn parametric_auc_propagates_malformed_summary_row_error() {
        // CB-379: negative SD in MeanSdN must return SummaryPoint error rather than silently skipping.
        let sheet = th::xy_sheet(
            "auc-bad-sd",
            curvebook_doc::SubcolumnMode::MeanSdN,
            &[0.0, 1.0, 2.0],
            &[vec![th::nums(&[1.0, 0.1, 3.0]), th::nums(&[2.0, -0.5, 3.0]), th::nums(&[3.0, 0.1, 3.0])]],
        );
        let res = super::compute_sheet_auc(&sheet, 0, &AucOptions::default());
        assert!(matches!(res, Err(TransformError::SummaryPoint(_))), "expected SummaryPoint error, got {res:?}");
    }

    #[test]
    fn cumulative_integral_supports_duplicate_x_and_signed_zero() {
        // CB-380: duplicate X rows (including -0.0 and +0.0) retain 1:1 row alignment on Integrate.
        let sheet = th::xy_sheet(
            "int-dup-x",
            curvebook_doc::SubcolumnMode::Single,
            &[-0.0, 0.0, 1.0, 1.0, 2.0],
            &[vec![th::nums(&[2.0]), th::nums(&[4.0]), th::nums(&[6.0]), th::nums(&[8.0]), th::nums(&[10.0])]],
        );
        let out = super::apply_curve_calculus_to_sheet(&sheet, super::CurveSheetOp::Integrate { baseline: 0.0 }).unwrap();
        let xy = th::as_xy(&out);
        assert_eq!(xy.row_count(), 5);
        // Collapsed knots: (0.0, 3.0), (1.0, 7.0), (2.0, 10.0) -> cumulative areas: 0.0, 5.0, 13.5.
        let ys: Vec<f64> = (0..5).map(|r| th::num(&xy.data_sets[0].cells[r][0])).collect();
        for (got, exp) in ys.into_iter().zip([0.0, 0.0, 5.0, 5.0, 13.5]) {
            th::assert_close(got, exp, 1e-12);
        }
    }

    #[test]
    fn moving_average_swag_matches_oracle_on_outliers_extreme_scale_and_cancellation() {
        // CB-420: O(n) SWAG matches sum::mean oracle on outlier-spiked & 1e308 series and polls cancellation.
        let mut pts = Vec::with_capacity(64);
        for i in 0..64 {
            let y = match i {
                5 => 1e16,
                20 => -1e16,
                _ => (i as f64) * 0.25 + 1.0,
            };
            pts.push((i as f64, y));
        }
        let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
        for w in [1_usize, 5, 16, 64, usize::MAX] {
            let got = smooth_xy(&pts, SmoothMethod::MovingAverage { window: w }).unwrap();
            let hl = (w - 1) / 2;
            let hr = w / 2;
            for (i, &(_, y_got)) in got.iter().enumerate() {
                let s = i.saturating_sub(hl);
                let e = i.saturating_add(hr).saturating_add(1).min(ys.len());
                let exp = curvebook_math::sum::mean(&ys[s..e]).unwrap();
                let tol = 1e-12 * exp.abs().max(1.0);
                assert!((y_got - exp).abs() <= tol, "w={w} i={i}: got={y_got} exp={exp}");
            }
        }
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let err = super::smooth_xy_cancellable(&pts, SmoothMethod::MovingAverage { window: 15 }, Some(&cancelled));
        assert!(matches!(err, Err(TransformError::Cancelled)));
    }

    #[test]
    fn moving_average_preserves_small_windows_alongside_extreme_spikes() {
        // CB-610: a single extreme spike (> 1e150) must not flush or degrade unrelated small windows,
        // while windows containing overflowing spikes (e.g. [1e308, 1e308]) remain finite and exact.
        let pts = vec![(0.0, 1e308), (1.0, 1e308), (2.0, 1e-20), (3.0, 1e-20), (4.0, 1e-20), (5.0, 1e-200), (6.0, 1e-200), (7.0, 1e-200)];
        let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
        let got = smooth_xy(&pts, SmoothMethod::MovingAverage { window: 3 }).unwrap();
        for (i, &(_, y_got)) in got.iter().enumerate() {
            let s = i.saturating_sub(1);
            let e = (i + 2).min(ys.len());
            let exp = curvebook_math::sum::mean(&ys[s..e]).unwrap();
            assert!(y_got.is_finite(), "i={i}: non-finite {y_got}");
            let rel_err = if exp == 0.0 { y_got.abs() } else { (y_got - exp).abs() / exp.abs() };
            assert!(rel_err <= 1e-12, "i={i}: got={y_got:e} exp={exp:e} rel_err={rel_err:e}");
        }
        // Specifically verify the unrelated tiny windows did not flush to 0.0.
        assert!((got[3].1 - 1e-20).abs() <= 1e-32, "got[3]={:e}", got[3].1);
        assert!((got[6].1 - 1e-200).abs() <= 1e-212, "got[6]={:e}", got[6].1);
    }
}

//! Linear trapezoidal Area Under the Curve (AUC), windowed AUC, peak detection, and SE propagation.
//!
//! References:
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using destructive
//!   measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*, 16(3), 303-309.
//!   `doi:10.1007/bf01062139`.

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, AreaUnderCurveSpec, AucBaseline, AucReplicateMode, Cell, ChecklistItem, ChecklistStatus, DataSheet, MAX_TITLE_BYTES,
    MultipleVariablesTable, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SubcolumnMode, SummarizedPoint,
    TableArchetype, VariableColumn, VariableRole, XColumnMode, XyTable,
};
use curvebook_math::{SafeClamp, normalize_zero, sum};

use super::{CurvePoint, compute_xy_observation_accounting, pool_parametric_auc_group, prepare_sorted_points};
use curvebook_transform_core::{TransformError, bounded_suffixed_str};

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
            compute_bailer_se: spec.effective_replicate_mode() == AucReplicateMode::IndependentCohortsBailer,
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
    if spec.effective_replicate_mode() == AucReplicateMode::PerSubject {
        return super::auc_per_subject::execute_per_subject_auc(xy, analysis, spec);
    }
    let window_opts = AucWindowOptions::from(spec);
    validate_window_options(&window_opts)?;

    let active_cols = curvebook_transform_core::resolve_selected_columns(xy.data_sets.len(), &analysis.selected_data_sets, &[])?;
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
    let succeeded_cols: Vec<usize> = outcomes.iter().filter(|o| o.outcome.is_ok()).map(|o| o.ds_idx).collect();
    let x_window = (spec.x_min.is_some() || spec.x_max.is_some()).then_some((spec.x_min, spec.x_max));
    sheet.observation_accounting = Some(compute_xy_observation_accounting(xy, &active_cols, None, Some(&succeeded_cols), x_window, false));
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
            let (mean_p, se) = pool_parametric_auc_group(group);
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

pub(super) fn boundary_tol(bound: f64, span: f64) -> f64 {
    let scale = if span.is_finite() { bound.abs().max(span.abs()) } else { bound.abs() };
    1e-12 * scale
}

pub(super) fn validate_window_options(opts: &AucWindowOptions) -> Result<(), TransformError> {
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

pub(super) struct WindowedAucInternal {
    pub(super) result: WindowedAucResult,
    first_contrib_idx: usize,
    last_contrib_idx: usize,
}

fn resolve_window_bounds(pts: &mut [CurvePoint], x_min: Option<f64>, x_max: Option<f64>) -> Result<(f64, f64), String> {
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        return Err(String::from("AUC requires at least 2 distinct finite X points"));
    };
    let data_min = first.x;
    let data_max = last.x;
    let data_span = (data_max - data_min).abs();
    let window_span = match (x_min, x_max) {
        (Some(lo), Some(hi)) => (hi - lo).abs().max(data_span),
        _ => data_span,
    };
    let tol_span = if window_span.is_finite() { window_span } else { data_min.abs().max(data_max.abs()) };

    let start_x = match x_min {
        Some(req_min) => {
            let tol = boundary_tol(req_min, tol_span);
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
            let tol = boundary_tol(req_max, tol_span);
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

pub(super) fn compute_windowed_auc_on_knots(mut pts: Vec<CurvePoint>, opts: &AucWindowOptions) -> Result<WindowedAucInternal, String> {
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
    if !pos_area.is_finite() || !neg_area.is_finite() || !net_area.is_finite() || !total_area.is_finite() {
        return Err(String::from("AUC integration overflowed to non-finite area"));
    }

    let mut missing_se_x = Vec::new();
    let mut knot_weights = Vec::new();
    let mut first_contrib_idx = n;
    let mut last_contrib_idx = 0_usize;
    let mut se_terms = Vec::new();

    for (idx, ((pt, &is_contrib), w_acc)) in pts.iter().zip(contributing.iter()).zip(weight_acc.iter()).enumerate() {
        if !is_contrib {
            continue;
        }
        first_contrib_idx = first_contrib_idx.min(idx);
        last_contrib_idx = last_contrib_idx.max(idx);
        let w = normalize_zero(w_acc.total());
        knot_weights.push((pt.x, w));
        match pt.se {
            Some(se) => se_terms.push(w * se),
            None => missing_se_x.push(pt.x),
        }
    }

    let standard_error = if opts.compute_bailer_se && missing_se_x.is_empty() { Some(normalize_zero(sum::scaled_norm2(&se_terms))) } else { None };
    if standard_error.is_some_and(|se| !se.is_finite()) {
        return Err(String::from("AUC Bailer standard error overflowed to non-finite value"));
    }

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
    if !total_peak_area.is_finite() {
        return Err(String::from("AUC peak area overflowed to non-finite value"));
    }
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

pub(super) fn collapse_tied_auc_points(pts: &[CurvePoint]) -> Result<Vec<CurvePoint>, TransformError> {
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
                let (scale, sum_sq) = sum::scaled_sum_squares(slice.iter().filter_map(|p| p.se));
                #[allow(clippy::cast_precision_loss)]
                let m = slice.len() as f64;
                Some(if scale == 0.0 || !scale.is_finite() { scale } else { scale * (sum_sq.sqrt() / m) })
            } else {
                None
            };
            knots.push(CurvePoint { x: x_k, y: mean_y, se });
        }
        i = j;
    }
    Ok(knots)
}

struct ActivePeak {
    start_x: f64,
    peak_x: f64,
    peak_y: f64,
    area_acc: sum::NeumaierSum,
}

fn integrate_segments_and_peaks(pts: &[CurvePoint], baseline: f64) -> (f64, f64, Vec<PeakSummary>) {
    let adj = |y: f64| {
        let d = y - baseline;
        if d.abs() <= 16.0 * f64::EPSILON * baseline.abs().max(y.abs()) { 0.0 } else { d }
    };
    let mut pos_acc = sum::NeumaierSum::new();
    let mut neg_acc = sum::NeumaierSum::new();
    let mut peaks = Vec::new();
    let mut active: Option<ActivePeak> = pts.first().filter(|p0| adj(p0.y) > 0.0).map(|p0| ActivePeak {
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
        let (d0, d1) = (adj(p0.y), adj(p1.y));

        if d0 >= 0.0 && d1 >= 0.0 {
            let area = (0.5 * d0 + 0.5 * d1) * dx;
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
            neg_acc.add(-(0.5 * d0 + 0.5 * d1) * dx);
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

pub(super) fn count_non_numeric_x_rows(xy: &XyTable) -> usize {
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

pub(super) fn auc_num_cell(value: f64) -> ResultCell {
    if value.is_finite() { ResultCell::Number { value, prefix: None, units: None } } else { ResultCell::Empty }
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
    let se_note = if spec.effective_replicate_mode() == AucReplicateMode::IndependentCohortsBailer {
        "Net Area SE uses Bailer (1988) analytical propagation assuming independent time-point estimates; blank if any contributing knot lacks a finite point SE (for example n = 1)."
    } else {
        "Net Area SE is blank because replicate_mode is RowMeanOnly (Bailer 1988 requires independent time-point cohorts)."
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
                let fin = |v: f64| if v.is_finite() { Cell::number(v) } else { Cell::empty() };
                let vals = [
                    fin(r.start_x),
                    fin(r.end_x),
                    fin(r.span),
                    fin(n_pts),
                    fin(r.resolved_baseline),
                    fin(r.auc.positive_area),
                    fin(r.auc.negative_area),
                    fin(r.auc.net_area),
                    fin(r.auc.total_area),
                    r.auc.standard_error.map_or_else(Cell::empty, fin),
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
    let data_id = bounded_suffixed_str(analysis.id.as_str(), "-data", MAX_SHEET_ID_BYTES);
    let data_title = bounded_suffixed_str(analysis.effective_title(), " (data)", MAX_TITLE_BYTES);
    let sheet = DataSheet::new(data_id, data_title, TableArchetype::MultipleVariables(mv))?;
    Ok(sheet)
}

fn build_auc_checklist(outcomes: &[SeriesAucOutcome], spec: &AreaUnderCurveSpec, non_numeric_x_rows: usize) -> Vec<ChecklistItem> {
    let mut items = Vec::new();

    if spec.effective_replicate_mode() != AucReplicateMode::IndependentCohortsBailer {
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
    let Some(&(_, ref_start, ref_end, ref_span)) = available.first() else {
        return;
    };
    let differs = available.iter().skip(1).any(|&(_, start_x, end_x, span)| {
        let span_scale = ref_span.max(span);
        let tol_start = boundary_tol(ref_start.abs().max(start_x.abs()), span_scale);
        let tol_end = boundary_tol(ref_end.abs().max(end_x.abs()), span_scale);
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

pub(crate) fn format_compact_f64(value: f64) -> String {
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

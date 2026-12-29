//! Spline/LOWESS execution entry points and curve resampling (`docs/implementation/curve-fitting-implementation.md` §6.1).
//!
//! References:
//! - de Boor, C. (1978). *A Practical Guide to Splines*. Springer-Verlag. `doi:10.1007/978-1-4612-6333-3`.
//! - Akima, H. (1970). *Journal of the ACM*, 17(4), 589-602. `doi:10.1145/321607.321609`.
//! - Reinsch, C. H. (1967). *Numerische Mathematik*, 10(3), 177-183. `doi:10.1007/bf02162161`.
//! - Cleveland, W. S. (1979). *Journal of the American Statistical Association*, 74(368), 829-836. `doi:10.1080/01621459.1979.10481038`.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, ResultCell, ResultScalarEntry, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SplineLowessMethod, SplineLowessSpec, TableArchetype, XColumnMode, XyTable,
};
use curvebook_math::{SafeClamp, sum};
use curvebook_transform_core::{TransformError, check_cancelled};

use crate::curve::{compute_xy_observation_accounting, format_compact_f64};

use super::akima_cubic::{count_distinct_x, fit_akima_subspline, fit_natural_cubic_spline, fit_point_to_point};
use super::lowess::fit_lowess_curve_cancellable;
use super::reinsch::fit_smoothing_spline;
use super::types::FittedCurveModel;

/// Sample `segment_count` polyline vertices uniformly across `[x_min, x_max]`.
pub fn sample_curve(model: &FittedCurveModel, x_min: f64, x_max: f64, segment_count: usize) -> Result<Vec<(f64, f64)>, TransformError> {
    if !x_min.is_finite() || !x_max.is_finite() || x_max <= x_min {
        return Err(TransformError::InvalidSpec { message: format!("curve evaluation domain requires x_min < x_max, got [{x_min}, {x_max}]") });
    }
    if !(SplineLowessSpec::MIN_SEGMENTS..=SplineLowessSpec::MAX_SEGMENTS).contains(&segment_count) {
        return Err(TransformError::InvalidSpec {
            message: format!("segment_count must be in {}..={}, got {segment_count}", SplineLowessSpec::MIN_SEGMENTS, SplineLowessSpec::MAX_SEGMENTS),
        });
    }
    let mut out = Vec::with_capacity(segment_count);
    let denom = (segment_count - 1) as f64;
    for i in 0..segment_count {
        let x = if i == 0 {
            x_min
        } else if i + 1 == segment_count {
            x_max
        } else {
            let frac = (i as f64) / denom;
            let span = x_max - x_min;
            if span.is_finite() { x_min + span * frac } else { (1.0 - frac) * x_min + frac * x_max }
        };
        let y = model.eval(x);
        if !y.is_finite() {
            return Err(TransformError::InvalidInput { message: format!("curve evaluation produced non-finite value at X = {x}") });
        }
        out.push((x, y));
    }
    Ok(out)
}

/// Execute a [`SplineLowessSpec`] analysis against an `XY` [`DataSheet`] and return a populated [`ResultSheet`].
pub fn execute_spline_lowess(source: &DataSheet, analysis: &AnalysisSpec, spec: &SplineLowessSpec) -> Result<ResultSheet, TransformError> {
    execute_spline_lowess_cancellable(source, analysis, spec, None)
}

/// Cooperative-cancellation variant of [`execute_spline_lowess`].
///
/// Polls `cancelled` per dataset series and inside LOWESS robustness passes/anchor loops so large
/// fits abort promptly with [`TransformError::Cancelled`].
pub fn execute_spline_lowess_cancellable(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &SplineLowessSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, TransformError> {
    check_cancelled(cancelled)?;
    let TableArchetype::Xy(xy) = &source.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "Fit Spline / LOWESS", kind: source.kind() });
    };
    validate_spline_spec(spec)?;

    let active_cols = curvebook_transform_core::resolve_selected_columns(xy.data_sets.len(), &analysis.selected_data_sets, &[])?;
    if active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets to fit") });
    }

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;

    let mut summary_cols = Vec::with_capacity(active_cols.len());
    let mut series_summaries: Vec<SeriesFitSummary> = Vec::with_capacity(active_cols.len());
    let mut coord_series: Vec<(String, Vec<(f64, f64)>)> = Vec::new();
    let mut interp_rows: Vec<Vec<ResultCell>> = Vec::new();
    let mut interp_row_labels: Vec<String> = Vec::new();
    let mut fitted_count = 0_usize;
    let mut first_unavailable_err: Option<String> = None;

    for &ds_idx in &active_cols {
        check_cancelled(cancelled)?;
        let ds_title = xy.data_sets.get(ds_idx).map_or_else(String::new, |ds| ds.title.clone());
        let extracted = extract_xy_observations_and_unknowns(xy, ds_idx)?;
        let obs = extracted.obs;
        let forward_unknowns = extracted.forward_unknowns;
        let inverse_unknowns = extracted.inverse_unknowns;
        let n_obs = obs.len();
        let distinct_x = count_distinct_x(&obs);
        let unavailable_reason = if n_obs < 2 {
            Some(format!("dataset `{ds_title}` has fewer than 2 active finite (X, Y) observations"))
        } else if distinct_x < 2 {
            Some(format!("dataset `{ds_title}` requires at least 2 distinct finite X values"))
        } else {
            None
        };
        if let Some(reason) = unavailable_reason {
            if first_unavailable_err.is_none() {
                first_unavailable_err = Some(reason.clone());
            }
            sheet.checklist.push(ChecklistItem {
                assumption: format!("Spline / LOWESS series availability ({ds_title})"),
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(format!("N = {n_obs}, G = {distinct_x}")),
                explanation: format!("Series `{ds_title}` could not be fitted: {reason}."),
                remediation: None,
            });
            summary_cols.push(ds_title);
            series_summaries.push(SeriesFitSummary::unavailable(n_obs, distinct_x, reason));
            continue;
        }

        let effective_segments = if spec.method == SplineLowessMethod::Lowess {
            let min_lowess = n_obs.saturating_mul(4);
            if min_lowess > SplineLowessSpec::MAX_SEGMENTS {
                sheet.checklist.push(ChecklistItem {
                    assumption: String::from("LOWESS segment ceiling"),
                    status: ChecklistStatus::Info,
                    diagnostic_metric: Some(format!("4*N = {min_lowess}, capped at {}", SplineLowessSpec::MAX_SEGMENTS)),
                    explanation: format!(
                        "Dataset `{ds_title}` requested at least 4*N LOWESS polyline vertices; output was capped at the maximum safe limit ({}).",
                        SplineLowessSpec::MAX_SEGMENTS
                    ),
                    remediation: None,
                });
            }
            spec.segment_count.max(min_lowess).clamp_or_lo(SplineLowessSpec::MIN_SEGMENTS, SplineLowessSpec::MAX_SEGMENTS)
        } else {
            spec.segment_count.clamp_or_lo(SplineLowessSpec::MIN_SEGMENTS, SplineLowessSpec::MAX_SEGMENTS)
        };

        if spec.method == SplineLowessMethod::Lowess && n_obs < SplineLowessSpec::LOWESS_MIN_RECOMMENDED_N {
            sheet.checklist.push(ChecklistItem {
                assumption: String::from("LOWESS sample size"),
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(format!("{ds_title}: N = {n_obs} (< {})", SplineLowessSpec::LOWESS_MIN_RECOMMENDED_N)),
                explanation: format!(
                    "LOWESS local linear smoothing is recommended for at least {} observations (dataset `{ds_title}` has N = {n_obs}); consider Natural Cubic Spline, Akima Subspline, or Smoothing Spline for small samples.",
                    SplineLowessSpec::LOWESS_MIN_RECOMMENDED_N
                ),
                remediation: None,
            });
        }

        let (model, smoothing_df_opt, smoothing_lambda_opt) = match fit_single_series(&obs, spec, cancelled) {
            Ok(fitted) => fitted,
            Err(TransformError::InvalidInput { message }) => {
                if first_unavailable_err.is_none() {
                    first_unavailable_err = Some(message.clone());
                }
                sheet.checklist.push(ChecklistItem {
                    assumption: format!("Spline / LOWESS series availability ({ds_title})"),
                    status: ChecklistStatus::Warn,
                    diagnostic_metric: Some(format!("N = {n_obs}, G = {distinct_x}")),
                    explanation: format!("Series `{ds_title}` could not be fitted: {message}."),
                    remediation: None,
                });
                summary_cols.push(ds_title);
                series_summaries.push(SeriesFitSummary::unavailable(n_obs, distinct_x, message));
                continue;
            }
            Err(err) => return Err(err),
        };
        fitted_count += 1;
        let (data_x_min, data_x_max) = model.domain();
        let eval_x_min = spec.plot_x_min.unwrap_or(data_x_min);
        let eval_x_max = spec.plot_x_max.unwrap_or(data_x_max);
        let sampled = sample_curve(&model, eval_x_min, eval_x_max, effective_segments)?;

        let (rss_scale, rss_sq_scaled) = if let FittedCurveModel::Lowess { ys, fitted_y, .. } = &model
            && ys.len() == fitted_y.len()
            && ys.len() == obs.len()
        {
            sum::scaled_sum_squares(ys.iter().zip(fitted_y.iter()).map(|(&y, &fy)| y - fy))
        } else {
            sum::scaled_sum_squares(obs.iter().map(|&(x, y)| y - model.eval(x)))
        };
        let rss = if rss_scale == 0.0 || !rss_scale.is_finite() { rss_scale } else { ((rss_sq_scaled * rss_scale) * rss_scale).max(0.0) };
        let rmse = if rss_scale == 0.0 || !rss_scale.is_finite() { rss_scale } else { rss_scale * (rss_sq_scaled / (n_obs as f64)).sqrt() };

        sheet.fitted_curves.push(FittedCurveOverlay {
            data_set_index: ds_idx,
            equation_id: spec.method.equation_id().to_owned(),
            converged: true,
            ambiguous: false,
            points: sampled
                .iter()
                .map(|&(x, y)| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None })
                .collect(),
        });

        sheet.scalars.push(ResultScalarEntry { key: String::from("n_points"), data_set_index: Some(ds_idx), value: n_obs as f64, units: None });
        sheet.scalars.push(ResultScalarEntry {
            key: String::from("distinct_x"),
            data_set_index: Some(ds_idx),
            value: distinct_x as f64,
            units: None,
        });
        sheet.scalars.push(ResultScalarEntry {
            key: String::from("segments"),
            data_set_index: Some(ds_idx),
            value: effective_segments as f64,
            units: None,
        });
        if rss.is_finite() {
            sheet.scalars.push(ResultScalarEntry { key: String::from("rss"), data_set_index: Some(ds_idx), value: rss, units: None });
        }
        if rmse.is_finite() {
            sheet.scalars.push(ResultScalarEntry { key: String::from("rmse"), data_set_index: Some(ds_idx), value: rmse, units: None });
        }
        if let Some(df) = smoothing_df_opt
            && df.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("effective_df"), data_set_index: Some(ds_idx), value: df, units: None });
        }
        if let Some(lam) = smoothing_lambda_opt
            && lam.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("smoothing_lambda"), data_set_index: Some(ds_idx), value: lam, units: None });
        }
        if spec.method == SplineLowessMethod::Lowess {
            sheet.scalars.push(ResultScalarEntry {
                key: String::from("lowess_span"),
                data_set_index: Some(ds_idx),
                value: spec.effective_lowess_fraction(),
                units: None,
            });
        }

        if spec.emit_curve_coordinates_tab {
            coord_series.push((ds_title.clone(), sampled));
        }

        if spec.interpolate_unknowns {
            let extrap_count = append_interpolated_unknown_rows(
                &ds_title,
                &model,
                DomainBounds { data: (data_x_min, data_x_max), eval: (eval_x_min, eval_x_max) },
                UnknownsPair { forward: &forward_unknowns, inverse: &inverse_unknowns },
                &mut interp_row_labels,
                &mut interp_rows,
                cancelled,
            )?;
            if extrap_count > 0 {
                sheet.checklist.push(ChecklistItem {
                    assumption: format!("Unknown extrapolation ({ds_title})"),
                    status: ChecklistStatus::Warn,
                    diagnostic_metric: Some(format!("{extrap_count} extrapolated")),
                    explanation: format!(
                        "{extrap_count} unknown value(s) for `{ds_title}` lie outside the fitted data domain [{}, {}] (within the widened plot range) and were extrapolated rather than interpolated.",
                        format_compact_f64(data_x_min),
                        format_compact_f64(data_x_max),
                    ),
                    remediation: None,
                });
            }
        }

        summary_cols.push(ds_title);
        series_summaries.push(SeriesFitSummary {
            n_obs,
            distinct_x,
            effective_segments,
            x_min: eval_x_min,
            x_max: eval_x_max,
            rss,
            rmse,
            effective_df: smoothing_df_opt,
            smoothing_lambda: smoothing_lambda_opt,
            unavailable_reason: None,
        });
    }

    if fitted_count == 0 {
        return Err(TransformError::InvalidInput {
            message: first_unavailable_err.unwrap_or_else(|| String::from("no dataset had enough observations to fit")),
        });
    }

    sheet.tabs.push(build_main_summary_tab(spec, summary_cols, &series_summaries));

    if spec.emit_curve_coordinates_tab && !coord_series.is_empty() {
        sheet.tabs.push(build_curve_coordinates_tab(&coord_series));
    }

    if spec.interpolate_unknowns {
        sheet.tabs.push(ResultTab {
            id: String::from("interpolated-unknowns"),
            title: String::from("Interpolated Unknowns"),
            kind: ResultTabKind::InterpolatedUnknowns,
            column_headers: vec![
                String::from("Dataset"),
                String::from("Direction"),
                String::from("Known input"),
                String::from("Interpolated value"),
                String::from("Status"),
            ],
            row_labels: interp_row_labels,
            rows: interp_rows,
            footnotes: vec![String::from(
                "Forward interpolation evaluates S(X) for (X, blank Y) rows; inverse interpolation solves S(X) = Y across the fitted data domain for (blank X, Y) rows. Values outside the data domain but within a widened plot range are marked Extrapolated.",
            )],
        });
    }

    let analyzed: usize = series_summaries.iter().filter(|s| s.unavailable_reason.is_none()).map(|s| s.n_obs).sum();
    sheet.observation_accounting = Some(compute_xy_observation_accounting(xy, &active_cols, Some(analyzed), None, None, spec.interpolate_unknowns));
    Ok(sheet)
}

struct SeriesFitSummary {
    n_obs: usize,
    distinct_x: usize,
    effective_segments: usize,
    x_min: f64,
    x_max: f64,
    rss: f64,
    rmse: f64,
    effective_df: Option<f64>,
    smoothing_lambda: Option<f64>,
    unavailable_reason: Option<String>,
}

impl SeriesFitSummary {
    fn unavailable(n_obs: usize, distinct_x: usize, reason: String) -> Self {
        Self {
            n_obs,
            distinct_x,
            effective_segments: 0,
            x_min: f64::NAN,
            x_max: f64::NAN,
            rss: f64::NAN,
            rmse: f64::NAN,
            effective_df: None,
            smoothing_lambda: None,
            unavailable_reason: Some(reason),
        }
    }
}

fn validate_spline_spec(spec: &SplineLowessSpec) -> Result<(), TransformError> {
    if !(SplineLowessSpec::MIN_SEGMENTS..=SplineLowessSpec::MAX_SEGMENTS).contains(&spec.segment_count) {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "segment_count must be in {}..={}, got {}",
                SplineLowessSpec::MIN_SEGMENTS,
                SplineLowessSpec::MAX_SEGMENTS,
                spec.segment_count
            ),
        });
    }
    if let Some(knots) = spec.smoothing_knots
        && knots < 2
    {
        return Err(TransformError::InvalidSpec { message: format!("smoothing_knots must be >= 2, got {knots}") });
    }
    if let Some(df) = spec.smoothing_df
        && (!df.is_finite() || df < 2.0)
    {
        return Err(TransformError::InvalidSpec { message: format!("smoothing_df must be finite and >= 2, got {df}") });
    }
    if let Some(frac) = spec.lowess_fraction
        && (!frac.is_finite() || frac <= 0.0 || frac > 1.0)
    {
        return Err(TransformError::InvalidSpec { message: format!("lowess_fraction must be finite and in (0, 1], got {frac}") });
    }
    if spec.lowess_robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "lowess_robustness_iters must be <= {}, got {}",
                SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS,
                spec.lowess_robustness_iters
            ),
        });
    }
    if let Some(lo) = spec.plot_x_min
        && !lo.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("plot_x_min must be finite") });
    }
    if let Some(hi) = spec.plot_x_max
        && !hi.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("plot_x_max must be finite") });
    }
    if let (Some(lo), Some(hi)) = (spec.plot_x_min, spec.plot_x_max)
        && hi <= lo
    {
        return Err(TransformError::InvalidSpec { message: format!("plot_x_min ({lo}) must be strictly less than plot_x_max ({hi})") });
    }
    Ok(())
}

struct ExtractedXySeries {
    obs: Vec<(f64, f64)>,
    forward_unknowns: Vec<(usize, f64)>,
    inverse_unknowns: Vec<(usize, f64)>,
}

fn x_row_is_blank_unknown(xy: &XyTable, row: usize) -> bool {
    match &xy.x_mode {
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
            xy.x_cells.get(row).is_some_and(|subs| !subs.is_empty() && subs.iter().all(|cell| !cell.excluded && cell.is_empty()))
        }
        XColumnMode::GeneratedSequence { .. } => false,
    }
}

fn y_cells_are_blank_unknown(subcells: &[Cell]) -> bool {
    !subcells.is_empty() && subcells.iter().all(|cell| !cell.excluded && cell.is_empty())
}

fn extract_xy_observations_and_unknowns(xy: &XyTable, ds_idx: usize) -> Result<ExtractedXySeries, TransformError> {
    let Some(ds) = xy.data_sets.get(ds_idx) else {
        return Err(TransformError::InvalidInput { message: format!("dataset index {ds_idx} out of bounds") });
    };
    let mut obs = Vec::new();
    let mut forward_unknowns = Vec::new();
    let mut inverse_unknowns = Vec::new();

    for row in 0..xy.row_count() {
        let x_opt = xy.x_summary_at(row)?.filter(|v| v.is_finite()).map(|x| if x == 0.0 { 0.0 } else { x });
        let x_blank = x_opt.is_none() && x_row_is_blank_unknown(xy, row);
        // Excluded or non-blank non-numeric X rows must be skipped outright rather than
        // masquerading as blank X cells queued for inverse interpolation (parity with `fit/src/types.rs`).
        if x_opt.is_none() && !x_blank {
            continue;
        }
        let subcells = ds.cells.get(row).map_or(&[][..], Vec::as_slice);

        if xy.y_subcolumn_mode.supports_parametric_moments() {
            if x_blank {
                if let Some(y) = subcells.first().and_then(Cell::active_number) {
                    inverse_unknowns.push((row, y));
                }
                continue;
            }
            let pt_opt = xy.summarized_y_point(row, ds_idx)?;
            match (x_opt, pt_opt) {
                (Some(x), Some(pt)) if pt.mean.is_finite() => obs.push((x, pt.mean)),
                (Some(x), None) if y_cells_are_blank_unknown(subcells) => forward_unknowns.push((row, x)),
                _ => {}
            }
        } else if xy.y_subcolumn_mode.is_pre_summarized() {
            match (x_opt, subcells.first().and_then(Cell::active_number)) {
                (Some(x), Some(y)) => obs.push((x, y)),
                (None, Some(y)) if x_blank => inverse_unknowns.push((row, y)),
                (Some(x), None) if y_cells_are_blank_unknown(subcells) => forward_unknowns.push((row, x)),
                _ => {}
            }
        } else {
            let y_vals: Vec<f64> = subcells.iter().filter_map(Cell::active_number).collect();
            match (x_opt, y_vals.is_empty()) {
                (Some(x), false) => {
                    for y in y_vals {
                        obs.push((x, y));
                    }
                }
                (Some(x), true) if y_cells_are_blank_unknown(subcells) => {
                    forward_unknowns.push((row, x));
                }
                (None, false) if x_blank => {
                    let y_mean = sum::mean(&y_vals)?;
                    inverse_unknowns.push((row, y_mean));
                }
                _ => {}
            }
        }
    }
    Ok(ExtractedXySeries { obs, forward_unknowns, inverse_unknowns })
}

fn fit_single_series(
    obs: &[(f64, f64)],
    spec: &SplineLowessSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<(FittedCurveModel, Option<f64>, Option<f64>), TransformError> {
    check_cancelled(cancelled)?;
    match spec.method {
        SplineLowessMethod::NaturalCubicSpline => Ok((fit_natural_cubic_spline(obs)?, None, None)),
        SplineLowessMethod::AkimaSubspline => Ok((fit_akima_subspline(obs)?, None, None)),
        SplineLowessMethod::SmoothingSpline => {
            let target_df = spec.smoothing_df.or_else(|| spec.smoothing_knots.map(|k| k as f64));
            let fit = fit_smoothing_spline(obs, None, target_df)?;
            Ok((fit.model, Some(fit.effective_df), Some(fit.lambda)))
        }
        SplineLowessMethod::Lowess => {
            let frac = spec.effective_lowess_fraction();
            let model = fit_lowess_curve_cancellable(obs, frac, spec.lowess_robustness_iters, cancelled)?;
            Ok((model, None, None))
        }
        SplineLowessMethod::PointToPoint => Ok((fit_point_to_point(obs)?, None, None)),
    }
}

fn build_main_summary_tab(spec: &SplineLowessSpec, col_headers: Vec<String>, summaries: &[SeriesFitSummary]) -> ResultTab {
    let mut row_labels = vec![
        String::from("Method"),
        String::from("Active observations (N)"),
        String::from("Distinct X knots (G)"),
        String::from("Polyline vertices"),
        String::from("Domain X min"),
        String::from("Domain X max"),
        String::from("Residual sum of squares (RSS)"),
        String::from("Root mean square error (RMSE)"),
    ];
    let mut rows: Vec<Vec<ResultCell>> = vec![
        summaries
            .iter()
            .map(|s| match &s.unavailable_reason {
                Some(reason) => ResultCell::Text(format!("Unavailable ({reason})")),
                None => ResultCell::Text(spec.method.label().to_owned()),
            })
            .collect(),
        summaries.iter().map(|s| num_cell(s.n_obs as f64)).collect(),
        summaries.iter().map(|s| num_cell(s.distinct_x as f64)).collect(),
        summaries.iter().map(|s| if s.unavailable_reason.is_some() { ResultCell::Empty } else { num_cell(s.effective_segments as f64) }).collect(),
        summaries.iter().map(|s| num_cell(s.x_min)).collect(),
        summaries.iter().map(|s| num_cell(s.x_max)).collect(),
        summaries.iter().map(|s| num_cell(s.rss)).collect(),
        summaries.iter().map(|s| num_cell(s.rmse)).collect(),
    ];

    match spec.method {
        SplineLowessMethod::SmoothingSpline => {
            row_labels.push(String::from("Effective degrees of freedom (df)"));
            rows.push(summaries.iter().map(|s| s.effective_df.map_or(ResultCell::Empty, num_cell)).collect());
            row_labels.push(String::from("Smoothing penalty (lambda)"));
            rows.push(
                summaries
                    .iter()
                    .map(|s| match s.smoothing_lambda {
                        Some(v) if v.is_finite() => num_cell(v),
                        Some(_) => ResultCell::Text(String::from("Infinity (linear limit)")),
                        None => ResultCell::Empty,
                    })
                    .collect(),
            );
        }
        SplineLowessMethod::Lowess => {
            let span = spec.effective_lowess_fraction();
            row_labels.push(String::from("LOWESS span fraction (f)"));
            rows.push(summaries.iter().map(|_| num_cell(span)).collect());
            row_labels.push(String::from("Bisquare robustness passes"));
            rows.push(summaries.iter().map(|_| num_cell(spec.lowess_robustness_iters as f64)).collect());
        }
        SplineLowessMethod::NaturalCubicSpline | SplineLowessMethod::AkimaSubspline | SplineLowessMethod::PointToPoint => {}
    }

    let footnote = match spec.method {
        SplineLowessMethod::NaturalCubicSpline => {
            "Natural cubic spline (de Boor 1978): C^2 piecewise cubic through distinct sorted (X, mean Y) knots with S''(X_min) = S''(X_max) = 0."
        }
        SplineLowessMethod::AkimaSubspline => {
            "Akima subspline (Akima 1970): C^1 piecewise cubic using five-point secant slope weights to suppress oscillation near sharp transitions."
        }
        SplineLowessMethod::SmoothingSpline => {
            "Penalized cubic smoothing spline (Reinsch 1967; Hutchinson & de Hoog 1985): minimizes weighted RSS + lambda * integral [S''(x)]^2 dx."
        }
        SplineLowessMethod::Lowess => {
            "LOWESS (Cleveland 1979): tricube-weighted local linear regression with Tukey bisquare robustness iterations and at least 4*N sampled vertices."
        }
        SplineLowessMethod::PointToPoint => {
            "Dense data-space point-to-point curve: piecewise linear interpolation in data space resampled onto polyline vertices (curved on log axes)."
        }
    };

    ResultTab {
        id: String::from("summary"),
        title: String::from("Spline / LOWESS summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: col_headers,
        row_labels,
        rows,
        footnotes: vec![String::from(footnote)],
    }
}

fn build_curve_coordinates_tab(series: &[(String, Vec<(f64, f64)>)]) -> ResultTab {
    let max_len = series.iter().map(|(_, pts)| pts.len()).max().unwrap_or(0);
    let mut column_headers = Vec::with_capacity(series.len() * 2);
    for (title, _) in series {
        column_headers.push(format!("X ({title})"));
        column_headers.push(format!("Y ({title})"));
    }
    let mut row_labels = Vec::with_capacity(max_len);
    let mut rows = Vec::with_capacity(max_len);
    for r in 0..max_len {
        row_labels.push(format!("{}", r + 1));
        let mut row = Vec::with_capacity(series.len() * 2);
        for (_, pts) in series {
            if let Some(&(x, y)) = pts.get(r) {
                row.push(num_cell(x));
                row.push(num_cell(y));
            } else {
                row.push(ResultCell::Empty);
                row.push(ResultCell::Empty);
            }
        }
        rows.push(row);
    }
    ResultTab {
        id: String::from("curve-coordinates"),
        title: String::from("Curve coordinates"),
        kind: ResultTabKind::CurveCoordinates,
        column_headers,
        row_labels,
        rows,
        footnotes: vec![String::from("Sampled (X, Y) coordinates along the fitted model-free curve.")],
    }
}

pub(super) struct LowessInverseGrid {
    pub(super) model_y_scale: f64,
    pub(super) points: Vec<(f64, f64)>,
}

struct UnknownsPair<'a> {
    forward: &'a [(usize, f64)],
    inverse: &'a [(usize, f64)],
}

struct DomainBounds {
    data: (f64, f64),
    eval: (f64, f64),
}

fn append_interpolated_unknown_rows(
    ds_title: &str,
    model: &FittedCurveModel,
    domains: DomainBounds,
    unknowns: UnknownsPair<'_>,
    row_labels: &mut Vec<String>,
    rows: &mut Vec<Vec<ResultCell>>,
    cancelled: Option<&AtomicBool>,
) -> Result<usize, TransformError> {
    let (data_lo, data_hi) = domains.data;
    let (eval_lo, eval_hi) = domains.eval;
    let data_lo_str = format_compact_f64(data_lo);
    let data_hi_str = format_compact_f64(data_hi);
    let UnknownsPair { forward: forward_unknowns, inverse: inverse_unknowns } = unknowns;
    let mut extrapolated_count = 0_usize;

    for &(row_idx, x_unk) in forward_unknowns {
        check_cancelled(cancelled)?;
        row_labels.push(format!("Row {}", row_idx + 1));
        let in_data = x_unk >= data_lo && x_unk <= data_hi;
        let in_eval = x_unk >= eval_lo && x_unk <= eval_hi;
        let y_hat = model.eval(x_unk);
        let (val_cell, status) = if in_data && y_hat.is_finite() {
            (num_cell(y_hat), String::from("Interpolated"))
        } else if in_eval && y_hat.is_finite() {
            extrapolated_count += 1;
            (num_cell(y_hat), format!("Extrapolated (outside data domain [{data_lo_str}, {data_hi_str}])"))
        } else if y_hat.is_finite() {
            (ResultCell::Empty, format!("Out of domain [{data_lo_str}, {data_hi_str}]"))
        } else {
            (ResultCell::Empty, String::from("Undefined"))
        };
        rows.push(vec![
            ResultCell::Text(ds_title.to_owned()),
            ResultCell::Text(String::from("Y from X")),
            num_cell(x_unk),
            val_cell,
            ResultCell::Text(status),
        ]);
    }

    let lowess_data_grid = if inverse_unknowns.is_empty() { None } else { model.precompute_lowess_inverse_grid(data_lo, data_hi, cancelled)? };
    let has_wider_eval = eval_lo < data_lo || eval_hi > data_hi;
    let lowess_eval_grid =
        if inverse_unknowns.is_empty() || !has_wider_eval { None } else { model.precompute_lowess_inverse_grid(eval_lo, eval_hi, cancelled)? };

    let constant_data_y = if inverse_unknowns.is_empty() { None } else { model.is_constant_on(data_lo, data_hi) };
    let constant_eval_y = if inverse_unknowns.is_empty() || !has_wider_eval { None } else { model.is_constant_on(eval_lo, eval_hi) };

    for &(row_idx, y_unk) in inverse_unknowns {
        check_cancelled(cancelled)?;
        row_labels.push(format!("Row {}", row_idx + 1));
        let (val_cell, status) = if let Some(const_y) = constant_data_y.filter(|_| !has_wider_eval || constant_eval_y.is_some()) {
            let tol = 16.0 * f64::EPSILON * const_y.abs().max(y_unk.abs());
            if (y_unk - const_y).abs() <= tol {
                (ResultCell::Empty, String::from("Uninvertible (constant curve)"))
            } else {
                (ResultCell::Empty, String::from("Out of curve range (constant curve)"))
            }
        } else {
            let data_roots = model.solve_inverse_with_grid(y_unk, data_lo, data_hi, lowess_data_grid.as_ref());
            match data_roots.as_slice() {
                [x_sol] => (num_cell(*x_sol), String::from("Interpolated")),
                [first, rest @ ..] => {
                    let all_str: Vec<String> = std::iter::once(*first).chain(rest.iter().copied()).map(format_compact_f64).collect();
                    (num_cell(*first), format!("Multiple crossings ({}): {}", data_roots.len(), all_str.join(", ")))
                }
                [] if has_wider_eval => {
                    let eval_roots = model.solve_inverse_with_grid(y_unk, eval_lo, eval_hi, lowess_eval_grid.as_ref());
                    match eval_roots.as_slice() {
                        [] => (ResultCell::Empty, String::from("Out of curve range")),
                        [x_sol] => {
                            extrapolated_count += 1;
                            (num_cell(*x_sol), format!("Extrapolated (outside data domain [{data_lo_str}, {data_hi_str}])"))
                        }
                        [first, rest @ ..] => {
                            extrapolated_count += 1;
                            let all_str: Vec<String> = std::iter::once(*first).chain(rest.iter().copied()).map(format_compact_f64).collect();
                            (num_cell(*first), format!("Multiple crossings ({}, extrapolated): {}", eval_roots.len(), all_str.join(", ")))
                        }
                    }
                }
                [] => (ResultCell::Empty, String::from("Out of curve range")),
            }
        };
        rows.push(vec![
            ResultCell::Text(ds_title.to_owned()),
            ResultCell::Text(String::from("X from Y")),
            num_cell(y_unk),
            val_cell,
            ResultCell::Text(status),
        ]);
    }
    Ok(extrapolated_count)
}

fn num_cell(value: f64) -> ResultCell {
    if value.is_finite() { ResultCell::Number { value, prefix: None, units: None } } else { ResultCell::Empty }
}

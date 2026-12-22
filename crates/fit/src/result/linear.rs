//! Linear and Model II Deming regression result-sheet assembly.
//!
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007).
//! *Numerical Recipes: The Art of Scientific Computing*, 3rd ed. Cambridge University Press.

use curvebook_doc::result_builder::{
    TabBuilder, append_observation_accounting_checklist, bool_cell, ci_cell, count_cell, num_cell, opt_num_cell, p_cell_opt_stars, text_cell,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, CiBound, CurveSamplePoint, DataSheet, DemingErrorSpec, FittedCurveOverlay,
    LinearRegressionSpec, ObservationAccounting, ReplicateFitMode, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTabKind,
};

use curvebook_math::format_adaptive_scalar;

use super::auc::append_auc_scalars_and_tab;
use super::{ci_bounds_cell, format_p_eq_or_lt, format_percent_label};
use crate::linear::{
    DemingOptions, InverseIntervalSet, SimpleLinearOptions, SimpleLinearResult, compare_linear_lines_at_alpha, deming_regression, fit_linear_points,
    linear_grid, prepare_linear_points, resolve_linear_grid_bounds,
};
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::{
    DataPoint, DatasetSeries, ExtractedFitData, collapse_datasets_to_row_means, enforce_summary_mode_matrix, extract_fit_data,
};

/// Execute linear regression (OLS, origin-forced, ANCOVA line comparison, or Model II Deming)
/// and populate a [`ResultSheet`].
pub fn execute_linear_analysis(spec: &AnalysisSpec, lin_spec: &LinearRegressionSpec, sheet: &DataSheet) -> Result<ResultSheet, FitError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::LinearRegression(*lin_spec))?;
    let mut result = ResultSheet::new(spec.clone())?;
    let ExtractedFitData { mut datasets, mut accounting, ignored_non_numeric, .. } =
        extract_fit_data(sheet, &spec.selected_data_sets, &[], &[], &[], lin_spec.interpolate_unknowns)?;
    let p_fmt = spec.p_value_format;
    let alpha = spec.confidence_level.alpha();
    let show_stars = spec.show_significance_stars;
    let x_filter = lin_spec.x_range_filter.filter(|(min, max)| min.is_some() || max.is_some());
    let excluded = prepare_linear_datasets(&mut datasets, lin_spec, x_filter)?;
    accounting.omitted_out_of_range = excluded.iter().sum();

    let segments = lin_spec.plot_segments.unwrap_or(LinearRegressionSpec::DEFAULT_PLOT_SEGMENTS);
    if !(1..=LinearRegressionSpec::MAX_PLOT_SEGMENTS).contains(&segments) {
        return Err(FitError::InvalidParameter {
            name: "plot_segments",
            reason: format!("must be between 1 and {}", LinearRegressionSpec::MAX_PLOT_SEGMENTS),
        });
    }
    let options = SimpleLinearOptions {
        force_through_origin: lin_spec.force_through_origin,
        fixed_point: lin_spec.fixed_point,
        standard_addition: lin_spec.standard_addition,
        extend_line_to_x_intercept: lin_spec.extend_line_to_x_intercept,
        confidence_level: spec.confidence_level,
        compute_bands: lin_spec.confidence_bands || lin_spec.prediction_bands,
        band_grid_points: segments + 1,
        x_range_filter: x_filter,
        plot_x_range: Some((lin_spec.plot_x_min, lin_spec.plot_x_max)),
        replicate_fit_mode: lin_spec.replicate_fit_mode,
        ..SimpleLinearOptions::default()
    };
    if lin_spec.deming_model_ii {
        return build_deming_result_sheet(result, &datasets, &excluded, &options, lin_spec, accounting, &ignored_non_numeric);
    }

    let mut fits: Vec<(usize, String, SimpleLinearResult)> = Vec::with_capacity(datasets.len());
    for (ds, n_excluded) in datasets.iter().zip(excluded) {
        let mut opts = options.clone();
        if lin_spec.interpolate_unknowns {
            opts.unknown_y_values = ds.unknowns_y.iter().map(|value| value.value()).collect();
            opts.unknown_x_values = ds.unknowns_x.iter().map(|&(_, x)| x).collect();
        }
        let mut fit = fit_linear_points(&ds.points, &opts, n_excluded)?;
        let extend_x = if opts.extend_line_to_x_intercept { fit.x_intercept } else { None };
        let overlay_points = if fit.bands.is_empty() {
            build_linear_overlay_points(&ds.points, fit.slope, fit.intercept, &opts, extend_x)?
        } else {
            std::mem::take(&mut fit.bands)
        };
        result.fitted_curves.push(FittedCurveOverlay {
            data_set_index: ds.data_set_index,
            equation_id: if lin_spec.effective_fixed_point() == Some((0.0, 0.0)) {
                "line_through_origin".to_owned()
            } else {
                "straight_line".to_owned()
            },
            converged: true,
            ambiguous: false,
            points: overlay_points,
        });
        result.scalars.push(ResultScalarEntry { key: "Slope".to_owned(), data_set_index: Some(ds.data_set_index), value: fit.slope, units: None });
        result.scalars.push(ResultScalarEntry {
            key: "YIntercept".to_owned(),
            data_set_index: Some(ds.data_set_index),
            value: fit.intercept,
            units: None,
        });
        result.scalars.push(ResultScalarEntry { key: "R2".to_owned(), data_set_index: Some(ds.data_set_index), value: fit.r_squared, units: None });
        if let Some(x_int) = fit.x_intercept {
            result.scalars.push(ResultScalarEntry {
                key: "XIntercept".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: x_int,
                units: None,
            });
        }
        if let Some(conc) = fit.standard_addition_concentration {
            result.scalars.push(ResultScalarEntry {
                key: "StandardAdditionConcentration".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: conc,
                units: None,
            });
        }

        let runs = &fit.runs_test;
        result.checklist.push(ChecklistItem {
            assumption: format!("Linearity (Runs test — {})", ds.label),
            status: if runs.deviates_significantly { ChecklistStatus::Warn } else { ChecklistStatus::Pass },
            diagnostic_metric: Some(format!("{}, runs = {}", format_p_eq_or_lt(runs.p_too_few_runs), runs.runs)),
            explanation: if runs.deviates_significantly {
                "Points deviate systematically from a straight line (too few runs).".to_owned()
            } else {
                "No significant systematic departure from linearity detected.".to_owned()
            },
            remediation: None,
        });
        if let Some(lof) = &fit.lack_of_fit {
            result.checklist.push(ChecklistItem {
                assumption: format!("Replicates lack-of-fit ({})", ds.label),
                status: if lof.significant_lack_of_fit { ChecklistStatus::Warn } else { ChecklistStatus::Pass },
                diagnostic_metric: Some(format!("F = {}, {}", format_adaptive_scalar(lof.f_stat, 4), format_p_eq_or_lt(lof.p_value))),
                explanation: if lof.significant_lack_of_fit {
                    "Scatter around the line significantly exceeds pure replicate variation.".to_owned()
                } else {
                    "Model agrees with replicate variation.".to_owned()
                },
                remediation: None,
            });
        }
        fits.push((ds.data_set_index, ds.label.clone(), fit));
    }

    // Main summary tab across datasets.
    let conf_pct = format_percent_label(options.confidence_level.percent());
    let mut summary_tab = TabBuilder::new("linear_summary", "Best-Fit Values", ResultTabKind::MainSummary)
        .headers(fits.iter().map(|(_, lbl, _)| lbl.as_str()))
        .row("Slope", fits.iter().map(|(_, _, f)| num_cell(f.slope)))
        .row("Y-intercept", fits.iter().map(|(_, _, f)| num_cell(f.intercept)))
        .row("SE of Slope", fits.iter().map(|(_, _, f)| num_cell(f.se_slope)))
        .row("SE of Intercept", fits.iter().map(|(_, _, f)| num_cell(f.se_intercept)))
        .row(format!("{conf_pct}% CI Slope"), fits.iter().map(|(_, _, f)| ci_cell(f.ci_slope.0, f.ci_slope.1)))
        .row("R squared", fits.iter().map(|(_, _, f)| num_cell(f.r_squared)))
        .row("Sy.x", fits.iter().map(|(_, _, f)| num_cell(f.sy_x)))
        .row("F", fits.iter().map(|(_, _, f)| num_cell(f.f_stat)))
        .row("P value", fits.iter().map(|(_, _, f)| p_cell_opt_stars(f.p_value, p_fmt, alpha, show_stars)))
        .row("Runs test P value", fits.iter().map(|(_, _, f)| p_cell_opt_stars(f.runs_test.p_too_few_runs, p_fmt, alpha, show_stars)))
        .row("X-intercept", fits.iter().map(|(_, _, f)| opt_num_cell(f.x_intercept)))
        .row(
            format!("{conf_pct}% CI X-intercept"),
            fits.iter().map(|(_, _, f)| {
                let (lo, hi) = f.x_intercept_ci.to_ci_bounds();
                ci_bounds_cell(lo, hi)
            }),
        );
    if lin_spec.standard_addition {
        summary_tab.push_row("Unknown concentration (-X-intercept)", fits.iter().map(|(_, _, f)| opt_num_cell(f.standard_addition_concentration)));
        summary_tab.push_row(
            format!("{conf_pct}% CI Unknown concentration"),
            fits.iter().map(|(_, _, f)| {
                let (lo, hi) = f.standard_addition_ci.unwrap_or(InverseIntervalSet::Undefined).to_ci_bounds();
                ci_bounds_cell(lo, hi)
            }),
        );
    }
    if x_filter.is_some() {
        append_linear_observation_counts(&mut summary_tab, fits.iter().map(|(_, _, f)| [f.n, f.n_excluded_by_range, f.df_residual]));
    }
    if lin_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        summary_tab.push_footnote("Replicates within each row were collapsed to unweighted row means (1 observation per row).");
    }
    result.tabs.push(summary_tab.build());

    // Multi-line ANCOVA comparison if >1 dataset (for unconstrained or origin-forced models).
    if datasets.len() >= 2 && lin_spec.fixed_point.is_none_or(|pt| pt == (0.0, 0.0)) {
        let grouped_slices: Vec<&[curvebook_fit_models::types::DataPoint]> = datasets.iter().map(|d| d.points.as_slice()).collect();
        let origin_only = lin_spec.effective_fixed_point() == Some((0.0, 0.0));
        if let Ok(cmp) = compare_linear_lines_at_alpha(&grouped_slices, origin_only, alpha) {
            let mut headers = vec!["F", "DFn, DFd", "P value"];
            if show_stars {
                headers.push("Significantly different?");
            }
            let mut slope_cells = vec![
                num_cell(cmp.f_slopes),
                text_cell(format!("{}, {}", cmp.df_slopes.0, cmp.df_slopes.1)),
                p_cell_opt_stars(cmp.p_slopes, p_fmt, alpha, show_stars),
            ];
            if show_stars {
                slope_cells.push(bool_cell(cmp.slopes_significantly_different));
            }
            let mut tab = TabBuilder::new("linear_comparison", "Comparison of Lines (ANCOVA)", ResultTabKind::ModelComparison)
                .headers(headers)
                .row("Are slopes equal?", slope_cells)
                .footnote(format!("Pooled slope = {}", format_adaptive_scalar(cmp.pooled_slope, 6)));
            if let (Some(fi), Some(dfi), Some(pi), Some(sig_i)) =
                (cmp.f_intercepts, cmp.df_intercepts, cmp.p_intercepts, cmp.intercepts_significantly_different)
            {
                let mut int_cells = vec![num_cell(fi), text_cell(format!("{}, {}", dfi.0, dfi.1)), p_cell_opt_stars(pi, p_fmt, alpha, show_stars)];
                if show_stars {
                    int_cells.push(bool_cell(sig_i));
                }
                tab.push_row("Are intercepts equal?", int_cells);
                if cmp.p_slopes < alpha {
                    tab.push_footnote(
                        "Slope P value is small; interpret the equal-intercepts comparison with caution because it assumes parallel lines.",
                    );
                }
            }
            result.tabs.push(tab.build());
        }
    }

    // Interpolated unknowns tab.
    if lin_spec.interpolate_unknowns {
        let mut tab = TabBuilder::new("linear_interpolated", "Interpolated Unknowns", ResultTabKind::InterpolatedUnknowns).headers([
            "Input",
            "Interpolated",
            "Mean-Response CI",
            "Calibration / Prediction Interval",
        ]);
        let mut has_rows = false;
        let to_ci_bound = |v: Option<f64>| match v {
            Some(x) if x.is_finite() => CiBound::Finite(x),
            _ => CiBound::Unavailable,
        };
        for (_, lbl, f) in &fits {
            for (dir, items) in [("X from Y", &f.interpolated_x_from_y), ("Y from X", &f.interpolated_y_from_x)] {
                for item in items {
                    has_rows = true;
                    tab.push_row(
                        format!("{lbl} ({dir}={})", format_adaptive_scalar(item.input_value, 6)),
                        [
                            num_cell(item.input_value),
                            num_cell(item.estimate),
                            ResultCell::ConfidenceInterval { lower: item.ci_lower, upper: item.ci_upper },
                            ResultCell::ConfidenceInterval { lower: to_ci_bound(item.pred_lower), upper: to_ci_bound(item.pred_upper) },
                        ],
                    );
                }
            }
        }
        if has_rows {
            result.tabs.push(tab.build());
        }
    }

    append_auc_scalars_and_tab(&mut result, &datasets, None);
    accounting.analyzed = fits.iter().map(|(_, _, f)| f.n).sum();
    append_observation_accounting_checklist(&mut result, "Linear regression", &accounting, &ignored_non_numeric);
    result.observation_accounting = Some(accounting);
    result.status = ResultStatus::UpToDate;
    Ok(result)
}

fn prepare_linear_datasets(
    datasets: &mut [DatasetSeries],
    lin_spec: &LinearRegressionSpec,
    x_filter: Option<(Option<f64>, Option<f64>)>,
) -> Result<Vec<usize>, FitError> {
    if lin_spec.deming_model_ii && lin_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        return Err(FitError::InvalidParameter {
            name: "replicate_fit_mode",
            reason: String::from("Model II Deming regression does not support row-means-only replicate collapsing"),
        });
    }
    if lin_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        collapse_datasets_to_row_means(datasets);
    }
    let mut excluded = vec![0; datasets.len()];
    if let Some(bounds) = x_filter {
        for (ds, n_excluded) in datasets.iter_mut().zip(&mut excluded) {
            let (points, count) = prepare_linear_points(&ds.points, bounds, !lin_spec.deming_model_ii)?;
            ds.points = points.into_owned();
            *n_excluded = count;
        }
    }
    Ok(excluded)
}

fn append_linear_observation_counts(tab: &mut TabBuilder, counts: impl Iterator<Item = [usize; 3]>) {
    let mut count_rows = [Vec::new(), Vec::new(), Vec::new()];
    for counts in counts {
        for (row, count) in count_rows.iter_mut().zip(counts) {
            row.push(count_cell(count));
        }
    }
    for (label, row) in ["Observations analyzed", "Excluded by X range", "Residual degrees of freedom"].into_iter().zip(count_rows) {
        tab.push_row(label, row);
    }
}

fn build_deming_result_sheet(
    mut result: ResultSheet,
    datasets: &[DatasetSeries],
    excluded: &[usize],
    options: &SimpleLinearOptions,
    lin_spec: &LinearRegressionSpec,
    mut accounting: ObservationAccounting,
    ignored_non_numeric: &[(String, usize)],
) -> Result<ResultSheet, FitError> {
    if lin_spec.force_through_origin || lin_spec.fixed_point.is_some() {
        return Err(FitError::InvalidParameter {
            name: "fixed_point",
            reason: String::from("Model II Deming regression does not support forcing the line through the origin or a fixed point"),
        });
    }
    if lin_spec.standard_addition {
        return Err(FitError::InvalidParameter {
            name: "standard_addition",
            reason: String::from("Model II Deming regression does not support standard addition Fieller intervals"),
        });
    }
    if lin_spec.interpolate_unknowns {
        return Err(FitError::InvalidParameter {
            name: "interpolate_unknowns",
            reason: String::from("Model II Deming regression does not support unknown interpolation"),
        });
    }
    let lambda = lin_spec.deming_error.resolved_lambda().ok_or_else(|| FitError::InvalidParameter {
        name: "deming_error",
        reason: String::from("Deming error SDs and variance ratio lambda must be finite and > 0"),
    })?;
    let opts = DemingOptions { variance_ratio_lambda: lambda, confidence_level: options.confidence_level };
    let mut dems = Vec::with_capacity(datasets.len());
    let has_range = options.x_range_filter.is_some();
    let conf_pct = format_percent_label(options.confidence_level.percent());

    for (ds, &n_excluded) in datasets.iter().zip(excluded) {
        if ds.is_pre_summarized {
            return Err(FitError::RequiresRawReplicates);
        }
        let dem = deming_regression(&ds.points, &opts)?;
        let extend_x = if lin_spec.extend_line_to_x_intercept { dem.x_intercept } else { None };
        result.fitted_curves.push(FittedCurveOverlay {
            data_set_index: ds.data_set_index,
            equation_id: "straight_line".to_owned(),
            converged: true,
            ambiguous: false,
            points: build_linear_overlay_points(&ds.points, dem.slope, dem.intercept, options, extend_x)?,
        });
        result.scalars.push(ResultScalarEntry { key: "Slope".to_owned(), data_set_index: Some(ds.data_set_index), value: dem.slope, units: None });
        result.scalars.push(ResultScalarEntry {
            key: "YIntercept".to_owned(),
            data_set_index: Some(ds.data_set_index),
            value: dem.intercept,
            units: None,
        });
        if let Some(x_int) = dem.x_intercept {
            result.scalars.push(ResultScalarEntry {
                key: "XIntercept".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: x_int,
                units: None,
            });
        }
        dems.push((ds.label.as_str(), dem, n_excluded));
    }

    let error_footnote = match lin_spec.deming_error {
        DemingErrorSpec::EqualError => String::from("Orthogonal Deming regression uses equal error variances (lambda = 1.0)."),
        DemingErrorSpec::StandardDeviations { sd_x, sd_y } => {
            format!(
                "Deming regression uses SD_X = {}, SD_Y = {} (variance ratio lambda = {}).",
                format_adaptive_scalar(sd_x, 6),
                format_adaptive_scalar(sd_y, 6),
                format_adaptive_scalar(lambda, 6)
            )
        }
        DemingErrorSpec::VarianceRatio { .. } => {
            format!("Deming regression uses error variance ratio lambda = sigma_X^2 / sigma_Y^2 = {}.", format_adaptive_scalar(lambda, 6))
        }
    };
    let mut tab = TabBuilder::new("deming_summary", "Deming (Model II) Linear Regression", ResultTabKind::MainSummary)
        .headers(dems.iter().map(|(lbl, _, _)| *lbl))
        .row("Slope", dems.iter().map(|(_, d, _)| num_cell(d.slope)))
        .row("Y-intercept", dems.iter().map(|(_, d, _)| num_cell(d.intercept)))
        .row("SE Slope (Jackknife)", dems.iter().map(|(_, d, _)| num_cell(d.se_slope)))
        .row("SE Intercept (Jackknife)", dems.iter().map(|(_, d, _)| num_cell(d.se_intercept)))
        .row(format!("{conf_pct}% CI Slope"), dems.iter().map(|(_, d, _)| ci_cell(d.ci_slope.0, d.ci_slope.1)))
        .row(format!("{conf_pct}% CI Intercept"), dems.iter().map(|(_, d, _)| ci_cell(d.ci_intercept.0, d.ci_intercept.1)))
        .row("Sy.x", dems.iter().map(|(_, d, _)| num_cell(d.sy_x)))
        .row("Variance ratio (lambda)", dems.iter().map(|(_, d, _)| num_cell(d.lambda)))
        .row("X-intercept", dems.iter().map(|(_, d, _)| opt_num_cell(d.x_intercept)))
        .footnotes(["Standard errors computed by Leave-One-Out jackknife.".to_owned(), error_footnote]);
    if has_range {
        append_linear_observation_counts(&mut tab, dems.iter().map(|(_, d, n_excluded)| [d.n, *n_excluded, d.df]));
    }
    result.tabs.push(tab.build());
    append_auc_scalars_and_tab(&mut result, datasets, None);
    accounting.analyzed = dems.iter().map(|(_, d, _)| d.n).sum();
    append_observation_accounting_checklist(&mut result, "Deming regression", &accounting, ignored_non_numeric);
    result.observation_accounting = Some(accounting);
    result.status = ResultStatus::UpToDate;
    Ok(result)
}

fn build_linear_overlay_points(
    points: &[DataPoint],
    slope: f64,
    intercept: f64,
    options: &SimpleLinearOptions,
    extend_x_intercept: Option<f64>,
) -> Result<Vec<CurveSamplePoint>, FitError> {
    let bounds = resolve_linear_grid_bounds(
        points.iter().map(DataPoint::x0),
        options.x_range_filter.unwrap_or_default(),
        options.plot_x_range.unwrap_or_default(),
        extend_x_intercept,
    )?;
    linear_grid(bounds, options.band_grid_points)
        .map(|x| {
            let y = intercept + slope * x;
            if !y.is_finite() {
                return Err(FitError::InvalidParameter { name: "plot_x_range", reason: "plot range produced a non-finite fitted value".to_owned() });
            }
            Ok(CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None })
        })
        .collect()
}

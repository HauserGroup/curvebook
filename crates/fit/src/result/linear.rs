//! Linear and Model II Deming regression result-sheet assembly.
//!
//! Reference: Draper, N. R., & Smith, H. (1998). *Applied Regression Analysis*, 3rd ed. Wiley.
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007).
//! *Numerical Recipes: The Art of Scientific Computing*, 3rd ed. Cambridge University Press.
//! Reference: Working, H. & Hotelling, H. (1929). Applications of the theory of error to the
//! interpretation of trends. *Journal of the American Statistical Association* 24(165A), 73–85.
//! Reference: Dahlberg, G. (1940). *Statistical Methods for Medical and Biological Students*.
//! Reference: Linnet, K. (1990). *Statistics in Medicine* 9(12), 1463–1473.
//! Reference: Bland, J. M. & Altman, D. G. (1996). Measurement error. *BMJ* 313(7059), 744.

use std::collections::BTreeMap;

use curvebook_doc::result_builder::{
    TabBuilder, append_observation_accounting_checklist, bool_cell, ci_cell, count_cell, num_cell, opt_num_cell, p_cell_opt_stars, text_cell,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellValue, ChecklistItem, ChecklistStatus, CiBound, CurveSamplePoint, DataSheet, DemingErrorSpec, FittedCurveOverlay,
    LinearRegressionSpec, ObservationAccounting, ReplicateFitMode, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTabKind,
    SubcolumnMode, TableArchetype, XColumnMode,
};

use curvebook_math::format_adaptive_scalar;
use curvebook_math::sum::NeumaierSum;

use super::auc::append_auc_scalars_and_tab;
use super::{UNDEFINED_R_SQUARED_NOTE, ci_bounds_cell, format_p_eq_or_lt, format_percent_label};
use crate::linear::{
    DemingOptions, DemingRepeatabilityEstimate, InverseIntervalSet, SimpleLinearOptions, SimpleLinearResult, compare_linear_lines_at_alpha,
    deming_regression, deming_regression_from_duplicate_pairs, fit_linear_points, linear_grid, prepare_linear_points, resolve_linear_grid_bounds,
};
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::{
    DataPoint, DatasetSeries, ExtractedFitData, UnknownResponse, collapse_datasets_to_row_means, enforce_summary_mode_matrix, extract_fit_data,
};

fn record_linear_fit_scalars_and_checklist(result: &mut ResultSheet, data_set_index: usize, label: &str, fit: &SimpleLinearResult) {
    result.scalars.push(ResultScalarEntry { key: "Slope".to_owned(), data_set_index: Some(data_set_index), value: fit.slope, units: None });
    result.scalars.push(ResultScalarEntry { key: "YIntercept".to_owned(), data_set_index: Some(data_set_index), value: fit.intercept, units: None });
    if fit.r_squared.is_finite() {
        result.scalars.push(ResultScalarEntry { key: "R2".to_owned(), data_set_index: Some(data_set_index), value: fit.r_squared, units: None });
    }
    if let Some(x_int) = fit.x_intercept {
        result.scalars.push(ResultScalarEntry { key: "XIntercept".to_owned(), data_set_index: Some(data_set_index), value: x_int, units: None });
    }
    if let Some(conc) = fit.standard_addition_concentration {
        result.scalars.push(ResultScalarEntry {
            key: "StandardAdditionConcentration".to_owned(),
            data_set_index: Some(data_set_index),
            value: conc,
            units: None,
        });
    }
    if fit.working_hotelling_bands
        && let Some(mult) = fit.band_critical_multiplier
    {
        result.scalars.push(ResultScalarEntry {
            key: "WorkingHotellingMultiplier".to_owned(),
            data_set_index: Some(data_set_index),
            value: mult,
            units: None,
        });
    }

    let runs = &fit.runs_test;
    result.checklist.push(ChecklistItem {
        assumption: format!("Linearity (Runs test — {label})"),
        status: if runs.deviates_significantly { ChecklistStatus::Warn } else { ChecklistStatus::Info },
        diagnostic_metric: Some(format!("{}, runs = {}", format_p_eq_or_lt(runs.p_too_few_runs), runs.runs)),
        explanation: if runs.deviates_significantly {
            "Points deviate systematically from a straight line (too few runs).".to_owned()
        } else {
            "The runs test did not detect a systematic departure from linearity; this does not confirm that the relationship is linear.".to_owned()
        },
        remediation: None,
    });
    if let Some(lof) = &fit.lack_of_fit {
        result.checklist.push(ChecklistItem {
            assumption: format!("Replicates lack-of-fit ({label})"),
            status: if lof.significant_lack_of_fit { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            diagnostic_metric: Some(format!("F = {}, {}", format_adaptive_scalar(lof.f_stat, 4), format_p_eq_or_lt(lof.p_value))),
            explanation: if lof.significant_lack_of_fit {
                "Scatter around the line significantly exceeds pure replicate variation.".to_owned()
            } else {
                "The test did not detect scatter around the line beyond pure replicate variation; this does not confirm the model.".to_owned()
            },
            remediation: None,
        });
    }
}

fn linear_residual_definition(deming_model_ii: bool) -> curvebook_doc::ResidualDefinition {
    let label = if deming_model_ii { "Deming Model II linear regression" } else { "Ordinary linear regression" };
    curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::PooledRaw, label)
}

fn classify_linear_fit_precision(
    classes: &mut Vec<curvebook_doc::DatasetFitPrecision>,
    data_set_index: usize,
    fit: &SimpleLinearResult,
    has_fixed_point: bool,
    overlay_points: &mut [CurveSamplePoint],
) {
    let k_free = if has_fixed_point { 1_usize } else { 2_usize };
    let is_near_exact_rms = {
        let n_f = fit.residuals.len().max(1) as f64;
        let (res_sc, res_ssq) = curvebook_math::sum::scaled_sum_squares(fit.residuals.iter().map(|r| r.residual));
        let (ref_sc, ref_ssq) = curvebook_math::sum::scaled_sum_squares(fit.residuals.iter().map(|r| r.y));
        let res_rms = if res_sc.is_finite() && res_sc > 0.0 { res_sc * (res_ssq / n_f).sqrt() } else { 0.0 };
        let ref_rms = if ref_sc.is_finite() && ref_sc > 0.0 { ref_sc * (ref_ssq / n_f).sqrt() } else { 0.0 };
        res_rms > 0.0 && ref_rms > 0.0 && res_rms <= 1e-3 * ref_rms
    };
    let class = if fit.n < k_free {
        curvebook_doc::FitPrecisionClass::Underdetermined
    } else if fit.df_residual == 0 {
        curvebook_doc::FitPrecisionClass::SaturatedZeroDf
    } else if fit.sy_x == 0.0 {
        curvebook_doc::FitPrecisionClass::ExactZeroResidual
    } else if is_near_exact_rms {
        curvebook_doc::FitPrecisionClass::NearExactNoisy
    } else {
        curvebook_doc::FitPrecisionClass::PositiveDf
    };
    if !class.supports_bands() {
        for pt in overlay_points {
            pt.ci_lower = None;
            pt.ci_upper = None;
            pt.pred_lower = None;
            pt.pred_upper = None;
        }
    }
    classes.push(curvebook_doc::DatasetFitPrecision::new(data_set_index, class));
}

fn push_linear_precision_footnote(
    tab: &mut TabBuilder,
    checklist: &mut Vec<ChecklistItem>,
    classes: &[curvebook_doc::DatasetFitPrecision],
    fits: &[LinearFitRow],
) {
    let notes: Vec<String> = classes
        .iter()
        .filter_map(|entry| {
            let reason = entry.precision_class.band_suppression_reason()?;
            let lbl = fits.iter().find(|(idx, _, _, _, _)| *idx == entry.data_set_index).map_or("Series", |(_, l, _, _, _)| l.as_str());
            Some(format!("{lbl}: {} — {reason}.", entry.precision_class.label()))
        })
        .collect();
    if !notes.is_empty() {
        let summary = notes.join(" ");
        tab.push_footnote(format!("Fit precision classification: {summary}"));
        checklist.push(ChecklistItem {
            assumption: "Fit precision and uncertainty eligibility".to_owned(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(format!("{} dataset(s) noted", notes.len())),
            explanation: summary,
            remediation: None,
        });
    }
}

/// Execute linear regression (OLS, origin-forced, ANCOVA line comparison, or Model II Deming)
/// and populate a [`ResultSheet`].
pub fn execute_linear_analysis(spec: &AnalysisSpec, lin_spec: &LinearRegressionSpec, sheet: &DataSheet) -> Result<ResultSheet, FitError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::LinearRegression(*lin_spec))?;
    let mut result = ResultSheet::new(spec.clone())?;
    result.residual_definition = Some(linear_residual_definition(lin_spec.deming_model_ii));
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
        working_hotelling_bands: lin_spec.confidence_bands && lin_spec.working_hotelling_bands,
        band_grid_points: segments + 1,
        x_range_filter: x_filter,
        plot_x_range: Some((lin_spec.plot_x_min, lin_spec.plot_x_max)),
        replicate_fit_mode: lin_spec.replicate_fit_mode,
        ..SimpleLinearOptions::default()
    };
    if lin_spec.deming_model_ii {
        return build_deming_result_sheet(
            result,
            DemingSheetContext {
                sheet,
                selected_data_sets: &spec.selected_data_sets,
                datasets: &datasets,
                excluded: &excluded,
                options: &options,
                lin_spec,
                ignored_non_numeric: &ignored_non_numeric,
            },
            accounting,
        );
    }

    let row_means_mode = lin_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly;
    let source_row_titles = super::interp_labels::source_row_titles(sheet);
    type LinearFitEntry = (usize, String, SimpleLinearResult, Vec<LinearUnknownMeta>, Vec<LinearUnknownMeta>);
    let mut fits: Vec<LinearFitEntry> = Vec::with_capacity(datasets.len());
    let mut withheld_row_means_single_rep = false;
    for (ds, n_excluded) in datasets.iter().zip(excluded) {
        let mut opts = options.clone();
        let mut x_meta: Vec<LinearUnknownMeta> = Vec::new();
        let mut y_meta: Vec<LinearUnknownMeta> = Vec::new();
        let mut withhold_pred_flags: Vec<bool> = Vec::new();
        if lin_spec.interpolate_unknowns {
            if row_means_mode {
                let (vals, withhold_flags, meta) = collect_row_means_linear_unknowns(&ds.unknowns_y);
                opts.unknown_y_values = vals;
                withhold_pred_flags = withhold_flags;
                x_meta = meta;
            } else {
                opts.unknown_y_values = ds.unknowns_y.iter().map(|value| value.value()).collect();
                x_meta = ds
                    .unknowns_y
                    .iter()
                    .map(|u| match *u {
                        UnknownResponse::Single((row, _)) => LinearUnknownMeta { row, replicate_subcolumn: None, replicate_mean_count: None },
                        UnknownResponse::Replicate { row, subcol, .. } => {
                            LinearUnknownMeta { row, replicate_subcolumn: Some(subcol), replicate_mean_count: None }
                        }
                    })
                    .collect();
            }
            opts.unknown_x_values = ds.unknowns_x.iter().map(|&(_, x)| x).collect();
            y_meta = ds.unknowns_x.iter().map(|&(row, _)| LinearUnknownMeta { row, replicate_subcolumn: None, replicate_mean_count: None }).collect();
        }
        let mut fit = fit_linear_points(&ds.points, &opts, n_excluded)?;
        for (item, &withhold) in fit.interpolated_x_from_y.iter_mut().zip(withhold_pred_flags.iter()) {
            if withhold {
                item.pred_lower = None;
                item.pred_upper = None;
                withheld_row_means_single_rep = true;
            }
        }
        let extend_x = if opts.extend_line_to_x_intercept { fit.x_intercept } else { None };
        let mut overlay_points = if fit.bands.is_empty() {
            build_linear_overlay_points(&ds.points, fit.slope, fit.intercept, &opts, extend_x)?
        } else {
            std::mem::take(&mut fit.bands)
        };
        classify_linear_fit_precision(
            &mut result.fit_precision_classes,
            ds.data_set_index,
            &fit,
            lin_spec.effective_fixed_point().is_some(),
            &mut overlay_points,
        );
        let obs_x_range = linear_observed_x_range(&ds.points);
        let has_ci = overlay_points.iter().any(|p| p.ci_lower.is_some() && p.ci_upper.is_some());
        let has_pred = overlay_points.iter().any(|p| p.pred_lower.is_some() && p.pred_upper.is_some());
        let band_kind = match (has_ci, has_pred) {
            (true, _) if lin_spec.working_hotelling_bands => Some(curvebook_doc::FitBandKind::SimultaneousWorkingHotelling),
            (true, true) => Some(curvebook_doc::FitBandKind::PointwiseConfidenceAndPrediction),
            (true, false) => Some(curvebook_doc::FitBandKind::PointwiseConfidence),
            (false, true) => Some(curvebook_doc::FitBandKind::PointwisePrediction),
            (false, false) => None,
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
        result.fitted_curve_support.push(curvebook_doc::FittedCurveSupport {
            data_set_index: ds.data_set_index,
            observed_x_range: obs_x_range,
            band_kind,
            extrapolated_midpoints: Vec::new(),
        });
        record_linear_fit_scalars_and_checklist(&mut result, ds.data_set_index, &ds.label, &fit);
        fits.push((ds.data_set_index, ds.label.clone(), fit, x_meta, y_meta));
    }

    let fixed_pt = lin_spec.effective_fixed_point();
    let exact_zero_resid = |f: &SimpleLinearResult| f.df_residual > 0 && f.sy_x.is_finite() && f.sy_x <= 0.0;
    let infer_f_cell = |f: &SimpleLinearResult| {
        if exact_zero_resid(f) || f.df_residual == 0 || !f.f_stat.is_finite() { ResultCell::Empty } else { num_cell(f.f_stat) }
    };
    let infer_p_cell = |f: &SimpleLinearResult| {
        if exact_zero_resid(f) || f.df_residual == 0 || !f.p_value.is_finite() {
            ResultCell::Empty
        } else {
            p_cell_opt_stars(f.p_value, p_fmt, alpha, show_stars)
        }
    };
    // Main summary tab across datasets.
    let conf_pct = format_percent_label(options.confidence_level.percent());
    let mut summary_tab = TabBuilder::new("linear_summary", "Best-Fit Values", ResultTabKind::MainSummary)
        .headers(fits.iter().map(|(_, lbl, _, _, _)| lbl.as_str()))
        .row("Slope", fits.iter().map(|(_, _, f, _, _)| num_cell(f.slope)))
        .row("Y-intercept", fits.iter().map(|(_, _, f, _, _)| num_cell(f.intercept)))
        .row("SE of Slope", fits.iter().map(|(_, _, f, _, _)| num_cell(f.se_slope)))
        .row("SE of Intercept", fits.iter().map(|(_, _, f, _, _)| num_cell(f.se_intercept)))
        .row(
            format!("{conf_pct}% CI Slope"),
            fits.iter().map(|(_, _, f, _, _)| linear_ci_cell(f.sy_x, CiBound::Finite(f.ci_slope.0), CiBound::Finite(f.ci_slope.1))),
        )
        .row("R squared", fits.iter().map(|(_, _, f, _, _)| num_cell(f.r_squared)))
        .row("Sy.x", fits.iter().map(|(_, _, f, _, _)| num_cell(f.sy_x)))
        .row("F", fits.iter().map(|(_, _, f, _, _)| infer_f_cell(f)))
        .row("P value", fits.iter().map(|(_, _, f, _, _)| infer_p_cell(f)))
        .row("Runs test P value", fits.iter().map(|(_, _, f, _, _)| p_cell_opt_stars(f.runs_test.p_too_few_runs, p_fmt, alpha, show_stars)))
        .row("X-intercept", fits.iter().map(|(_, _, f, _, _)| opt_num_cell(f.x_intercept)))
        .row(
            format!("{conf_pct}% CI X-intercept"),
            fits.iter().map(|(_, _, f, _, _)| {
                let (lo, hi) = f.x_intercept_ci.to_ci_bounds();
                linear_ci_cell(f.sy_x, lo, hi)
            }),
        )
        .row(
            format!("{conf_pct}% CI Y-intercept"),
            fits.iter().map(|(_, _, f, _, _)| {
                if fixed_pt.is_some_and(|(x0, _)| x0 == 0.0) {
                    text_cell("Fixed by constraint")
                } else {
                    linear_ci_cell(f.sy_x, CiBound::Finite(f.ci_intercept.0), CiBound::Finite(f.ci_intercept.1))
                }
            }),
        )
        .row("F (DFn, DFd)", fits.iter().map(|(_, _, f, _, _)| text_cell(format!("1, {}", f.df_residual))))
        .row("Equation", fits.iter().map(|(_, _, f, _, _)| text_cell(format_linear_equation(f.slope, f.intercept, fixed_pt))));
    if lin_spec.standard_addition {
        summary_tab
            .push_row("Unknown concentration (-X-intercept)", fits.iter().map(|(_, _, f, _, _)| opt_num_cell(f.standard_addition_concentration)));
        summary_tab.push_row(
            format!("{conf_pct}% CI Unknown concentration"),
            fits.iter().map(|(_, _, f, _, _)| {
                let (lo, hi) = f.standard_addition_ci.unwrap_or(InverseIntervalSet::Undefined).to_ci_bounds();
                linear_ci_cell(f.sy_x, lo, hi)
            }),
        );
    }
    // SC-A4.1/SC-A4.2: Always emit observation counts & residual df regardless of X-range filter.
    append_linear_observation_counts(&mut summary_tab, fits.iter().map(|(_, _, f, _, _)| [f.n, f.n_excluded_by_range, f.df_residual]));
    append_linear_summary_footnotes(&mut summary_tab, &fits, &accounting, fixed_pt, lin_spec);
    push_linear_precision_footnote(&mut summary_tab, &mut result.checklist, &result.fit_precision_classes, &fits);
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

    // Interpolated unknowns tab (carrying source row titles 1:1 through filtering, duplicates, and failures; R39.5 / EW-A01).
    if lin_spec.interpolate_unknowns {
        let all_rows = fits.iter().flat_map(|(_, _, _, xm, ym)| xm.iter().chain(ym.iter()).map(|m| m.row));
        let (has_titles, dup_titles) = super::interp_labels::title_stats(source_row_titles, all_rows);
        let mut headers = Vec::with_capacity(6);
        if has_titles {
            headers.push("Sample / Row Title");
        }
        headers.extend(["Input", "Interpolated", "Mean-Response CI", "Calibration / Prediction Interval", "Direction"]);
        let mut tab = TabBuilder::new("linear_interpolated", "Interpolated Unknowns", ResultTabKind::InterpolatedUnknowns).headers(headers);
        let mut has_rows = false;
        let to_ci_bound = |v: Option<f64>| match v {
            Some(x) if x.is_finite() => CiBound::Finite(x),
            _ => CiBound::Unavailable,
        };
        for (_, lbl, f, x_meta, y_meta) in &fits {
            let mut push_entry = |item: &crate::linear::LinearInterpolation, meta: &LinearUnknownMeta, direction: &str| {
                has_rows = true;
                let fallback = match meta.replicate_mean_count {
                    Some(1) => format!("row {}, single replicate, {direction}={}", meta.row + 1, format_adaptive_scalar(item.input_value, 6)),
                    Some(count) => format!("row {}, mean of {count}, {direction}={}", meta.row + 1, format_adaptive_scalar(item.input_value, 6)),
                    None => format!("{direction}={}", format_adaptive_scalar(item.input_value, 6)),
                };
                let row_lbl = super::interp_labels::row_label(
                    lbl,
                    meta.row,
                    meta.replicate_subcolumn,
                    meta.replicate_mean_count,
                    &fallback,
                    source_row_titles,
                    &dup_titles,
                );
                let failed = !item.estimate.is_finite();
                let est_cell = num_cell(item.estimate);
                let (ci_cell_out, pi_cell_out) = if failed {
                    (ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable), ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable))
                } else {
                    (
                        linear_ci_cell(f.sy_x, item.ci_lower, item.ci_upper),
                        linear_ci_cell(f.sy_x, to_ci_bound(item.pred_lower), to_ci_bound(item.pred_upper)),
                    )
                };
                let mut cells = Vec::with_capacity(6);
                if has_titles {
                    cells.push(text_cell(super::interp_labels::title_cell_text(meta.row, source_row_titles, &dup_titles)));
                }
                cells.extend([num_cell(item.input_value), est_cell, ci_cell_out, pi_cell_out, text_cell(direction)]);
                tab.push_row(row_lbl, cells);
                if failed {
                    tab.push_footnote(format!("{lbl} (row {}, {direction}): interpolation failed (non-finite input or zero slope).", meta.row + 1));
                }
            };
            for (idx, item) in f.interpolated_x_from_y.iter().enumerate() {
                let meta = x_meta.get(idx).copied().unwrap_or(LinearUnknownMeta { row: idx, replicate_subcolumn: None, replicate_mean_count: None });
                push_entry(item, &meta, "X from Y");
            }
            for (idx, item) in f.interpolated_y_from_x.iter().enumerate() {
                let meta = y_meta.get(idx).copied().unwrap_or(LinearUnknownMeta { row: idx, replicate_subcolumn: None, replicate_mean_count: None });
                push_entry(item, &meta, "Y from X");
            }
        }
        if has_rows {
            if row_means_mode {
                tab.push_footnote(
                    "In RowMeansOnly mode, unknown replicate rows are collapsed to unweighted row means (each treated as one row-mean observation matching Sy.x).",
                );
            }
            if withheld_row_means_single_rep {
                tab.push_footnote(
                    "Calibration intervals were withheld for single-replicate unknown rows on multi-replicate tables in RowMeansOnly mode because Sy.x reflects row-mean scatter; switch to IndividualReplicates mode for single-replicate calibration intervals.",
                );
            }
            result.tabs.push(tab.build());
        }
    }

    append_auc_scalars_and_tab(&mut result, &datasets, None);
    let fit_refs: Vec<(&str, &SimpleLinearResult)> = fits.iter().map(|(_, lbl, f, _, _)| (lbl.as_str(), f)).collect();
    let source_rows: Vec<Vec<usize>> = datasets.iter().map(|ds| ds.points.iter().map(|p| p.row).collect()).collect();
    let total_resid_rows = append_linear_residuals_tab(&mut result, &fit_refs, &source_rows);
    result.residual_definition = Some(linear_residual_definition(false).with_qq_reference_line_for_n(total_resid_rows));
    accounting.analyzed = fits.iter().map(|(_, _, f, _, _)| f.n).sum();
    append_observation_accounting_checklist(&mut result, "Linear regression", &accounting, &ignored_non_numeric);
    result.observation_accounting = Some(accounting);
    result.status = ResultStatus::UpToDate;
    Ok(result)
}

type LinearFitRow = (usize, String, SimpleLinearResult, Vec<LinearUnknownMeta>, Vec<LinearUnknownMeta>);

fn append_linear_summary_footnotes(
    summary_tab: &mut TabBuilder,
    fits: &[LinearFitRow],
    accounting: &ObservationAccounting,
    fixed_pt: Option<(f64, f64)>,
    lin_spec: &LinearRegressionSpec,
) {
    let total_missing = accounting.omitted_missing.saturating_add(accounting.ignored_non_numeric_cells);
    if accounting.excluded_cells > 0 || total_missing > 0 {
        summary_tab.push_footnote(format!(
            "Observations: {} user-excluded cell(s), {} omitted/missing or non-numeric cell(s), {} excluded by X range filter.",
            accounting.excluded_cells, total_missing, accounting.omitted_out_of_range
        ));
    }
    if fits.iter().any(|(_, _, f, _, _)| f.df_residual > 0 && f.sy_x.is_finite() && f.sy_x <= 0.0) {
        summary_tab.push_footnote("Exact fit (zero residual variance): inferential SE, CI, and F-test unavailable.");
    }
    if let Some((x0, y0)) = fixed_pt {
        let label = if x0 == 0.0 && y0 == 0.0 {
            String::from("Intercept constrained through the origin (0, 0); Y-intercept CI is fixed by constraint.")
        } else if x0 == 0.0 {
            format!("Line constrained through fixed point (0, {}); Y-intercept CI is fixed by constraint.", format_adaptive_scalar(y0, 6))
        } else {
            format!("Line constrained through fixed point ({}, {}).", format_adaptive_scalar(x0, 6), format_adaptive_scalar(y0, 6))
        };
        summary_tab.push_footnote(label);
    }
    if fits.iter().any(|(_, _, f, _, _)| f.r_squared.is_nan()) {
        summary_tab.push_footnote(UNDEFINED_R_SQUARED_NOTE);
    }
    if lin_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        summary_tab.push_footnote("Replicates within each row were collapsed to unweighted row means (1 observation per row).");
    }
    if lin_spec.confidence_bands && lin_spec.working_hotelling_bands {
        if fixed_pt.is_some() {
            summary_tab.push_footnote(
                "Simultaneous confidence bands under a fixed-point constraint (1 free parameter) use sqrt(F_{1-alpha; 1, n-1}) = t_{1-alpha/2; n-1}.",
            );
        } else {
            summary_tab.push_footnote(
                "Simultaneous confidence bands use the Working-Hotelling (1929) multiplier sqrt(2 * F_{1-alpha; 2, n-2}) * SE(y_hat(x)).",
            );
        }
    }
}

fn format_linear_equation(slope: f64, intercept: f64, fixed_pt: Option<(f64, f64)>) -> String {
    let b1 = format_adaptive_scalar(slope, 6);
    match fixed_pt {
        Some((0.0, 0.0)) => format!("Y = {b1}*X"),
        Some((x0, y0)) => format!("Y - {} = {b1}*(X - {})", format_adaptive_scalar(y0, 6), format_adaptive_scalar(x0, 6)),
        None if intercept >= 0.0 => format!("Y = {b1}*X + {}", format_adaptive_scalar(intercept, 6)),
        None => format!("Y = {b1}*X - {}", format_adaptive_scalar(intercept.abs(), 6)),
    }
}

/// Omit zero-width or zero-residual confidence/prediction intervals on sheet tabs while keeping
/// the underlying exact-fit [`InverseIntervalSet`] contract intact.
fn linear_ci_cell(sy_x: f64, lower: CiBound, upper: CiBound) -> ResultCell {
    let zero_resid = !sy_x.is_finite() || sy_x <= 0.0;
    let degenerate_finite = matches!((lower, upper), (CiBound::Finite(lo), CiBound::Finite(hi)) if !lo.is_finite() || !hi.is_finite() || lo >= hi);
    if zero_resid || degenerate_finite { ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable) } else { ci_bounds_cell(lower, upper) }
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

#[derive(Debug, Clone, Copy)]
struct LinearUnknownMeta {
    row: usize,
    replicate_subcolumn: Option<usize>,
    replicate_mean_count: Option<usize>,
}

fn collect_row_means_linear_unknowns(unknowns: &[UnknownResponse]) -> (Vec<f64>, Vec<bool>, Vec<LinearUnknownMeta>) {
    let mut values = Vec::new();
    let mut withhold_pred = Vec::new();
    let mut meta = Vec::new();
    let mut by_row: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for &resp in unknowns {
        match resp {
            UnknownResponse::Replicate { row, value, .. } => by_row.entry(row).or_default().push(value),
            UnknownResponse::Single((row, value)) => {
                values.push(value);
                withhold_pred.push(false);
                meta.push(LinearUnknownMeta { row, replicate_subcolumn: None, replicate_mean_count: None });
            }
        }
    }
    for (row, reps) in by_row {
        let count = reps.len();
        if count == 0 {
            continue;
        }
        let mut sum = NeumaierSum::new();
        for v in reps {
            sum.add(v / (count as f64));
        }
        let mean_y = sum.total();
        values.push(mean_y);
        withhold_pred.push(count == 1);
        meta.push(LinearUnknownMeta { row, replicate_subcolumn: None, replicate_mean_count: Some(count) });
    }
    (values, withhold_pred, meta)
}

struct DemingDuplicateDataset {
    data_set_index: usize,
    label: String,
    x_pairs: Vec<(f64, f64)>,
    y_pairs: Vec<(f64, f64)>,
    mean_points: Vec<DataPoint>,
    excluded_by_range: usize,
    omitted_excluded: usize,
    omitted_non_numeric: usize,
    omitted_invalid: usize,
    omitted_missing: usize,
}

fn extract_deming_duplicate_datasets(
    sheet: &DataSheet,
    selected_data_sets: &[usize],
    x_filter: Option<(Option<f64>, Option<f64>)>,
) -> Result<Vec<DemingDuplicateDataset>, FitError> {
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Err(FitError::InvalidParameter {
            name: "deming_error_from_duplicates",
            reason: String::from("estimating Deming repeatability SD from duplicate pairs requires an XY table"),
        });
    };
    let x_is_dup = matches!(xy.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) });
    let y_is_dup = xy.y_subcolumn_mode == SubcolumnMode::RawReplicates(2);
    if !x_is_dup || !y_is_dup {
        return Err(FitError::InvalidParameter {
            name: "deming_error_from_duplicates",
            reason: String::from("estimating Deming repeatability SD from duplicate pairs requires RawReplicates(2) subcolumns on both X and Y"),
        });
    }
    if let Some((min, max)) = x_filter
        && (min.into_iter().chain(max).any(|x| !x.is_finite()) || matches!((min, max), (Some(a), Some(b)) if a > b))
    {
        return Err(FitError::InvalidParameter { name: "x_range_filter", reason: String::from("X bounds must be finite and ordered") });
    }
    let indices: Vec<usize> = if selected_data_sets.is_empty() { (0..xy.data_sets.len()).collect() } else { selected_data_sets.to_vec() };
    let mut out = Vec::with_capacity(indices.len());
    for ds_idx in indices {
        let Some(ds) = xy.data_sets.get(ds_idx) else {
            return Err(FitError::InvalidParameter { name: "selected_data_sets", reason: format!("dataset index {ds_idx} out of range") });
        };
        let mut x_pairs = Vec::new();
        let mut y_pairs = Vec::new();
        let mut mean_points = Vec::new();
        let mut excluded_by_range = 0_usize;
        let mut omitted_excluded = 0_usize;
        let mut omitted_non_numeric = 0_usize;
        let mut omitted_invalid = 0_usize;
        let mut omitted_missing = 0_usize;
        for r in 0..xy.row_count() {
            let Some([cx0, cx1, ..]) = xy.x_cells.get(r).map(Vec::as_slice) else {
                continue;
            };
            let Some([cy0, cy1, ..]) = ds.cells.get(r).map(Vec::as_slice) else {
                continue;
            };
            let cells = [cx0, cx1, cy0, cy1];
            if cells.iter().all(|c| !c.excluded && matches!(c.value, CellValue::Empty)) {
                continue;
            }
            let (Some(x0), Some(x1), Some(y0), Some(y1)) = (cx0.active_number(), cx1.active_number(), cy0.active_number(), cy1.active_number())
            else {
                if cells.iter().any(|c| c.excluded) {
                    omitted_excluded += 1;
                } else if cells.iter().any(|c| !matches!(c.value, CellValue::Empty) && c.active_number().is_none()) {
                    omitted_non_numeric += 1;
                } else {
                    omitted_missing += 1;
                }
                continue;
            };
            let x_mean = x0 + 0.5 * (x1 - x0);
            let y_mean = y0 + 0.5 * (y1 - y0);
            if !x_mean.is_finite() || !y_mean.is_finite() {
                omitted_invalid += 1;
                continue;
            }
            if let Some((min, max)) = x_filter
                && (min.is_some_and(|lo| x_mean < lo) || max.is_some_and(|hi| x_mean > hi))
            {
                excluded_by_range += 1;
                continue;
            }
            x_pairs.push((x0, x1));
            y_pairs.push((y0, y1));
            mean_points.push(DataPoint::xy(x_mean, y_mean));
        }
        out.push(DemingDuplicateDataset {
            data_set_index: ds_idx,
            label: ds.title.clone(),
            x_pairs,
            y_pairs,
            mean_points,
            excluded_by_range,
            omitted_excluded,
            omitted_non_numeric,
            omitted_invalid,
            omitted_missing,
        });
    }
    if out.is_empty() {
        return Err(FitError::EmptyInput);
    }
    Ok(out)
}

struct DemingSheetContext<'a> {
    sheet: &'a DataSheet,
    selected_data_sets: &'a [usize],
    datasets: &'a [DatasetSeries],
    excluded: &'a [usize],
    options: &'a SimpleLinearOptions,
    lin_spec: &'a LinearRegressionSpec,
    ignored_non_numeric: &'a [(String, usize)],
}

fn build_deming_result_sheet(
    mut result: ResultSheet,
    ctx: DemingSheetContext<'_>,
    mut accounting: ObservationAccounting,
) -> Result<ResultSheet, FitError> {
    let DemingSheetContext { sheet, selected_data_sets, datasets, excluded, options, lin_spec, ignored_non_numeric } = ctx;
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
    let mut dems: Vec<(String, crate::linear::DemingResult, usize, Option<DemingRepeatabilityEstimate>)> = Vec::with_capacity(datasets.len());
    let has_range = options.x_range_filter.is_some();
    let conf_pct = format_percent_label(options.confidence_level.percent());

    let mut fitted_dup_datasets: Vec<DatasetSeries> = Vec::new();
    if lin_spec.deming_error_from_duplicates {
        let dup_sets = extract_deming_duplicate_datasets(sheet, selected_data_sets, options.x_range_filter)?;
        accounting.omitted_excluded = dup_sets.iter().map(|d| d.omitted_excluded).sum();
        accounting.omitted_non_numeric = dup_sets.iter().map(|d| d.omitted_non_numeric).sum();
        accounting.omitted_invalid = dup_sets.iter().map(|d| d.omitted_invalid).sum();
        accounting.omitted_missing = dup_sets.iter().map(|d| d.omitted_missing).sum();
        accounting.omitted_out_of_range = dup_sets.iter().map(|d| d.excluded_by_range).sum();
        for ds in dup_sets {
            let res = deming_regression_from_duplicate_pairs(&ds.x_pairs, &ds.y_pairs, options.confidence_level)?;
            let extend_x = if lin_spec.extend_line_to_x_intercept { res.deming.x_intercept } else { None };
            let obs_x_range = linear_observed_x_range(&ds.mean_points);
            result.fitted_curves.push(FittedCurveOverlay {
                data_set_index: ds.data_set_index,
                equation_id: "straight_line".to_owned(),
                converged: true,
                ambiguous: false,
                points: build_linear_overlay_points(&ds.mean_points, res.deming.slope, res.deming.intercept, options, extend_x)?,
            });
            result.fitted_curve_support.push(curvebook_doc::FittedCurveSupport {
                data_set_index: ds.data_set_index,
                observed_x_range: obs_x_range,
                band_kind: None,
                extrapolated_midpoints: Vec::new(),
            });
            fitted_dup_datasets.push(DatasetSeries {
                data_set_index: ds.data_set_index,
                label: ds.label.clone(),
                points: ds.mean_points,
                unknowns_y: Vec::new(),
                unknowns_x: Vec::new(),
                is_pre_summarized: false,
                column_title_value: None,
            });
            result.scalars.push(ResultScalarEntry {
                key: "Slope".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: res.deming.slope,
                units: None,
            });
            result.scalars.push(ResultScalarEntry {
                key: "YIntercept".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: res.deming.intercept,
                units: None,
            });
            result.scalars.push(ResultScalarEntry {
                key: "DemingRepeatabilitySdX".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: res.repeatability.sd_x,
                units: None,
            });
            result.scalars.push(ResultScalarEntry {
                key: "DemingRepeatabilitySdY".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: res.repeatability.sd_y,
                units: None,
            });
            result.scalars.push(ResultScalarEntry {
                key: "DemingLambda".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: res.repeatability.lambda,
                units: None,
            });
            result.scalars.push(ResultScalarEntry {
                key: "DemingDuplicatePairs".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: res.repeatability.n_x_pairs as f64,
                units: None,
            });
            if let Some(x_int) = res.deming.x_intercept {
                result.scalars.push(ResultScalarEntry {
                    key: "XIntercept".to_owned(),
                    data_set_index: Some(ds.data_set_index),
                    value: x_int,
                    units: None,
                });
            }
            result.checklist.push(ChecklistItem {
                assumption: format!("Deming duplicate-pair repeatability ({})", ds.label),
                status: ChecklistStatus::Info,
                diagnostic_metric: Some(format!(
                    "m = {} pairs, SD_X = {}, SD_Y = {}, lambda = {}",
                    res.repeatability.n_x_pairs,
                    format_adaptive_scalar(res.repeatability.sd_x, 5),
                    format_adaptive_scalar(res.repeatability.sd_y, 5),
                    format_adaptive_scalar(res.repeatability.lambda, 5),
                )),
                explanation: "Within-method repeatability SDs were estimated from duplicate pairs via Dahlberg's formula and used to set lambda = SD_X^2 / SD_Y^2 on specimen duplicate means.".to_owned(),
                remediation: None,
            });
            dems.push((ds.label, res.deming, ds.excluded_by_range, Some(res.repeatability)));
        }
    } else {
        let lambda = lin_spec.deming_error.resolved_lambda().ok_or_else(|| FitError::InvalidParameter {
            name: "deming_error",
            reason: String::from("Deming error SDs and variance ratio lambda must be finite and > 0"),
        })?;
        let opts = DemingOptions { variance_ratio_lambda: lambda, confidence_level: options.confidence_level };
        for (ds, &n_excluded) in datasets.iter().zip(excluded) {
            if ds.is_pre_summarized {
                return Err(FitError::RequiresRawReplicates { analysis: "Deming (Model II) linear regression" });
            }
            let dem = deming_regression(&ds.points, &opts)?;
            let extend_x = if lin_spec.extend_line_to_x_intercept { dem.x_intercept } else { None };
            let obs_x_range = linear_observed_x_range(&ds.points);
            result.fitted_curves.push(FittedCurveOverlay {
                data_set_index: ds.data_set_index,
                equation_id: "straight_line".to_owned(),
                converged: true,
                ambiguous: false,
                points: build_linear_overlay_points(&ds.points, dem.slope, dem.intercept, options, extend_x)?,
            });
            result.fitted_curve_support.push(curvebook_doc::FittedCurveSupport {
                data_set_index: ds.data_set_index,
                observed_x_range: obs_x_range,
                band_kind: None,
                extrapolated_midpoints: Vec::new(),
            });
            result.scalars.push(ResultScalarEntry {
                key: "Slope".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: dem.slope,
                units: None,
            });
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
            dems.push((ds.label.clone(), dem, n_excluded, None));
        }
    }

    let error_footnote = if lin_spec.deming_error_from_duplicates {
        String::from(
            "Deming regression estimated within-method repeatability SDs from duplicate replicate pairs via Dahlberg's formula (Dahlberg 1940; Linnet 1990; Bland & Altman 1996) and fitted specimen duplicate means.",
        )
    } else {
        let lambda = dems.first().map_or(1.0, |(_, d, _, _)| d.lambda);
        match lin_spec.deming_error {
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
        }
    };
    let mut tab = TabBuilder::new("deming_summary", "Deming (Model II) Linear Regression", ResultTabKind::MainSummary)
        .headers(dems.iter().map(|(lbl, _, _, _)| lbl.as_str()))
        .row("Slope", dems.iter().map(|(_, d, _, _)| num_cell(d.slope)))
        .row("Y-intercept", dems.iter().map(|(_, d, _, _)| num_cell(d.intercept)))
        .row("SE Slope (Jackknife)", dems.iter().map(|(_, d, _, _)| num_cell(d.se_slope)))
        .row("SE Intercept (Jackknife)", dems.iter().map(|(_, d, _, _)| num_cell(d.se_intercept)))
        .row(format!("{conf_pct}% CI Slope"), dems.iter().map(|(_, d, _, _)| ci_cell(d.ci_slope.0, d.ci_slope.1)))
        .row(format!("{conf_pct}% CI Intercept"), dems.iter().map(|(_, d, _, _)| ci_cell(d.ci_intercept.0, d.ci_intercept.1)))
        .row("Sy.x", dems.iter().map(|(_, d, _, _)| num_cell(d.sy_x)))
        .row("Variance ratio (lambda)", dems.iter().map(|(_, d, _, _)| num_cell(d.lambda)))
        .row("X-intercept", dems.iter().map(|(_, d, _, _)| opt_num_cell(d.x_intercept)))
        .footnotes(["Standard errors computed by Leave-One-Out jackknife.".to_owned(), error_footnote]);
    if lin_spec.deming_error_from_duplicates {
        tab.push_row("Repeatability SD (X, Dahlberg)", dems.iter().map(|(_, _, _, rep)| opt_num_cell(rep.map(|r| r.sd_x))))
            .push_row("Repeatability SD (Y, Dahlberg)", dems.iter().map(|(_, _, _, rep)| opt_num_cell(rep.map(|r| r.sd_y))))
            .push_row("Duplicate pairs (m)", dems.iter().map(|(_, _, _, rep)| count_cell(rep.map_or(0, |r| r.n_x_pairs))));
    }
    if has_range {
        append_linear_observation_counts(&mut tab, dems.iter().map(|(_, d, n_excluded, _)| [d.n, *n_excluded, d.df]));
    }
    result.tabs.push(tab.build());
    let auc_datasets = if lin_spec.deming_error_from_duplicates { fitted_dup_datasets.as_slice() } else { datasets };
    append_auc_scalars_and_tab(&mut result, auc_datasets, None);
    accounting.analyzed = dems.iter().map(|(_, d, _, _)| d.n).sum();
    append_observation_accounting_checklist(&mut result, "Deming regression", &accounting, ignored_non_numeric);
    result.observation_accounting = Some(accounting);
    result.status = ResultStatus::UpToDate;
    Ok(result)
}

fn linear_observed_x_range(points: &[DataPoint]) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in points {
        let x = p.x0();
        if x.is_finite() {
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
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

/// Emit canonical `linear_residuals` tab (`SC-A5.2`–`SC-A5.5`) with Blom (1958) expected normal
/// quantiles assigned via deterministic stable sort `(residual, observation order)`.
/// `source_rows` holds the zero-based table row of each observation, per fit.
fn append_linear_residuals_tab(result: &mut ResultSheet, fits: &[(&str, &SimpleLinearResult)], source_rows: &[Vec<usize>]) -> usize {
    let total_rows: usize = fits.iter().map(|(_, f)| f.residuals.len()).sum();
    if total_rows == 0 {
        return 0;
    }
    let mut finite_order: Vec<(usize, f64)> = Vec::with_capacity(total_rows);
    let mut scan_idx = 0_usize;
    for (_, f) in fits {
        for r in &f.residuals {
            if r.residual.is_finite() {
                finite_order.push((scan_idx, r.residual));
            }
            scan_idx += 1;
        }
    }
    finite_order.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let mut qq_quantiles = vec![f64::NAN; total_rows];
    let n_finite = finite_order.len();
    if n_finite > 0 {
        let denom = (n_finite as f64) + 0.25;
        for (rank, &(orig_idx, _)) in finite_order.iter().enumerate() {
            let p = ((rank as f64) + 0.625) / denom;
            if let Some(slot) = qq_quantiles.get_mut(orig_idx) {
                *slot = curvebook_math::dist::norm_ppf(p).unwrap_or(f64::NAN);
            }
        }
    }

    let multi_ds = fits.len() > 1;
    let mut headers = vec!["Observed", "Predicted", "Residual", "Absolute residual", "Row", "Expected normal quantile", "X"];
    if multi_ds {
        headers.push("Data Set");
    }
    let mut tab = TabBuilder::new("linear_residuals", "Residuals", ResultTabKind::Residuals).headers(headers);
    let mut flat_idx = 0_usize;
    for (ds_pos, (lbl, f)) in fits.iter().enumerate() {
        for (i, r) in f.residuals.iter().enumerate() {
            let obs = i + 1;
            let table_row = source_rows.get(ds_pos).and_then(|rows| rows.get(i)).map_or(obs, |row| row + 1);
            let row_lbl = if multi_ds { format!("{lbl} #{obs}") } else { format!("Obs {obs}") };
            let abs_res = if r.residual.is_finite() { r.residual.abs() } else { f64::NAN };
            let qq = qq_quantiles.get(flat_idx).copied().unwrap_or(f64::NAN);
            let mut cells = vec![
                num_cell(r.y),
                num_cell(r.predicted),
                num_cell(r.residual),
                num_cell(abs_res),
                count_cell(table_row),
                num_cell(qq),
                num_cell(r.x),
            ];
            if multi_ds {
                cells.push(text_cell(*lbl));
            }
            tab.push_row(row_lbl, cells);
            flat_idx += 1;
        }
    }
    let line_note = match curvebook_doc::ResidualKind::PooledRaw.default_qq_reference_line(n_finite) {
        Some(mode) => format!("Default Residual Normal Q-Q reference line: {}.", mode.label()),
        None => String::from("Default Residual Normal Q-Q reference line omitted (fewer than 3 residuals)."),
    };
    tab.push_footnote(format!(
        "Residual definition: {}. Expected normal quantiles use Blom (1958) plotting positions p_i = (i - 0.375) / (n + 0.25) with deterministic stable sorting for ties. {line_note}",
        curvebook_doc::ResidualKind::PooledRaw.label(),
    ));
    result.tabs.push(tab.build());
    total_rows
}

#[cfg(test)]
mod tests {
    use super::execute_linear_analysis;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, LinearRegressionSpec, QqReferenceLineMode, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    fn make_xy(name: &str, series: &[(&str, &[(f64, f64)])]) -> Result<DataSheet, Box<dyn std::error::Error>> {
        let rows = series.iter().map(|(_, pts)| pts.len()).max().unwrap_or(0);
        let mut xy = XyTable::new(SubcolumnMode::Single, series.len(), rows)?;
        for (c, (title, pts)) in series.iter().enumerate() {
            xy.data_sets[c].title = (*title).to_owned();
            for (r, &(x, y)) in pts.iter().enumerate() {
                xy.set_x_cell(r, Cell::number(x))?;
                xy.data_sets[c].cells[r][0] = Cell::number(y);
            }
        }
        Ok(DataSheet::new(SheetId::new(name), name, TableArchetype::Xy(xy))?)
    }

    /// `CB-2137`: "Row" is the row in the table, also after blank or filtered rows.
    #[test]
    fn residual_rows_name_the_table_row() -> Result<(), Box<dyn std::error::Error>> {
        let mut ds = make_xy("lin-gap", &[("A", &[(1.0, 2.1), (2.0, 0.0), (3.0, 6.2), (4.0, 7.9), (0.0, 0.3), (6.0, 12.1)])])?;
        if let TableArchetype::Xy(xy) = &mut ds.archetype {
            xy.data_sets[0].cells[1][0] = Cell::empty();
        }
        for (x_range_filter, expected) in [(None, vec![1, 3, 4, 5, 6]), (Some((Some(0.5), None)), vec![1, 3, 4, 6])] {
            let lin = LinearRegressionSpec { x_range_filter, ..LinearRegressionSpec::default() };
            let spec = AnalysisSpec::new(SheetId::new("r-gap"), ds.id.clone(), AnalysisKind::LinearRegression(lin))?;
            let coords = execute_linear_analysis(&spec, &lin, &ds)?.diagnostic_coordinates().ok_or("missing coordinates")?;
            assert_eq!(coords.rows.iter().map(|r| r.row_order).collect::<Vec<_>>(), expected);
        }
        Ok(())
    }

    #[test]
    fn linear_regression_exposes_bound_diagnostic_coordinates_and_edges() -> Result<(), Box<dyn std::error::Error>> {
        // 1. Noisy linear fit with negative & positive residuals bound to result identity.
        let ds = make_xy("lin-noisy", &[("A", &[(1.0, 2.2), (2.0, 3.7), (3.0, 6.4), (4.0, 7.6), (5.0, 10.1)])])?;
        let spec = AnalysisSpec::new(SheetId::new("r-lin"), ds.id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
        let rs = execute_linear_analysis(&spec, &LinearRegressionSpec::default(), &ds)?;
        let coords = rs.diagnostic_coordinates().ok_or("missing diagnostic_coordinates")?;
        assert_eq!(coords.result_sheet_id, rs.id);
        assert_eq!(coords.source_sheet_id.as_ref(), Some(&ds.id));
        assert_eq!(coords.tab_id, "linear_residuals");
        assert_eq!(coords.qq_reference_line, Some(QqReferenceLineMode::QuartileLine));
        assert!(coords.actual_vs_predicted_identity_line);
        assert!(!coords.constant_predicted);
        assert!(!coords.zero_residual_variance);
        assert_eq!(coords.omitted_row_count, 0);
        assert_eq!(coords.actual_vs_predicted_points().len(), 5);
        assert_eq!(coords.homoscedasticity_points().len(), 5);
        assert_eq!(coords.normal_qq_points().len(), 5);
        assert!(coords.rows.iter().any(|r| r.residual.is_some_and(|v| v < 0.0)));
        assert!(coords.rows.iter().all(|r| r.abs_residual == r.residual.map(f64::abs)));

        // 2. Constant response -> constant_predicted == true & zero_residual_variance == true.
        let ds_const = make_xy("lin-const", &[("C", &[(1.0, 5.0), (2.0, 5.0), (3.0, 5.0), (4.0, 5.0)])])?;
        let spec_const =
            AnalysisSpec::new(SheetId::new("r-const"), ds_const.id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
        let rs_const = execute_linear_analysis(&spec_const, &LinearRegressionSpec::default(), &ds_const)?;
        let cc = rs_const.diagnostic_coordinates().ok_or("missing const coords")?;
        assert!(cc.constant_predicted);
        assert!(cc.zero_residual_variance);
        assert!(cc.homoscedasticity_points().iter().all(|&(_, m)| m == 0.0));

        // 3. Multi-dataset fit populates Data Set labels without losing row alignment.
        let ds_multi = make_xy("lin-multi", &[("D1", &[(1.0, 2.0), (2.0, 4.1), (3.0, 5.9)]), ("D2", &[(1.0, 10.0), (2.0, 12.2), (3.0, 13.8)])])?;
        let spec_m =
            AnalysisSpec::new(SheetId::new("r-multi"), ds_multi.id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
        let rs_m = execute_linear_analysis(&spec_m, &LinearRegressionSpec::default(), &ds_multi)?;
        let cm = rs_m.diagnostic_coordinates().ok_or("missing multi coords")?;
        assert_eq!(cm.rows.len(), 6);
        assert_eq!(cm.rows.iter().filter(|r| r.data_set_label.as_deref() == Some("D1")).count(), 3);
        assert_eq!(cm.rows.iter().filter(|r| r.data_set_label.as_deref() == Some("D2")).count(), 3);
        Ok(())
    }
}

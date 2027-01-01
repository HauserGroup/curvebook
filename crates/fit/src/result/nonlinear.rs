//! Nonlinear regression preparation, execution, and result-sheet orchestration.
//!
//! Reference: Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. Marcel Dekker.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::result_builder::append_observation_accounting_checklist;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, ErrorCode, FitMethod,
    ModelComparisonQuestion, NonlinearFitSpec, ObservationAccounting, OutlierHandling, ParameterScope, ReplicateFitMode, ResultScalarEntry,
    ResultSheet, ResultStatus, SourceCellId,
};
use curvebook_math::PValueFormat;

use super::auc::append_auc_scalars_and_tab;
use super::aux_tabs::{
    append_cleaned_data_tab_and_analyzable_sheet, append_comparison_tab, append_nonlinear_covariance_tab, append_nonlinear_interpolated_tab,
    append_nonlinear_outliers_tab, append_nonlinear_residuals_tab, append_parameter_contrasts_tab, append_parameter_summary_tab_and_data,
};
use super::checklist::{
    append_effective_dose_definition_check, append_fit_precision_classes_and_disclosure, append_midpoint_extrapolation_checks,
    append_nonlinear_checklist, append_sebaugh_plateau_checks, expand_row_outlier_subcolumns,
};
use super::scale_checks::{append_log_x_scale_warning_check, detect_log_x_scale_mismatch_datasets};
use super::tabs::{append_nonlinear_gof_tab, append_nonlinear_parameter_tab, nonlinear_uses_weighted_objective, validate_fit_flag_rules};
use crate::distribution_plot::{evaluate_theoretical_distribution, populate_distribution_plot_result};
use crate::solver::{
    CurveParameterContrastReport, HorizontalLineComparisonReport, ModelComparisonQuestionRequest, NonlinearFitResult, SolverConfig,
    compare_models_question_cancellable, compare_vs_horizontal_line, compute_curve_parameter_contrasts_cancellable, evaluate_fit_flags,
    find_param_index, fit_nonlinear, fit_nonlinear_cancellable,
};
use curvebook_fit_models::dsl::CompiledDslModel;
use curvebook_fit_models::error::{FitError, FitStatus};
use curvebook_fit_models::library::{ParametricModel, get_builtin_model};
use curvebook_fit_models::types::{
    DatasetSeries, HookContext, collapse_datasets_to_row_means, collapse_datasets_to_row_means_preserving_n, enforce_summary_mode_matrix,
    extract_fit_data, filter_datasets_by_range,
};

/// Name of the control group of `contrasts` when none of `datasets` is its curve.
fn absent_control_group(
    spec: &AnalysisSpec,
    nl_spec: &NonlinearFitSpec,
    sheet: &DataSheet,
    contrasts: &CurveParameterContrastSpec,
    datasets: &[DatasetSeries],
) -> Option<String> {
    let CurveContrastFamily::VsControl { control_dataset_index } = contrasts.family else {
        return None;
    };
    if datasets.iter().any(|d| d.data_set_index == control_dataset_index) {
        return None;
    }
    if let Some(label) = spec.level_numbering.first().and_then(|n| n.label(control_dataset_index))
        && !label.trim().is_empty()
    {
        return Some(label);
    }
    match &sheet.archetype {
        curvebook_doc::TableArchetype::Xy(xy) => {
            if let Some(col) = xy.data_sets.get(control_dataset_index) {
                let title = col.title.trim();
                return Some(if title.is_empty() { format!("Column {}", control_dataset_index + 1) } else { title.to_owned() });
            }
        }
        curvebook_doc::TableArchetype::Grouped(g) => {
            if let Some(col) = g.data_sets.get(control_dataset_index) {
                let title = col.title.trim();
                return Some(if title.is_empty() { format!("Column {}", control_dataset_index + 1) } else { title.to_owned() });
            }
        }
        curvebook_doc::TableArchetype::MultipleVariables(mv) if nl_spec.mv_group_columns.is_empty() => {
            let y_cols = nl_spec.effective_mv_y_columns();
            if let Some(&col_idx) = y_cols.get(control_dataset_index)
                && let Some(var) = mv.variables.get(col_idx)
            {
                let title = var.title.trim();
                return Some(if title.is_empty() { format!("Column {}", col_idx + 1) } else { title.to_owned() });
            }
        }
        _ => {}
    }
    Some(format!("dataset {}", control_dataset_index + 1))
}

fn record_excluded_control_contrast_warning(result: &mut ResultSheet, group: &str) {
    let explanation = format!(
        "Pairwise parameter contrasts against control group `{group}` were omitted because `{group}` has no active observations in this analysis (excluded or empty); the fitted curves for the remaining group(s) remain valid."
    );
    let footnote = format!("Warning: {explanation}");
    for tab in result.tabs.iter_mut() {
        if matches!(tab.id.as_str(), "nonlinear_parameters" | "nonlinear_gof") {
            tab.footnotes.push(footnote.clone());
        }
    }
    result.checklist.push(ChecklistItem {
        assumption: "Parameter contrasts (excluded control)".to_owned(),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(format!("Control `{group}` excluded; contrasts omitted")),
        explanation,
        remediation: None,
    });
}

struct ContrastRunCtx<'a> {
    spec: &'a AnalysisSpec,
    nl_spec: &'a NonlinearFitSpec,
    sheet: &'a DataSheet,
    model: &'a dyn ParametricModel,
    datasets: &'a [DatasetSeries],
    hooks: &'a HookContext<'a>,
    config: &'a SolverConfig,
    effective_comp: Option<&'a (curvebook_doc::ModelComparisonMethod, ModelComparisonQuestion)>,
    cancelled: Option<&'a AtomicBool>,
}

fn compute_and_append_parameter_contrasts(
    result: &mut ResultSheet,
    ctx: &ContrastRunCtx<'_>,
) -> Result<Option<CurveParameterContrastReport>, FitError> {
    let is_curve_comparison = matches!(
        ctx.effective_comp,
        Some((_, ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { .. } | ModelComparisonQuestion::SingleGlobalCurveVsSeparate))
    );
    if let Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index }, .. }) =
        ctx.nl_spec.parameter_contrasts.as_ref()
        && *control_dataset_index > curvebook_doc::MAX_DATA_SETS
    {
        return Err(FitError::InvalidParameter {
            name: "control_dataset_index",
            reason: String::from("control dataset was deleted or invalidated by an earlier table edit or conversion"),
        });
    }
    if let Some(group) =
        ctx.nl_spec.parameter_contrasts.as_ref().and_then(|c| absent_control_group(ctx.spec, ctx.nl_spec, ctx.sheet, c, ctx.datasets))
    {
        record_excluded_control_contrast_warning(result, &group);
        return Ok(None);
    }
    if ctx.datasets.len() < 2 || (ctx.nl_spec.parameter_contrasts.is_none() && !is_curve_comparison) {
        return Ok(None);
    }
    let contrast_spec = ctx.nl_spec.parameter_contrasts.clone().unwrap_or_else(|| CurveParameterContrastSpec {
        prefer_profile_ci: ctx.nl_spec.profile_likelihood_ci,
        ..CurveParameterContrastSpec::default()
    });
    let (contrast_cfg, target_params): (SolverConfig, Option<&[String]>) = match ctx.effective_comp {
        Some((_, ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params })) => {
            let mut cfg = ctx.config.clone();
            let param_names = ctx.model.param_names();
            let shared_indices: Vec<usize> = shared_params.iter().filter_map(|sp| find_param_index(param_names, sp)).collect();
            for rule in &mut cfg.parameter_rules {
                if find_param_index(param_names, &rule.name).is_some_and(|idx| shared_indices.contains(&idx))
                    && matches!(rule.scope, ParameterScope::SharedGlobal)
                {
                    rule.scope = ParameterScope::Local;
                }
            }
            (cfg, Some(shared_params.as_slice()))
        }
        Some((_, ModelComparisonQuestion::SingleGlobalCurveVsSeparate)) => {
            let mut cfg = ctx.config.clone();
            for rule in &mut cfg.parameter_rules {
                if matches!(rule.scope, ParameterScope::SharedGlobal) {
                    rule.scope = ParameterScope::Local;
                }
            }
            (cfg, None)
        }
        _ => (ctx.config.clone(), None),
    };
    match compute_curve_parameter_contrasts_cancellable(
        ctx.model,
        ctx.datasets,
        ctx.hooks,
        &contrast_cfg,
        &contrast_spec,
        target_params,
        ctx.cancelled,
    ) {
        Ok(report) => {
            append_parameter_contrasts_tab(result, &report, ctx.spec.p_value_format);
            Ok(Some(report))
        }
        Err(FitError::Cancelled) => Err(FitError::Cancelled),
        Err(FitError::InvalidParameter { name: "parameter_contrasts", reason }) => {
            if ctx.nl_spec.parameter_contrasts.is_some() {
                if let Some(group) = absent_control_group(ctx.spec, ctx.nl_spec, ctx.sheet, &contrast_spec, ctx.datasets) {
                    record_excluded_control_contrast_warning(result, &group);
                } else {
                    result.checklist.push(ChecklistItem {
                        assumption: "Parameter contrasts".to_owned(),
                        status: ChecklistStatus::Violated,
                        diagnostic_metric: None,
                        explanation: format!("Skipped parameter contrasts: {reason}"),
                        remediation: None,
                    });
                }
            }
            Ok(None)
        }
        Err(err) => {
            if ctx.nl_spec.parameter_contrasts.is_some() {
                Err(err)
            } else {
                Ok(None)
            }
        }
    }
}

/// Resolve a model from [`NonlinearFitSpec`] (`custom_dsl` first if present, else `equation_id`
/// built-in library).
pub fn resolve_model_from_spec(nl_spec: &NonlinearFitSpec) -> Result<Box<dyn ParametricModel>, FitError> {
    if let Some(src) = &nl_spec.custom_dsl {
        let model = CompiledDslModel::compile(&nl_spec.equation_id, src)?;
        return Ok(Box::new(model));
    }
    get_builtin_model(&nl_spec.equation_id).ok_or_else(|| FitError::UnknownEquation { id: nl_spec.equation_id.clone() })
}

struct PreparedNonlinearFit {
    datasets: Vec<DatasetSeries>,
    mv_y_col_map: Option<HashMap<usize, usize>>,
    accounting: Option<ObservationAccounting>,
    ignored_non_numeric: Vec<(String, usize)>,
    model: Box<dyn ParametricModel>,
    config: SolverConfig,
}

fn prepare_nonlinear_fit(spec: &AnalysisSpec, nl_spec: &NonlinearFitSpec, sheet: &DataSheet) -> Result<PreparedNonlinearFit, FitError> {
    if !nl_spec.plot_function_only {
        enforce_summary_mode_matrix(sheet, &AnalysisKind::NonlinearRegression(Box::new(nl_spec.clone())))?;
    }
    if nl_spec.flag_r_squared_below.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
        return Err(FitError::InvalidParameter { name: "flag_r_squared_below", reason: "threshold must be a finite number from 0 to 1".to_owned() });
    }
    if nl_spec.output_significant_digits.is_some_and(|d| !(1..=15).contains(&d)) {
        return Err(FitError::InvalidParameter { name: "output_significant_digits", reason: "significant digits must be in 1..=15".to_owned() });
    }
    if let Some(rules) = &nl_spec.fit_flag_rules {
        validate_fit_flag_rules(rules)?;
    }
    let effective_y_cols = nl_spec.effective_mv_y_columns();
    let (datasets, mv_y_col_map, accounting, ignored_non_numeric) = match extract_fit_data(
        sheet,
        &spec.selected_data_sets,
        &nl_spec.mv_group_columns,
        &nl_spec.mv_x_columns,
        &effective_y_cols,
        nl_spec.interpolate_unknowns,
    ) {
        Ok(ext) => (
            ext.datasets,
            ext.mv_y_col_map,
            (!nl_spec.plot_function_only).then_some(ext.accounting),
            if nl_spec.plot_function_only { Vec::new() } else { ext.ignored_non_numeric },
        ),
        Err(FitError::EmptyInput) if nl_spec.plot_function_only => (
            vec![DatasetSeries {
                data_set_index: 0,
                label: nl_spec.equation_id.clone(),
                points: Vec::new(),
                unknowns_y: Vec::new(),
                unknowns_x: Vec::new(),
                is_pre_summarized: false,
                column_title_value: None,
            }],
            None,
            None,
            Vec::new(),
        ),
        Err(err) => return Err(err),
    };
    let model = resolve_model_from_spec(nl_spec)?;

    let config = SolverConfig {
        method: nl_spec.method,
        weighting: nl_spec.weighting,
        parameter_rules: nl_spec.parameter_rules.clone(),
        relational_constraints: nl_spec.relational_constraints.clone(),
        confidence: spec.confidence_level,
        max_iters: nl_spec.clamped_max_iters(),
        compute_profile_ci: nl_spec.profile_likelihood_ci,
        identify_unstable_parameters: nl_spec.identify_unstable_parameters,
        identifiability_mode: nl_spec.effective_identifiability_mode(),
        compute_hougaard: true,
        compute_bands: nl_spec.confidence_bands || nl_spec.prediction_bands || nl_spec.plot_function_only,
        compute_prediction_bands: nl_spec.prediction_bands,
        compute_runs_test: !nl_spec.plot_function_only,
        compute_lack_of_fit: nl_spec.replicates_lack_of_fit_test,
        compute_normality: nl_spec.normality_of_residuals,
        compute_homoscedasticity: nl_spec.homoscedasticity_test,
        interpolate_unknowns: nl_spec.interpolate_unknowns,
        use_simplex_warm_start: true,
        x_range_filter: nl_spec.x_range_filter,
        y_range_filter: nl_spec.y_range_filter,
        plot_function_only: nl_spec.plot_function_only,
        plot_x_min: nl_spec.plot_x_min,
        plot_x_max: nl_spec.plot_x_max,
        curve_overlay_segments: 256,
        weighting_source: nl_spec.weighting_source,
        outlier_handling: nl_spec.outlier_handling,
        replicate_fit_mode: nl_spec.replicate_fit_mode,
        convergence_strictness: nl_spec.convergence_strictness,
    };

    Ok(PreparedNonlinearFit { datasets, mv_y_col_map, accounting, ignored_non_numeric, model, config })
}

/// Compare an existing [`NonlinearFitSpec`] against a diagnostics-only horizontal line (`Y = Mean`)
/// null model without modifying [`ResultSheet`] outputs or excluding any dataset (`R19.7`).
pub fn compare_nonlinear_analysis_vs_horizontal_line(
    spec: &AnalysisSpec,
    sheet: &DataSheet,
    hooks: &HookContext,
) -> Result<HorizontalLineComparisonReport, FitError> {
    let AnalysisKind::NonlinearRegression(nl_spec) = &spec.kind else {
        return Err(FitError::InvalidParameter {
            name: "analysis.kind",
            reason: format!("Horizontal-line comparison requires NonlinearRegression, got `{}`", spec.kind.derive_auto_title()),
        });
    };
    let prepared = prepare_nonlinear_fit(spec, nl_spec, sheet)?;
    let primary_cfg = crate::solver::comparison_refit_config(&prepared.config, false, None);
    let fit = fit_nonlinear(prepared.model.as_ref(), &prepared.datasets, hooks, &primary_cfg)?;
    compare_vs_horizontal_line(&fit, &prepared.datasets, hooks, &primary_cfg)
}

/// Execute nonlinear regression from [`NonlinearFitSpec`] + [`DataSheet`] and emit a complete [`ResultSheet`].
pub fn execute_nonlinear_analysis(
    spec: &AnalysisSpec,
    nl_spec: &NonlinearFitSpec,
    sheet: &DataSheet,
    hooks: &HookContext,
) -> Result<ResultSheet, FitError> {
    execute_nonlinear_analysis_cancellable(spec, nl_spec, sheet, hooks, None)
}

/// Execute nonlinear regression with cooperative cancellation and emit a complete [`ResultSheet`].
pub fn execute_nonlinear_analysis_cancellable(
    spec: &AnalysisSpec,
    nl_spec: &NonlinearFitSpec,
    sheet: &DataSheet,
    hooks: &HookContext,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, FitError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(FitError::Cancelled);
    }
    let mut result = ResultSheet::new(spec.clone())?;
    if let Some(dist_spec) = &nl_spec.plot_distribution {
        let plot = evaluate_theoretical_distribution(dist_spec, hooks, nl_spec.plot_x_min, nl_spec.plot_x_max, 256)?;
        populate_distribution_plot_result(&mut result, dist_spec, &plot);
        return Ok(result);
    }
    let PreparedNonlinearFit { datasets, mv_y_col_map, accounting, ignored_non_numeric, model, config } =
        prepare_nonlinear_fit(spec, nl_spec, sheet)?;

    let fit = match fit_nonlinear_cancellable(model.as_ref(), &datasets, hooks, &config, cancelled) {
        Ok(fit) => fit,
        Err(FitError::BadInitialValues { reason }) if nl_spec.custom_dsl.is_none() && !nl_spec.plot_function_only => {
            if let Some(warn) = detect_log_x_scale_mismatch_datasets(&nl_spec.equation_id, &datasets) {
                let hint = warn.suggested_equation_id.as_deref().map_or_else(|| warn.reason.clone(), |s| format!("{} Switch to `{s}`.", warn.reason));
                return Err(FitError::BadInitialValues { reason: format!("{reason}. {hint}") });
            }
            return Err(FitError::BadInitialValues { reason });
        }
        Err(err) => return Err(err),
    };
    if config.method == curvebook_doc::FitMethod::PoissonDeviance
        && !fit.has_partial_independent_convergence()
        && fit.datasets.iter().any(|ds| {
            ds.y_hat.iter().any(|&yh| !yh.is_finite() || yh <= 0.0)
                || ds.failure_reason.as_deref().is_some_and(|r| r.contains("strictly positive fitted means"))
        })
    {
        return Err(FitError::ImpossibleWeights {
            reason: "Poisson deviance regression requires strictly positive fitted means (mu > 0)".to_owned(),
        });
    }
    populate_nonlinear_result_sheet(&mut result, &fit, &datasets, nl_spec, spec.p_value_format, super::interp_labels::source_row_titles(sheet));
    let nl_res_kind = if config.method == curvebook_doc::FitMethod::PoissonDeviance {
        curvebook_doc::ResidualKind::GlmPearson
    } else if !matches!(nl_spec.weighting, curvebook_doc::WeightingScheme::None) {
        curvebook_doc::ResidualKind::Weighted
    } else {
        curvebook_doc::ResidualKind::PooledRaw
    };
    let partial = fit.has_partial_independent_convergence();
    let total_res_pts: usize = fit.datasets.iter().filter(|ds| !partial || ds.is_converged_or_ambiguous()).map(|d| d.y_hat.len()).sum();
    result.residual_definition = Some(
        curvebook_doc::ResidualDefinition::new(nl_res_kind, format!("Nonlinear regression ({})", nl_spec.equation_id))
            .with_qq_reference_line_for_n(total_res_pts),
    );
    if let Some(rout) = &fit.rout {
        let mut outlier_cells: Vec<SourceCellId> = Vec::new();
        for point in rout.audit.iter().filter(|point| point.is_outlier) {
            let col = mv_y_col_map.as_ref().and_then(|m| m.get(&point.data_set_index).copied()).unwrap_or(point.data_set_index);
            if nl_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
                for subcol in expand_row_outlier_subcolumns(sheet, col, point.row) {
                    outlier_cells.push(SourceCellId { sheet_id: sheet.id.clone(), row: point.row, col, subcol });
                }
            } else {
                outlier_cells.push(SourceCellId { sheet_id: sheet.id.clone(), row: point.row, col, subcol: point.source_subcolumn });
            }
        }
        if config.effective_outlier_handling() == OutlierHandling::Eliminate {
            result.eliminated_outliers.clone_from(&outlier_cells);
        }
        if nl_spec.emit_cleaned_data_tab {
            append_cleaned_data_tab_and_analyzable_sheet(&mut result, sheet, &outlier_cells);
        }
    }

    let effective_comp = nl_spec.effective_comparison();
    let contrast_report = compute_and_append_parameter_contrasts(
        &mut result,
        &ContrastRunCtx {
            spec,
            nl_spec,
            sheet,
            model: model.as_ref(),
            datasets: &datasets,
            hooks,
            config: &config,
            effective_comp: effective_comp.as_ref(),
            cancelled,
        },
    )?;

    if let Some((comp_method, comp_question)) = effective_comp {
        if matches!(fit.status, FitStatus::Converged | FitStatus::Ambiguous) {
            let comp_req = ModelComparisonQuestionRequest {
                primary_model: model.as_ref(),
                primary_fit: &fit,
                datasets: &datasets,
                hooks,
                config: &config,
                method: comp_method,
                question: &comp_question,
                prefer_well_defined_fit: nl_spec.prefer_well_defined_fit,
                flag_rules: nl_spec.fit_flag_rules.as_ref(),
            };
            match compare_models_question_cancellable(&comp_req, cancelled) {
                Ok(comp) => {
                    append_comparison_tab(&mut result, &comp, contrast_report.as_ref(), spec.p_value_format);
                    let dropped = crate::solver::constraints_dropped_for_alternative(&config, &comp_question);
                    if !dropped.is_empty() {
                        result.checklist.push(ChecklistItem {
                            assumption: "Model comparison constraints".to_owned(),
                            status: ChecklistStatus::Info,
                            diagnostic_metric: None,
                            explanation: format!(
                                "{} was fitted without the constraint {} because it does not have both parameters.",
                                comp.model_b_label,
                                dropped.join(", ")
                            ),
                            remediation: None,
                        });
                    }
                }
                Err(FitError::InvalidParameter { name: "comparison", reason }) => {
                    result.checklist.push(ChecklistItem {
                        assumption: "Model comparison".to_owned(),
                        status: ChecklistStatus::Violated,
                        diagnostic_metric: None,
                        explanation: format!("Skipped model comparison: {reason}"),
                        remediation: None,
                    });
                }
                Err(err) => return Err(err),
            }
        } else {
            let reason = if fit.has_partial_independent_convergence() {
                "Skipped model comparison because one or more datasets did not converge."
            } else {
                "Skipped model comparison because the primary nonlinear fit did not converge."
            };
            result.checklist.push(ChecklistItem {
                assumption: "Model comparison".to_owned(),
                status: ChecklistStatus::Violated,
                diagnostic_metric: None,
                explanation: reason.to_owned(),
                remediation: None,
            });
        }
    }

    let mut filtered_datasets: Option<Vec<DatasetSeries>> = None;
    let mut range_excluded = 0_usize;
    if !config.plot_function_only && (config.x_range_filter.is_some() || config.y_range_filter.is_some()) {
        let count_obs = |sets: &[DatasetSeries]| -> usize {
            sets.iter()
                .flat_map(|ds| ds.points.iter())
                .map(|pt| {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    if let Some(n) = pt.n.filter(|v| v.is_finite() && *v >= 1.0 && *v <= 1e9) { n.round() as usize } else { 1 }
                })
                .sum()
        };
        if config.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
            let mut collapsed = datasets.clone();
            if config.method == FitMethod::PoissonDeviance {
                collapse_datasets_to_row_means_preserving_n(&mut collapsed);
            } else {
                collapse_datasets_to_row_means(&mut collapsed);
            }
            let before = count_obs(&collapsed);
            filter_datasets_by_range(&mut collapsed, config.x_range_filter, config.y_range_filter);
            range_excluded = before.saturating_sub(count_obs(&collapsed));
        }
        let mut copy = datasets.clone();
        let before = count_obs(&copy);
        filter_datasets_by_range(&mut copy, config.x_range_filter, config.y_range_filter);
        if config.replicate_fit_mode != ReplicateFitMode::RowMeansOnly {
            range_excluded = before.saturating_sub(count_obs(&copy));
        }
        filtered_datasets = Some(copy);
    }
    let auc_datasets = filtered_datasets.as_deref().unwrap_or(&datasets);
    let has_custom_plot_bounds = nl_spec.plot_x_min.is_some() || nl_spec.plot_x_max.is_some();
    append_auc_scalars_and_tab(&mut result, auc_datasets, Some((model.as_ref(), &fit, has_custom_plot_bounds)));

    if let Some(mut acc) = accounting {
        acc.omitted_out_of_range = range_excluded;
        acc.analyzed = fit.n_obs;
        append_observation_accounting_checklist(&mut result, "Nonlinear regression", &acc, &ignored_non_numeric);
        result.observation_accounting = Some(acc);
    }

    result.status = if fit.status.is_converged_or_ambiguous() || fit.status == FitStatus::NotFitted || fit.has_partial_independent_convergence() {
        ResultStatus::UpToDate
    } else {
        match fit.status {
            FitStatus::Converged | FitStatus::Ambiguous | FitStatus::NotFitted => ResultStatus::UpToDate,
            FitStatus::HitMaxIters => ResultStatus::Failed {
                code: ErrorCode::SolverFailed,
                message: format!("Nonlinear regression reached the maximum iteration limit ({}) without converging", fit.iterations),
            },
            FitStatus::Diverged => ResultStatus::Failed {
                code: ErrorCode::SolverFailed,
                message: "Nonlinear regression diverged or stalled before reaching convergence".to_owned(),
            },
            FitStatus::BadInitialValues => ResultStatus::Failed {
                code: ErrorCode::SolverFailed,
                message: "Nonlinear regression failed due to invalid initial parameter values".to_owned(),
            },
            FitStatus::ImpossibleWeights => ResultStatus::Failed {
                code: ErrorCode::SolverFailed,
                message: "Nonlinear regression failed due to invalid or non-finite observation weights".to_owned(),
            },
            FitStatus::InsufficientData => ResultStatus::Failed {
                code: ErrorCode::SolverFailed,
                message: "Nonlinear regression failed due to insufficient observations".to_owned(),
            },
        }
    };
    Ok(result)
}

fn populate_nonlinear_result_sheet(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    datasets: &[DatasetSeries],
    nl_spec: &NonlinearFitSpec,
    p_fmt: PValueFormat,
    source_row_titles: &[String],
) {
    append_nonlinear_parameter_tab(result, fit, nl_spec);
    let is_robust = fit.is_robust_cauchy() || nl_spec.method == curvebook_doc::FitMethod::RobustCauchy;
    let weighted_obj = nonlinear_uses_weighted_objective(fit, nl_spec);
    let is_plot_only = nl_spec.plot_function_only || fit.status == FitStatus::NotFitted;
    let flag_outcome = nl_spec.fit_flag_rules.as_ref().filter(|r| !is_plot_only && r.has_any_rule()).map(|rules| evaluate_fit_flags(fit, rules));

    if !is_plot_only {
        append_nonlinear_gof_tab(result, fit, nl_spec, p_fmt, flag_outcome.as_ref());
    }

    if let Some(target_param) = nl_spec.summary_parameter.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        append_parameter_summary_tab_and_data(result, fit, datasets, target_param, nl_spec.should_show_standard_errors() || is_robust, nl_spec);
    }
    if nl_spec.emit_residuals_tab {
        append_nonlinear_residuals_tab(result, fit);
    }
    if nl_spec.emit_covariance_tab && !is_robust {
        append_nonlinear_covariance_tab(result, fit);
    }
    if fit.rout.is_some() {
        append_nonlinear_outliers_tab(result, fit, nl_spec);
    }
    append_nonlinear_interpolated_tab(result, fit, source_row_titles);

    // Curve overlays + derived scalars + fitted predictor support / extrapolated midpoints (`R38.11`, `VPD5`).
    for (idx, ds_res) in fit.datasets.iter().enumerate() {
        if let Some(overlay) = &ds_res.curve_overlay {
            result.fitted_curves.push(overlay.clone());
            if !is_plot_only {
                result.fitted_curve_support.push(build_fitted_curve_support(fit, ds_res, overlay));
            }
        }
        if (ds_res.is_converged_or_ambiguous() || ds_res.status == FitStatus::NotFitted)
            && let Some(derived) = fit.derived_scalars.get(idx)
        {
            for d in derived {
                if d.value.is_finite() {
                    result.scalars.push(ResultScalarEntry {
                        key: d.name.clone(),
                        data_set_index: Some(ds_res.data_set_index),
                        value: d.value,
                        units: d.units.clone(),
                    });
                }
            }
        }
    }
    if !is_plot_only {
        if fit.r_squared.is_finite() {
            result.scalars.push(ResultScalarEntry { key: "R2".to_owned(), data_set_index: None, value: fit.r_squared, units: None });
        }
        if fit.adj_r_squared.is_finite() {
            result.scalars.push(ResultScalarEntry { key: "AdjR2".to_owned(), data_set_index: None, value: fit.adj_r_squared, units: None });
        }
        if fit.rmse.is_finite() {
            result.scalars.push(ResultScalarEntry { key: "RMSE".to_owned(), data_set_index: None, value: fit.rmse, units: None });
        }
        if fit.rss.is_finite() {
            result.scalars.push(ResultScalarEntry { key: "RSS".to_owned(), data_set_index: None, value: fit.rss, units: None });
        }
        if weighted_obj && fit.weighted_ss.is_finite() {
            result.scalars.push(ResultScalarEntry { key: "Weighted SS".to_owned(), data_set_index: None, value: fit.weighted_ss, units: None });
        }
        if weighted_obj
            && !is_robust
            && let Some(wr2) = fit.weighted_r_squared.filter(|v| v.is_finite())
        {
            result.scalars.push(ResultScalarEntry { key: "WeightedR2".to_owned(), data_set_index: None, value: wr2, units: None });
        }
        if let Some(pg) = &fit.poisson_gof {
            if pg.nll.is_finite() {
                result.scalars.push(ResultScalarEntry { key: "PoissonNLL".to_owned(), data_set_index: None, value: pg.nll, units: None });
            }
            if pg.pseudo_r2_deviance.is_finite() {
                result.scalars.push(ResultScalarEntry {
                    key: "PoissonPseudoR2".to_owned(),
                    data_set_index: None,
                    value: pg.pseudo_r2_deviance,
                    units: None,
                });
            }
            if pg.dispersion.is_finite() {
                result.scalars.push(ResultScalarEntry {
                    key: "PoissonDispersion".to_owned(),
                    data_set_index: None,
                    value: pg.dispersion,
                    units: None,
                });
            }
        }
        if is_robust && let Some(rsdr) = fit.rsdr.filter(|v| v.is_finite()) {
            result.scalars.push(ResultScalarEntry { key: "RSDR".to_owned(), data_set_index: None, value: rsdr, units: None });
        }
        crate::diagnostics::append_curvature_scalars(result, fit);
    }

    append_nonlinear_checklist(result, fit, nl_spec, is_robust);
    append_fit_precision_classes_and_disclosure(result, fit, is_robust, is_plot_only);
    if let Some(flags) = flag_outcome {
        if flags.flagged {
            result.checklist.push(ChecklistItem {
                assumption: "Fit quality (Flagged)".to_owned(),
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some("Flagged".to_owned()),
                explanation: flags.reasons.join(" "),
                remediation: None,
            });
        } else {
            result.checklist.push(ChecklistItem {
                assumption: "Fit quality".to_owned(),
                status: ChecklistStatus::Info,
                diagnostic_metric: Some("No rule triggered".to_owned()),
                explanation: "None of the configured fit-quality rules flagged this fit.".to_owned(),
                remediation: None,
            });
        }
    }
    if let Some(threshold) = nl_spec.flag_r_squared_below
        && !nl_spec.plot_function_only
        && fit.r_squared.is_finite()
        && fit.r_squared < threshold
    {
        result.checklist.push(ChecklistItem {
            assumption: "R squared below threshold".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("R² = {}, threshold = {threshold}", fit.r_squared)),
            explanation: "The reported unweighted R squared is below the configured threshold.".to_owned(),
            remediation: None,
        });
    }
    if nl_spec.custom_dsl.is_none() && !nl_spec.plot_function_only {
        append_log_x_scale_warning_check(result, &fit.equation_id, datasets, nl_spec.x_range_filter, nl_spec.y_range_filter);
        append_midpoint_extrapolation_checks(result, fit);
        append_sebaugh_plateau_checks(result, fit, datasets, nl_spec);
        append_effective_dose_definition_check(result, fit);
    }
}

fn interpolate_overlay_y(points: &[curvebook_doc::CurveSamplePoint], target_x: f64) -> Option<f64> {
    points.windows(2).find_map(|w| match w {
        [a, b] if (a.x <= target_x && target_x <= b.x) || (b.x <= target_x && target_x <= a.x) => {
            let span = b.x - a.x;
            if span.abs() > 0.0 {
                let y = a.y + ((target_x - a.x) / span) * (b.y - a.y);
                y.is_finite().then_some(y)
            } else {
                a.y.is_finite().then_some(a.y)
            }
        }
        _ => None,
    })
}

fn build_fitted_curve_support(
    fit: &NonlinearFitResult,
    ds_res: &crate::solver::FittedDatasetResult,
    overlay: &curvebook_doc::FittedCurveOverlay,
) -> curvebook_doc::FittedCurveSupport {
    let has_ci = overlay.points.iter().any(|p| p.ci_lower.is_some() && p.ci_upper.is_some());
    let has_pred = overlay.points.iter().any(|p| p.pred_lower.is_some() && p.pred_upper.is_some());
    let band_kind = match (has_ci, has_pred) {
        (true, true) => Some(curvebook_doc::FitBandKind::PointwiseConfidenceAndPrediction),
        (true, false) => Some(curvebook_doc::FitBandKind::PointwiseConfidence),
        (false, true) => Some(curvebook_doc::FitBandKind::PointwisePrediction),
        (false, false) => None,
    };
    let mut extrapolated_midpoints = Vec::new();
    if let Some((min_x, max_x)) = ds_res.observed_x_range
        && ds_res.is_converged_or_ambiguous()
    {
        for param in &fit.parameters {
            if matches!(param.name.as_str(), "EC50" | "IC50" | "LogEC50" | "LogIC50")
                && param.estimate.is_finite()
                && param.dataset_index.is_none_or(|di| di == ds_res.data_set_index)
                && !(min_x..=max_x).contains(&param.estimate)
            {
                let y = interpolate_overlay_y(&overlay.points, param.estimate);
                extrapolated_midpoints.push(curvebook_doc::ExtrapolatedMidpoint { name: param.name.clone(), x: param.estimate, y });
            }
        }
    }
    curvebook_doc::FittedCurveSupport {
        data_set_index: ds_res.data_set_index,
        observed_x_range: ds_res.observed_x_range,
        band_kind,
        extrapolated_midpoints,
    }
}

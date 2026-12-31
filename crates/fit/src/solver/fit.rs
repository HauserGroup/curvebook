//! `fit_nonlinear` entry point, plot-only evaluation, method dispatch, and final uncertainty.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{CiBound, FitMethod, IdentifiabilityMode, OutlierHandling, ReplicateFitMode, WeightingScheme};
use curvebook_math::dist::{norm_two_sided_isf, student_t_two_sided_isf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::{NeumaierSum, scaled_sum_squares};

use crate::diagnostics::{
    CovarianceDiagnostics, ProfileCiInputs, RoutDetectionResult, compute_covariance_diagnostics_from_sigma,
    compute_deviance_profile_likelihood_cis_checked, compute_hougaard_skewness_from_cov_into, compute_poisson_covariance_diagnostics,
    compute_profile_likelihood_cis_checked,
};
use crate::solver::curves::{CurveOverlayContext, build_curve_overlay};
use crate::solver::datasets::{fit_independent_datasets, fit_single_or_shared};
use crate::solver::identifiability;
use crate::solver::identifiability::Assessment;
use crate::solver::inference::{
    compute_adj_r_squared, compute_r_squared, compute_rmse, is_rounding_dust_residuals, rout_detect_outliers_mb2006, total_sum_of_squares,
    unscaled_cov_for_stable_subspace, unscaled_cov_from_diag_or_j, wald_ci_bounds,
};
use crate::solver::irls::{fit_cauchy_irls, fit_cauchy_predicted_y_irls, fit_poisson_irls, fit_predicted_y_irls};
use crate::solver::layout::{
    MAX_MODEL_PARAMETERS, MAX_PLOT_ONLY_FREE_PARAMETERS, ObsRecord, ParamBinding, ParameterLayout, SolverEvalCtx, build_observations_with_source,
    check_fit_abort, is_hard_fit_abort, obs_replicate_count, try_alloc_square_f64_matrix, uses_replicate_summary_moments, uses_shared_global,
};
use crate::solver::lm::{LmRunOutput, eval_predictions_into, solve_with_warm_start};
use crate::solver::profile::{solve_profile_subproblem, solve_profile_subproblem_poisson};
use crate::solver::results::{FittedDatasetResult, FittedParameterSummary, InferenceAvailability, NonlinearFitResult, SolverConfig};
use curvebook_fit_models::dsl::SharedFitBudget;
use curvebook_fit_models::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{
    DataPoint, DatasetSeries, HookContext, collapse_datasets_to_row_means, collapse_datasets_to_row_means_preserving_n, filter_datasets_by_range,
};

use crate::diagnostics::{
    BatesWattsCurvature, JointCurvatureInputs, compute_hougaard_and_curvature_from_cov_into, compute_relative_offset_orthogonality,
};

/// Execute nonlinear regression for one or more datasets using any built-in or DSL [`ParametricModel`].
///
/// Least squares is minimised by trust-region Levenberg–Marquardt (Levenberg 1944;
/// Marquardt 1963; Moré 1978). Inference follows the linearisation theory of Bates & Watts (1988)
/// and Seber & Wild (1989): `s^2 = SS_w / (N - K)`, `Cov = s^2 (J^T J)^{-1}`, symmetric `t`
/// intervals, profile-likelihood intervals, Hougaard (1985) skewness, and delta-method curve
/// bands. Goodness-of-fit, AICc/BIC, runs, replicates, and normality diagnostics are documented
/// in [`crate::diagnostics`].
pub fn fit_nonlinear(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
) -> Result<NonlinearFitResult, FitError> {
    fit_nonlinear_cancellable(model, datasets, hooks, config, None)
}

/// Apply row-mean collapsing (`ReplicateFitMode::RowMeansOnly`) and optional X/Y range filtering
/// to `datasets`, returning `None` when no preprocessing is configured.
pub(in crate::solver) fn preprocess_datasets(datasets: &[DatasetSeries], config: &SolverConfig) -> Option<Vec<DatasetSeries>> {
    if config.replicate_fit_mode != ReplicateFitMode::RowMeansOnly && config.x_range_filter.is_none() && config.y_range_filter.is_none() {
        return None;
    }
    let mut copy = datasets.to_vec();
    if config.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        if config.method == FitMethod::PoissonDeviance {
            collapse_datasets_to_row_means_preserving_n(&mut copy);
        } else {
            collapse_datasets_to_row_means(&mut copy);
        }
    }
    if config.x_range_filter.is_some() || config.y_range_filter.is_some() {
        filter_datasets_by_range(&mut copy, config.x_range_filter, config.y_range_filter);
    }
    Some(copy)
}

/// Execute nonlinear regression with cooperative cancellation and fit-wide DSL VM/ODE resource budgets.
pub fn fit_nonlinear_cancellable(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<NonlinearFitResult, FitError> {
    check_fit_abort(cancelled)?;
    if datasets.is_empty() {
        return Err(FitError::EmptyInput);
    }
    let p_model = model.param_names().len();
    if p_model > MAX_MODEL_PARAMETERS {
        return Err(FitError::InvalidParameter {
            name: "parameters",
            reason: format!(
                "Model `{}` defines {p_model} parameters, exceeding maximum supported model parameter count ({MAX_MODEL_PARAMETERS})",
                model.id()
            ),
        });
    }
    let fit_budget = SharedFitBudget::enter_default();
    if config.plot_function_only {
        return fit_plot_function_only(model, datasets, hooks, config, &fit_budget, cancelled);
    }

    let outlier_handling = config.effective_outlier_handling();
    if let FitMethod::RoutOutlierElimination { fdr_q_percent } = config.method
        && (!fdr_q_percent.is_finite() || fdr_q_percent <= 0.0 || fdr_q_percent > 50.0)
    {
        return Err(FitError::InvalidParameter { name: "fdr_q_percent", reason: format!("FDR Q% must lie in (0, 50], got {fdr_q_percent}") });
    }
    if (config.method == FitMethod::RobustCauchy || outlier_handling != OutlierHandling::None) && datasets.iter().any(|d| d.is_pre_summarized) {
        let analysis = if config.method == FitMethod::RobustCauchy { "Robust regression" } else { "ROUT outlier detection" };
        return Err(FitError::RequiresRawReplicates { analysis });
    }

    let transformed_storage = preprocess_datasets(datasets, config);
    if transformed_storage.as_ref().is_some_and(Vec::is_empty) {
        return Err(FitError::EmptyInput);
    }
    let active_datasets = transformed_storage.as_deref().unwrap_or(datasets);
    if config.method == FitMethod::PoissonDeviance {
        if config.weighting != WeightingScheme::None {
            return Err(FitError::InvalidParameter {
                name: "weighting",
                reason: "Poisson deviance regression defines variance Var(Y) = mu internally and cannot be combined with least-squares weighting schemes; use WeightingScheme::None".to_owned(),
            });
        }
        if active_datasets.iter().flat_map(|d| d.points.iter()).any(|pt| pt.explicit_weight.is_some()) {
            return Err(FitError::InvalidParameter {
                name: "weighting",
                reason: "Poisson deviance regression cannot be combined with explicit observation weights".to_owned(),
            });
        }
    }

    let layout = ParameterLayout::build_with_constraints(model, active_datasets, hooks, &config.parameter_rules, &config.relational_constraints)?;
    if active_datasets.len() > 1 && !uses_shared_global(&config.parameter_rules) && !layout.free_slots.iter().any(|s| s.is_shared) {
        return fit_independent_datasets(model, active_datasets, hooks, config, layout, &fit_budget, cancelled);
    }
    let k_free = layout.k_free();
    let use_rep_moments = uses_replicate_summary_moments(config);
    let obs = build_observations_with_source(active_datasets, config.weighting, config.weighting_source, use_rep_moments)?;
    let n_total_obs = obs_replicate_count(&obs);
    let min_required = if outlier_handling != OutlierHandling::None { k_free + 1 } else { k_free };
    if n_total_obs < min_required {
        return Err(FitError::InsufficientData { required: min_required, actual: n_total_obs });
    }

    let res = fit_single_or_shared(model, active_datasets, config, layout, obs, cancelled)?;
    fit_budget.check_exceeded()?;
    Ok(res)
}

pub(in crate::solver) fn fit_plot_function_only(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    budget: &SharedFitBudget,
    cancelled: Option<&AtomicBool>,
) -> Result<NonlinearFitResult, FitError> {
    check_fit_abort(cancelled)?;
    budget.check_exceeded()?;
    let layout = ParameterLayout::build_with_constraints(model, datasets, hooks, &config.parameter_rules, &config.relational_constraints)?;
    let k_free = layout.k_free();
    if k_free > MAX_PLOT_ONLY_FREE_PARAMETERS {
        return Err(FitError::InvalidParameter {
            name: "parameters",
            reason: format!("plot-function-only free parameter count ({k_free}) exceeds maximum matrix dimension ({MAX_PLOT_ONLY_FREE_PARAMETERS})"),
        });
    }
    let theta: Vec<f64> = layout.u_to_theta(&layout.u_init());
    let is_robust = config.method == FitMethod::RobustCauchy;
    let inference_availability = if is_robust { InferenceAvailability::NotApplicableInRobustMode } else { InferenceAvailability::Available };
    let mut parameters = Vec::with_capacity(k_free);
    for (idx, (slot, &estimate)) in layout.free_slots.iter().zip(theta.iter()).enumerate() {
        parameters.push(FittedParameterSummary {
            slot_index: idx,
            name: slot.name.clone(),
            dataset_index: slot.dataset_idx,
            estimate,
            se: f64::NAN,
            ci_lower: CiBound::Open,
            ci_upper: CiBound::Open,
            symmetric_ci_lower: f64::NAN,
            symmetric_ci_upper: f64::NAN,
            dependency: if is_robust { f64::NAN } else { 0.0 },
            hougaard_g1: f64::NAN,
            notes: if is_robust { Vec::new() } else { vec![ParameterNote::UnboundedCi] },
            inference_availability,
        });
    }

    let mut slot_ds_count = vec![0_usize; k_free];
    for row in &layout.bindings {
        let mut seen = vec![false; k_free];
        for b in row {
            if let ParamBinding::Free(slot) = *b
                && let Some(flag) = seen.get_mut(slot)
                && !*flag
            {
                *flag = true;
                if let Some(count) = slot_ds_count.get_mut(slot) {
                    *count += 1;
                }
            }
        }
    }

    let mut ds_results = Vec::with_capacity(datasets.len());
    let mut ds_dfs = Vec::with_capacity(datasets.len());
    let mut derived_scalars = Vec::with_capacity(datasets.len());
    let mut total_obs = 0_usize;
    let mut raw_rss_acc = NeumaierSum::new();
    let mut y_vals_all = Vec::new();

    for (ds_local_idx, ds) in datasets.iter().enumerate() {
        check_fit_abort(cancelled)?;
        budget.check_exceeded()?;
        let ds_params = layout.expand_params(&theta, ds_local_idx);
        let eval_ds_idx = layout.model_ds_index(ds_local_idx);
        derived_scalars.push(model.derived_transforms_for_dataset(&ds_params, eval_ds_idx));
        check_fit_abort(cancelled)?;
        let mut ds_yh = Vec::with_capacity(ds.points.len());
        let mut ds_x_vals = Vec::with_capacity(ds.points.len());
        let mut ds_res = Vec::with_capacity(ds.points.len());
        let mut ds_y_vals = Vec::with_capacity(ds.points.len());
        let mut ds_rss = NeumaierSum::new();
        for (pt_idx, pt) in ds.points.iter().enumerate() {
            if (pt_idx & 255) == 0 {
                check_fit_abort(cancelled)?;
            }
            let Some(yh) = model.eval(&pt.x, &ds_params, eval_ds_idx) else {
                check_fit_abort(cancelled)?;
                continue;
            };
            if yh.is_finite() && pt.y.is_finite() {
                let r = pt.y - yh;
                ds_yh.push(yh);
                ds_x_vals.push(match pt.x.as_slice() {
                    [x] if x.is_finite() => *x,
                    _ => f64::NAN,
                });
                ds_res.push(r);
                ds_y_vals.push(pt.y);
                ds_rss.add(r * r);
                raw_rss_acc.add(r * r);
                y_vals_all.push(pt.y);
                total_obs += 1;
            }
        }
        let ds_ss = ds_rss.total();
        let dtss = total_sum_of_squares(ds_y_vals.iter().map(|&y| (y, 1.0, 0.0)));
        let ds_r2 = compute_r_squared(ds_ss, dtss, ds_y_vals.len());
        let mut k_eff_d = 0.0_f64;
        let mut seen_d = vec![false; k_free];
        if let Some(row) = layout.bindings.get(ds_local_idx) {
            for b in row {
                if let ParamBinding::Free(slot) = *b
                    && let Some(flag) = seen_d.get_mut(slot)
                    && !*flag
                {
                    *flag = true;
                    let share_count = slot_ds_count.get(slot).copied().unwrap_or(1).max(1) as f64;
                    k_eff_d += 1.0 / share_count;
                }
            }
        }
        let ds_n = ds_y_vals.len();
        let ds_df = (ds_n as f64) - k_eff_d;
        ds_dfs.push((ds_ss, ds_df));
        let overlay = build_curve_overlay(&CurveOverlayContext {
            model,
            layout: &layout,
            theta: &theta,
            ds_params: &ds_params,
            ds,
            ds_local_idx,
            cov_unscaled: None,
            sigma: 0.0,
            weight_scale: 1.0,
            t_crit: f64::NAN,
            converged: true,
            ambiguous: false,
            solver: config,
        });
        ds_results.push(FittedDatasetResult {
            data_set_index: ds.data_set_index,
            label: ds.label.clone(),
            params: ds_params,
            param_names: model.param_names().to_vec(),
            observed_x_range: None,
            y_hat: ds_yh,
            x_values: ds_x_vals,
            observed_y: ds_y_vals.clone(),
            weights: vec![1.0; ds_y_vals.len()],
            residuals: ds_res.clone(),
            weighted_residuals: ds_res.clone(),
            studentized_residuals: if is_robust { Vec::new() } else { vec![0.0; ds_res.len()] },
            ss_residual: ds_ss,
            r_squared: ds_r2,
            sy_x: f64::NAN,
            rsdr: None,
            runs_test: None,
            status: FitStatus::NotFitted,
            failure_reason: None,
            identifiability: FitIdentifiability::NotAssessed,
            ambiguous: false,
            exact_zero_var: false,
            iterations: 0,
            n_obs: ds_n,
            k_free: k_eff_d.max(0.0).round() as usize,
            df: ds_df.max(0.0).round() as usize,
            effective_k_free: Some(k_eff_d.max(0.0)),
            effective_df: Some(ds_df.max(0.0)),
            weighted_ss: ds_ss,
            aic_c: None,
            bic: None,
            likelihood_criteria_availability: config.likelihood_criteria_availability(),
            normality: None,
            normality_anderson_darling: None,
            normality_lilliefors_ks: None,
            homoscedasticity: None,
            lack_of_fit: None,
            n_outliers: 0,
            predicted_y_neg_log_weight_sum: None,
            poisson_ll: None,
            adj_r_squared: f64::NAN,
            rmse: f64::NAN,
            weighted_r_squared: None,
            weighted_adj_r_squared: None,
            weighted_rmse: None,
            weighted_sy_x: None,
            poisson_gof: None,
            centered_poly_eval: None,
            curvature: None,
            relative_offset_orthogonality: None,
            curve_overlay: Some(overlay),
        });
        budget.check_exceeded()?;
        check_fit_abort(cancelled)?;
    }

    if total_obs == 0 && datasets.iter().any(|d| !d.points.is_empty()) {
        return Err(FitError::BadInitialValues {
            reason: "Initial/fixed parameters failed to evaluate finite predictions at any observed point".to_owned(),
        });
    }

    let raw_rss = raw_rss_acc.total();
    let df = total_obs.saturating_sub(k_free);
    let rsd = if df > 0 && !is_robust { (raw_rss / (df as f64)).sqrt() } else { f64::NAN };
    for (ds_res, &(ds_ss, ds_df)) in ds_results.iter_mut().zip(ds_dfs.iter()) {
        ds_res.sy_x = if is_robust {
            f64::NAN
        } else if ds_df > 1e-9 {
            (ds_ss / ds_df).sqrt()
        } else {
            rsd
        };
    }
    let tss = total_sum_of_squares(y_vals_all.iter().map(|&y| (y, 1.0, 0.0)));
    let r_squared = compute_r_squared(raw_rss, tss, y_vals_all.len());
    let adj_r_squared = compute_adj_r_squared(r_squared, total_obs, df);
    let rmse = compute_rmse(raw_rss, total_obs);

    let (covariance_matrix, correlation_matrix) = if is_robust {
        (Vec::new(), Vec::new())
    } else {
        (
            try_alloc_square_f64_matrix(k_free, 0.0, MAX_PLOT_ONLY_FREE_PARAMETERS, "plot-function-only")?,
            try_alloc_square_f64_matrix(k_free, 0.0, MAX_PLOT_ONLY_FREE_PARAMETERS, "plot-function-only")?,
        )
    };

    Ok(NonlinearFitResult {
        equation_id: model.id().to_owned(),
        equation_name: model.name().to_owned(),
        fit_method: config.method,
        inference_availability,
        status: FitStatus::NotFitted,
        identifiability: FitIdentifiability::NotAssessed,
        iterations: 0,
        n_obs: total_obs,
        n_outliers_excluded: 0,
        k_free,
        df,
        rss: raw_rss,
        weighted_ss: raw_rss,
        predicted_y_neg_log_weight_sum: None,
        rsd,
        rsdr: None,
        r_squared,
        adj_r_squared,
        rmse,
        weighted_r_squared: None,
        weighted_adj_r_squared: None,
        weighted_rmse: None,
        weighted_sy_x: None,
        poisson_gof: None,
        aic_c: None,
        bic: None,
        likelihood_criteria_availability: config.likelihood_criteria_availability(),
        parameters,
        fixed_constants: layout.fixed_constants,
        covariance: CovarianceDiagnostics {
            standard_errors: vec![f64::NAN; k_free],
            symmetric_ci_lower: vec![f64::NAN; k_free],
            symmetric_ci_upper: vec![f64::NAN; k_free],
            covariance_matrix,
            correlation_matrix,
            dependencies: if is_robust { vec![f64::NAN; k_free] } else { vec![0.0; k_free] },
            numerical_rank: 0,
            ambiguous: false,
        },
        datasets: ds_results,
        derived_scalars,
        runs_test: None,
        lack_of_fit: None,
        normality: None,
        normality_anderson_darling: None,
        normality_lilliefors_ks: None,
        homoscedasticity: None,
        rout: None,
        interpolated_x: Vec::new(),
        interpolated_y: Vec::new(),
        curvature: None,
        relative_offset_orthogonality: None,
        has_shared_parameters: layout.free_slots.iter().any(|s| s.is_shared),
    })
}

/// Dispatch on [`FitMethod`]. ROUT follows the three stages of Motulsky & Brown (2006): robust
/// Cauchy fit, outlier detection on its residuals (`rout_detect_outliers_mb2006`), then an ordinary
/// (optionally weighted) least-squares refit of the remaining points, seeded from the robust fit.
pub(in crate::solver) fn solve_lm_by_method(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &mut Vec<ObsRecord>,
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<(LmRunOutput, Option<RoutDetectionResult>, usize), FitError> {
    check_fit_abort(cancelled)?;
    let k_free = layout.k_free();
    let outlier_handling = config.effective_outlier_handling();
    if outlier_handling != OutlierHandling::None {
        let fdr_q_percent = config.effective_rout_q_percent();
        let cauchy_out = if config.uses_predicted_y_weighting() {
            fit_cauchy_predicted_y_irls(model, layout, obs, init_theta, config, cancelled)?
        } else {
            fit_cauchy_irls(model, layout, obs, init_theta, config, cancelled)?
        };
        if matches!(cauchy_out.status, FitStatus::ImpossibleWeights | FitStatus::Diverged | FitStatus::BadInitialValues) {
            return Ok((cauchy_out, None, 0));
        }
        let pts: Vec<DataPoint> = obs.iter().map(|o| o.point.clone()).collect();
        let sqrt_w: Vec<f64> = obs.iter().map(|o| o.sqrt_weight).collect();
        let w_res: Vec<f64> = obs.iter().zip(cauchy_out.y_hat.iter()).map(|(o, yh)| (o.point.y - yh) * o.sqrt_weight).collect();
        let rout = rout_detect_outliers_mb2006(&pts, &w_res, &sqrt_w, k_free, fdr_q_percent)?;
        let excluded = if outlier_handling == OutlierHandling::Eliminate {
            let mut is_out = vec![false; obs.len()];
            for &idx in &rout.outlier_indices {
                if let Some(flag) = is_out.get_mut(idx) {
                    *flag = true;
                }
            }
            let clean_obs: Vec<ObsRecord> = obs.iter().zip(is_out.iter()).filter(|&(_, &out)| !out).map(|(r, _)| r.clone()).collect();
            if clean_obs.len() <= k_free {
                return Err(FitError::InsufficientData { required: k_free + 1, actual: clean_obs.len() });
            }
            let ex = obs.len() - clean_obs.len();
            *obs = clean_obs;
            ex
        } else {
            0
        };
        let mut ols = if config.uses_predicted_y_weighting() {
            fit_predicted_y_irls(model, layout, obs, &cauchy_out.theta, config, cancelled)?
        } else {
            solve_with_warm_start(model, layout, obs, &cauchy_out.theta, config, cancelled)?
        };
        if ols.status != FitStatus::ImpossibleWeights {
            let mut alt_obs = obs.clone();
            let alt_res = if config.uses_predicted_y_weighting() {
                fit_predicted_y_irls(model, layout, &mut alt_obs, init_theta, config, cancelled)
            } else {
                solve_with_warm_start(model, layout, &alt_obs, init_theta, config, cancelled)
            };
            match alt_res {
                Ok(alt)
                    if (alt.status == FitStatus::Converged && ols.status != FitStatus::Converged)
                        || (alt.status == FitStatus::Converged && alt.weighted_ss < ols.weighted_ss * (1.0 - 1e-12)) =>
                {
                    *obs = alt_obs;
                    ols = alt;
                }
                Err(err) if is_hard_fit_abort(&err) => return Err(err),
                _ => {}
            }
        }
        return Ok((ols, Some(rout), excluded));
    }

    match config.method {
        FitMethod::LeastSquares => {
            let out = if config.uses_predicted_y_weighting() {
                fit_predicted_y_irls(model, layout, obs, init_theta, config, cancelled)?
            } else {
                solve_with_warm_start(model, layout, obs, init_theta, config, cancelled)?
            };
            Ok((out, None, 0))
        }
        FitMethod::PoissonDeviance => Ok((fit_poisson_irls(model, layout, obs, init_theta, config, cancelled)?, None, 0)),
        FitMethod::RobustCauchy => {
            let out = if config.uses_predicted_y_weighting() {
                fit_cauchy_predicted_y_irls(model, layout, obs, init_theta, config, cancelled)?
            } else {
                fit_cauchy_irls(model, layout, obs, init_theta, config, cancelled)?
            };
            Ok((out, None, 0))
        }
        FitMethod::RoutOutlierElimination { .. } => {
            let out = if config.uses_predicted_y_weighting() {
                fit_predicted_y_irls(model, layout, obs, init_theta, config, cancelled)?
            } else {
                solve_with_warm_start(model, layout, obs, init_theta, config, cancelled)?
            };
            Ok((out, None, 0))
        }
    }
}

pub(in crate::solver) struct FinalizedUncertainty {
    pub(in crate::solver) cov: CovarianceDiagnostics,
    pub(in crate::solver) identifiability: Assessment,
    pub(in crate::solver) cov_unscaled: Option<DenseMatrix>,
    pub(in crate::solver) hougaard: Vec<f64>,
    pub(in crate::solver) curvature: Option<BatesWattsCurvature>,
    pub(in crate::solver) relative_offset_orthogonality: Option<f64>,
    pub(in crate::solver) profile_cis: Vec<(CiBound, CiBound)>,
    pub(in crate::solver) t_crit: f64,
    pub(in crate::solver) sigma_w: f64,
    pub(in crate::solver) exact_zero_var: bool,
}

fn mask_unstable_cov_slot(cov: &mut CovarianceDiagnostics, u: usize) {
    if let Some(v) = cov.standard_errors.get_mut(u) {
        *v = f64::NAN;
    }
    if let Some(v) = cov.symmetric_ci_lower.get_mut(u) {
        *v = f64::NAN;
    }
    if let Some(v) = cov.symmetric_ci_upper.get_mut(u) {
        *v = f64::NAN;
    }
    if let Some(row) = cov.covariance_matrix.get_mut(u) {
        row.fill(f64::NAN);
    }
    for row in &mut cov.covariance_matrix {
        if let Some(cell) = row.get_mut(u) {
            *cell = f64::NAN;
        }
    }
    if let Some(row) = cov.correlation_matrix.get_mut(u) {
        row.fill(f64::NAN);
    }
    for row in &mut cov.correlation_matrix {
        if let Some(cell) = row.get_mut(u) {
            *cell = f64::NAN;
        }
    }
}

fn compute_sigma_w(weighted_res: &[f64], ss_within_total: f64, df: usize) -> f64 {
    if df == 0 {
        return f64::NAN;
    }
    let (scale, ssq) = if ss_within_total > 0.0 && ss_within_total.is_finite() {
        scaled_sum_squares(weighted_res.iter().copied().chain(std::iter::once(ss_within_total.sqrt())))
    } else {
        scaled_sum_squares(weighted_res.iter().copied())
    };
    if scale.is_finite() && ssq.is_finite() { scale * (ssq / (df as f64)).sqrt() } else { f64::NAN }
}

fn apply_greedy_hessian_reduction(
    j_mat: &DenseMatrix,
    theta: &[f64],
    sigma_w: f64,
    df: usize,
    is_poisson: bool,
    config: &SolverConfig,
    cov: &mut CovarianceDiagnostics,
) -> Result<identifiability::GreedyHessianReduction, FitError> {
    let red = identifiability::greedy_hessian_reduction_from_jacobian(j_mat, identifiability::hessian_kappa_threshold())?;
    if !red.unstable_indices.is_empty() && !red.stable_indices.is_empty() {
        let j_stable = identifiability::submatrix_columns(j_mat, &red.stable_indices)?;
        let Some(theta_stable) = red.stable_indices.iter().map(|&i| theta.get(i).copied()).collect::<Option<Vec<f64>>>() else {
            return Err(FitError::InvalidParameter { name: "theta", reason: "stable parameter index out of bounds".to_owned() });
        };
        let cov_stable = if is_poisson {
            compute_poisson_covariance_diagnostics(&j_stable, df, &theta_stable, config.confidence)?
        } else {
            compute_covariance_diagnostics_from_sigma(&j_stable, sigma_w, df, &theta_stable, config.confidence)?
        };
        for (sub_i, &orig_i) in red.stable_indices.iter().enumerate() {
            if let (Some(&se), Some(dst)) = (cov_stable.standard_errors.get(sub_i), cov.standard_errors.get_mut(orig_i)) {
                *dst = se;
            }
            if let (Some(&lo), Some(dst)) = (cov_stable.symmetric_ci_lower.get(sub_i), cov.symmetric_ci_lower.get_mut(orig_i)) {
                *dst = lo;
            }
            if let (Some(&hi), Some(dst)) = (cov_stable.symmetric_ci_upper.get(sub_i), cov.symmetric_ci_upper.get_mut(orig_i)) {
                *dst = hi;
            }
            if let (Some(&dep), Some(dst)) = (cov_stable.dependencies.get(sub_i), cov.dependencies.get_mut(orig_i)) {
                *dst = dep;
            }
            for (sub_j, &orig_j) in red.stable_indices.iter().enumerate() {
                if let Some(v) = cov_stable.covariance_matrix.get(sub_i).and_then(|r| r.get(sub_j)).copied()
                    && let Some(cell) = cov.covariance_matrix.get_mut(orig_i).and_then(|r| r.get_mut(orig_j))
                {
                    *cell = v;
                }
                if let Some(v) = cov_stable.correlation_matrix.get(sub_i).and_then(|r| r.get(sub_j)).copied()
                    && let Some(cell) = cov.correlation_matrix.get_mut(orig_i).and_then(|r| r.get_mut(orig_j))
                {
                    *cell = v;
                }
            }
        }
        cov.numerical_rank = cov_stable.numerical_rank;
    } else if !red.unstable_indices.is_empty() && red.stable_indices.is_empty() {
        cov.numerical_rank = 0;
    }
    for &u in &red.unstable_indices {
        mask_unstable_cov_slot(cov, u);
    }
    Ok(red)
}

struct FitCurvatureOpts<'a> {
    sigma_w: f64,
    df: usize,
    is_poisson: bool,
    config: &'a SolverConfig,
    hougaard_enabled: bool,
    curvature_enabled: bool,
}

fn compute_fit_hougaard_and_curvature(
    eval: SolverEvalCtx<'_>,
    lm_out: &LmRunOutput,
    cov: &CovarianceDiagnostics,
    opts: &FitCurvatureOpts<'_>,
) -> (Vec<f64>, Option<BatesWattsCurvature>, Option<f64>) {
    let SolverEvalCtx { model, layout, obs, .. } = eval;
    let FitCurvatureOpts { sigma_w, df, is_poisson, config, hougaard_enabled, curvature_enabled } = *opts;
    let k_free = layout.k_free();
    let rel_offset_only =
        if curvature_enabled && k_free > 10 { compute_relative_offset_orthogonality(&lm_out.j_mat, &lm_out.weighted_res, df) } else { None };
    if !hougaard_enabled
        || k_free == 0
        || k_free > 10
        || cov.standard_errors.len() < k_free
        || cov.correlation_matrix.len() < k_free
        || cov.standard_errors.iter().all(|v| !v.is_finite())
    {
        return (vec![f64::NAN; k_free], None, rel_offset_only);
    }
    let sqrt_w_opt: Option<Vec<f64>> = if is_poisson {
        if obs.len() == lm_out.y_hat.len() && lm_out.y_hat.iter().all(|&yh| yh.is_finite() && yh > 0.0) {
            let weights: Vec<f64> = obs.iter().zip(lm_out.y_hat.iter()).map(|(rec, &yh)| ((rec.rep_n.max(1) as f64) / yh).sqrt()).collect();
            weights.iter().all(|w| w.is_finite()).then_some(weights)
        } else {
            None
        }
    } else {
        Some(obs.iter().map(|o| o.sqrt_weight).collect())
    };
    let Some(sqrt_w) = sqrt_w_opt else {
        return (vec![f64::NAN; k_free], None, None);
    };
    let mut flat_p = vec![0.0_f64; layout.n_datasets * layout.p_model];
    if is_poisson {
        let g1 = compute_hougaard_skewness_from_cov_into(
            &lm_out.theta,
            &sqrt_w,
            &lm_out.j_mat,
            &cov.standard_errors,
            &cov.correlation_matrix,
            sigma_w,
            |th, out| eval_predictions_into(model, layout, obs, th, &mut flat_p, out),
        );
        return (g1, None, None);
    }
    let joint = JointCurvatureInputs {
        theta: &lm_out.theta,
        sqrt_weights: &sqrt_w,
        weighted_res: &lm_out.weighted_res,
        j_mat: &lm_out.j_mat,
        se: &cov.standard_errors,
        corr: &cov.correlation_matrix,
        sigma_w,
        df,
        confidence: config.confidence,
        compute_curvature: curvature_enabled,
    };
    compute_hougaard_and_curvature_from_cov_into(&joint, |th, out| eval_predictions_into(model, layout, obs, th, &mut flat_p, out))
}

fn reconcile_unstable_uncertainty(
    out: &mut FinalizedUncertainty,
    unstable_from_reduction: &[usize],
    k_free: usize,
    cov_df: usize,
    cov_ss: f64,
    j_mat: &DenseMatrix,
) {
    let mut newly_masked = false;
    for (u, &is_u) in out.identifiability.unstable.iter().enumerate() {
        if is_u {
            mask_unstable_cov_slot(&mut out.cov, u);
            if let Some(slot) = out.profile_cis.get_mut(u) {
                *slot = (CiBound::Open, CiBound::Open);
            }
            if let Some(h) = out.hougaard.get_mut(u) {
                *h = f64::NAN;
            }
            if !unstable_from_reduction.contains(&u) {
                newly_masked = true;
            }
        }
    }
    if out.identifiability.unstable.iter().any(|&u| u) {
        out.curvature = None;
        out.relative_offset_orthogonality = None;
    }
    if newly_masked {
        let remaining_stable: Vec<usize> = (0..k_free).filter(|&i| !out.identifiability.unstable.get(i).copied().unwrap_or(false)).collect();
        out.cov_unscaled =
            if remaining_stable.is_empty() { None } else { unscaled_cov_for_stable_subspace(&out.cov, cov_df, cov_ss, j_mat, &remaining_stable) };
    }
}

fn clear_cov_for_constant_zero_var(cov: &mut CovarianceDiagnostics) {
    cov.standard_errors.fill(f64::NAN);
    cov.symmetric_ci_lower.fill(f64::NAN);
    cov.symmetric_ci_upper.fill(f64::NAN);
    for row in &mut cov.covariance_matrix {
        row.fill(f64::NAN);
    }
    for row in &mut cov.correlation_matrix {
        row.fill(f64::NAN);
    }
}

pub(in crate::solver) fn dataset_is_x_saturated_or_constant_y(points: &[DataPoint], layout: &ParameterLayout, ds_local_idx: usize) -> bool {
    let mut xs = Vec::with_capacity(points.len());
    let mut ys = Vec::with_capacity(points.len());
    let mut is_scalar_x = true;
    for pt in points {
        if !pt.y.is_finite() {
            continue;
        }
        if pt.x.len() != 1 {
            is_scalar_x = false;
        }
        let x0 = pt.x0();
        if !x0.is_finite() {
            continue;
        }
        xs.push(x0);
        ys.push(pt.y);
    }
    if ys.is_empty() || curvebook_math::varies_only_by_rounding(&ys) {
        return true;
    }
    if !is_scalar_x {
        return false;
    }
    let p_free = layout.bindings.get(ds_local_idx).map_or(layout.p_model, |bs| bs.iter().filter(|b| matches!(b, ParamBinding::Free(_))).count());
    p_free > 0 && distinct_x_levels(&mut xs) <= p_free
}

fn distinct_x_levels(xs: &mut [f64]) -> usize {
    xs.sort_by(f64::total_cmp);
    let Some((&first, rest)) = xs.split_first() else {
        return 0;
    };
    let mut distinct = 1_usize;
    let mut prev = first;
    for &x in rest {
        if (x - prev).abs() > 16.0 * f64::EPSILON * x.abs().max(prev.abs()) {
            distinct += 1;
            prev = x;
        }
    }
    distinct
}

fn is_exact_zero_residual_fit(
    obs: &[ObsRecord],
    weighted_res: &[f64],
    y_hat: &[f64],
    weighted_ss: f64,
    ss_within_total: f64,
    df: usize,
    is_poisson: bool,
) -> bool {
    !is_poisson && df > 0 && ss_within_total == 0.0 && is_rounding_dust_residuals(obs, weighted_res, y_hat, weighted_ss)
}

pub(in crate::solver) fn finalize_fit_uncertainty(
    eval: SolverEvalCtx<'_>,
    lm_out: &mut LmRunOutput,
    df: usize,
    ss_within_total: f64,
    config: &SolverConfig,
) -> Result<FinalizedUncertainty, FitError> {
    let SolverEvalCtx { layout, obs, cancelled, .. } = eval;
    let k_free = layout.k_free();
    if config.method == FitMethod::RobustCauchy {
        return Ok(FinalizedUncertainty {
            cov: CovarianceDiagnostics {
                standard_errors: vec![f64::NAN; k_free],
                symmetric_ci_lower: vec![f64::NAN; k_free],
                symmetric_ci_upper: vec![f64::NAN; k_free],
                covariance_matrix: Vec::new(),
                correlation_matrix: Vec::new(),
                dependencies: vec![f64::NAN; k_free],
                numerical_rank: 0,
                ambiguous: false,
            },
            identifiability: Assessment::default(),
            cov_unscaled: None,
            hougaard: vec![f64::NAN; k_free],
            curvature: None,
            relative_offset_orthogonality: None,
            profile_cis: vec![(CiBound::Open, CiBound::Open); k_free],
            t_crit: f64::NAN,
            sigma_w: f64::NAN,
            exact_zero_var: false,
        });
    }
    let is_poisson = config.method == FitMethod::PoissonDeviance;
    let effective_mode =
        config.identifiability_mode.or_else(|| config.identify_unstable_parameters.then_some(IdentifiabilityMode::IdentifyUnstableParameters));
    let report_all = effective_mode == Some(IdentifiabilityMode::ReportAll);
    let (sigma_w, t_crit) = if is_poisson {
        (if df > 0 { 1.0 } else { f64::NAN }, if df > 0 { norm_two_sided_isf(config.confidence.alpha()).unwrap_or(f64::NAN) } else { f64::NAN })
    } else {
        (
            compute_sigma_w(&lm_out.weighted_res, ss_within_total, df),
            if df > 0 { student_t_two_sided_isf(config.confidence.alpha(), df as f64).unwrap_or(f64::NAN) } else { f64::NAN },
        )
    };
    let mut cov = if is_poisson {
        compute_poisson_covariance_diagnostics(&lm_out.j_mat, df, &lm_out.theta, config.confidence)?
    } else {
        compute_covariance_diagnostics_from_sigma(&lm_out.j_mat, sigma_w, df, &lm_out.theta, config.confidence)?
    };
    let full_cov_ambiguous = cov.ambiguous;

    // Greedy Hessian reduction under `IdentifiabilityMode::IdentifyUnstableParameters` (§2.5.1):
    // drop maximally ill-conditioned rows/columns while keeping well-conditioned parameters' SE/CIs.
    let greedy_reduction = if effective_mode == Some(IdentifiabilityMode::IdentifyUnstableParameters)
        && k_free > 0
        && df > 0
        && lm_out.status.is_converged_or_ambiguous()
    {
        Some(apply_greedy_hessian_reduction(&lm_out.j_mat, &lm_out.theta, sigma_w, df, is_poisson, config, &mut cov)?)
    } else {
        None
    };

    if report_all {
        cov.ambiguous = false;
    } else if full_cov_ambiguous && lm_out.status == FitStatus::Converged {
        lm_out.status = FitStatus::Ambiguous;
    }

    let constant_zero_var = is_exact_zero_residual_fit(obs, &lm_out.weighted_res, &lm_out.y_hat, lm_out.weighted_ss, ss_within_total, df, is_poisson);
    if constant_zero_var {
        clear_cov_for_constant_zero_var(&mut cov);
    }

    let unstable_from_reduction: Vec<usize> = greedy_reduction.as_ref().map(|r| r.unstable_indices.clone()).unwrap_or_default();
    let has_reduced_stable = greedy_reduction.as_ref().is_some_and(|r| !r.unstable_indices.is_empty() && !r.stable_indices.is_empty());
    let (cov_df, cov_ss) = if is_poisson { (1, 1.0) } else { (df, lm_out.weighted_ss) };
    let cov_unscaled = if constant_zero_var {
        None
    } else if let Some(red) = greedy_reduction.as_ref().filter(|r| !r.unstable_indices.is_empty()) {
        if red.stable_indices.is_empty() { None } else { unscaled_cov_for_stable_subspace(&cov, cov_df, cov_ss, &lm_out.j_mat, &red.stable_indices) }
    } else {
        unscaled_cov_from_diag_or_j(&cov, cov_df, cov_ss, &lm_out.j_mat)
    };

    let full_rank = cov.numerical_rank == k_free;
    let hougaard_enabled =
        !constant_zero_var && config.compute_hougaard && full_rank && !cov.ambiguous && df > 0 && lm_out.status.is_converged_or_ambiguous();
    let curvature_enabled = hougaard_enabled && !is_poisson && unstable_from_reduction.is_empty() && lm_out.status == FitStatus::Converged;
    let (mut hougaard, curvature, relative_offset_orthogonality) = compute_fit_hougaard_and_curvature(
        eval,
        lm_out,
        &cov,
        &FitCurvatureOpts { sigma_w, df, is_poisson, config, hougaard_enabled, curvature_enabled },
    );

    let bounds = layout.bounds();
    let profile_computed = !constant_zero_var
        && config.compute_profile_ci
        && k_free > 0
        && df > 0
        && ((full_rank && !cov.ambiguous) || has_reduced_stable)
        && lm_out.status.is_converged_or_ambiguous();
    let mut profile_cis = if constant_zero_var {
        vec![(CiBound::Unavailable, CiBound::Unavailable); k_free]
    } else {
        match config.method {
            FitMethod::RobustCauchy => vec![(CiBound::Open, CiBound::Open); k_free],
            FitMethod::PoissonDeviance => {
                if profile_computed {
                    let cis = compute_deviance_profile_likelihood_cis_checked(
                        &lm_out.theta,
                        lm_out.weighted_ss,
                        &cov,
                        &bounds,
                        config.confidence,
                        cancelled,
                        |fixed_idx, fixed_val, seed| solve_profile_subproblem_poisson(eval, seed, fixed_idx, fixed_val, &unstable_from_reduction),
                    );
                    check_fit_abort(cancelled)?;
                    cis
                } else if has_reduced_stable {
                    let mut cov_tmp = cov.clone();
                    cov_tmp.ambiguous = false;
                    wald_ci_bounds(&cov_tmp, df)
                } else {
                    wald_ci_bounds(&cov, df)
                }
            }
            FitMethod::LeastSquares | FitMethod::RoutOutlierElimination { .. } => {
                if profile_computed {
                    let mut wy2_acc = NeumaierSum::new();
                    for o in obs {
                        let wy = o.sqrt_weight * o.point.y;
                        wy2_acc.add(wy * wy);
                    }
                    wy2_acc.add(ss_within_total);
                    let profile_inputs = ProfileCiInputs {
                        theta_hat: &lm_out.theta,
                        ss_min: lm_out.weighted_ss,
                        ss_scale: Some(wy2_acc.total()),
                        df,
                        cov_diag: &cov,
                        bounds: &bounds,
                        confidence: config.confidence,
                        cancelled,
                        exact_zero_var: Some(constant_zero_var),
                    };
                    let cis = compute_profile_likelihood_cis_checked(&profile_inputs, |fixed_idx, fixed_val, seed| {
                        solve_profile_subproblem(eval, seed, fixed_idx, fixed_val, &unstable_from_reduction, ss_within_total)
                    });
                    check_fit_abort(cancelled)?;
                    cis
                } else if has_reduced_stable {
                    let mut cov_tmp = cov.clone();
                    cov_tmp.ambiguous = false;
                    wald_ci_bounds(&cov_tmp, df)
                } else {
                    wald_ci_bounds(&cov, df)
                }
            }
        }
    };
    for &u in &unstable_from_reduction {
        if let Some(slot) = profile_cis.get_mut(u) {
            *slot = (CiBound::Open, CiBound::Open);
        }
        if let Some(h) = hougaard.get_mut(u) {
            *h = f64::NAN;
        }
    }

    let mut identifiability = if let Some(mode) = effective_mode
        && k_free > 0
        && matches!(lm_out.status, FitStatus::Converged | FitStatus::Ambiguous | FitStatus::HitMaxIters)
    {
        let assess_inputs = identifiability::AssessModeInputs {
            layout,
            obs,
            jacobian: &lm_out.j_mat,
            df,
            dependencies: &cov.dependencies,
            profile_cis: profile_computed.then_some(profile_cis.as_slice()),
            greedy: greedy_reduction.as_ref(),
            cov_ambiguous: full_cov_ambiguous,
        };
        identifiability::assess_for_mode(mode, &assess_inputs)?
    } else {
        Assessment::default()
    };
    if !matches!(lm_out.status, FitStatus::Converged | FitStatus::Ambiguous) && matches!(identifiability.fit, FitIdentifiability::Identifiable) {
        identifiability.fit = FitIdentifiability::NotAssessed;
    }
    let mut out = FinalizedUncertainty {
        cov,
        identifiability,
        cov_unscaled,
        hougaard,
        curvature,
        relative_offset_orthogonality,
        profile_cis,
        t_crit,
        sigma_w,
        exact_zero_var: constant_zero_var,
    };
    if !constant_zero_var && effective_mode == Some(IdentifiabilityMode::IdentifyUnstableParameters) && !out.identifiability.unstable.is_empty() {
        reconcile_unstable_uncertainty(&mut out, &unstable_from_reduction, k_free, cov_df, cov_ss, &lm_out.j_mat);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::compute_covariance_diagnostics;
    use curvebook_doc::ConfidenceLevel;

    fn make_orthogonal_jacobian() -> DenseMatrix {
        // Orthogonal 4x2 Jacobian: col 0 has ||j0||^2 = 4, col 1 has ||j1||^2 = 16.
        let mut j = DenseMatrix::zeros(4, 2).expect("j");
        for (r, &v) in [1.0, 1.0, 1.0, 1.0].iter().enumerate() {
            if let Some(cell) = j.get_mut(r, 0) {
                *cell = v;
            }
        }
        for (r, &v) in [2.0, -2.0, 2.0, -2.0].iter().enumerate() {
            if let Some(cell) = j.get_mut(r, 1) {
                *cell = v;
            }
        }
        j
    }

    fn make_finalized(j: &DenseMatrix, unstable: Vec<bool>) -> FinalizedUncertainty {
        let cov_ss = 0.8_f64;
        let cov_df = 2_usize;
        let theta = [1.0, 2.0];
        let cov = compute_covariance_diagnostics(j, cov_ss, cov_df, &theta, ConfidenceLevel::default()).expect("cov");
        let cov_unscaled = unscaled_cov_from_diag_or_j(&cov, cov_df, cov_ss, j);
        FinalizedUncertainty {
            cov,
            identifiability: Assessment { unstable, ..Assessment::default() },
            cov_unscaled,
            hougaard: vec![0.05, 0.12],
            curvature: None,
            relative_offset_orthogonality: None,
            profile_cis: vec![(CiBound::Finite(0.5), CiBound::Finite(1.5)), (CiBound::Finite(1.5), CiBound::Finite(2.5))],
            t_crit: 4.302_652_729_911_275,
            sigma_w: (cov_ss / (cov_df as f64)).sqrt(),
            exact_zero_var: false,
        }
    }

    #[test]
    fn reconcile_unstable_uncertainty_masks_newly_unstable_slot_and_rebuilds_stable_subspace_cov() {
        let j = make_orthogonal_jacobian();
        let mut out = make_finalized(&j, vec![false, true]);
        assert!(out.cov.standard_errors[1].is_finite());

        reconcile_unstable_uncertainty(&mut out, &[], 2, 2, 0.8, &j);

        assert!(out.cov.standard_errors[0].is_finite());
        assert!(out.cov.standard_errors[1].is_nan());
        assert!(out.cov.symmetric_ci_lower[1].is_nan());
        assert!(out.cov.symmetric_ci_upper[1].is_nan());
        assert_eq!(out.profile_cis[0], (CiBound::Finite(0.5), CiBound::Finite(1.5)));
        assert_eq!(out.profile_cis[1], (CiBound::Open, CiBound::Open));
        assert!((out.hougaard[0] - 0.05).abs() < 1e-12);
        assert!(out.hougaard[1].is_nan());

        let cov_u = out.cov_unscaled.as_ref().expect("stable subspace cov_unscaled");
        // Col 0 has J0^T J0 = 4.0 => unscaled variance = 0.25; slot 1 is excluded (0.0).
        assert!((cov_u.get(0, 0).unwrap_or(f64::NAN) - 0.25).abs() < 1e-12);
        assert!(cov_u.get(1, 1).unwrap_or(f64::NAN).abs() < 1e-12);
    }

    #[test]
    fn reconcile_unstable_uncertainty_clears_cov_unscaled_when_all_parameters_newly_unstable() {
        let j = make_orthogonal_jacobian();
        let mut out = make_finalized(&j, vec![true, true]);

        reconcile_unstable_uncertainty(&mut out, &[], 2, 2, 0.8, &j);

        assert!(out.cov_unscaled.is_none());
        assert!(out.cov.standard_errors.iter().all(|v| v.is_nan()));
        assert!(out.hougaard.iter().all(|v| v.is_nan()));
        assert_eq!(out.profile_cis, vec![(CiBound::Open, CiBound::Open); 2]);
    }
}

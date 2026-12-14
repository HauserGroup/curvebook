//! Shared-parameter global fits and independent per-dataset fits.
//!
//! References:
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{CiBound, FitMethod, FittedCurveOverlay, IdentifiabilityMode, OutlierHandling, ParameterRule, ParameterScope};
use curvebook_math::sum::NeumaierSum;

use crate::diagnostics::{CovarianceDiagnostics, RoutDetectionResult, compute_information_criteria, compute_rsdr};
use crate::dsl::SharedFitBudget;
use crate::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use crate::library::ParametricModel;
use crate::solver::assembly::{DatasetAssemblyConfig, ParamSummaryInputs, assemble_dataset_results, build_fitted_parameter_summaries};
use crate::solver::fit::{finalize_fit_uncertainty, solve_lm_by_method};
use crate::solver::identifiability;
use crate::solver::identifiability::Assessment;
use crate::solver::inference::{
    ResidualDiagnosticsBundle, compute_adj_r_squared, compute_adj_r_squared_with_df, compute_poisson_gof, compute_r_squared,
    compute_residual_diagnostics, compute_rmse, compute_studentized_residuals, compute_weighted_gof, information_criteria_from_poisson_ll,
    poisson_information_criteria, poisson_log_likelihood_from_obs, predicted_y_neg_log_weight_sum, rout_detect_outliers_mb2006,
};
use crate::solver::irls::{fit_cauchy_irls, fit_cauchy_predicted_y_irls, fit_poisson_irls, fit_predicted_y_irls};
use crate::solver::layout::{
    MAX_FIT_FREE_PARAMETERS, ObsRecord, ParamBinding, ParameterLayout, SolverEvalCtx, build_observations_with_source, check_fit_abort,
    collect_column_title_values, obs_replicate_count, obs_ss_within, rules_for_dataset, try_alloc_square_f64_matrix, uses_replicate_summary_moments,
};
use crate::solver::lm::solve_with_warm_start;
use crate::solver::results::{FittedDatasetResult, InferenceAvailability, InterpolatedUnknown, NonlinearFitResult, SolverConfig};
use crate::types::{DatasetSeries, DerivedScalar, HookContext, UnknownResponse, per_dataset_parameter_key};

pub(in crate::solver) fn fit_single_or_shared(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    config: &SolverConfig,
    layout: ParameterLayout,
    mut obs: Vec<ObsRecord>,
    cancelled: Option<&AtomicBool>,
) -> Result<NonlinearFitResult, FitError> {
    let k_free = layout.k_free();
    let use_rep_moments = uses_replicate_summary_moments(config);
    let centered = crate::solver::poly::prepare_centered_solve(model, &layout, &obs, datasets);
    let active_model: &dyn ParametricModel = centered.as_ref().map_or(model, |c| &c.ctx.model);
    let active_layout: &ParameterLayout = centered.as_ref().map_or(&layout, |c| &c.c_layout);
    let init_u: Vec<f64> = active_layout.u_init();
    let (mut lm_out, rout_result, n_outliers_excluded) = solve_lm_by_method(active_model, active_layout, &mut obs, &init_u, config, cancelled)?;
    let rel_bound_hits = active_layout.relational_bound_hits(&lm_out.theta);
    if active_layout.has_relational {
        let theta_orig = active_layout.u_to_theta(&lm_out.theta);
        lm_out.j_mat = active_layout.jacobian_u_to_orig(&lm_out.j_mat, &theta_orig);
        lm_out.theta = theta_orig;
    }

    let ss_within_total = if use_rep_moments && config.method != FitMethod::PoissonDeviance { obs_ss_within(&obs) } else { 0.0 };
    lm_out.weighted_ss += ss_within_total;
    let n_obs = obs_replicate_count(&obs);
    let df = n_obs.saturating_sub(k_free);

    let is_robust = config.method == FitMethod::RobustCauchy;
    let inference_availability = if is_robust { InferenceAvailability::NotApplicableInRobustMode } else { InferenceAvailability::Available };
    let unc = finalize_fit_uncertainty(SolverEvalCtx::new(active_model, active_layout, &obs, cancelled), &mut lm_out, df, ss_within_total, config)?;
    let mapped_raw = centered.as_ref().map(|c| c.ctx.transform_to_raw(&lm_out, &unc, df, config));
    let report_all = config.identifiability_mode == Some(IdentifiabilityMode::ReportAll);
    let (sum_theta, sum_cov, sum_hougaard, sum_profile_cis) = match &mapped_raw {
        Some(raw) => (raw.theta.as_slice(), &raw.cov, raw.hougaard.as_slice(), raw.profile_cis.as_slice()),
        None => (lm_out.theta.as_slice(), &unc.cov, unc.hougaard.as_slice(), unc.profile_cis.as_slice()),
    };
    let parameters = build_fitted_parameter_summaries(
        &layout,
        &ParamSummaryInputs {
            theta: sum_theta,
            cov: sum_cov,
            hougaard: sum_hougaard,
            profile_cis: sum_profile_cis,
            unstable: &unc.identifiability.unstable,
            rel_bound_hits: &rel_bound_hits,
            inference_availability,
            report_all,
        },
    );

    let mut raw_rss_acc = NeumaierSum::new();
    let mut y_mean_acc = NeumaierSum::new();
    for (rec, &yh) in obs.iter().zip(lm_out.y_hat.iter()) {
        let diff = rec.point.y - yh;
        let w_rep = rec.rep_n as f64;
        raw_rss_acc.add(w_rep * diff * diff);
        raw_rss_acc.add(rec.raw_ss_within);
        y_mean_acc.add(w_rep * rec.point.y);
    }
    let raw_rss = raw_rss_acc.total();
    let y_mean = y_mean_acc.total() / (n_obs as f64);
    let mut tss_acc = NeumaierSum::new();
    for rec in &obs {
        let d = rec.point.y - y_mean;
        tss_acc.add((rec.rep_n as f64) * d * d);
        tss_acc.add(rec.raw_ss_within);
    }
    let tss = tss_acc.total();
    let is_robust = config.method == FitMethod::RobustCauchy;
    let is_poisson = config.method == FitMethod::PoissonDeviance;
    let r_squared = compute_r_squared(raw_rss, tss, n_obs);
    let adj_r_squared = compute_adj_r_squared(r_squared, n_obs, df);
    let rmse = compute_rmse(raw_rss, n_obs);
    let rsd = if df > 0 && !is_robust { (raw_rss / (df as f64)).sqrt() } else { f64::NAN };
    let any_pre_summarized = datasets.iter().any(|d| d.is_pre_summarized);
    let w_gof = if !is_robust && !is_poisson { compute_weighted_gof(&obs, lm_out.weighted_ss, n_obs, df) } else { Default::default() };
    let poisson_gof = if is_poisson && !any_pre_summarized { compute_poisson_gof(&obs, &lm_out.y_hat, df) } else { None };

    let likelihood_criteria_availability = config.likelihood_criteria_availability();
    let predicted_y_neg_log_weight_sum =
        if !is_robust && !is_poisson && config.uses_predicted_y_weighting() { predicted_y_neg_log_weight_sum(&obs) } else { None };
    let ic = if !likelihood_criteria_availability.is_available() {
        None
    } else if is_poisson {
        if !any_pre_summarized { poisson_information_criteria(&obs, &lm_out.y_hat, k_free) } else { None }
    } else {
        compute_information_criteria(lm_out.weighted_ss, n_obs, k_free).ok()
    };
    let all_stud = if is_robust {
        Vec::new()
    } else {
        compute_studentized_residuals(&lm_out.j_mat, &lm_out.weighted_res, unc.cov_unscaled.as_ref(), unc.sigma_w, unc.cov.ambiguous)
    };
    let mut assembled = assemble_dataset_results(
        active_model,
        active_layout,
        datasets,
        &obs,
        &lm_out,
        &all_stud,
        &DatasetAssemblyConfig {
            cov_unscaled: if df > 0 { unc.cov_unscaled.as_ref() } else { None },
            cov: &unc.cov,
            parameters: &parameters,
            sigma_w: unc.sigma_w,
            t_crit: unc.t_crit,
            rsd,
            ambiguous: unc.cov.ambiguous || unc.identifiability.fit.is_ambiguous(),
            solver: config,
        },
    )?;
    let cov = mapped_raw.map_or(unc.cov, |raw| {
        if let Some(ds0) = assembled.ds_results.first_mut() {
            ds0.params = raw.theta;
            ds0.centered_poly_eval = centered.as_ref().map(|c| {
                let (mu_x, s_x) = c.ctx.model.centering();
                (mu_x, s_x, lm_out.theta.clone())
            });
        }
        raw.cov
    });

    let raw_residuals_all: Vec<f64> = obs.iter().zip(lm_out.y_hat.iter()).map(|(o, yh)| o.point.y - yh).collect();
    let rsdr = if is_robust {
        let abs_res: Vec<f64> = obs.iter().zip(raw_residuals_all.iter()).map(|(o, r)| (r * o.sqrt_weight).abs()).collect();
        Some(compute_rsdr(&abs_res, k_free))
    } else {
        None
    };
    let res_diag = compute_residual_diagnostics(&obs, &assembled.ds_results, &lm_out.y_hat, &raw_residuals_all, lm_out.weighted_ss, df, config);
    let has_shared_parameters = assembled.ds_results.len() > 1;
    let mut ds_results = assembled.ds_results;
    if ds_results.len() == 1 {
        let ds0 = &mut ds_results[0];
        ds0.identifiability = unc.identifiability.fit.clone();
        ds0.k_free = k_free;
        ds0.df = df;
        ds0.weighted_ss = lm_out.weighted_ss;
        ds0.aic_c = ic.as_ref().map(|x| x.aicc);
        ds0.bic = ic.as_ref().map(|x| x.bic);
        ds0.likelihood_criteria_availability = likelihood_criteria_availability;
        ds0.normality = res_diag.normality.clone();
        ds0.normality_anderson_darling = res_diag.normality_anderson_darling.clone();
        ds0.normality_lilliefors_ks = res_diag.normality_lilliefors_ks.clone();
        ds0.homoscedasticity = res_diag.homoscedasticity.clone();
        ds0.lack_of_fit = res_diag.lack_of_fit.clone();
        ds0.n_outliers = rout_result.as_ref().map_or(n_outliers_excluded, |r| r.outlier_indices.len().max(n_outliers_excluded));
        ds0.predicted_y_neg_log_weight_sum = predicted_y_neg_log_weight_sum;
        ds0.poisson_ll = if is_poisson && !any_pre_summarized { poisson_log_likelihood_from_obs(&obs, &lm_out.y_hat) } else { None };
        ds0.adj_r_squared = adj_r_squared;
        ds0.rmse = rmse;
        ds0.weighted_r_squared = w_gof.weighted_r_squared;
        ds0.weighted_adj_r_squared = w_gof.weighted_adj_r_squared;
        ds0.weighted_rmse = w_gof.weighted_rmse;
        ds0.weighted_sy_x = w_gof.weighted_sy_x;
        ds0.poisson_gof = poisson_gof.clone();
    } else {
        for (ds_local_idx, ds_res) in ds_results.iter_mut().enumerate() {
            ds_res.identifiability = unc.identifiability.fit.clone();
            ds_res.likelihood_criteria_availability = likelihood_criteria_availability;
            ds_res.adj_r_squared = compute_adj_r_squared_with_df(ds_res.r_squared, ds_res.n_obs, ds_res.effective_df_or());
            ds_res.rmse = compute_rmse(ds_res.ss_residual, ds_res.n_obs);
            if is_poisson && !datasets.get(ds_local_idx).is_some_and(|d| d.is_pre_summarized) {
                let mut ds_obs_sub = Vec::new();
                let mut ds_yh_sub = Vec::new();
                for (rec, &yh) in obs.iter().zip(lm_out.y_hat.iter()) {
                    if rec.ds_local_idx == ds_local_idx {
                        ds_obs_sub.push(rec.clone());
                        ds_yh_sub.push(yh);
                    }
                }
                ds_res.poisson_ll = poisson_log_likelihood_from_obs(&ds_obs_sub, &ds_yh_sub);
                ds_res.poisson_gof = compute_poisson_gof(&ds_obs_sub, &ds_yh_sub, ds_res.df);
            }
        }
    }

    Ok(NonlinearFitResult {
        equation_id: model.id().to_owned(),
        equation_name: model.name().to_owned(),
        fit_method: config.method,
        inference_availability,
        status: lm_out.status,
        identifiability: unc.identifiability.fit,
        iterations: lm_out.iterations,
        n_obs,
        n_outliers_excluded,
        k_free,
        df,
        rss: raw_rss,
        weighted_ss: lm_out.weighted_ss,
        predicted_y_neg_log_weight_sum,
        rsd,
        rsdr,
        r_squared,
        adj_r_squared,
        rmse,
        weighted_r_squared: w_gof.weighted_r_squared,
        weighted_adj_r_squared: w_gof.weighted_adj_r_squared,
        weighted_rmse: w_gof.weighted_rmse,
        weighted_sy_x: w_gof.weighted_sy_x,
        poisson_gof,
        aic_c: ic.as_ref().map(|x| x.aicc),
        bic: ic.as_ref().map(|x| x.bic),
        likelihood_criteria_availability,
        parameters,
        fixed_constants: layout.fixed_constants,
        covariance: cov,
        datasets: ds_results,
        derived_scalars: assembled.derived_scalars,
        runs_test: res_diag.runs_test,
        lack_of_fit: res_diag.lack_of_fit,
        normality: res_diag.normality,
        normality_anderson_darling: res_diag.normality_anderson_darling,
        normality_lilliefors_ks: res_diag.normality_lilliefors_ks,
        homoscedasticity: res_diag.homoscedasticity,
        rout: rout_result,
        interpolated_x: assembled.interpolated_x,
        interpolated_y: assembled.interpolated_y,
        has_shared_parameters,
    })
}

pub(in crate::solver) struct SingleDatasetOutcome {
    pub(in crate::solver) layout: ParameterLayout,
    pub(in crate::solver) theta: Vec<f64>,
    pub(in crate::solver) rel_bound_hits: Vec<bool>,
    pub(in crate::solver) status: FitStatus,
    pub(in crate::solver) iterations: usize,
    pub(in crate::solver) weighted_ss: f64,
    pub(in crate::solver) cov: CovarianceDiagnostics,
    pub(in crate::solver) hougaard: Vec<f64>,
    pub(in crate::solver) profile_cis: Vec<(CiBound, CiBound)>,
    pub(in crate::solver) identifiability: Assessment,
    pub(in crate::solver) ds_result: FittedDatasetResult,
    pub(in crate::solver) derived_scalars: Vec<DerivedScalar>,
    pub(in crate::solver) interpolated_x: Vec<InterpolatedUnknown>,
    pub(in crate::solver) interpolated_y: Vec<InterpolatedUnknown>,
    pub(in crate::solver) obs_moments: Vec<(f64, usize, f64, f64)>,
    pub(in crate::solver) poisson_ll: Option<f64>,
}

/// Shared immutable context for single-dataset independent fits and ROUT prefiltering.
#[derive(Clone, Copy)]
pub(in crate::solver) struct DatasetUnitCtx<'a> {
    pub(in crate::solver) model: &'a dyn ParametricModel,
    pub(in crate::solver) hooks: &'a HookContext<'a>,
    pub(in crate::solver) config: &'a SolverConfig,
    pub(in crate::solver) column_titles: Option<&'a [f64]>,
    pub(in crate::solver) cancelled: Option<&'a AtomicBool>,
}

impl<'a> DatasetUnitCtx<'a> {
    fn with_config(self, config: &'a SolverConfig) -> Self {
        Self { config, ..self }
    }
}

pub(in crate::solver) fn solve_single_dataset_unit(
    ctx: &DatasetUnitCtx<'_>,
    ds: &DatasetSeries,
    ds_ordinal_idx: usize,
    ds_rules: &[ParameterRule],
    seed_override: Option<&[f64]>,
) -> Result<SingleDatasetOutcome, FitError> {
    let DatasetUnitCtx { model, hooks, config, column_titles, cancelled } = *ctx;
    check_fit_abort(cancelled)?;
    let ds_slice = std::slice::from_ref(ds);
    let ds_layout =
        ParameterLayout::build_with_ordinal_offset(model, ds_slice, hooks, ds_rules, &config.relational_constraints, column_titles, ds_ordinal_idx)?;
    let p_d = ds_layout.k_free();
    let use_rep_moments = uses_replicate_summary_moments(config);
    let mut ds_obs = build_observations_with_source(ds_slice, config.weighting, config.weighting_source, use_rep_moments)?;
    let n_d = obs_replicate_count(&ds_obs);
    let min_d = if config.effective_outlier_handling() != OutlierHandling::None { p_d + 1 } else { p_d };
    if n_d < min_d {
        return Err(FitError::InsufficientData { required: min_d, actual: n_d });
    }
    let centered = if seed_override.is_none() { crate::solver::poly::prepare_centered_solve(model, &ds_layout, &ds_obs, ds_slice) } else { None };
    let active_model: &dyn ParametricModel = centered.as_ref().map_or(model, |c| &c.ctx.model);
    let active_layout: &ParameterLayout = centered.as_ref().map_or(&ds_layout, |c| &c.c_layout);
    let init_u: Vec<f64> = seed_override.map_or_else(|| active_layout.u_init(), |s| active_layout.theta_to_u(s));

    let mut lm_out = match config.method {
        FitMethod::LeastSquares | FitMethod::RoutOutlierElimination { .. } => {
            if config.uses_predicted_y_weighting() {
                fit_predicted_y_irls(active_model, active_layout, &mut ds_obs, &init_u, config, cancelled)?
            } else {
                solve_with_warm_start(active_model, active_layout, &ds_obs, &init_u, config, cancelled)?
            }
        }
        FitMethod::PoissonDeviance => fit_poisson_irls(active_model, active_layout, &ds_obs, &init_u, config, cancelled)?,
        FitMethod::RobustCauchy => {
            if config.uses_predicted_y_weighting() {
                fit_cauchy_predicted_y_irls(active_model, active_layout, &mut ds_obs, &init_u, config, cancelled)?
            } else {
                fit_cauchy_irls(active_model, active_layout, &ds_obs, &init_u, config, cancelled)?
            }
        }
    };
    let mut failure_reason: Option<String> = None;
    if config.method == FitMethod::PoissonDeviance
        && lm_out.status.is_converged_or_ambiguous()
        && lm_out.y_hat.iter().any(|&yh| !yh.is_finite() || yh <= 0.0)
    {
        lm_out.status = FitStatus::ImpossibleWeights;
        failure_reason = Some("Poisson deviance regression requires strictly positive fitted means (mu > 0)".to_owned());
    }
    let rel_bound_hits = active_layout.relational_bound_hits(&lm_out.theta);
    if active_layout.has_relational {
        let theta_orig = active_layout.u_to_theta(&lm_out.theta);
        lm_out.j_mat = active_layout.jacobian_u_to_orig(&lm_out.j_mat, &theta_orig);
        lm_out.theta = theta_orig;
    }

    let ss_within_d = if use_rep_moments && config.method != FitMethod::PoissonDeviance { obs_ss_within(&ds_obs) } else { 0.0 };
    lm_out.weighted_ss += ss_within_d;
    let df_d = n_d.saturating_sub(p_d);
    let unc = finalize_fit_uncertainty(SolverEvalCtx::new(active_model, active_layout, &ds_obs, cancelled), &mut lm_out, df_d, ss_within_d, config)?;
    let mapped_raw = centered.as_ref().map(|c| c.ctx.transform_to_raw(&lm_out, &unc, df_d, config));
    let is_robust = config.method == FitMethod::RobustCauchy;
    let inference_availability = if is_robust { InferenceAvailability::NotApplicableInRobustMode } else { InferenceAvailability::Available };
    let report_all = config.identifiability_mode == Some(IdentifiabilityMode::ReportAll);
    let (sub_theta, sub_cov, sub_hougaard, sub_profile_cis) = match &mapped_raw {
        Some(raw) => (raw.theta.as_slice(), &raw.cov, raw.hougaard.as_slice(), raw.profile_cis.as_slice()),
        None => (lm_out.theta.as_slice(), &unc.cov, unc.hougaard.as_slice(), unc.profile_cis.as_slice()),
    };
    let sub_parameters = build_fitted_parameter_summaries(
        &ds_layout,
        &ParamSummaryInputs {
            theta: sub_theta,
            cov: sub_cov,
            hougaard: sub_hougaard,
            profile_cis: sub_profile_cis,
            unstable: &unc.identifiability.unstable,
            rel_bound_hits: &rel_bound_hits,
            inference_availability,
            report_all,
        },
    );

    let mut raw_rss_d = NeumaierSum::new();
    for (rec, &yh) in ds_obs.iter().zip(lm_out.y_hat.iter()) {
        let diff = rec.point.y - yh;
        raw_rss_d.add((rec.rep_n as f64) * diff * diff);
        raw_rss_d.add(rec.raw_ss_within);
    }
    let rsd_d = if df_d > 0 && !is_robust { (raw_rss_d.total() / (df_d as f64)).sqrt() } else { f64::NAN };
    let stud_d = if is_robust || !lm_out.status.is_converged_or_ambiguous() {
        Vec::new()
    } else {
        compute_studentized_residuals(&lm_out.j_mat, &lm_out.weighted_res, unc.cov_unscaled.as_ref(), unc.sigma_w, unc.cov.ambiguous)
    };

    let assembled = assemble_dataset_results(
        active_model,
        active_layout,
        ds_slice,
        &ds_obs,
        &lm_out,
        &stud_d,
        &DatasetAssemblyConfig {
            cov_unscaled: if df_d > 0 { unc.cov_unscaled.as_ref() } else { None },
            cov: &unc.cov,
            parameters: &sub_parameters,
            sigma_w: unc.sigma_w,
            t_crit: unc.t_crit,
            rsd: rsd_d,
            ambiguous: unc.cov.ambiguous || unc.identifiability.fit.is_ambiguous(),
            solver: config,
        },
    )?;

    let mut ds_result = assembled.ds_results.into_iter().next().ok_or(FitError::EmptyInput)?;
    let centered_eval = centered.as_ref().map(|c| {
        let (mu_x, s_x) = c.ctx.model.centering();
        (mu_x, s_x, lm_out.theta.clone())
    });
    let (cov, out_theta, out_hougaard, out_profile_cis) = match mapped_raw {
        Some(raw) => {
            ds_result.params.clone_from(&raw.theta);
            ds_result.centered_poly_eval = centered_eval;
            (raw.cov, raw.theta, raw.hougaard, raw.profile_cis)
        }
        None => (unc.cov, lm_out.theta, unc.hougaard, unc.profile_cis),
    };
    let converged_or_ambig = lm_out.status.is_converged_or_ambiguous();
    let derived = if converged_or_ambig { assembled.derived_scalars.into_iter().next().unwrap_or_default() } else { Vec::new() };
    let is_poisson = config.method == FitMethod::PoissonDeviance;
    let ds_pre_summarized = ds.is_pre_summarized;
    let poisson_ll =
        if converged_or_ambig && is_poisson && !ds_pre_summarized { poisson_log_likelihood_from_obs(&ds_obs, &lm_out.y_hat) } else { None };
    let ds_poisson_gof =
        if converged_or_ambig && is_poisson && !ds_pre_summarized { compute_poisson_gof(&ds_obs, &lm_out.y_hat, df_d) } else { None };
    let ds_w_gof = if converged_or_ambig && !is_robust && !is_poisson {
        compute_weighted_gof(&ds_obs, lm_out.weighted_ss, n_d, df_d)
    } else {
        Default::default()
    };
    let obs_moments = ds_obs.iter().map(|o| (o.sqrt_weight, o.rep_n, o.ss_within, o.raw_ss_within)).collect();
    let (ds_pred_nlw, ds_ic) =
        if converged_or_ambig { compute_independent_ic(config, &ds_obs, lm_out.weighted_ss, n_d, p_d, poisson_ll) } else { (None, None) };
    let ds_diag = if converged_or_ambig {
        compute_residual_diagnostics(&ds_obs, std::slice::from_ref(&ds_result), &lm_out.y_hat, &ds_result.residuals, lm_out.weighted_ss, df_d, config)
    } else {
        ds_result.runs_test = None;
        ResidualDiagnosticsBundle {
            runs_test: None,
            lack_of_fit: None,
            normality: None,
            normality_anderson_darling: None,
            normality_lilliefors_ks: None,
            homoscedasticity: None,
        }
    };
    ds_result.status = lm_out.status;
    ds_result.failure_reason = failure_reason;
    ds_result.identifiability = unc.identifiability.fit.clone();
    ds_result.ambiguous = converged_or_ambig && (cov.ambiguous || unc.identifiability.fit.is_ambiguous() || lm_out.status == FitStatus::Ambiguous);
    ds_result.iterations = lm_out.iterations;
    ds_result.n_obs = n_d;
    ds_result.k_free = p_d;
    ds_result.df = df_d;
    ds_result.weighted_ss = lm_out.weighted_ss;
    ds_result.aic_c = ds_ic.as_ref().map(|x| x.aicc);
    ds_result.bic = ds_ic.as_ref().map(|x| x.bic);
    ds_result.likelihood_criteria_availability = config.likelihood_criteria_availability();
    ds_result.normality = ds_diag.normality;
    ds_result.normality_anderson_darling = ds_diag.normality_anderson_darling;
    ds_result.normality_lilliefors_ks = ds_diag.normality_lilliefors_ks;
    ds_result.homoscedasticity = ds_diag.homoscedasticity;
    ds_result.lack_of_fit = ds_diag.lack_of_fit;
    ds_result.predicted_y_neg_log_weight_sum = ds_pred_nlw;
    ds_result.poisson_ll = poisson_ll;
    ds_result.adj_r_squared = compute_adj_r_squared(ds_result.r_squared, n_d, df_d);
    ds_result.rmse = compute_rmse(ds_result.ss_residual, n_d);
    ds_result.weighted_r_squared = ds_w_gof.weighted_r_squared;
    ds_result.weighted_adj_r_squared = ds_w_gof.weighted_adj_r_squared;
    ds_result.weighted_rmse = ds_w_gof.weighted_rmse;
    ds_result.weighted_sy_x = ds_w_gof.weighted_sy_x;
    ds_result.poisson_gof = ds_poisson_gof;

    Ok(SingleDatasetOutcome {
        layout: ds_layout,
        theta: out_theta,
        rel_bound_hits,
        status: lm_out.status,
        iterations: lm_out.iterations,
        weighted_ss: lm_out.weighted_ss,
        cov,
        hougaard: out_hougaard,
        profile_cis: out_profile_cis,
        identifiability: unc.identifiability,
        ds_result,
        derived_scalars: derived,
        interpolated_x: assembled.interpolated_x,
        interpolated_y: assembled.interpolated_y,
        obs_moments,
        poisson_ll,
    })
}

fn classify_recoverable_dataset_error(err: &FitError) -> Option<(FitStatus, String)> {
    match err {
        FitError::EmptyInput | FitError::InsufficientData { .. } => Some((FitStatus::InsufficientData, err.to_string())),
        FitError::ImpossibleWeights { .. } => Some((FitStatus::ImpossibleWeights, err.to_string())),
        FitError::BadInitialValues { .. } => Some((FitStatus::BadInitialValues, err.to_string())),
        FitError::DslEvalError { .. } | FitError::OdeIntegrationFailed { .. } | FitError::ImplicitSolveFailed { .. } | FitError::Math(_) => {
            Some((FitStatus::Diverged, err.to_string()))
        }
        FitError::UnknownEquation { .. }
        | FitError::InvalidParameter { .. }
        | FitError::IncompatibleTable { .. }
        | FitError::RequiresRawReplicates
        | FitError::UnsupportedSubcolumnMode { .. }
        | FitError::DslCompileError { .. }
        | FitError::ExplicitVmBudgetExceeded { .. }
        | FitError::Cancelled
        | FitError::HookResolutionError { .. }
        | FitError::Doc(_) => None,
    }
}

fn synthesize_failed_dataset_outcome(
    ctx: &DatasetUnitCtx<'_>,
    ds: &DatasetSeries,
    ds_ordinal_idx: usize,
    ds_rules: &[ParameterRule],
    status: FitStatus,
    reason: String,
) -> Result<SingleDatasetOutcome, FitError> {
    let DatasetUnitCtx { model, hooks, config, column_titles, .. } = *ctx;
    let ds_slice = std::slice::from_ref(ds);
    let ds_layout =
        ParameterLayout::build_with_ordinal_offset(model, ds_slice, hooks, ds_rules, &config.relational_constraints, column_titles, ds_ordinal_idx)?;
    let p_d = ds_layout.k_free();
    let is_robust = config.method == FitMethod::RobustCauchy;
    let inference_availability = if is_robust { InferenceAvailability::NotApplicableInRobustMode } else { InferenceAvailability::Available };
    let n_obs: usize = ds
        .points
        .iter()
        .map(|pt| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            if let Some(n) = pt.n.filter(|v| v.is_finite() && *v >= 1.0 && *v <= 1e9) { n.round() as usize } else { 1 }
        })
        .sum();
    let curve_overlay = (config.curve_overlay_segments > 0).then(|| FittedCurveOverlay {
        data_set_index: ds.data_set_index,
        equation_id: model.id().to_owned(),
        converged: false,
        ambiguous: false,
        points: Vec::new(),
    });
    let mut interpolated_x = Vec::new();
    let mut interpolated_y = Vec::new();
    if config.interpolate_unknowns {
        for unk in &ds.unknowns_y {
            let (row, replicate_subcolumn, input_value) = match *unk {
                UnknownResponse::Single((row, val)) => (row, None, val),
                UnknownResponse::Replicate { row, subcol, value } => (row, Some(subcol), value),
            };
            interpolated_x.push(InterpolatedUnknown {
                data_set_index: ds.data_set_index,
                row,
                replicate_subcolumn,
                replicate_mean_count: None,
                input_value,
                output_estimate: f64::NAN,
                ci_lower: CiBound::Unavailable,
                ci_upper: CiBound::Unavailable,
                pred_lower: CiBound::Unavailable,
                pred_upper: CiBound::Unavailable,
                note: Some(reason.clone()),
                inference_availability,
            });
        }
        for &(row, x_val) in &ds.unknowns_x {
            interpolated_y.push(InterpolatedUnknown {
                data_set_index: ds.data_set_index,
                row,
                replicate_subcolumn: None,
                replicate_mean_count: None,
                input_value: x_val,
                output_estimate: f64::NAN,
                ci_lower: CiBound::Unavailable,
                ci_upper: CiBound::Unavailable,
                pred_lower: CiBound::Unavailable,
                pred_upper: CiBound::Unavailable,
                note: Some(reason.clone()),
                inference_availability,
            });
        }
    }
    let (covariance_matrix, correlation_matrix) = if is_robust {
        (Vec::new(), Vec::new())
    } else {
        (
            try_alloc_square_f64_matrix(p_d, f64::NAN, MAX_FIT_FREE_PARAMETERS, "dataset covariance")?,
            try_alloc_square_f64_matrix(p_d, f64::NAN, MAX_FIT_FREE_PARAMETERS, "dataset correlation")?,
        )
    };
    let cov = CovarianceDiagnostics {
        standard_errors: vec![f64::NAN; p_d],
        symmetric_ci_lower: vec![f64::NAN; p_d],
        symmetric_ci_upper: vec![f64::NAN; p_d],
        covariance_matrix,
        correlation_matrix,
        dependencies: vec![f64::NAN; p_d],
        numerical_rank: 0,
        ambiguous: false,
    };
    let ds_result = FittedDatasetResult {
        data_set_index: ds.data_set_index,
        label: ds.label.clone(),
        params: vec![f64::NAN; model.param_names().len()],
        param_names: model.param_names().to_vec(),
        observed_x_range: None,
        y_hat: Vec::new(),
        residuals: Vec::new(),
        weighted_residuals: Vec::new(),
        studentized_residuals: Vec::new(),
        ss_residual: f64::NAN,
        r_squared: f64::NAN,
        adj_r_squared: f64::NAN,
        rmse: f64::NAN,
        weighted_r_squared: None,
        weighted_adj_r_squared: None,
        weighted_rmse: None,
        weighted_sy_x: None,
        poisson_gof: None,
        centered_poly_eval: None,
        sy_x: f64::NAN,
        rsdr: None,
        runs_test: None,
        status,
        failure_reason: Some(reason),
        identifiability: FitIdentifiability::NotAssessed,
        ambiguous: false,
        iterations: 0,
        n_obs,
        k_free: p_d,
        df: 0,
        effective_k_free: None,
        effective_df: None,
        weighted_ss: f64::NAN,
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
        curve_overlay,
    };
    Ok(SingleDatasetOutcome {
        layout: ds_layout,
        theta: vec![f64::NAN; p_d],
        rel_bound_hits: vec![false; p_d],
        status,
        iterations: 0,
        weighted_ss: f64::NAN,
        cov,
        hougaard: vec![f64::NAN; p_d],
        profile_cis: vec![(CiBound::Unavailable, CiBound::Unavailable); p_d],
        identifiability: Assessment { fit: FitIdentifiability::NotAssessed, unstable: vec![false; p_d] },
        ds_result,
        derived_scalars: Vec::new(),
        interpolated_x,
        interpolated_y,
        obs_moments: Vec::new(),
        poisson_ll: None,
    })
}

struct IndependentSolveBatch {
    active_datasets: Option<Vec<DatasetSeries>>,
    sub_fits: Vec<SingleDatasetOutcome>,
    rout_result: Option<RoutDetectionResult>,
    n_outliers_excluded: usize,
}

fn solve_independent_batch(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    all_column_titles: &[f64],
    budget: &SharedFitBudget,
    cancelled: Option<&AtomicBool>,
) -> Result<IndependentSolveBatch, FitError> {
    check_fit_abort(cancelled)?;
    budget.check_exceeded()?;
    let outlier_handling = config.effective_outlier_handling();
    let mut first_hard_err: Option<FitError> = None;
    let mut any_non_hard = false;

    let unit_ctx = DatasetUnitCtx { model, hooks, config, column_titles: Some(all_column_titles), cancelled };

    if outlier_handling != OutlierHandling::None {
        let pre = run_independent_rout_prefilter(
            &unit_ctx,
            datasets,
            config.effective_rout_q_percent(),
            outlier_handling == OutlierHandling::Eliminate,
            budget,
        )?;
        let mut active = Vec::with_capacity(datasets.len());
        let mut built = Vec::with_capacity(datasets.len());
        for (d_idx, (ds, slot)) in datasets.iter().zip(pre.slots).enumerate() {
            check_fit_abort(cancelled)?;
            budget.check_exceeded()?;
            match slot {
                RoutSlotOutcome::Failed { outcome, hard_error } => {
                    if let Some(err) = hard_error {
                        first_hard_err.get_or_insert(err);
                    } else {
                        any_non_hard = true;
                    }
                    active.push(ds.clone());
                    built.push(*outcome);
                }
                RoutSlotOutcome::Ready { cleaned, seed, n_outliers } => {
                    let ds_rules = rules_for_dataset(&config.parameter_rules, cleaned.data_set_index);
                    let mut sub = match solve_single_dataset_unit(&unit_ctx, &cleaned, d_idx, &ds_rules, Some(seed.as_slice())) {
                        Ok(sub) => {
                            budget.check_exceeded()?;
                            check_fit_abort(cancelled)?;
                            any_non_hard = true;
                            sub
                        }
                        Err(err) => {
                            budget.check_exceeded()?;
                            check_fit_abort(cancelled)?;
                            let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                                return Err(err);
                            };
                            first_hard_err.get_or_insert(err);
                            synthesize_failed_dataset_outcome(&unit_ctx, &cleaned, d_idx, &ds_rules, status, reason)?
                        }
                    };
                    sub.ds_result.n_outliers = n_outliers;
                    active.push(cleaned);
                    built.push(sub);
                }
            }
        }
        if !any_non_hard && let Some(err) = first_hard_err {
            return Err(err);
        }
        return Ok(IndependentSolveBatch {
            active_datasets: Some(active),
            sub_fits: built,
            rout_result: pre.rout,
            n_outliers_excluded: pre.excluded,
        });
    }

    let mut built = Vec::with_capacity(datasets.len());
    for (d_idx, ds) in datasets.iter().enumerate() {
        check_fit_abort(cancelled)?;
        budget.check_exceeded()?;
        let ds_rules = rules_for_dataset(&config.parameter_rules, ds.data_set_index);
        let sub = match solve_single_dataset_unit(&unit_ctx, ds, d_idx, &ds_rules, None) {
            Ok(sub) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                any_non_hard = true;
                sub
            }
            Err(err) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                    return Err(err);
                };
                first_hard_err.get_or_insert(err);
                synthesize_failed_dataset_outcome(&unit_ctx, ds, d_idx, &ds_rules, status, reason)?
            }
        };
        built.push(sub);
    }
    if !any_non_hard && let Some(err) = first_hard_err {
        return Err(err);
    }
    Ok(IndependentSolveBatch { active_datasets: None, sub_fits: built, rout_result: None, n_outliers_excluded: 0 })
}

struct IndependentCovBlock<'a> {
    global_theta: &'a mut [f64],
    global_se: &'a mut [f64],
    global_sym_lo: &'a mut [f64],
    global_sym_hi: &'a mut [f64],
    global_deps: &'a mut [f64],
    global_hougaard: &'a mut [f64],
    global_profile_cis: &'a mut [(CiBound, CiBound)],
    global_unstable: &'a mut [bool],
    global_rel_bound_hits: &'a mut [bool],
    global_cov_mat: &'a mut [Vec<f64>],
    global_corr_mat: &'a mut [Vec<f64>],
}

fn scatter_dataset_slots(
    global_layout: &ParameterLayout,
    d_idx: usize,
    sub: &SingleDatasetOutcome,
    is_robust: bool,
    out: &mut IndependentCovBlock<'_>,
) {
    let ds_ok = sub.status.is_converged_or_ambiguous();
    let p_d = sub.layout.k_free();
    let mut l2g: Vec<Option<usize>> = vec![None; p_d];
    for p_idx in 0..global_layout.p_model {
        if let (ParamBinding::Free(g_slot), ParamBinding::Free(l_slot)) = (&global_layout.bindings[d_idx][p_idx], &sub.layout.bindings[0][p_idx]) {
            l2g[*l_slot] = Some(*g_slot);
            out.global_theta[*g_slot] = sub.theta[*l_slot];
            if ds_ok {
                out.global_se[*g_slot] = sub.cov.standard_errors[*l_slot];
                out.global_sym_lo[*g_slot] = sub.cov.symmetric_ci_lower[*l_slot];
                out.global_sym_hi[*g_slot] = sub.cov.symmetric_ci_upper[*l_slot];
                out.global_deps[*g_slot] = sub.cov.dependencies[*l_slot];
                out.global_hougaard[*g_slot] = sub.hougaard[*l_slot];
                out.global_profile_cis[*g_slot] = sub.profile_cis[*l_slot];
                out.global_unstable[*g_slot] = sub.identifiability.unstable.get(*l_slot).copied().unwrap_or(false);
                out.global_rel_bound_hits[*g_slot] = sub.rel_bound_hits.get(*l_slot).copied().unwrap_or(false);
            } else if sub.status == FitStatus::HitMaxIters && sub.identifiability.fit.is_ambiguous() {
                out.global_unstable[*g_slot] = sub.identifiability.unstable.get(*l_slot).copied().unwrap_or(false);
            }
        }
    }
    if is_robust {
        return;
    }
    if ds_ok && !sub.cov.covariance_matrix.is_empty() {
        for (a, g_a_opt) in l2g.iter().enumerate() {
            let Some(&g_a) = g_a_opt.as_ref() else {
                continue;
            };
            for (b, g_b_opt) in l2g.iter().enumerate() {
                let Some(&g_b) = g_b_opt.as_ref() else {
                    continue;
                };
                out.global_cov_mat[g_a][g_b] = sub.cov.covariance_matrix[a][b];
                out.global_corr_mat[g_a][g_b] = sub.cov.correlation_matrix[a][b];
            }
        }
    } else if !ds_ok {
        for &g_a in l2g.iter().flatten() {
            for &g_b in l2g.iter().flatten() {
                out.global_cov_mat[g_a][g_b] = f64::NAN;
                out.global_corr_mat[g_a][g_b] = f64::NAN;
            }
        }
    }
}

pub(in crate::solver) fn fit_independent_datasets(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    global_layout: ParameterLayout,
    budget: &SharedFitBudget,
    cancelled: Option<&AtomicBool>,
) -> Result<NonlinearFitResult, FitError> {
    let k_free = global_layout.k_free();
    let all_column_titles = collect_column_title_values(datasets);
    let IndependentSolveBatch { active_datasets: active_datasets_owned, sub_fits, rout_result, n_outliers_excluded } =
        solve_independent_batch(model, datasets, hooks, config, &all_column_titles, budget, cancelled)?;

    let active_datasets = active_datasets_owned.as_deref().unwrap_or(datasets);
    let any_converged = sub_fits.iter().any(|s| s.status.is_converged_or_ambiguous());

    let is_robust = config.method == FitMethod::RobustCauchy;
    let mut global_theta = vec![f64::NAN; k_free];
    let mut global_se = vec![f64::NAN; k_free];
    let mut global_sym_lo = vec![f64::NAN; k_free];
    let mut global_sym_hi = vec![f64::NAN; k_free];
    let mut global_deps = vec![f64::NAN; k_free];
    let mut global_hougaard = vec![f64::NAN; k_free];
    let mut global_profile_cis = vec![(CiBound::Unavailable, CiBound::Unavailable); k_free];
    let mut global_unstable = vec![false; k_free];
    let mut global_rel_bound_hits = vec![false; k_free];
    let mut identifiability = FitIdentifiability::NotAssessed;
    let mut global_cov_mat =
        if is_robust { Vec::new() } else { try_alloc_square_f64_matrix(k_free, 0.0_f64, MAX_FIT_FREE_PARAMETERS, "global covariance")? };
    let mut global_corr_mat =
        if is_robust { Vec::new() } else { try_alloc_square_f64_matrix(k_free, 0.0_f64, MAX_FIT_FREE_PARAMETERS, "global correlation")? };

    let mut total_rank = 0_usize;
    let mut any_impossible_weights = false;
    let mut any_bad_initial_values = false;
    let mut any_diverged = false;
    let mut any_ambiguous = false;
    let mut any_max_iters = false;
    let mut any_insufficient_data = false;
    let mut any_unassessed_free = false;
    let mut max_iterations = 0_usize;
    let mut total_weighted_ss = NeumaierSum::new();
    let mut total_raw_rss = NeumaierSum::new();
    let mut total_y_sum = NeumaierSum::new();
    let mut n_obs = 0_usize;
    let mut pooled_k_free = 0_usize;

    let mut ds_results = Vec::with_capacity(sub_fits.len());
    let mut derived_scalars = Vec::with_capacity(sub_fits.len());
    let mut interpolated_x = Vec::new();
    let mut interpolated_y = Vec::new();
    let mut all_points = Vec::new();
    let mut all_obs = Vec::new();
    let mut all_moments = Vec::new();
    let mut all_y_hat = Vec::new();
    let mut all_raw_residuals = Vec::new();
    let mut all_poisson_ll: Option<f64> = Some(0.0);

    let fixed_constants = collect_independent_fixed_constants(model, active_datasets, &sub_fits, config);

    for (d_idx, (sub, ds)) in sub_fits.into_iter().zip(active_datasets.iter()).enumerate() {
        let ds_ok = sub.status.is_converged_or_ambiguous();
        let p_d = sub.layout.k_free();
        any_unassessed_free |= p_d > 0 && matches!(sub.identifiability.fit, FitIdentifiability::NotAssessed);
        scatter_dataset_slots(
            &global_layout,
            d_idx,
            &sub,
            is_robust,
            &mut IndependentCovBlock {
                global_theta: &mut global_theta,
                global_se: &mut global_se,
                global_sym_lo: &mut global_sym_lo,
                global_sym_hi: &mut global_sym_hi,
                global_deps: &mut global_deps,
                global_hougaard: &mut global_hougaard,
                global_profile_cis: &mut global_profile_cis,
                global_unstable: &mut global_unstable,
                global_rel_bound_hits: &mut global_rel_bound_hits,
                global_cov_mat: &mut global_cov_mat,
                global_corr_mat: &mut global_corr_mat,
            },
        );

        if ds_ok {
            identifiability::include_dataset(&mut identifiability, sub.identifiability.fit, &ds.label);
            total_rank += sub.cov.numerical_rank;
            any_ambiguous |= sub.cov.ambiguous || sub.status == FitStatus::Ambiguous;
        } else if sub.status == FitStatus::HitMaxIters && sub.identifiability.fit.is_ambiguous() {
            identifiability::include_dataset(&mut identifiability, sub.identifiability.fit, &ds.label);
        }
        any_impossible_weights |= sub.status == FitStatus::ImpossibleWeights;
        any_bad_initial_values |= sub.status == FitStatus::BadInitialValues;
        any_diverged |= sub.status == FitStatus::Diverged;
        any_max_iters |= sub.status == FitStatus::HitMaxIters;
        any_insufficient_data |= sub.status == FitStatus::InsufficientData;
        max_iterations = max_iterations.max(sub.iterations);

        let include_in_pool = if any_converged { ds_ok } else { sub.weighted_ss.is_finite() && sub.ds_result.ss_residual.is_finite() };
        if include_in_pool {
            pooled_k_free += p_d;
            total_weighted_ss.add(sub.weighted_ss);
            total_raw_rss.add(sub.ds_result.ss_residual);
            all_poisson_ll = all_poisson_ll.zip(sub.poisson_ll).map(|(a, b)| a + b);

            for (((pt, &yh), &res), &obs_mom) in
                ds.points.iter().zip(sub.ds_result.y_hat.iter()).zip(sub.ds_result.residuals.iter()).zip(sub.obs_moments.iter())
            {
                all_obs.push(ObsRecord {
                    point: pt.clone(),
                    ds_local_idx: d_idx,
                    sqrt_weight: obs_mom.0,
                    rep_n: obs_mom.1,
                    ss_within: obs_mom.2,
                    raw_ss_within: obs_mom.3,
                });
                all_points.push(pt.clone());
                all_y_hat.push(yh);
                all_raw_residuals.push(res);
                all_moments.push((obs_mom.1, obs_mom.3));
                total_y_sum.add((obs_mom.1 as f64) * pt.y);
                n_obs += obs_mom.1;
            }
        }

        ds_results.push(sub.ds_result);
        derived_scalars.push(if ds_ok { sub.derived_scalars } else { Vec::new() });
        interpolated_x.extend(sub.interpolated_x);
        interpolated_y.extend(sub.interpolated_y);
    }

    if any_unassessed_free && matches!(identifiability, FitIdentifiability::Identifiable) {
        identifiability = FitIdentifiability::NotAssessed;
    }
    let status =
        resolve_independent_status(any_impossible_weights, any_bad_initial_values, any_diverged, any_max_iters, any_insufficient_data, any_ambiguous);
    let cov = CovarianceDiagnostics {
        standard_errors: global_se,
        symmetric_ci_lower: global_sym_lo,
        symmetric_ci_upper: global_sym_hi,
        covariance_matrix: global_cov_mat,
        correlation_matrix: global_corr_mat,
        dependencies: global_deps,
        numerical_rank: total_rank,
        ambiguous: any_ambiguous,
    };
    let is_robust = config.method == FitMethod::RobustCauchy;
    let inference_availability = if is_robust { InferenceAvailability::NotApplicableInRobustMode } else { InferenceAvailability::Available };
    let report_all = config.identifiability_mode == Some(IdentifiabilityMode::ReportAll);
    let parameters = build_fitted_parameter_summaries(
        &global_layout,
        &ParamSummaryInputs {
            theta: &global_theta,
            cov: &cov,
            hougaard: &global_hougaard,
            profile_cis: &global_profile_cis,
            unstable: &global_unstable,
            rel_bound_hits: &global_rel_bound_hits,
            inference_availability,
            report_all,
        },
    );

    let raw_rss = if n_obs > 0 { total_raw_rss.total() } else { f64::NAN };
    let weighted_ss = if n_obs > 0 { total_weighted_ss.total() } else { f64::NAN };
    let pool_k = if any_converged { pooled_k_free } else { k_free };
    let df = n_obs.saturating_sub(pool_k);
    let y_mean = if n_obs > 0 { total_y_sum.total() / (n_obs as f64) } else { 0.0 };
    let mut tss_acc = NeumaierSum::new();
    for (pt, &(rep_n, ss_w)) in all_points.iter().zip(all_moments.iter()) {
        let d = pt.y - y_mean;
        tss_acc.add((rep_n as f64) * d * d);
        tss_acc.add(ss_w);
    }
    let tss = tss_acc.total();
    let is_poisson = config.method == FitMethod::PoissonDeviance;
    let r_squared = if n_obs > 0 { compute_r_squared(raw_rss, tss, n_obs) } else { f64::NAN };
    let adj_r_squared = if n_obs > 0 { compute_adj_r_squared(r_squared, n_obs, df) } else { f64::NAN };
    let rmse = if n_obs > 0 { compute_rmse(raw_rss, n_obs) } else { f64::NAN };
    let rsd = if df > 0 && !is_robust && raw_rss.is_finite() { (raw_rss / (df as f64)).sqrt() } else { f64::NAN };
    let w_gof = if !is_robust && !is_poisson && n_obs > 0 { compute_weighted_gof(&all_obs, weighted_ss, n_obs, df) } else { Default::default() };
    let poisson_gof = if is_poisson && n_obs > 0 && !active_datasets.iter().any(|d| d.is_pre_summarized) {
        compute_poisson_gof(&all_obs, &all_y_hat, df)
    } else {
        None
    };
    let rsdr = if n_obs > 0 { compute_independent_rsdr(is_robust, &ds_results, &all_obs, &all_raw_residuals, pool_k) } else { None };
    let (predicted_y_neg_log_weight_sum, ic) =
        if n_obs > 0 { compute_independent_ic(config, &all_obs, weighted_ss, n_obs, pool_k, all_poisson_ll) } else { (None, None) };

    let res_diag = if n_obs > 0 {
        compute_residual_diagnostics(&all_obs, &ds_results, &all_y_hat, &all_raw_residuals, weighted_ss, df, config)
    } else {
        ResidualDiagnosticsBundle {
            runs_test: None,
            lack_of_fit: None,
            normality: None,
            normality_anderson_darling: None,
            normality_lilliefors_ks: None,
            homoscedasticity: None,
        }
    };

    Ok(NonlinearFitResult {
        equation_id: model.id().to_owned(),
        equation_name: model.name().to_owned(),
        fit_method: config.method,
        inference_availability,
        status,
        identifiability,
        iterations: max_iterations,
        n_obs,
        n_outliers_excluded,
        k_free,
        df,
        rss: raw_rss,
        weighted_ss,
        predicted_y_neg_log_weight_sum,
        rsd,
        rsdr,
        r_squared,
        adj_r_squared,
        rmse,
        weighted_r_squared: w_gof.weighted_r_squared,
        weighted_adj_r_squared: w_gof.weighted_adj_r_squared,
        weighted_rmse: w_gof.weighted_rmse,
        weighted_sy_x: w_gof.weighted_sy_x,
        poisson_gof,
        aic_c: ic.as_ref().map(|x| x.aicc),
        bic: ic.as_ref().map(|x| x.bic),
        likelihood_criteria_availability: config.likelihood_criteria_availability(),
        parameters,
        fixed_constants,
        covariance: cov,
        datasets: ds_results,
        derived_scalars,
        runs_test: res_diag.runs_test,
        lack_of_fit: res_diag.lack_of_fit,
        normality: res_diag.normality,
        normality_anderson_darling: res_diag.normality_anderson_darling,
        normality_lilliefors_ks: res_diag.normality_lilliefors_ks,
        homoscedasticity: res_diag.homoscedasticity,
        rout: rout_result,
        interpolated_x,
        interpolated_y,
        has_shared_parameters: false,
    })
}

fn resolve_independent_status(
    any_impossible_weights: bool,
    any_bad_initial_values: bool,
    any_diverged: bool,
    any_max_iters: bool,
    any_insufficient_data: bool,
    any_ambiguous: bool,
) -> FitStatus {
    if any_impossible_weights {
        FitStatus::ImpossibleWeights
    } else if any_bad_initial_values {
        FitStatus::BadInitialValues
    } else if any_diverged {
        FitStatus::Diverged
    } else if any_max_iters {
        FitStatus::HitMaxIters
    } else if any_insufficient_data {
        FitStatus::InsufficientData
    } else if any_ambiguous {
        FitStatus::Ambiguous
    } else {
        FitStatus::Converged
    }
}

fn compute_independent_rsdr(
    is_robust: bool,
    ds_results: &[FittedDatasetResult],
    all_obs: &[ObsRecord],
    all_raw_residuals: &[f64],
    k_free: usize,
) -> Option<f64> {
    if !is_robust {
        return None;
    }
    if ds_results.len() == 1 {
        return ds_results[0].rsdr;
    }
    let abs_res: Vec<f64> = all_obs.iter().zip(all_raw_residuals.iter()).map(|(o, r)| (r * o.sqrt_weight).abs()).collect();
    Some(compute_rsdr(&abs_res, k_free))
}

fn compute_independent_ic(
    config: &SolverConfig,
    all_obs: &[ObsRecord],
    weighted_ss: f64,
    n_obs: usize,
    k_free: usize,
    all_poisson_ll: Option<f64>,
) -> (Option<f64>, Option<crate::diagnostics::InformationCriteria>) {
    let is_robust = config.method == FitMethod::RobustCauchy;
    let pred_y_nlw = if !is_robust && config.method != FitMethod::PoissonDeviance && config.uses_predicted_y_weighting() {
        predicted_y_neg_log_weight_sum(all_obs)
    } else {
        None
    };
    let ic = if !config.likelihood_criteria_availability().is_available() {
        None
    } else if config.method == FitMethod::PoissonDeviance {
        all_poisson_ll.and_then(|ll| information_criteria_from_poisson_ll(ll, n_obs, k_free))
    } else {
        compute_information_criteria(weighted_ss, n_obs, k_free).ok()
    };
    (pred_y_nlw, ic)
}

fn collect_independent_fixed_constants(
    model: &dyn ParametricModel,
    active_datasets: &[DatasetSeries],
    sub_fits: &[SingleDatasetOutcome],
    config: &SolverConfig,
) -> Vec<(String, f64, Vec<ParameterNote>)> {
    if active_datasets.len() <= 1 {
        return sub_fits.first().map(|s| s.layout.fixed_constants.clone()).unwrap_or_default();
    }
    let default_bounds = model.default_bounds();
    let mut fixed_constants = Vec::new();
    for (p_idx, pname) in model.param_names().iter().enumerate() {
        let mut entries: Vec<(usize, f64, Vec<ParameterNote>)> = Vec::new();
        for (ds, sub) in active_datasets.iter().zip(sub_fits.iter()) {
            if let Some((_, val, notes)) = sub.layout.fixed_constants.iter().find(|(n, _, _)| n == pname) {
                entries.push((ds.data_set_index, *val, notes.clone()));
            }
        }
        if entries.is_empty() {
            continue;
        }
        let explicit_rule = config.parameter_rules.iter().find(|r| r.name.eq_ignore_ascii_case(pname));
        let is_global_constant_rule = match explicit_rule.map(|r| &r.scope) {
            Some(ParameterScope::Constant(_) | ParameterScope::HookedConstant(_)) => true,
            Some(ParameterScope::PerDatasetConstant(_) | ParameterScope::ColumnTitleConstant) => false,
            None | Some(ParameterScope::Local | ParameterScope::SharedGlobal) => {
                let def_b = default_bounds.get(p_idx).copied().unwrap_or((None, None));
                let lb = explicit_rule.and_then(|r| r.lower_bound).or(def_b.0);
                let ub = explicit_rule.and_then(|r| r.upper_bound).or(def_b.1);
                matches!((lb, ub), (Some(l), Some(u)) if l == u)
            }
        };
        if is_global_constant_rule {
            fixed_constants.push((pname.clone(), entries[0].1, entries[0].2.clone()));
        } else {
            for (ds_ext_idx, val, notes) in entries {
                fixed_constants.push((per_dataset_parameter_key(pname, ds_ext_idx), val, notes));
            }
        }
    }
    fixed_constants
}

enum RoutSlotOutcome {
    Ready { cleaned: DatasetSeries, seed: Vec<f64>, n_outliers: usize },
    Failed { outcome: Box<SingleDatasetOutcome>, hard_error: Option<FitError> },
}

struct IndependentRoutPrefilter {
    slots: Vec<RoutSlotOutcome>,
    rout: Option<RoutDetectionResult>,
    excluded: usize,
}

fn run_independent_rout_prefilter(
    ctx: &DatasetUnitCtx<'_>,
    datasets: &[DatasetSeries],
    fdr_q_percent: f64,
    eliminate_outliers: bool,
    budget: &SharedFitBudget,
) -> Result<IndependentRoutPrefilter, FitError> {
    let config = ctx.config;
    let cancelled = ctx.cancelled;
    let mut cauchy_cfg = config.clone();
    cauchy_cfg.method = FitMethod::RobustCauchy;
    cauchy_cfg.outlier_handling = OutlierHandling::None;
    cauchy_cfg.compute_hougaard = false;
    cauchy_cfg.compute_profile_ci = false;
    cauchy_cfg.compute_bands = false;
    cauchy_cfg.interpolate_unknowns = false;
    let cauchy_ctx = ctx.with_config(&cauchy_cfg);

    let mut slots = Vec::with_capacity(datasets.len());
    let mut combined_outliers = Vec::new();
    let mut combined_audit = Vec::new();
    let mut rsdr_weighted_sq = 0.0_f64;
    let mut total_rout_df = 0_usize;
    let mut excluded = 0_usize;
    let mut pt_offset = 0_usize;
    let mut any_ready = false;

    for (d_idx, ds) in datasets.iter().enumerate() {
        check_fit_abort(cancelled)?;
        budget.check_exceeded()?;
        let ds_len = ds.points.len();
        let ds_rules = rules_for_dataset(&config.parameter_rules, ds.data_set_index);
        let stage1 = solve_single_dataset_unit(&cauchy_ctx, ds, d_idx, &ds_rules, None);
        let sub = match stage1 {
            Ok(sub) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                sub
            }
            Err(err) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                    return Err(err);
                };
                let outcome = synthesize_failed_dataset_outcome(ctx, ds, d_idx, &ds_rules, status, reason)?;
                slots.push(RoutSlotOutcome::Failed { outcome: Box::new(outcome), hard_error: Some(err) });
                pt_offset += ds_len;
                continue;
            }
        };
        if !sub.status.is_converged_or_ambiguous() && sub.status != FitStatus::HitMaxIters {
            slots.push(RoutSlotOutcome::Failed { outcome: Box::new(sub), hard_error: None });
            pt_offset += ds_len;
            continue;
        }

        let p_d = sub.layout.k_free();
        let sqrt_w_d: Vec<f64> = sub.obs_moments.iter().map(|&(sw, _, _, _)| sw).collect();
        let w_res_d: Vec<f64> = sub.ds_result.residuals.iter().zip(sqrt_w_d.iter()).map(|(&r, &sw)| r * sw).collect();
        let rout_d = match rout_detect_outliers_mb2006(&ds.points, &w_res_d, &sqrt_w_d, p_d, fdr_q_percent) {
            Ok(rout_d) => rout_d,
            Err(err) => {
                budget.check_exceeded()?;
                check_fit_abort(cancelled)?;
                let Some((status, reason)) = classify_recoverable_dataset_error(&err) else {
                    return Err(err);
                };
                let outcome = synthesize_failed_dataset_outcome(ctx, ds, d_idx, &ds_rules, status, reason)?;
                slots.push(RoutSlotOutcome::Failed { outcome: Box::new(outcome), hard_error: Some(err) });
                pt_offset += ds_len;
                continue;
            }
        };

        let mut is_out = vec![false; ds_len];
        for &local_idx in &rout_d.outlier_indices {
            if let Some(flag) = is_out.get_mut(local_idx) {
                *flag = true;
            }
        }
        let mut ds_c = ds.clone();
        if eliminate_outliers {
            let mut idx_iter = is_out.iter().copied();
            ds_c.points.retain(|_| !idx_iter.next().unwrap_or(false));
            if ds_c.points.len() <= p_d {
                let err = FitError::InsufficientData { required: p_d + 1, actual: ds_c.points.len() };
                let reason = format!("After ROUT outlier elimination, {err}");
                let outcome = synthesize_failed_dataset_outcome(ctx, ds, d_idx, &ds_rules, FitStatus::InsufficientData, reason)?;
                slots.push(RoutSlotOutcome::Failed { outcome: Box::new(outcome), hard_error: Some(err) });
                pt_offset += ds_len;
                continue;
            }
        }

        for &local_idx in &rout_d.outlier_indices {
            combined_outliers.push(pt_offset + local_idx);
        }
        for mut entry in rout_d.audit {
            entry.index += pt_offset;
            combined_audit.push(entry);
        }
        if rout_d.df > 0 && rout_d.rsdr.is_finite() {
            rsdr_weighted_sq += (rout_d.df as f64) * rout_d.rsdr * rout_d.rsdr;
            total_rout_df += rout_d.df;
        }
        excluded += ds_len.saturating_sub(ds_c.points.len());
        pt_offset += ds_len;
        any_ready = true;
        slots.push(RoutSlotOutcome::Ready { cleaned: ds_c, seed: sub.theta, n_outliers: rout_d.outlier_indices.len() });
    }

    let rout = any_ready.then(|| {
        let combined_rsdr = if total_rout_df > 0 { (rsdr_weighted_sq / (total_rout_df as f64)).sqrt() } else { 0.0 };
        RoutDetectionResult {
            rsdr: combined_rsdr,
            df: total_rout_df,
            q_threshold_percent: fdr_q_percent,
            outlier_indices: combined_outliers,
            audit: combined_audit,
        }
    });
    Ok(IndependentRoutPrefilter { slots, rout, excluded })
}

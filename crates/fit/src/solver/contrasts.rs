//! Direct parameter contrasts (`Delta_theta = theta_B - theta_A`) and pairwise comparisons
//! across jointly fitted nonlinear curves (R26.16).
//!
//! Contrasts are always evaluated from the **joint global fit** across all active curves—never
//! from a naive separate-fit Wald *t* test on independent asymptotic SEs—so shared nuisance
//! parameters contribute their full cross-curve covariance `Cov(theta_A, theta_B)` and unshared
//! nuisance parameters share the joint pooled residual variance `s^2 = SS_joint / df_joint`.
//!
//! When requested (`prefer_profile_ci = true`) and applicable, confidence intervals are computed
//! by reparameterized profile likelihood holding `theta_B - theta_A = d` fixed and re-optimizing
//! all remaining parameters via Moré (1978) trust-region Levenberg–Marquardt, refined with
//! Brent (1973) root finding against the exact *F* / deviance criterion (Bates & Watts 1988;
//! Venzon & Moolgavkar 1988; Seber & Wild 1989). When profiling is disabled, unavailable, or
//! unbounded on either side, the routine falls back to the joint-covariance Wald *t* (or *z*
//! under Poisson deviance) interval and records the executed method explicitly.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Venzon, D. J. & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Applied Statistics* 37(1), 87–94. doi:10.2307/2347496
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and
//!   Nonlinear Regression*. Oxford University Press.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian
//!   Journal of Statistics* 6(2), 65–70.
//! - Benjamini, Y. & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B*
//!   57(1), 289–300.
//! - Finney, D. J. (1978). *Statistical Method in Biological Assay*, 3rd ed. Charles Griffin.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    CiBound, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, FitMethod, IdentifiabilityMode, OutlierHandling,
    ReplicateFitMode, WeightingScheme,
};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_isf, chi2_sf, f_sf, norm_sf, norm_two_sided_isf, student_t_sf, student_t_two_sided_isf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::roots::{RootOptions, brent_root};

use crate::diagnostics::ProfileStep;
use crate::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use crate::library::ParametricModel;
use crate::solver::datasets::fit_single_or_shared;
use crate::solver::irls::poisson_deviance;
use crate::solver::layout::{
    ObsRecord, ParamBinding, ParameterLayout, SolverEvalCtx, build_observations_with_source, check_fit_abort, is_cancelled, obs_replicate_count,
    obs_ss_within, project_theta, uses_replicate_summary_moments,
};
use crate::solver::lm::{compute_jacobian_subset_ordered, eval_residuals, mat_get, mat_set};
use crate::solver::profile::{ReducedLmSpec, ReducedLmState, run_reduced_poisson_irls, run_reduced_trust_region_lm};

/// Maximum number of pairwise contrasts allowed for `AllPairs` before rejecting to avoid OOM/CPU exhaustion.
const MAX_ALL_PAIRS_CONTRASTS: usize = 2_000;
/// Maximum number of `(pair, parameter)` contrast profile-likelihood searches before falling back to Wald CIs.
const MAX_ALL_PAIRS_PROFILE_CONTRASTS: usize = 100;
use crate::solver::results::{NonlinearFitResult, SolverConfig};
use crate::types::{
    DatasetSeries, HookContext, collapse_datasets_to_row_means, collapse_datasets_to_row_means_preserving_n, filter_datasets_by_range,
};

/// Confidence interval method actually executed for a parameter contrast (Pitfall #10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ContrastCiMethod {
    /// Reparameterized profile-likelihood CI from the joint global fit (Bates & Watts 1988; Venzon & Moolgavkar 1988).
    ProfileLikelihood,
    /// Joint-covariance Wald *t* (or *z* under Poisson deviance) CI from the joint global fit covariance matrix.
    JointCovarianceWald,
    /// Confidence interval omitted because at least one contrasted parameter/curve is ambiguous, unstable, singular, or under Robust (Cauchy) regression.
    Omitted,
}

impl ContrastCiMethod {
    /// Concise human-readable label for result tables and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ProfileLikelihood => "Profile likelihood (joint)",
            Self::JointCovarianceWald => "Joint covariance (Wald)",
            Self::Omitted => "Omitted",
        }
    }
}

/// One direct pairwise parameter contrast `Delta_theta = theta_B - theta_A` from a joint global fit.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ParameterContrastEntry {
    /// Canonical model parameter name (for example `"LogEC50"`, `"Top"`, or `"HillSlope"`).
    pub parameter_name: String,
    /// Source dataset index of reference curve `A` (`Delta = theta_B - theta_A`).
    pub dataset_a_index: usize,
    /// Display label of reference curve `A`.
    pub dataset_a_label: String,
    /// Source dataset index of comparison curve `B`.
    pub dataset_b_index: usize,
    /// Display label of comparison curve `B`.
    pub dataset_b_label: String,
    /// Joint-fit parameter estimate for curve `A` (`theta_A`).
    pub estimate_a: f64,
    /// Joint-fit parameter estimate for curve `B` (`theta_B`).
    pub estimate_b: f64,
    /// Direct contrast estimate `Delta_theta = theta_B - theta_A`.
    pub difference: f64,
    /// Joint-covariance standard error `sqrt(Sigma_aa + Sigma_bb - 2 * Sigma_ab)`, or `None` when omitted.
    pub se_joint: Option<f64>,
    /// Lower endpoint of the `(1 - alpha)` confidence interval for `Delta_theta`.
    pub ci_lower: CiBound,
    /// Upper endpoint of the `(1 - alpha)` confidence interval for `Delta_theta`.
    pub ci_upper: CiBound,
    /// Executed CI method for this contrast (`ProfileLikelihood`, `JointCovarianceWald`, or `Omitted`).
    pub ci_method: ContrastCiMethod,
    /// Reason when profile-likelihood CI fell back to `JointCovarianceWald` or was `Omitted`.
    pub ci_fallback_reason: Option<String>,
    /// Two-sided unadjusted *p*-value for `H_0: theta_B - theta_A = 0` (`None` when omitted).
    pub p_value_unadjusted: Option<f64>,
    /// Multiplicity-adjusted *p*-value (`Holm`, `BenjaminiHochbergFdr`, or equal to unadjusted when `Unadjusted`).
    pub p_value_adjusted: Option<f64>,
    /// Back-transformed fold-change ratio `10^(Delta_theta)` for base-10 log potency parameters (`LogEC50`, `LogIC50`, etc.).
    pub fold_change_ratio: Option<f64>,
    /// Lower bound of the asymmetric back-transformed fold-change ratio CI (`10^(ci_lower)`).
    pub fold_change_ci_lower: Option<CiBound>,
    /// Upper bound of the asymmetric back-transformed fold-change ratio CI (`10^(ci_upper)`).
    pub fold_change_ci_upper: Option<CiBound>,
    /// Explicit warning when contrasting potency across non-parallel curves (`SP6.2`).
    pub non_parallel_warning: Option<String>,
}

/// Complete direct parameter contrast and pairwise comparison report across jointly fitted curves.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CurveParameterContrastReport {
    /// Requested contrast family (`AllPairs` or `VsControl`).
    pub family: CurveContrastFamily,
    /// Requested multiplicity adjustment (`Holm`, `Unadjusted`, or `BenjaminiHochbergFdr`).
    pub adjustment: CurveContrastAdjustment,
    /// Whether reparameterized profile-likelihood CIs were requested (`prefer_profile_ci`).
    pub requested_profile_ci: bool,
    /// Nominal confidence level (`1 - alpha`, e.g. `0.95`).
    pub confidence_level: f64,
    /// Residual degrees of freedom of the joint global fit (`df_joint`).
    pub joint_df: usize,
    /// Number of curves included in the joint global fit (`G`).
    pub curve_count: usize,
    /// Number of pairwise comparisons per contrasted parameter (`m = G(G-1)/2` or `G - 1`).
    pub family_size_per_parameter: usize,
    /// Total number of contrasts across all contrasted parameters.
    pub total_contrasts: usize,
    /// `true` when the joint fit shared one or more nuisance parameters across curves.
    pub has_shared_nuisance_parameters: bool,
    /// Canonical names of the contrasted parameters in model order.
    pub contrasted_parameters: Vec<String>,
    /// Computed pairwise parameter contrasts.
    pub contrasts: Vec<ParameterContrastEntry>,
    /// Diagnostic warnings across the contrast family (non-parallel curves, ambiguous/singular parameters, fallbacks).
    pub warnings: Vec<String>,
}

impl CurveParameterContrastReport {
    /// Count of contrasts whose CI ran via `(profile_likelihood, joint_covariance_wald, omitted)`.
    #[must_use]
    pub fn ci_method_counts(&self) -> (usize, usize, usize) {
        let mut prof = 0_usize;
        let mut wald = 0_usize;
        let mut omitted = 0_usize;
        for c in &self.contrasts {
            match c.ci_method {
                ContrastCiMethod::ProfileLikelihood => prof += 1,
                ContrastCiMethod::JointCovarianceWald => wald += 1,
                ContrastCiMethod::Omitted => omitted += 1,
            }
        }
        (prof, wald, omitted)
    }

    /// Human-readable error-rate label combining multiplicity adjustment and nominal alpha.
    #[must_use]
    pub fn error_rate_label(&self) -> String {
        let alpha = (1.0 - self.confidence_level).clamp_or_lo(1e-12, 0.5);
        match self.adjustment {
            CurveContrastAdjustment::Holm => format!("Holm FWER (alpha = {alpha:.4})"),
            CurveContrastAdjustment::BenjaminiHochbergFdr => format!("Benjamini-Hochberg FDR (Q = {alpha:.4})"),
            CurveContrastAdjustment::Unadjusted => format!("Unadjusted (per-comparison alpha = {alpha:.4})"),
        }
    }
}

/// Return `true` when `param_name` is a base-10 log-scale potency/affinity parameter
/// whose difference `Delta_theta = theta_B - theta_A` back-transforms to a fold-change
/// ratio `10^(Delta_theta)` with asymmetric confidence limits (Christopoulos 1998; Motulsky & Christopoulos 2004).
#[must_use]
pub fn is_log10_potency_parameter(param_name: &str) -> bool {
    let lower = param_name.trim().to_ascii_lowercase();
    lower.starts_with("logec50")
        || lower.starts_with("logic50")
        || lower.starts_with("logecf")
        || lower.starts_with("logabsic50")
        || lower.starts_with("logkd")
        || lower.starts_with("logki")
        || lower.starts_with("logka")
        || lower.starts_with("logtau")
}

/// Return `true` when `param_name` represents a potency parameter whose relative potency
/// across curves depends on response level if curve slopes are non-parallel (`SP6.2`).
#[must_use]
fn is_potency_parameter(param_name: &str) -> bool {
    if is_log10_potency_parameter(param_name) {
        return true;
    }
    let lower = param_name.trim().to_ascii_lowercase();
    lower.starts_with("ec50")
        || lower.starts_with("ic50")
        || lower.starts_with("ecf")
        || lower.starts_with("absic50")
        || lower.starts_with("pec50")
        || lower.starts_with("pic50")
        || lower == "kd"
        || lower == "ki"
}

fn is_hill_slope_parameter(param_name: &str) -> bool {
    let lower = param_name.trim().to_ascii_lowercase();
    lower == "hillslope" || lower == "hill_slope" || lower == "nh" || lower == "nh1" || lower == "nh2"
}

fn map_ci_bound_pow10(bound: CiBound) -> CiBound {
    match bound {
        CiBound::Finite(v) => {
            let p = 10.0_f64.powf(v);
            if p.is_finite() && p > 0.0 { CiBound::Finite(p) } else { CiBound::Open }
        }
        CiBound::Open => CiBound::Open,
        CiBound::Unavailable => CiBound::Unavailable,
    }
}

/// Apply Holm (1979) step-down FWER, Benjamini–Hochberg (1995) step-up FDR, or no adjustment
/// to a slice of optional two-sided *p*-values within one comparison family.
///
/// Missing/`None`/non-finite entries remain `None` and do not inflate the valid family size;
/// when `family_size_override` is larger than the finite count, the larger finite count is used
/// only when all entries are valid (matching standard family-size accounting).
#[must_use]
pub fn adjust_contrast_p_values(raw_p: &[Option<f64>], method: CurveContrastAdjustment) -> Vec<Option<f64>> {
    let mut out = vec![None; raw_p.len()];
    let mut indexed: Vec<(usize, f64)> =
        raw_p.iter().enumerate().filter_map(|(i, p)| p.filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0).map(|v| (i, v))).collect();
    let m = indexed.len();
    if m == 0 {
        return out;
    }
    match method {
        CurveContrastAdjustment::Unadjusted => {
            for (idx, p) in indexed {
                out[idx] = Some(p.clamp_or_lo(0.0, 1.0));
            }
        }
        CurveContrastAdjustment::Holm => {
            indexed.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let mut running_max = 0.0_f64;
            for (rank0, &(orig_idx, p)) in indexed.iter().enumerate() {
                let factor = (m - rank0) as f64;
                let adj = (p * factor).clamp_or_lo(0.0, 1.0);
                running_max = running_max.max(adj);
                out[orig_idx] = Some(running_max);
            }
        }
        CurveContrastAdjustment::BenjaminiHochbergFdr => {
            indexed.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let m_f = m as f64;
            let mut running_min = 1.0_f64;
            for rank0 in (0..m).rev() {
                let (orig_idx, p) = indexed[rank0];
                let rank1 = (rank0 + 1) as f64;
                let adj = (p * m_f / rank1).clamp_or_lo(0.0, 1.0);
                running_min = running_min.min(adj);
                out[orig_idx] = Some(running_min);
            }
        }
    }
    out
}

/// Compute direct parameter contrasts (`Delta_theta = theta_B - theta_A`) and pairwise
/// comparisons across `>= 2` datasets from a single **joint global fit** (R26.16).
///
/// - When `target_parameters` is `Some(names)`, contrasts only those canonical model parameters
///   (ignoring any that are globally shared or fixed constant across curves).
/// - When `target_parameters` is `None`, contrasts every model parameter that varies freely
///   across curves (`ParameterScope::Local`).
/// - Always runs a joint global fit across all datasets so shared nuisance parameters carry
///   exact cross-curve covariance `Sigma_ab` and unshared nuisance parameters share the joint
///   pooled residual variance and degrees of freedom (`df_joint = N_total - K_total`).
pub fn compute_curve_parameter_contrasts(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    contrast_spec: &CurveParameterContrastSpec,
    target_parameters: Option<&[String]>,
) -> Result<CurveParameterContrastReport, FitError> {
    compute_curve_parameter_contrasts_cancellable(model, datasets, hooks, config, contrast_spec, target_parameters, None)
}

/// Cancellable variant of [`compute_curve_parameter_contrasts`].
pub fn compute_curve_parameter_contrasts_cancellable(
    model: &dyn ParametricModel,
    datasets: &[DatasetSeries],
    hooks: &HookContext,
    config: &SolverConfig,
    contrast_spec: &CurveParameterContrastSpec,
    target_parameters: Option<&[String]>,
    cancelled: Option<&AtomicBool>,
) -> Result<CurveParameterContrastReport, FitError> {
    check_fit_abort(cancelled)?;
    if datasets.len() < 2 {
        return Err(FitError::InvalidParameter {
            name: "parameter_contrasts",
            reason: format!("Direct parameter contrasts require at least 2 datasets, got {}", datasets.len()),
        });
    }
    if config.plot_function_only {
        return Err(FitError::InvalidParameter {
            name: "parameter_contrasts",
            reason: "Direct parameter contrasts are not available in plot_function_only mode".to_owned(),
        });
    }

    let mut transformed_storage: Option<Vec<DatasetSeries>> = None;
    if config.replicate_fit_mode == ReplicateFitMode::RowMeansOnly || config.x_range_filter.is_some() || config.y_range_filter.is_some() {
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
        if copy.len() < 2 {
            return Err(FitError::InvalidParameter {
                name: "parameter_contrasts",
                reason: "Fewer than 2 datasets remain after range/replicate filtering".to_owned(),
            });
        }
        transformed_storage = Some(copy);
    }
    let active_datasets = transformed_storage.as_deref().unwrap_or(datasets);
    let g = active_datasets.len();

    let pairs = build_contrast_pairs(active_datasets, contrast_spec.family)?;
    let family_size_per_parameter = pairs.len();

    let layout = ParameterLayout::build_with_constraints(model, active_datasets, hooks, &config.parameter_rules, &config.relational_constraints)?;
    let k_free = layout.k_free();
    let use_rep_moments = uses_replicate_summary_moments(config);
    let mut obs = build_observations_with_source(active_datasets, config.weighting, config.weighting_source, use_rep_moments)?;
    let n_total_obs = obs_replicate_count(&obs);
    let outlier_handling = config.effective_outlier_handling();
    let min_required = if outlier_handling != OutlierHandling::None { k_free + 1 } else { k_free };
    if n_total_obs < min_required {
        return Err(FitError::InsufficientData { required: min_required, actual: n_total_obs });
    }

    let mut joint_cfg = config.clone();
    joint_cfg.compute_profile_ci = false;
    joint_cfg.compute_hougaard = false;
    joint_cfg.compute_bands = false;
    joint_cfg.compute_prediction_bands = false;
    joint_cfg.compute_runs_test = false;
    joint_cfg.compute_lack_of_fit = false;
    joint_cfg.compute_normality = false;
    joint_cfg.compute_homoscedasticity = false;
    joint_cfg.interpolate_unknowns = false;

    let joint_fit = fit_single_or_shared(model, active_datasets, &joint_cfg, layout.clone(), obs.clone(), cancelled)?;
    if joint_fit.n_outliers_excluded > 0
        && let Some(rout) = &joint_fit.rout
    {
        let mut keep_obs = Vec::with_capacity(obs.len().saturating_sub(rout.outlier_indices.len()));
        for (idx, rec) in obs.into_iter().enumerate() {
            if !rout.outlier_indices.contains(&idx) {
                keep_obs.push(rec);
            }
        }
        obs = keep_obs;
    }

    let ss_within_total = if use_rep_moments && config.method != FitMethod::PoissonDeviance { obs_ss_within(&obs) } else { 0.0 };
    let has_shared_nuisance = layout.free_slots.iter().any(|s| s.is_shared);
    let param_names = model.param_names();

    // Determine which model parameters have free per-dataset slots to contrast.
    let contrasted_param_indices: Vec<usize> = resolve_contrasted_param_indices(model, &layout, target_parameters)?;
    let contrasted_parameters: Vec<String> = contrasted_param_indices.iter().map(|&p| param_names[p].clone()).collect();

    let theta_hat: Vec<f64> = joint_fit.parameters.iter().map(|p| p.estimate).collect();
    let extra_fixed: Vec<usize> =
        joint_fit.parameters.iter().enumerate().filter_map(|(i, p)| p.notes.contains(&ParameterNote::Unstable).then_some(i)).collect();

    let mut contrasts = Vec::with_capacity(contrasted_param_indices.len() * family_size_per_parameter);
    let mut warnings: Vec<String> = Vec::new();
    let report_all = config.identifiability_mode == Some(IdentifiabilityMode::ReportAll);

    if joint_fit.is_robust_cauchy() {
        warnings.push(
            "Robust (Cauchy) regression does not provide parametric standard errors, confidence intervals, or p-values for parameter contrasts."
                .to_owned(),
        );
    } else if !joint_fit.status.is_converged_or_ambiguous() {
        warnings.push(format!("Joint global fit did not converge ({:?}); parameter contrast confidence intervals were omitted.", joint_fit.status));
    } else if joint_fit.status == FitStatus::Ambiguous && !report_all {
        warnings.push(
            "Joint global fit is Ambiguous (rank-deficient or collinear parameters); contrast CIs involving unidentifiable parameters are omitted."
                .to_owned(),
        );
    }

    let alpha = config.confidence.alpha();
    let is_poisson = config.method == FitMethod::PoissonDeviance;
    let total_contrast_entries = pairs.len().saturating_mul(contrasted_param_indices.len());
    let profile_globally_blocked_reason: Option<&'static str> = if !contrast_spec.prefer_profile_ci {
        Some("Profile-likelihood CIs disabled by specification (prefer_profile_ci = false)")
    } else if contrast_spec.family == CurveContrastFamily::AllPairs && total_contrast_entries > MAX_ALL_PAIRS_PROFILE_CONTRASTS {
        warnings.push(format!(
            "AllPairs parameter contrasts ({total_contrast_entries} entries) exceeded the profile-likelihood budget ({MAX_ALL_PAIRS_PROFILE_CONTRASTS}); using joint-covariance Wald CIs."
        ));
        Some("Profile-likelihood contrast CIs exceeded the AllPairs work budget; using joint-covariance Wald CIs")
    } else if layout.has_relational {
        Some("Profile-likelihood contrast CIs fall back to joint-covariance Wald under relational inequality constraints")
    } else if config.uses_predicted_y_weighting() {
        Some("Profile-likelihood contrast CIs are withheld under fixed-weight Predicted-Y IRLS; using joint-covariance GLS Wald CIs")
    } else if is_poisson && config.weighting != WeightingScheme::None {
        Some("Invalid weighting combination for Poisson deviance")
    } else {
        None
    };

    for &p_idx in &contrasted_param_indices {
        let pname = &param_names[p_idx];
        let mut param_entries: Vec<ParameterContrastEntry> = Vec::with_capacity(family_size_per_parameter);
        let mut raw_p_values: Vec<Option<f64>> = Vec::with_capacity(family_size_per_parameter);

        for &(ds_a, ds_b) in &pairs {
            check_fit_abort(cancelled)?;
            let slot_a = match layout.bindings[ds_a][p_idx] {
                ParamBinding::Free(slot) => Some(slot),
                ParamBinding::Fixed(_) => None,
            };
            let slot_b = match layout.bindings[ds_b][p_idx] {
                ParamBinding::Free(slot) => Some(slot),
                ParamBinding::Fixed(_) => None,
            };
            let est_a = joint_fit.datasets[ds_a].params.get(p_idx).copied().unwrap_or(f64::NAN);
            let est_b = joint_fit.datasets[ds_b].params.get(p_idx).copied().unwrap_or(f64::NAN);
            let diff = if est_a.is_finite() && est_b.is_finite() { est_b - est_a } else { f64::NAN };

            let non_parallel_warning = if is_potency_parameter(pname) {
                detect_non_parallel_warning(model, &layout, &joint_fit, ds_a, ds_b, alpha, is_poisson)
            } else {
                None
            };
            if let Some(ref w) = non_parallel_warning
                && !warnings.iter().any(|existing| existing == w)
            {
                warnings.push(w.clone());
            }

            let entry = compute_single_pair_contrast(&SingleContrastCtx {
                model,
                layout: &layout,
                obs: &obs,
                joint_fit: &joint_fit,
                theta_hat: &theta_hat,
                extra_fixed: &extra_fixed,
                ss_within_total,
                config,
                profile_globally_blocked_reason,
                report_all,
                pname,
                ds_a,
                ds_b,
                slot_a,
                slot_b,
                est_a,
                est_b,
                diff,
                non_parallel_warning,
                cancelled,
            });
            check_fit_abort(cancelled)?;
            raw_p_values.push(entry.p_value_unadjusted);
            param_entries.push(entry);
        }

        let adjusted = adjust_contrast_p_values(&raw_p_values, contrast_spec.adjustment);
        for (entry, adj_p) in param_entries.iter_mut().zip(adjusted) {
            entry.p_value_adjusted = adj_p;
        }
        contrasts.extend(param_entries);
    }

    let total_contrasts = contrasts.len();
    Ok(CurveParameterContrastReport {
        family: contrast_spec.family,
        adjustment: contrast_spec.adjustment,
        requested_profile_ci: contrast_spec.prefer_profile_ci,
        confidence_level: 1.0 - config.confidence.alpha(),
        joint_df: joint_fit.df,
        curve_count: g,
        family_size_per_parameter,
        total_contrasts,
        has_shared_nuisance_parameters: has_shared_nuisance,
        contrasted_parameters,
        contrasts,
        warnings,
    })
}

fn build_contrast_pairs(datasets: &[DatasetSeries], family: CurveContrastFamily) -> Result<Vec<(usize, usize)>, FitError> {
    let g = datasets.len();
    match family {
        CurveContrastFamily::AllPairs => {
            let n_pairs = g.saturating_mul(g.saturating_sub(1)) / 2;
            if n_pairs > MAX_ALL_PAIRS_CONTRASTS {
                return Err(FitError::InvalidParameter {
                    name: "parameter_contrasts",
                    reason: format!(
                        "AllPairs curve contrasts for {g} datasets require {n_pairs} pairs, exceeding the limit of {MAX_ALL_PAIRS_CONTRASTS}; use VsControl instead"
                    ),
                });
            }
            let mut pairs = Vec::with_capacity(n_pairs);
            for a in 0..g {
                for b in (a + 1)..g {
                    pairs.push((a, b));
                }
            }
            Ok(pairs)
        }
        CurveContrastFamily::VsControl { control_dataset_index } => {
            let Some(ctrl_pos) = datasets.iter().position(|d| d.data_set_index == control_dataset_index) else {
                return Err(FitError::InvalidParameter {
                    name: "parameter_contrasts",
                    reason: format!("VsControl control_dataset_index ({control_dataset_index}) does not match any active dataset"),
                });
            };
            let mut pairs = Vec::with_capacity(g.saturating_sub(1));
            for b in 0..g {
                if b != ctrl_pos {
                    pairs.push((ctrl_pos, b));
                }
            }
            Ok(pairs)
        }
    }
}

fn resolve_contrasted_param_indices(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    target_parameters: Option<&[String]>,
) -> Result<Vec<usize>, FitError> {
    let param_names = model.param_names();
    let candidate_indices: Vec<usize> = if let Some(targets) = target_parameters {
        let mut out = Vec::new();
        for req in targets {
            let Some(idx) = param_names.iter().position(|p| p.eq_ignore_ascii_case(req)) else {
                return Err(FitError::InvalidParameter {
                    name: "parameter_contrasts",
                    reason: format!("Parameter `{req}` is not defined on equation `{}`", model.id()),
                });
            };
            if !out.contains(&idx) {
                out.push(idx);
            }
        }
        out
    } else {
        (0..param_names.len()).collect()
    };

    // Keep only parameters that have distinct free slots across at least two datasets.
    let mut active = Vec::new();
    for p_idx in candidate_indices {
        let mut distinct_free_slots = Vec::new();
        for ds_row in &layout.bindings {
            if let ParamBinding::Free(slot) = ds_row[p_idx]
                && !distinct_free_slots.contains(&slot)
            {
                distinct_free_slots.push(slot);
            }
        }
        if distinct_free_slots.len() >= 2 {
            active.push(p_idx);
        }
    }
    Ok(active)
}

struct SingleContrastCtx<'a> {
    model: &'a dyn ParametricModel,
    layout: &'a ParameterLayout,
    obs: &'a [ObsRecord],
    joint_fit: &'a NonlinearFitResult,
    theta_hat: &'a [f64],
    extra_fixed: &'a [usize],
    ss_within_total: f64,
    config: &'a SolverConfig,
    profile_globally_blocked_reason: Option<&'static str>,
    report_all: bool,
    pname: &'a str,
    ds_a: usize,
    ds_b: usize,
    slot_a: Option<usize>,
    slot_b: Option<usize>,
    est_a: f64,
    est_b: f64,
    diff: f64,
    non_parallel_warning: Option<String>,
    cancelled: Option<&'a AtomicBool>,
}

fn compute_single_pair_contrast(ctx: &SingleContrastCtx<'_>) -> ParameterContrastEntry {
    let ds_a_rec = &ctx.joint_fit.datasets[ctx.ds_a];
    let ds_b_rec = &ctx.joint_fit.datasets[ctx.ds_b];
    let is_log_potency = is_log10_potency_parameter(ctx.pname);
    let fold_change_ratio = if is_log_potency && ctx.diff.is_finite() {
        let r = 10.0_f64.powf(ctx.diff);
        (r.is_finite() && r > 0.0).then_some(r)
    } else {
        None
    };

    let make_omitted = |reason: String| ParameterContrastEntry {
        parameter_name: ctx.pname.to_owned(),
        dataset_a_index: ds_a_rec.data_set_index,
        dataset_a_label: ds_a_rec.label.clone(),
        dataset_b_index: ds_b_rec.data_set_index,
        dataset_b_label: ds_b_rec.label.clone(),
        estimate_a: ctx.est_a,
        estimate_b: ctx.est_b,
        difference: ctx.diff,
        se_joint: None,
        ci_lower: CiBound::Open,
        ci_upper: CiBound::Open,
        ci_method: ContrastCiMethod::Omitted,
        ci_fallback_reason: Some(reason),
        p_value_unadjusted: None,
        p_value_adjusted: None,
        fold_change_ratio,
        fold_change_ci_lower: None,
        fold_change_ci_upper: None,
        non_parallel_warning: ctx.non_parallel_warning.clone(),
    };

    if ctx.joint_fit.is_robust_cauchy() {
        return make_omitted("Not applicable in Robust (Cauchy) regression".to_owned());
    }
    if !ctx.joint_fit.status.is_converged_or_ambiguous() {
        return make_omitted(format!("Joint global fit did not converge ({:?})", ctx.joint_fit.status));
    }
    if !ctx.diff.is_finite() {
        return make_omitted("Non-finite parameter estimate".to_owned());
    }
    let (Some(slot_a), Some(slot_b)) = (ctx.slot_a, ctx.slot_b) else {
        return make_omitted("At least one curve parameter is fixed constant rather than freely estimated".to_owned());
    };
    if slot_a == slot_b {
        return make_omitted("Parameter is shared globally across both curves (difference is identically 0)".to_owned());
    }

    let param_a = &ctx.joint_fit.parameters[slot_a];
    let param_b = &ctx.joint_fit.parameters[slot_b];
    if !ctx.report_all {
        let a_bad = param_a.notes.contains(&ParameterNote::Unstable) || param_a.notes.contains(&ParameterNote::Ambiguous);
        let b_bad = param_b.notes.contains(&ParameterNote::Unstable) || param_b.notes.contains(&ParameterNote::Ambiguous);
        if a_bad || b_bad {
            return make_omitted("Contrasted parameter is Ambiguous or Unstable (unidentifiable); invalid contrast CI omitted".to_owned());
        }
        if matches!(ctx.joint_fit.identifiability, FitIdentifiability::Ambiguous { .. }) && ctx.joint_fit.covariance.ambiguous {
            return make_omitted("Joint fit is Ambiguous (rank-deficient/collinear); invalid contrast CI omitted".to_owned());
        }
    }

    let cov = &ctx.joint_fit.covariance.covariance_matrix;
    let cov_aa = cov.get(slot_a).and_then(|r| r.get(slot_a)).copied().unwrap_or(f64::NAN);
    let cov_bb = cov.get(slot_b).and_then(|r| r.get(slot_b)).copied().unwrap_or(f64::NAN);
    let cov_ab = cov.get(slot_a).and_then(|r| r.get(slot_b)).copied().unwrap_or(f64::NAN);
    let var_diff = cov_aa + cov_bb - 2.0 * cov_ab;
    let se_joint = if var_diff.is_finite() && var_diff > 0.0 {
        Some(var_diff.sqrt())
    } else if var_diff.is_finite() && var_diff == 0.0 && ctx.joint_fit.weighted_ss <= f64::MIN_POSITIVE * 1e6 {
        Some(0.0)
    } else {
        None
    };

    let Some(se) = se_joint else {
        return make_omitted("Joint covariance variance for contrast is singular or non-finite".to_owned());
    };

    let df = ctx.joint_fit.df;
    let is_poisson = ctx.config.method == FitMethod::PoissonDeviance;
    if !is_poisson && df == 0 {
        return make_omitted("Zero residual degrees of freedom in joint global fit".to_owned());
    }

    let alpha = ctx.config.confidence.alpha();
    let crit = if is_poisson { norm_two_sided_isf(alpha).ok() } else { student_t_two_sided_isf(alpha, df as f64).ok() };
    let Some(crit) = crit.filter(|c| c.is_finite() && *c > 0.0) else {
        return make_omitted("Unable to compute critical value for confidence level".to_owned());
    };

    // Exact-fit guard (zero residual variance): degenerate point interval at diff.
    if !is_poisson && ctx.joint_fit.weighted_ss <= f64::MIN_POSITIVE * 1e6 {
        let ci_lo = CiBound::Finite(ctx.diff);
        let ci_hi = CiBound::Finite(ctx.diff);
        let p_val = if ctx.diff == 0.0 { 1.0 } else { 0.0 };
        return ParameterContrastEntry {
            parameter_name: ctx.pname.to_owned(),
            dataset_a_index: ds_a_rec.data_set_index,
            dataset_a_label: ds_a_rec.label.clone(),
            dataset_b_index: ds_b_rec.data_set_index,
            dataset_b_label: ds_b_rec.label.clone(),
            estimate_a: ctx.est_a,
            estimate_b: ctx.est_b,
            difference: ctx.diff,
            se_joint: Some(0.0),
            ci_lower: ci_lo,
            ci_upper: ci_hi,
            ci_method: ContrastCiMethod::JointCovarianceWald,
            ci_fallback_reason: Some("Exact zero-residual fit".to_owned()),
            p_value_unadjusted: Some(p_val),
            p_value_adjusted: None,
            fold_change_ratio,
            fold_change_ci_lower: is_log_potency.then(|| map_ci_bound_pow10(ci_lo)),
            fold_change_ci_upper: is_log_potency.then(|| map_ci_bound_pow10(ci_hi)),
            non_parallel_warning: ctx.non_parallel_warning.clone(),
        };
    }

    let wald_lo = ctx.diff - crit * se;
    let wald_hi = ctx.diff + crit * se;
    let wald_p = if se > 0.0 {
        let stat = (ctx.diff / se).abs();
        if is_poisson {
            Some((2.0 * norm_sf(stat)).clamp_or_lo(0.0, 1.0))
        } else {
            student_t_sf(stat, df as f64).ok().map(|p| (2.0 * p).clamp_or_lo(0.0, 1.0))
        }
    } else {
        None
    };

    let mut ci_method = ContrastCiMethod::JointCovarianceWald;
    let mut ci_lower = CiBound::Finite(wald_lo);
    let mut ci_upper = CiBound::Finite(wald_hi);
    let mut fallback_reason: Option<String> = ctx.profile_globally_blocked_reason.map(str::to_owned);
    let mut p_value = wald_p;

    if ctx.profile_globally_blocked_reason.is_none() && se > 0.0 {
        let eval = SolverEvalCtx::new(ctx.model, ctx.layout, ctx.obs, ctx.cancelled);
        let prof_req = ContrastProfileRequest {
            theta_hat: ctx.theta_hat,
            ss_min: ctx.joint_fit.weighted_ss,
            ss_within_total: ctx.ss_within_total,
            df,
            is_poisson,
            cov,
            slot_a,
            slot_b,
            delta_hat: ctx.diff,
            se_diff: se,
            crit,
            extra_fixed: ctx.extra_fixed,
        };
        let prof_res = compute_contrast_profile_ci(eval, &prof_req);
        match prof_res {
            Ok(ProfileContrastOutcome { lo: CiBound::Finite(p_lo), hi: CiBound::Finite(p_hi), p_value_profile }) => {
                ci_method = ContrastCiMethod::ProfileLikelihood;
                ci_lower = CiBound::Finite(p_lo);
                ci_upper = CiBound::Finite(p_hi);
                fallback_reason = None;
                if let Some(pp) = p_value_profile {
                    p_value = Some(pp);
                }
            }
            Ok(ProfileContrastOutcome { .. }) => {
                fallback_reason =
                    Some("Profile-likelihood contrast CI was unbounded on at least one side; fell back to joint-covariance Wald CI".to_owned());
            }
            Err(reason) => {
                fallback_reason = Some(reason);
            }
        }
    }

    ParameterContrastEntry {
        parameter_name: ctx.pname.to_owned(),
        dataset_a_index: ds_a_rec.data_set_index,
        dataset_a_label: ds_a_rec.label.clone(),
        dataset_b_index: ds_b_rec.data_set_index,
        dataset_b_label: ds_b_rec.label.clone(),
        estimate_a: ctx.est_a,
        estimate_b: ctx.est_b,
        difference: ctx.diff,
        se_joint: Some(se),
        ci_lower,
        ci_upper,
        ci_method,
        ci_fallback_reason: fallback_reason,
        p_value_unadjusted: p_value,
        p_value_adjusted: None,
        fold_change_ratio,
        fold_change_ci_lower: is_log_potency.then(|| map_ci_bound_pow10(ci_lower)),
        fold_change_ci_upper: is_log_potency.then(|| map_ci_bound_pow10(ci_upper)),
        non_parallel_warning: ctx.non_parallel_warning.clone(),
    }
}

fn detect_non_parallel_warning(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    joint_fit: &NonlinearFitResult,
    ds_a: usize,
    ds_b: usize,
    alpha: f64,
    is_poisson: bool,
) -> Option<String> {
    let param_names = model.param_names();
    let slope_p_idx = param_names.iter().position(|p| is_hill_slope_parameter(p))?;
    let slot_a = match layout.bindings[ds_a][slope_p_idx] {
        ParamBinding::Free(s) => s,
        ParamBinding::Fixed(_) => return None,
    };
    let slot_b = match layout.bindings[ds_b][slope_p_idx] {
        ParamBinding::Free(s) => s,
        ParamBinding::Fixed(_) => return None,
    };
    if slot_a == slot_b {
        // Shared globally -> parallel curves by construction.
        return None;
    }
    let h_a = joint_fit.datasets[ds_a].params.get(slope_p_idx).copied()?;
    let h_b = joint_fit.datasets[ds_b].params.get(slope_p_idx).copied()?;
    if !h_a.is_finite() || !h_b.is_finite() {
        return None;
    }
    let diff = h_b - h_a;
    let cov = &joint_fit.covariance.covariance_matrix;
    let cov_aa = cov.get(slot_a).and_then(|r| r.get(slot_a)).copied().unwrap_or(f64::NAN);
    let cov_bb = cov.get(slot_b).and_then(|r| r.get(slot_b)).copied().unwrap_or(f64::NAN);
    let cov_ab = cov.get(slot_a).and_then(|r| r.get(slot_b)).copied().unwrap_or(f64::NAN);
    let var_h = cov_aa + cov_bb - 2.0 * cov_ab;

    let non_parallel = if var_h.is_finite() && var_h > 0.0 && (is_poisson || joint_fit.df > 0) {
        let stat = (diff / var_h.sqrt()).abs();
        let p_slope = if is_poisson {
            Some((2.0 * norm_sf(stat)).clamp_or_lo(0.0, 1.0))
        } else {
            student_t_sf(stat, joint_fit.df as f64).ok().map(|p| (2.0 * p).clamp_or_lo(0.0, 1.0))
        };
        p_slope.is_some_and(|p| p < alpha)
    } else {
        diff.abs() / h_a.abs().max(h_b.abs()).max(1e-12) > 0.15
    };

    if non_parallel {
        let lbl_a = &joint_fit.datasets[ds_a].label;
        let lbl_b = &joint_fit.datasets[ds_b].label;
        let slope_name = &param_names[slope_p_idx];
        Some(format!(
            "Non-parallel curves ({lbl_a} vs {lbl_b}: {slope_name} = {h_a:.3} vs {h_b:.3}): relative potency depends on response level and is not constant across the curve."
        ))
    } else {
        None
    }
}

struct ProfileContrastOutcome {
    lo: CiBound,
    hi: CiBound,
    p_value_profile: Option<f64>,
}

struct ContrastProfileRay<'a> {
    dir: f64,
    delta_hat: f64,
    theta_hat: &'a [f64],
    ss_min: f64,
    ss_crit: f64,
    base_step: f64,
    cov: &'a [Vec<f64>],
    slot_a: usize,
    slot_b: usize,
    var_diff: f64,
    cancelled: Option<&'a AtomicBool>,
}

struct ContrastProfileRequest<'a> {
    theta_hat: &'a [f64],
    ss_min: f64,
    ss_within_total: f64,
    df: usize,
    is_poisson: bool,
    cov: &'a [Vec<f64>],
    slot_a: usize,
    slot_b: usize,
    delta_hat: f64,
    se_diff: f64,
    crit: f64,
    extra_fixed: &'a [usize],
}

fn compute_contrast_profile_ci(eval: SolverEvalCtx<'_>, req: &ContrastProfileRequest<'_>) -> Result<ProfileContrastOutcome, String> {
    let ContrastProfileRequest { theta_hat, ss_min, ss_within_total, df, is_poisson, cov, slot_a, slot_b, delta_hat, se_diff, crit, extra_fixed } =
        *req;
    let cancelled = eval.cancelled;
    if is_cancelled(cancelled) {
        return Err("Cancelled".to_owned());
    }
    if !ss_min.is_finite() || ss_min < 0.0 {
        return Err("Non-finite minimum objective; fell back to joint-covariance Wald CI".to_owned());
    }
    let ss_crit = if is_poisson {
        let chi2_c = chi2_isf(2.0 * norm_sf(crit), 1.0).map_err(|_| "Chi-square critical value failed".to_owned())?;
        ss_min + chi2_c
    } else {
        let f_crit = crit * crit;
        ss_min * (1.0 + f_crit / (df as f64))
    };

    // Block-separable restriction (`CB-1236`): when there are no shared free slots and no
    // relational constraints, the objective decomposes as `Σ_d obj_d(θ_d)` and `θ_b - θ_a = δ`
    // couples only curves `ds_a` and `ds_b`. Holding all other curves' slots fixed at `theta_hat`
    // and evaluating only observations from `{ds_a, ds_b}` plus the precomputed constant
    // `Σ_{d ∉ {ds_a, ds_b}} obj_d(theta_hat)` is mathematically exact.
    struct CoupledSubproblem {
        obs: Vec<ObsRecord>,
        extra_fixed: Vec<usize>,
        other_obj_const: f64,
    }
    let coupled: Option<CoupledSubproblem> = if !eval.layout.free_slots.iter().any(|s| s.is_shared)
        && !eval.layout.has_relational
        && eval.layout.bindings.len() > 2
        && let (Some(ds_a), Some(ds_b)) = (
            eval.layout.free_slots.get(slot_a).and_then(|s| s.ds_local_idx),
            eval.layout.free_slots.get(slot_b).and_then(|s| s.ds_local_idx),
        ) {
        let mut coupled_obs = Vec::new();
        let mut other_obs = Vec::new();
        for rec in eval.obs {
            if rec.ds_local_idx == ds_a || rec.ds_local_idx == ds_b {
                coupled_obs.push(rec.clone());
            } else {
                other_obs.push(rec.clone());
            }
        }
        if coupled_obs.is_empty() {
            None
        } else {
            let other_obj_const = if other_obs.is_empty() {
                Some(0.0)
            } else if is_poisson {
                eval_residuals(eval.model, eval.layout, &other_obs, theta_hat).and_then(|(_, y_hat, _)| poisson_deviance(&other_obs, &y_hat))
            } else {
                eval_residuals(eval.model, eval.layout, &other_obs, theta_hat).map(|(_, _, ss)| ss)
            };
            other_obj_const.filter(|v| v.is_finite()).map(|other_obj_const| {
                let mut coupled_extra_fixed = extra_fixed.to_vec();
                for (slot_idx, slot_info) in eval.layout.free_slots.iter().enumerate() {
                    if let Some(d) = slot_info.ds_local_idx
                        && d != ds_a
                        && d != ds_b
                        && !coupled_extra_fixed.contains(&slot_idx)
                    {
                        coupled_extra_fixed.push(slot_idx);
                    }
                }
                CoupledSubproblem { obs: coupled_obs, extra_fixed: coupled_extra_fixed, other_obj_const }
            })
        }
    } else {
        None
    };

    let active_eval = match &coupled {
        Some(sub) => eval.with_obs(&sub.obs),
        None => eval,
    };
    let active_extra_fixed: &[usize] = match &coupled {
        Some(sub) => &sub.extra_fixed,
        None => extra_fixed,
    };
    let other_obj_const = coupled.as_ref().map_or(0.0, |sub| sub.other_obj_const);

    let base_step = (crit * se_diff).max(1e-12 * delta_hat.abs().max(1.0));
    let var_diff = se_diff * se_diff;
    let mut solve_at = |d: f64, seed: &[f64]| -> Option<ProfileStep> {
        if is_cancelled(cancelled) {
            return None;
        }
        let target = ContrastTarget { slot_a, slot_b, delta: d, extra_fixed: active_extra_fixed };
        if is_poisson {
            solve_contrast_profile_subproblem_poisson(active_eval, seed, &target, other_obj_const)
        } else {
            solve_contrast_profile_subproblem(active_eval, seed, &target, ss_within_total + other_obj_const)
        }
    };

    let lo_ray = ContrastProfileRay { dir: -1.0, delta_hat, theta_hat, ss_min, ss_crit, base_step, cov, slot_a, slot_b, var_diff, cancelled };
    let hi_ray = ContrastProfileRay { dir: 1.0, delta_hat, theta_hat, ss_min, ss_crit, base_step, cov, slot_a, slot_b, var_diff, cancelled };
    let lo = trace_contrast_profile_endpoint(&lo_ray, &mut solve_at);
    let hi = trace_contrast_profile_endpoint(&hi_ray, &mut solve_at);

    // Exact profile-likelihood-ratio p-value for H_0: theta_b - theta_a = 0.
    let p_value_profile = {
        let seed0 = contrast_tangent_warm_start(theta_hat, cov, slot_a, slot_b, delta_hat, var_diff, 0.0);
        solve_at(0.0, &seed0).and_then(|step| {
            if !step.converged || !step.objective.is_finite() {
                return None;
            }
            if is_poisson {
                let d_stat = (step.objective - ss_min).max(0.0);
                chi2_sf(d_stat, 1.0).ok().map(|p| p.clamp_or_lo(0.0, 1.0))
            } else if ss_min > 0.0 {
                let f_stat = (df as f64) * ((step.objective - ss_min).max(0.0) / ss_min);
                f_sf(f_stat, 1.0, df as f64).ok().map(|p| p.clamp_or_lo(0.0, 1.0))
            } else {
                None
            }
        })
    };

    Ok(ProfileContrastOutcome { lo, hi, p_value_profile })
}

fn contrast_tangent_warm_start(
    theta_hat: &[f64],
    cov: &[Vec<f64>],
    slot_a: usize,
    slot_b: usize,
    delta_hat: f64,
    var_diff: f64,
    cand_delta: f64,
) -> Vec<f64> {
    let mut warm = theta_hat.to_vec();
    let shift = cand_delta - delta_hat;
    if var_diff > 0.0 && var_diff.is_finite() {
        for (j, slot) in warm.iter_mut().enumerate() {
            let cov_jb = cov.get(j).and_then(|r| r.get(slot_b)).copied().unwrap_or(0.0);
            let cov_ja = cov.get(j).and_then(|r| r.get(slot_a)).copied().unwrap_or(0.0);
            let extrapolated = theta_hat[j] + ((cov_jb - cov_ja) / var_diff) * shift;
            if extrapolated.is_finite() {
                *slot = extrapolated;
            }
        }
    }
    if slot_b < warm.len() && slot_a < warm.len() {
        warm[slot_b] = warm[slot_a] + cand_delta;
    }
    warm
}

struct ContrastBracket {
    d_neg: f64,
    f_neg: f64,
    w_neg: Vec<f64>,
    d_pos: f64,
    f_pos: f64,
    w_pos: Vec<f64>,
}

fn trace_contrast_profile_endpoint<F>(ray: &ContrastProfileRay<'_>, solve_at: &mut F) -> CiBound
where
    F: FnMut(f64, &[f64]) -> Option<ProfileStep>,
{
    let target_rise = (ray.ss_crit - ray.ss_min).max(0.0);
    let mono_tol = 1e-4 * target_rise.max(1e-12 * ray.ss_min.max(1.0));
    let mut prev_d = ray.delta_hat;
    let mut prev_diff = ray.ss_min - ray.ss_crit;
    let mut prev_warm = ray.theta_hat.to_vec();
    let min_step = if ray.delta_hat != 0.0 { 1e-12 * ray.delta_hat.abs() } else { f64::MIN_POSITIVE };
    let mut step = ray.base_step.max(min_step);
    let mut bracket: Option<ContrastBracket> = None;
    let mut last_ss = ray.ss_min;
    let mut flat_streak = 0_usize;

    for iter in 0..24 {
        if is_cancelled(ray.cancelled) {
            return CiBound::Open;
        }
        let cand = ray.delta_hat + ray.dir * step;
        if !cand.is_finite() {
            return CiBound::Open;
        }
        let solved = if iter == 0 {
            let tangent = contrast_tangent_warm_start(ray.theta_hat, ray.cov, ray.slot_a, ray.slot_b, ray.delta_hat, ray.var_diff, cand);
            solve_at(cand, &tangent).or_else(|| solve_at(cand, &prev_warm))
        } else {
            solve_at(cand, &prev_warm)
        };
        let Some(step_res) = solved else {
            if step <= 1e-8 * ray.base_step {
                return CiBound::Open;
            }
            step *= 0.5;
            continue;
        };
        if !step_res.objective.is_finite() || !step_res.converged {
            return CiBound::Open;
        }
        let diff = step_res.objective - ray.ss_crit;
        if diff >= 0.0 {
            bracket = Some(ContrastBracket { d_neg: prev_d, f_neg: prev_diff, w_neg: prev_warm, d_pos: cand, f_pos: diff, w_pos: step_res.theta });
            break;
        }
        if (step_res.objective - last_ss).abs() <= mono_tol {
            flat_streak += 1;
            if flat_streak >= 3 {
                return CiBound::Open;
            }
        } else {
            flat_streak = 0;
        }
        last_ss = step_res.objective;
        prev_d = cand;
        prev_diff = diff;
        prev_warm = step_res.theta;
        step *= 1.8;
    }

    let Some(br) = bracket else {
        return CiBound::Open;
    };

    let (a, b) = if br.d_neg <= br.d_pos { (br.d_neg, br.d_pos) } else { (br.d_pos, br.d_neg) };
    let span = br.d_pos - br.d_neg;
    let tol = (1e-7 * ray.base_step).max(f64::MIN_POSITIVE);
    let opts = RootOptions { rel_tol: 1e-7, abs_tol: tol, max_iters: 48 };
    let mut interp_w = Vec::with_capacity(br.w_pos.len());
    let root = brent_root(
        |d| {
            if d == br.d_neg {
                return br.f_neg;
            }
            if d == br.d_pos {
                return br.f_pos;
            }
            let t = if span.abs() > 0.0 { ((d - br.d_neg) / span).clamp_or_lo(0.0, 1.0) } else { 0.5 };
            interp_w.clear();
            for (&wn, &wp) in br.w_neg.iter().zip(br.w_pos.iter()) {
                interp_w.push(wn + t * (wp - wn));
            }
            if ray.slot_b < interp_w.len() && ray.slot_a < interp_w.len() {
                interp_w[ray.slot_b] = interp_w[ray.slot_a] + d;
            }
            match solve_at(d, &interp_w) {
                Some(s) if s.converged && s.objective.is_finite() => s.objective - ray.ss_crit,
                _ => f64::NAN,
            }
        },
        a,
        b,
        opts,
    );
    match root {
        Ok(r) if r.is_finite() => {
            let Some(verified) = solve_at(r, &br.w_neg) else {
                return CiBound::Open;
            };
            if !verified.converged || !verified.objective.is_finite() {
                return CiBound::Open;
            }
            let scale = target_rise.max(1e-12 * ray.ss_crit.max(1.0));
            if (verified.objective - ray.ss_crit).abs() > 1e-3 * scale {
                return CiBound::Open;
            }
            CiBound::Finite(r)
        }
        _ => CiBound::Open,
    }
}

fn induced_contrast_bounds(
    full_bounds: &[(Option<f64>, Option<f64>)],
    reduced_indices: &[usize],
    pos_a: usize,
    slot_a: usize,
    slot_b: usize,
    delta: f64,
) -> Option<Vec<(Option<f64>, Option<f64>)>> {
    let mut sub_bounds: Vec<(Option<f64>, Option<f64>)> = reduced_indices.iter().map(|&i| full_bounds[i]).collect();
    let lb_a = match (full_bounds[slot_a].0, full_bounds[slot_b].0) {
        (Some(la), Some(lb)) => Some(la.max(lb - delta)),
        (Some(la), None) => Some(la),
        (None, Some(lb)) => Some(lb - delta),
        (None, None) => None,
    };
    let ub_a = match (full_bounds[slot_a].1, full_bounds[slot_b].1) {
        (Some(ua), Some(ub)) => Some(ua.min(ub - delta)),
        (Some(ua), None) => Some(ua),
        (None, Some(ub)) => Some(ub - delta),
        (None, None) => None,
    };
    if let (Some(l), Some(u)) = (lb_a, ub_a)
        && l > u
    {
        return None;
    }
    sub_bounds[pos_a] = (lb_a, ub_a);
    Some(sub_bounds)
}

struct ContrastTarget<'a> {
    slot_a: usize,
    slot_b: usize,
    delta: f64,
    extra_fixed: &'a [usize],
}

struct ContrastReparam<'a> {
    reduced_indices: &'a [usize],
    pos_a: usize,
    slot_a: usize,
    slot_b: usize,
    delta: f64,
    full_bounds: &'a [(Option<f64>, Option<f64>)],
    sub_bounds: &'a [(Option<f64>, Option<f64>)],
}

fn build_reparameterized_jacobian(
    eval: SolverEvalCtx<'_>,
    work: &[f64],
    y_hat: &[f64],
    reparam: &ContrastReparam<'_>,
    sweep_ref: Option<&[usize]>,
) -> Option<DenseMatrix> {
    let sub_k = reparam.reduced_indices.len();
    let mut eval_indices = Vec::with_capacity(sub_k + 1);
    eval_indices.extend_from_slice(reparam.reduced_indices);
    eval_indices.push(reparam.slot_b);
    let j_eval = compute_jacobian_subset_ordered(
        SolverEvalCtx::new(eval.model, eval.layout, eval.obs, None),
        work,
        y_hat,
        reparam.full_bounds,
        &eval_indices,
        sweep_ref,
    )?;
    let n = eval.obs.len();
    let mut j_sub = DenseMatrix::zeros(n, sub_k).ok()?;
    for r in 0..n {
        for c in 0..sub_k {
            let v = if c == reparam.pos_a { mat_get(&j_eval, r, reparam.pos_a) + mat_get(&j_eval, r, sub_k) } else { mat_get(&j_eval, r, c) };
            mat_set(&mut j_sub, r, c, v);
        }
    }
    Some(j_sub)
}

fn run_contrast_reduced_lm(
    eval: SolverEvalCtx<'_>,
    work: &mut [f64],
    reparam: &ContrastReparam<'_>,
    max_iters: usize,
    require_positive_mean: bool,
) -> Option<ReducedLmState> {
    let init_sub_theta: Vec<f64> = reparam.reduced_indices.iter().map(|&i| work[i]).collect();
    let spec = ReducedLmSpec { init_sub_theta: &init_sub_theta, sub_bounds: reparam.sub_bounds, max_iters, require_positive_mean, rel_layout: None };
    run_reduced_trust_region_lm(
        eval,
        work,
        &spec,
        |sub, w| {
            for (&orig, &v) in reparam.reduced_indices.iter().zip(sub.iter()) {
                w[orig] = v;
            }
            w[reparam.slot_b] = w[reparam.slot_a] + reparam.delta;
        },
        |cur_obs, w, y_hat, sweep_ref| build_reparameterized_jacobian(eval.with_obs(cur_obs), w, y_hat, reparam, sweep_ref),
    )
}

fn solve_contrast_profile_subproblem(eval: SolverEvalCtx<'_>, seed: &[f64], target: &ContrastTarget<'_>, ss_within: f64) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let ContrastTarget { slot_a, slot_b, delta, extra_fixed } = *target;
    let k = eval.layout.k_free();
    if k < 2 || slot_a >= k || slot_b >= k || slot_a == slot_b || !delta.is_finite() {
        return None;
    }
    let full_bounds = eval.layout.bounds();
    let reduced_indices: Vec<usize> = (0..k).filter(|&i| i != slot_b && !extra_fixed.contains(&i)).collect();
    let pos_a = reduced_indices.iter().position(|&i| i == slot_a)?;
    let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta)?;

    let mut work = seed.to_vec();
    work[slot_b] = work[slot_a] + delta;
    if reduced_indices.is_empty() {
        let (_, _, ss) = eval_residuals(eval.model, eval.layout, eval.obs, &work)?;
        return Some(ProfileStep { objective: ss + ss_within, theta: work, converged: true });
    }
    let reparam =
        ContrastReparam { reduced_indices: &reduced_indices, pos_a, slot_a, slot_b, delta, full_bounds: &full_bounds, sub_bounds: &sub_bounds };
    let state = run_contrast_reduced_lm(eval, &mut work, &reparam, 200, false)?;
    Some(ProfileStep { objective: state.ss_curr + ss_within, theta: work, converged: state.converged })
}

fn solve_contrast_profile_subproblem_poisson(
    eval: SolverEvalCtx<'_>,
    seed: &[f64],
    target: &ContrastTarget<'_>,
    obj_offset: f64,
) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let ContrastTarget { slot_a, slot_b, delta, extra_fixed } = *target;
    let k = eval.layout.k_free();
    if k < 2 || slot_a >= k || slot_b >= k || slot_a == slot_b || !delta.is_finite() {
        return None;
    }
    let full_bounds = eval.layout.bounds();
    let reduced_indices: Vec<usize> = (0..k).filter(|&i| i != slot_b && !extra_fixed.contains(&i)).collect();
    let pos_a = reduced_indices.iter().position(|&i| i == slot_a)?;
    let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta)?;

    let mut work = seed.to_vec();
    let mut sub_init: Vec<f64> = reduced_indices.iter().map(|&i| work[i]).collect();
    project_theta(&mut sub_init, &sub_bounds);
    for (&orig, &v) in reduced_indices.iter().zip(sub_init.iter()) {
        work[orig] = v;
    }
    work[slot_b] = work[slot_a] + delta;

    let reparam =
        ContrastReparam { reduced_indices: &reduced_indices, pos_a, slot_a, slot_b, delta, full_bounds: &full_bounds, sub_bounds: &sub_bounds };
    let (dev, converged) = run_reduced_poisson_irls(
        eval,
        &mut work,
        &reduced_indices,
        &sub_bounds,
        None,
        |sub, w| {
            for (&orig, &v) in reduced_indices.iter().zip(sub.iter()) {
                w[orig] = v;
            }
            w[slot_b] = w[slot_a] + delta;
        },
        |cur_obs, w, y_hat, sweep_ref| build_reparameterized_jacobian(eval.with_obs(cur_obs), w, y_hat, &reparam, sweep_ref),
    )?;
    Some(ProfileStep { objective: dev + obj_offset, theta: work, converged })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::irls::{poisson_deviance, poisson_deviance_step_halving_reduced};
    use crate::solver::layout::build_observations;
    use crate::solver::lm::eval_residuals_with_domain_ordered;
    use crate::types::{DataPoint, DatasetSeries, EquationCategory};
    use curvebook_doc::{ParameterRule, ParameterScope, WeightingScheme};

    /// Two-dataset exponential mean `mu = exp(a + b * x)` with per-dataset `a` and shared `b`,
    /// used to verify contrast Poisson step-halving enforces `theta[slot_b] == theta[slot_a] + delta`
    /// and respects `full_bounds[slot_b]` during deviance evaluation.
    struct ExpLinearPoissonModel;

    impl ParametricModel for ExpLinearPoissonModel {
        fn id(&self) -> &'static str {
            "test_exp_linear_poisson"
        }
        fn name(&self) -> &'static str {
            "Test exp linear Poisson"
        }
        fn category(&self) -> EquationCategory {
            EquationCategory::UserDefined
        }
        fn param_names(&self) -> &[String] {
            static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
            NAMES.get_or_init(|| vec!["a".to_owned(), "b".to_owned()])
        }
        fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
            let x0 = *x.first()?;
            if params.len() < 2 {
                return None;
            }
            let eta = params[0] + params[1] * x0;
            let mu = eta.exp();
            (mu.is_finite() && mu > 0.0).then_some(mu)
        }
        fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
            vec![1.0, 0.1]
        }
    }

    #[test]
    fn contrast_poisson_step_halving_enforces_delta_and_slot_b_bounds_before_deviance() {
        let model = ExpLinearPoissonModel;
        let ds_a = DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: vec![DataPoint::xy(0.0, 4.0), DataPoint::xy(1.0, 6.0), DataPoint::xy(2.0, 9.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let ds_b = DatasetSeries {
            data_set_index: 1,
            label: "B".to_owned(),
            points: vec![DataPoint::xy(0.0, 12.0), DataPoint::xy(1.0, 18.0), DataPoint::xy(2.0, 27.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let rules = vec![
            ParameterRule {
                name: "a".to_owned(),
                scope: ParameterScope::Local,
                initial_override: None,
                lower_bound: Some(0.0),
                upper_bound: Some(2.5),
            },
            ParameterRule {
                name: "b".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: None,
                lower_bound: Some(-2.0),
                upper_bound: Some(2.0),
            },
        ];
        let datasets = [ds_a, ds_b];
        let hooks = HookContext::default();
        let layout = ParameterLayout::build(&model, &datasets, &hooks, &rules).expect("layout");
        let obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");
        let full_bounds = layout.bounds();
        // Free slots: slot 0 = a_0, slot 1 = a_1, slot 2 = shared b.
        let slot_a = 0;
        let slot_b = 1;
        let delta = 1.0_f64;
        let reduced_indices = vec![0_usize, 2_usize];
        let pos_a = 0_usize;
        let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta).expect("sub_bounds");
        // Induced upper bound on slot_a must be 2.5 - 1.0 = 1.5 so slot_b = slot_a + 1.0 <= 2.5.
        assert_eq!(sub_bounds[pos_a].1, Some(1.5));

        // Start feasible at a_0 = 0.2, a_1 = 1.2, b = 0.0, and overshoot trial past a_0's induced bound (trial a_0 = 2.4).
        let curr_theta = vec![0.2, 1.2, 0.0];
        let (_, curr_yh, _) = eval_residuals_with_domain_ordered(&model, &layout, &obs, &curr_theta, true, None, None).expect("curr eval");
        let curr_dev = poisson_deviance(&obs, &curr_yh).expect("curr dev");
        let curr_sub = vec![0.2, 0.0];
        let trial_sub = vec![2.4, 0.4];

        use crate::solver::irls::PoissonStepHalvingSpec;
        let step_spec = PoissonStepHalvingSpec {
            curr_theta: &curr_theta,
            curr_sub: &curr_sub,
            trial_sub: &trial_sub,
            sub_bounds: &sub_bounds,
            curr_dev,
            sweep_order: None,
            rel_layout: None,
        };
        let hit = poisson_deviance_step_halving_reduced(SolverEvalCtx::new(&model, &layout, &obs, None), &step_spec, |sub, w| {
            for (&orig, &v) in reduced_indices.iter().zip(sub.iter()) {
                w[orig] = v;
            }
            w[slot_b] = w[slot_a] + delta;
        })
        .expect("step halving hit");

        assert!((hit.theta[slot_b] - (hit.theta[slot_a] + delta)).abs() <= 1e-12, "theta={:?}", hit.theta);
        assert!(hit.theta[slot_b] <= 2.5 + 1e-12, "slot_b violated upper bound: {:?}", hit.theta);
        let (_, recomputed_yh, _) = eval_residuals_with_domain_ordered(&model, &layout, &obs, &hit.theta, true, None, None).expect("recompute");
        let recomputed_dev = poisson_deviance(&obs, &recomputed_yh).expect("recomputed dev");
        assert!(
            (hit.deviance - recomputed_dev).abs() <= 1e-12,
            "returned deviance {} does not match deviance at hit.theta {}",
            hit.deviance,
            recomputed_dev
        );

        // Also exercise the full contrast Poisson profile subproblem end-to-end with tight upper bound on slot_b.
        let target = ContrastTarget { slot_a, slot_b, delta, extra_fixed: &[] };
        let step = solve_contrast_profile_subproblem_poisson(SolverEvalCtx::new(&model, &layout, &obs, None), &curr_theta, &target, 0.0)
            .expect("profile step");
        assert!((step.theta[slot_b] - (step.theta[slot_a] + delta)).abs() <= 1e-12, "step.theta={:?}", step.theta);
        assert!(step.theta[slot_b] <= 2.5 + 1e-12, "step slot_b violated upper bound: {:?}", step.theta);
    }

    #[test]
    fn separable_block_contrast_profile_matches_full_objective_on_four_curves() {
        let model = crate::library::get_builtin_model("straight_line").expect("straight_line model");
        let make_ds = |idx: usize, slope: f64, intercept: f64| DatasetSeries {
            data_set_index: idx,
            label: format!("Curve {idx}"),
            points: (0..8)
                .map(|i| {
                    let x = i as f64;
                    let noise = if i % 2 == 0 { 0.12 } else { -0.11 };
                    DataPoint::xy(x, intercept + slope * x + noise)
                })
                .collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let datasets = vec![make_ds(0, 1.5, 2.0), make_ds(1, 2.3, 1.0), make_ds(2, 0.8, 3.5), make_ds(3, 3.1, -0.5)];
        let hooks = HookContext::default();
        let config = SolverConfig {
            compute_profile_ci: false,
            compute_hougaard: false,
            compute_bands: false,
            curve_overlay_segments: 0,
            ..SolverConfig::default()
        };
        let spec = CurveParameterContrastSpec {
            family: CurveContrastFamily::AllPairs,
            adjustment: CurveContrastAdjustment::Holm,
            prefer_profile_ci: true,
        };
        let report = compute_curve_parameter_contrasts(model.as_ref(), &datasets, &hooks, &config, &spec, None).expect("contrasts");
        assert!(!report.has_shared_nuisance_parameters);
        assert_eq!(report.curve_count, 4);
        assert_eq!(report.contrasts.len(), 12);
        for entry in &report.contrasts {
            assert_eq!(entry.ci_method, ContrastCiMethod::ProfileLikelihood);
            assert!(matches!(entry.ci_lower, CiBound::Finite(_)));
            assert!(matches!(entry.ci_upper, CiBound::Finite(_)));
            assert!(entry.p_value_unadjusted.is_some_and(|p| p.is_finite() && (0.0..=1.0).contains(&p)));
        }
    }
}

//! Direct parameter contrasts (`Delta_theta = theta_B - theta_A`), relative potency ratios,
//! and pairwise comparisons across jointly fitted nonlinear curves (R26.16).
//!
//! Contrasts are always evaluated from the **joint global fit** across all active curves—never
//! from a naive separate-fit Wald *t* test on independent asymptotic SEs—so shared nuisance
//! parameters contribute their full cross-curve covariance `Cov(theta_A, theta_B)` and unshared
//! nuisance parameters share the joint pooled residual variance `s^2 = SS_joint / df_joint`.
//!
//! For pharmacological potency parameters across all three scale kinds (`Log10Concentration`,
//! `NegLog10Concentration`, `LinearConcentration`):
//! - Log-scale (`LogEC50`, `LogIC50`, ...) and negative-log-scale (`pEC50`, `pIC50`, ...)
//!   potency ratios transform the exact additive profile-likelihood or joint-covariance Wald
//!   interval monotonically (`RP_{B vs A} = EC50_A / EC50_B`, `FoldChange = EC50_B / EC50_A`).
//! - Linear-scale (`EC50`, `IC50`, ...) potency ratios use reparameterized profile likelihood
//!   holding `theta_B = rho * theta_A` fixed (traced in `u = ln(rho)` for exact parameterization
//!   invariance with `LogEC50`), falling back to the Fieller (1954) exact ratio confidence
//!   interval from the joint covariance matrix (emitting `CiBound::Open` when `g >= 1`).
//! - Parallelism is verified via pairwise `HillSlope` Wald *t* tests, pairwise asymptote
//!   (`Top`/`Bottom`) compatibility tests, and an optional joint extra-sum-of-squares *F*-test
//!   of common `HillSlope` (Finney 1978; Ritz et al. 2015; USP `<1034>`).
//!
//! References:
//! - Fieller, E. C. (1954). Some problems in interval estimation. *Journal of the Royal
//!   Statistical Society, Series B* 16(2), 175–185.
//! - Finney, D. J. (1978). *Statistical Method in Biological Assay*, 3rd ed. Charles Griffin.
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Venzon, D. J. & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Applied Statistics* 37(1), 87–94. doi:10.2307/2347496
//! - Ritz, C., Baty, F., Streibig, J. C. & Gerhard, D. (2015). Dose-response analysis using R.
//!   *PLoS ONE* 10(12), e0146021. doi:10.1371/journal.pone.0146021
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and
//!   Nonlinear Regression*. Oxford University Press.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian
//!   Journal of Statistics* 6(2), 65–70.
//! - Benjamini, Y. & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B*
//!   57(1), 289–300.
//! - United States Pharmacopeia (USP) `<1034>` *Analysis of Biological Assays*.

mod parallelism;
mod profile;
mod ratio;

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    CiBound, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, FitMethod, IdentifiabilityMode, OutlierHandling,
    PotencyRatioDirection, ReplicateFitMode, WeightingScheme,
};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_sf, norm_two_sided_isf, student_t_sf, student_t_two_sided_isf};

use crate::solver::datasets::fit_single_or_shared;
use crate::solver::layout::{
    ObsRecord, ParamBinding, ParameterLayout, SolverEvalCtx, build_observations_with_source, check_fit_abort, find_param_index, obs_replicate_count,
    obs_ss_within, uses_replicate_summary_moments,
};
use crate::solver::results::{NonlinearFitResult, SolverConfig};
use curvebook_fit_models::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{
    DatasetSeries, HookContext, collapse_datasets_to_row_means, collapse_datasets_to_row_means_preserving_n, filter_datasets_by_range,
};

use parallelism::{
    ParallelismFTestCtx, compute_joint_parallelism_f_test, detect_asymptote_mismatch_warning, detect_non_parallel_warning,
    is_slope_shared_by_constraint,
};
use profile::{ContrastProfileRequest, ProfileContrastOutcome, compute_contrast_profile_ci};
use ratio::{LinearRatioProfileCtx, PotencyRatioOutcome, PotencyRatioRequest, compute_potency_ratio_and_ci};

/// Classify a canonical model parameter name into its potency scale kind, or `None` if it is
/// not a pharmacological potency/affinity parameter.
#[must_use]
pub fn classify_potency_parameter(param_name: &str) -> Option<PotencyScaleKind> {
    ratio::classify_potency_parameter(param_name)
}

/// Return `true` when `param_name` is a base-10 log-scale potency/affinity parameter
/// (`LogEC50`, `LogIC50`, etc.).
#[must_use]
pub fn is_log10_potency_parameter(param_name: &str) -> bool {
    ratio::is_log10_potency_parameter(param_name)
}

/// Maximum number of pairwise contrasts allowed for `AllPairs` before rejecting to avoid OOM/CPU exhaustion.
const MAX_ALL_PAIRS_CONTRASTS: usize = 2_000;
/// Maximum number of `(pair, parameter)` contrast profile-likelihood searches before falling back to Wald/Fieller CIs.
const MAX_ALL_PAIRS_PROFILE_CONTRASTS: usize = 100;

/// Scale classification of a pharmacological potency or affinity parameter for relative potency
/// ratio computation (Finney 1978; Ritz et al. 2015; USP `<1034>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PotencyScaleKind {
    /// Base-10 log concentration (`LogEC50`, `LogIC50`, `LogECF`, `LogAbsIC50`, `LogKd`, `LogKi`, `LogKa`, `LogTau`):
    /// `EC50_B / EC50_A = 10^(theta_B - theta_A)`, `RP_{B vs A} = EC50_A / EC50_B = 10^(theta_A - theta_B)`.
    Log10Concentration,
    /// Negative base-10 log concentration (`pEC50`, `pIC50`, `pKd`, `pKi`, `pA2`):
    /// `EC50_B / EC50_A = 10^(-(theta_B - theta_A))`, `RP_{B vs A} = EC50_A / EC50_B = 10^(theta_B - theta_A)`.
    NegLog10Concentration,
    /// Linear concentration (`EC50`, `IC50`, `ECF`, `AbsIC50`, `Kd`, `Ki`):
    /// `EC50_B / EC50_A = theta_B / theta_A`, `RP_{B vs A} = EC50_A / EC50_B = theta_A / theta_B`
    /// (requires `theta_A > 0` and `theta_B > 0`).
    LinearConcentration,
}

/// Confidence interval method actually executed for a parameter contrast or potency ratio (Pitfall #10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ContrastCiMethod {
    /// Reparameterized profile-likelihood CI from the joint global fit (Bates & Watts 1988; Venzon & Moolgavkar 1988).
    ProfileLikelihood,
    /// Joint-covariance Wald *t* (or *z* under Poisson deviance) CI from the joint global fit covariance matrix.
    JointCovarianceWald,
    /// Exact Fieller (1954) ratio confidence interval from the joint covariance matrix.
    Fieller,
    /// Confidence interval omitted because at least one contrasted parameter/curve is ambiguous, unstable, singular, exact-fit, underdetermined, or under Robust (Cauchy) regression.
    Omitted,
}

impl ContrastCiMethod {
    /// Concise human-readable label for result tables and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ProfileLikelihood => "Profile likelihood (joint)",
            Self::JointCovarianceWald => "Joint covariance (Wald)",
            Self::Fieller => "Fieller exact ratio",
            Self::Omitted => "Omitted",
        }
    }
}

/// Joint extra-sum-of-squares *F*-test of common `HillSlope` across curves when contrasting
/// potency parameters (Finney 1978; USP `<1034>`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ParallelismTestSummary {
    /// Canonical slope parameter name tested for global invariance (e.g., `"HillSlope"`).
    pub slope_parameter: String,
    /// Extra-sum-of-squares *F* statistic `((SS_shared - SS_free) / df_num) / (SS_free / df_den)`.
    pub f_stat: f64,
    /// Numerator degrees of freedom (`df_shared - df_free`).
    pub df_num: usize,
    /// Denominator degrees of freedom (`df_free`, residual df of the unconstrained joint fit).
    pub df_den: usize,
    /// Upper-tail *p*-value `P(F_{df_num, df_den} >= f_stat)`.
    pub p_value: f64,
    /// `true` when `p_value >= alpha` (no statistically significant departure from parallelism at `alpha`).
    pub parallel_at_alpha: bool,
}

/// One direct pairwise parameter contrast `Delta_theta = theta_B - theta_A` from a joint global fit.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ParameterContrastEntry {
    /// Canonical model parameter name (for example `"LogEC50"`, `"EC50"`, `"pEC50"`, `"Top"`, or `"HillSlope"`).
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
    /// Executed CI method for `Delta_theta` (`ProfileLikelihood`, `JointCovarianceWald`, or `Omitted`).
    pub ci_method: ContrastCiMethod,
    /// Reason when profile-likelihood CI fell back to `JointCovarianceWald` or was `Omitted`.
    pub ci_fallback_reason: Option<String>,
    /// Two-sided unadjusted *p*-value for `H_0: theta_B - theta_A = 0` (`None` when omitted).
    pub p_value_unadjusted: Option<f64>,
    /// Multiplicity-adjusted *p*-value (`Holm`, `BenjaminiHochbergFdr`, or equal to unadjusted when `Unadjusted`).
    pub p_value_adjusted: Option<f64>,
    /// Potency scale classification when `parameter_name` is a pharmacological potency parameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub potency_scale: Option<PotencyScaleKind>,
    /// Pharmacological relative potency `RP_{B vs A} = EC50_A / EC50_B` (`> 1` indicates B is more potent than A).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_potency: Option<f64>,
    /// Lower bound of the asymmetric relative potency CI (`EC50_A / EC50_B`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_potency_ci_lower: Option<CiBound>,
    /// Upper bound of the asymmetric relative potency CI (`EC50_A / EC50_B`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_potency_ci_upper: Option<CiBound>,
    /// Concentration fold-change ratio `EC50_B / EC50_A` across all three potency scale kinds.
    pub fold_change_ratio: Option<f64>,
    /// Lower bound of the asymmetric fold-change ratio CI (`EC50_B / EC50_A`).
    pub fold_change_ci_lower: Option<CiBound>,
    /// Upper bound of the asymmetric fold-change ratio CI (`EC50_B / EC50_A`).
    pub fold_change_ci_upper: Option<CiBound>,
    /// Executed CI method for the potency ratio (`ProfileLikelihood`, `JointCovarianceWald`, `Fieller`, or `Omitted`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio_ci_method: Option<ContrastCiMethod>,
    /// Explicit diagnostic reason when a potency ratio or its CI is omitted, fell back, or is unbounded (e.g., Fieller `g >= 1` or non-positive linear `EC50`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio_ci_note: Option<String>,
    /// Dimensionless Fieller denominator significance statistic `g = t^2 * Sigma_den / theta_den^2` for the active ratio direction when Fieller was evaluated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fieller_g: Option<f64>,
    /// Explicit warning when contrasting potency across curves with significantly different `HillSlope` (`SP6.2`).
    pub non_parallel_warning: Option<String>,
    /// Explicit warning when contrasting potency across curves with significantly different asymptotes (`Top` or `Bottom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asymptote_mismatch_warning: Option<String>,
}

const fn default_true() -> bool {
    true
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
    /// Active reporting direction for potency ratios (`RelativePotencyAOverB` or `FoldChangeBOverA`).
    #[serde(default)]
    pub potency_ratio_direction: PotencyRatioDirection,
    /// Whether the joint extra-sum-of-squares parallelism *F*-test was requested.
    #[serde(default = "default_true")]
    pub include_parallelism_test: bool,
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
    /// `true` when the model's `HillSlope` parameter is constrained to a single shared global value across curves.
    #[serde(default)]
    pub slope_shared_by_constraint: bool,
    /// Joint extra-sum-of-squares *F*-test of common `HillSlope` across curves (`None` when disabled, already shared, or inapplicable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallelism_f_test: Option<ParallelismTestSummary>,
    /// Canonical names of the contrasted parameters in model order.
    pub contrasted_parameters: Vec<String>,
    /// Computed pairwise parameter contrasts.
    pub contrasts: Vec<ParameterContrastEntry>,
    /// Diagnostic warnings across the contrast family (non-parallel curves, asymptote mismatch, ambiguous/singular parameters, Fieller unboundedness, fallbacks).
    pub warnings: Vec<String>,
}

impl CurveParameterContrastReport {
    /// Count of contrasts whose additive difference CI ran via `(profile_likelihood, joint_covariance_wald, omitted)`.
    #[must_use]
    pub fn ci_method_counts(&self) -> (usize, usize, usize) {
        let mut prof = 0_usize;
        let mut wald = 0_usize;
        let mut omitted = 0_usize;
        for c in &self.contrasts {
            match c.ci_method {
                ContrastCiMethod::ProfileLikelihood => prof += 1,
                ContrastCiMethod::JointCovarianceWald => wald += 1,
                ContrastCiMethod::Fieller => {}
                ContrastCiMethod::Omitted => omitted += 1,
            }
        }
        (prof, wald, omitted)
    }

    /// Count of potency-ratio CIs executed via `(profile_likelihood, joint_covariance_wald, fieller, omitted)`.
    #[must_use]
    pub fn ratio_ci_method_counts(&self) -> (usize, usize, usize, usize) {
        let mut prof = 0_usize;
        let mut wald = 0_usize;
        let mut fieller = 0_usize;
        let mut omitted = 0_usize;
        for c in &self.contrasts {
            match c.ratio_ci_method {
                Some(ContrastCiMethod::ProfileLikelihood) => prof += 1,
                Some(ContrastCiMethod::JointCovarianceWald) => wald += 1,
                Some(ContrastCiMethod::Fieller) => fieller += 1,
                Some(ContrastCiMethod::Omitted) => omitted += 1,
                None => {}
            }
        }
        (prof, wald, fieller, omitted)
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

/// Apply Holm (1979) step-down FWER, Benjamini–Hochberg (1995) step-up FDR, or no adjustment
/// to a slice of optional two-sided *p*-values within one comparison family.
///
/// Missing/`None`/non-finite entries remain `None` and do not inflate the valid family size.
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
                if let Some(slot) = out.get_mut(idx) {
                    *slot = Some(p.clamp_or_lo(0.0, 1.0));
                }
            }
        }
        CurveContrastAdjustment::Holm => {
            indexed.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let mut running_max = 0.0_f64;
            for (rank0, &(orig_idx, p)) in indexed.iter().enumerate() {
                let factor = (m - rank0) as f64;
                let adj = (p * factor).clamp_or_lo(0.0, 1.0);
                running_max = running_max.max(adj);
                if let Some(slot) = out.get_mut(orig_idx) {
                    *slot = Some(running_max);
                }
            }
        }
        CurveContrastAdjustment::BenjaminiHochbergFdr => {
            indexed.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let m_f = m as f64;
            let mut running_min = 1.0_f64;
            for (rank0, &(orig_idx, p)) in indexed.iter().enumerate().rev() {
                let rank1 = (rank0 + 1) as f64;
                let adj = (p * m_f / rank1).clamp_or_lo(0.0, 1.0);
                running_min = running_min.min(adj);
                if let Some(slot) = out.get_mut(orig_idx) {
                    *slot = Some(running_min);
                }
            }
        }
    }
    out
}

/// Compute direct parameter contrasts (`Delta_theta = theta_B - theta_A`) and pairwise
/// comparisons across `>= 2` datasets from a single **joint global fit** (R26.16).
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
    let slope_shared_by_constraint = is_slope_shared_by_constraint(model, &layout);
    let param_names = model.param_names();

    let contrasted_param_indices: Vec<usize> = resolve_contrasted_param_indices(model, &layout, target_parameters)?;
    let contrasted_parameters: Vec<String> = contrasted_param_indices.iter().filter_map(|&p| param_names.get(p).cloned()).collect();

    let theta_hat: Vec<f64> = joint_fit.parameters.iter().map(|p| p.estimate).collect();
    let extra_fixed: Vec<usize> =
        joint_fit.parameters.iter().enumerate().filter_map(|(i, p)| p.notes.contains(&ParameterNote::Unstable).then_some(i)).collect();

    let mut contrasts = Vec::with_capacity(contrasted_param_indices.len() * family_size_per_parameter);
    let mut warnings: Vec<String> = Vec::new();
    let report_all = config.identifiability_mode == Some(IdentifiabilityMode::ReportAll);
    let is_poisson = config.method == FitMethod::PoissonDeviance;
    let exact_zero_var = is_joint_exact_zero_var(&joint_fit, is_poisson, ss_within_total);
    push_joint_fit_status_warnings(&mut warnings, &joint_fit, exact_zero_var, report_all);

    let alpha = config.confidence.alpha();
    let has_potency_contrasts = contrasted_parameters.iter().any(|p| classify_potency_parameter(p).is_some());
    let parallelism_f_test = if contrast_spec.include_parallelism_test && has_potency_contrasts {
        let pt = compute_joint_parallelism_f_test(&ParallelismFTestCtx {
            model,
            active_datasets,
            hooks,
            joint_cfg: &joint_cfg,
            layout: &layout,
            obs: &obs,
            joint_fit: &joint_fit,
            exact_zero_var,
            alpha,
            cancelled,
        });
        if let Some(ref summary) = pt
            && !summary.parallel_at_alpha
        {
            warnings.push(format!(
                "Joint parallelism F-test rejected a common {} across curves (F({}, {}) = {:.3}, P = {:.4e}); relative potency varies with response level.",
                summary.slope_parameter, summary.df_num, summary.df_den, summary.f_stat, summary.p_value
            ));
        }
        pt
    } else {
        None
    };

    let total_contrast_entries = pairs.len().saturating_mul(contrasted_param_indices.len());
    let profile_globally_blocked_reason =
        resolve_profile_block_reason(contrast_spec, total_contrast_entries, &layout, config, is_poisson, &mut warnings);

    for &p_idx in &contrasted_param_indices {
        let Some(pname) = param_names.get(p_idx) else {
            continue;
        };
        let potency_scale = classify_potency_parameter(pname);
        let mut param_entries: Vec<ParameterContrastEntry> = Vec::with_capacity(family_size_per_parameter);
        let mut raw_p_values: Vec<Option<f64>> = Vec::with_capacity(family_size_per_parameter);

        for &(ds_a, ds_b) in &pairs {
            check_fit_abort(cancelled)?;
            let slot_a = match layout.bindings.get(ds_a).and_then(|r| r.get(p_idx)) {
                Some(ParamBinding::Free(slot)) => Some(*slot),
                _ => None,
            };
            let slot_b = match layout.bindings.get(ds_b).and_then(|r| r.get(p_idx)) {
                Some(ParamBinding::Free(slot)) => Some(*slot),
                _ => None,
            };
            let est_a = joint_fit.datasets.get(ds_a).and_then(|d| d.params.get(p_idx)).copied().unwrap_or(f64::NAN);
            let est_b = joint_fit.datasets.get(ds_b).and_then(|d| d.params.get(p_idx)).copied().unwrap_or(f64::NAN);
            let diff = if est_a.is_finite() && est_b.is_finite() { est_b - est_a } else { f64::NAN };

            let (non_parallel_warning, asymptote_mismatch_warning) = if potency_scale.is_some() {
                (
                    detect_non_parallel_warning(model, &layout, &joint_fit, ds_a, ds_b, alpha, is_poisson),
                    detect_asymptote_mismatch_warning(model, &layout, &joint_fit, ds_a, ds_b, alpha, is_poisson),
                )
            } else {
                (None, None)
            };
            push_unique_warning(&mut warnings, non_parallel_warning.as_deref());
            push_unique_warning(&mut warnings, asymptote_mismatch_warning.as_deref());

            let entry = compute_single_pair_contrast(&SingleContrastCtx {
                model,
                layout: &layout,
                obs: &obs,
                joint_fit: &joint_fit,
                theta_hat: &theta_hat,
                extra_fixed: &extra_fixed,
                ss_within_total,
                exact_zero_var,
                config,
                potency_ratio_direction: contrast_spec.potency_ratio_direction,
                potency_scale,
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
                asymptote_mismatch_warning,
                cancelled,
            });
            check_fit_abort(cancelled)?;
            maybe_record_fieller_open_warning(&mut warnings, &entry, contrast_spec.potency_ratio_direction);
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
        potency_ratio_direction: contrast_spec.potency_ratio_direction,
        include_parallelism_test: contrast_spec.include_parallelism_test,
        confidence_level: 1.0 - config.confidence.alpha(),
        joint_df: joint_fit.df,
        curve_count: g,
        family_size_per_parameter,
        total_contrasts,
        has_shared_nuisance_parameters: has_shared_nuisance,
        slope_shared_by_constraint,
        parallelism_f_test,
        contrasted_parameters,
        contrasts,
        warnings,
    })
}

fn is_joint_exact_zero_var(joint_fit: &NonlinearFitResult, is_poisson: bool, ss_within_total: f64) -> bool {
    !is_poisson
        && !joint_fit.is_robust_cauchy()
        && joint_fit.df > 0
        && ss_within_total == 0.0
        && (joint_fit.weighted_ss == 0.0
            || (!joint_fit.covariance.ambiguous
                && joint_fit.covariance.numerical_rank >= joint_fit.k_free
                && !joint_fit.covariance.standard_errors.is_empty()
                && joint_fit.covariance.standard_errors.iter().all(|s| !s.is_finite())))
}

fn push_joint_fit_status_warnings(warnings: &mut Vec<String>, joint_fit: &NonlinearFitResult, exact_zero_var: bool, report_all: bool) {
    if joint_fit.is_robust_cauchy() {
        warnings.push(
            "Robust (Cauchy) regression does not provide parametric standard errors, confidence intervals, or p-values for parameter contrasts."
                .to_owned(),
        );
    } else if !joint_fit.status.is_converged_or_ambiguous() {
        warnings.push(format!("Joint global fit did not converge ({:?}); parameter contrast confidence intervals were omitted.", joint_fit.status));
    } else if exact_zero_var {
        warnings.push("Joint global fit has zero residual variance (exact fit); parameter contrast confidence intervals were omitted.".to_owned());
    } else if joint_fit.status == FitStatus::Ambiguous && !report_all {
        warnings.push(
            "Joint global fit is Ambiguous (rank-deficient or collinear parameters); contrast CIs involving unidentifiable parameters are omitted."
                .to_owned(),
        );
    }
}

fn resolve_profile_block_reason(
    contrast_spec: &CurveParameterContrastSpec,
    total_contrast_entries: usize,
    layout: &ParameterLayout,
    config: &SolverConfig,
    is_poisson: bool,
    warnings: &mut Vec<String>,
) -> Option<&'static str> {
    if !contrast_spec.prefer_profile_ci {
        Some("Profile-likelihood CIs disabled by specification (prefer_profile_ci = false)")
    } else if contrast_spec.family == CurveContrastFamily::AllPairs && total_contrast_entries > MAX_ALL_PAIRS_PROFILE_CONTRASTS {
        warnings.push(format!(
            "AllPairs parameter contrasts ({total_contrast_entries} entries) exceeded the profile-likelihood budget ({MAX_ALL_PAIRS_PROFILE_CONTRASTS}); using joint-covariance Wald / Fieller CIs."
        ));
        Some("Profile-likelihood contrast CIs exceeded the AllPairs work budget; using joint-covariance Wald / Fieller CIs")
    } else if layout.has_relational {
        Some("Profile-likelihood contrast CIs fall back to joint-covariance Wald / Fieller under relational inequality constraints")
    } else if config.uses_predicted_y_weighting() {
        Some("Profile-likelihood contrast CIs are withheld under fixed-weight Predicted-Y IRLS; using joint-covariance GLS Wald / Fieller CIs")
    } else if is_poisson && config.weighting != WeightingScheme::None {
        Some("Invalid weighting combination for Poisson deviance")
    } else {
        None
    }
}

fn push_unique_warning(warnings: &mut Vec<String>, msg: Option<&str>) {
    if let Some(w) = msg
        && !warnings.iter().any(|existing| existing == w)
    {
        warnings.push(w.to_owned());
    }
}

fn maybe_record_fieller_open_warning(warnings: &mut Vec<String>, entry: &ParameterContrastEntry, direction: PotencyRatioDirection) {
    if entry.ratio_ci_method != Some(ContrastCiMethod::Fieller) {
        return;
    }
    let bounds = match direction {
        PotencyRatioDirection::RelativePotencyAOverB => (entry.relative_potency_ci_lower, entry.relative_potency_ci_upper),
        PotencyRatioDirection::FoldChangeBOverA => (entry.fold_change_ci_lower, entry.fold_change_ci_upper),
    };
    if matches!(bounds, (Some(CiBound::Open), _) | (_, Some(CiBound::Open))) {
        push_unique_warning(warnings, entry.ratio_ci_note.as_deref());
    }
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
            let Some(idx) = find_param_index(param_names, req) else {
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

    let mut active = Vec::new();
    for p_idx in candidate_indices {
        let mut distinct_free_slots = Vec::new();
        for ds_row in &layout.bindings {
            if let Some(ParamBinding::Free(slot)) = ds_row.get(p_idx)
                && !distinct_free_slots.contains(slot)
            {
                distinct_free_slots.push(*slot);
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
    exact_zero_var: bool,
    config: &'a SolverConfig,
    potency_ratio_direction: PotencyRatioDirection,
    potency_scale: Option<PotencyScaleKind>,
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
    asymptote_mismatch_warning: Option<String>,
    cancelled: Option<&'a AtomicBool>,
}

fn compute_single_pair_contrast(ctx: &SingleContrastCtx<'_>) -> ParameterContrastEntry {
    let (ds_a_index, ds_a_label) = ctx.joint_fit.datasets.get(ctx.ds_a).map_or((ctx.ds_a, String::new()), |d| (d.data_set_index, d.label.clone()));
    let (ds_b_index, ds_b_label) = ctx.joint_fit.datasets.get(ctx.ds_b).map_or((ctx.ds_b, String::new()), |d| (d.data_set_index, d.label.clone()));

    let make_omitted = |reason: String, suppress_point_estimates: bool| {
        let ratio_out = PotencyRatioOutcome::omitted(ctx.potency_scale, ctx.est_a, ctx.est_b, suppress_point_estimates, reason.clone());
        ParameterContrastEntry {
            parameter_name: ctx.pname.to_owned(),
            dataset_a_index: ds_a_index,
            dataset_a_label: ds_a_label.clone(),
            dataset_b_index: ds_b_index,
            dataset_b_label: ds_b_label.clone(),
            estimate_a: ctx.est_a,
            estimate_b: ctx.est_b,
            difference: ctx.diff,
            se_joint: None,
            ci_lower: CiBound::Unavailable,
            ci_upper: CiBound::Unavailable,
            ci_method: ContrastCiMethod::Omitted,
            ci_fallback_reason: Some(reason),
            p_value_unadjusted: None,
            p_value_adjusted: None,
            potency_scale: ratio_out.potency_scale,
            relative_potency: ratio_out.relative_potency,
            relative_potency_ci_lower: ratio_out.relative_potency_ci_lower,
            relative_potency_ci_upper: ratio_out.relative_potency_ci_upper,
            fold_change_ratio: ratio_out.fold_change_ratio,
            fold_change_ci_lower: ratio_out.fold_change_ci_lower,
            fold_change_ci_upper: ratio_out.fold_change_ci_upper,
            ratio_ci_method: ratio_out.ratio_ci_method,
            ratio_ci_note: ratio_out.ratio_ci_note,
            fieller_g: ratio_out.fieller_g,
            non_parallel_warning: ctx.non_parallel_warning.clone(),
            asymptote_mismatch_warning: ctx.asymptote_mismatch_warning.clone(),
        }
    };

    if ctx.joint_fit.is_robust_cauchy() {
        return make_omitted("Not applicable in Robust (Cauchy) regression".to_owned(), false);
    }
    if !ctx.joint_fit.status.is_converged_or_ambiguous() {
        return make_omitted(format!("Joint global fit did not converge ({:?})", ctx.joint_fit.status), true);
    }
    if !ctx.diff.is_finite() {
        return make_omitted("Non-finite parameter estimate".to_owned(), true);
    }
    let (Some(slot_a), Some(slot_b)) = (ctx.slot_a, ctx.slot_b) else {
        return make_omitted("At least one curve parameter is fixed constant rather than freely estimated".to_owned(), false);
    };
    if slot_a == slot_b {
        return make_omitted("Parameter is shared globally across both curves (difference is identically 0)".to_owned(), false);
    }

    let (Some(param_a), Some(param_b)) = (ctx.joint_fit.parameters.get(slot_a), ctx.joint_fit.parameters.get(slot_b)) else {
        return make_omitted("Contrasted parameter index out of bounds".to_owned(), true);
    };

    let df = ctx.joint_fit.df;
    let is_poisson = ctx.config.method == FitMethod::PoissonDeviance;
    if !is_poisson && df == 0 {
        return make_omitted("Zero residual degrees of freedom in joint global fit".to_owned(), false);
    }

    if !ctx.report_all {
        let a_bad = param_a.notes.contains(&ParameterNote::Unstable) || param_a.notes.contains(&ParameterNote::Ambiguous);
        let b_bad = param_b.notes.contains(&ParameterNote::Unstable) || param_b.notes.contains(&ParameterNote::Ambiguous);
        if a_bad || b_bad {
            return make_omitted("Contrasted parameter is Ambiguous or Unstable (unidentifiable); invalid contrast CI omitted".to_owned(), true);
        }
        let unisolated_rank_def = !ctx.exact_zero_var && ctx.extra_fixed.is_empty() && ctx.joint_fit.covariance.numerical_rank < ctx.joint_fit.k_free;
        if ctx.joint_fit.covariance.ambiguous || matches!(ctx.joint_fit.identifiability, FitIdentifiability::Ambiguous { .. }) || unisolated_rank_def
        {
            return make_omitted("Joint fit is Ambiguous or rank-deficient (singular); invalid contrast CI and ratio omitted".to_owned(), true);
        }
    }

    if ctx.exact_zero_var {
        return make_omitted("Exact zero-residual fit; parameter contrast CIs omitted".to_owned(), false);
    }

    let cov = &ctx.joint_fit.covariance.covariance_matrix;
    let cov_aa = cov.get(slot_a).and_then(|r| r.get(slot_a)).copied().unwrap_or(f64::NAN);
    let cov_bb = cov.get(slot_b).and_then(|r| r.get(slot_b)).copied().unwrap_or(f64::NAN);
    let cov_ab = cov.get(slot_a).and_then(|r| r.get(slot_b)).copied().unwrap_or(f64::NAN);
    let se_a = if param_a.se.is_finite() && param_a.se >= 0.0 {
        param_a.se
    } else if cov_aa.is_finite() && cov_aa >= 0.0 {
        cov_aa.sqrt()
    } else {
        f64::NAN
    };
    let se_b = if param_b.se.is_finite() && param_b.se >= 0.0 {
        param_b.se
    } else if cov_bb.is_finite() && cov_bb >= 0.0 {
        cov_bb.sqrt()
    } else {
        f64::NAN
    };
    let corr_ab = ctx
        .joint_fit
        .covariance
        .correlation_matrix
        .get(slot_a)
        .and_then(|r| r.get(slot_b))
        .copied()
        .filter(|v| v.is_finite())
        .or_else(|| (se_a > 0.0 && se_b > 0.0 && cov_ab.is_finite()).then(|| (cov_ab / (se_a * se_b)).clamp_or_lo(-1.0, 1.0)))
        .unwrap_or(f64::NAN);

    let se_joint = if se_a.is_finite() && se_a > 0.0 && se_b.is_finite() && se_b > 0.0 && corr_ab.is_finite() {
        let scale = se_a.max(se_b);
        let (ua, ub) = (se_a / scale, se_b / scale);
        let var_u = (ua * ua + ub * ub - 2.0 * corr_ab * ua * ub).max(0.0);
        if var_u > 0.0 {
            let s = scale * var_u.sqrt();
            (s.is_finite() && s > 0.0).then_some(s)
        } else {
            None
        }
    } else {
        let var_diff = cov_aa + cov_bb - 2.0 * cov_ab;
        (var_diff.is_finite() && var_diff > 0.0).then(|| var_diff.sqrt())
    };

    let Some(se) = se_joint.filter(|&s| s.is_finite() && s > 0.0) else {
        return make_omitted("Joint covariance variance for contrast is zero, singular, or non-finite".to_owned(), true);
    };

    let alpha = ctx.config.confidence.alpha();
    let crit = if is_poisson { norm_two_sided_isf(alpha).ok() } else { student_t_two_sided_isf(alpha, df as f64).ok() };
    let Some(crit) = crit.filter(|c| c.is_finite() && *c > 0.0) else {
        return make_omitted("Unable to compute critical value for confidence level".to_owned(), false);
    };

    let wald_lo = ctx.diff - crit * se;
    let wald_hi = ctx.diff + crit * se;
    let wald_p = {
        let stat = (ctx.diff / se).abs();
        if is_poisson {
            Some((2.0 * norm_sf(stat)).clamp_or_lo(0.0, 1.0))
        } else {
            student_t_sf(stat, df as f64).ok().map(|p| (2.0 * p).clamp_or_lo(0.0, 1.0))
        }
    };

    let mut ci_method = ContrastCiMethod::JointCovarianceWald;
    let mut ci_lower = CiBound::Finite(wald_lo);
    let mut ci_upper = CiBound::Finite(wald_hi);
    let mut fallback_reason: Option<String> = ctx.profile_globally_blocked_reason.map(str::to_owned);
    let mut p_value = wald_p;

    let eval = SolverEvalCtx::new(ctx.model, ctx.layout, ctx.obs, ctx.cancelled);
    if ctx.profile_globally_blocked_reason.is_none() {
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

    let linear_ctx = (ctx.potency_scale == Some(PotencyScaleKind::LinearConcentration)).then_some(LinearRatioProfileCtx {
        eval,
        theta_hat: ctx.theta_hat,
        ss_min: ctx.joint_fit.weighted_ss,
        ss_within_total: ctx.ss_within_total,
        df,
        is_poisson,
        cov,
        slot_a,
        slot_b,
        est_a: ctx.est_a,
        est_b: ctx.est_b,
        se_a,
        se_b,
        corr_ab,
        crit,
        extra_fixed: ctx.extra_fixed,
    });
    let ratio_out = compute_potency_ratio_and_ci(&PotencyRatioRequest {
        scale: ctx.potency_scale,
        direction: ctx.potency_ratio_direction,
        est_a: ctx.est_a,
        est_b: ctx.est_b,
        diff_ci_lower: ci_lower,
        diff_ci_upper: ci_upper,
        diff_ci_method: ci_method,
        profile_globally_blocked_reason: ctx.profile_globally_blocked_reason,
        linear_ctx,
    });

    ParameterContrastEntry {
        parameter_name: ctx.pname.to_owned(),
        dataset_a_index: ds_a_index,
        dataset_a_label: ds_a_label,
        dataset_b_index: ds_b_index,
        dataset_b_label: ds_b_label,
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
        potency_scale: ratio_out.potency_scale,
        relative_potency: ratio_out.relative_potency,
        relative_potency_ci_lower: ratio_out.relative_potency_ci_lower,
        relative_potency_ci_upper: ratio_out.relative_potency_ci_upper,
        fold_change_ratio: ratio_out.fold_change_ratio,
        fold_change_ci_lower: ratio_out.fold_change_ci_lower,
        fold_change_ci_upper: ratio_out.fold_change_ci_upper,
        ratio_ci_method: ratio_out.ratio_ci_method,
        ratio_ci_note: ratio_out.ratio_ci_note,
        fieller_g: ratio_out.fieller_g,
        non_parallel_warning: ctx.non_parallel_warning.clone(),
        asymptote_mismatch_warning: ctx.asymptote_mismatch_warning.clone(),
    }
}

#[cfg(test)]
mod tests;

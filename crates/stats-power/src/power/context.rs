use curvebook_math::SafeClamp;

use super::{
    CorrelationPowerMethod, MAX_ALLOCATION_RATIO, MAX_ANOVA_GROUPS, MAX_CONTINUOUS_N, MAX_SAFE_INT_F64, MIN_ALLOCATION_RATIO, MIN_WELCH_CONTINUOUS_N,
    OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, SurvivalPowerMethod, TailMode, TwoProportionsMethod,
    cohens_d_from_means, cohens_f_from_means, cohens_f2_from_r_squared, cohens_f2_from_slope, cohens_h,
};
use curvebook_stats_core::error::StatsError;

// ============================================================================
// Internal Resolved Representation & Validation
// ============================================================================

#[derive(Debug, Clone)]
pub(super) enum ResolvedEffect {
    UnpairedT {
        d: f64,
        raw_scale_sd: Option<f64>,
        /// `(mean_diff, sd1, sd2)` when heteroscedastic `sd_group2` is supplied (Welch–Satterthwaite *t*-test).
        welch_sds: Option<(f64, f64, f64)>,
    },
    SingleT {
        d: f64,
        raw_scale_sd: Option<f64>,
    },
    Anova {
        k: usize,
        f: f64,
        within_sd: Option<f64>,
    },
    TwoProportions {
        p1: Option<f64>,
        p2: Option<f64>,
        h: f64,
    },
    Correlation {
        r: f64,
    },
    ChiSquare {
        df: f64,
        w: f64,
    },
    LinearRegression {
        f2: f64,
        sign: f64,
        slope_scale: Option<f64>,
    },
    LogRankSurvival {
        hr: f64,
        p_e1: Option<f64>,
        p_e2: Option<f64>,
        hint_hr_gt1: bool,
    },
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedContext {
    pub(super) family: PowerTestFamily,
    pub(super) solve_target: PowerSolveTarget,
    pub(super) tail_mode: TailMode,
    pub(super) alpha: f64,
    pub(super) target_power: Option<f64>,
    pub(super) allocation_ratio: f64,
    pub(super) fixed_n2: Option<f64>,
    pub(super) two_proportions_mode: TwoProportionsMethod,
    pub(super) continuity_correction: bool,
    pub(super) correlation_method: CorrelationPowerMethod,
    pub(super) survival_method: SurvivalPowerMethod,
    pub(super) target_events: Option<f64>,
    pub(super) effect: ResolvedEffect,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PowerEval {
    pub(super) power: f64,
    pub(super) actual_df: Option<f64>,
    pub(super) numerator_df: Option<f64>,
    pub(super) noncentrality_param: f64,
    pub(super) critical_value: f64,
}

pub(super) fn validate_prob_open(name: &'static str, v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || v <= 0.0 || v >= 1.0 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v)
}

pub(super) fn validate_positive_finite(name: &'static str, v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || v <= 0.0 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v)
}

fn validate_tail_mode(family: PowerTestFamily, tail_mode: TailMode) -> Result<(), StatsError> {
    if !family.supports_one_sided() && matches!(tail_mode, TailMode::OneSided(_)) {
        return Err(StatsError::InvalidParameter { name: "tail_mode", value: 1.0 });
    }
    Ok(())
}

pub(super) fn f64_to_checked_usize(name: &'static str, v: f64) -> Result<usize, StatsError> {
    let max_safe = (usize::MAX as f64).min(MAX_SAFE_INT_F64);
    if !v.is_finite() || v < 0.0 || v > max_safe {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v as usize)
}

pub(super) fn validate_allocation_ratio(v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || !(MIN_ALLOCATION_RATIO..=MAX_ALLOCATION_RATIO).contains(&v) {
        return Err(StatsError::InvalidParameter { name: "allocation_ratio", value: v });
    }
    Ok(v)
}

pub(super) fn welch_satterthwaite_df(n1: f64, n2: f64, sd1: f64, sd2: f64) -> Result<f64, StatsError> {
    if !n1.is_finite() || !n2.is_finite() || n1 <= 1.0 || n2 <= 1.0 {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
    }
    if !sd1.is_finite() || sd1 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd", value: sd1 });
    }
    if !sd2.is_finite() || sd2 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd_group2", value: sd2 });
    }
    let s1 = sd1 / n1.sqrt();
    let s2 = sd2 / n2.sqrt();
    let scale = s1.max(s2);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: f64::NAN });
    }
    let u1 = s1 / scale;
    let u2 = s2 / scale;
    let u_sum = u1 * u1 + u2 * u2;
    let w1 = (u1 * u1) / u_sum;
    let w2 = (u2 * u2) / u_sum;
    let denom = (w1 * w1) / (n1 - 1.0) + (w2 * w2) / (n2 - 1.0);
    if !denom.is_finite() || denom <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: f64::NAN });
    }
    Ok(1.0 / denom)
}

/// Scale-invariant effective standard deviation `sqrt((k * sd1^2 + sd2^2) / (k + 1))`
/// normalized by `max(sd1, sd2)` to avoid overflow/underflow at extreme scales.
pub(super) fn scaled_welch_effective_sd(k: f64, sd1: f64, sd2: f64) -> f64 {
    let scale = sd1.max(sd2);
    let r1 = sd1 / scale;
    let r2 = sd2 / scale;
    scale * ((k * r1 * r1 + r2 * r2) / (k + 1.0)).sqrt()
}

/// Resolve the unpaired-*t* effect to Cohen's `d` (or carry `(mean_diff, sd1, sd2)` for Welch's *t*-test
/// when `sd_group2` is supplied).
fn resolve_unpaired_t_effect(req: &PowerAnalysisRequest, k: f64) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::UnpairedT { d: 0.0, raw_scale_sd: None, welch_sds: None }),
        PowerEffectSpec::Standardized(d) => {
            if !d.is_finite() {
                return Err(StatsError::InvalidParameter { name: "cohens_d", value: *d });
            }
            Ok(ResolvedEffect::UnpairedT { d: *d, raw_scale_sd: None, welch_sds: None })
        }
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation: None } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let sd1 = validate_positive_finite("sd", *sd)?;
            if let Some(sd2_raw) = sd_group2 {
                let sd2 = validate_positive_finite("sd_group2", *sd2_raw)?;
                let eff_sd = scaled_welch_effective_sd(k, sd1, sd2);
                Ok(ResolvedEffect::UnpairedT { d: mean_diff / eff_sd, raw_scale_sd: Some(eff_sd), welch_sds: Some((*mean_diff, sd1, sd2)) })
            } else {
                Ok(ResolvedEffect::UnpairedT { d: mean_diff / sd1, raw_scale_sd: Some(sd1), welch_sds: None })
            }
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            if means.len() != 2 {
                return Err(StatsError::DimensionMismatch { expected: 2, actual: means.len() });
            }
            let sd = validate_positive_finite("within_sd", *within_sd)?;
            let d = cohens_d_from_means(means[0], means[1], sd)?;
            Ok(ResolvedEffect::UnpairedT { d, raw_scale_sd: Some(sd), welch_sds: None })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "TwoSampleUnpairedT effect specification" }),
    }
}

fn resolve_paired_t_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::SingleT { d: 0.0, raw_scale_sd: None }),
        PowerEffectSpec::Standardized(dz) => {
            if !dz.is_finite() {
                return Err(StatsError::InvalidParameter { name: "cohens_dz", value: *dz });
            }
            Ok(ResolvedEffect::SingleT { d: *dz, raw_scale_sd: None })
        }
        PowerEffectSpec::PairedDiff { mean_diff, sd_diff } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let sdd = validate_positive_finite("sd_diff", *sd_diff)?;
            Ok(ResolvedEffect::SingleT { d: mean_diff / sdd, raw_scale_sd: Some(sdd) })
        }
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let sd1 = validate_positive_finite("sd", *sd)?;
            let r = within_pair_correlation.unwrap_or(0.0);
            if !r.is_finite() || !(-1.0..=1.0).contains(&r) {
                return Err(StatsError::InvalidParameter { name: "within_pair_correlation", value: r });
            }
            let sdd = if let Some(sd2_raw) = sd_group2 {
                let sd2 = validate_positive_finite("sd_group2", *sd2_raw)?;
                let scale = sd1.max(sd2);
                let r1 = sd1 / scale;
                let r2 = sd2 / scale;
                let diff = r1 - r2;
                let var_scaled = diff * diff + 2.0 * (1.0 - r) * r1 * r2;
                if var_scaled <= 0.0 { 0.0 } else { scale * var_scaled.sqrt() }
            } else {
                sd1 * (2.0 * (1.0 - r)).max(0.0).sqrt()
            };
            if !sdd.is_finite() || sdd <= 0.0 {
                return Err(StatsError::ZeroVariance { context: "paired difference SD" });
            }
            Ok(ResolvedEffect::SingleT { d: mean_diff / sdd, raw_scale_sd: Some(sdd) })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "TwoSamplePairedT effect specification" }),
    }
}

fn resolve_one_sample_t_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::SingleT { d: 0.0, raw_scale_sd: None }),
        PowerEffectSpec::Standardized(d) => {
            if !d.is_finite() {
                return Err(StatsError::InvalidParameter { name: "cohens_d", value: *d });
            }
            Ok(ResolvedEffect::SingleT { d: *d, raw_scale_sd: None })
        }
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: None, within_pair_correlation: None } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let s = validate_positive_finite("sd", *sd)?;
            Ok(ResolvedEffect::SingleT { d: mean_diff / s, raw_scale_sd: Some(s) })
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            let s = validate_positive_finite("within_sd", *within_sd)?;
            let diff = match means.as_slice() {
                [mu] => *mu,
                [mu, mu0] => *mu - *mu0,
                other => return Err(StatsError::DimensionMismatch { expected: 2, actual: other.len() }),
            };
            if !diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean", value: diff });
            }
            Ok(ResolvedEffect::SingleT { d: diff / s, raw_scale_sd: Some(s) })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "OneSampleT effect specification" }),
    }
}

fn resolve_anova_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => {
            let k = req.num_groups.unwrap_or(0);
            if !(2..=MAX_ANOVA_GROUPS).contains(&k) {
                return Err(StatsError::InvalidParameter { name: "num_groups", value: k as f64 });
            }
            Ok(ResolvedEffect::Anova { k, f: 0.0, within_sd: None })
        }
        PowerEffectSpec::Standardized(f) => {
            let k = req.num_groups.unwrap_or(0);
            if !(2..=MAX_ANOVA_GROUPS).contains(&k) {
                return Err(StatsError::InvalidParameter { name: "num_groups", value: k as f64 });
            }
            if !f.is_finite() || *f < 0.0 {
                return Err(StatsError::InvalidParameter { name: "cohens_f", value: *f });
            }
            Ok(ResolvedEffect::Anova { k, f: *f, within_sd: None })
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            if means.len() < 2 {
                return Err(StatsError::InsufficientSampleSize { context: "one-way ANOVA groups", required: 2, actual: means.len() });
            }
            if means.len() > MAX_ANOVA_GROUPS {
                return Err(StatsError::InvalidParameter { name: "num_groups", value: means.len() as f64 });
            }
            if let Some(k) = req.num_groups
                && k != means.len()
            {
                return Err(StatsError::DimensionMismatch { expected: k, actual: means.len() });
            }
            let sd = validate_positive_finite("within_sd", *within_sd)?;
            let f = cohens_f_from_means(means, sd)?;
            Ok(ResolvedEffect::Anova { k: means.len(), f, within_sd: Some(sd) })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "OneWayAnova effect specification" }),
    }
}

fn resolve_two_proportions_effect(req: &PowerAnalysisRequest, k: f64) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => {
            if req.two_proportions_mode != TwoProportionsMethod::CohensH {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "TwoProportions DetectableEffect requires BaselineProportion { p1 } or CohensH mode",
                });
            }
            Ok(ResolvedEffect::TwoProportions { p1: None, p2: None, h: 0.0 })
        }
        PowerEffectSpec::Standardized(h) => {
            // Cohen's h = 2 asin(sqrt(p1)) - 2 asin(sqrt(p2)) is strictly bounded by |h| <= pi (Cohen 1988, ch. 6).
            if !h.is_finite() || h.abs() > std::f64::consts::PI {
                return Err(StatsError::InvalidParameter { name: "cohens_h", value: *h });
            }
            Ok(ResolvedEffect::TwoProportions { p1: None, p2: None, h: *h })
        }
        PowerEffectSpec::BaselineProportion { p1 } => {
            if !allow_unspecified {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "BaselineProportion is valid only for DetectableEffect" });
            }
            if !p1.is_finite() || *p1 <= 0.0 || *p1 >= 1.0 {
                return Err(StatsError::InvalidParameter { name: "p1", value: *p1 });
            }
            Ok(ResolvedEffect::TwoProportions { p1: Some(*p1), p2: None, h: 0.0 })
        }
        PowerEffectSpec::TwoProportions { p1, p2 } => {
            let h = cohens_h(*p1, *p2)?;
            if req.two_proportions_mode != TwoProportionsMethod::CohensH && !allow_unspecified {
                let p_bar = (*p1 + k * *p2) / (1.0 + k);
                let s0 = p_bar * (1.0 - p_bar);
                let s1 = *p1 * (1.0 - *p1) + (*p2 * (1.0 - *p2)) / k;
                if (req.two_proportions_mode == TwoProportionsMethod::PooledNullUnpooledAlt && s0 <= 0.0) || s1 <= 0.0 {
                    return Err(StatsError::ZeroVariance { context: "two-proportions normal approximation" });
                }
            }
            Ok(ResolvedEffect::TwoProportions { p1: Some(*p1), p2: Some(*p2), h })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "TwoProportions effect specification" }),
    }
}

fn resolve_correlation_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::Correlation { r: 0.0 }),
        PowerEffectSpec::Standardized(r) => {
            if !r.is_finite() || r.abs() >= 1.0 {
                return Err(StatsError::InvalidParameter { name: "correlation_r", value: *r });
            }
            Ok(ResolvedEffect::Correlation { r: *r })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "Correlation effect specification (Standardized(r))" }),
    }
}

fn resolve_chi_square_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let df = validate_positive_finite("chi_square_df", req.chi_square_df)?;
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::ChiSquare { df, w: 0.0 }),
        PowerEffectSpec::Standardized(w) => {
            if !w.is_finite() || *w < 0.0 {
                return Err(StatsError::InvalidParameter { name: "cohens_w", value: *w });
            }
            Ok(ResolvedEffect::ChiSquare { df, w: *w })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "ChiSquare effect specification (Standardized(w))" }),
    }
}

fn resolve_regression_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => {
            let sign = if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -1.0 } else { 1.0 };
            Ok(ResolvedEffect::LinearRegression { f2: 0.0, sign, slope_scale: None })
        }
        PowerEffectSpec::Standardized(f2) => {
            if !f2.is_finite() || *f2 < 0.0 {
                return Err(StatsError::InvalidParameter { name: "cohens_f2", value: *f2 });
            }
            if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) && !allow_unspecified {
                return Err(StatsError::InvalidParameter { name: "tail_mode", value: -1.0 });
            }
            let sign = if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -1.0 } else { 1.0 };
            Ok(ResolvedEffect::LinearRegression { f2: *f2, sign, slope_scale: None })
        }
        PowerEffectSpec::RSquared(r2) => {
            let f2 = cohens_f2_from_r_squared(*r2)?;
            if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) && !allow_unspecified {
                return Err(StatsError::InvalidParameter { name: "tail_mode", value: -1.0 });
            }
            let sign = if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -1.0 } else { 1.0 };
            Ok(ResolvedEffect::LinearRegression { f2, sign, slope_scale: None })
        }
        PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps } => {
            let f2 = cohens_f2_from_slope(*beta1, *sigma_x, *sigma_eps)?;
            let sign = if *beta1 < 0.0 { -1.0 } else { 1.0 };
            let slope_scale = Some(*sigma_eps / *sigma_x);
            Ok(ResolvedEffect::LinearRegression { f2, sign, slope_scale })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "SimpleLinearRegression effect specification" }),
    }
}

fn validate_event_prob(name: &'static str, v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || v <= 0.0 || v > 1.0 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v)
}

/// Resolve arm cumulative event probabilities `(p_E1, p_E2)` under proportional hazards
/// (`S_2 = S_1^HR` when only arm 1 is supplied, `S_1 = S_2^(1/HR)` when only arm 2 is supplied,
/// and `(1.0, 1.0)` in direct-event mode when neither is supplied).
pub(super) fn survival_arm_event_probs(hr: f64, p_e1: Option<f64>, p_e2: Option<f64>) -> (f64, f64) {
    match (p_e1, p_e2) {
        (Some(e1), Some(e2)) => (e1, e2),
        (Some(e1), None) => {
            let e2 = if e1 >= 1.0 { 1.0 } else { -((hr * (-e1).ln_1p()).exp_m1()) };
            (e1, e2.clamp_or_lo(f64::MIN_POSITIVE, 1.0))
        }
        (None, Some(e2)) => {
            let e1 = if e2 >= 1.0 { 1.0 } else { -(((-e2).ln_1p() / hr).exp_m1()) };
            (e1.clamp_or_lo(f64::MIN_POSITIVE, 1.0), e2)
        }
        (None, None) => (1.0, 1.0),
    }
}

pub(super) fn survival_pooled_event_prob(hr: f64, p_e1: Option<f64>, p_e2: Option<f64>, k: f64) -> f64 {
    let (e1, e2) = survival_arm_event_probs(hr, p_e1, p_e2);
    (e1 + k * e2) / (1.0 + k)
}

fn resolve_survival_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    let (hr_opt, eff_e1, eff_e2) = match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => (None, None, None),
        PowerEffectSpec::Standardized(hr) => (Some(*hr), None, None),
        PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
            (Some(*hazard_ratio), *event_prob_group1, *event_prob_group2)
        }
        _ => {
            return Err(StatsError::IncompatibleAnalysisSpec { expected: "LogRankSurvival effect specification (HazardRatio or Standardized(HR))" });
        }
    };
    let hr = match hr_opt {
        Some(h) => validate_positive_finite("hazard_ratio", h)?,
        None => 1.0,
    };
    let p_e1 = eff_e1.or(req.event_prob_group1).map(|v| validate_event_prob("event_prob_group1", v)).transpose()?;
    let p_e2 = eff_e2.or(req.event_prob_group2).map(|v| validate_event_prob("event_prob_group2", v)).transpose()?;
    let hint_hr_gt1 = match req.tail_mode {
        TailMode::OneSided(OneSidedDirection::Greater) => true,
        TailMode::OneSided(OneSidedDirection::Less) => false,
        TailMode::TwoSided => hr_opt.is_some_and(|h| h > 1.0),
    };
    Ok(ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, hint_hr_gt1 })
}

pub(super) fn is_welch_request(req: &PowerAnalysisRequest) -> bool {
    req.family == PowerTestFamily::TwoSampleUnpairedT && matches!(&req.effect, PowerEffectSpec::MeanDiffAndSd { sd_group2: Some(_), .. })
}

pub(super) fn build_context(req: &PowerAnalysisRequest) -> Result<ResolvedContext, StatsError> {
    let alpha = validate_prob_open("alpha", req.alpha)?;
    validate_tail_mode(req.family, req.tail_mode)?;
    let mut allocation_ratio = validate_allocation_ratio(req.allocation_ratio)?;
    let mut fixed_n2 = None;
    let is_two_arm = matches!(req.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival);
    if req.sample_size_group2.is_some() && !is_two_arm {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "sample_size_group2 is only valid for two-sample designs" });
    }
    if is_two_arm {
        let is_welch = is_welch_request(req);
        let min_n1 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        let min_n2 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        match (req.sample_size, req.sample_size_group2) {
            (Some(n1_raw), Some(n2_raw)) => {
                if !n1_raw.is_finite() || n1_raw < min_n1 || n1_raw > MAX_CONTINUOUS_N {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1_raw });
                }
                if !n2_raw.is_finite() || n2_raw < min_n2 || n2_raw > MAX_CONTINUOUS_N {
                    return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2_raw });
                }
                allocation_ratio = validate_allocation_ratio(n2_raw / n1_raw)?;
            }
            (None, Some(n2_raw)) => {
                if !n2_raw.is_finite() || n2_raw < min_n2 || n2_raw > MAX_CONTINUOUS_N {
                    return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2_raw });
                }
                fixed_n2 = Some(n2_raw);
            }
            _ => {}
        }
    }

    let target_events = match req.target_events {
        Some(ev) => {
            if req.family != PowerTestFamily::LogRankSurvival {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "target_events is only valid for LogRankSurvival" });
            }
            if req.solve_target == PowerSolveTarget::SampleSize {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "target_events cannot be specified when solving for SampleSize" });
            }
            if req.sample_size.is_some() || req.sample_size_group2.is_some() {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "specify either target_events or sample_size/sample_size_group2 for LogRankSurvival, not both",
                });
            }
            if !ev.is_finite() || ev <= 0.0 || ev > MAX_CONTINUOUS_N {
                return Err(StatsError::InvalidParameter { name: "target_events", value: ev });
            }
            Some(ev)
        }
        None => None,
    };

    let target_power = match req.solve_target {
        PowerSolveTarget::SampleSize | PowerSolveTarget::DetectableEffect => {
            let tp = req.target_power.ok_or(StatsError::InvalidParameter { name: "target_power", value: f64::NAN })?;
            Some(validate_prob_open("target_power", tp)?)
        }
        PowerSolveTarget::Power => req.target_power.map(|tp| validate_prob_open("target_power", tp)).transpose()?,
    };

    let effect = match req.family {
        PowerTestFamily::TwoSampleUnpairedT => resolve_unpaired_t_effect(req, allocation_ratio)?,
        PowerTestFamily::TwoSamplePairedT => resolve_paired_t_effect(req)?,
        PowerTestFamily::OneSampleT => resolve_one_sample_t_effect(req)?,
        PowerTestFamily::OneWayAnova => resolve_anova_effect(req)?,
        PowerTestFamily::TwoProportions => resolve_two_proportions_effect(req, allocation_ratio)?,
        PowerTestFamily::Correlation => resolve_correlation_effect(req)?,
        PowerTestFamily::ChiSquare => resolve_chi_square_effect(req)?,
        PowerTestFamily::SimpleLinearRegression => resolve_regression_effect(req)?,
        PowerTestFamily::LogRankSurvival => resolve_survival_effect(req)?,
    };

    Ok(ResolvedContext {
        family: req.family,
        solve_target: req.solve_target,
        tail_mode: req.tail_mode,
        alpha,
        target_power,
        allocation_ratio,
        fixed_n2,
        two_proportions_mode: req.two_proportions_mode,
        continuity_correction: req.continuity_correction,
        correlation_method: req.correlation_method,
        survival_method: req.survival_method,
        target_events,
        effect,
    })
}

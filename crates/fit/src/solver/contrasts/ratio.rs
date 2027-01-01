//! Potency parameter scale classification, reparameterized profile-likelihood ratio CIs
//! (`theta_B = rho * theta_A`), and Fieller (1954) exact ratio confidence intervals.
//!
//! References:
//! - Fieller, E. C. (1954). Some problems in interval estimation. *Journal of the Royal
//!   Statistical Society, Series B* 16(2), 175–185.
//! - Finney, D. J. (1978). *Statistical Method in Biological Assay*, 3rd ed. Charles Griffin.
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Venzon, D. J. & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Applied Statistics* 37(1), 87–94. doi:10.2307/2347496
//! - Ritz, C., Baty, F., Streibig, J. C. & Gerhard, D. (2015). Dose-response analysis using R.
//!   *PLoS ONE* 10(12), e0146021. doi:10.1371/journal.pone.0146021
//! - United States Pharmacopeia (USP) `<1034>` *Analysis of Biological Assays*.

use curvebook_doc::{CiBound, PotencyRatioDirection};
use curvebook_math::SafeClamp;
use curvebook_math::linalg::DenseMatrix;

use super::profile::{ContrastProfileRay, build_coupled_subproblem, profile_ss_crit, trace_profile_endpoint};
use super::{ContrastCiMethod, PotencyScaleKind};
use crate::diagnostics::ProfileStep;
use crate::solver::layout::{SolverEvalCtx, is_cancelled, project_theta};
use crate::solver::lm::{compute_jacobian_subset_ordered, eval_residuals, mat_get, mat_set};
use crate::solver::profile::{ReducedLmSpec, ReducedLmState, run_reduced_poisson_irls, run_reduced_trust_region_lm};

/// Tolerance around Fieller `g = 1` so exact algebraic `g == 1` inputs distorted by a few ULPs
/// are conservatively classified as unbounded (`CiBound::Open`).
const FIELLER_G_ONE_TOL: f64 = 1e-12;

/// Explicit diagnostic message when Fieller's `g >= 1` renders the ratio CI unbounded.
pub(super) const FIELLER_UNBOUNDED_REASON: &str = "Fieller interval is unbounded (g >= 1; reference potency estimate is not bounded away from zero)";

/// Classify a canonical model parameter name into its potency scale kind, or `None` if it is
/// not a pharmacological potency/affinity parameter.
#[must_use]
pub(super) fn classify_potency_parameter(param_name: &str) -> Option<PotencyScaleKind> {
    let lower = param_name.trim().to_ascii_lowercase();
    if lower.starts_with("logec50")
        || lower.starts_with("logic50")
        || lower.starts_with("logecf")
        || lower.starts_with("logabsic50")
        || lower.starts_with("logkd")
        || lower.starts_with("logki")
        || lower.starts_with("logka")
        || lower.starts_with("logtau")
    {
        return Some(PotencyScaleKind::Log10Concentration);
    }
    if lower.starts_with("pec50") || lower.starts_with("pic50") || lower == "pkd" || lower == "pki" || lower == "pa2" {
        return Some(PotencyScaleKind::NegLog10Concentration);
    }
    if lower.starts_with("ec50")
        || lower.starts_with("ic50")
        || lower.starts_with("ecf")
        || lower.starts_with("absic50")
        || lower == "kd"
        || lower == "ki"
    {
        return Some(PotencyScaleKind::LinearConcentration);
    }
    None
}

/// Return `true` when `param_name` is a base-10 log-scale potency/affinity parameter
/// (`LogEC50`, `LogIC50`, etc.).
#[must_use]
pub(super) fn is_log10_potency_parameter(param_name: &str) -> bool {
    matches!(classify_potency_parameter(param_name), Some(PotencyScaleKind::Log10Concentration))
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

fn map_ci_bound_neg_pow10(bound: CiBound) -> CiBound {
    match bound {
        CiBound::Finite(v) => {
            let p = 10.0_f64.powf(-v);
            if p.is_finite() && p > 0.0 { CiBound::Finite(p) } else { CiBound::Open }
        }
        CiBound::Open => CiBound::Open,
        CiBound::Unavailable => CiBound::Unavailable,
    }
}

fn map_ci_bound_exp(bound: CiBound) -> CiBound {
    match bound {
        CiBound::Finite(v) => {
            let p = v.exp();
            if p.is_finite() && p > 0.0 { CiBound::Finite(p) } else { CiBound::Open }
        }
        CiBound::Open => CiBound::Open,
        CiBound::Unavailable => CiBound::Unavailable,
    }
}

fn map_ci_bound_neg_exp(bound: CiBound) -> CiBound {
    match bound {
        CiBound::Finite(v) => {
            let p = (-v).exp();
            if p.is_finite() && p > 0.0 { CiBound::Finite(p) } else { CiBound::Open }
        }
        CiBound::Open => CiBound::Open,
        CiBound::Unavailable => CiBound::Unavailable,
    }
}

/// Complete potency ratio estimates and confidence intervals computed for one parameter contrast.
#[derive(Debug, Clone)]
pub(super) struct PotencyRatioOutcome {
    pub(super) potency_scale: Option<PotencyScaleKind>,
    pub(super) relative_potency: Option<f64>,
    pub(super) relative_potency_ci_lower: Option<CiBound>,
    pub(super) relative_potency_ci_upper: Option<CiBound>,
    pub(super) fold_change_ratio: Option<f64>,
    pub(super) fold_change_ci_lower: Option<CiBound>,
    pub(super) fold_change_ci_upper: Option<CiBound>,
    pub(super) ratio_ci_method: Option<ContrastCiMethod>,
    pub(super) ratio_ci_note: Option<String>,
    pub(super) fieller_g: Option<f64>,
}

impl PotencyRatioOutcome {
    pub(super) const fn none() -> Self {
        Self {
            potency_scale: None,
            relative_potency: None,
            relative_potency_ci_lower: None,
            relative_potency_ci_upper: None,
            fold_change_ratio: None,
            fold_change_ci_lower: None,
            fold_change_ci_upper: None,
            ratio_ci_method: None,
            ratio_ci_note: None,
            fieller_g: None,
        }
    }

    /// Build a point-estimate-only outcome with omitted/unavailable CIs (e.g. Robust Cauchy,
    /// exact zero-residual fit, or `df == 0`). When `suppress_point_estimates` is `true`
    /// (singular/rank-deficient/unconverged fit), point ratios are also suppressed (`None`).
    pub(super) fn omitted(scale: Option<PotencyScaleKind>, est_a: f64, est_b: f64, suppress_point_estimates: bool, reason: String) -> Self {
        let Some(scale) = scale else {
            return Self::none();
        };
        if suppress_point_estimates {
            return Self {
                potency_scale: Some(scale),
                relative_potency: None,
                relative_potency_ci_lower: Some(CiBound::Unavailable),
                relative_potency_ci_upper: Some(CiBound::Unavailable),
                fold_change_ratio: None,
                fold_change_ci_lower: Some(CiBound::Unavailable),
                fold_change_ci_upper: Some(CiBound::Unavailable),
                ratio_ci_method: Some(ContrastCiMethod::Omitted),
                ratio_ci_note: Some(reason),
                fieller_g: None,
            };
        }
        let (rp, fc, domain_note) = point_ratios_for_scale(scale, est_a, est_b);
        let note = domain_note.unwrap_or(reason);
        let has_point = rp.is_some() || fc.is_some();
        Self {
            potency_scale: Some(scale),
            relative_potency: rp,
            relative_potency_ci_lower: has_point.then_some(CiBound::Unavailable),
            relative_potency_ci_upper: has_point.then_some(CiBound::Unavailable),
            fold_change_ratio: fc,
            fold_change_ci_lower: has_point.then_some(CiBound::Unavailable),
            fold_change_ci_upper: has_point.then_some(CiBound::Unavailable),
            ratio_ci_method: Some(ContrastCiMethod::Omitted),
            ratio_ci_note: Some(note),
            fieller_g: None,
        }
    }
}

/// Compute point estimates `(relative_potency = EC50_A / EC50_B, fold_change = EC50_B / EC50_A)`
/// plus optional diagnostic note when linear concentration estimates are non-positive.
fn point_ratios_for_scale(scale: PotencyScaleKind, est_a: f64, est_b: f64) -> (Option<f64>, Option<f64>, Option<String>) {
    if !est_a.is_finite() || !est_b.is_finite() {
        return (None, None, Some("Potency ratio is undefined because at least one estimate is non-finite".to_owned()));
    }
    match scale {
        PotencyScaleKind::Log10Concentration => {
            let diff = est_b - est_a;
            let fc = 10.0_f64.powf(diff);
            let rp = 10.0_f64.powf(-diff);
            ((rp.is_finite() && rp > 0.0).then_some(rp), (fc.is_finite() && fc > 0.0).then_some(fc), None)
        }
        PotencyScaleKind::NegLog10Concentration => {
            // pEC50 = -log10(EC50): higher pEC50 means lower EC50 (higher potency).
            // Curve B with pEC50 = 8 vs A with pEC50 = 7 => diff = +1 => RP_{B vs A} = 10^(+1) = 10.
            let diff = est_b - est_a;
            let rp = 10.0_f64.powf(diff);
            let fc = 10.0_f64.powf(-diff);
            ((rp.is_finite() && rp > 0.0).then_some(rp), (fc.is_finite() && fc > 0.0).then_some(fc), None)
        }
        PotencyScaleKind::LinearConcentration => {
            if est_a <= 0.0 || est_b <= 0.0 {
                return (
                    None,
                    None,
                    Some("Potency ratio is undefined because at least one linear concentration estimate is non-positive (<= 0)".to_owned()),
                );
            }
            let fc = est_b / est_a;
            let rp = est_a / est_b;
            ((rp.is_finite() && rp > 0.0).then_some(rp), (fc.is_finite() && fc > 0.0).then_some(fc), None)
        }
    }
}

/// Dimensionless Fieller (1954) exact confidence interval for a positive ratio `R = num / den`
/// with joint standard errors `(se_num, se_den)`, correlation `corr`, and critical value `crit`
/// (`t_{alpha/2, df}` for least-squares or `z_{alpha/2}` for Poisson).
///
/// Reformulates `(num - R * den)^2 <= crit^2 * (se_num^2 - 2 R corr se_num se_den + R^2 se_den^2)`
/// in dimensionless relative coordinates `k = R / (num / den)`, `cv_num = se_num / num`,
/// `cv_den = se_den / den`, `g = (crit * cv_den)^2` so nanomolar concentrations (`1e-9`) and
/// megamolar scales behave identically without underflow or overflow (Pitfall #22).
#[derive(Debug, Clone)]
pub(super) struct FiellerDirectionResult {
    pub(super) lower: CiBound,
    pub(super) upper: CiBound,
    pub(super) g: f64,
    pub(super) note: Option<String>,
}

pub(super) fn compute_fieller_positive_ratio(num: f64, den: f64, se_num: f64, se_den: f64, corr: f64, crit: f64) -> Option<FiellerDirectionResult> {
    if !num.is_finite()
        || !den.is_finite()
        || num <= 0.0
        || den <= 0.0
        || !se_num.is_finite()
        || !se_den.is_finite()
        || se_num < 0.0
        || se_den < 0.0
        || !corr.is_finite()
        || !crit.is_finite()
        || crit <= 0.0
    {
        return None;
    }
    let rho = corr.clamp_or_lo(-1.0, 1.0);
    let cv_num = se_num / num;
    let cv_den = se_den / den;
    if !cv_num.is_finite() || !cv_den.is_finite() {
        return None;
    }
    let t_cv_den = crit * cv_den;
    let t_cv_num = crit * cv_num;
    let g = t_cv_den * t_cv_den;
    if !g.is_finite() || g >= 1.0 - FIELLER_G_ONE_TOL {
        return Some(FiellerDirectionResult { lower: CiBound::Open, upper: CiBound::Open, g, note: Some(FIELLER_UNBOUNDED_REASON.to_owned()) });
    }

    let one_minus_g = 1.0 - g;
    let b = 1.0 - rho * t_cv_num * t_cv_den;
    // Sum-of-squares form of reduced discriminant prevents catastrophic cancellation:
    // disc / t^2 = (cv_den - rho * cv_num)^2 + (1 - rho^2) * cv_num^2 * (1 - g) >= 0.
    let diff_cv = cv_den - rho * cv_num;
    let one_minus_rho2 = (1.0 - rho * rho).max(0.0);
    let disc_inner = diff_cv * diff_cv + one_minus_rho2 * (cv_num * cv_num) * one_minus_g;
    if !disc_inner.is_finite() || disc_inner < 0.0 {
        return Some(FiellerDirectionResult { lower: CiBound::Open, upper: CiBound::Open, g, note: Some(FIELLER_UNBOUNDED_REASON.to_owned()) });
    }
    let sqrt_disc = crit * disc_inner.sqrt();
    let k_lo = (b - sqrt_disc) / one_minus_g;
    let k_hi = (b + sqrt_disc) / one_minus_g;
    let r_hat = num / den;
    let lo_val = r_hat * k_lo;
    let hi_val = r_hat * k_hi;

    if lo_val.is_finite() && lo_val > 0.0 && hi_val.is_finite() && hi_val > 0.0 && lo_val <= hi_val {
        Some(FiellerDirectionResult { lower: CiBound::Finite(lo_val), upper: CiBound::Finite(hi_val), g, note: None })
    } else if hi_val.is_finite() && hi_val > 0.0 && lo_val <= 0.0 {
        // Numerator is not bounded away from zero (g_num >= 1), so the exact Fieller lower limit
        // crosses 0; clamp the non-positive lower limit to Open on the positive concentration scale.
        Some(FiellerDirectionResult {
            lower: CiBound::Open,
            upper: CiBound::Finite(hi_val),
            g,
            note: Some("Fieller lower bound crosses zero (numerator potency estimate is not bounded away from zero)".to_owned()),
        })
    } else {
        Some(FiellerDirectionResult { lower: CiBound::Open, upper: CiBound::Open, g, note: Some(FIELLER_UNBOUNDED_REASON.to_owned()) })
    }
}

pub(super) struct LinearRatioProfileCtx<'a> {
    pub(super) eval: SolverEvalCtx<'a>,
    pub(super) theta_hat: &'a [f64],
    pub(super) ss_min: f64,
    pub(super) ss_within_total: f64,
    pub(super) df: usize,
    pub(super) is_poisson: bool,
    pub(super) cov: &'a [Vec<f64>],
    pub(super) slot_a: usize,
    pub(super) slot_b: usize,
    pub(super) est_a: f64,
    pub(super) est_b: f64,
    pub(super) se_a: f64,
    pub(super) se_b: f64,
    pub(super) corr_ab: f64,
    pub(super) crit: f64,
    pub(super) extra_fixed: &'a [usize],
}

pub(super) struct PotencyRatioRequest<'a> {
    pub(super) scale: Option<PotencyScaleKind>,
    pub(super) direction: PotencyRatioDirection,
    pub(super) est_a: f64,
    pub(super) est_b: f64,
    pub(super) diff_ci_lower: CiBound,
    pub(super) diff_ci_upper: CiBound,
    pub(super) diff_ci_method: ContrastCiMethod,
    pub(super) profile_globally_blocked_reason: Option<&'a str>,
    pub(super) linear_ctx: Option<LinearRatioProfileCtx<'a>>,
}

/// Compute potency ratio estimates and confidence intervals for all three scale kinds
/// (`Log10Concentration`, `NegLog10Concentration`, `LinearConcentration`).
pub(super) fn compute_potency_ratio_and_ci(req: &PotencyRatioRequest<'_>) -> PotencyRatioOutcome {
    let Some(scale) = req.scale else {
        return PotencyRatioOutcome::none();
    };
    let (rp, fc, domain_note) = point_ratios_for_scale(scale, req.est_a, req.est_b);
    if let Some(note) = domain_note {
        return PotencyRatioOutcome {
            potency_scale: Some(scale),
            relative_potency: None,
            relative_potency_ci_lower: None,
            relative_potency_ci_upper: None,
            fold_change_ratio: None,
            fold_change_ci_lower: None,
            fold_change_ci_upper: None,
            ratio_ci_method: Some(ContrastCiMethod::Omitted),
            ratio_ci_note: Some(note),
            fieller_g: None,
        };
    }

    match scale {
        PotencyScaleKind::Log10Concentration => PotencyRatioOutcome {
            potency_scale: Some(scale),
            relative_potency: rp,
            relative_potency_ci_lower: Some(map_ci_bound_neg_pow10(req.diff_ci_upper)),
            relative_potency_ci_upper: Some(map_ci_bound_neg_pow10(req.diff_ci_lower)),
            fold_change_ratio: fc,
            fold_change_ci_lower: Some(map_ci_bound_pow10(req.diff_ci_lower)),
            fold_change_ci_upper: Some(map_ci_bound_pow10(req.diff_ci_upper)),
            ratio_ci_method: Some(req.diff_ci_method),
            ratio_ci_note: None,
            fieller_g: None,
        },
        PotencyScaleKind::NegLog10Concentration => PotencyRatioOutcome {
            potency_scale: Some(scale),
            relative_potency: rp,
            relative_potency_ci_lower: Some(map_ci_bound_pow10(req.diff_ci_lower)),
            relative_potency_ci_upper: Some(map_ci_bound_pow10(req.diff_ci_upper)),
            fold_change_ratio: fc,
            fold_change_ci_lower: Some(map_ci_bound_neg_pow10(req.diff_ci_upper)),
            fold_change_ci_upper: Some(map_ci_bound_neg_pow10(req.diff_ci_lower)),
            ratio_ci_method: Some(req.diff_ci_method),
            ratio_ci_note: None,
            fieller_g: None,
        },
        PotencyScaleKind::LinearConcentration => {
            let Some(lctx) = &req.linear_ctx else {
                return PotencyRatioOutcome::omitted(
                    Some(scale),
                    req.est_a,
                    req.est_b,
                    false,
                    "Linear potency ratio CI unavailable (missing covariance context)".to_owned(),
                );
            };

            // 1. Primary: reparameterized profile-likelihood ratio CI holding theta_B = rho * theta_A
            //    traced in u = ln(rho) space for exact parameterization invariance with LogEC50.
            let mut profile_note: Option<String> = req.profile_globally_blocked_reason.map(str::to_owned);
            if req.profile_globally_blocked_reason.is_none() {
                match compute_linear_ratio_profile_ci(lctx) {
                    Ok((CiBound::Finite(u_lo), CiBound::Finite(u_hi))) => {
                        let fc_lo = map_ci_bound_exp(CiBound::Finite(u_lo));
                        let fc_hi = map_ci_bound_exp(CiBound::Finite(u_hi));
                        let rp_lo = map_ci_bound_neg_exp(CiBound::Finite(u_hi));
                        let rp_hi = map_ci_bound_neg_exp(CiBound::Finite(u_lo));
                        if matches!((fc_lo, fc_hi, rp_lo, rp_hi), (CiBound::Finite(_), CiBound::Finite(_), CiBound::Finite(_), CiBound::Finite(_))) {
                            return PotencyRatioOutcome {
                                potency_scale: Some(scale),
                                relative_potency: rp,
                                relative_potency_ci_lower: Some(rp_lo),
                                relative_potency_ci_upper: Some(rp_hi),
                                fold_change_ratio: fc,
                                fold_change_ci_lower: Some(fc_lo),
                                fold_change_ci_upper: Some(fc_hi),
                                ratio_ci_method: Some(ContrastCiMethod::ProfileLikelihood),
                                ratio_ci_note: None,
                                fieller_g: None,
                            };
                        }
                        profile_note = Some("Profile-likelihood ratio CI overflowed; fell back to Fieller exact ratio CI".to_owned());
                    }
                    Ok(_) => {
                        profile_note =
                            Some("Profile-likelihood ratio CI was unbounded on at least one side; evaluated Fieller exact ratio CI".to_owned());
                    }
                    Err(reason) => {
                        profile_note = Some(reason);
                    }
                }
            }

            // 2. Analytic fallback: Fieller (1954) exact ratio CI from joint covariance.
            let fc_fieller = compute_fieller_positive_ratio(lctx.est_b, lctx.est_a, lctx.se_b, lctx.se_a, lctx.corr_ab, lctx.crit);
            let rp_fieller = compute_fieller_positive_ratio(lctx.est_a, lctx.est_b, lctx.se_a, lctx.se_b, lctx.corr_ab, lctx.crit);
            match (rp_fieller, fc_fieller) {
                (Some(rpf), Some(fcf)) => {
                    let (active_g, active_note) = match req.direction {
                        PotencyRatioDirection::RelativePotencyAOverB => (rpf.g, rpf.note.or(profile_note)),
                        PotencyRatioDirection::FoldChangeBOverA => (fcf.g, fcf.note.or(profile_note)),
                    };
                    PotencyRatioOutcome {
                        potency_scale: Some(scale),
                        relative_potency: rp,
                        relative_potency_ci_lower: Some(rpf.lower),
                        relative_potency_ci_upper: Some(rpf.upper),
                        fold_change_ratio: fc,
                        fold_change_ci_lower: Some(fcf.lower),
                        fold_change_ci_upper: Some(fcf.upper),
                        ratio_ci_method: Some(ContrastCiMethod::Fieller),
                        ratio_ci_note: active_note,
                        fieller_g: active_g.is_finite().then_some(active_g),
                    }
                }
                _ => PotencyRatioOutcome::omitted(
                    Some(scale),
                    req.est_a,
                    req.est_b,
                    false,
                    "Unable to compute Fieller ratio CI from joint covariance".to_owned(),
                ),
            }
        }
    }
}

/// Trace the exact profile-likelihood confidence interval in log-ratio coordinate
/// `u = ln(theta_B / theta_A)` by holding `theta_B = exp(u) * theta_A` fixed and profiling over
/// all remaining free parameters (Bates & Watts 1988; Venzon & Moolgavkar 1988).
fn compute_linear_ratio_profile_ci(ctx: &LinearRatioProfileCtx<'_>) -> Result<(CiBound, CiBound), String> {
    let cancelled = ctx.eval.cancelled;
    if is_cancelled(cancelled) {
        return Err("Cancelled".to_owned());
    }
    let ss_crit = profile_ss_crit(ctx.ss_min, ctx.df, ctx.is_poisson, ctx.crit)?;
    let rho_hat = ctx.est_b / ctx.est_a;
    if !rho_hat.is_finite() || rho_hat <= 0.0 {
        return Err("Non-positive linear potency ratio estimate".to_owned());
    }
    let u_hat = rho_hat.ln();
    let cv_a = ctx.se_a / ctx.est_a;
    let cv_b = ctx.se_b / ctx.est_b;
    let corr = ctx.corr_ab.clamp_or_lo(-1.0, 1.0);
    let var_log_ratio = (cv_a * cv_a + cv_b * cv_b - 2.0 * corr * cv_a * cv_b).max(0.0);
    let se_u = if var_log_ratio.is_finite() && var_log_ratio > 0.0 { var_log_ratio.sqrt() } else { 0.1 };
    let base_step = (ctx.crit * se_u).clamp_or_lo(1e-6, 4.0);

    let coupled = build_coupled_subproblem(ctx.eval, ctx.theta_hat, ctx.slot_a, ctx.slot_b, ctx.extra_fixed, ctx.is_poisson);
    let active_eval = match &coupled {
        Some(sub) => ctx.eval.with_obs(&sub.obs),
        None => ctx.eval,
    };
    let active_extra_fixed: &[usize] = match &coupled {
        Some(sub) => &sub.extra_fixed,
        None => ctx.extra_fixed,
    };
    let other_obj_const = coupled.as_ref().map_or(0.0, |sub| sub.other_obj_const);

    let slot_a = ctx.slot_a;
    let slot_b = ctx.slot_b;
    let mut solve_at = |u: f64, seed: &[f64]| -> Option<ProfileStep> {
        if is_cancelled(cancelled) {
            return None;
        }
        let rho = u.exp();
        if !rho.is_finite() || rho <= 0.0 {
            return None;
        }
        let target = RatioTarget { slot_a, slot_b, rho, extra_fixed: active_extra_fixed };
        if ctx.is_poisson {
            solve_ratio_profile_subproblem_poisson(active_eval, seed, &target, other_obj_const)
        } else {
            solve_ratio_profile_subproblem(active_eval, seed, &target, ctx.ss_within_total + other_obj_const)
        }
    };

    let lo_ray = ContrastProfileRay { dir: -1.0, center: u_hat, theta_hat: ctx.theta_hat, ss_min: ctx.ss_min, ss_crit, base_step, cancelled };
    let hi_ray = ContrastProfileRay { dir: 1.0, center: u_hat, theta_hat: ctx.theta_hat, ss_min: ctx.ss_min, ss_crit, base_step, cancelled };
    let lo = trace_profile_endpoint(
        &lo_ray,
        &mut solve_at,
        |cand_u| ratio_tangent_warm_start(ctx.theta_hat, ctx.cov, slot_a, slot_b, ctx.est_a, rho_hat, cand_u),
        |u, w| {
            let rho = u.exp();
            if rho.is_finite()
                && rho > 0.0
                && let Some(&va) = w.get(slot_a)
                && let Some(wb) = w.get_mut(slot_b)
            {
                *wb = rho * va;
            }
        },
    );
    let hi = trace_profile_endpoint(
        &hi_ray,
        &mut solve_at,
        |cand_u| ratio_tangent_warm_start(ctx.theta_hat, ctx.cov, slot_a, slot_b, ctx.est_a, rho_hat, cand_u),
        |u, w| {
            let rho = u.exp();
            if rho.is_finite()
                && rho > 0.0
                && let Some(&va) = w.get(slot_a)
                && let Some(wb) = w.get_mut(slot_b)
            {
                *wb = rho * va;
            }
        },
    );
    Ok((lo, hi))
}

fn ratio_tangent_warm_start(theta_hat: &[f64], cov: &[Vec<f64>], slot_a: usize, slot_b: usize, est_a: f64, rho_hat: f64, cand_u: f64) -> Vec<f64> {
    let mut warm = theta_hat.to_vec();
    let cand_rho = cand_u.exp();
    if !cand_rho.is_finite() || cand_rho <= 0.0 {
        return warm;
    }
    let cov_aa = cov.get(slot_a).and_then(|r| r.get(slot_a)).copied().unwrap_or(0.0);
    let cov_bb = cov.get(slot_b).and_then(|r| r.get(slot_b)).copied().unwrap_or(0.0);
    let cov_ab = cov.get(slot_a).and_then(|r| r.get(slot_b)).copied().unwrap_or(0.0);
    // Linearized constraint g(theta) = theta_B - rho_hat * theta_A; target shift = est_a * (cand_rho - rho_hat).
    let var_g = cov_bb - 2.0 * rho_hat * cov_ab + rho_hat * rho_hat * cov_aa;
    let shift = est_a * (cand_rho - rho_hat);
    if var_g.is_finite() && var_g > 0.0 && shift.is_finite() {
        for (j, (slot, &th_j)) in warm.iter_mut().zip(theta_hat.iter()).enumerate() {
            let cov_jb = cov.get(j).and_then(|r| r.get(slot_b)).copied().unwrap_or(0.0);
            let cov_ja = cov.get(j).and_then(|r| r.get(slot_a)).copied().unwrap_or(0.0);
            let extrapolated = th_j + ((cov_jb - rho_hat * cov_ja) / var_g) * shift;
            if extrapolated.is_finite() {
                *slot = extrapolated;
            }
        }
    }
    // Keep theta_a positive if the linear tangent overshot <= 0.
    if let Some(wa) = warm.get_mut(slot_a)
        && (!wa.is_finite() || *wa <= 0.0)
    {
        *wa = est_a * (rho_hat / cand_rho).sqrt();
    }
    if let Some(&va) = warm.get(slot_a)
        && let Some(wb) = warm.get_mut(slot_b)
    {
        *wb = cand_rho * va;
    }
    warm
}

struct RatioTarget<'a> {
    slot_a: usize,
    slot_b: usize,
    rho: f64,
    extra_fixed: &'a [usize],
}

struct RatioReparam<'a> {
    reduced_indices: &'a [usize],
    pos_a: usize,
    slot_a: usize,
    slot_b: usize,
    rho: f64,
    full_bounds: &'a [(Option<f64>, Option<f64>)],
    sub_bounds: &'a [(Option<f64>, Option<f64>)],
}

fn induced_ratio_bounds(
    full_bounds: &[(Option<f64>, Option<f64>)],
    reduced_indices: &[usize],
    pos_a: usize,
    slot_a: usize,
    slot_b: usize,
    rho: f64,
) -> Option<Vec<(Option<f64>, Option<f64>)>> {
    if !rho.is_finite() || rho <= 0.0 {
        return None;
    }
    let mut sub_bounds: Vec<(Option<f64>, Option<f64>)> = reduced_indices.iter().map(|&i| full_bounds.get(i).copied()).collect::<Option<_>>()?;
    let &(lb_a_raw, ub_a_raw) = full_bounds.get(slot_a)?;
    let &(lb_b_raw, ub_b_raw) = full_bounds.get(slot_b)?;
    let lb_b_scaled = lb_b_raw.map(|lb| lb / rho);
    let ub_b_scaled = ub_b_raw.map(|ub| ub / rho);
    let lb_a = match (lb_a_raw, lb_b_scaled) {
        (Some(la), Some(lb)) => Some(la.max(lb)),
        (Some(la), None) => Some(la),
        (None, Some(lb)) => Some(lb),
        (None, None) => None,
    };
    let ub_a = match (ub_a_raw, ub_b_scaled) {
        (Some(ua), Some(ub)) => Some(ua.min(ub)),
        (Some(ua), None) => Some(ua),
        (None, Some(ub)) => Some(ub),
        (None, None) => None,
    };
    if let (Some(l), Some(u)) = (lb_a, ub_a)
        && l > u
    {
        return None;
    }
    *sub_bounds.get_mut(pos_a)? = (lb_a, ub_a);
    Some(sub_bounds)
}

fn build_ratio_reparameterized_jacobian(
    eval: SolverEvalCtx<'_>,
    work: &[f64],
    y_hat: &[f64],
    reparam: &RatioReparam<'_>,
    sweep_ref: Option<&[usize]>,
) -> Option<DenseMatrix> {
    let sub_k = reparam.reduced_indices.len();
    let mut eval_indices = Vec::with_capacity(sub_k + 1);
    eval_indices.extend_from_slice(reparam.reduced_indices);
    eval_indices.push(reparam.slot_b);
    let j_eval = compute_jacobian_subset_ordered(
        SolverEvalCtx::new(eval.model, eval.layout, eval.obs, eval.cancelled),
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
            let v = if c == reparam.pos_a {
                mat_get(&j_eval, r, reparam.pos_a) + reparam.rho * mat_get(&j_eval, r, sub_k)
            } else {
                mat_get(&j_eval, r, c)
            };
            mat_set(&mut j_sub, r, c, v);
        }
    }
    Some(j_sub)
}

fn run_ratio_reduced_lm(
    eval: SolverEvalCtx<'_>,
    work: &mut [f64],
    reparam: &RatioReparam<'_>,
    max_iters: usize,
    require_positive_mean: bool,
) -> Option<ReducedLmState> {
    let init_sub_theta: Vec<f64> = reparam.reduced_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
    let spec = ReducedLmSpec { init_sub_theta: &init_sub_theta, sub_bounds: reparam.sub_bounds, max_iters, require_positive_mean, rel_layout: None };
    run_reduced_trust_region_lm(
        eval,
        work,
        &spec,
        |sub, w| {
            for (&orig, &v) in reparam.reduced_indices.iter().zip(sub.iter()) {
                if let Some(slot) = w.get_mut(orig) {
                    *slot = v;
                }
            }
            if let Some(&va) = w.get(reparam.slot_a)
                && let Some(wb) = w.get_mut(reparam.slot_b)
            {
                *wb = reparam.rho * va;
            }
        },
        |cur_obs, w, y_hat, sweep_ref| build_ratio_reparameterized_jacobian(eval.with_obs(cur_obs), w, y_hat, reparam, sweep_ref),
    )
}

fn solve_ratio_profile_subproblem(eval: SolverEvalCtx<'_>, seed: &[f64], target: &RatioTarget<'_>, ss_within: f64) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let RatioTarget { slot_a, slot_b, rho, extra_fixed } = *target;
    let k = eval.layout.k_free();
    if k < 2 || slot_a >= k || slot_b >= k || slot_a == slot_b || !rho.is_finite() || rho <= 0.0 {
        return None;
    }
    let full_bounds = eval.layout.bounds();
    let reduced_indices: Vec<usize> = (0..k).filter(|&i| i != slot_b && !extra_fixed.contains(&i)).collect();
    let pos_a = reduced_indices.iter().position(|&i| i == slot_a)?;
    let sub_bounds = induced_ratio_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, rho)?;

    let mut work = seed.to_vec();
    let mut sub_init: Vec<f64> = reduced_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
    project_theta(&mut sub_init, &sub_bounds);
    for (&orig, &v) in reduced_indices.iter().zip(sub_init.iter()) {
        if let Some(slot) = work.get_mut(orig) {
            *slot = v;
        }
    }
    let va = *work.get(slot_a)?;
    *work.get_mut(slot_b)? = rho * va;
    if reduced_indices.is_empty() {
        let (_, _, ss) = eval_residuals(eval.model, eval.layout, eval.obs, &work)?;
        return Some(ProfileStep { objective: ss + ss_within, theta: work, converged: true });
    }
    let reparam = RatioReparam { reduced_indices: &reduced_indices, pos_a, slot_a, slot_b, rho, full_bounds: &full_bounds, sub_bounds: &sub_bounds };
    let state = run_ratio_reduced_lm(eval, &mut work, &reparam, 200, false)?;
    Some(ProfileStep { objective: state.ss_curr + ss_within, theta: work, converged: state.converged })
}

fn solve_ratio_profile_subproblem_poisson(eval: SolverEvalCtx<'_>, seed: &[f64], target: &RatioTarget<'_>, obj_offset: f64) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let RatioTarget { slot_a, slot_b, rho, extra_fixed } = *target;
    let k = eval.layout.k_free();
    if k < 2 || slot_a >= k || slot_b >= k || slot_a == slot_b || !rho.is_finite() || rho <= 0.0 {
        return None;
    }
    let full_bounds = eval.layout.bounds();
    let reduced_indices: Vec<usize> = (0..k).filter(|&i| i != slot_b && !extra_fixed.contains(&i)).collect();
    let pos_a = reduced_indices.iter().position(|&i| i == slot_a)?;
    let sub_bounds = induced_ratio_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, rho)?;

    let mut work = seed.to_vec();
    let mut sub_init: Vec<f64> = reduced_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
    project_theta(&mut sub_init, &sub_bounds);
    for (&orig, &v) in reduced_indices.iter().zip(sub_init.iter()) {
        if let Some(slot) = work.get_mut(orig) {
            *slot = v;
        }
    }
    let va = *work.get(slot_a)?;
    *work.get_mut(slot_b)? = rho * va;

    let reparam = RatioReparam { reduced_indices: &reduced_indices, pos_a, slot_a, slot_b, rho, full_bounds: &full_bounds, sub_bounds: &sub_bounds };
    let (dev, converged) = run_reduced_poisson_irls(
        eval,
        &mut work,
        &reduced_indices,
        &sub_bounds,
        None,
        |sub, w| {
            for (&orig, &v) in reduced_indices.iter().zip(sub.iter()) {
                if let Some(slot) = w.get_mut(orig) {
                    *slot = v;
                }
            }
            if let Some(&va) = w.get(slot_a)
                && let Some(wb) = w.get_mut(slot_b)
            {
                *wb = rho * va;
            }
        },
        |cur_obs, w, y_hat, sweep_ref| build_ratio_reparameterized_jacobian(eval.with_obs(cur_obs), w, y_hat, &reparam, sweep_ref),
    )?;
    Some(ProfileStep { objective: dev + obj_offset, theta: work, converged })
}

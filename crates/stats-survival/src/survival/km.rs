//! Kaplan–Meier product-limit curves, Greenwood / log-log confidence bands,
//! Brookmeyer–Crowley median survival CI, RMST, Log-rank (Mantel–Cox),
//! Gehan–Breslow–Wilcoxon, Tarone trend test, and two-cohort hazard ratios.
//!
//! References:
//! - Kaplan, E. L., & Meier, P. (1958). *JASA*, 53(282), 457-481. `doi:10.1080/01621459.1958.10501452`.
//! - Greenwood, M. (1926). *Reports on Public Health and Medical Subjects*, No. 33. London: HMSO.
//! - Brookmeyer, R., & Crowley, J. (1982). *Biometrics*, 38(1), 29-41. `doi:10.2307/2530286`.
//! - Mantel, N., & Haenszel, W. (1959). *JNCI*, 22(4), 719-748.
//! - Mantel, N. (1966). *Cancer Chemotherapy Reports*, 50(3), 163-170.
//! - Peto, R., & Peto, J. (1972). *JRSS-A*, 135(2), 185-207. `doi:10.2307/2344317`.
//! - Gehan, E. A. (1965). *Biometrika*, 52(1/2), 203-223. `doi:10.1093/biomet/52.1-2.203`.
//! - Breslow, N. (1970). *Biometrika*, 57(3), 579-594. `doi:10.1093/biomet/57.3.579`.
//! - Tarone, R. E. (1975). *Biometrika*, 62(3), 679-682. `doi:10.1093/biomet/62.3.679`.
//! - Berry, G., Kitchin, R. M., & Mock, P. A. (1991). *Statistics in Medicine*, 10(5), 749-755.
//! - Royston, P., & Parmar, M. K. B. (2013). *BMC Medical Research Methodology*, 13, 152.
//! - Uno, H., et al. (2014). *JCO*, 32(22), 2380-2385. `doi:10.1200/JCO.2014.55.2208`.

use curvebook_doc::{SurvivalObservation, SurvivalStatus};
use curvebook_math::dist::{chi2_sf, norm_two_sided_isf, norm_two_sided_p};
use curvebook_math::linalg::{DenseMatrix, cholesky, sym_eigen};
use curvebook_math::{ConfidenceLevel, SafeClamp, normalize_zero};

use super::{
    HazardRatioResult, KaplanMeierCohortResult, KaplanMeierStep, RmstAnalysisResult, RmstComparisonResult, RmstGroupResult, SurvivalComparisonResult,
};
use curvebook_stats_core::common::values_equal_within_rounding;
use curvebook_stats_core::error::StatsError;

// ============================================================================
// Kaplan–Meier, Brookmeyer–Crowley Median CI, Log-Rank & Wilcoxon
// ============================================================================

/// Compute Kaplan–Meier survival curve, Greenwood SE, pointwise CIs (asymmetrical log-log or linear),
/// and Brookmeyer–Crowley median survival CI.
///
/// - Survival: Kaplan & Meier (1958) product-limit estimator `S(t) = prod_{t_i <= t} (1 - d_i / n_i)`
///   over distinct event times. At a tied time, events are counted before censorings (censored
///   subjects remain in the risk set `n_i`), the usual product-limit convention.
/// - Standard error: Greenwood (1926) variance `Var[S(t)] = S(t)^2 * sum d_i / (n_i (n_i - d_i))`.
///   Terms with `n_i = d_i` (where `S` drops to 0) are omitted from the sum.
/// - Pointwise CI: either the linear ("plain") interval `S +/- z * SE`, clamped to `[0, 1]`, or the
///   log-log interval `S^exp(+/- z * se_ll)` with `se_ll = sqrt(greenwood_sum) / |ln S|`
///   (Kalbfleisch & Prentice 2002; Klein & Moeschberger 2003). No arcsine-square-root or plain
///   `log` transform is implemented.
/// - Median: the first time `S(t) < 0.5`. If `S(t)` equals 0.5 exactly over an interval, the
///   midpoint of that interval and the next event time is used.
/// - Median CI: Brookmeyer & Crowley (1982) test inversion; see `brookmeyer_crowley_median_ci`.
///
/// Full references are listed in the module header.
pub fn kaplan_meier_curve(
    label: &str,
    observations: &[SurvivalObservation],
    asymmetrical_log_log_ci: bool,
    confidence: ConfidenceLevel,
) -> Result<KaplanMeierCohortResult, StatsError> {
    if observations.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    for obs in observations {
        if !obs.time.is_finite() || obs.time < 0.0 {
            return Err(StatsError::InvalidParameter { name: "survival_time", value: obs.time });
        }
    }
    let mut sorted: Vec<SurvivalObservation> = observations
        .iter()
        .map(|o| {
            let mut copy = *o;
            copy.time = normalize_zero(copy.time);
            copy
        })
        .collect();
    sorted.sort_by(|a, b| a.time.total_cmp(&b.time));
    if sorted.len() >= 2 && values_equal_within_rounding(sorted[0].time, sorted[sorted.len() - 1].time) {
        let t0 = sorted[0].time;
        for o in &mut sorted {
            o.time = t0;
        }
    }

    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let n_total = sorted.len();
    let mut n_at_risk = n_total;
    let mut n_events_total = 0_usize;
    let mut n_censored_total = 0_usize;
    let mut surv = 1.0_f64;
    let mut greenwood_sum = 0.0_f64;
    let mut steps = Vec::new();

    let mut i = 0_usize;
    while i < sorted.len() {
        let t = sorted[i].time;
        let mut d_i = 0_usize;
        let mut c_i = 0_usize;
        while i < sorted.len() && sorted[i].time.total_cmp(&t).is_eq() {
            match sorted[i].status {
                SurvivalStatus::Event => d_i += 1,
                SurvivalStatus::Censored => c_i += 1,
            }
            i += 1;
        }
        n_events_total += d_i;
        n_censored_total += c_i;
        let at_risk_before = n_at_risk;
        if d_i > 0 && at_risk_before > 0 {
            let nf = at_risk_before as f64;
            let df = d_i as f64;
            surv *= 1.0 - df / nf;
            if at_risk_before > d_i {
                greenwood_sum += df / (nf * (nf - df));
            }
        }
        let se = surv * greenwood_sum.sqrt();
        let (ci_lo, ci_hi) = km_pointwise_ci(surv, se, greenwood_sum, z_crit, asymmetrical_log_log_ci);
        steps.push(KaplanMeierStep {
            time: t,
            n_at_risk: at_risk_before,
            n_events: d_i,
            n_censored: c_i,
            survival: surv,
            greenwood_se: se,
            ci_lower: ci_lo,
            ci_upper: ci_hi,
        });
        n_at_risk = n_at_risk.saturating_sub(d_i + c_i);
    }

    let median_survival = km_quantile_time(&steps, 0.5);
    let median_ci = brookmeyer_crowley_median_ci(&steps, z_crit, asymmetrical_log_log_ci);

    Ok(KaplanMeierCohortResult {
        label: label.to_owned(),
        n_total,
        n_events: n_events_total,
        n_censored: n_censored_total,
        median_survival,
        median_ci,
        confidence_level: confidence,
        steps,
    })
}

/// Resolve and validate the common RMST restriction horizon $\tau$ across one or more
/// Kaplan–Meier cohorts.
///
/// When `requested_tau` is `None`, defaults to the smallest of the cohorts' largest follow-up
/// times (Klein & Moeschberger 2003; Royston & Parmar 2013). Returns
/// [`StatsError::InvalidParameter`] when $\tau$ is non-finite, $\le 0$, or exceeds any cohort's
/// largest observed follow-up time.
pub fn resolve_rmst_horizon(cohorts: &[KaplanMeierCohortResult], requested_tau: Option<f64>) -> Result<(f64, bool), StatsError> {
    if cohorts.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let mut max_common_tau = f64::INFINITY;
    for km in cohorts {
        let Some(last) = km.steps.last() else {
            return Err(StatsError::EmptyInput);
        };
        if !last.time.is_finite() {
            return Err(StatsError::InvalidParameter { name: "survival_time", value: last.time });
        }
        if last.time < max_common_tau {
            max_common_tau = last.time;
        }
    }
    match requested_tau {
        Some(tau) => {
            if !tau.is_finite() || tau <= 0.0 || tau > max_common_tau {
                return Err(StatsError::InvalidParameter { name: "rmst_horizon", value: tau });
            }
            Ok((normalize_zero(tau), false))
        }
        None => {
            if !max_common_tau.is_finite() || max_common_tau <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "rmst_horizon", value: max_common_tau });
            }
            Ok((normalize_zero(max_common_tau), true))
        }
    }
}

/// Compute Restricted Mean Survival Time (RMST) up to horizon `tau` for a single Kaplan–Meier
/// cohort with Greenwood-type variance, standard error, and normal confidence interval.
///
/// # Mathematical basis
///
/// Following Klein & Moeschberger (2003, §4.5):
///
/// $$\widehat{\mathrm{RMST}}(\tau) = \int_0^{\tau} \hat{S}(t)\,dt, \qquad
/// \widehat{\mathrm{Var}}[\widehat{\mathrm{RMST}}(\tau)] =
/// \sum_{t_i < \tau,\; d_i > 0,\; n_i > d_i} \frac{d_i}{n_i (n_i - d_i)}
/// \left(\int_{t_i}^{\tau} \hat{S}(t)\,dt\right)^2$$
///
/// When zero events occur before $\tau$ (including all-censored data), $\widehat{\mathrm{RMST}}(\tau) = \tau$
/// and $\mathrm{SE} = 0$.
pub fn kaplan_meier_rmst_group(km: &KaplanMeierCohortResult, tau: f64, confidence: ConfidenceLevel) -> Result<RmstGroupResult, StatsError> {
    let Some(last) = km.steps.last() else {
        return Err(StatsError::EmptyInput);
    };
    if !tau.is_finite() || tau <= 0.0 || tau > last.time {
        return Err(StatsError::InvalidParameter { name: "rmst_horizon", value: tau });
    }
    let z_crit = norm_two_sided_isf(confidence.alpha())?;

    let mut prev_t = 0.0_f64;
    let mut prev_s = 1.0_f64;
    let mut cum_area = 0.0_f64;
    let mut event_terms: Vec<(f64, usize, usize)> = Vec::new();

    for step in &km.steps {
        if step.time >= tau {
            break;
        }
        cum_area += prev_s * (step.time - prev_t);
        if step.n_events > 0 && step.n_at_risk > step.n_events {
            event_terms.push((cum_area, step.n_events, step.n_at_risk));
        }
        prev_t = step.time;
        prev_s = step.survival;
    }
    let rmst = normalize_zero(cum_area + prev_s * (tau - prev_t));

    // Accumulate weighted tail-area norm on a normalized scale so large horizons (e.g. 1e155)
    // cannot overflow and tiny horizons (e.g. 1e-155) cannot underflow intermediate squares.
    let mut max_rem = 0.0_f64;
    let mut rems: Vec<(f64, usize, usize)> = Vec::with_capacity(event_terms.len());
    for (cum_at_t, d_i, n_i) in event_terms {
        let remaining = (rmst - cum_at_t).max(0.0);
        if remaining > max_rem {
            max_rem = remaining;
        }
        rems.push((remaining, d_i, n_i));
    }
    let se = if max_rem > 0.0 {
        let inv_scale = 1.0 / max_rem;
        let use_inv = inv_scale.is_finite();
        let mut norm_var = 0.0_f64;
        for (remaining, d_i, n_i) in rems {
            let r = if use_inv { remaining * inv_scale } else { remaining / max_rem };
            let df = d_i as f64;
            let nf = n_i as f64;
            norm_var += (df / (nf * (nf - df))) * r * r;
        }
        normalize_zero(max_rem * norm_var.max(0.0).sqrt())
    } else {
        0.0
    };
    let ci = (normalize_zero(rmst - z_crit * se), normalize_zero(rmst + z_crit * se));

    Ok(RmstGroupResult { label: km.label.clone(), tau: normalize_zero(tau), rmst, se, ci, confidence_level: confidence })
}

/// Compare two independent cohorts by RMST difference and RMST ratio at a common horizon `tau`
/// (Royston & Parmar 2013; Uno et al. 2014).
///
/// The RMST difference uses $\mathrm{SE}(\hat{\Delta}) = \sqrt{\mathrm{SE}_A^2 + \mathrm{SE}_B^2}$
/// with a two-sided normal CI and Wald test. The RMST ratio uses the delta method on the
/// natural-log scale, $\mathrm{SE}(\ln \hat{R}) = \sqrt{(\mathrm{SE}_A / \hat{\mu}_A)^2 + (\mathrm{SE}_B / \hat{\mu}_B)^2}$,
/// with exponentiated CI endpoints and a two-sided Wald test of $H_0: \ln R = 0$.
pub fn compare_rmst_groups(a: &RmstGroupResult, b: &RmstGroupResult, confidence: ConfidenceLevel) -> Result<RmstComparisonResult, StatsError> {
    if !a.tau.is_finite() || !b.tau.is_finite() || (a.tau - b.tau).abs() > 1e-12 * a.tau.abs().max(b.tau.abs()) {
        return Err(StatsError::InvalidParameter { name: "rmst_horizon", value: b.tau });
    }
    if !a.rmst.is_finite() || a.rmst < 0.0 {
        return Err(StatsError::InvalidParameter { name: "rmst_a", value: a.rmst });
    }
    if !b.rmst.is_finite() || b.rmst < 0.0 {
        return Err(StatsError::InvalidParameter { name: "rmst_b", value: b.rmst });
    }
    if !a.se.is_finite() || a.se < 0.0 {
        return Err(StatsError::InvalidParameter { name: "rmst_se_a", value: a.se });
    }
    if !b.se.is_finite() || b.se < 0.0 {
        return Err(StatsError::InvalidParameter { name: "rmst_se_b", value: b.se });
    }
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let diff = normalize_zero(a.rmst - b.rmst);
    let diff_se = normalize_zero(a.se.hypot(b.se));
    let diff_ci =
        if diff_se > 0.0 { (normalize_zero(diff - z_crit * diff_se), normalize_zero(diff + z_crit * diff_se)) } else { (f64::NAN, f64::NAN) };
    let diff_tol = 1e-15 * a.rmst.abs().max(b.rmst.abs());
    let diff_p_value = if diff_se > 0.0 {
        norm_two_sided_p(diff / diff_se)
    } else if diff.abs() <= diff_tol {
        1.0
    } else {
        f64::NAN
    };

    let (ratio, ratio_ci, ratio_p_value) = if b.rmst > 0.0 {
        let r = a.rmst / b.rmst;
        if a.rmst > 0.0 {
            let log_r = r.ln();
            let rel_a = a.se / a.rmst;
            let rel_b = b.se / b.rmst;
            let log_se = rel_a.hypot(rel_b);
            let ratio_ci = if log_se > 0.0 {
                let lo = (log_r - z_crit * log_se).exp();
                let hi = (log_r + z_crit * log_se).exp();
                (lo.is_finite() && hi.is_finite() && lo > 0.0).then_some((lo, hi))
            } else {
                None
            };
            let p = if log_se > 0.0 {
                Some(norm_two_sided_p(log_r / log_se))
            } else if log_r.abs() <= 1e-15 {
                Some(1.0)
            } else {
                None
            };
            (Some(r), ratio_ci, p)
        } else {
            (Some(0.0), None, None)
        }
    } else {
        (None, None, None)
    };

    Ok(RmstComparisonResult {
        label_a: a.label.clone(),
        label_b: b.label.clone(),
        tau: a.tau,
        diff,
        diff_se,
        diff_ci,
        diff_p_value,
        ratio,
        ratio_ci,
        ratio_p_value,
        confidence_level: confidence,
    })
}

/// Compute per-group RMST and pairwise between-group RMST contrasts across one or more cohorts at
/// a common horizon `tau` (Klein & Moeschberger 2003; Royston & Parmar 2013; Uno et al. 2014).
pub fn kaplan_meier_rmst(
    cohorts: &[KaplanMeierCohortResult],
    requested_tau: Option<f64>,
    confidence: ConfidenceLevel,
) -> Result<RmstAnalysisResult, StatsError> {
    let (tau, tau_is_default) = resolve_rmst_horizon(cohorts, requested_tau)?;
    let mut groups = Vec::with_capacity(cohorts.len());
    for km in cohorts {
        groups.push(kaplan_meier_rmst_group(km, tau, confidence)?);
    }
    let mut comparisons = Vec::new();
    for i in 0..groups.len() {
        for j in (i + 1)..groups.len() {
            comparisons.push(compare_rmst_groups(&groups[i], &groups[j], confidence)?);
        }
    }
    Ok(RmstAnalysisResult { tau, tau_is_default, groups, comparisons })
}

fn km_pointwise_ci(surv: f64, se: f64, greenwood_sum: f64, z_crit: f64, log_log: bool) -> (Option<f64>, Option<f64>) {
    if !surv.is_finite()
        || !se.is_finite()
        || !greenwood_sum.is_finite()
        || !z_crit.is_finite()
        || surv <= 0.0
        || surv >= 1.0
        || se <= 0.0
        || greenwood_sum <= 0.0
        || z_crit <= 0.0
    {
        return (None, None);
    }
    let (lo, hi) = if log_log {
        let ln_s = surv.ln();
        if !ln_s.is_finite() || ln_s.abs() <= 1e-15 {
            return (None, None);
        }
        let se_ll = greenwood_sum.sqrt() / ln_s.abs();
        let lnl_s = (-ln_s).ln();
        ((-(lnl_s + z_crit * se_ll).exp()).exp().clamp_or_lo(0.0, 1.0), (-(lnl_s - z_crit * se_ll).exp()).exp().clamp_or_lo(0.0, 1.0))
    } else {
        ((surv - z_crit * se).clamp_or_lo(0.0, 1.0), (surv + z_crit * se).clamp_or_lo(0.0, 1.0))
    };
    if lo.is_finite() && hi.is_finite() && !values_equal_within_rounding(lo, hi) { (Some(lo), Some(hi)) } else { (None, None) }
}

fn km_quantile_time(steps: &[KaplanMeierStep], target_s: f64) -> Option<f64> {
    let mut prev_t = None;
    for s in steps {
        if (s.survival - target_s).abs() <= 1e-12 {
            if prev_t.is_none() {
                prev_t = Some(s.time);
            }
        } else if s.survival < target_s {
            return Some(match prev_t {
                Some(t0) => 0.5 * (t0 + s.time),
                None => s.time,
            });
        }
    }
    prev_t
}

/// Brookmeyer & Crowley (1982) confidence interval for median survival, obtained by inverting the
/// pointwise Greenwood test around `S(t) = 0.5` at critical value `z_crit`: the lower limit is the
/// first finite-variance step whose lower bound reaches `<= 0.5`, and the upper limit is the first
/// finite-variance step whose upper bound falls below `0.5` (open-ended `None` if it never does).
///
/// Steps where `S(t) <= 0.0` have indeterminate Greenwood variance (`0 * inf` due to `n_j = d_j`)
/// and are excluded from finite interval inversion, matching standard Greenwood quantile behavior.
/// With `asymmetrical_log_log_ci == false` this is the linear ("plain") Brookmeyer & Crowley (1982)
/// test inversion; with `asymmetrical_log_log_ci == true` it is the log-log transformed inversion of
/// Klein & Moeschberger (2003). Full references are listed in the module header.
fn brookmeyer_crowley_median_ci(steps: &[KaplanMeierStep], z_crit: f64, asymmetrical_log_log_ci: bool) -> (Option<f64>, Option<f64>) {
    if !z_crit.is_finite() || z_crit <= 0.0 {
        return (None, None);
    }
    let mut lo_time = None;
    let mut hi_time = None;
    for s in steps {
        if s.survival <= 0.0 || s.survival >= 1.0 || !s.greenwood_se.is_finite() {
            continue;
        }
        let greenwood_sum = (s.greenwood_se / s.survival).powi(2);
        let (Some(ci_lo), Some(ci_hi)) = km_pointwise_ci(s.survival, s.greenwood_se, greenwood_sum, z_crit, asymmetrical_log_log_ci) else {
            continue;
        };
        if lo_time.is_none() && ci_lo <= 0.5 + 1e-12 {
            lo_time = Some(s.time);
        }
        if hi_time.is_none() && ci_hi < 0.5 - 1e-12 {
            hi_time = Some(s.time);
        }
        if lo_time.is_some() && hi_time.is_some() {
            break;
        }
    }
    (lo_time, hi_time)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum SurvivalWeight {
    LogRank,
    GehanWilcoxon,
}

fn unavailable_survival_comparison(test_name: &str) -> SurvivalComparisonResult {
    SurvivalComparisonResult { test_name: test_name.to_owned(), chi_square: f64::NAN, df: f64::NAN, p_value: f64::NAN }
}

/// Multi-cohort log-rank (Mantel–Cox) or Gehan–Breslow–Wilcoxon chi-square test using exact
/// hypergeometric variance covariance matrix over distinct event times.
///
/// Both tests are members of the weighted log-rank class: `U_g = sum_j w_j (d_gj - n_gj d_j / n_j)`
/// with hypergeometric covariance `V_gh = sum_j w_j^2 d_j (n_j - d_j) / (n_j (n_j - 1)) * n_gj
/// (delta_gh - n_hj / n_j)`, and `chi^2 = U' V^- U` on effective covariance rank `<= K - 1` degrees of freedom
/// (Klein & Moeschberger 2003).
/// - `w_j = 1`: log-rank test (Mantel 1966; Peto & Peto 1972).
/// - `w_j = n_j` (number at risk): Gehan (1965) generalized Wilcoxon test, extended to `K` samples by
///   Breslow (1970). The variance is the conditional hypergeometric weighted log-rank variance,
///   not Gehan's original two-sample permutation variance, so results can differ slightly from
///   Gehan (1965) in small samples.
///
/// Full references are listed in the module header.
pub fn compare_survival_curves(cohorts: &[&[SurvivalObservation]], gehan_wilcoxon: bool) -> Result<SurvivalComparisonResult, StatsError> {
    let k = cohorts.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "survival curve comparison", required: 2, actual: k });
    }
    let test_name = if gehan_wilcoxon { "Gehan-Breslow-Wilcoxon test" } else { "Log-rank (Mantel-Cox) test" };
    let weight_kind = if gehan_wilcoxon { SurvivalWeight::GehanWilcoxon } else { SurvivalWeight::LogRank };
    let (u, cov, obs_tot, exp_tot) = weighted_log_rank_stats(cohorts, weight_kind)?;
    compare_from_weighted_stats(test_name, k, &u, &cov, &obs_tot, &exp_tot)
}

pub(super) fn compare_from_weighted_stats(
    test_name: &str,
    k: usize,
    u: &[f64],
    cov: &[f64],
    obs_tot: &[f64],
    exp_tot: &[f64],
) -> Result<SurvivalComparisonResult, StatsError> {
    if obs_tot.iter().sum::<f64>() <= 0.0 {
        return Ok(unavailable_survival_comparison(test_name));
    }

    // Drop groups with zero expected events (e.g. completely censored before the first event)
    // before forming the reduced covariance and computing its effective rank df.
    let active: Vec<usize> = (0..k).filter(|&g| exp_tot[g] > 0.0).collect();
    if active.len() < 2 {
        return Ok(unavailable_survival_comparison(test_name));
    }
    let m = active.len() - 1;
    let mut v_red = vec![0.0_f64; m * m];
    let mut u_red = Vec::with_capacity(m);
    for (ri, &gi) in active.iter().take(m).enumerate() {
        u_red.push(u[gi]);
        for (cj, &gj) in active.iter().take(m).enumerate() {
            v_red[ri * m + cj] = cov[gi * k + gj];
        }
    }
    let max_diag = (0..m).map(|i| v_red[i * m + i].abs()).fold(0.0_f64, f64::max);
    if !max_diag.is_finite() || max_diag <= 0.0 {
        return Ok(unavailable_survival_comparison(test_name));
    }

    let v_mat = DenseMatrix::from_row_major(m, m, v_red)?;
    let (chi2, rank) = if let Ok(chol) = cholesky(&v_mat)
        && (0..m).all(|i| {
            let piv = chol.l().get(i, i).unwrap_or(0.0);
            piv.is_finite() && piv * piv > 1.0e-12 * max_diag
        }) {
        let sol = chol.solve(&u_red)?;
        let qf = u_red.iter().zip(sol.iter()).map(|(a, b)| a * b).sum::<f64>().max(0.0);
        (qf, m)
    } else {
        let eig = sym_eigen(&v_mat)?;
        let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
        if !max_ev.is_finite() || max_ev <= 0.0 {
            return Ok(unavailable_survival_comparison(test_name));
        }
        let tol = 1.0e-11 * max_ev;
        let mut qf = 0.0_f64;
        let mut eff_rank = 0_usize;
        for (col, &ev) in eig.eigenvalues.iter().enumerate() {
            if ev > tol {
                let mut proj = 0.0_f64;
                for (row, &ur) in u_red.iter().enumerate() {
                    proj += eig.eigenvectors.get(row, col).unwrap_or(0.0) * ur;
                }
                qf += (proj * proj) / ev;
                eff_rank += 1;
            }
        }
        (qf.max(0.0), eff_rank)
    };

    if rank == 0 || !chi2.is_finite() {
        return Ok(unavailable_survival_comparison(test_name));
    }
    let df = rank as f64;
    let p_value = chi2_sf(chi2, df)?;
    Ok(SurvivalComparisonResult { test_name: test_name.to_owned(), chi_square: chi2, df, p_value })
}

/// Log-rank test for linear trend across `K >= 2` ordered cohorts (Tarone 1975).
///
/// Uses the log-rank score vector `U` and hypergeometric covariance `V` from
/// `compare_survival_curves` with equally spaced scores `s = (1, ..., K)` in cohort order:
/// `chi^2 = (s' U)^2 / (s' V s)` on 1 degree of freedom (Tarone 1975; Klein & Moeschberger 2003).
/// Full references are listed in the module header.
pub fn log_rank_trend_test(cohorts: &[&[SurvivalObservation]]) -> Result<SurvivalComparisonResult, StatsError> {
    let k = cohorts.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "survival curve comparison", required: 2, actual: k });
    }
    let (u, cov, obs_tot, _) = weighted_log_rank_stats(cohorts, SurvivalWeight::LogRank)?;
    trend_from_log_rank_stats(k, &u, &cov, &obs_tot)
}

pub(super) fn trend_from_log_rank_stats(k: usize, u: &[f64], cov: &[f64], obs_tot: &[f64]) -> Result<SurvivalComparisonResult, StatsError> {
    let test_name = "Log-rank test for trend";
    if obs_tot.iter().sum::<f64>() <= 0.0 {
        return Ok(unavailable_survival_comparison(test_name));
    }
    let scores: Vec<f64> = (1..=k).map(|i| i as f64).collect();
    let num: f64 = scores.iter().zip(u.iter()).map(|(s, ui)| s * ui).sum();
    let mut denom = 0.0_f64;
    let mut max_cov = 0.0_f64;
    for i in 0..k {
        for j in 0..k {
            let v_ij = cov[i * k + j];
            max_cov = max_cov.max(v_ij.abs());
            denom += scores[i] * v_ij * scores[j];
        }
    }
    let score_norm_sq: f64 = scores.iter().map(|s| s * s).sum();
    if !denom.is_finite() || !max_cov.is_finite() || max_cov <= 0.0 || denom <= 1.0e-12 * max_cov * score_norm_sq {
        return Ok(unavailable_survival_comparison(test_name));
    }
    let chi2 = ((num * num) / denom).max(0.0);
    let p_value = chi2_sf(chi2, 1.0)?;
    Ok(SurvivalComparisonResult { test_name: String::from(test_name), chi_square: chi2, df: 1.0, p_value })
}

/// Observed/expected, genuine Mantel–Haenszel, and Peto one-step Hazard Ratio estimates with
/// `confidence` intervals for two cohorts (cohort A relative to cohort B).
///
/// Over distinct event times `t_j` with risk-set sizes `n_Aj, n_Bj` (`n_j = n_Aj + n_Bj`) and event
/// counts `d_Aj, d_Bj` (`d_j = d_Aj + d_Bj`), log-rank statistics are `O_g = sum d_gj`,
/// `E_g = sum d_j * n_gj / n_j`, and hypergeometric variance `V = sum d_j (n_j - d_j) / (n_j (n_j - 1)) * n_Aj n_Bj / n_j`:
/// - `log_rank_hr`: Pike / observed-to-expected rate ratio `(O_A / E_A) / (O_B / E_B)` with Wald
///   CI `exp(ln HR +/- z * sqrt(1 / E_A + 1 / E_B))` (Machin, Cheung & Parmar 2006; Berry, Kitchin
///   & Mock 1991). Non-estimable (`f64::NAN`, `log_rank_ci: None`) when `E_A <= 0`, `E_B <= 0`, or
///   `O_B <= 0`; `log_rank_ci` is also `None` when `O_A <= 0`.
/// - `mantel_haenszel_hr`: genuine Mantel–Haenszel common hazard/rate ratio `R / S` where
///   `R = sum d_Aj n_Bj / n_j` and `S = sum d_Bj n_Aj / n_j` (Mantel & Haenszel 1959; Berry,
///   Kitchin & Mock 1991, eq. 3), with Greenland & Robins (1985, eq. 5) sparse-data variance
///   `Var(ln HR_MH) = (sum d_j n_Aj n_Bj / n_j^2) / (R * S)` and CI `None` when `R <= 0` or `S <= 0`.
/// - `peto_one_step_hr`: Peto's one-step estimator `exp((O_A - E_A) / V)` with `SE = 1 / sqrt(V)`
///   (Berry, Kitchin & Mock 1991; Machin, Cheung & Parmar 2006); non-estimable when `V <= 0`.
///
/// Full references are listed in the module header.
pub fn two_cohort_hazard_ratio(
    cohort_a: &[SurvivalObservation],
    cohort_b: &[SurvivalObservation],
    confidence: ConfidenceLevel,
) -> Result<HazardRatioResult, StatsError> {
    let sa = prepare_sorted_cohort(cohort_a)?;
    let sb = prepare_sorted_cohort(cohort_b)?;
    let sweep = sweep_sorted_cohorts(&[&sa, &sb], true, false, true)?;
    let (_, cov, obs, exp) = sweep.log_rank.ok_or(StatsError::EmptyInput)?;
    let mh = sweep.mh.ok_or(StatsError::EmptyInput)?;
    hazard_ratio_from_stats(&obs, &exp, &cov, mh, confidence)
}

pub(super) fn hazard_ratio_from_stats(
    obs: &[f64],
    exp: &[f64],
    cov: &[f64],
    (r_mh, s_mh, gr_num): (f64, f64, f64),
    confidence: ConfidenceLevel,
) -> Result<HazardRatioResult, StatsError> {
    let o1 = obs[0];
    let o2 = obs[1];
    let e1 = exp[0];
    let e2 = exp[1];
    let v = cov[0];
    let z_crit = norm_two_sided_isf(confidence.alpha())?;

    let (lr_hr, lr_ci) = if e1 > 0.0 && e2 > 0.0 && o2 > 0.0 {
        let hr = (o1 / e1) / (o2 / e2);
        let se_oe = (1.0 / e1 + 1.0 / e2).sqrt();
        (hr, log_scale_hr_ci(hr, se_oe, z_crit))
    } else {
        (f64::NAN, None)
    };

    let (mh_hr, mh_ci) = if s_mh > 0.0 {
        let hr = r_mh / s_mh;
        let se_mh = if r_mh > 0.0 && gr_num > 0.0 { (gr_num / (r_mh * s_mh)).sqrt() } else { f64::NAN };
        (hr, log_scale_hr_ci(hr, se_mh, z_crit))
    } else {
        (f64::NAN, None)
    };

    let (peto_hr, peto_ci) = if v > 0.0 {
        let log_peto = (o1 - e1) / v;
        let se_peto = (1.0 / v).sqrt();
        let hr = log_peto.exp();
        let ci = ((log_peto - z_crit * se_peto).exp(), (log_peto + z_crit * se_peto).exp());
        (hr, (ci.0.is_finite() && ci.1.is_finite()).then_some(ci))
    } else {
        (f64::NAN, None)
    };

    Ok(HazardRatioResult {
        log_rank_hr: lr_hr,
        log_rank_ci: lr_ci,
        mantel_haenszel_hr: mh_hr,
        mantel_haenszel_ci: mh_ci,
        peto_one_step_hr: peto_hr,
        peto_one_step_ci: peto_ci,
    })
}

fn log_scale_hr_ci(hr: f64, se_log: f64, z_crit: f64) -> Option<(f64, f64)> {
    if !hr.is_finite() || hr <= 0.0 || !se_log.is_finite() || se_log <= 0.0 {
        return None;
    }
    let ln_hr = hr.ln();
    let lo = (ln_hr - z_crit * se_log).exp();
    let hi = (ln_hr + z_crit * se_log).exp();
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

pub(super) type WeightedLogRankStats = (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>);

pub(super) struct CombinedSurvivalSweep {
    pub(super) log_rank: Option<WeightedLogRankStats>,
    pub(super) gehan: Option<WeightedLogRankStats>,
    pub(super) mh: Option<(f64, f64, f64)>,
}

/// Validate and sort a single survival cohort once by normalized event time.
pub(super) fn prepare_sorted_cohort(obs: &[SurvivalObservation]) -> Result<Vec<(f64, SurvivalStatus)>, StatsError> {
    if obs.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let mut recs = Vec::with_capacity(obs.len());
    for o in obs {
        if !o.time.is_finite() || o.time < 0.0 {
            return Err(StatsError::InvalidParameter { name: "survival_time", value: o.time });
        }
        recs.push((normalize_zero(o.time), o.status));
    }
    recs.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(recs)
}

struct WeightedStepInput<'a> {
    at_risk: &'a [usize],
    d_g: &'a [usize],
    d_total: usize,
    n_total: usize,
    weight: f64,
}

fn accumulate_weighted_step(u: &mut [f64], obs: &mut [f64], exp: &mut [f64], cov: &mut [f64], step: WeightedStepInput<'_>) {
    let WeightedStepInput { at_risk, d_g, d_total, n_total, weight: w } = step;
    let k = at_risk.len();
    let nf = n_total as f64;
    let df = d_total as f64;
    let var_mult = if n_total > 1 { w * w * df * (nf - df) / (nf * (nf - 1.0)) } else { 0.0 };
    for g in 0..k {
        let ng = at_risk[g] as f64;
        let dg = d_g[g] as f64;
        let eg = (ng / nf) * df;
        obs[g] += dg;
        exp[g] += eg;
        u[g] += w * (dg - eg);
        if var_mult > 0.0 {
            for h in 0..k {
                let nh = at_risk[h] as f64;
                let delta = if g == h { 1.0 } else { 0.0 };
                cov[g * k + h] += var_mult * ng * (delta - nh / nf);
            }
        }
    }
}

/// Single-pass k-way merge sweep over pre-sorted cohorts computing any combination of log-rank,
/// Gehan–Breslow–Wilcoxon, and two-cohort Mantel–Haenszel statistics in increasing time order.
pub(super) fn sweep_sorted_cohorts(
    cohorts: &[&[(f64, SurvivalStatus)]],
    want_log_rank: bool,
    want_gehan: bool,
    want_mh: bool,
) -> Result<CombinedSurvivalSweep, StatsError> {
    let k = cohorts.len();
    let mut at_risk = vec![0_usize; k];
    let mut min_t = f64::INFINITY;
    let mut max_t = f64::NEG_INFINITY;
    for (g, obs) in cohorts.iter().enumerate() {
        if obs.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        at_risk[g] = obs.len();
        min_t = min_t.min(obs[0].0);
        max_t = max_t.max(obs[obs.len() - 1].0);
    }
    let all_times_rounding_tied = min_t.is_finite() && max_t.is_finite() && values_equal_within_rounding(min_t, max_t);

    let mut lr_u = if want_log_rank { vec![0.0_f64; k] } else { Vec::new() };
    let mut lr_obs = if want_log_rank { vec![0.0_f64; k] } else { Vec::new() };
    let mut lr_exp = if want_log_rank { vec![0.0_f64; k] } else { Vec::new() };
    let mut lr_cov = if want_log_rank { vec![0.0_f64; k * k] } else { Vec::new() };

    let mut gbw_u = if want_gehan { vec![0.0_f64; k] } else { Vec::new() };
    let mut gbw_obs = if want_gehan { vec![0.0_f64; k] } else { Vec::new() };
    let mut gbw_exp = if want_gehan { vec![0.0_f64; k] } else { Vec::new() };
    let mut gbw_cov = if want_gehan { vec![0.0_f64; k * k] } else { Vec::new() };

    let compute_mh = want_mh && k == 2;
    let mut r_sum = 0.0_f64;
    let mut s_sum = 0.0_f64;
    let mut gr_num = 0.0_f64;

    let mut cursors = vec![0_usize; k];
    let mut d_g = vec![0_usize; k];
    let mut c_g = vec![0_usize; k];

    loop {
        let mut t_min: Option<f64> = None;
        for g in 0..k {
            if let Some(&(t, _)) = cohorts[g].get(cursors[g]) {
                t_min = Some(t_min.map_or(t, |cur| cur.min(t)));
            }
        }
        let Some(t) = t_min else {
            break;
        };

        d_g.fill(0);
        c_g.fill(0);
        for g in 0..k {
            let slice = cohorts[g];
            let mut idx = cursors[g];
            while idx < slice.len() && (all_times_rounding_tied || slice[idx].0 == t) {
                match slice[idx].1 {
                    SurvivalStatus::Event => d_g[g] += 1,
                    SurvivalStatus::Censored => c_g[g] += 1,
                }
                idx += 1;
            }
            cursors[g] = idx;
        }

        let d_total: usize = d_g.iter().sum();
        let n_total: usize = at_risk.iter().sum();

        if d_total > 0 && n_total > 0 {
            let nf = n_total as f64;
            if want_log_rank {
                accumulate_weighted_step(
                    &mut lr_u,
                    &mut lr_obs,
                    &mut lr_exp,
                    &mut lr_cov,
                    WeightedStepInput { at_risk: &at_risk, d_g: &d_g, d_total, n_total, weight: 1.0 },
                );
            }
            if want_gehan {
                accumulate_weighted_step(
                    &mut gbw_u,
                    &mut gbw_obs,
                    &mut gbw_exp,
                    &mut gbw_cov,
                    WeightedStepInput { at_risk: &at_risk, d_g: &d_g, d_total, n_total, weight: nf },
                );
            }
            if compute_mh {
                let na = at_risk[0] as f64;
                let nb = at_risk[1] as f64;
                r_sum += (d_g[0] as f64) * nb / nf;
                s_sum += (d_g[1] as f64) * na / nf;
                gr_num += (d_total as f64) * na * nb / (nf * nf);
            }
        }
        for g in 0..k {
            at_risk[g] = at_risk[g].saturating_sub(d_g[g] + c_g[g]);
        }
    }

    Ok(CombinedSurvivalSweep {
        log_rank: want_log_rank.then_some((lr_u, lr_cov, lr_obs, lr_exp)),
        gehan: want_gehan.then_some((gbw_u, gbw_cov, gbw_obs, gbw_exp)),
        mh: compute_mh.then_some((r_sum, s_sum, gr_num)),
    })
}

pub(super) fn weighted_log_rank_stats(cohorts: &[&[SurvivalObservation]], weight_kind: SurvivalWeight) -> Result<WeightedLogRankStats, StatsError> {
    let mut sorted = Vec::with_capacity(cohorts.len());
    for obs in cohorts {
        sorted.push(prepare_sorted_cohort(obs)?);
    }
    let refs: Vec<&[(f64, SurvivalStatus)]> = sorted.iter().map(Vec::as_slice).collect();
    let sweep = match weight_kind {
        SurvivalWeight::LogRank => sweep_sorted_cohorts(&refs, true, false, false)?,
        SurvivalWeight::GehanWilcoxon => sweep_sorted_cohorts(&refs, false, true, false)?,
    };
    match weight_kind {
        SurvivalWeight::LogRank => sweep.log_rank.ok_or(StatsError::EmptyInput),
        SurvivalWeight::GehanWilcoxon => sweep.gehan.ok_or(StatsError::EmptyInput),
    }
}

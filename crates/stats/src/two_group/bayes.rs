//! Default two-sided Jeffreys–Zellner–Siow (JZS) Bayes factors for one-sample, paired, and
//! pooled two-sample Student *t*-tests, computed in log space via adaptive Gauss–Kronrod
//! quadrature.
//!
//! # References
//!
//! - Rouder, J. N., Speckman, P. L., Sun, D., Morey, R. D., & Iverson, G. (2009). Bayesian *t*
//!   tests for accepting and rejecting the null hypothesis. *Psychonomic Bulletin & Review*
//!   16(2):225–237. doi:10.3758/PBR.16.2.225
//! - Jeffreys, H. (1961). *Theory of Probability* (3rd ed.). Oxford University Press.
//! - Ly, A., Verhagen, J., & Wagenmakers, E.-J. (2016). Harold Jeffreys's default Bayes factor
//!   hypothesis tests: Explanation, extension, and application in psychology. *Journal of
//!   Mathematical Psychology* 72:19–32.

use std::f64::consts::{FRAC_1_SQRT_2, LN_10, PI, SQRT_2};

use curvebook_doc::TwoGroupMethod;
use curvebook_math::SafeClamp;
use curvebook_math::quad::{QuadOptions, integrate_adaptive};

use crate::error::StatsError;

/// Default JZS Cauchy prior scale `r = sqrt(2) / 2` (Morey & Rouder medium default).
pub const JZS_DEFAULT_PRIOR_SCALE_R: f64 = FRAC_1_SQRT_2;

/// Wide JZS Cauchy prior scale `r = 1.0` (Rouder et al. 2009 original default).
pub const JZS_WIDE_PRIOR_SCALE_R: f64 = 1.0;

/// Ultrawide JZS Cauchy prior scale `r = sqrt(2)`.
pub const JZS_ULTRAWIDE_PRIOR_SCALE_R: f64 = SQRT_2;

/// Canonical prior-scale grid spanning `[0.1, 2.0]` (including `sqrt(2)/2`, `1.0`, `sqrt(2)`)
/// for the Bayes-factor robustness curve.
pub const JZS_ROBUSTNESS_GRID_R: [f64; 12] = [0.1, 0.2, 0.35, 0.5, FRAC_1_SQRT_2, 0.85, 1.0, 1.2, SQRT_2, 1.6, 1.8, 2.0];

/// Result of a default two-sided JZS Bayes factor evaluation (`BF_10` vs `BF_01`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JzsBayesFactorResult {
    /// Bayes factor in favor of the alternative over the null (`BF_10 = p(data | H_1) / p(data | H_0)`).
    /// May be `f64::INFINITY` when `log_bf10` exceeds `f64::MAX.ln()`, while `log_bf10` and `log10_bf10` remain finite.
    pub bf10: f64,
    /// Bayes factor in favor of the null over the alternative (`BF_01 = 1 / BF_10`).
    pub bf01: f64,
    /// Natural logarithm `ln(BF_10)` evaluated directly in log space.
    pub log_bf10: f64,
    /// Base-10 logarithm `log10(BF_10)`.
    pub log10_bf10: f64,
    /// Cauchy prior scale `r > 0` on standardized effect size `delta`.
    pub prior_scale_r: f64,
    /// Effective sample size `N_eff` (`n` for one-sample/paired, `n1 * n2 / (n1 + n2)` for pooled two-sample).
    pub effective_n: f64,
    /// Degrees of freedom `df >= 1`.
    pub df: f64,
}

/// Single point on the Bayes-factor prior-sensitivity (`BF_10` vs `r`) robustness curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JzsRobustnessPoint {
    /// Cauchy prior scale `r > 0`.
    pub prior_scale_r: f64,
    /// `BF_10` evaluated at `prior_scale_r`.
    pub bf10: f64,
    /// `BF_01` evaluated at `prior_scale_r`.
    pub bf01: f64,
    /// `log10(BF_10)` evaluated at `prior_scale_r`.
    pub log10_bf10: f64,
}

/// Independent evaluation outcome for one point on the JZS Bayes-factor prior-sensitivity grid.
#[derive(Debug, Clone, PartialEq)]
pub struct JzsRobustnessPointOutcome {
    /// Cauchy prior scale `r > 0`.
    pub prior_scale_r: f64,
    /// Result of evaluating [`jzs_t_bayes_factor`] at `prior_scale_r`.
    pub result: Result<JzsBayesFactorResult, StatsError>,
}

/// Returns `true` when `method` has a standard JZS Bayes factor form (one-sample, paired, or
/// pooled unpaired Student *t*-test, including log-scale Student *t*-tests). Welch unequal-variance
/// *t*-tests and nonparametric tests return `false`.
#[must_use]
pub const fn two_group_method_supports_jzs_bayes_factor(method: TwoGroupMethod) -> bool {
    matches!(
        method,
        TwoGroupMethod::UnpairedT
            | TwoGroupMethod::PairedT
            | TwoGroupMethod::OneSampleT { .. }
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::OneSampleRatioT { .. }
    )
}

/// Compute the default two-sided JZS Bayes factor (`BF_10`, `BF_01`, `ln(BF_10)`, `log10(BF_10)`)
/// from a Student *t* statistic, effective sample size `effective_n`, degrees of freedom `df`, and
/// Cauchy prior scale `prior_scale_r` (Rouder et al. 2009; Jeffreys 1961; Ly, Verhagen &
/// Wagenmakers 2016).
///
/// The 1D integral over the inverse-gamma mixing variable `g` is mapped onto `[0, 1]` via
/// `g(s) = c * s / (1 - s)` centered near the mode and shifted by its log-maximum before calling
/// [`integrate_adaptive`], preventing overflow/underflow even at extreme `|t|`.
///
/// # Errors
/// Returns [`StatsError::InvalidParameter`] if `t` is non-finite, `effective_n` is non-finite or
/// `<= 0`, `df` is non-finite or `< 1`, or `prior_scale_r` is non-finite or `<= 0`.
pub fn jzs_t_bayes_factor(t: f64, effective_n: f64, df: f64, prior_scale_r: f64) -> Result<JzsBayesFactorResult, StatsError> {
    if !t.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_t", value: t });
    }
    if !effective_n.is_finite() || effective_n <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_effective_n", value: effective_n });
    }
    if !df.is_finite() || df < 1.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_df", value: df });
    }
    if !prior_scale_r.is_finite() || prior_scale_r <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", value: prior_scale_r });
    }

    let abs_t = t.abs();
    // Scale-free, singularity-free reparameterization g = r^2 * kappa * (1 - u^2) / u^2 on u in [0, 1]:
    // - `r` cancels analytically out of the inverse-gamma mixing prior, avoiding underflow at tiny `r`.
    // - Substituting u = sqrt(1 - s) multiplies by |ds/du| = 2u, canceling the (1 - s)^(-1/2)
    //   endpoint singularity at s = 1 so the integrand is C^infinity on [0, 1] for all r > 0.
    let kappa_lik = if abs_t > 0.0 {
        let ln_ratio = abs_t.ln() - 0.5 * effective_n.ln() - prior_scale_r.ln();
        if ln_ratio >= 172.0 {
            1e150
        } else if ln_ratio <= -172.0 {
            2.0 / 3.0
        } else {
            (2.0 * ln_ratio).exp().clamp_or_lo(2.0 / 3.0, 1e150)
        }
    } else {
        2.0 / 3.0
    };
    let mut kappa_init = 2.0 / 3.0;
    let mut best_init_val = log_integrand(std::f64::consts::FRAC_1_SQRT_2, kappa_init, abs_t, effective_n, df, prior_scale_r);
    for cand in [kappa_lik, (kappa_lik * (2.0 / 3.0)).sqrt()] {
        if cand.is_finite() && cand > 0.0 {
            let v = log_integrand(std::f64::consts::FRAC_1_SQRT_2, cand, abs_t, effective_n, df, prior_scale_r);
            if v.is_finite() && v > best_init_val {
                best_init_val = v;
                kappa_init = cand;
            }
        }
    }
    let kappa = refine_scale_center(kappa_init, abs_t, effective_n, df, prior_scale_r);
    let log_max = find_log_integrand_max(kappa, abs_t, effective_n, df, prior_scale_r);
    if !log_max.is_finite() {
        return Err(StatsError::NotConverged { algorithm: "jzs_t_bayes_factor" });
    }

    let integrand = |u: f64| -> f64 {
        let lv = log_integrand(u, kappa, abs_t, effective_n, df, prior_scale_r);
        let shifted = lv - log_max;
        if !shifted.is_finite() || shifted < -745.0 { 0.0 } else { shifted.exp() }
    };

    let quad_opts = QuadOptions { abs_tol: 1e-12, rel_tol: 1e-11, max_subdivisions: 512 };
    let integral = integrate_adaptive(integrand, 0.0, 1.0, quad_opts)?;
    if !integral.is_finite() || integral <= 0.0 {
        return Err(StatsError::NotConverged { algorithm: "jzs_t_bayes_factor" });
    }

    let log_bf10 = log_max + integral.ln();
    let log10_bf10 = log_bf10 / LN_10;
    let bf10 = log_bf10.exp();
    let bf01 = (-log_bf10).exp();

    Ok(JzsBayesFactorResult { bf10, bf01, log_bf10, log10_bf10, prior_scale_r, effective_n, df })
}

fn robustness_grid_scales(selected_r: f64) -> Result<Vec<f64>, StatsError> {
    if !selected_r.is_finite() || selected_r <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", value: selected_r });
    }
    let mut scales: Vec<f64> = JZS_ROBUSTNESS_GRID_R.to_vec();
    if !scales.iter().any(|&g| (g - selected_r).abs() <= 1e-9) {
        scales.push(selected_r);
        scales.sort_by(f64::total_cmp);
    }
    Ok(scales)
}

/// Evaluate the JZS Bayes-factor robustness curve across [`JZS_ROBUSTNESS_GRID_R`] (spanning
/// `r = 0.1` to `2.0`, including `sqrt(2)/2`, `1.0`, `sqrt(2)`) plus `selected_r` if not already
/// on the grid, sorted by ascending `r`.
///
/// # Errors
/// Propagates any validation or quadrature error from [`jzs_t_bayes_factor`].
pub fn jzs_robustness_curve(t: f64, effective_n: f64, df: f64, selected_r: f64) -> Result<Vec<JzsRobustnessPoint>, StatsError> {
    let scales = robustness_grid_scales(selected_r)?;
    let mut points = Vec::with_capacity(scales.len());
    for r in scales {
        let bf = jzs_t_bayes_factor(t, effective_n, df, r)?;
        points.push(JzsRobustnessPoint { prior_scale_r: r, bf10: bf.bf10, bf01: bf.bf01, log10_bf10: bf.log10_bf10 });
    }
    Ok(points)
}

/// Evaluate each point on the JZS Bayes-factor robustness grid independently so an extreme
/// sensitivity preset failure does not suppress the selected-prior result or other valid points.
///
/// When `selected_result` is provided, it is reused directly for `selected_r`.
///
/// # Errors
/// Returns [`StatsError::InvalidParameter`] if `t`, `effective_n`, `df`, or `selected_r` fail
/// input validation.
pub fn jzs_robustness_curve_partial(
    t: f64,
    effective_n: f64,
    df: f64,
    selected_r: f64,
    selected_result: Option<JzsBayesFactorResult>,
) -> Result<Vec<JzsRobustnessPointOutcome>, StatsError> {
    if !t.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_t", value: t });
    }
    if !effective_n.is_finite() || effective_n <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_effective_n", value: effective_n });
    }
    if !df.is_finite() || df < 1.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_df", value: df });
    }
    let scales = robustness_grid_scales(selected_r)?;
    let mut outcomes = Vec::with_capacity(scales.len());
    for r in scales {
        let result = if let Some(sel) = selected_result
            && (r - selected_r).abs() <= 1e-9
        {
            Ok(sel)
        } else {
            jzs_t_bayes_factor(t, effective_n, df, r)
        };
        outcomes.push(JzsRobustnessPointOutcome { prior_scale_r: r, result });
    }
    Ok(outcomes)
}

/// Evaluate `ln(1 + q^2)` accurately from `ln(q)` without overflow or premature squaring underflow.
#[inline]
fn ln_1p_sq_from_log(ln_q: f64) -> f64 {
    if ln_q < -16.0 {
        if ln_q < -372.0 { 0.0 } else { (2.0 * ln_q).exp() }
    } else if ln_q < 345.0 {
        let q = ln_q.exp();
        (q * q).ln_1p()
    } else {
        2.0 * ln_q
    }
}

/// Evaluate `ln(integrand(g(u)) * |dg/du|) - L_0` where `g(u) = r^2 * kappa * (1 - u^2) / u^2`
/// on `u in [0, 1)`.
///
/// Evaluates `h = sqrt(u^2 + N * r^2 * kappa * s)` and `ln(u / h)` entirely in log space so
/// extreme `r` (up to `f64::MAX`) and tiny `r` (down to subnormals) never overflow intermediate
/// products before `hypot`.
fn log_integrand(u: f64, kappa: f64, abs_t: f64, effective_n: f64, df: f64, r: f64) -> f64 {
    if !(0.0..1.0).contains(&u) || u <= 0.0 {
        return f64::NEG_INFINITY;
    }
    let s = (1.0 - u) * (1.0 + u);
    if s <= 0.0 {
        return f64::NEG_INFINITY;
    }
    let ln_u = u.ln();
    let ln_s = s.ln();
    let ln_kappa = kappa.ln();
    let ln_sqrt_term = 0.5 * (effective_n.ln() + ln_s + ln_kappa) + r.ln();
    if !ln_sqrt_term.is_finite() {
        return f64::NEG_INFINITY;
    }
    let ln_h = if ln_u >= ln_sqrt_term {
        let diff = 2.0 * (ln_sqrt_term - ln_u);
        let corr = if diff < -745.0 { 0.0 } else { 0.5 * diff.exp().ln_1p() };
        ln_u + corr
    } else {
        let diff = 2.0 * (ln_u - ln_sqrt_term);
        let corr = if diff < -745.0 { 0.0 } else { 0.5 * diff.exp().ln_1p() };
        ln_sqrt_term + corr
    };
    let ln_u_over_h = ln_u - ln_h;

    let half_nu_plus_1 = 0.5 * (df + 1.0);
    let log_null_vs_alt = if abs_t == 0.0 {
        0.0
    } else {
        let ln_q0 = abs_t.ln() - 0.5 * df.ln();
        let ln_q_alt = ln_q0 + ln_u_over_h;
        half_nu_plus_1 * (ln_1p_sq_from_log(ln_q0) - ln_1p_sq_from_log(ln_q_alt))
    };

    let prior_exp = -0.5 * (u * u) / (kappa * s);
    if !prior_exp.is_finite() {
        return f64::NEG_INFINITY;
    }

    let half_ln_2pi = 0.5 * (2.0 * PI).ln();
    (std::f64::consts::LN_2 + ln_u_over_h) - 0.5 * ln_kappa - 1.5 * ln_s - half_ln_2pi + prior_exp + log_null_vs_alt
}

/// Re-center the dimensionless scale `kappa` once so the integrand mode sits near `u = 1/sqrt(2)`.
fn refine_scale_center(kappa_init: f64, abs_t: f64, effective_n: f64, df: f64, r: f64) -> f64 {
    const GRID_STEPS: usize = 32;
    let mut best_u = std::f64::consts::FRAC_1_SQRT_2;
    let mut best_val = f64::NEG_INFINITY;
    for i in 1..GRID_STEPS {
        let u = (i as f64) / (GRID_STEPS as f64);
        let val = log_integrand(u, kappa_init, abs_t, effective_n, df, r);
        if val.is_finite() && val > best_val {
            best_val = val;
            best_u = u;
        }
    }
    let s = (1.0 - best_u) * (1.0 + best_u);
    let recentered = kappa_init * s / (best_u * best_u);
    if recentered.is_finite() && recentered > 0.0 { recentered.clamp_or_lo(1e-12, 1e150) } else { kappa_init }
}

/// Locate the maximum of `log_integrand(u, kappa)` on `[0, 1)` via coarse scan + golden-section search.
fn find_log_integrand_max(kappa: f64, abs_t: f64, effective_n: f64, df: f64, r: f64) -> f64 {
    const SCAN_N: usize = 64;
    let mut best_i = SCAN_N / 2;
    let mut best_val = f64::NEG_INFINITY;
    for i in 0..SCAN_N {
        let u = (i as f64) / (SCAN_N as f64);
        let val = log_integrand(u, kappa, abs_t, effective_n, df, r);
        if val.is_finite() && val > best_val {
            best_val = val;
            best_i = i;
        }
    }
    let mut lo = if best_i > 0 { ((best_i - 1) as f64) / (SCAN_N as f64) } else { 0.0 };
    let mut hi = if best_i + 1 < SCAN_N { ((best_i + 1) as f64) / (SCAN_N as f64) } else { 1.0 - 1e-12 };

    // Golden-section maximization on [lo, hi].
    let inv_phi = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut x1 = hi - inv_phi * (hi - lo);
    let mut x2 = lo + inv_phi * (hi - lo);
    let mut f1 = log_integrand(x1, kappa, abs_t, effective_n, df, r);
    let mut f2 = log_integrand(x2, kappa, abs_t, effective_n, df, r);
    for _ in 0..32 {
        if f1 < f2 {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + inv_phi * (hi - lo);
            f2 = log_integrand(x2, kappa, abs_t, effective_n, df, r);
        } else {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - inv_phi * (hi - lo);
            f1 = log_integrand(x1, kappa, abs_t, effective_n, df, r);
        }
    }
    let mid = 0.5 * (lo + hi);
    let f_mid = log_integrand(mid, kappa, abs_t, effective_n, df, r);
    best_val.max(f1).max(f2).max(f_mid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jzs_bayes_factor_handles_tiny_and_subnormal_prior_scale_r() {
        for r in [1e-8, 1e-160, 1e-300] {
            for t in [0.0, 2.0] {
                let res = jzs_t_bayes_factor(t, 18.0, 10.0, r).unwrap();
                assert!(res.log_bf10.is_finite(), "log_bf10 must be finite for r={r:e}, t={t}");
                assert!(res.bf10.is_finite(), "bf10 must be finite for r={r:e}, t={t}");
                assert!((res.bf10 - 1.0).abs() < 1e-9, "as r -> 0, BF10 -> 1.0 (r={r:e}, t={t}, got {})", res.bf10);
            }
        }
        let oracles =
            curvebook_testkit::oracle::CaseFile::from_json_str("bayes_jzs.json", include_str!("../../tests/oracles/bayes_jzs.json")).unwrap();
        let small_df = jzs_t_bayes_factor(1.5, 2.0, 1.0, JZS_DEFAULT_PRIOR_SCALE_R).unwrap();
        let big_t = jzs_t_bayes_factor(25.0, 30.0, 29.0, JZS_DEFAULT_PRIOR_SCALE_R).unwrap();
        oracles.assert_case("jzs_small_df_and_big_t", &[("small_df_bf10", small_df.bf10.into()), ("big_t_log_bf10", big_t.log_bf10.into())]);
    }

    #[test]
    fn two_group_method_supports_jzs_bayes_factor_classifies_parametric_t_vs_other_methods() {
        let supported = [
            TwoGroupMethod::UnpairedT,
            TwoGroupMethod::PairedT,
            TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
            TwoGroupMethod::LognormalUnpairedT,
            TwoGroupMethod::RatioPairedT,
            TwoGroupMethod::OneSampleRatioT { hypothetical: 1.0 },
        ];
        for method in supported {
            assert!(two_group_method_supports_jzs_bayes_factor(method), "expected JZS support for {method:?}");
        }

        let unsupported = [
            TwoGroupMethod::WelchT,
            TwoGroupMethod::MannWhitneyU,
            TwoGroupMethod::BrunnerMunzel,
            TwoGroupMethod::WilcoxonSignedRank,
            TwoGroupMethod::KolmogorovSmirnov,
            TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 },
            TwoGroupMethod::PairedSignTest,
        ];
        for method in unsupported {
            assert!(!two_group_method_supports_jzs_bayes_factor(method), "expected no JZS support for {method:?}");
        }
    }
}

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
//!   Mathematical Psychology* 72:19–32. doi:10.1016/j.jmp.2016.01.003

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
    let r2 = prior_scale_r * prior_scale_r;
    let c_init = (r2 / 3.0).max((abs_t / effective_n.sqrt()).powi(2)).clamp_or_lo(1e-12, 1e12);
    let c = refine_scale_center(c_init, abs_t, effective_n, df, prior_scale_r);
    let log_max = find_log_integrand_max(c, abs_t, effective_n, df, prior_scale_r);
    if !log_max.is_finite() {
        return Err(StatsError::NotConverged { algorithm: "jzs_t_bayes_factor" });
    }

    let integrand = |s: f64| -> f64 {
        let lv = log_integrand(s, c, abs_t, effective_n, df, prior_scale_r);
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

/// Evaluate the JZS Bayes-factor robustness curve across [`JZS_ROBUSTNESS_GRID_R`] (spanning
/// `r = 0.1` to `2.0`, including `sqrt(2)/2`, `1.0`, `sqrt(2)`) plus `selected_r` if not already
/// on the grid, sorted by ascending `r`.
///
/// # Errors
/// Propagates any validation or quadrature error from [`jzs_t_bayes_factor`].
pub fn jzs_robustness_curve(t: f64, effective_n: f64, df: f64, selected_r: f64) -> Result<Vec<JzsRobustnessPoint>, StatsError> {
    if !selected_r.is_finite() || selected_r <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", value: selected_r });
    }
    let mut scales: Vec<f64> = JZS_ROBUSTNESS_GRID_R.to_vec();
    if !scales.iter().any(|&g| (g - selected_r).abs() <= 1e-9) {
        scales.push(selected_r);
        scales.sort_by(f64::total_cmp);
    }
    let mut points = Vec::with_capacity(scales.len());
    for r in scales {
        let bf = jzs_t_bayes_factor(t, effective_n, df, r)?;
        points.push(JzsRobustnessPoint { prior_scale_r: r, bf10: bf.bf10, bf01: bf.bf01, log10_bf10: bf.log10_bf10 });
    }
    Ok(points)
}

/// Evaluate `ln(integrand(g(s)) * dg/ds) - L_0` where `g(s) = c * s / (1 - s)` on `s in (0, 1]`.
///
/// The `(1 - s)` factor in `dg/ds = c / (1 - s)^2` cancels identically against `(1 + N g)^(-1/2)`
/// and `g^(-3/2)`, leaving a smooth finite limit at `s = 1` and super-exponential decay to `0` at
/// `s = 0`.
fn log_integrand(s: f64, c: f64, abs_t: f64, effective_n: f64, df: f64, r: f64) -> f64 {
    if s <= 0.0 || s > 1.0 {
        return f64::NEG_INFINITY;
    }
    let one_minus_s = (1.0 - s).max(0.0);
    let denom = one_minus_s + effective_n * c * s;
    if denom <= 0.0 || !denom.is_finite() {
        return f64::NEG_INFINITY;
    }

    let half_nu_plus_1 = 0.5 * (df + 1.0);
    let log_null_vs_alt = if abs_t == 0.0 {
        0.0
    } else if abs_t < 1e150 {
        let t2 = abs_t * abs_t;
        let ratio_null = t2 / df;
        let ratio_alt = (t2 * one_minus_s) / (df * denom);
        half_nu_plus_1 * (ratio_null.ln_1p() - ratio_alt.ln_1p())
    } else {
        let ln_null = 2.0 * abs_t.ln() - df.ln();
        let ln_alt = if one_minus_s == 0.0 {
            0.0
        } else {
            let scaled = abs_t * (one_minus_s / (df * denom)).sqrt();
            if scaled < 1e150 { (scaled * scaled).ln_1p() } else { 2.0 * scaled.ln() }
        };
        half_nu_plus_1 * (ln_null - ln_alt)
    };

    let prior_exp = if one_minus_s == 0.0 { 0.0 } else { -0.5 * (r * r) * one_minus_s / (c * s) };
    if !prior_exp.is_finite() {
        return f64::NEG_INFINITY;
    }

    let half_ln_2pi = 0.5 * (2.0 * PI).ln();
    -0.5 * denom.ln() - 0.5 * c.ln() - 1.5 * s.ln() + r.ln() - half_ln_2pi + prior_exp + log_null_vs_alt
}

/// Re-center the rational map scale `c` once so the integrand mode sits near `s = 0.5`.
fn refine_scale_center(c_init: f64, abs_t: f64, effective_n: f64, df: f64, r: f64) -> f64 {
    const GRID_STEPS: usize = 32;
    let mut best_s = 0.5;
    let mut best_val = f64::NEG_INFINITY;
    for i in 1..GRID_STEPS {
        let s = (i as f64) / (GRID_STEPS as f64);
        let val = log_integrand(s, c_init, abs_t, effective_n, df, r);
        if val.is_finite() && val > best_val {
            best_val = val;
            best_s = s;
        }
    }
    let recentered = c_init * best_s / (1.0 - best_s);
    if recentered.is_finite() && recentered > 0.0 { recentered.clamp_or_lo(1e-12, 1e12) } else { c_init }
}

/// Locate the maximum of `log_integrand(s, c)` on `(0, 1]` via coarse scan + golden-section search.
fn find_log_integrand_max(c: f64, abs_t: f64, effective_n: f64, df: f64, r: f64) -> f64 {
    const SCAN_N: usize = 64;
    let mut best_i = SCAN_N / 2;
    let mut best_val = f64::NEG_INFINITY;
    for i in 1..=SCAN_N {
        let s = (i as f64) / (SCAN_N as f64);
        let val = log_integrand(s, c, abs_t, effective_n, df, r);
        if val.is_finite() && val > best_val {
            best_val = val;
            best_i = i;
        }
    }
    let mut lo = if best_i > 1 { ((best_i - 1) as f64) / (SCAN_N as f64) } else { 1e-12 };
    let mut hi = if best_i < SCAN_N { ((best_i + 1) as f64) / (SCAN_N as f64) } else { 1.0 };

    // Golden-section maximization on [lo, hi].
    let inv_phi = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut x1 = hi - inv_phi * (hi - lo);
    let mut x2 = lo + inv_phi * (hi - lo);
    let mut f1 = log_integrand(x1, c, abs_t, effective_n, df, r);
    let mut f2 = log_integrand(x2, c, abs_t, effective_n, df, r);
    for _ in 0..32 {
        if f1 < f2 {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + inv_phi * (hi - lo);
            f2 = log_integrand(x2, c, abs_t, effective_n, df, r);
        } else {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - inv_phi * (hi - lo);
            f1 = log_integrand(x1, c, abs_t, effective_n, df, r);
        }
    }
    let mid = 0.5 * (lo + hi);
    let f_mid = log_integrand(mid, c, abs_t, effective_n, df, r);
    best_val.max(f1).max(f2).max(f_mid)
}

//! Lower (`P(a, x)`) and upper (`Q(a, x)`) regularized incomplete gamma functions, their natural
//! logarithms (`ln_reg_gamma_p`, `ln_reg_gamma_q`), and tail-safe quantile inverses.
//!
//! Combines three complementary representations so no region suffers subtraction cancellation or
//! slow convergence:
//! 1. Strictly positive power series for `x < a + 1`,
//! 2. Legendre's continued fraction (modified Lentz) for `x >= a + 1`,
//! 3. Temme's uniform asymptotic `erfc` expansion via the backward recursion of Gil, Segura &
//!    Temme (2007, §8.3.3) for `a >= 12` in the transition region `|eta| <= 1`
//!    (`0.3005 a <= x <= 2.357 a`).
//!
//! References:
//! - Gil, A., Segura, J., & Temme, N. M. (2007). *Numerical Methods for Special Functions*,
//!   SIAM, §8.3.3 (pp. 245-248) and §10.3 (pp. 312-317).
//! - Temme, N. M. (1979). The asymptotic expansion of the incomplete gamma functions.
//!   *SIAM Journal on Mathematical Analysis*, 10(4), 757-766.
//! - DiDonato, A. R., & Morris, A. H. (1986). Computation of the incomplete gamma function ratios
//!   and their inverse. *ACM TOMS*, 12(4), 377-393.
//! - NIST DLMF §8.7, §8.9, §8.11.

use crate::SafeClamp;
use crate::error::MathError;
use crate::ln_one_minus_exp;
use crate::roots::{LogSpaceSolveConfig, safeguarded_halley_step, solve_monotone_log_space};
use crate::special::erf::{erfc, erfcx, exp_neg_sq, norm_isf_raw};
use crate::special::gamma::{deviance_bd0, ln_gamma, stirling_err, zeta_minus_one_table};
use crate::special::work_budget::charge_math_work_step;

const TEMME_A_THRESHOLD: f64 = 12.0;
const TEMME_N: usize = 28;
/// Exact rational-derived coefficients `d_0..=d_29` in `eta / (lambda - 1) = sum_{n>=0} d_n eta^n`,
/// where `0.5 * eta^2 = lambda - 1 - ln(lambda)` (Gil, Segura & Temme 2007, §8.3.3 eqs. 8.37, 8.39).
#[rustfmt::skip]
const TEMME_D: [f64; TEMME_N + 2] = [
    1.0, -3.333_333_333_333_333e-1, 8.333_333_333_333_333e-2, -1.481_481_481_481_481_5e-2, 1.157_407_407_407_407_3e-3,
    3.527_336_860_670_194e-4, -1.787_551_440_329_218e-4, 3.919_263_178_522_438e-5, -2.185_448_510_679_992e-6, -1.854_062_210_715_16e-6,
    8.296_711_340_953_087e-7, -1.766_595_273_682_607_8e-7, 6.707_853_543_401_498e-9, 1.026_180_978_424_030_9e-8, -4.382_036_018_453_353e-9,
    9.147_699_582_236_79e-10, -2.551_419_399_494_625e-11, -5.830_772_132_550_426e-11, 2.436_194_802_066_741_5e-11, -5.027_669_280_114_175_5e-12,
    1.100_439_203_195_613_5e-13, 3.371_763_262_400_985e-13, -1.392_388_722_418_162e-13, 2.853_489_380_704_744_5e-14, -5.139_111_834_242_572e-16,
    -1.975_228_829_434_944e-15, 8.099_521_156_704_561e-16, -1.652_253_121_639_816_2e-16, 2.530_543_009_747_888_3e-18, 1.168_693_973_855_957_6e-17,
];
const MAX_GAMMA_ITERS: usize = 8192;
const MAX_GAMMA_INV_ITERS: usize = 64;
const MIN_LN_X: f64 = -740.0;
const MAX_LN_X: f64 = 709.782_712_893_384;

fn validate_gamma_args(a: f64, x: f64) -> Result<(), MathError> {
    if !a.is_finite() || a <= 0.0 {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if x.is_nan() || x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    Ok(())
}

/// Cancellation-free `ln Gamma(1 + a)` for `0 < a <= 0.05`.
fn ln_gamma_1p_small(a: f64) -> f64 {
    let zeta_m1 = zeta_minus_one_table();
    let mut poly = 0.0_f64;
    for (idx, &zm1) in zeta_m1.iter().take(11).enumerate().rev() {
        let s = idx + 2;
        let sign = if s % 2 == 0 { 1.0 } else { -1.0 };
        let c = sign * (1.0 + zm1) / (s as f64);
        poly = poly.mul_add(a, c);
    }
    (-std::f64::consts::EULER_GAMMA).mul_add(a, a * a * poly)
}

/// Cancellation-free evaluation of `ln(x^a * exp(-x) / Gamma(a))` for `a > 0, x > 0`.
fn ln_gamma_kernel(a: f64, x: f64) -> Result<f64, MathError> {
    if a >= 12.0 { Ok(-deviance_bd0(a, x) + 0.5 * (a / std::f64::consts::TAU).ln() - stirling_err(a)) } else { Ok(a * x.ln() - x - ln_gamma(a)?) }
}

/// Cancellation-free `ln P(a, x)` for small `a <= 0.05` and `x < a + 1`:
/// `P(a, x) = (x^a / Gamma(1 + a)) * (1 + a * sum_{k>=1} (-x)^k / (k! (a + k)))`.
fn ln_p_small_a_series(a: f64, x: f64) -> Result<f64, MathError> {
    // DLMF §8.7.1: for x <= 0.25 * eps * (a + 1), |a * x / (a + 1)| <= 0.25 * eps * a while
    // |a * ln(x) - ln Gamma(1 + a)| > 36 * a, so ln(1 + delta) has relative error < 0.007 * eps.
    if x <= 0.25 * f64::EPSILON * (a + 1.0) {
        return Ok((a * x.ln() - ln_gamma_1p_small(a)).min(0.0));
    }
    let mut sum = 0.0_f64;
    let mut pow_neg_x_over_fact = 1.0_f64;
    for k in 1..=MAX_GAMMA_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        pow_neg_x_over_fact *= -x / kf;
        let term = pow_neg_x_over_fact / (a + kf);
        let next = sum + term;
        if term.abs() <= 0.25 * f64::EPSILON * sum.abs().max(f64::MIN_POSITIVE) && k > 4 {
            let delta = (a * next).max(-0.999_999_999_999_999_9);
            return Ok((a * x.ln() - ln_gamma_1p_small(a) + delta.ln_1p()).min(0.0));
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "inc_gamma_small_a_series", iterations: MAX_GAMMA_ITERS })
}

fn ln_p_series(a: f64, x: f64) -> Result<f64, MathError> {
    if a <= 0.05 { ln_p_small_a_series(a, x) } else { Ok((ln_gamma_kernel(a, x)? + ln_series_sum(a, x)?).min(0.0)) }
}

/// Power series for `P(a, x) = (x^a e^{-x} / Gamma(a)) * sum_{k>=0} x^k / (a (a+1) ... (a+k))`
/// returning `ln(sum_{k>=0} x^k / (a (a+1) ... (a+k)))`.
fn ln_series_sum(a: f64, x: f64) -> Result<f64, MathError> {
    // DLMF §8.7.1: first relative correction is x / (a + 1) <= 0.25 * eps, so the normalized sum
    // rounds to 1.0 and ln(sum) = -ln(a) to full binary64 precision.
    if x <= 0.25 * f64::EPSILON * (a + 1.0) {
        return Ok(-a.ln());
    }
    let mut ap = a;
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    for _ in 0..MAX_GAMMA_ITERS {
        charge_math_work_step()?;
        ap += 1.0;
        term *= x / ap;
        let next = sum + term;
        if term <= 0.25 * f64::EPSILON * next {
            return Ok(next.ln() - a.ln());
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "inc_gamma_series", iterations: MAX_GAMMA_ITERS })
}

/// Legendre continued fraction for `Q(a, x) = (x^a e^{-x} / Gamma(a)) / CF(a, x)` on `x >= a + 1`,
/// returning `ln(1 / CF(a, x)) = -ln(CF(a, x))`.
fn ln_legendre_cf_reciprocal(a: f64, x: f64) -> Result<f64, MathError> {
    // DLMF §8.9.2: CF(a, x) = x * (1 + (1 - a)/x + O(a / x^2)); for x > 1e16 * max(a, 1)
    // (tested overflow-free as max(a, 1) < 1e-16 * x), |-ln(CF) - (-ln x)| / |-ln x| < 6e-18 << eps.
    if a.max(1.0) < 1e-16 * x {
        return Ok(-x.ln());
    }
    let tiny = 1e-300_f64;
    if x > 1e100 {
        // Equivalence transformation dividing the CF by `x`: prevents `k * (k - a)` overflow and
        // subnormal `1 / b` when `x` and `a` approach `f64::MAX`.
        let a_x = a / x;
        let mut f = ((1.0 - a_x) + 1.0 / x).max(tiny);
        let mut c = f;
        let mut d = 0.0_f64;
        for k in 1..=MAX_GAMMA_ITERS {
            charge_math_work_step()?;
            let kf = k as f64;
            let k_x = kf / x;
            let an = k_x * (a_x - k_x);
            let b = (1.0 - a_x) + (2.0 * kf + 1.0) / x;
            d = an * d + b;
            if d.abs() < tiny {
                d = tiny.copysign(d);
            }
            c = b + an / c;
            if c.abs() < tiny {
                c = tiny.copysign(c);
            }
            let d_denom = d;
            d = 1.0 / d_denom;
            let delta = c / d_denom;
            f *= delta;
            if (delta - 1.0).abs() <= 0.25 * f64::EPSILON {
                return Ok(-x.ln() - f.ln());
            }
        }
        return Err(MathError::NotConverged { algorithm: "inc_gamma_cf", iterations: MAX_GAMMA_ITERS });
    }
    let mut b = x + 1.0 - a;
    let mut f = b.max(tiny);
    let mut c = f;
    let mut d = 0.0_f64;

    for k in 1..=MAX_GAMMA_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let an = -kf * (kf - a);
        b += 2.0;
        d = an * d + b;
        if d.abs() < tiny {
            d = tiny.copysign(d);
        }
        c = b + an / c;
        if c.abs() < tiny {
            c = tiny.copysign(c);
        }
        let d_denom = d;
        d = 1.0 / d_denom;
        let delta = c / d_denom;
        f *= delta;
        if (delta - 1.0).abs() <= 0.25 * f64::EPSILON {
            return Ok(-f.ln());
        }
    }
    Err(MathError::NotConverged { algorithm: "inc_gamma_cf", iterations: MAX_GAMMA_ITERS })
}

/// Shared Sterbenz-exact `(z^2, z, corr)` evaluation for Temme's uniform asymptotic expansion
/// (Gil, Segura & Temme 2007, §8.3.3 eqs. 8.36-8.45), where `Q(a, x) = e^{-z^2}(0.5 erfcx(z) + corr)`
/// for `z >= 0` and `P(a, x) = e^{-z^2}(0.5 erfcx(-z) - corr)` for `z < 0`.
///
/// Inside `|eta| <= 1` (`deviance_bd0(a, x) <= 0.5 * a`), evaluates `S_a(eta)` via the backward
/// recursion `beta_n = ((n + 2) / a) * beta_{n+2} + d_{n+1}` (`n = 28..=0`) with zero cancellation
/// and zero internal seams across all `a >= 12`. Outside `|eta| <= 1` (reachable only via direct
/// internal `temme_uniform_pq` calls), falls back to the 3-term closed-form expansion where
/// `|mu| > 0.698` avoids small-argument cancellation.
fn temme_corr_and_z_impl(a: f64, x: f64, metered: bool) -> Result<(f64, f64, f64), MathError> {
    let dx = x - a;
    let z_sq = deviance_bd0(a, x);
    let z = z_sq.sqrt().copysign(dx);
    let eta = (2.0 * (z_sq / a)).sqrt().copysign(dx);
    let inv_a = 1.0 / a;

    let sa = if z_sq <= 0.5 * a {
        let mut betas = [0.0_f64; TEMME_N + 1];
        let mut b_next2 = 0.0_f64;
        let mut b_next1 = 0.0_f64;
        for (n, (slot, &d_next)) in betas.iter_mut().zip(TEMME_D.iter().skip(1)).enumerate().rev() {
            if metered {
                charge_math_work_step()?;
            }
            let bn = ((n + 2) as f64 * inv_a).mul_add(b_next2, d_next);
            *slot = bn;
            b_next2 = b_next1;
            b_next1 = bn;
        }
        let [_, beta_1, ..] = betas;
        let gamma_star = 1.0 + beta_1 * inv_a;
        let mut sum = 0.0_f64;
        for &bn in betas.iter().rev() {
            sum = sum.mul_add(eta, bn);
        }
        sum / gamma_star
    } else {
        let mu = dx / a;
        let inv_mu = 1.0 / mu;
        let inv_mu2 = inv_mu * inv_mu;
        let inv_mu3 = inv_mu2 * inv_mu;
        let r = x / dx;
        let inv_eta = 1.0 / eta;
        let inv_eta3 = inv_eta * inv_eta * inv_eta;
        let inv_eta5 = inv_eta3 * inv_eta * inv_eta;
        let c0 = inv_mu - inv_eta;
        let c1 = inv_eta3 - r * inv_mu2 - inv_mu / 12.0;
        let c2 = -3.0 * inv_eta5 + r * (2.0 * r + inv_mu) * inv_mu3 + r * inv_mu2 / 12.0 + inv_mu / 288.0;
        inv_a.mul_add(inv_a.mul_add(c2, c1), c0)
    };

    let corr = sa / (std::f64::consts::TAU.sqrt() * a.sqrt());
    Ok((z_sq, z, corr))
}

fn temme_corr_and_z(a: f64, x: f64) -> (f64, f64, f64) {
    temme_corr_and_z_impl(a, x, false).unwrap_or((f64::NAN, f64::NAN, f64::NAN))
}

fn temme_pq_from_corr(z_sq: f64, z: f64, corr: f64) -> (f64, f64) {
    if z >= 0.0 {
        if z <= 2.0 {
            let r_a = exp_neg_sq(z) * corr;
            let q = (0.5 * erfc(z) + r_a).clamp_or_lo(0.0, 1.0);
            let p = (0.5 * erfc(-z) - r_a).clamp_or_lo(0.0, 1.0);
            (p, q)
        } else {
            let scaled_q = (0.5 * erfcx(z) + corr).max(0.0);
            if scaled_q == 0.0 {
                return (1.0, 0.0);
            }
            let ln_q = (-z_sq + scaled_q.ln()).min(0.0);
            ((-ln_q.exp_m1()).clamp_or_lo(0.0, 1.0), ln_q.exp().clamp_or_lo(0.0, 1.0))
        }
    } else {
        let w = -z;
        if w <= 2.0 {
            let r_a = exp_neg_sq(w) * corr;
            let p = (0.5 * erfc(w) - r_a).clamp_or_lo(0.0, 1.0);
            let q = (0.5 * erfc(-w) + r_a).clamp_or_lo(0.0, 1.0);
            (p, q)
        } else {
            let scaled_p = (0.5 * erfcx(w) - corr).max(0.0);
            if scaled_p == 0.0 {
                return (0.0, 1.0);
            }
            let ln_p = (-z_sq + scaled_p.ln()).min(0.0);
            (ln_p.exp().clamp_or_lo(0.0, 1.0), (-ln_p.exp_m1()).clamp_or_lo(0.0, 1.0))
        }
    }
}

/// Temme's uniform asymptotic expansion `(P(a, x), Q(a, x))` for `a >= 12` across `|eta| <= 1`
/// (with an asymptotic fallback outside `|eta| <= 1` for direct internal callers).
pub(crate) fn temme_uniform_pq(a: f64, x: f64) -> (f64, f64) {
    let (z_sq, z, corr) = temme_corr_and_z(a, x);
    temme_pq_from_corr(z_sq, z, corr)
}

fn temme_uniform_pq_metered(a: f64, x: f64) -> Result<(f64, f64), MathError> {
    let (z_sq, z, corr) = temme_corr_and_z_impl(a, x, true)?;
    Ok(temme_pq_from_corr(z_sq, z, corr))
}

fn temme_ln_p(a: f64, x: f64) -> Result<f64, MathError> {
    let (z_sq, z, corr) = temme_corr_and_z_impl(a, x, true)?;
    if z < 0.0 {
        let scaled_p = (0.5 * erfcx(-z) - corr).max(f64::MIN_POSITIVE);
        Ok((-z_sq + scaled_p.ln()).min(0.0))
    } else {
        let scaled_q = (0.5 * erfcx(z) + corr).max(f64::MIN_POSITIVE);
        let ln_q = (-z_sq + scaled_q.ln()).min(0.0);
        Ok(ln_one_minus_exp(ln_q))
    }
}

fn temme_ln_q(a: f64, x: f64) -> Result<f64, MathError> {
    let (z_sq, z, corr) = temme_corr_and_z_impl(a, x, true)?;
    if z >= 0.0 {
        let scaled_q = (0.5 * erfcx(z) + corr).max(f64::MIN_POSITIVE);
        Ok((-z_sq + scaled_q.ln()).min(0.0))
    } else {
        let scaled_p = (0.5 * erfcx(-z) - corr).max(f64::MIN_POSITIVE);
        let ln_p = (-z_sq + scaled_p.ln()).min(0.0);
        Ok(ln_one_minus_exp(ln_p))
    }
}

/// Use Temme's §8.3.3 backward-recursion expansion for `a >= 12` and `|eta| <= 1`
/// (`deviance_bd0(a, x) <= 0.5 * a`, i.e., `0.3017 a <= x <= 2.3575 a`). Outside this domain the
/// power series (`x < 0.3017 a`) and Legendre CF (`x > 2.3575 a`) converge in `< 50` steps for
/// arbitrarily large `a`.
fn use_temme(a: f64, x: f64) -> bool {
    a >= TEMME_A_THRESHOLD && deviance_bd0(a, x) <= 0.5 * a
}

/// Lower regularized incomplete gamma function `P(a, x) = gamma(a, x) / Gamma(a)` in `[0, 1]`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0`, [`MathError::DomainError`] if `x < 0` or
/// `NaN`, or [`MathError::NotConverged`] if an expansion exceeds its iteration cap.
pub fn reg_gamma_p(a: f64, x: f64) -> Result<f64, MathError> {
    validate_gamma_args(a, x)?;
    if x == 0.0 {
        return Ok(0.0);
    }
    if x.is_infinite() {
        return Ok(1.0);
    }
    if use_temme(a, x) {
        return Ok(temme_uniform_pq_metered(a, x)?.0);
    }
    if x < a + 1.0 {
        // Exact integral/geometric upper bound (DLMF §8.7.1):
        // - For a <= 0.05: P(a, x) <= x^a / Gamma(1 + a).
        // - For a > 0.05: P(a, x) <= kernel(a, x) * (a + 1) / (a * (a + 1 - x)).
        // When ln_upper < -750, P(a, x) < 3e-326 < 0.5 * f64::MIN_SUBNORMAL -> 0.0 in f64.
        let ln_p_upper = if a <= 0.05 { a * x.ln() - ln_gamma_1p_small(a) } else { ln_gamma_kernel(a, x)? + a.ln_1p() - a.ln() - (a + 1.0 - x).ln() };
        if ln_p_upper < -750.0 {
            return Ok(0.0);
        }
        let ln_p = ln_p_series(a, x)?;
        Ok(ln_p.exp().clamp_or_lo(0.0, 1.0))
    } else {
        // Exact upper bound for x >= a + 1: Q(a, x) <= kernel(a, x) / min(x, x - a + 1).
        // When ln_q_upper < -750, Q(a, x) < 3e-326, so 1 - Q(a, x) rounds to exact 1.0 in f64.
        let kern = ln_gamma_kernel(a, x)?;
        if kern - x.min(x - a + 1.0).ln() < -750.0 {
            return Ok(1.0);
        }
        let ln_q = kern + ln_legendre_cf_reciprocal(a, x)?;
        Ok((-ln_q.min(0.0).exp_m1()).clamp_or_lo(0.0, 1.0))
    }
}

/// Upper regularized incomplete gamma function `Q(a, x) = Gamma(a, x) / Gamma(a)` in `[0, 1]`,
/// evaluated directly in the upper tail without `1.0 - P(a, x)` cancellation.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0`, [`MathError::DomainError`] if `x < 0` or
/// `NaN`, or [`MathError::NotConverged`] if an expansion exceeds its iteration cap.
pub fn reg_gamma_q(a: f64, x: f64) -> Result<f64, MathError> {
    validate_gamma_args(a, x)?;
    if x == 0.0 {
        return Ok(1.0);
    }
    if x.is_infinite() {
        return Ok(0.0);
    }
    if use_temme(a, x) {
        return Ok(temme_uniform_pq_metered(a, x)?.1);
    }
    if x >= a + 1.0 {
        let kern = ln_gamma_kernel(a, x)?;
        if kern - x.min(x - a + 1.0).ln() < -750.0 {
            return Ok(0.0);
        }
        let ln_q = kern + ln_legendre_cf_reciprocal(a, x)?;
        Ok(ln_q.exp().clamp_or_lo(0.0, 1.0))
    } else {
        let ln_p_upper = if a <= 0.05 { a * x.ln() - ln_gamma_1p_small(a) } else { ln_gamma_kernel(a, x)? + a.ln_1p() - a.ln() - (a + 1.0 - x).ln() };
        if ln_p_upper < -750.0 {
            return Ok(1.0);
        }
        let ln_p = ln_p_series(a, x)?;
        Ok((-ln_p.min(0.0).exp_m1()).clamp_or_lo(0.0, 1.0))
    }
}

/// Lower regularized incomplete gamma function `P(a, x) = gamma(a, x) / Gamma(a)` in `[0, 1]`
/// (DLMF §8.2.4).
///
/// Alias for [`reg_gamma_p`] exposed for formula and custom-DSL evaluators.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0`, [`MathError::DomainError`] if `x < 0` or
/// `NaN`, or [`MathError::NotConverged`] if an expansion exceeds its iteration cap.
pub fn igamma(a: f64, x: f64) -> Result<f64, MathError> {
    reg_gamma_p(a, x)
}

/// Upper regularized incomplete gamma function `Q(a, x) = Gamma(a, x) / Gamma(a)` in `[0, 1]`
/// (DLMF §8.2.4).
///
/// Alias for [`reg_gamma_q`] exposed for formula and custom-DSL evaluators.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0`, [`MathError::DomainError`] if `x < 0` or
/// `NaN`, or [`MathError::NotConverged`] if an expansion exceeds its iteration cap.
pub fn igammac(a: f64, x: f64) -> Result<f64, MathError> {
    reg_gamma_q(a, x)
}

/// Natural logarithm of the lower regularized incomplete gamma `ln P(a, x)`, remaining finite even
/// when `P(a, x)` underflows `f64` for very small `x` or huge `a`.
///
/// # Errors
/// Returns an error on invalid `a` or `x`.
pub fn ln_reg_gamma_p(a: f64, x: f64) -> Result<f64, MathError> {
    validate_gamma_args(a, x)?;
    if x == 0.0 {
        return Ok(f64::NEG_INFINITY);
    }
    if x.is_infinite() {
        return Ok(0.0);
    }
    if use_temme(a, x) {
        return temme_ln_p(a, x);
    }
    if x < a + 1.0 {
        ln_p_series(a, x)
    } else {
        let ln_q = ln_gamma_kernel(a, x)? + ln_legendre_cf_reciprocal(a, x)?;
        Ok(ln_one_minus_exp(ln_q))
    }
}

/// Natural logarithm of the upper regularized incomplete gamma `ln Q(a, x)`, remaining finite and
/// accurate far past `f64` probability underflow (`x >> a`).
///
/// # Errors
/// Returns an error on invalid `a` or `x`.
pub fn ln_reg_gamma_q(a: f64, x: f64) -> Result<f64, MathError> {
    validate_gamma_args(a, x)?;
    if x == 0.0 {
        return Ok(0.0);
    }
    if x.is_infinite() {
        return Ok(f64::NEG_INFINITY);
    }
    if use_temme(a, x) {
        return temme_ln_q(a, x);
    }
    if x >= a + 1.0 {
        Ok((ln_gamma_kernel(a, x)? + ln_legendre_cf_reciprocal(a, x)?).min(0.0))
    } else {
        let ln_p = ln_p_series(a, x)?;
        Ok(ln_one_minus_exp(ln_p))
    }
}

/// Solve `P(a, x) = p` for `x >= 0` given `a > 0` and `p in [0, 1]`.
///
/// # Errors
/// Returns an error if `a <= 0` or `p` is outside `[0, 1]`.
pub fn reg_gamma_p_inv(a: f64, p: f64) -> Result<f64, MathError> {
    if !a.is_finite() || a <= 0.0 {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return Err(MathError::DomainError { name: "p", value: p });
    }
    invert_reg_gamma_pair(a, p, 1.0 - p)
}

/// Solve `Q(a, x) = q` for `x >= 0` directly from upper-tail probability `q in [0, 1]` without
/// `1.0 - q` subtraction cancellation.
///
/// # Errors
/// Returns an error if `a <= 0` or `q` is outside `[0, 1]`.
pub fn reg_gamma_q_inv(a: f64, q: f64) -> Result<f64, MathError> {
    if !a.is_finite() || a <= 0.0 {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !q.is_finite() || !(0.0..=1.0).contains(&q) {
        return Err(MathError::DomainError { name: "q", value: q });
    }
    invert_reg_gamma_pair(a, 1.0 - q, q)
}

#[derive(Clone, Copy)]
enum GammaTarget {
    LowerProb(f64),
    UpperProb(f64),
    DeepLowerLn(f64),
    DeepUpperLn(f64),
}

impl GammaTarget {
    fn is_increasing(self) -> bool {
        matches!(self, Self::LowerProb(_) | Self::DeepLowerLn(_))
    }

    fn is_root_below_one(self, f_at_one: f64) -> bool {
        if self.is_increasing() { f_at_one > 0.0 } else { f_at_one < 0.0 }
    }

    fn is_below_root(self, fx: f64) -> bool {
        if self.is_increasing() { fx < 0.0 } else { fx > 0.0 }
    }
}

fn eval_gamma_objective(a: f64, x: f64, target: GammaTarget) -> Result<(f64, f64, f64), MathError> {
    let ln_k = ln_gamma_kernel(a, x)?;
    match target {
        GammaTarget::LowerProb(p) => Ok((reg_gamma_p(a, x)? - p, ln_k.exp(), a - x)),
        GammaTarget::UpperProb(q) => Ok((reg_gamma_q(a, x)? - q, -ln_k.exp(), a - x)),
        GammaTarget::DeepLowerLn(target_ln) => {
            let ln_p = ln_reg_gamma_p(a, x)?;
            let df_du = if ln_p.is_finite() { (ln_k - ln_p).exp() } else { 0.0 };
            Ok((ln_p - target_ln, df_du, a - x - df_du))
        }
        GammaTarget::DeepUpperLn(target_ln) => {
            let ln_q = ln_reg_gamma_q(a, x)?;
            let df_du = if ln_q.is_finite() { -(ln_k - ln_q).exp() } else { 0.0 };
            Ok((ln_q - target_ln, df_du, a - x - df_du))
        }
    }
}

/// Invert `0.5 * eta^2 = lambda - 1 - ln(lambda)` directly in `u = ln(lambda)` (with
/// `sign(u) == sign(eta)`). Because `e^u - 1 - u` is strictly convex on `R`, Newton iteration in
/// `u` converges globally and can never produce negative `lambda = e^u`.
fn temme_eta_to_ln_lambda(eta: f64) -> f64 {
    if eta.abs() < 0.05 {
        // Exact rational Maclaurin series of `ln(lambda(eta))` around `eta = 0`.
        #[rustfmt::skip]
        const U_COEFFS: [f64; 10] = [
            0.0, 1.0, -1.0 / 6.0, 1.0 / 36.0, -1.0 / 270.0,
            1.0 / 4320.0, 1.0 / 17_010.0, -139.0 / 5_443_200.0, 1.0 / 204_120.0, -571.0 / 2_351_462_400.0,
        ];
        return U_COEFFS.iter().rev().fold(0.0_f64, |s, &c| s.mul_add(eta, c));
    }
    let rhs = 0.5 * eta * eta;
    let mut u = if eta > 0.0 {
        if eta < 1.0 {
            eta * (1.0 - eta / 6.0)
        } else {
            let r1 = rhs + 1.0;
            (r1 + r1.ln()).ln()
        }
    } else if eta > -1.0 {
        eta * (1.0 - eta / 6.0)
    } else {
        -(rhs + 1.0)
    };
    for _ in 0..16 {
        let em1 = u.exp_m1();
        if !em1.is_finite() || em1 == 0.0 {
            break;
        }
        let fu = em1 - u - rhs;
        if fu.abs() <= 2.0 * f64::EPSILON * rhs.max(1.0) {
            break;
        }
        let step = fu / em1;
        u -= step;
        if step.abs() <= 2.0 * f64::EPSILON * u.abs().max(1.0) {
            break;
        }
    }
    u
}

/// Evaluate `(eps_1, eps_2, eps_3)` in Temme's asymptotic gamma inversion
/// `eta = eta_0 + eps_1 / a + eps_2 / a^2 + eps_3 / a^3` (Gil, Segura & Temme 2007, §10.3
/// eqs. 10.27, 10.31-10.34, 10.39).
fn temme_inv_gamma_eps(eta0: f64) -> (f64, f64, f64) {
    if eta0.abs() < 0.12 {
        #[rustfmt::skip]
        const E1_COEFFS: [f64; 8] = [
            -1.0 / 3.0, 1.0 / 36.0, 1.0 / 1620.0, -7.0 / 6480.0,
            5.0 / 18_144.0, -11.0 / 382_725.0, -101.0 / 16_329_600.0, 37.0 / 9_797_760.0,
        ];
        #[rustfmt::skip]
        const E2_COEFFS: [f64; 7] = [
            -7.0 / 405.0, -7.0 / 2592.0, 533.0 / 204_120.0, -1579.0 / 2_099_520.0,
            109.0 / 1_749_600.0, 10_217.0 / 251_942_400.0, -9_281_803.0 / 436_490_208_000.0,
        ];
        #[rustfmt::skip]
        const E3_COEFFS: [f64; 6] = [
            449.0 / 102_060.0, -63_149.0 / 20_995_200.0, 29_233.0 / 36_741_600.0,
            346_793.0 / 5_290_790_400.0, -18_442_139.0 / 130_947_062_400.0, 14_408_797.0 / 246_903_552_000.0,
        ];
        let horner = |cs: &[f64]| cs.iter().rev().fold(0.0_f64, |s, &c| s.mul_add(eta0, c));
        return (horner(&E1_COEFFS), horner(&E2_COEFFS), horner(&E3_COEFFS));
    }

    let u0 = temme_eta_to_ln_lambda(eta0);
    let lam0 = if u0 > -745.0 { u0.exp() } else { 0.0 };
    let f = eta0 / u0.exp_m1();
    let inv_eta = 1.0 / eta0;
    // Use `1 - lam0 * f^2 == 1 - f^2 - eta0 * f` to eliminate catastrophic cancellation as eta0 -> -inf.
    let lf2 = lam0 * f * f;
    let g1 = (1.0 - lf2) * inv_eta;
    let g2 = -(lf2 * (f + 2.0 * g1) + g1) * inv_eta;
    let e1 = f.ln() * inv_eta;
    let e1p = (g1 - e1) * inv_eta;
    let e1pp = (g2 - 2.0 * e1p) * inv_eta;
    let e2 = (g1 * e1 + e1p - 0.5 * e1 * e1 - 1.0 / 12.0) * inv_eta;
    let e2p = (g2 * e1 + (g1 - e1) * e1p + e1pp - e2) * inv_eta;
    let e3 = (g1 * e2 + 0.5 * g2 * e1 * e1 + e2p - 0.5 * e1p * e1p - e1 * e2) * inv_eta;
    (e1, e2, e3)
}

fn initial_gamma_quantile_guess_ln(a: f64, p: f64, q: f64) -> Result<f64, MathError> {
    // Temme asymptotic inversion (Gil, Segura & Temme 2007, §10.3) for `a >= 2`: delivers
    // >= 4 significant digits at `a = 2` and >= 7-12 digits for `a >= 10` uniformly across
    // central and deep-tail probabilities, cutting Halley polish to 1-2 iterations.
    if a >= 2.0 {
        let z = if q <= p { norm_isf_raw(q)? } else { -norm_isf_raw(p)? };
        if z.is_finite() {
            let eta0 = z / a.sqrt();
            let (e1, e2, e3) = temme_inv_gamma_eps(eta0);
            let inv_a = 1.0 / a;
            let eta = inv_a.mul_add(inv_a.mul_add(inv_a.mul_add(e3, e2), e1), eta0);
            let u = temme_eta_to_ln_lambda(eta);
            if u.is_finite() {
                return Ok((a.ln() + u).max(MIN_LN_X));
            }
        }
    }

    let ln_p = if p <= 0.5 { p.ln() } else { (-q).ln_1p() };
    let ln_q = if q <= 0.5 { q.ln() } else { (-p).ln_1p() };
    let lg_a1 = ln_gamma(a + 1.0)?;
    let u_small = (ln_p + lg_a1) / a;

    // Small-x asymptotic: P(a, x) ~ x^a / Gamma(a + 1).
    if u_small < (0.35 * (a + 1.0)).ln() {
        if u_small > -40.0 {
            let x_small = u_small.exp();
            return Ok(u_small + (x_small / (a + 1.0)).ln_1p());
        }
        return Ok(u_small);
    }
    // Large-x asymptotic when a <= 1.2 and q is very small: Q(a, x) ~ x^{a-1} e^{-x} / Gamma(a).
    if a <= 1.2 && q < 1e-3 {
        let lg_a = lg_a1 - a.ln();
        let u = -ln_q - lg_a;
        let x0 = (u + (a - 1.0) * u.max(1.0).ln()).max(1e-12);
        return Ok(x0.ln());
    }
    // Wilson-Hilferty cube-root normal approximation using tail-safe z.
    let z = if q <= p { norm_isf_raw(q)? } else { -norm_isf_raw(p)? };
    let w = 1.0 - 1.0 / (9.0 * a) + z / (3.0 * a.sqrt());
    if w > 0.15 {
        return Ok((a.ln() + 3.0 * w.ln()).max(MIN_LN_X));
    }
    if p <= q {
        Ok(u_small)
    } else {
        let lg_a = lg_a1 - a.ln();
        let u = (-ln_q - lg_a).max(1.0);
        Ok((a + u + (a - 1.0) * u.ln()).ln())
    }
}

fn invert_reg_gamma_pair(a: f64, p: f64, q: f64) -> Result<f64, MathError> {
    if p == 0.0 {
        return Ok(0.0);
    }
    if q == 0.0 {
        return Ok(f64::INFINITY);
    }
    let target = if p < 1e-8 {
        GammaTarget::DeepLowerLn(p.ln())
    } else if q < 1e-8 {
        GammaTarget::DeepUpperLn(q.ln())
    } else if q < p {
        GammaTarget::UpperProb(q)
    } else {
        GammaTarget::LowerProb(p)
    };

    let u_guess = initial_gamma_quantile_guess_ln(a, p, q)?;
    let (f1, _, _) = eval_gamma_objective(a, 1.0, target)?;
    if f1 == 0.0 {
        return Ok(1.0);
    }
    if target.is_root_below_one(f1) { solve_gamma_log_space(a, u_guess, target) } else { solve_gamma_lin_space(a, u_guess, target) }
}

fn solve_gamma_log_space(a: f64, u_guess: f64, target: GammaTarget) -> Result<f64, MathError> {
    solve_monotone_log_space(
        LogSpaceSolveConfig {
            w_lo: MIN_LN_X,
            w_hi: 0.0,
            t_top: 1.0,
            w_guess: u_guess,
            max_iters: MAX_GAMMA_INV_ITERS,
            algorithm: "solve_gamma_log_space",
        },
        |x| eval_gamma_objective(a, x, target),
        |fx| target.is_below_root(fx),
    )
}

fn solve_gamma_lin_space(a: f64, u_guess: f64, target: GammaTarget) -> Result<f64, MathError> {
    let x_guess = if u_guess.is_finite() && u_guess > 0.0 && u_guess < MAX_LN_X {
        let xg = u_guess.exp();
        if xg.is_finite() { xg } else { a.clamp_or_lo(2.0, f64::MAX) }
    } else if u_guess.is_finite() && u_guess >= MAX_LN_X {
        a.clamp_or_lo(2.0, f64::MAX)
    } else {
        2.0
    };
    let mut lo = 1.0_f64;
    let mut hi = (x_guess * 2.0).clamp_or_lo(2.0, f64::MAX);
    let mut bracketed = false;

    for _ in 0..MAX_GAMMA_INV_ITERS {
        charge_math_work_step()?;
        let (f_hi, _, _) = eval_gamma_objective(a, hi, target)?;
        if f_hi == 0.0 {
            return Ok(hi);
        }
        if !target.is_below_root(f_hi) {
            bracketed = true;
            break;
        }
        lo = hi;
        if hi >= f64::MAX {
            break;
        }
        hi = if hi <= f64::MAX / 4.0 { hi * 4.0 } else { f64::MAX };
    }
    if !bracketed {
        return Err(MathError::NotConverged { algorithm: "solve_gamma_lin_space", iterations: MAX_GAMMA_INV_ITERS });
    }

    let mut x = if x_guess > lo && x_guess < hi { x_guess } else { lo + 0.5 * (hi - lo) };
    for _ in 0..MAX_GAMMA_INV_ITERS {
        charge_math_work_step()?;
        let (fx, df_du, d2_du) = eval_gamma_objective(a, x, target)?;
        if fx == 0.0 {
            return Ok(x);
        }
        if target.is_below_root(fx) {
            lo = lo.max(x);
        } else {
            hi = hi.min(x);
        }
        if (hi - lo) <= 2.0 * f64::EPSILON * x.max(1.0) {
            return Ok(lo + 0.5 * (hi - lo));
        }
        let df_dx = df_du / x;
        let d2_dx = (d2_du - 1.0) / x;
        let mut next = safeguarded_halley_step(x, fx, df_dx, d2_dx, lo, hi);
        let used_halley = next > lo && next < hi;
        if !used_halley {
            next = lo + 0.5 * (hi - lo);
            if next <= lo || next >= hi {
                return Ok(next);
            }
        } else if (next - x).abs() <= 1.5 * f64::EPSILON * next.max(1.0) {
            return Ok(next);
        }
        x = next;
    }

    Err(MathError::NotConverged { algorithm: "solve_gamma_lin_space", iterations: MAX_GAMMA_INV_ITERS })
}

#[cfg(test)]
mod tests {
    use super::{
        initial_gamma_quantile_guess_ln, ln_gamma_1p_small, ln_reg_gamma_p, ln_reg_gamma_q, reg_gamma_p, reg_gamma_p_inv, reg_gamma_q,
        reg_gamma_q_inv, temme_uniform_pq,
    };
    use crate::special::gamma::ln_gamma;

    #[test]
    fn exponential_and_half_integer_analytical_identities() {
        // For a = 1: P(1, x) = 1 - e^{-x}, Q(1, x) = e^{-x}.
        for &x in &[1e-10, 0.25, 1.0, 5.0, 50.0, 500.0] {
            let q = reg_gamma_q(1.0, x).unwrap();
            let expected = (-x).exp();
            assert!((q - expected).abs() <= 2e-15 * expected, "x={x}: {q} vs {expected}");
            let lq = ln_reg_gamma_q(1.0, x).unwrap();
            assert!((lq - (-x)).abs() <= 2e-14 * x);
        }
        // For a = 0.5: Q(0.5, x) = erfc(sqrt(x)).
        for &x in &[0.01, 0.5, 2.0, 20.0] {
            let q = reg_gamma_q(0.5, x).unwrap();
            let expected = crate::special::erf::erfc(x.sqrt());
            assert!((q - expected).abs() <= 5e-15 * expected.max(1e-300));
        }
    }

    #[test]
    fn temme_matches_series_and_cf_across_seam_and_ramanujan_at_x_eq_a() {
        // Compare Temme directly against the independent Legendre CF at a = 4095, x = 4120.
        let (p_temme, q_temme) = temme_uniform_pq(4095.0, 4120.0);
        let ln_q_cf = super::ln_gamma_kernel(4095.0, 4120.0).unwrap() + super::ln_legendre_cf_reciprocal(4095.0, 4120.0).unwrap();
        let q_cf = ln_q_cf.exp();
        let p_cf = -ln_q_cf.exp_m1();
        assert!((q_temme - q_cf).abs() < 1e-14, "q_temme={q_temme} vs q_cf={q_cf}");
        assert!((p_temme - p_cf).abs() < 1e-14, "p_temme={p_temme} vs p_cf={p_cf}");

        // Ramanujan DLMF 8.11.12 at x = a = 1e6: Q(a, a) = 0.5 - (1/sqrt(2 pi a))*(1/3 + 1/(540 a)).
        let a = 1e6;
        let q_diag = reg_gamma_q(a, a).unwrap();
        let ramanujan = 0.5 - (1.0 / (std::f64::consts::TAU.sqrt() * a.sqrt())) * (1.0 / 3.0 + 1.0 / (540.0 * a));
        assert!((q_diag - ramanujan).abs() < 1e-15, "q_diag={q_diag} vs {ramanujan}");

        // With the single §8.3.3 backward-recursion power series for `S_a(eta)`, the old `|eta| = 0.02`
        // piecewise branch boundary is completely gone: `corr` is smooth to `< 1e-15` across `eta = 0.02`
        // and `eta = 0.0` (strictly tighter than the legacy `1e-13` seam bound).
        let a_seam = 4096.0_f64;
        let mu_seam = 0.020_133_554_963_707_46_f64;
        let (_, z_below, corr_below) = super::temme_corr_and_z(a_seam, a_seam * (1.0 + mu_seam * (1.0 - 1e-12)));
        let (_, z_above, corr_above) = super::temme_corr_and_z(a_seam, a_seam * (1.0 + mu_seam * (1.0 + 1e-12)));
        let eta_below = z_below * (2.0 / a_seam).sqrt();
        let eta_above = z_above * (2.0 / a_seam).sqrt();
        assert!(eta_below < 0.02 && eta_above >= 0.02, "points must straddle eta=0.02: {eta_below} / {eta_above}");
        assert!((corr_above - corr_below).abs() < 1e-15, "Temme discontinuity near eta=0.02: {corr_below} vs {corr_above}");

        let (_, _, corr_neg) = super::temme_corr_and_z(a_seam, a_seam * (1.0 - 1e-12));
        let (_, _, corr_zero) = super::temme_corr_and_z(a_seam, a_seam);
        let (_, _, corr_pos) = super::temme_corr_and_z(a_seam, a_seam * (1.0 + 1e-12));
        assert!((corr_pos - corr_zero).abs() < 1e-15 && (corr_zero - corr_neg).abs() < 1e-15);
    }

    #[test]
    fn temme_backward_recursion_seam_continuity_and_accuracy_across_a_and_eta() {
        // 1. Exact integer-a analytical oracles at a = 12 and a = 20 across |eta| <= 1:
        //    Q(n, x) = e^{-x} sum_{k=0}^{n-1} x^k/k! (lam >= 1), P(n, x) = e^{-x} sum_{k>=n} x^k/k! (lam < 1).
        for &a_int in &[12_u32, 20_u32] {
            let a = f64::from(a_int);
            for &lam in &[0.31_f64, 0.5, 0.99, 1.0, 1.01, 1.5, 2.35] {
                let x = a * lam;
                if lam >= 1.0 {
                    let mut term = 1.0_f64;
                    let mut sum = 1.0_f64;
                    for k in 1..a_int {
                        term *= x / f64::from(k);
                        sum += term;
                    }
                    let q_exact = (-x).exp() * sum;
                    let q = reg_gamma_q(a, x).unwrap();
                    assert!((q - q_exact).abs() <= 1e-14 * q_exact, "a={a_int}, lam={lam}: q={q} vs {q_exact}");
                } else {
                    let mut term = 1.0_f64;
                    for k in 1..=a_int {
                        term *= x / f64::from(k);
                    }
                    let mut sum = term;
                    for k in (a_int + 1)..(a_int + 200) {
                        term *= x / f64::from(k);
                        sum += term;
                        if term <= 0.25 * f64::EPSILON * sum {
                            break;
                        }
                    }
                    let p_exact = (-x).exp() * sum;
                    let p = reg_gamma_p(a, x).unwrap();
                    assert!((p - p_exact).abs() <= 1e-14 * p_exact, "a={a_int}, lam={lam}: p={p} vs {p_exact}");
                }
            }
        }

        // 2. Accuracy < 1e-14 vs independent power series (x < a + 1) and Legendre CF (x >= a + 1)
        //    across a in [12, 4096] and |eta| <= 1 for both linear and log-space evaluators.
        for &a in &[12.0_f64, 15.0, 20.0, 50.0, 200.0, 1000.0, 4096.0] {
            for &lam in &[0.31_f64, 0.5, 0.99, 1.0, 1.01, 1.5, 2.3] {
                let x = a * lam;
                assert!(super::use_temme(a, x), "expected Temme for a={a}, lam={lam}");
                let p = reg_gamma_p(a, x).unwrap();
                let q = reg_gamma_q(a, x).unwrap();
                let ln_p = ln_reg_gamma_p(a, x).unwrap();
                let ln_q = ln_reg_gamma_q(a, x).unwrap();
                assert!((p + q - 1.0).abs() <= 4.0 * f64::EPSILON, "P + Q != 1 at a={a}, lam={lam}");
                if x < a + 1.0 {
                    let ln_p_ref = super::ln_p_series(a, x).unwrap();
                    let p_ref = ln_p_ref.exp();
                    let p_tol = (1e-14 + 4.0 * f64::EPSILON * ln_p_ref.abs()) * p_ref.max(1e-300);
                    assert!((p - p_ref).abs() <= p_tol, "P mismatch at a={a}, lam={lam}: {p} vs {p_ref}");
                    assert!((ln_p - ln_p_ref).abs() <= 1e-14 * ln_p_ref.abs().max(1.0), "ln_P mismatch at a={a}, lam={lam}: {ln_p} vs {ln_p_ref}");
                } else {
                    let ln_q_ref = super::ln_gamma_kernel(a, x).unwrap() + super::ln_legendre_cf_reciprocal(a, x).unwrap();
                    let q_ref = ln_q_ref.exp();
                    let q_tol = (1e-14 + 4.0 * f64::EPSILON * ln_q_ref.abs()) * q_ref.max(1e-300);
                    assert!((q - q_ref).abs() <= q_tol, "Q mismatch at a={a}, lam={lam}: {q} vs {q_ref}");
                    assert!((ln_q - ln_q_ref).abs() <= 1e-14 * ln_q_ref.abs().max(1.0), "ln_Q mismatch at a={a}, lam={lam}: {ln_q} vs {ln_q_ref}");
                }
            }
        }

        // 3. Seam continuity at a = 12.0 (series/CF below vs Temme at/above).
        let a_lo = 12.0 - 1e-11;
        let a_hi = 12.0;
        for &lam in &[0.35_f64, 0.7, 1.0, 1.5, 2.3] {
            let x = 12.0 * lam;
            assert!(!super::use_temme(a_lo, x) && super::use_temme(a_hi, x));
            let p_lo = reg_gamma_p(a_lo, x).unwrap();
            let p_hi = reg_gamma_p(a_hi, x).unwrap();
            let q_lo = reg_gamma_q(a_lo, x).unwrap();
            let q_hi = reg_gamma_q(a_hi, x).unwrap();
            assert!((p_hi - p_lo).abs() < 1e-10, "a=12 seam jump in P at lam={lam}: {p_lo} vs {p_hi}");
            assert!((q_hi - q_lo).abs() < 1e-10, "a=12 seam jump in Q at lam={lam}: {q_lo} vs {q_hi}");
            // Exact direct comparison at a = 12.0 itself against independent series/CF:
            let ln_ref = if x < a_hi + 1.0 {
                super::ln_p_series(a_hi, x).unwrap()
            } else {
                super::ln_gamma_kernel(a_hi, x).unwrap() + super::ln_legendre_cf_reciprocal(a_hi, x).unwrap()
            };
            let ln_temme = if x < a_hi + 1.0 { ln_reg_gamma_p(a_hi, x).unwrap() } else { ln_reg_gamma_q(a_hi, x).unwrap() };
            assert!((ln_temme - ln_ref).abs() < 1e-14 * ln_ref.abs().max(1.0), "a=12 exact seam at lam={lam}: {ln_temme} vs {ln_ref}");
        }

        // 4. Seam continuity across |eta| = 1.0 (exact roots of lambda - 1 - ln(lambda) = 0.5).
        let lam_neg_seam = super::temme_eta_to_ln_lambda(-1.0).exp();
        let lam_pos_seam = super::temme_eta_to_ln_lambda(1.0).exp();
        for &a in &[12.0_f64, 50.0, 1000.0] {
            let x_out_lo = a * (lam_neg_seam * (1.0 - 1e-12));
            let x_in_lo = a * (lam_neg_seam * (1.0 + 1e-12));
            assert!(!super::use_temme(a, x_out_lo) && super::use_temme(a, x_in_lo));
            let lp_out = ln_reg_gamma_p(a, x_out_lo).unwrap();
            let lp_in = ln_reg_gamma_p(a, x_in_lo).unwrap();
            assert!((lp_in - lp_out).abs() < 1e-8 * a, "eta=-1 seam at a={a}: {lp_out} vs {lp_in}");
            // Exact match at x_in_lo vs direct series:
            let lp_series = super::ln_p_series(a, x_in_lo).unwrap();
            assert!((lp_in - lp_series).abs() <= 1e-14 * lp_series.abs().max(1.0), "eta=-1 exact at a={a}: {lp_in} vs {lp_series}");

            let x_in_hi = a * (lam_pos_seam * (1.0 - 1e-12));
            let x_out_hi = a * (lam_pos_seam * (1.0 + 1e-12));
            assert!(super::use_temme(a, x_in_hi) && !super::use_temme(a, x_out_hi));
            let lq_in = ln_reg_gamma_q(a, x_in_hi).unwrap();
            let lq_out = ln_reg_gamma_q(a, x_out_hi).unwrap();
            assert!((lq_in - lq_out).abs() < 1e-8 * a, "eta=+1 seam at a={a}: {lq_in} vs {lq_out}");
            let lq_cf = super::ln_gamma_kernel(a, x_in_hi).unwrap() + super::ln_legendre_cf_reciprocal(a, x_in_hi).unwrap();
            assert!((lq_in - lq_cf).abs() <= 1e-14 * lq_cf.abs().max(1.0), "eta=+1 exact at a={a}: {lq_in} vs {lq_cf}");
        }

        // 5. Huge a in [1e6, 1e300]: overflow-free `TAU.sqrt() * a.sqrt()` and `2 * (z_sq / a)`,
        //    plus Ramanujan DLMF 8.11.12 at x = a.
        for &a in &[1e6_f64, 1e12, 1e150, 1e300] {
            let p = reg_gamma_p(a, a).unwrap();
            let q = reg_gamma_q(a, a).unwrap();
            let ramanujan_q = 0.5 - (1.0 / (std::f64::consts::TAU.sqrt() * a.sqrt())) * (1.0 / 3.0 + 1.0 / (540.0 * a));
            assert!((q - ramanujan_q).abs() < 1e-15, "Ramanujan at a={a:e}: q={q} vs {ramanujan_q}");
            assert!((p + q - 1.0).abs() <= 2.0 * f64::EPSILON);
            assert!(ln_reg_gamma_p(a, 0.5 * a).unwrap().is_finite());
            assert!(ln_reg_gamma_q(a, 1.5 * a).unwrap().is_finite());
        }

        // 6. Direct `temme_uniform_pq` fallback outside `|eta| <= 1` (used by `noncentral.rs`).
        let (p_far_hi, q_far_hi) = temme_uniform_pq(5000.0, 15_000.0);
        assert!(p_far_hi.is_finite() && q_far_hi.is_finite() && (p_far_hi - 1.0).abs() < 1e-12 && q_far_hi < 1e-100);
        let (p_far_lo, q_far_lo) = temme_uniform_pq(5000.0, 1000.0);
        assert!(p_far_lo.is_finite() && q_far_lo.is_finite() && p_far_lo < 1e-100 && (q_far_lo - 1.0).abs() < 1e-12);
    }

    #[test]
    fn temme_o1_work_budget_at_a_500_x_500() {
        use crate::special::work_budget::with_math_work_budget;
        let expected = super::TEMME_N + 1;
        for &(a, x) in &[(12.0_f64, 12.0_f64), (500.0, 500.0), (1e6, 1e6)] {
            for &(name, f) in &[
                ("reg_gamma_p", reg_gamma_p as fn(f64, f64) -> Result<f64, _>),
                ("reg_gamma_q", reg_gamma_q as fn(f64, f64) -> Result<f64, _>),
                ("ln_reg_gamma_p", ln_reg_gamma_p as fn(f64, f64) -> Result<f64, _>),
            ] {
                let (res, work, exc) = with_math_work_budget(100, || f(a, x));
                assert!(!exc && res.is_ok() && work == expected, "{name}({a}, {x}): work={work}, expected={expected}");
            }
        }
    }

    #[test]
    fn temme_asymptotic_quantile_guess_accuracy_across_scales_and_tails() {
        // oracle: Gil, Segura & Temme (2007), §10.3.4 eq. (10.44), p. 317 (a = 2, q = 0.1 => x = 3.889486).
        let u_book = initial_gamma_quantile_guess_ln(2.0, 0.9, 0.1).unwrap();
        let x_book = u_book.exp();
        assert!((x_book - 3.889_486).abs() < 1e-5, "GST eq. (10.44) at a=2, q=0.1: got {x_book}");

        // Uniform accuracy across a in [2, 1e6] and central + deep upper/lower tails.
        for &a in &[2.0_f64, 10.0, 100.0, 1000.0, 1e6] {
            let tol = if a < 5.0 {
                5e-3
            } else if a < 50.0 {
                5e-6
            } else {
                1e-8
            };
            for &q in &[1e-100_f64, 1e-12, 1e-4, 0.05, 0.5, 0.99] {
                let x_true = reg_gamma_q_inv(a, q).unwrap();
                let u_guess = initial_gamma_quantile_guess_ln(a, 1.0 - q, q).unwrap();
                let err = (u_guess - x_true.ln()).abs();
                assert!(err < tol, "a={a}, q={q}: u_guess={u_guess} vs ln(x)={} (err={err:.2e} >= {tol:.2e})", x_true.ln());
            }
            for &p in &[1e-100_f64, 1e-12, 1e-4] {
                let x_true = reg_gamma_p_inv(a, p).unwrap();
                let u_guess = initial_gamma_quantile_guess_ln(a, p, 1.0 - p).unwrap();
                let err = (u_guess - x_true.ln()).abs();
                assert!(err < tol, "a={a}, p={p}: u_guess={u_guess} vs ln(x)={} (err={err:.2e} >= {tol:.2e})", x_true.ln());
            }
        }

        // Smoothness across the |eta0| = 0.12 Taylor/closed-form crossover and |eta| = 0.05 u(eta) crossover.
        for &eta0 in &[-0.12_f64, 0.12_f64] {
            let (e1_in, e2_in, e3_in) = super::temme_inv_gamma_eps(eta0 * (1.0 - 1e-12));
            let (e1_out, e2_out, e3_out) = super::temme_inv_gamma_eps(eta0 * (1.0 + 1e-12));
            assert!((e1_in - e1_out).abs() < 1e-12, "e1 crossover at {eta0}: {e1_in} vs {e1_out}");
            assert!((e2_in - e2_out).abs() < 1e-10, "e2 crossover at {eta0}: {e2_in} vs {e2_out}");
            assert!((e3_in - e3_out).abs() < 1e-8, "e3 crossover at {eta0}: {e3_in} vs {e3_out}");
        }
        for &eta in &[-0.05_f64, 0.05_f64] {
            let u_in = super::temme_eta_to_ln_lambda(eta * (1.0 - 1e-12));
            let u_out = super::temme_eta_to_ln_lambda(eta * (1.0 + 1e-12));
            assert!((u_in - u_out).abs() < 1e-11, "u(eta) crossover at {eta}: {u_in} vs {u_out}");
        }
    }

    #[test]
    fn incomplete_gamma_edge_cases_subnormals_nan_inf() {
        use crate::error::MathError;
        let tiny_subnormal = f64::from_bits(1); // 5e-324

        // Invalid parameters / domain errors.
        for &bad_a in &[0.0_f64, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for res in [
                reg_gamma_p(bad_a, 1.0),
                reg_gamma_q(bad_a, 1.0),
                ln_reg_gamma_p(bad_a, 1.0),
                ln_reg_gamma_q(bad_a, 1.0),
                reg_gamma_p_inv(bad_a, 0.5),
                reg_gamma_q_inv(bad_a, 0.5),
            ] {
                assert!(matches!(res, Err(MathError::InvalidParameter { name: "a", .. })));
            }
        }
        for &bad_x in &[-1e-300_f64, -1.0, f64::NAN, f64::NEG_INFINITY] {
            for res in [reg_gamma_p(12.0, bad_x), reg_gamma_q(12.0, bad_x), ln_reg_gamma_p(12.0, bad_x), ln_reg_gamma_q(12.0, bad_x)] {
                assert!(matches!(res, Err(MathError::DomainError { name: "x", .. })));
            }
        }
        for &bad_p in &[-0.1_f64, 1.1, f64::NAN, f64::INFINITY] {
            assert!(matches!(reg_gamma_p_inv(12.0, bad_p), Err(MathError::DomainError { name: "p", .. })));
            assert!(matches!(reg_gamma_q_inv(12.0, bad_p), Err(MathError::DomainError { name: "q", .. })));
        }

        // Exact boundary limits.
        assert_eq!((reg_gamma_p(12.0, 0.0).unwrap(), reg_gamma_q(12.0, 0.0).unwrap()), (0.0, 1.0));
        assert_eq!((reg_gamma_p(12.0, f64::INFINITY).unwrap(), reg_gamma_q(12.0, f64::INFINITY).unwrap()), (1.0, 0.0));
        assert_eq!((ln_reg_gamma_p(12.0, 0.0).unwrap(), ln_reg_gamma_q(12.0, 0.0).unwrap()), (f64::NEG_INFINITY, 0.0));
        assert_eq!((ln_reg_gamma_p(12.0, f64::INFINITY).unwrap(), ln_reg_gamma_q(12.0, f64::INFINITY).unwrap()), (0.0, f64::NEG_INFINITY));
        assert_eq!((reg_gamma_p_inv(12.0, 0.0).unwrap(), reg_gamma_p_inv(12.0, 1.0).unwrap()), (0.0, f64::INFINITY));
        assert_eq!((reg_gamma_q_inv(12.0, 0.0).unwrap(), reg_gamma_q_inv(12.0, 1.0).unwrap()), (f64::INFINITY, 0.0));

        // Positive subnormals: finite, in-range values without NaN or panic.
        for &sub in &[f64::MIN_POSITIVE, tiny_subnormal] {
            let (p_x, q_x) = (reg_gamma_p(12.0, sub).unwrap(), reg_gamma_q(12.0, sub).unwrap());
            assert!(p_x.is_finite() && (0.0..=1.0).contains(&p_x) && (q_x - 1.0).abs() <= f64::EPSILON);
            assert!(reg_gamma_p(sub, 1.0).unwrap().is_finite() && reg_gamma_q(sub, 1.0).unwrap().is_finite());
            let (x_q, x_p) = (reg_gamma_q_inv(12.0, sub).unwrap(), reg_gamma_p_inv(12.0, sub).unwrap());
            assert!(x_q.is_finite() && x_q > 12.0 && x_p.is_finite() && (0.0..12.0).contains(&x_p));
        }
    }

    #[test]
    fn inverse_incomplete_gamma_roundtrips_lower_and_upper_tails() {
        for &a in &[0.5, 1.0, 2.5, 10.0, 150.0, 5000.0] {
            for &q in &[0.99, 0.5, 0.05, 1e-6, 1e-25, 1e-100] {
                let x = reg_gamma_q_inv(a, q).unwrap();
                let q_back = reg_gamma_q(a, x).unwrap();
                assert!((q_back - q).abs() <= 1e-12 * q, "a={a}, q={q}: x={x}, q_back={q_back}");
            }
            for &p in &[1e-12, 0.01, 0.5, 0.95] {
                let x = reg_gamma_p_inv(a, p).unwrap();
                let p_back = reg_gamma_p(a, x).unwrap();
                assert!((p_back - p).abs() <= 1e-12 * p, "a={a}, p={p}: x={x}, p_back={p_back}");
            }
        }
    }

    #[test]
    fn ln_gamma_1p_small_matches_ln_gamma_and_maclaurin_slope() {
        // Direct agreement with ln_gamma(1 + a) on (0, 0.05].
        for &a in &[1e-4, 1e-3, 0.01, 0.05] {
            let small = ln_gamma_1p_small(a);
            let full = ln_gamma(1.0 + a).unwrap();
            assert!((small - full).abs() < 1e-14, "a={a}: small={small} vs full={full}");
        }
        // Cancellation-free first-order Maclaurin slope: ln Gamma(1 + a) / a -> -gamma as a -> 0+.
        let a_tiny = 1e-8_f64;
        let slope = ln_gamma_1p_small(a_tiny) / a_tiny;
        let expected_slope = -std::f64::consts::EULER_GAMMA + (std::f64::consts::PI.powi(2) / 12.0) * a_tiny;
        assert!((slope - expected_slope).abs() < 1e-13, "slope={slope} vs {expected_slope}");

        // Small-a incomplete gamma uses ln_gamma_1p_small: P(a, x) = 1 - Q(a, x) and ln P(a, x) matches.
        let a = 0.02;
        let x = 0.1;
        let p = reg_gamma_p(a, x).unwrap();
        let ln_p = ln_reg_gamma_p(a, x).unwrap();
        assert!((p.ln() - ln_p).abs() < 1e-14);
        // Leading terms x^a / Gamma(1 + a) * (1 - a*x/(a+1) + a*x^2/(2*(a+2)) - a*x^3/(6*(a+3)))
        let approx = x.powf(a) / ln_gamma(1.0 + a).unwrap().exp()
            * (1.0 - a * x / (a + 1.0) + a * x * x / (2.0 * (a + 2.0)) - a * x.powi(3) / (6.0 * (a + 3.0)));
        assert!((p - approx).abs() < 1e-7, "p={p} vs approx={approx}");
    }

    #[test]
    fn initial_gamma_quantile_guess_ln_tracks_exact_log_quantile() {
        // Small-x asymptotic branch: P(a, x) ~ x^a / Gamma(a + 1), ln(x) << -1.
        let (a, p) = (2.0, 1e-12);
        let x_true = reg_gamma_p_inv(a, p).unwrap();
        let u_small = initial_gamma_quantile_guess_ln(a, p, 1.0 - p).unwrap();
        assert!((u_small - x_true.ln()).abs() < 1e-3, "small-x guess {u_small} vs ln(x)={}", x_true.ln());

        // Large-x small-a asymptotic branch: a = 1 => Q(1, x) = e^{-x} => x = -ln(q).
        let (a, q) = (1.0_f64, 1e-20_f64);
        let x_exact = -q.ln();
        let u_large = initial_gamma_quantile_guess_ln(a, 1.0 - q, q).unwrap();
        assert!((u_large - x_exact.ln()).abs() < 1e-12, "large-x guess {u_large} vs ln(x)={}", x_exact.ln());

        // Wilson-Hilferty cube-root normal branch: a = 50, q = 0.05 -> x > 60, ln(x) > 4.
        let (a, q) = (50.0, 0.05);
        let x_true = reg_gamma_q_inv(a, q).unwrap();
        let u_wh = initial_gamma_quantile_guess_ln(a, 1.0 - q, q).unwrap();
        assert!((u_wh - x_true.ln()).abs() < 0.05, "Wilson-Hilferty guess {u_wh} vs ln(x)={}", x_true.ln());
    }

    #[test]
    fn inverse_incomplete_gamma_handles_extreme_a_near_f64_max_without_midpoint_overflow() {
        // oracle: analytical Wilson-Hilferty / CLT limit for large a: x_p(a) = a * (1 + O(1/sqrt(a)));
        // for a >= 8e307, sqrt(a) / a < 1e-153 << f64::EPSILON so x_p(a) agrees with a within 2 ULPs.
        for &a in &[8e307_f64, 1e308_f64, 1.5e308_f64] {
            for &p in &[0.25_f64, 0.5_f64, 0.75_f64] {
                let x_p = reg_gamma_p_inv(a, p).unwrap();
                assert!(x_p.is_finite() && (x_p - a).abs() <= 4.0 * f64::EPSILON * a, "reg_gamma_p_inv({a:e}, {p}) = {x_p:e}");
                let x_q = reg_gamma_q_inv(a, p).unwrap();
                assert!(x_q.is_finite() && (x_q - a).abs() <= 4.0 * f64::EPSILON * a, "reg_gamma_q_inv({a:e}, {p}) = {x_q:e}");
            }
        }
    }
}

//! Real/fractional-order Bessel functions (`J_nu`, `Y_nu`, `I_nu`, `K_nu`) and exponentially
//! scaled modified Bessel functions (`e^{-|x|} I_nu(x)`, `e^x K_nu(x)`) in pure IEEE-754 `f64`.
//!
//! Dispatches exact integer orders in `i32` range directly to [`super::integer`]. For non-integer
//! orders and `x > 0`, combines:
//! - Small-argument power series for `J_nu` and `I_nu` (`x^2 <= 2(nu + 1)`),
//! - Temme's (1975/1976) cancellation-free small-`x` series for `(Y_mu, Y_{mu+1})` and
//!   `(K_mu, K_{mu+1})` on `x <= 2`,
//! - Steed's continued fractions CF1 and CF2 (Thompson & Barnett 1986) on `x > 2`,
//! - Exact Wronskian normalization (DLMF §10.5.E2, §10.28.E2),
//! - Exact range-reduced reflection for negative orders (DLMF §10.2.E3, §10.27.E4),
//! - Hankel/asymptotic expansions for large `x` (DLMF §10.17, §10.40).
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 10 (Bessel Functions),
//!   `https://dlmf.nist.gov/10`, §10.2, §10.5, §10.7, §10.10, §10.17, §10.27, §10.28, §10.30,
//!   §10.32, §10.40.
//! - Temme, N. M. (1975). On the numerical evaluation of the modified Bessel function of the third
//!   kind. *Journal of Computational Physics*, 19(3), 324–337.
//! - Temme, N. M. (1976). On the numerical evaluation of the ordinary Bessel function of the second
//!   kind. *Journal of Computational Physics*, 21(3), 343–350.
//! - Thompson, I. J., & Barnett, A. R. (1986). Coulomb and Bessel functions of complex arguments
//!   and order. *Journal of Computational Physics*, 64(2), 490–509.
//! - Press, W. H., Teukolsky, S. A., Vetterling, W. T., & Flannery, B. P. (2007).
//!   *Numerical Recipes: The Art of Scientific Computing* (3rd ed., §6.7). Cambridge University
//!   Press.

use std::f64::consts::{EULER_GAMMA, FRAC_2_PI, LN_2, PI};

use super::integer::{
    FRAC_1_SQRT_2PI, INV_RESCALE_LIMIT, LN_RESCALE_LIMIT, MAX_RECURRENCE_ORDER, MAX_SERIES_ITERS, POW2_DN, POW2_STEP, RESCALE_LIMIT, bessel_i,
    bessel_i_scaled, bessel_j, bessel_k, bessel_k_scaled, bessel_y, hankel_phase_nu0, miller_start,
};
use crate::error::MathError;
use crate::special::gamma::{gamma, ln_gamma, zeta_minus_one_table};
use crate::special::work_budget::charge_math_work_step;

const MAX_CF1_ITERS: usize = 200_000;
const MAX_CF2_ITERS: usize = 20_000;
const CF_FPMIN: f64 = 1e-250;
const CF_EPS: f64 = 2.0 * f64::EPSILON;

/// `sqrt(2 / pi)` for Hankel asymptotic amplitude (DLMF §10.17.3–4).
const SQRT_FRAC_2_PI: f64 = 0.797_884_560_802_865_4;
/// `sqrt(pi / 2)` for scaled `K_nu` asymptotic amplitude (DLMF §10.40.2).
const SQRT_FRAC_PI_2: f64 = 1.253_314_137_315_500_3;

/// Bessel function of the first kind `J_nu(x)` for real order `nu` and real argument `x`
/// (DLMF §10.2.2, §10.2.3).
///
/// Exact integer orders in `i32` range dispatch to [`bessel_j`] (supporting all finite `x`).
/// Non-integer orders require `x >= 0.0`, with `J_nu(0) = 0` for `nu > 0` and a pole at `x = 0`
/// for non-integer `nu < 0`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `nu` is non-finite, [`MathError::DomainError`] if
/// `x` is non-finite, negative for non-integer `nu`, or `0.0` at a negative non-integer pole, or
/// [`MathError::NotConverged`] if an iterative evaluation exceeds its budget.
pub fn bessel_j_nu(nu: f64, x: f64) -> Result<f64, MathError> {
    if !nu.is_finite() {
        return Err(MathError::InvalidParameter { name: "nu", value: nu });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(n) = try_i32_order(nu) {
        return bessel_j(n, x);
    }
    if nu.fract() == 0.0 {
        return bessel_j_large_exact_int(nu, x);
    }
    if x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return if nu > 0.0 { Ok(0.0) } else { Err(MathError::DomainError { name: "x", value: x }) };
    }
    let alpha = nu.abs();
    if x >= 35.0 && alpha * alpha <= 0.5 * x {
        return Ok(hankel_j_y_real(nu, x)?.0);
    }
    if nu > 0.0 {
        return bessel_j_pos(nu, x);
    }
    // Negative non-integer order: DLMF §10.2.E3 / §10.4.E1 reflection.
    // J_{-alpha}(x) = cos(alpha * pi) * J_alpha(x) - sin(alpha * pi) * Y_alpha(x).
    let c = cos_pi(alpha);
    let s = sin_pi(alpha);
    if c == 0.0 {
        let y_a = bessel_y_pos(alpha, x)?;
        return Ok(-s * y_a);
    }
    let (j_a, y_a) = bessel_jy_pos(alpha, x)?;
    Ok(c * j_a - s * y_a)
}

/// Bessel function of the second kind `Y_nu(x)` (Neumann/Weber function) for real order `nu` and
/// strictly positive finite `x > 0` (DLMF §10.2.3).
///
/// Exact integer orders in `i32` range dispatch to [`bessel_y`].
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `nu` is non-finite, [`MathError::DomainError`] if
/// `x <= 0.0` or non-finite, or [`MathError::NotConverged`] if an iterative evaluation exceeds its
/// budget.
pub fn bessel_y_nu(nu: f64, x: f64) -> Result<f64, MathError> {
    if !nu.is_finite() {
        return Err(MathError::InvalidParameter { name: "nu", value: nu });
    }
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(n) = try_i32_order(nu) {
        return bessel_y(n, x);
    }
    let alpha = nu.abs();
    if x >= 35.0 && alpha * alpha <= 0.5 * x {
        return Ok(hankel_j_y_real(nu, x)?.1);
    }
    if nu > 0.0 {
        return bessel_y_pos(nu, x);
    }
    // Negative order reflection (DLMF §10.2.E3 / §10.4.E1):
    // Y_{-alpha}(x) = sin(alpha * pi) * J_alpha(x) + cos(alpha * pi) * Y_alpha(x).
    let c = cos_pi(alpha);
    let s = sin_pi(alpha);
    if c == 0.0 {
        let j_a = bessel_j_pos(alpha, x)?;
        return Ok(s * j_a);
    }
    let (j_a, y_a) = bessel_jy_pos(alpha, x)?;
    Ok(s * j_a + c * y_a)
}

/// Modified Bessel function of the first kind `I_nu(x)` for real order `nu` and real argument `x`
/// (DLMF §10.25.2).
///
/// Exact integer orders in `i32` range dispatch to [`bessel_i`] (supporting all finite `x`).
/// Non-integer orders require `x >= 0.0`, with `I_nu(0) = 0` for `nu > 0` and a pole at `x = 0`
/// for non-integer `nu < 0`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `nu` is non-finite, [`MathError::DomainError`] if
/// `x` is non-finite, negative for non-integer `nu`, or `0.0` at a negative non-integer pole, or
/// [`MathError::NotConverged`] if an iterative evaluation exceeds its budget.
pub fn bessel_i_nu(nu: f64, x: f64) -> Result<f64, MathError> {
    if !nu.is_finite() {
        return Err(MathError::InvalidParameter { name: "nu", value: nu });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(n) = try_i32_order(nu) {
        return bessel_i(n, x);
    }
    if nu.fract() == 0.0 {
        return bessel_i_large_exact_int(nu, x, false);
    }
    if x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return if nu > 0.0 { Ok(0.0) } else { Err(MathError::DomainError { name: "x", value: x }) };
    }
    let alpha = nu.abs();
    if x >= 40.0 && alpha * alpha <= 0.5 * x {
        if x > 715.0 {
            return Ok(f64::INFINITY);
        }
        let scaled = bessel_i_nu_scaled_asymptotic(alpha, x)?;
        return Ok((x + scaled.ln()).exp());
    }
    if nu > 0.0 {
        return bessel_i_pos(nu, x);
    }
    // Negative non-integer order reflection (DLMF §10.27.E4):
    // I_{-alpha}(x) = I_alpha(x) + (2 / pi) * sin(alpha * pi) * K_alpha(x).
    let s = sin_pi(alpha);
    let i_a = bessel_i_pos(alpha, x)?;
    if s == 0.0 {
        return Ok(i_a);
    }
    let k_a = bessel_k_pos(alpha, x)?;
    Ok(i_a + FRAC_2_PI * s * k_a)
}

/// Modified Bessel function of the second kind `K_nu(x)` (Macdonald function) for real order `nu`
/// and strictly positive finite `x > 0` (DLMF §10.27.4).
///
/// Exact integer orders in `i32` range dispatch to [`bessel_k`]. Uses even symmetry
/// `K_{-nu}(x) = K_nu(x)` (DLMF §10.27.3).
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `nu` is non-finite, [`MathError::DomainError`] if
/// `x <= 0.0` or non-finite, or [`MathError::NotConverged`] if an iterative evaluation exceeds its
/// budget.
pub fn bessel_k_nu(nu: f64, x: f64) -> Result<f64, MathError> {
    if !nu.is_finite() {
        return Err(MathError::InvalidParameter { name: "nu", value: nu });
    }
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(n) = try_i32_order(nu) {
        return bessel_k(n, x);
    }
    bessel_k_pos(nu.abs(), x)
}

/// Exponentially scaled modified Bessel function of the first kind `exp(-|x|) * I_nu(x)` for real
/// order `nu` and real argument `x` (DLMF §10.25.2, §10.40.1).
///
/// Exact integer orders in `i32` range dispatch to [`bessel_i_scaled`] (supporting all finite `x`).
/// Non-integer orders require `x >= 0.0`, with `exp(0) * I_nu(0) = 0` for `nu > 0` and a pole at
/// `x = 0` for non-integer `nu < 0`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `nu` is non-finite, [`MathError::DomainError`] if
/// `x` is non-finite, negative for non-integer `nu`, or `0.0` at a negative non-integer pole, or
/// [`MathError::NotConverged`] if an iterative evaluation exceeds its budget.
pub fn bessel_i_nu_scaled(nu: f64, x: f64) -> Result<f64, MathError> {
    if !nu.is_finite() {
        return Err(MathError::InvalidParameter { name: "nu", value: nu });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(n) = try_i32_order(nu) {
        return bessel_i_scaled(n, x);
    }
    if nu.fract() == 0.0 {
        return bessel_i_large_exact_int(nu, x, true);
    }
    if x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return if nu > 0.0 { Ok(0.0) } else { Err(MathError::DomainError { name: "x", value: x }) };
    }
    let alpha = nu.abs();
    if x >= 40.0 && alpha * alpha <= 0.5 * x {
        // For x >= 40 and alpha^2 <= 0.5 * x, the reflection term (2/pi)*sin(alpha*pi)*e^{-2x}*(e^x K_alpha)
        // is bounded by O(e^{-80}) < 1e-34 relative to e^{-x} I_alpha, strictly below binary64 ULP.
        return bessel_i_nu_scaled_asymptotic(alpha, x);
    }
    if nu > 0.0 {
        return bessel_i_pos_scaled(nu, x);
    }
    let s = sin_pi(alpha);
    let i_scaled = bessel_i_pos_scaled(alpha, x)?;
    if s == 0.0 {
        return Ok(i_scaled);
    }
    let (ek_mant, _, pow2_scale) = bessel_k_pair_scaled_pos(alpha, x)?;
    if !ek_mant.is_finite() {
        return Ok(f64::INFINITY.copysign(s));
    }
    let k_contrib = if x <= 300.0 {
        crate::scale_pow2(ek_mant * (-2.0 * x).exp(), pow2_scale)
    } else {
        let ln_k_term = f64::from(pow2_scale) * LN_2 + ek_mant.ln() - 2.0 * x;
        if ln_k_term > 715.0 {
            f64::INFINITY
        } else if ln_k_term < -750.0 {
            0.0
        } else {
            ln_k_term.exp()
        }
    };
    Ok(i_scaled + FRAC_2_PI * s * k_contrib)
}

/// Exponentially scaled modified Bessel function of the second kind `exp(x) * K_nu(x)` for real
/// order `nu` and strictly positive finite `x > 0` (DLMF §10.27.4, §10.40.2).
///
/// Exact integer orders in `i32` range dispatch to [`bessel_k_scaled`]. Uses even symmetry
/// `K_{-nu}(x) = K_nu(x)` (DLMF §10.27.3).
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `nu` is non-finite, [`MathError::DomainError`] if
/// `x <= 0.0` or non-finite, or [`MathError::NotConverged`] if an iterative evaluation exceeds its
/// budget.
pub fn bessel_k_nu_scaled(nu: f64, x: f64) -> Result<f64, MathError> {
    if !nu.is_finite() {
        return Err(MathError::InvalidParameter { name: "nu", value: nu });
    }
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(n) = try_i32_order(nu) {
        return bessel_k_scaled(n, x);
    }
    bessel_k_pos_scaled(nu.abs(), x)
}

// ---------------------------------------------------------------------------
// Exact range-reduced trigonometric helpers and order decomposition
// ---------------------------------------------------------------------------

fn try_i32_order(nu: f64) -> Option<i32> {
    if nu.fract() == 0.0 && nu >= f64::from(i32::MIN) && nu <= f64::from(i32::MAX) {
        #[allow(clippy::cast_possible_truncation)]
        Some(nu as i32)
    } else {
        None
    }
}

/// Exact range-reduced `sin(pi * v)` returning exact `0.0` at integers and `±1.0` at half-integers.
pub(super) fn sin_pi(v: f64) -> f64 {
    if v.abs() >= 4_503_599_627_370_496.0 {
        return 0.0;
    }
    let m = v.round();
    let r = v - m;
    if r == 0.0 {
        return 0.0;
    }
    let abs_r = r.abs();
    let s = if abs_r <= 0.25 { (PI * r).sin() } else { (PI * (0.5 - abs_r)).cos().copysign(r) };
    let odd_m = (m.rem_euclid(2.0) - 1.0).abs() < 0.5;
    if odd_m { -s } else { s }
}

/// Exact range-reduced `cos(pi * v)` returning exact `0.0` at half-integers and `±1.0` at integers.
pub(super) fn cos_pi(v: f64) -> f64 {
    if v.abs() >= 9_007_199_254_740_992.0 {
        return 1.0;
    }
    let m = v.round();
    let r = v - m;
    let abs_r = r.abs();
    if abs_r == 0.5 {
        return 0.0;
    }
    let c = if abs_r <= 0.25 { (PI * abs_r).cos() } else { (PI * (0.5 - abs_r)).sin() };
    let odd_m = (m.rem_euclid(2.0) - 1.0).abs() < 0.5;
    if odd_m { -c } else { c }
}

fn bessel_j_large_exact_int(nu: f64, x: f64) -> Result<f64, MathError> {
    if x == 0.0 {
        return Ok(0.0);
    }
    let ax = x.abs();
    let alpha = nu.abs();
    let odd = alpha < 9_007_199_254_740_992.0 && (alpha.rem_euclid(2.0) - 1.0).abs() < 0.5;
    let mut sign = 1.0_f64;
    if nu < 0.0 && odd {
        sign = -sign;
    }
    if x < 0.0 && odd {
        sign = -sign;
    }
    if ax >= 35.0 && alpha * alpha <= 0.5 * ax {
        return Ok(sign * hankel_j_y_real(alpha, ax)?.0);
    }
    if ax * ax <= 2.0 * (alpha + 1.0) {
        return Ok(sign * bessel_j_nu_series(alpha, ax)?);
    }
    Err(MathError::NotConverged { algorithm: "bessel_j_nu", iterations: MAX_RECURRENCE_ORDER as usize })
}

fn bessel_i_large_exact_int(nu: f64, x: f64, scaled: bool) -> Result<f64, MathError> {
    if x == 0.0 {
        return Ok(0.0);
    }
    let ax = x.abs();
    let alpha = nu.abs();
    let odd = alpha < 9_007_199_254_740_992.0 && (alpha.rem_euclid(2.0) - 1.0).abs() < 0.5;
    let sign = if x < 0.0 && odd { -1.0 } else { 1.0 };
    if ax >= 40.0 && alpha * alpha <= 0.5 * ax {
        if scaled {
            return Ok(sign * bessel_i_nu_scaled_asymptotic(alpha, ax)?);
        }
        if ax > 715.0 {
            return Ok(sign * f64::INFINITY);
        }
        let s = bessel_i_nu_scaled_asymptotic(alpha, ax)?;
        return Ok(sign * (ax + s.ln()).exp());
    }
    let val = if scaled { bessel_i_nu_series_scaled(alpha, ax)? } else { bessel_i_nu_series(alpha, ax)? };
    Ok(sign * val)
}

/// Decompose `nu >= 0` into `n = floor(nu + 0.5)` and `mu = nu - n in [-0.5, 0.5)`.
fn split_order(nu: f64, algorithm: &'static str) -> Result<(u32, f64), MathError> {
    let nf = (nu + 0.5).floor();
    if !nf.is_finite() || nf > f64::from(MAX_RECURRENCE_ORDER) {
        return Err(MathError::NotConverged { algorithm, iterations: MAX_RECURRENCE_ORDER as usize });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = nf as u32;
    let mu = nu - f64::from(n);
    Ok((n, mu))
}

/// Cancellation-free `(gamma_1(mu), gamma_2(mu))` for Temme (1975/1976) on `|mu| <= 0.25`.
///
/// Uses the exact Taylor series `ln Gamma(1 + u) = -gamma * u + sum_{k >= 2} (-1)^k zeta(k) / k * u^k`
/// (DLMF §5.7.3) split into even and odd parts, eliminating `0/0` cancellation as `mu -> 0`.
fn gamma1_gamma2(mu: f64) -> (f64, f64) {
    let zm1 = zeta_minus_one_table();
    let mu2 = mu * mu;
    let mut even_sum = 0.0_f64;
    let mut odd_over_mu = -EULER_GAMMA;
    let mut pow = mu2;
    for (m, &[z_even_m1, z_odd_m1]) in (1_u32..).zip(zm1.as_chunks::<2>().0) {
        let k_even = f64::from(2 * m);
        let k_odd = f64::from(2 * m + 1);
        let de = ((1.0 + z_even_m1) / k_even) * pow;
        let do_term = ((1.0 + z_odd_m1) / k_odd) * pow;
        even_sum += de;
        odd_over_mu -= do_term;
        if de.abs() <= 0.25 * f64::EPSILON * even_sum.abs().max(f64::MIN_POSITIVE) && do_term.abs() <= 0.25 * f64::EPSILON * odd_over_mu.abs() {
            break;
        }
        pow *= mu2;
    }
    let exp_neg_e = (-even_sum).exp();
    let odd = mu * odd_over_mu;
    let g2 = exp_neg_e * odd.cosh();
    let g1 = exp_neg_e * sinhc(odd) * odd_over_mu;
    (g1, g2)
}

#[inline]
fn sinhc(z: f64) -> f64 {
    if z.abs() < 1e-4 {
        let z2 = z * z;
        1.0 + z2 * (1.0 / 6.0 + z2 * (1.0 / 120.0 + z2 / 5040.0))
    } else {
        z.sinh() / z
    }
}

#[inline]
fn inv_sinc_pi(mu: f64) -> f64 {
    if mu.abs() < 1e-4 {
        let a = PI * mu;
        let a2 = a * a;
        1.0 / (1.0 - a2 * (1.0 / 6.0 - a2 * (1.0 / 120.0 - a2 / 5040.0)))
    } else {
        (PI * mu) / sin_pi(mu)
    }
}

/// Compute `(2.0 * num) / x` without premature `2.0 / x` overflow when `x` is subnormal.
#[inline]
fn two_times_div(num: f64, x: f64) -> f64 {
    if num.abs() <= 1e300 { (2.0 * num) / x } else { 2.0 * (num / x) }
}

/// Overflow-free Smith reciprocal `1 / (re + i * im)`.
#[inline]
fn complex_inv(re: f64, im: f64) -> (f64, f64) {
    if re.abs() >= im.abs() {
        let r = im / re;
        let denom = re + im * r;
        (1.0 / denom, -r / denom)
    } else {
        let r = re / im;
        let denom = im + re * r;
        (r / denom, -1.0 / denom)
    }
}

// ---------------------------------------------------------------------------
// Ordinary real-order Bessel functions (J_nu, Y_nu)
// ---------------------------------------------------------------------------

/// Hankel's large-argument asymptotic expansion for `(J_nu(x), Y_nu(x))` (DLMF §10.17.3–4).
fn hankel_j_y_real(nu: f64, x: f64) -> Result<(f64, f64), MathError> {
    let mu4 = 4.0 * nu * nu;
    let inv_8x = 0.125 / x;
    let mut p_sum = 1.0_f64;
    let mut q_sum = 0.0_f64;
    if (mu4 + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut a_k = 1.0_f64;
        let mut prev_abs = f64::INFINITY;
        for k in 1..=36_u32 {
            charge_math_work_step()?;
            let odd = f64::from(2 * k - 1);
            let next_a = a_k * (mu4 - odd * odd) * inv_8x / f64::from(k);
            let next_abs = next_a.abs();
            if !next_a.is_finite() || (k > 2 && next_abs > prev_abs) {
                break;
            }
            a_k = next_a;
            prev_abs = next_abs;
            if (k & 1) == 0 {
                let sign = if ((k / 2) & 1) == 0 { 1.0 } else { -1.0 };
                p_sum += sign * a_k;
            } else {
                let sign = if (((k - 1) / 2) & 1) == 0 { 1.0 } else { -1.0 };
                q_sum += sign * a_k;
            }
            if next_abs <= 0.25 * f64::EPSILON * p_sum.abs().max(q_sum.abs()) {
                break;
            }
        }
    }
    // omega = (x - pi/4) - (nu / 2) * pi
    let (cos0, sin0) = hankel_phase_nu0(x);
    let cos_nu = cos_pi(0.5 * nu);
    let sin_nu = sin_pi(0.5 * nu);
    let c = cos0 * cos_nu + sin0 * sin_nu;
    let s = sin0 * cos_nu - cos0 * sin_nu;
    let amp = SQRT_FRAC_2_PI / x.sqrt();
    Ok((amp * (p_sum * c - q_sum * s), amp * (p_sum * s + q_sum * c)))
}

/// Power series for `J_nu(x)` (`nu > 0, x > 0`, `x^2 <= 2(nu + 1)`), zero cancellation (DLMF §10.2.2).
fn bessel_j_nu_series(nu: f64, x: f64) -> Result<f64, MathError> {
    let ln_pref = nu * (x.ln() - LN_2) - ln_gamma(nu + 1.0)?;
    if ln_pref < -750.0 {
        return Ok(0.0);
    }
    if x * x <= f64::EPSILON * (nu + 1.0) {
        return Ok(ln_pref.exp());
    }
    let half_x = 0.5 * x;
    let neg_q = -(half_x * half_x);
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= neg_q / (kf * (nu + kf));
        let next = sum + term;
        if term.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE) {
            return Ok(ln_pref.exp() * next);
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "bessel_j_nu_series", iterations: MAX_SERIES_ITERS })
}

/// Steed's CF1 for `f = J'_nu(x) / J_nu(x)` and `sgn(J_nu(x))` (Thompson & Barnett 1986; DLMF §10.10.1).
fn bessel_j_cf1(nu: f64, x: f64) -> Result<(f64, f64), MathError> {
    let xi = 1.0 / x;
    let xi2 = 2.0 * xi;
    let mut h = nu * xi;
    if h < CF_FPMIN {
        h = CF_FPMIN;
    }
    let mut b = xi2 * nu;
    let mut d = 0.0_f64;
    let mut c = h;
    let mut isign = 1.0_f64;
    for _ in 1..=MAX_CF1_ITERS {
        charge_math_work_step()?;
        b += xi2;
        d = b - d;
        if d.abs() < CF_FPMIN {
            d = CF_FPMIN;
        }
        c = b - 1.0 / c;
        if c.abs() < CF_FPMIN {
            c = CF_FPMIN;
        }
        d = 1.0 / d;
        let del = c * d;
        h *= del;
        if d < 0.0 {
            isign = -isign;
        }
        if (del - 1.0).abs() <= CF_EPS {
            return Ok((h, isign));
        }
    }
    Err(MathError::NotConverged { algorithm: "bessel_j_cf1", iterations: MAX_CF1_ITERS })
}

/// Steed's CF2 for `p + i * q = H_mu^{(1)'}(x) / H_mu^{(1)}(x)` on `x > 2` (Thompson & Barnett 1986).
fn bessel_jy_cf2(mu: f64, x: f64) -> Result<(f64, f64), MathError> {
    let a1 = 0.25 - mu * mu;
    if a1 == 0.0 {
        return Ok((-0.5 / x, 1.0));
    }
    let two_x = 2.0 * x;
    let mut f_re = two_x;
    let mut f_im = 2.0_f64;
    let mut c_re = f_re;
    let mut c_im = f_im;
    let mut d_re = 0.0_f64;
    let mut d_im = 0.0_f64;
    for k in 2..=MAX_CF2_ITERS {
        charge_math_work_step()?;
        let kmh = (k as f64) - 0.5;
        let ak = kmh * kmh - mu * mu;
        let b_im = 2.0 * (k as f64);

        let d_num_re = two_x + ak * d_re;
        let d_num_im = b_im + ak * d_im;
        let (dn_re, dn_im) = complex_inv(d_num_re, d_num_im);
        d_re = dn_re;
        d_im = dn_im;

        let (ci_re, ci_im) = complex_inv(c_re, c_im);
        c_re = two_x + ak * ci_re;
        c_im = b_im + ak * ci_im;

        let del_re = c_re * d_re - c_im * d_im;
        let del_im = c_re * d_im + c_im * d_re;
        let nf_re = f_re * del_re - f_im * del_im;
        let nf_im = f_re * del_im + f_im * del_re;
        f_re = nf_re;
        f_im = nf_im;

        if (del_re - 1.0).abs() + del_im.abs() <= CF_EPS {
            let (fi_re, fi_im) = complex_inv(f_re, f_im);
            let scale = a1 / x;
            // -1/(2x) + i + (i * a1 / x) / f = (-1/(2x) - scale * fi_im) + i * (1 + scale * fi_re)
            return Ok((-0.5 / x - scale * fi_im, 1.0 + scale * fi_re));
        }
    }
    Err(MathError::NotConverged { algorithm: "bessel_jy_cf2", iterations: MAX_CF2_ITERS })
}

/// Temme's (1976) cancellation-free series for `(Y_mu(x), Y_{mu+1}(x))` on `|mu| <= 0.5, 0 < x <= 2`.
fn temme_y_pair(mu: f64, x: f64) -> Result<(f64, f64), MathError> {
    let ln_half_x = x.ln() - LN_2;
    let sigma = -mu * ln_half_x;
    let p_pow = sigma.exp();
    let q_pow = (-sigma).exp();
    let mut p = (1.0 / PI) * p_pow * gamma(1.0 + mu)?;
    let mut q = (1.0 / PI) * q_pow * gamma(1.0 - mu)?;
    let cos_mupi = cos_pi(mu);
    let mut f = if mu.abs() <= 0.25 && sigma.abs() <= 1.0 {
        let (g1, g2) = gamma1_gamma2(mu);
        let s_half = sin_pi(0.5 * mu);
        let s2 = if mu == 0.0 { 0.0 } else { 2.0 * s_half * (s_half / mu) };
        FRAC_2_PI * inv_sinc_pi(mu) * (g1 * sigma.cosh() - g2 * ln_half_x * sinhc(sigma)) + s2 * q
    } else {
        (p - cos_mupi * q) / mu
    };

    let neg_q = -0.25 * x * x;
    let mut c = 1.0_f64;
    let mut sum_f = f;
    let mut sum_h = -p;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        c *= neg_q / kf;
        f = (kf * f + p + cos_mupi * q) / (kf * kf - mu * mu);
        p /= kf - mu;
        q /= kf + mu;
        let h = kf * f - p;
        let df = c * f;
        let dh = c * h;
        sum_f += df;
        sum_h += dh;
        if df.abs() <= 0.25 * f64::EPSILON * sum_f.abs().max(f64::MIN_POSITIVE)
            && dh.abs() <= 0.25 * f64::EPSILON * sum_h.abs().max(f64::MIN_POSITIVE)
        {
            return Ok((-sum_f, two_times_div(sum_h, x)));
        }
    }
    Err(MathError::NotConverged { algorithm: "temme_y_pair", iterations: MAX_SERIES_ITERS })
}

fn bessel_j_pos(nu: f64, x: f64) -> Result<f64, MathError> {
    if x <= 2.0 || x * x <= 2.0 * (nu + 1.0) {
        return bessel_j_nu_series(nu, x);
    }
    Ok(bessel_jy_pos(nu, x)?.0)
}

fn bessel_y_pos(nu: f64, x: f64) -> Result<f64, MathError> {
    if x <= 2.0 {
        // DLMF §10.7.4 overflow early-out for small x: Y_nu(x) ~ -(Gamma(nu) / pi) * (2 / x)^nu.
        if nu >= 0.5 && x < 1e-8 {
            let ln_mag = ln_gamma(nu)? - PI.ln() - nu * (x.ln() - LN_2);
            if ln_mag > 715.0 {
                return Ok(f64::NEG_INFINITY);
            }
        }
        let (n, mu) = split_order(nu, "bessel_y_upward")?;
        let (y_mu, y_mu1) = temme_y_pair(mu, x)?;
        return cylinder_upward(n, mu, x, y_mu, y_mu1);
    }
    Ok(bessel_jy_pos(nu, x)?.1)
}

/// Upward recurrence `C_{nu+1} = (2 nu / x) C_nu - C_{nu-1}` (DLMF §10.6.1) from orders `mu` and `mu + 1`.
fn cylinder_upward(n: u32, mu: f64, x: f64, y_mu: f64, y_mu1: f64) -> Result<f64, MathError> {
    if n == 0 {
        return Ok(y_mu);
    }
    if n == 1 {
        return Ok(y_mu1);
    }
    if !y_mu1.is_finite() {
        return Ok(y_mu1);
    }
    let mut y_prev = y_mu;
    let mut y_curr = y_mu1;
    for k in 1..n {
        charge_math_work_step()?;
        let y_next = (2.0 * (mu + f64::from(k)) * y_curr) / x - y_prev;
        if !y_next.is_finite() {
            return Ok(y_next);
        }
        y_prev = y_curr;
        y_curr = y_next;
    }
    Ok(y_curr)
}

/// Joint evaluation of `(J_nu(x), Y_nu(x))` for `nu > 0, x > 0` via Steed CF1 + downward
/// recurrence + Temme (1976) or Steed CF2 + exact Wronskian (DLMF §10.5.E2).
fn bessel_jy_pos(nu: f64, x: f64) -> Result<(f64, f64), MathError> {
    if x <= 2.0 {
        let j = bessel_j_nu_series(nu, x)?;
        let y = bessel_y_pos(nu, x)?;
        return Ok((j, y));
    }
    let (n, mu) = split_order(nu, "bessel_jy_pos")?;
    if miller_start(0, x) > MAX_CF1_ITERS as f64 && nu < x {
        // CF1 needs about `x` steps. Upward recurrence (DLMF §10.6.1) is stable for both functions
        // while the order stays below `x` (DLMF §10.74(iv)).
        let (low, high) = (hankel_j_y_real(mu, x)?, hankel_j_y_real(mu + 1.0, x)?);
        return Ok((cylinder_upward(n, mu, x, low.0, high.0)?, cylinder_upward(n, mu, x, low.1, high.1)?));
    }
    let (h, isign) = bessel_j_cf1(nu, x)?;

    // Initialize unnormalized (J_nu, J'_nu) at O(1) scale with sign(rjl1) == isign.
    let scale0 = 1.0 / (1.0_f64).hypot(h);
    let rjl1 = isign * scale0;
    let mut rjl = rjl1;
    let mut rjpl = h * rjl;
    let mut ln_down_scale = 0.0_f64;

    let xi = 1.0 / x;
    for k in (1..=n).rev() {
        charge_math_work_step()?;
        let fact_hi = (mu + f64::from(k)) * xi;
        let fact_lo = (mu + f64::from(k - 1)) * xi;
        let rj_prev = fact_hi * rjl + rjpl;
        rjpl = fact_lo * rj_prev - rjl;
        rjl = rj_prev;
        if rjl.abs().max(rjpl.abs()) > RESCALE_LIMIT {
            rjl *= INV_RESCALE_LIMIT;
            rjpl *= INV_RESCALE_LIMIT;
            ln_down_scale += LN_RESCALE_LIMIT;
        }
    }

    // Steed's CF2 at (mu, x) gives p + i*q = H_mu^{(1)'}(x) / H_mu^{(1)}(x).
    let (p, q) = bessel_jy_cf2(mu, x)?;
    let u = p * rjl - rjpl;
    let v = q * rjl;
    let hypot_uv = u.hypot(v);
    if !hypot_uv.is_finite() || hypot_uv == 0.0 || !q.is_finite() || q <= 0.0 {
        return Err(MathError::NotConverged { algorithm: "bessel_jy_wronskian", iterations: 0 });
    }
    let alpha = (FRAC_2_PI * q / x).sqrt() / hypot_uv;
    let j_mu = alpha * rjl;
    let y_mu = alpha * (u / q);
    let yp_mu = q * j_mu + p * y_mu;
    let y_mu1 = (mu * xi) * y_mu - yp_mu;

    let j_nu = if ln_down_scale == 0.0 {
        alpha * rjl1
    } else if rjl1 == 0.0 {
        0.0
    } else {
        (alpha.ln() + rjl1.abs().ln() - ln_down_scale).exp().copysign(rjl1)
    };
    let y_nu = cylinder_upward(n, mu, x, y_mu, y_mu1)?;
    Ok((j_nu, y_nu))
}

// ---------------------------------------------------------------------------
// Modified real-order Bessel functions (I_nu, K_nu, scaled I_nu, scaled K_nu)
// ---------------------------------------------------------------------------

/// Steed's CF1 for `r = I_{nu+1}(x) / I_nu(x) in (0, 1)` (DLMF §10.33.1).
/// Strictly positive terms throughout; zero cancellation and zero division risk.
pub(super) fn bessel_i_cf1_ratio(nu: f64, x: f64) -> Result<f64, MathError> {
    let xi2 = 2.0 / x;
    let mut b = xi2 * (nu + 1.0);
    let mut g = b;
    let mut c = b;
    let mut d = 0.0_f64;
    for _ in 2..=MAX_CF1_ITERS {
        charge_math_work_step()?;
        b += xi2;
        d = 1.0 / (b + d);
        c = b + 1.0 / c;
        let del = c * d;
        g *= del;
        if (del - 1.0).abs() <= CF_EPS {
            return Ok(1.0 / g);
        }
    }
    Err(MathError::NotConverged { algorithm: "bessel_i_cf1", iterations: MAX_CF1_ITERS })
}

/// Large-argument asymptotic expansion for `e^{-x} I_nu(x)` (`alternating = true`, DLMF §10.40.1)
/// or `e^x K_nu(x)` (`alternating = false`, DLMF §10.40.2).
fn bessel_ik_scaled_asymptotic(nu: f64, x: f64, alternating: bool) -> Result<f64, MathError> {
    let mu4 = 4.0 * nu * nu;
    let inv_8x = 0.125 / x;
    let mut sum = 1.0_f64;
    if (mu4 + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let step_sign = if alternating { -1.0 } else { 1.0 };
        let mut term = 1.0_f64;
        let mut prev_abs = f64::INFINITY;
        for k in 1..=36_u32 {
            charge_math_work_step()?;
            let odd = f64::from(2 * k - 1);
            let next = step_sign * term * (mu4 - odd * odd) * inv_8x / f64::from(k);
            let next_abs = next.abs();
            if !next.is_finite() || (k > 2 && next_abs > prev_abs) {
                break;
            }
            term = next;
            prev_abs = next_abs;
            sum += term;
            if next_abs <= 0.25 * f64::EPSILON * sum.abs() {
                break;
            }
        }
    }
    let amp = if alternating { FRAC_1_SQRT_2PI } else { SQRT_FRAC_PI_2 };
    Ok((amp / x.sqrt()) * sum)
}

#[inline]
fn bessel_i_nu_scaled_asymptotic(nu: f64, x: f64) -> Result<f64, MathError> {
    bessel_ik_scaled_asymptotic(nu, x, true)
}

#[inline]
fn bessel_k_nu_scaled_asymptotic(nu: f64, x: f64) -> Result<f64, MathError> {
    bessel_ik_scaled_asymptotic(nu, x, false)
}

/// Temme's (1975) cancellation-free series for `(K_mu(x), K_{mu+1}(x))` on `|mu| <= 0.5, 0 < x <= 2`.
fn temme_k_pair(mu: f64, x: f64) -> Result<(f64, f64), MathError> {
    let ln_half_x = x.ln() - LN_2;
    let sigma = -mu * ln_half_x;
    let mut p = 0.5 * sigma.exp() * gamma(1.0 + mu)?;
    let mut q = 0.5 * (-sigma).exp() * gamma(1.0 - mu)?;
    let mut f = if mu.abs() <= 0.25 && sigma.abs() <= 1.0 {
        let (g1, g2) = gamma1_gamma2(mu);
        inv_sinc_pi(mu) * (g1 * sigma.cosh() - g2 * ln_half_x * sinhc(sigma))
    } else {
        (p - q) / mu
    };

    let q_x = 0.25 * x * x;
    let mut c = 1.0_f64;
    let mut sum_f = f;
    let mut sum_h = p;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        c *= q_x / kf;
        f = (kf * f + p + q) / (kf * kf - mu * mu);
        p /= kf - mu;
        q /= kf + mu;
        let h = p - kf * f;
        let df = c * f;
        let dh = c * h;
        sum_f += df;
        sum_h += dh;
        if df.abs() <= 0.25 * f64::EPSILON * sum_f.abs().max(f64::MIN_POSITIVE)
            && dh.abs() <= 0.25 * f64::EPSILON * sum_h.abs().max(f64::MIN_POSITIVE)
        {
            return Ok((sum_f, two_times_div(sum_h, x)));
        }
    }
    Err(MathError::NotConverged { algorithm: "temme_k_pair", iterations: MAX_SERIES_ITERS })
}

/// Steed's CF2 for `(e^x K_mu(x), e^x K_{mu+1}(x))` on `|mu| <= 0.5, x > 2` (Temme 1975; NR §6.7).
fn bessel_k_cf2_scaled(mu: f64, x: f64) -> Result<(f64, f64), MathError> {
    let a1 = 0.25 - mu * mu;
    if a1 == 0.0 {
        let ek_mu = SQRT_FRAC_PI_2 / x.sqrt();
        let ek_mu1 = ek_mu * (mu + x + 0.5) / x;
        return Ok((ek_mu, ek_mu1));
    }
    let mut b = 2.0 * (1.0 + x);
    let mut d = 1.0 / b;
    let mut delh = d;
    let mut h = delh;
    let mut q1 = 0.0_f64;
    let mut q2 = 1.0_f64;
    let mut c = a1;
    let mut q = c;
    let mut a = -a1;
    let mut s = 1.0 + q * delh;
    for i in 2..=MAX_CF2_ITERS {
        charge_math_work_step()?;
        a -= 2.0 * ((i - 1) as f64);
        c = -a * c / (i as f64);
        let qnew = (q1 - b * q2) / a;
        q1 = q2;
        q2 = qnew;
        q += c * qnew;
        b += 2.0;
        d = 1.0 / (b + a * d);
        delh *= b * d - 1.0;
        h += delh;
        let dels = q * delh;
        s += dels;
        if dels.abs() <= 0.25 * f64::EPSILON * s.abs() {
            h *= a1;
            let ek_mu = (SQRT_FRAC_PI_2 / x.sqrt()) / s;
            let ek_mu1 = ek_mu * (mu + x + 0.5 - h) / x;
            return Ok((ek_mu, ek_mu1));
        }
    }
    Err(MathError::NotConverged { algorithm: "bessel_k_cf2", iterations: MAX_CF2_ITERS })
}

/// Return `(mant_nu, mant_{nu+1}, pow2_scale)` such that `e^x K_nu(x) = mant_nu * 2^{pow2_scale}`
/// and `e^x K_{nu+1}(x) = mant_{nu+1} * 2^{pow2_scale}`.
fn bessel_k_pair_scaled_pos(nu: f64, x: f64) -> Result<(f64, f64, i32), MathError> {
    let (n, mu) = split_order(nu, "bessel_k_upward")?;
    let (mut k_prev, mut k_curr, mut pow2_scale) = if x <= 2.0 {
        let ex = x.exp();
        let (k0, k1) = temme_k_pair(mu, x)?;
        (k0 * ex, k1 * ex, 0_i32)
    } else if x >= 40.0 {
        (bessel_k_nu_scaled_asymptotic(mu, x)?, bessel_k_nu_scaled_asymptotic(mu + 1.0, x)?, 0_i32)
    } else {
        let (ek0, ek1) = bessel_k_cf2_scaled(mu, x)?;
        (ek0, ek1, 0_i32)
    };
    if n == 0 {
        return Ok((k_prev, k_curr, pow2_scale));
    }
    for k in 1..=n {
        charge_math_work_step()?;
        while k_curr.is_finite() && k_curr > 0.0 && (k_curr > RESCALE_LIMIT || (x < 1.0 && k_curr > 1e250 * x)) {
            k_prev *= POW2_DN;
            k_curr *= POW2_DN;
            pow2_scale = pow2_scale.saturating_add(POW2_STEP);
        }
        let k_next = k_prev + (2.0 * (mu + f64::from(k)) * k_curr) / x;
        k_prev = k_curr;
        k_curr = k_next;
        if !k_curr.is_finite() {
            return if k == n && k_prev.is_finite() {
                Ok((k_prev, f64::INFINITY, pow2_scale))
            } else {
                Ok((f64::INFINITY, f64::INFINITY, pow2_scale))
            };
        }
    }
    Ok((k_prev, k_curr, pow2_scale))
}

fn bessel_k_pos_scaled(nu: f64, x: f64) -> Result<f64, MathError> {
    if x >= 40.0 && nu * nu <= 0.5 * x {
        return bessel_k_nu_scaled_asymptotic(nu, x);
    }
    if nu >= 0.5 && x < 1e-8 {
        let ln_mag = ln_gamma(nu)? - LN_2 - nu * (x.ln() - LN_2);
        if ln_mag > 715.0 {
            return Ok(f64::INFINITY);
        }
    }
    let (ek_mant, _, pow2_scale) = bessel_k_pair_scaled_pos(nu, x)?;
    if !ek_mant.is_finite() {
        return Ok(f64::INFINITY);
    }
    Ok(crate::scale_pow2(ek_mant, pow2_scale))
}

fn bessel_k_pos(nu: f64, x: f64) -> Result<f64, MathError> {
    if x >= 40.0 && nu * nu <= 0.5 * x {
        if x > 746.0 {
            return Ok(0.0);
        }
        let scaled = bessel_k_nu_scaled_asymptotic(nu, x)?;
        if !scaled.is_finite() || scaled <= 0.0 {
            return Ok(0.0);
        }
        let half_exp = (-0.5 * x).exp();
        return Ok((scaled * half_exp) * half_exp);
    }
    if nu >= 0.5 && x < 1e-8 {
        let ln_mag = ln_gamma(nu)? - LN_2 - nu * (x.ln() - LN_2);
        if ln_mag > 715.0 {
            return Ok(f64::INFINITY);
        }
    }
    let (ek_mant, _, pow2_scale) = bessel_k_pair_scaled_pos(nu, x)?;
    if !ek_mant.is_finite() {
        return Ok(f64::INFINITY);
    }
    if x <= 650.0 {
        return Ok(crate::scale_pow2(ek_mant * (-x).exp(), pow2_scale));
    }
    if pow2_scale == 0 {
        let half_exp = (-0.5 * x).exp();
        return Ok((ek_mant * half_exp) * half_exp);
    }
    let ln_val = f64::from(pow2_scale) * LN_2 - x + ek_mant.ln();
    if ln_val > 715.0 { Ok(f64::INFINITY) } else { Ok(ln_val.exp()) }
}

/// Strictly positive power series for `I_nu(x)` (`nu > 0, x > 0`) with dynamic log-rescaling.
fn bessel_i_nu_series(nu: f64, x: f64) -> Result<f64, MathError> {
    let ln_pref = nu * (x.ln() - LN_2) - ln_gamma(nu + 1.0)?;
    if ln_pref > 715.0 {
        return Ok(f64::INFINITY);
    }
    if x * x <= f64::EPSILON * (nu + 1.0) {
        return if ln_pref < -750.0 { Ok(0.0) } else { Ok(ln_pref.exp()) };
    }
    let half_x = 0.5 * x;
    if ln_pref + (half_x / (nu + 1.0)) * half_x < -750.0 {
        return Ok(0.0);
    }
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut log_scale = 0.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let ratio = (half_x / kf) * (half_x / (nu + kf));
        term *= ratio;
        sum += term;
        if sum > RESCALE_LIMIT || term > RESCALE_LIMIT {
            sum *= INV_RESCALE_LIMIT;
            term *= INV_RESCALE_LIMIT;
            log_scale += LN_RESCALE_LIMIT;
        }
        if !sum.is_finite() || !term.is_finite() || (ln_pref + log_scale + sum.ln()) > 715.0 {
            return Ok(f64::INFINITY);
        }
        if ratio < 1.0 && term <= 0.25 * f64::EPSILON * sum * (1.0 - ratio) {
            return Ok((ln_pref + log_scale + sum.ln()).exp());
        }
    }
    Err(MathError::NotConverged { algorithm: "bessel_i_nu_series", iterations: MAX_SERIES_ITERS })
}

fn bessel_i_nu_series_scaled(nu: f64, x: f64) -> Result<f64, MathError> {
    let ln_pref = nu * (x.ln() - LN_2) - ln_gamma(nu + 1.0)?;
    if x * x <= f64::EPSILON * (nu + 1.0) {
        return if ln_pref - x < -750.0 { Ok(0.0) } else { Ok((ln_pref - x).exp()) };
    }
    let half_x = 0.5 * x;
    if ln_pref + (half_x / (nu + 1.0)) * half_x - x < -750.0 {
        return Ok(0.0);
    }
    let unscaled = bessel_i_nu_series(nu, x)?;
    if unscaled.is_finite() {
        return Ok(unscaled * (-x).exp());
    }
    Err(MathError::NotConverged { algorithm: "bessel_i_nu_series_scaled", iterations: MAX_SERIES_ITERS })
}

fn bessel_i_pos_scaled(nu: f64, x: f64) -> Result<f64, MathError> {
    if x >= 40.0 && nu * nu <= 0.5 * x {
        return bessel_i_nu_scaled_asymptotic(nu, x);
    }
    if x <= 2.0 || (x <= 20.0 && x * x <= 2.0 * (nu + 1.0)) {
        return bessel_i_nu_series_scaled(nu, x);
    }
    let half_x = 0.5 * x;
    let ln_pref = nu * (x.ln() - LN_2) - ln_gamma(nu + 1.0)?;
    if ln_pref + (half_x / (nu + 1.0)) * half_x - x < -750.0 {
        return Ok(0.0);
    }
    // Exact Wronskian: (e^{-x} I_nu) * (e^x K_{nu+1} + r * e^x K_nu) = 1 / x (DLMF §10.28.2).
    let (ek_nu, ek_nu1, pow2_scale) = bessel_k_pair_scaled_pos(nu, x)?;
    if !ek_nu.is_finite() || !ek_nu1.is_finite() {
        return Ok(0.0);
    }
    let ratio = bessel_i_cf1_ratio(nu, x)?;
    let denom = x * (ek_nu1 + ratio * ek_nu);
    if !denom.is_finite() || denom <= 0.0 {
        return Ok(0.0);
    }
    Ok(crate::scale_pow2(1.0 / denom, -pow2_scale))
}

fn bessel_i_pos(nu: f64, x: f64) -> Result<f64, MathError> {
    if x <= 2.0 || (x <= 20.0 && x * x <= 2.0 * (nu + 1.0)) {
        return bessel_i_nu_series(nu, x);
    }
    let half_x = 0.5 * x;
    let ln_pref = nu * (x.ln() - LN_2) - ln_gamma(nu + 1.0)?;
    if ln_pref + (half_x / (nu + 1.0)) * half_x < -750.0 {
        return Ok(0.0);
    }
    let (ek_nu, ek_nu1, pow2_scale) = bessel_k_pair_scaled_pos(nu, x)?;
    if !ek_nu.is_finite() || !ek_nu1.is_finite() {
        return Ok(0.0);
    }
    let ratio = bessel_i_cf1_ratio(nu, x)?;
    let denom = x * (ek_nu1 + ratio * ek_nu);
    if !denom.is_finite() || denom <= 0.0 {
        return Ok(0.0);
    }
    let ln_val = x - f64::from(pow2_scale) * LN_2 - denom.ln();
    if ln_val > 715.0 { Ok(f64::INFINITY) } else { Ok(ln_val.exp()) }
}

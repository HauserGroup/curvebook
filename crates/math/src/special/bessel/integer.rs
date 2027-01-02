//! Integer-order Bessel functions (`J_n`, `Y_n`, `I_n`, `K_n`) and exponentially scaled modified
//! integer-order Bessel functions (`e^{-|x|} I_n(x)`, `e^x K_n(x)`) in pure IEEE-754 `f64`.
//!
//! Combines power series for small arguments, Miller's downward recurrence with Neumann
//! normalization for `J_n` and `Y_0`/`Y_1` in the intermediate region, stable upward recurrence
//! for `Y_n` and `K_n`, Hankel asymptotic expansions for large arguments, Steed's CF1 with exact
//! Wronskian normalization for scaled `I_n`, and the exponentially convergent trapezoidal rule on
//! the hyperbolic integral representation of `K_0`/`K_1`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 10 (Bessel Functions),
//!   `https://dlmf.nist.gov/10`.
//! - Abramowitz, M., & Stegun, I. A. (1964). *Handbook of Mathematical Functions* (Ch. 9).
//!   National Bureau of Standards.
//! - Press, W. H., Teukolsky, S. A., Vetterling, W. T., & Flannery, B. P. (2007).
//!   *Numerical Recipes: The Art of Scientific Computing* (3rd ed., §6.5, §6.7). Cambridge
//!   University Press.
//! - Trefethen, L. N., & Weideman, J. A. C. (2014). The exponentially convergent trapezoidal rule.
//!   *SIAM Review*, 56(3), 385–458. `doi:10.1137/130932132`.

use std::f64::consts::{EULER_GAMMA, FRAC_1_SQRT_2, FRAC_2_PI, FRAC_PI_4, PI, TAU};

use crate::error::MathError;
use crate::special::gamma::ln_factorial;
use crate::special::work_budget::charge_math_work_step;

pub(super) const MAX_SERIES_ITERS: usize = 2_048;
pub(super) const MAX_MILLER_ORDER: u32 = 200_000;
pub(super) const MAX_RECURRENCE_ORDER: u32 = MAX_MILLER_ORDER;
pub(super) const RESCALE_LIMIT: f64 = 1e100;
pub(super) const INV_RESCALE_LIMIT: f64 = 1e-100;
pub(super) const LN_RESCALE_LIMIT: f64 = 230.258_509_299_404_58; // 100 * ln(10)
/// Exact binary power-of-two downscaling factor `2^-256` (`~8.636e-78`) for zero-rounding rescaling.
pub(super) const POW2_DN: f64 = f64::from_bits(((1023 - 256) as u64) << 52);
pub(super) const POW2_STEP: i32 = 256;

/// `1 / sqrt(2 * pi)` for large-argument scaled `I_n` asymptotics (DLMF §10.40.1).
pub(super) const FRAC_1_SQRT_2PI: f64 = 0.398_942_280_401_432_7;

/// Bessel function of the first kind `J_n(x)` for integer order `n` and finite real `x`.
///
/// Uses symmetry `J_{-n}(x) = (-1)^n J_n(x)` and `J_n(-x) = (-1)^n J_n(x)` (DLMF §10.4.1, §10.11.1).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if an iterative evaluation exceeds its iteration budget.
pub fn bessel_j(n: i32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let m = n.unsigned_abs();
    let mut sign = 1.0_f64;
    if n < 0 && (m & 1) == 1 {
        sign = -sign;
    }
    let ax = if x < 0.0 {
        if (m & 1) == 1 {
            sign = -sign;
        }
        -x
    } else {
        x
    };
    if ax == 0.0 {
        return Ok(if m == 0 { 1.0 } else { 0.0 });
    }
    let val = bessel_j_nonneg(m, ax)?;
    Ok(sign * val)
}

/// Bessel function of the second kind `Y_n(x)` (Neumann/Weber function) for integer order `n`
/// and strictly positive finite real `x > 0` (DLMF §10.2.3).
///
/// Uses symmetry `Y_{-n}(x) = (-1)^n Y_n(x)` (DLMF §10.4.1).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x <= 0.0` or `x` is non-finite, or
/// [`MathError::NotConverged`] if an iterative evaluation exceeds its budget.
pub fn bessel_y(n: i32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let m = n.unsigned_abs();
    let sign = if n < 0 && (m & 1) == 1 { -1.0 } else { 1.0 };
    let val = bessel_y_nonneg(m, x)?;
    Ok(sign * val)
}

/// Modified Bessel function of the first kind `I_n(x)` for integer order `n` and finite real `x`
/// (DLMF §10.25.2).
///
/// Uses symmetry `I_{-n}(x) = I_n(x)` and `I_n(-x) = (-1)^n I_n(x)` (DLMF §10.27.1, §10.34.1).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if an iterative evaluation exceeds its budget.
pub fn bessel_i(n: i32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let m = n.unsigned_abs();
    let (sign, ax) = if x < 0.0 { (if (m & 1) == 1 { -1.0 } else { 1.0 }, -x) } else { (1.0, x) };
    if ax == 0.0 {
        return Ok(if m == 0 { 1.0 } else { 0.0 });
    }
    let val = bessel_i_nonneg(m, ax)?;
    Ok(sign * val)
}

/// Modified Bessel function of the second kind `K_n(x)` (Macdonald function) for integer order `n`
/// and strictly positive finite real `x > 0` (DLMF §10.27.4).
///
/// Uses symmetry `K_{-n}(x) = K_n(x)` (DLMF §10.27.3).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x <= 0.0` or `x` is non-finite, or
/// [`MathError::NotConverged`] if an iterative evaluation exceeds its budget.
pub fn bessel_k(n: i32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let m = n.unsigned_abs();
    bessel_k_nonneg(m, x)
}

/// Exponentially scaled modified Bessel function of the first kind `exp(-|x|) * I_n(x)` for
/// integer order `n` and finite real `x` (DLMF §10.25.2, §10.40.1).
///
/// Remains finite for arbitrarily large finite `|x|` (including `|x| = 1e6` and beyond) where
/// unscaled `I_n(x)` overflows binary64. Uses symmetry `I_{-n}(x) = I_n(x)` and
/// `I_n(-x) = (-1)^n I_n(x)`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if an iterative evaluation exceeds its budget.
pub fn bessel_i_scaled(n: i32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let m = n.unsigned_abs();
    let (sign, ax) = if x < 0.0 { (if (m & 1) == 1 { -1.0 } else { 1.0 }, -x) } else { (1.0, x) };
    if ax == 0.0 {
        return Ok(if m == 0 { 1.0 } else { 0.0 });
    }
    let val = bessel_i_scaled_nonneg(m, ax)?;
    Ok(sign * val)
}

/// Exponentially scaled modified Bessel function of the second kind `exp(x) * K_n(x)` for integer
/// order `n` and strictly positive finite real `x > 0` (DLMF §10.27.4, §10.40.2).
///
/// Remains finite and accurate for arbitrarily large finite `x` (including `x > 710` and `1e6`)
/// where unscaled `K_n(x)` underflows binary64. Uses symmetry `K_{-n}(x) = K_n(x)`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x <= 0.0` or `x` is non-finite, or
/// [`MathError::NotConverged`] if an iterative evaluation exceeds its budget.
pub fn bessel_k_scaled(n: i32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let m = n.unsigned_abs();
    bessel_k_scaled_nonneg(m, x)
}

fn bessel_j_nonneg(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    if x <= 4.0 || x * x <= 2.0 * (mf + 1.0) {
        return bessel_j_series(m, x);
    }
    if x >= 35.0 && mf * mf <= 0.5 * x {
        return Ok(hankel_j_y(m, x).0);
    }
    if miller_start(m, x) > f64::from(MAX_MILLER_ORDER) && mf < x {
        // Upward recurrence (DLMF §10.6.1) is stable while the order stays below `x` (DLMF §10.74(iv)).
        let (mut prev, mut curr) = (hankel_j_y(0, x).0, hankel_j_y(1, x).0);
        for k in 1..m {
            charge_math_work_step()?;
            (prev, curr) = (curr, 2.0 * f64::from(k) / x * curr - prev);
        }
        return Ok(curr);
    }
    let (_, j_m, _, _, _) = miller_j_and_y_sums(m, x)?;
    Ok(j_m)
}

fn bessel_j_series(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    // Compute `ln(x/2) = ln(x) - ln(2)` so subnormal `x` (e.g. `5e-324`) never underflows `0.5 * x`.
    let ln_pref = if m == 0 { 0.0 } else { mf * (x.ln() - core::f64::consts::LN_2) - ln_factorial(u64::from(m)) };
    if ln_pref < -750.0 {
        return Ok(0.0);
    }
    // DLMF §10.7.3: J_m(x) = ((x/2)^m / m!) * (1 - x^2 / (4(m+1)) + ...); when
    // x^2 <= eps * (m + 1), the first correction is <= 0.25 * eps, so the sum equals 1.0 in f64.
    if x * x <= f64::EPSILON * (mf + 1.0) {
        return Ok(match m {
            0 => 1.0,
            1 => 0.5 * x,
            _ => ln_pref.exp(),
        });
    }
    let half_x = 0.5 * x;
    let neg_q = -(half_x * half_x);
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= neg_q / (kf * (mf + kf));
        let next = sum + term;
        if term.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE) {
            return Ok(ln_pref.exp() * next);
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "bessel_j_series", iterations: MAX_SERIES_ITERS })
}

/// 106-bit double-double constants for `pi/4` and `pi/2` used in large-argument Hankel phase reduction.
const PI_4_HI: f64 = FRAC_PI_4;
const PI_4_LO: f64 = 3.061_616_997_868_383e-17;
const PI_2_HI: f64 = 0.5 * PI;
const PI_2_LO: f64 = 6.123_233_995_736_766e-17;

/// Compute `(cos(x - pi/4), sin(x - pi/4))` for `x > 0` without losing phase precision at large `x`.
pub(super) fn hankel_phase_nu0(x: f64) -> (f64, f64) {
    if x <= 1e12 {
        let q = ((x - PI_4_HI) * FRAC_2_PI).round();
        // Error-free reduction `r = x - pi/4 - q * pi/2` in double-double arithmetic.
        let p_hi = q * PI_2_HI;
        let p_lo = q.mul_add(PI_2_HI, -p_hi) + q * PI_2_LO;
        let s1 = x - p_hi;
        let v1 = s1 - x;
        let e1 = (x - (s1 - v1)) - (p_hi + v1);
        let s2 = s1 - PI_4_HI;
        let v2 = s2 - s1;
        let e2 = (s1 - (s2 - v2)) - (PI_4_HI + v2);
        let r = s2 + (e1 + e2 - p_lo - PI_4_LO);
        let (sr, cr) = r.sin_cos();
        #[allow(clippy::cast_possible_truncation)]
        let quad = (q as i64).rem_euclid(4);
        match quad {
            0 => (cr, sr),
            1 => (-sr, cr),
            2 => (-cr, -sr),
            _ => (sr, -cr),
        }
    } else {
        let (s, c) = x.sin_cos();
        ((c + s) * FRAC_1_SQRT_2, (s - c) * FRAC_1_SQRT_2)
    }
}

/// Hankel's large-argument asymptotic expansion for `(J_m(x), Y_m(x))` (DLMF §10.17.3–4).
fn hankel_j_y(m: u32, x: f64) -> (f64, f64) {
    let mf = f64::from(m);
    let mu = 4.0 * mf * mf;
    // Use `0.125 / x` rather than `1.0 / (8.0 * x)` to avoid `8.0 * x` overflow past `2.24e307`.
    let inv_8x = 0.125 / x;
    let mut p_sum = 1.0_f64;
    let mut q_sum = 0.0_f64;
    // DLMF §10.17.3–4: skip the asymptotic loop when the k=1 term |mu - 1| / (8x) <= 0.25 * eps.
    if (mu + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut a_k = 1.0_f64;
        let mut prev_abs = f64::INFINITY;
        for k in 1..=36_u32 {
            let odd = f64::from(2 * k - 1);
            let next_a = a_k * (mu - odd * odd) * inv_8x / f64::from(k);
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
    let (cos0, sin0) = hankel_phase_nu0(x);
    // Exact quadrant rotation for `omega = (x - pi/4) - (m % 4) * pi/2`.
    let (c, s) = match m & 3 {
        0 => (cos0, sin0),
        1 => (sin0, -cos0),
        2 => (-cos0, -sin0),
        _ => (-sin0, cos0),
    };
    let amp = FRAC_2_PI.sqrt() / x.sqrt();
    (amp * (p_sum * c - q_sum * s), amp * (p_sum * s + q_sum * c))
}

/// Order at which the downward recurrence for orders up to `m` has to start.
pub(super) fn miller_start(m: u32, x: f64) -> f64 {
    let base = f64::from(m).max(x.ceil());
    base + 44.0 + (2.6 * base.sqrt()).ceil()
}

/// Miller's downward recurrence returning `(J_0, J_m, J_1, y0_neumann_sum, y1_neumann_sum)`.
fn miller_j_and_y_sums(m: u32, x: f64) -> Result<(f64, f64, f64, f64, f64), MathError> {
    let m_top_f = miller_start(m, x);
    if !m_top_f.is_finite() || m_top_f > f64::from(MAX_MILLER_ORDER) {
        return Err(MathError::NotConverged { algorithm: "bessel_j_miller", iterations: MAX_MILLER_ORDER as usize });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut start = m_top_f as u32;
    if (start & 1) == 1 {
        start = start.saturating_add(1);
    }
    let inv_x = 1.0 / x;
    let mut y_next = 0.0_f64;
    let mut y_curr = 1.0_f64;
    let mut target = if m == start { 1.0 } else { 0.0 };
    let mut norm = 0.0_f64;
    let mut y0_sum = 0.0_f64;
    let mut y1_sum = 0.0_f64;
    let mut y1_val = 0.0_f64;

    for k in (1..=start).rev() {
        charge_math_work_step()?;
        let kf = f64::from(k);
        if (k & 1) == 0 {
            let j = k / 2;
            let jf = f64::from(j);
            norm += 2.0 * y_curr;
            let alt = if (j & 1) == 0 { 1.0 } else { -1.0 };
            y0_sum += (alt / jf) * y_curr;
        } else if k >= 3 {
            let j = (k - 1) / 2;
            let jf = f64::from(j);
            let alt = if (j & 1) == 0 { 1.0 } else { -1.0 };
            y1_sum += (alt * (2.0 * jf + 1.0) / (jf * (jf + 1.0))) * y_curr;
        }
        if k == 1 {
            y1_val = y_curr;
        }
        let y_prev = (2.0 * kf * inv_x) * y_curr - y_next;
        y_next = y_curr;
        y_curr = y_prev;
        if k - 1 == m {
            target = y_curr;
        }
        if y_curr.abs() > RESCALE_LIMIT {
            y_curr *= INV_RESCALE_LIMIT;
            y_next *= INV_RESCALE_LIMIT;
            target *= INV_RESCALE_LIMIT;
            norm *= INV_RESCALE_LIMIT;
            y0_sum *= INV_RESCALE_LIMIT;
            y1_sum *= INV_RESCALE_LIMIT;
            y1_val *= INV_RESCALE_LIMIT;
        }
    }
    let y0_val = y_curr;
    norm += y0_val;
    if !norm.is_finite() || norm == 0.0 {
        return Err(MathError::NotConverged { algorithm: "bessel_j_miller", iterations: start as usize });
    }
    let inv_norm = 1.0 / norm;
    Ok((y0_val * inv_norm, target * inv_norm, y1_val * inv_norm, y0_sum * inv_norm, y1_sum * inv_norm))
}

fn bessel_y_nonneg(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    if x >= 35.0 && mf * mf <= 0.5 * x {
        return Ok(hankel_j_y(m, x).1);
    }
    if m > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "bessel_y_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    // DLMF §10.7.4: Y_m(x) ~ -(1/pi) * (m - 1)! * (2/x)^m as x -> 0+; for m >= 2 and x < 1e-160,
    // |Y_m(x)| >= (4/pi) / x^2 > 1.2e320 > f64::MAX, so Y_m(x) overflows to -Inf directly.
    if m >= 2 && x < 1e-160 {
        return Ok(f64::NEG_INFINITY);
    }
    let (y0, y1) = if x >= 35.0 {
        (hankel_j_y(0, x).1, hankel_j_y(1, x).1)
    } else if x <= 4.0 {
        (bessel_y0_series(x)?, bessel_y1_series(x)?)
    } else {
        let (j0, _, j1, y0_sum, y1_sum) = miller_j_and_y_sums(1, x)?;
        let log_term = (0.5 * x).ln() + EULER_GAMMA;
        let y0 = FRAC_2_PI * (log_term * j0 - 2.0 * y0_sum);
        let y1 = FRAC_2_PI * (log_term * j1 - j0 / x - j1 - y1_sum);
        (y0, y1)
    };
    if m == 0 {
        return Ok(y0);
    }
    if m == 1 {
        return Ok(y1);
    }
    // Upward recurrence is unconditionally stable for Y_n(x).
    let inv_x = 1.0 / x;
    let mut y_prev = y0;
    let mut y_curr = y1;
    for k in 1..m {
        charge_math_work_step()?;
        let y_next = (2.0 * f64::from(k) * inv_x) * y_curr - y_prev;
        if !y_next.is_finite() {
            return Ok(y_next);
        }
        y_prev = y_curr;
        y_curr = y_next;
    }
    Ok(y_curr)
}

fn bessel_y0_series(x: f64) -> Result<f64, MathError> {
    // DLMF §10.8.1: Y_0(x) = (2/pi) * ((ln(x/2) + gamma) * J_0(x) + O(x^2)); for x < 1e-9,
    // relative error is (x/2)^2 < 2.5e-19 << f64::EPSILON.
    if x < 1e-9 {
        return Ok(FRAC_2_PI * (x.ln() - core::f64::consts::LN_2 + EULER_GAMMA));
    }
    let half_x = 0.5 * x;
    let q = half_x * half_x;
    let j0 = bessel_j_series(0, x)?;
    let mut term = 1.0_f64;
    let mut harmonic = 0.0_f64;
    let mut sum = 0.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= -q / (kf * kf);
        harmonic += 1.0 / kf;
        let contrib = term * harmonic;
        let next = sum + contrib;
        if contrib.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE) {
            // Compute `ln(x/2) = ln(x) - ln(2)` so positive subnormals (where `0.5 * x` underflows
            // to `0.0`) still evaluate `Y_0(x)` accurately (`CB-439`).
            let ln_half_x = x.ln() - core::f64::consts::LN_2;
            return Ok(FRAC_2_PI * ((ln_half_x + EULER_GAMMA) * j0 - next));
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "bessel_y0_series", iterations: MAX_SERIES_ITERS })
}

fn bessel_y1_series(x: f64) -> Result<f64, MathError> {
    // DLMF §10.8.1: Y_1(x) = -(2/pi)/x + O(x * |ln x|); for x < 1e-9, relative error is
    // |(ln(x/2) + gamma) * x^2 / 2| < 1.1e-17 < 0.05 * f64::EPSILON.
    if x < 1e-9 {
        return Ok(-FRAC_2_PI / x);
    }
    let half_x = 0.5 * x;
    let q = half_x * half_x;
    let j1 = bessel_j_series(1, x)?;
    let mut term = half_x;
    let mut harmonic = 0.0_f64;
    let mut sum = term; // k = 0: 2*H_0 + 1/1 = 1
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= -q / (kf * (kf + 1.0));
        harmonic += 1.0 / kf;
        let coeff = 2.0 * harmonic + 1.0 / (kf + 1.0);
        let contrib = term * coeff;
        let next = sum + contrib;
        if contrib.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE) {
            // Compute `ln(x/2) = ln(x) - ln(2)` so `(-inf) * 0.0` never produces `NaN` for
            // subnormal `x` where `0.5 * x` underflows to `0.0` (`CB-439`).
            let ln_half_x = x.ln() - core::f64::consts::LN_2;
            return Ok(FRAC_2_PI * ((ln_half_x + EULER_GAMMA) * j1 - 1.0 / x - 0.5 * next));
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "bessel_y1_series", iterations: MAX_SERIES_ITERS })
}

fn bessel_i_nonneg(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    if x >= 40.0 && mf * mf <= 0.5 * x {
        // DLMF §10.40.1: I_m(x) ~ e^x / sqrt(2 pi x) * (1 - O(m^2 / x)); under m^2 <= 0.5*x and
        // x > 715.0, ln I_m(x) > 710.1 > ln(f64::MAX), so I_m(x) overflows to +Inf directly.
        if x > 715.0 {
            return Ok(f64::INFINITY);
        }
        return Ok(bessel_i_asymptotic(m, x));
    }
    bessel_i_series(m, x)
}

fn bessel_i_asymptotic(m: u32, x: f64) -> f64 {
    let mf = f64::from(m);
    let mu = 4.0 * mf * mf;
    // Use `0.125 / x` rather than `1.0 / (8.0 * x)` to avoid `8.0 * x` overflow past `2.24e307`.
    let inv_8x = 0.125 / x;
    let mut sum = 1.0_f64;
    // DLMF §10.40.1: skip the asymptotic loop when |mu - 1| / (8x) <= 0.25 * eps.
    if (mu + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut term = 1.0_f64;
        let mut prev_abs = f64::INFINITY;
        for k in 1..=36_u32 {
            let odd = f64::from(2 * k - 1);
            let next = -term * (mu - odd * odd) * inv_8x / f64::from(k);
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
    let ln_val = x - 0.5 * (TAU.ln() + x.ln()) + sum.ln();
    ln_val.exp()
}

/// Strictly positive power series for `I_m(x)` with dynamic log-rescaling (zero cancellation).
fn bessel_i_series(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    // Compute `ln(x/2) = ln(x) - ln(2)` so subnormal `x` (e.g. `5e-324`) never underflows `0.5 * x`.
    let ln_pref = if m == 0 { 0.0 } else { mf * (x.ln() - core::f64::consts::LN_2) - ln_factorial(u64::from(m)) };
    if ln_pref > 715.0 {
        return Ok(f64::INFINITY);
    }
    // DLMF §10.30.1: I_m(x) = ((x/2)^m / m!) * (1 + x^2 / (4(m+1)) + ...); when
    // x^2 <= eps * (m + 1), the first correction is <= 0.25 * eps, so the sum equals 1.0 in f64.
    if x * x <= f64::EPSILON * (mf + 1.0) {
        if ln_pref < -750.0 {
            return Ok(0.0);
        }
        return Ok(match m {
            0 => 1.0,
            1 => 0.5 * x,
            _ => ln_pref.exp(),
        });
    }
    let half_x = 0.5 * x;
    // Since `prod_{j=1}^k (m + j) >= (m + 1)^k`, `I_m(x) <= exp(ln_pref + (x/2)^2 / (m + 1))`.
    if ln_pref + (half_x / (mf + 1.0)) * half_x < -750.0 {
        return Ok(0.0);
    }
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut log_scale = 0.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let ratio = (half_x / kf) * (half_x / (mf + kf));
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
        // Terms are strictly positive and `ratio` is strictly decreasing in `k`. Once `ratio < 1`,
        // the infinite tail is strictly bounded by `term * ratio / (1 - ratio) < term / (1 - ratio)`.
        if ratio < 1.0 && term <= 0.25 * f64::EPSILON * sum * (1.0 - ratio) {
            let ln_res = ln_pref + log_scale + sum.ln();
            return Ok(ln_res.exp());
        }
    }
    Err(MathError::NotConverged { algorithm: "bessel_i_series", iterations: MAX_SERIES_ITERS })
}

fn bessel_k_nonneg(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    if x >= 40.0 && mf * mf <= 0.5 * x {
        // DLMF §10.40.2: K_m(x) ~ sqrt(pi/(2x)) * e^{-x} * (1 + O(m^2 / x)); under m^2 <= 0.5*x
        // and x > 746.0, K_m(x) < 1e-325 < 0.5 * f64::MIN_SUBNORMAL, so it underflows to 0.0.
        if x > 746.0 {
            return Ok(0.0);
        }
        let scaled = bessel_k_scaled_asymptotic(m, x);
        if !scaled.is_finite() || scaled <= 0.0 {
            return Ok(0.0);
        }
        // Split `exp(-x) = exp(-x/2) * exp(-x/2)` so intermediate factors stay in the normal
        // IEEE-754 range throughout `x in [708, 745]`, preserving subnormal accuracy without
        // premature `exp(-x)` underflow or `~x * eps` log/exp rounding amplification.
        let half_exp = (-0.5 * x).exp();
        return Ok((scaled * half_exp) * half_exp);
    }
    if m > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "bessel_k_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    // DLMF §10.30.2: K_m(x) ~ 0.5 * (m - 1)! * (2/x)^m as x -> 0+; for m >= 2 and x < 1e-160,
    // K_m(x) >= 2 / x^2 > 2e320 > f64::MAX, so K_m(x) overflows to +Inf directly.
    if m >= 2 && x < 1e-160 {
        return Ok(f64::INFINITY);
    }
    if x <= 2.0 {
        let k0 = bessel_k0_small(x)?;
        if m == 0 {
            return Ok(k0);
        }
        let k1 = bessel_k1_small(x)?;
        if m == 1 {
            return Ok(k1);
        }
        return bessel_k_upward_scaled(m, x, k0, k1, 0.0);
    }
    let (ek0, ek1) = bessel_k0_k1_scaled_large(x)?;
    if m == 0 {
        return Ok(ek0 * (-x).exp());
    }
    if m == 1 {
        return Ok(ek1 * (-x).exp());
    }
    bessel_k_upward_scaled(m, x, ek0, ek1, -x)
}

fn bessel_k0_small(x: f64) -> Result<f64, MathError> {
    // DLMF §10.31.2: K_0(x) = -(ln(x/2) + gamma) * I_0(x) + O(x^2); for x < 1e-9, relative error
    // is (x/2)^2 < 2.5e-19 << f64::EPSILON.
    if x < 1e-9 {
        return Ok(-((x.ln() - core::f64::consts::LN_2) + EULER_GAMMA));
    }
    let half_x = 0.5 * x;
    let q = half_x * half_x;
    let i0 = bessel_i_series(0, x)?;
    let mut term = 1.0_f64;
    let mut harmonic = 0.0_f64;
    let mut sum = 0.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= q / (kf * kf);
        harmonic += 1.0 / kf;
        let contrib = term * harmonic;
        let next = sum + contrib;
        if contrib <= 0.25 * f64::EPSILON * next.max(f64::MIN_POSITIVE) {
            return Ok(-((x.ln() - core::f64::consts::LN_2) + EULER_GAMMA) * i0 + next);
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "bessel_k0_small", iterations: MAX_SERIES_ITERS })
}

fn bessel_k1_small(x: f64) -> Result<f64, MathError> {
    // DLMF §10.31.1: K_1(x) = 1/x + O(x * |ln x|); for x < 1e-9, relative error is
    // |(ln(x/2) + gamma) * x^2 / 2| < 1.1e-17 < 0.05 * f64::EPSILON.
    if x < 1e-9 {
        return Ok(1.0 / x);
    }
    let half_x = 0.5 * x;
    let q = half_x * half_x;
    let i1 = bessel_i_series(1, x)?;
    let mut term = half_x;
    let mut harmonic = 0.0_f64;
    let mut sum = term; // k = 0: 2*H_0 + 1 = 1
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= q / (kf * (kf + 1.0));
        harmonic += 1.0 / kf;
        let contrib = term * (2.0 * harmonic + 1.0 / (kf + 1.0));
        let next = sum + contrib;
        if contrib <= 0.25 * f64::EPSILON * next.max(f64::MIN_POSITIVE) {
            return Ok(1.0 / x + ((x.ln() - core::f64::consts::LN_2) + EULER_GAMMA) * i1 - 0.5 * next);
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "bessel_k1_small", iterations: MAX_SERIES_ITERS })
}

/// Evaluate `(e^x K_0(x), e^x K_1(x))` for `x > 2` via the exponentially convergent trapezoidal rule
/// on `e^x K_nu(x) = int_0^inf exp(-2 x sinh^2(t / 2)) cosh(nu t) dt` (DLMF §10.32.9; Trefethen & Weideman 2014).
fn bessel_k0_k1_scaled_large(x: f64) -> Result<(f64, f64), MathError> {
    if x >= 40.0 {
        return Ok((bessel_k_scaled_asymptotic(0, x), bessel_k_scaled_asymptotic(1, x)));
    }
    let h = 0.12_f64 / (0.5 * x).sqrt().max(1.0);
    let mut s0 = 0.5_f64;
    let mut s1 = 0.5_f64;
    for k in 1..=2_048_u32 {
        charge_math_work_step()?;
        let t = f64::from(k) * h;
        let sh = (0.5 * t).sinh();
        let exponent = -2.0 * x * sh * sh;
        if exponent < -45.0 {
            break;
        }
        let w = exponent.exp();
        s0 += w;
        s1 += w * t.cosh();
    }
    Ok((h * s0, h * s1))
}

fn bessel_k_scaled_asymptotic(m: u32, x: f64) -> f64 {
    let mf = f64::from(m);
    let mu = 4.0 * mf * mf;
    // Use `0.125 / x` rather than `1.0 / (8.0 * x)` to avoid `8.0 * x` overflow past `2.24e307`.
    let inv_8x = 0.125 / x;
    let mut sum = 1.0_f64;
    // DLMF §10.40.2: skip the asymptotic loop when |mu - 1| / (8x) <= 0.25 * eps.
    if (mu + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut term = 1.0_f64;
        let mut prev_abs = f64::INFINITY;
        for k in 1..=36_u32 {
            let odd = f64::from(2 * k - 1);
            let next = term * (mu - odd * odd) * inv_8x / f64::from(k);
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
    ((0.5 * PI).sqrt() / x.sqrt()) * sum
}

/// Strictly positive upward recurrence for `K_m(x)` carrying an explicit `log_scale` offset.
fn bessel_k_upward_scaled(m: u32, x: f64, mut k_prev: f64, mut k_curr: f64, mut log_scale: f64) -> Result<f64, MathError> {
    if m > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "bessel_k_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    let inv_x = 1.0 / x;
    for k in 1..m {
        charge_math_work_step()?;
        let k_next = k_prev + (2.0 * f64::from(k) * inv_x) * k_curr;
        k_prev = k_curr;
        k_curr = k_next;
        if k_curr > RESCALE_LIMIT {
            k_prev *= INV_RESCALE_LIMIT;
            k_curr *= INV_RESCALE_LIMIT;
            log_scale += LN_RESCALE_LIMIT;
            if log_scale + k_curr.ln() > 715.0 {
                return Ok(f64::INFINITY);
            }
        }
        if !k_curr.is_finite() {
            return Ok(f64::INFINITY);
        }
    }
    Ok((log_scale + k_curr.ln()).exp())
}

// ---------------------------------------------------------------------------
// Exponentially scaled integer-order modified Bessel functions (R43.5)
// ---------------------------------------------------------------------------

/// Large-argument asymptotic expansion for `e^{-x} I_m(x)` (DLMF §10.40.1), finite up to `f64::MAX`.
fn bessel_i_scaled_asymptotic(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    let mu = 4.0 * mf * mf;
    let inv_8x = 0.125 / x;
    let mut sum = 1.0_f64;
    if (mu + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut term = 1.0_f64;
        let mut prev_abs = f64::INFINITY;
        for k in 1..=36_u32 {
            charge_math_work_step()?;
            let odd = f64::from(2 * k - 1);
            let next = -term * (mu - odd * odd) * inv_8x / f64::from(k);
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
    Ok((FRAC_1_SQRT_2PI / x.sqrt()) * sum)
}

/// Evaluate `e^x K_m(x)` for non-negative integer `m` and `x > 0`.
fn bessel_k_scaled_nonneg(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    if x >= 40.0 && mf * mf <= 0.5 * x {
        return Ok(bessel_k_scaled_asymptotic(m, x));
    }
    if m > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "bessel_k_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    // DLMF §10.30.2: e^x K_m(x) ~ 0.5 * (m - 1)! * (2/x)^m as x -> 0+; overflows for m >= 2, x < 1e-160.
    if m >= 2 && x < 1e-160 {
        return Ok(f64::INFINITY);
    }
    let (ek_m, _, pow2_scale) = bessel_k_pair_scaled_int(m, x)?;
    if !ek_m.is_finite() {
        return Ok(f64::INFINITY);
    }
    Ok(crate::scale_pow2(ek_m, pow2_scale))
}

/// Return `(mant_m, mant_{m+1}, pow2_scale)` such that `e^x K_m(x) = mant_m * 2^{pow2_scale}` and
/// `e^x K_{m+1}(x) = mant_{m+1} * 2^{pow2_scale}`, preserving full 53-bit mantissa precision even
/// when `K_m` or `K_{m+1}` would overflow `f64::MAX`.
fn bessel_k_pair_scaled_int(m: u32, x: f64) -> Result<(f64, f64, i32), MathError> {
    if m > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "bessel_k_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    let (mut k_prev, mut k_curr, mut pow2_scale) = if x <= 2.0 {
        let ex = x.exp();
        (bessel_k0_small(x)? * ex, bessel_k1_small(x)? * ex, 0_i32)
    } else {
        let (ek0, ek1) = bessel_k0_k1_scaled_large(x)?;
        (ek0, ek1, 0_i32)
    };
    if m == 0 {
        return Ok((k_prev, k_curr, pow2_scale));
    }
    for k in 1..=m {
        charge_math_work_step()?;
        while k_curr.is_finite() && k_curr > 0.0 && (k_curr > RESCALE_LIMIT || (x < 1.0 && k_curr > 1e250 * x)) {
            k_prev *= POW2_DN;
            k_curr *= POW2_DN;
            pow2_scale = pow2_scale.saturating_add(POW2_STEP);
        }
        let k_next = k_prev + (2.0 * f64::from(k) * k_curr) / x;
        k_prev = k_curr;
        k_curr = k_next;
        if !k_curr.is_finite() {
            return if k == m && k_prev.is_finite() {
                Ok((k_prev, f64::INFINITY, pow2_scale))
            } else {
                Ok((f64::INFINITY, f64::INFINITY, pow2_scale))
            };
        }
    }
    Ok((k_prev, k_curr, pow2_scale))
}

/// Evaluate `e^{-x} I_m(x)` for non-negative integer `m` and `x > 0`.
fn bessel_i_scaled_nonneg(m: u32, x: f64) -> Result<f64, MathError> {
    let mf = f64::from(m);
    if x >= 40.0 && mf * mf <= 0.5 * x {
        return bessel_i_scaled_asymptotic(m, x);
    }
    // Small-x regime: power series with zero cancellation (and O(1) subnormal early-out).
    if x <= 2.0 || (x <= 20.0 && x * x <= 2.0 * (mf + 1.0)) {
        let ln_pref = if m == 0 { 0.0 } else { mf * (x.ln() - core::f64::consts::LN_2) - ln_factorial(u64::from(m)) };
        if x * x <= f64::EPSILON * (mf + 1.0) {
            if ln_pref - x < -750.0 {
                return Ok(0.0);
            }
            return Ok(match m {
                0 => (-x).exp(),
                1 => (0.5 * x) * (-x).exp(),
                _ => (ln_pref - x).exp(),
            });
        }
        let unscaled = bessel_i_series(m, x)?;
        if unscaled.is_finite() {
            return Ok(unscaled * (-x).exp());
        }
    }
    // Underflow short-circuit before running recurrence/CF1 when m >> x.
    let half_x = 0.5 * x;
    let ln_pref = if m == 0 { 0.0 } else { mf * (x.ln() - core::f64::consts::LN_2) - ln_factorial(u64::from(m)) };
    if ln_pref + (half_x / (mf + 1.0)) * half_x - x < -750.0 {
        return Ok(0.0);
    }
    // Intermediate / high-order regime: Steed's CF1 for `I_{m+1}/I_m` + exact Wronskian with
    // `(e^x K_m, e^x K_{m+1})` (DLMF §10.28.2) — strictly positive denominator, zero cancellation.
    let (ek_m, ek_m1, pow2_scale) = bessel_k_pair_scaled_int(m, x)?;
    if !ek_m.is_finite() || !ek_m1.is_finite() {
        return Ok(0.0);
    }
    let ratio = super::real_order::bessel_i_cf1_ratio(mf, x)?;
    let denom = x * (ek_m1 + ratio * ek_m);
    if !denom.is_finite() || denom <= 0.0 {
        return Ok(0.0);
    }
    Ok(crate::scale_pow2(1.0 / denom, -pow2_scale))
}

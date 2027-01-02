//! Spherical Bessel functions (`j_n`, `y_n`, `i_n`, `k_n`) in pure IEEE-754 `f64`
//! (NIST DLMF §10.47, §10.49, §10.51, §10.53).
//!
//! Follows the NIST DLMF §10.47 normalization uniformly across all four families:
//! - `j_n(x) = sqrt(pi / (2x)) * J_{n + 1/2}(x)` (DLMF §10.47.3),
//! - `y_n(x) = sqrt(pi / (2x)) * Y_{n + 1/2}(x)` (DLMF §10.47.4),
//! - `i_n(x) = sqrt(pi / (2x)) * I_{n + 1/2}(x)` (DLMF §10.47.7),
//! - `k_n(x) = sqrt(pi / (2x)) * K_{n + 1/2}(x)` (DLMF §10.47.9).
//!
//! Avoids `0/0` cancellation near `x = 0` via power series (DLMF §10.53), uses Miller's downward
//! recurrence (normalized against the larger of `j_0`/`j_1` or log-scaled `i_0`) for `j_n`/`i_n`,
//! stable upward recurrence for `y_n`/`k_n`, and terminating large-`x` expansions (DLMF §10.49)
//! when `(n + 1/2)^2 <= 0.5 * x`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 10 (Spherical Bessel Functions),
//!   `https://dlmf.nist.gov/10.47`, `https://dlmf.nist.gov/10.49`, `https://dlmf.nist.gov/10.51`,
//!   `https://dlmf.nist.gov/10.53`.
//! - Abramowitz, M., & Stegun, I. A. (1964). *Handbook of Mathematical Functions* (Ch. 10).
//!   National Bureau of Standards.
//! - Press, W. H., Teukolsky, S. A., Vetterling, W. T., & Flannery, B. P. (2007).
//!   *Numerical Recipes: The Art of Scientific Computing* (3rd ed., §6.7). Cambridge University
//!   Press.

use std::f64::consts::{FRAC_PI_2, LN_2, PI};

use super::integer::{
    INV_RESCALE_LIMIT, LN_RESCALE_LIMIT, MAX_MILLER_ORDER, MAX_RECURRENCE_ORDER, MAX_SERIES_ITERS, POW2_DN, POW2_STEP, RESCALE_LIMIT,
    hankel_phase_nu0, miller_start,
};
use crate::error::MathError;
use crate::special::gamma::ln_gamma;
use crate::special::work_budget::charge_math_work_step;

/// Spherical Bessel function of the first kind `j_n(x) = sqrt(pi / (2x)) * J_{n + 1/2}(x)` for
/// non-negative integer order `n` and finite real `x` (DLMF §10.47.3, §10.53.1).
///
/// Uses parity `j_n(-x) = (-1)^n j_n(x)` (DLMF §10.47.14) with `j_0(0) = 1` and `j_n(0) = 0` for
/// `n >= 1`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is non-finite, or [`MathError::NotConverged`] if an
/// iterative evaluation exceeds its budget.
pub fn spherical_bessel_j(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let (sign, ax) = if x < 0.0 { (if (n & 1) == 1 { -1.0 } else { 1.0 }, -x) } else { (1.0, x) };
    if ax == 0.0 {
        return Ok(if n == 0 { 1.0 } else { 0.0 });
    }
    let val = spherical_j_pos(n, ax)?;
    Ok(sign * val)
}

/// Spherical Bessel function of the second kind `y_n(x) = sqrt(pi / (2x)) * Y_{n + 1/2}(x)` for
/// non-negative integer order `n` and finite nonzero real `x != 0` (DLMF §10.47.4, §10.51.1).
///
/// Uses parity `y_n(-x) = (-1)^{n + 1} y_n(x)` (DLMF §10.47.14).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x == 0.0` or non-finite, or [`MathError::NotConverged`]
/// if an iterative evaluation exceeds its budget.
pub fn spherical_bessel_y(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let (sign, ax) = if x < 0.0 { (if (n & 1) == 0 { -1.0 } else { 1.0 }, -x) } else { (1.0, x) };
    let val = spherical_y_pos(n, ax)?;
    Ok(sign * val)
}

/// Modified spherical Bessel function of the first kind `i_n(x) = sqrt(pi / (2x)) * I_{n + 1/2}(x)`
/// for non-negative integer order `n` and finite real `x` (DLMF §10.47.7, §10.53.3).
///
/// Uses parity `i_n(-x) = (-1)^n i_n(x)` (DLMF §10.47.14) with `i_0(0) = 1` and `i_n(0) = 0` for
/// `n >= 1`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is non-finite, or [`MathError::NotConverged`] if an
/// iterative evaluation exceeds its budget.
pub fn spherical_bessel_i(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let (sign, ax) = if x < 0.0 { (if (n & 1) == 1 { -1.0 } else { 1.0 }, -x) } else { (1.0, x) };
    if ax == 0.0 {
        return Ok(if n == 0 { 1.0 } else { 0.0 });
    }
    let val = spherical_i_pos(n, ax)?;
    Ok(sign * val)
}

/// Modified spherical Bessel function of the second kind
/// `k_n(x) = sqrt(pi / (2x)) * K_{n + 1/2}(x) = (pi / (2x)) * e^{-x} * sum_{j=0}^n (n+j)! / (j!(n-j)!(2x)^j)`
/// for non-negative integer order `n` and strictly positive finite real `x > 0`
/// (NIST DLMF §10.47.9, §10.49.12, §10.51.4).
///
/// Note: follows the NIST DLMF §10.47.9 / Abramowitz & Stegun §10.2.4 convention (`k_0(x) = (pi / (2x)) e^{-x}`),
/// matching `sqrt(pi / (2x)) * K_{n + 1/2}(x)` uniformly with `j_n`, `y_n`, and `i_n`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x <= 0.0` or non-finite, or [`MathError::NotConverged`]
/// if an iterative evaluation exceeds its budget.
pub fn spherical_bessel_k(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    spherical_k_pos(n, x)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// `ln((2n + 1)!!) = ln Gamma(n + 3/2) - 0.5 * ln(pi) + (n + 1) * ln(2)`.
fn ln_double_factorial_odd(n: u32) -> Result<f64, MathError> {
    if n == 0 {
        return Ok(0.0);
    }
    let nf = f64::from(n);
    Ok(ln_gamma(nf + 1.5)? - 0.5 * PI.ln() + (nf + 1.0) * LN_2)
}

/// Exact terminating Hankel expansion for `(j_n(x), y_n(x))` when `x >= 35` and `(n + 0.5)^2 <= 0.5 * x`
/// (DLMF §10.49.1–2, §10.17.3–4).
fn spherical_jy_hankel(n: u32, x: f64) -> Result<(f64, f64), MathError> {
    let nu = f64::from(n) + 0.5;
    let mu4 = 4.0 * nu * nu;
    let inv_8x = 0.125 / x;
    let mut p_sum = 1.0_f64;
    let mut q_sum = 0.0_f64;
    if n > 0 && (mu4 + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut a_k = 1.0_f64;
        let max_k = n.min(36);
        for k in 1..=max_k {
            charge_math_work_step()?;
            let odd = f64::from(2 * k - 1);
            let next_a = a_k * (mu4 - odd * odd) * inv_8x / f64::from(k);
            if !next_a.is_finite() {
                break;
            }
            a_k = next_a;
            if (k & 1) == 0 {
                let sign = if ((k / 2) & 1) == 0 { 1.0 } else { -1.0 };
                p_sum += sign * a_k;
            } else {
                let sign = if (((k - 1) / 2) & 1) == 0 { 1.0 } else { -1.0 };
                q_sum += sign * a_k;
            }
            if a_k.abs() <= 0.25 * f64::EPSILON * p_sum.abs().max(q_sum.abs()) {
                break;
            }
        }
    }
    // Phase: omega = x - (n + 1) * pi / 2.
    // Using hankel_phase_nu0: (cos(x - pi/4), sin(x - pi/4)), or directly (sin x, cos x)
    // via double-double phase: x = (x - pi/4) + pi/4!
    let (c_m, s_m) = hankel_phase_nu0(x);
    let cos_x = (c_m - s_m) * std::f64::consts::FRAC_1_SQRT_2;
    let sin_x = (s_m + c_m) * std::f64::consts::FRAC_1_SQRT_2;
    // Exact quadrant rotation for omega = x - (n + 1) * pi / 2:
    // n % 4 == 0 => omega = x - pi/2:   cos = sin_x,  sin = -cos_x
    // n % 4 == 1 => omega = x - pi:     cos = -cos_x, sin = -sin_x
    // n % 4 == 2 => omega = x - 3pi/2:  cos = -sin_x, sin = cos_x
    // n % 4 == 3 => omega = x - 2pi:    cos = cos_x,  sin = sin_x
    let (c, s) = match n & 3 {
        0 => (sin_x, -cos_x),
        1 => (-cos_x, -sin_x),
        2 => (-sin_x, cos_x),
        _ => (cos_x, sin_x),
    };
    let inv_x = 1.0 / x;
    Ok((inv_x * (p_sum * c - q_sum * s), inv_x * (p_sum * s + q_sum * c)))
}

fn spherical_j_pos(n: u32, x: f64) -> Result<f64, MathError> {
    if n == 0 {
        return Ok(if x <= 1e-8 { 1.0 - (x * x) / 6.0 } else { x.sin() / x });
    }
    let nf = f64::from(n);
    if x <= 1.0 || x * x <= 2.0 * (nf + 1.5) {
        return spherical_j_series(n, x);
    }
    if n == 1 {
        return Ok((x.sin() / x - x.cos()) / x);
    }
    let nu = nf + 0.5;
    if x >= 35.0 && nu * nu <= 0.5 * x {
        return Ok(spherical_jy_hankel(n, x)?.0);
    }
    spherical_j_miller(n, x)
}

/// Power series for `j_n(x)` (DLMF §10.53.1), cancellation-free for `x^2 <= 2(n + 1.5)`.
fn spherical_j_series(n: u32, x: f64) -> Result<f64, MathError> {
    let nf = f64::from(n);
    let ln_pref = nf * x.ln() - ln_double_factorial_odd(n)?;
    if ln_pref < -750.0 {
        return Ok(0.0);
    }
    if x * x <= f64::EPSILON * (2.0 * nf + 3.0) {
        return Ok(if n == 1 { x / 3.0 } else { ln_pref.exp() });
    }
    let neg_half_x2 = -0.5 * x * x;
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        term *= neg_half_x2 / (kf * (2.0 * nf + 2.0 * kf + 1.0));
        let next = sum + term;
        if term.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE) {
            return Ok(ln_pref.exp() * next);
        }
        sum = next;
    }
    Err(MathError::NotConverged { algorithm: "spherical_j_series", iterations: MAX_SERIES_ITERS })
}

/// Upward recurrence for `j_n(x)` (DLMF §10.51.1), stable while the order stays below `x`
/// (DLMF §3.6(ii), §10.74(iv)). Used where the downward recurrence would need too many steps.
fn spherical_j_upward(n: u32, x: f64) -> Result<f64, MathError> {
    let mut prev = x.sin() / x;
    if n == 0 {
        return Ok(prev);
    }
    let mut curr = (prev - x.cos()) / x;
    for k in 1..n {
        charge_math_work_step()?;
        (prev, curr) = (curr, (2.0 * f64::from(k) + 1.0) / x * curr - prev);
    }
    Ok(curr)
}

/// Miller's downward recurrence for `j_n(x)` (DLMF §10.51.1), normalized by whichever of
/// `j_0(x), j_1(x)` has larger magnitude to avoid dividing near zeros of `sin(x)`.
fn spherical_j_miller(n: u32, x: f64) -> Result<f64, MathError> {
    let m_top_f = miller_start(n, x);
    if m_top_f > f64::from(MAX_MILLER_ORDER) && f64::from(n) < x {
        return spherical_j_upward(n, x);
    }
    if !m_top_f.is_finite() || m_top_f > f64::from(MAX_MILLER_ORDER) {
        return Err(MathError::NotConverged { algorithm: "spherical_j_miller", iterations: MAX_MILLER_ORDER as usize });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let start = m_top_f as u32;
    let inv_x = 1.0 / x;
    let mut y_next = 0.0_f64;
    let mut y_curr = 1.0_f64;
    let mut target = if n == start { 1.0 } else { 0.0 };
    let mut captured = n == start;
    let mut ln_scale_after_target = 0.0_f64;
    let mut y1 = 0.0_f64;

    for k in (1..=start).rev() {
        charge_math_work_step()?;
        if k == 1 {
            y1 = y_curr;
        }
        let y_prev = (f64::from(2 * k + 1) * inv_x) * y_curr - y_next;
        y_next = y_curr;
        y_curr = y_prev;
        if k - 1 == n {
            target = y_curr;
            captured = true;
        }
        if y_curr.abs() > RESCALE_LIMIT {
            y_curr *= INV_RESCALE_LIMIT;
            y_next *= INV_RESCALE_LIMIT;
            y1 *= INV_RESCALE_LIMIT;
            if captured {
                ln_scale_after_target += LN_RESCALE_LIMIT;
            }
        }
    }
    let y0 = y_curr;
    let j0_exact = x.sin() * inv_x;
    let j1_exact = (j0_exact - x.cos()) * inv_x;
    let (exact_ref, y_ref) = if j0_exact.abs() >= j1_exact.abs() { (j0_exact, y0) } else { (j1_exact, y1) };
    if !y_ref.is_finite() || y_ref == 0.0 {
        return Err(MathError::NotConverged { algorithm: "spherical_j_miller", iterations: start as usize });
    }
    if ln_scale_after_target == 0.0 {
        Ok(target * (exact_ref / y_ref))
    } else if target == 0.0 || exact_ref == 0.0 {
        Ok(0.0)
    } else {
        let sign = (target.signum() * exact_ref.signum()) * y_ref.signum();
        let ln_mag = target.abs().ln() + exact_ref.abs().ln() - y_ref.abs().ln() - ln_scale_after_target;
        Ok(sign * ln_mag.exp())
    }
}

fn spherical_y_pos(n: u32, x: f64) -> Result<f64, MathError> {
    if n == 0 {
        return Ok(-x.cos() / x);
    }
    let nf = f64::from(n);
    let nu = nf + 0.5;
    if x >= 35.0 && nu * nu <= 0.5 * x {
        return Ok(spherical_jy_hankel(n, x)?.1);
    }
    if n > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "spherical_y_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    // DLMF §10.52.2: y_n(x) ~ -(2n - 1)!! / x^{n + 1} as x -> 0+; for n >= 1 and x < 1e-160,
    // |y_n(x)| >= 1 / x^2 > 1e320 > f64::MAX.
    if x < 1e-160 {
        return Ok(f64::NEG_INFINITY);
    }
    let inv_x = 1.0 / x;
    let y0 = -x.cos() * inv_x;
    let y1 = -(x.cos() * inv_x + x.sin()) * inv_x;
    if n == 1 {
        return Ok(y1);
    }
    let mut y_prev = y0;
    let mut y_curr = y1;
    for k in 1..n {
        charge_math_work_step()?;
        let y_next = (f64::from(2 * k + 1) * inv_x) * y_curr - y_prev;
        if !y_next.is_finite() {
            return Ok(y_next);
        }
        y_prev = y_curr;
        y_curr = y_next;
    }
    Ok(y_curr)
}

fn spherical_i_pos(n: u32, x: f64) -> Result<f64, MathError> {
    if n == 0 {
        if x <= 1e-8 {
            return Ok(1.0 + (x * x) / 6.0);
        }
        if x <= 20.0 {
            return Ok(x.sinh() / x);
        }
        return Ok((x - (2.0 * x).ln()).exp());
    }
    let nf = f64::from(n);
    if x <= 1.0 || x * x <= 2.0 * (nf + 1.5) {
        return spherical_i_series(n, x);
    }
    let nu = nf + 0.5;
    if x >= 40.0 && nu * nu <= 0.5 * x {
        if x > 720.0 {
            return Ok(f64::INFINITY);
        }
        return spherical_i_asymptotic(n, x);
    }
    spherical_i_miller(n, x)
}

/// Strictly positive power series for `i_n(x)` (DLMF §10.53.3) with dynamic log-rescaling.
fn spherical_i_series(n: u32, x: f64) -> Result<f64, MathError> {
    let nf = f64::from(n);
    let ln_pref = nf * x.ln() - ln_double_factorial_odd(n)?;
    if ln_pref > 715.0 {
        return Ok(f64::INFINITY);
    }
    if x * x <= f64::EPSILON * (2.0 * nf + 3.0) {
        if ln_pref < -750.0 {
            return Ok(0.0);
        }
        return Ok(if n == 1 { x / 3.0 } else { ln_pref.exp() });
    }
    let half_x2 = 0.5 * x * x;
    if ln_pref + half_x2 / (2.0 * nf + 3.0) < -750.0 {
        return Ok(0.0);
    }
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut log_scale = 0.0_f64;
    for k in 1..=MAX_SERIES_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let ratio = half_x2 / (kf * (2.0 * nf + 2.0 * kf + 1.0));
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
    Err(MathError::NotConverged { algorithm: "spherical_i_series", iterations: MAX_SERIES_ITERS })
}

/// Large-argument terminating expansion for `i_n(x)` when `x >= 40` and `(n + 0.5)^2 <= 0.5 * x`
/// (DLMF §10.49.8; `e^{-2x} <= e^{-80} < 1e-34` is negligible).
fn spherical_i_asymptotic(n: u32, x: f64) -> Result<f64, MathError> {
    let nu = f64::from(n) + 0.5;
    let mu4 = 4.0 * nu * nu;
    let inv_8x = 0.125 / x;
    let mut sum = 1.0_f64;
    if (mu4 + 1.0) * inv_8x > 0.25 * f64::EPSILON {
        let mut term = 1.0_f64;
        let max_k = n.min(36);
        for k in 1..=max_k {
            charge_math_work_step()?;
            let odd = f64::from(2 * k - 1);
            let next = -term * (mu4 - odd * odd) * inv_8x / f64::from(k);
            if !next.is_finite() {
                break;
            }
            term = next;
            sum += term;
            if term.abs() <= 0.25 * f64::EPSILON * sum.abs() {
                break;
            }
        }
    }
    Ok((x - (2.0 * x).ln() + sum.ln()).exp())
}

/// Strictly positive Miller downward recurrence for `i_n(x)` (DLMF §10.51.4), normalized against
/// `i_0(x)` with log-rescaling so intermediate overflow never corrupts high-order values.
fn spherical_i_miller(n: u32, x: f64) -> Result<f64, MathError> {
    let base = f64::from(n).max(x.ceil());
    let margin = 44.0 + (2.6 * base.sqrt()).ceil();
    let m_top_f = base + margin;
    if !m_top_f.is_finite() || m_top_f > f64::from(MAX_MILLER_ORDER) {
        return Err(MathError::NotConverged { algorithm: "spherical_i_miller", iterations: MAX_MILLER_ORDER as usize });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let start = m_top_f as u32;
    let inv_x = 1.0 / x;
    let mut y_next = 0.0_f64;
    let mut y_curr = 1.0_f64;
    let mut target = if n == start { 1.0 } else { 0.0 };
    let mut captured = n == start;
    let mut ln_scale_after_target = 0.0_f64;

    for k in (1..=start).rev() {
        charge_math_work_step()?;
        let y_prev = (f64::from(2 * k + 1) * inv_x) * y_curr + y_next;
        y_next = y_curr;
        y_curr = y_prev;
        if k - 1 == n {
            target = y_curr;
            captured = true;
        }
        if y_curr > RESCALE_LIMIT {
            y_curr *= INV_RESCALE_LIMIT;
            y_next *= INV_RESCALE_LIMIT;
            if captured {
                ln_scale_after_target += LN_RESCALE_LIMIT;
            }
        }
    }
    let y0 = y_curr;
    if !y0.is_finite() || y0 <= 0.0 {
        return Err(MathError::NotConverged { algorithm: "spherical_i_miller", iterations: start as usize });
    }
    if x <= 20.0 && ln_scale_after_target == 0.0 {
        return Ok(target * ((x.sinh() * inv_x) / y0));
    }
    let ln_i0 = if x <= 20.0 { (x.sinh() * inv_x).ln() } else { x - (2.0 * x).ln() };
    let ln_val = ln_i0 + target.ln() - y0.ln() - ln_scale_after_target;
    if ln_val > 715.0 { Ok(f64::INFINITY) } else { Ok(ln_val.exp()) }
}

/// Strictly positive upward recurrence for `k_n(x)` (DLMF §10.49.12, §10.51.4) carrying an
/// explicit `log_scale` offset and split `exp(-x/2)` subnormal preservation.
fn spherical_k_pos(n: u32, x: f64) -> Result<f64, MathError> {
    let nf = f64::from(n);
    let nu = nf + 0.5;
    if x > 746.0 && nu * nu <= 0.5 * x {
        return Ok(0.0);
    }
    if n >= 1 && x < 1e-160 {
        return Ok(f64::INFINITY);
    }
    let inv_x = 1.0 / x;
    let ek0 = FRAC_PI_2 * inv_x;
    if n == 0 {
        return if x > 650.0 {
            let h = (-0.5 * x).exp();
            Ok((ek0 * h) * h)
        } else {
            Ok(ek0 * (-x).exp())
        };
    }
    let ek1 = ek0 * (1.0 + inv_x);
    if n == 1 {
        return if x > 650.0 {
            let h = (-0.5 * x).exp();
            Ok((ek1 * h) * h)
        } else {
            Ok(ek1 * (-x).exp())
        };
    }
    if n > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "spherical_k_upward", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    let mut k_prev = ek0;
    let mut k_curr = ek1;
    let mut pow2_scale = 0_i32;
    for k in 1..n {
        charge_math_work_step()?;
        while k_curr.is_finite() && k_curr > 0.0 && (k_curr > RESCALE_LIMIT || (x < 1.0 && k_curr > 1e250 * x)) {
            k_prev *= POW2_DN;
            k_curr *= POW2_DN;
            pow2_scale = pow2_scale.saturating_add(POW2_STEP);
            if f64::from(pow2_scale) * LN_2 - x + k_curr.ln() > 715.0 {
                return Ok(f64::INFINITY);
            }
        }
        let k_next = k_prev + (f64::from(2 * k + 1) * k_curr) / x;
        k_prev = k_curr;
        k_curr = k_next;
        if !k_curr.is_finite() {
            return Ok(f64::INFINITY);
        }
    }
    if x <= 650.0 {
        return Ok(crate::scale_pow2(k_curr * (-x).exp(), pow2_scale));
    }
    if pow2_scale == 0 {
        let h = (-0.5 * x).exp();
        Ok((k_curr * h) * h)
    } else {
        Ok((f64::from(pow2_scale) * LN_2 - x + k_curr.ln()).exp())
    }
}

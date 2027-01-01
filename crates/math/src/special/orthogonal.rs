//! Classical orthogonal polynomials (Legendre `P_n`, Chebyshev `T_n`/`U_n`, Clenshaw Chebyshev
//! series evaluation, generalized Laguerre `L_n^{(alpha)}`, and physicists'/probabilists' Hermite
//! `H_n`/`He_n`) in pure IEEE-754 `f64`.
//!
//! All iterative recurrences are metered through [`charge_math_work_step`] so untrusted callers
//! inside [`crate::special::with_math_work_budget`] cannot hide unbounded polynomial degree loops,
//! and use exact power-of-two rescaling (`2^±512`) so intermediate magnitudes never overflow into
//! `Inf - Inf = NaN` while preserving exact binary64 mantissa bits and overflow signs.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 18 (Orthogonal Polynomials),
//!   `https://dlmf.nist.gov/18` (§18.5 Explicit Representations, §18.6 Symmetry/Values at Special
//!   Points, §18.7 Interrelations and Other Representations, §18.9 Recurrence Relations and
//!   Derivatives), and §3.11 (Clenshaw's Algorithm), `https://dlmf.nist.gov/3.11`.
//! - Olver, F. W. J., Lozier, D. W., Boisvert, R. F., & Clark, C. W. (eds.) (2010).
//!   *NIST Handbook of Mathematical Functions*. Cambridge University Press.
//! - Szegő, G. (1975). *Orthogonal Polynomials* (4th ed.). American Mathematical Society.
//! - Clenshaw, C. W. (1955). A note on the summation of Chebyshev series.
//!   *Mathematical Tables and Other Aids to Computation*, 9(51), 118–120.
//! - Gil, A., Segura, J., & Temme, N. M. (2007). *Numerical Methods for Special Functions*.
//!   SIAM, §3.7.1 Algorithm 3.2 (pp. 78–79).
//! - Oliver, J. (1977). An error analysis of the modified Clenshaw method for evaluating Chebyshev
//!   and Fourier series. *Journal of the Institute of Mathematics and Its Applications*, 20(3),
//!   379–391.

use std::f64::consts::LN_2;

use crate::error::MathError;
use crate::special::work_budget::charge_math_work_step;
use crate::{normalize_zero, scale_pow2};

/// Maximum polynomial degree permitted for unmetered three-term recurrences (`O(n)` work cap,
/// matching `bessel::MAX_RECURRENCE_ORDER`).
const MAX_RECURRENCE_ORDER: u32 = 200_000;

/// Degree threshold up to which `chebyshev_t` / `chebyshev_u` use the metered three-term
/// recurrence; above this threshold they switch to the `O(1)` trigonometric/hyperbolic form
/// (DLMF §18.5.E1–E2).
const CHEBYSHEV_RECURRENCE_MAX_N: u32 = 64;

/// Exact power-of-two rescaling factors (`2^512` and `2^-512`) incurring zero mantissa rounding.
const SCALE_UP: f64 = f64::from_bits(0x5ff0_0000_0000_0000);
const SCALE_DN: f64 = f64::from_bits(0x1ff0_0000_0000_0000);

/// Largest `ln(y)` whose `exp(ln_y)` stays finite in binary64 (`ln(f64::MAX)`).
const EXP_OVERFLOW_LN: f64 = 709.782_712_893_384;

/// Threshold above which `|x|^2 > f64::MAX` for degree `n >= 2` (Legendre/Chebyshev/Hermite).
const HUGE_X_OVERFLOW: f64 = 1e155;

/// Rescale a pair of recurrence state values by an exact power of two (`2^±512`) to prevent
/// intermediate overflow or underflow without changing any mantissa bits.
#[inline]
fn rescale_pair_pow2(a: &mut f64, b: &mut f64, exp2: &mut i32) {
    let peak = a.abs().max(b.abs());
    if peak > 1e150 {
        *a *= SCALE_DN;
        *b *= SCALE_DN;
        *exp2 = exp2.saturating_add(512);
    } else if peak > 0.0 && peak < 1e-150 {
        *a *= SCALE_UP;
        *b *= SCALE_UP;
        *exp2 = exp2.saturating_sub(512);
    }
}

/// Rescale a triple of coupled recurrence state values by an exact power of two (`2^±512`).
#[inline]
fn rescale_triple_pow2(a: &mut f64, b: &mut f64, c: &mut f64, exp2: &mut i32) {
    let peak = a.abs().max(b.abs()).max(c.abs());
    if peak > 1e150 {
        *a *= SCALE_DN;
        *b *= SCALE_DN;
        *c *= SCALE_DN;
        *exp2 = exp2.saturating_add(512);
    } else if peak > 0.0 && peak < 1e-150 {
        *a *= SCALE_UP;
        *b *= SCALE_UP;
        *c *= SCALE_UP;
        *exp2 = exp2.saturating_sub(512);
    }
}

/// Reapply an accumulated binary exponent `2^exp2` in `O(1)` time without looping when the final
/// value is guaranteed to overflow or underflow binary64.
#[inline]
fn unscale_pow2(v: f64, exp2: i32) -> f64 {
    if v == 0.0 || !v.is_finite() || exp2 == 0 {
        return v;
    }
    if exp2 > 2_200 {
        return f64::INFINITY.copysign(v);
    }
    if exp2 < -2_200 {
        return 0.0;
    }
    scale_pow2(v, exp2)
}

/// Compute `(P_n(x), P_{n-1}(x))` using the direct three-term Legendre recurrence (DLMF §18.9.E1),
/// bit-identical to the Gauss-Legendre root-finding recurrence used in [`crate::quad`].
#[inline]
pub(crate) fn legendre_p_and_prev(n: usize, x: f64) -> (f64, f64) {
    if n == 0 {
        return (1.0, 0.0);
    }
    let mut p_prev = 1.0_f64;
    let mut p_curr = x;
    for k in 2..=n {
        let kf = k as f64;
        let p_next = ((2.0 * kf - 1.0) * x * p_curr - (kf - 1.0) * p_prev) / kf;
        p_prev = p_curr;
        p_curr = p_next;
    }
    (p_curr, p_prev)
}

/// Legendre polynomial `P_n(x)` for non-negative integer degree `n` and finite real `x`
/// (DLMF §18.6.E1, §18.9.E1).
///
/// Uses parity `P_n(-x) = (-1)^n P_n(x)`, exact endpoints `P_n(±1) = (±1)^n`, and the metered
/// three-term recurrence `k P_k(x) = (2k - 1) x P_{k-1}(x) - (k - 1) P_{k-2}(x)` with power-of-two
/// rescaling for `|x| > 1` so genuine overflows return signed `±Inf` rather than `NaN`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if `n` exceeds the recurrence cap or an active [`crate::special::with_math_work_budget`] is
/// exhausted.
pub fn legendre_p(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero(x));
    }
    let sign = if x < 0.0 && (n & 1) == 1 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax == 1.0 {
        return Ok(sign);
    }
    if ax == 0.0 && (n & 1) == 1 {
        return Ok(0.0);
    }
    if ax >= HUGE_X_OVERFLOW {
        return Ok(sign * f64::INFINITY);
    }
    if n > MAX_RECURRENCE_ORDER {
        if ax > 1.0 && f64::from(n) * ax.ln() > 710.0 {
            return Ok(sign * f64::INFINITY);
        }
        return Err(MathError::NotConverged { algorithm: "legendre_p", iterations: MAX_RECURRENCE_ORDER as usize });
    }

    if ax <= 1.0 {
        let mut p_prev = 1.0_f64;
        let mut p_curr = ax;
        for k in 2..=n {
            charge_math_work_step()?;
            let kf = f64::from(k);
            let p_next = ((2.0 * kf - 1.0) * ax * p_curr - (kf - 1.0) * p_prev) / kf;
            p_prev = p_curr;
            p_curr = p_next;
        }
        return Ok(normalize_zero(sign * p_curr));
    }

    // For ax > 1, P_k(ax) > 0 is strictly increasing with k; rescale by 2^-512 to prevent
    // intermediate overflow and short-circuit once magnitude is guaranteed > f64::MAX.
    let mut p_prev = 1.0_f64;
    let mut p_curr = ax;
    let mut exp2 = 0_i32;
    for k in 2..=n {
        charge_math_work_step()?;
        rescale_pair_pow2(&mut p_prev, &mut p_curr, &mut exp2);
        if exp2 > 1_600 {
            return Ok(sign * f64::INFINITY);
        }
        let kf = f64::from(k);
        let a_coeff = 2.0 - 1.0 / kf;
        let b_coeff = 1.0 - 1.0 / kf;
        let p_next = (a_coeff * p_curr) * ax - b_coeff * p_prev;
        if !p_next.is_finite() {
            return Ok(sign * f64::INFINITY);
        }
        p_prev = p_curr;
        p_curr = p_next;
    }
    Ok(normalize_zero(sign * unscale_pow2(p_curr, exp2)))
}

/// Evaluate `(P_n(x), P'_n(x))` simultaneously for non-negative integer degree `n` and finite real
/// `x` (DLMF §18.6.E1, §18.9.E1, §18.9.E18).
///
/// Handles the exact endpoints `x = ±1` in `O(1)` via `P'_n(1) = n(n + 1)/2` and
/// `P'_n(-1) = (-1)^{n-1} n(n + 1)/2` without `0/0` division, and uses the cancellation-free
/// coupled recurrence `P'_k(x) = x P'_{k-1}(x) + k P_{k-1}(x)` (DLMF §18.9.E18) elsewhere so
/// derivatives remain accurate even arbitrarily close to `|x| = 1`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if `n` exceeds the recurrence cap or an active [`crate::special::with_math_work_budget`] is
/// exhausted.
pub fn legendre_p_and_deriv(n: u32, x: f64) -> Result<(f64, f64), MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok((1.0, 0.0));
    }
    if n == 1 {
        return Ok((normalize_zero(x), 1.0));
    }
    let p_sign = if x < 0.0 && (n & 1) == 1 { -1.0 } else { 1.0 };
    let dp_sign = if x < 0.0 && (n & 1) == 0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax == 1.0 {
        let nf = f64::from(n);
        let dp_mag = 0.5 * nf * (nf + 1.0);
        return Ok((p_sign, normalize_zero(dp_sign * dp_mag)));
    }
    if ax >= HUGE_X_OVERFLOW {
        if n == 2 {
            return Ok((f64::INFINITY, normalize_zero(3.0 * x)));
        }
        return Ok((p_sign * f64::INFINITY, dp_sign * f64::INFINITY));
    }
    if n > MAX_RECURRENCE_ORDER {
        if ax > 1.0 && f64::from(n) * ax.ln() > 710.0 {
            return Ok((p_sign * f64::INFINITY, dp_sign * f64::INFINITY));
        }
        return Err(MathError::NotConverged { algorithm: "legendre_p_and_deriv", iterations: MAX_RECURRENCE_ORDER as usize });
    }

    if ax <= 1.0 {
        let mut p_prev = 1.0_f64;
        let mut p_curr = ax;
        let mut dp_curr = 1.0_f64;
        for k in 2..=n {
            charge_math_work_step()?;
            let kf = f64::from(k);
            let dp_next = ax.mul_add(dp_curr, kf * p_curr);
            let p_next = ((2.0 * kf - 1.0) * ax * p_curr - (kf - 1.0) * p_prev) / kf;
            p_prev = p_curr;
            p_curr = p_next;
            dp_curr = dp_next;
        }
        return Ok((normalize_zero(p_sign * p_curr), normalize_zero(dp_sign * dp_curr)));
    }

    let mut p_prev = 1.0_f64;
    let mut p_curr = ax;
    let mut dp_curr = 1.0_f64;
    let mut exp2 = 0_i32;
    for k in 2..=n {
        charge_math_work_step()?;
        rescale_triple_pow2(&mut p_prev, &mut p_curr, &mut dp_curr, &mut exp2);
        if exp2 > 1_600 {
            return Ok((p_sign * f64::INFINITY, dp_sign * f64::INFINITY));
        }
        let kf = f64::from(k);
        let a_coeff = 2.0 - 1.0 / kf;
        let b_coeff = 1.0 - 1.0 / kf;
        let dp_next = ax * dp_curr + kf * p_curr;
        let p_next = (a_coeff * p_curr) * ax - b_coeff * p_prev;
        if !p_next.is_finite() || !dp_next.is_finite() {
            return Ok((normalize_zero(p_sign * unscale_pow2(p_next, exp2)), normalize_zero(dp_sign * unscale_pow2(dp_next, exp2))));
        }
        p_prev = p_curr;
        p_curr = p_next;
        dp_curr = dp_next;
    }
    Ok((normalize_zero(p_sign * unscale_pow2(p_curr, exp2)), normalize_zero(dp_sign * unscale_pow2(dp_curr, exp2))))
}

/// Chebyshev polynomial of the first kind `T_n(x)` for non-negative integer degree `n` and finite
/// real `x` (DLMF §18.5.E1, §18.9.E1).
///
/// Uses the metered three-term recurrence `T_k(x) = 2 x T_{k-1}(x) - T_{k-2}(x)` for `n <= 64`,
/// and the `O(1)` trigonometric (`cos(n acos(x))` for `|x| < 1`) and hyperbolic
/// (`cosh(n acosh(|x|))` for `|x| > 1`) representations for larger degrees.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if an active [`crate::special::with_math_work_budget`] is exhausted.
pub fn chebyshev_t(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero(x));
    }
    let sign = if x < 0.0 && (n & 1) == 1 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax == 1.0 {
        return Ok(sign);
    }
    if ax == 0.0 {
        if (n & 1) == 1 {
            return Ok(0.0);
        }
        return Ok(if ((n >> 1) & 1) == 0 { 1.0 } else { -1.0 });
    }
    if ax >= HUGE_X_OVERFLOW {
        return Ok(sign * f64::INFINITY);
    }

    if n > CHEBYSHEV_RECURRENCE_MAX_N {
        charge_math_work_step()?;
        let val = if ax < 1.0 {
            (f64::from(n) * ax.acos()).cos()
        } else {
            let u = if ax > 1e150 { ax.ln() + LN_2 } else { ax.acosh() };
            let nu = f64::from(n) * u;
            if nu > 710.5 { f64::INFINITY } else { nu.cosh() }
        };
        return Ok(normalize_zero(sign * val));
    }

    let two_ax = 2.0 * ax;
    if ax < 1.0 {
        let mut t_prev = 1.0_f64;
        let mut t_curr = ax;
        for _ in 2..=n {
            charge_math_work_step()?;
            let t_next = two_ax.mul_add(t_curr, -t_prev);
            t_prev = t_curr;
            t_curr = t_next;
        }
        return Ok(normalize_zero(sign * t_curr));
    }

    let mut t_prev = 1.0_f64;
    let mut t_curr = ax;
    let mut exp2 = 0_i32;
    for _ in 2..=n {
        charge_math_work_step()?;
        rescale_pair_pow2(&mut t_prev, &mut t_curr, &mut exp2);
        if exp2 > 1_600 {
            return Ok(sign * f64::INFINITY);
        }
        let t_next = two_ax * t_curr - t_prev;
        if !t_next.is_finite() {
            return Ok(sign * f64::INFINITY);
        }
        t_prev = t_curr;
        t_curr = t_next;
    }
    Ok(normalize_zero(sign * unscale_pow2(t_curr, exp2)))
}

/// Chebyshev polynomial of the second kind `U_n(x)` for non-negative integer degree `n` and finite
/// real `x` (DLMF §18.5.E2, §18.9.E1).
///
/// Uses the metered three-term recurrence `U_k(x) = 2 x U_{k-1}(x) - U_{k-2}(x)` for `n <= 64`,
/// and the `O(1)` trigonometric (`sin((n + 1) acos(x)) / sqrt(1 - x^2)` for `|x| < 1`) and
/// log-guarded hyperbolic (`sinh((n + 1) acosh(|x|)) / sqrt(x^2 - 1)` for `|x| > 1`) forms for
/// larger degrees.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if an active [`crate::special::with_math_work_budget`] is exhausted.
pub fn chebyshev_u(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero(2.0 * x));
    }
    let sign = if x < 0.0 && (n & 1) == 1 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax == 1.0 {
        return Ok(normalize_zero(sign * (f64::from(n) + 1.0)));
    }
    if ax == 0.0 {
        if (n & 1) == 1 {
            return Ok(0.0);
        }
        return Ok(if ((n >> 1) & 1) == 0 { 1.0 } else { -1.0 });
    }
    if ax >= HUGE_X_OVERFLOW {
        return Ok(sign * f64::INFINITY);
    }

    if n > CHEBYSHEV_RECURRENCE_MAX_N {
        charge_math_work_step()?;
        let n1 = f64::from(n) + 1.0;
        let val = if ax < 1.0 {
            let theta = ax.acos();
            let sin_theta = ((1.0 - ax) * (1.0 + ax)).sqrt();
            (n1 * theta).sin() / sin_theta
        } else {
            let u = if ax > 1e150 { ax.ln() + LN_2 } else { ax.acosh() };
            let n1u = n1 * u;
            if n1u <= 700.0 {
                let sinh_u = ((ax - 1.0) * (ax + 1.0)).sqrt();
                n1u.sinh() / sinh_u
            } else {
                // Avoid spurious `Inf / sinh(u)` when `sinh((n + 1) u)` overflows while the ratio
                // `U_n(ax)` is still finite (e.g. `n = 71, x = 1e4`), and avoid `(ax - 1)*(ax + 1)`
                // overflow for `1e150 < ax < 1e155`.
                let ln_sinh_u = if ax > 1e150 { ax.ln() } else { 0.5 * ((ax - 1.0) * (ax + 1.0)).ln() };
                let ln_val = n1u - LN_2 - ln_sinh_u;
                if ln_val > EXP_OVERFLOW_LN { f64::INFINITY } else { ln_val.exp() }
            }
        };
        return Ok(normalize_zero(sign * val));
    }

    let two_ax = 2.0 * ax;
    if ax < 1.0 {
        let mut u_prev = 1.0_f64;
        let mut u_curr = two_ax;
        for _ in 2..=n {
            charge_math_work_step()?;
            let u_next = two_ax.mul_add(u_curr, -u_prev);
            u_prev = u_curr;
            u_curr = u_next;
        }
        return Ok(normalize_zero(sign * u_curr));
    }

    let mut u_prev = 1.0_f64;
    let mut u_curr = two_ax;
    let mut exp2 = 0_i32;
    for _ in 2..=n {
        charge_math_work_step()?;
        rescale_pair_pow2(&mut u_prev, &mut u_curr, &mut exp2);
        if exp2 > 1_600 {
            return Ok(sign * f64::INFINITY);
        }
        let u_next = two_ax * u_curr - u_prev;
        if !u_next.is_finite() {
            return Ok(sign * f64::INFINITY);
        }
        u_prev = u_curr;
        u_curr = u_next;
    }
    Ok(normalize_zero(sign * unscale_pow2(u_curr, exp2)))
}

/// Evaluate a finite Chebyshev series `sum_{k=0}^{m-1} coeffs[k] * T_k(x)` (where `coeffs[0]` is
/// the full constant term `c_0`, not halved) via Clenshaw's backward recurrence (DLMF §3.11.E2;
/// Clenshaw 1955) with Reinsch's Modified Clenshaw stabilization near the endpoints `x = ±1`
/// (Gil, Segura & Temme 2007, §3.7.1 Algorithm 3.2, pp. 78–79; Oliver 1977).
///
/// - For `0.5 < x <= 1.0`: accumulates differences `d_r = b_r - b_{r+1}` with exact `t = 2 (x - 1)`
///   (by Sterbenz's lemma) to suppress endpoint rounding amplification near `x = +1`.
/// - For `-1.0 <= x < -0.5`: accumulates sums `d_r = b_r + b_{r+1}` with exact `t = 2 (x + 1)` to
///   suppress endpoint rounding amplification near `x = -1`.
/// - For `|x| <= 0.5`, `|x| > 1.0`, and `NaN`: uses standard FMA Clenshaw recurrence.
///
/// Propagates `NaN` in `x` or any coefficient, and returns `0.0` for empty `coeffs` when `x` is
/// not `NaN`.
#[inline]
#[must_use]
pub fn clenshaw_chebyshev(coeffs: &[f64], x: f64) -> f64 {
    let Some((&c0, rest)) = coeffs.split_first() else {
        return if x.is_nan() { f64::NAN } else { 0.0 };
    };
    if rest.is_empty() {
        return if x.is_nan() { f64::NAN } else { c0 };
    }
    if x > 0.5 && x <= 1.0 {
        let t = 2.0 * (x - 1.0);
        let mut d = 0.0_f64;
        let mut b = 0.0_f64;
        for &ck in rest.iter().rev() {
            d = t.mul_add(b, d) + ck;
            b += d;
        }
        (x - 1.0).mul_add(b, d) + c0
    } else if (-1.0..-0.5).contains(&x) {
        let t = 2.0 * (x + 1.0);
        let mut d = 0.0_f64;
        let mut b = 0.0_f64;
        for &ck in rest.iter().rev() {
            d = t.mul_add(b, -d) + ck;
            b = d - b;
        }
        (x + 1.0).mul_add(b, -d) + c0
    } else {
        let two_x = 2.0 * x;
        let mut b1 = 0.0_f64;
        let mut b2 = 0.0_f64;
        for &ck in rest.iter().rev() {
            let b0 = two_x.mul_add(b1, ck - b2);
            b2 = b1;
            b1 = b0;
        }
        x.mul_add(b1, c0 - b2)
    }
}

/// Generalized (associated) Laguerre polynomial `L_n^{(alpha)}(x)` for non-negative integer degree
/// `n`, finite real parameter `alpha`, and finite real `x` (DLMF §18.9.E1).
///
/// Evaluates the metered three-term recurrence
/// `k L_k^{(alpha)}(x) = (2k - 1 + alpha - x) L_{k-1}^{(alpha)}(x) - (k - 1 + alpha) L_{k-2}^{(alpha)}(x)`
/// with exact power-of-two rescaling so intermediate magnitudes cannot overflow into `NaN`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `alpha` is non-finite, [`MathError::DomainError`] if
/// `x` is non-finite, or [`MathError::NotConverged`] if `n` exceeds the recurrence cap or an
/// active [`crate::special::with_math_work_budget`] is exhausted.
pub fn laguerre_l(n: u32, alpha: f64, x: f64) -> Result<f64, MathError> {
    if !alpha.is_finite() {
        return Err(MathError::InvalidParameter { name: "alpha", value: alpha });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero((alpha - x) + 1.0));
    }
    if n > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "laguerre_l", iterations: MAX_RECURRENCE_ORDER as usize });
    }

    let mut l_prev = 1.0_f64;
    let mut l_curr = (alpha - x) + 1.0;
    let mut exp2 = 0_i32;
    if !l_curr.is_finite() {
        // Only possible when |alpha - x| overflows f64 (e.g. alpha = 1e308, x = -1e308).
        l_prev *= SCALE_DN;
        l_curr = (alpha * SCALE_DN - x * SCALE_DN) + SCALE_DN;
        exp2 = 512;
    }

    let large_param = alpha.abs() > 1e150 || x.abs() > 1e150;
    for k in 2..=n {
        charge_math_work_step()?;
        rescale_pair_pow2(&mut l_prev, &mut l_curr, &mut exp2);
        let kf = f64::from(k);
        let (c1, c2) = if large_param {
            ((2.0 - 1.0 / kf) + (alpha / kf - x / kf), (1.0 - 1.0 / kf) + alpha / kf)
        } else {
            (((2.0 * kf - 1.0) + (alpha - x)) / kf, ((kf - 1.0) + alpha) / kf)
        };
        let mut l_next = c1 * l_curr - c2 * l_prev;
        // If |c1| or |c2| is huge (~1e300), one or two exact 2^-512 rescalings keep the step finite.
        let mut retries = 0_u8;
        while !l_next.is_finite() && retries < 2 {
            l_prev *= SCALE_DN;
            l_curr *= SCALE_DN;
            exp2 = exp2.saturating_add(512);
            l_next = c1 * l_curr - c2 * l_prev;
            retries += 1;
        }
        if !l_next.is_finite() {
            return Ok(l_next);
        }
        l_prev = l_curr;
        l_curr = l_next;
    }
    Ok(normalize_zero(unscale_pow2(l_curr, exp2)))
}

/// Physicists' Hermite polynomial `H_n(x)` for non-negative integer degree `n` and finite real `x`
/// (DLMF §18.7.E19, §18.9.E1).
///
/// Uses parity `H_n(-x) = (-1)^n H_n(x)`, exact `H_{2m+1}(0) = 0`, and the metered three-term
/// recurrence `H_k(x) = 2 x H_{k-1}(x) - 2(k - 1) H_{k-2}(x)` with exact power-of-two rescaling
/// so intermediate overflow never produces `NaN` and genuine overflow preserves the exact sign.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if `n` exceeds the recurrence cap or an active [`crate::special::with_math_work_budget`] is
/// exhausted.
pub fn hermite_h(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero(2.0 * x));
    }
    let sign = if x < 0.0 && (n & 1) == 1 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax == 0.0 {
        if (n & 1) == 1 {
            return Ok(0.0);
        }
        // |H_{2m}(0)| = (2m)! / m!; overflows f64 for 2m >= 272 (270!/135! ~ 2.4e308 > f64::MAX).
        if n >= 270 {
            let zero_sign = if ((n >> 1) & 1) == 0 { 1.0 } else { -1.0 };
            return Ok(zero_sign * f64::INFINITY);
        }
    }
    if n > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "hermite_h", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    if ax >= HUGE_X_OVERFLOW {
        return Ok(sign * f64::INFINITY);
    }

    let two_ax = 2.0 * ax;
    let mut h_prev = 1.0_f64;
    let mut h_curr = two_ax;
    let mut exp2 = 0_i32;
    for k in 2..=n {
        charge_math_work_step()?;
        rescale_pair_pow2(&mut h_prev, &mut h_curr, &mut exp2);
        let kf = f64::from(k);
        let h_next = two_ax * h_curr - 2.0 * (kf - 1.0) * h_prev;
        if !h_next.is_finite() {
            return Ok(sign * h_next);
        }
        h_prev = h_curr;
        h_curr = h_next;
    }
    Ok(normalize_zero(sign * unscale_pow2(h_curr, exp2)))
}

/// Probabilists' Hermite polynomial `He_n(x)` for non-negative integer degree `n` and finite real
/// `x` (DLMF §18.7.E20, §18.9.E1), satisfying `H_n(x) = 2^{n/2} He_n(sqrt(2) x)`.
///
/// Uses parity `He_n(-x) = (-1)^n He_n(x)`, exact `He_{2m+1}(0) = 0`, and the metered three-term
/// recurrence `He_k(x) = x He_{k-1}(x) - (k - 1) He_{k-2}(x)` with exact power-of-two rescaling.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN` or infinite, or [`MathError::NotConverged`]
/// if `n` exceeds the recurrence cap or an active [`crate::special::with_math_work_budget`] is
/// exhausted.
pub fn hermite_he(n: u32, x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero(x));
    }
    let sign = if x < 0.0 && (n & 1) == 1 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax == 0.0 {
        if (n & 1) == 1 {
            return Ok(0.0);
        }
        // |He_{2m}(0)| = (2m - 1)!!; overflows f64 for 2m >= 302 (301!! ~ 1.1e309 > f64::MAX).
        if n >= 302 {
            let zero_sign = if ((n >> 1) & 1) == 0 { 1.0 } else { -1.0 };
            return Ok(zero_sign * f64::INFINITY);
        }
    }
    if n > MAX_RECURRENCE_ORDER {
        return Err(MathError::NotConverged { algorithm: "hermite_he", iterations: MAX_RECURRENCE_ORDER as usize });
    }
    if ax >= HUGE_X_OVERFLOW {
        return Ok(sign * f64::INFINITY);
    }

    let mut h_prev = 1.0_f64;
    let mut h_curr = ax;
    let mut exp2 = 0_i32;
    for k in 2..=n {
        charge_math_work_step()?;
        rescale_pair_pow2(&mut h_prev, &mut h_curr, &mut exp2);
        let kf = f64::from(k);
        let h_next = ax * h_curr - (kf - 1.0) * h_prev;
        if !h_next.is_finite() {
            return Ok(sign * h_next);
        }
        h_prev = h_curr;
        h_curr = h_next;
    }
    Ok(normalize_zero(sign * unscale_pow2(h_curr, exp2)))
}

#[cfg(test)]
#[path = "orthogonal_tests.rs"]
mod tests;

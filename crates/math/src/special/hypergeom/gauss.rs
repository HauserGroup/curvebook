//! Gauss hypergeometric function `hyp2f1` (`2F1(a, b; c; x)`).
//!
//! References:
//! - NIST DLMF Ch. 15 (`https://dlmf.nist.gov/15`).
//! - Pearson, Olver & Porter (2017).
//! - Gil, A., Segura, J., & Temme, N. M. (2007). *Numerical Methods for Special Functions*.
//!   SIAM, §6.6.2 & §6.7.2 (pp. 183–188, Alg. 6.2, eqs. 6.73–6.74).

use crate::SafeClamp;
use crate::error::MathError;
use crate::special::gamma::{digamma, ln_beta, ln_gamma};
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, charge_math_work_step};

use super::{
    CANC_DD_REJECT, CANC_F64_REJECT, CANC_F64_SWITCH, LogTrapConfig, MAX_CONTIGUOUS_STEPS, MAX_HYPER_ITERS, MAX_INT_D_DIRECT, SCALE_DN, SCALE_UP,
    integrate_log_sum_exp_trap, is_nonpos_int, ln_gamma_sign, rescale_pair, rescale_triple, signed_exp, try_nonpos_int_deg,
};
use crate::special::dd::{Dd, rescale_dd_pair};

/// Gauss hypergeometric function `2F1(a, b; c; x)` for real `x` (DLMF §15.2, §15.8).
///
/// Supports all real `x < 1` via direct series for `|x| <= 0.5`, exact-complement Pfaff
/// transformation (DLMF §15.8.1) for `x < -0.5`, and log-gamma DLMF §15.8.4 / exact integer
/// logarithmic DLMF §15.8.10 / endpoint-safe tanh-sinh Euler integral + Gauss contiguous lifting
/// (DLMF §15.5, §15.6.1) for `0.5 < x < 1`, plus log-gamma Gauss summation at `x = 1` when
/// `c - a - b > 0` and terminating polynomials over all real `x` when `a` or `b` is a
/// non-positive integer. Canonicalizes `(a, b)` to guarantee exact parameter symmetry.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a`, `b`, or `c` is non-finite or `c` is a
/// non-positive integer pole, [`MathError::DomainError`] if `x` is non-finite, `x > 1` for
/// non-terminating series, or `x == 1` with `c - a - b <= 0`, or [`MathError::NotConverged`] if
/// the series or quadrature does not converge.
pub fn hyp2f1(a: f64, b: f64, c: f64, x: f64) -> Result<f64, MathError> {
    if !a.is_finite() {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !b.is_finite() {
        return Err(MathError::InvalidParameter { name: "b", value: b });
    }
    if !c.is_finite() || is_nonpos_int(c) {
        return Err(MathError::InvalidParameter { name: "c", value: c });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    // Canonicalize `(a, b)` for exact bit-for-bit symmetry across all branches and transforms.
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    if x == 0.0 || a == 0.0 || b == 0.0 {
        return Ok(1.0);
    }
    if let Some(deg) = try_nonpos_int_deg(a, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, b, c, x, 0.0);
    }
    if let Some(deg) = try_nonpos_int_deg(b, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, a, c, x, 0.0);
    }
    if x > 1.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 1.0 {
        let s = c - a - b;
        if s <= 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        if is_nonpos_int(c - a) || is_nonpos_int(c - b) {
            return Ok(0.0);
        }
        // When a > 0 and c - b > 0 (or b > 0 and c - a > 0), rewrite the Gauss ratio via `ln_beta`
        // (e.g. Gamma(c) Gamma(s) / (Gamma(c - a) Gamma(c - b)) = B(s, b) / B(c - a, b)) so large `c`
        // avoids O(c * eps) subtraction loss between `ln_gamma(c)` and `ln_gamma(c - a)`.
        if b > 0.0 && c - a > 0.0 {
            let ln_ratio = ln_beta(s, b)? - ln_beta(c - a, b)?;
            return Ok(signed_exp(ln_ratio, 1.0));
        }
        if a > 0.0 && c - b > 0.0 {
            let ln_ratio = ln_beta(s, a)? - ln_beta(c - b, a)?;
            return Ok(signed_exp(ln_ratio, 1.0));
        }
        let (lg_c, sg_c) = ln_gamma_sign(c)?;
        let (lg_s, sg_s) = ln_gamma_sign(s)?;
        let (lg_ca, sg_ca) = ln_gamma_sign(c - a)?;
        let (lg_cb, sg_cb) = ln_gamma_sign(c - b)?;
        return Ok(signed_exp(lg_c + lg_s - lg_ca - lg_cb, sg_c * sg_s * sg_ca * sg_cb));
    }
    // Exact elementary reduction 2F1(c, b; c; x) = (1 - x)^{-b} for all x < 1 (DLMF §15.4.6).
    if a == c {
        return Ok(signed_exp(-b * (-x).ln_1p(), 1.0));
    }
    if b == c {
        return Ok(signed_exp(-a * (-x).ln_1p(), 1.0));
    }
    // DLMF §15.2.1: small-|a| / small-|b| early-out on |x| < 1 with c > 0.
    // For |tiny| <= 0.5, |2F1(tiny, other; c; x) - 1| <= |tiny * other / c| * |x| * (1 - |x|)^{-(1 + max(|other| - c, 0))}.
    let (tiny, other) = if a.abs() <= b.abs() { (a, b) } else { (b, a) };
    if c > 0.0 && x.abs() < 1.0 && tiny.abs() <= 0.5 {
        let ax = x.abs();
        let one_minus_ax = if x > 0.0 { 1.0 - x } else { 1.0 + x };
        if other.abs() <= c {
            let bound = tiny.abs() * (other.abs() / c) * (ax / one_minus_ax);
            if bound <= 0.25 * f64::EPSILON {
                return Ok(1.0);
            }
        } else {
            let ln_bound = tiny.abs().ln() + other.abs().ln() - c.ln() + ax.ln() - (1.0 + (other.abs() - c)) * one_minus_ax.ln();
            if ln_bound < -40.0 {
                return Ok(1.0);
            }
        }
    }
    if x.abs() <= 0.5 || (x > 0.5 && x <= 0.85 && a > 0.0 && b > 0.0 && c > 0.0) {
        return hyp2f1_series_scaled(a, b, c, x, 0.0);
    }
    if x < -0.5 {
        // Pfaff transformation (DLMF §15.8.1): w = x / (x - 1) in (1/3, 1), with exact complement
        // 1 - w = 1 / (1 - x) carried explicitly to eliminate catastrophic `1 - w` cancellation
        // at huge negative x (e.g. x = -1e17).
        let w = x / (x - 1.0);
        let one_minus_w = if -x > 1e16 { -1.0 / x } else { 1.0 / (1.0 - x) };
        let ln_pre = -a * (-x).ln_1p();
        let cb = c - b;
        if w <= 0.5 {
            if let Some(deg) = try_nonpos_int_deg(cb, "hyp2f1_polynomial")? {
                return hyp2f1_polynomial_scaled(deg, a, c, w, ln_pre);
            }
            return hyp2f1_series_scaled(a, cb, c, w, ln_pre);
        }
        return hyp2f1_near_one_scaled(a, cb, c, w, one_minus_w, ln_pre);
    }
    hyp2f1_near_one_scaled(a, b, c, x, 1.0 - x, 0.0)
}

fn hyp2f1_polynomial_scaled(deg: usize, other: f64, c: f64, x: f64, ln_pre: f64) -> Result<f64, MathError> {
    if other == c {
        // Exact binomial reduction `2F1(-deg, c; c; x) = (1 - x)^deg` (DLMF §15.4.6),
        // eliminating catastrophic alternating cancellation near `x = 1` (e.g. `2F1(-20, 1; 1; 0.99)`).
        if deg == 0 {
            return Ok(signed_exp(ln_pre, 1.0));
        }
        if x == 1.0 {
            return Ok(0.0);
        }
        let d = deg as f64;
        if x < 1.0 {
            return Ok(signed_exp(ln_pre + d * (-x).ln_1p(), 1.0));
        }
        let sign = if (deg & 1) == 0 { 1.0 } else { -1.0 };
        return Ok(signed_exp(ln_pre + d * (x - 1.0).ln(), sign));
    }
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    let a = -(deg as f64);
    for k in 0..deg {
        charge_math_work_step()?;
        let kf = k as f64;
        let c_k = c + kf;
        let kp1 = kf + 1.0;
        if c_k == 0.0 {
            return Err(MathError::InvalidParameter { name: "c", value: c });
        }
        let a_k = a + kf;
        let b_k = other + kf;
        let (big, small) = if a_k.abs() >= b_k.abs() { (a_k, b_k) } else { (b_k, a_k) };
        let r_bc = big / c_k;
        let step = if big == 0.0 || small == 0.0 || x == 0.0 {
            0.0
        } else if c_k.abs() < f64::MIN_POSITIVE {
            if x.abs() <= small.abs() { (x / c_k) * (small * (big / kp1)) } else { (small / c_k) * (x * (big / kp1)) }
        } else if !r_bc.is_normal() {
            if (x / c_k).is_normal() { (x / c_k) * ((big / kp1) * small) } else { (small / c_k) * ((big / kp1) * x) }
        } else {
            r_bc * (small * (x / kp1))
        };
        term *= step;
        if !term.is_finite() {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        max_term = max_term.max(term.abs());
        sum += term;
        rescale_triple(&mut term, &mut sum, &mut max_term, &mut ln_scale);
    }
    let canc = if sum == 0.0 { f64::INFINITY } else { max_term / sum.abs() };
    if canc <= CANC_F64_SWITCH {
        if sum == 0.0 {
            return Ok(0.0);
        }
        return Ok(signed_exp(ln_pre + ln_scale + sum.abs().ln(), sum.signum()));
    }
    if let Some(val) = hyp2f1_polynomial_dd(deg, other, c, x, ln_pre)? {
        return Ok(val);
    }
    if canc <= CANC_F64_REJECT {
        if sum == 0.0 {
            return Ok(0.0);
        }
        return Ok(signed_exp(ln_pre + ln_scale + sum.abs().ln(), sum.signum()));
    }
    Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial_cancellation", iterations: deg })
}

/// Evaluate terminating polynomial `exp(ln_pre) * 2F1(-deg, other; c; x)` in 106-bit double-double
/// precision to resolve moderate alternating cancellation or verify exact zeros.
fn hyp2f1_polynomial_dd(deg: usize, other: f64, c: f64, x: f64, ln_pre: f64) -> Result<Option<f64>, MathError> {
    let a_dd = Dd::from_f64(-(deg as f64));
    let b_dd = Dd::from_f64(other);
    let c_dd = Dd::from_f64(c);
    let x_dd = Dd::from_f64(x);
    let mut term = Dd::ONE;
    let mut sum = Dd::ONE;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    for k in 0..deg {
        charge_math_work_step()?;
        let k_dd = Dd::from_f64(k as f64);
        let denom = c_dd.add(k_dd).mul_f64((k + 1) as f64);
        if denom.hi == 0.0 {
            return Err(MathError::InvalidParameter { name: "c", value: c });
        }
        let num = a_dd.add(k_dd).mul(b_dd.add(k_dd)).mul(x_dd);
        term = term.mul(num).div(denom);
        if !term.is_finite() {
            return Ok(None);
        }
        max_term = max_term.max(term.abs_hi());
        sum = sum.add(term);
        let old_ln = ln_scale;
        rescale_dd_pair(&mut term, &mut sum, &mut ln_scale);
        if ln_scale > old_ln {
            max_term *= SCALE_DN;
        } else if ln_scale < old_ln {
            max_term *= SCALE_UP;
        }
    }
    let abs_val = sum.abs_hi();
    if abs_val == 0.0 {
        return Ok((sum.lo == 0.0 && max_term <= CANC_F64_SWITCH).then_some(0.0));
    }
    if max_term / abs_val > CANC_DD_REJECT {
        return Ok(None);
    }
    Ok(Some(signed_exp(ln_pre + ln_scale + abs_val.ln(), sum.hi.signum())))
}

fn hyp2f1_series_scaled(a: f64, b: f64, c: f64, x: f64, ln_pre: f64) -> Result<f64, MathError> {
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    let min_k = (-a).max(-b).max(-c).max(0.0);
    let ax = x.abs();
    for k in 0..MAX_HYPER_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let c_k = c + kf;
        let kp1 = kf + 1.0;
        if c_k == 0.0 {
            return Err(MathError::InvalidParameter { name: "c", value: c });
        }
        // For c + k > 0, every subsequent |factor(j)| (j >= k) is uniformly bounded by:
        // |x| * min(max(|a+k|/(c+k), 1)*max(|b+k|/(k+1), 1), max(|b+k|/(c+k), 1)*max(|a+k|/(k+1), 1)) (DLMF §15.2.1).
        let future_bound = if c_k > 0.0 {
            let a_abs = (a + kf).abs();
            let b_abs = (b + kf).abs();
            let bound1 = (a_abs / c_k).max(1.0) * ((b_abs / kp1).max(1.0) * ax);
            let bound2 = (b_abs / c_k).max(1.0) * ((a_abs / kp1).max(1.0) * ax);
            bound1.min(bound2)
        } else {
            f64::INFINITY
        };
        let a_k = a + kf;
        let b_k = b + kf;
        let (big, small) = if a_k.abs() >= b_k.abs() { (a_k, b_k) } else { (b_k, a_k) };
        let r_bc = big / c_k;
        let step = if big == 0.0 || small == 0.0 || x == 0.0 {
            0.0
        } else if c_k.abs() < f64::MIN_POSITIVE {
            if ax <= small.abs() { (x / c_k) * (small * (big / kp1)) } else { (small / c_k) * (x * (big / kp1)) }
        } else if !r_bc.is_normal() {
            if (x / c_k).is_normal() { (x / c_k) * ((big / kp1) * small) } else { (small / c_k) * ((big / kp1) * x) }
        } else {
            r_bc * (small * (x / kp1))
        };
        term *= step;
        if !term.is_finite() {
            return Ok(term);
        }
        if term == 0.0 {
            let exact_zero = (a + kf) == 0.0 || (b + kf) == 0.0;
            if !exact_zero && !(c_k > 0.0 && future_bound < 1.0) {
                return Err(MathError::NotConverged { algorithm: "hyp2f1_series_underflow", iterations: k });
            }
        }
        max_term = max_term.max(term.abs());
        let next = sum + term;
        let past_growth = c_k > 0.0
            && future_bound < 1.0
            && term.abs() * future_bound <= 0.25 * f64::EPSILON * (1.0 - future_bound) * next.abs().max(f64::MIN_POSITIVE);
        if term == 0.0 || (kf > min_k && past_growth && term.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE)) {
            let canc = if next == 0.0 { f64::INFINITY } else { max_term / next.abs() };
            if canc <= CANC_F64_SWITCH {
                if next == 0.0 {
                    return Ok(0.0);
                }
                return Ok(signed_exp(ln_pre + ln_scale + next.abs().ln(), next.signum()));
            }
            if let Some(val) = hyp2f1_cancellation_fallback(a, b, c, x, ln_pre)? {
                return Ok(val);
            }
            if canc <= CANC_F64_REJECT {
                if next == 0.0 {
                    return Ok(0.0);
                }
                return Ok(signed_exp(ln_pre + ln_scale + next.abs().ln(), next.signum()));
            }
            return Err(MathError::NotConverged { algorithm: "hyp2f1_series_cancellation", iterations: k });
        }
        sum = next;
        rescale_triple(&mut term, &mut sum, &mut max_term, &mut ln_scale);
    }
    Err(MathError::NotConverged { algorithm: "hyp2f1_series", iterations: MAX_HYPER_ITERS })
}

/// Evaluate `2F1(a, b; c; w)` for `w in (0, 0.85]` with all-positive parameters in double-double
/// precision (returns `(scaled_value, ln_scale)`).
fn hyp2f1_series_pos_dd(a: f64, b: f64, c: f64, w: Dd) -> Result<Option<(Dd, f64)>, MathError> {
    if a <= 0.0 || b <= 0.0 || c <= 0.0 || w.hi <= 0.0 || w.hi >= 1.0 {
        return Ok(None);
    }
    let a_dd = Dd::from_f64(a);
    let b_dd = Dd::from_f64(b);
    let c_dd = Dd::from_f64(c);
    let mut term = Dd::ONE;
    let mut sum = Dd::ONE;
    let mut ln_scale = 0.0_f64;
    for k in 0..MAX_HYPER_ITERS {
        charge_math_work_step()?;
        let k_dd = Dd::from_f64(k as f64);
        let num = a_dd.add(k_dd).mul(b_dd.add(k_dd)).mul(w);
        let den = c_dd.add(k_dd).mul_f64((k + 1) as f64);
        term = term.mul(num).div(den);
        if !term.is_finite() {
            return Ok(None);
        }
        sum = sum.add(term);
        if term.abs_hi() <= 1e-28 * sum.abs_hi().max(f64::MIN_POSITIVE) {
            return Ok(Some((sum, ln_scale)));
        }
        rescale_dd_pair(&mut term, &mut sum, &mut ln_scale);
    }
    Ok(None)
}

/// Gauss three-term contiguous recurrence in `b` (DLMF §15.5.11) in double-double precision for
/// `exp(ln_pre) * 2F1(a, b_target; c; w)` with `a > 0`, `c > 0`, `b_target < 0`, `w in (0, 0.5]`.
fn hyp2f1_recur_b_dd(a: f64, b_target: f64, c: f64, w: Dd, ln_pre: f64) -> Result<Option<f64>, MathError> {
    if a <= 0.0 || c <= 0.0 || b_target >= 0.0 || w.hi <= 0.0 || w.hi > 0.55 {
        return Ok(None);
    }
    let steps_f = (-b_target).ceil();
    if steps_f > MAX_CONTIGUOUS_STEPS as f64 {
        return Ok(None);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut steps = steps_f as usize;
    let mut b0 = b_target + steps as f64; // in (0, 1]
    if (c - b0).abs() < 0.25 {
        b0 += 1.0;
        steps += 1;
    }
    let Some((f1, ln1)) = hyp2f1_series_pos_dd(a, b0 + 1.0, c, w)? else {
        return Ok(None);
    };
    let Some((f0, ln0)) = hyp2f1_series_pos_dd(a, b0, c, w)? else {
        return Ok(None);
    };
    let mut ln_sc = ln0.max(ln1);
    let mut f_prev = f1.mul_f64((ln1 - ln_sc).exp());
    let mut f_curr = f0.mul_f64((ln0 - ln_sc).exp());
    let mut max_amp = f_prev.abs_hi().max(f_curr.abs_hi());

    let a_dd = Dd::from_f64(a);
    let c_dd = Dd::from_f64(c);
    let one_minus_w = Dd::ONE.sub(w);
    for s in 0..steps {
        charge_math_work_step()?;
        let bk = b0 - s as f64;
        let bk_dd = Dd::from_f64(bk);
        let denom = c_dd.sub(bk_dd);
        if denom.abs_hi() <= 1e-15 {
            return Ok(None);
        }
        let coeff_prev = bk_dd.mul(one_minus_w);
        let coeff_curr = bk_dd.mul_pow2(2.0).sub(c_dd).add(a_dd.sub(bk_dd).mul(w));
        let f_next = coeff_prev.mul(f_prev).sub(coeff_curr.mul(f_curr)).div(denom);
        if !f_next.is_finite() {
            return Ok(None);
        }
        f_prev = f_curr;
        f_curr = f_next;
        max_amp = max_amp.max(f_curr.abs_hi());
        let old_ln = ln_sc;
        rescale_dd_pair(&mut f_prev, &mut f_curr, &mut ln_sc);
        if ln_sc > old_ln {
            max_amp *= SCALE_DN;
        } else if ln_sc < old_ln {
            max_amp *= SCALE_UP;
        }
    }
    let abs_val = f_curr.abs_hi();
    if abs_val == 0.0 {
        return Ok((f_curr.lo == 0.0 && max_amp <= CANC_F64_SWITCH).then_some(0.0));
    }
    if max_amp / abs_val > CANC_DD_REJECT {
        return Ok(None);
    }
    Ok(Some(signed_exp(ln_pre + ln_sc + abs_val.ln(), f_curr.hi.signum())))
}

/// Fallback when direct `hyp2f1_series_scaled` suffers severe cancellation (CB-196).
fn hyp2f1_cancellation_fallback(a: f64, b: f64, c: f64, x: f64, ln_pre: f64) -> Result<Option<f64>, MathError> {
    if x < 0.0 && c > 0.0 {
        let x_dd = Dd::from_f64(x);
        let w_dd = x_dd.div(x_dd.sub(Dd::ONE));
        // Try Pfaff with smaller `a` first (smaller shift in `c - b` / lower recurrence growth).
        if a > 0.0 && c - b < 0.0 {
            let ln_pf = ln_pre - a * (-x).ln_1p();
            if let Some(val) = hyp2f1_recur_b_dd(a, c - b, c, w_dd, ln_pf)? {
                return Ok(Some(val));
            }
        }
        if b > 0.0 && c - a < 0.0 {
            let ln_pf = ln_pre - b * (-x).ln_1p();
            if let Some(val) = hyp2f1_recur_b_dd(b, c - a, c, w_dd, ln_pf)? {
                return Ok(Some(val));
            }
        }
    } else if x > 0.0 && x <= 0.5 && c > 0.0 {
        let x_dd = Dd::from_f64(x);
        if a < 0.0 && b > 0.0 {
            if let Some(val) = hyp2f1_recur_b_dd(b, a, c, x_dd, ln_pre)? {
                return Ok(Some(val));
            }
        } else if b < 0.0
            && a > 0.0
            && let Some(val) = hyp2f1_recur_b_dd(a, b, c, x_dd, ln_pre)?
        {
            return Ok(Some(val));
        }
    }
    Ok(None)
}

/// Evaluate `exp(ln_pre) * 2F1(a, b; c; x)` for `0.5 < x < 1.0` with exact `one_minus_x = 1 - x`.
fn hyp2f1_near_one_scaled(a: f64, b: f64, c: f64, x: f64, one_minus_x: f64, ln_pre: f64) -> Result<f64, MathError> {
    // Exact polynomial termination (including after Pfaff mapping `c - b` to a non-positive integer).
    if let Some(deg) = try_nonpos_int_deg(a, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, b, c, x, ln_pre);
    }
    if let Some(deg) = try_nonpos_int_deg(b, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, a, c, x, ln_pre);
    }
    if a == c {
        return Ok(signed_exp(ln_pre - b * one_minus_x.ln(), 1.0));
    }
    if b == c {
        return Ok(signed_exp(ln_pre - a * one_minus_x.ln(), 1.0));
    }

    let gauss_cf_p = if c > 0.0 {
        if a == 1.0 {
            Some(b)
        } else if b == 1.0 {
            Some(a)
        } else {
            None
        }
    } else {
        None
    };

    // Fast path: when one numerator parameter is 1 and parameters are large, Gauss's continued
    // fraction (Gil, Segura & Temme 2007, §6.7.2, eqs. 6.73-6.74) converges in a handful of steps
    // where DLMF §15.8.4 (with huge negative `1 - d`) and tanh-sinh Euler quadrature fail.
    let mut tried_gauss_cf = false;
    if let Some(p) = gauss_cf_p
        && p.abs().max(c) >= 1e3
    {
        tried_gauss_cf = true;
        if let Some(val) = hyp2f1_a1_gauss_cf(p, c, x, ln_pre)? {
            return Ok(val);
        }
    }

    let euler_or_cf = |tried_cf: bool| -> Result<f64, MathError> {
        match hyp2f1_near_one_euler_or_shift(a, b, c, x, one_minus_x, ln_pre, 0) {
            Ok(val) => Ok(val),
            Err(err @ MathError::NotConverged { algorithm, .. }) if algorithm != WORK_BUDGET_ALGORITHM => {
                if !tried_cf
                    && let Some(p) = gauss_cf_p
                    && let Some(val) = hyp2f1_a1_gauss_cf(p, c, x, ln_pre)?
                {
                    return Ok(val);
                }
                Err(err)
            }
            Err(err) => Err(err),
        }
    };

    let d = c - a - b;
    let m_round = d.round();
    let dist_to_int = (d - m_round).abs();

    // When c - a - b is well away from an integer, DLMF §15.8.4 evaluated entirely in log-gamma
    // space is fast, exact, and immune to `gamma(c)` overflow for large `c`.
    if dist_to_int > 1e-4 {
        let (lg_c, sg_c) = ln_gamma_sign(c)?;
        let term1 = if is_nonpos_int(c - a) || is_nonpos_int(c - b) {
            0.0
        } else {
            let (lg_d, sg_d) = ln_gamma_sign(d)?;
            let (lg_ca, sg_ca) = ln_gamma_sign(c - a)?;
            let (lg_cb, sg_cb) = ln_gamma_sign(c - b)?;
            let ln_pref1 = ln_pre + lg_c + lg_d - lg_ca - lg_cb;
            let sg_pref1 = sg_c * sg_d * sg_ca * sg_cb;
            let val = hyp2f1_series_scaled(a, b, 1.0 - d, one_minus_x, ln_pref1)?;
            sg_pref1 * val
        };
        let term2 = if is_nonpos_int(a) || is_nonpos_int(b) {
            0.0
        } else {
            let (lg_md, sg_md) = ln_gamma_sign(-d)?;
            let (lg_a, sg_a) = ln_gamma_sign(a)?;
            let (lg_b, sg_b) = ln_gamma_sign(b)?;
            let ln_pref2 = ln_pre + d * one_minus_x.ln() + lg_c + lg_md - lg_a - lg_b;
            let sg_pref2 = sg_c * sg_md * sg_a * sg_b;
            let val = if let Some(deg) = try_nonpos_int_deg(c - a, "hyp2f1_polynomial")? {
                hyp2f1_polynomial_scaled(deg, c - b, 1.0 + d, one_minus_x, ln_pref2)?
            } else if let Some(deg) = try_nonpos_int_deg(c - b, "hyp2f1_polynomial")? {
                hyp2f1_polynomial_scaled(deg, c - a, 1.0 + d, one_minus_x, ln_pref2)?
            } else {
                hyp2f1_series_scaled(c - a, c - b, 1.0 + d, one_minus_x, ln_pref2)?
            };
            sg_pref2 * val
        };
        let total = term1 + term2;
        let peak = term1.abs().max(term2.abs());
        if peak > 0.0 && total.abs() < 1e-6 * peak {
            return euler_or_cf(tried_gauss_cf);
        }
        return Ok(total);
    }

    // Exact integer `d = c - a - b` (DLMF §15.8.10): fast, closed logarithmic connection formula
    // valid even outside the Euler strip (e.g. `a < 0, b < 0`) and for arbitrarily small `1 - x`.
    if dist_to_int <= 1e-12 && m_round.abs() <= MAX_INT_D_DIRECT as f64 {
        #[allow(clippy::cast_possible_truncation)]
        let m = m_round as i64;
        match hyp2f1_near_one_int_d(a, b, c, x, one_minus_x, m, ln_pre) {
            Ok(val) => return Ok(val),
            Err(err @ MathError::NotConverged { algorithm, .. }) if algorithm == WORK_BUDGET_ALGORITHM => {
                return Err(err);
            }
            Err(_) => {}
        }
    }

    // Near-integer `d` (or huge integer `|m| > 2000`): endpoint-safe tanh-sinh Euler integral
    // with exact Gauss contiguous lifting when `(a, b, c)` lies outside both Euler strips.
    euler_or_cf(tried_gauss_cf)
}

/// Exact integer `d = c - a - b = m` logarithmic connection formula near `x = 1` (DLMF §15.8.10)
/// for `w = one_minus_x in (0, 0.5]`, returning `exp(ln_pre) * 2F1(a, b; c; 1 - w)`.
fn hyp2f1_near_one_int_d(a: f64, b: f64, c: f64, x: f64, w: f64, m: i64, ln_pre: f64) -> Result<f64, MathError> {
    if m < 0 {
        let (a2, b2) = (c - a, c - b);
        let ln_pre2 = ln_pre + (m as f64) * w.ln();
        if let Some(deg) = try_nonpos_int_deg(a2, "hyp2f1_polynomial")? {
            return hyp2f1_polynomial_scaled(deg, b2, c, x, ln_pre2);
        }
        if let Some(deg) = try_nonpos_int_deg(b2, "hyp2f1_polynomial")? {
            return hyp2f1_polynomial_scaled(deg, a2, c, x, ln_pre2);
        }
        return hyp2f1_near_one_int_d(a2, b2, c, x, w, -m, ln_pre2);
    }

    #[allow(clippy::cast_sign_loss)]
    let mu = m as usize;
    let mf = m as f64;
    let (lg_c, sg_c) = ln_gamma_sign(c)?;
    let ln_w = w.ln();

    // Part 1: finite sum over k = 0..m - 1 (vanishes when m == 0 or when a + m or b + m is a pole).
    let part1 = if mu > 0 && !is_nonpos_int(a + mf) && !is_nonpos_int(b + mf) {
        let (lg_am, sg_am) = ln_gamma_sign(a + mf)?;
        let (lg_bm, sg_bm) = ln_gamma_sign(b + mf)?;
        let ln_p1 = ln_pre + lg_c + ln_gamma(mf)? - lg_am - lg_bm;
        let sg_p1 = sg_c * sg_am * sg_bm;
        let mut t = 1.0_f64;
        let mut s = 1.0_f64;
        let mut ln_sc = 0.0_f64;
        for k in 1..mu {
            charge_math_work_step()?;
            let kf = k as f64;
            // Factor large-parameter products against > 1e154 overflow before multiplying by w in (0, 0.5].
            let f1 = (a + kf - 1.0) / kf;
            let f2 = (b + kf - 1.0) / (mf - kf);
            let (big, small) = if f1.abs() >= f2.abs() { (f1, f2) } else { (f2, f1) };
            t *= -(big * w) * small;
            if t == 0.0 {
                break;
            }
            s += t;
            rescale_pair(&mut t, &mut s, &mut ln_sc);
        }
        if s == 0.0 { 0.0 } else { signed_exp(ln_p1 + ln_sc + s.abs().ln(), sg_p1 * s.signum()) }
    } else {
        0.0
    };

    // Part 2: infinite logarithmic power series in w = 1 - x.
    let part2 = if !is_nonpos_int(a) && !is_nonpos_int(b) {
        let (lg_a, sg_a) = ln_gamma_sign(a)?;
        let (lg_b, sg_b) = ln_gamma_sign(b)?;
        let ln_p2 = ln_pre + lg_c - lg_a - lg_b - ln_gamma(mf + 1.0)? + mf * ln_w;
        let sg_m = if (mu & 1) == 0 { 1.0 } else { -1.0 };
        let sg_p2 = sg_c * sg_a * sg_b * sg_m;

        let mut h = digamma(1.0)? + digamma(mf + 1.0)? - digamma(a + mf)? - digamma(b + mf)? - ln_w;
        let mut coeff = 1.0_f64;
        let mut s = h;
        let mut max_term = h.abs();
        let mut ln_sc = 0.0_f64;
        let min_j = (-(a + mf)).max(-(b + mf)).max(0.0);
        let mut converged = false;
        for j in 1..MAX_HYPER_ITERS {
            charge_math_work_step()?;
            let jf = j as f64;
            let amj = a + mf + jf - 1.0;
            let bmj = b + mf + jf - 1.0;
            // Factor large-parameter products against > 1e154 overflow before multiplying by w in (0, 0.5].
            let f1 = amj / jf;
            let f2 = bmj / (mf + jf);
            let (big, small) = if f1.abs() >= f2.abs() { (f1, f2) } else { (f2, f1) };
            coeff *= (big * w) * small;
            h += 1.0 / jf + 1.0 / (mf + jf) - 1.0 / amj - 1.0 / bmj;
            let term = coeff * h;
            if !term.is_finite() {
                return Err(MathError::NotConverged { algorithm: "hyp2f1_int_d", iterations: j });
            }
            max_term = max_term.max(term.abs());
            s += term;
            if jf > min_j && term.abs() <= 0.25 * f64::EPSILON * s.abs().max(f64::MIN_POSITIVE) {
                converged = true;
                break;
            }
            rescale_triple(&mut coeff, &mut s, &mut max_term, &mut ln_sc);
        }
        if !converged || (max_term > 0.0 && s.abs() < 1e-6 * max_term) {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_int_d", iterations: MAX_HYPER_ITERS });
        }
        if s == 0.0 { 0.0 } else { signed_exp(ln_p2 + ln_sc + s.abs().ln(), sg_p2 * s.signum()) }
    } else {
        0.0
    };

    let total = part1 + part2;
    let peak = part1.abs().max(part2.abs());
    if peak > 0.0 && total.abs() < 1e-6 * peak {
        return Err(MathError::NotConverged { algorithm: "hyp2f1_int_d_cancellation", iterations: 0 });
    }
    Ok(total)
}

/// Evaluate `exp(ln_pre) * 2F1(a, b; c; x)` near integer `d = c - a - b` via the endpoint-safe
/// Euler integral when inside the Euler strip (directly or after Euler's transformation), or
/// exact Gauss contiguous lifting (DLMF §15.5) into the Euler strip when outside both strips.
fn hyp2f1_near_one_euler_or_shift(a: f64, b: f64, c: f64, x: f64, one_minus_x: f64, ln_pre: f64, depth: usize) -> Result<f64, MathError> {
    charge_math_work_step()?;
    if let Some(deg) = try_nonpos_int_deg(a, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, b, c, x, ln_pre);
    }
    if let Some(deg) = try_nonpos_int_deg(b, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, a, c, x, ln_pre);
    }
    if b > 0.0 && c - b > 0.0 {
        return hyp2f1_euler_integral_scaled(a, b, c, x, one_minus_x, ln_pre);
    }
    if a > 0.0 && c - a > 0.0 {
        return hyp2f1_euler_integral_scaled(b, a, c, x, one_minus_x, ln_pre);
    }
    let d = c - a - b;
    let (a2, b2) = (c - a, c - b);
    let ln_pre2 = ln_pre + d * one_minus_x.ln();
    if let Some(deg) = try_nonpos_int_deg(a2, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, b2, c, x, ln_pre2);
    }
    if let Some(deg) = try_nonpos_int_deg(b2, "hyp2f1_polynomial")? {
        return hyp2f1_polynomial_scaled(deg, a2, c, x, ln_pre2);
    }
    if b2 > 0.0 && c - b2 > 0.0 {
        return hyp2f1_euler_integral_scaled(a2, b2, c, x, one_minus_x, ln_pre2);
    }
    if a2 > 0.0 && c - a2 > 0.0 {
        return hyp2f1_euler_integral_scaled(b2, a2, c, x, one_minus_x, ln_pre2);
    }
    if depth >= 16 {
        return hyp2f1_series_scaled(a, b, c, x, ln_pre);
    }
    // Exact Gauss contiguous relations with zero `1 / (1 - x)` amplification:
    // 1) Lift `c` upward when `c <= 0` or `c` is below `max(a, b)`:
    //    F(a, b; c; x) = F(a, b; c + 1; x) + (a * b / (c * (c + 1))) * x * F(a + 1, b + 1; c + 2; x).
    if c <= 0.0 || (b > 0.0 && c - b <= 0.0) || (a > 0.0 && c - a <= 0.0) {
        let t1 = hyp2f1_near_one_euler_or_shift(a, b, c + 1.0, x, one_minus_x, ln_pre, depth + 1)?;
        let t2 = hyp2f1_near_one_euler_or_shift(a + 1.0, b + 1.0, c + 2.0, x, one_minus_x, ln_pre, depth + 1)?;
        // Factor (a * b) / (c * (c + 1)) against > 1e154 intermediate overflow.
        let (num_hi, num_lo) = if a.abs() >= b.abs() { (a, b) } else { (b, a) };
        let (den_hi, den_lo) = if c.abs() >= (c + 1.0).abs() { (c, c + 1.0) } else { (c + 1.0, c) };
        return Ok(t1 + ((num_hi / den_hi) * (num_lo / den_lo)) * x * t2);
    }
    // 2) `c > 0` with both `a <= 0, b <= 0`: lift `b` upward:
    //    F(a, b; c; x) = (1 - x) * F(a, b + 1; c; x) + ((c - a) / c) * x * F(a, b + 1; c + 1; x).
    let t1 = hyp2f1_near_one_euler_or_shift(a, b + 1.0, c, x, one_minus_x, ln_pre, depth + 1)?;
    let t2 = hyp2f1_near_one_euler_or_shift(a, b + 1.0, c + 1.0, x, one_minus_x, ln_pre, depth + 1)?;
    Ok(one_minus_x * t1 + ((c - a) / c) * x * t2)
}

/// Euler integral `exp(ln_pre) * (1 / B(b, c - b)) * int_0^1 t^{b-1} (1 - t)^{c-b-1} (1 - x t)^{-a} dt`
/// for `c > b > 0, x < 1` via adaptive log-sum-exp tanh-sinh quadrature (DLMF §15.6.1;
/// Trefethen & Weideman 2014).
///
/// The Jacobian factor `t * (1 - t)` cancels the `-1` exponents on `t^{b-1}` and `(1 - t)^{c-b-1}`,
/// leaving `b * ln(t) + (c - b) * ln(1 - t)` evaluated asymptotically for `|pi * sinh(s)| >= 37`
/// without any `|arg| > 700` cutoff, eliminating endpoint truncation even for tiny `b` or `c - b`
/// (`1e-8` and smaller).
fn hyp2f1_euler_integral_scaled(a: f64, b: f64, c: f64, x: f64, one_minus_x: f64, ln_pre: f64) -> Result<f64, MathError> {
    let cb = c - b;
    // DLMF §15.2.1 & §15.6.1: endpoint-concentration early-outs for tiny/subnormal b or c - b
    // (prevents |s| > 700.0 clipping in tanh-sinh quadrature).
    // 1) As b -> 0+, Beta(b, c - b) concentrates at t = 0 where (1 - x t)^{-a} = 1:
    //    relative deviation <= |a| * |x| * (b / c) * max(1, (1 - x)^{-a - 1}).
    if b < 1e-12 * c {
        let ln_err = if a == 0.0 || x == 0.0 {
            f64::NEG_INFINITY
        } else {
            let base = a.abs().ln() + x.abs().ln() + (b / c).ln();
            if a > 0.0 { base - (a + 1.0) * one_minus_x.ln() } else { base }
        };
        if ln_err < -40.0 {
            return Ok(signed_exp(ln_pre, 1.0));
        }
    }
    // 2) As cb = c - b -> 0+, Beta(b, cb) concentrates at t = 1 where (1 - x t)^{-a} = (1 - x)^{-a}:
    //    relative deviation <= |a| * (|x| / (1 - x)) * (cb / c) * max(1, (1 - x)^a).
    if cb < 1e-12 * c {
        let ln_err = if a == 0.0 || x == 0.0 {
            f64::NEG_INFINITY
        } else {
            let base = a.abs().ln() + x.abs().ln() + (cb / c).ln() - one_minus_x.ln();
            if a < 0.0 { base + a * one_minus_x.ln() } else { base }
        };
        if ln_err < -40.0 {
            return Ok(signed_exp(ln_pre - a * one_minus_x.ln(), 1.0));
        }
    }
    let ln_b_inv = -(ln_beta(b, cb)?);
    let ln_pi_half = (0.5 * std::f64::consts::PI).ln();

    let phi = |s: f64| -> f64 {
        let abss = s.abs();
        if abss > 700.0 {
            return f64::NEG_INFINITY;
        }
        let ln_pi_ch = if abss > 35.0 { ln_pi_half + abss } else { (std::f64::consts::PI * s.cosh()).ln() };
        let arg = std::f64::consts::PI * s.sinh();
        let (ln_t, ln_omt, one_m_xt) = if arg >= 37.0 {
            let omt = if arg > 745.0 { 0.0 } else { (-arg).exp() };
            (0.0, -arg, one_minus_x + x * omt)
        } else if arg <= -37.0 {
            let t_val = if arg < -745.0 { 0.0 } else { arg.exp() };
            (arg, 0.0, 1.0 - x * t_val)
        } else if arg >= 0.0 {
            let e = (-arg).exp();
            let omt = e / (1.0 + e);
            let l1p = e.ln_1p();
            (-l1p, -arg - l1p, one_minus_x + x * omt)
        } else {
            let e = arg.exp();
            let t_val = e / (1.0 + e);
            let l1p = e.ln_1p();
            (arg - l1p, -l1p, 1.0 - x * t_val)
        };
        if one_m_xt <= 0.0 || !one_m_xt.is_finite() {
            return f64::NEG_INFINITY;
        }
        let val = ln_pre + ln_b_inv + b * ln_t + cb * ln_omt - a * one_m_xt.ln() + ln_pi_ch;
        if val.is_finite() { val } else { f64::NEG_INFINITY }
    };

    // Locate peaks across interior mode, tiny-b left endpoint, tiny-(c-b) right endpoint, and
    // near-singularity 1 - t ~ one_minus_x.
    let s_mode = ((b / cb).ln() / std::f64::consts::PI).asinh().clamp_or_lo(-700.0, 700.0);
    let s_left_peak = if b < 1.0 { (0.5 * std::f64::consts::PI * b).max(1e-300).ln().clamp_or_lo(-700.0, 0.0) } else { s_mode };
    let s_right_peak = if cb < 1.0 { -(0.5 * std::f64::consts::PI * cb).max(1e-300).ln().clamp_or_lo(-700.0, 0.0) } else { s_mode };
    let s_omx_peak = ((-one_minus_x.ln()).max(1.0) / std::f64::consts::PI).asinh().clamp_or_lo(0.0, 700.0);
    let probes = [0.0, s_mode, s_left_peak, s_right_peak, s_omx_peak];
    let mut peak_est = f64::NEG_INFINITY;
    let mut s_min_probe = 0.0_f64;
    let mut s_max_probe = 0.0_f64;
    for &p in &probes {
        let v = phi(p);
        if v > peak_est {
            peak_est = v;
        }
        s_min_probe = s_min_probe.min(p);
        s_max_probe = s_max_probe.max(p);
    }

    let curv = b.max(cb).max(a.abs()).max(1.0);
    let scan_step = (0.5 / curv.sqrt()).clamp_or_lo(1e-4, 0.5);
    let left_scan_step = if b < 1.0 { 0.5 } else { scan_step };
    let right_scan_step = if cb < 1.0 || one_minus_x < 1e-3 { 0.5 } else { scan_step };

    let h0 = (0.25 / curv.sqrt()).clamp_or_lo(1e-4, 0.25);
    let ln_int = integrate_log_sum_exp_trap(
        LogTrapConfig {
            s_lo_start: s_min_probe - left_scan_step,
            s_hi_start: s_max_probe + right_scan_step,
            left_scan_step,
            right_scan_step,
            peak_est,
            h0,
            algorithm: "hyp2f1_euler_integral",
        },
        phi,
    )?;
    Ok(signed_exp(ln_int, 1.0))
}

/// Evaluate `exp(ln_pre) * 2F1(1, p; c; x)` via Gauss's continued fraction and the modified
/// Lentz algorithm (Gil, Segura & Temme 2007, SIAM, §6.6.2 Alg. 6.2, §6.7.2 eqs. 6.73–6.74).
///
/// Setting `(a_cf, b_cf, c_cf) = (p, 0, c - 1)` in eqs. (6.73)–(6.74) yields
/// `2F1(1, p; c; x) = 1 / (1 - a_1 x / (1 - a_2 x / (1 - a_3 x / ...)))` with:
/// - `a_1 = p / c`
/// - `a_{2n+2} = ((n + 1) / (c + 2n)) * ((c - p + n) / (c + 2n + 1))` for `n >= 0`
/// - `a_{2n+3} = ((p + n + 1) / (c + 2n + 1)) * ((c + n) / (c + 2n + 2))` for `n >= 0`.
///
/// Returns `Ok(None)` when outside the stable domain (`c <= 0`, `x >= 1`, interior-peak regime
/// `p > 0, x > 0, (p / c) * x >= 1`, non-finite intermediates, severe Lentz cancellation, or
/// non-convergence within the iteration cap) so the caller can fall back cleanly. Always
/// propagates work-budget exhaustion (`WORK_BUDGET_ALGORITHM`).
fn hyp2f1_a1_gauss_cf(p: f64, c: f64, x: f64, ln_pre: f64) -> Result<Option<f64>, MathError> {
    const MAX_GAUSS_CF_PAIRS: usize = 1_024;
    const TINY: f64 = 1e-300;
    const LENTZ_CANC_LIMIT: f64 = 1e4;

    if !p.is_finite() || !c.is_finite() || !x.is_finite() || !ln_pre.is_finite() || c <= 0.0 || x >= 1.0 {
        return Ok(None);
    }
    if x == 0.0 || p == 0.0 {
        return Ok(Some(signed_exp(ln_pre, 1.0)));
    }

    let a1 = p / c;
    if !a1.is_finite() {
        return Ok(None);
    }
    let u1 = -a1 * x;
    if !u1.is_finite() {
        return Ok(None);
    }
    // When `p > 0`, `x > 0`, and `(p / c) * x >= 1`, the Euler integrand develops an interior
    // exponential peak; Gauss's CF either crosses approximant poles with severe cancellation or
    // falsely settles on the subdominant negative branch `1 / (1 - (p / c) * x)`.
    if p > 0.0 && x > 0.0 && u1 <= -1.0 {
        return Ok(None);
    }

    let denom1 = 1.0 + u1;
    if !denom1.is_finite() || denom1.abs() < TINY {
        return Ok(None);
    }
    let mut max_canc = u1.abs() / denom1.abs();
    if max_canc > LENTZ_CANC_LIMIT {
        return Ok(None);
    }

    let mut d = 1.0 / denom1;
    let mut cf_c = 1.0_f64;
    let mut h = d;
    let mut ln_scale = 0.0_f64;
    let mut prev_clamped = false;
    let cp = c - p;
    let tol = 0.5 * f64::EPSILON;

    let finalize = |h: f64, ln_scale: f64| -> Option<f64> {
        if !h.is_finite() || h == 0.0 {
            return None;
        }
        if ln_pre == 0.0 && ln_scale == 0.0 { Some(h) } else { Some(signed_exp(ln_pre + ln_scale + h.abs().ln(), h.signum())) }
    };

    for n in 0..MAX_GAUSS_CF_PAIRS {
        charge_math_work_step()?;
        let nf = n as f64;
        let d1 = c + 2.0 * nf;
        let d2 = d1 + 1.0;
        let d3 = d1 + 2.0;

        // Even step k = 2n + 2: a_{2n+2} = ((n + 1) / (c + 2n)) * ((c - p + n) / (c + 2n + 1)).
        // Avoid `c - p` overflow when `c` and `-p` are both near `f64::MAX` while preserving
        // the exact Sterbenz difference `c - p` whenever it is finite.
        let r_even2 = if cp.is_finite() { (cp + nf) / d2 } else { (c / d2) - (p / d2) + (nf / d2) };
        if r_even2 == 0.0 {
            if prev_clamped || max_canc > LENTZ_CANC_LIMIT {
                return Ok(None);
            }
            return Ok(finalize(h, ln_scale));
        }
        let u_even = -(((nf + 1.0) / d1) * r_even2) * x;
        if !u_even.is_finite() {
            return Ok(None);
        }
        if u_even == 0.0 {
            if prev_clamped || max_canc > LENTZ_CANC_LIMIT {
                return Ok(None);
            }
            return Ok(finalize(h, ln_scale));
        }

        let td_e = u_even * d;
        let mut de = 1.0 + td_e;
        let mut clamped_e = false;
        if !de.is_finite() {
            return Ok(None);
        }
        if de.abs() < TINY {
            de = TINY;
            clamped_e = true;
        } else {
            max_canc = max_canc.max(td_e.abs() / de.abs());
        }
        d = 1.0 / de;

        let tc_e = u_even / cf_c;
        let mut ce = 1.0 + tc_e;
        if !ce.is_finite() {
            return Ok(None);
        }
        if ce.abs() < TINY {
            ce = TINY;
            clamped_e = true;
        } else {
            max_canc = max_canc.max(tc_e.abs() / ce.abs());
        }
        cf_c = ce;
        let delta_even = cf_c * d;
        h *= delta_even;
        if !h.is_finite() {
            return Ok(None);
        }
        if h.abs() > 1e150 {
            h *= SCALE_DN;
            ln_scale += super::LN_SCALE;
        } else if h.abs() > 0.0 && h.abs() < 1e-150 {
            h *= SCALE_UP;
            ln_scale -= super::LN_SCALE;
        }

        // Odd step k = 2n + 3: a_{2n+3} = ((p + n + 1) / (c + 2n + 1)) * ((c + n) / (c + 2n + 2)).
        let u_odd = -(((p + nf + 1.0) / d2) * ((c + nf) / d3)) * x;
        if !u_odd.is_finite() {
            return Ok(None);
        }
        if u_odd == 0.0 {
            if clamped_e || max_canc > LENTZ_CANC_LIMIT {
                return Ok(None);
            }
            return Ok(finalize(h, ln_scale));
        }

        let td_o = u_odd * d;
        let mut do_val = 1.0 + td_o;
        let mut clamped_o = false;
        if !do_val.is_finite() {
            return Ok(None);
        }
        if do_val.abs() < TINY {
            do_val = TINY;
            clamped_o = true;
        } else {
            max_canc = max_canc.max(td_o.abs() / do_val.abs());
        }
        d = 1.0 / do_val;

        let tc_o = u_odd / cf_c;
        let mut co = 1.0 + tc_o;
        if !co.is_finite() {
            return Ok(None);
        }
        if co.abs() < TINY {
            co = TINY;
            clamped_o = true;
        } else {
            max_canc = max_canc.max(tc_o.abs() / co.abs());
        }
        cf_c = co;
        let delta_odd = cf_c * d;
        h *= delta_odd;
        if !h.is_finite() {
            return Ok(None);
        }
        if h.abs() > 1e150 {
            h *= SCALE_DN;
            ln_scale += super::LN_SCALE;
        } else if h.abs() > 0.0 && h.abs() < 1e-150 {
            h *= SCALE_UP;
            ln_scale -= super::LN_SCALE;
        }

        if max_canc > LENTZ_CANC_LIMIT {
            return Ok(None);
        }
        if !clamped_e && !clamped_o && (delta_even - 1.0).abs() <= tol && (delta_odd - 1.0).abs() <= tol {
            return Ok(finalize(h, ln_scale));
        }
        prev_clamped = clamped_o;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{hyp2f1, hyp2f1_a1_gauss_cf, hyp2f1_polynomial_dd};
    use crate::error::MathError;
    use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, with_math_work_budget};

    #[test]
    fn hyp2f1_polynomial_dd_resolves_severe_cancellation_against_closed_form() {
        // Closed-form identity: 2F1(-n, 2; 1; x) = d/dx [x (1 - x)^n] = (1 - x)^{n - 1} (1 - (n + 1) x).
        // For n = 12, x = 0.9, max term ~ 3.4e3 while the true value is -1.07e-10 (cancellation ~ 3e13 > CANC_F64_SWITCH),
        // so hyp2f1 must invoke hyp2f1_polynomial_dd and recover full double-precision accuracy.
        let n = 12_usize;
        let x = 0.9_f64;
        let expected = (1.0 - x).powi((n - 1) as i32) * (1.0 - ((n + 1) as f64) * x);
        let via_public = hyp2f1(-(n as f64), 2.0, 1.0, x).unwrap();
        assert!((via_public - expected).abs() <= 1e-12 * expected.abs(), "hyp2f1(-12, 2; 1; 0.9): got {via_public:e} vs {expected:e}");
        let via_dd = hyp2f1_polynomial_dd(n, 2.0, 1.0, x, 0.0).unwrap().expect("dd polynomial must succeed");
        assert!((via_dd - expected).abs() <= 1e-13 * expected.abs(), "hyp2f1_polynomial_dd: got {via_dd:e} vs {expected:e}");
    }

    #[test]
    fn hyp2f1_a1_gauss_cf_matches_closed_forms_and_guards_unstable_regimes() {
        // oracle: analytical (Gil, Segura & Temme 2007, §6.7.2, eqs. 6.73-6.74; DLMF §15.4.1, §15.4.5, §15.12)
        // 2F1(1, 1; 2; x) = -ln(1 - x) / x
        for &x in &[-50.0_f64, -5.0, -0.75, 0.5, 0.9, 0.99] {
            let expected = -((-x).ln_1p()) / x;
            let got = hyp2f1_a1_gauss_cf(1.0, 2.0, x, 0.0).unwrap().expect("CF must converge for 2F1(1,1;2;x)");
            assert!((got - expected).abs() <= 1e-13 * expected.abs(), "2F1(1,1;2;{x}): got={got:.16} vs {expected:.16}");
        }
        // 2F1(1, 0.5; 1.5; -u^2) = atan(u) / u
        for &u in &[0.25_f64, 1.0, 3.0, 10.0] {
            let expected = u.atan() / u;
            let got = hyp2f1_a1_gauss_cf(0.5, 1.5, -(u * u), 0.0).unwrap().expect("CF must converge for atan(u)/u");
            assert!((got - expected).abs() <= 1e-13 * expected.abs(), "atan({u})/{u}: got={got:.16} vs {expected:.16}");
        }
        // Exact rational termination p = c + 1: 2F1(1, c + 1; c; x) = (1 - x)^{-2} * (1 - ((c - 1) / c) * x)
        // when p * x < c (e.g. c = 10, p = 11, x = 0.9 -> p*x = 9.9 < 10).
        let expected_rat = (1.0 - 0.9 * (9.0 / 10.0)) / (0.1_f64 * 0.1_f64);
        let got_rat = hyp2f1_a1_gauss_cf(11.0, 10.0, 0.9, 0.0).unwrap().expect("CF must terminate for p=c+1");
        assert!((got_rat - expected_rat).abs() <= 1e-13 * expected_rat.abs(), "got={got_rat} vs {expected_rat}");

        // Huge overflow-prone parameters (including c - p > f64::MAX when p = -1e308, c = 1e308).
        let got_huge_pos = hyp2f1_a1_gauss_cf(0.5e308, 1.0e308, 0.9, 0.0).unwrap().expect("CF must handle 1e308");
        let exp_huge_pos = 1.0 / (1.0 - 0.45);
        assert!((got_huge_pos - exp_huge_pos).abs() <= 1e-14 * exp_huge_pos);
        let got_huge_neg = hyp2f1_a1_gauss_cf(-1.0e308, 1.0e308, 0.9, 0.0).unwrap().expect("CF must avoid c-p overflow");
        let exp_huge_neg = 1.0 / (1.0 + 0.9);
        assert!((got_huge_neg - exp_huge_neg).abs() <= 1e-14 * exp_huge_neg);

        // Unstable interior-peak regime (p > 0, x > 0, p * x >= c), invalid c <= 0, x >= 1, and tiny subnormal c
        // must safely return Ok(None) rather than falsely converging or producing NaN.
        assert_eq!(hyp2f1_a1_gauss_cf(2e12, 1e12, 0.9, 0.0).unwrap(), None);
        assert_eq!(hyp2f1_a1_gauss_cf(50.5, 10.0, 0.9, 0.0).unwrap(), None);
        assert_eq!(hyp2f1_a1_gauss_cf(1.0, 0.0, 0.5, 0.0).unwrap(), None);
        assert_eq!(hyp2f1_a1_gauss_cf(1.0, -2.5, 0.5, 0.0).unwrap(), None);
        assert_eq!(hyp2f1_a1_gauss_cf(1.0, 2.0, 1.0, 0.0).unwrap(), None);
        assert_eq!(hyp2f1_a1_gauss_cf(1.0, f64::from_bits(1), 0.9, 0.0).unwrap(), None);

        // Scoped work-budget enforcement must abort immediately and propagate WORK_BUDGET_ALGORITHM.
        let (res, _used, exceeded) = with_math_work_budget(1, || hyp2f1_a1_gauss_cf(1e12, 2e12, 0.9, 0.0));
        assert!(exceeded, "1-step work budget must trigger on multi-step Gauss CF");
        assert!(matches!(res, Err(MathError::NotConverged { algorithm, .. }) if algorithm == WORK_BUDGET_ALGORITHM));
    }
}

//! Confluent hypergeometric functions `hyp1f1` (Kummer `M`) and `confluent_u` (Tricomi `U`).
//!
//! Reference: NIST DLMF Ch. 13 (`https://dlmf.nist.gov/13`), Pearson, Olver & Porter (2017).

use crate::SafeClamp;
use crate::error::MathError;
use crate::special::gamma::{digamma, ln_beta, ln_gamma};
use crate::special::work_budget::charge_math_work_step;

use super::{
    CANC_DD_REJECT, CANC_F64_REJECT, CANC_F64_SWITCH, EXP_OVERFLOW_LN, LogTrapConfig, MAX_CONTIGUOUS_STEPS, MAX_HYPER_ITERS, SCALE_DN, SCALE_UP,
    integrate_log_sum_exp_trap, is_nonpos_int, ln_gamma_sign, rescale_pair, rescale_triple, signed_exp, try_nonpos_int_deg,
};
use crate::special::dd::{Dd, rescale_dd_pair};

/// Kummer's confluent hypergeometric function of the first kind `M(a, b, x) = 1F1(a; b; x)`
/// (DLMF §13.2.2).
///
/// Applies Kummer's first transformation `M(a, b, x) = exp(x) * M(b - a, b, -x)` (DLMF §13.2.39)
/// for all `x < 0` (including negative `b` and `x <= -700`) with log-scaled series accumulation
/// and DLMF §13.7.2 large-`|x|` asymptotics to prevent alternating-series cancellation and
/// premature `exp(x)` underflow.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `b` is a non-positive integer pole (`0, -1, -2, ...`)
/// or non-finite, [`MathError::DomainError`] if `a` or `x` is non-finite, or
/// [`MathError::NotConverged`] if the series fails to converge within the iteration budget.
pub fn hyp1f1(a: f64, b: f64, x: f64) -> Result<f64, MathError> {
    if !a.is_finite() {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !b.is_finite() || is_nonpos_int(b) {
        return Err(MathError::InvalidParameter { name: "b", value: b });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 || a == 0.0 {
        return Ok(1.0);
    }
    if (a - b) == 0.0 {
        return Ok(x.exp());
    }
    if let Some(deg) = try_nonpos_int_deg(a, "hyp1f1_polynomial")? {
        return hyp1f1_polynomial_scaled(deg, b, x, 0.0);
    }
    // For all x < 0 (regardless of the sign of b or whether x <= -700), Kummer's transformation
    // M(a, b, x) = exp(x) * M(b - a, b, -x) (DLMF §13.2.39) maps x < 0 to -x > 0 so the series
    // is eventually constant-sign (free of catastrophic alternating cancellation). Carrying `x`
    // as a log-prefactor avoids premature `exp(x) == 0` underflow when `x <= -700`.
    if x < 0.0 {
        let ba = b - a;
        if let Some(deg) = try_nonpos_int_deg(ba, "hyp1f1_polynomial")? {
            return hyp1f1_polynomial_scaled(deg, b, -x, x);
        }
        let z = -x;
        let p_scale = a.abs().max(b.abs()).max((1.0 + a - b).abs()).max(1.0);
        if z >= 100.0
            && z >= 40.0 * p_scale
            && let Some(val) = hyp1f1_large_neg_x_asymp(a, b, z)?
        {
            return Ok(val);
        }
        return hyp1f1_series_scaled(ba, b, z, x);
    }
    // Never apply Kummer when x > 0: the direct series is already eventually constant-sign for
    // k > max(-a, -b), whereas flipping to -x introduces catastrophic alternating cancellation.
    hyp1f1_series_scaled(a, b, x, 0.0)
}

fn hyp1f1_polynomial_scaled(deg: usize, b: f64, x: f64, ln_pre: f64) -> Result<f64, MathError> {
    if deg == 0 {
        return Ok(signed_exp(ln_pre, 1.0));
    }
    let a = -(deg as f64);
    // DLMF §13.2.2: near-zero x early-out. Every step factor satisfies
    // |((a + k) / (k + 1)) * (x / (b + k))| <= max(|a|, 1) * (|x| / b_floor).
    let b_floor = if b > 0.0 { b } else { (b - b.round()).abs() };
    if b_floor > 0.0 {
        let a_max = a.abs().max(1.0);
        let r_bound = if b_floor >= f64::MIN_POSITIVE { (a_max / b_floor) * x.abs() } else { a_max * (x.abs() / b_floor) };
        if r_bound <= 0.125 * f64::EPSILON {
            return Ok(signed_exp(ln_pre, 1.0));
        }
    }
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    for k in 0..deg {
        charge_math_work_step()?;
        let kf = k as f64;
        let b_k = b + kf;
        if b_k == 0.0 {
            return Err(MathError::InvalidParameter { name: "b", value: b });
        }
        let a_k = a + kf;
        let kp1 = kf + 1.0;
        let r_ab = a_k / b_k;
        let step = if a_k == 0.0 || x == 0.0 {
            0.0
        } else if (b_k.abs() < f64::MIN_POSITIVE || r_ab.is_infinite()) && x.abs() < a_k.abs() {
            (x / b_k) * (a_k / kp1)
        } else {
            r_ab * (x / kp1)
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
    // Cancellation detected in the terminating polynomial: use the exact Laguerre three-term
    // recurrence in double-double (DLMF §13.3.1), or Tricomi's Bessel expansion (DLMF §13.11.1).
    if b > 0.0 && x > 0.0 {
        if let Some(val) = hyp1f1_laguerre_dd(deg, b, x, ln_pre)? {
            return Ok(val);
        }
        if let Some(val) = hyp1f1_tricomi_dd(a, b, x, ln_pre)? {
            return Ok(val);
        }
    }
    if canc <= CANC_F64_REJECT {
        if sum == 0.0 {
            return Ok(0.0);
        }
        return Ok(signed_exp(ln_pre + ln_scale + sum.abs().ln(), sum.signum()));
    }
    Err(MathError::NotConverged { algorithm: "hyp1f1_polynomial_cancellation", iterations: deg })
}

fn hyp1f1_series_scaled(a: f64, b: f64, x: f64, ln_pre: f64) -> Result<f64, MathError> {
    // DLMF §13.2.2: near-zero x early-out. Since |a + k| / (k + 1) <= max(|a|, 1) for all k >= 0
    // and |b + k| >= b_floor, every step ratio is bounded by r_bound; when r_bound <= 0.125 * eps,
    // |M(a, b, x) - 1| <= 0.13 * eps, so the series equals 1.0 to full binary64 precision.
    let ax = x.abs();
    let b_floor = if b > 0.0 { b } else { (b - b.round()).abs() };
    if b_floor > 0.0 {
        let a_max = a.abs().max(1.0);
        let r_bound = if b_floor >= f64::MIN_POSITIVE { (a_max / b_floor) * ax } else { a_max * (ax / b_floor) };
        if r_bound <= 0.125 * f64::EPSILON {
            return Ok(signed_exp(ln_pre, 1.0));
        }
    }
    let all_positive = a > 0.0 && b > 0.0 && x > 0.0;
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    let min_k = (-a).max(-b).max(0.0);
    for k in 0..MAX_HYPER_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let b_k = b + kf;
        if b_k == 0.0 {
            return Err(MathError::InvalidParameter { name: "b", value: b });
        }
        // For b + k > 0, every subsequent |factor(j)| (j >= k) is uniformly bounded above by:
        // |x| * min(max(|a+k|/(b+k), 1)/(k+1), max(|a+k|/(k+1), 1)/(b+k)) (DLMF §13.2.2).
        let future_bound = if b_k > 0.0 {
            let a_abs = (a + kf).abs();
            let bound1 = (a_abs / b_k).max(1.0) * (ax / (kf + 1.0));
            let bound2 = (a_abs / (kf + 1.0)).max(1.0) * (ax / b_k);
            bound1.min(bound2)
        } else {
            f64::INFINITY
        };
        let a_k = a + kf;
        let kp1 = kf + 1.0;
        let r_ab = a_k / b_k;
        let step = if a_k == 0.0 || x == 0.0 {
            0.0
        } else if (b_k.abs() < f64::MIN_POSITIVE || r_ab.is_infinite()) && ax < a_k.abs() {
            (x / b_k) * (a_k / kp1)
        } else {
            r_ab * (x / kp1)
        };
        term *= step;
        if !term.is_finite() {
            return Ok(term);
        }
        if term == 0.0 {
            let exact_zero = a_k == 0.0;
            if !exact_zero && !(b_k > 0.0 && future_bound < 0.9) {
                return Err(MathError::NotConverged { algorithm: "hyp1f1_series_underflow", iterations: k });
            }
        }
        max_term = max_term.max(term.abs());
        let next = sum + term;
        let past_growth = b_k > 0.0
            && future_bound < 1.0
            && term.abs() * future_bound <= 0.25 * f64::EPSILON * (1.0 - future_bound) * next.abs().max(f64::MIN_POSITIVE);
        let converged = term == 0.0 || (kf > min_k && past_growth && term.abs() <= 0.25 * f64::EPSILON * next.abs().max(f64::MIN_POSITIVE));
        if converged {
            let canc = if next == 0.0 { f64::INFINITY } else { max_term / next.abs() };
            if canc <= CANC_F64_SWITCH {
                if next == 0.0 {
                    return Ok(0.0);
                }
                return Ok(signed_exp(ln_pre + ln_scale + next.abs().ln(), next.signum()));
            }
            if x > 0.0
                && b > 0.0
                && 0.5 * b - a > 0.0
                && let Some(val) = hyp1f1_tricomi_dd(a, b, x, ln_pre)?
            {
                return Ok(val);
            }
            if canc <= CANC_F64_REJECT {
                if next == 0.0 {
                    return Ok(0.0);
                }
                return Ok(signed_exp(ln_pre + ln_scale + next.abs().ln(), next.signum()));
            }
            return Err(MathError::NotConverged { algorithm: "hyp1f1_series_cancellation", iterations: k });
        }
        sum = next;
        rescale_triple(&mut term, &mut sum, &mut max_term, &mut ln_scale);
        // DLMF §13.2.2: for strictly positive series (a > 0, b > 0, x > 0), partial sums are
        // strictly increasing lower bounds, so exceeding EXP_OVERFLOW_LN + 1 guarantees +Inf.
        if all_positive && ln_pre + ln_scale + sum.ln() > EXP_OVERFLOW_LN + 1.0 {
            return Ok(f64::INFINITY);
        }
    }
    Err(MathError::NotConverged { algorithm: "hyp1f1_series", iterations: MAX_HYPER_ITERS })
}

/// Exact generalized Laguerre three-term recurrence (DLMF §13.3.1) for `exp(ln_pre) * M(-deg, b, x)`
/// evaluated in double-double precision to avoid alternating-series cancellation.
fn hyp1f1_laguerre_dd(deg: usize, b: f64, x: f64, ln_pre: f64) -> Result<Option<f64>, MathError> {
    if deg == 0 {
        return Ok(Some(signed_exp(ln_pre, 1.0)));
    }
    let b_dd = Dd::from_f64(b);
    let x_dd = Dd::from_f64(x);
    let mut f_prev = Dd::ONE; // M(0, b, x) = 1
    let mut f_curr = Dd::ONE.sub(x_dd.div(b_dd)); // M(-1, b, x) = 1 - x / b
    let mut ln_sc = 0.0_f64;
    let mut max_amp = f_prev.abs_hi().max(f_curr.abs_hi());
    for k in 1..deg {
        charge_math_work_step()?;
        let ak = -(k as f64);
        let ak_dd = Dd::from_f64(ak);
        let coeff_curr = Dd::from_f64(2.0 * ak).sub(b_dd).add(x_dd);
        let denom = b_dd.sub(ak_dd);
        if denom.abs_hi() <= 1e-15 {
            return Ok(None);
        }
        let f_next = ak_dd.mul(f_prev).sub(coeff_curr.mul(f_curr)).div(denom);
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

/// Compute `J_{nu_start + n}(z)` for `n = 0..count` (with `nu_start > -1`, `z > 0`) in double-double
/// precision via Miller's backward recurrence and unified Neumann normalization (DLMF §10.23.9),
/// returning `(scaled_values, ln_scale)` such that `J_{nu_start + n}(z) = scaled_values[n] * exp(ln_scale)`.
fn bessel_j_seq_dd(nu_start: f64, count: usize, z: Dd) -> Result<Option<(Vec<Dd>, f64)>, MathError> {
    if !nu_start.is_finite() || nu_start <= -1.0 || !z.is_finite() || z.hi <= 0.0 {
        return Ok(None);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let extra = (z.hi.ceil() as usize).min(2_000);
    let n_top = count.saturating_add(extra).saturating_add(120);
    let mut vals = vec![Dd::ZERO; n_top + 1];
    let mut j_next = Dd::ZERO;
    let mut j_curr = Dd::from_f64(1e-100);
    if let Some(slot) = vals.get_mut(n_top) {
        *slot = j_curr;
    }
    let two_over_z = Dd::from_f64(2.0).div(z);
    for k in (1..=n_top).rev() {
        charge_math_work_step()?;
        let nu = Dd::from_f64(nu_start).add(Dd::from_f64(k as f64));
        let j_prev = nu.mul(two_over_z).mul(j_curr).sub(j_next);
        if !j_prev.is_finite() {
            return Ok(None);
        }
        if let Some(slot) = vals.get_mut(k - 1) {
            *slot = j_prev;
        }
        j_next = j_curr;
        j_curr = j_prev;
        if j_curr.abs_hi() > 1e150 {
            if let Some(slice) = vals.get_mut((k - 1)..=n_top) {
                for v in slice {
                    *v = v.mul_pow2(SCALE_DN);
                }
            }
            j_next = j_next.mul_pow2(SCALE_DN);
            j_curr = j_curr.mul_pow2(SCALE_DN);
        }
    }
    // Unified Neumann sum (DLMF §10.23.9): valid for all `nu_start > -1` including `nu_start == 0`.
    let nu_dd = Dd::from_f64(nu_start);
    let Some(&v0) = vals.first() else {
        return Ok(None);
    };
    let mut norm = v0;
    let mut prod_part = Dd::ONE;
    for m in 1..=(n_top / 2) {
        charge_math_work_step()?;
        if m >= 2 {
            let factor = nu_dd.add(Dd::from_f64((m - 1) as f64)).div_f64(m as f64);
            prod_part = prod_part.mul(factor);
        }
        let coeff = nu_dd.add(Dd::from_f64((2 * m) as f64)).mul(prod_part);
        let Some(&v2m) = vals.get(2 * m) else {
            return Ok(None);
        };
        let term = coeff.mul(v2m);
        if !term.is_finite() {
            return Ok(None);
        }
        norm = norm.add(term);
    }
    if norm.abs_hi() == 0.0 || !norm.is_finite() {
        return Ok(None);
    }
    let ln_target = nu_start * (0.5 * z.hi).ln() - ln_gamma(nu_start + 1.0)?;
    let ln_scale = ln_target - norm.abs_hi().ln();
    let sign = if norm.hi >= 0.0 { 1.0 } else { -1.0 };
    let out = vals.into_iter().take(count).map(|v| if sign < 0.0 { Dd { hi: -v.hi, lo: -v.lo } } else { v }).collect();
    Ok(Some((out, ln_scale)))
}

/// Tricomi's Bessel-function expansion of `exp(ln_pre) * M(a, b, x)` (DLMF §13.11.1; Tricomi 1950;
/// Pearson, Olver & Porter 2017 §3.4) in double-double precision for `b > 0`, `x > 0`, and
/// `kappa = b/2 - a > 0`.
fn hyp1f1_tricomi_dd(a: f64, b: f64, x: f64, ln_pre: f64) -> Result<Option<f64>, MathError> {
    let kappa_dd = Dd::from_f64(0.5 * b).sub(Dd::from_f64(a));
    if kappa_dd.hi <= 0.0 || b <= 0.0 || x <= 0.0 {
        return Ok(None);
    }
    let kx_dd = kappa_dd.mul(Dd::from_f64(x));
    let z_dd = kx_dd.sqrt().mul_pow2(2.0);
    let max_n = 350_usize;
    let Some((j_seq, ln_j_sc)) = bessel_j_seq_dd(b - 1.0, max_n, z_dd)? else {
        return Ok(None);
    };
    let ratio = Dd::from_f64(x).div(z_dd);
    let r2 = ratio.mul(ratio);
    let r3 = r2.mul(ratio);
    let b_dd = Dd::from_f64(b);
    let two_kappa_r3 = kappa_dd.mul_pow2(2.0).mul(r3);

    let mut b_m2 = Dd::ONE;
    let mut b_m1 = Dd::ZERO;
    let mut b_0 = b_dd.mul_pow2(0.5).mul(r2);
    let (Some(&j0), Some(&j2)) = (j_seq.first(), j_seq.get(2)) else {
        return Ok(None);
    };
    let t0 = b_m2.mul(j0);
    let t2 = b_0.mul(j2);
    let mut sum = t0.add(t2);
    let mut max_term = t0.abs_hi().max(t2.abs_hi());
    let mut converged = false;
    for n in 2..(max_n - 1) {
        charge_math_work_step()?;
        let c1 = Dd::from_f64((n - 1) as f64).add(b_dd).mul(r2);
        let b_next = c1.mul(b_m1).sub(two_kappa_r3.mul(b_m2)).div_f64((n + 1) as f64);
        let Some(&jn1) = j_seq.get(n + 1) else {
            return Ok(None);
        };
        let term = b_next.mul(jn1);
        if !term.is_finite() {
            return Ok(None);
        }
        sum = sum.add(term);
        max_term = max_term.max(term.abs_hi());
        b_m2 = b_m1;
        b_m1 = b_0;
        b_0 = b_next;
        if n > 12 && term.abs_hi() <= 1e-26 * sum.abs_hi().max(f64::MIN_POSITIVE) {
            converged = true;
            break;
        }
    }
    if !converged || !sum.is_finite() {
        return Ok(None);
    }
    let abs_sum = sum.abs_hi();
    if abs_sum == 0.0 || max_term / abs_sum > CANC_DD_REJECT {
        return Ok(None);
    }
    let ln_pref = ln_pre + 0.5 * x + ln_gamma(b)? - 0.5 * (b - 1.0) * kx_dd.hi.ln() + ln_j_sc;
    Ok(Some(signed_exp(ln_pref + abs_sum.ln(), sum.hi.signum())))
}

/// Large negative-argument asymptotic expansion for `M(a, b, -z)` (`z = -x >> 1`, DLMF §13.7.2):
/// `M(a, b, -z) ~ [Gamma(b) / Gamma(b - a)] * z^{-a} * sum_{k>=0} ((a)_k (1 + a - b)_k / k!) z^{-k}`
/// whenever the exponentially suppressed `e^{-z}` branch is provably `< e^{-50}` relative to the
/// algebraic branch.
fn hyp1f1_large_neg_x_asymp(a: f64, b: f64, z: f64) -> Result<Option<f64>, MathError> {
    if is_nonpos_int(a) || is_nonpos_int(b - a) {
        return Ok(None);
    }
    let (lg_a, _) = ln_gamma_sign(a)?;
    let (lg_b, sg_b) = ln_gamma_sign(b)?;
    let (lg_ba, sg_ba) = ln_gamma_sign(b - a)?;
    let ln_z = z.ln();
    // Exact log-magnitude ratio of the omitted e^{-z} branch to the algebraic z^{-a} branch.
    let ln_subdominant_ratio = -z + (2.0 * a - b) * ln_z + lg_ba - lg_a;
    if !ln_subdominant_ratio.is_finite() || ln_subdominant_ratio >= -50.0 {
        return Ok(None);
    }
    let inv_z = 1.0 / z;
    // DLMF §13.7.2: 1-term asymptotic early-out when |a * (1 + a - b)| / z <= 0.25 * eps and k=1
    // contracts (factored to prevent > 1e308 intermediate product overflow).
    let c0 = (a.abs() * inv_z) * (1.0 + a - b).abs();
    if c0 == 0.0 || (c0 <= 0.25 * f64::EPSILON && ((a + 1.0).abs() * inv_z) * (2.0 + a - b).abs() <= 0.5) {
        let ln_res = lg_b - lg_ba - a * ln_z;
        return Ok(Some(signed_exp(ln_res, sg_b * sg_ba)));
    }
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let mut prev_abs = f64::INFINITY;
    for k in 0..64_u32 {
        charge_math_work_step()?;
        let kf = f64::from(k);
        let next = term * ((a + kf) * inv_z) * ((1.0 + a - b + kf) / (kf + 1.0));
        let next_abs = next.abs();
        if !next.is_finite() || (k > 1 && next_abs > prev_abs) {
            return Ok(None);
        }
        term = next;
        prev_abs = next_abs;
        sum += term;
        if next_abs <= 0.25 * f64::EPSILON * sum.abs() {
            if sum == 0.0 {
                return Ok(Some(0.0));
            }
            let ln_res = lg_b - lg_ba - a * ln_z + sum.abs().ln();
            let sign = sg_b * sg_ba * sum.signum();
            return Ok(Some(signed_exp(ln_res, sign)));
        }
    }
    Ok(None)
}

/// Tricomi's confluent hypergeometric function of the second kind `U(a, b, x)` for real `x > 0`
/// (and terminating polynomial cases for non-positive integer `a`; DLMF §13.2.6, §13.4.4).
///
/// Uses the strictly positive Laplace integral representation with double-exponential quadrature
/// in log-space for `a > 0` (completely free of `0/0` singularities at integer `b`), `O(deg)`
/// scaled orthogonal Laguerre recurrence / Kummer reflection for non-positive integer `a`, and
/// pivoted Kummer-reflected log-scaled contiguous recurrences (DLMF §13.2.40, §13.3.4, §13.3.7)
/// for general `a < 0`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a` or `b` is non-finite, [`MathError::DomainError`]
/// if `x < 0` (when `a` is not a non-positive integer), `x == 0` with `b >= 1`, or `x` is
/// non-finite, or [`MathError::NotConverged`] if evaluation fails to converge.
pub fn confluent_u(a: f64, b: f64, x: f64) -> Result<f64, MathError> {
    if !a.is_finite() {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !b.is_finite() {
        return Err(MathError::InvalidParameter { name: "b", value: b });
    }
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if let Some(deg) = try_nonpos_int_deg(a, "confluent_u_polynomial")? {
        return confluent_u_polynomial(deg, b, x);
    }
    if x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        if b < 1.0 {
            if is_nonpos_int(a - b + 1.0) {
                return Ok(0.0);
            }
            // When a > 0, Gamma(1 - b) / Gamma(1 - b + a) = B(1 - b, a) / Gamma(a), avoiding
            // O(|b| * eps) subtraction loss between two large `ln_gamma` evaluations.
            if a > 0.0 {
                let ln_ratio = ln_beta(1.0 - b, a)? - ln_gamma(a)?;
                return Ok(signed_exp(ln_ratio, 1.0));
            }
            let (lg_num, sg_num) = ln_gamma_sign(1.0 - b)?;
            let (lg_den, sg_den) = ln_gamma_sign(a - b + 1.0)?;
            return Ok(signed_exp(lg_num - lg_den, sg_num * sg_den));
        }
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if a > 0.0 {
        let ln_u = confluent_u_positive_a_ln(a, b, x)?;
        return Ok(signed_exp(ln_u, 1.0));
    }
    // General a < 0 (non-integer), x > 0: check Kummer reflection U(a, b, x) = x^{1-b} U(a-b+1, 2-b, x)
    // (DLMF §13.2.40) when a - b + 1 is a non-positive integer (exact polynomial) or strictly positive.
    let a_refl = a - b + 1.0;
    let ln_x = x.ln();
    if let Some(deg) = try_nonpos_int_deg(a_refl, "confluent_u_polynomial")? {
        return confluent_u_polynomial_scaled(deg, 2.0 - b, x, (1.0 - b) * ln_x, 1.0);
    }
    if a_refl > 0.0 {
        let ln_u = (1.0 - b) * ln_x + confluent_u_positive_a_ln(a_refl, 2.0 - b, x)?;
        return Ok(signed_exp(ln_u, 1.0));
    }
    // If b < 1, reflect to b' = 2 - b > 1 so the pivoted contiguous recurrence always operates with b >= 1.
    if b < 1.0 { confluent_u_neg_a_b_ge_1_scaled(a_refl, 2.0 - b, x, (1.0 - b) * ln_x) } else { confluent_u_neg_a_b_ge_1_scaled(a, b, x, 0.0) }
}

/// Evaluate exact polynomial `U(-n, b, x)` in `O(n)` time without `Inf * 0 = NaN` cancellation.
fn confluent_u_polynomial(deg: usize, b: f64, x: f64) -> Result<f64, MathError> {
    confluent_u_polynomial_scaled(deg, b, x, 0.0, 1.0)
}

fn confluent_u_polynomial_scaled(deg: usize, b: f64, x: f64, ln_pre: f64, sign_pre: f64) -> Result<f64, MathError> {
    if deg == 0 {
        return Ok(signed_exp(ln_pre, sign_pre));
    }
    if x == 0.0 {
        // U(-n, b, 0) = (-1)^n * (b)_n
        let mut ln_abs = ln_pre;
        let mut sign = if (deg & 1) == 0 { sign_pre } else { -sign_pre };
        for j in 0..deg {
            charge_math_work_step()?;
            let v = b + (j as f64);
            if v == 0.0 {
                return Ok(0.0);
            }
            if v < 0.0 {
                sign = -sign;
            }
            ln_abs += v.abs().ln();
        }
        return Ok(signed_exp(ln_abs, sign));
    }
    // Non-positive integer b = -m with 0 <= m < deg: exact Kummer reflection
    // U(-n, -m, x) = x^{m + 1} * U(-(n - m - 1), m + 2, x) eliminates catastrophic
    // cancellation and `Inf * 0 = NaN` at the zero of `(b)_k` (DLMF §13.2.40).
    if b <= 0.0 && b.fract() == 0.0 {
        let m_f = -b;
        if m_f < deg as f64 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let m = m_f as usize;
            let deg_p = deg - m - 1;
            let b_p = (m + 2) as f64;
            let pow_exp = m + 1;
            let sign_p = if x < 0.0 && (pow_exp & 1) == 1 { -sign_pre } else { sign_pre };
            let ln_p = ln_pre + (pow_exp as f64) * x.abs().ln();
            return confluent_u_polynomial_laguerre(deg_p, b_p, x, ln_p, sign_p);
        }
    }
    if b > 0.0 {
        return confluent_u_polynomial_laguerre(deg, b, x, ln_pre, sign_pre);
    }
    // b <= 0 and x > 0 (either b <= -deg or non-integer -deg < b < 0):
    // Kummer reflection U(-n, b, x) = x^{1 - b} U(1 - b - n, 2 - b, x) maps b -> 2 - b >= 2 > 0,
    // completely avoiding the forward-recurrence cancellation near m ~ -b.
    if x > 0.0 {
        let a_refl = 1.0 - b - (deg as f64);
        let ln_p = ln_pre + (1.0 - b) * x.ln();
        if a_refl > 0.0 {
            let ln_u = ln_p + confluent_u_positive_a_ln(a_refl, 2.0 - b, x)?;
            return Ok(signed_exp(ln_u, sign_pre));
        }
        let val = confluent_u_neg_a_b_ge_1_scaled(a_refl, 2.0 - b, x, ln_p)?;
        return Ok(sign_pre * val);
    }
    // b <= 0 and x < 0: use scaled descending polynomial sum
    // U(-n, b, x) = x^n * sum_{j=0}^n (-n)_j (1 - b - n)_j / (j! (-x)^j).
    confluent_u_polynomial_descending_sum(deg, b, x, ln_pre, sign_pre)
}

/// `O(deg)` scaled 3-term orthogonal Laguerre recurrence for `U(-n, b, x)`:
/// `P_0 = 1`, `P_1 = x - b`, `P_{m+1} = (x - 2m - b) P_m - m(m + b - 1) P_{m-1}` (DLMF §13.3.7).
/// Unconditionally stable for all `b > 0` and all real `x`.
fn confluent_u_polynomial_laguerre(deg: usize, b: f64, x: f64, ln_pre: f64, sign_pre: f64) -> Result<f64, MathError> {
    if deg == 0 {
        return Ok(signed_exp(ln_pre, sign_pre));
    }
    let mut p0 = 1.0_f64;
    let mut p1 = x - b;
    let mut ln_scale = 0.0_f64;
    for m in 1..deg {
        charge_math_work_step()?;
        let mf = m as f64;
        let p2 = (x - 2.0 * mf - b) * p1 - (mf * (mf + b - 1.0)) * p0;
        if !p2.is_finite() {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        p0 = p1;
        p1 = p2;
        rescale_pair(&mut p0, &mut p1, &mut ln_scale);
    }
    if p1 == 0.0 {
        return Ok(0.0);
    }
    Ok(signed_exp(ln_pre + ln_scale + p1.abs().ln(), sign_pre * p1.signum()))
}

fn confluent_u_polynomial_descending_sum(deg: usize, b: f64, x: f64, ln_pre: f64, sign_pre: f64) -> Result<f64, MathError> {
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    let nf = deg as f64;
    for j in 1..=deg {
        charge_math_work_step()?;
        let jf = j as f64;
        term *= -((nf - jf + 1.0) * (b + nf - jf)) / (jf * x);
        if !term.is_finite() {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        if term == 0.0 {
            break;
        }
        sum += term;
        rescale_pair(&mut term, &mut sum, &mut ln_scale);
    }
    if sum == 0.0 {
        return Ok(0.0);
    }
    let x_pow_sign = if x < 0.0 && (deg & 1) == 1 { -1.0 } else { 1.0 };
    let ln_res = ln_pre + nf * x.abs().ln() + ln_scale + sum.abs().ln();
    Ok(signed_exp(ln_res, sign_pre * x_pow_sign * sum.signum()))
}

/// Evaluate `exp(ln_pre) * U(a, b, x)` for non-integer `a < 0`, `b >= 1`, `x > 0`.
///
/// Direct downward `a`-recurrence (DLMF §13.3.7) is stable when `b <= x + 1`, but becomes
/// exponentially ill-conditioned when `b >> x` (the minimal-solution regime). Pivoting `b`
/// down to `b0 <= max(x + 1, 1.5)`, running log-scaled downward `a`-recurrence at `(b0 - 1, b0)`,
/// and stepping upward in `b` via DLMF §13.3.4 (`x U(a, b + 1, x) = (b + x - 1) U(a, b, x) +
/// (a - b + 1) U(a, b - 1, x)`, where `U` is strictly dominant as `b -> +inf`) achieves full
/// `f64` accuracy across all `(a < 0, b, x > 0)`.
fn confluent_u_neg_a_b_ge_1_scaled(a: f64, b: f64, x: f64, ln_pre: f64) -> Result<f64, MathError> {
    let b_cap = (x + 1.0).max(1.5);
    if b <= b_cap {
        let (mant, ln_sc) = confluent_u_downward_a_scaled(a, b, x)?;
        if mant == 0.0 {
            return Ok(0.0);
        }
        return Ok(signed_exp(ln_pre + ln_sc + mant.abs().ln(), mant.signum()));
    }
    let m_f = (b - b_cap).ceil();
    if m_f > MAX_CONTIGUOUS_STEPS as f64 {
        return Err(MathError::NotConverged { algorithm: "confluent_u_recurrence", iterations: MAX_CONTIGUOUS_STEPS });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let m = m_f as usize;
    let b0 = b - m_f;
    let (m_prev, ln_prev) = confluent_u_downward_a_scaled(a, b0 - 1.0, x)?;
    let (m_curr, ln_curr) = confluent_u_downward_a_scaled(a, b0, x)?;

    let (mut u_prev, mut u_curr, mut ln_scale) = align_scaled_pair(m_prev, ln_prev, m_curr, ln_curr);
    for step in 0..m {
        charge_math_work_step()?;
        let cur_b = b0 + (step as f64);
        let u_next = ((cur_b + x - 1.0) * u_curr + (a - cur_b + 1.0) * u_prev) / x;
        if !u_next.is_finite() {
            return Ok(u_next);
        }
        u_prev = u_curr;
        u_curr = u_next;
        rescale_pair(&mut u_prev, &mut u_curr, &mut ln_scale);
    }
    if u_curr == 0.0 {
        return Ok(0.0);
    }
    Ok(signed_exp(ln_pre + ln_scale + u_curr.abs().ln(), u_curr.signum()))
}

fn align_scaled_pair(m1: f64, ln1: f64, m2: f64, ln2: f64) -> (f64, f64, f64) {
    if m1 == 0.0 && m2 == 0.0 {
        return (0.0, 0.0, 0.0);
    }
    if m1 == 0.0 {
        return (0.0, m2, ln2);
    }
    if m2 == 0.0 {
        return (m1, 0.0, ln1);
    }
    if ln1 >= ln2 {
        let diff = ln2 - ln1;
        let s2 = if diff < -745.0 { 0.0 } else { m2 * diff.exp() };
        (m1, s2, ln1)
    } else {
        let diff = ln1 - ln2;
        let s1 = if diff < -745.0 { 0.0 } else { m1 * diff.exp() };
        (s1, m2, ln2)
    }
}

/// Log-scaled downward `a`-recurrence (DLMF §13.3.7) for non-integer `a < 0`, returning
/// `(mantissa, ln_scale)` such that `U(a, b, x) = mantissa * exp(ln_scale)`.
fn confluent_u_downward_a_scaled(a: f64, b: f64, x: f64) -> Result<(f64, f64), MathError> {
    let shift = (-a).ceil();
    if shift > MAX_CONTIGUOUS_STEPS as f64 {
        return Err(MathError::NotConverged { algorithm: "confluent_u_recurrence", iterations: MAX_CONTIGUOUS_STEPS });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let steps = shift as usize;
    let a_pos = a + shift;
    let ln_hi = confluent_u_positive_a_ln(a_pos + 1.0, b, x)?;
    let ln_curr = confluent_u_positive_a_ln(a_pos, b, x)?;
    let (mut u_hi, mut u_curr, mut ln_scale) = align_scaled_pair(1.0, ln_hi, 1.0, ln_curr);
    for s in 0..steps {
        charge_math_work_step()?;
        let cur_a = a_pos - (s as f64);
        let u_prev = (x + 2.0 * cur_a - b) * u_curr - cur_a * (1.0 + cur_a - b) * u_hi;
        if !u_prev.is_finite() {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        u_hi = u_curr;
        u_curr = u_prev;
        rescale_pair(&mut u_hi, &mut u_curr, &mut ln_scale);
    }
    Ok((u_curr, ln_scale))
}

/// Evaluate `ln U(a, b, x)` for `a > 0, x > 0` via the strictly positive Laplace integral
/// `U(a, b, x) = (1 / Gamma(a)) * int_0^inf e^{-x t} t^{a-1} (1 + t)^{b - a - 1} dt` (DLMF §13.4.4)
/// mapped by the double-exponential substitution `u(s) = ln(t) = u0 + s - expm1(-s)` (`s in (-inf, +inf)`),
/// which yields doubly exponential decay on BOTH the left tail (`-a * e^{-s}`, unit peak curvature
/// independent of how small `a > 0` is) and the right tail (`-x * e^{u0 + s}`; Trefethen & Weideman 2014).
fn confluent_u_positive_a_ln(a: f64, b: f64, x: f64) -> Result<f64, MathError> {
    // Check large-x asymptotic series first when parameters are moderate.
    let p_scale = a.abs().max((a - b + 1.0).abs()).max(1.0);
    if x >= 40.0 * p_scale
        && x >= 40.0
        && let Some(ln_val) = confluent_u_asymptotic_ln(a, b, x)?
    {
        return Ok(ln_val);
    }
    let ln_x = x.ln();
    // DLMF §13.2.42: tiny/subnormal a > 0 early-out (avoids s_left_peak = ln(a) < -700 clipping).
    // U(a, b, x) = 1 + O(a * (1 + |ln x| + |b|)) + [b > 1: a * Gamma(b - 1) * x^{1 - b}].
    if a * (1.0 + ln_x.abs() + b.abs()) <= 0.25 * f64::EPSILON {
        if b <= 1.0 {
            return Ok(0.0);
        }
        let ln_comp = a.ln() + ln_gamma(b - 1.0)? + (1.0 - b) * ln_x;
        if ln_comp < -40.0 {
            return Ok(0.0);
        }
        if ln_x < -40.0 && (b + 1.0) * x * (1.0 + ln_x.abs()) <= 0.25 * f64::EPSILON && ln_comp.is_finite() {
            return Ok(if ln_comp > 40.0 {
                ln_comp
            } else if ln_comp > 0.0 {
                ln_comp + (-ln_comp).exp().ln_1p()
            } else {
                ln_comp.exp().ln_1p()
            });
        }
    }
    // DLMF §13.2.16–§13.2.22: analytic small-x early-outs preventing t0 overflow (b > 1) and
    // right-tail scan clipping at s = +700 (b <= 1) for tiny/subnormal x > 0.
    if ln_x < -40.0 && (a + b.abs() + 1.0) * x * (1.0 + ln_x.abs() + a.ln_1p()) <= 0.25 * f64::EPSILON {
        if b < 1.0 {
            // DLMF §13.2.20–§13.2.22: U(a, b, x) -> Gamma(1 - b) / Gamma(a - b + 1) = B(1 - b, a) / Gamma(a).
            let ln_u0 = ln_beta(1.0 - b, a)? - ln_gamma(a)?;
            let branch_ok = if b <= 0.0 {
                true
            } else {
                let ln_ratio = (1.0 - b) * ln_x + ln_gamma(b)? - (1.0 - b).ln() - ln_beta(1.0 - b, a)?;
                ln_ratio < -40.0
            };
            if branch_ok {
                return Ok(ln_u0);
            }
        } else if b == 1.0 {
            // DLMF §13.2.19: U(a, 1, x) = -(ln(x) + psi(a) + 2*gamma) / Gamma(a) + O(a * x * |ln x|).
            let lead = -(ln_x + digamma(a)? + 2.0 * std::f64::consts::EULER_GAMMA);
            if lead.is_finite() && lead > 1.0 && a * x * (1.0 + ln_x.abs() + a.ln_1p()) <= 0.25 * f64::EPSILON * lead {
                return Ok(lead.ln() - ln_gamma(a)?);
            }
        } else {
            // DLMF §13.2.16–§13.2.18 (b > 1): U(a, b, x) = (Gamma(b - 1) / Gamma(a)) * x^{1 - b} * (1 + ...).
            let ln_lead = ln_gamma(b - 1.0)? - ln_gamma(a)? + (1.0 - b) * ln_x;
            let branch_ok = if b < 2.0 {
                if is_nonpos_int(a - b + 1.0) {
                    true
                } else {
                    let (lg_1mb, _) = ln_gamma_sign(1.0 - b)?;
                    let (lg_ab1, _) = ln_gamma_sign(a - b + 1.0)?;
                    (lg_1mb - lg_ab1) - ln_lead < -40.0
                }
            } else {
                a >= 1.0 || ln_lead > 40.0
            };
            if branch_ok {
                return Ok(ln_lead);
            }
        }
    }
    // Center u0 at the unique positive mode of x * t^2 + (x + 1 - b) * t - max(a, 1) = 0 so
    // s = 0 sits at the main peak for a >= 1 and at the right-tail onset for small a < 1.
    let a_ref = a.max(1.0);
    let lin = x + 1.0 - b;
    let disc = lin.hypot(2.0 * (x * a_ref).sqrt());
    let t0 = if lin >= 0.0 { (2.0 * a_ref) / (lin + disc) } else { (-lin + disc) / (2.0 * x) };
    let u0 = t0.ln();
    let c = b - a - 1.0;

    // Log-integrand in s: Phi(s) = -x * e^{u(s)} + a * u(s) + c * ln(1 + e^{u(s)}) + ln(1 + e^{-s}).
    // Cut off only near IEEE-754 exp() overflow (`ln_xt > 709.0`), never at small fixed `ln_xt`,
    // because large `a` or `b` pushes the integrand mode `x * t0` well above `exp(6.7) ~ 812`.
    let phi = |s: f64| -> f64 {
        if s < -700.0 {
            return f64::NEG_INFINITY;
        }
        let u = u0 + s - (-s).exp_m1();
        if !u.is_finite() {
            return f64::NEG_INFINITY;
        }
        let ln_du_ds = if s >= 0.0 { (-s).exp().ln_1p() } else { -s + s.exp().ln_1p() };
        let ln_xt = ln_x + u;
        if ln_xt > 709.0 {
            return f64::NEG_INFINITY;
        }
        let xt = if ln_xt < -745.0 { 0.0 } else { ln_xt.exp() };
        let ln1pt = if u > 35.0 {
            u
        } else if u < -745.0 {
            0.0
        } else {
            u.exp().ln_1p()
        };
        let val = -xt + a * u + c * ln1pt + ln_du_ds;
        if val.is_finite() { val } else { f64::NEG_INFINITY }
    };

    // For a < 1, the left-tail factor exp(a * u(s) + ln(1 + e^{-s})) has a Gumbel peak of unit
    // curvature near s = ln(a); for a >= 1, the single peak sits near s = 0.
    let s_left_peak = if a < 1.0 { a.ln() } else { 0.0 };
    let mut peak_est = phi(0.0).max(phi(s_left_peak));
    for &probe in &[-1.0_f64, 1.0, 0.5 * s_left_peak] {
        let v = phi(probe);
        if v > peak_est {
            peak_est = v;
        }
    }

    let curv_u = (x * t0 + c.abs() * t0 / ((1.0 + t0) * (1.0 + t0))).max(a_ref).max(0.25);
    let curv_s = 4.0 * curv_u;
    let right_scan_step = (0.5 / curv_s.sqrt()).clamp_or_lo(1e-8, 0.5);
    let left_scan_step = if a < 1.0 { 0.5 } else { right_scan_step };

    let s_lo_start = if a < 1.0 { s_left_peak.min(-1.0) } else { -left_scan_step };
    let h0 = (0.4 / curv_s.sqrt()).clamp_or_lo(1e-9, 0.25);
    let lg_a = ln_gamma(a)?;
    let ln_int = integrate_log_sum_exp_trap(
        LogTrapConfig { s_lo_start, s_hi_start: right_scan_step, left_scan_step, right_scan_step, peak_est, h0, algorithm: "confluent_u_quadrature" },
        phi,
    )?;
    Ok(ln_int - lg_a)
}

fn confluent_u_asymptotic_ln(a: f64, b: f64, x: f64) -> Result<Option<f64>, MathError> {
    let inv_x = 1.0 / x;
    // DLMF §13.7.3: 1-term asymptotic early-out when |a * (a - b + 1)| / x <= 0.25 * eps and k=1
    // contracts (factored to prevent > 1e308 intermediate product overflow).
    let c0 = (a.abs() * inv_x) * (a - b + 1.0).abs();
    if c0 == 0.0 || (c0 <= 0.25 * f64::EPSILON && ((a + 1.0).abs() * inv_x) * (a - b + 2.0).abs() <= 0.5) {
        return Ok(Some(-a * x.ln()));
    }
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let mut prev_abs = f64::INFINITY;
    for k in 0..40_u32 {
        charge_math_work_step()?;
        let kf = f64::from(k);
        let next = -term * ((a + kf) * inv_x) * ((a - b + 1.0 + kf) / (kf + 1.0));
        let next_abs = next.abs();
        if !next.is_finite() || (k > 1 && next_abs > prev_abs) {
            return Ok(None);
        }
        term = next;
        prev_abs = next_abs;
        sum += term;
        if next_abs <= 0.25 * f64::EPSILON * sum.abs() && sum > 0.0 {
            return Ok(Some(-a * x.ln() + sum.ln()));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{confluent_u, confluent_u_asymptotic_ln};

    #[test]
    fn confluent_u_asymptotic_ln_matches_exact_identities_for_large_x() {
        // Exact identity U(a, a + 1, x) = x^{-a} => ln U(a, a + 1, x) = -a * ln(x) (DLMF §13.6.4).
        let ln_u = confluent_u_asymptotic_ln(1.5, 2.5, 200.0).unwrap().expect("asymptotic series must converge for x=200");
        let expected = -1.5 * 200.0_f64.ln();
        assert!((ln_u - expected).abs() < 1e-13, "ln_u={ln_u} vs {expected}");

        // Non-trivial U(1, 1, 200) = e^{200} E_1(200) matches direct evaluation and leading asymptotic terms.
        let ln_u_11 = confluent_u_asymptotic_ln(1.0, 1.0, 200.0).unwrap().expect("asymptotic series must converge for U(1,1,200)");
        let direct_ln = confluent_u(1.0, 1.0, 200.0).unwrap().ln();
        assert!((ln_u_11 - direct_ln).abs() < 1e-13);
        let asymp_4 = -200.0_f64.ln() + (1.0 - 1.0 / 200.0 + 2.0 / 200.0_f64.powi(2) - 6.0 / 200.0_f64.powi(3) + 24.0 / 200.0_f64.powi(4)).ln();
        assert!((ln_u_11 - asymp_4).abs() < 1e-9, "ln_u_11={ln_u_11} vs {asymp_4}");

        // Small x where asymptotic series diverges returns Ok(None).
        assert!(confluent_u_asymptotic_ln(5.0, 1.0, 1.0).unwrap().is_none());
    }
}

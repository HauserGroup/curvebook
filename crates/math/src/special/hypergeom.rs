//! Confluent (`hyp1f1`, `confluent_u`) and Gauss (`hyp2f1`) hypergeometric functions in pure
//! IEEE-754 `f64`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 13 (Confluent Hypergeometric
//!   Functions) and Ch. 15 (Hypergeometric Function), `https://dlmf.nist.gov/13`,
//!   `https://dlmf.nist.gov/15`.
//! - Pearson, J. W., Olver, S., & Porter, M. A. (2017). Numerical methods for the computation of
//!   the confluent and Gauss hypergeometric functions. *Numerical Algorithms*, 74(3), 821-866.
//!   `doi:10.1007/s11075-016-0173-0`.
//! - Trefethen, L. N., & Weideman, J. A. C. (2014). The exponentially convergent trapezoidal rule.
//!   *SIAM Review*, 56(3), 385-458. `doi:10.1137/130932132`.

use crate::SafeClamp;
use crate::error::MathError;
use crate::special::gamma::{digamma, ln_beta, ln_gamma};
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, charge_math_work_step};

const MAX_HYPER_ITERS: usize = 16_384;
const MAX_POLY_DEG: usize = 10_000;
const MAX_CONTIGUOUS_STEPS: usize = 10_000;
const MAX_INT_D_DIRECT: i64 = 2_000;

/// Exact power-of-two rescaling factors (`2^512` and `2^-512`) so mantissa bits incur zero rounding.
const SCALE_UP: f64 = f64::from_bits(0x5ff0_0000_0000_0000);
const SCALE_DN: f64 = f64::from_bits(0x1ff0_0000_0000_0000);
const LN_SCALE: f64 = 512.0 * std::f64::consts::LN_2;
const EXP_OVERFLOW_LN: f64 = 709.782_712_893_384;
/// Cancellation threshold in binary64 series before switching to an extended-precision or
/// recurrence/Bessel method (~11+ digits retained below this ratio).
const CANC_F64_SWITCH: f64 = 1e5;
/// Hard cancellation ceiling in binary64 when no fallback succeeds (refuse to return garbage).
const CANC_F64_REJECT: f64 = 1e7;
/// Hard cancellation ceiling in double-double (~31 decimal digits -> >= 13 digits retained).
const CANC_DD_REJECT: f64 = 1e18;

/// Error-free double-double scalar (`hi + lo`, ~106-bit significand / ~31 decimal digits)
/// following Dekker (1971) and Hida, Li & Bailey (2000), used strictly in cancellation
/// fallbacks for `hyp1f1` and `hyp2f1`.
#[derive(Clone, Copy, Debug)]
struct Dd {
    hi: f64,
    lo: f64,
}

impl Dd {
    const ZERO: Self = Self { hi: 0.0, lo: 0.0 };
    const ONE: Self = Self { hi: 1.0, lo: 0.0 };

    #[inline]
    const fn from_f64(x: f64) -> Self {
        Self { hi: x, lo: 0.0 }
    }

    #[inline]
    fn quick_two_sum(a: f64, b: f64) -> Self {
        let s = a + b;
        let e = b - (s - a);
        Self { hi: s, lo: e }
    }

    #[inline]
    fn two_sum(a: f64, b: f64) -> Self {
        let s = a + b;
        let v = s - a;
        let e = (a - (s - v)) + (b - v);
        Self { hi: s, lo: e }
    }

    #[inline]
    fn two_prod(a: f64, b: f64) -> Self {
        let p = a * b;
        let e = a.mul_add(b, -p);
        Self { hi: p, lo: e }
    }

    #[inline]
    fn add(self, rhs: Self) -> Self {
        let s = Self::two_sum(self.hi, rhs.hi);
        let t = Self::two_sum(self.lo, rhs.lo);
        let c = Self::quick_two_sum(s.hi, s.lo + t.hi);
        Self::quick_two_sum(c.hi, c.lo + t.lo)
    }

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        self.add(Self { hi: -rhs.hi, lo: -rhs.lo })
    }

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        let p = Self::two_prod(self.hi, rhs.hi);
        let e = self.hi.mul_add(rhs.lo, self.lo * rhs.hi);
        Self::quick_two_sum(p.hi, p.lo + e)
    }

    #[inline]
    fn mul_f64(self, rhs: f64) -> Self {
        let p = Self::two_prod(self.hi, rhs);
        Self::quick_two_sum(p.hi, self.lo.mul_add(rhs, p.lo))
    }

    #[inline]
    fn div(self, rhs: Self) -> Self {
        let q1 = self.hi / rhs.hi;
        let r = self.sub(rhs.mul_f64(q1));
        let q2 = r.hi / rhs.hi;
        let r2 = r.sub(rhs.mul_f64(q2));
        let q3 = r2.hi / rhs.hi;
        let c = Self::quick_two_sum(q1, q2);
        c.add(Self::from_f64(q3))
    }

    #[inline]
    fn div_f64(self, rhs: f64) -> Self {
        self.div(Self::from_f64(rhs))
    }

    #[inline]
    fn sqrt(self) -> Self {
        if self.hi <= 0.0 {
            return Self::ZERO;
        }
        let x = Self::from_f64(self.hi.sqrt());
        // One Newton-Raphson step doubles precision from 53 bits to ~106 bits.
        x.add(self.div(x)).mul_pow2(0.5)
    }

    /// Exact multiplication by a power of two (no mantissa rounding).
    #[inline]
    fn mul_pow2(self, pow2: f64) -> Self {
        Self { hi: self.hi * pow2, lo: self.lo * pow2 }
    }

    #[inline]
    fn abs_hi(self) -> f64 {
        self.hi.abs()
    }

    #[inline]
    fn is_finite(self) -> bool {
        self.hi.is_finite() && self.lo.is_finite()
    }
}

fn rescale_triple(a: &mut f64, b: &mut f64, c: &mut f64, ln_scale: &mut f64) {
    let peak = a.abs().max(b.abs());
    if peak > 1e150 {
        *a *= SCALE_DN;
        *b *= SCALE_DN;
        *c *= SCALE_DN;
        *ln_scale += LN_SCALE;
    } else if peak > 0.0 && peak < 1e-150 {
        *a *= SCALE_UP;
        *b *= SCALE_UP;
        *c *= SCALE_UP;
        *ln_scale -= LN_SCALE;
    }
}

fn rescale_dd_pair(a: &mut Dd, b: &mut Dd, ln_scale: &mut f64) {
    let peak = a.abs_hi().max(b.abs_hi());
    if peak > 1e150 {
        *a = a.mul_pow2(SCALE_DN);
        *b = b.mul_pow2(SCALE_DN);
        *ln_scale += LN_SCALE;
    } else if peak > 0.0 && peak < 1e-150 {
        *a = a.mul_pow2(SCALE_UP);
        *b = b.mul_pow2(SCALE_UP);
        *ln_scale -= LN_SCALE;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NonPosInt {
    Other,
    Degree(usize),
    TooLarge,
}

fn is_nonpos_int(v: f64) -> bool {
    v.is_finite() && v <= 0.0 && v.fract() == 0.0
}

fn classify_nonpos_int(v: f64) -> NonPosInt {
    if !v.is_finite() || v > 0.0 || v.fract() != 0.0 {
        return NonPosInt::Other;
    }
    let mag = -v;
    if mag > MAX_POLY_DEG as f64 {
        return NonPosInt::TooLarge;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    NonPosInt::Degree(mag as usize)
}

/// Compute `(ln |Gamma(x)|, sign(Gamma(x)))` for any finite `x` that is not a non-positive integer,
/// avoiding intermediate `Gamma(x)` overflow for large positive or negative arguments (DLMF §5.5.3).
fn ln_gamma_sign(x: f64) -> Result<(f64, f64), MathError> {
    if !x.is_finite() || is_nonpos_int(x) {
        return Err(MathError::InvalidParameter { name: "x", value: x });
    }
    if x > 0.0 {
        return Ok((ln_gamma(x)?, 1.0));
    }
    let n = x.floor();
    let f = x - n;
    let sign = if (n * 0.5).fract() == 0.0 { 1.0 } else { -1.0 };
    let sin_abs = (std::f64::consts::PI * f.min(1.0 - f)).sin();
    let lg = std::f64::consts::PI.ln() - sin_abs.ln() - ln_gamma(1.0 - x)?;
    Ok((lg, sign))
}

fn signed_exp(ln_abs: f64, sign: f64) -> f64 {
    if sign == 0.0 || ln_abs == f64::NEG_INFINITY {
        return 0.0;
    }
    if ln_abs > EXP_OVERFLOW_LN {
        return f64::INFINITY.copysign(sign);
    }
    sign * ln_abs.exp()
}

fn rescale_pair(a: &mut f64, b: &mut f64, ln_scale: &mut f64) {
    let peak = a.abs().max(b.abs());
    if peak > 1e150 {
        *a *= SCALE_DN;
        *b *= SCALE_DN;
        *ln_scale += LN_SCALE;
    } else if peak > 0.0 && peak < 1e-150 {
        *a *= SCALE_UP;
        *b *= SCALE_UP;
        *ln_scale -= LN_SCALE;
    }
}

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
    match classify_nonpos_int(a) {
        NonPosInt::Degree(deg) => return hyp1f1_polynomial_scaled(deg, b, x, 0.0),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp1f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
    }
    // For all x < 0 (regardless of the sign of b or whether x <= -700), Kummer's transformation
    // M(a, b, x) = exp(x) * M(b - a, b, -x) (DLMF §13.2.39) maps x < 0 to -x > 0 so the series
    // is eventually constant-sign (free of catastrophic alternating cancellation). Carrying `x`
    // as a log-prefactor avoids premature `exp(x) == 0` underflow when `x <= -700`.
    if x < 0.0 {
        let ba = b - a;
        match classify_nonpos_int(ba) {
            NonPosInt::Degree(deg) => return hyp1f1_polynomial_scaled(deg, b, -x, x),
            NonPosInt::TooLarge => {
                return Err(MathError::NotConverged { algorithm: "hyp1f1_polynomial", iterations: MAX_POLY_DEG });
            }
            NonPosInt::Other => {}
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
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    let a = -(deg as f64);
    for k in 0..deg {
        charge_math_work_step()?;
        let kf = k as f64;
        let denom = (b + kf) * (kf + 1.0);
        if denom == 0.0 {
            return Err(MathError::InvalidParameter { name: "b", value: b });
        }
        term *= ((a + kf) / denom) * x;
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
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    let mut max_term = 1.0_f64;
    let mut ln_scale = 0.0_f64;
    let min_k = (-a).max(-b).max(0.0);
    let ax = x.abs();
    for k in 0..MAX_HYPER_ITERS {
        charge_math_work_step()?;
        let kf = k as f64;
        let b_k = b + kf;
        let denom = b_k * (kf + 1.0);
        if denom == 0.0 {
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
        term *= ((a + kf) / denom) * x;
        if !term.is_finite() {
            return Ok(term);
        }
        if term == 0.0 {
            let exact_zero = (a + kf) == 0.0;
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
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let mut prev_abs = f64::INFINITY;
    for k in 0..64_u32 {
        charge_math_work_step()?;
        let kf = f64::from(k);
        let next = term * (a + kf) * (1.0 + a - b + kf) * inv_z / (kf + 1.0);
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
    match classify_nonpos_int(a) {
        NonPosInt::Degree(deg) => return confluent_u_polynomial(deg, b, x),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "confluent_u_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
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
    match classify_nonpos_int(a_refl) {
        NonPosInt::Degree(deg) => {
            return confluent_u_polynomial_scaled(deg, 2.0 - b, x, (1.0 - b) * ln_x, 1.0);
        }
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "confluent_u_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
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
    // Center u0 at the unique positive mode of x * t^2 + (x + 1 - b) * t - max(a, 1) = 0 so
    // s = 0 sits at the main peak for a >= 1 and at the right-tail onset for small a < 1.
    let a_ref = a.max(1.0);
    let lin = x + 1.0 - b;
    let disc = lin.hypot(2.0 * (x * a_ref).sqrt());
    let t0 = if lin >= 0.0 { (2.0 * a_ref) / (lin + disc) } else { (-lin + disc) / (2.0 * x) };
    let u0 = t0.ln();
    let c = b - a - 1.0;
    let ln_x = x.ln();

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

    let mut s_lo = if a < 1.0 { s_left_peak.min(-1.0) } else { -left_scan_step };
    while s_lo > -700.0 {
        charge_math_work_step()?;
        let v = phi(s_lo);
        if v > peak_est {
            peak_est = v;
        }
        if !v.is_finite() || v < peak_est - 50.0 {
            break;
        }
        s_lo -= left_scan_step;
    }

    let mut s_hi = right_scan_step;
    while s_hi < 700.0 {
        charge_math_work_step()?;
        let v = phi(s_hi);
        if v > peak_est {
            peak_est = v;
        }
        if !v.is_finite() || v < peak_est - 50.0 {
            break;
        }
        s_hi += right_scan_step;
    }

    let span = s_hi - s_lo;
    let h0 = (0.4 / curv_s.sqrt()).clamp_or_lo(1e-9, 0.25);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut n_steps = ((span / h0).ceil() as usize).clamp_or_lo(32, 4_096);

    // Evaluate trapezoidal rule in running log-sum-exp space so large or tiny intermediate
    // integrals never overflow/underflow before dividing by Gamma(a).
    let eval_trap_ln = |steps: usize| -> Result<f64, MathError> {
        let step = span / (steps as f64);
        let mut max_p = f64::NEG_INFINITY;
        let mut total = 0.0_f64;
        for k in 0..=steps {
            charge_math_work_step()?;
            let s = s_lo + (k as f64) * step;
            let p = phi(s);
            if !p.is_finite() {
                continue;
            }
            if p > max_p {
                if max_p.is_finite() {
                    total *= (max_p - p).exp();
                }
                max_p = p;
                total += 1.0;
            } else if p - max_p > -45.0 {
                total += (p - max_p).exp();
            }
        }
        if !max_p.is_finite() || total <= 0.0 {
            return Ok(f64::NEG_INFINITY);
        }
        Ok(max_p + (step * total).ln())
    };

    let lg_a = ln_gamma(a)?;
    let mut prev_ln = eval_trap_ln(n_steps)?;
    for _ in 0..7 {
        n_steps *= 2;
        let curr_ln = eval_trap_ln(n_steps)?;
        if curr_ln.is_finite() && prev_ln.is_finite() && (curr_ln - prev_ln).abs() <= 1e-13 {
            return Ok(curr_ln - lg_a);
        }
        prev_ln = curr_ln;
    }
    if !prev_ln.is_finite() {
        return Err(MathError::NotConverged { algorithm: "confluent_u_quadrature", iterations: n_steps });
    }
    Ok(prev_ln - lg_a)
}

fn confluent_u_asymptotic_ln(a: f64, b: f64, x: f64) -> Result<Option<f64>, MathError> {
    let inv_x = 1.0 / x;
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let mut prev_abs = f64::INFINITY;
    for k in 0..40_u32 {
        charge_math_work_step()?;
        let kf = f64::from(k);
        let next = -term * (a + kf) * (a - b + 1.0 + kf) * inv_x / (kf + 1.0);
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
    match classify_nonpos_int(a) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, b, c, x, 0.0),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
    }
    match classify_nonpos_int(b) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, a, c, x, 0.0),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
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
            match classify_nonpos_int(cb) {
                NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, a, c, w, ln_pre),
                NonPosInt::TooLarge => {
                    return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
                }
                NonPosInt::Other => {}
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
        let denom = (c + kf) * (kf + 1.0);
        if denom == 0.0 {
            return Err(MathError::InvalidParameter { name: "c", value: c });
        }
        term *= ((a + kf) * (other + kf) / denom) * x;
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
        let denom = c_k * kp1;
        if denom == 0.0 {
            return Err(MathError::InvalidParameter { name: "c", value: c });
        }
        // For c + k > 0, every subsequent |factor(j)| (j >= k) is uniformly bounded by:
        // |x| * min(max(|a+k|/(c+k), 1)*max(|b+k|/(k+1), 1), max(|b+k|/(c+k), 1)*max(|a+k|/(k+1), 1)) (DLMF §15.2.1).
        let future_bound = if c_k > 0.0 {
            let a_abs = (a + kf).abs();
            let b_abs = (b + kf).abs();
            let bound1 = (a_abs / c_k).max(1.0) * (b_abs / kp1).max(1.0) * ax;
            let bound2 = (b_abs / c_k).max(1.0) * (a_abs / kp1).max(1.0) * ax;
            bound1.min(bound2)
        } else {
            f64::INFINITY
        };
        term *= ((a + kf) * (b + kf) / denom) * x;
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
    match classify_nonpos_int(a) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, b, c, x, ln_pre),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
    }
    match classify_nonpos_int(b) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, a, c, x, ln_pre),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
    }
    if a == c {
        return Ok(signed_exp(ln_pre - b * one_minus_x.ln(), 1.0));
    }
    if b == c {
        return Ok(signed_exp(ln_pre - a * one_minus_x.ln(), 1.0));
    }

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
            let val = match classify_nonpos_int(c - a) {
                NonPosInt::Degree(deg) => hyp2f1_polynomial_scaled(deg, c - b, 1.0 + d, one_minus_x, ln_pref2)?,
                NonPosInt::TooLarge => {
                    return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
                }
                NonPosInt::Other => match classify_nonpos_int(c - b) {
                    NonPosInt::Degree(deg) => hyp2f1_polynomial_scaled(deg, c - a, 1.0 + d, one_minus_x, ln_pref2)?,
                    NonPosInt::TooLarge => {
                        return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
                    }
                    NonPosInt::Other => hyp2f1_series_scaled(c - a, c - b, 1.0 + d, one_minus_x, ln_pref2)?,
                },
            };
            sg_pref2 * val
        };
        let total = term1 + term2;
        let peak = term1.abs().max(term2.abs());
        if peak > 0.0 && total.abs() < 1e-6 * peak {
            return hyp2f1_near_one_euler_or_shift(a, b, c, x, one_minus_x, ln_pre, 0);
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
    hyp2f1_near_one_euler_or_shift(a, b, c, x, one_minus_x, ln_pre, 0)
}

/// Exact integer `d = c - a - b = m` logarithmic connection formula near `x = 1` (DLMF §15.8.10)
/// for `w = one_minus_x in (0, 0.5]`, returning `exp(ln_pre) * 2F1(a, b; c; 1 - w)`.
fn hyp2f1_near_one_int_d(a: f64, b: f64, c: f64, x: f64, w: f64, m: i64, ln_pre: f64) -> Result<f64, MathError> {
    if m < 0 {
        let (a2, b2) = (c - a, c - b);
        let ln_pre2 = ln_pre + (m as f64) * w.ln();
        match classify_nonpos_int(a2) {
            NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, b2, c, x, ln_pre2),
            NonPosInt::TooLarge => {
                return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
            }
            NonPosInt::Other => {}
        }
        match classify_nonpos_int(b2) {
            NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, a2, c, x, ln_pre2),
            NonPosInt::TooLarge => {
                return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
            }
            NonPosInt::Other => {}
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
            t *= -((a + kf - 1.0) * (b + kf - 1.0) * w) / (kf * (mf - kf));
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
            coeff *= (amj * bmj * w) / (jf * (mf + jf));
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
    match classify_nonpos_int(a) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, b, c, x, ln_pre),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
    }
    match classify_nonpos_int(b) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, a, c, x, ln_pre),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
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
    match classify_nonpos_int(a2) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, b2, c, x, ln_pre2),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
    }
    match classify_nonpos_int(b2) {
        NonPosInt::Degree(deg) => return hyp2f1_polynomial_scaled(deg, a2, c, x, ln_pre2),
        NonPosInt::TooLarge => {
            return Err(MathError::NotConverged { algorithm: "hyp2f1_polynomial", iterations: MAX_POLY_DEG });
        }
        NonPosInt::Other => {}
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
        return Ok(t1 + (a * b / (c * (c + 1.0))) * x * t2);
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

    let mut s_lo = s_min_probe - left_scan_step;
    while s_lo > -700.0 {
        charge_math_work_step()?;
        let v = phi(s_lo);
        if v > peak_est {
            peak_est = v;
        }
        if !v.is_finite() || v < peak_est - 50.0 {
            break;
        }
        s_lo -= left_scan_step;
    }
    let mut s_hi = s_max_probe + right_scan_step;
    while s_hi < 700.0 {
        charge_math_work_step()?;
        let v = phi(s_hi);
        if v > peak_est {
            peak_est = v;
        }
        if !v.is_finite() || v < peak_est - 50.0 {
            break;
        }
        s_hi += right_scan_step;
    }

    let span = s_hi - s_lo;
    let h0 = (0.25 / curv.sqrt()).clamp_or_lo(1e-4, 0.25);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut n_steps = ((span / h0).ceil() as usize).clamp_or_lo(32, 4_096);

    let eval_trap_ln = |steps: usize| -> Result<f64, MathError> {
        let step = span / (steps as f64);
        let mut max_p = f64::NEG_INFINITY;
        let mut total = 0.0_f64;
        for k in 0..=steps {
            charge_math_work_step()?;
            let s = s_lo + (k as f64) * step;
            let p = phi(s);
            if !p.is_finite() {
                continue;
            }
            if p > max_p {
                if max_p.is_finite() {
                    total *= (max_p - p).exp();
                }
                max_p = p;
                total += 1.0;
            } else if p - max_p > -45.0 {
                total += (p - max_p).exp();
            }
        }
        if !max_p.is_finite() || total <= 0.0 {
            return Ok(f64::NEG_INFINITY);
        }
        Ok(max_p + (step * total).ln())
    };

    let mut prev_ln = eval_trap_ln(n_steps)?;
    for _ in 0..7 {
        n_steps *= 2;
        let curr_ln = eval_trap_ln(n_steps)?;
        if curr_ln.is_finite() && prev_ln.is_finite() && (curr_ln - prev_ln).abs() <= 1e-13 {
            return Ok(signed_exp(curr_ln, 1.0));
        }
        prev_ln = curr_ln;
    }
    if !prev_ln.is_finite() {
        return Err(MathError::NotConverged { algorithm: "hyp2f1_euler_integral", iterations: n_steps });
    }
    Ok(signed_exp(prev_ln, 1.0))
}

#[cfg(test)]
mod tests {
    use super::{confluent_u, hyp1f1, hyp2f1};

    #[test]
    fn hyp1f1_matches_exact_analytical_identities() {
        // M(a, a, x) = exp(x)
        for &x in &[-5.0_f64, -0.5, 0.0, 1.5, 4.0] {
            assert!((hyp1f1(2.5, 2.5, x).unwrap() - x.exp()).abs() <= 1e-13 * x.exp());
        }
        // M(1, 2, x) = (exp(x) - 1) / x
        for &x in &[-4.0_f64, -0.25, 0.5, 3.0] {
            let expected = x.exp_m1() / x;
            assert!((hyp1f1(1.0, 2.0, x).unwrap() - expected).abs() <= 1e-13 * expected.abs());
        }
        // Laguerre polynomial L_2^{(0)}(x) = M(-2, 1, x) = 1 - 2x + x^2 / 2
        assert!((hyp1f1(-2.0, 1.0, 3.0).unwrap() - (1.0 - 6.0 + 4.5)).abs() < 1e-14);
        // Regression: x > 0, a < 0, b > 0 must NOT apply Kummer's transform (avoids catastrophic cancellation).
        // Cross-check M(-0.5, 1.5, x) via DLMF §13.2.34 Wronskian with U(a, b, x):
        //   M(a, b, x) * U(a + 1, b + 1, x) + (1 / b) * M(a + 1, b + 1, x) * U(a, b, x)
        //     = Gamma(b) / Gamma(a + 1) * x^{-b} * exp(x)
        // Plus exact contiguous check: M(-0.5, 1.5, x) = 0.5 * (exp(x) + (1 - 2x) * M(0.5, 1.5, x)) ->
        // verified directly against exact Wronskian (free of subtraction cancellation!).
        for &x in &[5.0_f64, 20.0, 30.0, 40.0] {
            let m_val = hyp1f1(-0.5, 1.5, x).unwrap();
            assert!(m_val < 0.0, "M(-0.5, 1.5, {x}) must be negative, got {m_val}");
            let m_next = hyp1f1(0.5, 2.5, x).unwrap();
            let u_val = confluent_u(-0.5, 1.5, x).unwrap();
            let u_next = confluent_u(0.5, 2.5, x).unwrap();
            let lhs = m_val * u_next + (1.0 / 1.5) * m_next * u_val;
            let rhs = 0.5 * x.powf(-1.5) * x.exp();
            assert!((lhs - rhs).abs() <= 1e-12 * rhs.abs(), "Wronskian mismatch at x={x}: lhs={lhs} vs rhs={rhs}");
        }
        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/math_src_mpmath.json",
            include_str!("../../tests/oracles/math_src_mpmath.json"),
        )
        .unwrap();
        for case_id in ["hyp1f1_neg0_5_1_5_x20", "hyp1f1_neg0_5_1_5_x30", "hyp1f1_neg0_5_1_5_x40"] {
            let case = cf.case(case_id).unwrap();
            let a = case.input_f64(&cf.file, "a").unwrap();
            let b = case.input_f64(&cf.file, "b").unwrap();
            let x = case.input_f64(&cf.file, "x").unwrap();
            cf.assert_single(case_id, hyp1f1(a, b, x).unwrap());
        }
        // Negative x with b < a (Kummer avoids alternating cancellation):
        // M(5, 1.5, -20) = exp(-20) * M(-3.5, 1.5, 20)
        let m_neg = hyp1f1(5.0, 1.5, -20.0).unwrap();
        let m_kummer = (-20.0_f64).exp() * hyp1f1(-3.5, 1.5, 20.0).unwrap();
        assert!((m_neg - m_kummer).abs() <= 1e-13 * m_kummer.abs());
        assert!(hyp1f1(1.0, 0.0, 1.0).is_err());
        assert!(hyp1f1(1.0, -2.0, 1.0).is_err());
    }

    #[test]
    fn confluent_u_matches_exact_identities_including_integer_b() {
        // U(a, a + 1, x) = x^{-a} (DLMF §13.6.4), including small positive a (regression for left-tail truncation)
        for &(a, x) in
            &[(1e-6_f64, 2.0_f64), (1e-4, 2.0), (0.01, 2.0), (0.05, 2.0), (0.5, 2.0), (1.5, 0.5), (2.0, 3.0), (3.0, 10.0), (-0.99, 2.0), (-1.5, 2.5)]
        {
            let expected = x.powf(-a);
            let actual = confluent_u(a, a + 1.0, x).unwrap();
            assert!((actual - expected).abs() <= 1e-12 * expected.abs(), "a={a}, x={x}: {actual} vs {expected}");
        }
        // Small a with non-trivial b != a + 1: verify DLMF §13.3.7 recurrence U(a - 1, b, x) = (x + 2a - b) U(a, b, x) - a(1 + a - b) U(a + 1, b, x)
        // via Kummer's U(a, b, x) = x^{1 - b} U(a - b + 1, 2 - b, x) (DLMF §13.2.40):
        for &(a, b, x) in &[(0.01_f64, 0.5_f64, 2.0_f64), (0.05, 3.0, 1.5), (0.01, -2.5, 2.0)] {
            let lhs = confluent_u(a, b, x).unwrap();
            let rhs = x.powf(1.0 - b) * confluent_u(a - b + 1.0, 2.0 - b, x).unwrap();
            assert!((lhs - rhs).abs() <= 1e-11 * lhs.abs(), "Kummer U reflection a={a}, b={b}, x={x}: {lhs} vs {rhs}");
        }
        // U(1, 1, x) = e^x * E_1(x); at x = 1, e * E_1(1) = 0.5963473623231941 (DLMF §6.2 / §13.6.6)
        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/published_tables.json",
            include_str!("../../tests/oracles/published_tables.json"),
        )
        .unwrap();
        let case = cf.case("confluent_u_1_1_1").unwrap();
        let a = case.input_f64(&cf.file, "a").unwrap();
        let b = case.input_f64(&cf.file, "b").unwrap();
        let x = case.input_f64(&cf.file, "x").unwrap();
        cf.assert_single("confluent_u_1_1_1", confluent_u(a, b, x).unwrap());
        // Polynomial U(-2, 1, x) = 2 - 4x + x^2 = 2! L_2(x)
        assert!((confluent_u(-2.0, 1.0, 3.0).unwrap() - (2.0 - 12.0 + 9.0)).abs() < 1e-14);
        // x == 0 with b < 1 and a - b + 1 non-positive integer -> 0
        assert_eq!(confluent_u(-1.5, 0.5, 0.0).unwrap(), 0.0);
        assert!(confluent_u(0.5, 1.0, 0.0).is_err());
        assert!(confluent_u(0.5, 1.0, -1.0).is_err());
    }

    #[test]
    fn hyp2f1_matches_exact_identities_across_full_real_domain() {
        // 2F1(1, 1; 2; x) = -ln(1 - x) / x (integer c - a - b = 0!)
        for &x in &[-5.0_f64, -1.5, -0.75, -0.25, 0.25, 0.75, 0.95] {
            let expected = -((-x).ln_1p()) / x;
            let actual = hyp2f1(1.0, 1.0, 2.0, x).unwrap();
            assert!((actual - expected).abs() <= 1e-12 * expected.abs(), "x={x}: {actual} vs {expected}");
        }
        // 2F1(0.5, 1; 1.5; -x^2) = atan(x) / x
        for &u in &[0.3_f64, 0.8, 1.5, 3.0] {
            let expected = u.atan() / u;
            let actual = hyp2f1(0.5, 1.0, 1.5, -(u * u)).unwrap();
            assert!((actual - expected).abs() <= 1e-12 * expected.abs(), "u={u}: {actual} vs {expected}");
        }
        // Regression: c - a or c - b being a non-positive integer (0, -1, -2, ...) across x == 1, 0.5 < x < 1, and x < -1.
        assert!((hyp2f1(2.0, 0.5, 2.0, 0.75).unwrap() - 2.0).abs() < 1e-14);
        assert!((hyp2f1(0.5, 2.0, 2.0, 0.75).unwrap() - 2.0).abs() < 1e-14);
        assert!((hyp2f1(2.0, 1.5, 2.0, -2.0).unwrap() - 3.0_f64.powf(-1.5)).abs() < 1e-14);
        assert!((hyp2f1(1.5, 2.0, 2.0, -2.0).unwrap() - 3.0_f64.powf(-1.5)).abs() < 1e-14);
        assert_eq!(hyp2f1(1.5, -0.5, 1.5, 1.0).unwrap(), 0.0);
        assert_eq!(hyp2f1(-0.5, 1.5, 1.5, 1.0).unwrap(), 0.0);
        // Non-zero negative integer c - a = -1: 2F1(3, b; 2; x) = (1 - x)^{-b - 1} * (1 + (b/2 - 1) * x)
        for &(b, x) in &[(0.5_f64, 0.75_f64), (1.5, -2.0), (1.0, 0.75), (2.5, 0.8)] {
            let expected = (1.0 - x).powf(-b - 1.0) * (1.0 + (0.5 * b - 1.0) * x);
            let actual_ab = hyp2f1(3.0, b, 2.0, x).unwrap();
            let actual_ba = hyp2f1(b, 3.0, 2.0, x).unwrap();
            assert!((actual_ab - expected).abs() <= 1e-12 * expected.abs(), "2F1(3,{b};2;{x}): {actual_ab} vs {expected}");
            assert!((actual_ba - expected).abs() <= 1e-12 * expected.abs(), "2F1({b},3;2;{x}): {actual_ba} vs {expected}");
        }
        assert_eq!(hyp2f1(3.0, -1.5, 2.0, 1.0).unwrap(), 0.0);
        // Gauss summation at x = 1: 2F1(0.5, 0.5; 2.0; 1) = Gamma(2) * Gamma(1) / Gamma(1.5)^2 = 4 / pi
        assert!((hyp2f1(0.5, 0.5, 2.0, 1.0).unwrap() - 4.0 / std::f64::consts::PI).abs() < 1e-13);
        // Polynomial at x = 5: 2F1(-2, 3; 1; 5) = 1 - 6*5 + 6*25 = 121
        assert!((hyp2f1(-2.0, 3.0, 1.0, 5.0).unwrap() - 121.0).abs() < 1e-12);
        assert!(hyp2f1(1.0, 1.0, 2.0, 1.0).is_err());
        assert!(hyp2f1(0.5, 0.5, 2.0, 1.5).is_err());
        assert!(hyp2f1(1.0, 1.0, 0.0, 0.2).is_err());
    }

    #[test]
    fn hyp1f1_and_hyp2f1_guard_subnormal_underflow_and_exact_polynomial_cancellation() {
        // oracle: analytical (DLMF §13.2.2, §15.2.1, §15.4.6)
        // Subnormal term underflow before the growth peak must return Err rather than silently 1.0.
        assert!(
            matches!(hyp1f1(1e-321, 1000.0, 3000.0), Err(crate::error::MathError::NotConverged { .. })),
            "hyp1f1(1e-321, 1000, 3000) must reject premature subnormal underflow"
        );
        assert!(
            matches!(hyp2f1(1e-170, 1e-170, 1e-300, 0.5), Err(crate::error::MathError::NotConverged { .. })),
            "hyp2f1(1e-170, 1e-170, 1e-300, 0.5) must reject premature subnormal underflow"
        );
        // Subnormal underflow strictly past growth peak (future_bound < 0.9 / 1.0) legitimately converges to 1.0.
        assert_eq!(hyp1f1(1e-322, 10.0, 1.0).unwrap(), 1.0);
        assert_eq!(hyp2f1(1e-322, 1.0, 10.0, 0.5).unwrap(), 1.0);

        // Exact terminating polynomial zeros must return 0.0 rather than failing cancellation checks.
        assert_eq!(hyp1f1(-1.0, 2.0, 2.0).unwrap(), 0.0);
        assert_eq!(hyp2f1(-1.0, 2.0, 1.0, 0.5).unwrap(), 0.0);

        // Exact binomial reduction 2F1(-20, 1; 1; 0.99) = (1 - 0.99)^20 (DLMF §15.4.6).
        let expected_binom = (1.0 - 0.99_f64).powi(20);
        let got_binom = hyp2f1(-20.0, 1.0, 1.0, 0.99).unwrap();
        assert!((got_binom - expected_binom).abs() <= 1e-13 * expected_binom, "hyp2f1(-20, 1, 1, 0.99): got {got_binom:e} vs {expected_binom:e}");

        // Near-root Laguerre polynomial M(-2, 1, x) = 1 - 2x + x^2/2 evaluated at IEEE-754 x = 2 - sqrt(2).
        // Exact rational value at x_f64 = 0.5857864376269049 is 1.3671617315323846e-16.
        let x_root = 2.0 - 2.0_f64.sqrt();
        let expected_lag = 1.367_161_731_532_384_6e-16;
        let got_lag = hyp1f1(-2.0, 1.0, x_root).unwrap();
        assert!((got_lag - expected_lag).abs() <= 1e-13 * expected_lag, "hyp1f1(-2, 1, 2-sqrt(2)): got {got_lag:e} vs {expected_lag:e}");
    }
}

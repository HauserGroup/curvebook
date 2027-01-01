//! Exponential, logarithmic-related, and trigonometric integrals in pure IEEE-754 `f64`:
//! `expint_e1`, `expint_e1_scaled`, `expint_ei`, `expint_en`, `expint_en_scaled`,
//! `sine_integral`, and `cosine_integral`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 6 (Exponential, Logarithmic,
//!   Sine, and Cosine Integrals), `https://dlmf.nist.gov/6` (§6.2 `https://dlmf.nist.gov/6.2`,
//!   §6.6 `https://dlmf.nist.gov/6.6`, §6.9 `https://dlmf.nist.gov/6.9`, §6.12
//!   `https://dlmf.nist.gov/6.12`).
//! - NIST Digital Library of Mathematical Functions (DLMF), §8.19 (Generalized Exponential
//!   Integral), `https://dlmf.nist.gov/8.19` (§8.19.E2, §8.19.E8, §8.19.E12, §8.19.E17).
//! - Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions*.
//!   Cambridge University Press.
//! - Amos, D. E. (1980). Computation of Exponential Integrals. *ACM Transactions on
//!   Mathematical Software*, 6(3), 365-377.
//! - Press, W. H., Teukolsky, S. A., Vetterling, W. T., & Flannery, B. P. (2007).
//!   *Numerical Recipes* (3rd ed.), §5.2 & §6.3. Cambridge University Press.

use std::f64::consts::{EULER_GAMMA, FRAC_PI_2, LN_2, SQRT_2};

use crate::error::MathError;
use crate::special::dd::Dd;
use crate::special::work_budget::charge_math_work_step;

/// Double-double Euler-Mascheroni constant `gamma` (`~106`-bit precision).
const EULER_GAMMA_DD: Dd = Dd { hi: EULER_GAMMA, lo: -4.942_915_152_430_645e-18 };

/// Double-double `ln(2)` (`~106`-bit precision).
const LN_2_DD: Dd = Dd { hi: LN_2, lo: 2.319_046_813_846_299_6e-17 };

/// Exact power of two `2^64` used to normalize positive subnormal `f64` inputs without rounding.
const POW2_64: f64 = f64::from_bits(0x43f0_0000_0000_0000);

/// Upper cutoff beyond which `E_1(x) < 0.5 * 2^-1074` underflows to exact `0.0` in binary64.
const E1_UNDERFLOW_X: f64 = 746.0;

/// Upper cutoff beyond which `Ei(x) ~ exp(x) / x` unconditionally overflows binary64 (`> f64::MAX`).
const EI_OVERFLOW_X: f64 = 717.0;

/// Transition threshold between the DLMF §6.6.E1 power series and §6.12.E2 asymptotic expansion for `Ei(x)`.
const EI_SERIES_MAX_X: f64 = 40.0;

/// Transition threshold between power series (§6.6.E5–E6) and auxiliary functions `f(x), g(x)` for `Si`/`Ci`.
const SICI_SERIES_MAX_X: f64 = 4.0;

/// Transition threshold between the complex Laguerre CF (§6.9.E1) and real asymptotic series (§6.12.E3–E4)
/// for the auxiliary functions `f(x), g(x)`.
const AUX_FG_CF_MAX_X: f64 = 48.0;

/// Asymptotic threshold above which `n / x <= 4.3e-91` for all `n: u32`, making `exp(x) * E_n(x) = 1 / x`
/// exact to full 53-bit precision without overflow in `x + n`.
const LARGE_X_RECIPROCAL: f64 = 1e100;

/// Modified Lentz floor to avoid exact division by zero in continued fractions (Press et al. 2007, §5.2).
const LENTZ_TINY: f64 = 1e-30;

/// Iteration cap for power and asymptotic series loops.
const MAX_SERIES_ITER: usize = 512;

/// Iteration cap for continued fraction loops.
const MAX_CF_ITER: usize = 1024;

/// Compute `ln(x)` in double-double precision (`~105`-bit significand) for any finite `x > 0.0`,
/// including positive subnormals (`5e-324`) up to `f64::MAX`.
fn dd_ln(x: f64) -> Dd {
    let (norm_x, exp_bias) = if x < f64::MIN_POSITIVE { (x * POW2_64, -64_i32) } else { (x, 0_i32) };
    let bits = norm_x.to_bits();
    let mut exp = ((bits >> 52) & 0x7ff) as i32 - 1023 + exp_bias;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    if m > SQRT_2 {
        m *= 0.5;
        exp += 1;
    }
    let m_dd = Dd::from_f64(m);
    let u = m_dd.sub(Dd::ONE).div(m_dd.add(Dd::ONE));
    let u2 = u.mul(u);
    let mut power = u;
    let mut sum = u;
    // |u| <= (sqrt(2) - 1) / (sqrt(2) + 1) ≈ 0.1716, so u^{2k} / (2k + 1) < 1e-33 by k = 22.
    for k in 1_u32..=24 {
        power = power.mul(u2);
        let term = power.div_f64(f64::from(2 * k + 1));
        sum = sum.add(term);
        if term.abs_hi() <= 1e-33 {
            break;
        }
    }
    let ln_m = sum.mul_pow2(2.0);
    if exp == 0 { ln_m } else { ln_m.add(LN_2_DD.mul_f64(f64::from(exp))) }
}

/// Complex double-double value `re + i * im` for cancellation-free evaluation of the
/// Laguerre continued fraction `exp(i * x) * E_1(i * x) = g(x) - i * f(x)` (DLMF §6.9.E1).
#[derive(Clone, Copy)]
struct ComplexDd {
    re: Dd,
    im: Dd,
}

impl ComplexDd {
    const ZERO: Self = Self { re: Dd::ZERO, im: Dd::ZERO };

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self { re: self.re.add(rhs.re), im: self.im.add(rhs.im) }
    }

    #[inline]
    fn mul_f64(self, rhs: f64) -> Self {
        Self { re: self.re.mul_f64(rhs), im: self.im.mul_f64(rhs) }
    }

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self { re: self.re.mul(rhs.re).sub(self.im.mul(rhs.im)), im: self.re.mul(rhs.im).add(self.im.mul(rhs.re)) }
    }

    #[inline]
    fn inv(self) -> Self {
        let denom = self.re.mul(self.re).add(self.im.mul(self.im));
        let neg_im = Dd { hi: -self.im.hi, lo: -self.im.lo };
        Self { re: self.re.div(denom), im: neg_im.div(denom) }
    }

    #[inline]
    fn norm_sq_hi(self) -> f64 {
        self.re.hi.mul_add(self.re.hi, self.im.hi * self.im.hi)
    }
}

/// Multiply `scaled = exp(x) * E_n(x)` by `exp(-x)` without losing subnormal precision when `700 < x <= 746`.
#[inline]
fn unscale_exp_neg(x: f64, scaled: f64) -> f64 {
    if x > 700.0 {
        let half = (-0.5 * x).exp();
        half * (half * scaled)
    } else {
        (-x).exp() * scaled
    }
}

/// Power series for `E_1(x)` on `0 < x <= 1.0` in double-double precision (DLMF §6.6.E2):
/// `E_1(x) = -gamma - ln(x) - sum_{k=1}^\infty (-x)^k / (k * k!)`.
fn expint_e1_series(x: f64) -> Result<f64, MathError> {
    let neg_x = -x;
    let mut fact = Dd::ONE;
    let mut series = Dd::ZERO;
    for k in 1..=MAX_SERIES_ITER {
        charge_math_work_step()?;
        fact = fact.mul_f64(neg_x).div_f64(k as f64);
        let addend = fact.div_f64(k as f64);
        series = series.sub(addend);
        if addend.abs_hi() <= 1e-32 {
            let neg_gamma = Dd { hi: -EULER_GAMMA_DD.hi, lo: -EULER_GAMMA_DD.lo };
            let total = neg_gamma.sub(dd_ln(x)).add(series);
            return Ok(total.hi + total.lo);
        }
    }
    Err(MathError::NotConverged { algorithm: "expint_e1_series", iterations: MAX_SERIES_ITER })
}

/// Contracted Legendre/Laguerre continued fraction for `exp(x) * E_n(x)` with `n >= 1` and `x > 1.0`
/// (DLMF §6.9.E1, §8.19.E17) evaluated via Modified Lentz (Press et al. 2007, §5.2, §6.3):
/// `exp(x) * E_n(x) = 1 / (x + n - (1 * n) / (x + n + 2 - (2 * (n + 1)) / (x + n + 4 - ...)))`.
fn expint_en_cf_scaled(n: u32, x: f64) -> Result<f64, MathError> {
    let nf = f64::from(n);
    let b0 = x + nf;
    let mut f = b0;
    let mut c = f;
    let mut d = 0.0_f64;
    for k in 1..=MAX_CF_ITER {
        charge_math_work_step()?;
        let kf = k as f64;
        let ak = -kf * (nf + (k - 1) as f64);
        let bk = b0 + (2 * k) as f64;
        d = bk + ak * d;
        if d.abs() < LENTZ_TINY {
            d = LENTZ_TINY;
        }
        c = bk + ak / c;
        if c.abs() < LENTZ_TINY {
            c = LENTZ_TINY;
        }
        d = 1.0 / d;
        let delta = c * d;
        f *= delta;
        if (delta - 1.0).abs() <= f64::EPSILON {
            return Ok(1.0 / f);
        }
    }
    Err(MathError::NotConverged { algorithm: "expint_en_cf", iterations: MAX_CF_ITER })
}

/// Power series for `E_n(x)` with `n >= 2` and `0 < x <= 1.0` in double-double precision (DLMF §8.19.E8):
/// `E_n(x) = ((-x)^{n-1} / (n-1)!) * (-ln(x) + psi(n)) - sum_{m=0, m != n-1}^\infty (-x)^m / ((m - n + 1) * m!)`.
///
/// For `n >= 31` and `x <= 1.0`, the singular logarithmic term satisfies `|term| < 1.2e-30 * E_n(x)`,
/// so the alternating prefix converges in `O(1)` (`<= 25`) steps even for arbitrarily large `n`
/// up to `u32::MAX`.
fn expint_en_series(n: u32, x: f64) -> Result<f64, MathError> {
    let nm1 = n - 1;
    let mut sum = Dd::ONE.div_f64(f64::from(nm1));
    let mut fact = Dd::ONE;
    let neg_x = -x;
    for m in 1..=MAX_SERIES_ITER {
        charge_math_work_step()?;
        fact = fact.mul_f64(neg_x).div_f64(m as f64);
        if fact.hi == 0.0 && fact.lo == 0.0 {
            return Ok(sum.hi + sum.lo);
        }
        let m_u32 = m as u32;
        let term = if m_u32 == nm1 {
            let mut psi_n = Dd { hi: -EULER_GAMMA_DD.hi, lo: -EULER_GAMMA_DD.lo };
            for j in 1..=nm1 {
                charge_math_work_step()?;
                psi_n = psi_n.add(Dd::ONE.div_f64(f64::from(j)));
            }
            fact.mul(psi_n.sub(dd_ln(x)))
        } else if m_u32 < nm1 {
            fact.div_f64(f64::from(nm1 - m_u32))
        } else {
            let t = fact.div_f64(f64::from(m_u32 - nm1));
            Dd { hi: -t.hi, lo: -t.lo }
        };
        sum = sum.add(term);
        let past_log_term = m_u32 > nm1 || nm1 >= 30;
        if past_log_term && term.abs_hi() <= sum.abs_hi() * 1e-22 {
            return Ok(sum.hi + sum.lo);
        }
    }
    Err(MathError::NotConverged { algorithm: "expint_en_series", iterations: MAX_SERIES_ITER })
}

/// Evaluate auxiliary functions `(f(x), g(x))` (DLMF §6.2.E17–E18) on `4.0 < x <= 48.0` via the
/// complex contracted Laguerre continued fraction `exp(i * x) * E_1(i * x) = g(x) - i * f(x)`
/// (DLMF §6.9.E1) in complex double-double arithmetic to eliminate real/imaginary mixing error.
fn aux_fg_cf(x: f64) -> Result<(f64, f64), MathError> {
    let x_dd = Dd::from_f64(x);
    let b0 = ComplexDd { re: Dd::ONE, im: x_dd };
    let mut f = b0;
    let mut c = b0;
    let mut d = ComplexDd::ZERO;
    let tiny_sq = LENTZ_TINY * LENTZ_TINY;
    for k in 1..=MAX_CF_ITER {
        charge_math_work_step()?;
        let kf = k as f64;
        let ak = -(kf * kf);
        let bk = ComplexDd { re: Dd::from_f64((2 * k + 1) as f64), im: x_dd };
        d = bk.add(d.mul_f64(ak));
        if d.norm_sq_hi() < tiny_sq {
            d = ComplexDd { re: Dd::from_f64(LENTZ_TINY), im: Dd::ZERO };
        }
        c = bk.add(c.inv().mul_f64(ak));
        if c.norm_sq_hi() < tiny_sq {
            c = ComplexDd { re: Dd::from_f64(LENTZ_TINY), im: Dd::ZERO };
        }
        d = d.inv();
        let delta = c.mul(d);
        f = f.mul(delta);
        if (delta.re.hi - 1.0).abs().max(delta.im.abs_hi()) <= 1e-22 {
            let val = f.inv();
            let f_val = -(val.im.hi + val.im.lo);
            let g_val = val.re.hi + val.re.lo;
            return Ok((f_val, g_val));
        }
    }
    Err(MathError::NotConverged { algorithm: "aux_fg_cf", iterations: MAX_CF_ITER })
}

/// Evaluate auxiliary functions `(f(x), g(x))` on `48.0 < x < 1e154` via the real asymptotic
/// expansions DLMF §6.12.E3–E4:
/// `f(x) ~ (1/x) * sum_{k=0} (-1)^k (2k)! / x^{2k}`,
/// `g(x) ~ (1/x^2) * sum_{k=0} (-1)^k (2k+1)! / x^{2k}`.
fn aux_fg_asymp(x: f64) -> Result<(f64, f64), MathError> {
    let inv_x = 1.0 / x;
    let inv_x2 = inv_x * inv_x;
    let mut sum_f = 1.0_f64;
    let mut term_f = 1.0_f64;
    let mut f_done = false;
    let mut sum_g = 1.0_f64;
    let mut term_g = 1.0_f64;
    let mut g_done = false;
    for k in 1..=MAX_SERIES_ITER {
        charge_math_work_step()?;
        let two_k = (2 * k) as f64;
        if !f_done {
            let next_f = -term_f * (two_k - 1.0) * two_k * inv_x2;
            if next_f.abs() >= term_f.abs() || next_f.abs() <= sum_f.abs() * 1e-17 {
                f_done = true;
            } else {
                term_f = next_f;
                sum_f += term_f;
            }
        }
        if !g_done {
            let next_g = -term_g * two_k * (two_k + 1.0) * inv_x2;
            if next_g.abs() >= term_g.abs() || next_g.abs() <= sum_g.abs() * 1e-17 {
                g_done = true;
            } else {
                term_g = next_g;
                sum_g += term_g;
            }
        }
        if f_done && g_done {
            break;
        }
    }
    Ok((sum_f / x, (sum_g / x) / x))
}

/// Evaluate auxiliary functions `(f(x), g(x))` for `x > 4.0` (DLMF §6.2.E17–E18, §6.9.E1, §6.12.E3–E4).
fn aux_fg(x: f64) -> Result<(f64, f64), MathError> {
    if x <= AUX_FG_CF_MAX_X { aux_fg_cf(x) } else { aux_fg_asymp(x) }
}

/// Exponential integral `E_1(x) = int_x^inf (exp(-t) / t) dt` for `x > 0` (DLMF §6.2.E1).
///
/// Uses the double-double power series (DLMF §6.6.E2) on `0 < x <= 1`, the contracted Laguerre
/// continued fraction (DLMF §6.9.E1) on `x > 1`, `-gamma - ln(x)` for subnormal/tiny `x`, and
/// underflows smoothly to `0.0` for `x > 746.0` or `x == +Inf`.
///
/// # Errors
/// Returns [`MathError::DomainError`] for `x <= 0.0` or `NaN`, or [`MathError::NotConverged`] if
/// an active math work budget is exhausted.
pub fn expint_e1(x: f64) -> Result<f64, MathError> {
    if x.is_nan() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x.is_infinite() || x > E1_UNDERFLOW_X {
        return Ok(0.0);
    }
    if x <= 1e-18 {
        return Ok(-EULER_GAMMA - x.ln());
    }
    if x <= 1.0 {
        return expint_e1_series(x);
    }
    let scaled = expint_en_cf_scaled(1, x)?;
    Ok(unscale_exp_neg(x, scaled))
}

/// Exponentially scaled exponential integral `exp(x) * E_1(x)` for `x > 0` (DLMF §6.2.E1, §13.6.E6).
///
/// Remains finite and accurate for arbitrarily large `x` (including `1e100` and `1e308`, where
/// `exp(x) * E_1(x) ~ 1 / x`), and satisfies `expint_e1_scaled(x) == confluent_u(1.0, 1.0, x)`.
///
/// # Errors
/// Returns [`MathError::DomainError`] for `x <= 0.0` or `NaN`, or [`MathError::NotConverged`] if
/// an active math work budget is exhausted.
pub fn expint_e1_scaled(x: f64) -> Result<f64, MathError> {
    if x.is_nan() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x.is_infinite() {
        return Ok(0.0);
    }
    if x <= 1e-18 {
        return Ok(-EULER_GAMMA - x.ln());
    }
    if x >= LARGE_X_RECIPROCAL {
        return Ok(1.0 / x);
    }
    if x <= 1.0 {
        return Ok(x.exp() * expint_e1_series(x)?);
    }
    expint_en_cf_scaled(1, x)
}

/// Cauchy principal-value exponential integral `Ei(x) = -pv int_{-x}^inf (exp(-t) / t) dt`
/// for finite non-zero `x` (DLMF §6.2.E5–E7).
///
/// Uses `Ei(x) = -E_1(-x)` for `x < 0`, the double-double power series (DLMF §6.6.E1) on
/// `0 < x <= 40` (preserving full 53-bit precision across the unique positive zero
/// `x_0 ≈ 0.3725074107813666` and medium `x`), the asymptotic expansion (DLMF §6.12.E2) for
/// `x > 40`, and overflows cleanly to `+Inf` past the binary64 overflow threshold (`x > 716.356`).
///
/// # Errors
/// Returns [`MathError::DomainError`] for `x == 0.0`, `NaN`, or `±Inf`, or
/// [`MathError::NotConverged`] if an active math work budget is exhausted.
pub fn expint_ei(x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x < 0.0 {
        return Ok(-expint_e1(-x)?);
    }
    if x > EI_OVERFLOW_X {
        return Ok(f64::INFINITY);
    }
    if x <= 1e-18 {
        return Ok(EULER_GAMMA + x.ln());
    }
    if x <= EI_SERIES_MAX_X {
        let mut fact = Dd::ONE;
        let mut series = Dd::ZERO;
        for k in 1..=MAX_SERIES_ITER {
            charge_math_work_step()?;
            fact = fact.mul_f64(x).div_f64(k as f64);
            let addend = fact.div_f64(k as f64);
            series = series.add(addend);
            if addend.abs_hi() <= series.abs_hi() * 1e-28 {
                let total = EULER_GAMMA_DD.add(dd_ln(x)).add(series);
                return Ok(total.hi + total.lo);
            }
        }
        return Err(MathError::NotConverged { algorithm: "expint_ei_series", iterations: MAX_SERIES_ITER });
    }
    // Asymptotic expansion DLMF §6.12.E2: Ei(x) ~ (exp(x) / x) * sum_{k=0} k! / x^k.
    let mut sum = Dd::ONE;
    let mut term = Dd::ONE;
    for k in 1..=MAX_SERIES_ITER {
        charge_math_work_step()?;
        let next = term.mul_f64(k as f64).div_f64(x);
        if next.abs_hi() >= term.abs_hi() {
            break;
        }
        term = next;
        sum = sum.add(term);
        if term.abs_hi() <= sum.abs_hi() * 1e-18 {
            break;
        }
    }
    let s = sum.hi + sum.lo;
    if x > 700.0 {
        let half = (0.5 * x).exp();
        Ok((half * (s / x)) * half)
    } else {
        Ok(x.exp() * (s / x))
    }
}

/// Generalized exponential integral `E_n(x) = int_1^inf (exp(-x * t) / t^n) dt` for `n >= 0`,
/// `x >= 0` (DLMF §8.19.E2).
///
/// Handles `n == 0` (`exp(-x) / x` for `x > 0`), `n == 1` (delegating to [`expint_e1`]),
/// `n >= 2` at `x == 0` (`1 / (n - 1)`), `0 < x <= 1` via the double-double power series
/// (DLMF §8.19.E8), and `x > 1` via the contracted Legendre/Laguerre continued fraction
/// (DLMF §8.19.E17) to avoid upward recurrence instability.
///
/// # Errors
/// Returns [`MathError::DomainError`] for `x < 0.0`, `NaN`, or `(n <= 1, x == 0.0)`, or
/// [`MathError::NotConverged`] if an active math work budget is exhausted.
pub fn expint_en(n: u32, x: f64) -> Result<f64, MathError> {
    if x.is_nan() || x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        if x == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        if x.is_infinite() || x > E1_UNDERFLOW_X {
            return Ok(0.0);
        }
        return if x > 700.0 {
            let half = (-0.5 * x).exp();
            Ok(half * (half / x))
        } else {
            Ok((-x).exp() / x)
        };
    }
    if n == 1 {
        return expint_e1(x);
    }
    if x == 0.0 {
        return Ok(1.0 / f64::from(n - 1));
    }
    if x.is_infinite() || x > E1_UNDERFLOW_X {
        return Ok(0.0);
    }
    if x <= 1.0 {
        return expint_en_series(n, x);
    }
    let scaled = expint_en_cf_scaled(n, x)?;
    Ok(unscale_exp_neg(x, scaled))
}

/// Exponentially scaled generalized exponential integral `exp(x) * E_n(x)` for `n >= 0`, `x >= 0`
/// (DLMF §8.19.E2, §8.19.E12, §8.19.E17).
///
/// Remains finite for arbitrarily large `x` (including `1e100` and `1e308`, where
/// `exp(x) * E_n(x) ~ 1 / x`) and large integer orders `n` up to `u32::MAX`.
///
/// # Errors
/// Returns [`MathError::DomainError`] for `x < 0.0`, `NaN`, or `(n <= 1, x == 0.0)`, or
/// [`MathError::NotConverged`] if an active math work budget is exhausted.
pub fn expint_en_scaled(n: u32, x: f64) -> Result<f64, MathError> {
    if x.is_nan() || x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if n == 0 {
        if x == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        if x.is_infinite() {
            return Ok(0.0);
        }
        return Ok(1.0 / x);
    }
    if n == 1 {
        return expint_e1_scaled(x);
    }
    if x == 0.0 {
        return Ok(1.0 / f64::from(n - 1));
    }
    if x.is_infinite() {
        return Ok(0.0);
    }
    if x >= LARGE_X_RECIPROCAL {
        return Ok(1.0 / x);
    }
    if x <= 1.0 {
        return Ok(x.exp() * expint_en_series(n, x)?);
    }
    expint_en_cf_scaled(n, x)
}

/// Sine integral `Si(x) = int_0^x (sin(t) / t) dt` for all real `x` (DLMF §6.2.E9).
///
/// Odd function with `Si(±0.0) = 0.0` and `Si(±Inf) = ±pi / 2`. Uses the double-double power
/// series (DLMF §6.6.E5) for `|x| <= 4` and auxiliary functions `f(x), g(x)` (DLMF §6.2.E17,
/// §6.9.E1, §6.12.E3–E4) for `|x| > 4`.
///
/// # Errors
/// Returns [`MathError::DomainError`] for `NaN`, or [`MathError::NotConverged`] if an active
/// math work budget is exhausted.
pub fn sine_integral(x: f64) -> Result<f64, MathError> {
    if x.is_nan() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return Ok(0.0);
    }
    let sign = if x.is_sign_negative() { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax.is_infinite() || ax >= 1e17 {
        return Ok(sign * FRAC_PI_2);
    }
    if ax <= 1e-8 {
        return Ok(sign * ax);
    }
    if ax <= SICI_SERIES_MAX_X {
        let x_dd = Dd::from_f64(ax);
        let x2 = x_dd.mul(x_dd);
        let neg_x2 = Dd { hi: -x2.hi, lo: -x2.lo };
        let mut term = x_dd;
        let mut sum = x_dd;
        for k in 1..=MAX_SERIES_ITER {
            charge_math_work_step()?;
            let two_k = (2 * k) as f64;
            let denom = two_k * (two_k + 1.0);
            term = term.mul(neg_x2).div_f64(denom);
            let addend = term.div_f64(two_k + 1.0);
            sum = sum.add(addend);
            if addend.abs_hi() <= sum.abs_hi() * 1e-24 {
                return Ok(sign * (sum.hi + sum.lo));
            }
        }
        return Err(MathError::NotConverged { algorithm: "sine_integral_series", iterations: MAX_SERIES_ITER });
    }
    let (f, g) = aux_fg(ax)?;
    let (s, c) = ax.sin_cos();
    let val = FRAC_PI_2 - f.mul_add(c, g * s);
    Ok(sign * val)
}

/// Cosine integral `Ci(x) = gamma + ln(x) + int_0^x ((cos(t) - 1) / t) dt` for `x > 0`
/// (DLMF §6.2.E11, §6.2.E13).
///
/// Returns `0.0` at `+Inf`, `gamma + ln(x)` for subnormal/tiny `x <= 1e-8`, the double-double
/// power series (DLMF §6.6.E6) on `0 < x <= 4` (preserving full precision near its first two
/// zeros `x ≈ 0.6165` and `x ≈ 3.3842`), and auxiliary functions `f(x), g(x)` (DLMF §6.2.E18,
/// §6.9.E1, §6.12.E3–E4) for `x > 4`.
///
/// # Errors
/// Returns [`MathError::DomainError`] for `x <= 0.0` or `NaN`, or [`MathError::NotConverged`] if
/// an active math work budget is exhausted.
pub fn cosine_integral(x: f64) -> Result<f64, MathError> {
    if x.is_nan() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x.is_infinite() {
        return Ok(0.0);
    }
    if x <= 1e-8 {
        return Ok(EULER_GAMMA + x.ln());
    }
    if x >= 1e154 {
        return Ok(x.sin() / x);
    }
    if x <= SICI_SERIES_MAX_X {
        let x_dd = Dd::from_f64(x);
        let x2 = x_dd.mul(x_dd);
        let neg_x2 = Dd { hi: -x2.hi, lo: -x2.lo };
        let mut term = Dd::ONE;
        let mut series = Dd::ZERO;
        for k in 1..=MAX_SERIES_ITER {
            charge_math_work_step()?;
            let two_k = (2 * k) as f64;
            let denom = (two_k - 1.0) * two_k;
            term = term.mul(neg_x2).div_f64(denom);
            let addend = term.div_f64(two_k);
            series = series.add(addend);
            if addend.abs_hi() <= 1e-32 {
                let total = EULER_GAMMA_DD.add(dd_ln(x)).add(series);
                return Ok(total.hi + total.lo);
            }
        }
        return Err(MathError::NotConverged { algorithm: "cosine_integral_series", iterations: MAX_SERIES_ITER });
    }
    let (f, g) = aux_fg(x)?;
    let (s, c) = x.sin_cos();
    Ok(f.mul_add(s, -(g * c)))
}

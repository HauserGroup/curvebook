//! Real branches of the Lambert *W* function (`W_0` and `W_{-1}`) and precision-preserving
//! branch-point offset variants `W_k(-1/e + delta)` (DLMF §4.13).
//!
//! The Lambert *W* function is the multivalued inverse of `w * exp(w) = x` (DLMF §4.13.E1):
//! - Principal real branch [`lambert_w0`]: `W_0(x) >= -1` for `x >= -1/e`, with `W_0(0) = 0`,
//!   `W_0(e) = 1`, and `W_0(+Inf) = +Inf`.
//! - Lower real branch [`lambert_wm1`]: `W_{-1}(x) <= -1` for `-1/e <= x < 0`, with
//!   `W_{-1}(x) -> -Inf` as `x -> 0^-`.
//! - Branch-point offset variants [`lambert_w0_branch_offset`] and [`lambert_wm1_branch_offset`]:
//!   evaluate `W_k(-1/e + delta)` directly from `delta >= 0`, avoiding catastrophic cancellation
//!   when `x` is within `1e-12` of `-1/e` (or when `delta` is near `1/e`).
//!
//! # Algorithm
//! - Tiny arguments `|x| < 1e-8` on `W_0`: 4-term Maclaurin series (DLMF §4.13.E5) factored in
//!   Horner form so subnormals down to `±5e-324` evaluate without underflow.
//! - Branch-point neighborhood `x ~ -1/e`: evaluates `1 + e * x` (or `2 * e * delta`) in 106-bit
//!   double-double arithmetic (`crate::special::dd::Dd`) and expands the 20th-degree Puiseux
//!   series in `p = ±sqrt(2 * (1 + e * x))` (DLMF §4.13.E9_1) directly for `|p| <= 0.2`, avoiding
//!   `f64` Halley cancellation near the square-root singularity `w = -1`.
//! - Moderate arguments: Puiseux / rational / log seeds refined by `exp`-space Halley iteration
//!   (Corless et al. 1996 §5; Fukushima 2013).
//! - Large positive `x` (`W_0`, `x > 3`, including `1e100..=f64::MAX`) and tiny negative `x`
//!   (`W_{-1}`, `-0.25 <= x < 0`, including `-5e-324`): asymptotic seed (DLMF §4.13.E10–E11)
//!   refined by log-space Halley iteration on `w + ln|w| - ln|x| = 0`, completely eliminating
//!   `exp(w)` overflow and underflow.
//! - Every Halley iteration is metered via [`charge_math_work_step`].
//!
//! # References
//! - NIST Digital Library of Mathematical Functions (DLMF), <https://dlmf.nist.gov/4.13>
//!   (§4.13.E1, §4.13.E4, §4.13.E5, §4.13.E9_1, §4.13.E10, §4.13.E11).
//! - Corless, R. M., Gonnet, G. H., Hare, D. E. G., Jeffrey, D. J., & Knuth, D. E. (1996).
//!   On the Lambert *W* function. *Advances in Computational Mathematics*, 5, 329–359.
//! - Fukushima, T. (2013). Precise and fast computation of Lambert *W*-functions without
//!   transcendental function evaluations. *Journal of Computational and Applied Mathematics*,
//!   244, 77–89.
//! - Dekker, T. J. (1971). A floating-point technique for extending the available precision.
//!   *Numerische Mathematik*, 18(3), 224–242.
//! - Hida, Y., Li, X. S., & Bailey, D. H. (2000). Quad-double arithmetic: Algorithms,
//!   implementation, and application. LBNL-46996.

use crate::error::MathError;
use crate::special::dd::Dd;
use crate::special::work_budget::charge_math_work_step;

/// 106-bit double-double representation of Euler's number `e`.
const E_DD: Dd = Dd { hi: std::f64::consts::E, lo: 1.445_646_891_729_250_2e-16 };

/// 106-bit double-double representation of `1/e`.
const INV_E_DD: Dd = Dd { hi: 0.367_879_441_171_442_33, lo: -1.242_875_367_278_836_3e-17 };

/// 106-bit double-double representation of `-1/3` (quadratic Puiseux coefficient `mu_2`).
const NEG_ONE_THIRD_DD: Dd = Dd { hi: -0.333_333_333_333_333_3, lo: -1.850_371_707_708_594e-17 };

/// Direct Puiseux evaluation radius `|p| <= 0.2`, where degree-20 truncation error is `< 1e-19`.
const PUISEUX_P_CUTOFF: f64 = 0.2;

/// Corresponding branch-offset cutoff `delta = p^2 / (2 * e)` for `p = 0.2`.
const PUISEUX_DELTA_CUTOFF: f64 = 7.357_588_823_428_847e-3;

/// Maximum Halley iterations before returning [`MathError::NotConverged`].
const MAX_HALLEY_ITERS: usize = 32;

/// Puiseux series coefficients `mu_3 ..= mu_20` around `x = -1/e` in powers of
/// `p = ±sqrt(2 * (1 + e * x))` (DLMF §4.13.E9_1; Corless et al. 1996, Eq. 4.22–4.23):
/// `W_k(x) = -1 + p - (1/3) p^2 + sum_{n=3}^{20} mu_n p^n`.
const PUISEUX_TAIL_COEFFS: [f64; 18] = [
    1.527_777_777_777_778e-1,    // mu_3  =  11 / 72
    -7.962_962_962_962_963e-2,   // mu_4  = -43 / 540
    4.450_231_481_481_481_4e-2,  // mu_5  =  769 / 17280
    -2.598_471_487_360_376e-2,   // mu_6  = -221 / 8505
    1.563_563_253_233_392e-2,    // mu_7  =  680863 / 43545600
    -9.616_892_024_299_432e-3,   // mu_8  = -1963 / 204120
    6.014_543_252_956_118e-3,    // mu_9  =  226287557 / 37623398400
    -3.811_298_034_891_999_3e-3, // mu_10
    2.440_877_991_143_982_6e-3,  // mu_11
    -1.576_930_344_686_784_2e-3, // mu_12
    1.026_263_320_507_607_1e-3,  // mu_13
    -6.720_616_311_561_362e-4,   // mu_14
    4.424_730_618_146_209e-4,    // mu_15
    -2.926_772_247_296_274_6e-4, // mu_16
    1.943_872_760_545_393_3e-4,  // mu_17
    -1.295_742_668_527_488_3e-4, // mu_18
    8.665_035_805_208_128e-5,    // mu_19
    -5.811_360_750_441_382e-5,   // mu_20
];

/// Evaluate the degree-20 Puiseux series `W_k(-1/e + delta)` from a 106-bit `p_dd`
/// (`p_dd > 0` for `W_0`, `p_dd < 0` for `W_{-1}`, `|p_dd| <= 0.2`) using `Dd` for the leading
/// `-1 + p - (1/3) p^2` terms so zero bits are lost near `-1/e` (DLMF §4.13.E9_1).
#[inline]
fn eval_puiseux_dd(p_dd: Dd) -> f64 {
    let p = p_dd.hi;
    let mut tail = 0.0_f64;
    for &c in PUISEUX_TAIL_COEFFS.iter().rev() {
        tail = tail.mul_add(p, c);
    }
    let p2 = p_dd.mul(p_dd);
    let quad = p2.mul(NEG_ONE_THIRD_DD);
    let high = Dd::from_f64(-1.0).add(p_dd).add(quad);
    let p3_tail = (p * p * p) * tail;
    high.add(Dd::from_f64(p3_tail)).hi
}

/// Evaluate the degree-20 Puiseux series in `f64` as a high-accuracy initial seed for
/// `0.2 < |p| <= 0.85`.
#[inline]
fn eval_puiseux_seed(p: f64) -> f64 {
    let mut tail = 0.0_f64;
    for &c in PUISEUX_TAIL_COEFFS.iter().rev() {
        tail = tail.mul_add(p, c);
    }
    let p2 = p * p;
    (-1.0 + p) + p2 * (-1.0 / 3.0 + p * tail)
}

/// Asymptotic initial seed for large positive `x` (`W_0`, DLMF §4.13.E10) and tiny negative `x`
/// (`W_{-1}`, DLMF §4.13.E11), where `l1 = ln|x|` and `l2 = ln|l1|`.
#[inline]
fn asymptotic_seed(l1: f64, l2: f64) -> f64 {
    let inv_l1 = 1.0 / l1;
    let inv_l1_2 = inv_l1 * inv_l1;
    let inv_l1_3 = inv_l1_2 * inv_l1;
    let t1 = l1 - l2;
    let t2 = l2 * inv_l1;
    let t3 = 0.5 * l2 * (l2 - 2.0) * inv_l1_2;
    let t4 = (l2 * (2.0 * l2 * l2 - 9.0 * l2 + 6.0) / 6.0) * inv_l1_3;
    t1 + t2 + t3 + t4
}

/// Refine a root of `w * exp(w) - x = 0` via Halley's method (Corless et al. 1996, §5),
/// maintaining the branch invariant (`w > -1` when `is_principal`, `w < -1` otherwise) and
/// metering every iteration against the active math work budget.
fn halley_exp(mut w: f64, x: f64, is_principal: bool) -> Result<f64, MathError> {
    let mut prev_dw = f64::INFINITY;
    for iter in 1..=MAX_HALLEY_ITERS {
        charge_math_work_step()?;
        let ew = w.exp();
        let f = w.mul_add(ew, -x);
        let wp1 = w + 1.0;
        let denom = ew * wp1 - (w + 2.0) * f / (2.0 * wp1);
        if denom == 0.0 || !denom.is_finite() {
            return Err(MathError::NotConverged { algorithm: "lambert_w_halley_exp", iterations: iter });
        }
        let dw = f / denom;
        if !dw.is_finite() {
            return Err(MathError::NotConverged { algorithm: "lambert_w_halley_exp", iterations: iter });
        }
        let mut w_next = w - dw;
        if (is_principal && w_next <= -1.0) || (!is_principal && w_next >= -1.0) {
            w_next = 0.5 * (w - 1.0);
        }
        if dw == 0.0 || w_next == w {
            return Ok(w_next);
        }
        let adw = dw.abs();
        let scale = w_next.abs().max(f64::MIN_POSITIVE);
        if adw <= 4.0 * f64::EPSILON * scale {
            return Ok(w_next);
        }
        if prev_dw <= 64.0 * f64::EPSILON * w.abs().max(f64::MIN_POSITIVE) && adw >= prev_dw {
            return Ok(w_next);
        }
        prev_dw = adw;
        w = w_next;
    }
    Err(MathError::NotConverged { algorithm: "lambert_w_halley_exp", iterations: MAX_HALLEY_ITERS })
}

/// Refine a root of `w + ln|w| - ln|x| = 0` via log-space Halley's method (valid for `W_0` on
/// `x > 1` with `w > 0` and for `W_{-1}` on `-1/e < x < 0` with `w < -1`), eliminating `exp(w)`
/// overflow on `W_0(1e308)` and `exp(w)` underflow on `W_{-1}(-5e-324)`.
fn halley_log(mut w: f64, ln_abs_x: f64, is_principal: bool) -> Result<f64, MathError> {
    let mut prev_dw = f64::INFINITY;
    for iter in 1..=MAX_HALLEY_ITERS {
        charge_math_work_step()?;
        let g = (w - ln_abs_x) + w.abs().ln();
        let wp1 = w + 1.0;
        let gp = wp1 / w;
        let denom = gp + g / (2.0 * w * wp1);
        if denom == 0.0 || !denom.is_finite() {
            return Err(MathError::NotConverged { algorithm: "lambert_w_halley_log", iterations: iter });
        }
        let dw = g / denom;
        if !dw.is_finite() {
            return Err(MathError::NotConverged { algorithm: "lambert_w_halley_log", iterations: iter });
        }
        let mut w_next = w - dw;
        if is_principal && w_next <= 0.0 {
            w_next = 0.5 * w;
        } else if !is_principal && w_next >= -1.0 {
            w_next = 0.5 * (w - 1.0);
        }
        if dw == 0.0 || w_next == w {
            return Ok(w_next);
        }
        let adw = dw.abs();
        let scale = w_next.abs().max(f64::MIN_POSITIVE);
        if adw <= 4.0 * f64::EPSILON * scale {
            return Ok(w_next);
        }
        if prev_dw <= 64.0 * f64::EPSILON * w.abs().max(f64::MIN_POSITIVE) && adw >= prev_dw {
            return Ok(w_next);
        }
        prev_dw = adw;
        w = w_next;
    }
    Err(MathError::NotConverged { algorithm: "lambert_w_halley_log", iterations: MAX_HALLEY_ITERS })
}

/// Principal real branch of the Lambert *W* function, `W_0(x) >= -1`, solving `w * exp(w) = x`
/// for real `x >= -1/e` (DLMF §4.13.E1; Corless et al. 1996; Fukushima 2013).
///
/// # Domain and special values
/// - `x == +Inf` returns `Ok(f64::INFINITY)`.
/// - `x == ±0.0` returns `Ok(0.0)` (canonical positive zero).
/// - `x < -1/e`, `x == -Inf`, or `x.is_nan()` returns `Err(MathError::DomainError)`.
///   Note that the IEEE-754 `f64` value `-1.0 / std::f64::consts::E` (`-0.36787944117144233`)
///   rounds strictly below exact `-1/e` (`1 + e * x ≈ -3.38e-17 < 0`) and therefore returns
///   `Err(MathError::DomainError)`. The smallest finite `f64` inside the real domain is
///   `(-1.0 / std::f64::consts::E).next_up()` (`-0.3678794411714423`); use
///   [`lambert_w0_branch_offset`] with `delta = 0.0` to evaluate at the exact branch point `-1/e`.
pub fn lambert_w0(x: f64) -> Result<f64, MathError> {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == f64::INFINITY {
        return Ok(f64::INFINITY);
    }
    if x == 0.0 {
        return Ok(0.0);
    }
    if x.abs() < 1e-8 {
        // Exact 4-term Maclaurin series (DLMF §4.13.E5): handles subnormals down to ±5e-324.
        return Ok(x * x.mul_add(x.mul_add(x.mul_add(-8.0 / 3.0, 1.5), -1.0), 1.0));
    }
    if x < -0.27 {
        // Evaluate 1 + e * x in 106-bit double-double so zero bits are lost near -1/e.
        let t = Dd::ONE.add(E_DD.mul_f64(x));
        if t.hi < 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        let p_dd = t.mul_pow2(2.0).sqrt();
        if p_dd.hi <= PUISEUX_P_CUTOFF {
            return Ok(eval_puiseux_dd(p_dd));
        }
        let w0 = eval_puiseux_seed(p_dd.hi);
        return halley_exp(w0, x, true);
    }
    if x < 0.0 {
        let w0 = x * (1.0 + 1.5 * x) / (1.0 + x * (2.5 + x));
        return halley_exp(w0, x, true);
    }
    if x <= 3.0 {
        let t = x.ln_1p();
        let w0 = t * (1.0 - t.ln_1p() / (2.0 + t));
        return halley_exp(w0, x, true);
    }
    let l1 = x.ln();
    let l2 = l1.ln();
    let w0 = asymptotic_seed(l1, l2);
    halley_log(w0, l1, true)
}

/// Lower real branch of the Lambert *W* function, `W_{-1}(x) <= -1`, solving `w * exp(w) = x`
/// for real `-1/e <= x < 0` (DLMF §4.13.E1; Corless et al. 1996; Fukushima 2013).
///
/// # Domain and special values
/// - `x >= 0.0` (including `±0.0`), `x < -1/e`, `x.is_nan()`, or `!x.is_finite()` returns
///   `Err(MathError::DomainError)`.
/// - Handles tiny negative arguments all the way to negative subnormals (`-5e-324`) via
///   asymptotic seeding (DLMF §4.13.E11) and log-space Halley refinement without `exp(w)`
///   underflow.
/// - As with [`lambert_w0`], the IEEE-754 `f64` `-1.0 / std::f64::consts::E` lies strictly below
///   exact `-1/e` and returns `Err(MathError::DomainError)`; use [`lambert_wm1_branch_offset`]
///   with `delta = 0.0` for the exact branch point.
pub fn lambert_wm1(x: f64) -> Result<f64, MathError> {
    if !x.is_finite() || x >= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x < -0.25 {
        let t = Dd::ONE.add(E_DD.mul_f64(x));
        if t.hi < 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        let p_pos = t.mul_pow2(2.0).sqrt();
        let p_neg = Dd { hi: -p_pos.hi, lo: -p_pos.lo };
        if p_pos.hi <= PUISEUX_P_CUTOFF {
            return Ok(eval_puiseux_dd(p_neg));
        }
        let w0 = eval_puiseux_seed(p_neg.hi);
        return halley_exp(w0, x, false);
    }
    let l1 = (-x).ln();
    let l2 = (-l1).ln();
    let w0 = asymptotic_seed(l1, l2);
    halley_log(w0, l1, false)
}

/// Precision-preserving evaluation of `W_0(-1/e + delta)` for `delta >= 0` (DLMF §4.13.E9_1).
///
/// Avoids catastrophic cancellation in `-1/e + delta` when `delta` is small (e.g. `1e-16` or
/// `1e-30`) by expanding directly in `p = +sqrt(2 * e * delta)` using 106-bit `e`, and avoids
/// cancellation near `delta = 1/e` by computing `x = delta - 1/e` in 106-bit double-double.
///
/// # Domain and special values
/// - `delta == ±0.0` returns `Ok(-1.0)`.
/// - `delta == +Inf` returns `Ok(f64::INFINITY)`.
/// - `delta < 0.0`, `delta == -Inf`, or `delta.is_nan()` returns `Err(MathError::DomainError)`.
pub fn lambert_w0_branch_offset(delta: f64) -> Result<f64, MathError> {
    if delta.is_nan() || delta < 0.0 {
        return Err(MathError::DomainError { name: "delta", value: delta });
    }
    if delta == 0.0 {
        return Ok(-1.0);
    }
    if delta == f64::INFINITY {
        return Ok(f64::INFINITY);
    }
    // For delta < 1e-40, p = sqrt(2 * e * delta) < 2.4e-20 << 2^-54 so -1 + p == -1.0 in f64.
    if delta < 1e-40 {
        return Ok(-1.0);
    }
    if delta <= PUISEUX_DELTA_CUTOFF {
        let p_dd = E_DD.mul_f64(delta).mul_pow2(2.0).sqrt();
        return Ok(eval_puiseux_dd(p_dd));
    }
    if delta > 1e100 {
        return lambert_w0(delta);
    }
    let x_dd = Dd::from_f64(delta).sub(INV_E_DD);
    lambert_w0(x_dd.hi)
}

/// Precision-preserving evaluation of `W_{-1}(-1/e + delta)` for `0 <= delta < 1/e`
/// (DLMF §4.13.E9_1).
///
/// Avoids catastrophic cancellation in `-1/e + delta` near `delta = 0` via the Puiseux expansion in
/// `p = -sqrt(2 * e * delta)`, and avoids cancellation near the upper boundary `delta -> (1/e)^-`
/// by computing `x = delta - 1/e` in 106-bit double-double.
///
/// # Domain and special values
/// - `delta == ±0.0` returns `Ok(-1.0)`.
/// - `delta < 0.0`, `delta >= 1/e`, `delta.is_nan()`, or `!delta.is_finite()` returns
///   `Err(MathError::DomainError)`.
pub fn lambert_wm1_branch_offset(delta: f64) -> Result<f64, MathError> {
    if !delta.is_finite() || delta < 0.0 {
        return Err(MathError::DomainError { name: "delta", value: delta });
    }
    if delta == 0.0 {
        return Ok(-1.0);
    }
    let x_dd = Dd::from_f64(delta).sub(INV_E_DD);
    if x_dd.hi >= 0.0 {
        return Err(MathError::DomainError { name: "delta", value: delta });
    }
    if delta < 1e-40 {
        return Ok(-1.0);
    }
    if delta <= PUISEUX_DELTA_CUTOFF {
        let p_pos = E_DD.mul_f64(delta).mul_pow2(2.0).sqrt();
        let p_neg = Dd { hi: -p_pos.hi, lo: -p_pos.lo };
        return Ok(eval_puiseux_dd(p_neg));
    }
    lambert_wm1(x_dd.hi)
}

#[cfg(test)]
#[path = "lambert_w_tests.rs"]
mod tests;

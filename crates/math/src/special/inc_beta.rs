//! Regularized incomplete beta function `I_x(a, b)`, two-component tail-safe evaluator
//! `reg_beta_xy(x, 1 - x, a, b)`, log-space evaluator `ln_reg_beta_xy`, and quantile inverses.
//!
//! Uses Lentz's modified continued fraction with symmetry reflection at `x = (a + 1) / (a + b + 2)`,
//! paired with Loader's deviance / Stirling remainder prefactor so large degrees of freedom (such as
//! `nu = 10^8` in Student `t` or Snedecor `F`) suffer zero subtraction cancellation.
//!
//! References:
//! - NIST DLMF §8.17 (Incomplete Beta Functions), 8.17.4 (symmetry), 8.17.22 (continued fraction).
//! - DiDonato, A. R., & Morris, A. H. (1992). Algorithm 708: Significant digit computation of the
//!   incomplete beta function ratios. *ACM TOMS*, 18(3), 360-373.
//! - Cran, G. W., Martin, K. J., & Thomas, G. E. (1977). Algorithm AS 109: Inverse of the
//!   incomplete beta function ratio. *Applied Statistics*, 26(1), 111-114.
//! - Gil, A., Segura, J., & Temme, N. M. (2007). *Numerical Methods for Special Functions*,
//!   SIAM, §10.5 (pp. 318-326).
//! - Temme, N. M. (1992). Asymptotic inversion of the incomplete beta function.
//!   *Journal of Computational and Applied Mathematics*, 41(1-2), 145-157.

use crate::SafeClamp;
use crate::error::MathError;
use crate::ln_one_minus_exp;
use crate::roots::{LogSpaceSolveConfig, solve_monotone_log_space};
use crate::special::erf::{erfc, erfcx, exp_neg_sq, norm_isf_raw};
use crate::special::gamma::{aln1p_minus_arg, deviance_bd0, ln_beta, ln_gamma, stirling_err};
use crate::special::inc_gamma::{ln_reg_gamma_p, ln_reg_gamma_q, reg_gamma_p, reg_gamma_q, reg_gamma_q_inv};
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, charge_math_work_step};

const MAX_BETA_CF_ITERS: usize = 20_000;
const MAX_BETA_INV_ITERS: usize = 64;
const MIN_LN_X: f64 = -740.0;

fn validate_beta_params(a: f64, b: f64) -> Result<(), MathError> {
    if !a.is_finite() || a <= 0.0 {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !b.is_finite() || b <= 0.0 {
        return Err(MathError::InvalidParameter { name: "b", value: b });
    }
    Ok(())
}

/// Evaluate `ln(x^a * y^b / B(a, b))` where `x > 0, y > 0, x + y = 1`, avoiding cancellation across
/// small, imbalanced, and large `(a, b)` regimes.
pub(crate) fn ln_beta_kernel(x: f64, y: f64, a: f64, b: f64) -> Result<f64, MathError> {
    if a >= 12.0 && b >= 12.0 {
        let half_a = 0.5 * a;
        let half_b = 0.5 * b;
        let half_s = half_a + half_b;
        let s = a + b;
        let (dev, ln_s, st_s) = if s.is_finite() {
            (-deviance_bd0(a, s * x) - deviance_bd0(b, s * y), s.ln(), stirling_err(s))
        } else {
            (-2.0 * (deviance_bd0(half_a, half_s * x) + deviance_bd0(half_b, half_s * y)), std::f64::consts::LN_2 + half_s.ln(), 0.0)
        };
        let scale = 0.5 * (a.ln() + b.ln() - ln_s - std::f64::consts::TAU.ln());
        let corr = st_s - stirling_err(a) - stirling_err(b);
        return Ok(dev + scale + corr);
    }
    if a >= 12.0 {
        // Imbalanced: a >= 12 > b. Cancellation happens when y is small (x ~ 1).
        let ln_x = if y < 0.5 { (-y).ln_1p() } else { x.ln() };
        let term_x = a * ln_x;
        let term_ay = b * (a * y).ln();
        let st_ab = if (a + b).is_finite() { stirling_err(a + b) } else { 0.0 };
        let ratio_corr = aln1p_minus_arg(a, b) + (b - 0.5) * (b / a).ln_1p() + st_ab - stirling_err(a);
        return Ok(term_x + term_ay - ln_gamma(b)? + ratio_corr);
    }
    if b >= 12.0 {
        return ln_beta_kernel(y, x, b, a);
    }
    let ln_x = if y < 0.5 { (-y).ln_1p() } else { x.ln() };
    let ln_y = if x < 0.5 { (-x).ln_1p() } else { y.ln() };
    Ok(a * ln_x + b * ln_y - ln_beta(a, b)?)
}

/// Modified Lentz continued fraction for DLMF 8.17.22 (`x <= (a + 1) / (a + b + 2)`):
/// `I_x(a, b) = (x^a y^b / (a B(a, b))) * (1 / CF(x, y; a, b))`, returning `ln(1 / CF) = -ln(CF)`.
///
/// Accepts both `x` and `y = 1 - x` so that when `a` is huge and `y` is tiny (`x ~ 1`), the `O(a^2)`
/// cancellation in `1 - (a + b) x / (a + 1)` and `1 + d_{2m+1}` is eliminated analytically, and
/// factors all numerator/denominator pairs before multiplication so `a, b >= 1e155` never overflow.
fn ln_beta_continued_fraction(x: f64, y: f64, a: f64, b: f64) -> Result<f64, MathError> {
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let tiny = 1e-300_f64;

    // DLMF §8.17.22: near-zero x early-out. Let r = -d_1 = ((a + b) / (a + 1)) * x.
    // When x <= 0.25 * eps and r <= 0.25 * eps, |d_k| <= r + x <= 0.5 * eps for all k >= 2,
    // so the first convergent 1 / (1 - r) has log-error |r * d_2| <= 0.125 * eps^2 << eps.
    if x <= 0.25 * f64::EPSILON {
        let r = if qab.is_finite() { (qab / qap) * x } else { ((a / qap) + (b / qap)) * x };
        if r <= 0.25 * f64::EPSILON {
            return Ok(-(-r).ln_1p());
        }
    }

    let mut c = 1.0_f64;
    // Exact identity: 1 - (a + b) * x / (a + 1) = ((a + b) * y + (1 - b)) / (a + 1).
    let mut d = if x > 0.5 {
        if qab.is_finite() && (qab * y).is_finite() { (qab * y + (1.0 - b)) / qap } else { (a / qap) * y - (b / qap) * x + 1.0 / qap }
    } else if qab.is_finite() {
        1.0 - qab * x / qap
    } else {
        1.0 - (a / qap + b / qap) * x
    };
    if d.abs() < tiny {
        d = tiny;
    }
    d = 1.0 / d;
    let mut h = d;

    for m in 1..=MAX_BETA_CF_ITERS {
        charge_math_work_step()?;
        let mf = m as f64;
        let m2 = 2.0 * mf;

        // Even step: d_{2m} = m (b - m) x / ((a + 2m - 1)(a + 2m)).
        let aa_even = (mf / (qam + m2)) * ((b - mf) / (a + m2)) * x;
        let d_prev = d;
        let c_prev = c;
        let denom_even = 1.0 + aa_even * d_prev;
        d = if denom_even.abs() < tiny { 1.0 / tiny } else { 1.0 / denom_even };
        let c_even = 1.0 + aa_even / c_prev;
        c = if c_even.abs() < tiny { tiny } else { c_even };
        h *= d * c;

        // Odd step: d_{2m+1} = -(a + m)(a + b + m) x / ((a + 2m)(a + 2m + 1)).
        let d1 = a + m2;
        let d2 = qap + m2;
        let r_a = (a + mf) / d1;
        let r_qab = if qab.is_finite() { (qab + mf) / d2 } else { (a / d2) + ((b + mf) / d2) };
        let aa_odd = -r_a * r_qab * x;
        if x > 0.5 {
            // Exact cancellation-free 1 + d_{2m+1} when x = 1 - y is close to 1:
            let odd_denom = d1 * d2;
            let one_plus_aa_odd = if qab.is_finite() && odd_denom.is_finite() && ((a + mf) * (qab + mf)).is_finite() {
                ((m2 + 1.0 - b) * a + mf * (3.0 * mf + 2.0 - b) + (a + mf) * (qab + mf) * y) / odd_denom
            } else {
                (a / d1) * ((m2 + 1.0 - b) / d2) + (mf / d1) * ((3.0 * mf + 2.0 - b) / d2) + r_a * r_qab * y
            };
            let d_minus_one = -aa_even * d_prev * d;
            let inv_c_minus_one = -(aa_even / c_prev) / c;
            d = one_plus_aa_odd + aa_odd * d_minus_one;
            c = one_plus_aa_odd + aa_odd * inv_c_minus_one;
        } else {
            d = 1.0 + aa_odd * d;
            c = 1.0 + aa_odd / c;
        }
        if d.abs() < tiny {
            d = tiny;
        }
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;

        if (del - 1.0).abs() <= 0.25 * f64::EPSILON {
            return Ok(h.ln());
        }
    }
    Err(MathError::NotConverged { algorithm: "inc_beta_cf", iterations: MAX_BETA_CF_ITERS })
}

fn kl_dev_unit(u: f64) -> f64 {
    // Evaluate u - ln(1 + u) >= 0 for u > -1 without catastrophic cancellation near u = 0.
    if u.abs() < 1e-2 {
        u * u * (0.5 - u * (1.0 / 3.0 - u * (0.25 - u * (0.2 - u * (1.0 / 6.0 - u * (1.0 / 7.0 - u / 8.0))))))
    } else {
        u - u.ln_1p()
    }
}

/// Evaluate `2 * (D(a/2 || (s/2)*x) + D(b/2 || (s/2)*y))` without `s * x` precision loss when
/// `a` and `b` are huge (`>= 1e6`) and `x` is close to the mean `a / (a + b)`.
fn beta_deviance_temme(x: f64, y: f64, a: f64, b: f64) -> (f64, f64, f64, f64, f64) {
    let half_a = 0.5 * a;
    let half_b = 0.5 * b;
    let half_s = half_a + half_b;
    let an = half_a / half_s;
    let bn = half_b / half_s;
    let diff = bn * x - an * y;
    let ua = diff / an;
    let ub = -diff / bn;
    let dev = if ua.abs() < 0.25 && ub.abs() < 0.25 {
        2.0 * (half_a * kl_dev_unit(ua) + half_b * kl_dev_unit(ub))
    } else {
        2.0 * (deviance_bd0(half_a, half_s * x) + deviance_bd0(half_b, half_s * y))
    };
    (dev, half_s, an, bn, diff)
}

/// Kahan's FMA-compensated difference of products `a * b - c * d`, eliminating catastrophic
/// cancellation when `a * b ≈ c * d` without widening to `f128`.
#[inline]
fn diff_of_products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let cd = c * d;
    let err = c.mul_add(-d, cd);
    a.mul_add(b, -cd) + err
}

/// Temme's uniform asymptotic `erfc` expansion for `I_x(a, b)` (Gil, Segura & Temme 2007, §10.5.2,
/// eqs. 10.82-10.94; Temme 1992), returning `(d, z, c_scaled)` such that
/// `I_x(a, b) = 0.5 * erfc(-z / sqrt(2)) + exp(-d) / sqrt(2 * pi) * c_scaled`.
///
/// Parameterizes in `r = a + b` (via `half_s = 0.5 * a + 0.5 * b` so `a, b` near `f64::MAX` never
/// overflow), `s^2 = a / r`, `c^2 = b / r`, and `eta = sgn(x - s^2) * sqrt(2 d / r)` with
/// `z = sqrt(r) * eta`. Evaluates `Phi(r) * (g_0(eta) + g_1(eta) / r + g_2(eta) / r^2) / sqrt(r)`
/// using exact bounded Maclaurin polynomials inside `|eta| < 0.05 * s * c` (equivalently
/// `|z| * sqrt(1 / a + 1 / b) < 0.05`) and overflow-safe closed forms in `1 / z` outside that band.
fn temme_beta_terms(x: f64, y: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let half_a = 0.5 * a;
    let half_b = 0.5 * b;
    let half_s = half_a + half_b;
    let an = half_a / half_s;
    let bn = half_b / half_s;
    let diff_num = diff_of_products(half_b, x, half_a, y);
    let ua = diff_num / half_a;
    let ub = -diff_num / half_b;
    let d = if ua.abs() < 0.25 && ub.abs() < 0.25 {
        2.0 * (half_a * kl_dev_unit(ua) + half_b * kl_dev_unit(ub))
    } else {
        2.0 * (deviance_bd0(half_a, half_s * x) + deviance_bd0(half_b, half_s * y))
    };
    if !d.is_finite() {
        return (d, f64::INFINITY.copysign(diff_num), 0.0);
    }
    let z = (std::f64::consts::SQRT_2 * d.sqrt()).copysign(diff_num);
    let inv_ab_sqrt = (1.0 / a + 1.0 / b).sqrt();
    let inv_r = 0.5 / half_s;
    let ir = std::f64::consts::FRAC_1_SQRT_2 / half_s.sqrt();
    let s = (bn - an) * inv_ab_sqrt;
    let s2 = s * s;

    let c_over_sr = if diff_num == 0.0 || z.abs() * inv_ab_sqrt < 0.05 {
        // Bounded small-eta Maclaurin expansion of g_0(eta) / sqrt(r), g_1(eta) / r^(3/2), and
        // g_2(eta) / r^(5/2) in t = k * eta = s * z (|t| < 0.05) and e = eta = z * ir.
        let t = s * z;
        let t2 = t * t;
        let t3 = t2 * t;
        let t4 = t2 * t2;
        let t5 = t4 * t;
        let t6 = t4 * t2;
        let t7 = t6 * t;
        let e = z * ir;
        let e2 = e * e;
        let e3 = e2 * e;
        let e4 = e2 * e2;
        let e5 = e4 * e;
        let e6 = e4 * e2;
        let e7 = e6 * e;

        let g0_sr = (-1.0 / 3.0) * s
            + 0.25 * e * ir
            + (1.0 / 12.0) * t * s
            + (-1.0 / 15.0) * s * e2
            + (-2.0 / 135.0) * t2 * s
            + (1.0 / 96.0) * e3 * ir
            + (1.0 / 144.0) * t * s * e2
            + (1.0 / 864.0) * t3 * s
            + (1.0 / 210.0) * s * e4
            + (1.0 / 378.0) * t2 * s * e2
            + (1.0 / 2835.0) * t4 * s
            + (-1.0 / 384.0) * e5 * ir
            + (-41.0 / 9600.0) * t * s * e4
            + (-139.0 / 86_400.0) * t3 * s * e2
            + (-139.0 / 777_600.0) * t5 * s
            + (1.0 / 630.0) * s * e6
            + (4.0 / 2835.0) * t2 * s * e4
            + (1.0 / 2430.0) * t4 * s * e2
            + (1.0 / 25_515.0) * t6 * s
            + (-1.0 / 10_240.0) * e7 * ir
            + (-17.0 / 89_600.0) * t * s * e6
            + (-77.0 / 691_200.0) * t3 * s * e4
            + (-571.0 / 21_772_800.0) * t5 * s * e2
            + (-571.0 / 261_273_600.0) * t7 * s;

        let g1_r32 = 2.0 * ((-1.0 / 15.0) * s * inv_r + (-2.0 / 135.0) * s * s2)
            + 3.0 * ((1.0 / 96.0) * e * ir * inv_r + (1.0 / 144.0) * t * s * inv_r + (1.0 / 864.0) * t * s * s2)
            + 4.0 * ((1.0 / 210.0) * s * e2 * inv_r + (1.0 / 378.0) * t2 * s * inv_r + (1.0 / 2835.0) * t2 * s * s2)
            + 5.0
                * ((-1.0 / 384.0) * e3 * ir * inv_r
                    + (-41.0 / 9600.0) * t * s * e2 * inv_r
                    + (-139.0 / 86_400.0) * t3 * s * inv_r
                    + (-139.0 / 777_600.0) * t3 * s * s2)
            + 6.0
                * ((1.0 / 630.0) * s * e4 * inv_r
                    + (4.0 / 2835.0) * t2 * s * e2 * inv_r
                    + (1.0 / 2430.0) * t4 * s * inv_r
                    + (1.0 / 25_515.0) * t4 * s * s2)
            + 7.0
                * ((-1.0 / 10_240.0) * e5 * ir * inv_r
                    + (-17.0 / 89_600.0) * t * s * e4 * inv_r
                    + (-77.0 / 691_200.0) * t3 * s * e2 * inv_r
                    + (-571.0 / 21_772_800.0) * t5 * s * inv_r
                    + (-571.0 / 261_273_600.0) * t5 * s * s2);

        let inv_r2 = inv_r * inv_r;
        let s4 = s2 * s2;
        let g2_r52 = 8.0 * ((1.0 / 210.0) * s * inv_r2 + (1.0 / 378.0) * s * s2 * inv_r + (1.0 / 2835.0) * s * s4)
            + 15.0
                * ((-1.0 / 384.0) * e * ir * inv_r2
                    + (-41.0 / 9600.0) * t * s * inv_r2
                    + (-139.0 / 86_400.0) * t * s * s2 * inv_r
                    + (-139.0 / 777_600.0) * t * s * s4)
            + 24.0
                * ((1.0 / 630.0) * s * e2 * inv_r2
                    + (4.0 / 2835.0) * t2 * s * inv_r2
                    + (1.0 / 2430.0) * t2 * s * s2 * inv_r
                    + (1.0 / 25_515.0) * t2 * s * s4)
            + 35.0
                * ((-1.0 / 10_240.0) * e3 * ir * inv_r2
                    + (-17.0 / 89_600.0) * t * s * e2 * inv_r2
                    + (-77.0 / 691_200.0) * t3 * s * inv_r2
                    + (-571.0 / 21_772_800.0) * t3 * s * s2 * inv_r
                    + (-571.0 / 261_273_600.0) * t3 * s * s4);

        g0_sr + g1_r32 + g2_r52
    } else {
        // Exact closed forms outside the small-eta band, written in inv_z = 1 / z so |z| up to
        // 1e154 never overflows z^3 or z^5.
        let phi = z / (2.0 * (diff_num * inv_ab_sqrt));
        let w = (x / an) * (y / bn);
        let inv_z = 1.0 / z;
        let inv_z2 = inv_z * inv_z;
        let c1_over_r = -(s2 + 3.0 * inv_r) / 12.0;
        let c2_over_r2 = 0.5 * c1_over_r * c1_over_r;
        let phi2 = phi * phi;
        let phi3 = phi2 * phi;
        let phi4 = phi2 * phi2;
        let phi5 = phi4 * phi;
        let g0_sr = (phi - 1.0) * inv_z;
        let g1_r32 = ((1.0 - w * phi3) * inv_z2 + c1_over_r) * inv_z;
        let g2_r52 = ((((-3.0 + 3.0 * w * w * phi5) * inv_z - (y - x) * inv_ab_sqrt * w * phi4) * inv_z - c1_over_r) * inv_z2 - c2_over_r2) * inv_z;
        g0_sr + g1_r32 + g2_r52
    };

    let r_sum = a + b;
    let st_r = if r_sum.is_finite() { stirling_err(r_sum) } else { 0.0 };
    let phi_r = (st_r - stirling_err(a) - stirling_err(b)).exp();
    (d, z, -phi_r * c_over_sr)
}

fn temme_beta_lower(x: f64, y: f64, a: f64, b: f64) -> f64 {
    let (d, z, c_scaled) = temme_beta_terms(x, y, a, b);
    if z <= 0.0 {
        if !d.is_finite() {
            return 0.0;
        }
        if z >= -2.0 {
            let p = 0.5 * erfc(-z * std::f64::consts::FRAC_1_SQRT_2)
                + exp_neg_sq(z * std::f64::consts::FRAC_1_SQRT_2) * c_scaled / std::f64::consts::TAU.sqrt();
            p.clamp_or_lo(0.0, 1.0)
        } else {
            let scaled = 0.5 * erfcx(-z * std::f64::consts::FRAC_1_SQRT_2) + c_scaled / std::f64::consts::TAU.sqrt();
            if scaled <= 0.0 { 0.0 } else { (-d + scaled.ln()).exp().clamp_or_lo(0.0, 1.0) }
        }
    } else {
        (1.0 - temme_beta_lower(y, x, b, a)).clamp_or_lo(0.0, 1.0)
    }
}

fn temme_ln_beta_lower(x: f64, y: f64, a: f64, b: f64) -> f64 {
    let (d, z, c_scaled) = temme_beta_terms(x, y, a, b);
    if z <= 0.0 {
        if !d.is_finite() {
            return f64::NEG_INFINITY;
        }
        let scaled = 0.5 * erfcx(-z * std::f64::consts::FRAC_1_SQRT_2) + c_scaled / std::f64::consts::TAU.sqrt();
        let ln_scaled = if scaled <= f64::MIN_POSITIVE { f64::MIN_POSITIVE.ln() } else { scaled.ln() };
        (-d + ln_scaled).min(0.0)
    } else {
        let ln_comp = temme_ln_beta_lower(y, x, b, a);
        ln_one_minus_exp(ln_comp)
    }
}

/// Regularized incomplete beta `I_x(a, b)` for `x in [0, 1]` and `a > 0, b > 0`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0` or `b <= 0`, or [`MathError::DomainError`]
/// if `x` lies outside `[0, 1]`.
pub fn reg_beta(x: f64, a: f64, b: f64) -> Result<f64, MathError> {
    validate_beta_params(a, b)?;
    if !x.is_finite() || !(0.0..=1.0).contains(&x) {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    reg_beta_xy(x, 1.0 - x, a, b)
}

/// Regularized incomplete beta function `I_x(a, b)` for `x in [0, 1]` and `a > 0, b > 0`
/// (DLMF §8.17.2).
///
/// Alias for [`reg_beta`] exposed for formula and custom-DSL evaluators.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0` or `b <= 0`, or [`MathError::DomainError`]
/// if `x` lies outside `[0, 1]`.
pub fn ibeta(x: f64, a: f64, b: f64) -> Result<f64, MathError> {
    reg_beta(x, a, b)
}

fn inc_beta_not_converged_fallback(err: MathError, xn: f64, yn: f64, a: f64, b: f64, log_space: bool) -> Result<f64, MathError> {
    if let MathError::NotConverged { algorithm, .. } = &err
        && *algorithm != WORK_BUDGET_ALGORITHM
    {
        if a >= 1e6 && b >= 1e6 {
            return Ok(if log_space { temme_ln_beta_lower(xn, yn, a, b) } else { temme_beta_lower(xn, yn, a, b) });
        }
        if b >= 1e12 && a <= 1e-6 * b {
            let ln_y = if xn < 0.5 { (-xn).ln_1p() } else { yn.ln() };
            let arg = (-b * ln_y).max(0.0);
            return if log_space { ln_reg_gamma_p(a, arg) } else { reg_gamma_p(a, arg) };
        }
        if a >= 1e12 && b <= 1e-6 * a {
            let ln_x = if yn < 0.5 { (-yn).ln_1p() } else { xn.ln() };
            let arg = (-a * ln_x).max(0.0);
            return if log_space { ln_reg_gamma_q(b, arg) } else { reg_gamma_q(b, arg) };
        }
    }
    Err(err)
}

#[inline]
fn normalize_xy_pair(x: f64, y: f64) -> (f64, f64) {
    let m = x.max(y);
    let rx = x / m;
    let ry = y / m;
    let sum = rx + ry;
    (rx / sum, ry / sum)
}

/// Two-component regularized incomplete beta `I_x(a, b)` accepting both `x >= 0` and `y = 1 - x >= 0`
/// directly so distributions (`t`, `F`) never suffer `1.0 - x` rounding when `x` is close to `1.0`.
///
/// # Errors
/// Returns an error if `a <= 0`, `b <= 0`, `x < 0`, `y < 0`, or inputs are non-finite.
pub fn reg_beta_xy(x: f64, y: f64, a: f64, b: f64) -> Result<f64, MathError> {
    validate_beta_params(a, b)?;
    if !x.is_finite() || x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if !y.is_finite() || y < 0.0 {
        return Err(MathError::DomainError { name: "y", value: y });
    }
    if x == 0.0 {
        return Ok(0.0);
    }
    if y == 0.0 {
        return Ok(1.0);
    }
    let (xn, yn) = normalize_xy_pair(x, y);

    if a >= 1e8 && b >= 1e8 {
        let (dev, _, _, _, diff) = beta_deviance_temme(xn, yn, a, b);
        if dev < 200.0 {
            return Ok(temme_beta_lower(xn, yn, a, b));
        }
        // DLMF §8.17 / Chernoff-deviance bound: for a, b >= 1e8 and dev > 760,
        // the tail probability is <= exp(-dev) / sqrt(2 pi) < exp(-760) < 0.5 * f64::MIN_SUBNORMAL,
        // avoiding a 20,000-iteration continued-fraction cliff in the deep tail.
        if dev > 760.0 {
            return Ok(if diff < 0.0 { 0.0 } else { 1.0 });
        }
    }
    if b >= 1e18 && a.max(1.0) <= 1e-8 * b.sqrt() {
        let ln_y = if xn < 0.5 { (-xn).ln_1p() } else { yn.ln() };
        return reg_gamma_p(a, (-b * ln_y).max(0.0));
    }
    if a >= 1e18 && b.max(1.0) <= 1e-8 * a.sqrt() {
        let ln_x = if yn < 0.5 { (-yn).ln_1p() } else { xn.ln() };
        return reg_gamma_q(b, (-a * ln_x).max(0.0));
    }

    if xn * (b + 1.0) <= yn * (a + 1.0) {
        let kern = ln_beta_kernel(xn, yn, a, b)?;
        // Exact integral bound on t in (0, x] when a*y - b*x > 0 (x < a/(a+b)):
        // I_x(a, b) <= (x^a y^b / B(a, b)) / (a*y - b*x). When its log < -750,
        // I_x(a, b) < 3e-326 < 0.5 * f64::MIN_SUBNORMAL -> 0.0 in f64.
        let m = a.max(b);
        let margin_scaled = (a / m) * yn - (b / m) * xn;
        if margin_scaled > 0.0 && kern - m.ln() - margin_scaled.ln() < -750.0 {
            return Ok(0.0);
        }
        match ln_beta_continued_fraction(xn, yn, a, b) {
            Ok(ln_cf) => Ok((kern - a.ln() + ln_cf).exp().clamp_or_lo(0.0, 1.0)),
            Err(e) => inc_beta_not_converged_fallback(e, xn, yn, a, b, false),
        }
    } else {
        let kern = ln_beta_kernel(yn, xn, b, a)?;
        let m = a.max(b);
        let margin_scaled = (b / m) * xn - (a / m) * yn;
        if margin_scaled > 0.0 && kern - m.ln() - margin_scaled.ln() < -750.0 {
            return Ok(1.0);
        }
        match ln_beta_continued_fraction(yn, xn, b, a) {
            Ok(ln_cf) => Ok((-(kern - b.ln() + ln_cf).min(0.0).exp_m1()).clamp_or_lo(0.0, 1.0)),
            Err(e) => inc_beta_not_converged_fallback(e, xn, yn, a, b, false),
        }
    }
}

/// Natural logarithm `ln I_x(a, b)` accepting `(x, y)` with `x + y = 1`, accurate even when
/// `I_x(a, b)` underflows `f64` (`< 10^{-308}`).
///
/// # Errors
/// Returns an error if `a <= 0`, `b <= 0`, `x < 0`, `y < 0`, or inputs are non-finite.
pub fn ln_reg_beta_xy(x: f64, y: f64, a: f64, b: f64) -> Result<f64, MathError> {
    validate_beta_params(a, b)?;
    if !x.is_finite() || x < 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if !y.is_finite() || y < 0.0 {
        return Err(MathError::DomainError { name: "y", value: y });
    }
    if x == 0.0 {
        return Ok(f64::NEG_INFINITY);
    }
    if y == 0.0 {
        return Ok(0.0);
    }
    let (xn, yn) = normalize_xy_pair(x, y);

    if a >= 1e8 && b >= 1e8 {
        let (dev, ..) = beta_deviance_temme(xn, yn, a, b);
        if dev < 200.0 {
            return Ok(temme_ln_beta_lower(xn, yn, a, b));
        }
    }
    if b >= 1e18 && a.max(1.0) <= 1e-8 * b.sqrt() {
        let ln_y = if xn < 0.5 { (-xn).ln_1p() } else { yn.ln() };
        return ln_reg_gamma_p(a, (-b * ln_y).max(0.0));
    }
    if a >= 1e18 && b.max(1.0) <= 1e-8 * a.sqrt() {
        let ln_x = if yn < 0.5 { (-yn).ln_1p() } else { xn.ln() };
        return ln_reg_gamma_q(b, (-a * ln_x).max(0.0));
    }

    if xn * (b + 1.0) <= yn * (a + 1.0) {
        let kern = ln_beta_kernel(xn, yn, a, b)?;
        match ln_beta_continued_fraction(xn, yn, a, b) {
            Ok(ln_cf) => Ok((kern - a.ln() + ln_cf).min(0.0)),
            Err(e) => inc_beta_not_converged_fallback(e, xn, yn, a, b, true),
        }
    } else {
        let kern = ln_beta_kernel(yn, xn, b, a)?;
        match ln_beta_continued_fraction(yn, xn, b, a) {
            Ok(ln_cf) => Ok(ln_one_minus_exp(kern - b.ln() + ln_cf)),
            Err(e) => inc_beta_not_converged_fallback(e, xn, yn, a, b, true),
        }
    }
}

/// Solve `I_x(a, b) = p` for `x in [0, 1]` given `a > 0, b > 0, p in [0, 1]`.
///
/// # Errors
/// Returns an error if `a <= 0`, `b <= 0`, or `p` lies outside `[0, 1]`.
pub fn reg_beta_inv(a: f64, b: f64, p: f64) -> Result<f64, MathError> {
    validate_beta_params(a, b)?;
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return Err(MathError::DomainError { name: "p", value: p });
    }
    Ok(reg_beta_inv_pair(a, b, p, 1.0 - p)?.0)
}

/// Solve `1 - I_x(a, b) = q` directly from upper-tail `q in [0, 1]` without `1.0 - q` cancellation.
///
/// # Errors
/// Returns an error if `a <= 0`, `b <= 0`, or `q` lies outside `[0, 1]`.
pub fn reg_beta_c_inv(a: f64, b: f64, q: f64) -> Result<f64, MathError> {
    validate_beta_params(a, b)?;
    if !q.is_finite() || !(0.0..=1.0).contains(&q) {
        return Err(MathError::DomainError { name: "q", value: q });
    }
    Ok(reg_beta_inv_pair(a, b, 1.0 - q, q)?.0)
}

/// Solve `I_x(a, b) = p` (`I_{1-x}(b, a) = q`) returning both `(x, 1 - x)` with full significand
/// precision on whichever tail (`p` or `q`) is smaller.
///
/// # Errors
/// Returns an error on invalid parameters or out-of-range probabilities.
pub fn reg_beta_inv_pair(a: f64, b: f64, p: f64, q: f64) -> Result<(f64, f64), MathError> {
    validate_beta_params(a, b)?;
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return Err(MathError::DomainError { name: "p", value: p });
    }
    if !q.is_finite() || !(0.0..=1.0).contains(&q) {
        return Err(MathError::DomainError { name: "q", value: q });
    }
    if p == 0.0 {
        return Ok((0.0, 1.0));
    }
    if q == 0.0 {
        return Ok((1.0, 0.0));
    }
    // Normalize so we always solve against the smaller probability via I_x(a, b) = p <=> I_y(b, a) = q.
    if q < p {
        let (y, x) = solve_beta_for_smaller_prob(b, a, q, p)?;
        Ok((x, y))
    } else {
        solve_beta_for_smaller_prob(a, b, p, q)
    }
}

#[derive(Clone, Copy)]
enum BetaTarget {
    Prob { val: f64, solve_for_y: bool },
    DeepLn { target_ln: f64, solve_for_y: bool },
}

impl BetaTarget {
    fn solve_for_y(self) -> bool {
        match self {
            Self::Prob { solve_for_y, .. } | Self::DeepLn { solve_for_y, .. } => solve_for_y,
        }
    }

    fn is_below_root(self, fx: f64) -> bool {
        if self.solve_for_y() { fx > 0.0 } else { fx < 0.0 }
    }
}

fn eval_beta_w_objective(a: f64, b: f64, t: f64, target: BetaTarget) -> Result<(f64, f64, f64), MathError> {
    let comp = (1.0 - t).max(0.5);
    let (x, y) = if target.solve_for_y() { (comp, t) } else { (t, comp) };
    let ln_k = ln_beta_kernel(x, y, a, b)?;
    let ln_comp = (-t).ln_1p();
    let d2_base = if target.solve_for_y() { b - (a - 1.0) * (t / comp) } else { a - (b - 1.0) * (t / comp) };
    match target {
        BetaTarget::Prob { val, solve_for_y } => {
            let fx = reg_beta_xy(x, y, a, b)? - val;
            let mag = (ln_k - ln_comp).exp();
            let df_dw = if solve_for_y { -mag } else { mag };
            Ok((fx, df_dw, d2_base))
        }
        BetaTarget::DeepLn { target_ln, solve_for_y } => {
            let ln_i = ln_reg_beta_xy(x, y, a, b)?;
            let mag = if ln_i.is_finite() { (ln_k - ln_comp - ln_i).exp() } else { 0.0 };
            let df_dw = if solve_for_y { -mag } else { mag };
            Ok((ln_i - target_ln, df_dw, d2_base - df_dw))
        }
    }
}

/// Evaluate the strictly convex log-odds beta deviance
/// `h(delta) = ln(c2 + s2 * exp(delta)) - s2 * delta = 0.5 * eta^2 >= 0` (Gil, Segura & Temme 2007,
/// eq. 10.84 under `x = s2 * exp(delta) / (c2 + s2 * exp(delta))`) without cancellation near `0`.
fn beta_deviance_log_odds(delta: f64, s2: f64, c2: f64) -> f64 {
    if delta.abs() < 0.1 {
        let em1 = delta.exp_m1();
        let em1_minus_d = if delta.abs() < 1e-2 {
            delta * delta * (0.5 + delta * (1.0 / 6.0 + delta * (1.0 / 24.0 + delta * (1.0 / 120.0 + delta / 720.0))))
        } else {
            em1 - delta
        };
        s2 * em1_minus_d - kl_dev_unit(s2 * em1)
    } else if delta > 0.0 {
        c2 * delta + s2.ln() + ((c2 / s2) * (-delta).exp()).ln_1p()
    } else {
        -s2 * delta + c2.ln() + ((s2 / c2) * delta.exp()).ln_1p()
    }
}

/// Derivative `h'(delta) = x(delta) - s2 = s2 * c2 * (exp(delta) - 1) / (c2 + s2 * exp(delta))`
/// evaluated without cancellation near `delta = 0` or overflow for large `|delta|`.
fn beta_deviance_log_odds_deriv(delta: f64, s2: f64, c2: f64) -> f64 {
    if delta > 0.0 { s2 * c2 * (-(-delta).exp_m1()) / (s2 + c2 * (-delta).exp()) } else { s2 * c2 * delta.exp_m1() / (c2 + s2 * delta.exp()) }
}

/// Solve `beta_deviance_log_odds(delta, s2, c2) = target_h` on the branch `sgn(delta) = positive_branch`
/// via globally convergent safeguarded Newton iteration (Gil, Segura & Temme 2007, §10.5.4).
fn invert_beta_deviance_to_delta(target_h: f64, s2: f64, c2: f64, positive_branch: bool) -> f64 {
    if target_h <= 0.0 {
        return 0.0;
    }
    let sc = (s2 * c2).sqrt();
    let mag_eta = (2.0 * target_h).sqrt();
    let eta = if positive_branch { mag_eta } else { -mag_eta };
    let mut delta = if mag_eta < 0.5 * sc {
        eta / sc - ((c2 - s2) / (6.0 * s2 * c2)) * (eta * eta)
    } else if positive_branch {
        ((target_h - s2.ln()) / c2).max(eta / sc)
    } else {
        (-(target_h - c2.ln()) / s2).min(eta / sc)
    };
    if positive_branch && delta <= 0.0 {
        delta = (eta / sc).max(1e-12);
    } else if !positive_branch && delta >= 0.0 {
        delta = (eta / sc).min(-1e-12);
    }
    for _ in 0..12 {
        let f = beta_deviance_log_odds(delta, s2, c2) - target_h;
        let df = beta_deviance_log_odds_deriv(delta, s2, c2);
        if !f.is_finite() || df == 0.0 {
            break;
        }
        let step = f / df;
        let mut next = delta - step;
        if (positive_branch && next <= 0.0) || (!positive_branch && next >= 0.0) {
            next = 0.5 * delta;
        }
        delta = next;
        if step.abs() <= 1e-13 * delta.abs().max(1.0) {
            break;
        }
    }
    delta
}

/// Convert shifted log-odds `delta` to `(ln(x), ln(1 - x))` without cancellation in either tail.
fn beta_delta_to_ln_xy(delta: f64, s2: f64, c2: f64) -> (f64, f64) {
    if delta <= 0.0 {
        let ratio_e = (s2 / c2) * delta.exp();
        let ln_y = -ratio_e.ln_1p();
        let ln_x = (s2 / c2).ln() + delta + ln_y;
        (ln_x, ln_y)
    } else {
        let ratio_e = (c2 / s2) * (-delta).exp();
        let ln_x = -ratio_e.ln_1p();
        let ln_y = (c2 / s2).ln() - delta + ln_x;
        (ln_x, ln_y)
    }
}

/// Uniform error-function asymptotic initializer for `w = ln(t)` when `min(a, b) >= 10` and
/// `0.05 <= a / b <= 20` (Gil, Segura & Temme 2007, §10.5.2, eqs. 10.84, 10.95-10.98).
fn initial_beta_w_temme_erfc(a: f64, b: f64, p: f64, solve_for_y: bool) -> Result<Option<f64>, MathError> {
    let half_a = 0.5 * a;
    let half_b = 0.5 * b;
    let half_s = half_a + half_b;
    let s2 = half_a / half_s;
    let c2 = half_b / half_s;
    let sc = (s2 * c2).sqrt();
    let inv_r = 0.5 / half_s;
    let ir = std::f64::consts::FRAC_1_SQRT_2 / half_s.sqrt();
    let z = -norm_isf_raw(p)?;
    let eta0 = z * ir;
    let k = (c2 - s2) / sc;
    let eps1 = if eta0.abs() < 0.05 * sc {
        let k2 = k * k;
        let k3 = k2 * k;
        let k4 = k2 * k2;
        (-1.0 / 3.0) * k + eta0 * ((0.25 + k2 / 36.0) + eta0 * ((k / 60.0 + k3 / 1620.0) + eta0 * (-1.0 / 48.0 - k2 / 120.0 - 7.0 * k4 / 6480.0)))
    } else {
        let delta0 = invert_beta_deviance_to_delta(0.5 * eta0 * eta0, s2, c2, eta0 > 0.0);
        let diff0 = beta_deviance_log_odds_deriv(delta0, s2, c2);
        let phi0 = eta0 * sc / diff0;
        if !phi0.is_finite() || phi0 <= 0.0 {
            return Ok(None);
        }
        phi0.ln() / eta0
    };
    let eta = eta0 + eps1 * inv_r;
    if !eta.is_finite() {
        return Ok(None);
    }
    let delta = invert_beta_deviance_to_delta(0.5 * eta * eta, s2, c2, eta > 0.0);
    let (ln_x, ln_y) = beta_delta_to_ln_xy(delta, s2, c2);
    let w = if solve_for_y { ln_y } else { ln_x };
    Ok(w.is_finite().then_some(w))
}

/// Uniform incomplete-gamma asymptotic initializer for `w = ln(y)` in the skewed large-`a` regime
/// `solve_for_y == true`, `a >= 10`, `b < 0.1 * a` (Gil, Segura & Temme 2007, §10.5.3,
/// eqs. 10.100, 10.104, 10.115, 10.117).
fn initial_beta_w_temme_gamma(a: f64, b: f64, p: f64) -> Option<f64> {
    let g = reg_gamma_q_inv(b, p).ok()?;
    if !g.is_finite() || g <= 0.0 {
        return None;
    }
    let mu = b / a;
    let eta0 = g / a;
    let one_plus_mu = 1.0 + mu;
    let s_y2 = mu / one_plus_mu;
    let c_y2 = 1.0 / one_plus_mu;
    let w = one_plus_mu.sqrt();
    let eta_to_delta_y = |eta: f64| -> f64 {
        let u = (eta - mu) / mu;
        let dev = if u.abs() < 0.25 { mu * kl_dev_unit(u) } else { deviance_bd0(mu, eta) };
        invert_beta_deviance_to_delta(dev / one_plus_mu, s_y2, c_y2, eta > mu)
    };
    let eps1 = if (eta0 - mu).abs() < 0.05 * mu {
        // Cancellation-free form of eq. (10.117): w - 1 = mu / (w + 1).
        let e1_0 = (w + 2.0) * mu / (3.0 * w * (w + 1.0));
        let e1_1 = (w * (w * (w + 9.0) + 21.0) + 5.0) / (36.0 * w * w * (w + 1.0));
        e1_0 + e1_1 * (eta0 - mu)
    } else {
        let delta0 = eta_to_delta_y(eta0);
        let dy0 = beta_deviance_log_odds_deriv(delta0, s_y2, c_y2);
        let phi0 = (eta0 - mu) / (one_plus_mu * dy0 * w);
        if !phi0.is_finite() || phi0 <= 0.0 {
            return None;
        }
        (eta0 * phi0.ln()) / (eta0 - mu)
    };
    let eta = if eps1.is_finite() && eta0 + eps1 / a > 0.0 { eta0 + eps1 / a } else { eta0 };
    let delta = eta_to_delta_y(eta);
    let (ln_y, _) = beta_delta_to_ln_xy(delta, s_y2, c_y2);
    ln_y.is_finite().then_some(ln_y)
}

fn initial_beta_w_guess(a: f64, b: f64, p: f64, q: f64, solve_for_y: bool) -> Result<f64, MathError> {
    // §10.5.3 skewed large-a uniform gamma-mapped inversion (extends the small-b gamma tail).
    if solve_for_y
        && a >= 10.0
        && b < 0.1 * a
        && let Some(w_gamma) = initial_beta_w_temme_gamma(a, b, p)
    {
        return Ok(w_gamma);
    }
    // §10.5.2 balanced / moderate-skew large-(a, b) uniform error-function inversion (tail-safe
    // even for p < 1e-12).
    if a >= 10.0 && b >= 10.0 {
        let half_a = 0.5 * a;
        let half_b = 0.5 * b;
        if half_a <= 20.0 * half_b
            && half_b <= 20.0 * half_a
            && let Some(w_erfc) = initial_beta_w_temme_erfc(a, b, p, solve_for_y)?
        {
            return Ok(w_erfc);
        }
    }
    if solve_for_y
        && a >= 2.0
        && b < 1.0
        && let Ok(g) = reg_gamma_q_inv(b, p)
        && g.is_finite()
        && g > 0.0
        && g < 0.9 * a
    {
        return Ok((g / a).ln());
    }
    if a >= 1.0 && b >= 1.0 && p >= 1e-12 {
        // Carter (1947) / Cran-Martin-Thomas normal-F approximation directly for the smaller quantile.
        let z = -norm_isf_raw(p)?;
        let lam = (z * z - 3.0) / 6.0;
        let inv_a = 1.0 / (2.0 * a - 1.0);
        let inv_b = 1.0 / (2.0 * b - 1.0);
        let h = 2.0 / (inv_a + inv_b);
        let w = (z * (h + lam).sqrt() / h) - (inv_b - inv_a) * (lam + 5.0 / 6.0 - 2.0 / (3.0 * h));
        let log_ratio = if solve_for_y { a.ln() - b.ln() - 2.0 * w } else { b.ln() - a.ln() + 2.0 * w };
        if log_ratio.is_finite() {
            return Ok(if log_ratio > 60.0 { -log_ratio } else { -(log_ratio.exp().ln_1p()) });
        }
    }
    let lb = ln_beta(a, b)?;
    if solve_for_y {
        let ln_q = if q <= 0.5 { q.ln() } else { (-p).ln_1p() };
        return Ok((ln_q + b.ln() + lb) / b);
    }
    let ln_p = if p <= 0.5 { p.ln() } else { (-q).ln_1p() };
    let w_asymp = (ln_p + a.ln() + lb) / a;
    if w_asymp < -0.2 && w_asymp > -40.0 {
        let x0 = w_asymp.exp();
        let corr = 1.0 + ((b - 1.0) / (a + 1.0)) * x0;
        if corr > 0.5 {
            return Ok(w_asymp + corr.ln());
        }
    }
    Ok(w_asymp)
}

fn solve_beta_for_smaller_prob(a: f64, b: f64, p: f64, q: f64) -> Result<(f64, f64), MathError> {
    if p == 0.5 && (a - b) == 0.0 {
        return Ok((0.5, 0.5));
    }
    let val_half = if p < 1e-8 { ln_reg_beta_xy(0.5, 0.5, a, b)? - p.ln() } else { reg_beta_xy(0.5, 0.5, a, b)? - p };
    if val_half == 0.0 {
        return Ok((0.5, 0.5));
    }
    let solve_for_y = val_half < 0.0;
    let target = if p < 1e-8 { BetaTarget::DeepLn { target_ln: p.ln(), solve_for_y } } else { BetaTarget::Prob { val: p, solve_for_y } };
    let w_guess = initial_beta_w_guess(a, b, p, q, solve_for_y)?;
    let t = solve_beta_log_space(a, b, w_guess, target)?;
    if solve_for_y { Ok((1.0 - t, t)) } else { Ok((t, 1.0 - t)) }
}

/// Tail-safe log-quantile solver parameterized in `w = ln(t) <= ln(0.5)` for whichever of
/// `t = x` (`x <= 0.5`) or `t = y = 1 - x` (`y < 0.5`) is smaller, avoiding both `1 - x`
/// cancellation and sub-`f64` midpoint false positives.
fn solve_beta_log_space(a: f64, b: f64, w_guess: f64, target: BetaTarget) -> Result<f64, MathError> {
    solve_monotone_log_space(
        LogSpaceSolveConfig {
            w_lo: MIN_LN_X,
            w_hi: (0.5_f64).ln(),
            t_top: 0.5,
            w_guess,
            max_iters: MAX_BETA_INV_ITERS,
            algorithm: "solve_beta_log_space",
        },
        |t| eval_beta_w_objective(a, b, t, target),
        |fx| target.is_below_root(fx),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        initial_beta_w_guess, ln_reg_beta_xy, reg_beta, reg_beta_c_inv, reg_beta_inv, reg_beta_inv_pair, reg_beta_xy, temme_beta_lower,
        temme_beta_terms, temme_ln_beta_lower, validate_beta_params,
    };
    use crate::error::MathError;

    #[test]
    fn analytical_beta_identities_and_symmetry() {
        // I_x(1, b) = 1 - (1 - x)^b; I_x(a, 1) = x^a.
        for &x in &[1e-8, 0.1, 0.5, 0.9] {
            let v1 = reg_beta(x, 1.0, 4.5).unwrap();
            let e1 = 1.0 - (1.0 - x).powf(4.5);
            assert!((v1 - e1).abs() <= 2e-15, "x={x}: {v1} vs {e1}");

            let v2 = reg_beta(x, 3.25, 1.0).unwrap();
            let e2 = x.powf(3.25);
            assert!((v2 - e2).abs() <= 2e-15, "x={x}: {v2} vs {e2}");
        }

        // Exact symmetry I_x(a, b) + I_{1-x}(b, a) = 1 across small and huge parameters.
        for &(a, b, x) in &[(0.5, 0.5, 0.25), (2.5, 7.3, 0.4), (500.0, 0.5, 0.998), (2000.0, 3000.0, 0.41)] {
            let lhs = reg_beta_xy(x, 1.0 - x, a, b).unwrap();
            let rhs = reg_beta_xy(1.0 - x, x, b, a).unwrap();
            assert!(((lhs + rhs) - 1.0).abs() < 1e-14, "a={a}, b={b}, x={x}: {lhs} + {rhs}");
        }
    }

    #[test]
    fn large_nu_student_t_limit_retains_14_plus_digits() {
        // As nu -> inf, I_{nu / (nu + t^2)}(nu / 2, 0.5) -> erfc(|t| / sqrt(2)).
        let t = 3.0_f64;
        let nu = 1e10_f64;
        let p = reg_beta_xy(nu, t * t, 0.5 * nu, 0.5).unwrap();
        let normal_p = crate::special::erf::erfc(t * std::f64::consts::FRAC_1_SQRT_2);
        assert!((p - normal_p).abs() / normal_p < 5e-9);

        // Deep tail log-beta without underflow: t = 50, df = 10 -> (10 / 2510)^5 ~ 1e-12, t = 1e40!
        let ln_p = ln_reg_beta_xy(10.0, 1e80, 5.0, 0.5).unwrap();
        assert!(ln_p.is_finite() && ln_p < -800.0);
    }

    #[test]
    fn inverse_beta_roundtrips_into_deep_tails() {
        for &(a, b) in &[(0.5, 0.5), (1.5, 0.5), (10.0, 0.5), (4.0, 12.0), (250.0, 250.0)] {
            for &p in &[1e-80, 1e-20, 1e-6, 0.025, 0.5, 0.975] {
                let (x, y) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
                let ln_back = ln_reg_beta_xy(x, y, a, b).unwrap();
                assert!((ln_back - p.ln()).abs() < 1e-12, "a={a}, b={b}, p={p}: ln_back={ln_back} vs {}", p.ln());
            }
            let x_low = reg_beta_inv(a, b, 0.05).unwrap();
            let x_up = reg_beta_c_inv(a, b, 0.95).unwrap();
            assert!((x_low - x_up).abs() < 1e-14);
        }
    }

    #[test]
    fn validate_beta_params_rejects_nonpositive_and_nonfinite() {
        for bad in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                matches!(validate_beta_params(bad, 1.0), Err(MathError::InvalidParameter { name: "a", .. })),
                "expected InvalidParameter(a) for a={bad}"
            );
            assert!(matches!(reg_beta(0.5, bad, 1.0), Err(MathError::InvalidParameter { name: "a", .. })), "reg_beta must reject a={bad}");
            assert!(
                matches!(validate_beta_params(1.0, bad), Err(MathError::InvalidParameter { name: "b", .. })),
                "expected InvalidParameter(b) for b={bad}"
            );
            assert!(matches!(reg_beta(0.5, 1.0, bad), Err(MathError::InvalidParameter { name: "b", .. })), "reg_beta must reject b={bad}");
        }
        assert!(validate_beta_params(f64::MIN_POSITIVE, 1.0).is_ok());
    }

    #[test]
    fn initial_beta_w_guess_approximates_log_quantile_across_regimes() {
        // Gamma-tail regime (solve_for_y = true, a >= 2, b < 1): true y is small, ln(y) << -1.
        let (a, b, p) = (25.0, 0.5, 0.02);
        let (_, y_true) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
        let w_gamma = initial_beta_w_guess(a, b, p, 1.0 - p, true).unwrap();
        assert!((w_gamma - y_true.ln()).abs() < 0.25, "gamma-tail guess {w_gamma} too far from ln(y)={}", y_true.ln());

        // Carter / Cran-Martin-Thomas normal-F regime (a >= 1, b >= 1, p >= 1e-12, x < 0.5).
        let (a, b, p) = (10.0, 200.0, 0.25);
        let (x_true, _) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
        let w_cmt = initial_beta_w_guess(a, b, p, 1.0 - p, false).unwrap();
        assert!((w_cmt - x_true.ln()).abs() < 0.5, "CMT guess {w_cmt} too far from ln(x)={}", x_true.ln());

        // Deep-tail power asymptotic regime (p < 1e-12): ln(x) ~ (ln(p) + ln(a) + ln B(a,b)) / a.
        let (a, b, p) = (2.0, 5.0, 1e-20);
        let (x_true, _) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
        let w_deep = initial_beta_w_guess(a, b, p, 1.0 - p, false).unwrap();
        assert!((w_deep - x_true.ln()).abs() < 1e-3, "deep-tail guess {w_deep} too far from ln(x)={}", x_true.ln());
    }

    #[test]
    fn reg_beta_xy_and_ln_reg_beta_xy_prescale_overflow_and_subnormal_pairs() {
        // oracle: analytical symmetry I_{1/2}(a, a) = 1/2, ln I_{1/2}(a, a) = -ln(2).
        for &(x, y) in &[(1e308_f64, 1e308_f64), (f64::MAX, f64::MAX), (f64::from_bits(1), f64::from_bits(1))] {
            let val = super::reg_beta_xy(x, y, 2.0, 2.0).unwrap();
            assert!((val - 0.5).abs() < 1e-14, "x={x:e} y={y:e}: reg_beta_xy={val}");
            let ln_val = super::ln_reg_beta_xy(x, y, 2.0, 2.0).unwrap();
            assert!((ln_val - (-std::f64::consts::LN_2)).abs() < 1e-14, "x={x:e} y={y:e}: ln_reg_beta_xy={ln_val}");
        }
        // Asymmetric overflow pair (1e308 + 1.5e308 > f64::MAX, x_n = 0.4) matches direct reg_beta(0.4, 2, 3).
        let asym = super::reg_beta_xy(1e308, 1.5e308, 2.0, 3.0).unwrap();
        let ref_val = reg_beta(0.4, 2.0, 3.0).unwrap();
        assert!((asym - ref_val).abs() < 1e-14, "asym={asym} vs ref={ref_val}");
    }

    #[test]
    fn temme_beta_lower_and_ln_match_high_precision_oracle_across_scales() {
        // oracle: exact DLMF 8.17.2 incomplete beta integral via independent 80-digit Gauss-Legendre quadrature
        let cases: &[(f64, f64, f64, f64, f64, f64)] = &[
            (0.482_322_330_470_336_3, 0.517_677_669_529_663_7, 1.0e4, 1.0e4, 2.844_282_915_949_520_3e-7, -15.072_784_665_782_983),
            (0.496_464_466_094_067_25, 0.503_535_533_905_932_8, 1.0e4, 1.0e4, 0.158_655_253_855_836_37, -1.841_021_645_485_898_8),
            (0.5, 0.5, 1.0e4, 1.0e4, 0.5, -std::f64::consts::LN_2),
            (0.088_308_738_392_966_57, 0.911_691_261_607_033_4, 1.0e4, 1.0e5, 0.001_250_059_176_927_287_3, -6.684_564_387_246_673),
            (0.090_042_306_737_049_47, 0.909_957_693_262_950_5, 1.0e4, 1.0e5, 0.158_652_262_221_051_03, -1.841_040_501_861_079_6),
            (0.092_642_659_253_173_8, 0.907_357_340_746_826_2, 1.0e4, 1.0e5, 0.976_789_292_091_051, -0.023_484_318_478_476_56),
            (0.498_939_339_828_220_2, 0.501_060_660_171_779_7, 1.0e6, 1.0e6, 0.001_349_884_736_109_940_6, -6.607_736_070_836_238),
            (0.499_646_446_609_406_7, 0.500_353_553_390_593_3, 1.0e6, 1.0e6, 0.158_655_253_931_440_84, -1.841_021_645_009_365_7),
            (0.500_353_553_390_593_3, 0.499_646_446_609_406_7, 1.0e6, 1.0e6, 0.841_344_746_068_559_1, -0.172_753_779_023_430_64),
            (0.009_881_286_392_273_07, 0.990_118_713_607_727, 1.0e6, 1.0e8, 0.022_696_919_179_327_45, -3.785_526_082_677_792),
            (0.499_893_933_982_822, 0.500_106_066_017_178, 1.0e8, 1.0e8, 0.001_349_897_898_672_778_2, -6.607_726_320_004_695),
            (0.499_964_644_660_940_65, 0.500_035_355_339_059_3, 1.0e8, 1.0e8, 0.158_655_253_931_486_38, -1.841_021_645_009_078_6),
            (0.499_999_999_646_446_6, 0.500_000_000_353_553_4, 1.0e8, 1.0e8, 0.499_996_010_576_995_94, -0.693_155_159_437_784_6),
            (0.500_035_355_339_059_3, 0.499_964_644_660_940_7, 1.0e8, 1.0e8, 0.841_344_746_068_323_7, -0.172_753_779_023_710_56),
            (0.499_998_939_339_828_2, 0.500_001_060_660_171_8, 1.0e12, 1.0e12, 0.001_349_898_031_322_679_2, -6.607_726_221_738_082),
            (0.499_999_646_446_609_4, 0.500_000_353_553_390_6, 1.0e12, 1.0e12, 0.158_655_253_932_436_18, -1.841_021_645_003_092),
            (0.090_909_004_230_673_7, 0.909_090_995_769_326_3, 1.0e12, 1.0e13, 0.158_655_253_932_168_8, -1.841_021_645_004_777_4),
        ];
        for &(x, y, a, b, ref_p, ref_ln) in cases {
            let p = temme_beta_lower(x, y, a, b);
            let rel_p = (p - ref_p).abs() / ref_p;
            assert!(rel_p < 1e-13, "a={a:e}, b={b:e}, x={x}: p={p:.16e} vs ref={ref_p:.16e} (rel={rel_p:.3e})");

            let ln_p = temme_ln_beta_lower(x, y, a, b);
            let rel_ln = (ln_p - ref_ln).abs() / ref_ln.abs();
            assert!(rel_ln < 1e-13, "a={a:e}, b={b:e}, x={x}: ln_p={ln_p:.16e} vs ref={ref_ln:.16e} (rel={rel_ln:.3e})");
        }
    }

    #[test]
    fn temme_beta_seam_continuity_and_extreme_overflow_safety() {
        // Verify smooth continuity right across the |z| * sqrt(1/a + 1/b) = 0.05 Taylor/closed-form seam.
        for &(a, b) in &[(1.0e4_f64, 1.0e4_f64), (1.0e4, 1.0e5), (1.0e4, 1.0e6), (1.0e6, 1.0e6), (1.0e6, 1.0e8)] {
            let r = a + b;
            let an = a / r;
            let bn = b / r;
            let inv_ab = (1.0 / a + 1.0 / b).sqrt();
            for &sign in &[-1.0_f64, 1.0_f64] {
                let mut lo = 0.04 * an * bn;
                let mut hi = 0.06 * an * bn;
                for _ in 0..55 {
                    let mid = 0.5 * (lo + hi);
                    let (_, zm, _) = temme_beta_terms(an + sign * mid, bn - sign * mid, a, b);
                    if zm.abs() * inv_ab < 0.05 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let (_, z1, c1) = temme_beta_terms(an + sign * lo, bn - sign * lo, a, b);
                let (_, z2, c2) = temme_beta_terms(an + sign * hi, bn - sign * hi, a, b);
                assert!(z1.abs() * inv_ab < 0.05 && z2.abs() * inv_ab >= 0.05);
                assert!((c1 - c2).abs() < 1e-14, "seam jump at a={a:e}, b={b:e}, sign={sign}: c1={c1}, c2={c2}");
            }
        }

        // Extreme parameters near f64::MAX must stay finite, in [0, 1], and free of NaN/overflow.
        // oracle: analytical symmetry I_{1/2}(a, a) = 1/2, ln I_{1/2}(a, a) = -ln(2)
        for &(a, b, x, y) in &[
            (1.0e300, 1.0e300, 0.5, 0.5),
            (1.0e308, 1.0e308, 0.5, 0.5),
            (1.0e300, 1.0e300, 0.4, 0.6),
            (1.0e308, 1.0e308, 1.0e-10, 1.0 - 1.0e-10),
            (1.0e6, 1.0e300, 1.0e-294, 1.0),
            (1.0e6, 1.0e300, 0.999e-294, 1.0),
        ] {
            let p = temme_beta_lower(x, y, a, b);
            let ln_p = temme_ln_beta_lower(x, y, a, b);
            assert!(!p.is_nan() && (0.0..=1.0).contains(&p), "a={a:e}, b={b:e}, x={x:e}: p={p}");
            assert!(!ln_p.is_nan() && ln_p <= 0.0, "a={a:e}, b={b:e}, x={x:e}: ln_p={ln_p}");
        }
        assert!((temme_beta_lower(0.5, 0.5, 1.0e300, 1.0e300) - 0.5).abs() < 1e-15);
        assert!((temme_ln_beta_lower(0.5, 0.5, 1.0e300, 1.0e300) + std::f64::consts::LN_2).abs() < 1e-15);
    }

    #[test]
    fn initial_beta_w_guess_temme_accuracy_in_deep_tails_and_skewed_regimes() {
        // §10.5.2 balanced and moderate-skew large (a, b), including deep tails p < 1e-12.
        for &(a, b) in &[(10.0, 10.0), (10.0, 200.0), (200.0, 10.0), (100.0, 150.0), (1000.0, 500.0)] {
            for &p in &[1.0e-80, 1.0e-20, 1.0e-6, 0.02, 0.25, 0.49] {
                let (x_true, y_true) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
                let solve_for_y = y_true < x_true;
                let w_true = if solve_for_y { y_true.ln() } else { x_true.ln() };
                let w_guess = initial_beta_w_guess(a, b, p, 1.0 - p, solve_for_y).unwrap();
                assert!(
                    (w_guess - w_true).abs() < 2.0e-3,
                    "§10.5.2 a={a}, b={b}, p={p:e}, solve_for_y={solve_for_y}: guess={w_guess} vs true={w_true}"
                );
            }
        }

        // §10.5.3 skewed large-a gamma-mapped regime (solve_for_y == true, a >= 10, b < 0.1 * a).
        for &(a, b) in &[(10.0, 0.5), (100.0, 0.5), (100.0, 5.0), (1000.0, 50.0), (1.0e4, 100.0)] {
            for &p in &[1.0e-20, 1.0e-6, 0.02, 0.25, 0.49] {
                let (x_true, y_true) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
                if y_true >= x_true {
                    continue;
                }
                let w_true = y_true.ln();
                let w_guess = initial_beta_w_guess(a, b, p, 1.0 - p, true).unwrap();
                assert!((w_guess - w_true).abs() < 5.0e-3, "§10.5.3 a={a}, b={b}, p={p:e}: guess={w_guess} vs true={w_true}");
            }
        }
    }
}

//! Gamma, log-gamma, Stirling remainder, beta, digamma, trigamma, polygamma, factorial,
//! Pochhammer rising factorial, binomial, and Loader deviance primitives in pure IEEE-754 `f64`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 5 (Gamma Function),
//!   `https://dlmf.nist.gov/5` (§5.2 `https://dlmf.nist.gov/5.2`, §5.5 `https://dlmf.nist.gov/5.5`,
//!   §5.15 `https://dlmf.nist.gov/5.15`).
//! - Schneider, B. E. (1978). Algorithm AS 121: Trigamma function. *Applied Statistics*
//!   (*JRSS-C*), 27(1), 97-99.
//! - Amos, D. E. (1983). Algorithm 610: A portable FORTRAN subroutine for derivatives of the psi
//!   function. *ACM TOMS*, 9(4), 494-502.
//! - Loader, C. (2000). Fast and accurate computation of binomial probabilities.
//! - DiDonato, A. R., & Morris, A. H. (1992). Algorithm 708: Significant digit computation of the
//!   incomplete beta function ratios. *ACM TOMS*, 18(3), 360-373.

use std::sync::OnceLock;

use crate::error::MathError;
use crate::normalize_zero;
use crate::special::dd::Dd;
use crate::special::work_budget::charge_math_work_step;

const HALF_LN_2PI: f64 = 0.918_938_533_204_672_7;
const EULER_GAMMA: f64 = std::f64::consts::EULER_GAMMA;
const STIRLING_CUTOFF: f64 = 12.0;
const EXP_OVERFLOW_LN: f64 = 709.782_712_893_384;
const POCHHAMMER_DIRECT_MAX_N: u32 = 64;

/// Exact Bernoulli coefficients `B_{2k} / (2k * (2k - 1))` for `k = 1..=8` in Stirling's series.
const STIRLING_COEFFS: [f64; 8] =
    [1.0 / 12.0, -1.0 / 360.0, 1.0 / 1260.0, -1.0 / 1680.0, 1.0 / 1188.0, -691.0 / 360_360.0, 1.0 / 156.0, -3617.0 / 122_400.0];

/// Exact Bernoulli coefficients `B_{2k} / (2k)` for `k = 1..=8` in the asymptotic digamma series.
const DIGAMMA_COEFFS: [f64; 8] = [1.0 / 12.0, -1.0 / 120.0, 1.0 / 252.0, -1.0 / 240.0, 1.0 / 132.0, -691.0 / 32_760.0, 1.0 / 12.0, -3617.0 / 8160.0];

/// Exact even Bernoulli numbers `B_{2k}` for `k = 1..=10` (`B_2` through `B_{20}`, DLMF §24.2),
/// used in the trigamma (first 8 terms) and higher-order polygamma asymptotic expansions (§5.15.E8).
const BERNOULLI_EVEN: [f64; 10] = [
    1.0 / 6.0,
    -1.0 / 30.0,
    1.0 / 42.0,
    -1.0 / 30.0,
    5.0 / 66.0,
    -691.0 / 2_730.0,
    7.0 / 6.0,
    -3_617.0 / 510.0,
    43_867.0 / 798.0,
    -174_611.0 / 330.0,
];

static ZETA_MINUS_ONE: OnceLock<[f64; 32]> = OnceLock::new();
static FACTORIAL_TABLE: OnceLock<[f64; 171]> = OnceLock::new();
static LN_FACTORIAL_TABLE: OnceLock<[f64; 171]> = OnceLock::new();

pub(crate) fn zeta_minus_one_table() -> &'static [f64; 32] {
    ZETA_MINUS_ONE.get_or_init(|| {
        let mut table = [0.0_f64; 32];
        for (idx, slot) in table.iter_mut().enumerate() {
            let s = (idx + 2) as i32;
            let sf = f64::from(s);
            // Direct sum n = 2..127 + Euler-Maclaurin tail at N = 128 (truncation < 1e-20).
            let mut sum = 0.0_f64;
            for n in (2..128_u32).rev() {
                sum += f64::from(n).powi(-s);
            }
            let n_tail = 128.0_f64;
            let n_pow = n_tail.powi(-s);
            let inv_n2 = 1.0 / (n_tail * n_tail);
            let em0 = n_tail * n_pow / (sf - 1.0) + 0.5 * n_pow;
            let em1 = (sf / 12.0) * (n_pow / n_tail);
            let em2 = -(sf * (sf + 1.0) * (sf + 2.0) / 720.0) * (n_pow / n_tail) * inv_n2;
            let em3 = (sf * (sf + 1.0) * (sf + 2.0) * (sf + 3.0) * (sf + 4.0) / 30_240.0) * (n_pow / n_tail) * inv_n2 * inv_n2;
            *slot = sum + em0 + em1 + em2 + em3;
        }
        table
    })
}

fn factorial_table() -> &'static [f64; 171] {
    FACTORIAL_TABLE.get_or_init(|| {
        let mut table = [1.0_f64; 171];
        let mut acc = Dd::ONE;
        for (n, slot) in table.iter_mut().enumerate().skip(2) {
            acc = acc.mul_f64(n as f64);
            *slot = acc.hi;
        }
        table
    })
}

fn ln_factorial_table() -> &'static [f64; 171] {
    LN_FACTORIAL_TABLE.get_or_init(|| {
        let mut table = [0.0_f64; 171];
        let mut acc = Dd::ONE;
        for (n, slot) in table.iter_mut().enumerate().skip(2) {
            acc = acc.mul_f64(n as f64);
            *slot = acc.hi.ln() + acc.lo / acc.hi;
        }
        table
    })
}

/// Stirling's remainder `delta(z) = ln Gamma(z) - (z - 0.5) ln(z) + z - 0.5 ln(2 pi)` for `z > 0`.
///
/// For `z >= 12`, evaluates the 8-term Bernoulli series directly with `< 1e-19` error, avoiding
/// catastrophic cancellation when forming ratios of large gamma functions.
#[must_use]
pub fn stirling_err(z: f64) -> f64 {
    // DLMF §5.11.1: delta(z) = 1/(12z) - 1/(360z^3) + ...; for z > 1e8, the relative error of
    // keeping only 1/(12z) is 1/(30z^2) < 3.4e-18 << f64::EPSILON.
    if z > 1e8 {
        return (1.0 / 12.0) / z;
    }
    if z >= STIRLING_CUTOFF {
        let inv_z = 1.0 / z;
        let inv_z2 = inv_z * inv_z;
        let mut poly = STIRLING_COEFFS[7];
        for &c in STIRLING_COEFFS[..7].iter().rev() {
            poly = poly.mul_add(inv_z2, c);
        }
        return poly * inv_z;
    }
    if let Ok(lg) = ln_gamma(z) { lg - (z - 0.5) * z.ln() + z - HALF_LN_2PI } else { f64::NAN }
}

/// Loader's deviance `bd0(x, np) = x * ln(x / np) + np - x >= 0` evaluated without cancellation
/// when `x` is close to `np`.
#[must_use]
pub fn deviance_bd0(x: f64, np: f64) -> f64 {
    if x.is_nan() || np.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 {
        return np;
    }
    let m = x.max(np);
    if !m.is_finite() {
        let val = x * ((x.ln() - np.ln()) - 1.0) + np;
        return if val.is_nan() { f64::NAN } else { val.max(0.0) };
    }
    let diff_s = (x - np) / m;
    let x_s = x / m;
    let sum_s = x_s + np / m;
    if diff_s.abs() < 0.45 * sum_s {
        let v = diff_s / sum_s;
        let v2 = v * v;
        let mut s = diff_s * v;
        let mut ej = 2.0 * x_s * v * v2;
        for j in 1..64_u32 {
            let term = ej / f64::from(2 * j + 1);
            let next = s + term;
            if term.abs() <= 0.25 * f64::EPSILON * next.abs() {
                return (m * next).max(0.0);
            }
            s = next;
            ej *= v2;
        }
        return (m * s).max(0.0);
    }
    let ratio = x / np;
    let ln_ratio = if ratio.is_finite() && ratio >= f64::MIN_POSITIVE { ratio.ln() } else { x.ln() - np.ln() };
    let val = x * (ln_ratio - 1.0) + np;
    if val.is_nan() { f64::NAN } else { val.max(0.0) }
}

/// Evaluates `a * ln(1 + b / a) - b` without cancellation when `|b / a|` is small, and without
/// `b / a` overflow when `a` is subnormal or tiny relative to `b`.
#[must_use]
pub fn aln1p_minus_arg(a: f64, b: f64) -> f64 {
    let u = b / a;
    if u.abs() < 0.2 {
        let mut sum = 0.0_f64;
        let mut pow = -u;
        for k in 1..36_u32 {
            let term = b * pow / f64::from(k + 1);
            let next = sum + term;
            if (next - sum).abs() <= 0.5 * f64::EPSILON * sum.abs().max(1e-300) {
                return next;
            }
            sum = next;
            pow *= -u;
        }
        return sum;
    }
    if a.is_finite() && b.is_finite() && a != 0.0 && b != 0.0 && u.is_infinite() && u.is_sign_positive() {
        // When `b / a > f64::MAX`, `1 + b / a == b / a` to full f64 precision, so
        // `ln(1 + b / a) = ln(|b|) - ln(|a|)`.
        return a * (b.abs().ln() - a.abs().ln()) - b;
    }
    a * u.ln_1p() - b
}

fn ln_gamma_two_plus_u(u: f64) -> f64 {
    let zm1 = zeta_minus_one_table();
    let mut sum = (1.0 - EULER_GAMMA) * u;
    let mut pow = u * u;
    let mut sign = 1.0_f64;
    for (idx, &z_val) in zm1.iter().enumerate() {
        let k = (idx + 2) as f64;
        let term = sign * (z_val / k) * pow;
        sum += term;
        if term.abs() <= 0.25 * f64::EPSILON * sum.abs() {
            break;
        }
        pow *= u;
        sign = -sign;
    }
    sum
}

/// Natural logarithm of the absolute value of the Gamma function `ln |Gamma(x)|` for real `x > 0`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x <= 0.0` or `x` is `NaN`.
pub fn ln_gamma(x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        if x.is_infinite() && x.is_sign_positive() {
            return Ok(f64::INFINITY);
        }
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    // DLMF §5.7.1: ln Gamma(x) = -ln(x) - gamma * x + O(x^2); for 0 < x < 1e-16,
    // |gamma * x / ln(x)| < 1.6e-18 << f64::EPSILON.
    if x < 1e-16 {
        return Ok(-x.ln());
    }
    if x < 0.5 {
        // Gamma(x) = Gamma(2 + x) / (x * (1 + x)); all log terms avoid cancellation.
        return Ok(ln_gamma_two_plus_u(x) - x.ln_1p() - x.ln());
    }
    if x < 1.5 {
        // Near the zero at x = 1: Gamma(x) = Gamma(2 + (x - 1)) / (1 + (x - 1)).
        let u = x - 1.0;
        return Ok(ln_gamma_two_plus_u(u) - u.ln_1p());
    }
    if x <= 2.5 {
        return Ok(ln_gamma_two_plus_u(x - 2.0));
    }
    if x < STIRLING_CUTOFF {
        // Shift DOWN into [1.5, 2.5) by multiplying factors >= 1.5 so both terms are >= 0 (no cancellation!).
        let mut z = x;
        let mut prod = 1.0_f64;
        while z > 2.5 {
            z -= 1.0;
            prod *= z;
        }
        return Ok(ln_gamma_two_plus_u(z - 2.0) + prod.ln());
    }

    Ok((x - 0.5) * x.ln() - x + HALF_LN_2PI + stirling_err(x))
}

/// Natural logarithm of `|Gamma(x)|` paired with `sign(Gamma(x))` (`+1` or `-1`) across the full
/// finite real line except non-positive integer poles `{0, -1, -2, ...}`.
///
/// Uses [`ln_gamma`] for `x > 0` and Euler's reflection formula
/// `Gamma(x) * Gamma(1 - x) = pi / sin(pi * x)` (NIST DLMF `https://dlmf.nist.gov/5.5` §5.5.E3)
/// for negative non-integers `x < 0`, avoiding intermediate `Gamma(x)` overflow and subnormal
/// `sin(pi * dist)` precision loss near poles.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is non-finite (`NaN`, `±Inf`) or a non-positive
/// integer pole (`0, -1, -2, ...`).
pub fn ln_gamma_sign(x: f64) -> Result<(f64, i8), MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x > 0.0 {
        return Ok((ln_gamma(x)?, 1));
    }
    if x.fract() == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    // DLMF §5.7.1: for -1e-16 < x < 0, ln |Gamma(x)| = -ln(|x|) - gamma * x + O(x^2);
    // |gamma * x / ln(|x|)| < 1.6e-18 << f64::EPSILON (also handles negative subnormals cleanly).
    if -x < 1e-16 {
        return Ok((-(-x).ln(), -1));
    }
    let n = x.floor();
    let sign = if (n * 0.5).fract() == 0.0 { 1_i8 } else { -1_i8 };
    let dist = (x - x.round()).abs();
    if dist == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let ln_pi_over_sin = if dist < 1e-9 {
        // For `dist < 1e-9`, `sin(pi * dist) / (pi * dist) = 1 - O(1e-18)`, so
        // `ln(pi / sin(pi * dist)) = -ln(dist)` to full binary64 precision.
        -dist.ln()
    } else {
        let sin_abs = (std::f64::consts::PI * dist).sin();
        if !sin_abs.is_finite() || sin_abs <= 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        std::f64::consts::PI.ln() - sin_abs.ln()
    };
    let lg = ln_pi_over_sin - ln_gamma(1.0 - x)?;
    Ok((lg, sign))
}

/// Exact floating-point factorial `n! = Gamma(n + 1)` for `0 <= n <= 170` (NIST DLMF
/// `https://dlmf.nist.gov/5.2` §5.2.E1), served from a double-double-accumulated table.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `n > 170` (where `n!` overflows IEEE-754 `f64`).
pub fn factorial(n: u32) -> Result<f64, MathError> {
    let Ok(idx) = usize::try_from(n) else {
        return Err(MathError::DomainError { name: "n", value: f64::from(n) });
    };
    factorial_table().get(idx).copied().ok_or(MathError::DomainError { name: "n", value: f64::from(n) })
}

/// Euler's Gamma function `Gamma(x)` supporting all real `x` except non-positive integer poles.
///
/// # Errors
/// Returns [`MathError::DomainError`] at poles `x in {0, -1, -2, ...}`, `-inf`, or `NaN`.
pub fn gamma(x: f64) -> Result<f64, MathError> {
    if x.is_nan() || (!x.is_finite() && x < 0.0) {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    // DLMF §5.7.1: Gamma(x) = 1/x - gamma + O(x); for 0 < |x| < 1e-16, relative error
    // gamma * |x| < 5.8e-17 <= 0.26 * f64::EPSILON (accurate to 53 bits, avoids reflection underflow).
    if x.abs() < 1e-16 {
        return Ok(1.0 / x);
    }
    // DLMF §5.11.3: Gamma(x) > f64::MAX for x > 171.6243769563027.
    if x > 171.624_376_956_302_7 {
        return Ok(f64::INFINITY);
    }
    if x <= 0.0 {
        if x.fract() == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        // Euler reflection: Gamma(x) = pi / (sin(pi * x) * Gamma(1 - x)).
        let sin_pix = (std::f64::consts::PI * (x - 2.0 * (0.5 * x).round())).sin();
        if sin_pix == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        let lg = ln_gamma(1.0 - x)?;
        if lg > 700.0 {
            return Ok((std::f64::consts::PI.ln() - lg - sin_pix.abs().ln()).exp().copysign(sin_pix));
        }
        return Ok(std::f64::consts::PI / (sin_pix * lg.exp()));
    }
    if x <= 171.0 && x.fract() == 0.0 {
        let n = (x as usize).saturating_sub(1);
        if let Some(&val) = factorial_table().get(n) {
            return Ok(val);
        }
    }
    Ok(ln_gamma(x)?.exp())
}

/// Natural logarithm of the Beta function `ln B(a, b) = ln Gamma(a) + ln Gamma(b) - ln Gamma(a + b)`
/// for `a > 0, b > 0`, using asymptotic Stirling corrections for large arguments to avoid cancellation.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0` or `b <= 0` or either is non-finite.
pub fn ln_beta(a: f64, b: f64) -> Result<f64, MathError> {
    if !a.is_finite() || a <= 0.0 {
        return Err(MathError::InvalidParameter { name: "a", value: a });
    }
    if !b.is_finite() || b <= 0.0 {
        return Err(MathError::InvalidParameter { name: "b", value: b });
    }
    let (small, large) = if a <= b { (a, b) } else { (b, a) };
    if small >= STIRLING_CUTOFF {
        // Both large: exact Stirling decomposition with ln_1p.
        // (small - 0.5) * ln(small / (small + large)) + (large - 0.5) * ln(large) - large * ln(small + large)
        //   = (small - 0.5) * (ln(small / large) - ln1p(small / large)) - large * ln1p(small / large) - 0.5 * ln(large).
        let sum = small + large;
        let u = small / large;
        let corr = stirling_err(small) + stirling_err(large) - stirling_err(sum);
        let main = (small - 0.5) * (u.ln() - u.ln_1p()) - large * u.ln_1p() + HALF_LN_2PI - 0.5 * large.ln();
        return Ok(main + corr);
    }
    if large >= STIRLING_CUTOFF {
        // One small, one large: ln Gamma(small) - (ln Gamma(large + small) - ln Gamma(large)).
        let lg_small = ln_gamma(small)?;
        let ratio = small * large.ln() + aln1p_minus_arg(large, small) + (small - 0.5) * (small / large).ln_1p() + stirling_err(large + small)
            - stirling_err(large);
        return Ok(lg_small - ratio);
    }
    Ok(ln_gamma(a)? + ln_gamma(b)? - ln_gamma(a + b)?)
}

/// Euler's Beta function `B(a, b)` for `a > 0, b > 0`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `a <= 0` or `b <= 0`.
pub fn beta(a: f64, b: f64) -> Result<f64, MathError> {
    Ok(ln_beta(a, b)?.exp())
}

/// Digamma (psi) function `psi(x) = d/dx ln Gamma(x)` for `x > 0` (and negative non-integers).
///
/// # Errors
/// Returns [`MathError::DomainError`] at poles `x in {0, -1, -2, ...}` or non-finite `x`.
pub fn digamma(x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    // DLMF §5.7.6: psi(x) = -1/x - gamma + O(x); for 0 < |x| < 1e-17, relative error
    // gamma * |x| < 5.8e-18 < 0.03 * f64::EPSILON.
    if x.abs() < 1e-17 {
        return Ok(-1.0 / x);
    }
    // DLMF §5.11.2: psi(x) = ln(x) - 1/(2x) - O(x^{-2}); for x > 1e16, relative error
    // 1/(2 * x * ln(x)) < 1.4e-18 << f64::EPSILON.
    if x > 1e16 {
        return Ok(x.ln());
    }
    if x <= 0.0 {
        if x.fract() == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        // Reflection: psi(1 - x) - psi(x) = pi * cot(pi * x).
        let reduced = x - (x).round();
        let tan_pix = (std::f64::consts::PI * reduced).tan();
        if tan_pix == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        return Ok(digamma(1.0 - x)? - std::f64::consts::PI / tan_pix);
    }
    let mut z = x;
    let mut shift = 0.0_f64;
    while z < STIRLING_CUTOFF {
        shift -= 1.0 / z;
        z += 1.0;
    }
    let inv_z = 1.0 / z;
    let inv_z2 = inv_z * inv_z;
    let mut poly = DIGAMMA_COEFFS[7];
    for &c in DIGAMMA_COEFFS[..7].iter().rev() {
        poly = poly.mul_add(inv_z2, c);
    }
    Ok(shift + z.ln() - 0.5 * inv_z - poly * inv_z2)
}

/// Trigamma function `psi_1(x) = d^2/dx^2 ln Gamma(x)` for all finite real `x` except non-positive
/// integer poles `{0, -1, -2, ...}`.
///
/// Evaluates `x >= 12` via the 8-term Bernoulli asymptotic expansion (NIST DLMF
/// `https://dlmf.nist.gov/5.15` §5.15.E8; Schneider 1978, Algorithm AS 121), shifts `0 < x < 12`
/// upward via the recurrence `psi_1(x) = psi_1(x + 1) + 1 / x^2` (§5.15.E5, metered by
/// [`crate::special::with_math_work_budget`]), and maps `x < 0` via the reflection identity
/// `psi_1(1 - x) + psi_1(x) = (pi / sin(pi * x))^2` (§5.15.E6).
///
/// # Errors
/// Returns [`MathError::DomainError`] at poles `x in {0, -1, -2, ...}` or non-finite `x`, or
/// [`MathError::NotConverged`] if an active math work budget is exceeded.
pub fn trigamma(x: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x <= 0.0 && x.fract() == 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    // DLMF §5.15.E1 / §5.7.6: psi_1(x) = 1/x^2 + pi^2/6 + O(x); for 0 < |x| < 1e-9, relative
    // error is (pi^2/6) * x^2 < 1.65e-18 << f64::EPSILON (handles subnormals without NaN).
    if x.abs() < 1e-9 {
        let inv_x = 1.0 / x;
        return Ok(inv_x * inv_x);
    }
    // DLMF §5.15.E8: psi_1(x) = 1/x + 1/(2x^2) + O(x^{-3}); for x > 1e17, relative error
    // 1/(2x) < 5e-18 << f64::EPSILON.
    if x > 1e17 {
        return Ok(1.0 / x);
    }
    if x < 0.0 {
        let dist = (x - x.round()).abs();
        if dist == 0.0 {
            return Err(MathError::DomainError { name: "x", value: x });
        }
        let csc_pi = if dist < 1e-9 {
            1.0 / dist
        } else {
            let sin_abs = (std::f64::consts::PI * dist).sin();
            if !sin_abs.is_finite() || sin_abs <= 0.0 {
                return Err(MathError::DomainError { name: "x", value: x });
            }
            std::f64::consts::PI / sin_abs
        };
        return Ok(csc_pi * csc_pi - trigamma(1.0 - x)?);
    }
    let mut z = x;
    let mut acc = 0.0_f64;
    while z < STIRLING_CUTOFF {
        charge_math_work_step()?;
        let inv = 1.0 / z;
        acc += inv * inv;
        z += 1.0;
    }
    let inv_z = 1.0 / z;
    let inv_z2 = inv_z * inv_z;
    let mut poly = BERNOULLI_EVEN[7];
    for &c in BERNOULLI_EVEN[..7].iter().rev() {
        poly = poly.mul_add(inv_z2, c);
    }
    Ok(acc + inv_z + 0.5 * inv_z2 + poly * inv_z * inv_z2)
}

/// Evaluates `z^m * |psi^{(m)}(z)| / m!` via the 10-term Bernoulli asymptotic expansion
/// (DLMF `https://dlmf.nist.gov/5.15` §5.15.E8) for `m >= 2` and `z >= 12 + 1.2 * m`.
fn polygamma_asymp_series(m_f: f64, z: f64) -> f64 {
    let inv_z = 1.0 / z;
    let mut sum = 1.0 / m_f + 0.5 * inv_z;
    let mut p = 0.5 * ((m_f + 1.0) * inv_z) * inv_z;
    for (idx, &b2k) in BERNOULLI_EVEN.iter().enumerate() {
        let term = b2k * p;
        sum += term;
        if term.abs() <= 0.25 * f64::EPSILON * sum.abs() {
            break;
        }
        let two_k = 2.0 * ((idx + 1) as f64);
        p *= ((m_f + two_k) / (two_k + 1.0) * inv_z) * ((m_f + two_k + 1.0) / (two_k + 2.0) * inv_z);
    }
    sum
}

/// Polygamma function `psi^{(m)}(x) = d^{m+1}/dx^{m+1} ln Gamma(x)` of integer order `m >= 0`.
///
/// - `m == 0` delegates to [`digamma`] (all finite real `x` except non-positive integers).
/// - `m == 1` delegates to [`trigamma`] (all finite real `x` except non-positive integers).
/// - `m >= 2` supports strictly positive finite `x > 0` via log-bounded overflow/underflow
///   early-outs, metered upward recurrence (DLMF §5.15.E5), and the 10-term Bernoulli asymptotic
///   expansion (DLMF `https://dlmf.nist.gov/5.15` §5.15.E8; Amos 1983, Algorithm 610).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is non-finite, at a non-positive integer pole, or
/// `x <= 0.0` when `m >= 2`, or [`MathError::NotConverged`] if an active math work budget is
/// exceeded.
pub fn polygamma(m: u32, x: f64) -> Result<f64, MathError> {
    match m {
        0 => return digamma(x),
        1 => return trigamma(x),
        _ => {}
    }
    if !x.is_finite() || x <= 0.0 {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    let sign = if m % 2 == 0 { -1.0_f64 } else { 1.0_f64 };
    let m_f = f64::from(m);
    let ln_x = x.ln();
    let ln_m_fact = ln_factorial(u64::from(m));
    let ln_mm1_fact = ln_factorial(u64::from(m - 1));
    let ln_t0 = ln_m_fact - (m_f + 1.0) * ln_x;
    let ln_int_hi = ln_mm1_fact - m_f * ln_x;
    let ln_int_lo = ln_mm1_fact - m_f * x.ln_1p();

    // Exact integral comparison bounds (valid for all m >= 2, x > 0):
    //   m!/x^{m+1} + (m-1)!/(x+1)^m < |psi^{(m)}(x)| < m!/x^{m+1} + (m-1)!/x^m.
    if ln_t0.max(ln_int_lo) > 710.0 {
        return Ok(f64::INFINITY.copysign(sign));
    }
    if ln_t0.max(ln_int_hi) + std::f64::consts::LN_2 < -746.0 {
        return Ok(0.0);
    }

    // Uniform asymptotic threshold ensuring < 1e-19 relative truncation error across all m >= 2.
    let z_min = STIRLING_CUTOFF + 1.2 * m_f;
    if x >= z_min {
        let series = polygamma_asymp_series(m_f, x);
        let abs_val = if let Some(&fact) = usize::try_from(m).ok().and_then(|idx| factorial_table().get(idx))
            && let Ok(m_i32) = i32::try_from(m)
            && let x_pow = x.powi(m_i32)
            && x_pow.is_finite()
            && x_pow >= f64::MIN_POSITIVE
        {
            (fact / x_pow) * series
        } else {
            let ln_val = ln_m_fact - m_f * ln_x + series.ln();
            if ln_val > EXP_OVERFLOW_LN { f64::INFINITY } else { ln_val.exp() }
        };
        return Ok(normalize_zero(sign * abs_val));
    }

    let mut sum_rel = 1.0_f64;
    let mut j = 1_u32;
    let mut need_asymp = true;
    while x + f64::from(j) < z_min {
        charge_math_work_step()?;
        let jf = f64::from(j);
        let term_rel = (-(m_f + 1.0) * (jf / x).ln_1p()).exp();
        sum_rel += term_rel;
        if term_rel * (1.0 + (x + jf) / m_f) <= 0.25 * f64::EPSILON * sum_rel {
            need_asymp = false;
            break;
        }
        j = j.saturating_add(1);
    }
    if need_asymp {
        let jf = f64::from(j);
        let z = x + jf;
        let series = polygamma_asymp_series(m_f, z);
        let ln_tail = ln_x - m_f * (jf / x).ln_1p() + series.ln();
        sum_rel += ln_tail.exp();
    }

    let abs_val = if let Some(&fact) = usize::try_from(m).ok().and_then(|idx| factorial_table().get(idx))
        && let Ok(mp1_i32) = i32::try_from(m.saturating_add(1))
        && let x_pow = x.powi(mp1_i32)
        && x_pow.is_finite()
        && x_pow >= f64::MIN_POSITIVE
    {
        (fact / x_pow) * sum_rel
    } else {
        let ln_val = ln_t0 + sum_rel.ln();
        if ln_val > EXP_OVERFLOW_LN { f64::INFINITY } else { ln_val.exp() }
    };
    Ok(normalize_zero(sign * abs_val))
}

/// Cancellation-free `ln(Gamma(x + n) / Gamma(x))` for strictly positive `x > 0` and `n > 0`.
fn ln_pochhammer_pos(x: f64, nf: f64) -> Result<f64, MathError> {
    if x >= STIRLING_CUTOFF {
        return Ok(nf * x.ln() + aln1p_minus_arg(x, nf) + (nf - 0.5) * (nf / x).ln_1p() + stirling_err(x + nf) - stirling_err(x));
    }
    Ok(ln_gamma(x + nf)? - ln_gamma(x)?)
}

/// Pochhammer rising factorial `(a)_n = Gamma(a + n) / Gamma(a) = a (a + 1) ... (a + n - 1)`
/// for finite real `a` and non-negative integer `n` (NIST DLMF `https://dlmf.nist.gov/5.2`
/// §5.2.E4–E5).
///
/// Uses a metered double-double product for `n <= 64`, exact zero detection when
/// `a in {0, -1, ..., -(n - 1)}`, reflection `(a)_n = (-1)^n (1 - a - n)_n` when `a + n <= 0`,
/// and cancellation-free Stirling / log-gamma evaluation with sign tracking for `n > 64`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `a` is non-finite (`NaN`, `±Inf`), or
/// [`MathError::NotConverged`] if an active math work budget is exceeded.
pub fn pochhammer(a: f64, n: u32) -> Result<f64, MathError> {
    if !a.is_finite() {
        return Err(MathError::DomainError { name: "a", value: a });
    }
    if n == 0 {
        return Ok(1.0);
    }
    if n == 1 {
        return Ok(normalize_zero(a));
    }
    let nf = f64::from(n);
    if a <= 0.0 && a.fract() == 0.0 && -a < nf {
        return Ok(0.0);
    }
    if n <= POCHHAMMER_DIRECT_MAX_N {
        let mut prod = Dd::ONE;
        let mut use_f64 = false;
        let mut prod_f64 = 1.0_f64;
        for k in 0..n {
            charge_math_work_step()?;
            let factor = a + f64::from(k);
            if !use_f64 {
                let next = prod.mul_f64(factor);
                if next.is_finite() && next.abs_hi() < 1e150 {
                    prod = next;
                    continue;
                }
                prod_f64 = prod.hi + prod.lo;
                use_f64 = true;
            }
            prod_f64 *= factor;
        }
        let val = if use_f64 { prod_f64 } else { prod.hi + prod.lo };
        return Ok(normalize_zero(val));
    }
    if a > 0.0 {
        if a == 1.0 && n <= 170 {
            return factorial(n);
        }
        let ln_val = ln_pochhammer_pos(a, nf)?;
        let val = if ln_val > EXP_OVERFLOW_LN { f64::INFINITY } else { ln_val.exp() };
        return Ok(normalize_zero(val));
    }
    if a + nf <= 0.0 {
        // Reflection (DLMF §5.2.E5): (a)_n = (-1)^n * (1 - a - n)_n with x = (-a - n) + 1 >= 1.
        let x = (-a - nf) + 1.0;
        let sign = if n % 2 == 0 { 1.0_f64 } else { -1.0_f64 };
        if x == 1.0 && n <= 170 {
            return Ok(normalize_zero(sign * factorial(n)?));
        }
        let ln_val = ln_pochhammer_pos(x, nf)?;
        let abs_val = if ln_val > EXP_OVERFLOW_LN { f64::INFINITY } else { ln_val.exp() };
        return Ok(normalize_zero(sign * abs_val));
    }
    // Straddles zero with non-integer a < 0 < a + n: use log-gamma with sign tracking.
    let (lg_an, sg_an) = ln_gamma_sign(a + nf)?;
    let (lg_a, sg_a) = ln_gamma_sign(a)?;
    let sign = f64::from(sg_an * sg_a);
    let ln_val = lg_an - lg_a;
    let abs_val = if ln_val > EXP_OVERFLOW_LN { f64::INFINITY } else { ln_val.exp() };
    Ok(normalize_zero(sign * abs_val))
}

/// Natural logarithm of `n!` for non-negative integer `n`.
#[must_use]
pub fn ln_factorial(n: u64) -> f64 {
    if n <= 1 {
        return 0.0;
    }
    if let Ok(idx) = usize::try_from(n)
        && let Some(&cached) = ln_factorial_table().get(idx)
    {
        return cached;
    }
    let z = (n as f64) + 1.0;
    (z - 0.5) * z.ln() - z + HALF_LN_2PI + stirling_err(z)
}

/// Natural logarithm of binomial coefficient `ln C(n, k)` for `0 <= k <= n`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `k > n`.
pub fn ln_choose(n: u64, k: u64) -> Result<f64, MathError> {
    if k > n {
        return Err(MathError::DomainError { name: "k", value: k as f64 });
    }
    let k_sym = k.min(n - k);
    if k_sym == 0 {
        return Ok(0.0);
    }
    if n < 171 {
        return Ok(ln_factorial(n) - ln_factorial(k_sym) - ln_factorial(n - k_sym));
    }
    // Loader deviance formulation for large n avoids subtracting O(n ln n) terms.
    let nf = n as f64;
    let kf = k_sym as f64;
    let m = n - k_sym;
    let mf = m as f64;
    if k_sym < 32 {
        let mut acc = 0.0_f64;
        for i in 0..k_sym {
            acc += ((n - i) as f64).ln() - ((i + 1) as f64).ln();
        }
        return Ok(acc);
    }
    // Because ln(r!) = ln(r * Gamma(r)) = (r + 0.5) * ln(r) - r + 0.5 * ln(2 pi) + stirling_err(r),
    // Loader's decomposition at (n, k, m = n - k) evaluates stirling_err at (nf, kf, mf), not +1.
    let corr = stirling_err(nf) - stirling_err(kf) - stirling_err(mf);
    let main = -HALF_LN_2PI + 0.5 * (nf / (kf * mf)).ln() - kf * (kf / nf).ln() - mf * (-kf / nf).ln_1p();
    Ok(main + corr)
}

#[cfg(test)]
#[path = "gamma_tests.rs"]
mod tests;

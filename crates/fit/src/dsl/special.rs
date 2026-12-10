//! Thin DSL special-function wrappers delegating Bessel and hypergeometric kernels to
//! `curvebook_math::special::*` (metered by `with_math_work_budget` in the VM).
//!
//! References:
//! - Abramowitz, M. & Stegun, I. A. (eds.) (1964). *Handbook of Mathematical Functions with Formulas,
//!   Graphs, and Mathematical Tables* (§§6.1.6, 6.1.17, 26.5.24). National Bureau of Standards.
//! - Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions* (NIST Digital
//!   Library of Mathematical Functions, <https://dlmf.nist.gov/>, §§5.5, 8.17, 10, 13, 15).
//!   Cambridge University Press.

use curvebook_math::special::{bessel_i, bessel_j, bessel_k, bessel_y, confluent_u, hyp1f1, hyp2f1, ln_gamma, reg_beta};

use crate::dsl::limits::MAX_BESSEL_ORDER;

/// Parse a DSL Bessel order argument, rounding finite values and enforcing `|n| <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn parse_bessel_order(v: f64) -> Option<i32> {
    if !v.is_finite() {
        return None;
    }
    let rounded = v.round();
    if rounded.abs() > f64::from(MAX_BESSEL_ORDER) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(rounded as i32)
}

/// DSL wrapper for `J_n(x)` enforcing `|n| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_j(n: i32, x: f64) -> Option<f64> {
    if n.unsigned_abs() > MAX_BESSEL_ORDER as u32 {
        return None;
    }
    bessel_j(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `Y_n(x)` enforcing `|n| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_y(n: i32, x: f64) -> Option<f64> {
    if n.unsigned_abs() > MAX_BESSEL_ORDER as u32 {
        return None;
    }
    bessel_y(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `I_n(x)` enforcing `|n| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_i(n: i32, x: f64) -> Option<f64> {
    if n.unsigned_abs() > MAX_BESSEL_ORDER as u32 {
        return None;
    }
    bessel_i(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `K_n(x)` enforcing `|n| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_k(n: i32, x: f64) -> Option<f64> {
    if n.unsigned_abs() > MAX_BESSEL_ORDER as u32 {
        return None;
    }
    bessel_k(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Kummer's confluent hypergeometric `1F1(a; b; z)` enforcing finite output.
pub(in crate::dsl) fn dsl_hyp1f1(a: f64, b: f64, z: f64) -> Option<f64> {
    hyp1f1(a, b, z).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Gauss hypergeometric `2F1(a, b; c; z)` enforcing the strict DSL domain `z < 1`
/// and finite output.
pub(in crate::dsl) fn dsl_hyp2f1(a: f64, b: f64, c: f64, z: f64) -> Option<f64> {
    if !z.is_finite() || z >= 1.0 {
        return None;
    }
    hyp2f1(a, b, c, z).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Tricomi's confluent hypergeometric `U(a, b, z)` enforcing the strict DSL domain
/// `z > 0` and finite output.
pub(in crate::dsl) fn dsl_confluent_u(a: f64, b: f64, z: f64) -> Option<f64> {
    if !z.is_finite() || z <= 0.0 {
        return None;
    }
    confluent_u(a, b, z).ok().filter(|v| v.is_finite())
}

/// Natural logarithm of `|Gamma(x)|` over all real `x` except non-positive integers `{0, -1, -2, ...}`.
///
/// Uses `curvebook_math::special::ln_gamma(x)` for `x > 0` and Euler's reflection formula
/// `ln |Gamma(x)| = ln(pi) - ln(|sin(pi * x)|) - ln Gamma(1 - x)` for negative non-integers `x < 0`
/// (Abramowitz & Stegun 1964 §6.1.17; NIST DLMF §5.5.3).
pub(in crate::dsl) fn ln_gamma_abs(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    if x > 0.0 {
        return ln_gamma(x).ok();
    }
    let dist = (x - x.round()).abs();
    if dist == 0.0 {
        return None;
    }
    let sin_pi = (core::f64::consts::PI * dist).sin();
    if !sin_pi.is_finite() || sin_pi <= 0.0 {
        return None;
    }
    let lg_1mx = ln_gamma(1.0 - x).ok()?;
    let val = core::f64::consts::PI.ln() - sin_pi.ln() - lg_1mx;
    val.is_finite().then_some(val)
}

/// Factorial `n!` for non-negative integers `n` (`0 <= n <= 170`).
///
/// Reference: Abramowitz & Stegun (1964) §6.1.6.
pub(in crate::dsl) fn factorial_f64(x: f64) -> Option<f64> {
    if !x.is_finite() || x < 0.0 {
        return None;
    }
    let r = x.round();
    if (x - r).abs() > 1e-12 || r > 170.0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = r as u32;
    let mut acc = 1.0_f64;
    for k in 2..=n {
        acc *= f64::from(k);
    }
    acc.is_finite().then_some(acc)
}

/// Binomial upper cumulative tail `P(X >= ceil(k)) = sum_{j = ceil(k)}^{n} C(n, j) p^j (1 - p)^{n - j}`.
///
/// Evaluated via the exact regularized incomplete beta identity `I_p(j0, n - j0 + 1)`
/// (Abramowitz & Stegun 1964 §26.5.24; DLMF §8.17.5).
pub(in crate::dsl) fn binomial_upper_tail(k: f64, n: f64, p: f64) -> Option<f64> {
    if !k.is_finite() || !n.is_finite() || !p.is_finite() {
        return None;
    }
    if !(0.0..=1.0).contains(&p) || n < 0.0 || n > 1e15 {
        return None;
    }
    let n_int = n.round();
    if (n - n_int).abs() > 1e-12 {
        return None;
    }
    let j0 = k.ceil();
    if j0 <= 0.0 {
        return Some(1.0);
    }
    if j0 > n_int {
        return Some(0.0);
    }
    reg_beta(p, j0, n_int - j0 + 1.0).ok()
}

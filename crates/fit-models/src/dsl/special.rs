//! Thin DSL special-function wrappers delegating DLMF special-function kernels to
//! `curvebook_math::special::*` (metered by `with_math_work_budget` in the VM).
//!
//! References:
//! - Abramowitz, M. & Stegun, I. A. (eds.) (1964). *Handbook of Mathematical Functions with Formulas,
//!   Graphs, and Mathematical Tables* (§§6.1.6, 6.1.17, 26.5.24). National Bureau of Standards.
//! - Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions* (NIST Digital
//!   Library of Mathematical Functions, <https://dlmf.nist.gov/>, §§4.13, 5, 6, 7, 8.17, 8.19, 10,
//!   13, 15, 18). Cambridge University Press.

use curvebook_math::special::{
    bessel_i, bessel_i_nu, bessel_i_nu_scaled, bessel_j, bessel_j_nu, bessel_k, bessel_k_nu, bessel_k_nu_scaled, bessel_y, bessel_y_nu, chebyshev_t,
    chebyshev_u, clenshaw_chebyshev, confluent_u, cosine_integral, dawson, erf_inv, erfc_inv, erfcx, erfi, expint_e1, expint_e1_scaled, expint_ei,
    expint_en, expint_en_scaled, factorial, faddeeva_w, hermite_h, hermite_he, hyp1f1, hyp2f1, laguerre_l, lambert_w0, lambert_w0_branch_offset,
    lambert_wm1, lambert_wm1_branch_offset, legendre_p, legendre_p_and_deriv, ln_beta, ln_choose, ln_factorial, ln_gamma_sign, pochhammer, polygamma,
    reg_beta, sine_integral, spherical_bessel_i, spherical_bessel_j, spherical_bessel_k, spherical_bessel_y, trigamma, voigt_profile,
};

use crate::dsl::limits::{MAX_BESSEL_ORDER, MAX_DSL_INT_ORDER, MAX_DSL_U64_ARG, MAX_POLYGAMMA_ORDER};

/// Parse a non-negative integer DSL order argument into `u32`, rejecting non-finite, negative,
/// fractional (`|v - v.round()| > 1e-12`), or out-of-range (`> max`) values.
pub(in crate::dsl) fn parse_nonneg_u32_order(v: f64, max: u32) -> Option<u32> {
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    let rounded = v.round();
    if (v - rounded).abs() > 1e-12 || rounded > f64::from(max) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(rounded as u32)
}

/// Parse a non-negative exact-integer DSL argument into `u64`, rejecting non-finite, negative,
/// fractional (`|v - v.round()| > 1e-12`), or out-of-range (`> MAX_DSL_U64_ARG = 1e15`) values.
pub(in crate::dsl) fn parse_nonneg_u64_exact(v: f64) -> Option<u64> {
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    let rounded = v.round();
    if (v - rounded).abs() > 1e-12 || rounded > MAX_DSL_U64_ARG as f64 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(rounded as u64)
}

fn validate_bessel_real_order(nu: f64) -> Option<f64> {
    if !nu.is_finite() || nu.abs() > f64::from(MAX_BESSEL_ORDER) {
        return None;
    }
    Some(nu)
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

/// DSL wrapper for real-order `J_nu(x)` enforcing `|nu| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_j_nu(nu: f64, x: f64) -> Option<f64> {
    bessel_j_nu(validate_bessel_real_order(nu)?, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for real-order `Y_nu(x)` enforcing `|nu| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_y_nu(nu: f64, x: f64) -> Option<f64> {
    bessel_y_nu(validate_bessel_real_order(nu)?, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for real-order `I_nu(x)` enforcing `|nu| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_i_nu(nu: f64, x: f64) -> Option<f64> {
    bessel_i_nu(validate_bessel_real_order(nu)?, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for real-order `K_nu(x)` enforcing `|nu| <= MAX_BESSEL_ORDER` and finite output.
pub(in crate::dsl) fn dsl_bessel_k_nu(nu: f64, x: f64) -> Option<f64> {
    bessel_k_nu(validate_bessel_real_order(nu)?, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for exponentially scaled `exp(-|x|) * I_nu(x)` enforcing `|nu| <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn dsl_bessel_i_nu_scaled(nu: f64, x: f64) -> Option<f64> {
    bessel_i_nu_scaled(validate_bessel_real_order(nu)?, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for exponentially scaled `exp(x) * K_nu(x)` enforcing `|nu| <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn dsl_bessel_k_nu_scaled(nu: f64, x: f64) -> Option<f64> {
    bessel_k_nu_scaled(validate_bessel_real_order(nu)?, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for spherical Bessel `j_n(x)` enforcing `0 <= n <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn dsl_sph_bessel_j(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_BESSEL_ORDER as u32)?;
    spherical_bessel_j(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for spherical Bessel `y_n(x)` enforcing `0 <= n <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn dsl_sph_bessel_y(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_BESSEL_ORDER as u32)?;
    spherical_bessel_y(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for modified spherical Bessel `i_n(x)` enforcing `0 <= n <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn dsl_sph_bessel_i(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_BESSEL_ORDER as u32)?;
    spherical_bessel_i(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for modified spherical Bessel `k_n(x)` enforcing `0 <= n <= MAX_BESSEL_ORDER`.
pub(in crate::dsl) fn dsl_sph_bessel_k(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_BESSEL_ORDER as u32)?;
    spherical_bessel_k(n, x).ok().filter(|v| v.is_finite())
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
/// Delegates to [`curvebook_math::special::ln_gamma_sign`] (NIST DLMF §5.5.E3).
pub(in crate::dsl) fn ln_gamma_abs(x: f64) -> Option<f64> {
    ln_gamma_sign(x).ok().map(|(lg, _)| lg).filter(|v| v.is_finite())
}

/// DSL wrapper for `trigamma(x)` (`psi_1(x)`, DLMF §5.15).
pub(in crate::dsl) fn dsl_trigamma(x: f64) -> Option<f64> {
    trigamma(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `polygamma(m, x)` (`psi^(m)(x)`, DLMF §5.15) enforcing `0 <= m <= MAX_POLYGAMMA_ORDER`.
pub(in crate::dsl) fn dsl_polygamma(m: f64, x: f64) -> Option<f64> {
    let m = parse_nonneg_u32_order(m, MAX_POLYGAMMA_ORDER)?;
    polygamma(m, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Pochhammer `(a)_n` (DLMF §5.2) enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_pochhammer(a: f64, n: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    pochhammer(a, n).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `ln B(a, b)` (DLMF §5.12).
pub(in crate::dsl) fn dsl_ln_beta(a: f64, b: f64) -> Option<f64> {
    ln_beta(a, b).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `ln(n!)` for exact non-negative integers `n <= 1e15`.
pub(in crate::dsl) fn dsl_ln_factorial(n: f64) -> Option<f64> {
    let n = parse_nonneg_u64_exact(n)?;
    let val = ln_factorial(n);
    val.is_finite().then_some(val)
}

/// DSL wrapper for `ln C(n, k)` for exact non-negative integers `0 <= k <= n <= 1e15`.
pub(in crate::dsl) fn dsl_ln_choose(n: f64, k: f64) -> Option<f64> {
    let n = parse_nonneg_u64_exact(n)?;
    let k = parse_nonneg_u64_exact(k)?;
    ln_choose(n, k).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `erfcx(x) = exp(x^2) * erfc(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_erfcx(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    let val = erfcx(x);
    val.is_finite().then_some(val)
}

/// DSL wrapper for `erf_inv(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_erf_inv(x: f64) -> Option<f64> {
    erf_inv(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `erfc_inv(q)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_erfc_inv(q: f64) -> Option<f64> {
    erfc_inv(q).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `erfi(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_erfi(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    erfi(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Dawson's integral `F(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_dawson(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    let val = dawson(x);
    val.is_finite().then_some(val)
}

/// DSL wrapper for normalized Voigt profile `V(x; sigma, gamma)` (DLMF §7.19).
pub(in crate::dsl) fn dsl_voigt(x: f64, sigma: f64, gamma: f64) -> Option<f64> {
    voigt_profile(x, sigma, gamma).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for `Re w(x + i*y)` (DLMF §7.2).
pub(in crate::dsl) fn dsl_faddeeva_re(x: f64, y: f64) -> Option<f64> {
    faddeeva_w(x, y).ok().map(|(re, _)| re).filter(|v| v.is_finite())
}

/// DSL wrapper for `Im w(x + i*y)` (DLMF §7.2).
pub(in crate::dsl) fn dsl_faddeeva_im(x: f64, y: f64) -> Option<f64> {
    faddeeva_w(x, y).ok().map(|(_, im)| im).filter(|v| v.is_finite())
}

/// DSL wrapper for Lambert W principal branch `W_0(x)` (DLMF §4.13).
pub(in crate::dsl) fn dsl_lambert_w0(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    lambert_w0(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Lambert W lower branch `W_{-1}(x)` (DLMF §4.13).
pub(in crate::dsl) fn dsl_lambert_wm1(x: f64) -> Option<f64> {
    lambert_wm1(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for branch-offset Lambert W principal branch `W_0(-1/e + delta)` (DLMF §4.13).
pub(in crate::dsl) fn dsl_lambert_w0_offset(delta: f64) -> Option<f64> {
    if !delta.is_finite() {
        return None;
    }
    lambert_w0_branch_offset(delta).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for branch-offset Lambert W lower branch `W_{-1}(-1/e + delta)` (DLMF §4.13).
pub(in crate::dsl) fn dsl_lambert_wm1_offset(delta: f64) -> Option<f64> {
    lambert_wm1_branch_offset(delta).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for exponential integral `E_1(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_expint_e1(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    expint_e1(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for scaled exponential integral `exp(x) * E_1(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_expint_e1_scaled(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    expint_e1_scaled(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Cauchy principal-value exponential integral `Ei(x)`.
pub(in crate::dsl) fn dsl_expint_ei(x: f64) -> Option<f64> {
    expint_ei(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for generalized exponential integral `E_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_expint_en(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    if !x.is_finite() {
        return None;
    }
    expint_en(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for scaled generalized exponential integral `exp(x) * E_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_expint_en_scaled(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    if !x.is_finite() {
        return None;
    }
    expint_en_scaled(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for sine integral `Si(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_sine_integral(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    sine_integral(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for cosine integral `Ci(x)` rejecting non-finite inputs/outputs.
pub(in crate::dsl) fn dsl_cosine_integral(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    cosine_integral(x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Legendre polynomial `P_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_legendre_p(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    legendre_p(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Legendre polynomial derivative `P_n'(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_legendre_p_deriv(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    legendre_p_and_deriv(n, x).ok().map(|(_, d)| d).filter(|v| v.is_finite())
}

/// DSL wrapper for Chebyshev polynomial `T_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_chebyshev_t(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    chebyshev_t(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Chebyshev polynomial `U_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_chebyshev_u(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    chebyshev_u(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for Clenshaw Chebyshev series `clenshaw_chebyshev(x, c0, ...)`.
pub(in crate::dsl) fn dsl_clenshaw_chebyshev(args: &[f64]) -> Option<f64> {
    let (&x, coeffs) = args.split_first()?;
    if coeffs.is_empty() || !x.is_finite() || !coeffs.iter().all(|v| v.is_finite()) {
        return None;
    }
    let val = clenshaw_chebyshev(coeffs, x);
    val.is_finite().then_some(val)
}

/// DSL wrapper for Laguerre `L_n(x)` (2 args, `alpha = 0`) and generalized Laguerre
/// `L_n^(alpha)(x)` (3 args) enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_laguerre_l(args: &[f64]) -> Option<f64> {
    let (n_f, alpha, x) = match args {
        [n_f, x] => (*n_f, 0.0, *x),
        [n_f, alpha, x] => (*n_f, *alpha, *x),
        _ => return None,
    };
    let n = parse_nonneg_u32_order(n_f, MAX_DSL_INT_ORDER)?;
    laguerre_l(n, alpha, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for physicist's Hermite polynomial `H_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_hermite_h(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    hermite_h(n, x).ok().filter(|v| v.is_finite())
}

/// DSL wrapper for probabilist's Hermite polynomial `He_n(x)` enforcing `0 <= n <= MAX_DSL_INT_ORDER`.
pub(in crate::dsl) fn dsl_hermite_he(n: f64, x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(n, MAX_DSL_INT_ORDER)?;
    hermite_he(n, x).ok().filter(|v| v.is_finite())
}

/// Factorial `n!` for non-negative integers `n` (`0 <= n <= 170`).
///
/// Delegates to [`curvebook_math::special::factorial`] (NIST DLMF §5.2.E1; Abramowitz & Stegun 1964 §6.1.6).
pub(in crate::dsl) fn factorial_f64(x: f64) -> Option<f64> {
    let n = parse_nonneg_u32_order(x, 170)?;
    factorial(n).ok().filter(|v| v.is_finite())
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

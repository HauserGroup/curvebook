//! DLMF special-function dispatch, order validation, DoS bounds, and work-budget metering
//! for calculated-variable formulas (`crates/math/src/special/`).

use std::rc::Rc;

use curvebook_math::special;
use curvebook_transform_core::TransformError;

use super::context::{FormulaContext, FormulaValue};
use super::eval::{EvalRuntime, eval_column_expr_shared_with_runtime};
use crate::parser::Expr;

/// Maximum absolute Bessel order `|nu|` (and spherical Bessel integer order `n`) accepted by
/// Transform Formula functions so per-row recurrence cost stays bounded on large tables.
pub(super) const MAX_FORMULA_BESSEL_ORDER: u32 = 1_000;

/// Maximum polygamma derivative order `m` accepted by `polygamma(m, x)`.
pub(super) const MAX_POLYGAMMA_ORDER: u32 = 1_000;

/// Maximum integer order `n` accepted by Pochhammer, exponential-integral `E_n`, and
/// classical orthogonal polynomial formula functions.
pub(super) const MAX_FORMULA_INT_ORDER: u32 = 10_000;

/// Maximum exact non-negative integer argument accepted by `lnfact` and `lnchoose` (`1e15 < 2^53`).
pub(super) const MAX_EXACT_U64_ARG: f64 = 1e15;

const INT_ORDER_TOL: f64 = 1e-12;

fn parse_nonneg_u32_order(v: f64, max: u32) -> Option<u32> {
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    let rounded = v.round();
    if (v - rounded).abs() > INT_ORDER_TOL || rounded > f64::from(max) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(rounded as u32)
}

fn parse_nonneg_u64_exact(v: f64) -> Option<u64> {
    if !v.is_finite() || v < 0.0 || v > MAX_EXACT_U64_ARG {
        return None;
    }
    let rounded = v.round();
    if (v - rounded).abs() > INT_ORDER_TOL || rounded > MAX_EXACT_U64_ARG {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(rounded as u64)
}

fn check_real_bessel_order(nu: f64) -> Option<f64> {
    if nu.is_finite() && nu.abs() <= f64::from(MAX_FORMULA_BESSEL_ORDER) { Some(nu) } else { None }
}

/// Returns `true` when `lower` is a DLMF / iterative special function that must run row-by-row
/// inside [`special::with_math_work_budget`] with per-row cancellation checks.
pub(super) fn is_metered_special_fn(lower: &str) -> bool {
    matches!(
        lower,
        // Existing metered special functions
        "ibeta"
            | "igamma"
            | "igammac"
            | "hypgeometricm"
            | "hyp1f1"
            | "hypgeometricu"
            | "confluent_u"
            | "hypgeometricf"
            | "hyp2f1"
            // Ch. 5 Gamma / Polygamma / Combinatorial
            | "trigamma"
            | "polygamma"
            | "pochhammer"
            | "lnbeta"
            | "betaln"
            | "lnfact"
            | "lnfactorial"
            | "factln"
            | "lnchoose"
            // Ch. 7 Error / Faddeeva / Voigt / Dawson
            | "erfcx"
            | "erfinv"
            | "erf_inv"
            | "erfcinv"
            | "erfc_inv"
            | "erfi"
            | "dawson"
            | "voigt"
            | "voigt_profile"
            | "faddeeva_re"
            | "faddeeva_im"
            // §4.13 Lambert W
            | "lambertw"
            | "lambertw0"
            | "lambert_w0"
            | "lambertwm1"
            | "lambert_wm1"
            | "lambertw0_offset"
            | "lambert_w0_branch_offset"
            | "lambertwm1_offset"
            | "lambert_wm1_branch_offset"
            // Ch. 6 & §8.19 Exponential & Trigonometric Integrals
            | "expint_e1"
            | "e1"
            | "expint_e1_scaled"
            | "e1x"
            | "expint_ei"
            | "ei"
            | "expint_en"
            | "expint"
            | "expint_en_scaled"
            | "si"
            | "sine_integral"
            | "ci"
            | "cosine_integral"
            // Ch. 10 Bessel (real-order, scaled, spherical)
            | "besselj"
            | "besselj_nu"
            | "bessely"
            | "bessely_nu"
            | "besseli"
            | "besseli_nu"
            | "besselk"
            | "besselk_nu"
            | "besselix"
            | "besseli_scaled"
            | "besseli_nu_scaled"
            | "besselkx"
            | "besselk_scaled"
            | "besselk_nu_scaled"
            | "sph_besselj"
            | "spherical_bessel_j"
            | "sph_bessely"
            | "spherical_bessel_y"
            | "sph_besseli"
            | "spherical_bessel_i"
            | "sph_besselk"
            | "spherical_bessel_k"
            // Ch. 18 Orthogonal Polynomials
            | "legendre_p"
            | "legendre_p_deriv"
            | "chebyshev_t"
            | "chebyshev_u"
            | "laguerre_l"
            | "hermite_h"
            | "hermite_he"
    )
}

/// Validate arity if `lower` is a special function owned by this module.
/// Returns `None` if `lower` is not handled here.
pub(super) fn validate_special_arity(lower: &str, argc: usize) -> Option<Result<(), TransformError>> {
    let expected: &'static str = match lower {
        "trigamma"
        | "lnfact"
        | "lnfactorial"
        | "factln"
        | "erfcx"
        | "erfinv"
        | "erf_inv"
        | "erfcinv"
        | "erfc_inv"
        | "erfi"
        | "dawson"
        | "lambertw"
        | "lambertw0"
        | "lambert_w0"
        | "lambertwm1"
        | "lambert_wm1"
        | "lambertw0_offset"
        | "lambert_w0_branch_offset"
        | "lambertwm1_offset"
        | "lambert_wm1_branch_offset"
        | "expint_e1"
        | "e1"
        | "expint_e1_scaled"
        | "e1x"
        | "expint_ei"
        | "ei"
        | "si"
        | "sine_integral"
        | "ci"
        | "cosine_integral" => {
            if argc == 1 {
                return Some(Ok(()));
            }
            "1"
        }
        "igamma" | "igammac" | "beta" | "polygamma" | "pochhammer" | "lnbeta" | "betaln" | "lnchoose" | "faddeeva_re" | "faddeeva_im"
        | "expint_en" | "expint" | "expint_en_scaled" | "besselj" | "besselj_nu" | "bessely" | "bessely_nu" | "besseli" | "besseli_nu"
        | "besselk" | "besselk_nu" | "besselix" | "besseli_scaled" | "besseli_nu_scaled" | "besselkx" | "besselk_scaled" | "besselk_nu_scaled"
        | "sph_besselj" | "spherical_bessel_j" | "sph_bessely" | "spherical_bessel_y" | "sph_besseli" | "spherical_bessel_i" | "sph_besselk"
        | "spherical_bessel_k" | "legendre_p" | "legendre_p_deriv" | "chebyshev_t" | "chebyshev_u" | "hermite_h" | "hermite_he" => {
            if argc == 2 {
                return Some(Ok(()));
            }
            "2"
        }
        "laguerre_l" => {
            if argc == 2 || argc == 3 {
                return Some(Ok(()));
            }
            "2 or 3"
        }
        "ibeta" | "hypgeometricm" | "hyp1f1" | "hypgeometricu" | "confluent_u" | "voigt" | "voigt_profile" => {
            if argc == 3 {
                return Some(Ok(()));
            }
            "3"
        }
        "hypgeometricf" | "hyp2f1" => {
            if argc == 4 {
                return Some(Ok(()));
            }
            "4"
        }
        "clenshaw_chebyshev" => {
            if argc >= 2 {
                return Some(Ok(()));
            }
            "at least 2"
        }
        _ => return None,
    };
    Some(Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: expected.to_owned(), actual: argc }))
}

/// Evaluate variadic `clenshaw_chebyshev(x, c0, ...)` across all rows with work-budget metering
/// and per-row cancellation polling.
pub(super) fn eval_clenshaw_chebyshev(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let evaled: Vec<Rc<Vec<FormulaValue>>> = args.iter().map(|a| eval_column_expr_shared_with_runtime(a, ctx, rt)).collect::<Result<_, _>>()?;
    let Some((x_col, coeff_cols)) = evaled.split_first() else {
        return Ok(vec![FormulaValue::Missing; n]);
    };
    let coeff_cost = coeff_cols.len().max(1);
    let mut coeffs = Vec::with_capacity(coeff_cols.len());
    let mut out = Vec::with_capacity(n);
    for row in 0..n {
        rt.check_cancelled()?;
        let remaining = rt.remaining_ops();
        if remaining == 0 {
            return Err(TransformError::FormulaWorkLimitExceeded { ops: rt.budget.ops_used().saturating_add(1), limit: rt.budget.max_row_ops });
        }
        let Some(x) = x_col.get(row).and_then(FormulaValue::as_finite_f64) else {
            rt.charge_ops(1)?;
            out.push(FormulaValue::Missing);
            continue;
        };
        coeffs.clear();
        let mut all_finite = true;
        for col in coeff_cols {
            if let Some(c) = col.get(row).and_then(FormulaValue::as_finite_f64) {
                coeffs.push(c);
            } else {
                all_finite = false;
                break;
            }
        }
        if !all_finite {
            rt.charge_ops(1)?;
            out.push(FormulaValue::Missing);
            continue;
        }
        let (val, work, exceeded) = special::with_math_work_budget(remaining, || special::clenshaw_chebyshev(&coeffs, x));
        let charged = if exceeded { remaining.saturating_add(1) } else { work.max(coeff_cost) };
        rt.charge_ops(charged)?;
        out.push(FormulaValue::from_f64(val));
    }
    Ok(out)
}

pub(super) fn eval_special_unary(lower: &str, x: f64) -> Option<f64> {
    let val = match lower {
        "trigamma" => special::trigamma(x).unwrap_or(f64::NAN),
        "lnfact" | "lnfactorial" | "factln" => parse_nonneg_u64_exact(x).map_or(f64::NAN, special::ln_factorial),
        "erfcx" => special::erfcx(x),
        "erfinv" | "erf_inv" => special::erf_inv(x).unwrap_or(f64::NAN),
        "erfcinv" | "erfc_inv" => special::erfc_inv(x).unwrap_or(f64::NAN),
        "erfi" => special::erfi(x).unwrap_or(f64::NAN),
        "dawson" => special::dawson(x),
        "lambertw" | "lambertw0" | "lambert_w0" => special::lambert_w0(x).unwrap_or(f64::NAN),
        "lambertwm1" | "lambert_wm1" => special::lambert_wm1(x).unwrap_or(f64::NAN),
        "lambertw0_offset" | "lambert_w0_branch_offset" => special::lambert_w0_branch_offset(x).unwrap_or(f64::NAN),
        "lambertwm1_offset" | "lambert_wm1_branch_offset" => special::lambert_wm1_branch_offset(x).unwrap_or(f64::NAN),
        "expint_e1" | "e1" => special::expint_e1(x).unwrap_or(f64::NAN),
        "expint_e1_scaled" | "e1x" => special::expint_e1_scaled(x).unwrap_or(f64::NAN),
        "expint_ei" | "ei" => special::expint_ei(x).unwrap_or(f64::NAN),
        "si" | "sine_integral" => special::sine_integral(x).unwrap_or(f64::NAN),
        "ci" | "cosine_integral" => special::cosine_integral(x).unwrap_or(f64::NAN),
        _ => return None,
    };
    Some(val)
}

pub(super) fn eval_special_binary(lower: &str, x: f64, y: f64) -> Option<f64> {
    let val = match lower {
        "igamma" => special::igamma(x, y).unwrap_or(f64::NAN),
        "igammac" => special::igammac(x, y).unwrap_or(f64::NAN),
        "beta" => special::beta(x, y).unwrap_or(f64::NAN),
        "polygamma" => parse_nonneg_u32_order(x, MAX_POLYGAMMA_ORDER).and_then(|m| special::polygamma(m, y).ok()).unwrap_or(f64::NAN),
        "pochhammer" => parse_nonneg_u32_order(y, MAX_FORMULA_INT_ORDER).and_then(|n| special::pochhammer(x, n).ok()).unwrap_or(f64::NAN),
        "lnbeta" | "betaln" => special::ln_beta(x, y).unwrap_or(f64::NAN),
        "lnchoose" => parse_nonneg_u64_exact(x).zip(parse_nonneg_u64_exact(y)).and_then(|(n, k)| special::ln_choose(n, k).ok()).unwrap_or(f64::NAN),
        "faddeeva_re" => special::faddeeva_w(x, y).map_or(f64::NAN, |(re, _)| re),
        "faddeeva_im" => special::faddeeva_w(x, y).map_or(f64::NAN, |(_, im)| im),
        "expint_en" | "expint" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::expint_en(n, y).ok()).unwrap_or(f64::NAN),
        "expint_en_scaled" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::expint_en_scaled(n, y).ok()).unwrap_or(f64::NAN),
        "besselj" | "besselj_nu" => check_real_bessel_order(x).and_then(|nu| special::bessel_j_nu(nu, y).ok()).unwrap_or(f64::NAN),
        "bessely" | "bessely_nu" => check_real_bessel_order(x).and_then(|nu| special::bessel_y_nu(nu, y).ok()).unwrap_or(f64::NAN),
        "besseli" | "besseli_nu" => check_real_bessel_order(x).and_then(|nu| special::bessel_i_nu(nu, y).ok()).unwrap_or(f64::NAN),
        "besselk" | "besselk_nu" => check_real_bessel_order(x).and_then(|nu| special::bessel_k_nu(nu, y).ok()).unwrap_or(f64::NAN),
        "besselix" | "besseli_scaled" | "besseli_nu_scaled" => {
            check_real_bessel_order(x).and_then(|nu| special::bessel_i_nu_scaled(nu, y).ok()).unwrap_or(f64::NAN)
        }
        "besselkx" | "besselk_scaled" | "besselk_nu_scaled" => {
            check_real_bessel_order(x).and_then(|nu| special::bessel_k_nu_scaled(nu, y).ok()).unwrap_or(f64::NAN)
        }
        "sph_besselj" | "spherical_bessel_j" => {
            parse_nonneg_u32_order(x, MAX_FORMULA_BESSEL_ORDER).and_then(|n| special::spherical_bessel_j(n, y).ok()).unwrap_or(f64::NAN)
        }
        "sph_bessely" | "spherical_bessel_y" => {
            parse_nonneg_u32_order(x, MAX_FORMULA_BESSEL_ORDER).and_then(|n| special::spherical_bessel_y(n, y).ok()).unwrap_or(f64::NAN)
        }
        "sph_besseli" | "spherical_bessel_i" => {
            parse_nonneg_u32_order(x, MAX_FORMULA_BESSEL_ORDER).and_then(|n| special::spherical_bessel_i(n, y).ok()).unwrap_or(f64::NAN)
        }
        "sph_besselk" | "spherical_bessel_k" => {
            parse_nonneg_u32_order(x, MAX_FORMULA_BESSEL_ORDER).and_then(|n| special::spherical_bessel_k(n, y).ok()).unwrap_or(f64::NAN)
        }
        "legendre_p" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::legendre_p(n, y).ok()).unwrap_or(f64::NAN),
        "legendre_p_deriv" => {
            parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::legendre_p_and_deriv(n, y).ok()).map_or(f64::NAN, |(_, dp)| dp)
        }
        "chebyshev_t" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::chebyshev_t(n, y).ok()).unwrap_or(f64::NAN),
        "chebyshev_u" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::chebyshev_u(n, y).ok()).unwrap_or(f64::NAN),
        "laguerre_l" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::laguerre_l(n, 0.0, y).ok()).unwrap_or(f64::NAN),
        "hermite_h" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::hermite_h(n, y).ok()).unwrap_or(f64::NAN),
        "hermite_he" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::hermite_he(n, y).ok()).unwrap_or(f64::NAN),
        _ => return None,
    };
    Some(val)
}

pub(super) fn eval_special_ternary(lower: &str, x: f64, y: f64, z: f64) -> Option<f64> {
    let val = match lower {
        // Formula order is `ibeta(a, b, x)` = I_x(a, b); `curvebook_math::special::ibeta` takes `(x, a, b)`.
        "ibeta" => special::ibeta(z, x, y).unwrap_or(f64::NAN),
        "hypgeometricm" | "hyp1f1" => special::hyp1f1(x, y, z).unwrap_or(f64::NAN),
        "hypgeometricu" | "confluent_u" => special::confluent_u(x, y, z).unwrap_or(f64::NAN),
        "voigt" | "voigt_profile" => special::voigt_profile(x, y, z).unwrap_or(f64::NAN),
        "laguerre_l" => parse_nonneg_u32_order(x, MAX_FORMULA_INT_ORDER).and_then(|n| special::laguerre_l(n, y, z).ok()).unwrap_or(f64::NAN),
        _ => return None,
    };
    Some(val)
}

pub(super) fn eval_special_quaternary(lower: &str, a: f64, b: f64, c: f64, x: f64) -> Option<f64> {
    match lower {
        "hypgeometricf" | "hyp2f1" => Some(special::hyp2f1(a, b, c, x).unwrap_or(f64::NAN)),
        _ => None,
    }
}

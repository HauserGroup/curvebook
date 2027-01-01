//! Unit tests for `dawson`, `erfi`, `faddeeva_w`, and `voigt_profile`: analytical identities,
//! Voigt normalization integral, limiting reductions, subnormal/extreme edge cases, and
//! work-budget metering.

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_2_SQRT_PI, FRAC_PI_2, PI};

use super::{dawson, erfi, faddeeva_w, voigt_profile};
use crate::error::MathError;
use crate::quad::{QuadOptions, integrate_adaptive};
use crate::special::erf::{erfcx, exp_neg_sq};
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, with_math_work_budget};

const SUBNORMAL: f64 = f64::from_bits(1);
const INV_SQRT_2PI: f64 = 0.398_942_280_401_432_7;

#[test]
fn dawson_symmetries_edge_cases_and_subnormals() {
    // oracle: analytical DLMF §7.2(ii), §7.6.1, §7.12.1.
    assert!(dawson(f64::NAN).is_nan());
    assert_eq!(dawson(0.0), 0.0);
    assert_eq!(dawson(-0.0).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(dawson(f64::INFINITY), 0.0);
    assert_eq!(dawson(f64::NEG_INFINITY), 0.0);

    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-300, 1e-12, 1e-5, 0.25, 0.5, 0.924_138_873, 2.0, 5.0, 10.0, 100.0, 1e10, 1e100, 1e308] {
        let pos = dawson(x);
        let neg = dawson(-x);
        assert!(pos.is_finite() && pos > 0.0, "dawson({x:e}) = {pos:e}");
        assert_eq!(neg, -pos, "odd symmetry failed at x={x:e}");
    }
    assert_eq!(dawson(SUBNORMAL), SUBNORMAL);
    for &x in &[1e9_f64, 1e100, 1e308] {
        let got = dawson(x);
        let expected = 0.5 / x;
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected.max(SUBNORMAL), "dawson({x:e}): {got:e} vs {expected:e}");
    }
}

#[test]
fn erfi_identities_overflow_and_domain_errors() {
    // oracle: analytical DLMF §7.2.E5, §7.5.E1 (erfi(x) == (2/sqrt(pi)) * exp(x^2) * dawson(x)).
    assert!(matches!(erfi(f64::NAN), Err(MathError::DomainError { name: "x", .. })));
    assert_eq!(erfi(0.0).unwrap(), 0.0);
    assert_eq!(erfi(-0.0).unwrap(), 0.0);
    assert_eq!(erfi(f64::INFINITY).unwrap(), f64::INFINITY);
    assert_eq!(erfi(f64::NEG_INFINITY).unwrap(), f64::NEG_INFINITY);
    assert_eq!(erfi(27.0).unwrap(), f64::INFINITY);
    assert_eq!(erfi(-27.0).unwrap(), f64::NEG_INFINITY);
    assert_eq!(erfi(100.0).unwrap(), f64::INFINITY);
    assert_eq!(erfi(-100.0).unwrap(), f64::NEG_INFINITY);

    // Subnormals and small-x behavior.
    assert!((erfi(SUBNORMAL).unwrap() - FRAC_2_SQRT_PI * SUBNORMAL).abs() <= SUBNORMAL);
    for &x in &[1e-12_f64, 1e-4, 0.25, 0.5, 1.0, 3.0, 10.0, 20.0, 26.5] {
        let pos = erfi(x).unwrap();
        let neg = erfi(-x).unwrap();
        assert_eq!(neg, -pos, "odd symmetry failed at x={x:e}");
        if x <= 20.0 {
            let via_dawson = FRAC_2_SQRT_PI * (x * x).exp() * dawson(x);
            assert!((pos - via_dawson).abs() <= 1e-13 * pos, "erfi({x})={pos:e} vs dawson identity {via_dawson:e}");
        }
    }
    // Just below true binary64 overflow (~26.714): remains finite and positive.
    assert!(erfi(26.6).unwrap().is_finite() && erfi(26.6).unwrap() > 1e300);
}

#[test]
fn faddeeva_w_axis_reductions_symmetry_and_domain_errors() {
    // oracle: analytical DLMF §7.2.E3 & §7.19:
    // w(i*y) == erfcx(y), Re w(x) == exp(-x^2), Im w(x) == (2/sqrt(pi))*dawson(x), w(-x+iy) == conj(w(x+iy)).
    for &(x, y) in &[
        (f64::NAN, 0.0),
        (0.0, f64::NAN),
        (f64::INFINITY, 1.0),
        (f64::NEG_INFINITY, 1.0),
        (1.0, f64::INFINITY),
        (1.0, f64::NEG_INFINITY),
        (0.0, -1e-15),
        (1.0, -1.0),
    ] {
        assert!(matches!(faddeeva_w(x, y), Err(MathError::DomainError { .. })), "expected DomainError for ({x}, {y})");
    }

    // Imaginary axis: w(i*y) == (erfcx(y), 0.0).
    for &y in &[0.0_f64, SUBNORMAL, 1e-12, 0.5, 1.0, 2.5, 10.0, 1e6, 1e100] {
        let (re, im) = faddeeva_w(0.0, y).unwrap();
        assert_eq!(re, erfcx(y), "w(i*{y:e}).re vs erfcx");
        assert_eq!(im, 0.0, "w(i*{y:e}).im must be 0");
    }

    // Real axis: Re w(x) == exp(-x^2), Im w(x) == (2/sqrt(pi)) * dawson(x).
    for &x in &[0.0_f64, SUBNORMAL, -1e-12, 0.5, -1.5, 3.0, -10.0, 25.0, 100.0] {
        let (re, im) = faddeeva_w(x, 0.0).unwrap();
        assert_eq!(re, exp_neg_sq(x), "w({x:e}).re vs exp(-x^2)");
        assert_eq!(im, FRAC_2_SQRT_PI * dawson(x), "w({x:e}).im vs (2/sqrt(pi))*dawson");
    }

    // Reflection symmetry w(-x + i*y) == conj(w(x + i*y)) across all regimes.
    for &(x, y) in
        &[(SUBNORMAL, SUBNORMAL), (1e-12, 1e-12), (0.3, 1e-12), (2.0, 1e-12), (5.0, 0.1), (1.0, 2.5), (30.0, 1e-9), (1e10, 1e5), (1e308, 1e308)]
    {
        let (re_p, im_p) = faddeeva_w(x, y).unwrap();
        let (re_n, im_n) = faddeeva_w(-x, y).unwrap();
        assert!(re_p.is_finite() && im_p.is_finite(), "non-finite at ({x:e}, {y:e})");
        assert_eq!(re_n, re_p, "Re symmetry failed at ({x:e}, {y:e})");
        assert_eq!(im_n, -im_p, "Im symmetry failed at ({x:e}, {y:e})");
    }
}

#[test]
fn faddeeva_w_work_budget_metering_and_bit_identity() {
    // oracle: analytical (budgeted evaluation bit-identical to unmetered; tight budget aborts).
    for &(label, x, y) in &[("laplace_cf", 1.0_f64, 2.5_f64), ("midpoint_small_x", 0.5, 1e-6), ("midpoint_large_x", 5.0, 1e-12)] {
        let reference = faddeeva_w(x, y).unwrap();
        let (budgeted, work, exceeded) = with_math_work_budget(10_000, || faddeeva_w(x, y));
        assert!(!exceeded, "{label} should fit within 10_000 steps");
        assert!(work > 10, "{label} should charge > 10 steps, got {work}");
        let got = budgeted.unwrap();
        assert_eq!(got.0.to_bits(), reference.0.to_bits(), "{label} Re must be bit-identical");
        assert_eq!(got.1.to_bits(), reference.1.to_bits(), "{label} Im must be bit-identical");

        let (aborted, _, hit) = with_math_work_budget(work - 1, || faddeeva_w(x, y));
        assert!(hit, "{label} must trip budget at {}", work - 1);
        assert!(
            matches!(aborted, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })),
            "{label} must abort with WORK_BUDGET_ALGORITHM, got {aborted:?}"
        );
    }
}

#[test]
fn voigt_profile_normalization_limits_and_validation() {
    // oracle: analytical DLMF §7.19 (int_{-inf}^{+inf} V(x; sigma, gamma) dx == 1, Gaussian/Lorentzian limits).
    // Parameter validation.
    assert!(matches!(voigt_profile(f64::NAN, 1.0, 1.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(voigt_profile(f64::INFINITY, 1.0, 1.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(voigt_profile(0.0, -1.0, 1.0), Err(MathError::InvalidParameter { name: "sigma", .. })));
    assert!(matches!(voigt_profile(0.0, 1.0, -1.0), Err(MathError::InvalidParameter { name: "gamma", .. })));
    assert!(matches!(voigt_profile(0.0, f64::NAN, 1.0), Err(MathError::InvalidParameter { name: "sigma", .. })));
    assert!(matches!(voigt_profile(0.0, 1.0, f64::INFINITY), Err(MathError::InvalidParameter { name: "gamma", .. })));
    assert!(matches!(voigt_profile(0.0, 0.0, 0.0), Err(MathError::InvalidParameter { name: "sigma", .. })));

    // Exact pure Gaussian (gamma == 0) and pure Lorentzian (sigma == 0) reductions + extreme scales.
    for &(x, sigma) in &[(0.0_f64, 1.0), (1.5, 2.0), (-3.0, 0.5), (1e308, 1e308)] {
        let got = voigt_profile(x, sigma, 0.0).unwrap();
        let u = (x / sigma) * FRAC_1_SQRT_2;
        let want = (INV_SQRT_2PI * exp_neg_sq(u)) / sigma;
        assert_eq!(got, want, "pure Gaussian mismatch at x={x:e}, sigma={sigma:e}");
    }
    for &(x, gamma) in &[(0.0_f64, 1.0), (2.0, 1.5), (-5.0, 0.25), (1e200, 1e200), (1e-200, 1e-200)] {
        let got = voigt_profile(x, 0.0, gamma).unwrap();
        let scale = x.abs().max(gamma);
        let xr = x / scale;
        let gr = gamma / scale;
        let want = (gr / (PI * (xr * xr + gr * gr))) / scale;
        assert_eq!(got, want, "pure Lorentzian mismatch at x={x:e}, gamma={gamma:e}");
    }
    // Smooth continuity as sigma -> 0+ (tiny sigma << gamma) and gamma -> 0+ (tiny gamma << sigma).
    let lor = voigt_profile(1.2, 0.0, 0.8).unwrap();
    let near_lor = voigt_profile(1.2, 1e-12, 0.8).unwrap();
    assert!((near_lor - lor).abs() / lor < 1e-12);
    let gau = voigt_profile(1.2, 0.8, 0.0).unwrap();
    let near_gau = voigt_profile(1.2, 0.8, 1e-12).unwrap();
    assert!((near_gau - gau).abs() / gau < 1e-11);

    // Numerical normalization integral via x = scale * tan(t), t in (-pi/2, pi/2):
    // int_{-inf}^{+inf} V(x; sigma, gamma) dx = 2 * int_0^{pi/2} V(scale*tan(t)) * scale / cos^2(t) dt == 1.
    let opts = QuadOptions { abs_tol: 1e-12, rel_tol: 1e-11, max_subdivisions: 256 };
    for &(sigma, gamma) in &[(1.0_f64, 0.0), (0.0, 1.0), (1.0, 1.0), (2.5, 0.05), (0.05, 2.5), (1.0, 1e-6)] {
        let scale = sigma.max(gamma);
        let res = integrate_adaptive(
            |t| {
                let c = t.cos();
                if c <= 1e-15 {
                    return 0.0;
                }
                let x = scale * t.tan();
                let v = voigt_profile(x, sigma, gamma).unwrap_or(0.0);
                (2.0 * v * scale) / (c * c)
            },
            0.0,
            FRAC_PI_2 - 1e-12,
            opts,
        )
        .expect("Voigt normalization integral converges");
        assert!((res - 1.0).abs() < 1e-9, "Voigt(sigma={sigma}, gamma={gamma}) integral = {res} (err={})", (res - 1.0).abs());
    }
}

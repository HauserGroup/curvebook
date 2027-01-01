use std::f64::consts::SQRT_2;

use crate::error::MathError;
use crate::quad::{gauss_legendre_32, gauss_legendre_64, gl32_nodes_weights};
use crate::special::hypergeom::hyp1f1;
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, with_math_work_budget};

use super::{chebyshev_t, chebyshev_u, clenshaw_chebyshev, hermite_h, hermite_he, laguerre_l, legendre_p, legendre_p_and_deriv, legendre_p_and_prev};

const SUBNORMAL: f64 = f64::from_bits(1);

#[test]
fn legendre_and_deriv_endpoints_symmetry_and_near_one_stability() {
    // Exact endpoints P_n(±1) = (±1)^n, P'_n(1) = n(n+1)/2, P'_n(-1) = (-1)^{n-1} n(n+1)/2.
    for n in [0_u32, 1, 2, 3, 7, 25, 100, 10_000] {
        let nf = f64::from(n);
        let sign_m1 = if (n & 1) == 1 { -1.0 } else { 1.0 };
        let dp_mag = 0.5 * nf * (nf + 1.0);
        assert_eq!(legendre_p(n, 1.0).unwrap(), 1.0);
        assert_eq!(legendre_p(n, -1.0).unwrap(), sign_m1);
        assert_eq!(legendre_p_and_deriv(n, 1.0).unwrap(), (1.0, dp_mag));
        let (pm, dpm) = legendre_p_and_deriv(n, -1.0).unwrap();
        assert_eq!(pm, sign_m1);
        assert_eq!(dpm, if n == 0 { 0.0 } else { -sign_m1 * dp_mag });
    }

    // Near x = 1 (eps = 1e-12): coupled recurrence avoids 0/0 cancellation in (x P_n - P_{n-1})/(x^2 - 1).
    let eps = 1e-12_f64;
    let x = 1.0 - eps;
    for n in [5_u32, 20, 50] {
        let nf = f64::from(n);
        let (p, dp) = legendre_p_and_deriv(n, x).unwrap();
        let dp_at_1 = 0.5 * nf * (nf + 1.0);
        let d2p_at_1 = (nf - 1.0) * nf * (nf + 1.0) * (nf + 2.0) / 8.0;
        let expected_dp = dp_at_1 - d2p_at_1 * eps;
        assert!(p.is_finite() && (p - (1.0 - dp_at_1 * eps)).abs() < 1e-11);
        assert!((dp - expected_dp).abs() <= 1e-10 * expected_dp.abs(), "n={n}: got {dp} vs {expected_dp}");
    }

    // Symmetry P_n(-x) = (-1)^n P_n(x), P'_n(-x) = (-1)^{n-1} P'_n(x).
    for n in 0..=15_u32 {
        let sign = if (n & 1) == 1 { -1.0 } else { 1.0 };
        for &x in &[0.23_f64, 0.87, 1.75] {
            let (pp, dpp) = legendre_p_and_deriv(n, x).unwrap();
            let (pm, dpm) = legendre_p_and_deriv(n, -x).unwrap();
            assert_eq!(pm, sign * pp);
            assert_eq!(dpm, if n == 0 { 0.0 } else { -sign * dpp });
            assert!((legendre_p(n, x).unwrap() - pp).abs() <= 4.0 * f64::EPSILON * pp.abs().max(1.0));
        }
    }
}

#[test]
fn legendre_orthogonality_via_gauss_legendre_64() {
    // DLMF §18.3.1: int_{-1}^1 P_m(x) P_n(x) dx = 2 / (2n + 1) * delta_{mn}.
    // 64-point Gauss-Legendre is exact for polynomial degree <= 127, so m, n <= 30 is exact.
    for m in 0..=12_u32 {
        for n in m..=12_u32 {
            let integral = gauss_legendre_64(|x| legendre_p(m, x).unwrap() * legendre_p(n, x).unwrap(), -1.0, 1.0);
            let expected = if m == n { 2.0 / (2.0 * f64::from(n) + 1.0) } else { 0.0 };
            assert!((integral - expected).abs() < 1e-13, "m={m}, n={n}: got {integral} vs {expected}");
        }
    }
}

#[test]
fn quad_legendre_dedup_is_bit_identical() {
    // Verify `legendre_p_and_prev` reproduces exact Gauss-Legendre 32/64 rules and matches
    // the private reference recurrence bit-for-bit.
    fn ref_legendre_pn_and_prev(n: usize, x: f64) -> (f64, f64) {
        let mut p_prev = 1.0_f64;
        let mut p_curr = x;
        for k in 2..=n {
            let kf = k as f64;
            let p_next = ((2.0 * kf - 1.0) * x * p_curr - (kf - 1.0) * p_prev) / kf;
            p_prev = p_curr;
            p_curr = p_next;
        }
        (p_curr, p_prev)
    }

    for &n in &[32_usize, 64] {
        for &x in &[-0.95_f64, -0.3, 0.0, 0.5, 0.99] {
            let (p, pp) = legendre_p_and_prev(n, x);
            let (rp, rpp) = ref_legendre_pn_and_prev(n, x);
            assert_eq!(p.to_bits(), rp.to_bits());
            assert_eq!(pp.to_bits(), rpp.to_bits());
        }
    }
    let (nodes32, weights32) = gl32_nodes_weights();
    assert_eq!(nodes32.len(), 16);
    assert_eq!(weights32.len(), 16);
    let q32 = gauss_legendre_32(|x| x.exp(), -1.0, 1.0);
    let q64 = gauss_legendre_64(|x| x.exp(), -1.0, 1.0);
    let exact = 1.0_f64.exp() - (-1.0_f64).exp();
    assert!((q32 - exact).abs() < 1e-14);
    assert!((q64 - exact).abs() < 1e-14);
}

#[test]
fn chebyshev_seam_continuity_and_clenshaw_equivalence() {
    // Seam continuity across CHEBYSHEV_RECURRENCE_MAX_N = 64 -> 65 (DLMF §18.9.E1).
    for &x in &[-0.85_f64, -0.25, 0.37, 0.99, 1.05] {
        let t63 = chebyshev_t(63, x).unwrap();
        let t64 = chebyshev_t(64, x).unwrap();
        let t65 = chebyshev_t(65, x).unwrap();
        let t65_rec = 2.0 * x * t64 - t63;
        assert!((t65 - t65_rec).abs() <= 1e-11 * t65_rec.abs().max(1.0), "T_65 seam at x={x}: {t65} vs {t65_rec}");

        let u63 = chebyshev_u(63, x).unwrap();
        let u64 = chebyshev_u(64, x).unwrap();
        let u65 = chebyshev_u(65, x).unwrap();
        let u65_rec = 2.0 * x * u64 - u63;
        assert!((u65 - u65_rec).abs() <= 1e-11 * u65_rec.abs().max(1.0), "U_65 seam at x={x}: {u65} vs {u65_rec}");
    }

    // Clenshaw empty, single, NaN propagation, and direct sum_{k=0}^{m-1} c_k T_k(x).
    assert_eq!(clenshaw_chebyshev(&[], 0.5), 0.0);
    assert!(clenshaw_chebyshev(&[], f64::NAN).is_nan());
    assert_eq!(clenshaw_chebyshev(&[4.25], 0.5), 4.25);
    assert_eq!(clenshaw_chebyshev(&[4.25], f64::INFINITY), 4.25);
    assert!(clenshaw_chebyshev(&[4.25], f64::NAN).is_nan());
    assert!(clenshaw_chebyshev(&[1.0, f64::NAN, 2.0], 0.5).is_nan());

    let coeffs = [1.25_f64, -0.75, 0.5, -0.125, 0.0625, -0.03125, 0.015_625];
    for &x in &[-1.25_f64, -1.0, -0.4, 0.0, 0.65, 1.0, 1.5] {
        let cl = clenshaw_chebyshev(&coeffs, x);
        let direct: f64 = coeffs.iter().enumerate().map(|(k, &c)| c * chebyshev_t(k as u32, x).unwrap()).sum();
        assert!((cl - direct).abs() <= 1e-13 * direct.abs().max(1.0), "x={x}: {cl} vs {direct}");
    }
}

#[test]
fn laguerre_matches_hyp1f1_and_hermite_h_he_relation() {
    // DLMF §13.6.E19: L_n^{(alpha)}(x) = C(n + alpha, n) * 1F1(-n; alpha + 1; x).
    for &(n, alpha, x) in &[(0_u32, 0.0, 1.5), (4, 0.0, 2.0), (7, 1.5, 3.25), (10, 4.0, -1.5), (6, -0.5, 0.75)] {
        let mut binom = 1.0_f64;
        for k in 1..=n {
            binom *= (alpha + f64::from(k)) / f64::from(k);
        }
        let via_hyp = binom * hyp1f1(-f64::from(n), alpha + 1.0, x).unwrap();
        let via_lag = laguerre_l(n, alpha, x).unwrap();
        assert!((via_lag - via_hyp).abs() <= 1e-12 * via_hyp.abs().max(1.0), "n={n}, alpha={alpha}, x={x}: {via_lag} vs {via_hyp}");
    }

    // DLMF §18.7.E19–E20: H_n(x) = 2^{n/2} He_n(sqrt(2) * x).
    for n in [0_u32, 1, 2, 5, 12, 25, 40] {
        let scale = 2.0_f64.powf(0.5 * f64::from(n));
        for &x in &[-2.5_f64, -0.7, 0.0, 0.35, 1.8] {
            let h = hermite_h(n, x).unwrap();
            let from_he = scale * hermite_he(n, SQRT_2 * x).unwrap();
            assert!((h - from_he).abs() <= 1e-11 * h.abs().max(1.0), "n={n}, x={x}: {h} vs {from_he}");
        }
    }
}

#[test]
fn non_finite_subnormals_overflow_and_work_budget() {
    // NaN and ±Inf rejected with typed errors.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(legendre_p(5, bad), Err(MathError::DomainError { name: "x", .. })));
        assert!(matches!(legendre_p_and_deriv(5, bad), Err(MathError::DomainError { name: "x", .. })));
        assert!(matches!(chebyshev_t(5, bad), Err(MathError::DomainError { name: "x", .. })));
        assert!(matches!(chebyshev_u(5, bad), Err(MathError::DomainError { name: "x", .. })));
        assert!(matches!(laguerre_l(5, 0.0, bad), Err(MathError::DomainError { name: "x", .. })));
        assert!(matches!(laguerre_l(5, bad, 1.0), Err(MathError::InvalidParameter { name: "alpha", .. })));
        assert!(matches!(hermite_h(5, bad), Err(MathError::DomainError { name: "x", .. })));
        assert!(matches!(hermite_he(5, bad), Err(MathError::DomainError { name: "x", .. })));
    }

    // Subnormal inputs stay finite without NaN or spurious overflow.
    for &x in &[SUBNORMAL, -SUBNORMAL, f64::MIN_POSITIVE, -f64::MIN_POSITIVE] {
        assert!(legendre_p(6, x).unwrap().is_finite());
        let (p, dp) = legendre_p_and_deriv(6, x).unwrap();
        assert!(p.is_finite() && dp.is_finite());
        assert!(chebyshev_t(6, x).unwrap().is_finite());
        assert!(chebyshev_u(6, x).unwrap().is_finite());
        assert!(laguerre_l(6, 0.5, x).unwrap().is_finite());
        assert!(hermite_h(6, x).unwrap().is_finite());
        assert!(hermite_he(6, x).unwrap().is_finite());
    }

    // Overflow produces signed ±Inf (never NaN).
    assert_eq!(legendre_p(3, 1e200).unwrap(), f64::INFINITY);
    assert_eq!(legendre_p(3, -1e200).unwrap(), f64::NEG_INFINITY);
    assert_eq!(legendre_p_and_deriv(2, 1e155).unwrap(), (f64::INFINITY, 3e155));
    assert_eq!(chebyshev_t(3, -1e200).unwrap(), f64::NEG_INFINITY);
    assert_eq!(chebyshev_u(140, 100.0).unwrap(), f64::INFINITY);
    assert_eq!(chebyshev_u(65, 1.4e154).unwrap(), f64::INFINITY);
    assert_eq!(chebyshev_u(65, -1.4e154).unwrap(), f64::NEG_INFINITY);
    assert!(chebyshev_u(71, 1e4).unwrap().is_finite());
    assert_eq!(laguerre_l(2, 0.0, 1e200).unwrap(), f64::INFINITY);
    assert_eq!(laguerre_l(3, 0.0, 1e200).unwrap(), f64::NEG_INFINITY);
    assert!(hermite_h(2, 6e153).unwrap().is_finite());
    assert!(hermite_h(268, 0.0).unwrap().is_finite());
    assert_eq!(hermite_h(270, 0.0).unwrap(), f64::NEG_INFINITY);
    assert_eq!(hermite_h(300, 0.0).unwrap(), f64::INFINITY);
    assert_eq!(hermite_h(302, 0.0).unwrap(), f64::NEG_INFINITY);
    assert_eq!(hermite_h(3, -1e200).unwrap(), f64::NEG_INFINITY);
    assert!(hermite_he(300, 0.0).unwrap().is_finite());
    assert_eq!(hermite_he(302, 0.0).unwrap(), f64::NEG_INFINITY);
    assert_eq!(hermite_he(304, 0.0).unwrap(), f64::INFINITY);

    // Work budget metering: bit-identical when sufficient, aborts cleanly when tight.
    type Case = (&'static str, fn() -> Result<f64, MathError>);
    let cases: &[Case] = &[
        ("legendre_p", || legendre_p(60, 0.4)),
        ("legendre_p_and_deriv", || legendre_p_and_deriv(60, 0.4).map(|(p, _)| p)),
        ("chebyshev_t", || chebyshev_t(50, 0.4)),
        ("chebyshev_u", || chebyshev_u(50, 0.4)),
        ("laguerre_l", || laguerre_l(60, 1.5, 2.5)),
        ("hermite_h", || hermite_h(60, 1.25)),
        ("hermite_he", || hermite_he(60, 1.25)),
    ];
    for &(label, f) in cases {
        let reference = f().unwrap();
        let (ok, work, exceeded) = with_math_work_budget(1_000, f);
        assert!(!exceeded, "{label} should fit in 1000 steps");
        assert!(work > 10, "{label} should charge > 10 steps, got {work}");
        assert_eq!(ok.unwrap().to_bits(), reference.to_bits(), "{label} must be bit-identical under budget");

        let (aborted, _, hit) = with_math_work_budget(work - 1, f);
        assert!(hit, "{label} must exceed tight budget {}", work - 1);
        assert!(matches!(aborted, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })));
    }
}

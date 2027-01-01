use std::f64::consts::{EULER_GAMMA, FRAC_2_PI, FRAC_PI_2, LN_2, PI};

use super::{
    bessel_i, bessel_i_nu, bessel_i_nu_scaled, bessel_i_scaled, bessel_j, bessel_j_nu, bessel_k, bessel_k_nu, bessel_k_nu_scaled, bessel_k_scaled,
    bessel_y, bessel_y_nu, spherical_bessel_i, spherical_bessel_j, spherical_bessel_k, spherical_bessel_y,
};
use crate::error::MathError;
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, with_math_work_budget};

#[test]
fn bessel_k_small_argument_handles_subnormal_x() {
    // oracle: analytical (K0(x) ~ -ln(x/2) - gamma; K1(x) ~ 1/x) for x = 4.94e-324.
    let x = f64::from_bits(1);
    let k0 = bessel_k(0, x).unwrap();
    let expected = -((x.ln() - LN_2) + EULER_GAMMA);
    assert!(k0.is_finite() && (k0 - expected).abs() <= 1e-12 * expected.abs(), "k0 = {k0}");
    let k1 = bessel_k(1, x).unwrap();
    assert!(k1 > 1e300, "k1 = {k1}");
}

#[test]
fn bessel_j_and_y_satisfy_wronskian_and_dlmf_reference_values() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/math/tests/oracles/published_tables.json",
        include_str!("../../../tests/oracles/published_tables.json"),
    )
    .unwrap();
    for case_id in ["bessel_j0_1", "bessel_j1_1"] {
        let case = cf.case(case_id).unwrap();
        let n = i32::try_from(case.input_i64(&cf.file, "n").unwrap()).unwrap();
        let x = case.input_f64(&cf.file, "x").unwrap();
        cf.assert_single(case_id, bessel_j(n, x).unwrap());
    }
    for case_id in ["bessel_y0_1", "bessel_y1_1"] {
        let case = cf.case(case_id).unwrap();
        let n = i32::try_from(case.input_i64(&cf.file, "n").unwrap()).unwrap();
        let x = case.input_f64(&cf.file, "x").unwrap();
        cf.assert_single(case_id, bessel_y(n, x).unwrap());
    }

    // Exact Wronskian J_{n+1}(x) Y_n(x) - J_n(x) Y_{n+1}(x) = 2 / (pi * x) across all branches.
    for &x in &[0.05, 0.5, 2.5, 4.0, 4.5, 10.0, 20.0, 34.5, 35.5, 100.0] {
        let expected = 2.0 / (PI * x);
        for n in [0, 1, 2, 5, 10] {
            let jn = bessel_j(n, x).unwrap();
            let jn1 = bessel_j(n + 1, x).unwrap();
            let yn = bessel_y(n, x).unwrap();
            let yn1 = bessel_y(n + 1, x).unwrap();
            let w = jn1 * yn - jn * yn1;
            let scale = (jn1 * yn).abs().max((jn * yn1).abs()).max(expected);
            assert!((w - expected).abs() <= 1e-12 * scale, "n={n}, x={x}: W={w} vs {expected}");
        }
    }
    // Negative orders and negative arguments.
    assert!((bessel_j(-3, 2.5).unwrap() + bessel_j(3, 2.5).unwrap()).abs() < 1e-15);
    assert!((bessel_j(3, -2.5).unwrap() + bessel_j(3, 2.5).unwrap()).abs() < 1e-15);
    assert!((bessel_y(-2, 2.5).unwrap() - bessel_y(2, 2.5).unwrap()).abs() < 1e-14);
    assert_eq!(bessel_j(0, 0.0).unwrap(), 1.0);
    assert_eq!(bessel_j(2, 0.0).unwrap(), 0.0);
    assert!(bessel_y(0, 0.0).is_err());
    assert!(bessel_y(0, -1.0).is_err());
}

#[test]
fn bessel_i_and_k_satisfy_wronskian_and_dlmf_reference_values() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/math/tests/oracles/published_tables.json",
        include_str!("../../../tests/oracles/published_tables.json"),
    )
    .unwrap();
    for case_id in ["bessel_i0_1", "bessel_i1_1"] {
        let case = cf.case(case_id).unwrap();
        let n = i32::try_from(case.input_i64(&cf.file, "n").unwrap()).unwrap();
        let x = case.input_f64(&cf.file, "x").unwrap();
        cf.assert_single(case_id, bessel_i(n, x).unwrap());
    }
    for case_id in ["bessel_k0_1", "bessel_k1_1"] {
        let case = cf.case(case_id).unwrap();
        let n = i32::try_from(case.input_i64(&cf.file, "n").unwrap()).unwrap();
        let x = case.input_f64(&cf.file, "x").unwrap();
        cf.assert_single(case_id, bessel_k(n, x).unwrap());
    }

    // Exact Wronskian I_n(x) K_{n+1}(x) + I_{n+1}(x) K_n(x) = 1 / x across small, intermediate, and large x.
    for &x in &[0.05, 0.5, 1.9, 2.0, 2.1, 5.0, 15.0, 39.5, 40.5, 100.0] {
        let expected = 1.0 / x;
        for n in [0, 1, 3, 8] {
            let in_v = bessel_i(n, x).unwrap();
            let in1 = bessel_i(n + 1, x).unwrap();
            let kn = bessel_k(n, x).unwrap();
            let kn1 = bessel_k(n + 1, x).unwrap();
            let w = in_v * kn1 + in1 * kn;
            assert!((w - expected).abs() <= 1e-12 * expected, "n={n}, x={x}: W={w} vs {expected}");
        }
    }
    assert!((bessel_i(-3, 2.0).unwrap() - bessel_i(3, 2.0).unwrap()).abs() < 1e-15);
    assert!((bessel_i(3, -2.0).unwrap() + bessel_i(3, 2.0).unwrap()).abs() < 1e-15);
    assert!((bessel_k(-3, 2.0).unwrap() - bessel_k(3, 2.0).unwrap()).abs() < 1e-15);
    assert_eq!(bessel_i(0, 0.0).unwrap(), 1.0);
    assert_eq!(bessel_i(1, 0.0).unwrap(), 0.0);
    assert!(bessel_k(0, 0.0).is_err());
    assert!(bessel_k(0, -2.0).is_err());
}

#[test]
fn bessel_i_series_converges_when_half_x_exceeds_max_series_iters() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/math/tests/oracles/math_src_mpmath.json",
        include_str!("../../../tests/oracles/math_src_mpmath.json"),
    )
    .unwrap();
    let case = cf.case("bessel_i_6000_4200").unwrap();
    let n = i32::try_from(case.input_i64(&cf.file, "n").unwrap()).unwrap();
    let x = case.input_f64(&cf.file, "x").unwrap();
    cf.assert_single("bessel_i_6000_4200", bessel_i(n, x).unwrap());
    assert_eq!(bessel_i(6_000, 6_000.0).unwrap(), f64::INFINITY);
    assert_eq!(bessel_i(100_000, 50_000.0).unwrap(), 0.0);
}

#[test]
fn bessel_y_and_k_reject_extreme_upward_recurrence_orders_without_hanging() {
    for (n, x) in [(1_000_000_000, 1e10), (-1_000_000_000, 1e10), (200_001, 1e5)] {
        assert!(
            matches!(bessel_y(n, x), Err(MathError::NotConverged { algorithm: "bessel_y_upward", .. })),
            "bessel_y({n}, {x}) should reject unbounded upward recurrence"
        );
    }
    for (n, x) in [(i32::MAX, 1e10), (i32::MIN, 1e10), (200_001, 1e5)] {
        assert!(
            matches!(bessel_k(n, x), Err(MathError::NotConverged { algorithm: "bessel_k_upward", .. })),
            "bessel_k({n}, {x}) should reject unbounded upward recurrence"
        );
    }
    for &x in &[40.0, 100.0, 500.0] {
        let expected = 1.0 / x;
        for n in [0, 3, 4, 7] {
            if f64::from(n) * f64::from(n) <= 0.5 * x {
                let w = bessel_i(n, x).unwrap() * bessel_k(n + 1, x).unwrap() + bessel_i(n + 1, x).unwrap() * bessel_k(n, x).unwrap();
                assert!((w - expected).abs() <= 1e-12 * expected, "K asymp Wronskian n={n}, x={x}: {w} vs {expected}");
            }
        }
    }
}

#[test]
fn bessel_k_preserves_high_x_precision_and_hankel_phase_preserves_large_x_wronskian() {
    // oracle: R 4.6.1 `besselK(x, n, expon.scaled = TRUE)` + 60-digit DLMF §10.40.2 asymptotics
    for &(n, x, expected, rel_tol) in &[
        (0_i32, 700.0_f64, 4.669_776_431_685_377e-306, 1e-13),
        (0, 705.0, 3.135_297_023_712_879e-308, 1e-12),
        (0, 710.0, 2.105_097_455_568_84e-310, 1e-12),
        (5, 720.0, 9.656_637_98e-315, 1e-8),
        (50, 700.0, 2.779_335_877_012_058_7e-305, 1e-12),
        (100, 730.0, 3.974_943e-316, 1e-6),
    ] {
        let got = bessel_k(n, x).unwrap();
        assert!((got - expected).abs() <= rel_tol * expected, "bessel_k({n}, {x}): got {got:e} vs {expected:e}");
    }
    assert_eq!(bessel_k(0, 800.0).unwrap(), 0.0);

    // oracle: analytical (exact Wronskian J_1(x) Y_0(x) - J_0(x) Y_1(x) = 2 / (pi * x), DLMF §10.5.2)
    for &x in &[1e4_f64, 1e6, 1e9, 1e11] {
        let w = bessel_j(1, x).unwrap() * bessel_y(0, x).unwrap() - bessel_j(0, x).unwrap() * bessel_y(1, x).unwrap();
        let expected = 2.0 / (PI * x);
        assert!((w - expected).abs() <= 1e-13 * expected, "Hankel Wronskian at x={x:e}: got {w:e} vs {expected:e}");
    }
}

#[test]
fn bessel_i_asymptotic_overflows_to_infinity_past_f64_max_over_tau() {
    assert_eq!(bessel_i(0, 3e307).unwrap(), f64::INFINITY);
    assert_eq!(bessel_i(1, 3e307).unwrap(), f64::INFINITY);
    assert_eq!(bessel_i(0, f64::MAX).unwrap(), f64::INFINITY);
    assert_eq!(bessel_i(0, -3e307).unwrap(), f64::INFINITY);
    assert_eq!(bessel_i(1, -3e307).unwrap(), f64::NEG_INFINITY);
}

#[test]
fn scaled_integer_bessel_stays_finite_at_large_x_and_matches_wronskian() {
    // oracle: analytical DLMF §10.28.2: (e^{-x} I_n)(e^x K_{n+1}) + (e^{-x} I_{n+1})(e^x K_n) = 1 / x.
    for &x in &[0.05_f64, 1.5, 2.0, 2.5, 10.0, 45.0, 710.0, 1_000.0, 1e6, 1e12] {
        let expected = 1.0 / x;
        for n in [0, 1, 5, 25] {
            let is_n = bessel_i_scaled(n, x).unwrap();
            let is_n1 = bessel_i_scaled(n + 1, x).unwrap();
            let ks_n = bessel_k_scaled(n, x).unwrap();
            let ks_n1 = bessel_k_scaled(n + 1, x).unwrap();
            assert!(is_n.is_finite() && ks_n.is_finite(), "n={n}, x={x}: is={is_n:e}, ks={ks_n:e}");
            let w = is_n * ks_n1 + is_n1 * ks_n;
            assert!((w - expected).abs() <= 1e-12 * expected, "scaled Wronskian n={n}, x={x}: {w:e} vs {expected:e}");
        }
    }
    // Negative-x symmetry for scaled I_n and huge x = f64::MAX.
    assert!((bessel_i_scaled(3, -1e6).unwrap() + bessel_i_scaled(3, 1e6).unwrap()).abs() <= 1e-15);
    assert!((bessel_i_scaled(4, -1e6).unwrap() - bessel_i_scaled(4, 1e6).unwrap()).abs() <= 1e-15);
    assert!(bessel_i_scaled(0, 1e308).unwrap().is_finite());
    assert!(bessel_k_scaled(0, 1e308).unwrap().is_finite());
    assert_eq!(bessel_i_scaled(0, 0.0).unwrap(), 1.0);
    assert_eq!(bessel_i_scaled(2, 0.0).unwrap(), 0.0);
    assert!(matches!(bessel_k_scaled(0, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_k_scaled(0, -1.0), Err(MathError::DomainError { name: "x", .. })));
}

#[test]
fn real_order_bessel_satisfies_half_integer_closed_forms_and_wronskians() {
    // oracle: analytical DLMF §10.16.1, §10.39.2 (half-integer closed forms).
    for &x in &[1e-6_f64, 0.25, 1.5, 2.0, 2.5, 10.0, 45.0] {
        let amp_jy = (FRAC_2_PI / x).sqrt();
        let j_half = amp_jy * x.sin();
        let j_mhalf = amp_jy * x.cos();
        let y_half = -amp_jy * x.cos();
        let y_mhalf = amp_jy * x.sin();
        let j_3half = amp_jy * (x.sin() / x - x.cos());
        let y_3half = -amp_jy * (x.cos() / x + x.sin());

        assert!((bessel_j_nu(0.5, x).unwrap() - j_half).abs() <= 1e-12 * amp_jy, "J_0.5({x})");
        assert!((bessel_j_nu(-0.5, x).unwrap() - j_mhalf).abs() <= 1e-12 * amp_jy, "J_-0.5({x})");
        assert!((bessel_y_nu(0.5, x).unwrap() - y_half).abs() <= 1e-12 * amp_jy, "Y_0.5({x})");
        assert!((bessel_y_nu(-0.5, x).unwrap() - y_mhalf).abs() <= 1e-12 * amp_jy, "Y_-0.5({x})");
        if x >= 0.25 {
            assert!((bessel_j_nu(1.5, x).unwrap() - j_3half).abs() <= 1e-12 * amp_jy.max(j_3half.abs()), "J_1.5({x})");
        }
        assert!((bessel_y_nu(1.5, x).unwrap() - y_3half).abs() <= 1e-12 * y_3half.abs(), "Y_1.5({x})");

        let amp_k = (FRAC_PI_2 / x).sqrt();
        let k_half_scaled = amp_k;
        let k_3half_scaled = amp_k * (1.0 + 1.0 / x);
        let i_half_scaled = amp_jy * 0.5 * (1.0 - (-2.0 * x).exp());
        let i_mhalf_scaled = amp_jy * 0.5 * (1.0 + (-2.0 * x).exp());

        assert!((bessel_k_nu_scaled(0.5, x).unwrap() - k_half_scaled).abs() <= 1e-13 * k_half_scaled, "Ks_0.5({x})");
        assert!((bessel_k_nu_scaled(-0.5, x).unwrap() - k_half_scaled).abs() <= 1e-13 * k_half_scaled, "Ks_-0.5({x})");
        assert!((bessel_k_nu_scaled(1.5, x).unwrap() - k_3half_scaled).abs() <= 1e-13 * k_3half_scaled, "Ks_1.5({x})");
        assert!((bessel_i_nu_scaled(0.5, x).unwrap() - i_half_scaled).abs() <= 1e-12 * amp_jy, "Is_0.5({x})");
        assert!((bessel_i_nu_scaled(-0.5, x).unwrap() - i_mhalf_scaled).abs() <= 1e-12 * amp_jy, "Is_-0.5({x})");
    }

    // Exact Wronskians across fractional positive and negative orders (DLMF §10.5.E2, §10.28.E2).
    for &nu in &[-7.3_f64, -2.25, -0.37, 0.001, 0.25, 0.75, 2.3, 12.7] {
        for &x in &[0.3_f64, 1.8, 2.2, 8.5, 42.0] {
            let j0 = bessel_j_nu(nu, x).unwrap();
            let j1 = bessel_j_nu(nu + 1.0, x).unwrap();
            let y0 = bessel_y_nu(nu, x).unwrap();
            let y1 = bessel_y_nu(nu + 1.0, x).unwrap();
            let w_jy = j1 * y0 - j0 * y1;
            let exp_jy = FRAC_2_PI / x;
            let scale_jy = (j1 * y0).abs().max((j0 * y1).abs()).max(exp_jy);
            assert!((w_jy - exp_jy).abs() <= 1e-11 * scale_jy, "JY Wronskian nu={nu}, x={x}: {w_jy:e} vs {exp_jy:e}");

            let is0 = bessel_i_nu_scaled(nu, x).unwrap();
            let is1 = bessel_i_nu_scaled(nu + 1.0, x).unwrap();
            let ks0 = bessel_k_nu_scaled(nu, x).unwrap();
            let ks1 = bessel_k_nu_scaled(nu + 1.0, x).unwrap();
            let w_ik = is0 * ks1 + is1 * ks0;
            let exp_ik = 1.0 / x;
            let scale_ik = (is0 * ks1).abs().max((is1 * ks0).abs()).max(exp_ik);
            assert!((w_ik - exp_ik).abs() <= 1e-11 * scale_ik, "IK Wronskian nu={nu}, x={x}: {w_ik:e} vs {exp_ik:e}");
        }
    }

    // Exact integer dispatch bit-identity.
    for n in [-4_i32, 0, 1, 5] {
        let nf = f64::from(n);
        assert_eq!(bessel_j_nu(nf, 3.25).unwrap().to_bits(), bessel_j(n, 3.25).unwrap().to_bits());
        assert_eq!(bessel_y_nu(nf, 3.25).unwrap().to_bits(), bessel_y(n, 3.25).unwrap().to_bits());
        assert_eq!(bessel_i_nu(nf, 3.25).unwrap().to_bits(), bessel_i(n, 3.25).unwrap().to_bits());
        assert_eq!(bessel_k_nu(nf, 3.25).unwrap().to_bits(), bessel_k(n, 3.25).unwrap().to_bits());
        assert_eq!(bessel_i_nu_scaled(nf, 3.25).unwrap().to_bits(), bessel_i_scaled(n, 3.25).unwrap().to_bits());
        assert_eq!(bessel_k_nu_scaled(nf, 3.25).unwrap().to_bits(), bessel_k_scaled(n, 3.25).unwrap().to_bits());
    }
}

#[test]
fn real_order_and_spherical_domain_limits_subnormals_and_work_budgets() {
    // x == 0 limits and poles.
    assert_eq!(bessel_j_nu(0.5, 0.0).unwrap(), 0.0);
    assert_eq!(bessel_i_nu(0.5, 0.0).unwrap(), 0.0);
    assert_eq!(bessel_i_nu_scaled(0.5, 0.0).unwrap(), 0.0);
    assert!(matches!(bessel_j_nu(-0.5, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_i_nu(-0.5, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_i_nu_scaled(-0.5, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_j_nu(0.5, -1.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_i_nu(0.5, -1.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_y_nu(0.5, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_k_nu(0.5, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(bessel_j_nu(f64::NAN, 1.0), Err(MathError::InvalidParameter { name: "nu", .. })));
    assert!(matches!(bessel_k_nu(f64::INFINITY, 1.0), Err(MathError::InvalidParameter { name: "nu", .. })));

    // Subnormal x and huge x handling.
    let sub = f64::from_bits(1);
    assert!(bessel_j_nu(0.25, sub).unwrap().is_finite());
    assert!(bessel_i_nu(0.25, sub).unwrap().is_finite());
    assert!(bessel_i_nu_scaled(0.25, 1e6).unwrap().is_finite());
    assert!(bessel_k_nu_scaled(0.25, 1e6).unwrap().is_finite());
    assert_eq!(bessel_y_nu(10.5, sub).unwrap(), f64::NEG_INFINITY);
    assert_eq!(bessel_k_nu(10.5, sub).unwrap(), f64::INFINITY);

    // Spherical-to-half-integer identity (DLMF §10.47.3, §10.47.4, §10.47.7, §10.47.9)
    // and near-zero cancellation-free accuracy (j_1(1e-12) = 1e-12 / 3).
    for &x in &[1e-12_f64, 1e-6, 0.3, 1.5, PI, 12.0, 50.0] {
        let factor = (FRAC_PI_2 / x).sqrt();
        for n in [0_u32, 1, 2, 5, 12] {
            let nu = f64::from(n) + 0.5;
            let sj = spherical_bessel_j(n, x).unwrap();
            let rj = factor * bessel_j_nu(nu, x).unwrap();
            // At x = PI, j_0(PI) = 0 exactly so binary64 rounding leaves O(eps) ~ 1e-16 residual.
            let zero_floor = if n == 0 && (x - PI).abs() < 1e-12 { 1e-3 } else { 1e-300 };
            let scale_j = sj.abs().max(rj.abs()).max(zero_floor);
            assert!((sj - rj).abs() <= 1e-11 * scale_j, "j_{n}({x}): {sj:e} vs {rj:e}");

            let si = spherical_bessel_i(n, x).unwrap();
            let ri = factor * bessel_i_nu(nu, x).unwrap();
            if si.is_finite() && ri.is_finite() {
                let scale_i = si.abs().max(ri.abs()).max(1e-300);
                assert!((si - ri).abs() <= 1e-11 * scale_i, "i_{n}({x}): {si:e} vs {ri:e}");
            }

            if x >= 1e-6 {
                let sy = spherical_bessel_y(n, x).unwrap();
                let ry = factor * bessel_y_nu(nu, x).unwrap();
                if sy.is_finite() && ry.is_finite() {
                    let scale_y = sy.abs().max(ry.abs()).max(1e-300);
                    assert!((sy - ry).abs() <= 1e-11 * scale_y, "y_{n}({x}): {sy:e} vs {ry:e}");
                }

                let sk = spherical_bessel_k(n, x).unwrap();
                let rk = factor * bessel_k_nu(nu, x).unwrap();
                if sk.is_finite() && rk.is_finite() {
                    let scale_k = sk.abs().max(rk.abs()).max(1e-300);
                    assert!((sk - rk).abs() <= 1e-11 * scale_k, "k_{n}({x}): {sk:e} vs {rk:e}");
                }
            }
        }
    }
    assert!((spherical_bessel_j(1, 1e-12).unwrap() - 1e-12 / 3.0).abs() <= 1e-27);
    assert!((spherical_bessel_i(1, 1e-12).unwrap() - 1e-12 / 3.0).abs() <= 1e-27);
    assert_eq!(spherical_bessel_j(0, 0.0).unwrap(), 1.0);
    assert_eq!(spherical_bessel_j(3, 0.0).unwrap(), 0.0);
    assert_eq!(spherical_bessel_i(0, 0.0).unwrap(), 1.0);
    assert_eq!(spherical_bessel_i(3, 0.0).unwrap(), 0.0);
    assert!(matches!(spherical_bessel_y(0, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(spherical_bessel_k(0, 0.0), Err(MathError::DomainError { name: "x", .. })));
    assert!(matches!(spherical_bessel_k(0, -1.0), Err(MathError::DomainError { name: "x", .. })));

    // Work-budget metering on new iterative kernels.
    type Case = (&'static str, fn() -> Result<f64, MathError>);
    let metered: &[Case] = &[
        ("bessel_j_nu(40.3, 35.0)", || bessel_j_nu(40.3, 35.0)),
        ("bessel_y_nu(40.3, 35.0)", || bessel_y_nu(40.3, 35.0)),
        ("bessel_i_nu_scaled(40.3, 35.0)", || bessel_i_nu_scaled(40.3, 35.0)),
        ("bessel_k_nu_scaled(40.3, 35.0)", || bessel_k_nu_scaled(40.3, 35.0)),
        ("bessel_i_scaled(40, 35.0)", || bessel_i_scaled(40, 35.0)),
        ("bessel_k_scaled(40, 35.0)", || bessel_k_scaled(40, 35.0)),
        ("spherical_bessel_j(40, 35.0)", || spherical_bessel_j(40, 35.0)),
        ("spherical_bessel_y(40, 35.0)", || spherical_bessel_y(40, 35.0)),
        ("spherical_bessel_i(40, 35.0)", || spherical_bessel_i(40, 35.0)),
        ("spherical_bessel_k(40, 35.0)", || spherical_bessel_k(40, 35.0)),
    ];
    for &(label, f) in metered {
        let reference = f().unwrap();
        let (ok, work, exc) = with_math_work_budget(50_000, f);
        assert!(!exc, "{label} should fit in 50_000 steps");
        assert!(work > 10, "{label} should meter > 10 steps, got {work}");
        assert_eq!(ok.unwrap().to_bits(), reference.to_bits(), "{label} must be bit-identical under budget");

        let (aborted, _, hit) = with_math_work_budget(work - 1, f);
        assert!(hit, "{label} should exceed budget {}", work - 1);
        assert!(matches!(aborted, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })), "{label}: {aborted:?}");
    }
}

#[test]
fn bessel_branch_seams_are_continuous_across_all_transitions() {
    // oracle: analytical continuity (Lipschitz derivative bound across Temme/CF2/Hankel/Miller/series seams).
    let eps = 1e-8_f64;
    for &nu in &[-1.75_f64, -0.25, 0.249_999, 0.250_001, 0.33, 2.75] {
        for &seam in &[2.0_f64, 35.0, 40.0] {
            let x_lo = seam - eps;
            let x_hi = seam + eps;
            let j_lo = bessel_j_nu(nu, x_lo).unwrap();
            let j_hi = bessel_j_nu(nu, x_hi).unwrap();
            assert!((j_hi - j_lo).abs() <= 1e-6 * j_lo.abs().max(1.0), "J_{nu} seam at {seam}: {j_lo} vs {j_hi}");

            let y_lo = bessel_y_nu(nu, x_lo).unwrap();
            let y_hi = bessel_y_nu(nu, x_hi).unwrap();
            assert!((y_hi - y_lo).abs() <= 1e-6 * y_lo.abs().max(1.0), "Y_{nu} seam at {seam}: {y_lo} vs {y_hi}");

            let is_lo = bessel_i_nu_scaled(nu, x_lo).unwrap();
            let is_hi = bessel_i_nu_scaled(nu, x_hi).unwrap();
            assert!((is_hi - is_lo).abs() <= 1e-6 * is_lo.abs().max(1.0), "Is_{nu} seam at {seam}: {is_lo} vs {is_hi}");

            let ks_lo = bessel_k_nu_scaled(nu, x_lo).unwrap();
            let ks_hi = bessel_k_nu_scaled(nu, x_hi).unwrap();
            assert!((ks_hi - ks_lo).abs() <= 1e-6 * ks_lo.abs().max(1.0), "Ks_{nu} seam at {seam}: {ks_lo} vs {ks_hi}");
        }
    }
    for n in [1_u32, 2, 5] {
        for &seam in &[1.0_f64, 35.0, 40.0] {
            let sj_lo = spherical_bessel_j(n, seam - eps).unwrap();
            let sj_hi = spherical_bessel_j(n, seam + eps).unwrap();
            assert!((sj_hi - sj_lo).abs() <= 1e-6 * sj_lo.abs().max(1.0), "j_{n} seam at {seam}: {sj_lo} vs {sj_hi}");

            let si_lo = spherical_bessel_i(n, seam - eps).unwrap();
            let si_hi = spherical_bessel_i(n, seam + eps).unwrap();
            assert!((si_hi - si_lo).abs() <= 1e-6 * si_lo.abs().max(1.0), "i_{n} seam at {seam}: {si_lo} vs {si_hi}");
        }
    }
}

#[test]
fn bessel_small_and_subnormal_x_preserve_finite_values_without_overflow() {
    // oracle: analytical DLMF §10.16.1, §10.30.2, §10.39.2 (half-integer closed forms and K_1 ~ 1/x).
    let k1_s = bessel_k_scaled(1, 1e-250).unwrap();
    assert!(k1_s.is_finite() && (k1_s - 1e250).abs() <= 1e-13 * 1e250, "bessel_k_scaled(1, 1e-250) = {k1_s:e}");

    let exp_k_half_250 = FRAC_PI_2.sqrt() / 1e-250_f64.sqrt();
    let k_half_250 = bessel_k_nu(0.5, 1e-250).unwrap();
    assert!(k_half_250.is_finite() && (k_half_250 - exp_k_half_250).abs() <= 1e-13 * exp_k_half_250, "K_0.5(1e-250) = {k_half_250:e}");

    let exp_k_3half_180 = (FRAC_PI_2.sqrt() / 1e-180_f64.sqrt()) / 1e-180_f64;
    let k_3half_180 = bessel_k_nu(1.5, 1e-180).unwrap();
    assert!(k_3half_180.is_finite() && (k_3half_180 - exp_k_3half_180).abs() <= 1e-13 * exp_k_3half_180, "K_1.5(1e-180) = {k_3half_180:e}");

    // Subnormal x = f64::from_bits(1) (~4.94e-324): sqrt(x) ~ 2.22e-162 is normal, so nu = ±0.5 are finite.
    let sub = f64::from_bits(1);
    let exp_y_half = -(FRAC_2_PI.sqrt() / sub.sqrt());
    let exp_k_half = FRAC_PI_2.sqrt() / sub.sqrt();
    let exp_j_mhalf = FRAC_2_PI.sqrt() / sub.sqrt();
    let exp_i_mhalf = FRAC_2_PI.sqrt() / sub.sqrt();

    let y_half_sub = bessel_y_nu(0.5, sub).unwrap();
    assert!(y_half_sub.is_finite() && (y_half_sub - exp_y_half).abs() <= 1e-13 * exp_y_half.abs(), "Y_0.5(sub) = {y_half_sub:e}");

    let k_half_sub = bessel_k_nu(0.5, sub).unwrap();
    assert!(k_half_sub.is_finite() && (k_half_sub - exp_k_half).abs() <= 1e-13 * exp_k_half, "K_0.5(sub) = {k_half_sub:e}");

    let ks_half_sub = bessel_k_nu_scaled(0.5, sub).unwrap();
    assert!(ks_half_sub.is_finite() && (ks_half_sub - exp_k_half).abs() <= 1e-13 * exp_k_half, "Ks_0.5(sub) = {ks_half_sub:e}");

    let j_mhalf_sub = bessel_j_nu(-0.5, sub).unwrap();
    assert!(j_mhalf_sub.is_finite() && (j_mhalf_sub - exp_j_mhalf).abs() <= 1e-13 * exp_j_mhalf, "J_-0.5(sub) = {j_mhalf_sub:e}");

    let i_mhalf_sub = bessel_i_nu(-0.5, sub).unwrap();
    assert!(i_mhalf_sub.is_finite() && (i_mhalf_sub - exp_i_mhalf).abs() <= 1e-13 * exp_i_mhalf, "I_-0.5(sub) = {i_mhalf_sub:e}");

    let is_mhalf_sub = bessel_i_nu_scaled(-0.5, sub).unwrap();
    assert!(is_mhalf_sub.is_finite() && (is_mhalf_sub - exp_i_mhalf).abs() <= 1e-13 * exp_i_mhalf, "Is_-0.5(sub) = {is_mhalf_sub:e}");
}

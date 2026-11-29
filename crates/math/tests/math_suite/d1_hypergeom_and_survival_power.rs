//! Independent D1 edge-regime oracle tests for `curvebook_math::special::hypergeom` (`hyp1f1`,
//! `confluent_u`, `hyp2f1`) and `curvebook_math::dist::survival_power` (Schoenfeld 1983,
//! Freedman 1982, and Collett 2015 sample-size conversion).
//!
//! Provenance:
//! - Hypergeometric edge-regime references were independently computed in 200-to-600-digit
//!   arbitrary-precision arithmetic via Python 3 `decimal` directly from defining power series,
//!   DLMF §13.2.7 / §13.2.42 / §13.6.4 / §13.7.2 / §13.7.3, and DLMF §15.4.6 / §15.4.20 / §15.8.1
//!   / §15.8.10, cross-checked against closed-form identities where available.
//! - Log-rank survival power and extreme-allocation benchmarks were independently derived in
//!   200-digit Python `decimal` and cross-checked in base R 4.5.2 (`qnorm`).

use curvebook_math::dist::survival_power::{
    freedman_logrank_detectable_hr, freedman_logrank_events, freedman_logrank_power, schoenfeld_logrank_detectable_hr, schoenfeld_logrank_events,
    schoenfeld_logrank_power, survival_sample_size_from_events,
};
use curvebook_math::error::MathError;
use curvebook_math::special::hypergeom::{confluent_u, hyp1f1, hyp2f1};

fn assert_rel_close(label: &str, actual: f64, expected: f64, rel_tol: f64) {
    assert!(actual.is_finite(), "{label}: expected finite {expected:.16e}, got {actual:?}");
    let denom = expected.abs().max(f64::MIN_POSITIVE);
    let rel_err = (actual - expected).abs() / denom;
    assert!(rel_err <= rel_tol, "{label}: actual={actual:.16e}, expected={expected:.16e}, rel_err={rel_err:.3e} > tol={rel_tol:.1e}");
}

#[test]
fn confluent_u_large_positive_parameters_avoid_laplace_cutoff() {
    // DLMF §13.6.4 exact identity: U(a, a + 1, x) = x^{-a}.
    // At x = 1.0, the Laplace integrand mode sits at x * t0 = a; previously `ln_xt > 6.7`
    // truncated the entire integral to 0.0 for a >= 812.
    for &a in &[700.0_f64, 750.0, 800.0, 812.0, 850.0, 1_000.0, 5_000.0] {
        let actual = confluent_u(a, a + 1.0, 1.0).unwrap();
        assert_rel_close(&format!("U({a}, {}, 1.0)", a + 1.0), actual, 1.0, 1e-10);
    }

    // Non-unit x = 1.001 exact closed form U(a, a + 1, 1.001) = 1.001^{-a} (400-digit Decimal).
    let x_cases: &[(f64, f64)] = &[(800.0, 4.495_086_118_748_296_6e-1), (850.0, 4.275_965_008_396_175_3e-1), (1_000.0, 3.680_633_042_887_770_4e-1)];
    for &(a, expected) in x_cases {
        let actual = confluent_u(a, a + 1.0, 1.001).unwrap();
        assert_rel_close(&format!("U({a}, {}, 1.001)", a + 1.0), actual, expected, 1e-11);
    }

    // Non-trivial large-a and large-b 400-digit Decimal oracles (DLMF §13.2.42 limit b +/- 1e-40).
    assert_rel_close("U(800, 800, 1)", confluent_u(800.0, 800.0, 1.0).unwrap(), 1.249_998_044_439_731_6e-3, 1e-11);
    assert_rel_close("U(1, 150, 1)", confluent_u(1.0, 150.0, 1.0).unwrap(), 6.948_808_853_609_044e258, 1e-11);

    // x == 0 with large negative b: exact DLMF §13.2.18 U(a, b, 0) = Gamma(1 - b) / Gamma(a - b + 1),
    // which overflows raw `gamma()` for b <= -171.
    assert_rel_close("U(1, -200.5, 0)", confluent_u(1.0, -200.5, 0.0).unwrap(), 1.0 / 201.5, 1e-13);
    assert_rel_close("U(2, -200.5, 0)", confluent_u(2.0, -200.5, 0.0).unwrap(), 1.0 / (201.5 * 202.5), 1e-13);
}

#[test]
fn confluent_u_polynomial_handles_large_negative_b_and_rejects_excessive_degree() {
    // 600-digit Decimal exact values (DLMF §13.2.7; cross-checked via Kummer reflection U(-250, -180, 1) = U(-69, 182, 1)).
    // Previously `U(-250, -180, 1)` suffered `Inf * 0 = NaN` in the direct binomial-Pochhammer sum.
    let poly_cases: &[(f64, f64, f64, f64, f64)] = &[
        (-250.0, -180.0, 1.0, -6.076_617_332_079_036e160, 1e-12),
        (-50.0, 10.0, 100.0, -3.813_616_009_918_506e83, 1e-12),
        (-50.0, -30.5, 1.0, -6.814_263_668_103_97e49, 1e-11),
        (-50.0, -30.5, -1.0, -2.562_562_970_995_834_5e48, 1e-11),
        (-50.0, -60.5, -1.0, 2.382_227_716_724_679_6e75, 1e-11),
    ];
    for &(a, b, x, expected, tol) in poly_cases {
        let actual = confluent_u(a, b, x).unwrap();
        assert_rel_close(&format!("U({a}, {b}, {x})"), actual, expected, tol);
    }

    // Excessive polynomial degree must fail fast with NotConverged instead of an O(deg^2) hang.
    let err = confluent_u(-100_000.0, 1.0, 1.0).unwrap_err();
    assert!(matches!(err, MathError::NotConverged { .. }), "expected NotConverged, got {err:?}");
}

#[test]
fn confluent_u_negative_non_integer_a_matches_400_digit_oracles_across_all_b_x_regimes() {
    // 400-to-500-digit Python `decimal` references via DLMF §13.2.42 (with +/- 1e-40 limits for
    // exact integer b = 1, 20 agreeing to 40 digits) and DLMF §13.7.3 asymptotic series for
    // x = 200, 500 (certified to <= 1e-100 relative truncation error). Previously direct downward
    // `a`-recurrence suffered 7.15% to 106x relative error whenever b >> x.
    let cases: &[(f64, f64, f64, f64)] = &[
        (-60.7, 20.5, 0.01, -1.100_710_152_764_077_3e138),
        (-60.7, 20.5, 1.0, -1.683_854_567_790_07e101),
        (-60.7, 20.5, 200.0, -1.098_617_428_676_008e121),
        (-60.7, 20.5, 500.0, 6.449_896_016_540_726e158),
        (-60.5, 20.5, 1.0, -8.633_008_710_534_338e100),
        (-60.7, 20.0, 1.0, -4.751_604_948_435_298e100),
        (-60.7, 1.0, 1.0, 4.898_907_157_717_18e82),
        (-30.3, 15.5, 0.5, -5.893_228_572_669_83e47),
        (-30.3, -15.5, 0.5, 1.342_747_954_031_850_9e23),
        (-80.3, 0.5, 100.0, 6.214_549_630_261_387e139),
        (-10.3, 50.5, 500.0, 1.671_384_691_160_829e27),
        (-60.7, 100.5, 500.0, 1.767_521_199_397_440_4e152),
    ];
    for &(a, b, x, expected) in cases {
        let actual = confluent_u(a, b, x).unwrap();
        assert_rel_close(&format!("U({a}, {b}, {x})"), actual, expected, 1e-11);
    }
}

#[test]
fn hyp1f1_negative_b_and_large_negative_x_match_200_digit_oracles() {
    // 200-digit Python `decimal` references via Kummer's first transformation (DLMF §13.2.39)
    // and exact closed forms:
    //   M(1, 2, z) = (exp(z) - 1) / z
    //   M(0.5, 1.5, -z) = sqrt(pi) / (2 * sqrt(z)) * erf(sqrt(z))
    // Previously `b < 0` and `x <= -700` bypassed Kummer, causing catastrophic cancellation,
    // `NotConverged`, or `NaN`.
    let cases: &[(f64, f64, f64, f64, f64)] = &[
        (1.0, -0.5, -40.0, -4.007_571_111_527_024e-2, 1e-12),
        (1.0, -0.5, -60.0, -2.610_745_746_837_193_6e-2, 1e-12),
        (10.0, -0.5, -50.0, 3.747_892_268_453_533e-9, 1e-12),
        (-5.5, -2.5, -40.0, -3.950_218_449_598_336e8, 1e-12),
        (1.0, 2.0, -701.0, 1.426_533_523_537_803_2e-3, 1e-12),
        (1.0, 2.0, -800.0, 1.25e-3, 1e-12),
        (0.5, 1.5, -800.0, 3.133_285_343_288_750_4e-2, 1e-12),
        (1.0, -0.5, -800.0, -1.880_885_154_960_657e-3, 1e-12),
        (-50.5, 0.5, -650.0, 2.453_309_937_374_125e79, 1e-11),
        (1.0, 2.0, -1e6, 1.0e-6, 1e-12),
        (0.5, 1.5, -1e6, 8.862_269_254_527_58e-4, 1e-12),
        (1.0, -0.5, -1e6, -1.500_003_750_013_127e-6, 1e-11),
        (1e-16, 600.0, 1_000.0, 1.042_822_244_121_725_4e24, 1e-11),
    ];
    for &(a, b, x, expected, tol) in cases {
        let actual = hyp1f1(a, b, x).unwrap();
        assert_rel_close(&format!("1F1({a}; {b}; {x})"), actual, expected, tol);
    }
}

#[test]
fn hyp2f1_large_c_exact_pfaff_symmetry_euler_endpoints_and_outside_strip_match_oracles() {
    // 1) Large c at x = 1 and 0.5 < x < 1 (previously overflowed `gamma(c)` to NaN for c >= 101).
    assert_rel_close("2F1(1, 1; 101; 1)", hyp2f1(1.0, 1.0, 101.0, 1.0).unwrap(), 100.0 / 99.0, 1e-13);
    assert_rel_close("2F1(1, 1; 300.5; 1)", hyp2f1(1.0, 1.0, 300.5, 1.0).unwrap(), 299.5 / 298.5, 1e-13);
    assert_rel_close("2F1(1, 1; 101.5; 0.75)", hyp2f1(1.0, 1.0, 101.5, 0.75).unwrap(), 1.007_499_717_379_604_8, 1e-12);
    assert_rel_close("2F1(1, 1; 101.0; 0.75)", hyp2f1(1.0, 1.0, 101.0, 0.75).unwrap(), 1.007_537_401_532_957_7, 1e-12);

    // 2) Exact Pfaff complement 1 - w = 1 / (1 - x) and bit-for-bit (a, b) symmetry at x = -1e17.
    // Closed forms:
    //   2F1(1.5, 1; 2; -z) = 2 * (1 - (1 + z)^{-1/2}) / z
    //   2F1(1, 1; 2; -z)   = ln(1 + z) / z
    let sym_ab = hyp2f1(1.5, 1.0, 2.0, -1e17).unwrap();
    let sym_ba = hyp2f1(1.0, 1.5, 2.0, -1e17).unwrap();
    assert_eq!(sym_ab.to_bits(), sym_ba.to_bits(), "hyp2f1 must be bit-for-bit symmetric in (a, b)");
    assert_rel_close("2F1(1.5, 1; 2; -1e17)", sym_ab, 1.999_999_993_675_444_7e-17, 1e-12);
    assert_rel_close("2F1(1, 1; 2; -1e17)", hyp2f1(1.0, 1.0, 2.0, -1e17).unwrap(), 3.914_394_658_089_877_6e-16, 1e-12);

    // 3) Endpoint-safe Euler integral & exact integer-d cases with tiny b or tiny (c - b)
    // (previously truncated 68%-96% of mass via `arg.abs() > 700.0`).
    // Includes BOTH exact integer d (DLMF §15.8.10) and near-integer d = m + 1e-5 (directly
    // exercising the tanh-sinh Euler integral!).
    let endpoint_cases: &[(f64, f64, f64, f64, f64)] = &[
        (1.0, 0.001, 1.001, 0.75, 1.001_385_316_735_361_2),
        (1.0, 0.001, 1.001_01, 0.75, 1.001_385_297_369_299),
        (0.5, 0.01, 1.51, 0.9, 1.004_671_574_466_701_9),
        (0.5, 0.01, 1.510_01, 0.9, 1.004_671_531_313_432_5),
        (1.0, 0.999, 1.001, 0.75, 3.988_932_809_485_61),
        (1.0, 0.999, 1.001_01, 0.75, 3.988_877_628_923_764),
        (1.0, 1e-8, 1.0 + 1e-8, 0.99, 1.000_000_046_051_701_8),
        (1.0, 1e-8, 1.000_010_01, 0.99, 1.000_000_046_050_482_5),
        (1.0, 1.0 - 1e-8, 1.0, 0.95, 1.999_999_940_085_355_4e1),
        (1.0, 1.0, 2.0, 0.9999, 9.211_261_498_125_996),
        (0.5, 0.5, 1.0, 0.999, 3.081_960_708_698_815),
    ];
    for &(a, b, c, x, expected) in endpoint_cases {
        let actual = hyp2f1(a, b, c, x).unwrap();
        assert_rel_close(&format!("2F1({a}, {b}; {c}; {x})"), actual, expected, 1e-11);
        // Verify exact (a, b) symmetry on every case.
        assert_eq!(actual.to_bits(), hyp2f1(b, a, c, x).unwrap().to_bits());
    }

    // 4) Exact integer and near-integer d = c - a - b OUTSIDE both Euler strips (negative a, b,
    // and negative/tiny c), previously failing with NotConverged or falling back to slow series.
    let outside_strip_cases: &[(f64, f64, f64, f64, f64, f64)] = &[
        (-0.5, -0.5, 1.0, 0.995, 1.271_653_557_648_336_8, 1e-12),
        (-0.5, -0.5, 1.000_01, 0.995, 1.271_650_681_484_156, 1e-11),
        (-0.5, -0.5, 1e-5, 0.995, 3.147_079_611_235_506_3e4, 1e-11),
        (-1.5, -1.5, -1.999_99, 0.995, 3.751_612_453_407_26e3, 1e-10),
        (-1.25, -1.25, -1.5, 0.995, 9.888_657_950_946_75e-2, 1e-12),
        (-1.25, -1.25, -3.5, 0.995, 3.715_764_840_259_35, 1e-12),
    ];
    for &(a, b, c, x, expected, tol) in outside_strip_cases {
        let actual = hyp2f1(a, b, c, x).unwrap();
        assert_rel_close(&format!("2F1({a}, {b}; {c}; {x})"), actual, expected, tol);
    }
}

#[test]
fn survival_power_extreme_allocation_ratios_and_unattainable_power_guards() {
    // 1) Extreme allocation ratio k = 1e307: drift -> 0, so power must equal alpha (0.05),
    // never overflowing `total_events * k` into false power 1.0.
    assert_rel_close("schoenfeld power two-sided k=1e307", schoenfeld_logrank_power(100.0, 0.5, 0.05, 1e307, true).unwrap(), 0.05, 1e-12);
    assert_rel_close("freedman power two-sided k=1e307", freedman_logrank_power(100.0, 0.5, 0.05, 1e307, true).unwrap(), 0.05, 1e-12);
    assert_rel_close("schoenfeld power one-sided k=1e307", schoenfeld_logrank_power(100.0, 0.5, 0.05, 1e307, false).unwrap(), 0.05, 1e-12);
    assert_rel_close("freedman power one-sided k=1e307", freedman_logrank_power(100.0, 2.0, 0.05, 1e307, false).unwrap(), 0.05, 1e-12);

    // 2) Extreme allocation ratio k = 1e200: 200-digit Decimal & R 4.5.2 benchmarks (previously
    // overflowed `(1 + k)^2` or `(1 + k * HR)^2` into Err).
    assert_rel_close("schoenfeld events k=1e200", schoenfeld_logrank_events(0.5, 0.05, 0.80, 1e200, true).unwrap(), 1.633_641_481_471_773e201, 1e-10);
    assert_rel_close(
        "freedman events HR=2 k=1e200",
        freedman_logrank_events(2.0, 0.05, 0.80, 1e200, true).unwrap(),
        3.139_551_893_739_635_3e201,
        1e-10,
    );
    assert_rel_close(
        "freedman events HR=0.5 k=1e200",
        freedman_logrank_events(0.5, 0.05, 0.80, 1e200, true).unwrap(),
        7.848_879_734_349_088e200,
        1e-10,
    );

    // Arm-relabeling invariance (HR, k) <-> (1/HR, 1/k) at extreme k = 1e100 and 1e200.
    for &(hr, k) in &[(0.5_f64, 1e100_f64), (2.0, 1e200)] {
        let s1 = schoenfeld_logrank_events(hr, 0.05, 0.80, k, true).unwrap();
        let s2 = schoenfeld_logrank_events(1.0 / hr, 0.05, 0.80, 1.0 / k, true).unwrap();
        assert_rel_close(&format!("schoenfeld symmetry ({hr}, {k})"), s1, s2, 1e-12);

        let f1 = freedman_logrank_events(hr, 0.05, 0.80, k, true).unwrap();
        let f2 = freedman_logrank_events(1.0 / hr, 0.05, 0.80, 1.0 / k, true).unwrap();
        assert_rel_close(&format!("freedman symmetry ({hr}, {k})"), f1, f2, 1e-12);
    }

    // 3) Detectable HR at extreme k = 1e307: Schoenfeld HR > 1 overflows -> DomainError (never
    // false Ok(1.0)); Freedman HR > 1 is unattainable -> DomainError; Freedman HR < 1 matches
    // 200-digit Decimal & R 4.5.2 benchmark 1.1287458399349917e-153.
    assert!(matches!(schoenfeld_logrank_detectable_hr(100.0, 0.05, 0.80, 1e307, true, true), Err(MathError::DomainError { .. })));
    assert!(matches!(schoenfeld_logrank_detectable_hr(100.0, 0.05, 0.80, 1e307, true, false), Err(MathError::DomainError { .. })));
    assert!(matches!(freedman_logrank_detectable_hr(100.0, 0.05, 0.80, 1e307, true, true), Err(MathError::DomainError { .. })));
    assert_rel_close(
        "freedman detectable HR<1 k=1e307",
        freedman_logrank_detectable_hr(100.0, 0.05, 0.80, 1e307, true, false).unwrap(),
        1.128_745_839_934_991_7e-153,
        1e-10,
    );

    // 4) Sample-size conversion at extreme k = 1e200 must stay finite (previously Inf/Inf = NaN).
    let (n1, n2, total_n) = survival_sample_size_from_events(66.0, 0.7, 0.5, 1e200).unwrap();
    assert_rel_close("sample_size total_n k=1e200", total_n, 132.0, 1e-13);
    assert_rel_close("sample_size n2 k=1e200", n2, 132.0, 1e-13);
    assert_rel_close("sample_size n1 k=1e200", n1, 1.32e-198, 1e-13);

    // 5) Reject unattainable target power <= alpha for BOTH two-sided and one-sided tests
    // (previously two-sided `power <= alpha` with `power > alpha/2` passed `sum_z > 0` silently).
    for &two_sided in &[true, false] {
        for &bad_power in &[0.03_f64, 0.04, 0.05] {
            assert!(matches!(
                schoenfeld_logrank_events(0.5, 0.05, bad_power, 1.0, two_sided),
                Err(MathError::InvalidParameter { name: "power", .. })
            ));
            assert!(matches!(freedman_logrank_events(0.5, 0.05, bad_power, 1.0, two_sided), Err(MathError::InvalidParameter { name: "power", .. })));
            assert!(matches!(
                schoenfeld_logrank_detectable_hr(100.0, 0.05, bad_power, 1.0, two_sided, false),
                Err(MathError::InvalidParameter { name: "power", .. })
            ));
            assert!(matches!(
                freedman_logrank_detectable_hr(100.0, 0.05, bad_power, 1.0, two_sided, true),
                Err(MathError::InvalidParameter { name: "power", .. })
            ));
        }
    }
}

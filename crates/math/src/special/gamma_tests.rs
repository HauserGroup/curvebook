//! Unit tests for `crates/math/src/special/gamma.rs` covering DLMF Ch. 5 identities,
//! edge cases (`NaN`, `±Inf`, `-0.0`, subnormals, poles, huge arguments), and work-budget metering.

use super::{
    beta, deviance_bd0, digamma, factorial, gamma, ln_beta, ln_choose, ln_factorial, ln_gamma, ln_gamma_sign, pochhammer, polygamma, trigamma,
};
use crate::error::MathError;
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, with_math_work_budget};

#[test]
fn ln_gamma_exact_at_half_and_integers_and_near_zeros() {
    assert_eq!(ln_gamma(1.0).unwrap(), 0.0);
    assert_eq!(ln_gamma(2.0).unwrap(), 0.0);
    let half = gamma(0.5).unwrap();
    assert!((half - std::f64::consts::PI.sqrt()).abs() < 1e-15);

    // Derivative at x = 1 is -gamma_euler; use binary-exact offset u = 2^-40 so 1.0 + u has zero rounding.
    let u = 2.0_f64.powi(-40);
    let tiny = ln_gamma(1.0 + u).unwrap();
    let expected_tiny = -std::f64::consts::EULER_GAMMA * u + (std::f64::consts::PI * std::f64::consts::PI / 12.0) * u * u;
    assert!((tiny - expected_tiny).abs() < 1e-27, "tiny={tiny:.17e} vs {expected_tiny:.17e}");

    let g10 = gamma(10.0).unwrap();
    assert!((g10 - 362_880.0).abs() < 1e-9);
    assert!((gamma(-0.5).unwrap() - (-2.0 * std::f64::consts::PI.sqrt())).abs() < 1e-14);
}

#[test]
fn ln_beta_large_arguments_avoid_cancellation() {
    // B(0.5, 0.5) = pi
    assert!((beta(0.5, 0.5).unwrap() - std::f64::consts::PI).abs() < 1e-15);
    // Large imbalanced: ln B(1e8, 0.5) = ln Gamma(0.5) - (ln Gamma(1e8 + 0.5) - ln Gamma(1e8))
    // ~ 0.5 ln(pi) - 0.5 ln(1e8) = 0.5 * ln(pi / 1e8).
    let lb = ln_beta(1e8, 0.5).unwrap();
    let expected = 0.5 * (std::f64::consts::PI / 1e8).ln() + 1.0 / (8.0 * 1e8);
    assert!((lb - expected).abs() < 1e-14, "lb={lb}, expected={expected}");
}

#[test]
fn digamma_and_ln_choose_identities() {
    // psi(1) = -Euler_gamma, psi(0.5) = -Euler_gamma - 2 ln 2
    assert!((digamma(1.0).unwrap() + std::f64::consts::EULER_GAMMA).abs() < 1e-15);
    assert!((digamma(0.5).unwrap() - (-std::f64::consts::EULER_GAMMA - 2.0 * 2.0_f64.ln())).abs() < 1e-15);
    assert!((ln_choose(10, 3).unwrap().exp() - 120.0).abs() < 1e-12);
    assert!((ln_factorial(20).exp() - 2_432_902_008_176_640_000.0).abs() / 2.43e18 < 1e-15);
}

#[test]
fn deviance_bd0_avoids_ratio_underflow_overflow_and_propagates_nan() {
    // oracle: analytical Loader (2000) definition bd0(x, np) = x * (ln(x) - ln(np) - 1) + np.
    let under = deviance_bd0(1e-200, 1e200);
    assert!((under - 1e200).abs() <= 1e-15 * 1e200, "under={under:e}");

    let over = deviance_bd0(1e200, 1e-200);
    let expected_over = 1e200_f64 * (400.0 * std::f64::consts::LN_10 - 1.0);
    assert!(over.is_finite() && (over - expected_over).abs() <= 2e-15 * expected_over, "over={over:e} vs {expected_over:e}");

    let sub = deviance_bd0(f64::from_bits(1), 1e200);
    assert!((sub - 1e200).abs() <= 1e-15 * 1e200, "sub={sub:e}");
    let big = deviance_bd0(1e308, 1e307);
    let expected_big = 1e308_f64 * (std::f64::consts::LN_10 - 0.9);
    assert!(big.is_finite() && (big - expected_big).abs() <= 2e-15 * expected_big, "big={big:e} vs {expected_big:e}");

    assert_eq!(deviance_bd0(0.0, 1e200), 1e200);
    assert!(deviance_bd0(f64::NAN, 1.0).is_nan());
    assert!(deviance_bd0(1.0, f64::NAN).is_nan());
}

#[test]
fn ln_gamma_sign_edge_cases_poles_subnormals_and_huge_arguments() {
    // oracle: analytical DLMF §5.5.E3 (Euler reflection) and §5.7.1 (Gamma(x) ~ 1/x as x -> 0).
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -1.0, -2.0, -100.0, -1e100, -1e308] {
        assert!(matches!(ln_gamma_sign(bad), Err(MathError::DomainError { name: "x", .. })), "expected DomainError for x={bad:?}");
    }

    // Positive subnormals and tiny negative subnormals.
    for &tiny in &[5e-324_f64, f64::MIN_POSITIVE, 1e-20] {
        let (lg_p, sg_p) = ln_gamma_sign(tiny).unwrap();
        assert_eq!(sg_p, 1);
        assert!((lg_p - (-tiny.ln())).abs() <= 1e-14 * (-tiny.ln()));

        let (lg_n, sg_n) = ln_gamma_sign(-tiny).unwrap();
        assert_eq!(sg_n, -1);
        assert!((lg_n - (-tiny.ln())).abs() <= 1e-14 * (-tiny.ln()));
    }

    // Negative half-integers alternate sign: Gamma(-0.5) < 0, Gamma(-1.5) > 0, Gamma(-2.5) < 0.
    let (lg_m05, sg_m05) = ln_gamma_sign(-0.5).unwrap();
    assert_eq!(sg_m05, -1);
    assert!((lg_m05 - (2.0 * std::f64::consts::PI.sqrt()).ln()).abs() < 1e-14);

    let (lg_m15, sg_m15) = ln_gamma_sign(-1.5).unwrap();
    assert_eq!(sg_m15, 1);
    assert!((lg_m15 - (4.0 / 3.0 * std::f64::consts::PI.sqrt()).ln()).abs() < 1e-14);

    // Huge positive arguments: 1e100 finite, 1e308 overflows ln|Gamma(x)| cleanly to +Inf.
    let (lg_100, sg_100) = ln_gamma_sign(1e100).unwrap();
    assert_eq!(sg_100, 1);
    assert!(lg_100.is_finite() && lg_100 > 0.0);
    let (lg_308, sg_308) = ln_gamma_sign(1e308).unwrap();
    assert_eq!(sg_308, 1);
    assert_eq!(lg_308, f64::INFINITY);
}

#[test]
fn factorial_exact_table_and_domain_bounds() {
    // oracle: analytical DLMF §5.2.E1 (n! = Gamma(n + 1)).
    // Every integer factorial 0..=22 fits with <= 53 odd-factor bits and is exact in f64.
    let mut exact = 1_u128;
    for n in 0..=22_u32 {
        if n >= 2 {
            exact *= u128::from(n);
        }
        assert_eq!(factorial(n).unwrap(), exact as f64, "exact factorial({n}) mismatch");
    }
    assert!(factorial(170).unwrap().is_finite());
    assert!(matches!(factorial(171), Err(MathError::DomainError { name: "n", value }) if value == 171.0));
    assert!(matches!(factorial(u32::MAX), Err(MathError::DomainError { name: "n", .. })));
}

#[test]
fn trigamma_identities_reflection_and_edge_cases() {
    // oracle: analytical DLMF §5.15 (psi_1(1) = pi^2/6, psi_1(1/2) = pi^2/2, recurrence, reflection, duplication).
    let pi_sq = std::f64::consts::PI * std::f64::consts::PI;
    assert!((trigamma(1.0).unwrap() - pi_sq / 6.0).abs() < 1e-15);
    assert!((trigamma(2.0).unwrap() - (pi_sq / 6.0 - 1.0)).abs() < 1e-15);
    assert!((trigamma(0.5).unwrap() - pi_sq / 2.0).abs() < 1e-14);

    // Recurrence psi_1(x) - psi_1(x + 1) = 1 / x^2 and duplication psi_1(2x) = (psi_1(x) + psi_1(x + 0.5)) / 4.
    for x in [-2.3_f64, -0.25, 0.25, 1.5, 11.5, 12.0, 25.0] {
        let lhs = trigamma(x).unwrap() - trigamma(x + 1.0).unwrap();
        let rhs = 1.0 / (x * x);
        assert!((lhs - rhs).abs() <= 1e-13 * rhs.max(1.0), "recurrence at x={x}: {lhs} vs {rhs}");
    }
    for x in [0.75_f64, 5.5, 15.0] {
        let lhs = trigamma(2.0 * x).unwrap();
        let rhs = 0.25 * (trigamma(x).unwrap() + trigamma(x + 0.5).unwrap());
        assert!((lhs - rhs).abs() <= 1e-14 * rhs, "duplication at x={x}: {lhs} vs {rhs}");
    }

    // Reflection psi_1(1 - x) + psi_1(x) = (pi / sin(pi * x))^2.
    for x in [-0.25_f64, -0.5, -3.7, -12.3] {
        let lhs = trigamma(x).unwrap() + trigamma(1.0 - x).unwrap();
        let csc = std::f64::consts::PI / (std::f64::consts::PI * x).sin();
        let rhs = csc * csc;
        assert!((lhs - rhs).abs() <= 1e-13 * rhs, "reflection at x={x}: {lhs} vs {rhs}");
    }

    // Poles and non-finite inputs return DomainError.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -1.0, -10.0, -1e100, -1e308] {
        assert!(matches!(trigamma(bad), Err(MathError::DomainError { name: "x", .. })), "expected DomainError for x={bad:?}");
    }

    // Subnormals and huge positive arguments.
    assert_eq!(trigamma(5e-324).unwrap(), f64::INFINITY);
    assert_eq!(trigamma(-5e-324).unwrap(), f64::INFINITY);
    assert_eq!(trigamma(f64::MIN_POSITIVE).unwrap(), f64::INFINITY);
    assert_eq!(trigamma(-f64::MIN_POSITIVE).unwrap(), f64::INFINITY);
    assert!((trigamma(1e100).unwrap() - 1e-100).abs() <= 1e-114);
    assert_eq!(trigamma(1e308).unwrap(), 1.0 / 1e308);
}

#[test]
fn polygamma_orders_recurrence_overflow_and_domain_guards() {
    // oracle: analytical DLMF §5.15 (m=0 digamma, m=1 trigamma, recurrence psi^{(m)}(x+1) - psi^{(m)}(x) = (-1)^m m! / x^{m+1}).
    assert_eq!(polygamma(0, 2.5).unwrap().to_bits(), digamma(2.5).unwrap().to_bits());
    assert_eq!(polygamma(0, -0.5).unwrap().to_bits(), digamma(-0.5).unwrap().to_bits());
    assert_eq!(polygamma(1, 2.5).unwrap().to_bits(), trigamma(2.5).unwrap().to_bits());
    assert_eq!(polygamma(1, -0.5).unwrap().to_bits(), trigamma(-0.5).unwrap().to_bits());

    // Recurrence for m >= 2 across recurrence and asymptotic regimes.
    for (m, x) in [(2_u32, 0.75_f64), (2, 15.0), (3, 1.25), (4, 2.5), (5, 20.0), (10, 5.0)] {
        let lhs = polygamma(m, x + 1.0).unwrap() - polygamma(m, x).unwrap();
        let sign = if m % 2 == 0 { 1.0 } else { -1.0 };
        let rhs = sign * factorial(m).unwrap() / x.powi((m + 1) as i32);
        assert!((lhs - rhs).abs() <= 1e-13 * rhs.abs(), "m={m}, x={x}: {lhs} vs {rhs}");
    }

    // Domain rejection for m >= 2 at x <= 0 and non-finite inputs.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -0.5, -1.0, -1e100] {
        assert!(matches!(polygamma(2, bad), Err(MathError::DomainError { name: "x", .. })), "polygamma(2, {bad:?})");
        assert!(matches!(polygamma(5, bad), Err(MathError::DomainError { name: "x", .. })), "polygamma(5, {bad:?})");
    }

    // Subnormals, huge x, and large m (overflow/underflow cleanly without panics).
    assert_eq!(polygamma(2, 5e-324).unwrap(), f64::NEG_INFINITY);
    assert_eq!(polygamma(3, 5e-324).unwrap(), f64::INFINITY);
    assert_eq!(polygamma(2, f64::MIN_POSITIVE).unwrap(), f64::NEG_INFINITY);
    assert_eq!(polygamma(2, 1e100).unwrap(), -1e-200);
    assert_eq!(polygamma(2, 1e308).unwrap(), 0.0);
    assert_eq!(polygamma(200, 1.0).unwrap(), f64::NEG_INFINITY);
    assert_eq!(polygamma(201, 1.0).unwrap(), f64::INFINITY);
    assert_eq!(polygamma(u32::MAX, 1.0).unwrap(), f64::INFINITY);
    assert_eq!(polygamma(u32::MAX, 1e20).unwrap(), 0.0);
}

#[test]
fn pochhammer_identities_negative_integers_and_edge_cases() {
    // oracle: analytical DLMF §5.2.E4–E5 ((a)_0 = 1, (1)_n = n!, (-m)_n = (-1)^n m!/(m-n)!, zero hits).
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(pochhammer(bad, 0), Err(MathError::DomainError { name: "a", .. })));
        assert!(matches!(pochhammer(bad, 5), Err(MathError::DomainError { name: "a", .. })));
    }

    assert_eq!(pochhammer(0.0, 0).unwrap(), 1.0);
    assert_eq!(pochhammer(-0.0, 0).unwrap(), 1.0);
    assert_eq!(pochhammer(-5.0, 0).unwrap(), 1.0);
    assert_eq!(pochhammer(1e308, 0).unwrap(), 1.0);
    assert_eq!(pochhammer(-0.0, 1).unwrap(), 0.0);
    assert!(!pochhammer(-0.0, 1).unwrap().is_sign_negative());

    // Zero hits when a in {0, -1, ..., -(n - 1)}.
    assert_eq!(pochhammer(0.0, 5).unwrap(), 0.0);
    assert_eq!(pochhammer(-3.0, 4).unwrap(), 0.0);
    assert_eq!(pochhammer(-3.0, 100).unwrap(), 0.0);

    // Exact negative-integer reflection (-m)_n = (-1)^n m! / (m - n)! across both small and large n.
    assert_eq!(pochhammer(-3.0, 3).unwrap(), -6.0);
    assert_eq!(pochhammer(-3.0, 2).unwrap(), 6.0);
    assert_eq!(pochhammer(-5.0, 3).unwrap(), -60.0);
    let p_neg100 = pochhammer(-100.0, 100).unwrap();
    let f100 = factorial(100).unwrap();
    assert!((p_neg100 - f100).abs() <= 1e-13 * f100, "(-100)_100={p_neg100:e} vs 100!={f100:e}");
    let p_neg101 = pochhammer(-101.0, 101).unwrap();
    let f101 = factorial(101).unwrap();
    assert!((p_neg101 + f101).abs() <= 1e-13 * f101, "(-101)_101={p_neg101:e} vs -101!={f101:e}");

    // (1)_n == n! across direct and log-gamma regimes.
    for n in [0_u32, 1, 10, 64, 65, 100, 170] {
        let got = pochhammer(1.0, n).unwrap();
        let want = factorial(n).unwrap();
        assert!((got - want).abs() <= 1e-13 * want, "(1)_{n}: got {got:e} vs {want:e}");
    }

    // Subnormal a and huge a.
    assert_eq!(pochhammer(5e-324, 2).unwrap(), 5e-324);
    assert!((pochhammer(5e-324, 10).unwrap() - 5e-324 * factorial(9).unwrap()).abs() <= 1e-320);
    let p_sub_100 = pochhammer(5e-324, 100).unwrap();
    let want_sub_100 = 5e-324 * factorial(99).unwrap();
    assert!((p_sub_100 - want_sub_100).abs() <= 1e-13 * want_sub_100);
    assert_eq!(pochhammer(1e100, 5).unwrap(), f64::INFINITY);
    assert_eq!(pochhammer(-1e100, 5).unwrap(), f64::NEG_INFINITY);
    assert_eq!(pochhammer(1e308, 100).unwrap(), f64::INFINITY);
}

#[test]
fn trigamma_polygamma_and_pochhammer_work_budget_abort_and_bit_identity() {
    // oracle: analytical (exact bit-identity between unmetered and budgeted special evaluation).
    type Case = (&'static str, fn() -> Result<f64, MathError>);
    let cases: &[Case] = &[
        ("trigamma(0.5)", || trigamma(0.5)),
        ("trigamma(-0.5)", || trigamma(-0.5)),
        ("polygamma(2, 0.5)", || polygamma(2, 0.5)),
        ("polygamma(5, 1.0)", || polygamma(5, 1.0)),
        ("pochhammer(1.5, 40)", || pochhammer(1.5, 40)),
    ];

    for &(label, f) in cases {
        let reference = f().unwrap();
        let (budgeted, work, exceeded) = with_math_work_budget(10_000, f);
        assert!(!exceeded, "{label} should fit in 10_000 steps");
        assert!(work >= 10, "{label} expected >= 10 metered steps, got {work}");
        assert_eq!(budgeted.unwrap().to_bits(), reference.to_bits(), "{label} must be bit-identical when budgeted");

        let (aborted, _, hit) = with_math_work_budget(work - 1, f);
        assert!(hit, "{label} must set exceeded at budget {}", work - 1);
        assert!(
            matches!(aborted, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })),
            "{label} must abort with WORK_BUDGET_ALGORITHM, got {aborted:?}"
        );
    }
}

//! Regression and analytical-oracle tests for R42.1 special-function subnormal and asymptotic
//! early-outs across `erf`, `gamma`, `bessel`, `inc_gamma`, `inc_beta`, and `hypergeom`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 5 (§5.7, §5.11), Ch. 7 (§7.6,
//!   §7.12), Ch. 8 (§8.7, §8.9, §8.17), Ch. 10 (§10.7, §10.8, §10.17, §10.30, §10.31, §10.40),
//!   Ch. 13 (§13.2, §13.7), Ch. 15 (§15.2, §15.6).

use std::f64::consts::{EULER_GAMMA, FRAC_2_PI, LN_2, PI};

use curvebook_math::error::MathError;
use curvebook_math::special::{
    aln1p_minus_arg, bessel_i, bessel_j, bessel_k, bessel_y, confluent_u, digamma, erfc, erfcx, gamma, hyp1f1, hyp2f1, ln_gamma, ln_reg_beta_xy,
    ln_reg_gamma_p, ln_reg_gamma_q, reg_beta_xy, reg_gamma_p, reg_gamma_q, stirling_err, with_math_work_budget,
};

const SUBNORMAL: f64 = f64::from_bits(1); // ~4.9406564584124654e-324 (5e-324)
const INV_SQRT_PI: f64 = 0.564_189_583_547_756_3;

#[test]
fn erf_erfc_and_erfcx_subnormal_asymptotic_and_boundary_early_outs() {
    // oracle: analytical DLMF §7.6.1 & §7.12.1 (erfcx(x) ~ 1/(sqrt(pi)*x), erfc/erfcx -> 1 near 0).
    for &x in &[1e10_f64, 1e100, 1e155, 1e308, f64::MAX] {
        let got = erfcx(x);
        let expected = INV_SQRT_PI / x;
        assert!(got.is_finite() && got > 0.0, "erfcx({x:e}) = {got:e}");
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected.max(SUBNORMAL), "erfcx({x:e}): {got:e} vs {expected:e}");
    }

    for &x in &[SUBNORMAL, -SUBNORMAL, f64::MIN_POSITIVE, -f64::MIN_POSITIVE, 1e-308, -1e-308, 1e-18, -1e-18] {
        assert_eq!(erfc(x), 1.0, "erfc({x:e})");
        assert_eq!(erfcx(x), 1.0, "erfcx({x:e})");
    }

    for &x in &[27.6_f64, 100.0, 1e100, 1e308] {
        assert_eq!(erfc(x), 0.0, "erfc({x:e})");
    }
    for &x in &[-6.3_f64, -100.0, -1e100, -1e308] {
        assert_eq!(erfc(x), 2.0, "erfc({x:e})");
    }

    // Boundary continuity just inside cutoffs: erfc(27.0) is nonzero subnormal, erfc(-5.5) < 2.0.
    assert!(erfc(27.0) > 0.0);
    assert!(erfc(-5.5) < 2.0 && erfc(-5.5) > 1.999_999_999_999_99);
}

#[test]
fn gamma_ln_gamma_digamma_stirling_and_aln1p_early_outs() {
    // oracle: analytical DLMF §5.7.1, §5.7.6, §5.11.1–§5.11.3.
    for &z in &[1e9_f64, 1e100, 1e308] {
        let got = stirling_err(z);
        let expected = (1.0 / 12.0) / z;
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected.max(SUBNORMAL), "stirling_err({z:e}): {got:e} vs {expected:e}");
    }

    // aln1p_minus_arg must not overflow b / a into +Inf when a is subnormal/tiny.
    assert_eq!(aln1p_minus_arg(SUBNORMAL, 1.0), -1.0);
    assert_eq!(aln1p_minus_arg(f64::MIN_POSITIVE, 1.0), -1.0);
    assert!((aln1p_minus_arg(1e-308, 1e10) - (-1e10)).abs() <= 1e-14 * 1e10);

    // ln_gamma near 0+: ln Gamma(x) = -ln(x) + O(x).
    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308, 1e-17] {
        let got = ln_gamma(x).unwrap();
        let expected = -x.ln();
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected, "ln_gamma({x:e}): {got} vs {expected}");
    }

    // gamma near 0 (both signs) and past overflow threshold.
    assert_eq!(gamma(SUBNORMAL).unwrap(), f64::INFINITY);
    assert_eq!(gamma(-SUBNORMAL).unwrap(), f64::NEG_INFINITY);
    for &x in &[1e-308_f64, -1e-308, 1e-17, -1e-17] {
        let got = gamma(x).unwrap();
        let expected = 1.0 / x;
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected.abs(), "gamma({x:e}): {got:e} vs {expected:e}");
    }
    let gamma_max_finite = 171.624_376_956_302_7_f64;
    assert!(gamma(gamma_max_finite).unwrap().is_finite());
    assert_eq!(gamma(gamma_max_finite.next_up()).unwrap(), f64::INFINITY);
    assert_eq!(gamma(1e100).unwrap(), f64::INFINITY);
    assert_eq!(gamma(1e308).unwrap(), f64::INFINITY);
    assert!(matches!(gamma(0.0), Err(MathError::DomainError { name: "x", .. })));

    // digamma near 0 (both signs) and large x.
    assert_eq!(digamma(SUBNORMAL).unwrap(), f64::NEG_INFINITY);
    assert_eq!(digamma(-SUBNORMAL).unwrap(), f64::INFINITY);
    for &x in &[1e-308_f64, -1e-308, 1e-18, -1e-18] {
        let got = digamma(x).unwrap();
        let expected = -1.0 / x;
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected.abs(), "digamma({x:e}): {got:e} vs {expected:e}");
    }
    for &x in &[1e17_f64, 1e100, 1e308] {
        let got = digamma(x).unwrap();
        let expected = x.ln();
        assert!((got - expected).abs() <= 2.0 * f64::EPSILON * expected, "digamma({x:e}): {got} vs {expected}");
    }
    assert!(matches!(digamma(0.0), Err(MathError::DomainError { name: "x", .. })));
}

#[test]
fn bessel_subnormal_and_asymptotic_early_outs_and_work_bounds() {
    // oracle: analytical DLMF §10.7.3–4, §10.8.1–2, §10.17.3–4, §10.30.1–2, §10.31.1–2, §10.40.1–2.
    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308, 1e-10] {
        let (j0, w_j0, exc) = with_math_work_budget(4, || bessel_j(0, x));
        assert!(!exc && w_j0 == 1);
        assert_eq!(j0.unwrap(), 1.0);

        let (j1, w_j1, exc) = with_math_work_budget(4, || bessel_j(1, x));
        assert!(!exc && w_j1 == 1);
        assert_eq!(j1.unwrap(), 0.5 * x);

        let (i0, w_i0, exc) = with_math_work_budget(4, || bessel_i(0, x));
        assert!(!exc && w_i0 == 1);
        assert_eq!(i0.unwrap(), 1.0);

        let (i1, w_i1, exc) = with_math_work_budget(4, || bessel_i(1, x));
        assert!(!exc && w_i1 == 1);
        assert_eq!(i1.unwrap(), 0.5 * x);

        // Y_0(x) ~ (2/pi) * (ln(x/2) + gamma), K_0(x) ~ -(ln(x/2) + gamma).
        let (y0, w_y0, exc) = with_math_work_budget(4, || bessel_y(0, x));
        assert!(!exc && w_y0 == 1);
        let exp_y0 = FRAC_2_PI * (x.ln() - LN_2 + EULER_GAMMA);
        assert!((y0.unwrap() - exp_y0).abs() <= 4.0 * f64::EPSILON * exp_y0.abs());

        let (y1, w_y1, exc) = with_math_work_budget(4, || bessel_y(1, x));
        assert!(!exc && w_y1 == 1);
        let exp_y1 = -FRAC_2_PI / x;
        if exp_y1.is_finite() {
            assert!((y1.unwrap() - exp_y1).abs() <= 4.0 * f64::EPSILON * exp_y1.abs());
        } else {
            assert_eq!(y1.unwrap(), f64::NEG_INFINITY);
        }

        let (k0, w_k0, exc) = with_math_work_budget(4, || bessel_k(0, x));
        assert!(!exc && w_k0 == 1);
        let exp_k0 = -((x.ln() - LN_2) + EULER_GAMMA);
        assert!((k0.unwrap() - exp_k0).abs() <= 4.0 * f64::EPSILON * exp_k0.abs());

        let (k1, w_k1, exc) = with_math_work_budget(4, || bessel_k(1, x));
        assert!(!exc && w_k1 == 1);
        let exp_k1 = 1.0 / x;
        if exp_k1.is_finite() {
            assert!((k1.unwrap() - exp_k1).abs() <= 4.0 * f64::EPSILON * exp_k1.abs());
        } else {
            assert_eq!(k1.unwrap(), f64::INFINITY);
        }
    }

    // Odd symmetry on negative subnormal.
    assert_eq!(bessel_j(0, -SUBNORMAL).unwrap(), 1.0);
    assert_eq!(bessel_i(0, -SUBNORMAL).unwrap(), 1.0);
    assert_eq!(bessel_j(1, -f64::MIN_POSITIVE).unwrap(), -0.5 * f64::MIN_POSITIVE);

    // m >= 2 && m <= MAX_RECURRENCE_ORDER && x < 1e-160 -> direct -Inf / +Inf without upward loop;
    // m > MAX_RECURRENCE_ORDER must still return Err(NotConverged).
    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308, 1e-161] {
        let (y2, w_y2, exc) = with_math_work_budget(4, || bessel_y(2, x));
        assert!(!exc && w_y2 == 1 && y2.unwrap() == f64::NEG_INFINITY);
        let (y_big, w_yb, exc) = with_math_work_budget(4, || bessel_y(200_000, x));
        assert!(!exc && w_yb == 1 && y_big.unwrap() == f64::NEG_INFINITY);
        let (k2, w_k2, exc) = with_math_work_budget(4, || bessel_k(2, x));
        assert!(!exc && w_k2 == 1 && k2.unwrap() == f64::INFINITY);
        let (k_big, w_kb, exc) = with_math_work_budget(4, || bessel_k(200_000, x));
        assert!(!exc && w_kb == 1 && k_big.unwrap() == f64::INFINITY);
    }
    assert!(matches!(bessel_y(200_001, SUBNORMAL), Err(MathError::NotConverged { algorithm: "bessel_y_upward", .. })));
    assert!(matches!(bessel_k(200_001, SUBNORMAL), Err(MathError::NotConverged { algorithm: "bessel_k_upward", .. })));

    // Large-x Hankel (no 8*x overflow or FRAC_2_PI/x underflow) and I_m / K_m overflow/underflow.
    for &x in &[1e100_f64, 1e308] {
        let j0 = bessel_j(0, x).unwrap();
        let y0 = bessel_y(0, x).unwrap();
        let j1 = bessel_j(1, x).unwrap();
        let y1 = bessel_y(1, x).unwrap();
        assert!(j0.is_finite() && y0.is_finite());
        // Exact Hankel envelope: J_0(x)^2 + Y_0(x)^2 = 2 / (pi * x).
        let env = j0.hypot(y0);
        let expected_env = FRAC_2_PI.sqrt() / x.sqrt();
        assert!((env - expected_env).abs() <= 1e-13 * expected_env, "x={x:e}: env={env:e} vs {expected_env:e}");
        let w = j1 * y0 - j0 * y1;
        let expected_w = FRAC_2_PI / x;
        assert!((w - expected_w).abs() <= 1e-12 * expected_w, "x={x:e}: W={w:e} vs {expected_w:e}");

        assert_eq!(bessel_i(0, x).unwrap(), f64::INFINITY);
        assert_eq!(bessel_i(1, -x).unwrap(), f64::NEG_INFINITY);
        assert_eq!(bessel_k(0, x).unwrap(), 0.0);
    }
    assert_eq!(bessel_i(0, 716.0).unwrap(), f64::INFINITY);
    assert_eq!(bessel_k(0, 747.0).unwrap(), 0.0);
}

#[test]
fn inc_gamma_and_inc_beta_early_outs_and_work_budgets() {
    // oracle: analytical DLMF §8.7.1, §8.9.2, §8.17.22 & Chernoff tail bounds.
    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308] {
        // Small a <= 0.05 series early-out: ln P(a, x) = a * ln(x) - ln Gamma(1 + a).
        let a_small = 0.01_f64;
        let (ln_p, work, exc) = with_math_work_budget(4, || ln_reg_gamma_p(a_small, x));
        assert!(!exc && work == 1, "ln_reg_gamma_p(0.01, {x:e}) took {work} steps");
        let expected = a_small * x.ln() - ln_gamma(1.0 + a_small).unwrap();
        assert!((ln_p.unwrap() - expected).abs() <= 1e-13 * expected.abs());

        // Moderate a > 0.05 series early-out: ln P(a, x) = a * ln(x) - x - ln Gamma(a + 1).
        let a_mod = 2.0_f64;
        let (ln_p2, work2, exc2) = with_math_work_budget(4, || ln_reg_gamma_p(a_mod, x));
        assert!(!exc2 && work2 == 1, "ln_reg_gamma_p(2.0, {x:e}) took {work2} steps");
        let expected2 = a_mod * x.ln() - ln_gamma(1.0 + a_mod).unwrap();
        assert!((ln_p2.unwrap() - expected2).abs() <= 1e-13 * expected2.abs());
    }

    // Legendre CF asymptotic early-out: x > 1e16 * max(a, 1).
    for &x in &[1e20_f64, 1e100, 1e308] {
        let (ln_q, work, exc) = with_math_work_budget(4, || ln_reg_gamma_q(1.0, x));
        assert!(!exc && work == 1, "ln_reg_gamma_q(1.0, {x:e}) took {work} steps");
        assert!((ln_q.unwrap() - (-x)).abs() <= 1e-13 * x);
    }

    // Probability-space tail bounds (< -750) in reg_gamma_p / reg_gamma_q execute in O(1).
    let (p_lo, w_plo, exc) = with_math_work_budget(4, || reg_gamma_p(1000.0, 1.0));
    assert!(!exc && w_plo == 1 && p_lo.unwrap() == 0.0);
    let (q_lo, w_qlo, exc) = with_math_work_budget(4, || reg_gamma_q(1000.0, 1.0));
    assert!(!exc && w_qlo == 1 && q_lo.unwrap() == 1.0);
    let (q_hi, w_qhi, exc) = with_math_work_budget(4, || reg_gamma_q(10.0, 1000.0));
    assert!(!exc && w_qhi == 1 && q_hi.unwrap() == 0.0);
    let (p_hi, w_phi, exc) = with_math_work_budget(4, || reg_gamma_p(10.0, 1000.0));
    assert!(!exc && w_phi == 1 && p_hi.unwrap() == 1.0);

    // inc_beta: a, b >= 1e8 and dev > 760 avoids 20,000-iter CF cliff completely.
    let (b_lo, w_blo, exc) = with_math_work_budget(4, || reg_beta_xy(0.4, 0.6, 1e9, 1e9));
    assert!(!exc && w_blo == 1 && b_lo.unwrap() == 0.0);
    let (b_hi, w_bhi, exc) = with_math_work_budget(4, || reg_beta_xy(0.6, 0.4, 1e9, 1e9));
    assert!(!exc && w_bhi == 1 && b_hi.unwrap() == 1.0);

    // inc_beta: probability-space deep tail bound (< -750) executes in O(1).
    let (bt_lo, w_btlo, exc) = with_math_work_budget(4, || reg_beta_xy(0.05, 0.95, 2000.0, 2000.0));
    assert!(!exc && w_btlo == 1 && bt_lo.unwrap() == 0.0);
    let (bt_hi, w_bthi, exc) = with_math_work_budget(4, || reg_beta_xy(0.95, 0.05, 2000.0, 2000.0));
    assert!(!exc && w_bthi == 1 && bt_hi.unwrap() == 1.0);

    // inc_beta: near-zero x early-out in ln_beta_continued_fraction.
    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308, 1e-20] {
        let (ln_b, work, exc) = with_math_work_budget(4, || ln_reg_beta_xy(x, 1.0, 2.0, 3.0));
        assert!(!exc && work == 1, "ln_reg_beta_xy({x:e}, 1, 2, 3) took {work} steps");
        // I_x(2, 3) = 6 x^2 + O(x^3) -> ln I_x(2, 3) = ln(6) + 2 ln(x).
        let expected = 6.0_f64.ln() + 2.0 * x.ln();
        assert!((ln_b.unwrap() - expected).abs() <= 1e-13 * expected.abs());
    }

    // Overflow-free a.max(1.0) <= 1e-8 * b.sqrt() check when a = 1e200, b = 1e300.
    let (big_p, _, exc) = with_math_work_budget(500, || reg_beta_xy(0.5, 0.5, 1e200, 1e300));
    assert!(!exc && big_p.unwrap() == 1.0);
}

#[test]
fn confluent_u_and_hyp1f1_subnormal_and_asymptotic_early_outs() {
    // oracle: analytical DLMF §13.2.2, §13.2.16–§13.2.22, §13.2.42, §13.7.2–§13.7.3.
    // 1. confluent_u tiny/subnormal a > 0 (U -> 1 when competing branch is negligible).
    for &a in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308] {
        for &(b, x) in &[(0.5_f64, 2.0_f64), (1.0, 2.0), (2.0, 2.0), (-3.0, 1.5)] {
            let (u, work, exc) = with_math_work_budget(4, || confluent_u(a, b, x));
            assert!(!exc && work == 1, "confluent_u({a:e}, {b}, {x}) took {work} steps");
            assert_eq!(u.unwrap(), 1.0, "U({a:e}, {b}, {x})");
        }
    }
    // Competing branch active when both a and x are tiny with b > 1:
    // U(a, 2, x) ~ 1 + a / x = 2; U(1e-308, 3, 1e-308) ~ a * Gamma(2) / x^2 = 1e308;
    // U(1e-308, 4, 1e-308) ~ a * Gamma(3) / x^3 = 2e616 -> +Inf.
    assert!((confluent_u(1e-308, 2.0, 1e-308).unwrap() - 2.0).abs() < 1e-14);
    assert!((confluent_u(SUBNORMAL, 2.0, SUBNORMAL).unwrap() - 2.0).abs() < 1e-14);
    let u_b3 = confluent_u(1e-308, 3.0, 1e-308).unwrap();
    assert!((u_b3 - 1e308).abs() <= 1e-12 * 1e308, "U(1e-308, 3, 1e-308) = {u_b3:e}");
    assert_eq!(confluent_u(1e-308, 4.0, 1e-308).unwrap(), f64::INFINITY);

    // 2. confluent_u subnormal/tiny x > 0 across b < 1, b == 1, b > 1.
    for &x in &[SUBNORMAL, f64::MIN_POSITIVE, 1e-308] {
        // b < 1: U(1, 0.5, x) -> Gamma(0.5) / Gamma(1.5) = 2.0.
        let (u_lt1, w, exc) = with_math_work_budget(4, || confluent_u(1.0, 0.5, x));
        assert!(!exc && w == 1);
        assert!((u_lt1.unwrap() - 2.0).abs() < 1e-14, "U(1, 0.5, {x:e})");

        // b == 0: U(1, 0, x) -> 1.0.
        let (u_0, w, exc) = with_math_work_budget(4, || confluent_u(1.0, 0.0, x));
        assert!(!exc && w == 1);
        assert!((u_0.unwrap() - 1.0).abs() < 1e-14, "U(1, 0, {x:e})");

        // b == 1: U(1, 1, x) = e^x E_1(x) -> -(ln(x) + gamma).
        let (u_eq1, w, exc) = with_math_work_budget(4, || confluent_u(1.0, 1.0, x));
        assert!(!exc && w == 1);
        let exp_u11 = -(x.ln() + EULER_GAMMA);
        assert!((u_eq1.unwrap() - exp_u11).abs() <= 1e-13 * exp_u11, "U(1, 1, {x:e})");

        // 1 < b < 2: U(1, 1.5, x) -> sqrt(pi) / sqrt(x).
        let (u_15, w, exc) = with_math_work_budget(4, || confluent_u(1.0, 1.5, x));
        assert!(!exc && w == 1);
        let exp_u15 = PI.sqrt() / x.sqrt();
        assert!((u_15.unwrap() - exp_u15).abs() <= 1e-13 * exp_u15, "U(1, 1.5, {x:e})");

        // b == 2: U(1, 2, x) -> 1 / x.
        let (u_2, w, exc) = with_math_work_budget(4, || confluent_u(1.0, 2.0, x));
        assert!(!exc && w == 1);
        let exp_u2 = 1.0 / x;
        if exp_u2.is_finite() {
            assert!((u_2.unwrap() - exp_u2).abs() <= 1e-13 * exp_u2, "U(1, 2, {x:e})");
        } else {
            assert_eq!(u_2.unwrap(), f64::INFINITY);
        }
    }

    // 3. confluent_u large-x 1-term asymptotic early-out.
    for &x in &[1e100_f64, 1e308] {
        let (u, work, exc) = with_math_work_budget(4, || confluent_u(0.5, 1.0, x));
        assert!(!exc && work == 1, "confluent_u(0.5, 1, {x:e}) took {work} steps");
        let expected = 1.0 / x.sqrt();
        assert!((u.unwrap() - expected).abs() <= 1e-13 * expected);
    }

    // 4. hyp1f1 strictly positive series overflow early-out (previously 16,384-iter NotConverged).
    for &x in &[20_000.0_f64, 1e100, 1e308] {
        let (m, work, exc) = with_math_work_budget(256, || hyp1f1(1.0, 2.0, x));
        assert!(!exc && work <= 200, "hyp1f1(1, 2, {x:e}) took {work} steps");
        assert_eq!(m.unwrap(), f64::INFINITY);
    }

    // 5. hyp1f1 subnormal pairing (x / b_k) and near-zero x early-out.
    assert_eq!(hyp1f1(1.0, SUBNORMAL, SUBNORMAL).unwrap(), 2.0);
    assert_eq!(hyp1f1(1.0, 1e-308, 1e-308).unwrap(), 2.0);
    assert_eq!(hyp1f1(-1.0, SUBNORMAL, SUBNORMAL).unwrap(), 0.0);
    for &x in &[SUBNORMAL, -SUBNORMAL, f64::MIN_POSITIVE, 1e-308, -1e-308] {
        let (m, work, exc) = with_math_work_budget(4, || hyp1f1(1.5, 2.5, x));
        assert!(!exc && work == 1, "hyp1f1(1.5, 2.5, {x:e}) took {work} steps");
        assert_eq!(m.unwrap(), 1.0);
        // Non-integer negative b must also succeed at subnormal x without false underflow error.
        let (m_neg_b, work_nb, exc_nb) = with_math_work_budget(4, || hyp1f1(1.0, -2.5, x));
        assert!(!exc_nb && work_nb == 1 && m_neg_b.unwrap() == 1.0);
    }

    // 6. hyp1f1 large negative x 1-term asymptotic early-out: M(1, 2, -z) = (1 - e^{-z}) / z -> 1 / z.
    for &z in &[1e100_f64, 1e308] {
        let (m, work, exc) = with_math_work_budget(4, || hyp1f1(1.0, 2.0, -z));
        assert!(!exc && work == 1, "hyp1f1(1, 2, -{z:e}) took {work} steps");
        let expected = 1.0 / z;
        assert!((m.unwrap() - expected).abs() <= 1e-13 * expected);
    }
}

#[test]
fn hyp2f1_subnormal_tiny_param_and_large_param_early_outs() {
    // oracle: analytical DLMF §15.2.1, §15.4.6, §15.6.1.
    // 1. Tiny/subnormal |a| or |b| on |x| < 1 (including near x = 1 where Euler quadrature would clip).
    for &tiny in &[SUBNORMAL, -SUBNORMAL, f64::MIN_POSITIVE, 1e-308, -1e-308] {
        for &x in &[-0.5_f64, 0.5, 0.9, 0.99] {
            let (v, work, exc) = with_math_work_budget(4, || hyp2f1(tiny, 0.5, 1.0, x));
            assert!(!exc && work == 1, "hyp2f1({tiny:e}, 0.5, 1.0, {x}) took {work} steps");
            assert_eq!(v.unwrap(), 1.0);
            let (v_sym, work_s, exc_s) = with_math_work_budget(4, || hyp2f1(0.5, tiny, 1.0, x));
            assert!(!exc_s && work_s == 1 && v_sym.unwrap() == 1.0);
        }
    }

    // Verify we do NOT falsely early-out to 1.0 when (other - c) > 0 amplifies (1 - x)^{-(other - c)}:
    // Even though |a * b / c| * |x| / (1 - x) = 3.33e-17 <= 0.25 * eps,
    // 2F1(5e-21, 10; 1.5; 0.999) ~ (Gamma(1.5)*Gamma(8.5)/(Gamma(5e-21)*Gamma(10))) * 0.001^{-8.5} ~ 5.4e3 != 1.0.
    let amplified = hyp2f1(5e-21, 10.0, 1.5, 0.999).unwrap();
    assert!(amplified > 1e3, "expected amplified > 1e3, got {amplified}");

    // 2. Euler-integral endpoint concentration for tiny (c - b) reached via Pfaff on x < -0.5:
    // 2F1(1, 0.5; 0.5 + 1e-20; -10) -> (1 - (-10))^{-1} = 1 / 11 (via DLMF §15.4.6).
    let near_eq = hyp2f1(1.0, 0.5, 0.5 + 1e-20, -10.0).unwrap();
    assert!((near_eq - 1.0 / 11.0).abs() <= 1e-13 / 11.0, "got {near_eq}");

    // 3. Subnormal c and x pairing: 2F1(1, 1; 5e-324; 5e-324) = 2.0, 2F1(-1, 1; 5e-324; 5e-324) = 0.0.
    assert_eq!(hyp2f1(1.0, 1.0, SUBNORMAL, SUBNORMAL).unwrap(), 2.0);
    assert_eq!(hyp2f1(1.0, 1.0, 1e-308, 1e-308).unwrap(), 2.0);
    assert_eq!(hyp2f1(-1.0, 1.0, SUBNORMAL, SUBNORMAL).unwrap(), 0.0);
}

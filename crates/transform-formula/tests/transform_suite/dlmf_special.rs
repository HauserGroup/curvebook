use curvebook_math::special;
use curvebook_transform_formula::{
    FormulaEvalBudget, FormulaValue, ScalarEnv, TableEvalContext, TransformError, eval_column_expr_with_budget, eval_scalar_expr,
    evaluate_formula_for_sheet, parse_formula,
};

use super::common::{ExpectVal, assert_approx, assert_formula_first, empty, mv_sheet, num};

fn eval_scalar(expr: &str) -> Result<FormulaValue, TransformError> {
    eval_scalar_expr(&parse_formula(expr).unwrap(), &ScalarEnv::default())
}

fn eval_num(expr: &str) -> f64 {
    eval_scalar(expr)
        .unwrap_or_else(|e| panic!("formula `{expr}` failed: {e:?}"))
        .as_finite_f64()
        .unwrap_or_else(|| panic!("formula `{expr}` returned Missing"))
}

fn assert_missing(expr: &str) {
    assert_eq!(eval_scalar(expr).unwrap(), FormulaValue::Missing, "`{expr}` expected Missing");
}

fn assert_parity(formulas: &[&str], expected: f64, tol: f64) {
    for &expr in formulas {
        let actual = eval_num(expr);
        assert_approx(actual, expected, tol);
    }
}

#[test]
fn dlmf_ch5_gamma_polygamma_and_combinatorial_parity() {
    assert_parity(&["trigamma(2.5)", "TRIGAMMA(2.5)"], special::trigamma(2.5).unwrap(), 1e-14);
    assert_parity(&["polygamma(0, 2.5)", "POLYGAMMA(0, 2.5)"], special::polygamma(0, 2.5).unwrap(), 1e-14);
    assert_parity(&["polygamma(3, 1.75)"], special::polygamma(3, 1.75).unwrap(), 1e-13);
    assert_parity(&["pochhammer(2.5, 4)", "POCHHAMMER(2.5, 4)"], special::pochhammer(2.5, 4).unwrap(), 1e-12);
    assert_parity(&["pochhammer(-3.5, 5)"], special::pochhammer(-3.5, 5).unwrap(), 1e-12);
    assert_parity(&["lnbeta(2.5, 3.5)", "betaln(2.5, 3.5)", "BETALN(2.5, 3.5)"], special::ln_beta(2.5, 3.5).unwrap(), 1e-14);
    assert_parity(&["lnfact(20)", "lnfactorial(20)", "factln(20)", "LNFACT(20)"], special::ln_factorial(20), 1e-13);
    assert_parity(&["lnfact(1e15)"], special::ln_factorial(1_000_000_000_000_000), 1e-6);
    assert_parity(&["lnchoose(100, 37)", "LNCHOOSE(100, 37)"], special::ln_choose(100, 37).unwrap(), 1e-13);
    assert_parity(&["lnchoose(1e15, 5)"], special::ln_choose(1_000_000_000_000_000, 5).unwrap(), 1e-10);
}

#[test]
fn dlmf_ch7_error_faddeeva_voigt_and_dawson_parity() {
    assert_parity(&["erfcx(3.5)", "ERFCX(3.5)"], special::erfcx(3.5), 1e-14);
    assert_parity(&["erfcx(-2.0)"], special::erfcx(-2.0), 1e-12);
    assert_parity(&["erfinv(0.75)", "erf_inv(0.75)", "ERF_INV(0.75)"], special::erf_inv(0.75).unwrap(), 1e-14);
    assert_parity(&["erfcinv(0.25)", "erfc_inv(0.25)", "ERFC_INV(0.25)"], special::erfc_inv(0.25).unwrap(), 1e-14);
    assert_parity(&["erfi(1.5)", "ERFI(1.5)"], special::erfi(1.5).unwrap(), 1e-13);
    assert_parity(&["dawson(1.25)", "DAWSON(1.25)"], special::dawson(1.25), 1e-14);
    assert_parity(
        &["voigt(0.4, 0.8, 0.3)", "voigt_profile(0.4, 0.8, 0.3)", "VOIGT(0.4, 0.8, 0.3)"],
        special::voigt_profile(0.4, 0.8, 0.3).unwrap(),
        1e-14,
    );
    let (w_re, w_im) = special::faddeeva_w(1.2, 0.7).unwrap();
    assert_parity(&["faddeeva_re(1.2, 0.7)", "FADDEEVA_RE(1.2, 0.7)"], w_re, 1e-14);
    assert_parity(&["faddeeva_im(1.2, 0.7)", "FADDEEVA_IM(1.2, 0.7)"], w_im, 1e-14);
}

#[test]
fn dlmf_lambert_w_and_exp_trig_integrals_parity() {
    assert_parity(&["lambertw(2.0)", "lambertw0(2.0)", "lambert_w0(2.0)", "LAMBERTW(2.0)"], special::lambert_w0(2.0).unwrap(), 1e-14);
    assert_parity(&["lambertwm1(-0.2)", "lambert_wm1(-0.2)"], special::lambert_wm1(-0.2).unwrap(), 1e-14);
    assert_parity(&["lambertw0_offset(1e-6)", "lambert_w0_branch_offset(1e-6)"], special::lambert_w0_branch_offset(1e-6).unwrap(), 1e-14);
    assert_parity(&["lambertwm1_offset(1e-6)", "lambert_wm1_branch_offset(1e-6)"], special::lambert_wm1_branch_offset(1e-6).unwrap(), 1e-14);

    assert_parity(&["expint_e1(1.5)", "e1(1.5)", "E1(1.5)"], special::expint_e1(1.5).unwrap(), 1e-14);
    assert_parity(&["expint_e1_scaled(1.5)", "e1x(1.5)", "E1X(1.5)"], special::expint_e1_scaled(1.5).unwrap(), 1e-14);
    assert_parity(&["expint_ei(2.25)", "ei(2.25)", "EI(2.25)"], special::expint_ei(2.25).unwrap(), 1e-13);
    assert_parity(&["expint_ei(-1.25)", "ei(-1.25)"], special::expint_ei(-1.25).unwrap(), 1e-14);
    assert_parity(&["expint_en(3, 1.5)", "expint(3, 1.5)", "EXPINT(3, 1.5)"], special::expint_en(3, 1.5).unwrap(), 1e-14);
    assert_parity(&["expint_en_scaled(3, 1.5)"], special::expint_en_scaled(3, 1.5).unwrap(), 1e-14);
    assert_parity(&["si(2.5)", "sine_integral(2.5)", "SI(2.5)"], special::sine_integral(2.5).unwrap(), 1e-14);
    assert_parity(&["ci(2.5)", "cosine_integral(2.5)", "CI(2.5)"], special::cosine_integral(2.5).unwrap(), 1e-14);
}

#[test]
fn dlmf_ch10_bessel_real_scaled_and_spherical_parity() {
    // Integer orders stay identical to bessel_{j,y,i,k}.
    assert_parity(&["besselj(3, 4.5)", "besselj_nu(3, 4.5)"], special::bessel_j(3, 4.5).unwrap(), 1e-14);
    assert_parity(&["bessely(2, 4.5)", "bessely_nu(2, 4.5)"], special::bessel_y(2, 4.5).unwrap(), 1e-14);
    assert_parity(&["besseli(2, 3.0)", "besseli_nu(2, 3.0)"], special::bessel_i(2, 3.0).unwrap(), 1e-13);
    assert_parity(&["besselk(2, 3.0)", "besselk_nu(2, 3.0)"], special::bessel_k(2, 3.0).unwrap(), 1e-14);

    // Real and negative fractional orders via bessel_*_nu.
    assert_parity(&["besselj(0.5, 2.5)", "besselj_nu(0.5, 2.5)"], special::bessel_j_nu(0.5, 2.5).unwrap(), 1e-14);
    assert_parity(&["besselj(-1.25, 3.5)", "besselj_nu(-1.25, 3.5)"], special::bessel_j_nu(-1.25, 3.5).unwrap(), 1e-14);
    assert_parity(&["bessely(0.75, 2.5)", "bessely_nu(0.75, 2.5)"], special::bessel_y_nu(0.75, 2.5).unwrap(), 1e-14);
    assert_parity(&["besseli(1.5, 2.0)", "besseli_nu(1.5, 2.0)"], special::bessel_i_nu(1.5, 2.0).unwrap(), 1e-14);
    assert_parity(&["besselk(-2.25, 2.5)", "besselk_nu(-2.25, 2.5)"], special::bessel_k_nu(-2.25, 2.5).unwrap(), 1e-14);

    // Exponentially scaled modified Bessel.
    assert_parity(
        &["besselix(2.5, 50.0)", "besseli_scaled(2.5, 50.0)", "besseli_nu_scaled(2.5, 50.0)"],
        special::bessel_i_nu_scaled(2.5, 50.0).unwrap(),
        1e-14,
    );
    assert_parity(
        &["besselkx(2.5, 50.0)", "besselk_scaled(2.5, 50.0)", "besselk_nu_scaled(2.5, 50.0)"],
        special::bessel_k_nu_scaled(2.5, 50.0).unwrap(),
        1e-14,
    );

    // Spherical Bessel.
    assert_parity(&["sph_besselj(4, 3.2)", "spherical_bessel_j(4, 3.2)"], special::spherical_bessel_j(4, 3.2).unwrap(), 1e-14);
    assert_parity(&["sph_bessely(4, 3.2)", "spherical_bessel_y(4, 3.2)"], special::spherical_bessel_y(4, 3.2).unwrap(), 1e-14);
    assert_parity(&["sph_besseli(4, 2.0)", "spherical_bessel_i(4, 2.0)"], special::spherical_bessel_i(4, 2.0).unwrap(), 1e-14);
    assert_parity(&["sph_besselk(4, 2.0)", "spherical_bessel_k(4, 2.0)"], special::spherical_bessel_k(4, 2.0).unwrap(), 1e-14);
}

#[test]
fn dlmf_ch18_orthogonal_polynomials_and_clenshaw_parity() {
    assert_parity(&["legendre_p(5, 0.35)"], special::legendre_p(5, 0.35).unwrap(), 1e-14);
    assert_parity(&["legendre_p_deriv(5, 0.35)"], special::legendre_p_and_deriv(5, 0.35).unwrap().1, 1e-13);
    assert_parity(&["chebyshev_t(6, 0.4)"], special::chebyshev_t(6, 0.4).unwrap(), 1e-14);
    assert_parity(&["chebyshev_u(6, 0.4)"], special::chebyshev_u(6, 0.4).unwrap(), 1e-14);
    assert_parity(&["laguerre_l(4, 1.5)"], special::laguerre_l(4, 0.0, 1.5).unwrap(), 1e-13);
    assert_parity(&["laguerre_l(4, 2.25, 1.5)"], special::laguerre_l(4, 2.25, 1.5).unwrap(), 1e-13);
    assert_parity(&["hermite_h(5, 0.8)"], special::hermite_h(5, 0.8).unwrap(), 1e-12);
    assert_parity(&["hermite_he(5, 0.8)"], special::hermite_he(5, 0.8).unwrap(), 1e-13);

    // Clenshaw Chebyshev series: 2 args (constant) and multi-arg variadic.
    assert_parity(&["clenshaw_chebyshev(0.7, 3.25)"], special::clenshaw_chebyshev(&[3.25], 0.7), 1e-14);
    assert_parity(&["clenshaw_chebyshev(0.6, 1.0, -0.5, 0.25, 0.125)"], special::clenshaw_chebyshev(&[1.0, -0.5, 0.25, 0.125], 0.6), 1e-14);

    // Missing propagation in variadic clenshaw_chebyshev over a table.
    let sheet = mv_sheet("clenshaw-mv", &[("X", &[num(0.5), empty(), num(0.5)]), ("C1", &[num(2.0), num(2.0), empty()])]);
    let out = evaluate_formula_for_sheet("clenshaw_chebyshev(X, 1.0, C1, 0.5)", &sheet, None).unwrap();
    assert_approx(out[0].as_finite_f64().unwrap(), special::clenshaw_chebyshev(&[1.0, 2.0, 0.5], 0.5), 1e-14);
    assert_eq!(out[1], FormulaValue::Missing);
    assert_eq!(out[2], FormulaValue::Missing);
}

#[test]
fn dlmf_domain_order_cap_and_arity_rejection() {
    for bad in [
        // Ch. 5 invalid / out-of-domain / over-cap
        "trigamma(0)",
        "trigamma(-2)",
        "polygamma(-1, 2.0)",
        "polygamma(1.5, 2.0)",
        "polygamma(1001, 2.0)",
        "polygamma(2, 0.0)",
        "pochhammer(2.0, -1)",
        "pochhammer(2.0, 0.5)",
        "pochhammer(2.0, 10001)",
        "lnbeta(0, 1)",
        "lnbeta(-1, 2)",
        "lnfact(-1)",
        "lnfact(2.5)",
        "lnfact(1e15 + 1)",
        "lnchoose(5, 6)",
        "lnchoose(-1, 0)",
        "lnchoose(5.5, 2)",
        "lnchoose(1e15 + 1, 2)",
        // Ch. 7 invalid / out-of-domain
        "erfinv(1.0)",
        "erfinv(-1.0)",
        "erfinv(1.5)",
        "erfcinv(0.0)",
        "erfcinv(2.0)",
        "erfcinv(-0.1)",
        "voigt(0.0, 0.0, 0.0)",
        "voigt(0.0, -1.0, 0.5)",
        "voigt(0.0, 0.5, -1.0)",
        "faddeeva_re(1.0, -0.5)",
        "faddeeva_im(1.0, -0.5)",
        // §4.13 Lambert W out-of-domain
        "lambertw(-0.5)",
        "lambertwm1(0.0)",
        "lambertwm1(0.25)",
        "lambertwm1(-0.5)",
        "lambertw0_offset(-0.01)",
        "lambertwm1_offset(-0.01)",
        "lambertwm1_offset(0.5)",
        // Ch. 6 & §8.19 Exp / Trig integrals
        "expint_e1(0.0)",
        "expint_e1(-1.0)",
        "expint_e1_scaled(0.0)",
        "expint_ei(0.0)",
        "expint_en(-1, 1.0)",
        "expint_en(1.5, 1.0)",
        "expint_en(10001, 1.0)",
        "expint_en_scaled(10001, 1.0)",
        "ci(0.0)",
        "ci(-2.0)",
        // Ch. 10 Bessel order caps & domain errors
        "besselj(1001, 100.0)",
        "besselj(-1000.5, 10.0)",
        "besselj(0.5, -1.0)",
        "bessely(1000.5, 10.0)",
        "bessely(0.5, 0.0)",
        "besseli(1001, 10.0)",
        "besseli(0.5, -1.0)",
        "besselk(1001, 10.0)",
        "besselk(0.5, 0.0)",
        "besselix(1001, 10.0)",
        "besselix(0.5, -1.0)",
        "besselkx(1001, 10.0)",
        "besselkx(0.5, 0.0)",
        "sph_besselj(-1, 2.0)",
        "sph_besselj(1.5, 2.0)",
        "sph_besselj(1001, 2.0)",
        "sph_bessely(1001, 2.0)",
        "sph_bessely(0, 0.0)",
        "sph_besseli(-1, 2.0)",
        "sph_besseli(1001, 2.0)",
        "sph_besselk(1001, 2.0)",
        "sph_besselk(0, 0.0)",
        // Ch. 18 Orthogonal order caps & non-integer rejection
        "legendre_p(-1, 0.5)",
        "legendre_p(1.5, 0.5)",
        "legendre_p(10001, 0.5)",
        "legendre_p_deriv(10001, 0.5)",
        "chebyshev_t(-1, 0.5)",
        "chebyshev_t(10001, 0.5)",
        "chebyshev_u(2.5, 0.5)",
        "chebyshev_u(10001, 0.5)",
        "laguerre_l(-1, 1.0)",
        "laguerre_l(10001, 1.0)",
        "laguerre_l(10001, 0.5, 1.0)",
        "hermite_h(10001, 0.5)",
        "hermite_he(10001, 0.5)",
    ] {
        assert_missing(bad);
    }

    for wrong_arity in [
        "trigamma()",
        "trigamma(1, 2)",
        "polygamma(1)",
        "pochhammer(1)",
        "lnbeta(1)",
        "lnfact()",
        "lnchoose(5)",
        "voigt(0, 1)",
        "faddeeva_re(1)",
        "faddeeva_im(1, 2, 3)",
        "lambertw()",
        "expint_en(1)",
        "besselix(1)",
        "sph_besselj(1)",
        "laguerre_l(1)",
        "laguerre_l(1, 2, 3, 4)",
        "clenshaw_chebyshev(0.5)",
    ] {
        assert!(matches!(eval_scalar(wrong_arity), Err(TransformError::ArityMismatch { .. })), "`{wrong_arity}` should return ArityMismatch");
    }
}

#[test]
fn dlmf_short_names_still_resolve_as_column_identifiers() {
    let sheet = mv_sheet("short-idents", &[("e1", &[num(10.0)]), ("ei", &[num(20.0)]), ("si", &[num(30.0)]), ("ci", &[num(40.0)])]);
    assert_formula_first(&sheet, None, "e1 + ei + si + ci", ExpectVal::Num(100.0), 1e-12);
}

#[test]
fn dlmf_new_special_functions_enforce_work_budget_metering() {
    let rows = 15_usize;
    let xs_pos: Vec<_> = (0..rows).map(|i| num(1.5 + 0.1 * (i as f64))).collect();
    let xs_unit: Vec<_> = (0..rows).map(|i| num(-0.7 + 0.1 * (i as f64))).collect();
    let sheet_pos = mv_sheet("dlmf-budget-pos", &[("X", &xs_pos)]);
    let sheet_unit = mv_sheet("dlmf-budget-unit", &[("X", &xs_unit)]);

    type BudgetCase<'a> = (&'static str, &'a curvebook_doc::DataSheet, fn(f64) -> f64);
    let cases: &[BudgetCase<'_>] = &[
        ("pochhammer(X, 16)", &sheet_pos, |x| special::pochhammer(x, 16).unwrap()),
        ("polygamma(5, X)", &sheet_pos, |x| special::polygamma(5, x).unwrap()),
        ("besselk(50.5, X)", &sheet_pos, |x| special::bessel_k_nu(50.5, x).unwrap()),
        ("besselix(50.5, X)", &sheet_pos, |x| special::bessel_i_nu_scaled(50.5, x).unwrap()),
        ("sph_besselj(150, X)", &sheet_pos, |x| special::spherical_bessel_j(150, x).unwrap()),
        ("expint_en(300, X)", &sheet_pos, |x| special::expint_en(300, x).unwrap()),
        ("legendre_p(400, X)", &sheet_unit, |x| special::legendre_p(400, x).unwrap()),
        ("laguerre_l(300, 0.5, X)", &sheet_pos, |x| special::laguerre_l(300, 0.5, x).unwrap()),
    ];

    for &(formula, sheet, reference_fn) in cases {
        let ctx = TableEvalContext::new(sheet, None);
        let expr = parse_formula(formula).unwrap();

        // Measure exact metered special-function work across all rows plus argument-evaluation ops.
        let arg_count = match &expr {
            curvebook_transform_formula::Expr::Call { args, .. } => args.len(),
            _ => 1,
        };
        let is_unit = std::ptr::eq(sheet, &sheet_unit);
        let mut exact_work = arg_count * rows;
        let mut expected = Vec::with_capacity(rows);
        for i in 0..rows {
            let x = if is_unit { -0.7 + 0.1 * (i as f64) } else { 1.5 + 0.1 * (i as f64) };
            let (val, work, exceeded) = special::with_math_work_budget(100_000, || reference_fn(x));
            assert!(!exceeded);
            exact_work += work.max(1);
            expected.push(val);
        }
        assert!(exact_work > (arg_count + 1) * rows, "`{formula}` should meter > 1 op/row, got {exact_work}");

        // One op below exact metered work must fail with FormulaWorkLimitExceeded.
        let mut just_under = FormulaEvalBudget::new(exact_work - 1, 1024 * 1024);
        let tight = eval_column_expr_with_budget(&expr, &ctx, None, &mut just_under);
        assert!(
            matches!(tight, Err(TransformError::FormulaWorkLimitExceeded { .. })),
            "`{formula}` must fail at exact_work - 1 ({}), got {tight:?}",
            exact_work - 1
        );

        // At exact metered work, evaluation succeeds and matches math::special directly.
        let mut exact_budget = FormulaEvalBudget::new(exact_work, 1024 * 1024);
        let actual = eval_column_expr_with_budget(&expr, &ctx, None, &mut exact_budget).unwrap();
        assert_eq!(actual.len(), rows);
        assert_eq!(exact_budget.ops_used(), exact_work, "`{formula}` exact ops mismatch");
        for (row, (got, exp)) in actual.iter().zip(&expected).enumerate() {
            let got_v = got.as_finite_f64().unwrap();
            let scale = exp.abs().max(1.0);
            assert!((got_v - exp).abs() <= 1e-11 * scale, "`{formula}` row {row}: got {got_v} vs {exp}");
        }
    }

    // Variadic clenshaw_chebyshev charges proportional to coefficient count across rows.
    let coeff_terms = vec!["0.1"; 20].join(", ");
    let clenshaw_formula = format!("clenshaw_chebyshev(X, {coeff_terms})");
    let ctx = TableEvalContext::new(&sheet_unit, None);
    let expr = parse_formula(&clenshaw_formula).unwrap();
    // 21 args * 15 rows = 315 ops just for arg eval, plus 20 * 15 = 300 ops for Clenshaw evaluation = 615 ops.
    let mut tight = FormulaEvalBudget::new(400, 1024 * 1024);
    assert!(matches!(eval_column_expr_with_budget(&expr, &ctx, None, &mut tight), Err(TransformError::FormulaWorkLimitExceeded { limit: 400, .. })));
    let mut ok_budget = FormulaEvalBudget::new(1_000, 1024 * 1024);
    let vals = eval_column_expr_with_budget(&expr, &ctx, None, &mut ok_budget).unwrap();
    let expected = special::clenshaw_chebyshev(&[0.1; 20], -0.7);
    assert_approx(vals[0].as_finite_f64().unwrap(), expected, 1e-13);
}

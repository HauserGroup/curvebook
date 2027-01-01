use curvebook_fit_models::dsl::{SharedFitBudget, enter_explicit_fit_budget_override, explicit_fit_budget_exceeded};
use curvebook_fit_models::{CompiledDslModel, FitError, ParametricModel, diagnose_expression};
use curvebook_math::special as m;

fn eval_dsl(expr: &str, x: f64, params: &[f64]) -> Option<f64> {
    let model = CompiledDslModel::compile("dlmf_test", expr).unwrap_or_else(|e| panic!("compile failed for `{expr}`: {e:?}"));
    model.eval(&[x], params, 0)
}

fn assert_bits_eq(label: &str, got: Option<f64>, expected: f64) {
    let v = got.unwrap_or_else(|| panic!("{label}: expected {expected:?}, got None"));
    assert_eq!(v.to_bits(), expected.to_bits(), "{label}: got={v:?}, expected={expected:?}");
}

#[test]
fn dlmf_ch5_gamma_and_combinatorial_functions_match_math_exact() {
    // oracle: curvebook_math::special Ch. 5 DLMF kernels (bit-identical delegation)
    assert_bits_eq("trigamma", eval_dsl("Y = trigamma(X)", 2.5, &[]), m::trigamma(2.5).unwrap());
    assert_bits_eq("TRIGAMMA", eval_dsl("Y = TRIGAMMA(X)", -1.25, &[]), m::trigamma(-1.25).unwrap());

    assert_bits_eq("polygamma(0)", eval_dsl("Y = polygamma(0, X)", 2.5, &[]), m::polygamma(0, 2.5).unwrap());
    assert_bits_eq("polygamma(1)", eval_dsl("Y = polygamma(1, X)", 2.5, &[]), m::polygamma(1, 2.5).unwrap());
    assert_bits_eq("polygamma(3)", eval_dsl("Y = polygamma(3, X)", 1.75, &[]), m::polygamma(3, 1.75).unwrap());
    assert_bits_eq("polygamma(1000)", eval_dsl("Y = polygamma(1000, X)", 500.0, &[]), m::polygamma(1000, 500.0).unwrap());

    assert_bits_eq("pochhammer(a,0)", eval_dsl("Y = pochhammer(X, 0)", 2.5, &[]), m::pochhammer(2.5, 0).unwrap());
    assert_bits_eq("pochhammer(a,5)", eval_dsl("Y = pochhammer(X, 5)", 1.5, &[]), m::pochhammer(1.5, 5).unwrap());
    assert_bits_eq("pochhammer(-3.5,4)", eval_dsl("Y = pochhammer(X, 4)", -3.5, &[]), m::pochhammer(-3.5, 4).unwrap());

    for name in ["lnbeta", "betaln", "LnBeta", "BETALN"] {
        let expr = format!("Y = {name}(X, b)");
        assert_bits_eq(name, eval_dsl(&expr, 2.25, &[3.75]), m::ln_beta(2.25, 3.75).unwrap());
    }

    for name in ["lnfact", "lnfactorial", "factln", "LnFact"] {
        let expr = format!("Y = {name}(X)");
        assert_bits_eq(name, eval_dsl(&expr, 200.0, &[]), m::ln_factorial(200));
    }
    assert_bits_eq("lnfact(1e15)", eval_dsl("Y = lnfact(X)", 1e15, &[]), m::ln_factorial(1_000_000_000_000_000));

    assert_bits_eq("lnchoose(50,17)", eval_dsl("Y = lnchoose(X, k)", 50.0, &[17.0]), m::ln_choose(50, 17).unwrap());
    assert_bits_eq("lnchoose(1e15,10)", eval_dsl("Y = lnchoose(X, 10)", 1e15, &[]), m::ln_choose(1_000_000_000_000_000, 10).unwrap());
}

#[test]
fn dlmf_ch7_error_faddeeva_voigt_functions_match_math_exact() {
    // oracle: curvebook_math::special Ch. 7 DLMF kernels (bit-identical delegation)
    assert_bits_eq("erfcx(5)", eval_dsl("Y = erfcx(X)", 5.0, &[]), m::erfcx(5.0));
    assert_bits_eq("erfcx(-2)", eval_dsl("Y = erfcx(X)", -2.0, &[]), m::erfcx(-2.0));

    for name in ["erfinv", "erf_inv", "ErfInv"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 0.65, &[]), m::erf_inv(0.65).unwrap());
    }
    for name in ["erfcinv", "erfc_inv", "Erfc_Inv"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 1.35, &[]), m::erfc_inv(1.35).unwrap());
    }

    assert_bits_eq("erfi(2.1)", eval_dsl("Y = erfi(X)", 2.1, &[]), m::erfi(2.1).unwrap());
    assert_bits_eq("dawson(1.7)", eval_dsl("Y = dawson(X)", 1.7, &[]), m::dawson(1.7));

    for name in ["voigt", "voigt_profile", "VOIGT"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X, s, g)"), 0.8, &[1.2, 0.5]), m::voigt_profile(0.8, 1.2, 0.5).unwrap());
    }

    let (w_re, w_im) = m::faddeeva_w(1.3, 0.7).unwrap();
    assert_bits_eq("faddeeva_re", eval_dsl("Y = faddeeva_re(X, y0)", 1.3, &[0.7]), w_re);
    assert_bits_eq("faddeeva_im", eval_dsl("Y = faddeeva_im(X, y0)", 1.3, &[0.7]), w_im);
}

#[test]
fn dlmf_lambert_w_and_expint_trig_integrals_match_math_exact() {
    // oracle: curvebook_math::special §4.13, Ch. 6, §8.19 DLMF kernels (bit-identical delegation)
    for name in ["lambertw", "lambertw0", "lambert_w0", "LambertW"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 2.5, &[]), m::lambert_w0(2.5).unwrap());
    }
    for name in ["lambertwm1", "lambert_wm1", "LambertWm1"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), -0.2, &[]), m::lambert_wm1(-0.2).unwrap());
    }
    for name in ["lambertw0_offset", "lambert_w0_branch_offset"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 1e-12, &[]), m::lambert_w0_branch_offset(1e-12).unwrap());
    }
    for name in ["lambertwm1_offset", "lambert_wm1_branch_offset"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 1e-12, &[]), m::lambert_wm1_branch_offset(1e-12).unwrap());
    }

    for name in ["expint_e1", "e1", "E1"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 1.5, &[]), m::expint_e1(1.5).unwrap());
    }
    for name in ["expint_e1_scaled", "e1x", "E1X"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 50.0, &[]), m::expint_e1_scaled(50.0).unwrap());
    }
    for name in ["expint_ei", "ei", "EI"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 2.2, &[]), m::expint_ei(2.2).unwrap());
    }
    for name in ["expint_en", "expint", "ExpInt"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(3, X)"), 1.8, &[]), m::expint_en(3, 1.8).unwrap());
    }
    assert_bits_eq("expint_en_scaled", eval_dsl("Y = expint_en_scaled(4, X)", 30.0, &[]), m::expint_en_scaled(4, 30.0).unwrap());

    for name in ["si", "sine_integral", "Si"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 3.5, &[]), m::sine_integral(3.5).unwrap());
    }
    for name in ["ci", "cosine_integral", "Ci"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(X)"), 3.5, &[]), m::cosine_integral(3.5).unwrap());
    }
}

#[test]
fn dlmf_ch10_real_scaled_and_spherical_bessel_match_math_exact() {
    // oracle: curvebook_math::special Ch. 10 Bessel kernels (integer bit-identity + real orders)
    for name in ["besselj", "besseljn", "jn", "besselj_nu"] {
        assert_bits_eq(&format!("{name}(2, 3.5)"), eval_dsl(&format!("Y = {name}(2, X)"), 3.5, &[]), m::bessel_j(2, 3.5).unwrap());
        assert_bits_eq(&format!("{name}(-2, -3.5)"), eval_dsl(&format!("Y = {name}(-2, X)"), -3.5, &[]), m::bessel_j(-2, -3.5).unwrap());
        assert_bits_eq(&format!("{name}(2.5, 3.5)"), eval_dsl(&format!("Y = {name}(2.5, X)"), 3.5, &[]), m::bessel_j_nu(2.5, 3.5).unwrap());
        assert_bits_eq(&format!("{name}(-1.25, 3.5)"), eval_dsl(&format!("Y = {name}(-1.25, X)"), 3.5, &[]), m::bessel_j_nu(-1.25, 3.5).unwrap());
    }
    for name in ["bessely", "besselyn", "yn", "bessely_nu"] {
        assert_bits_eq(&format!("{name}(3, 2.5)"), eval_dsl(&format!("Y = {name}(3, X)"), 2.5, &[]), m::bessel_y(3, 2.5).unwrap());
        assert_bits_eq(&format!("{name}(1.5, 2.5)"), eval_dsl(&format!("Y = {name}(1.5, X)"), 2.5, &[]), m::bessel_y_nu(1.5, 2.5).unwrap());
    }
    for name in ["besseli", "besselin", "besseli_nu"] {
        assert_bits_eq(&format!("{name}(2, -1.5)"), eval_dsl(&format!("Y = {name}(2, X)"), -1.5, &[]), m::bessel_i(2, -1.5).unwrap());
        assert_bits_eq(&format!("{name}(2.25, 1.5)"), eval_dsl(&format!("Y = {name}(2.25, X)"), 1.5, &[]), m::bessel_i_nu(2.25, 1.5).unwrap());
    }
    for name in ["besselk", "besselkn", "besselk_nu"] {
        assert_bits_eq(&format!("{name}(2, 1.5)"), eval_dsl(&format!("Y = {name}(2, X)"), 1.5, &[]), m::bessel_k(2, 1.5).unwrap());
        assert_bits_eq(&format!("{name}(2.25, 1.5)"), eval_dsl(&format!("Y = {name}(2.25, X)"), 1.5, &[]), m::bessel_k_nu(2.25, 1.5).unwrap());
    }
    for name in ["besselix", "besseli_scaled", "besseli_nu_scaled"] {
        assert_bits_eq(&format!("{name}(2, 50)"), eval_dsl(&format!("Y = {name}(2, X)"), 50.0, &[]), m::bessel_i_scaled(2, 50.0).unwrap());
        assert_bits_eq(&format!("{name}(2.5, 50)"), eval_dsl(&format!("Y = {name}(2.5, X)"), 50.0, &[]), m::bessel_i_nu_scaled(2.5, 50.0).unwrap());
    }
    for name in ["besselkx", "besselk_scaled", "besselk_nu_scaled"] {
        assert_bits_eq(&format!("{name}(2, 50)"), eval_dsl(&format!("Y = {name}(2, X)"), 50.0, &[]), m::bessel_k_scaled(2, 50.0).unwrap());
        assert_bits_eq(&format!("{name}(2.5, 50)"), eval_dsl(&format!("Y = {name}(2.5, X)"), 50.0, &[]), m::bessel_k_nu_scaled(2.5, 50.0).unwrap());
    }
    for name in ["sph_besselj", "spherical_bessel_j"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(3, X)"), 2.4, &[]), m::spherical_bessel_j(3, 2.4).unwrap());
    }
    for name in ["sph_bessely", "spherical_bessel_y"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(3, X)"), 2.4, &[]), m::spherical_bessel_y(3, 2.4).unwrap());
    }
    for name in ["sph_besseli", "spherical_bessel_i"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(3, X)"), 2.4, &[]), m::spherical_bessel_i(3, 2.4).unwrap());
    }
    for name in ["sph_besselk", "spherical_bessel_k"] {
        assert_bits_eq(name, eval_dsl(&format!("Y = {name}(3, X)"), 2.4, &[]), m::spherical_bessel_k(3, 2.4).unwrap());
    }
}

#[test]
fn dlmf_ch18_orthogonal_polynomials_match_math_exact() {
    // oracle: curvebook_math::special Ch. 18 orthogonal polynomial kernels (bit-identical delegation)
    assert_bits_eq("legendre_p", eval_dsl("Y = legendre_p(5, X)", 0.35, &[]), m::legendre_p(5, 0.35).unwrap());
    assert_bits_eq("legendre_p_deriv", eval_dsl("Y = legendre_p_deriv(5, X)", 0.35, &[]), m::legendre_p_and_deriv(5, 0.35).unwrap().1);
    assert_bits_eq("chebyshev_t", eval_dsl("Y = chebyshev_t(7, X)", -0.6, &[]), m::chebyshev_t(7, -0.6).unwrap());
    assert_bits_eq("chebyshev_u", eval_dsl("Y = chebyshev_u(7, X)", -0.6, &[]), m::chebyshev_u(7, -0.6).unwrap());

    assert_bits_eq("clenshaw_chebyshev(2 args)", eval_dsl("Y = clenshaw_chebyshev(X, 2.5)", 0.4, &[]), m::clenshaw_chebyshev(&[2.5], 0.4));
    assert_bits_eq(
        "clenshaw_chebyshev(5 args)",
        eval_dsl("Y = clenshaw_chebyshev(X, 1.0, -0.5, 0.25, 0.125)", 0.85, &[]),
        m::clenshaw_chebyshev(&[1.0, -0.5, 0.25, 0.125], 0.85),
    );

    assert_bits_eq("laguerre_l(2 args)", eval_dsl("Y = laguerre_l(4, X)", 1.25, &[]), m::laguerre_l(4, 0.0, 1.25).unwrap());
    assert_bits_eq("laguerre_l(3 args)", eval_dsl("Y = laguerre_l(4, a, X)", 1.25, &[1.5]), m::laguerre_l(4, 1.5, 1.25).unwrap());

    assert_bits_eq("hermite_h", eval_dsl("Y = hermite_h(6, X)", 0.9, &[]), m::hermite_h(6, 0.9).unwrap());
    assert_bits_eq("hermite_he", eval_dsl("Y = hermite_he(6, X)", 0.9, &[]), m::hermite_he(6, 0.9).unwrap());
}

#[test]
fn dlmf_domain_order_arity_nan_and_inf_rejections() {
    // Compile-time arity checks
    for bad_arity in [
        "Y = trigamma(X, 1)",
        "Y = polygamma(1)",
        "Y = pochhammer(X)",
        "Y = voigt(X, 1)",
        "Y = faddeeva_re(X)",
        "Y = expint_en(1)",
        "Y = laguerre_l(2)",
        "Y = laguerre_l(2, 0.5, X, 1)",
        "Y = clenshaw_chebyshev(X)",
    ] {
        assert!(matches!(CompiledDslModel::compile("bad_arity", bad_arity), Err(FitError::DslCompileError { .. })), "{bad_arity}");
    }

    // Order caps and non-integer / negative order rejections
    let order_cap_cases = [
        ("Y = polygamma(n, 2.0)", 1_001.0),
        ("Y = polygamma(n, 2.0)", -1.0),
        ("Y = polygamma(n, 2.0)", 1.5),
        ("Y = polygamma(n, 2.0)", 1.0 + 1e-11),
        ("Y = pochhammer(1.5, n)", 10_001.0),
        ("Y = pochhammer(1.5, n)", -1.0),
        ("Y = pochhammer(1.5, n)", 2.25),
        ("Y = lnfact(n)", -1.0),
        ("Y = lnfact(n)", 3.5),
        ("Y = lnfact(n)", 1e15 + 1.0),
        ("Y = lnchoose(n, 2)", 1e15 + 1.0),
        ("Y = lnchoose(5, n)", 6.0),
        ("Y = lnchoose(5, n)", 2.5),
        ("Y = expint_en(n, 1.0)", 10_001.0),
        ("Y = expint_en(n, 1.0)", 1.5),
        ("Y = expint_en_scaled(n, 1.0)", 10_001.0),
        ("Y = sph_besselj(n, 1.0)", 100_001.0),
        ("Y = sph_besselj(n, 1.0)", -1.0),
        ("Y = sph_besselj(n, 1.0)", 0.5),
        ("Y = sph_bessely(n, 1.0)", 100_001.0),
        ("Y = sph_besseli(n, 1.0)", 100_001.0),
        ("Y = sph_besselk(n, 1.0)", 100_001.0),
        ("Y = besselj(n, 1.0)", 100_000.5),
        ("Y = besselj(n, 1.0)", -100_000.5),
        ("Y = besselix(n, 1.0)", 100_000.5),
        ("Y = besselkx(n, 1.0)", 100_000.5),
        ("Y = legendre_p(n, 0.5)", 10_001.0),
        ("Y = legendre_p(n, 0.5)", 1.5),
        ("Y = legendre_p_deriv(n, 0.5)", 10_001.0),
        ("Y = chebyshev_t(n, 0.5)", 10_001.0),
        ("Y = chebyshev_u(n, 0.5)", 10_001.0),
        ("Y = laguerre_l(n, 0.5)", 10_001.0),
        ("Y = laguerre_l(n, 0.5, 1.0)", -1.0),
        ("Y = hermite_h(n, 0.5)", 10_001.0),
        ("Y = hermite_he(n, 0.5)", 10_001.0),
    ];
    for (expr, n_val) in order_cap_cases {
        assert_eq!(eval_dsl(expr, 1.0, &[n_val]), None, "expected None for `{expr}` with n={n_val}");
    }

    // Domain and overflow rejections
    let domain_cases = [
        ("Y = trigamma(X)", 0.0),
        ("Y = trigamma(X)", -2.0),
        ("Y = polygamma(2, X)", 0.0),
        ("Y = polygamma(2, X)", -1.5),
        ("Y = lnbeta(X, 1.0)", 0.0),
        ("Y = erfinv(X)", 1.0),
        ("Y = erfinv(X)", -1.0),
        ("Y = erfinv(X)", 1.5),
        ("Y = erfcinv(X)", 0.0),
        ("Y = erfcinv(X)", 2.0),
        ("Y = erfcx(X)", -30.0),
        ("Y = erfi(X)", 30.0),
        ("Y = voigt(X, 0.0, 0.0)", 0.0),
        ("Y = voigt(X, -1.0, 1.0)", 0.0),
        ("Y = faddeeva_re(1.0, X)", -0.1),
        ("Y = faddeeva_im(1.0, X)", -0.1),
        ("Y = lambertw(X)", -0.5),
        ("Y = lambertwm1(X)", 0.0),
        ("Y = lambertwm1(X)", -0.5),
        ("Y = lambertw0_offset(X)", -1e-6),
        ("Y = lambertwm1_offset(X)", -1e-6),
        ("Y = lambertwm1_offset(X)", 0.4),
        ("Y = expint_e1(X)", 0.0),
        ("Y = expint_e1(X)", -1.0),
        ("Y = expint_e1_scaled(X)", 0.0),
        ("Y = expint_ei(X)", 0.0),
        ("Y = expint_en(1, X)", 0.0),
        ("Y = expint_en(0, X)", 0.0),
        ("Y = expint_en(2, X)", -0.1),
        ("Y = ci(X)", 0.0),
        ("Y = ci(X)", -1.0),
        ("Y = besselj(0.5, X)", -1.0),
        ("Y = bessely(0.5, X)", 0.0),
        ("Y = besseli(0.5, X)", -1.0),
        ("Y = besselk(0.5, X)", 0.0),
        ("Y = besselix(0.5, X)", -1.0),
        ("Y = besselkx(0.5, X)", 0.0),
        ("Y = sph_bessely(0, X)", 0.0),
        ("Y = sph_besselk(0, X)", 0.0),
    ];
    for (expr, x_val) in domain_cases {
        assert_eq!(eval_dsl(expr, x_val, &[]), None, "expected domain rejection for `{expr}` at X={x_val}");
    }

    // NaN / +Inf / -Inf rejection across every new family
    let all_new_exprs = [
        "Y = trigamma(X)",
        "Y = polygamma(2, X)",
        "Y = pochhammer(X, 3)",
        "Y = lnbeta(X, 2.0)",
        "Y = lnfact(X)",
        "Y = lnchoose(X, 1)",
        "Y = erfcx(X)",
        "Y = erfinv(X)",
        "Y = erfcinv(X)",
        "Y = erfi(X)",
        "Y = dawson(X)",
        "Y = voigt(X, 1.0, 1.0)",
        "Y = faddeeva_re(X, 1.0)",
        "Y = faddeeva_im(X, 1.0)",
        "Y = lambertw(X)",
        "Y = lambertwm1(X)",
        "Y = lambertw0_offset(X)",
        "Y = lambertwm1_offset(X)",
        "Y = expint_e1(X)",
        "Y = expint_e1_scaled(X)",
        "Y = expint_ei(X)",
        "Y = expint_en(2, X)",
        "Y = expint_en_scaled(2, X)",
        "Y = si(X)",
        "Y = ci(X)",
        "Y = besselj(1.5, X)",
        "Y = bessely(1.5, X)",
        "Y = besseli(1.5, X)",
        "Y = besselk(1.5, X)",
        "Y = besselix(1.5, X)",
        "Y = besselkx(1.5, X)",
        "Y = sph_besselj(2, X)",
        "Y = sph_bessely(2, X)",
        "Y = sph_besseli(2, X)",
        "Y = sph_besselk(2, X)",
        "Y = legendre_p(3, X)",
        "Y = legendre_p_deriv(3, X)",
        "Y = chebyshev_t(3, X)",
        "Y = chebyshev_u(3, X)",
        "Y = clenshaw_chebyshev(X, 1.0, 2.0)",
        "Y = clenshaw_chebyshev(0.5, X, 2.0)",
        "Y = laguerre_l(3, X)",
        "Y = laguerre_l(3, X, 1.0)",
        "Y = hermite_h(3, X)",
        "Y = hermite_he(3, X)",
    ];
    for expr in all_new_exprs {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(eval_dsl(expr, bad, &[]), None, "`{expr}` must reject {bad:?}");
        }
    }
}

#[test]
fn bare_e1_ei_si_ci_identifiers_remain_free_parameters() {
    let model = CompiledDslModel::compile("short_param_names", "Y = e1 + ei * X + si * X^2 + ci * X^3").unwrap();
    assert_eq!(model.param_names(), &["e1", "ei", "si", "ci"]);
    let y = model.eval(&[2.0], &[1.0, 2.0, 3.0, 4.0], 0).unwrap();
    assert_eq!(y, 1.0 + 4.0 + 12.0 + 32.0);

    // Calling e1(X) alongside a free parameter named `e1` also works cleanly.
    let mixed = CompiledDslModel::compile("mixed_e1", "Y = e1 * e1(X) + si * si(X)").unwrap();
    assert_eq!(mixed.param_names(), &["e1", "si"]);
    let expected = 3.0 * m::expint_e1(1.5).unwrap() + 2.0 * m::sine_integral(1.5).unwrap();
    assert_bits_eq("mixed e1/si", mixed.eval(&[1.5], &[3.0, 2.0], 0), expected);
}

#[test]
fn diagnose_expression_suggests_new_dlmf_builtins_on_typos() {
    let typo_cases = [
        ("trigama(X)", "trigamma"),
        ("polygama(2, X)", "polygamma"),
        ("pochhamer(1, 2)", "pochhammer"),
        ("erfcxx(X)", "erfcx"),
        ("dawsonn(X)", "dawson"),
        ("voigtt(X, 1, 1)", "voigt"),
        ("faddeva_re(X, 1)", "faddeeva_re"),
        ("lambertwx(X)", "lambertw"),
        ("expint_e11(X)", "expint_e1"),
        ("sph_besseljj(1, X)", "sph_besselj"),
        ("legendre_pp(2, X)", "legendre_p"),
        ("chebyshev_tt(2, X)", "chebyshev_t"),
        ("clenshaw_chebyshevv(X, 1)", "clenshaw_chebyshev"),
        ("laguerre_ll(2, X)", "laguerre_l"),
        ("hermite_hh(2, X)", "hermite_h"),
    ];
    for (expr, expected_suggestion) in typo_cases {
        let diag = diagnose_expression(expr).expect_err(&format!("expected typo diagnostic for `{expr}`"));
        let needle = format!("Did you mean `{expected_suggestion}`?");
        assert!(diag.hints.iter().any(|h| h.contains(&needle)), "for `{expr}`, expected hint `{needle}`, got hints: {:?}", diag.hints);
    }
}

#[test]
fn dlmf_special_functions_enforce_math_work_budget() {
    let metered_cases: &[(&str, f64, f64)] = &[
        ("Y = polygamma(50, X)", 15.0, m::polygamma(50, 15.0).unwrap()),
        ("Y = besselj(100.5, X)", 95.0, m::bessel_j_nu(100.5, 95.0).unwrap()),
        ("Y = besselk(40.5, X)", 5.0, m::bessel_k_nu(40.5, 5.0).unwrap()),
        ("Y = sph_besselj(200, X)", 50.0, m::spherical_bessel_j(200, 50.0).unwrap()),
        ("Y = legendre_p(500, X)", 0.5, m::legendre_p(500, 0.5).unwrap()),
        ("Y = expint_en(500, X)", 2.0, m::expint_en(500, 2.0).unwrap()),
        ("Y = faddeeva_re(X, 1.0)", 2.0, m::faddeeva_w(2.0, 1.0).unwrap().0),
    ];

    for &(expr, x, expected) in metered_cases {
        let model = CompiledDslModel::compile("budget_dlmf", expr).unwrap();
        {
            let _cap = enter_explicit_fit_budget_override(8);
            let budget = SharedFitBudget::enter_default();
            assert_eq!(model.eval(&[x], &[], 0), None, "`{expr}` must abort under tight work budget");
            assert_eq!(explicit_fit_budget_exceeded(), Some(8), "`{expr}` must trip explicit fit budget");
            assert!(matches!(budget.check_exceeded(), Err(FitError::ExplicitVmBudgetExceeded { limit: 8 })));
        }
        {
            let budget = SharedFitBudget::enter_default();
            assert_bits_eq(expr, model.eval(&[x], &[], 0), expected);
            assert!(budget.check_exceeded().is_ok());
        }
    }
}

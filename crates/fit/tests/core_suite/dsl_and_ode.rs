//! Custom DSL compiler, VM budgets, implicit equations, and RK45 ODE integration tests.

use std::time::Instant;

use crate::common::{
    assert_dsl_compile_err, cfg_fast, cfg_fast_rules, dsl_compile, fit_default, fit_with, param_ds_val, param_val, rule_local_bounds,
    rule_shared_bounds, rule_shared_init, series_xy,
};
use crate::library_and_equations::assert_valid_tex_text_escapes;
use curvebook_fit::dsl::DslWarningKind;
use curvebook_fit::error::{FitError, FitStatus};
use curvebook_fit::solver::{SolverConfig, fit_nonlinear};
use curvebook_fit::tex_format::format_model_equation_tex;
use curvebook_fit::types::{DataPoint, HookContext};
use curvebook_fit::{CompiledDslModel, DslEquationKind, ParametricModel, format_model_equation_tex_for_dataset, integrate_rk45};
use curvebook_testkit::assert_approx_eq;

#[test]
fn audit_42_ode_preserves_dataset_prefixed_ic_and_t0_in_global_fit() {
    let model = dsl_compile("<A> Y0 = A0\n<B> Y(4) = B0\ndY/dX = -k * Y");
    assert_eq!(model.kind(), DslEquationKind::OdeFirstOrder);
    assert_eq!(model.param_names(), &["k", "A0", "B0"]);

    let (true_k, true_a0, true_b0) = (0.4_f64, 100.0_f64, 40.0_f64);
    let p_vec = [true_k, true_a0, true_b0];
    let xs_a = [0.0, 1.0, 2.5, 5.0, 8.0];
    let xs_b = [4.0, 5.0, 6.5, 9.0, 12.0];
    for (ds, xs, a0, t0) in [(0, &xs_a[..], true_a0, 0.0), (1, &xs_b[..], true_b0, 4.0)] {
        for &x in xs {
            let got = model.eval(&[x], &p_vec, ds).expect("scoped ODE eval");
            let exp = a0 * (-true_k * (x - t0)).exp();
            assert!((got - exp).abs() < 1e-6, "ds {ds} at {x}: got {got}, exp {exp}");
        }
    }
    assert_eq!(model.eval(&[1.0], &p_vec, 2), None);

    let ys_a: Vec<f64> = xs_a.iter().map(|&x| true_a0 * (-true_k * x).exp()).collect();
    let ys_b: Vec<f64> = xs_b.iter().map(|&x| true_b0 * (-true_k * (x - 4.0)).exp()).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_bounds("k", Some(0.25), Some(1e-4), None), rule_shared_init("A0", 80.0), rule_shared_init("B0", 30.0)]);
    let fit = fit_with(&model, &[series_xy(0, "A", &xs_a, &ys_a), series_xy(1, "B", &xs_b, &ys_b)], &cfg);
    assert!((param_ds_val(&fit, 0, "k") - true_k).abs() < 1e-5);
    assert!((param_ds_val(&fit, 0, "A0") - true_a0).abs() < 1e-4);
    assert!((param_ds_val(&fit, 0, "B0") - true_b0).abs() < 1e-4);

    // Specific `<A>` IC before generic `Y(2) = B0` must not be overwritten.
    let ordered = dsl_compile("<A> Y0 = A0\nY(2) = B0\ndY/dX = -k * Y");
    let ord_params = [0.5_f64, 20.0, 50.0];
    assert!((ordered.eval(&[0.0], &ord_params, 0).unwrap() - 20.0).abs() < 1e-12);
    assert!((ordered.eval(&[2.0], &ord_params, 1).unwrap() - 50.0).abs() < 1e-12);

    assert_dsl_compile_err("<A> Y0 = A0\n<B> dY/dX = -k * Y");
}

#[test]
fn audit_43_ode_initial_resolves_in_scope_locals_and_rejects_invalid_references() {
    let model = dsl_compile("Ytop = Bottom + Span\nY0 = Ytop\ndY/dX = -k * (Y - Bottom)");
    assert_eq!(model.param_names(), &["Bottom", "Span", "k"], "Ytop must not leak as fitted parameter");
    for &x in &[0.0, 1.0, 3.0, 7.0] {
        let got = model.eval(&[x], &[10.0, 90.0, 0.35], 0).unwrap();
        // oracle: analytical (closed-form ODE solution Y(x) = Bottom + Span * exp(-k * x) for k = 0.35)
        assert!((got - (10.0 + 90.0 * (-0.35 * x).exp())).abs() < 1e-6);
    }

    let rate = dsl_compile("Yinit = Bottom + Span\nrate = k * (Y - Bottom)\nY0 = Yinit\ndY/dX = -rate");
    assert_eq!(rate.param_names(), &["Bottom", "Span", "k"]);
    assert!((rate.eval(&[2.0], &[10.0, 90.0, 0.35], 0).unwrap() - (10.0 + 90.0 * (-0.7_f64).exp())).abs() < 1e-6);

    let shadow = dsl_compile("v = A0 * 2\nY0 = v\nv = k * Y\ndY/dX = -v");
    assert_eq!(shadow.param_names(), &["A0", "k"]);
    assert!((shadow.eval(&[2.0], &[15.0, 0.25], 0).unwrap() - 30.0 * (-0.5_f64).exp()).abs() < 1e-6);

    for bad in [
        "Y0 = Ytop\nYtop = Bottom + Span\ndY/dX = -k * Y",
        "<A> Ytop = Bottom + Span\n<B> Y0 = Ytop\n<B> dY/dX = -k * Y",
        "<A> Ytop = Bottom + Span\nY0 = Ytop\ndY/dX = -k * Y",
        "Y0 = Y + 1\ndY/dX = -k * Y",
        "tmp = 2 * Y\nY0 = tmp\ndY/dX = -k * Y",
    ] {
        assert_dsl_compile_err(bad);
    }
}

#[test]
fn audit_44_transitive_y_through_locals_compiles_as_implicit_and_solves() {
    let m1 = dsl_compile("t = c * Y\nY = A * X + t");
    assert_eq!(m1.kind(), DslEquationKind::Implicit);
    assert_eq!(m1.param_names(), &["c", "A"]);
    for &x in &[0.0, 1.0, 4.0, 10.0] {
        assert!((m1.eval(&[x], &[0.25, 3.0], 0).unwrap() - (3.0 * x) / 0.75).abs() < 1e-8);
    }
    assert!((m1.eval(&[2.0], &[0.5, 1.0], 0).unwrap() - 4.0).abs() < 1e-12);

    // Nonlinear identifiable transitive-Y local implicit fit (`Y = A * X + c * sin(Y)`).
    let m_kepler = dsl_compile("t = c * sin(Y)\nY = A * X + t");
    assert_eq!(m_kepler.kind(), DslEquationKind::Implicit);
    let (true_c, true_a) = (0.45_f64, 1.2_f64);
    let ys: Vec<f64> = (1..=12).map(|i| 0.4 * (i as f64)).collect();
    let xs: Vec<f64> = ys.iter().map(|&y| (y - true_c * y.sin()) / true_a).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_bounds("c", Some(0.2), Some(-0.9), Some(0.9)), rule_shared_init("A", 1.0)]);
    let fit = fit_with(&m_kepler, &[series_xy(0, "D0", &xs, &ys)], &cfg);
    assert!((param_ds_val(&fit, 0, "c") - true_c).abs() < 1e-6);
    assert!((param_ds_val(&fit, 0, "A") - true_a).abs() < 1e-6);

    let m2 = dsl_compile("a = c * Y\nb = a + 2\nY = A * X + b");
    assert_eq!(m2.kind(), DslEquationKind::Implicit);
    assert!((m2.eval(&[4.0], &[0.2, 3.0], 0).unwrap() - (3.0 * 4.0 + 2.0) / 0.8).abs() < 1e-8);

    let m3 = dsl_compile("t = c * Y\nt = A * X\nY = t");
    assert_eq!(m3.kind(), DslEquationKind::Explicit);
    assert_eq!(m3.eval(&[4.0], &[0.5, 3.0], 0), Some(12.0));

    let m4 = dsl_compile("<A> t = c * Y\n<A> Y = A * X + t\n<B> Y = A * X");
    assert_eq!(m4.kind(), DslEquationKind::Implicit);
    assert!((m4.eval(&[4.0], &[0.25, 3.0], 0).unwrap() - 16.0).abs() < 1e-8);
    assert!((m4.eval(&[4.0], &[0.25, 3.0], 1).unwrap() - 12.0).abs() < 1e-8);
}

#[test]
fn audit_45_rejects_trailing_and_out_of_order_locals() {
    for bad in [
        "Y = A * X * k\nk = 2",
        "dY/dX = -k * Y\nk = 2\nY0 = A0",
        "a = b + 1\nb = 2\nY = a * X",
        "<A> Y = Top * X\n<A> Top = 5",
        "<A> x_loc = 1\n<B> Y = x_loc * X",
    ] {
        assert_dsl_compile_err(bad);
    }
    assert!(CompiledDslModel::compile("ode_ic_after_deriv", "dY/dX = -k * Y\nY(0) = Y0").is_ok());
}

#[test]
fn audit_46_nan_propagation_and_inf_consistency() {
    for &(src, x, exp) in &[
        ("Y = IF((X - 5)^0.5 > 1, 10, 20)", 1.0, None),
        ("Y = IF((X - 5)^0.5 > 1, 10, 20)", 10.0, Some(10.0)),
        ("Y = IF((X - 5)^0.5 > 1, 10, 20)", 5.5, Some(20.0)),
        ("Y = IF((-8)^(1/3) < 0, 1, 2)", 0.0, None),
        ("Y = NOT((X - 5)^0.5)", 1.0, None),
        ("Y = NOT((X - 5)^0.5)", 5.0, Some(1.0)),
        ("Y = NOT((X - 5)^0.5)", 9.0, Some(0.0)),
        ("Y = ((X - 5)^0.5) || 1", 1.0, None),
        ("Y = 0 || ((X - 5)^0.5)", 1.0, None),
        ("Y = 1 && ((X - 5)^0.5)", 1.0, None),
        ("Y = IF(X > 0 && sqrt(X) > 1, 1, 0)", -1.0, Some(0.0)),
        ("Y = IF(X > 0 && sqrt(X) > 1, 1, 0)", 4.0, Some(1.0)),
        ("Y = IF(NAN, 1, 2)", 0.0, None),
        ("Y = NOT(NAN)", 0.0, None),
        ("Y = 1 && NAN", 0.0, None),
        ("Y = NAN == NAN", 0.0, None),
        ("Y = IF(X > 0, 1, 2)", f64::NAN, None),
        ("Y = INF == INF", 0.0, Some(1.0)),
        ("Y = -INF == -INF", 0.0, Some(1.0)),
        ("Y = INF == -INF", 0.0, Some(0.0)),
        ("Y = IF(INF, 1, 2)", 0.0, Some(1.0)),
        ("Y = NOT(INF)", 0.0, Some(0.0)),
        ("Y = IF(-INF, 1, 2)", 0.0, Some(1.0)),
        ("Y = NOT(-INF)", 0.0, Some(0.0)),
        ("Y = INF && 1", 0.0, Some(1.0)),
    ] {
        assert_eq!(dsl_compile(src).eval(&[x], &[], 0), exp, "src={src}, x={x}");
    }
}

#[test]
fn audit_47_exp_and_exp10_overflow_saturate_sigmoid_and_steep_4pl_fits() {
    for &(src, x, exp) in &[
        ("Y = 1 / (1 + exp(X))", 800.0, Some(0.0)),
        ("Y = 1 / (1 + exp(X))", -800.0, Some(1.0)),
        ("Y = 1 / (1 + exp10(X))", 400.0, Some(0.0)),
        ("Y = 1 / (1 + exp10(X))", -400.0, Some(1.0)),
        ("Y = exp(800)", 0.0, None),
        ("Y = exp10(400)", 0.0, None),
    ] {
        assert_eq!(dsl_compile(src).eval(&[x], &[], 0), exp, "src={src}, x={x}");
    }

    let fourpl_exp = dsl_compile("Y = Bottom + (Top - Bottom) / (1 + exp(HillSlope * (LogEC50 - X)))");
    let fourpl_pow = dsl_compile("Y = Bottom + (Top - Bottom) / (1 + E^(HillSlope * (LogEC50 - X)))");
    let (bottom, top, hill, log_ec50) = (5.0_f64, 95.0_f64, 200.0_f64, -6.0_f64);
    let xs: Vec<f64> = (-12..=-4).map(|i| i as f64).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| bottom + (top - bottom) / (1.0 + (hill * (log_ec50 - x)).exp())).collect();
    for &x in &xs {
        let ve = fourpl_exp.eval(&[x], &[bottom, top, hill, log_ec50], 0).unwrap();
        let vp = fourpl_pow.eval(&[x], &[bottom, top, hill, log_ec50], 0).unwrap();
        assert!((ve - vp).abs() < 1e-14, "at x={x}: exp={ve}, pow={vp}");
    }

    let cfg = cfg_fast_rules(vec![
        rule_shared_init("Bottom", 2.0),
        rule_shared_init("Top", 100.0),
        rule_shared_bounds("HillSlope", Some(50.0), Some(0.1), None),
        rule_shared_init("LogEC50", -6.05),
    ]);
    let fit = fit_with(&fourpl_exp, &[series_xy(0, "Steep4PL", &xs, &ys)], &cfg);
    assert!((param_ds_val(&fit, 0, "Bottom") - bottom).abs() < 1e-5);
    assert!((param_ds_val(&fit, 0, "Top") - top).abs() < 1e-5);
}

#[test]
fn audit_48_reserved_identifier_warnings_and_assignment_errors() {
    for &(src, params, expected_warns) in &[
        ("Y = A * E^(-k * X)", &["A", "k"][..], &[(DslWarningKind::ReservedIdentifierUsed, "E")][..]),
        (
            "Y = A * e^(-k * X) + Pi * B",
            &["A", "k", "B"][..],
            &[(DslWarningKind::NonCanonicalReservedCase, "e"), (DslWarningKind::NonCanonicalReservedCase, "Pi")][..],
        ),
        ("Y = A * exp(-t * X)", &["A"][..], &[(DslWarningKind::AliasTWithPredictorX, "t")][..]),
        ("Y0 = A0\ndY/dt = -k * Y + c * t", &["k", "c", "A0"][..], &[][..]),
    ] {
        let m = dsl_compile(src);
        assert_eq!(m.param_names(), params, "src={src}");
        if expected_warns.is_empty() {
            assert!(m.warnings().is_empty(), "expected no warnings on `{src}`, got {:?}", m.warnings());
        } else {
            for &(kind, ident) in expected_warns {
                assert!(m.warnings().iter().any(|w| w.kind == kind && w.identifier == ident), "missing {kind:?}/{ident} on `{src}`");
            }
        }
    }

    for bad in [
        "E = 2\nY = E * X",
        "PI = 3.14\nY = PI * X",
        "T = 5\nY = T * X",
        "DS = 1\nY = DS * X",
        "Y = A * X\n[InitialValues]\nE = 1",
        "Y = A * X\n[InitialValues]\nt = 1",
        "Y = A * X # initial: PI = 3",
        "Y = A * X # initial: t = 2",
        "[Equation]\nY = k * X\n[Transforms]\nPI = 2 * k",
        "[Equation]\nY = k * X\n[Transforms]\nE = k + 1",
        "<C:A> Y = a * X",
        "<5:2> Y = a * X",
    ] {
        assert_dsl_compile_err(bad);
    }

    assert_eq!(dsl_compile("dY/dX = -k * Y # initial: Y0 = 10, k = 0.5").param_names(), &["k", "Y0"]);
}

#[test]
fn audit_49_scale_invariant_rk45_and_order_independent_trajectory_cache() {
    let model = dsl_compile("Y0 = A0\ndY/dX = -k * Y");

    for (a0, k, x) in [(1e-9_f64, 1.0, 10.0), (1e-6, 2.0, 5.0), (1e-12, 1.5, 10.0)] {
        let got = model.eval(&[x], &[k, a0], 0).unwrap();
        let exact = a0 * (-k * x).exp();
        assert!((got - exact).abs() / exact < 1e-6, "a0={a0}, k={k}, x={x}: got={got}, exact={exact}");
    }
    let rk_direct = integrate_rk45(0.0, 10.0, 1e-9, |_t, y| Some(-y)).unwrap();
    let rk_exact = 1e-9 * (-10.0_f64).exp();
    assert!(((rk_direct - rk_exact).abs() / rk_exact) < 1e-6);

    let flush_cache = || {
        for filler in 0..4_u32 {
            let _ = model.eval(&[1.0], &[0.11 + f64::from(filler) * 0.01, 5.0], 0);
        }
    };
    let pts = [1.0, 2.0, 3.0, 5.0, 7.0, 10.0];
    let params_fresh = [0.41_f64, 2.34e-7];
    let cold_vals: Vec<f64> = pts
        .iter()
        .map(|&x| {
            flush_cache();
            model.eval(&[x], &params_fresh, 0).unwrap()
        })
        .collect();
    flush_cache();
    let forward_vals: Vec<f64> = pts.iter().map(|&x| model.eval(&[x], &params_fresh, 0).unwrap()).collect();
    flush_cache();
    let mut reverse_vals: Vec<f64> = pts.iter().rev().map(|&x| model.eval(&[x], &params_fresh, 0).unwrap()).collect();
    reverse_vals.reverse();
    for i in 0..pts.len() {
        assert_eq!(cold_vals[i].to_bits(), forward_vals[i].to_bits(), "cold vs forward at x={}", pts[i]);
        assert_eq!(forward_vals[i].to_bits(), reverse_vals[i].to_bits(), "forward vs reverse at x={}", pts[i]);
    }

    let xs_fit: Vec<f64> = (0..=10).map(|i| i as f64).collect();
    let ys_molar: Vec<f64> = xs_fit.iter().map(|&x| (-0.35 * x).exp()).collect();
    let ys_nano: Vec<f64> = ys_molar.iter().map(|&y| y * 1e-9).collect();
    let fit_cfg = |a0_guess: f64| cfg_fast_rules(vec![rule_shared_bounds("k", Some(0.1), Some(1e-4), None), rule_shared_init("A0", a0_guess)]);
    let r_molar = fit_with(&model, &[series_xy(0, "M", &xs_fit, &ys_molar)], &fit_cfg(0.8));
    let r_nano = fit_with(&model, &[series_xy(0, "nM", &xs_fit, &ys_nano)], &fit_cfg(0.8e-9));
    // oracle: analytical (noiseless synthetic exponential decay ODE parameter recovery: k = 0.35)
    assert!((param_ds_val(&r_molar, 0, "k") - 0.35).abs() < 1e-6);
    assert!((param_ds_val(&r_nano, 0, "k") - 0.35).abs() < 1e-6);
}

#[test]
fn audit_50_vm_opcode_cap_and_ode_vm_op_budget_bounds_heavy_rhs() {
    let mut big_src = String::from("a = X + 1\n");
    for _ in 0..15_000 {
        big_src.push_str("a = a + p - q + 1\n");
    }
    big_src.push_str("Y = a");
    assert_dsl_compile_err(&big_src);

    let mut heavy_ode = String::from("Y0 = A\ns = Y\n");
    for _ in 0..500 {
        heavy_ode.push_str("s = s + 0.00001 * sin(s) * cos(X)\n");
    }
    heavy_ode.push_str("dY/dX = -K * s");
    let model = dsl_compile(&heavy_ode);
    let xs: Vec<f64> = (1..=30).map(|i| i as f64).collect();
    let ys = vec![0.0; xs.len()];
    let cfg = cfg_fast_rules(vec![rule_shared_bounds("K", Some(10_000.0), Some(5_000.0), None), rule_shared_init("A", 1.0)]);

    let t0 = Instant::now();
    let res = fit_nonlinear(&model, &[series_xy(0, "Heavy", &xs, &ys)], &HookContext::default(), &cfg);
    let elapsed = t0.elapsed().as_secs_f64();
    assert!(elapsed < 1.5, "heavy ODE VM budget should cap work quickly, took {elapsed:.3}s");
    let err = res.expect_err("heavy ODE VM budget must reject with OdeIntegrationFailed (CB-1982)");
    assert!(matches!(err, FitError::OdeIntegrationFailed { .. }), "expected OdeIntegrationFailed, got {err:?}");
}

#[test]
fn aud_03_01_02_dsl_branch_and_special_fn_budgets() {
    // AUD-03-01: Branch-expansion OOM, filter-class explosion, unscoped target charging, and linear select_outside_branch.
    let big_rhs = std::iter::repeat_n("1", 2_048).collect::<Vec<_>>().join("+");
    let mut poc1 = String::with_capacity(160_000);
    for i in 0..24 {
        poc1.push_str(&format!("v{i}={big_rhs}\n"));
    }
    for d in 0..4_096 {
        poc1.push_str(&format!("<{d}>Y=v0\n"));
    }
    let mut poc2 = String::with_capacity(120_000);
    for d in 0..4_096 {
        poc2.push_str(&format!("<{d}>Y=X\n"));
    }
    for i in 0..200 {
        poc2.push_str(&format!("<~{i},{}>Y=X\n", (i + 1) % 4_096));
    }
    let mut poc3 = String::with_capacity(64_000);
    for d in 0..100 {
        poc3.push_str(&format!("<{d}>k=1\n"));
    }
    poc3.push_str(&format!("Y={big_rhs}\n"));
    for (tag, poc) in [("PoC 1", &poc1), ("PoC 2", &poc2), ("PoC 3", &poc3)] {
        let t0 = Instant::now();
        assert_dsl_compile_err(poc);
        assert!(t0.elapsed().as_secs_f64() < 2.0, "{tag} should fail fast");
    }

    let mut poc4 = String::with_capacity(900_000);
    poc4.push_str("<A> s = 1\n<A> Y = s\n");
    for i in 0..200 {
        poc4.push_str(&format!("<~A> v{i} = {big_rhs}\n"));
    }
    for _ in 0..4_000 {
        poc4.push_str("Y = s\n");
    }
    let t2 = Instant::now();
    let compiled_poc4 = dsl_compile(&poc4);
    assert!(t2.elapsed().as_secs_f64() < 2.0, "PoC 4 select_outside_branch must stay linear");
    assert_approx_eq(compiled_poc4.eval(&[1.0], &[], 0).unwrap(), 1.0, 1e-14, 1e-14, "PoC 4 <A>");

    let shadowed = dsl_compile("<A> s = 10\n<A> Y = s\nY = s + 100\n<~A> s = 20\nY = s + 5\n");
    assert_approx_eq(shadowed.eval(&[1.0], &[], 0).unwrap(), 10.0, 1e-14, 1e-14, "shadowed <A>");
    assert_approx_eq(shadowed.eval(&[1.0], &[], 1).unwrap(), 25.0, 1e-14, 1e-14, "shadowed <~A>");

    let valid = dsl_compile("<A> m = 2\n<B> m = 5\nbase = m * X\nY = base + b");
    assert_approx_eq(valid.eval(&[3.0], &[1.0], 0).unwrap(), 7.0, 1e-14, 1e-14, "valid <A>");
    assert_approx_eq(valid.eval(&[3.0], &[1.0], 1).unwrap(), 16.0, 1e-14, 1e-14, "valid <B>");

    // AUD-03-02: Debye overflow/underflow O(1) bounds, special-fn VM step metering, and ODE RHS budget.
    let m_ovf = dsl_compile("Y = besseli(0, 500000)");
    let t0 = Instant::now();
    assert_eq!(m_ovf.eval(&[0.0], &[], 0), None);
    assert!(t0.elapsed().as_secs_f64() < 0.05, "besseli overflow should reject in O(1)");
    assert_eq!(dsl_compile("Y = besselk(2000, 2000)").eval(&[0.0], &[], 0), Some(0.0));

    for (call, count) in [("besseli(1000, 1000)", 400), ("besseljn(5000, 5000)", 40), ("besselk(1500, 1000)", 80)] {
        let src = format!("s = 0\n{}Y = s", format!("s = s + {call}\n").repeat(count));
        let m = dsl_compile(&src);
        let t = Instant::now();
        assert_eq!(m.eval(&[0.0], &[], 0), None, "chained {call} must trip MAX_VM_STEPS");
        assert!(t.elapsed().as_secs_f64() < 0.5, "chained {call} too slow");
    }

    let ode_heavy = dsl_compile("Y0 = A\ndY/dt = -k * Y + 1e-6 * besseljn(5000, 5000 + t)");
    let xs: Vec<f64> = (1..=20).map(f64::from).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_init("k", 500.0), rule_shared_init("A", 1.0)]);
    let t4 = Instant::now();
    let _ = fit_nonlinear(&ode_heavy, &[series_xy(0, "OdeHeavy", &xs, &[0.5; 20])], &HookContext::default(), &cfg);
    assert!(t4.elapsed().as_secs_f64() < 2.0, "ODE with heavy special fn must remain bounded");
}

#[test]
fn aud_03_30_47_zero_ode_and_utf8_lexer_diagnostics() {
    // AUD-03-30: ODE y_ref fallback when y0 == 0 && f0 == 0.
    let poly_ode = dsl_compile("Y(0) = 0\ndY/dt = t^5");
    for t in [0.5_f64, 1.0, 2.0, 3.0] {
        assert_approx_eq(poly_ode.eval(&[t], &[], 0).unwrap(), t.powi(6) / 6.0, 1e-9, 1e-6, &format!("t^5 ODE at {t}"));
    }
    let delayed_ode = dsl_compile("Y(0) = 0\ndY/dt = IF(t < 1, 0, sin(t - 1))");
    for t in [0.5_f64, 1.0, 1.5, 2.0, 3.5] {
        let exact = if t <= 1.0 { 0.0 } else { 1.0 - (t - 1.0).cos() };
        assert_approx_eq(delayed_ode.eval(&[t], &[], 0).unwrap(), exact, 1e-6, 1e-5, &format!("delayed ODE at {t}"));
    }

    // AUD-03-47: UTF-8 scalar lexer error reporting preserves Unicode scalar without garbling lead byte.
    for (name, src, want, forbid) in
        [("utf8_minus", "Y = a * X \u{2212} b", '\u{2212}', Some('\u{00E2}')), ("utf8_alpha", "Y = \u{03B1} * X", '\u{03B1}', None)]
    {
        let FitError::DslCompileError { message, .. } = CompiledDslModel::compile(name, src).unwrap_err() else {
            panic!("expected DslCompileError for {name}");
        };
        assert!(message.contains(want), "{name}: expected `{want}` in `{message}`");
        if let Some(bad) = forbid {
            assert!(!message.contains(bad), "{name}: garbled `{bad}` in `{message}`");
        }
    }
}

#[test]
fn fa_sec08_01_dsl_dataset_scoped_branch_precedence_over_trailing_fallback() {
    let m_a = dsl_compile("<A> Y = Baseline\nY = Bottom + (Top - Bottom) / (1 + 10^(LogEC50 - X))");
    assert_eq!(m_a.param_names(), &["Baseline", "Bottom", "Top", "LogEC50"]);
    assert_approx_eq(m_a.eval(&[0.0], &[42.0, 10.0, 100.0, 0.0], 0).unwrap(), 42.0, 1e-12, 1e-12, "<A> Baseline");
    assert_approx_eq(m_a.eval(&[0.0], &[42.0, 10.0, 100.0, 0.0], 1).unwrap(), 55.0, 1e-12, 1e-12, "ds1 fallback");

    let m_not_a = dsl_compile("<~A> Y = a * X\nY = b * X");
    assert_eq!(m_not_a.param_names(), &["b", "a"]);
    for (ds, exp) in [(0, 40.0), (1, 12.0), (2, 12.0)] {
        assert_approx_eq(m_not_a.eval(&[4.0], &[10.0, 3.0], ds).unwrap(), exp, 1e-12, 1e-12, &format!("<~A> ds{ds}"));
    }

    let m_any = dsl_compile("<A> Y = Baseline\nm = 3\nY = m * X");
    assert_eq!(m_any.param_names(), &["Baseline"]);
    assert_eq!((m_any.eval(&[5.0], &[7.0], 0), m_any.eval(&[5.0], &[7.0], 1)), (Some(7.0), Some(15.0)));

    let m_not_a_loc = dsl_compile("<~A> Y = a * X\nm = 3\nY = m * X");
    assert_eq!(m_not_a_loc.param_names(), &["a"]);
    assert_eq!((m_not_a_loc.eval(&[5.0], &[4.0], 0), m_not_a_loc.eval(&[5.0], &[4.0], 1)), (Some(15.0), Some(20.0)));

    assert_dsl_compile_err("<A> Y = Baseline\nm = 3");

    let m_ode = dsl_compile("<A> Y0 = A0\n<A> dY/dX = -k1 * Y\nY0 = B0\ndY/dX = -k2 * Y");
    assert_eq!(m_ode.kind(), DslEquationKind::OdeFirstOrder);
    assert_approx_eq(m_ode.eval(&[2.0], &[0.5, 1.5, 20.0, 50.0], 0).unwrap(), 20.0 * (-1.0_f64).exp(), 1e-9, 1e-6, "<A> ODE");
    assert_approx_eq(m_ode.eval(&[2.0], &[0.5, 1.5, 20.0, 50.0], 1).unwrap(), 50.0 * (-3.0_f64).exp(), 1e-9, 1e-6, "ds1 ODE");
}

#[test]
fn fa_sec08_05_lowercase_local_t_forward_and_out_of_scope_rejected() {
    for bad in [
        "u = t * k\nt = X^2\nY = u",
        "t = t + 1\nY = t",
        "<A> t = 2 * X\n<A> Y = a * t\n<B> Y = b * t",
        "<A> t = 2 * X\n<A> Y = a * t\n<~A> Y = b * t",
        "Y0 = t + 1\nt = X^2\ndY/dX = -k * Y",
        "<A> t = 2\n<B> Y0 = t\n<B> dY/dX = -k * Y",
    ] {
        assert_dsl_compile_err(bad);
    }

    let valid = dsl_compile("t = 2 * X\nY = a * t");
    assert_eq!(valid.param_names(), &["a"]);
    assert_eq!(valid.eval(&[3.0], &[5.0], 0), Some(30.0));

    let alias_t = dsl_compile("Y = A * exp(-t * X)");
    assert_eq!(alias_t.param_names(), &["A"]);
    assert!(alias_t.warnings().iter().any(|w| w.kind == DslWarningKind::AliasTWithPredictorX && w.identifier == "t"));
    assert!(dsl_compile("Y0 = A0\ndY/dt = -k * Y + c * t").warnings().is_empty());
}

#[test]
fn fa_sec08_07_strip_comment_earliest_delimiter() {
    let m1 = dsl_compile("; note #1\nY = A * X ; sample #2");
    assert_eq!(m1.param_names(), &["A"]);
    assert_eq!(m1.eval(&[3.0], &[4.0], 0), Some(12.0));
    assert_eq!(dsl_compile("Y = A * X ; disabled # initial: A = 99").initial_guess(&[DataPoint::xy(1.0, 2.0)]), vec![1.0]);
    assert_eq!(dsl_compile("Y = A * X ; initial: A = 7").initial_guess(&[DataPoint::xy(1.0, 2.0)]), vec![7.0]);
    assert_eq!(dsl_compile("Y = A * X # sample ;1").eval(&[3.0], &[4.0], 0), Some(12.0));
}

#[test]
fn fa_sec08_08_multi_branch_ode_missing_ic_compile_error() {
    for bad in [
        "<A> Y0 = yA\n<A> dY/dX = -k1 * Y\n<B> dY/dX = -k2 * Y",
        "<A> Y0 = yA\n<A> dY/dX = -k1 * Y\ndY/dX = -k2 * Y",
        "<A> Y0 = yA\n<A> dY/dX = -k1 * Y\n<~A> dY/dX = -k2 * Y",
        "<A> Y0 = yA\n<A> k_eff = k1\n<B> k_eff = k2\ndY/dX = -k_eff * Y",
    ] {
        assert_dsl_compile_err(bad);
    }

    let ok = dsl_compile("<A> Y0 = yA\nY0 = yDef\n<A> dY/dX = -k1 * Y\ndY/dX = -k2 * Y");
    assert_approx_eq(ok.eval(&[2.0], &[0.5, 1.0, 10.0, 30.0], 0).unwrap(), 10.0 * (-1.0_f64).exp(), 1e-9, 1e-6, "ds0 <A> IC");
    assert_approx_eq(ok.eval(&[2.0], &[0.5, 1.0, 10.0, 30.0], 1).unwrap(), 30.0 * (-2.0_f64).exp(), 1e-9, 1e-6, "ds1 fallback IC");
}

#[test]
fn fa_sec08_11_predictor_index_x00_and_overflow_consistent() {
    for &(src, params, check_no_warn, x, p, exp) in &[
        ("Y = X00 * a", &["X00", "a"][..], true, &[10.0][..], &[2.0, 5.0][..], 10.0),
        ("Y = X999999999999999999999999999 * a", &["X999999999999999999999999999", "a"][..], true, &[10.0][..], &[3.0, 4.0][..], 12.0),
        ("Y = X01 * a + X2 * b", &["a", "b"][..], false, &[3.0, 7.0][..], &[2.0, 5.0][..], 41.0),
    ] {
        let m = dsl_compile(src);
        assert_eq!(m.param_names(), params, "src={src}");
        if check_no_warn {
            assert!(m.warnings().is_empty(), "src={src}: {:?}", m.warnings());
        }
        assert_eq!(m.eval(x, p, 0), Some(exp));
    }
}

#[test]
fn fa_sec08_12_opcode_budget_error_reports_remaining_limit() {
    let mut src = String::from("<A> a = X + 1\n");
    for _ in 0..7_500 {
        src.push_str("<A> a = a + p - q + 1\n");
    }
    src.push_str("<A> Y = a\n<B> b = X + 1\n");
    for _ in 0..7_500 {
        src.push_str("<B> b = b + p - q + 1\n");
    }
    src.push_str("<B> Y = b");

    let msg = CompiledDslModel::compile("multi_branch_budget", &src).unwrap_err().to_string();
    assert!(
        msg.contains("remaining bytecode budget") && msg.contains("of 100000 total opcodes") && !msg.contains("exceeds total bytecode budget"),
        "got: {msg}"
    );
}

#[test]
fn r1_s03_04_implicit_dsl_handles_tiny_and_large_scales_without_fixed_clamps() {
    let model = dsl_compile("Y = A*(X - Y)");
    assert_eq!(model.kind(), DslEquationKind::Implicit);
    for &(src, x, p, exp, tol) in &[
        ("Y = A*(X - Y)", 5e-14, &[1.0][..], 2.5e-14, 1e-16),
        ("Y = A*(X - Y)", 200_000.0, &[1.0][..], 100_000.0, 1.0),
        ("Y + 1e12 = X", 0.0, &[][..], -1e12, 1e2),
        ("Y + 1e-18 = X", 0.0, &[][..], -1e-18, 1e-24),
    ] {
        let got = dsl_compile(src).eval(&[x], p, 0).unwrap();
        assert!((got - exp).abs() < tol, "{src} at {x}: got {got}, exp {exp}");
    }
    assert!(dsl_compile("Y * Y + 1 = 0").eval(&[0.0], &[], 0).is_none());
}

#[test]
fn r1_s03_08_y0_assignment_in_non_ode_dsl_is_local_variable() {
    let model = dsl_compile("Y0 = 5\nY = Y0*exp(-K*X)");
    assert_eq!(model.kind(), DslEquationKind::Explicit);
    assert_eq!(model.param_names(), &["K"]);
    assert!((model.eval(&[0.0], &[0.5], 0).unwrap() - 5.0).abs() < 1e-12);
    assert!((model.eval(&[2.0], &[0.5], 0).unwrap() - 5.0 * (-1.0_f64).exp()).abs() < 1e-12);

    assert_eq!(dsl_compile("Y = Y0*exp(-K*X)").param_names(), &["Y0", "K"]);
    assert_dsl_compile_err("Y(0) = 5\nY = A*exp(-K*X)");

    let ode = dsl_compile("Y0 = 5\ndY/dX = -K*Y");
    assert_eq!(ode.kind(), DslEquationKind::OdeFirstOrder);
    assert_eq!(ode.param_names(), &["K"]);
    assert!((ode.eval(&[1.0], &[0.5], 0).unwrap() - 5.0 * (-0.5_f64).exp()).abs() < 1e-7);
}

#[test]
fn r1_s03_09_dsl_compilation_scales_linearly_across_transforms_initials_and_prefixes() {
    let build_transforms = |n: usize| {
        let mut s = String::from("[Equation]\nY = A*X + B\n[Transforms]\nT0 = A + B\n");
        for i in 1..n {
            s.push_str(&format!("T{i} = T{} + 1\n", i - 1));
        }
        s
    };
    let m1000 = dsl_compile(&build_transforms(1_000));
    let m4000 = dsl_compile(&build_transforms(4_000));
    let derived = m4000.derived_transforms(&[2.0, 3.0]);
    assert_eq!((m1000.derived_transforms(&[2.0, 3.0]).len(), derived.len()), (1_000, 4_000));
    assert!((derived[3_999].value - 4_004.0).abs() < 1e-12);

    let build_inits = |n: usize| {
        let mut s = String::from("[Equation]\nY = A*X + B\n[InitialValues]\nL0 = YMIN\n");
        for i in 1..n {
            s.push_str(&format!("L{i} = L{} + 0.1\n", i - 1));
        }
        s.push_str(&format!("A = L{}\nB = YMAX\n", n - 1));
        s
    };
    let _ = dsl_compile(&build_inits(1_000));
    let g = dsl_compile(&build_inits(4_000)).initial_guess(&[DataPoint::xy(0.0, 10.0), DataPoint::xy(1.0, 20.0)]);
    assert!((g[0] - (10.0 + 3_999.0 * 0.1)).abs() < 1e-6 && (g[1] - 20.0).abs() < 1e-12);

    let mut prefix_src = String::from("[Equation]\nY = A*X\n");
    for i in 1..=2_000 {
        prefix_src.push_str(&format!("<{i}> Y = A*X + {i}\n"));
    }
    let m_pref = dsl_compile(&prefix_src);
    assert!((m_pref.eval(&[2.0], &[3.0], 0).unwrap() - 6.0).abs() < 1e-12);
    assert!((m_pref.eval(&[2.0], &[3.0], 1_500).unwrap() - 1_506.0).abs() < 1e-12);

    assert_dsl_compile_err(&format!("Y = A*X\n[Transforms]\n{}", "T = A\n".repeat(200_000)));
}

#[test]
fn r1_s03_10_ode_fit_work_is_bounded_and_returns_cleanly() {
    let model = dsl_compile("Y0 = A\ndY/dX = -K*(Y - sin(X))");
    let xs: Vec<f64> = (1..=50).map(|i| i as f64).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| x.sin() + 0.01 * (-x).exp()).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_init("K", 2000.0)]);

    let t0 = Instant::now();
    let res = fit_nonlinear(&model, &[series_xy(0, "A", &xs, &ys)], &HookContext::default(), &cfg);
    assert!(t0.elapsed().as_secs_f64() < 1.0, "stiff ODE fit exceeded 1s budget");
    if let Err(err) = res {
        assert!(matches!(err, FitError::OdeIntegrationFailed { .. }), "got {err:?}");
    }
}

#[test]
fn r1_s03_10_unsorted_and_two_sided_ode_sweeps_match_sorted_and_succeed() {
    let model = dsl_compile("Y(0) = A0\ndY/dX = -K * Y");
    let (true_a0, true_k) = (12.0, 0.35);
    let sorted_xs: Vec<f64> = (-3..=10).map(|i| i as f64).collect();
    let sorted_ys: Vec<f64> = sorted_xs.iter().map(|&x| true_a0 * (-true_k * x).exp()).collect();
    let rev_xs: Vec<f64> = sorted_xs.iter().copied().rev().collect();
    let rev_ys: Vec<f64> = sorted_ys.iter().copied().rev().collect();

    let eval_params: Vec<f64> = model.param_names().iter().map(|n| if n == "K" { true_k } else { true_a0 }).collect();
    for (&x, &y) in rev_xs.iter().zip(rev_ys.iter()) {
        assert!((model.eval(&[x], &eval_params, 0).unwrap() - y).abs() < 1e-6);
    }

    let cfg = cfg_fast();
    let fit_s = fit_with(&model, &[series_xy(0, "Sorted", &sorted_xs, &sorted_ys)], &cfg);
    let fit_r = fit_with(&model, &[series_xy(0, "Reversed", &rev_xs, &rev_ys)], &cfg);
    for (ps, pr) in fit_s.parameters.iter().zip(fit_r.parameters.iter()) {
        assert!((ps.estimate - pr.estimate).abs() < 1e-6);
        let exp = if pr.name == "K" { true_k } else { true_a0 };
        assert!((pr.estimate - exp).abs() < 1e-4);
    }
}

#[test]
fn r1_s03_10_stiff_ode_fit_budget_fails_cleanly_with_structured_error() {
    let model = dsl_compile("Y0 = A\ndY/dX = -K * Y");
    let xs: Vec<f64> = (1..=30).map(|i| i as f64).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_bounds("K", Some(100_000.0), Some(50_000.0), None)]);
    let t0 = Instant::now();
    let err = fit_nonlinear(&model, &[series_xy(0, "VeryStiff", &xs, &vec![0.0; xs.len()])], &HookContext::default(), &cfg).unwrap_err();
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    assert!(matches!(err, FitError::OdeIntegrationFailed { .. }), "got {err:?}");
}

#[test]
fn r1_s03_11_missing_predictor_returns_none_not_zero() {
    let m2 = dsl_compile("Y = A*X + B*X2");
    assert!(m2.eval(&[2.0], &[1.0, 100.0], 0).is_none());
    assert!(dsl_compile("Y = A*X1 + B*X3").eval(&[2.0, 3.0], &[1.0, 5.0], 0).is_none());
    assert!((m2.eval(&[2.0, 4.0], &[3.0, 10.0], 0).unwrap() - 46.0).abs() < 1e-12);

    let ode = dsl_compile("Y0 = 0\ndY/dX = A + B * X2");
    assert!(ode.eval(&[2.0], &[1.0, 5.0], 0).is_none());
    assert!((ode.eval(&[2.0, 3.0], &[1.0, 5.0], 0).unwrap() - 32.0).abs() < 1e-7);

    let ds_1d = series_xy(0, "OnlyX1", &[1.0, 2.0, 3.0, 4.0], &[1.0, 2.0, 3.0, 4.0]);
    assert!(fit_nonlinear(&m2, &[ds_1d], &HookContext::default(), &SolverConfig::default()).is_err());
}

#[test]
fn r2_s03_02_deeply_nested_and_long_dsl_equations_never_overflow_stack() {
    let handle = std::thread::Builder::new()
        .name("r2-s03-02-small-stack".to_owned())
        .stack_size(256 * 1024)
        .spawn(|| {
            for deep in [format!("Y = {}X{}", "(".repeat(20_000), ")".repeat(20_000)), format!("Y = {}X", "-".repeat(20_000))] {
                let r = format_model_equation_tex("custom_dsl", Some(&deep), &[], false, 4);
                assert_valid_tex_text_escapes(&r);
                assert!(r.starts_with("Y = "));
            }
            let r_sum = format_model_equation_tex("custom_dsl", Some(&format!("Y = {}", vec!["X"; 2_000].join(" + "))), &[], false, 4);
            assert!(!r_sum.contains("f_{") && r_sum.matches(" + X").count() == 1_999);

            let r_prod = format_model_equation_tex("custom_dsl", Some(&format!("Y = ({}) / 2", vec!["X"; 2_000].join(" * "))), &[], false, 4);
            assert!(!r_prod.contains("f_{") && r_prod.contains("\\frac{") && r_prod.ends_with("}{2}"));

            let nested_ok = format!("Y = {}X + A{}", "(".repeat(120), ")".repeat(120));
            assert_eq!(format_model_equation_tex("custom_dsl", Some(&nested_ok), &[("A".to_owned(), 7.0)], true, 4), "Y = X + 7");
        })
        .unwrap();
    handle.join().unwrap();
}

#[test]
fn r2_s03_07_custom_dsl_implicit_locals_and_dataset_prefixes() {
    let imp = "Y + a * sin(Y) = X";
    let _ = dsl_compile(imp);
    assert_eq!(format_model_equation_tex("custom_dsl", Some(imp), &[("a".to_owned(), 0.5)], true, 4), "Y + 0.5 \\cdot \\sin(Y) = X");

    let bare = "Y^2 + a * Y - X";
    let _ = dsl_compile(bare);
    assert_eq!(format_model_equation_tex("custom_dsl", Some(bare), &[("a".to_owned(), 2.0)], true, 4), "Y^{2} + 2 \\cdot Y - X = 0");

    let multi = "kobs = kon * X + koff\nY = Span * (1 - exp(-kobs * X))";
    let _ = dsl_compile(multi);
    let multi_sub = format_model_equation_tex(
        "custom_dsl",
        Some(multi),
        &[("kon".to_owned(), 2.0), ("koff".to_owned(), 0.5), ("Span".to_owned(), 100.0)],
        true,
        4,
    );
    assert!(!multi_sub.contains("kobs") && multi_sub.contains("100") && multi_sub.contains("2 \\cdot X + 0.5"), "{multi_sub}");

    let mut dag = String::from("L0 = X + A\n");
    for i in 1..=16 {
        dag.push_str(&format!("L{i} = L{p} + L{p}\n", p = i - 1));
    }
    dag.push_str("Y = L16");
    let dag_tex = format_model_equation_tex("custom_dsl", Some(&dag), &[("A".to_owned(), 3.0)], true, 4);
    assert!(dag_tex.contains("\\text{L16};") && dag_tex.contains("\\text{L0} = X + 3") && dag_tex.len() < 4096);
    assert_valid_tex_text_escapes(&dag_tex);

    let prefixed = "<A> I = 0\n<~A> I = 5\n<A> Y = Top * X + I\n<B:D> Y = Bottom + Top * X + I";
    let _ = dsl_compile(prefixed);
    let params = [("Top".to_owned(), 3.0), ("Bottom".to_owned(), 10.0)];
    let ds0 = format_model_equation_tex("custom_dsl", Some(prefixed), &params, true, 4);
    assert_eq!(ds0, format_model_equation_tex_for_dataset("custom_dsl", Some(prefixed), &params, Some(0), true, 4));
    assert!(ds0.contains("3 \\cdot X + 0") && !ds0.contains("10"), "ds0={ds0}");
    let ds1 = format_model_equation_tex_for_dataset("custom_dsl", Some(prefixed), &params, Some(1), true, 4);
    assert!(ds1.contains("10 + 3 \\cdot X + 5"), "ds1={ds1}");
}

#[test]
fn rv36_dsl_exponentiation_binds_tighter_than_prefix_unary() {
    for &(src, x, p, exp, tol) in &[
        ("Y = -2^2", 0.0, &[][..], -4.0, 0.0),
        ("Y = (-2)^2", 0.0, &[][..], 4.0, 0.0),
        ("Y = -X^2 + A", 3.0, &[10.0][..], 1.0, 0.0),
        ("Y = X^-2", 2.0, &[][..], 0.25, 0.0),
        ("Y = -X^-2", 2.0, &[][..], -0.25, 0.0),
        ("Y = 2^3^2", 0.0, &[][..], 512.0, 0.0),
        ("Y = 2^-3^2", 0.0, &[][..], 2.0_f64.powf(-9.0), 1e-15),
    ] {
        let got = dsl_compile(src).eval(&[x], p, 0).unwrap();
        assert!((got - exp).abs() <= tol, "{src}: got {got}, exp {exp}");
    }
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = -X^2 + A"), &[], false, 4), "Y = -X^{2} + A");

    let quad = dsl_compile("Y = -X^2 + A");
    let xs = [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0];
    let ys: Vec<f64> = xs.iter().map(|&x| -(x * x) + 12.5).collect();
    let fit = fit_default(&quad, &[series_xy(0, "Parabola", &xs, &ys)]);
    assert_eq!(fit.status, FitStatus::Converged);
    assert!((param_val(&fit, "A") - 12.5).abs() < 1e-10);
}

#[test]
fn rv42_dsl_min_max_propagate_nan_and_modulo_zero_is_checked() {
    for bad in [
        "Y = min(asin(2), 1)",
        "Y = max(acos(2), 1)",
        "Y = min((-1)^0.5, 1)",
        "Y = max(1, (-1)^0.5)",
        "Y = min(NAN, 1)",
        "Y = max(1, NAN)",
        "Y = sign((-1)^0.5)",
        "Y = X % 0",
        "Y = 5 % 0",
    ] {
        assert_eq!(dsl_compile(bad).eval(&[3.0], &[], 0), None, "bad=`{bad}`");
    }
    assert_eq!(dsl_compile("Y = min(X, INF)").eval(&[4.5], &[], 0), Some(4.5));
    assert_eq!(dsl_compile("Y = X % 2").eval(&[7.5], &[], 0), Some(1.5));
}

#[test]
fn rv68_rk45_ode_shrinks_step_when_trial_stages_probe_outside_domain() {
    let ode = dsl_compile("Y0 = 1\ndY/dX = -sqrt(Y)");
    for x in [0.25_f64, 0.75, 1.25, 1.75, 1.95, 1.99, 1.999, 1.9999] {
        assert!((ode.eval(&[x], &[], 0).unwrap() - (1.0 - 0.5 * x).powi(2)).abs() < 5e-7, "X={x}");
    }

    let ode_fit = dsl_compile("Y0 = A\ndY/dX = -k * sqrt(Y)");
    let xs = [0.0, 0.4, 0.8, 1.2, 1.6, 1.9, 1.98];
    let ys: Vec<f64> = xs.iter().map(|&x| (2.0_f64 - x).powi(2)).collect();
    let cfg = SolverConfig {
        parameter_rules: vec![rule_local_bounds("A", Some(3.5), Some(0.1), None), rule_local_bounds("k", Some(1.7), Some(0.1), None)],
        compute_profile_ci: false,
        ..SolverConfig::default()
    };
    let fit = fit_with(&ode_fit, &[series_xy(0, "SqrtOde", &xs, &ys)], &cfg);
    assert_eq!(fit.status, FitStatus::Converged);
    assert!((param_val(&fit, "A") - 4.0).abs() < 1e-4 && (param_val(&fit, "k") - 2.0).abs() < 1e-4);
    assert_eq!(dsl_compile("Y0 = -1\ndY/dX = -sqrt(Y)").eval(&[0.5], &[], 0), None);
}

#[test]
fn rv69_implicit_root_finder_rejects_poles_and_finds_true_roots() {
    for pole in ["1 / (Y - A) = 0", "1e-20 / (Y - A) = 0", "IF(Y > A, 1, -1) = 0"] {
        assert_eq!(dsl_compile(pole).eval(&[1.0], &[2.0], 0), None, "{pole}");
    }
    assert!((dsl_compile("1 / (Y - 0.5) + 1 = 0").eval(&[1.0], &[], 0).unwrap() - (-0.5)).abs() < 1e-11);
}

#[test]
fn explicit_dsl_fit_wide_vm_budget_exceeded_across_individually_valid_calls() {
    use curvebook_fit::dsl::enter_explicit_fit_budget_override;

    let model = dsl_compile("Y = A * exp(-K * X) + B * sin(C * X) + D");
    // A single evaluation succeeds well below per-call MAX_VM_STEPS.
    assert!(model.eval(&[1.0], &[10.0, 0.3, 1.5, 0.8, 2.0], 0).is_some());

    let xs: Vec<f64> = (0..40).map(|i| i as f64 * 0.2).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| 10.0 * (-0.3 * x).exp() + 1.5 * (0.8 * x).sin() + 2.0).collect();
    let ds = series_xy(0, "ExplicitBudget", &xs, &ys);
    let cfg =
        SolverConfig { use_simplex_warm_start: false, compute_profile_ci: false, compute_hougaard: false, max_iters: 50, ..SolverConfig::default() };

    let err = {
        let _cap = enter_explicit_fit_budget_override(500);
        fit_nonlinear(&model, std::slice::from_ref(&ds), &HookContext::default(), &cfg)
            .expect_err("fit-wide explicit VM budget should fail deterministically")
    };
    assert_eq!(err, FitError::ExplicitVmBudgetExceeded { limit: 500 });

    // Once the override guard is dropped, the exact same fit succeeds under the default budget.
    let ok = fit_nonlinear(&model, &[ds], &HookContext::default(), &cfg).expect("default budget should allow normal explicit DSL fit");
    assert_eq!(ok.status, FitStatus::Converged);
}

#[test]
fn explicit_dsl_jacobian_and_trial_sweeps_deduct_from_fit_wide_budget() {
    use curvebook_fit::dsl::enter_explicit_fit_budget_override;

    let model = dsl_compile("Y = A * exp(-K * X) + B");
    let xs: Vec<f64> = (0..12).map(|i| i as f64 * 0.5).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| 50.0 * (-0.4 * x).exp() + 5.0).collect();
    let ds = series_xy(0, "JacobianAndTrial", &xs, &ys);
    let cfg = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("A", Some(20.0), None, None),
            rule_local_bounds("K", Some(0.1), None, None),
            rule_local_bounds("B", Some(1.0), None, None),
        ],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        max_iters: 100,
        ..SolverConfig::default()
    };

    // Budget enough for initial residual sweep (~12 * 13 = ~156 ops) so initial eval passes,
    // but insufficient for the finite-difference Jacobian (2 * 3 * 12 = 72 evals).
    let jac_err = {
        let _cap = enter_explicit_fit_budget_override(400);
        fit_nonlinear(&model, std::slice::from_ref(&ds), &HookContext::default(), &cfg)
            .expect_err("Jacobian sweep must deduct from fit-wide explicit VM budget")
    };
    assert_eq!(jac_err, FitError::ExplicitVmBudgetExceeded { limit: 400 });

    // Budget enough for initial residual + first Jacobian (~1,100 ops), but exhausted during
    // LM trial-step sweeps / subsequent iterations — must return ExplicitVmBudgetExceeded rather
    // than treating budget exhaustion as a rejected trial step.
    let trial_err = {
        let _cap = enter_explicit_fit_budget_override(1_400);
        fit_nonlinear(&model, &[ds], &HookContext::default(), &cfg).expect_err("trial sweeps must deduct from fit-wide explicit VM budget")
    };
    assert_eq!(trial_err, FitError::ExplicitVmBudgetExceeded { limit: 1_400 });
}

#[test]
fn nonlinear_fit_cancellable_aborts_promptly_during_sweep_and_jacobian() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, NonlinearFitSpec, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_fit::{EquationCategory, execute_analysis_cancellable, fit_nonlinear_cancellable};

    struct CancelAfterNEvals {
        inner: CompiledDslModel,
        evals: AtomicUsize,
        cancel_at: usize,
        cancelled: AtomicBool,
    }

    impl ParametricModel for CancelAfterNEvals {
        fn id(&self) -> &str {
            self.inner.id()
        }
        fn name(&self) -> &str {
            self.inner.name()
        }
        fn category(&self) -> EquationCategory {
            self.inner.category()
        }
        fn param_names(&self) -> &[String] {
            self.inner.param_names()
        }
        fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
            let n = self.evals.fetch_add(1, Ordering::Relaxed) + 1;
            if n >= self.cancel_at {
                self.cancelled.store(true, Ordering::Relaxed);
            }
            self.inner.eval(x, params, dataset_index)
        }
        fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
            self.inner.initial_guess(points)
        }
    }

    let inner = dsl_compile("Y = A * exp(-K * X) + B");
    let xs: Vec<f64> = (0..1_200).map(|i| i as f64 * 0.01).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| 10.0 * (-0.3 * x).exp() + 2.0).collect();
    let ds = series_xy(0, "CancelSweep", &xs, &ys);
    let cfg =
        SolverConfig { use_simplex_warm_start: false, compute_profile_ci: false, compute_hougaard: false, max_iters: 500, ..SolverConfig::default() };

    // 1. Mid-sweep cancellation aborts within a bounded observation stride (every 256 observations).
    let wrapper = CancelAfterNEvals { inner: inner.clone(), evals: AtomicUsize::new(0), cancel_at: 300, cancelled: AtomicBool::new(false) };
    let res = fit_nonlinear_cancellable(&wrapper, std::slice::from_ref(&ds), &HookContext::default(), &cfg, Some(&wrapper.cancelled));
    assert_eq!(res.expect_err("mid-sweep cancellation must return Cancelled"), FitError::Cancelled);
    let total_evals = wrapper.evals.load(Ordering::Relaxed);
    assert!(total_evals < 600, "expected cancellation to abort within one 256-observation stride after eval 300, got {total_evals} evals");

    // 2. Pre-cancelled execute_analysis_cancellable returns FitError::Cancelled immediately.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for r in 0..6 {
        xy.x_cells[r][0] = Cell::number(r as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 * (-0.3 * r as f64).exp() + 2.0);
    }
    let sheet = DataSheet::new("ds-cancel", "CancelXY", TableArchetype::Xy(xy)).unwrap();
    let mut nl = NonlinearFitSpec::new("custom_cancel");
    nl.custom_dsl = Some(String::from("Y = A * exp(-K * X) + B"));
    let spec = AnalysisSpec::new("fit-cancel", "ds-cancel", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let pre_cancelled = AtomicBool::new(true);
    let err = execute_analysis_cancellable(&spec, &sheet, &HookContext::default(), Some(&pre_cancelled))
        .expect_err("pre-cancelled analysis must return Cancelled");
    assert_eq!(err, FitError::Cancelled);
}

#[test]
fn multi_dataset_independent_fits_share_one_aggregate_budget_across_explicit_implicit_ode_and_rout() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use curvebook_doc::FitMethod;
    use curvebook_fit::EquationCategory;
    use curvebook_fit::dsl::{enter_explicit_fit_budget_override, enter_implicit_fit_budget_override, enter_ode_fit_budget_override};

    struct DatasetEvalTracker {
        inner: CompiledDslModel,
        per_dataset_evals: Vec<AtomicUsize>,
    }

    impl DatasetEvalTracker {
        fn new(inner: CompiledDslModel, n_datasets: usize) -> Self {
            Self { inner, per_dataset_evals: (0..n_datasets).map(|_| AtomicUsize::new(0)).collect() }
        }

        fn reset(&self) {
            for slot in &self.per_dataset_evals {
                slot.store(0, Ordering::Relaxed);
            }
        }

        fn count(&self, ds_idx: usize) -> usize {
            self.per_dataset_evals[ds_idx].load(Ordering::Relaxed)
        }
    }

    impl ParametricModel for DatasetEvalTracker {
        fn id(&self) -> &str {
            self.inner.id()
        }
        fn name(&self) -> &str {
            self.inner.name()
        }
        fn category(&self) -> EquationCategory {
            self.inner.category()
        }
        fn param_names(&self) -> &[String] {
            self.inner.param_names()
        }
        fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
            if let Some(slot) = self.per_dataset_evals.get(dataset_index) {
                slot.fetch_add(1, Ordering::Relaxed);
            }
            self.inner.eval(x, params, dataset_index)
        }
        fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
            self.inner.initial_guess(points)
        }
    }

    let n_ds = 6_usize;
    let xs: Vec<f64> = (1..=10).map(|i| i as f64 * 0.5).collect();

    // 1. Explicit DSL: 1 dataset succeeds under tight cap, 6 independent datasets exhaust shared budget and abort early.
    let explicit_model = DatasetEvalTracker::new(dsl_compile("Y = A * exp(-K * X) + B"), n_ds);
    let explicit_datasets: Vec<_> = (0..n_ds)
        .map(|d| {
            let amp = 40.0 + (d as f64) * 5.0;
            let ys: Vec<f64> = xs.iter().map(|&x| amp * (-0.4 * x).exp() + 5.0).collect();
            series_xy(d, &format!("ExpDs{d}"), &xs, &ys)
        })
        .collect();
    let explicit_cfg = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("A", Some(20.0), None, None),
            rule_local_bounds("K", Some(0.2), None, None),
            rule_local_bounds("B", Some(2.0), None, None),
        ],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 60,
        ..SolverConfig::default()
    };
    {
        let _cap = enter_explicit_fit_budget_override(20_000);
        let one = fit_nonlinear(&explicit_model, &explicit_datasets[..1], &HookContext::default(), &explicit_cfg)
            .expect("single explicit dataset should succeed under cap");
        assert_eq!(one.status, FitStatus::Converged);

        explicit_model.reset();
        let err = fit_nonlinear(&explicit_model, &explicit_datasets, &HookContext::default(), &explicit_cfg)
            .expect_err("6 independent explicit datasets must exhaust shared fit-wide budget");
        assert_eq!(err, FitError::ExplicitVmBudgetExceeded { limit: 20_000 });
        assert!(explicit_model.count(0) > 0);
        assert_eq!(explicit_model.count(n_ds - 1), 0, "remaining explicit datasets must not run after budget exhaustion");
    }

    // 2. Implicit DSL: 1 dataset succeeds under tight cap, 6 independent datasets exhaust shared budget and abort early
    //    (must return Err(FitError::ImplicitSolveFailed) rather than downgrading to per-dataset FitStatus::Diverged).
    let implicit_model = DatasetEvalTracker::new(dsl_compile("Y + C * sin(Y) = A * X"), n_ds);
    let implicit_datasets: Vec<_> = (0..n_ds)
        .map(|d| {
            let true_a = 1.2 + (d as f64) * 0.1;
            let true_c = 0.35;
            let ys: Vec<f64> = (1..=10).map(|i| 0.4 * (i as f64)).collect();
            let ds_xs: Vec<f64> = ys.iter().map(|&y| (y + true_c * y.sin()) / true_a).collect();
            series_xy(d, &format!("ImpDs{d}"), &ds_xs, &ys)
        })
        .collect();
    let implicit_cfg = SolverConfig {
        parameter_rules: vec![rule_local_bounds("C", Some(0.1), Some(-0.8), Some(0.8)), rule_local_bounds("A", Some(1.0), Some(0.1), Some(5.0))],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 60,
        ..SolverConfig::default()
    };
    {
        let _cap = enter_implicit_fit_budget_override(350_000);
        let one = fit_nonlinear(&implicit_model, &implicit_datasets[..1], &HookContext::default(), &implicit_cfg)
            .expect("single implicit dataset should succeed under cap");
        assert_eq!(one.status, FitStatus::Converged);

        implicit_model.reset();
        let err = fit_nonlinear(&implicit_model, &implicit_datasets, &HookContext::default(), &implicit_cfg)
            .expect_err("6 independent implicit datasets must exhaust shared budget and fail immediately");
        match err {
            FitError::ImplicitSolveFailed { reason } => {
                assert!(reason.contains("350000 VM steps per fit"), "unexpected implicit budget error: {reason}");
            }
            other => panic!("expected ImplicitSolveFailed, got {other:?}"),
        }
        assert!(implicit_model.count(0) > 0);
        assert_eq!(implicit_model.count(n_ds - 1), 0, "remaining implicit datasets must not run after budget exhaustion");
    }

    // 3. ODE DSL: 1 dataset succeeds under tight cap, 6 independent datasets exhaust shared budget and abort early
    //    (must return Err(FitError::OdeIntegrationFailed) rather than downgrading to per-dataset FitStatus::Diverged).
    let ode_model = DatasetEvalTracker::new(dsl_compile("Y0 = A0\ndY/dX = -K * Y"), n_ds);
    let ode_xs: Vec<f64> = (0..10).map(|i| i as f64 * 0.5).collect();
    let ode_datasets: Vec<_> = (0..n_ds)
        .map(|d| {
            let a0 = 30.0 + (d as f64) * 5.0;
            let ys: Vec<f64> = ode_xs.iter().map(|&x| a0 * (-0.35 * x).exp()).collect();
            series_xy(d, &format!("OdeDs{d}"), &ode_xs, &ys)
        })
        .collect();
    let ode_cfg = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("K", Some(0.15), Some(1e-4), Some(10.0)),
            rule_local_bounds("A0", Some(20.0), Some(1.0), Some(200.0)),
        ],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 60,
        ..SolverConfig::default()
    };
    {
        let _cap = enter_ode_fit_budget_override(2_500);
        let one =
            fit_nonlinear(&ode_model, &ode_datasets[..1], &HookContext::default(), &ode_cfg).expect("single ODE dataset should succeed under cap");
        assert_eq!(one.status, FitStatus::Converged);

        ode_model.reset();
        let err = fit_nonlinear(&ode_model, &ode_datasets, &HookContext::default(), &ode_cfg)
            .expect_err("6 independent ODE datasets must exhaust shared step budget and fail immediately");
        match err {
            FitError::OdeIntegrationFailed { reason } => {
                assert!(reason.contains("2500 adaptive RK45 steps per fit"), "unexpected ODE budget error: {reason}");
            }
            other => panic!("expected OdeIntegrationFailed, got {other:?}"),
        }
        assert!(ode_model.count(0) > 0);
        assert_eq!(ode_model.count(n_ds - 1), 0, "remaining ODE datasets must not run after budget exhaustion");
    }

    // 4. ROUT independent mode (Stage-1 Cauchy prefilter + Stage-2 OLS refit share the same fit-wide budget).
    let mut rout_datasets = explicit_datasets.clone();
    for ds in &mut rout_datasets {
        ds.points[4].y += 250.0;
    }
    let rout_cfg = SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, ..explicit_cfg.clone() };
    {
        // Measure single-dataset ROUT cost, then set cap at ~2x single-dataset cost so 1 dataset succeeds
        // while 6 independent ROUT datasets exhaust the shared budget during Stage-1 Cauchy prefiltering.
        explicit_model.reset();
        let one_uncapped = fit_nonlinear(&explicit_model, &rout_datasets[..1], &HookContext::default(), &rout_cfg).unwrap();
        assert_eq!(one_uncapped.status, FitStatus::Converged);
        let stage1_cap = explicit_model.count(0) * 22;

        let _cap = enter_explicit_fit_budget_override(stage1_cap);
        let one = fit_nonlinear(&explicit_model, &rout_datasets[..1], &HookContext::default(), &rout_cfg)
            .expect("single ROUT dataset should succeed under cap");
        assert_eq!(one.status, FitStatus::Converged);

        explicit_model.reset();
        let err = fit_nonlinear(&explicit_model, &rout_datasets, &HookContext::default(), &rout_cfg)
            .expect_err("6 independent ROUT datasets must exhaust shared fit-wide budget in Stage-1");
        assert_eq!(err, FitError::ExplicitVmBudgetExceeded { limit: stage1_cap });
        assert_eq!(explicit_model.count(n_ds - 1), 0, "remaining ROUT datasets must not run after Stage-1 exhaustion");
    }
    {
        // Cap large enough for Stage-1 Cauchy across all 6 datasets, but exhausted partway through Stage-2 OLS refits.
        explicit_model.reset();
        {
            let _cap = enter_explicit_fit_budget_override(1_000_000);
            let _ = fit_nonlinear(&explicit_model, &rout_datasets, &HookContext::default(), &rout_cfg).unwrap();
        }
        let stage1_plus_stage2_evals_per_ds = explicit_model.count(0);
        // Each explicit eval uses ~11 VM ops; 75% of full 6-dataset cost passes Stage-1 and fails mid-Stage-2.
        let stage2_cap = stage1_plus_stage2_evals_per_ds * n_ds * 8;
        explicit_model.reset();
        let _cap = enter_explicit_fit_budget_override(stage2_cap);
        let err = fit_nonlinear(&explicit_model, &rout_datasets, &HookContext::default(), &rout_cfg)
            .expect_err("6 independent ROUT datasets must exhaust shared fit-wide budget in Stage-2 refit");
        assert_eq!(err, FitError::ExplicitVmBudgetExceeded { limit: stage2_cap });
    }
}

#[test]
fn splitting_points_across_multiple_datasets_cannot_multiply_allowed_fit_work() {
    use curvebook_fit::dsl::enter_explicit_fit_budget_override;

    let model = dsl_compile("Y = A * exp(-K * X) + B");
    let xs_40: Vec<f64> = (0..40).map(|i| i as f64 * 0.3).collect();
    let ys_40: Vec<f64> = xs_40.iter().map(|&x| 50.0 * (-0.4 * x).exp() + 5.0).collect();

    let single_40 = [series_xy(0, "All40", &xs_40, &ys_40)];
    let split_4x10: Vec<_> = (0..4)
        .map(|d| {
            let sub_x: Vec<f64> = xs_40.iter().skip(d).step_by(4).copied().collect();
            let sub_y: Vec<f64> = ys_40.iter().skip(d).step_by(4).copied().collect();
            assert_eq!(sub_x.len(), 10);
            series_xy(d, &format!("Split4_{d}"), &sub_x, &sub_y)
        })
        .collect();
    let split_8x5: Vec<_> = (0..8)
        .map(|d| {
            let sub_x: Vec<f64> = xs_40.iter().skip(d).step_by(8).copied().collect();
            let sub_y: Vec<f64> = ys_40.iter().skip(d).step_by(8).copied().collect();
            assert_eq!(sub_x.len(), 5);
            series_xy(d, &format!("Split8_{d}"), &sub_x, &sub_y)
        })
        .collect();

    let cfg = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("A", Some(20.0), None, None),
            rule_local_bounds("K", Some(0.1), None, None),
            rule_local_bounds("B", Some(1.0), None, None),
        ],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 80,
        ..SolverConfig::default()
    };

    let cap_b = 12_000_usize;
    let _cap = enter_explicit_fit_budget_override(cap_b);

    // One 10-point or 5-point slice easily fits within cap B on its own.
    assert_eq!(fit_nonlinear(&model, &split_4x10[..1], &HookContext::default(), &cfg).unwrap().status, FitStatus::Converged);
    assert_eq!(fit_nonlinear(&model, &split_8x5[..1], &HookContext::default(), &cfg).unwrap().status, FitStatus::Converged);

    // Fitting all 40 points as 1 dataset fails at cap B, and splitting the same 40 points into
    // 4x10 or 8x5 independent datasets must ALSO fail at cap B rather than multiplying the allowance.
    assert_eq!(
        fit_nonlinear(&model, &single_40, &HookContext::default(), &cfg).expect_err("1x40 dataset must fail under cap B"),
        FitError::ExplicitVmBudgetExceeded { limit: cap_b }
    );
    assert_eq!(
        fit_nonlinear(&model, &split_4x10, &HookContext::default(), &cfg).expect_err("4x10 split datasets must also fail under cap B"),
        FitError::ExplicitVmBudgetExceeded { limit: cap_b }
    );
    assert_eq!(
        fit_nonlinear(&model, &split_8x5, &HookContext::default(), &cfg).expect_err("8x5 split datasets must also fail under cap B"),
        FitError::ExplicitVmBudgetExceeded { limit: cap_b }
    );
}

#[test]
fn multi_dataset_cancellable_fit_aborts_promptly_between_and_within_subfits() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_fit::{EquationCategory, fit_nonlinear_cancellable};

    struct MultiDatasetCancelProbe {
        inner: CompiledDslModel,
        cancel_on_dataset: usize,
        cancel_after_ds_evals: usize,
        per_dataset_evals: Vec<AtomicUsize>,
        cancelled: AtomicBool,
    }

    impl MultiDatasetCancelProbe {
        fn new(inner: CompiledDslModel, n_datasets: usize, cancel_on_dataset: usize, cancel_after_ds_evals: usize) -> Self {
            Self {
                inner,
                cancel_on_dataset,
                cancel_after_ds_evals,
                per_dataset_evals: (0..n_datasets).map(|_| AtomicUsize::new(0)).collect(),
                cancelled: AtomicBool::new(false),
            }
        }
    }

    impl ParametricModel for MultiDatasetCancelProbe {
        fn id(&self) -> &str {
            self.inner.id()
        }
        fn name(&self) -> &str {
            self.inner.name()
        }
        fn category(&self) -> EquationCategory {
            self.inner.category()
        }
        fn param_names(&self) -> &[String] {
            self.inner.param_names()
        }
        fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
            let ds_eval = self.per_dataset_evals[dataset_index].fetch_add(1, Ordering::Relaxed) + 1;
            if dataset_index == self.cancel_on_dataset && ds_eval >= self.cancel_after_ds_evals {
                self.cancelled.store(true, Ordering::Relaxed);
            }
            self.inner.eval(x, params, dataset_index)
        }
        fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
            self.inner.initial_guess(points)
        }
    }

    let inner = dsl_compile("Y = A * exp(-K * X) + B");
    let xs: Vec<f64> = (0..16).map(|i| i as f64 * 0.25).collect();
    let datasets: Vec<_> = (0..5)
        .map(|d| {
            let ys: Vec<f64> = xs.iter().map(|&x| (25.0 + d as f64 * 5.0) * (-0.3 * x).exp() + 2.0).collect();
            series_xy(d, &format!("CancelDs{d}"), &xs, &ys)
        })
        .collect();
    let cfg = SolverConfig {
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 100,
        ..SolverConfig::default()
    };

    // Measure exact evaluations for dataset 0 when uncancelled so we can trigger cancellation right as dataset 0 finishes
    // (between sub-fit 0 and sub-fit 1).
    let baseline = MultiDatasetCancelProbe::new(inner.clone(), 5, usize::MAX, usize::MAX);
    let ok = fit_nonlinear_cancellable(&baseline, &datasets, &HookContext::default(), &cfg, Some(&baseline.cancelled)).unwrap();
    assert_eq!(ok.status, FitStatus::Converged);
    let ds0_total_evals = baseline.per_dataset_evals[0].load(Ordering::Relaxed);
    assert!(ds0_total_evals > 0);

    // 1. Cancelled on the final evaluation of sub-fit 0 (between sub-fit 0 and sub-fit 1): sub-fits 1..5 never run.
    let between = MultiDatasetCancelProbe::new(inner.clone(), 5, 0, ds0_total_evals);
    let err_between = fit_nonlinear_cancellable(&between, &datasets, &HookContext::default(), &cfg, Some(&between.cancelled))
        .expect_err("cancellation between independent sub-fits must return Cancelled");
    assert_eq!(err_between, FitError::Cancelled);
    for (trailing, counter) in between.per_dataset_evals.iter().enumerate().skip(1) {
        assert_eq!(counter.load(Ordering::Relaxed), 0, "dataset {trailing} must not start after cancellation");
    }

    // 2. Cancelled mid-way within sub-fit 1: aborts promptly without starting sub-fits 2..5.
    let within = MultiDatasetCancelProbe::new(inner, 5, 1, 5);
    let err_within = fit_nonlinear_cancellable(&within, &datasets, &HookContext::default(), &cfg, Some(&within.cancelled))
        .expect_err("cancellation within sub-fit 1 must return Cancelled");
    assert_eq!(err_within, FitError::Cancelled);
    for (trailing, counter) in within.per_dataset_evals.iter().enumerate().skip(2) {
        assert_eq!(counter.load(Ordering::Relaxed), 0, "dataset {trailing} must not start after sub-fit 1 cancellation");
    }
}

#[test]
fn nested_fit_budget_scopes_propagate_consumed_work_to_outer_fit_guard() {
    use curvebook_fit::EquationCategory;
    use curvebook_fit::dsl::enter_explicit_fit_budget_override;

    // Evaluating this outer model executes an entire inner `fit_nonlinear` call (which enters its own
    // nested `SharedFitBudget` / `enter_*_fit_budget` guards on the same thread). Consumed VM ops from
    // each inner fit must accumulate into the outer fit's active budget rather than resetting it.
    struct NestedFitModel {
        inner_dsl: CompiledDslModel,
        inner_ds: [curvebook_fit::DatasetSeries; 1],
        inner_cfg: SolverConfig,
        param_names: Vec<String>,
    }

    impl ParametricModel for NestedFitModel {
        fn id(&self) -> &str {
            "nested_fit_probe"
        }
        fn name(&self) -> &str {
            "NestedFitProbe"
        }
        fn category(&self) -> EquationCategory {
            EquationCategory::UserDefined
        }
        fn param_names(&self) -> &[String] {
            &self.param_names
        }
        fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
            let _ = fit_nonlinear(&self.inner_dsl, &self.inner_ds, &HookContext::default(), &self.inner_cfg).ok()?;
            Some(params[0] * x[0] + params[1])
        }
        fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
            vec![1.0, 0.0]
        }
    }

    let inner_dsl = dsl_compile("Y = A * exp(-K * X) + B");
    let inner_xs: Vec<f64> = (0..8).map(|i| i as f64 * 0.5).collect();
    let inner_ys: Vec<f64> = inner_xs.iter().map(|&x| 30.0 * (-0.4 * x).exp() + 3.0).collect();
    let inner_ds = [series_xy(0, "Inner", &inner_xs, &inner_ys)];
    let inner_cfg = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("A", Some(20.0), None, None),
            rule_local_bounds("K", Some(0.2), None, None),
            rule_local_bounds("B", Some(1.0), None, None),
        ],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 30,
        ..SolverConfig::default()
    };

    // Cap of 25,000 ops is more than enough for ONE inner fit, so resetting on nested entry
    // would let an outer fit run arbitrarily many inner fits without ever failing. With hierarchical
    // propagation, repeated inner fits accumulate against the outer 25,000-op cap and fail deterministically.
    let _cap = enter_explicit_fit_budget_override(25_000);
    assert_eq!(fit_nonlinear(&inner_dsl, &inner_ds, &HookContext::default(), &inner_cfg).unwrap().status, FitStatus::Converged);

    let outer_model = NestedFitModel { inner_dsl, inner_ds, inner_cfg, param_names: vec!["M".to_owned(), "C".to_owned()] };
    let outer_ds = [series_xy(0, "Outer", &[1.0, 2.0, 3.0, 4.0, 5.0], &[3.0, 5.0, 7.0, 9.0, 11.0])];
    let outer_cfg = SolverConfig {
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 30,
        ..SolverConfig::default()
    };
    let err = fit_nonlinear(&outer_model, &outer_ds, &HookContext::default(), &outer_cfg)
        .expect_err("nested fit scopes must propagate consumed VM ops to outer fit-wide budget");
    assert_eq!(err, FitError::ExplicitVmBudgetExceeded { limit: 25_000 });
}

#[test]
fn dsl_compile_enforces_max_dsl_parameters_ceiling_and_preserves_small_fits() {
    use curvebook_fit::MAX_DSL_PARAMETERS;

    assert_eq!(MAX_DSL_PARAMETERS, 64);

    let terms_64: Vec<String> = (1..=MAX_DSL_PARAMETERS).map(|i| if i == 1 { format!("X * p{i}") } else { format!("p{i}") }).collect();
    let src_64 = format!("Y = {}", terms_64.join(" + "));
    let model_64 = CompiledDslModel::compile("exact_64", &src_64).expect("64 free parameters must compile");
    assert_eq!(model_64.param_names().len(), MAX_DSL_PARAMETERS);
    // oracle: analytical (2.0 * 1.0 + 63 * 1.0 = 65.0)
    assert_eq!(model_64.eval(&[2.0], &vec![1.0; MAX_DSL_PARAMETERS], 0), Some(65.0));

    let src_65 = format!("L1 = {}\nY = L1 + p65", terms_64.join(" + "));
    let err_65 = CompiledDslModel::compile("over_65", &src_65).expect_err("65 free parameters must fail compilation");
    match err_65 {
        FitError::DslCompileError { message, line, column } => {
            assert!(
                message.contains("Equation defines 65 free parameters, exceeding maximum supported parameter count (64)"),
                "unexpected message: {message}"
            );
            assert_eq!((line, column), (2, 10));
        }
        other => panic!("expected DslCompileError for 65 params, got {other:?}"),
    }

    // Implicit ODE `Y0` parameter also counts toward the 64-parameter ceiling.
    let ode_rhs_64: Vec<String> = (1..=MAX_DSL_PARAMETERS).map(|i| format!("p{i}")).collect();
    let ode_65_src = format!("dY/dX = -Y * ({})", ode_rhs_64.join(" + "));
    let ode_err = CompiledDslModel::compile("ode_implicit_y0_65", &ode_65_src).expect_err("64 explicit + implicit Y0 = 65 must fail");
    assert!(matches!(ode_err, FitError::DslCompileError { ref message, .. } if message.contains("65 free parameters")), "got {ode_err:?}");

    let terms_2000: Vec<String> = (1..=2_000).map(|i| format!("p{i}")).collect();
    let src_2000 = format!("Y = {}", terms_2000.join(" + "));
    let err_2000 = CompiledDslModel::compile("over_2000", &src_2000).expect_err("2,000 free parameters must fail compilation");
    match err_2000 {
        FitError::DslCompileError { message, .. } => {
            assert!(
                message.contains("Equation defines 2000 free parameters, exceeding maximum supported parameter count (64)"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected DslCompileError for 2,000 params, got {other:?}"),
    }

    // Small custom DSL models continue to work in both regression and plot_function_only modes.
    let small_dsl = CompiledDslModel::compile("small_decay", "Y = A * exp(-K * X) + B").expect("3-parameter DSL compiles");
    let (true_a, true_k, true_b) = (10.0_f64, 0.5_f64, 2.0_f64);
    let xs = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0];
    let ys: Vec<f64> = xs.iter().map(|&x| true_a * (-true_k * x).exp() + true_b).collect();
    let ds = [series_xy(0, "Decay", &xs, &ys)];

    let reg = fit_with(&small_dsl, &ds, &cfg_fast());
    assert_eq!(reg.status, FitStatus::Converged);
    assert_approx_eq(param_val(&reg, "A"), true_a, 1e-6, 1e-6, "DSL regression A");
    assert_approx_eq(param_val(&reg, "K"), true_k, 1e-6, 1e-6, "DSL regression K");
    assert_approx_eq(param_val(&reg, "B"), true_b, 1e-6, 1e-6, "DSL regression B");

    let plot_cfg = SolverConfig {
        plot_function_only: true,
        parameter_rules: vec![rule_shared_init("A", true_a), rule_shared_init("K", true_k), rule_shared_init("B", true_b)],
        ..cfg_fast()
    };
    let plot_res = fit_with(&small_dsl, &ds, &plot_cfg);
    assert_eq!(plot_res.status, FitStatus::NotFitted);
    assert_eq!(plot_res.k_free, 3);
    assert_eq!(plot_res.covariance.covariance_matrix.len(), 3);
    assert_eq!(plot_res.covariance.correlation_matrix.len(), 3);
    // oracle: analytical (exact noise-free initial curve has zero RSS)
    assert_approx_eq(plot_res.rss, 0.0, 1e-12, 1e-12, "DSL plot_function_only RSS");
}

#[test]
fn dsl_special_and_dist_builtins_meter_internal_work_against_fit_budget_and_cancel_promptly() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_fit::dsl::enter_explicit_fit_budget_override;
    use curvebook_fit::{EquationCategory, fit_nonlinear_cancellable};

    let xs: Vec<f64> = (1..=8).map(|i| i as f64).collect();
    let cfg = SolverConfig {
        parameter_rules: vec![rule_local_bounds("A", Some(1.8), None, None), rule_local_bounds("B", Some(1.3), None, None)],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        max_iters: 25,
        ..SolverConfig::default()
    };

    // Each model evaluates an iterative special/distribution builtin whose internal work far
    // exceeds constant-cost `1` op/call (~6-8 bytecode ops per call). Under a tight cap (below
    // the metered internal work), the fit must fail deterministically with
    // `ExplicitVmBudgetExceeded`; under a cap just above the metered work, it must converge.
    let cases: &[(&str, &str)] = &[
        ("IBeta", "Y = A * ibeta(250, 260, 0.49) + B * X"),
        ("IGamma", "Y = A * igamma(500, 480) + B * X"),
        ("TInv", "Y = A * tinv(0.05, 500) + B * X"),
        ("FInv", "Y = A * finv(0.05, 200, 250) + B * X"),
        ("ChiInv", "Y = A * chiinv(0.05, 500) + B * X"),
    ];

    for &(label, src) in cases {
        let model = dsl_compile(src);
        let ys: Vec<f64> = xs.iter().map(|&x| model.eval(&[x], &[2.0, 1.5], 0).expect("valid baseline eval")).collect();
        let ds = series_xy(0, label, &xs, &ys);

        // Find the minimal sufficient budget by doubling from a tight floor so we verify both
        // failure far below metered work and clean success just above it.
        let tight_cap = 1_500_usize;
        let err = {
            let _cap = enter_explicit_fit_budget_override(tight_cap);
            fit_nonlinear(&model, std::slice::from_ref(&ds), &HookContext::default(), &cfg)
                .expect_err("tight budget must fail on metered special/dist builtin work")
        };
        assert_eq!(err, FitError::ExplicitVmBudgetExceeded { limit: tight_cap }, "{label}: expected ExplicitVmBudgetExceeded");

        // Binary-search the exact transition budget [lo, hi] where `lo` fails and `hi` succeeds.
        let mut lo = tight_cap;
        let mut hi = tight_cap * 2;
        loop {
            let ok = {
                let _cap = enter_explicit_fit_budget_override(hi);
                fit_nonlinear(&model, std::slice::from_ref(&ds), &HookContext::default(), &cfg).is_ok()
            };
            if ok {
                break;
            }
            lo = hi;
            hi *= 2;
            assert!(hi <= 2_000_000, "{label}: metered fit unexpectedly exceeded 2M ops");
        }
        while hi - lo > 64 {
            let mid = lo + (hi - lo) / 2;
            let ok = {
                let _cap = enter_explicit_fit_budget_override(mid);
                fit_nonlinear(&model, std::slice::from_ref(&ds), &HookContext::default(), &cfg).is_ok()
            };
            if ok {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let fail_just_below = {
            let _cap = enter_explicit_fit_budget_override(lo);
            fit_nonlinear(&model, std::slice::from_ref(&ds), &HookContext::default(), &cfg).expect_err("budget just below metered work must fail")
        };
        assert_eq!(fail_just_below, FitError::ExplicitVmBudgetExceeded { limit: lo }, "{label}");

        let ok_just_above = {
            let _cap = enter_explicit_fit_budget_override(hi);
            fit_nonlinear(&model, &[ds], &HookContext::default(), &cfg).expect("budget just above metered work must succeed")
        };
        assert_eq!(ok_just_above.status, FitStatus::Converged, "{label}");
        assert!((param_val(&ok_just_above, "A") - 2.0).abs() < 1e-6, "{label}: A");
        assert!((param_val(&ok_just_above, "B") - 1.5).abs() < 1e-6, "{label}: B");
    }

    // Prompt AtomicBool cancellation on a special-builtin DSL model within a 16-eval stride.
    struct CancelOnSpecialModel {
        inner: CompiledDslModel,
        evals: AtomicUsize,
        cancel_at: usize,
        cancelled: AtomicBool,
    }

    impl ParametricModel for CancelOnSpecialModel {
        fn id(&self) -> &str {
            self.inner.id()
        }
        fn name(&self) -> &str {
            self.inner.name()
        }
        fn category(&self) -> EquationCategory {
            self.inner.category()
        }
        fn param_names(&self) -> &[String] {
            self.inner.param_names()
        }
        fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
            let n = self.evals.fetch_add(1, Ordering::Relaxed) + 1;
            if n >= self.cancel_at {
                self.cancelled.store(true, Ordering::Relaxed);
            }
            self.inner.eval(x, params, dataset_index)
        }
        fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
            self.inner.initial_guess(points)
        }
    }

    let cancel_model = dsl_compile("Y = A * ibeta(250, 260, 0.49) + B * X");
    let xs_long: Vec<f64> = (1..=200).map(|i| i as f64 * 0.1).collect();
    let ys_long: Vec<f64> = xs_long.iter().map(|&x| cancel_model.eval(&[x], &[2.0, 1.5], 0).unwrap()).collect();
    let ds_long = series_xy(0, "CancelSpecial", &xs_long, &ys_long);
    let wrapper = CancelOnSpecialModel { inner: cancel_model, evals: AtomicUsize::new(0), cancel_at: 20, cancelled: AtomicBool::new(false) };
    let cancel_res = fit_nonlinear_cancellable(&wrapper, &[ds_long], &HookContext::default(), &cfg, Some(&wrapper.cancelled));
    assert_eq!(cancel_res.expect_err("special-builtin fit must cancel promptly"), FitError::Cancelled);
    let total_evals = wrapper.evals.load(Ordering::Relaxed);
    assert!(total_evals <= 40, "expected cancellation within one 16-eval stride after eval 20, got {total_evals}");
}

#[test]
fn cb_316_ode_transforms_enforce_step_budget_and_meter_real_work() {
    use curvebook_fit::dsl::enter_ode_fit_budget_override;

    // 1. Inexpensive first-order ODE `[Transforms]` accurately evaluates `Y[...]` and inverts `X[...]`.
    let decay = dsl_compile("[Equation]\nY0 = A0\ndY/dX = -k * Y\n[Transforms]\ny_at_2 = Y[2.0]\nhalf_life = X[A0 / 2]");
    assert_eq!(decay.kind(), DslEquationKind::OdeFirstOrder);
    let t_ok = decay.derived_transforms(&[0.5, 100.0]);
    let y_at_2 = t_ok.iter().find(|s| s.name == "y_at_2").expect("y_at_2 transform").value;
    let half_life = t_ok.iter().find(|s| s.name == "half_life").expect("half_life transform").value;
    // oracle: analytical (Y(2) = 100*exp(-1), X(50) = ln(2)/0.5)
    assert_approx_eq(y_at_2, 100.0 * (-1.0_f64).exp(), 1e-5, 1e-5, "ODE Y[2.0]");
    assert_approx_eq(half_life, 2.0_f64.ln() / 0.5, 1e-4, 1e-4, "ODE X[A0/2]");

    // 2. Heavy-RHS ODE: a single short `Y[0.1]` fits within MAX_VM_STEPS (100_000), whereas chaining
    //    longer-span `Y[t]` calls or inverting `X[...]` must exceed MAX_VM_STEPS when real ODE VM ops
    //    and RK45 steps are metered (legacy flat `64` charged <1,000 and silently ran hundreds of thousands of ops).
    let heavy_y_model = dsl_compile(
        "[Equation]\nY0 = A0\ndY/dX = -k * Y + amp * sin(30 * X) + 0 * ibeta(300, 310, 0.49)\n[Transforms]\nsingle_y = Y[0.1]\nheavy_sum = Y[2.0] + Y[4.0] + Y[6.0] + Y[8.0] + Y[10.0] + Y[12.0] + Y[14.0] + Y[16.0] + Y[18.0] + Y[20.0]",
    );
    let heavy_params = [0.31_f64, 1.17_f64, 53.7_f64];
    let started = Instant::now();
    let t_heavy_y = heavy_y_model.derived_transforms(&heavy_params);
    assert!(started.elapsed().as_secs_f64() < 5.0, "budgeted ODE transforms must abort promptly");
    assert!(
        t_heavy_y.iter().any(|s| s.name == "single_y" && s.value.is_finite()),
        "single modest ODE Y[0.1] should succeed within MAX_VM_STEPS: {t_heavy_y:?}"
    );
    assert!(
        t_heavy_y.iter().all(|s| s.name != "heavy_sum"),
        "chained heavy ODE Y[2..20] must exceed MAX_VM_STEPS under real work metering: {t_heavy_y:?}"
    );

    let heavy_x_model = dsl_compile(
        "[Equation]\nY0 = A0\ndY/dX = -k * Y + 0.1 * sin(30 * X) + 0 * ibeta(300, 310, 0.49)\n[Transforms]\nnear_x = X[A0 * 0.95]\nfar_x = X[A0 * 0.01]",
    );
    let started_inv = Instant::now();
    let t_heavy_x = heavy_x_model.derived_transforms(&[0.37, 81.3]);
    assert!(started_inv.elapsed().as_secs_f64() < 5.0, "budgeted ODE X[...] inversion must abort promptly");
    assert!(
        t_heavy_x.iter().any(|s| s.name == "near_x" && s.value.is_finite()),
        "near ODE X[...] inversion should succeed within MAX_VM_STEPS: {t_heavy_x:?}"
    );
    assert!(
        t_heavy_x.iter().all(|s| s.name != "far_x"),
        "far heavy ODE X[...] inversion must hit MAX_VM_STEPS under real work metering: {t_heavy_x:?}"
    );

    // 3. Stiff / high-frequency ODE transform inside a tight per-fit ODE budget override fails cleanly
    //    with `OdeIntegrationFailed` rather than bypassing the fit-wide budget during post-fit transforms.
    let stiff_tx = dsl_compile("[Equation]\nY0 = A0\ndY/dX = -k * Y + 2 * sin(25 * X)\n[Transforms]\nfar_y = Y[25.0]");
    let xs = [0.0, 0.5, 1.0, 1.5, 2.0];
    let ys: Vec<f64> = xs.iter().map(|&x| stiff_tx.eval(&[x], &[0.4, 50.0], 0).unwrap()).collect();
    let ds = [series_xy(0, "Osc", &xs, &ys)];
    let cfg = SolverConfig {
        parameter_rules: vec![rule_local_bounds("k", Some(0.35), Some(1e-3), Some(5.0)), rule_local_bounds("A0", Some(48.0), Some(1.0), Some(200.0))],
        use_simplex_warm_start: false,
        compute_profile_ci: false,
        compute_hougaard: false,
        curve_overlay_segments: 0,
        max_iters: 20,
        ..SolverConfig::default()
    };
    let err = {
        let _cap = enter_ode_fit_budget_override(50);
        fit_nonlinear(&stiff_tx, &ds, &HookContext::default(), &cfg).expect_err("tight ODE fit cap must fail cleanly")
    };
    assert!(matches!(err, FitError::OdeIntegrationFailed { .. }), "expected OdeIntegrationFailed, got {err:?}");
}

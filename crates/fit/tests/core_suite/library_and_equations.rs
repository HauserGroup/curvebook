//! Built-in equation library models, initial-guess heuristics, and TeX equation formatting tests.

use crate::common::{
    assert_converged, assert_grad_matches_fd, assert_params_approx, cfg_fast, cfg_rules, dataset_param_val, dsl_compile, exec_nl, find_derived,
    find_param_ds, fit_default, fit_with, linspace, nl_fast, param_ds_val, rule_const, rule_local, rule_local_init, series_eval, series_from_pts,
    series_xy, xy_pts, xy_sheet_single,
};
use curvebook_doc::{LinearRegressionSpec, NonlinearFitSpec, ParameterRule, ParameterScope};
use curvebook_fit::error::FitStatus;
use curvebook_fit::library::curves::CURVE_EQUATION_IDS;
use curvebook_fit::library::pharma::PHARMA_EQUATION_IDS;
use curvebook_fit::solver::SolverConfig;
use curvebook_fit::tex_format::format_model_equation_tex;
use curvebook_fit::types::{DataPoint, DatasetSeries, EquationCategory};
use curvebook_fit::{
    ParametricModel, format_linear_regression_equation_tex, format_model_equation_tex_for_dataset, format_polynomial_equation_tex, get_builtin_model,
    list_builtin_equations,
};
use curvebook_testkit::{assert_approx_eq, log_relative_error};

#[test]
fn fa_sec07_09_tex_aliases_unknown_underscores_and_fallback_escaping() {
    for (alias, canonical) in [
        ("centered_polynomial_1", "centered_poly_1"),
        ("centered_polynomial_2", "centered_poly_2"),
        ("centered_polynomial_3", "centered_poly_3"),
        ("centered_polynomial_4", "centered_poly_4"),
        ("centered_polynomial_5", "centered_poly_5"),
        ("centered_polynomial_6", "centered_poly_6"),
        ("semilog_line", "semi_log_line"),
        ("loglog_line", "log_log_line"),
    ] {
        let a = format_model_equation_tex(alias, None, &[], false, 4);
        assert_eq!(a, format_model_equation_tex(canonical, None, &[], false, 4), "alias {alias}");
        assert!(!a.starts_with("Y = f_{"), "alias {alias} fell back: {a}");
    }
    assert_eq!(format_model_equation_tex("my_custom_eq_id", None, &[], false, 4), "Y = f_{\\text{my\\_custom\\_eq\\_id}}(X)");

    let dsl_fb = format_model_equation_tex("custom_dsl", Some("Y = a_1 ^ 2 + unknown_sym_2 + sqrt(X"), &[("a_1".to_owned(), -2.0)], true, 4);
    assert!(dsl_fb.contains("(-2) ^ 2") && dsl_fb.contains("unknown\\_sym\\_2") && dsl_fb.contains("\\text{sqrt}("), "got: {dsl_fb}");
}

#[test]
fn fa_sec08_02_morrison_ki_low_et_and_excess_inhibitor_no_cancellation() {
    let model = get_builtin_model("morrison_tight_binding_ki").unwrap();
    let p_ext = [100.0_f64, 1e-18, 1e-3, 0.0, 1e-3];
    let ki_app = 2e-10_f64;
    let exp_nano = 250.0 * (2.0 * ki_app) / ((1e-5 + ki_app - 1e-12) + (1e-12 - 1e-5 + ki_app).hypot(2.0 * (1e-5_f64).sqrt() * ki_app.sqrt()));
    let exp_gold = 10.0 * (5.0_f64.sqrt() - 1.0) * 0.5;

    for (tag, x, p, exp, rtol, atol) in [
        ("low-Et", 0.1, p_ext, 100.0 * (1e-3 / (0.1 + 1e-3)), 1e-12, 1e-14),
        ("picomolar", 1e-5, [250.0, 1e-12, 1e-10, 1e-3, 1e-3], exp_nano, 1e-13, 1e-15),
        ("1e200", 1e200, [10.0, 1e200, 1e200, 0.0, 1.0], exp_gold, 1e-12, 1e-14),
        ("1e-200", 1e-200, [10.0, 1e-200, 1e-200, 0.0, 1.0], exp_gold, 1e-12, 1e-14),
    ] {
        assert_approx_eq(model.eval(&[x], &p, 0).unwrap(), exp, atol, rtol, tag);
    }

    assert_eq!(model.eval(&[0.0], &p_ext, 0), Some(100.0));
    for (x, p) in [(-0.1, p_ext), (0.1, [100.0, 1e-18, 1e-3, -1.0, 1e-3]), (f64::NAN, p_ext), (0.1, [f64::NAN, 1e-18, 1e-3, 0.0, 1e-3])] {
        assert_eq!(model.eval(&[x], &p, 0), None);
    }
}

#[test]
fn fa_sec08_03_one_site_hill_and_allosteric_sigmoidal_normalized_no_nan() {
    let hill = get_builtin_model("one_site_specific_hill").unwrap();
    let allo = get_builtin_model("allosteric_sigmoidal_kinetics").unwrap();
    let sat = get_builtin_model("one_site_specific_binding").unwrap();

    for (model, label) in [(hill.as_ref(), "one_site_specific_hill"), (allo.as_ref(), "allosteric_sigmoidal")] {
        for (tag, x, p, exp, rtol, atol) in [
            ("1e20", 1e20, [100.0, 1e20, 20.0], 50.0, 1e-12, 1e-12),
            ("1e-20", 1e-20, [100.0, 1e-20, 20.0], 50.0, 1e-12, 1e-12),
            ("overflow", 1e30, [100.0, 1.0, 20.0], 100.0, 1e-12, 1e-12),
            ("underflow", 1e-30, [100.0, 1.0, 20.0], 0.0, 1e-12, 1e-12),
            ("c/kd inf", 1e200, [100.0, 1e-200, 0.05], 100.0, 1e-12, 1e-12),
            ("c/kd tiny", 1e-200, [100.0, 1e200, 0.05], 1e-18, 1e-6, 1e-24),
            ("neg h overflow", 1e-30, [100.0, 1.0, -20.0], 100.0, 1e-12, 1e-12),
        ] {
            assert_approx_eq(model.eval(&[x], &p, 0).unwrap(), exp, atol, rtol, &format!("{label} {tag}"));
        }
        for (x, p) in [(f64::NAN, [100.0, 1.0, 1.0]), (1.0, [100.0, 1.0, f64::NAN]), (1.0, [f64::NAN, 1.0, 1.0]), (0.0, [100.0, 1.0, -1.0])] {
            assert_eq!(model.eval(&[x], &p, 0), None);
        }
    }

    assert_approx_eq(sat.eval(&[1e308], &[100.0, 1e308], 0).unwrap(), 50.0, 1e-12, 1e-12, "sat 1e308");
    assert_eq!(sat.eval(&[1e308], &[1e308, 1.0], 0), Some(1e308));
}

#[test]
fn fa_sec08_04_richards_5pl_derived_transforms_small_and_large_s_finite() {
    let model = get_builtin_model("log_agonist_vs_response_5pl").unwrap();
    for hill in [1.0_f64, -1.0, 2.5] {
        let scalars = model.derived_transforms(&[0.0, 100.0, -6.0, hill, 1e-4]);
        let log_xb = scalars.iter().find(|s| s.name == "LogXb").unwrap();
        assert_approx_eq(log_xb.value, -6.0 + (10_000.0 * core::f64::consts::LOG10_2) / hill, 1e-12, 1e-12, &format!("5PL hill={hill}"));
        assert!(scalars.iter().all(|s| s.value.is_finite()));
    }

    assert_eq!(model.derived_transforms(&[0.0, 100.0, -7.5, 1.5, 1.0]).iter().find(|s| s.name == "LogXb").unwrap().value, -7.5);
    let log_xb_huge = model.derived_transforms(&[0.0, 100.0, -6.0, 1.0, 1e20]).iter().find(|s| s.name == "LogXb").unwrap().value;
    assert_approx_eq(log_xb_huge, -6.0 + (core::f64::consts::LN_2 / 1e20).log10(), 1e-12, 1e-12, "5PL S=1e20");
    assert!(model.derived_transforms(&[0.0, 100.0, -6.0, 1.0, 1e-310]).iter().all(|s| s.value.is_finite()));

    let xs = [-12.0, -10.0, -8.0, -6.0, -4.0, -2.0];
    let ys: Vec<f64> = xs.iter().map(|&x| model.eval(&[x], &[5.0, 95.0, -6.0, 1.2, 1e-4], 0).unwrap()).collect();
    let sheet = xy_sheet_single("ds-5pl", "5PL small S", "Y", &xs, &ys);
    let res =
        exec_nl(&sheet, NonlinearFitSpec { parameter_rules: vec![rule_const("S", 1e-4)], ..NonlinearFitSpec::new("log_agonist_vs_response_5pl") });
    assert!(res.scalars.iter().all(|s| s.value.is_finite()), "non-finite scalars: {:?}", res.scalars);

    // AUD-03-14: log-space eval continuity across u = 700, exact eval(LogEC50) == 50, extreme tails & NaN/S<=0 guards.
    for s in [1e-4_f64, 1e-3] {
        let params = [0.0, 100.0, -6.0, 1.0, s];
        let log_xb = model.derived_transforms(&params).into_iter().find(|d| d.name == "LogXb").unwrap().value;
        let (x_lo, x_hi) = (log_xb - 700.0 / core::f64::consts::LN_10, log_xb - 700.001 / core::f64::consts::LN_10);
        let (y_lo, y_hi) = (model.eval(&[x_lo], &params, 0).unwrap(), model.eval(&[x_hi], &params, 0).unwrap());
        // oracle: analytical (5PL log-space tail asymptote 100 * (1 + exp(u))^(-S) = 100 * exp(-S * u) to <1e-300 at u = 700, 700.001)
        assert_approx_eq(y_lo, 100.0 * (-s * 700.0).exp(), 1e-10, 1e-12, &format!("5PL u=700 S={s}"));
        assert_approx_eq(y_hi, 100.0 * (-s * 700.001).exp(), 1e-10, 1e-12, &format!("5PL u=700.001 S={s}"));
        assert!((y_lo - y_hi).abs() < 1e-3, "5PL discontinuity at u=700 for S={s}: {y_lo} -> {y_hi}");
        assert_approx_eq(model.eval(&[-6.0], &params, 0).unwrap(), 50.0, 1e-10, 1e-11, &format!("5PL eval(LogEC50) S={s}"));
    }
    assert_approx_eq(model.eval(&[10_000.0], &[5.0, 95.0, -6.0, 1.0, 1e-4], 0).unwrap(), 95.0, 1e-12, 1e-12, "5PL upper tail");
    assert_approx_eq(model.eval(&[-1e9], &[5.0, 95.0, -6.0, 1.0, 1e-4], 0).unwrap(), 5.0, 1e-12, 1e-12, "5PL lower tail");
    for (x, p) in [(f64::NAN, [5.0, 95.0, -6.0, 1.0, 1.0]), (-6.0, [f64::NAN, 95.0, -6.0, 1.0, 1.0]), (-6.0, [5.0, 95.0, -6.0, 1.0, 0.0])] {
        assert!(model.eval(&[x], &p, 0).is_none());
    }
}

#[test]
fn fa_sec08_06_kinetic_binding_evals_guard_exp_overflow_and_nan() {
    let p_neg_t0 = [100.0_f64, 1e6, 0.1, 1.0, -1e-3];
    for &(id, x, p) in &[
        ("assoc_then_dissoc", 0.0, &p_neg_t0[..]),
        ("assoc_then_dissoc", 1e4, &p_neg_t0[..]),
        ("assoc_then_dissoc", -1.0, &p_neg_t0[..]),
        ("dissociation_one_phase", f64::NAN, &[100.0, 5.0, 0.1][..]),
        ("dissociation_one_phase", 1.0, &[f64::NAN, 5.0, 0.1][..]),
        ("dissociation_one_phase", -1e5, &[100.0, 5.0, 0.1][..]),
        ("association_kinetics_one_conc", f64::NAN, &[1e6, 100.0, 0.1, 10.0][..]),
        ("association_kinetics_one_conc", 1.0, &[f64::NAN, 100.0, 0.1, 10.0][..]),
        ("association_kinetics_one_conc", -1e5, &[1e6, 100.0, 0.1, 10.0][..]),
        ("association_kinetics_two_conc", f64::NAN, &[100.0, 1e6, 0.1, 1e-8][..]),
        ("association_kinetics_two_conc", 1.0, &[f64::NAN, 1e6, 0.1, 1e-8][..]),
        ("association_kinetics_two_conc", -1e5, &[100.0, 1e6, 0.1, 1e-8][..]),
        ("assoc_then_dissoc", f64::NAN, &[100.0, 1e6, 0.1, 1e-8, 10.0][..]),
        ("assoc_then_dissoc", 15.0, &[f64::NAN, 1e6, 0.1, 1e-8, 10.0][..]),
    ] {
        assert_eq!(get_builtin_model(id).unwrap().eval(&[x], p, 0), None, "{id} x={x}");
    }

    let ad = get_builtin_model("assoc_then_dissoc").unwrap();
    let v_ad = ad.eval(&[20.0], &[100.0, 1e6, 0.1, 1e-7, 10.0], 0).unwrap();
    assert_approx_eq(v_ad, 50.0 * (1.0 - (-0.2_f64 * 10.0).exp()) * (-0.1_f64 * 10.0).exp(), 1e-12, 1e-12, "valid assoc_then_dissoc");
}

#[test]
fn fa_sec08_09_weibull_peak_x_zero_continuity_and_finite_guard() {
    let model = get_builtin_model("weibull_peak").unwrap();
    let y0_exp = model.eval(&[0.0], &[100.0, 2.0, 1.0], 0).unwrap();
    assert_approx_eq(y0_exp, 50.0, 1e-12, 1e-12, "Weibull Shape=1 X=0");
    assert_approx_eq(y0_exp, model.eval(&[1e-12], &[100.0, 2.0, 1.0], 0).unwrap(), 1e-10, 1e-10, "Weibull continuity");
    assert_eq!(model.eval(&[0.0], &[100.0, 2.0, 2.0], 0), Some(0.0));
    for (x, p) in [(0.0, [100.0, 2.0, 0.5]), (1e-300, [1e100, 1.0, 0.1]), (f64::NAN, [100.0, 2.0, 1.0]), (1.0, [f64::NAN, 2.0, 1.0])] {
        assert_eq!(model.eval(&[x], &p, 0), None);
    }
}

#[test]
fn fa_sec08_10_initial_guess_filters_non_finite_points() {
    let four_pl = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let g_span = four_pl.initial_guess(&[DataPoint::xy(1.0, 10.0), DataPoint::xy(f64::NAN, 30.0), DataPoint::xy(3.0, 20.0)]);
    assert!(g_span.iter().all(|v| v.is_finite()));
    assert_approx_eq(g_span[2], 2.0, 1e-12, 1e-12, "4PL LogEC50 midpoint");
    assert!(four_pl.initial_guess(&[DataPoint::xy(1.0, 10.0), DataPoint::xy(f64::NAN, 30.0)]).iter().all(|v| v.is_finite()));

    let g_gauss = get_builtin_model("gaussian").unwrap().initial_guess(&[
        DataPoint::xy(1.0, 5.0),
        DataPoint::xy(2.0, 10.0),
        DataPoint::xy(999.0, f64::NAN),
        DataPoint::xy(f64::NAN, 1000.0),
    ]);
    assert!(g_gauss.iter().all(|v| v.is_finite()));
    assert_approx_eq(g_gauss[1], 2.0, 1e-12, 1e-12, "gaussian Mean");

    let pts_global = vec![
        DataPoint { data_set_index: 0, row: 0, ..DataPoint::xy(1.0, 20.0) },
        DataPoint { data_set_index: 0, row: 1, ..DataPoint::xy(10.0, 80.0) },
        DataPoint { data_set_index: 1, row: 0, ..DataPoint::xy(1.0, 2.0) },
        DataPoint { data_set_index: 1, row: 1, ..DataPoint::xy(10.0, f64::NAN) },
    ];
    assert!(get_builtin_model("one_site_total_and_ns_global").unwrap().initial_guess(&pts_global).iter().all(|v| v.is_finite()));

    let g_dsl =
        dsl_compile("Y = Y0 + A * X").initial_guess(&[DataPoint::xy(1.0, 20.0), DataPoint::xy(2.0, f64::NAN), DataPoint::xy(3.0, f64::INFINITY)]);
    assert!(g_dsl.iter().all(|v| v.is_finite()));
    assert_approx_eq(g_dsl[0], 20.0, 1e-12, 1e-12, "DSL Y0 guess");
}

fn check_tex_text_escapes(tex: &str) -> Result<(), String> {
    let bytes = tex.as_bytes();
    let (mut i, mut depth) = (0_usize, 0_i32);
    while i < bytes.len() {
        if tex.get(i..).is_some_and(|s| s.starts_with("\\text{")) {
            depth += 1;
            i += "\\text{".len();
            let text_depth = depth;
            while i < bytes.len() && depth >= text_depth {
                match bytes[i] {
                    b'\\' => {
                        let tail = tex.get(i..).unwrap_or("");
                        if let Some(cmd) = ["\\textbackslash{}", "\\textless{}", "\\textgreater{}"].into_iter().find(|p| tail.starts_with(p)) {
                            i += cmd.len();
                            continue;
                        }
                        i += 1;
                        if i >= bytes.len() {
                            return Err(format!("dangling backslash inside \\text{{...}} in `{tex}`"));
                        }
                        if matches!(bytes[i], b'\\' | b'<' | b'>') {
                            return Err(format!("invalid TeX text escape `\\{}` inside \\text{{...}} in `{tex}`", bytes[i] as char));
                        }
                        i += 1;
                    }
                    b'{' => return Err(format!("unescaped `{{` inside \\text{{...}} in `{tex}`")),
                    b'}' if depth == text_depth => {
                        depth -= 1;
                        i += 1;
                        break;
                    }
                    b'}' => return Err(format!("unescaped `}}` inside \\text{{...}} in `{tex}`")),
                    b'_' | b'^' | b'*' | b'$' | b'&' | b'%' | b'#' | b'<' | b'>' => {
                        return Err(format!("unescaped metachar `{}` inside \\text{{...}} in `{tex}`", bytes[i] as char));
                    }
                    _ => i += 1,
                }
            }
            continue;
        }
        match bytes[i] {
            b'\\' => i += if i + 1 < bytes.len() { 2 } else { 1 },
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return Err(format!("unmatched `}}` in `{tex}`"));
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if depth != 0 { Err(format!("unbalanced braces in `{tex}`")) } else { Ok(()) }
}

pub(crate) fn assert_valid_tex_text_escapes(tex: &str) {
    assert_eq!(check_tex_text_escapes(tex), Ok(()));
}

#[test]
fn r2_s03_01_depletion_competition_includes_ns_free_hot_grad_and_joint_fit() {
    let model = get_builtin_model("one_site_competition_ligand_depletion").unwrap();
    assert_eq!(model.param_names(), &["Rt", "HotNM", "KdNM", "LogKi", "NS"]);

    let params = [5.0_f64, 2.0, 1.0, -8.0, 0.25];
    assert!((model.eval(&[-1.0], &params, 0).unwrap() - 0.4).abs() < 1e-5);
    let y_neg4 = model.eval(&[-4.0], &params, 0).unwrap();
    assert!(y_neg4 > 0.4 && y_neg4 < 0.401, "got {y_neg4}");

    for test_params in [[5.0_f64, 2.0, 1.0, -8.0, 0.25], [12.0, 0.5, 0.8, -7.2, 0.0], [0.0, 2.0, 1.0, -8.0, 0.15]] {
        for &x in &[-11.0, -9.0, -8.0, -7.0, -5.0] {
            assert_grad_matches_fd(model.as_ref(), &[x], &test_params, 0, 1e-5);
        }
    }

    let xs: Vec<f64> = (-24..=-8).map(|k| 0.5 * f64::from(k)).collect();
    let ds = [series_eval(model.as_ref(), 0, "Comp", &xs, &params)];
    let fit = fit_with(model.as_ref(), &ds, &cfg_rules(vec![rule_const("HotNM", 2.0)]));
    assert_eq!(fit.status, FitStatus::Converged);
    let got = &fit.datasets[0].params;
    for (idx, exp, tol) in [(0, 5.0, 1e-4), (2, 1.0, 1e-3), (3, -8.0, 1e-4), (4, 0.25, 1e-4)] {
        assert!((got[idx] - exp).abs() < tol, "param[{idx}]={}, exp={exp}", got[idx]);
    }

    let sym = format_model_equation_tex("one_site_competition_ligand_depletion", None, &[], false, 4);
    assert!(sym.contains("\\text{NS} \\cdot K_{d,\\text{nM}}") && sym.contains("1 + \\text{NS}"), "sym={sym}");
    let sub_params: Vec<(String, f64)> = model.param_names().iter().cloned().zip(params).collect();
    assert!(format_model_equation_tex("one_site_competition_ligand_depletion", None, &sub_params, true, 4).contains("0.25"));
}

#[test]
fn r2_s03_05_builtin_curve_tex_matches_evaluator_formulas() {
    let lor = get_builtin_model("lorentzian").unwrap();
    assert_eq!(lor.param_names(), &["Amplitude", "Center", "Width"]);
    assert!((lor.eval(&[7.0], &[10.0, 5.0, 2.0], 0).unwrap() - 5.0).abs() < 1e-12);
    let lor_sym = format_model_equation_tex("lorentzian", None, &[], false, 4);
    assert!(lor_sym.contains("\\frac{X - \\text{Center}}{\\text{Width}}"), "{lor_sym}");
    let lor_sub = format_model_equation_tex(
        "lorentzian",
        None,
        &[("Amplitude".to_owned(), 10.0), ("Center".to_owned(), 5.0), ("Width".to_owned(), 2.0)],
        true,
        4,
    );
    assert!(lor_sub.contains("\\frac{X - 5}{2}"), "{lor_sub}");

    let log_m = get_builtin_model("logarithmic_curve").unwrap();
    assert_eq!(log_m.param_names(), &["a", "b"]);
    assert!((log_m.eval(&[std::f64::consts::E], &[3.0, 10.0], 0).unwrap() - 13.0).abs() < 1e-12);
    assert_eq!(format_model_equation_tex("logarithmic_curve", None, &[], false, 4), "Y = a \\cdot \\ln(X) + b");
    assert_eq!(
        format_model_equation_tex("logarithmic_curve", None, &[("a".to_owned(), 3.0), ("b".to_owned(), 10.0)], true, 4),
        "Y = 3 \\cdot \\ln(X) + 10"
    );

    let probit = get_builtin_model("probit_line").unwrap();
    assert_eq!(probit.param_names(), &["Slope", "Intercept"]);
    assert!((probit.eval(&[0.0], &[2.0, 0.0], 0).unwrap() - 50.0).abs() < 1e-12);
    assert!(format_model_equation_tex("probit_line", None, &[], false, 4).starts_with("Y = 100 \\cdot \\Phi("));
    assert!(
        format_model_equation_tex("probit_line", None, &[("Slope".to_owned(), 2.0), ("Intercept".to_owned(), -1.0)], true, 4)
            .starts_with("Y = 100 \\cdot \\Phi(2 \\cdot X - 1)")
    );

    for id in ["power_series", "power_law"] {
        let pm = get_builtin_model(id).unwrap();
        assert_eq!(pm.param_names(), &["a", "b"]);
        assert!((pm.eval(&[3.0], &[5.0, 2.0], 0).unwrap() - 45.0).abs() < 1e-12);
        assert_eq!(format_model_equation_tex(id, None, &[], false, 4), "Y = a \\cdot X^{b}");
        assert_eq!(format_model_equation_tex(id, None, &[("a".to_owned(), 5.0), ("b".to_owned(), 2.0)], true, 4), "Y = 5 \\cdot X^{2}");
    }
}

#[test]
fn r2_s03_06_substituted_precedence_parenthesizes_sci_divisors_powers_and_negated_products() {
    let owned = |pairs: &[(&str, f64)]| -> Vec<(String, f64)> { pairs.iter().map(|&(k, v)| (k.to_owned(), v)).collect() };
    for &(eq, dsl, params, expected, exact) in &[
        ("sinc_wave", None, &[("Amplitude", 2.0), ("Wavelength", -2.0)][..], "/ (-2)", false),
        ("sinc_wave", None, &[("Amplitude", 2.0), ("Wavelength", 1e-5)][..], "(1 \\times 10^{-5})", false),
        ("custom_dsl", Some("Y = 10^(X / Kd)"), &[("Kd", 1e-5)][..], "Y = 10^{\\frac{X}{1 \\times 10^{-5}}}", true),
        ("custom_dsl", Some("Y = pow(A, 2)"), &[("A", 1e-5)][..], "Y = (1 \\times 10^{-5})^{2}", true),
        ("custom_dsl", Some("Y = A^2"), &[("A", 1e-5)][..], "(1 \\times 10^{-5})^{2}", false),
        ("custom_dsl", Some("Y = 2 * A * X"), &[("A", 1e-6)][..], "(1 \\times 10^{-6})", false),
        ("custom_dsl", Some("Y = A * -(B * X)"), &[("A", 3.0), ("B", 2.0)][..], "Y = 3 \\cdot (-2 \\cdot X)", true),
        ("custom_dsl", Some("Y = A * -(B * X)"), &[("A", 3.0), ("B", -2.0)][..], "Y = 3 \\cdot (2 \\cdot X)", true),
        ("custom_dsl", Some("Y = (-(B * X))^2"), &[("B", -2.0)][..], "Y = (2 \\cdot X)^{2}", true),
        ("custom_dsl", Some("Y = -(A + B) / C"), &[("A", -2.0), ("B", 3.0), ("C", 4.0)][..], "-\\frac{-2 + 3}{4}", false),
    ] {
        let tex = format_model_equation_tex(eq, dsl, &owned(params), true, 4);
        if exact {
            assert_eq!(tex, expected, "eq={eq}, dsl={dsl:?}");
        } else {
            assert!(tex.contains(expected), "eq={eq}, dsl={dsl:?}: missing `{expected}` in `{tex}`");
        }
    }
}

#[test]
fn r2_s03_08_tex_ident_escapes_metacharacters_and_preserves_subscripts() {
    assert_eq!(
        format_model_equation_tex("custom_dsl", Some("Y = k_on * X + V_max_1"), &[], false, 4),
        "Y = k_{\\text{on}} \\cdot X + V_{\\text{max,1}}"
    );
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = tau_fast * alpha_1"), &[], false, 4), "Y = \\tau_{\\text{fast}} \\cdot \\alpha_{1}");
    for expr in [
        "Y = _lead * X",
        "Y = trail_ * X",
        "Y = a__b * X",
        "Y = * + _",
        "Y = my_custom_func(X)",
        "Y = A_1_2 * exp(-k_off_2 * X)",
        "foo_1_2 = A_1 * X + a*b",
        "not a valid {dsl} * ^ _ equation",
    ] {
        assert_valid_tex_text_escapes(&format_model_equation_tex("custom_dsl", Some(expr), &[], false, 4));
    }
    for eq in ["bad_eq*name^{1}$&%#<>", "a\\b_c{d}"] {
        assert_valid_tex_text_escapes(&format_model_equation_tex(eq, None, &[], false, 4));
    }
    assert_valid_tex_text_escapes(&format_model_equation_tex("custom_dsl", Some("Y_a\\}b + A = X"), &[("A".to_owned(), -2.0)], true, 4));
}

#[test]
fn aud_03_33_34_and_13_18_tex_sections_piecewise_and_fixed_point_linear() {
    let owned = |p: &[(&str, f64)]| -> Vec<(String, f64)> { p.iter().map(|&(k, v)| (k.to_owned(), v)).collect() };
    for &(dsl, params, sub, expected) in &[
        (
            "[InitialValues]\nA = YMAX\n[Equation]\nY = A * exp(-k * X)\n[Derived Scalars]\nHalfLife = ln(2) / k\n",
            &[][..],
            false,
            "Y = A \\cdot \\exp(-k \\cdot X)",
        ),
        ("[Equation]\nY = A * X\n[Initial Value]\nA = 2\n[Derived Scalars]\nDouble = 2 * A\n2 * A\n", &[][..], false, "Y = A \\cdot X"),
        ("Y = IF(X > 0, gamma * X + gamma(X), 0)", &[("gamma", 2.5)][..], true, "Y = \\text{IF}(X > 0, 2.5 \\cdot X + \\text{gamma}(X), 0)"),
        ("Y = IF(X > 0, X^b, 0)", &[("b", -2.5)][..], true, "Y = \\text{IF}(X > 0, X^{-2.5}, 0)"),
        ("Y = IF(X > 0, X ** b, 0)", &[("b", 12.0)][..], true, "Y = \\text{IF}(X > 0, X^{12}, 0)"),
        ("Y = IF(X <= -2, 1, 0)", &[][..], false, "Y = \\text{IF}(X \\leq -2, 1, 0)"),
        ("Y = IF(X > -2, 1, 0)", &[][..], false, "Y = \\text{IF}(X > -2, 1, 0)"),
        ("Y = IF(X >= -2 && X != -1, X % -3, 0)", &[][..], false, "Y = \\text{IF}(X \\geq -2 \\land X \\neq -1, X \\bmod (-3), 0)"),
        ("Y = X && -2 || -3", &[][..], false, "Y = X \\land -2 \\lor -3"),
        ("Y = !(-X)", &[][..], false, "Y = \\neg -X"),
        ("Y = !a", &[("a", -2.0)][..], true, "Y = \\neg -2"),
    ] {
        assert_eq!(format_model_equation_tex("custom_dsl", Some(dsl), &owned(params), sub, 4), expected, "dsl={dsl}");
    }
    let mod_and = format_model_equation_tex("custom_dsl", Some("Y = IF(X > 0 && !(X < 1), X % 2, 0)"), &[], false, 4);
    assert!(mod_and.contains("\\land") && mod_and.contains("\\neg") && mod_and.contains("\\bmod"), "{mod_and}");
    let fallback_pow = format_model_equation_tex("custom_dsl", Some("Y = a ** X @ 1"), &owned(&[("a", -2.0)]), true, 4);
    assert!(fallback_pow.contains("(-2)"), "{fallback_pow}");

    // AUD-13-18: fixed_point linear preserves Y-intercept even when force_through_origin is set, and <B> + [DS2] substitution.
    let fp_spec = LinearRegressionSpec { force_through_origin: true, fixed_point: Some((10.0, 25.0)), ..LinearRegressionSpec::default() };
    assert_eq!(format_linear_regression_equation_tex(&fp_spec, &owned(&[("Slope", 2.0), ("YIntercept", 5.0)]), true, 4), "Y = 2 \\cdot X + 5");
    assert_eq!(format_linear_regression_equation_tex(&fp_spec, &[], false, 4), "Y = \\text{Slope} \\cdot X + \\text{Intercept}");
    assert_eq!(format_polynomial_equation_tex(1, true, &owned(&[("Slope", 2.0), ("YIntercept", 5.0)]), true, 4), "Y = 2 \\cdot X + 5");
    assert_eq!(format_polynomial_equation_tex(1, true, &owned(&[("Slope", 2.0), ("YIntercept", 0.0)]), true, 4), "Y = 2 \\cdot X");
    assert_eq!(
        format_model_equation_tex_for_dataset(
            "custom_dsl",
            Some("<A> Y = Bmax * X / (Kd + X) + NS * X\n<B> Y = NS * X\n"),
            &owned(&[("NS [DS1]", 1.0), ("NS [DS2]", 3.5)]),
            Some(1),
            true,
            4,
        ),
        "Y = 3.5 \\cdot X"
    );
}

#[test]
fn r46_1_beta_growth_holds_ym_after_te_and_rejects_te_le_tm() {
    let model = get_builtin_model("beta_growth_then_decay").unwrap();
    assert_eq!(model.param_names(), &["Ym", "te", "tm"]);
    let (ym, te, tm) = (85.0_f64, 14.0, 7.5);
    let params = [ym, te, tm];

    assert_approx_eq(model.eval(&[0.0], &params, 0).unwrap(), 0.0, 1e-12, 1e-12, "Y(0)");
    for t in [te, 14.5, 18.0, 24.0, 100.0] {
        assert_approx_eq(model.eval(&[t], &params, 0).unwrap(), ym, 1e-12, 1e-12, &format!("t={t}"));
    }
    for bad in [[ym, 8.0, 8.0], [ym, 6.0, 10.0], [ym, -2.0, -5.0]] {
        assert!(model.eval(&[5.0], &bad, 0).is_none());
    }

    let h = 1e-4_f64;
    let d2 = (model.eval(&[tm + h], &params, 0).unwrap() - 2.0 * model.eval(&[tm], &params, 0).unwrap() + model.eval(&[tm - h], &params, 0).unwrap())
        / (h * h);
    assert_approx_eq(d2, 0.0, 1e-6, 1e-6, "Y''(tm) == 0");

    let g = model.initial_guess(&[DataPoint::xy(0.1, 1.0), DataPoint::xy(0.4, 5.0)]);
    assert!(g[1] > 0.0 && g[2] >= 0.0 && g[2] < g[1]);

    let ts: Vec<f64> = (0..=24).map(|i| i as f64).collect();
    let ys: Vec<f64> = ts
        .iter()
        .map(|&t| {
            if t <= 0.0 {
                0.0
            } else if t >= te {
                ym
            } else {
                ym * (1.0 + (te - t) / (te - tm)) * (t / te).powf(te / (te - tm))
            }
        })
        .collect();
    let res = fit_default(model.as_ref(), &[series_xy(0, "Yin2003", &ts, &ys)]);
    assert_eq!(res.status, FitStatus::Converged);
    assert_params_approx(&res, 0, &[("Ym", ym, 1e-5, 1e-6), ("te", te, 1e-5, 1e-6), ("tm", tm, 1e-5, 1e-6)], "Yin2003");
}

#[test]
fn r46_2_biphasic_dose_response_sign_convention_and_direction_guess() {
    let model = get_builtin_model("biphasic_dose_response").unwrap();
    assert_eq!(
        (model.category(), model.param_names()),
        (EquationCategory::DoseResponseStimulation, &["Bottom", "Top", "Frac", "LogEC50_1", "LogEC50_2", "nH1", "nH2"].map(str::to_owned)[..])
    );

    let pos_p = [10.0, 110.0, 0.4, -7.0, -5.0, 1.2, 0.8];
    let vals: Vec<f64> = [-9.0, -7.0, -5.0, -3.0].into_iter().map(|x| model.eval(&[x], &pos_p, 0).unwrap()).collect();
    assert!(vals.windows(2).all(|w| w[0] < w[1]));
    assert_approx_eq(model.eval(&[-15.0], &pos_p, 0).unwrap(), 10.0, 1e-6, 1e-6, "low asymptote");
    assert_approx_eq(model.eval(&[3.0], &pos_p, 0).unwrap(), 110.0, 1e-6, 1e-6, "high asymptote");

    let mut xs: Vec<f64> = (-9..=-2).map(|k| k as f64).chain([-6.5, -5.5, -4.5, -3.5]).collect();
    xs.sort_by(f64::total_cmp);
    for (tag, frac, nh1, nh2, rising) in [("Rise", 0.4, 1.2, 0.8, true), ("Fall", 0.45, -1.3, -0.9, false)] {
        let ys: Vec<f64> = xs
            .iter()
            .map(|&x| 10.0 + 100.0 * (frac / (1.0 + 10.0_f64.powf((-7.0 - x) * nh1)) + (1.0 - frac) / (1.0 + 10.0_f64.powf((-5.0 - x) * nh2))))
            .collect();
        let g = model.initial_guess(&xy_pts(&xs, &ys));
        let (lo, hi) = (model.eval(&[xs[0]], &g, 0).unwrap(), model.eval(&[*xs.last().unwrap()], &g, 0).unwrap());
        if rising {
            assert!(g[5] > 0.0 && g[6] > 0.0 && lo < hi);
        } else {
            assert!(g[5] < 0.0 && g[6] < 0.0 && lo > hi);
        }
        let res = fit_default(model.as_ref(), &[series_xy(0, tag, &xs, &ys)]);
        assert_eq!(res.status, FitStatus::Converged);
        for (&yh, &yo) in res.datasets[0].y_hat.iter().zip(&ys) {
            assert_approx_eq(yh, yo, 1e-4, 1e-5, tag);
        }
    }
    assert!(format_model_equation_tex("biphasic_dose_response", None, &[], false, 4).contains("\\log\\text{EC}_{50,1} - X"));
}

#[test]
fn r46_3_centered_poly_free_xcenter_is_rank_deficient_and_default_rules_fix_sample_mean() {
    let xs: Vec<f64> = (1995..=2015).map(|v| v as f64).collect();
    let (true_center, true_coeffs) = (2005.0_f64, [12.5_f64, -1.8, 0.25, -0.02, 0.0015, -0.00008, 0.000003]);
    let ys_cubic: Vec<f64> = xs
        .iter()
        .map(|&x| {
            let dx = x - true_center;
            12.5 - 1.8 * dx + 0.25 * dx * dx - 0.02 * dx.powi(3)
        })
        .collect();
    let cubic = get_builtin_model("centered_poly_3").unwrap();
    let res_free = fit_with(cubic.as_ref(), &[series_xy(0, "CenteredCubic", &xs, &ys_cubic)], &cfg_rules(vec![rule_local("XCenter")]));
    assert_eq!(res_free.status, FitStatus::Ambiguous);
    assert!(res_free.covariance.numerical_rank < res_free.k_free);

    for deg in 1..=6 {
        let id = format!("centered_poly_{deg}");
        let model = get_builtin_model(&id).unwrap();
        let ys: Vec<f64> = xs.iter().map(|&x| (0..=deg).fold(0.0_f64, |acc, k| acc + true_coeffs[k] * (x - true_center).powi(k as i32))).collect();
        let ds = series_xy(0, &id, &xs, &ys);
        let rules = model.default_parameter_rules(&ds.points);
        assert_eq!((rules.len(), rules[0].name.as_str(), &rules[0].scope), (1, "XCenter", &ParameterScope::Constant(true_center)));

        let res = fit_with(model.as_ref(), &[ds], &cfg_rules(rules));
        assert_eq!(
            (res.status, res.k_free, res.covariance.numerical_rank, res.covariance.ambiguous),
            (FitStatus::Converged, deg + 1, deg + 1, false)
        );
        assert!(
            res.parameters
                .iter()
                .all(|p| p.se.is_nan() && (p.ci_lower, p.ci_upper) == (curvebook_doc::CiBound::Unavailable, curvebook_doc::CiBound::Unavailable))
        );
        assert!(res.fixed_constants.iter().any(|(n, v, _)| n == "XCenter" && (*v - true_center).abs() < 1e-12));
        for (k, &expected) in true_coeffs.iter().enumerate().take(deg + 1) {
            assert_approx_eq(dataset_param_val(&res, 0, &format!("B{k}")), expected, 1e-5, 1e-5, &format!("{id} B{k}"));
        }
    }

    let skew_xs = [100.0, 101.0, 103.0, 108.0, 120.0, 140.0];
    let mean_x = skew_xs.iter().sum::<f64>() / skew_xs.len() as f64;
    let ys_skew: Vec<f64> = skew_xs.iter().map(|&x| 4.0 + 1.5 * (x - mean_x) - 0.05 * (x - mean_x).powi(2)).collect();
    let quad = get_builtin_model("centered_poly_2").unwrap();
    let ds_skew = series_xy(0, "SkewQuad", &skew_xs, &ys_skew);
    let skew_rules = quad.default_parameter_rules(&ds_skew.points);
    let Some(ParameterScope::Constant(xc)) = skew_rules.first().map(|r| &r.scope) else { panic!("expected Constant") };
    assert_approx_eq(*xc, mean_x, 1e-12, 1e-12, "skewed mean XCenter");
    let res_skew = fit_with(quad.as_ref(), &[ds_skew], &cfg_rules(skew_rules));
    assert_eq!(res_skew.status, FitStatus::Converged);
    assert_params_approx(&res_skew, 0, &[("B0", 4.0, 1e-6, 1e-6), ("B1", 1.5, 1e-6, 1e-6), ("B2", -0.05, 1e-6, 1e-6)], "skew");
}

#[test]
fn r46_4_absolute_ic50_sebaugh_2011_controls_midpoint() {
    let model = get_builtin_model("absolute_ic50_4pl").unwrap();
    assert_eq!(model.param_names(), &["Bottom", "Top", "LogIC50", "HillSlope", "Control0", "Control100"]);
    let (c0, c100, bot, top, hill, rel_ic50) = (20.0_f64, 100.0, 35.0, 95.0, 1.2, -6.0);
    let y50 = 0.5 * (c0 + c100);
    let true_abs = rel_ic50 + ((top - y50) / (y50 - bot)).log10() / hill;
    assert_approx_eq(model.eval(&[true_abs], &[bot, top, true_abs, hill, c0, c100], 0).unwrap(), y50, 1e-12, 1e-12, "Y(AbsIC50)");

    for bad in [[70.0, 95.0, -6.0, 1.2, c0, c100], [35.0, 55.0, -6.0, 1.2, c0, c100], [35.0, 95.0, -6.0, 0.0, c0, c100]] {
        assert!(model.eval(&[-6.0], &bad, 0).is_none());
    }

    let log_x = [-9.0, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0, -3.0];
    let ys: Vec<f64> = log_x.iter().map(|&x| bot + (top - bot) / (1.0 + 10.0_f64.powf((x - rel_ic50) * hill))).collect();
    let ds = series_xy(0, "Sebaugh2011", &log_x, &ys);
    let def_rules = model.default_parameter_rules(&ds.points);
    assert_eq!(def_rules.len(), 2);
    assert!(matches!(def_rules[0].scope, ParameterScope::Constant(_)) && def_rules[0].name == "Control0");
    assert!(matches!(def_rules[1].scope, ParameterScope::Constant(_)) && def_rules[1].name == "Control100");

    let res = fit_with(model.as_ref(), &[ds], &cfg_rules(vec![rule_const("Control0", c0), rule_const("Control100", c100)]));
    assert_eq!(res.status, FitStatus::Converged);
    assert_params_approx(
        &res,
        0,
        &[("Bottom", bot, 1e-6, 1e-6), ("Top", top, 1e-6, 1e-6), ("LogIC50", true_abs, 1e-6, 1e-6), ("HillSlope", hill, 1e-6, 1e-6)],
        "Sebaugh",
    );
    let tex = format_model_equation_tex("absolute_ic50_4pl", None, &[], false, 4);
    assert!(tex.contains("Control}_0") && tex.contains("Control}_{100}"));
}

#[test]
fn r46_5_power_law_rename_and_legacy_alias() {
    let catalog = list_builtin_equations();
    assert!(catalog.len() >= 117 && catalog.iter().any(|e| e.id == "power_law") && !catalog.iter().any(|e| e.id == "power_series"));
    for id in ["power_law", "power_series"] {
        let m = get_builtin_model(id).unwrap();
        assert_eq!((m.id(), m.param_names()), ("power_law", &["a".to_owned(), "b".to_owned()][..]));
    }
    assert_eq!(format_model_equation_tex("power_law", None, &[], false, 4), "Y = a \\cdot X^{b}");
    assert_eq!(format_model_equation_tex("power_series", None, &[("a".into(), 2.75), ("b".into(), 0.68)], true, 4), "Y = 2.75 \\cdot X^{0.68}");

    let xs: Vec<f64> = (1..=12).map(|i| i as f64 * 1.5).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| 2.75 * x.powf(0.68)).collect();
    let res = fit_default(get_builtin_model("power_law").unwrap().as_ref(), &[series_xy(0, "Allometry", &xs, &ys)]);
    assert_eq!(res.status, FitStatus::Converged);
    assert_params_approx(&res, 0, &[("a", 2.75, 1e-6, 1e-6), ("b", 0.68, 1e-6, 1e-6)], "power_law");
}

#[test]
fn r46_6_exponential_plateau_vs_one_phase_association_resolution() {
    let (assoc, plateau) = (get_builtin_model("one_phase_association").unwrap(), get_builtin_model("exponential_plateau").unwrap());
    assert_eq!((assoc.category(), assoc.param_names()), (EquationCategory::Exponential, &["Y0", "Plateau", "K"].map(str::to_owned)[..]));
    assert_eq!((plateau.category(), plateau.param_names()), (EquationCategory::Growth, &["YM", "Y0", "k"].map(str::to_owned)[..]));
    assert_grad_matches_fd(assoc.as_ref(), &[2.5], &[15.0, 85.0, 0.35], 0, 1e-6);
    assert_grad_matches_fd(plateau.as_ref(), &[2.5], &[85.0, 15.0, 0.35], 0, 1e-6);

    let ts: Vec<f64> = (0..=15).map(|i| i as f64 * 0.8).collect();
    let ys: Vec<f64> = ts.iter().map(|&t| 85.0 - 70.0 * (-0.35 * t).exp()).collect();
    let ds = [series_xy(0, "Monomolecular", &ts, &ys)];

    let (r_a, r_p) = (fit_default(assoc.as_ref(), &ds), fit_default(plateau.as_ref(), &ds));
    assert_eq!((r_a.status, r_p.status), (FitStatus::Converged, FitStatus::Converged));
    assert_params_approx(&r_a, 0, &[("Plateau", 85.0, 1e-6, 1e-6), ("Y0", 15.0, 1e-6, 1e-6), ("K", 0.35, 1e-6, 1e-6)], "assoc");
    assert_params_approx(&r_p, 0, &[("YM", 85.0, 1e-6, 1e-6), ("Y0", 15.0, 1e-6, 1e-6), ("k", 0.35, 1e-6, 1e-6)], "exp_plateau");
    assert!(!r_p.derived_scalars.is_empty() && !r_p.derived_scalars[0].is_empty());
}

/// Exact 128-row NIST StRD `Nelson` dataset (`x1`, `[[y; 4]; 4]` for `x2 in [180, 225, 250, 275]`).
const NELSON_TEMPS: [f64; 4] = [180.0, 225.0, 250.0, 275.0];

const NELSON_BLOCKS: &[(f64, [[f64; 4]; 4])] = &[
    (1.0, [[15.0, 17.0, 15.5, 16.5], [15.5, 15.0, 16.0, 14.5], [15.0, 14.5, 12.5, 11.0], [14.0, 13.0, 14.0, 11.5]]),
    (2.0, [[14.0, 16.0, 13.0, 13.5], [13.0, 13.5, 12.5, 12.5], [12.5, 12.0, 11.5, 12.0], [13.0, 11.5, 13.0, 12.5]]),
    (4.0, [[13.5, 17.5, 17.5, 13.5], [12.5, 12.5, 15.0, 13.0], [12.0, 13.0, 12.0, 13.5], [10.0, 11.5, 11.0, 9.5]]),
    (8.0, [[15.0, 15.0, 15.5, 16.0], [13.0, 10.5, 13.5, 14.0], [12.5, 12.0, 11.5, 11.5], [6.5, 5.5, 6.0, 6.0]]),
    (16.0, [[18.5, 17.0, 15.3, 16.0], [13.0, 14.0, 12.5, 11.0], [12.0, 12.0, 11.5, 12.0], [6.0, 6.0, 5.0, 5.5]]),
    (32.0, [[12.5, 13.0, 16.0, 12.0], [11.0, 9.5, 11.0, 11.0], [11.0, 10.0, 10.5, 10.5], [2.7, 2.7, 2.5, 2.4]]),
    (48.0, [[13.0, 13.5, 16.5, 13.6], [11.5, 10.5, 13.5, 12.0], [7.0, 6.9, 8.8, 7.9], [1.2, 1.5, 1.0, 1.5]]),
    (64.0, [[13.0, 12.5, 16.5, 16.0], [11.0, 11.5, 10.5, 10.0], [7.27, 7.5, 6.7, 7.6], [1.5, 1.0, 1.2, 1.2]]),
];

#[test]
fn r46_7_nist_nelson_fits_log_y_oracle() {
    let model = get_builtin_model("nist_nelson").unwrap();
    let cert_betas = [2.5906836021_f64, 5.6177717026e-9, -5.7701013174e-2];
    let cert_ses = [1.9149996413e-2_f64, 6.1124096540e-9, 3.9572366543e-3];
    let (cert_rss, cert_rsd) = (3.7976833176_f64, 1.7430280130e-1_f64);
    assert_grad_matches_fd(model.as_ref(), &[16.0, 250.0], &cert_betas, 0, 1e-6);

    let build_series = |label: &str, use_log: bool| -> DatasetSeries {
        let mut pts = Vec::with_capacity(128);
        for &(x1, ref temp_rows) in NELSON_BLOCKS {
            for (&x2, ys) in NELSON_TEMPS.iter().zip(temp_rows) {
                for &y in ys {
                    pts.push(DataPoint { x: vec![x1, x2], y: if use_log { y.ln() } else { y }, row: pts.len(), ..DataPoint::xy(0.0, 0.0) });
                }
            }
        }
        assert_eq!(pts.len(), 128);
        series_from_pts(0, label, pts)
    };

    let ds_log = build_series("Nelson_log_y", true);
    for (tag, starts) in [("start1", Some([2.0, 1e-4, -0.01])), ("start2", Some([2.5, 5e-9, -0.05])), ("default_init", None)] {
        let rules: Vec<ParameterRule> =
            starts.map(|vals| model.param_names().iter().zip(vals).map(|(n, v)| rule_local_init(n, v)).collect()).unwrap_or_default();
        let res = fit_with(
            model.as_ref(),
            std::slice::from_ref(&ds_log),
            &SolverConfig { parameter_rules: rules, compute_profile_ci: false, ..Default::default() },
        );
        assert_eq!((res.status, res.df), (FitStatus::Converged, 125), "Nelson {tag}");
        for i in 0..3 {
            assert!(log_relative_error(res.parameters[i].estimate, cert_betas[i]) >= 7.0, "{tag} b{}", i + 1);
            assert!(log_relative_error(res.parameters[i].se, cert_ses[i]) >= 5.0, "{tag} SE{}", i + 1);
        }
        assert!(log_relative_error(res.rss, cert_rss) >= 7.5 && log_relative_error(res.rsd, cert_rsd) >= 7.5);
    }

    let rules_raw: Vec<ParameterRule> = model.param_names().iter().zip([15.0, 1e-4, -0.01]).map(|(n, v)| rule_local_init(n, v)).collect();
    let res_raw = fit_with(
        model.as_ref(),
        &[build_series("Nelson_raw_y", false)],
        &SolverConfig { parameter_rules: rules_raw, compute_profile_ci: false, ..Default::default() },
    );
    assert!((res_raw.rss - cert_rss).abs() > 100.0);
}

#[test]
fn r46_8_logistic_growth_and_operational_model_oracles() {
    let logistic = get_builtin_model("logistic_growth").unwrap();
    let (ym, y0, k) = (250.0, 10.0, 0.35);
    let ts: Vec<f64> = (0..=20).map(|i| i as f64).collect();
    let ys_log: Vec<f64> = ts.iter().map(|&t| ym * y0 / (y0 + (ym - y0) * (-k * t).exp())).collect();
    let res_log = fit_default(logistic.as_ref(), &[series_xy(0, "Logistic", &ts, &ys_log)]);
    assert_eq!(res_log.status, FitStatus::Converged);
    assert_params_approx(&res_log, 0, &[("YM", ym, 1e-5, 1e-6), ("Y0", y0, 1e-5, 1e-6), ("k", k, 1e-5, 1e-6)], "logistic");

    let op = get_builtin_model("operational_model_agonist").unwrap();
    let (basal, emax, log_ec50, log_ka, log_tau, n) = (5.0_f64, 95.0, -7.2, -6.0, 0.8, 1.3);
    let (ka, tau) = (10.0_f64.powf(log_ka), 10.0_f64.powf(log_tau));
    let log_xs: Vec<f64> = (-10..=-3).map(|i| i as f64).collect();
    let ys_full: Vec<f64> = log_xs.iter().map(|&lx| basal + (emax - basal) / (1.0 + 10.0_f64.powf((log_ec50 - lx) * n))).collect();
    let ys_op: Vec<f64> = log_xs
        .iter()
        .map(|&lx| {
            let a = 10.0_f64.powf(lx);
            let num = (tau * a).powf(n);
            let exp = basal + (emax - basal) * num / (num + (a + ka).powf(n));
            assert_approx_eq(op.eval(&[lx], &[basal, emax, log_ec50, log_ka, log_tau, n], 1).unwrap(), exp, 1e-12, 1e-12, &format!("op logA={lx}"));
            exp
        })
        .collect();
    let res_op = fit_with(
        op.as_ref(),
        &[series_xy(0, "FullAgonist", &log_xs, &ys_full), series_xy(1, "PartialAgonist", &log_xs, &ys_op)],
        &cfg_rules(vec![rule_const("Basal", basal), rule_const("EffectMax", emax)]),
    );
    assert_eq!(res_op.status, FitStatus::Converged);
    assert_params_approx(&res_op, 0, &[("LogEC50", log_ec50, 1e-5, 1e-5), ("n", n, 1e-5, 1e-5)], "op full");
    assert_params_approx(&res_op, 1, &[("LogKA", log_ka, 1e-5, 1e-5), ("LogTau", log_tau, 1e-5, 1e-5), ("n", n, 1e-5, 1e-5)], "op partial");
}

#[test]
fn aud_03_15_28_29_multidataset_short_span_offset_x_and_nanomolar_seeds() {
    // AUD-03-15: multi-dataset initial_guess partitions by min data_set_index (invariant under column index shifts).
    let two_ds = |a: usize, b: usize, xs: &[f64], ya: &[f64], yb: &[f64]| -> Vec<DataPoint> {
        xs.iter()
            .zip(ya)
            .enumerate()
            .map(|(row, (&x, &y))| DataPoint { data_set_index: a, row, ..DataPoint::xy(x, y) })
            .chain(xs.iter().zip(yb).enumerate().map(|(row, (&x, &y))| DataPoint { data_set_index: b, row, ..DataPoint::xy(x, y) }))
            .collect()
    };
    let xs_b = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];
    let (y_tot, y_ns): (Vec<f64>, Vec<f64>) =
        (xs_b.iter().map(|&x| 1200.0 * x / (3.0 + x) + 15.0 * x + 40.0).collect(), xs_b.iter().map(|&x| 15.0 * x + 40.0).collect());
    for id in ["one_site_total_and_ns_global", "two_site_total_and_ns_global"] {
        let m = get_builtin_model(id).unwrap();
        let g01 = m.initial_guess(&two_ds(0, 1, &xs_b, &y_tot, &y_ns));
        assert_eq!(g01, m.initial_guess(&two_ds(1, 2, &xs_b, &y_tot, &y_ns)), "{id} (1,2)");
        assert_eq!(g01, m.initial_guess(&two_ds(3, 7, &xs_b, &y_tot, &y_ns)), "{id} (3,7)");
    }
    let lx = linspace(-11.0, -5.0, 13);
    let cx: Vec<f64> = lx.iter().map(|&e| 10.0_f64.powf(e)).collect();
    let (y_ctrl, y_shft): (Vec<f64>, Vec<f64>) = (
        lx.iter().map(|&x| 5.0 + 95.0 / (1.0 + 10.0_f64.powf(-8.0 - x))).collect(),
        lx.iter().map(|&x| 5.0 + 95.0 / (1.0 + 10.0_f64.powf(-7.0 - x))).collect(),
    );
    let (m_srl, m_src) = (get_builtin_model("ec50_shift_ratio_log").unwrap(), get_builtin_model("ec50_shift_ratio_conc").unwrap());
    let gl12 = m_srl.initial_guess(&two_ds(1, 2, &lx, &y_ctrl, &y_shft));
    assert_eq!(m_srl.initial_guess(&two_ds(0, 1, &lx, &y_ctrl, &y_shft)), gl12);
    assert_approx_eq(gl12[4], 10.0, 0.5, 0.05, "sr_log ratio");
    let gc12 = m_src.initial_guess(&two_ds(1, 2, &cx, &y_ctrl, &y_shft));
    assert_eq!(m_src.initial_guess(&two_ds(0, 1, &cx, &y_ctrl, &y_shft)), gc12);
    assert_approx_eq(gc12[2], 1e-8, 5e-9, 0.25, "sr_conc EC50Control");
    assert_approx_eq(gc12[4], 10.0, 1.0, 0.15, "sr_conc EC50Ratio");

    let xs_l = [0.0, 1.0, 2.0, 4.0, 5.0];
    let (yl0, yl1): (Vec<f64>, Vec<f64>) = (xs_l.iter().map(|&x| 2.0 * x + 1.0).collect(), xs_l.iter().map(|&x| -x + 10.0).collect());
    let m_lines = get_builtin_model("two_lines_intersection").unwrap();
    let g_l12 = m_lines.initial_guess(&two_ds(1, 2, &xs_l, &yl0, &yl1));
    assert_eq!(m_lines.initial_guess(&two_ds(0, 1, &xs_l, &yl0, &yl1)), g_l12);
    assert_approx_eq(g_l12[0], 3.0, 1e-12, 1e-12, "XCross");
    assert_approx_eq(g_l12[1], 7.0, 1e-12, 1e-12, "YCross");

    // AUD-03-28: unclamped short-span PlateauThenDecay, PlateauThenAssoc, and TwoGaussians.
    let ts = linspace(0.0, 0.1, 21);
    let y_dec: Vec<f64> = ts.iter().map(|&t| if t < 0.02 { 100.0 } else { 10.0 + 90.0 * (-50.0 * (t - 0.02)).exp() }).collect();
    let y_ass: Vec<f64> = ts.iter().map(|&t| if t < 0.02 { 10.0 } else { 10.0 + 90.0 * (1.0 - (-50.0 * (t - 0.02)).exp()) }).collect();
    for (id, ys, checks) in [
        (
            "plateau_followed_by_one_phase_decay",
            y_dec.as_slice(),
            &[("Y0", 100.0, 1e-3, 1e-4), ("X0", 0.02, 1e-4, 1e-3), ("Plateau", 10.0, 1e-3, 1e-4), ("K", 50.0, 1e-2, 1e-3)][..],
        ),
        ("plateau_followed_by_one_phase_association", y_ass.as_slice(), &[("X0", 0.02, 1e-4, 1e-3), ("K", 50.0, 1e-2, 1e-3)]),
    ] {
        let m = get_builtin_model(id).unwrap();
        let g = m.initial_guess(&xy_pts(&ts, ys));
        assert!(g[1] > 0.0 && g[1] < 0.1, "{id} X0 seed out of span: {}", g[1]);
        let fit = fit_default(m.as_ref(), &[series_xy(0, id, &ts, ys)]);
        assert_converged(&fit, id);
        assert!(fit.r_squared > 0.999_999);
        assert_params_approx(&fit, 0, checks, id);
    }
    let g_tg = get_builtin_model("sum_of_two_gaussians")
        .unwrap()
        .initial_guess(&linspace(0.0, 0.05, 11).into_iter().map(|x| DataPoint::xy(x, 10.0)).collect::<Vec<_>>());
    assert!(g_tg[1] > 0.0 && g_tg[1] < 0.05 && g_tg[4] > 0.0 && g_tg[4] < 0.05);
    assert_approx_eq(g_tg[2], 0.05 / 8.0, 1e-12, 1e-12, "TwoGaussians SD1");

    // AUD-03-29: ExponentialGrowth/MalthusianGrowth offset X + 24 linear-concentration pharma nanomolar seeds & 100 pM fits.
    let (years, offset_x): ([f64; 6], [f64; 6]) = ([2000.0, 2002.0, 2004.0, 2006.0, 2008.0, 2010.0], [100.0, 120.0, 140.0, 160.0, 180.0, 200.0]);
    for id in ["exponential_growth", "malthusian_growth"] {
        let m = get_builtin_model(id).unwrap();
        let ys_mod: Vec<f64> = years.iter().map(|&x| 10.0 * (0.05 * (x - 2000.0)).exp()).collect();
        let fit = fit_default(m.as_ref(), &[series_xy(0, "Years", &years, &ys_mod)]);
        assert!(matches!(fit.status, FitStatus::Converged | FitStatus::Ambiguous));
        let (y0_f, k_f) = (param_ds_val(&fit, 0, "Y0"), param_ds_val(&fit, 0, "k"));
        assert_approx_eq(k_f, 0.05, 1e-7, 1e-6, &format!("{id} k"));
        assert_approx_eq(m.eval(&[2000.0], &[y0_f, k_f], 0).unwrap(), 10.0, 1e-5, 1e-5, &format!("{id} Y(2000)"));
        assert_approx_eq(m.eval(&[2010.0], &[y0_f, k_f], 0).unwrap(), 10.0 * 0.5_f64.exp(), 1e-5, 1e-5, &format!("{id} Y(2010)"));

        let ys_off: Vec<f64> = offset_x.iter().map(|&x| 5.0 * (0.04 * (x - 100.0)).exp()).collect();
        let fit_off = fit_default(m.as_ref(), &[series_xy(0, "Offset", &offset_x, &ys_off)]);
        assert_converged(&fit_off, &format!("{id} offset"));
        assert_params_approx(&fit_off, 0, &[("k", 0.04, 1e-7, 1e-6), ("Y0", 5.0 * (-4.0_f64).exp(), 1e-9, 1e-6)], id);

        let ys_steep: Vec<f64> = years.iter().map(|&x| 10.0 * (100.0_f64.ln() / 10.0 * (x - 2000.0)).exp()).collect();
        let seed = m.initial_guess(&xy_pts(&years, &ys_steep));
        assert!(seed[0].is_finite() && seed[0] > 0.0 && seed[1].is_finite());
        for &x in &years {
            assert!((seed[1] * x).abs() <= 600.0 + 1e-9 && m.eval(&[x], &seed, 0).is_some());
        }
    }

    let nm_xs: Vec<f64> = linspace(-12.0, -8.0, 17).into_iter().map(|e| 10.0_f64.powf(e)).collect();
    let nm_ys: Vec<f64> = nm_xs.iter().map(|&x| 100.0 * x / (1e-10 + x)).collect();
    let nm_pts = xy_pts(&nm_xs, &nm_ys);
    for &(id, p_idx) in &[
        ("agonist_vs_response_3pl", 2),
        ("agonist_vs_response_4pl", 2),
        ("agonist_vs_response_normalized", 0),
        ("agonist_vs_response_normalized_var", 0),
        ("agonist_vs_response_5pl", 2),
        ("bell_shaped_dose_response_conc", 3),
        ("biphasic_dose_response_conc", 3),
        ("agonist_vs_response_ecf", 2),
        ("absolute_ic50_4pl_conc", 2),
        ("ec50_shift_gaddum_schild_conc", 2),
        ("ec50_shift_gaddum_schild_unity_conc", 2),
        ("ec50_shift_ratio_conc", 2),
        ("allosteric_ec50_shift_conc", 2),
        ("operational_model_agonist_conc", 2),
        ("operational_model_depletion_conc", 2),
        ("one_site_specific_binding", 1),
        ("two_sites_specific_binding", 1),
        ("one_site_total_and_ns_global", 1),
        ("one_site_specific_ligand_depletion", 1),
        ("allosteric_modulator_saturation", 1),
        ("michaelis_menten", 1),
        ("allosteric_sigmoidal_kinetics", 1),
        ("substrate_inhibition", 1),
        ("competitive_inhibition", 1),
    ] {
        let c_seed = get_builtin_model(id).unwrap().initial_guess(&nm_pts)[p_idx];
        assert!((1e-13..1e-8).contains(&c_seed), "{id} param[{p_idx}]={c_seed:e}");
    }
    for (id, pname) in [
        ("michaelis_menten", "Km"),
        ("one_site_specific_binding", "Kd"),
        ("agonist_vs_response_4pl", "EC50"),
        ("agonist_vs_response_normalized", "EC50"),
    ] {
        let m = get_builtin_model(id).unwrap();
        let fit = fit_with(m.as_ref(), &[series_xy(0, id, &nm_xs, &nm_ys)], &cfg_fast());
        assert_converged(&fit, id);
        assert_approx_eq(param_ds_val(&fit, 0, pname), 1e-10, 1e-15, 1e-5, &format!("{id} {pname}"));
    }
    let ys_ctrl: Vec<f64> = nm_xs.iter().map(|&x| 5.0 + 95.0 * x / (1e-10 + x)).collect();
    let ys_shft: Vec<f64> = nm_xs.iter().map(|&x| 5.0 + 95.0 * x / (1e-9 + x)).collect();
    let fit_sr = fit_with(m_src.as_ref(), &[series_xy(0, "Ctrl", &nm_xs, &ys_ctrl), series_xy(1, "Shifted", &nm_xs, &ys_shft)], &cfg_fast());
    assert_converged(&fit_sr, "sr_conc 100 pM");
    assert_params_approx(&fit_sr, 0, &[("EC50Control", 1e-10, 1e-15, 1e-5), ("EC50Ratio", 10.0, 1e-4, 1e-5)], "sr_conc");
}

#[test]
fn aud_03_42_derived_scalars_operational_agonism_and_builtin_nan_sweep() {
    // 1. Subnormal/extreme params never emit non-finite DerivedScalar values.
    for &(id, params) in &[
        ("one_phase_decay", &[100.0, 10.0, 1e-320][..]),
        ("one_phase_association", &[10.0, 100.0, 1e-320]),
        ("exponential_plateau", &[100.0, 10.0, 1e-320]),
        ("two_phase_association", &[10.0, 100.0, 50.0, 1e-320, 1e-320]),
        ("log_exponential_growth", &[1.0, 1e-320]),
        ("linear_quadratic_percent_surviving", &[1e305, 1e-14]),
        ("gaussian_area", &[1e305, 0.0, 1e-14]),
        ("standard_sine_wave", &[1.0, 1e-320, 0.0]),
        ("boltzmann_sigmoid", &[-1e308, 1e308, 0.0, 1.0]),
    ] {
        let scalars = get_builtin_model(id).unwrap().derived_transforms(params);
        assert!(scalars.iter().all(|s| s.value.is_finite()), "{id}: {scalars:?}");
    }

    // 2. OperationalAgonism guards, saturation, FD grad, bounds, and derived KA/Tau.
    let op = get_builtin_model("operational_model_agonist").unwrap();
    let mut g_op = [0.0; 6];
    assert!(op.eval(&[-6.0], &[5.0, 95.0, -7.2, -6.0, 0.8, 0.0], 1).is_none());
    assert!(op.eval(&[-6.0], &[5.0, 95.0, -7.2, -6.0, 0.8, -1.5], 1).is_none());
    assert!(!op.grad(&[-6.0], &[5.0, 95.0, -7.2, -6.0, 0.8, -1.5], 1, &mut g_op));
    assert_eq!(op.eval(&[0.0], &[5.0, 95.0, -7.2, -6.0, 10.0, 100.0], 1), Some(95.0));
    assert_grad_matches_fd(op.as_ref(), &[-5.5], &[5.0, 95.0, -7.2, -6.0, 0.8, 1.3], 0, 1e-6);
    assert_grad_matches_fd(op.as_ref(), &[-5.5], &[5.0, 95.0, -7.2, -6.0, 0.8, 1.3], 1, 1e-6);
    assert_eq!(op.default_bounds()[5].0, Some(1e-4));
    let op_d = op.derived_transforms_for_dataset(&[5.0, 95.0, -7.2, -6.0, 0.5, 1.3], 1);
    assert_approx_eq(op_d.iter().find(|d| d.name == "KA").unwrap().value, 1e-6, 1e-18, 1e-12, "op KA");
    assert_approx_eq(op_d.iter().find(|d| d.name == "Tau").unwrap().value, 10.0_f64.powf(0.5), 1e-12, 1e-12, "op Tau");

    // 3. Legacy binding/kinetics/NIST eval & grad NaN/non-positive guards.
    let (mut g2, mut g3) = ([0.0; 2], [0.0; 3]);
    for id in ["one_site_specific_binding", "michaelis_menten"] {
        let m = get_builtin_model(id).unwrap();
        for p in [[100.0, -1.0], [100.0, 0.0], [f64::NAN, 2.0]] {
            assert!(!m.grad(&[5.0], &p, 0, &mut g2), "{id} grad accepted {p:?}");
        }
    }
    let kcat = get_builtin_model("kcat_enzyme_kinetics").unwrap();
    assert!(!kcat.grad(&[5.0], &[10.0, -1.0, 2.0], 0, &mut g3) && !kcat.grad(&[5.0], &[10.0, 0.0, 2.0], 0, &mut g3));
    let danwood = get_builtin_model("nist_danwood").unwrap();
    assert!(danwood.eval(&[1.0], &[1.0, f64::NAN], 0).is_none());
    assert!(!danwood.grad(&[1.0], &[1.0, f64::NAN], 0, &mut g2) && !danwood.grad(&[f64::NAN], &[1.0, 2.0], 0, &mut g2));

    // 4. Exhaustive NaN/Inf sweep across all 124 pharma/curves (strict None on NaN) and all 151 built-ins (always finite).
    for &id in PHARMA_EQUATION_IDS.iter().chain(CURVE_EQUATION_IDS.iter()) {
        let m = get_builtin_model(id).unwrap();
        let base_p = vec![2.0; m.param_count()];
        assert!(m.eval(&[f64::NAN], &base_p, 0).is_none(), "{id} x=NaN");
        for k in 0..base_p.len() {
            let mut p = base_p.clone();
            p[k] = f64::NAN;
            assert!(m.eval(&[1.0], &p, 0).is_none(), "{id} param[{k}]=NaN");
        }
    }
    for entry in list_builtin_equations() {
        let m = get_builtin_model(&entry.id).unwrap();
        let base_p = vec![2.0; m.param_count()];
        for x_bad in [f64::NAN, f64::INFINITY] {
            assert!(m.eval(&[x_bad], &base_p, 0).is_none_or(f64::is_finite), "{} x={x_bad}", entry.id);
        }
        for k in 0..base_p.len() {
            for p_bad in [f64::NAN, f64::INFINITY] {
                let mut p = base_p.clone();
                p[k] = p_bad;
                assert!(m.eval(&[1.0], &p, 0).is_none_or(f64::is_finite), "{} p[{k}]={p_bad}", entry.id);
            }
        }
    }

    // 5. Flat one_phase_decay + non-finite DSL [Transforms] derived scalar omitted from ResultSheet::scalars.
    let decay = get_builtin_model("one_phase_decay").unwrap();
    let fit_flat = fit_with(decay.as_ref(), &[series_xy(0, "Flat", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0], &[42.0; 6])], &cfg_fast());
    assert!(matches!(fit_flat.status, FitStatus::Converged | FitStatus::Ambiguous));
    assert!(fit_flat.derived_scalars[0].iter().all(|s| s.value.is_finite()));
    let _ = (find_derived(&fit_flat, 0, "Span"), find_param_ds(&fit_flat, 0, "K"));

    let mut nl_der = nl_fast("custom_nan_derived");
    nl_der.custom_dsl = Some("[Equation]\nY = m * X + b\n[Transforms]\nBad = 1 / (m - 2)\nGood = m * 10\n".to_owned());
    let res_der = exec_nl(&xy_sheet_single("xy-der", "Der", "A", &[1.0, 2.0, 3.0, 4.0], &[3.0, 5.0, 7.0, 9.0]), nl_der);
    assert!(res_der.scalars.iter().all(|s| s.value.is_finite()));
}

#[test]
fn rv23_and_rv24_tex_text_escapes_and_unary_sign_after_cdot() {
    let tex_id = format_model_equation_tex(r"param_a<b\c>d*e", None, &[], false, 4);
    for needle in [r"\textless{}", r"\textbackslash{}", r"\textgreater{}", r"\*"] {
        assert!(tex_id.contains(needle), "missing {needle} in {tex_id}");
    }
    assert!(!tex_id.contains(r"\<") && !tex_id.contains(r"\>") && !tex_id.contains(r"\\"), "{tex_id}");

    // AUD-03-34: valid `%` now renders through the AST as `\bmod` with parenthesized negative factor,
    // while unparseable fallback DSL still exercises `normalize_tex_signs` unary preservation after `\cdot`.
    let ast_rem = format_model_equation_tex("custom_dsl", Some("Y = a % b + c * -3"), &[], false, 4);
    assert_eq!(ast_rem, r"Y = a \bmod b + c \cdot (-3)");
    let fb = format_model_equation_tex("custom_dsl", Some("Y = a @ b + c * -3"), &[], false, 4);
    assert!(fb.contains(r"\cdot -3") && !fb.contains(r"\cdot - 3"), "{fb}");
}

#[test]
fn all_builtin_equations_reject_empty_and_truncated_param_or_grad_slices_without_panicking() {
    for entry in list_builtin_equations() {
        let model = get_builtin_model(&entry.id).unwrap_or_else(|| panic!("missing builtin {}", entry.id));
        let p_len = model.param_names().len();
        let full_params = vec![1.0_f64; p_len];
        let short_params = vec![1.0_f64; p_len.saturating_sub(1)];
        let mut full_out = vec![0.0_f64; p_len];
        let mut short_out = vec![0.0_f64; p_len.saturating_sub(1)];

        assert!(model.eval(&[], &[], 0).is_none(), "{}: eval(&[], &[])", entry.id);
        assert!(model.eval(&[1.0, 1.0], &[], 0).is_none(), "{}: eval(x, &[])", entry.id);
        if p_len > 0 {
            assert!(model.eval(&[1.0, 1.0], &short_params, 0).is_none(), "{}: eval(x, short_params)", entry.id);
        }

        assert!(!model.grad(&[], &[], 0, &mut []), "{}: grad(&[], &[], &mut [])", entry.id);
        assert!(!model.grad(&[1.0, 1.0], &[], 0, &mut []), "{}: grad(x, &[], &mut [])", entry.id);
        if p_len > 0 {
            assert!(!model.grad(&[1.0, 1.0], &short_params, 0, &mut full_out), "{}: grad(x, short_params, full_out)", entry.id);
            assert!(!model.grad(&[1.0, 1.0], &full_params, 0, &mut short_out), "{}: grad(x, full_params, short_out)", entry.id);
        }
    }
}

#[test]
fn one_site_fit_ki_emits_back_transformed_ki_asymmetric_ci_open_bounds_and_constant_guards() {
    use curvebook_doc::{CiBound, ParameterRule, ParameterScope};
    use curvebook_fit::{FitError, HookContext, SolverConfig, fit_nonlinear, get_builtin_model};
    use curvebook_testkit::assert_approx_eq;

    // D1 oracle: Cheng & Prusoff (1973); Christopoulos (1998); Motulsky & Christopoulos (2004).
    let (hot_conc, hot_kd, true_log_ki) = (2.5_f64, 1.25_f64, -8.3_f64);
    let shift = (1.0 + hot_conc / hot_kd).log10();
    let xs: Vec<f64> = (-11..=-5).map(|i| i as f64).collect();
    let ys: Vec<f64> = xs
        .iter()
        .enumerate()
        .map(|(i, &x)| 10.0 + 90.0 / (1.0 + 10_f64.powf(x - (true_log_ki + shift))) + if i % 2 == 0 { 0.4 } else { -0.4 })
        .collect();
    let m1 = get_builtin_model("one_site_fit_ki").unwrap();
    let const_rule = |name: &str, v: f64| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::Constant(v),
        lower_bound: None,
        upper_bound: None,
        initial_override: None,
    };
    let rules = vec![const_rule("HotConc_nM", hot_conc), const_rule("HotKd_nM", hot_kd)];
    let cfg = SolverConfig { parameter_rules: rules.clone(), ..SolverConfig::default() };
    let fit = fit_nonlinear(m1.as_ref(), &[series_xy(0, "OneSite", &xs, &ys)], &HookContext::default(), &cfg).unwrap();
    let log_ki_p = fit.parameters.iter().find(|p| p.name == "LogKi" && p.dataset_index == Some(0)).unwrap();
    let (CiBound::Finite(l_log), CiBound::Finite(u_log)) = (log_ki_p.ci_lower, log_ki_p.ci_upper) else {
        panic!("expected finite LogKi CI, got ({:?}, {:?})", log_ki_p.ci_lower, log_ki_p.ci_upper);
    };
    let ki = fit.derived_scalars[0].iter().find(|d| d.name == "Ki").expect("derived Ki scalar");
    assert_approx_eq(ki.value, 10_f64.powf(log_ki_p.estimate), 1e-12, 1e-30, "Ki == 10^LogKi");
    assert_approx_eq(ki.ci_lower.unwrap(), 10_f64.powf(l_log), 1e-12, 1e-30, "Ki lower == 10^L");
    assert_approx_eq(ki.ci_upper.unwrap(), 10_f64.powf(u_log), 1e-12, 1e-30, "Ki upper == 10^U");
    let log_ic50 = fit.derived_scalars[0].iter().find(|d| d.name == "LogIC50").expect("derived LogIC50");
    assert_approx_eq(log_ic50.value, log_ki_p.estimate + shift, 1e-12, 1e-12, "Cheng-Prusoff LogIC50");
    assert!(fit.derived_scalars[0].iter().any(|d| d.name == "Span"));

    // Extreme exponents |LogKi| > 300 must omit Ki instead of emitting 0.0 or Inf.
    assert!(m1.derived_transforms(&[100.0, 10.0, -301.0, hot_conc, hot_kd]).iter().all(|d| d.name != "Ki"));
    assert!(m1.derived_transforms(&[100.0, 10.0, 301.0, hot_conc, hot_kd]).iter().all(|d| d.name != "Ki"));

    // Non-positive assay constants fail with typed FitError::InvalidConstant; NaN fails typed validation.
    for (cname, bad_val) in [("HotConc_nM", 0.0), ("HotConc_nM", -1.0), ("HotKd_nM", 0.0), ("HotKd_nM", -0.5)] {
        let mut bad_rules = rules.clone();
        bad_rules.retain(|r| r.name != cname);
        bad_rules.push(const_rule(cname, bad_val));
        let bad_cfg = SolverConfig { parameter_rules: bad_rules, ..SolverConfig::default() };
        let err = fit_nonlinear(m1.as_ref(), &[series_xy(0, "Bad", &xs, &ys)], &HookContext::default(), &bad_cfg).unwrap_err();
        assert!(matches!(err, FitError::InvalidConstant { name, .. } if name == cname), "expected InvalidConstant({cname}), got {err:?}");
    }
    let nan_cfg =
        SolverConfig { parameter_rules: vec![const_rule("HotConc_nM", hot_conc), const_rule("HotKd_nM", f64::NAN)], ..SolverConfig::default() };
    assert!(matches!(
        fit_nonlinear(m1.as_ref(), &[series_xy(0, "NanKd", &xs, &ys)], &HookContext::default(), &nan_cfg),
        Err(FitError::InvalidConstant { .. } | FitError::InvalidParameter { .. })
    ));

    // F10: Omitting or leaving a mandatory assay constant free must fail typed layout validation.
    let err_missing = fit_nonlinear(m1.as_ref(), &[series_xy(0, "MissingConst", &xs, &ys)], &HookContext::default(), &SolverConfig::default());
    assert!(err_missing.is_err(), "one_site_fit_ki must reject omitted HotConc_nM/HotKd_nM");
    let m2 = get_builtin_model("two_sites_fit_ki").unwrap();
    let err_m2_missing = fit_nonlinear(m2.as_ref(), &[series_xy(0, "MissingConst2", &xs, &ys)], &HookContext::default(), &SolverConfig::default());
    assert!(err_m2_missing.is_err(), "two_sites_fit_ki must reject omitted HotNM/HotKdNMHi/HotKdNMLo");

    // F12: Open profile-likelihood endpoint propagates CiBound::Open AND exact 10^bound on DerivedScalar
    // and in the formatted `nonlinear_derived` ResultSheet cell.
    let xs_open = [-10.0, -9.0, -8.0, -7.0];
    let ys_open = [99.0, 96.0, 90.0, 82.0];
    let open_cfg = SolverConfig { parameter_rules: rules.clone(), compute_profile_ci: true, ..SolverConfig::default() };
    let res_open = fit_nonlinear(m1.as_ref(), &[series_xy(0, "Open", &xs_open, &ys_open)], &HookContext::default(), &open_cfg).unwrap();
    let log_ki_open = res_open.parameters.iter().find(|p| p.name == "LogKi" && p.dataset_index == Some(0)).unwrap();
    assert!(
        matches!(
            (log_ki_open.ci_lower, log_ki_open.ci_upper),
            (CiBound::Open, CiBound::Finite(_)) | (CiBound::Finite(_), CiBound::Open) | (CiBound::Open, CiBound::Open)
        ),
        "expected an open profile-likelihood LogKi endpoint, got ({:?}, {:?})",
        log_ki_open.ci_lower,
        log_ki_open.ci_upper
    );
    let ki_open = res_open.derived_scalars[0].iter().find(|d| d.name == "Ki").expect("derived Ki scalar");
    assert_eq!(ki_open.ci_lower_open, log_ki_open.ci_lower == CiBound::Open);
    assert_eq!(ki_open.ci_upper_open, log_ki_open.ci_upper == CiBound::Open);
    if let CiBound::Finite(b) = log_ki_open.ci_lower {
        assert_approx_eq(ki_open.ci_lower.expect("finite lower Ki"), 10_f64.powf(b), 1e-12, 1e-30, "Ki open-ray lower");
    }
    if let CiBound::Finite(b) = log_ki_open.ci_upper {
        assert_approx_eq(ki_open.ci_upper.expect("finite upper Ki"), 10_f64.powf(b), 1e-12, 1e-30, "Ki open-ray upper");
    }
    let sh_open = crate::common::xy_sheet_single("ki-open-sh", "OpenKi", "Binding", &xs_open, &ys_open);
    let mut nl_open = curvebook_doc::NonlinearFitSpec::new("one_site_fit_ki");
    nl_open.parameter_rules = rules.clone();
    nl_open.profile_likelihood_ci = true;
    let rs_open = crate::common::exec_nl(&sh_open, nl_open);
    let dtab = rs_open.tabs.iter().find(|t| t.id == "nonlinear_derived").expect("nonlinear_derived tab");
    let ki_ridx = dtab.row_labels.iter().position(|l| l == "Ki").expect("Ki row in nonlinear_derived");
    let ci_col = dtab.column_headers.iter().position(|h| h.contains("Confidence Interval")).expect("CI column");
    let curvebook_doc::ResultCell::ConfidenceInterval { lower, upper } = dtab.rows[ki_ridx][ci_col] else {
        panic!("expected ConfidenceInterval cell, got {:?}", dtab.rows[ki_ridx][ci_col]);
    };
    assert_eq!(lower == CiBound::Open, log_ki_open.ci_lower == CiBound::Open);
    assert_eq!(upper == CiBound::Open, log_ki_open.ci_upper == CiBound::Open);

    // F14: Extreme |LogKi| > 300 in executed ResultSheet emits omission footnote & Warn checklist item.
    let xs_ext: Vec<f64> = (-310..=-304).map(|i| i as f64).collect();
    let ys_ext: Vec<f64> = xs_ext
        .iter()
        .enumerate()
        .map(|(i, &x)| 10.0 + 90.0 / (1.0 + 10_f64.powf(x - (-307.0 + shift))) + if i % 2 == 0 { 0.3 } else { -0.3 })
        .collect();
    let sh_ext = crate::common::xy_sheet_single("ki-ext-sh", "ExtremeKi", "Binding", &xs_ext, &ys_ext);
    let mut nl_ext = curvebook_doc::NonlinearFitSpec::new("one_site_fit_ki");
    nl_ext.parameter_rules = rules;
    let rs_ext = crate::common::exec_nl(&sh_ext, nl_ext);
    assert!(
        rs_ext.checklist.iter().any(|c| c.assumption == "Natural-scale Ki back-transformation" && c.status == curvebook_doc::ChecklistStatus::Warn),
        "expected Warn checklist disclosing omitted Ki when |LogKi| > 300, got {:?}",
        rs_ext.checklist
    );
}

//! Independent D1 numerical oracles for custom implicit and ODE equations (`R4.3`).
//!
//! Reference constants: `reference/custom_equations.py` (`mpmath` 1.3.0, 80/120 digits,
//! corroborated with R 4.5.2 `stats::uniroot` and `stats::nls`).
//! References: Brent (1973); Dormand & Prince (1980); Hairer, Nørsett & Wanner (1993); Bates & Watts (1988).

use std::collections::HashMap;
use std::time::Instant;

use curvebook_doc::{NonlinearFitSpec, ResultStatus};
use curvebook_fit::{
    CompiledDslModel, DslEquationKind, FitError, FitStatus, HookContext, ParameterNote, ParametricModel, SolverConfig, fit_nonlinear,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use crate::common::{
    assert_gof_num, cell_num, cfg_fast_rules, dsl_compile, exec_nl, find_param_exact_ds, find_tab, fit_with, nl_fast, rule_local_init,
    rule_shared_bounds, series_xy, tab_row, xy_sheet,
};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/custom_equations.json", include_str!("../oracles/custom_equations.json"))
        .expect("valid custom_equations.json")
}

const IMPLICIT_ROOT_REL_TOL: f64 = 1e-12;
const IMPLICIT_ROOT_ABS_TOL: f64 = 1e-15;
const IMPLICIT_RESIDUAL_REL_TOL: f64 = 1e-11;
const IMPLICIT_RESIDUAL_ABS_TOL: f64 = 1e-15;
const ODE_T0_ABS_TOL: f64 = 1e-14;

#[test]
fn implicit_monotone_cubic_matches_bracketed_oracle_across_predictors_and_scales() {
    let oracles = load_oracles();
    let case_id = "implicit_monotone_cubic";
    let case = oracles.case(case_id).unwrap();
    let a = case.input_f64(&oracles.file, "a").unwrap();
    let predictors = case.input_f64_vec(&oracles.file, "predictors").unwrap();
    let expected_roots: Vec<f64> =
        case.assertion(&oracles.file, "roots").unwrap().expected.as_float_elements().unwrap().into_iter().map(|e| e.to_f64()).collect();
    let literal_scales: [&str; 15] =
        ["1e-200", "1e-100", "1e-50", "1e-24", "1e-12", "1e-6", "0.000125", "1", "7.5", "1e6", "1e12", "1e24", "1e50", "1e100", "1e200"];

    let check_residual = |root: f64, x: f64, expected: f64, ctx: &str| {
        let res_bound = IMPLICIT_RESIDUAL_ABS_TOL.max(IMPLICIT_RESIDUAL_REL_TOL * (1.0 + 3.0 * expected * expected) * expected.abs());
        assert_approx_eq(root + root.powi(3) - a * x, 0.0, res_bound, 0.0, ctx);
    };

    let canonical = dsl_compile("Y + Y^3 = A * X");
    assert_eq!((canonical.kind(), canonical.param_names()), (DslEquationKind::Implicit, &["A".to_owned()][..]));
    let unscaled: Vec<f64> = predictors
        .iter()
        .zip(&expected_roots)
        .map(|(&x, &exp)| {
            let root = canonical.eval(&[x], &[a], 0).unwrap();
            check_residual(root, x, exp, &format!("canonical res X={x}"));
            root
        })
        .collect();
    oracles.assert_assertion(case_id, "roots", ActualValue::from(unscaled.clone()));

    let mut roots_by_scale = Vec::with_capacity(literal_scales.len());
    for scale_str in literal_scales {
        let model = dsl_compile(&format!("{scale_str} * (Y + Y^3 - A * X) = 0"));
        assert_eq!((model.kind(), model.param_names()), (DslEquationKind::Implicit, &["A".to_owned()][..]));
        let scaled: Vec<f64> = predictors
            .iter()
            .zip(&expected_roots)
            .enumerate()
            .map(|(i, (&x, &exp))| {
                let root = model.eval(&[x], &[a], 0).unwrap();
                assert_approx_eq(root, unscaled[i], IMPLICIT_ROOT_ABS_TOL, IMPLICIT_ROOT_REL_TOL, &format!("s={scale_str} vs unscaled"));
                check_residual(root, x, exp, &format!("s={scale_str} res X={x}"));
                root
            })
            .collect();
        oracles.assert_assertion(case_id, "roots", ActualValue::from(scaled.clone()));
        roots_by_scale.push(scaled);
    }

    for (i, &exp) in expected_roots.iter().enumerate() {
        let min_r = roots_by_scale.iter().map(|r| r[i]).fold(f64::INFINITY, f64::min);
        let max_r = roots_by_scale.iter().map(|r| r[i]).fold(f64::NEG_INFINITY, f64::max);
        assert_approx_eq(max_r - min_r, 0.0, IMPLICIT_ROOT_ABS_TOL.max(IMPLICIT_ROOT_REL_TOL * exp.abs()), 0.0, "scale spread");
    }

    let param_scaled = dsl_compile("S * (Y + Y^3 - A * X) = 0");
    assert_eq!(param_scaled.param_names(), &["S", "A"]);
    for s_val in [1e-100_f64, 1.0, 1e100] {
        let got: Vec<f64> = predictors.iter().map(|&x| param_scaled.eval(&[x], &[s_val, a], 0).unwrap()).collect();
        oracles.assert_assertion(case_id, "roots", ActualValue::from(got));
    }
}

#[test]
fn forced_ode_nonzero_t0_matches_integrating_factor_under_interleaved_queries() {
    let oracles = load_oracles();
    let case_id = "forced_ode_nonzero_t0";
    let case = oracles.case(case_id).unwrap();
    let model = dsl_compile("Y(1.5) = Y0\n<A> dY/dX = -k * Y + q * cos(w * X)\n<B> dY/dX = -k * Y + q * exp(-r * (X - 1.5))");
    assert_eq!((model.kind(), model.param_names()), (DslEquationKind::OdeFirstOrder, &["k", "q", "w", "r", "Y0"].map(str::to_owned)[..]));

    let times = case.input_f64_vec(&oracles.file, "times").unwrap();
    let param_sets = case.input_f64_matrix(&oracles.file, "param_sets").unwrap();
    let expected: Vec<Vec<Vec<f64>>> = (0..3)
        .map(|p_i| {
            (0..2)
                .map(|ds_i| {
                    case.assertion(&oracles.file, &format!("p{p_i}_ds{ds_i}"))
                        .unwrap()
                        .expected
                        .as_float_elements()
                        .unwrap()
                        .into_iter()
                        .map(|e| e.to_f64())
                        .collect()
                })
                .collect()
        })
        .collect();

    let eval_schedule: &[(usize, usize, usize, bool)] = &[
        (0, 0, 5, false),
        (0, 0, 1, false),
        (0, 0, 3, false),
        (0, 0, 6, false),
        (0, 0, 0, false),
        (0, 1, 6, false),
        (0, 1, 0, false),
        (0, 1, 3, false),
        (0, 1, 4, false),
        (1, 0, 4, false),
        (1, 0, 2, false),
        (1, 0, 5, false),
        (1, 1, 1, false),
        (1, 1, 5, false),
        (1, 1, 2, false),
        (1, 1, 3, false),
        (0, 0, 4, false),
        (0, 0, 2, false),
        (0, 0, 5, true),
        (0, 0, 1, true),
        (0, 0, 3, true),
        (2, 0, 6, false),
        (2, 0, 0, false),
        (2, 0, 4, false),
        (2, 0, 2, false),
        (2, 0, 3, false),
        (2, 1, 0, false),
        (2, 1, 6, false),
        (2, 1, 1, false),
        (2, 1, 5, false),
        (0, 1, 1, false),
        (0, 1, 2, false),
        (0, 1, 5, false),
        (0, 1, 6, false),
        (0, 1, 0, false),
        (1, 0, 0, false),
        (1, 0, 1, false),
        (1, 0, 3, false),
        (1, 0, 6, false),
        (1, 0, 4, false),
        (1, 1, 0, false),
        (1, 1, 4, false),
        (1, 1, 6, false),
        (1, 1, 1, false),
        (2, 0, 1, false),
        (2, 0, 5, false),
        (2, 1, 2, false),
        (2, 1, 3, false),
        (2, 1, 4, false),
        (0, 0, 6, false),
        (0, 0, 0, false),
    ];

    let mut first_observed: HashMap<(usize, usize, usize), f64> = HashMap::new();
    let mut revisits = 0_usize;
    for (step, &(p_i, ds_i, t_i, warm_hit)) in eval_schedule.iter().enumerate() {
        let got = model.eval(&[times[t_i]], &param_sets[p_i], ds_i).unwrap();
        if t_i == 3 {
            assert_approx_eq(got, expected[p_i][ds_i][t_i], ODE_T0_ABS_TOL, 0.0, &format!("step {step} P{p_i} DS{ds_i}"));
        }
        if let Some(&prev) = first_observed.get(&(p_i, ds_i, t_i)) {
            revisits += 1;
            if warm_hit {
                assert_eq!(got.to_bits(), prev.to_bits(), "step {step} warm-cache revisit");
            }
        } else {
            first_observed.insert((p_i, ds_i, t_i), got);
        }
    }
    assert_eq!(first_observed.len(), 3 * 2 * 7);
    assert!(revisits >= 9);
    for p_i in 0..3 {
        for ds_i in 0..2 {
            let row: Vec<f64> = (0..times.len()).map(|t_i| first_observed[&(p_i, ds_i, t_i)]).collect();
            oracles.assert_assertion(case_id, &format!("p{p_i}_ds{ds_i}"), ActualValue::from(row));
        }
    }
}

#[test]
fn two_dataset_noisy_shared_rate_ode_fit_matches_closed_form_oracle() {
    let oracles = load_oracles();
    let case_id = "shared_rate_ode_fit";
    let case = oracles.case(case_id).unwrap();
    let ode_src = "Y0 = A\ndY/dX = -k * Y";
    let model = dsl_compile(ode_src);
    assert_eq!((model.kind(), model.param_names()), (DslEquationKind::OdeFirstOrder, &["k".to_owned(), "A".to_owned()][..]));

    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys_ds1 = case.input_f64_vec(&oracles.file, "y_ds1").unwrap();
    let ys_ds2 = case.input_f64_vec(&oracles.file, "y_ds2").unwrap();

    let rules = vec![rule_shared_bounds("k", Some(0.3), Some(0.0), None), rule_local_init("A", 50.0)];
    let fit = fit_with(
        &model,
        &[series_xy(0, "Group A", &xs, &ys_ds1), series_xy(1, "Group B", &xs, &ys_ds2)],
        &SolverConfig { parameter_rules: rules.clone(), compute_profile_ci: false, ..SolverConfig::default() },
    );
    assert_eq!((fit.status, fit.n_obs, fit.k_free, fit.df), (FitStatus::Converged, 16, 3, 13));

    let (p_k, p_a1, p_a2) = (find_param_exact_ds(&fit, None, "k"), find_param_exact_ds(&fit, Some(0), "A"), find_param_exact_ds(&fit, Some(1), "A"));
    assert!(
        p_k.notes.contains(&ParameterNote::SharedGlobal)
            && !p_a1.notes.contains(&ParameterNote::SharedGlobal)
            && !p_a2.notes.contains(&ParameterNote::SharedGlobal)
    );
    oracles.assert_case(
        case_id,
        &[
            ("param.k.est", ActualValue::from(p_k.estimate)),
            ("param.k.se", ActualValue::from(p_k.se)),
            ("param.A1.est", ActualValue::from(p_a1.estimate)),
            ("param.A1.se", ActualValue::from(p_a1.se)),
            ("param.A2.est", ActualValue::from(p_a2.estimate)),
            ("param.A2.se", ActualValue::from(p_a2.se)),
            ("fitted_ds1", ActualValue::from(fit.datasets[0].y_hat.clone())),
            ("fitted_ds2", ActualValue::from(fit.datasets[1].y_hat.clone())),
            ("rss_total", ActualValue::from(fit.rss)),
            ("rss_ds1", ActualValue::from(fit.datasets[0].ss_residual)),
            ("rss_ds2", ActualValue::from(fit.datasets[1].ss_residual)),
        ],
    );

    let sheet = xy_sheet("ode-fit-data", "Shared-Rate Decay", &xs, &[("Group A", &ys_ds1), ("Group B", &ys_ds2)]);
    let result = exec_nl(&sheet, NonlinearFitSpec { custom_dsl: Some(ode_src.to_owned()), parameter_rules: rules, ..nl_fast("custom_dsl") });
    assert_eq!(result.status, ResultStatus::UpToDate);
    for (lbl, key) in [("k", "k"), ("A [Group A]", "A1"), ("A [Group B]", "A2")] {
        let row = tab_row(&result, "nonlinear_parameters", lbl);
        oracles.assert_assertion(case_id, &format!("param.{key}.est"), cell_num(&row[0]));
        oracles.assert_assertion(case_id, &format!("param.{key}.se"), cell_num(&row[1]));
    }
    assert_gof_num(&result, "Degrees of Freedom", 13.0, 0.0, 0.0);
    oracles.assert_assertion(case_id, "rss_total", cell_num(&tab_row(&result, "nonlinear_gof", "Sum of Squares (RSS)")[0]));
    assert_gof_num(&result, "Number of points analyzed", 16.0, 0.0, 0.0);
    let res_tab = find_tab(&result, "nonlinear_residuals");
    assert_eq!(res_tab.rows.len(), 16);
    let sheet_ds1: Vec<f64> = res_tab.rows[..8].iter().map(|r| cell_num(&r[0])).collect();
    let sheet_ds2: Vec<f64> = res_tab.rows[8..].iter().map(|r| cell_num(&r[0])).collect();
    oracles.assert_assertion(case_id, "fitted_ds1", ActualValue::from(sheet_ds1));
    oracles.assert_assertion(case_id, "fitted_ds2", ActualValue::from(sheet_ds2));
}

#[test]
fn retained_root_domain_and_ode_budget_guards() {
    assert_eq!(dsl_compile("1 / (Y - A) = 0").eval(&[1.0], &[2.0], 0), None);
    assert_eq!(dsl_compile("Y^2 + 1 = 0").eval(&[0.0], &[], 0), None);
    assert_eq!(dsl_compile("Y + Y^3 = A * X").eval(&[f64::NAN], &[2.5], 0), None);

    let stiff = dsl_compile("Y0 = A\ndY/dX = -K * Y");
    let xs: Vec<f64> = (1..=30).map(|i| i as f64).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_bounds("K", Some(100_000.0), Some(50_000.0), None)]);
    let t0 = Instant::now();
    let err = fit_nonlinear(&stiff, &[series_xy(0, "Stiff", &xs, &vec![0.0; xs.len()])], &HookContext::default(), &cfg).unwrap_err();
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    assert!(matches!(err, FitError::OdeIntegrationFailed { .. }), "got {err:?}");
}

#[test]
fn dsl_constraints_strict_bounds_prose_step_budgets_and_allosteric_extreme() {
    use curvebook_doc::{RelationalConstraint, RelationalConstraintOp};
    use curvebook_fit::{CompiledDslModel, get_builtin_model};

    // FT-5: Negative-leading offset expressions in `[Constraints]` preserve leading sign.
    let m_pos_off = CompiledDslModel::compile("ft5_pos", "Y = Bottom + (Top - Bottom) * X\n[Constraints]\nTop >= Bottom - 2 + 5").unwrap();
    let rel_pos = m_pos_off.default_relational_constraints();
    assert_eq!(rel_pos.len(), 1);
    assert_approx_eq(rel_pos[0].margin, 3.0, 1e-12, 1e-12, "Bottom - 2 + 5 margin");
    let err_neg_off = CompiledDslModel::compile("ft5_neg", "Y = Bottom + (Top - Bottom) * X\n[Constraints]\nTop >= Bottom - 2 - 3");
    assert!(err_neg_off.is_err(), "Bottom - 2 - 3 has negative margin (-5) and must be rejected, not flipped to +1");

    // FT-6: Strict box bounds nudge inward strictly; strict relational constraints stay strict at large |theta|.
    let m_strict = CompiledDslModel::compile("ft6_box", "Y = K * X\n[Constraints]\nK > 0").unwrap();
    let k_rule = m_strict.default_parameter_rules(&[]).into_iter().find(|r| r.name == "K").expect("K rule");
    assert!(k_rule.lower_bound.is_some_and(|lo| lo > 0.0), "K > 0 must have strictly positive lower_bound, got {:?}", k_rule.lower_bound);

    let m_rel = CompiledDslModel::compile("ft6_rel", "Y = KSlow + KFast * X\n[Constraints]\nKFast > KSlow").unwrap();
    let xs_rel = [0.0, 1.0, 2.0, 3.0, 4.0];
    let ys_rel = [100.0, 150.0, 200.0, 250.0, 300.0]; // unconstrained KSlow=100, KFast=50 < KSlow
    let fit_rel = fit_with(
        &m_rel,
        &[series_xy(0, "Rel", &xs_rel, &ys_rel)],
        &SolverConfig { relational_constraints: m_rel.default_relational_constraints(), compute_profile_ci: false, ..SolverConfig::default() },
    );
    let kslow = fit_rel.parameters.iter().find(|p| p.name == "KSlow").unwrap().estimate;
    let kfast = fit_rel.parameters.iter().find(|p| p.name == "KFast").unwrap().estimate;
    assert!(kfast > kslow, "FT-6: KFast ({kfast}) must stay strictly > KSlow ({kslow}) even at |theta| > 16");

    // FT-9: Coupled relational + child upper box bound converges at the feasible boundary instead of diverging.
    let m_coupled = dsl_compile("Y = Bottom + (Top - Bottom) * X");
    let xs_c = [0.0, 0.25, 0.5, 0.75, 1.0];
    let ys_c = [10.0, 37.5, 65.0, 92.5, 120.0]; // unconstrained Bottom=10, Top=120
    let top_rule = crate::common::rule_local_bounds("Top", None, None, Some(100.0));
    let fit_coupled = fit_with(
        &m_coupled,
        &[series_xy(0, "Coupled", &xs_c, &ys_c)],
        &SolverConfig {
            parameter_rules: vec![top_rule],
            relational_constraints: vec![RelationalConstraint {
                lhs_param: "Top".into(),
                op: RelationalConstraintOp::GreaterOrEqual,
                rhs_param: "Bottom".into(),
                margin: 0.0,
            }],
            compute_profile_ci: false,
            ..SolverConfig::default()
        },
    );
    assert_eq!(fit_coupled.status, FitStatus::Converged, "FT-9: coupled relational + box bound must converge");
    let top_est = fit_coupled.parameters.iter().find(|p| p.name == "Top").unwrap().estimate;
    assert!((99.5..=100.0 + 1e-9).contains(&top_est), "Top must land at upper bound 100, got {top_est}");

    // FT-10: Excessive `[Constraints]` lines rejected at compile time; excessive `X[...]` curve
    // inversions in `[Transforms]` terminate fast under step/inversion budget; ODE budget exhaustion
    // in `[Transforms]` propagates `OdeIntegrationFailed`.
    let mut many_constraints = String::from("Y = A * X\n[Constraints]\n");
    for _ in 0..300 {
        many_constraints.push_str("A > 0\n");
    }
    assert!(CompiledDslModel::compile("ft10_many_c", &many_constraints).is_err(), "FT-10: >256 constraint lines must fail compile");

    let mut many_inv = String::from("Y = A * X + B\n[Transforms]\n");
    for i in 0..24 {
        many_inv.push_str(&format!("T{i} = X[{}]\n", i as f64 + 1.0));
    }
    let m_inv = CompiledDslModel::compile("ft10_inv", &many_inv).unwrap();
    let t0 = Instant::now();
    let derived = m_inv.derived_transforms_for_dataset(&[2.0, 1.0], 0);
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    // Capped at 16 curve inversions per eval, so later transforms gracefully drop out.
    assert!(derived.len() <= 16, "FT-10: expected inversion budget cap <= 16, got {}", derived.len());

    // FT-11: Symbolic prose operators (`must be >`, `must be >=`, `must be <`, `must be <=`).
    let m_prose = CompiledDslModel::compile(
        "ft11_prose",
        "Y = Bottom + (Top - Bottom) * X / (K + X)\n[Constraints]\nK must be > 0\nBottom must be >= -10\nTop must be <= 200\nTop must be > Bottom",
    )
    .expect("FT-11: symbolic prose constraints must compile");
    let rules = m_prose.default_parameter_rules(&[]);
    assert!(rules.iter().any(|r| r.name == "K" && r.lower_bound.is_some_and(|v| v > 0.0)));
    assert!(rules.iter().any(|r| r.name == "Bottom" && r.lower_bound == Some(-10.0)));
    assert!(rules.iter().any(|r| r.name == "Top" && r.upper_bound == Some(200.0)));
    assert_eq!(m_prose.default_relational_constraints().len(), 1);

    // FT-22: `AllostericModulatorCompetition` handles extreme `log_u > 300` without returning `None`.
    let m_allo = get_builtin_model("allosteric_modulator_competition").unwrap();
    let y_ext = m_allo.eval(&[10.0], &[100.0, -300.0, -310.0, 1.0, 1.0], 0);
    assert_eq!(y_ext, Some(0.0), "FT-22: extreme log_u > 300 must smoothly approach 0.0, got {y_ext:?}");
}

#[test]
fn t1b1_implicit_dsl_transforms_and_fit_enforce_actual_vm_step_budgets() {
    // Regression for T1B-1: implicit `Y[...]`/`X[...]` transforms must be metered by actual VM steps
    // across every f(y) evaluation, and whole fits must abort with `FitError::ImplicitSolveFailed`.
    let mut padding = String::new();
    for _ in 0..800 {
        padding.push_str(" + Y - Y");
    }
    let mut big_src = format!("Y - A * X{padding} = 0\n[Transforms]\n");
    for i in 0..20 {
        big_src.push_str(&format!("TY{i} = Y[{}.0]\n", i + 1));
    }
    let m_big = CompiledDslModel::compile("t1b1_big_implicit_transforms", &big_src).expect("compile big implicit");
    // Exact implicit root of `y - A*x = 0` at A=2, x=1..20 is y=2*x, yet each f(y) runs ~3,200+ VM steps,
    // so 100k transform steps cannot possibly complete all 20 (each takes >30 evals * 3200 > 100k steps -> dropped).
    let t0 = Instant::now();
    let derived = m_big.derived_transforms_for_dataset(&[2.0], 0);
    assert!(t0.elapsed().as_secs_f64() < 1.0, "metered implicit transform took {:?}", t0.elapsed());
    assert!(
        derived.len() < 20,
        "T1B-1: flat 64-step lie previously let dozens of heavy implicit transforms run; metered budget must reject, got {} entries",
        derived.len()
    );

    // Legitimate small implicit equation with `Y[...]` and `X[...]` transforms still succeeds accurately.
    let m_ok = CompiledDslModel::compile("t1b1_ok_implicit", "Y + 0.1 * Y^3 - A * X = 0\n[Transforms]\nYAt1 = Y[1.0]\nXAtY1_1 = X[1.1]\n")
        .expect("compile ok implicit");
    let ok_derived = m_ok.derived_transforms_for_dataset(&[1.1], 0);
    assert_eq!(ok_derived.len(), 2, "normal implicit transforms must fit within budget: {ok_derived:?}");
    let y_at_1 = ok_derived.iter().find(|d| d.name == "YAt1").unwrap().value;
    let x_at_y = ok_derived.iter().find(|d| d.name == "XAtY1_1").unwrap().value;
    load_oracles().assert_case("implicit_cubic_transforms_exact", &[("YAt1", ActualValue::from(y_at_1)), ("XAtY1_1", ActualValue::from(x_at_y))]);

    // Whole-run fit budget aborts an expensive non-convergent large implicit DSL fit with typed `ImplicitSolveFailed`.
    let mut big_pad = String::new();
    for _ in 0..200 {
        big_pad.push_str(" + X - X");
    }
    let mut no_root_big = String::from("L0 = X");
    for idx in 1..=20 {
        no_root_big.push_str(&format!("\nL{idx} = L{}{big_pad}", idx - 1));
    }
    no_root_big.push_str("\nY^2 + 1 + A * (X - L20) = 0\n[InitialValues]\nA = 1.0\n");
    let m_heavy_fit = CompiledDslModel::compile("t1b1_heavy_implicit_fit", &no_root_big).expect("compile heavy implicit");
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let t_fit = Instant::now();
    let res = fit_nonlinear(
        &m_heavy_fit,
        &[series_xy(0, "Heavy", &xs, &ys)],
        &HookContext::default(),
        &SolverConfig { compute_profile_ci: false, compute_bands: false, ..SolverConfig::default() },
    );
    assert!(t_fit.elapsed().as_secs_f64() < 5.0, "whole-run budget took {:?}", t_fit.elapsed());
    assert!(
        matches!(res, Err(FitError::ImplicitSolveFailed { .. })),
        "T1B-1: heavy implicit fit exhausting whole-run VM budget must return FitError::ImplicitSolveFailed, got {res:?}"
    );
}

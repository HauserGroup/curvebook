use curvebook_doc::CiBound;
use curvebook_fit_models::dsl::{
    SharedFitBudget, enter_explicit_fit_budget_override, enter_implicit_fit_budget_override, enter_ode_fit_budget_override,
    explicit_fit_budget_exceeded, implicit_fit_budget_exceeded, ode_fit_budget_exceeded,
};
use curvebook_fit_models::library::pharma::{kb_ci_from_pkb_ci, resolve_pharma_model};
use curvebook_fit_models::{CompiledDslModel, FitError, ParametricModel, integrate_rk45};
use curvebook_testkit::assert_approx_eq;

#[test]
fn rk45_and_dsl_ode_match_analytical_solutions() {
    // oracle: analytical solutions of exponential, logistic, and oscillatory ODEs
    let exp_y = integrate_rk45(0.0, 1.0, 1.0, |_t, y| Some(-5.0 * y)).unwrap();
    assert_approx_eq(exp_y, (-5.0_f64).exp(), 1e-8, 1e-7, "RK45 exp(-5)");

    let logistic_exact = |t: f64| 10.0 / (1.0 + 19.0 * (-2.0 * t).exp());
    let log_rhs = |_t: f64, y: f64| Some(2.0 * y * (1.0 - y / 10.0));
    for t_end in [0.5_f64, 2.0, 5.0] {
        assert_approx_eq(integrate_rk45(0.0, t_end, 0.5, log_rhs).unwrap(), logistic_exact(t_end), 1e-7, 1e-7, "logistic fwd");
    }
    assert_approx_eq(integrate_rk45(2.0, 0.5, logistic_exact(2.0), log_rhs).unwrap(), logistic_exact(0.5), 1e-7, 1e-7, "logistic back");
    assert_approx_eq(integrate_rk45(2.0 * core::f64::consts::PI, 0.0, 1.0, |t, y| Some(6.0 * y * t.cos())).unwrap(), 1.0, 1e-6, 1e-6, "osc back");
}

#[test]
fn dsl_shared_fit_budgets_allow_exact_eval_and_enforce_tight_caps() {
    // oracle: analytical explicit, implicit Kepler, and exponential-decay ODE values
    let exp_model = CompiledDslModel::compile("exp_eval", "Y = A * exp(-k * X)").unwrap();
    let imp_model = CompiledDslModel::compile("kepler", "Y + a * sin(Y) = X").unwrap();
    let ode_model = CompiledDslModel::compile("decay", "Y0 = A0\ndY/dX = -k * Y").unwrap();

    let exp_p: Vec<f64> = exp_model.param_names().iter().map(|n| if n == "A" { 3.0 } else { 0.5 }).collect();
    let imp_p = &[0.4];
    let ode_p: Vec<f64> = ode_model.param_names().iter().map(|n| if n == "A0" { 10.0 } else { 0.25 }).collect();

    {
        let budget = SharedFitBudget::enter_default();
        assert_approx_eq(exp_model.eval(&[2.0], &exp_p, 0).unwrap(), 3.0 * (-1.0_f64).exp(), 1e-12, 1e-12, "explicit");
        let y_true = 1.1_f64;
        let x_imp = y_true + 0.4 * y_true.sin();
        assert_approx_eq(imp_model.eval(&[x_imp], imp_p, 0).unwrap(), y_true, 1e-9, 1e-9, "implicit");
        assert_approx_eq(ode_model.eval(&[3.0], &ode_p, 0).unwrap(), 10.0 * (-0.75_f64).exp(), 1e-6, 1e-6, "ode");
        assert!(budget.check_exceeded().is_ok());
        assert_eq!(explicit_fit_budget_exceeded(), None);
        assert_eq!(implicit_fit_budget_exceeded(), None);
        assert_eq!(ode_fit_budget_exceeded(), None);
    }

    {
        let _cap = enter_explicit_fit_budget_override(1);
        let budget = SharedFitBudget::enter_default();
        assert!(exp_model.eval(&[2.0], &exp_p, 0).is_none());
        assert_eq!(explicit_fit_budget_exceeded(), Some(1));
        assert!(matches!(budget.check_exceeded(), Err(FitError::ExplicitVmBudgetExceeded { limit: 1 })));
    }

    {
        let _cap = enter_implicit_fit_budget_override(1);
        let budget = SharedFitBudget::enter_default();
        assert!(imp_model.eval(&[1.3], imp_p, 0).is_none());
        assert_eq!(implicit_fit_budget_exceeded(), Some(1));
        assert!(matches!(budget.check_exceeded(), Err(FitError::ImplicitSolveFailed { .. })));
    }

    {
        let _cap = enter_ode_fit_budget_override(1);
        let budget = SharedFitBudget::enter_default();
        assert!(ode_model.eval(&[10.0], &ode_p, 0).is_none());
        assert_eq!(ode_fit_budget_exceeded(), Some(1));
        assert!(matches!(budget.check_exceeded(), Err(FitError::OdeIntegrationFailed { .. })));
    }
}

#[test]
fn pharma_model_resolver_and_pkb_ci_conversion_match_analytical_identities() {
    // oracle: Michaelis (1913) and Arunlakshana & Schild (1959) exact analytical formulas
    let mm = resolve_pharma_model("michaelis_menten").expect("michaelis_menten must resolve");
    assert_approx_eq(mm.eval(&[4.0], &[120.0, 2.0], 0).unwrap(), 120.0 * 4.0 / 6.0, 1e-12, 1e-12, "MM eval");
    assert!(resolve_pharma_model("nonexistent_model_id").is_none());

    let (kb_lo, kb_hi) = kb_ci_from_pkb_ci(CiBound::Finite(6.0), CiBound::Finite(9.0));
    let (CiBound::Finite(lo), CiBound::Finite(hi)) = (kb_lo, kb_hi) else {
        panic!("expected finite Kb bounds, got ({kb_lo:?}, {kb_hi:?})");
    };
    assert_approx_eq(lo, 1e-9, 1e-20, 1e-12, "Kb lower from upper pKb");
    assert_approx_eq(hi, 1e-6, 1e-18, 1e-12, "Kb upper from lower pKb");
    assert_eq!(kb_ci_from_pkb_ci(CiBound::Open, CiBound::Unavailable), (CiBound::Unavailable, CiBound::Open));
}

#[test]
fn rk45_and_dsl_ode_integrate_picosecond_kinetics_below_legacy_step_floor() {
    // HV-196: picosecond span = 1e-12 with steep/oscillatory dynamics requiring substeps << 1e-13.
    // oracle: analytical solution y(t) = exp(-k * t) with k = 1e13, t_end = 1e-12 -> exp(-10).
    let span = 1e-12_f64;
    let k = 1e13_f64;
    let expected = (-k * span).exp();
    let rk = integrate_rk45(0.0, span, 1.0, |_t, y| Some(-k * y)).expect("RK45 picosecond exponential must converge");
    assert_approx_eq(rk, expected, 1e-9, 1e-5, "RK45 picosecond exp(-10)");

    // Oscillatory picosecond ODE y'(t) = omega * cos(omega * t), y(0) = 0 -> y(t) = sin(omega * t)
    // with omega = 5e13 (period ~1.26e-13, requiring substeps ~1e-14 << 1e-13).
    let omega = 5e13_f64;
    let osc_rk = integrate_rk45(0.0, span, 0.0, |t, _y| Some(omega * (omega * t).cos())).expect("RK45 picosecond oscillation must converge");
    assert_approx_eq(osc_rk, (omega * span).sin(), 1e-6, 1e-6, "RK45 picosecond sin(50)");

    let dsl_ode = CompiledDslModel::compile("pico_ode", "Y0 = 1\ndY/dX = -w * sin(w * X)").expect("valid picosecond ODE");
    let osc_dsl = dsl_ode.eval(&[span], &[omega], 0).expect("DSL ODE frontier must integrate picosecond oscillation");
    assert_approx_eq(osc_dsl, (omega * span).cos(), 1e-6, 1e-6, "DSL ODE picosecond cos(50)");
}

use super::*;
use crate::dsl::ode::{consume_ode_fit_rk_step, enter_ode_fit_budget};

#[test]
fn compiled_dsl_model_id_name_and_set_column_title_values() {
    let mut model = CompiledDslModel::compile("custom_dose_eq", "Y = A * X\n[InitialValues]\nA = MeanColumnTitle").expect("valid model");
    assert_eq!(ParametricModel::id(&model), "custom_dose_eq");
    assert_eq!(ParametricModel::name(&model), "custom_dose_eq");

    let pts = vec![DataPoint::xy(1.0, 2.0), DataPoint::xy(2.0, 4.0)];
    let before = model.initial_guess(&pts);
    assert_eq!(before.len(), 1);
    assert!((before[0] - 1.0).abs() < 1e-12, "default fallback before setting titles: {before:?}");

    model.set_column_title_values(vec![10.0, 20.0, 30.0]);
    let after = model.initial_guess(&pts);
    assert_eq!(after.len(), 1);
    assert!((after[0] - 20.0).abs() < 1e-12, "expected MeanColumnTitle=20, got {after:?}");

    model.set_column_title_values(vec![4.0, 6.0]);
    let updated = model.initial_guess(&pts);
    assert!((updated[0] - 5.0).abs() < 1e-12, "expected updated MeanColumnTitle=5, got {updated:?}");
}

#[test]
fn ode_eval_budget_and_vm_ode_rhs_report_exceeded_state() {
    let model = CompiledDslModel::compile("ode_rhs_guard", "Y0 = A0\ndY/dX = -k * Y").expect("valid ODE");
    let prog = model.select_program(0).expect("compiled ODE program");

    let mut budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: false };
    assert!(!budget.is_exceeded());

    budget.exceeded = true;
    assert!(budget.is_exceeded());

    budget.exceeded = false;
    {
        let _parent = enter_ode_fit_budget(1);
        assert!(!budget.is_exceeded());
        assert!(consume_ode_fit_rk_step());
        assert!(!budget.is_exceeded());
        assert!(!consume_ode_fit_rk_step());
        assert!(budget.is_exceeded());
    }

    let mut xv = [0.0_f64];
    let params = [0.5_f64, 1.0_f64];
    {
        let mut rhs_budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: false };
        let rhs = VmOdeRhs { prog, xv: &mut xv, params: &params, ds_idx: 0, budget: &mut rhs_budget };
        assert!(!rhs.budget_exceeded());
    }
    {
        let mut rhs_budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: true };
        let rhs = VmOdeRhs { prog, xv: &mut xv, params: &params, ds_idx: 0, budget: &mut rhs_budget };
        assert!(rhs.budget_exceeded());
    }
    {
        let _parent = enter_ode_fit_budget(1);
        assert!(consume_ode_fit_rk_step());
        assert!(!consume_ode_fit_rk_step());
        let mut rhs_budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: false };
        let rhs = VmOdeRhs { prog, xv: &mut xv, params: &params, ds_idx: 0, budget: &mut rhs_budget };
        assert!(rhs.budget_exceeded());
    }
}

#[test]
fn scratch_backed_dsl_evaluators_support_repeated_multipredictor_and_reentrant_transform_calls() {
    // HV-026: verify VM_SCRATCH and IMPLICIT_PROBES_SCRATCH reuse across explicit, implicit, ODE,
    // multi-predictor (>8 predictors heap fallback), and reentrant [Transforms] X[expr]/Y[expr] calls.
    let explicit = CompiledDslModel::compile("scratch_exp", "temp = A * X\nY = temp + B\n[Transforms]\nHalfX = X[5.0]\nAtTwo = Y[2.0]").unwrap();
    let exp_p: Vec<f64> = explicit.param_names().iter().map(|n| if n == "A" { 2.0 } else { 1.0 }).collect();
    for i in 0..8 {
        let x = i as f64 * 0.5;
        let (val, cost) = explicit.eval_with_step_budget(&[x], &exp_p, 0, 500);
        assert!((val.unwrap() - (2.0 * x + 1.0)).abs() < 1e-12);
        assert!((1..=500).contains(&cost));
    }
    let exp_tr = explicit.derived_transforms(&exp_p);
    assert!((exp_tr.iter().find(|d| d.name == "HalfX").unwrap().value - 2.0).abs() < 1e-9);
    assert!((exp_tr.iter().find(|d| d.name == "AtTwo").unwrap().value - 5.0).abs() < 1e-9);

    // Implicit equation with local variable + reentrant [Transforms] inversion.
    let implicit = CompiledDslModel::compile("scratch_imp", "shift = Y + A\nshift + exp(Y) = X\n[Transforms]\nAtZero = Y[2.0]").unwrap();
    for &y_true in &[0.0_f64, 0.5, 1.25, -0.4] {
        let x_val = y_true + 1.0 + y_true.exp();
        let (y_est, _) = implicit.eval_implicit_budgeted(&[x_val], &[1.0], 0, 20_000);
        assert!((y_est.unwrap() - y_true).abs() < 1e-9, "implicit root mismatch for y_true={y_true}");
    }
    let imp_tr = implicit.derived_transforms(&[1.0]);
    assert!(imp_tr.iter().find(|d| d.name == "AtZero").unwrap().value.abs() < 1e-9);

    // 1D ODE (stack xv) and 10-predictor ODE (heap xv fallback) with locals.
    let ode_1d = CompiledDslModel::compile("scratch_ode_1d", "Y0 = A0\nrate = -k * Y\ndY/dX = rate").unwrap();
    let p1: Vec<f64> = ode_1d.param_names().iter().map(|n| if n == "A0" { 5.0 } else { 0.4 }).collect();
    let (y1, _) = ode_1d.eval_ode_single_budgeted(2.0, &[], &p1, 0, 20_000);
    assert!((y1.unwrap() - 5.0 * (-0.8_f64).exp()).abs() < 1e-6);

    let ode_10d = CompiledDslModel::compile("scratch_ode_10d", "Y0 = X10\ndY/dX = -k * Y").unwrap();
    let tail = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]; // 1 + 9 = 10 predictors (> 8 stack buffer)
    let (y10, _) = ode_10d.eval_ode_single_budgeted(1.5, &tail, &[0.5], 0, 20_000);
    assert!((y10.unwrap() - 9.0 * (-0.75_f64).exp()).abs() < 1e-6);
}

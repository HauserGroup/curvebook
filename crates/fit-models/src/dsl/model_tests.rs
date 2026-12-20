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

    let mut budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: false, stack: Vec::new() };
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
    let mut rhs_locals = vec![None; prog.local_count];
    {
        let mut rhs_budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: false, stack: Vec::new() };
        let rhs = VmOdeRhs { prog, xv: &mut xv, params: &params, ds_idx: 0, rhs_locals: &mut rhs_locals, budget: &mut rhs_budget };
        assert!(!rhs.budget_exceeded());
    }
    {
        let mut rhs_budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: true, stack: Vec::new() };
        let rhs = VmOdeRhs { prog, xv: &mut xv, params: &params, ds_idx: 0, rhs_locals: &mut rhs_locals, budget: &mut rhs_budget };
        assert!(rhs.budget_exceeded());
    }
    {
        let _parent = enter_ode_fit_budget(1);
        assert!(consume_ode_fit_rk_step());
        assert!(!consume_ode_fit_rk_step());
        let mut rhs_budget = OdeEvalBudget { remaining_ops: 100, used_ops: 0, used_rk_steps: 0, exceeded: false, stack: Vec::new() };
        let rhs = VmOdeRhs { prog, xv: &mut xv, params: &params, ds_idx: 0, rhs_locals: &mut rhs_locals, budget: &mut rhs_budget };
        assert!(rhs.budget_exceeded());
    }
}

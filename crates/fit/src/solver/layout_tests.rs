use super::*;
use crate::types::EquationCategory;

impl ParameterLayout {
    pub(in crate::solver) fn build(
        model: &dyn ParametricModel,
        datasets: &[DatasetSeries],
        hooks: &HookContext,
        rules: &[ParameterRule],
    ) -> Result<Self, FitError> {
        Self::build_with_options(model, datasets, hooks, rules, &[], None)
    }
}

struct ThreeParamModel;

impl ParametricModel for ThreeParamModel {
    fn id(&self) -> &'static str {
        "test_three_param"
    }
    fn name(&self) -> &'static str {
        "Test Three Param"
    }
    fn category(&self) -> EquationCategory {
        EquationCategory::UserDefined
    }
    fn param_names(&self) -> &[String] {
        static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        NAMES.get_or_init(|| vec!["p0".to_owned(), "p1".to_owned(), "p2".to_owned()])
    }
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = *x.first()?;
        if params.len() < 3 {
            return None;
        }
        Some(params[0] + params[1] * x0 + params[2] * x0 * x0)
    }
    fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
        vec![1.0, 2.0, 3.0]
    }
}

fn sample_datasets() -> Vec<DatasetSeries> {
    vec![DatasetSeries {
        data_set_index: 0,
        label: "A".to_owned(),
        points: vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 2.0), DataPoint::xy(2.0, 3.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }]
}

fn make_obs(ds_local_idx: usize, x: f64, y: f64, sqrt_weight: f64) -> ObsRecord {
    ObsRecord { point: DataPoint::xy(x, y), ds_local_idx, sqrt_weight, rep_n: 1, ss_within: 0.0, raw_ss_within: 0.0 }
}

#[test]
fn check_orig_bounds_enforces_finite_lower_and_upper_limits() {
    let model = ThreeParamModel;
    let datasets = sample_datasets();
    let rules = vec![
        ParameterRule {
            name: "p0".to_owned(),
            scope: ParameterScope::Local,
            initial_override: None,
            lower_bound: Some(0.0),
            upper_bound: Some(10.0),
        },
        ParameterRule { name: "p1".to_owned(), scope: ParameterScope::Local, initial_override: None, lower_bound: Some(-5.0), upper_bound: None },
        ParameterRule { name: "p2".to_owned(), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: Some(2.0) },
    ];
    let layout = ParameterLayout::build(&model, &datasets, &HookContext::default(), &rules).expect("layout");

    assert!(layout.check_orig_bounds(&[0.0, -5.0, 2.0]));
    assert!(layout.check_orig_bounds(&[5.0, 0.0, -100.0]));
    assert!(layout.check_orig_bounds(&[-5e-13, -5.0 - 1e-13, 2.0 + 1e-13]));
    assert!(!layout.check_orig_bounds(&[-1e-6, 0.0, 0.0]));
    assert!(!layout.check_orig_bounds(&[10.0 + 1e-6, 0.0, 0.0]));
    assert!(!layout.check_orig_bounds(&[1.0, -5.0 - 1e-6, 0.0]));
    assert!(!layout.check_orig_bounds(&[1.0, 0.0, 2.0 + 1e-6]));
    assert!(!layout.check_orig_bounds(&[f64::NAN, 0.0, 0.0]));
    assert!(!layout.check_orig_bounds(&[1.0, f64::INFINITY, 0.0]));
    assert!(!layout.check_orig_bounds(&[1.0, 0.0, f64::NEG_INFINITY]));
}

#[test]
fn apply_chain_rule_grad_matches_analytical_and_finite_differences() {
    let model = ThreeParamModel;
    let datasets = sample_datasets();
    let hooks = HookContext::default();

    // Non-relational: identity mapping.
    let plain = ParameterLayout::build(&model, &datasets, &hooks, &[]).expect("plain layout");
    let g_orig = [2.5, -1.5, 4.0];
    let mut g_u = [0.0; 3];
    plain.apply_chain_rule_grad(&g_orig, &mut g_u, &[1.0, 2.0, 3.0]);
    assert_eq!(g_u, g_orig);

    // Single-parent chain: p1 >= p0 + 1.0, p2 >= p1 + 2.0.
    let chain = [
        RelationalConstraint { lhs_param: "p1".to_owned(), rhs_param: "p0".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 1.0 },
        RelationalConstraint { lhs_param: "p2".to_owned(), rhs_param: "p1".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 2.0 },
    ];
    let chain_layout = ParameterLayout::build_with_constraints(&model, &datasets, &hooks, &[], &chain).expect("chain layout");
    let u = [1.5, 1.25, 2.75];
    let theta_orig = chain_layout.u_to_theta(&u);
    let mut g_u_chain = [0.0; 3];
    chain_layout.apply_chain_rule_grad(&g_orig, &mut g_u_chain, &theta_orig);

    // Analytical: g_u[2] = g2, g_u[1] = g1 + g2, g_u[0] = g0 + g1 + g2.
    assert!((g_u_chain[2] - g_orig[2]).abs() < 1e-12);
    assert!((g_u_chain[1] - (g_orig[1] + g_orig[2])).abs() < 1e-12);
    assert!((g_u_chain[0] - (g_orig[0] + g_orig[1] + g_orig[2])).abs() < 1e-12);

    // Cross-check against central finite differences of phi(u) = dot(g_orig, u_to_theta(u)).
    let h = 1e-6_f64;
    for j in 0..3 {
        let mut up = u;
        let mut um = u;
        up[j] += h;
        um[j] -= h;
        let tp = chain_layout.u_to_theta(&up);
        let tm = chain_layout.u_to_theta(&um);
        let phi_p: f64 = g_orig.iter().zip(tp.iter()).map(|(a, b)| a * b).sum();
        let phi_m: f64 = g_orig.iter().zip(tm.iter()).map(|(a, b)| a * b).sum();
        let fd = (phi_p - phi_m) / (2.0 * h);
        assert!((g_u_chain[j] - fd).abs() < 1e-7 * g_u_chain[j].abs().max(1.0), "slot {j}: grad={} fd={fd}", g_u_chain[j]);
    }

    // Multi-parent join: p2 >= p0 + 1.0 AND p2 >= p1 + 2.0.
    let join = [
        RelationalConstraint { lhs_param: "p2".to_owned(), rhs_param: "p0".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 1.0 },
        RelationalConstraint { lhs_param: "p2".to_owned(), rhs_param: "p1".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 2.0 },
    ];
    let join_layout = ParameterLayout::build_with_constraints(&model, &datasets, &hooks, &[], &join).expect("join layout");

    // Case 1: p0 + 1.0 = 11.0 > p1 + 2.0 = 4.0 -> active parent is p0.
    let mut g_join_a = [0.0; 3];
    join_layout.apply_chain_rule_grad(&g_orig, &mut g_join_a, &[10.0, 2.0, 15.0]);
    assert!((g_join_a[0] - (g_orig[0] + g_orig[2])).abs() < 1e-12);
    assert!((g_join_a[1] - g_orig[1]).abs() < 1e-12);
    assert!((g_join_a[2] - g_orig[2]).abs() < 1e-12);

    // Case 2: p1 + 2.0 = 12.0 > p0 + 1.0 = 3.0 -> active parent is p1.
    let mut g_join_b = [0.0; 3];
    join_layout.apply_chain_rule_grad(&g_orig, &mut g_join_b, &[2.0, 10.0, 15.0]);
    assert!((g_join_b[0] - g_orig[0]).abs() < 1e-12);
    assert!((g_join_b[1] - (g_orig[1] + g_orig[2])).abs() < 1e-12);
    assert!((g_join_b[2] - g_orig[2]).abs() < 1e-12);
}

#[test]
fn relational_bound_hits_detects_active_gap_bounds() {
    let model = ThreeParamModel;
    let datasets = sample_datasets();
    let hooks = HookContext::default();

    let plain = ParameterLayout::build(&model, &datasets, &hooks, &[]).expect("plain layout");
    assert_eq!(plain.relational_bound_hits(&[0.0, 0.0, 0.0]), vec![false, false, false]);

    let rel =
        [RelationalConstraint { lhs_param: "p1".to_owned(), rhs_param: "p0".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 2.0 }];
    let rel_layout = ParameterLayout::build_with_constraints(&model, &datasets, &hooks, &[], &rel).expect("rel layout");
    let ub = rel_layout.u_bounds();
    let lb1 = ub[1].0.expect("relational gap lower bound");

    assert_eq!(rel_layout.relational_bound_hits(&[1.0, lb1, 3.0]), vec![false, true, false]);
    assert_eq!(rel_layout.relational_bound_hits(&[1.0, lb1 + 1.0, 3.0]), vec![false, false, false]);
}

#[test]
fn uses_shared_global_detects_shared_scope() {
    assert!(!uses_shared_global(&[]));
    let local_only = [
        ParameterRule { name: "p0".to_owned(), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: None },
        ParameterRule { name: "p1".to_owned(), scope: ParameterScope::Constant(1.0), initial_override: None, lower_bound: None, upper_bound: None },
    ];
    assert!(!uses_shared_global(&local_only));

    let with_shared = [
        ParameterRule { name: "p0".to_owned(), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: None },
        ParameterRule { name: "p1".to_owned(), scope: ParameterScope::SharedGlobal, initial_override: None, lower_bound: None, upper_bound: None },
    ];
    assert!(uses_shared_global(&with_shared));
}

#[test]
fn reset_observations_unweighted_restores_weights_and_validates_explicit_weights() {
    let mut pt_exp = DataPoint::xy(1.0, 5.0);
    pt_exp.explicit_weight = Some(9.0);
    let mut obs = vec![
        ObsRecord { point: DataPoint::xy(0.0, 2.0), ds_local_idx: 0, sqrt_weight: 10.0, rep_n: 4, ss_within: 75.0, raw_ss_within: 3.0 },
        ObsRecord { point: pt_exp, ds_local_idx: 0, sqrt_weight: 0.5, rep_n: 4, ss_within: 1.0, raw_ss_within: 2.5 },
    ];
    reset_observations_unweighted(&mut obs).expect("reset ok");
    assert!((obs[0].sqrt_weight - 2.0).abs() < 1e-12);
    assert!((obs[0].ss_within - 3.0).abs() < 1e-12);
    assert_eq!(obs[0].rep_n, 4);
    assert!((obs[0].raw_ss_within - 3.0).abs() < 1e-12);

    assert!((obs[1].sqrt_weight - 6.0).abs() < 1e-12);
    assert!((obs[1].ss_within - 22.5).abs() < 1e-12);

    for bad_w in [0.0, -2.0, f64::NAN, f64::INFINITY] {
        let mut bad_pt = DataPoint::xy(0.0, 1.0);
        bad_pt.explicit_weight = Some(bad_w);
        let mut bad_obs = vec![ObsRecord { point: bad_pt, ds_local_idx: 0, sqrt_weight: 1.0, rep_n: 1, ss_within: 0.0, raw_ss_within: 0.0 }];
        assert!(matches!(reset_observations_unweighted(&mut bad_obs), Err(FitError::ImpossibleWeights { .. })));
    }
}

#[test]
fn is_hard_fit_abort_classifies_abort_vs_recoverable_errors() {
    assert!(is_hard_fit_abort(&FitError::Cancelled));
    assert!(is_hard_fit_abort(&FitError::ExplicitVmBudgetExceeded { limit: 100 }));
    assert!(is_hard_fit_abort(&FitError::OdeIntegrationFailed { reason: "budget".to_owned() }));
    assert!(is_hard_fit_abort(&FitError::ImplicitSolveFailed { reason: "budget".to_owned() }));

    assert!(!is_hard_fit_abort(&FitError::EmptyInput));
    assert!(!is_hard_fit_abort(&FitError::ImpossibleWeights { reason: "zero".to_owned() }));
    assert!(!is_hard_fit_abort(&FitError::InvalidParameter { name: "a", reason: "bad".to_owned() }));
}

#[test]
fn obs_is_sweep_ordered_handles_global_and_per_dataset_filters() {
    assert!(obs_is_sweep_ordered(&[], None));
    let sorted = [make_obs(0, 1.0, 2.0, 1.0), make_obs(0, 2.0, 3.0, 1.0), make_obs(1, 0.5, 1.0, 1.0), make_obs(1, 1.5, 2.0, 1.0)];
    assert!(obs_is_sweep_ordered(&sorted, None));
    assert!(obs_is_sweep_ordered(&sorted, Some(0)));
    assert!(obs_is_sweep_ordered(&sorted, Some(1)));

    // Dataset 0 is out of X-order, dataset 1 is in order.
    let unsorted_ds0 = [make_obs(0, 3.0, 1.0, 1.0), make_obs(0, 1.0, 2.0, 1.0), make_obs(1, 0.5, 1.0, 1.0), make_obs(1, 2.5, 2.0, 1.0)];
    assert!(!obs_is_sweep_ordered(&unsorted_ds0, None));
    assert!(!obs_is_sweep_ordered(&unsorted_ds0, Some(0)));
    assert!(obs_is_sweep_ordered(&unsorted_ds0, Some(1)));

    // Dataset indices out of order globally, but each dataset alone is sorted.
    let swapped_ds = [make_obs(1, 1.0, 1.0, 1.0), make_obs(0, 1.0, 1.0, 1.0)];
    assert!(!obs_is_sweep_ordered(&swapped_ds, None));
    assert!(obs_is_sweep_ordered(&swapped_ds, Some(0)));
    assert!(obs_is_sweep_ordered(&swapped_ds, Some(1)));
}

#[test]
fn nanomolar_interior_parameters_do_not_trigger_false_bound_hits() {
    use curvebook_doc::{CiBound, ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp};
    use curvebook_fit_models::error::ParameterNote;
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use crate::diagnostics::CovarianceDiagnostics;
    use crate::solver::assembly::{ParamSummaryInputs, build_fitted_parameter_summaries};
    use crate::solver::results::InferenceAvailability;

    // HV-152: A strictly interior nanomolar parameter (5e-10) bounded below by 0.0 must not be
    // flagged `HitLowerBound`, whereas 0.0 itself must still be flagged.
    let model = get_builtin_model("straight_line").expect("straight_line");
    let ds = vec![DatasetSeries {
        data_set_index: 0,
        label: "A".to_owned(),
        points: vec![DataPoint::xy(1.0, 1.0), DataPoint::xy(2.0, 2.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let rules = vec![
        ParameterRule {
            name: "Slope".to_owned(),
            scope: ParameterScope::Local,
            initial_override: None,
            lower_bound: Some(0.0),
            upper_bound: Some(1.0),
        },
        ParameterRule {
            name: "YIntercept".to_owned(),
            scope: ParameterScope::Local,
            initial_override: None,
            lower_bound: Some(-1.0),
            upper_bound: Some(0.0),
        },
    ];
    let layout = ParameterLayout::build(model.as_ref(), &ds, &HookContext::default(), &rules).expect("layout");
    let cov = CovarianceDiagnostics {
        covariance_matrix: vec![vec![1e-20, 0.0], vec![0.0, 1e-20]],
        correlation_matrix: vec![vec![1.0, 0.0], vec![0.0, 1.0]],
        standard_errors: vec![1e-10, 1e-10],
        symmetric_ci_lower: vec![4e-10, -6e-10],
        symmetric_ci_upper: vec![6e-10, -4e-10],
        dependencies: vec![0.1, 0.1],
        numerical_rank: 2,
        ambiguous: false,
    };
    let profile_cis = vec![(CiBound::Finite(4e-10), CiBound::Finite(6e-10)); 2];
    let interior_theta = [5e-10, -5e-10];
    let summaries = build_fitted_parameter_summaries(
        &layout,
        &ParamSummaryInputs {
            theta: &interior_theta,
            cov: &cov,
            hougaard: &[0.0, 0.0],
            profile_cis: &profile_cis,
            unstable: &[false, false],
            rel_bound_hits: &[false, false],
            inference_availability: InferenceAvailability::Available,
            report_all: false,
        },
    );
    assert!(!summaries[0].notes.contains(&ParameterNote::HitLowerBound), "interior 5e-10 falsely flagged HitLowerBound");
    assert!(!summaries[1].notes.contains(&ParameterNote::HitUpperBound), "interior -5e-10 falsely flagged HitUpperBound");

    let at_zero = [0.0, 0.0];
    let zero_summaries = build_fitted_parameter_summaries(
        &layout,
        &ParamSummaryInputs {
            theta: &at_zero,
            cov: &cov,
            hougaard: &[0.0, 0.0],
            profile_cis: &profile_cis,
            unstable: &[false, false],
            rel_bound_hits: &[false, false],
            inference_availability: InferenceAvailability::Available,
            report_all: false,
        },
    );
    assert!(zero_summaries[0].notes.contains(&ParameterNote::HitLowerBound));
    assert!(zero_summaries[1].notes.contains(&ParameterNote::HitUpperBound));

    // Relational lower-bound gap `u >= 0.0` at 5e-10 is interior, while 0.0 is active.
    let rel_model = get_builtin_model("agonist_vs_response_4pl").expect("4pl");
    let rel_layout = ParameterLayout::build_with_options(
        rel_model.as_ref(),
        &ds,
        &HookContext::default(),
        &[],
        &[RelationalConstraint {
            lhs_param: "Top".to_owned(),
            op: RelationalConstraintOp::GreaterOrEqual,
            rhs_param: "Bottom".to_owned(),
            margin: 0.0,
        }],
        None,
    )
    .expect("rel layout");
    let top_slot = rel_layout.free_slots.iter().position(|s| s.name == "Top").expect("Top slot");
    let mut u_interior = vec![1.0; rel_layout.k_free()];
    u_interior[top_slot] = 5e-10;
    assert!(!rel_layout.relational_bound_hits(&u_interior)[top_slot]);
    u_interior[top_slot] = 0.0;
    assert!(rel_layout.relational_bound_hits(&u_interior)[top_slot]);
}

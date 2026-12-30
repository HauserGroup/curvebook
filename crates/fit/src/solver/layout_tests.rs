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

    // A strictly interior nanomolar parameter (5e-10) bounded below by 0.0 must not be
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
            exact_zero_var_slots: &[],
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
            exact_zero_var_slots: &[],
        },
    );
    assert!(zero_summaries[0].notes.contains(&ParameterNote::HitLowerBound));
    assert!(zero_summaries[1].notes.contains(&ParameterNote::HitUpperBound));

    // Per-slot exact_zero_var isolation: exact slot 0 must not inherit Ambiguous from global cov.ambiguous,
    // while noisy ambiguous slot 1 (non-finite SE, dependency <= 0.9999) must retain Ambiguous.
    let ambig_cov = CovarianceDiagnostics {
        standard_errors: vec![f64::NAN, f64::NAN],
        symmetric_ci_lower: vec![f64::NAN, f64::NAN],
        symmetric_ci_upper: vec![f64::NAN, f64::NAN],
        covariance_matrix: vec![vec![f64::NAN; 2]; 2],
        correlation_matrix: vec![vec![f64::NAN; 2]; 2],
        dependencies: vec![0.0, 0.0],
        numerical_rank: 0,
        ambiguous: true,
    };
    let isolated = build_fitted_parameter_summaries(
        &layout,
        &ParamSummaryInputs {
            theta: &interior_theta,
            cov: &ambig_cov,
            hougaard: &[f64::NAN, f64::NAN],
            profile_cis: &[(CiBound::Unavailable, CiBound::Unavailable), (CiBound::Open, CiBound::Open)],
            unstable: &[false, false],
            rel_bound_hits: &[false, false],
            inference_availability: InferenceAvailability::Available,
            report_all: false,
            exact_zero_var_slots: &[true, false],
        },
    );
    assert!(!isolated[0].notes.contains(&ParameterNote::Ambiguous));
    assert!(isolated[1].notes.contains(&ParameterNote::Ambiguous));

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

#[test]
fn case_distinct_parameter_rules_and_relational_constraints_do_not_collide() {
    use curvebook_doc::{ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp};
    use curvebook_fit_models::dsl::CompiledDslModel;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use crate::solver::{SolverConfig, fit_nonlinear};

    // Logistic growth with case-distinct parameters `K` (carrying capacity) and `k` (rate).
    let model =
        CompiledDslModel::compile("logistic_case_test", "Y = K*Y0/((K-Y0)*exp(-k*X)+Y0)\n# Inits: K=80, Y0=4, k=0.4").expect("compile logistic");
    let xs = [0.0_f64, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0];
    let ys: Vec<f64> = xs.iter().map(|&x| 100.0 * 5.0 / ((100.0 - 5.0) * (-0.5 * x).exp() + 5.0)).collect();
    let ds = vec![DatasetSeries {
        data_set_index: 0,
        label: "Growth".to_owned(),
        points: xs.iter().zip(ys.iter()).map(|(&x, &y)| DataPoint::xy(x, y)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let base_cfg = SolverConfig { compute_profile_ci: false, compute_bands: false, curve_overlay_segments: 0, ..SolverConfig::default() };

    // 1. Fixing lowercase `k = 0.5` must leave uppercase `K` free (~100).
    let cfg_fix_k = SolverConfig {
        parameter_rules: vec![ParameterRule {
            name: "k".to_owned(),
            scope: ParameterScope::Constant(0.5),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }],
        ..base_cfg.clone()
    };
    let fit_k = fit_nonlinear(&model, &ds, &HookContext::default(), &cfg_fix_k).expect("fit with k fixed");
    assert!(fit_k.fixed_constants.iter().any(|(n, v, _)| n == "k" && (*v - 0.5).abs() < 1e-12));
    assert!(!fit_k.fixed_constants.iter().any(|(n, _, _)| n == "K"));
    let p_cap_k = fit_k.parameters.iter().find(|p| p.name == "K").expect("K must remain free");
    assert!((p_cap_k.estimate - 100.0).abs() < 1e-3, "expected K ~ 100, got {}", p_cap_k.estimate);

    // 2. Fixing uppercase `K = 100` must leave lowercase `k` free (~0.5).
    let cfg_fix_cap_k = SolverConfig {
        parameter_rules: vec![ParameterRule {
            name: "K".to_owned(),
            scope: ParameterScope::Constant(100.0),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }],
        ..base_cfg.clone()
    };
    let fit_cap_k = fit_nonlinear(&model, &ds, &HookContext::default(), &cfg_fix_cap_k).expect("fit with K fixed");
    assert!(fit_cap_k.fixed_constants.iter().any(|(n, v, _)| n == "K" && (*v - 100.0).abs() < 1e-12));
    let p_rate_k = fit_cap_k.parameters.iter().find(|p| p.name == "k").expect("k must remain free");
    assert!((p_rate_k.estimate - 0.5).abs() < 1e-4, "expected k ~ 0.5, got {}", p_rate_k.estimate);

    // 3. Simultaneous rules for `K` and `k` must NOT be rejected as duplicates.
    let cfg_both = SolverConfig {
        parameter_rules: vec![
            ParameterRule {
                name: "K".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(90.0),
                lower_bound: Some(50.0),
                upper_bound: Some(200.0),
            },
            ParameterRule {
                name: "k".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(0.45),
                lower_bound: Some(0.1),
                upper_bound: Some(2.0),
            },
        ],
        ..base_cfg.clone()
    };
    let fit_both = fit_nonlinear(&model, &ds, &HookContext::default(), &cfg_both).expect("both K and k rules allowed");
    let both_cap_k = fit_both.parameters.iter().find(|p| p.name == "K").expect("K");
    let both_rate_k = fit_both.parameters.iter().find(|p| p.name == "k").expect("k");
    assert!((both_cap_k.estimate - 100.0).abs() < 1e-3);
    assert!((both_rate_k.estimate - 0.5).abs() < 1e-4);

    // 4. Relational constraint `Y0 > k` must target `k`, not `K`.
    let rel = [RelationalConstraint { lhs_param: "Y0".to_owned(), op: RelationalConstraintOp::GreaterThan, rhs_param: "k".to_owned(), margin: 0.0 }];
    let layout = ParameterLayout::build_with_constraints(&model, &ds, &HookContext::default(), &[], &rel).expect("Y0 > k layout");
    let y0_slot = layout.free_slots.iter().position(|s| s.name == "Y0").expect("Y0");
    let k_slot = layout.free_slots.iter().position(|s| s.name == "k").expect("k");
    assert_eq!(layout.rel_edges.len(), 1);
    assert_eq!(layout.rel_edges[0].high, y0_slot);
    assert_eq!(layout.rel_edges[0].low, k_slot);
}

#[test]
fn strict_relational_constraints_converge_at_picomolar_scales() {
    use curvebook_doc::{ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp};
    use curvebook_fit_models::dsl::CompiledDslModel;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use crate::solver::{SolverConfig, fit_nonlinear};

    let model = CompiledDslModel::compile("picomolar_rel", "Y = A*X + B*(1 - X)").expect("compile linear mix");
    let xs = [0.0, 0.25, 0.5, 0.75, 1.0];
    for scale in [1e-12_f64, 1e-13_f64] {
        let a_true = 1.002 * scale;
        let b_true = 1.502 * scale;
        let ds = vec![DatasetSeries {
            data_set_index: 0,
            label: "Pico".to_owned(),
            points: xs.iter().map(|&x| DataPoint::xy(x, a_true * x + b_true * (1.0 - x))).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        let cfg = SolverConfig {
            parameter_rules: vec![
                ParameterRule {
                    name: "A".to_owned(),
                    scope: ParameterScope::Local,
                    initial_override: Some(1.2 * scale),
                    lower_bound: Some(0.0),
                    upper_bound: Some(10.0 * scale),
                },
                ParameterRule {
                    name: "B".to_owned(),
                    scope: ParameterScope::Local,
                    initial_override: Some(1.1 * scale),
                    lower_bound: Some(0.0),
                    upper_bound: Some(10.0 * scale),
                },
            ],
            relational_constraints: vec![RelationalConstraint {
                lhs_param: "B".to_owned(),
                op: RelationalConstraintOp::GreaterThan,
                rhs_param: "A".to_owned(),
                margin: 0.0,
            }],
            compute_profile_ci: false,
            compute_bands: false,
            curve_overlay_segments: 0,
            ..SolverConfig::default()
        };
        let fit = fit_nonlinear(&model, &ds, &HookContext::default(), &cfg).expect("picomolar relational fit");
        let a_est = fit.parameters.iter().find(|p| p.name == "A").expect("A").estimate;
        let b_est = fit.parameters.iter().find(|p| p.name == "B").expect("B").estimate;
        assert!((a_est - a_true).abs() < 1e-5 * scale, "scale={scale:e} expected A={a_true:e}, got {a_est:e}");
        assert!((b_est - b_true).abs() < 1e-5 * scale, "scale={scale:e} expected B={b_true:e}, got {b_est:e}");
        assert!(b_est > a_est);
    }
}

#[test]
fn multi_dataset_polynomial_rout_retains_centered_solve_on_calendar_years() {
    use curvebook_doc::OutlierHandling;
    use curvebook_fit_models::error::FitStatus;
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use crate::solver::{SolverConfig, fit_nonlinear};

    let model = get_builtin_model("polynomial_2").expect("polynomial_2");
    let years: Vec<f64> = (2000..=2019).map(f64::from).collect();
    let ds = vec![
        DatasetSeries {
            data_set_index: 0,
            label: "SeriesA".to_owned(),
            points: years
                .iter()
                .enumerate()
                .map(|(i, &x)| {
                    let t = x - 2010.0;
                    let base = 10.0 + 0.5 * t + 0.08 * t * t;
                    let y = if i == 10 { base + 50.0 } else { base };
                    DataPoint::xy(x, y)
                })
                .collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
        DatasetSeries {
            data_set_index: 1,
            label: "SeriesB".to_owned(),
            points: years
                .iter()
                .map(|&x| {
                    let t = x - 2010.0;
                    DataPoint::xy(x, 20.0 - 0.3 * t + 0.12 * t * t)
                })
                .collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];

    for handling in [OutlierHandling::IdentifyAndCountOnly, OutlierHandling::Eliminate] {
        let cfg = SolverConfig {
            outlier_handling: handling,
            compute_profile_ci: false,
            compute_bands: false,
            curve_overlay_segments: 0,
            ..SolverConfig::default()
        };
        let fit = fit_nonlinear(model.as_ref(), &ds, &HookContext::default(), &cfg).expect("multi-ds poly2 ROUT fit");
        assert_eq!(fit.status, FitStatus::Converged, "handling={handling:?} status={:?}", fit.status);
        for d in &fit.datasets {
            assert_eq!(d.status, FitStatus::Converged, "handling={handling:?} ds={} status={:?}", d.label, d.status);
            assert!(!d.ambiguous, "handling={handling:?} ds={} unexpectedly ambiguous", d.label);
        }
        for p in &fit.parameters {
            assert!(p.dependency < 0.99, "handling={handling:?} param {} dependency={}", p.name, p.dependency);
        }
    }
}

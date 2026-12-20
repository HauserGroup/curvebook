use super::*;
use crate::solver::irls::{poisson_deviance, poisson_deviance_step_halving_reduced};
use crate::solver::layout::build_observations;
use crate::solver::lm::eval_residuals_with_domain_ordered;
use curvebook_doc::{ParameterRule, ParameterScope, WeightingScheme};
use curvebook_fit_models::types::{DataPoint, DatasetSeries, EquationCategory};

/// Two-dataset exponential mean `mu = exp(a + b * x)` with per-dataset `a` and shared `b`,
/// used to verify contrast Poisson step-halving enforces `theta[slot_b] == theta[slot_a] + delta`
/// and respects `full_bounds[slot_b]` during deviance evaluation.
struct ExpLinearPoissonModel;

impl ParametricModel for ExpLinearPoissonModel {
    fn id(&self) -> &'static str {
        "test_exp_linear_poisson"
    }
    fn name(&self) -> &'static str {
        "Test exp linear Poisson"
    }
    fn category(&self) -> EquationCategory {
        EquationCategory::UserDefined
    }
    fn param_names(&self) -> &[String] {
        static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        NAMES.get_or_init(|| vec!["a".to_owned(), "b".to_owned()])
    }
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = *x.first()?;
        if params.len() < 2 {
            return None;
        }
        let eta = params[0] + params[1] * x0;
        let mu = eta.exp();
        (mu.is_finite() && mu > 0.0).then_some(mu)
    }
    fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
        vec![1.0, 0.1]
    }
}

#[test]
fn contrast_poisson_step_halving_enforces_delta_and_slot_b_bounds_before_deviance() {
    let model = ExpLinearPoissonModel;
    let ds_a = DatasetSeries {
        data_set_index: 0,
        label: "A".to_owned(),
        points: vec![DataPoint::xy(0.0, 4.0), DataPoint::xy(1.0, 6.0), DataPoint::xy(2.0, 9.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let ds_b = DatasetSeries {
        data_set_index: 1,
        label: "B".to_owned(),
        points: vec![DataPoint::xy(0.0, 12.0), DataPoint::xy(1.0, 18.0), DataPoint::xy(2.0, 27.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let rules = vec![
        ParameterRule { name: "a".to_owned(), scope: ParameterScope::Local, initial_override: None, lower_bound: Some(0.0), upper_bound: Some(2.5) },
        ParameterRule {
            name: "b".to_owned(),
            scope: ParameterScope::SharedGlobal,
            initial_override: None,
            lower_bound: Some(-2.0),
            upper_bound: Some(2.0),
        },
    ];
    let datasets = [ds_a, ds_b];
    let hooks = HookContext::default();
    let layout = ParameterLayout::build(&model, &datasets, &hooks, &rules).expect("layout");
    let obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");
    let full_bounds = layout.bounds();
    // Free slots: slot 0 = a_0, slot 1 = a_1, slot 2 = shared b.
    let slot_a = 0;
    let slot_b = 1;
    let delta = 1.0_f64;
    let reduced_indices = vec![0_usize, 2_usize];
    let pos_a = 0_usize;
    let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta).expect("sub_bounds");
    // Induced upper bound on slot_a must be 2.5 - 1.0 = 1.5 so slot_b = slot_a + 1.0 <= 2.5.
    assert_eq!(sub_bounds[pos_a].1, Some(1.5));

    // Start feasible at a_0 = 0.2, a_1 = 1.2, b = 0.0, and overshoot trial past a_0's induced bound (trial a_0 = 2.4).
    let curr_theta = vec![0.2, 1.2, 0.0];
    let (_, curr_yh, _) = eval_residuals_with_domain_ordered(&model, &layout, &obs, &curr_theta, true, None, None).expect("curr eval");
    let curr_dev = poisson_deviance(&obs, &curr_yh).expect("curr dev");
    let curr_sub = vec![0.2, 0.0];
    let trial_sub = vec![2.4, 0.4];

    use crate::solver::irls::PoissonStepHalvingSpec;
    let step_spec = PoissonStepHalvingSpec {
        curr_theta: &curr_theta,
        curr_sub: &curr_sub,
        trial_sub: &trial_sub,
        sub_bounds: &sub_bounds,
        curr_dev,
        sweep_order: None,
        rel_layout: None,
    };
    let hit = poisson_deviance_step_halving_reduced(SolverEvalCtx::new(&model, &layout, &obs, None), &step_spec, |sub, w| {
        for (&orig, &v) in reduced_indices.iter().zip(sub.iter()) {
            w[orig] = v;
        }
        w[slot_b] = w[slot_a] + delta;
    })
    .expect("step halving hit");

    assert!((hit.theta[slot_b] - (hit.theta[slot_a] + delta)).abs() <= 1e-12, "theta={:?}", hit.theta);
    assert!(hit.theta[slot_b] <= 2.5 + 1e-12, "slot_b violated upper bound: {:?}", hit.theta);
    let (_, recomputed_yh, _) = eval_residuals_with_domain_ordered(&model, &layout, &obs, &hit.theta, true, None, None).expect("recompute");
    let recomputed_dev = poisson_deviance(&obs, &recomputed_yh).expect("recomputed dev");
    assert!(
        (hit.deviance - recomputed_dev).abs() <= 1e-12,
        "returned deviance {} does not match deviance at hit.theta {}",
        hit.deviance,
        recomputed_dev
    );

    // Also exercise the full contrast Poisson profile subproblem end-to-end with tight upper bound on slot_b.
    let target = ContrastTarget { slot_a, slot_b, delta, extra_fixed: &[] };
    let step =
        solve_contrast_profile_subproblem_poisson(SolverEvalCtx::new(&model, &layout, &obs, None), &curr_theta, &target, 0.0).expect("profile step");
    assert!((step.theta[slot_b] - (step.theta[slot_a] + delta)).abs() <= 1e-12, "step.theta={:?}", step.theta);
    assert!(step.theta[slot_b] <= 2.5 + 1e-12, "step slot_b violated upper bound: {:?}", step.theta);
}

#[test]
fn separable_block_contrast_profile_matches_full_objective_on_four_curves() {
    let model = curvebook_fit_models::library::get_builtin_model("straight_line").expect("straight_line model");
    let make_ds = |idx: usize, slope: f64, intercept: f64| DatasetSeries {
        data_set_index: idx,
        label: format!("Curve {idx}"),
        points: (0..8)
            .map(|i| {
                let x = i as f64;
                let noise = if i % 2 == 0 { 0.12 } else { -0.11 };
                DataPoint::xy(x, intercept + slope * x + noise)
            })
            .collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let datasets = vec![make_ds(0, 1.5, 2.0), make_ds(1, 2.3, 1.0), make_ds(2, 0.8, 3.5), make_ds(3, 3.1, -0.5)];
    let hooks = HookContext::default();
    let config = SolverConfig {
        compute_profile_ci: false,
        compute_hougaard: false,
        compute_bands: false,
        curve_overlay_segments: 0,
        ..SolverConfig::default()
    };
    let spec =
        CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, adjustment: CurveContrastAdjustment::Holm, prefer_profile_ci: true };
    let report = compute_curve_parameter_contrasts(model.as_ref(), &datasets, &hooks, &config, &spec, None).expect("contrasts");
    assert!(!report.has_shared_nuisance_parameters);
    assert_eq!(report.curve_count, 4);
    assert_eq!(report.contrasts.len(), 12);
    for entry in &report.contrasts {
        assert_eq!(entry.ci_method, ContrastCiMethod::ProfileLikelihood);
        assert!(matches!(entry.ci_lower, CiBound::Finite(_)));
        assert!(matches!(entry.ci_upper, CiBound::Finite(_)));
        assert!(entry.p_value_unadjusted.is_some_and(|p| p.is_finite() && (0.0..=1.0).contains(&p)));
    }
}

#[test]
fn contrast_report_ci_method_counts_and_is_potency_parameter() {
    let make_entry = |ci_method: ContrastCiMethod| ParameterContrastEntry {
        parameter_name: "LogEC50".to_owned(),
        dataset_a_index: 0,
        dataset_a_label: "A".to_owned(),
        dataset_b_index: 1,
        dataset_b_label: "B".to_owned(),
        estimate_a: -6.0,
        estimate_b: -5.5,
        difference: 0.5,
        se_joint: Some(0.1),
        ci_lower: CiBound::Finite(0.3),
        ci_upper: CiBound::Finite(0.7),
        ci_method,
        ci_fallback_reason: None,
        p_value_unadjusted: Some(0.01),
        p_value_adjusted: Some(0.01),
        fold_change_ratio: None,
        fold_change_ci_lower: None,
        fold_change_ci_upper: None,
        non_parallel_warning: None,
    };

    let mut report = CurveParameterContrastReport {
        family: CurveContrastFamily::AllPairs,
        adjustment: CurveContrastAdjustment::Holm,
        requested_profile_ci: true,
        confidence_level: 0.95,
        joint_df: 12,
        curve_count: 3,
        family_size_per_parameter: 3,
        total_contrasts: 0,
        has_shared_nuisance_parameters: false,
        contrasted_parameters: vec!["LogEC50".to_owned()],
        contrasts: Vec::new(),
        warnings: Vec::new(),
    };
    assert_eq!(report.ci_method_counts(), (0, 0, 0));

    report.contrasts = vec![
        make_entry(ContrastCiMethod::ProfileLikelihood),
        make_entry(ContrastCiMethod::JointCovarianceWald),
        make_entry(ContrastCiMethod::JointCovarianceWald),
        make_entry(ContrastCiMethod::Omitted),
        make_entry(ContrastCiMethod::Omitted),
        make_entry(ContrastCiMethod::Omitted),
    ];
    assert_eq!(report.ci_method_counts(), (1, 2, 3));

    for name in [
        "LogEC50",
        "LogIC50",
        "LogECF",
        "LogAbsIC50",
        "LogKd",
        "LogKi",
        "LogKa",
        "LogTau",
        "EC50",
        "  ec50_high ",
        "IC50",
        "ECF",
        "AbsIC50",
        "pEC50",
        "pIC50",
        "Kd",
        "Ki",
    ] {
        assert!(is_potency_parameter(name), "expected potency parameter: {name}");
    }
    for name in ["Top", "Bottom", "HillSlope", "Vmax", "Km", "Kd2", "Ki_app", "Span"] {
        assert!(!is_potency_parameter(name), "unexpected potency parameter: {name}");
    }
}

#[test]
fn nanomolar_contrast_profile_ci_stays_finite_and_respects_cancellation() {
    use std::sync::atomic::AtomicBool;

    // HV-151: on nanomolar-scale Y (SS ~ 1e-20), profile-likelihood contrast CI must remain
    // Finite (not falsely Open/Wald fallback due to `.max(1.0)` floors), and cancellation must abort.
    let model = curvebook_fit_models::library::get_builtin_model("straight_line").expect("straight_line");
    let scale = 1e-9_f64;
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let noise = [0.02, -0.015, 0.01, -0.025, 0.02, -0.01];
    let ds0 = DatasetSeries {
        data_set_index: 0,
        label: "Control".to_owned(),
        points: xs.iter().zip(noise).map(|(&x, e)| DataPoint::xy(x, (1.0 + 2.0 * x + e) * scale)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let ds1 = DatasetSeries {
        data_set_index: 1,
        label: "Treated".to_owned(),
        points: xs.iter().zip(noise).map(|(&x, e)| DataPoint::xy(x, (1.0 + 3.5 * x - e) * scale)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let config = SolverConfig { compute_profile_ci: false, compute_bands: false, ..SolverConfig::default() };
    let spec =
        CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, adjustment: CurveContrastAdjustment::Holm, prefer_profile_ci: true };
    let report = compute_curve_parameter_contrasts(model.as_ref(), &[ds0.clone(), ds1.clone()], &HookContext::default(), &config, &spec, None)
        .expect("nanomolar contrasts");
    assert!(!report.contrasts.is_empty());
    for c in &report.contrasts {
        assert_eq!(c.ci_method, ContrastCiMethod::ProfileLikelihood, "fallback={:?}", c.ci_fallback_reason);
        assert!(matches!((c.ci_lower, c.ci_upper), (CiBound::Finite(lo), CiBound::Finite(hi)) if lo < c.difference && c.difference < hi));
    }

    let cancelled = AtomicBool::new(true);
    let err =
        compute_curve_parameter_contrasts_cancellable(model.as_ref(), &[ds0, ds1], &HookContext::default(), &config, &spec, None, Some(&cancelled))
            .unwrap_err();
    assert!(matches!(err, FitError::Cancelled));
}

use super::profile::{ContrastTarget, induced_contrast_bounds, solve_contrast_profile_subproblem_poisson};
use super::ratio::compute_fieller_positive_ratio;
use super::*;
use crate::solver::irls::{poisson_deviance, poisson_deviance_step_halving_reduced};
use crate::solver::layout::build_observations;
use crate::solver::lm::eval_residuals_with_domain_ordered;
use curvebook_doc::{ParameterRule, ParameterScope, PotencyRatioDirection, WeightingScheme};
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

/// Synthetic `pEC50` 4PL dose-response model `Y = Bottom + (Top - Bottom) / (1 + 10^((-pEC50 - X) * HillSlope))`
/// for verifying negative-log concentration (`NegLog10Concentration`) sign correctness.
struct Pec50FourPlModel;

impl ParametricModel for Pec50FourPlModel {
    fn id(&self) -> &'static str {
        "test_pec50_4pl"
    }
    fn name(&self) -> &'static str {
        "Test pEC50 4PL"
    }
    fn category(&self) -> EquationCategory {
        EquationCategory::UserDefined
    }
    fn param_names(&self) -> &[String] {
        static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        NAMES.get_or_init(|| vec!["Bottom".to_owned(), "Top".to_owned(), "pEC50".to_owned(), "HillSlope".to_owned()])
    }
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = *x.first()?;
        if params.len() < 4 {
            return None;
        }
        let exp_arg = (-params[2] - x0) * params[3];
        let denom = 1.0 + 10.0_f64.powf(exp_arg);
        let y = params[0] + (params[1] - params[0]) / denom;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
        vec![0.0, 100.0, 7.0, 1.0]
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
    let slot_a = 0;
    let slot_b = 1;
    let delta = 1.0_f64;
    let reduced_indices = vec![0_usize, 2_usize];
    let pos_a = 0_usize;
    let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta).expect("sub_bounds");
    assert_eq!(sub_bounds[pos_a].1, Some(1.5));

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
    assert!((hit.deviance - recomputed_dev).abs() <= 1e-12);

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
    let spec = CurveParameterContrastSpec::default();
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
fn contrast_report_ci_method_counts_and_potency_classification() {
    let make_entry = |ci_method: ContrastCiMethod, ratio_ci_method: Option<ContrastCiMethod>| ParameterContrastEntry {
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
        potency_scale: Some(PotencyScaleKind::Log10Concentration),
        relative_potency: Some(10.0_f64.powf(-0.5)),
        relative_potency_ci_lower: Some(CiBound::Finite(10.0_f64.powf(-0.7))),
        relative_potency_ci_upper: Some(CiBound::Finite(10.0_f64.powf(-0.3))),
        fold_change_ratio: Some(10.0_f64.powf(0.5)),
        fold_change_ci_lower: Some(CiBound::Finite(10.0_f64.powf(0.3))),
        fold_change_ci_upper: Some(CiBound::Finite(10.0_f64.powf(0.7))),
        ratio_ci_method,
        ratio_ci_note: None,
        fieller_g: None,
        non_parallel_warning: None,
        asymptote_mismatch_warning: None,
    };

    let mut report = CurveParameterContrastReport {
        family: CurveContrastFamily::AllPairs,
        adjustment: CurveContrastAdjustment::Holm,
        requested_profile_ci: true,
        potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
        include_parallelism_test: true,
        confidence_level: 0.95,
        joint_df: 12,
        curve_count: 3,
        family_size_per_parameter: 3,
        total_contrasts: 0,
        has_shared_nuisance_parameters: false,
        slope_shared_by_constraint: false,
        parallelism_f_test: None,
        contrasted_parameters: vec!["LogEC50".to_owned()],
        contrasts: Vec::new(),
        warnings: Vec::new(),
    };
    assert_eq!(report.ci_method_counts(), (0, 0, 0));
    assert_eq!(report.ratio_ci_method_counts(), (0, 0, 0, 0));

    report.contrasts = vec![
        make_entry(ContrastCiMethod::ProfileLikelihood, Some(ContrastCiMethod::ProfileLikelihood)),
        make_entry(ContrastCiMethod::JointCovarianceWald, Some(ContrastCiMethod::Fieller)),
        make_entry(ContrastCiMethod::JointCovarianceWald, Some(ContrastCiMethod::JointCovarianceWald)),
        make_entry(ContrastCiMethod::Omitted, Some(ContrastCiMethod::Omitted)),
        make_entry(ContrastCiMethod::Omitted, Some(ContrastCiMethod::Omitted)),
        make_entry(ContrastCiMethod::Omitted, Some(ContrastCiMethod::Omitted)),
    ];
    assert_eq!(report.ci_method_counts(), (1, 2, 3));
    assert_eq!(report.ratio_ci_method_counts(), (1, 1, 1, 3));

    for name in ["LogEC50", "LogIC50", "LogECF", "LogAbsIC50", "LogKd", "LogKi", "LogKa", "LogTau"] {
        assert_eq!(classify_potency_parameter(name), Some(PotencyScaleKind::Log10Concentration), "{name}");
    }
    for name in ["pEC50", "pIC50", "pKd", "pKi", "pA2"] {
        assert_eq!(classify_potency_parameter(name), Some(PotencyScaleKind::NegLog10Concentration), "{name}");
    }
    for name in ["EC50", "  ec50_high ", "IC50", "ECF", "AbsIC50", "Kd", "Ki"] {
        assert_eq!(classify_potency_parameter(name), Some(PotencyScaleKind::LinearConcentration), "{name}");
    }
    for name in ["Top", "Bottom", "HillSlope", "Vmax", "Km", "Kd2", "Ki_app", "Span"] {
        assert_eq!(classify_potency_parameter(name), None, "unexpected potency parameter: {name}");
    }
}

#[test]
fn linear_ec50_and_logec50_profile_potency_ratios_are_parameterization_invariant() {
    let xs_log = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let xs_lin: Vec<f64> = xs_log.iter().map(|&lx| 10.0_f64.powf(lx)).collect();
    let y_a = [5.2, 6.8, 11.4, 23.1, 46.5, 72.8, 88.2, 95.4, 98.1, 99.3];
    let y_b = [4.9, 5.4, 7.1, 12.6, 26.4, 51.8, 76.9, 90.3, 96.2, 98.7];

    let mk = |idx: usize, label: &str, xs: &[f64], ys: &[f64]| DatasetSeries {
        data_set_index: idx,
        label: label.to_owned(),
        points: xs.iter().zip(ys.iter()).map(|(&x, &y)| DataPoint::xy(x, y)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let shared = |name: &str| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    };
    let cfg = SolverConfig { parameter_rules: vec![shared("Bottom"), shared("Top"), shared("HillSlope")], ..SolverConfig::default() };

    let log_model = curvebook_fit_models::library::get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let lin_model = curvebook_fit_models::library::get_builtin_model("agonist_vs_response_4pl").unwrap();

    let log_rep = compute_curve_parameter_contrasts(
        log_model.as_ref(),
        &[mk(0, "Control", &xs_log, &y_a), mk(1, "Drug B", &xs_log, &y_b)],
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .expect("log contrasts");

    let lin_rep = compute_curve_parameter_contrasts(
        lin_model.as_ref(),
        &[mk(0, "Control", &xs_lin, &y_a), mk(1, "Drug B", &xs_lin, &y_b)],
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["EC50".to_owned()]),
    )
    .expect("linear contrasts");

    let c_log = &log_rep.contrasts[0];
    let c_lin = &lin_rep.contrasts[0];
    assert_eq!(c_log.potency_scale, Some(PotencyScaleKind::Log10Concentration));
    assert_eq!(c_lin.potency_scale, Some(PotencyScaleKind::LinearConcentration));
    assert_eq!(c_log.ratio_ci_method, Some(ContrastCiMethod::ProfileLikelihood));
    assert_eq!(c_lin.ratio_ci_method, Some(ContrastCiMethod::ProfileLikelihood));
    assert!(log_rep.slope_shared_by_constraint);
    assert!(lin_rep.slope_shared_by_constraint);

    let rel_err = |a: f64, b: f64| (a - b).abs() / a.abs().max(b.abs());
    assert!(rel_err(c_log.relative_potency.unwrap(), c_lin.relative_potency.unwrap()) < 1e-5);
    assert!(rel_err(c_log.fold_change_ratio.unwrap(), c_lin.fold_change_ratio.unwrap()) < 1e-5);

    let (CiBound::Finite(log_rp_lo), CiBound::Finite(log_rp_hi)) =
        (c_log.relative_potency_ci_lower.unwrap(), c_log.relative_potency_ci_upper.unwrap())
    else {
        panic!("expected finite log RP CI");
    };
    let (CiBound::Finite(lin_rp_lo), CiBound::Finite(lin_rp_hi)) =
        (c_lin.relative_potency_ci_lower.unwrap(), c_lin.relative_potency_ci_upper.unwrap())
    else {
        panic!("expected finite linear RP CI");
    };
    assert!(rel_err(log_rp_lo, lin_rp_lo) < 1e-5, "rp_lo mismatch: log={log_rp_lo} lin={lin_rp_lo}");
    assert!(rel_err(log_rp_hi, lin_rp_hi) < 1e-5, "rp_hi mismatch: log={log_rp_hi} lin={lin_rp_hi}");

    // Fieller fallback when prefer_profile_ci = false
    let fieller_rep = compute_curve_parameter_contrasts(
        lin_model.as_ref(),
        &[mk(0, "Control", &xs_lin, &y_a), mk(1, "Drug B", &xs_lin, &y_b)],
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec { prefer_profile_ci: false, ..CurveParameterContrastSpec::default() },
        Some(&["EC50".to_owned()]),
    )
    .expect("fieller contrasts");
    let c_f = &fieller_rep.contrasts[0];
    assert_eq!(c_f.ratio_ci_method, Some(ContrastCiMethod::Fieller));
    assert!(c_f.fieller_g.is_some_and(|g| g > 0.0 && g < 1.0));
    assert!(matches!(c_f.relative_potency_ci_lower, Some(CiBound::Finite(v)) if v > 0.0));
    assert!(matches!(c_f.relative_potency_ci_upper, Some(CiBound::Finite(v)) if v > c_f.relative_potency.unwrap()));
}

#[test]
fn pec50_sign_convention_reports_higher_pec50_as_more_potent() {
    let model = Pec50FourPlModel;
    let xs = [-10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0];
    let noise = [0.4, -0.3, 0.5, -0.4, 0.3, -0.2, 0.4, -0.5, 0.2, -0.3, 0.1];
    let make_pts = |pec50: f64, sign: f64| -> Vec<DataPoint> {
        xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 5.0 + 95.0 / (1.0 + 10.0_f64.powf(-pec50 - x)) + sign * e)).collect()
    };
    let ds_a = DatasetSeries {
        data_set_index: 0,
        label: "Ref (pEC50=7)".to_owned(),
        points: make_pts(7.0, 1.0),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let ds_b = DatasetSeries {
        data_set_index: 1,
        label: "Potent (pEC50=8)".to_owned(),
        points: make_pts(8.0, -1.0),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let shared = |name: &str| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    };
    let cfg = SolverConfig { parameter_rules: vec![shared("Bottom"), shared("Top"), shared("HillSlope")], ..SolverConfig::default() };
    let rep = compute_curve_parameter_contrasts(
        &model,
        &[ds_a, ds_b],
        &HookContext::default(),
        &cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["pEC50".to_owned()]),
    )
    .expect("pEC50 contrasts");
    let c = &rep.contrasts[0];
    assert_eq!(c.potency_scale, Some(PotencyScaleKind::NegLog10Concentration));
    assert!((c.relative_potency.unwrap() - 10.0).abs() < 0.2, "expected RP ~ 10, got {:?}", c.relative_potency);
    assert!((c.fold_change_ratio.unwrap() - 0.1).abs() < 0.01, "expected FC ~ 0.1, got {:?}", c.fold_change_ratio);
    let (CiBound::Finite(rp_lo), CiBound::Finite(rp_hi)) = (c.relative_potency_ci_lower.unwrap(), c.relative_potency_ci_upper.unwrap()) else {
        panic!("expected finite RP CI");
    };
    assert!(rp_lo < c.relative_potency.unwrap() && c.relative_potency.unwrap() < rp_hi);
}

#[test]
fn fieller_unbounded_when_g_ge_one_and_asymptote_plus_parallelism_f_test() {
    // Fieller g >= 1 -> Open with explicit diagnostic note
    let unbounded = compute_fieller_positive_ratio(2.0, 1.0, 0.2, 0.6, 0.0, 2.0).expect("fieller result");
    assert!(unbounded.g >= 1.0);
    assert_eq!(unbounded.lower, CiBound::Open);
    assert_eq!(unbounded.upper, CiBound::Open);
    assert!(unbounded.note.as_deref().is_some_and(|n| n.contains("g >= 1")));

    // Partial agonist vs full agonist (differing Top AND HillSlope) -> both warnings + parallelism F-test
    let xs = [-9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let noise = [0.6, -0.5, 0.7, -0.4, 0.5, -0.6, 0.4, -0.5, 0.6, -0.4, 0.3];
    let y_full: Vec<DataPoint> =
        xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 5.0 + 95.0 / (1.0 + 10.0_f64.powf((-7.0 - x) * 1.0)) + e)).collect();
    let y_partial: Vec<DataPoint> =
        xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 5.0 + 50.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 2.2)) - e)).collect();
    let ds = [
        DatasetSeries {
            data_set_index: 0,
            label: "Full".to_owned(),
            points: y_full,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
        DatasetSeries {
            data_set_index: 1,
            label: "Partial".to_owned(),
            points: y_partial,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];
    let model = curvebook_fit_models::library::get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let rep = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds,
        &HookContext::default(),
        &SolverConfig::default(),
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .expect("partial vs full");
    let c = &rep.contrasts[0];
    assert!(c.non_parallel_warning.is_some(), "expected HillSlope non-parallel warning");
    assert!(c.asymptote_mismatch_warning.is_some(), "expected Top asymptote mismatch warning");
    let pt = rep.parallelism_f_test.as_ref().expect("expected joint parallelism F-test");
    assert_eq!(pt.df_num, 1);
    assert!(pt.f_stat > 5.0 && pt.p_value < 0.05 && !pt.parallel_at_alpha);

    // Mixing PerDatasetConstant on curve 0 with free slopes on curves 1 & 2 must skip the joint
    // shared-slope F-test rather than un-fixing curve 0 and breaking strict nesting (Pitfall #19).
    let y_third: Vec<DataPoint> =
        xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 5.0 + 95.0 / (1.0 + 10.0_f64.powf((-7.5 - x) * 1.4)) + e)).collect();
    let ds3 = [
        ds[0].clone(),
        ds[1].clone(),
        DatasetSeries {
            data_set_index: 2,
            label: "Third".to_owned(),
            points: y_third,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];
    let mixed_cfg = SolverConfig {
        parameter_rules: vec![ParameterRule {
            name: "HillSlope".to_owned(),
            scope: ParameterScope::PerDatasetConstant(vec![(0, 1.0)]),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }],
        ..SolverConfig::default()
    };
    let rep_mixed = compute_curve_parameter_contrasts(
        model.as_ref(),
        &ds3,
        &HookContext::default(),
        &mixed_cfg,
        &CurveParameterContrastSpec::default(),
        Some(&["LogEC50".to_owned()]),
    )
    .expect("mixed per-dataset constant contrasts");
    assert!(rep_mixed.parallelism_f_test.is_none(), "mixed constant/free slope must withhold non-nested joint F-test");
}

#[test]
fn nanomolar_contrast_profile_ci_stays_finite_and_respects_cancellation() {
    use std::sync::atomic::AtomicBool;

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
    let spec = CurveParameterContrastSpec::default();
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

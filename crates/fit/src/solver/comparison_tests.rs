use super::*;
use curvebook_doc::IdentifiabilityMode;

#[test]
fn comparison_refit_config_strips_unused_extras_and_preserves_needed_diagnostics() {
    let base = SolverConfig {
        compute_profile_ci: true,
        compute_hougaard: true,
        compute_bands: true,
        compute_prediction_bands: true,
        curve_overlay_segments: 256,
        interpolate_unknowns: true,
        compute_homoscedasticity: true,
        compute_normality: true,
        compute_runs_test: true,
        compute_lack_of_fit: true,
        identifiability_mode: None,
        identify_unstable_parameters: false,
        ..SolverConfig::default()
    };

    let stripped = comparison_refit_config(&base, false, None);
    assert!(!stripped.compute_profile_ci);
    assert!(!stripped.compute_hougaard);
    assert!(!stripped.compute_bands);
    assert!(!stripped.compute_prediction_bands);
    assert_eq!(stripped.curve_overlay_segments, 0);
    assert!(!stripped.interpolate_unknowns);
    assert!(!stripped.compute_homoscedasticity);
    assert!(!stripped.compute_normality);
    assert!(!stripped.compute_runs_test);
    assert!(!stripped.compute_lack_of_fit);

    let with_ident = SolverConfig { identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters), ..base.clone() };
    let kept_prof = comparison_refit_config(&with_ident, false, None);
    assert!(kept_prof.compute_profile_ci);
    assert!(!kept_prof.compute_hougaard);

    let rules = FitFlagRules { min_normality_p: Some(0.05), min_runs_or_lof_p: Some(0.05), ..FitFlagRules::default() };
    let with_rules = comparison_refit_config(&base, true, Some(&rules));
    assert!(with_rules.compute_normality);
    assert!(with_rules.compute_runs_test);
    assert!(with_rules.compute_lack_of_fit);
    assert!(!with_rules.compute_homoscedasticity);
}

#[test]
fn refit_config_without_rout_clears_rout_and_filters_while_preserving_weighting() {
    let base = SolverConfig {
        method: FitMethod::RobustCauchy,
        weighting: WeightingScheme::RelativeSquare,
        outlier_handling: OutlierHandling::Eliminate,
        replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
        x_range_filter: Some((Some(0.0), Some(10.0))),
        y_range_filter: Some((Some(-1.0), Some(5.0))),
        max_iters: 123,
        ..SolverConfig::default()
    };
    let refit = refit_config_without_rout(&base);
    assert_eq!(refit.method, FitMethod::LeastSquares);
    assert_eq!(refit.outlier_handling, OutlierHandling::None);
    assert_eq!(refit.replicate_fit_mode, ReplicateFitMode::IndividualReplicates);
    assert_eq!(refit.x_range_filter, None);
    assert_eq!(refit.y_range_filter, None);
    assert_eq!(refit.weighting, WeightingScheme::RelativeSquare);
    assert_eq!(refit.max_iters, 123);
}

#[test]
fn is_constant_scope_and_is_fixed_parameter_for_model_cover_scopes_and_degenerate_bounds() {
    use curvebook_doc::HookSource;

    assert!(is_constant_scope(&ParameterScope::Constant(1.0)));
    assert!(is_constant_scope(&ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("Kd") })));
    assert!(is_constant_scope(&ParameterScope::PerDatasetConstant(vec![(0, 1.0)])));
    assert!(is_constant_scope(&ParameterScope::ColumnTitleConstant));
    assert!(!is_constant_scope(&ParameterScope::Local));
    assert!(!is_constant_scope(&ParameterScope::SharedGlobal));

    let rule = |name: &str, scope: ParameterScope, lb: Option<f64>, ub: Option<f64>| ParameterRule {
        name: name.to_owned(),
        scope,
        initial_override: None,
        lower_bound: lb,
        upper_bound: ub,
    };

    let names_top = ["Top".to_owned(), "Hill".to_owned()];

    // Explicit constant scope fixes parameter (case-insensitive when unique).
    let explicit_const = [rule("top", ParameterScope::Constant(100.0), None, None)];
    assert!(is_fixed_parameter_for_model(&names_top, "Top", 0, &explicit_const, &[], &[]));

    // Default constant scope fixes parameter unless overridden by explicit Local rule.
    let default_const = [rule("Top", ParameterScope::Constant(100.0), None, None)];
    assert!(is_fixed_parameter_for_model(&names_top, "Top", 0, &[], &default_const, &[]));
    let explicit_local = [rule("TOP", ParameterScope::Local, None, None)];
    assert!(!is_fixed_parameter_for_model(&names_top, "Top", 0, &explicit_local, &default_const, &[]));

    // Equal lower/upper bounds fix parameter whether from explicit, default rules, or default_bounds.
    let explicit_eq = [rule("Hill", ParameterScope::Local, Some(1.0), Some(1.0))];
    let explicit_open = [rule("Hill", ParameterScope::Local, Some(0.5), Some(2.0))];
    assert!(is_fixed_parameter_for_model(&names_top, "Hill", 0, &explicit_eq, &[], &[]));
    assert!(!is_fixed_parameter_for_model(&names_top, "Hill", 0, &explicit_open, &[], &[]));

    let default_eq = [rule("Hill", ParameterScope::Local, Some(1.0), Some(1.0))];
    assert!(is_fixed_parameter_for_model(&names_top, "Hill", 0, &[], &default_eq, &[]));

    assert!(is_fixed_parameter_for_model(&names_top, "Hill", 1, &[], &[], &[(None, None), (Some(2.0), Some(2.0))]));
    assert!(!is_fixed_parameter_for_model(&names_top, "Hill", 1, &[], &[], &[(None, None), (Some(1.0), Some(2.0))]));

    // Mixed bound sources: lower from explicit rule, upper from default_bounds.
    let explicit_lb = [rule("Hill", ParameterScope::Local, Some(3.0), None)];
    assert!(is_fixed_parameter_for_model(&names_top, "Hill", 0, &explicit_lb, &[], &[(None, Some(3.0))]));
}

#[test]
fn horizontal_line_model_grad_and_null_solver_config() {
    use curvebook_doc::{ConvergenceStrictness, WeightingSource};
    use curvebook_math::ConfidenceLevel;

    let model = HorizontalLineModel;
    let mut g = [0.0_f64];
    assert!(model.grad(&[2.5], &[4.0], 0, &mut g));
    assert_eq!(g[0], 1.0);
    let mut empty: [f64; 0] = [];
    assert!(!model.grad(&[2.5], &[4.0], 0, &mut empty));

    let conf99 = ConfidenceLevel::new(0.99).unwrap();
    let ls_base = SolverConfig {
        method: FitMethod::RobustCauchy,
        weighting: WeightingScheme::RelativeSquare,
        weighting_source: WeightingSource::PredictedY,
        parameter_rules: vec![ParameterRule {
            name: "Top".to_owned(),
            scope: ParameterScope::Constant(1.0),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }],
        confidence: conf99,
        max_iters: 77,
        compute_profile_ci: true,
        identify_unstable_parameters: true,
        identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters),
        compute_hougaard: true,
        compute_bands: true,
        compute_prediction_bands: true,
        curve_overlay_segments: 128,
        interpolate_unknowns: true,
        compute_runs_test: true,
        compute_lack_of_fit: true,
        compute_normality: true,
        compute_homoscedasticity: true,
        x_range_filter: Some((Some(1.0), Some(5.0))),
        y_range_filter: Some((Some(0.0), Some(10.0))),
        outlier_handling: OutlierHandling::Eliminate,
        replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
        convergence_strictness: ConvergenceStrictness::Strict,
        ..SolverConfig::default()
    };
    let ls_null = horizontal_null_solver_config(&ls_base);
    assert_eq!(ls_null.method, FitMethod::LeastSquares);
    assert_eq!(ls_null.weighting, WeightingScheme::RelativeSquare);
    assert_eq!(ls_null.weighting_source, WeightingSource::PredictedY);
    assert_eq!(ls_null.confidence, conf99);
    assert_eq!(ls_null.max_iters, 77);
    assert_eq!(ls_null.convergence_strictness, ConvergenceStrictness::Strict);
    assert!(ls_null.parameter_rules.is_empty());
    assert!(!ls_null.compute_profile_ci);
    assert!(!ls_null.identify_unstable_parameters);
    assert!(ls_null.identifiability_mode.is_none());
    assert!(!ls_null.compute_hougaard);
    assert!(!ls_null.compute_bands);
    assert!(!ls_null.compute_prediction_bands);
    assert_eq!(ls_null.curve_overlay_segments, 0);
    assert!(!ls_null.interpolate_unknowns);
    assert!(!ls_null.compute_runs_test);
    assert!(!ls_null.compute_lack_of_fit);
    assert!(!ls_null.compute_normality);
    assert!(!ls_null.compute_homoscedasticity);
    assert_eq!(ls_null.x_range_filter, None);
    assert_eq!(ls_null.y_range_filter, None);
    assert_eq!(ls_null.outlier_handling, OutlierHandling::None);
    assert_eq!(ls_null.replicate_fit_mode, ReplicateFitMode::IndividualReplicates);

    let poisson_base = SolverConfig { method: FitMethod::PoissonDeviance, weighting: WeightingScheme::RelativeSquare, ..ls_base };
    let poisson_null = horizontal_null_solver_config(&poisson_base);
    assert_eq!(poisson_null.method, FitMethod::PoissonDeviance);
    assert_eq!(poisson_null.weighting, WeightingScheme::None);
}

#[test]
fn small_scale_ss_horizontal_and_nested_order_are_scale_invariant() {
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use super::{HorizontalLineClassification, compare_vs_horizontal_line, ensure_nested_ss_order};
    use crate::solver::fit_nonlinear;

    // Nanomolar linear signal (|Y| ~ 1e-9, horizontal SS ~ 1e-17) must not be declared
    // indistinguishable from a horizontal line due to a `.max(1.0)` floor.
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys: Vec<f64> = xs.iter().map(|&x| (1.0 + 2.0 * x) * 1e-9).collect();
    let ds = vec![DatasetSeries {
        data_set_index: 0,
        label: "Nano".to_owned(),
        points: xs.iter().zip(ys.iter()).map(|(&x, &y)| DataPoint::xy(x, y)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let line = get_builtin_model("straight_line").expect("straight_line");
    let cfg = SolverConfig { compute_profile_ci: false, compute_bands: false, curve_overlay_segments: 0, ..SolverConfig::default() };
    let fit = fit_nonlinear(line.as_ref(), &ds, &HookContext::default(), &cfg).expect("nano fit");
    let horiz = compare_vs_horizontal_line(&fit, &ds, &HookContext::default(), &cfg).expect("horiz compare");
    assert_eq!(horiz.overall_classification, HorizontalLineClassification::DistinctFromHorizontalLine);
    assert!(horiz.per_dataset[0].p_value.is_some_and(|p| p < 1e-6), "expected significant p, got {:?}", horiz.per_dataset[0].p_value);

    // `ensure_nested_ss_order` must still reject a strictly worse complex fit at small SS.
    let mut null_fit = fit.clone();
    null_fit.df = 5;
    null_fit.weighted_ss = 1e-18;
    let mut worse_complex = fit;
    worse_complex.df = 4;
    worse_complex.weighted_ss = 2e-18;
    assert!(ensure_nested_ss_order(&null_fit, &worse_complex).is_err());
    worse_complex.weighted_ss = 0.5e-18;
    assert!(ensure_nested_ss_order(&null_fit, &worse_complex).is_ok());
}

#[test]
fn pooled_shared_horizontal_comparison_uses_nested_shared_mean_null() {
    use curvebook_doc::{ParameterRule, ParameterScope};
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use super::{HorizontalLineClassification, compare_vs_horizontal_line};
    use crate::solver::fit_nonlinear;

    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ds = vec![
        DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: xs.iter().map(|&x| DataPoint::xy(x, x)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
        DatasetSeries {
            data_set_index: 1,
            label: "B".to_owned(),
            points: xs.iter().map(|&x| DataPoint::xy(x, x + 4.0)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];
    let line = get_builtin_model("straight_line").expect("straight_line");
    let cfg = SolverConfig {
        parameter_rules: vec![
            ParameterRule {
                name: "Slope".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "YIntercept".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ],
        compute_profile_ci: false,
        compute_bands: false,
        curve_overlay_segments: 0,
        ..SolverConfig::default()
    };
    let fit = fit_nonlinear(line.as_ref(), &ds, &HookContext::default(), &cfg).expect("shared straight_line fit");
    let horiz = compare_vs_horizontal_line(&fit, &ds, &HookContext::default(), &cfg).expect("shared horizontal compare");
    assert_eq!(horiz.per_dataset.len(), 1);
    let diag = &horiz.per_dataset[0];
    assert_eq!(diag.classification, HorizontalLineClassification::DistinctFromHorizontalLine, "{diag:?}");
    assert!((diag.horizontal_mean - 5.5).abs() < 1e-9, "expected shared mean 5.5, got {}", diag.horizontal_mean);
    let f = diag.f_statistic.expect("expected nested F statistic");
    let p = diag.p_value.expect("expected nested P value");
    assert!((f - (35.0 / 4.8)).abs() < 1e-4, "expected F(1,10)=7.2917, got {f}");
    assert!((p - 0.022_296).abs() < 2e-4, "expected P~0.0223, got {p}");

    // Partially shared (shared Slope, per-dataset YIntercept) uses per-dataset horizontal means
    // and reports every dataset's mean in summary.
    let partial_cfg = SolverConfig {
        parameter_rules: vec![ParameterRule {
            name: "Slope".to_owned(),
            scope: ParameterScope::SharedGlobal,
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }],
        compute_profile_ci: false,
        compute_bands: false,
        curve_overlay_segments: 0,
        ..SolverConfig::default()
    };
    let partial_fit = fit_nonlinear(line.as_ref(), &ds, &HookContext::default(), &partial_cfg).expect("partial shared fit");
    let partial_horiz = compare_vs_horizontal_line(&partial_fit, &ds, &HookContext::default(), &partial_cfg).expect("partial horiz");
    let p_diag = &partial_horiz.per_dataset[0];
    assert_eq!(p_diag.classification, HorizontalLineClassification::DistinctFromHorizontalLine, "{p_diag:?}");
    assert!(
        p_diag.summary.contains("A = 3.5000") && p_diag.summary.contains("B = 7.5000"),
        "summary should list both dataset means: {}",
        p_diag.summary
    );
    assert!((p_diag.horizontal_mean - 5.5).abs() < 1e-9, "expected average of dataset means 5.5, got {}", p_diag.horizontal_mean);
}

#[test]
fn zero_df_horizontal_comparison_is_not_testable_and_never_claims_significance() {
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use super::{HorizontalLineClassification, compare_vs_horizontal_line};
    use crate::solver::fit_nonlinear;

    let ds_one = vec![DatasetSeries {
        data_set_index: 0,
        label: "TwoPts".to_owned(),
        points: vec![DataPoint::xy(1.0, 1.0), DataPoint::xy(2.0, 3.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let line = get_builtin_model("straight_line").expect("straight_line");
    let cfg = SolverConfig { compute_profile_ci: false, compute_bands: false, curve_overlay_segments: 0, ..SolverConfig::default() };
    let fit_one = fit_nonlinear(line.as_ref(), &ds_one, &HookContext::default(), &cfg).expect("2-point fit");
    let horiz_one = compare_vs_horizontal_line(&fit_one, &ds_one, &HookContext::default(), &cfg).expect("2-point horiz");
    assert_eq!(horiz_one.overall_classification, HorizontalLineClassification::NotTestable, "{horiz_one:?}");
    assert_eq!(horiz_one.per_dataset[0].classification, HorizontalLineClassification::NotTestable);
    assert!(horiz_one.per_dataset[0].p_value.is_none());
    assert!(horiz_one.per_dataset[0].delta_aicc.is_none());

    // Multi-dataset: one testable significant dataset + one 0-df dataset must NOT claim "All 2 datasets significantly outperform".
    let ds_two = vec![
        DatasetSeries {
            data_set_index: 0,
            label: "Full".to_owned(),
            points: (1..=6).map(|i| DataPoint::xy(f64::from(i), 2.0 * f64::from(i) + 0.1 * f64::from(i % 2))).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
        DatasetSeries {
            data_set_index: 1,
            label: "TwoPts".to_owned(),
            points: vec![DataPoint::xy(1.0, 1.0), DataPoint::xy(2.0, 3.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];
    let fit_two = fit_nonlinear(line.as_ref(), &ds_two, &HookContext::default(), &cfg).expect("2-ds fit");
    let horiz_two = compare_vs_horizontal_line(&fit_two, &ds_two, &HookContext::default(), &cfg).expect("2-ds horiz");
    assert_eq!(horiz_two.per_dataset[0].classification, HorizontalLineClassification::DistinctFromHorizontalLine);
    assert_eq!(horiz_two.per_dataset[1].classification, HorizontalLineClassification::NotTestable);
    assert_eq!(horiz_two.overall_classification, HorizontalLineClassification::NotTestable);
    assert!(!horiz_two.overall_summary.contains("All 2 datasets"), "unexpected summary: {}", horiz_two.overall_summary);
}

#[test]
fn constant_response_model_comparisons_and_4pl_span_suppress_spurious_inference() {
    use curvebook_doc::{CiBound, ModelComparisonSpec};
    use curvebook_fit_models::error::FitError;
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use super::{HorizontalLineClassification, ModelComparisonOutcome, compare_models, compare_vs_horizontal_line};
    use crate::solver::fit_nonlinear;

    let line = get_builtin_model("straight_line").unwrap();
    let poly2 = get_builtin_model("polynomial_2").unwrap();
    let four_pl = get_builtin_model("4pl").unwrap();
    let hooks = HookContext::default();
    let cfg = SolverConfig { compute_profile_ci: true, compute_hougaard: true, ..SolverConfig::default() };

    for val in [0.1_f64, 7.4] {
        let ds = [DatasetSeries {
            data_set_index: 0,
            label: "Const".to_owned(),
            points: (1..=8).map(|i| DataPoint::xy(f64::from(i), val)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        let fit_line = fit_nonlinear(line.as_ref(), &ds, &hooks, &cfg).unwrap();
        let fit_poly2 = fit_nonlinear(poly2.as_ref(), &ds, &hooks, &cfg).unwrap();
        assert!(fit_line.aic_c.is_none() && fit_poly2.aic_c.is_none());
        for p in fit_line.parameters.iter().chain(&fit_poly2.parameters) {
            assert_eq!((p.ci_lower, p.ci_upper), (CiBound::Unavailable, CiBound::Unavailable), "val={val} param={}", p.name);
        }

        let (_, f_out) = compare_models(
            &fit_poly2,
            line.as_ref(),
            &ds,
            &hooks,
            &cfg,
            &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "straight_line".to_owned() },
        )
        .unwrap();
        assert!(matches!(f_out, ModelComparisonOutcome::ExtraSumOfSquaresF(r) if r.f_stat == 0.0 && r.p_value == 1.0 && !r.preferred_complex_model));

        let (_, lrt_out) = compare_models(
            &fit_poly2,
            line.as_ref(),
            &ds,
            &hooks,
            &cfg,
            &ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "straight_line".to_owned() },
        )
        .unwrap();
        assert!(
            matches!(lrt_out, ModelComparisonOutcome::LikelihoodRatioTest(r) if r.lr_statistic == 0.0 && r.p_value == 1.0 && !r.preferred_complex_model)
        );

        let aicc_err = compare_models(
            &fit_poly2,
            line.as_ref(),
            &ds,
            &hooks,
            &cfg,
            &ModelComparisonSpec::Aicc { alternative_equation_id: "straight_line".to_owned() },
        )
        .unwrap_err();
        assert!(matches!(aicc_err, FitError::InvalidParameter { name: "comparison", .. }));

        let horiz = compare_vs_horizontal_line(&fit_poly2, &ds, &hooks, &cfg).unwrap();
        assert_eq!(horiz.overall_classification, HorizontalLineClassification::NotDistinguishableFromHorizontalLine);

        let fit_4pl = fit_nonlinear(four_pl.as_ref(), &ds, &hooks, &cfg).unwrap();
        let span = fit_4pl.derived_scalars[0].iter().find(|s| s.name == "Span").expect("4PL Span");
        assert!(span.se.is_none() && span.ci_lower.is_none() && span.ci_upper.is_none(), "val={val} span={span:?}");
    }
}

#[test]
fn nonlinear_straight_line_is_scale_equivariant_at_1e_minus_160() {
    use curvebook_doc::CiBound;
    use curvebook_fit_models::error::FitStatus;
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use crate::solver::fit_nonlinear;

    let model = get_builtin_model("straight_line").unwrap();
    let hooks = HookContext::default();
    let cfg = SolverConfig { compute_profile_ci: true, compute_hougaard: true, ..SolverConfig::default() };
    let base_xs = [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0];
    let noise = [0.05_f64, -0.08, 0.04, -0.03, 0.06, -0.04];
    let make_ds = |s: f64| {
        [DatasetSeries {
            data_set_index: 0,
            label: "Scaled".to_owned(),
            points: base_xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x * s, (2.5 * x + 1.0 + e) * s)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }]
    };
    let s = 1e-160_f64;
    let f1 = fit_nonlinear(model.as_ref(), &make_ds(1.0), &hooks, &cfg).unwrap();
    let fs = fit_nonlinear(model.as_ref(), &make_ds(s), &hooks, &cfg).unwrap();
    assert_eq!(fs.status, FitStatus::Converged);
    assert!((fs.r_squared - f1.r_squared).abs() < 1e-12, "r2: {} vs {}", fs.r_squared, f1.r_squared);

    let slope_1 = &f1.parameters[0];
    let slope_s = &fs.parameters[0];
    assert!((slope_s.estimate - slope_1.estimate).abs() < 1e-11);
    assert!((slope_s.se - slope_1.se).abs() < 1e-10 * slope_1.se);
    assert!(slope_s.hougaard_g1.is_finite() && (slope_s.hougaard_g1 - slope_1.hougaard_g1).abs() < 1e-9);
    let (CiBound::Finite(lo1), CiBound::Finite(hi1)) = (slope_1.ci_lower, slope_1.ci_upper) else { panic!("unit slope CI") };
    let (CiBound::Finite(los), CiBound::Finite(his)) = (slope_s.ci_lower, slope_s.ci_upper) else { panic!("scaled slope CI") };
    assert!((los - lo1).abs() < 1e-9 * lo1.abs().max(1.0) && (his - hi1).abs() < 1e-9 * hi1.abs().max(1.0));

    let int_1 = &f1.parameters[1];
    let int_s = &fs.parameters[1];
    assert!((int_s.estimate / s - int_1.estimate).abs() < 1e-11);
    assert!((int_s.se / s - int_1.se).abs() < 1e-10 * int_1.se);
    assert!(int_s.hougaard_g1.is_finite() && (int_s.hougaard_g1 - int_1.hougaard_g1).abs() < 1e-9);
}

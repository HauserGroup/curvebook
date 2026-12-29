use super::comparison_horizontal::horizontal_null_solver_config;
use super::*;
use curvebook_doc::{IdentifiabilityMode, WeightingScheme};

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

#[test]
fn pass2_tiny_scale_lof_pooled_wls_comparisons_contrasts_and_poly_guards() {
    use curvebook_doc::{CiBound, CurveParameterContrastSpec, ModelComparisonSpec, ParameterRule, ParameterScope, WeightingScheme};
    use curvebook_fit_models::error::{FitError, FitStatus};
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use super::{ModelComparisonOutcome, compare_models, compare_vs_horizontal_line};
    use crate::solver::contrasts::{ContrastCiMethod, compute_curve_parameter_contrasts};
    use crate::solver::fit_nonlinear;
    use crate::solver::inference::fit_is_zero_or_dust_ss;

    let line = get_builtin_model("straight_line").unwrap();
    let poly2 = get_builtin_model("polynomial_2").unwrap();
    let poly3 = get_builtin_model("polynomial_3").unwrap();
    let four_pl = get_builtin_model("4pl").unwrap();
    let hooks = HookContext::default();

    // 1. Replicate lack-of-fit SS must be unscaled back to original units at 1e-160.
    let s160 = 1e-160_f64;
    let rep_xs = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0];
    let rep_ys = [3.4, 3.6, 5.9, 6.1, 8.8, 9.2, 12.9, 13.1];
    let make_rep = |sc: f64| {
        [DatasetSeries {
            data_set_index: 0,
            label: "Rep".to_owned(),
            points: rep_xs.iter().zip(rep_ys.iter()).map(|(&x, &y)| DataPoint::xy(x, y * sc)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }]
    };
    let cfg_lof = SolverConfig { compute_lack_of_fit: true, compute_profile_ci: false, ..SolverConfig::default() };
    let lof_1 = fit_nonlinear(line.as_ref(), &make_rep(1.0), &hooks, &cfg_lof).unwrap().lack_of_fit.unwrap();
    let lof_s = fit_nonlinear(line.as_ref(), &make_rep(s160), &hooks, &cfg_lof).unwrap().lack_of_fit.unwrap();
    assert!((lof_s.f_stat - lof_1.f_stat).abs() < 1e-9 * lof_1.f_stat);
    assert!(lof_s.ss_pure_error < 1e-300 && lof_s.ss_lack_of_fit < 1e-300);

    // 2. At s = 1e-165: nested F/LRT, horizontal comparison, independent pooled WLS/AICc, and shared ds RMSE stay exact.
    let s165 = 1e-165_f64;
    let xs6 = [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0];
    let y_quad_1 = [2.9, 7.2, 13.8, 23.1, 34.8, 49.2];
    let make_ds = |idx: usize, sc: f64, shift: f64| DatasetSeries {
        data_set_index: idx,
        label: format!("D{idx}"),
        points: xs6.iter().zip(y_quad_1.iter()).map(|(&x, &y)| DataPoint::xy(x, (y + shift) * sc)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let cfg_fast = SolverConfig { compute_profile_ci: false, compute_bands: false, curve_overlay_segments: 0, ..SolverConfig::default() };
    let ds_1 = [make_ds(0, 1.0, 0.0)];
    let ds_s = [make_ds(0, s165, 0.0)];
    let f_line_1 = fit_nonlinear(line.as_ref(), &ds_1, &hooks, &cfg_fast).unwrap();
    let f_line_s = fit_nonlinear(line.as_ref(), &ds_s, &hooks, &cfg_fast).unwrap();
    assert!(!fit_is_zero_or_dust_ss(&f_line_s));
    let (_, cmp_f_1) = compare_models(
        &f_line_1,
        poly2.as_ref(),
        &ds_1,
        &hooks,
        &cfg_fast,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "polynomial_2".to_owned() },
    )
    .unwrap();
    let (_, cmp_f_s) = compare_models(
        &f_line_s,
        poly2.as_ref(),
        &ds_s,
        &hooks,
        &cfg_fast,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "polynomial_2".to_owned() },
    )
    .unwrap();
    let (ModelComparisonOutcome::ExtraSumOfSquaresF(r1), ModelComparisonOutcome::ExtraSumOfSquaresF(rs)) = (cmp_f_1, cmp_f_s) else {
        panic!("expected F");
    };
    assert!((rs.f_stat - r1.f_stat).abs() < 1e-8 * r1.f_stat, "f1={} fs={}", r1.f_stat, rs.f_stat);

    let h1 = compare_vs_horizontal_line(&f_line_1, &ds_1, &hooks, &cfg_fast).unwrap();
    let hs = compare_vs_horizontal_line(&f_line_s, &ds_s, &hooks, &cfg_fast).unwrap();
    assert!((hs.per_dataset[0].f_statistic.unwrap() - h1.per_dataset[0].f_statistic.unwrap()).abs() < 1e-8 * h1.per_dataset[0].f_statistic.unwrap());

    // Independent 2-dataset pooled WLS/AICc + shared-parameter per-dataset RMSE at 1e-165.
    let pair_s = [make_ds(0, s165, 0.0), make_ds(1, s165, 2.0)];
    let ind_s = fit_nonlinear(line.as_ref(), &pair_s, &hooks, &cfg_fast).unwrap();
    assert!(ind_s.weighted_r_squared.is_some_and(|v| v.is_finite() && v > 0.9));
    assert!(ind_s.weighted_rmse.is_some_and(|v| v.is_finite() && v > 0.0));
    assert!(ind_s.aic_c.is_some_and(f64::is_finite));

    let shared_cfg = SolverConfig {
        parameter_rules: vec![ParameterRule {
            name: "Slope".to_owned(),
            scope: ParameterScope::SharedGlobal,
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }],
        ..cfg_fast.clone()
    };
    let sh_s = fit_nonlinear(line.as_ref(), &pair_s, &hooks, &shared_cfg).unwrap();
    assert!(sh_s.datasets.iter().all(|d| d.rmse.is_finite() && d.rmse > 0.0));

    // 3. 1/Y^2 WLS with one exact-zero residual at y ~ 1e16 must NOT be misclassified as dust.
    let wls_ds = [DatasetSeries {
        data_set_index: 0,
        label: "Wls1e16".to_owned(),
        points: vec![
            DataPoint::xy(0.0, 1.0e16),
            DataPoint::xy(1.0, 1.5e16),
            DataPoint::xy(2.0, 2.1e16),
            DataPoint::xy(3.0, 2.4e16),
            DataPoint::xy(4.0, 3.2e16),
            DataPoint::xy(5.0, 3.4e16),
        ],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let wls_cfg = SolverConfig { weighting: WeightingScheme::RelativeSquare, ..cfg_fast.clone() };
    let mut wls_fit = fit_nonlinear(line.as_ref(), &wls_ds, &hooks, &wls_cfg).unwrap();
    wls_fit.datasets[0].residuals[0] = 0.0;
    wls_fit.datasets[0].weighted_residuals[0] = 0.0;
    assert!(!fit_is_zero_or_dust_ss(&wls_fit));

    // 4. All-zero constant Y = [0; 8] must not fabricate model preference.
    let zero_ds = [DatasetSeries {
        data_set_index: 0,
        label: "Zero".to_owned(),
        points: (1..=8).map(|i| DataPoint::xy(f64::from(i), 0.0)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let z_poly = fit_nonlinear(poly2.as_ref(), &zero_ds, &hooks, &cfg_fast).unwrap();
    let (_, z_f) = compare_models(
        &z_poly,
        line.as_ref(),
        &zero_ds,
        &hooks,
        &cfg_fast,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "straight_line".to_owned() },
    )
    .unwrap();
    assert!(matches!(z_f, ModelComparisonOutcome::ExtraSumOfSquaresF(r) if r.f_stat == 0.0 && r.p_value == 1.0 && !r.preferred_complex_model));
    assert!(matches!(
        compare_models(
            &z_poly,
            line.as_ref(),
            &zero_ds,
            &hooks,
            &cfg_fast,
            &ModelComparisonSpec::Aicc { alternative_equation_id: "straight_line".to_owned() },
        ),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));

    // 5. Multi-dataset per-dataset constant Y ([5; 5] vs [10; 5]) suppresses zero-width CIs & omits contrasts.
    let const_pair = [
        DatasetSeries {
            data_set_index: 0,
            label: "C5".to_owned(),
            points: (1..=5).map(|i| DataPoint::xy(f64::from(i), 5.0)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
        DatasetSeries {
            data_set_index: 1,
            label: "C10".to_owned(),
            points: (1..=5).map(|i| DataPoint::xy(f64::from(i), 10.0)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];
    let const_sh = fit_nonlinear(line.as_ref(), &const_pair, &hooks, &shared_cfg).unwrap();
    assert!(const_sh.parameters.iter().all(|p| (p.ci_lower, p.ci_upper) == (CiBound::Unavailable, CiBound::Unavailable)));
    let const_con = compute_curve_parameter_contrasts(
        line.as_ref(),
        &const_pair,
        &hooks,
        &cfg_fast,
        &CurveParameterContrastSpec { prefer_profile_ci: false, ..Default::default() },
        Some(&["YIntercept".to_owned()]),
    )
    .unwrap();
    assert_eq!(const_con.contrasts[0].ci_method, ContrastCiMethod::Omitted);
    assert!(const_con.contrasts[0].p_value_unadjusted.is_none());

    // 6. Contrasts at s = 1e-160 noisy data must produce positive finite SE (not bogus se = 0, P = 0).
    let pair_160 = [make_ds(0, s160, 0.0), make_ds(1, s160, 5.0)];
    let con_160 = compute_curve_parameter_contrasts(
        line.as_ref(),
        &pair_160,
        &hooks,
        &cfg_fast,
        &CurveParameterContrastSpec { prefer_profile_ci: false, ..Default::default() },
        Some(&["YIntercept".to_owned()]),
    )
    .unwrap();
    assert!(con_160.contrasts[0].se_joint.is_some_and(|s| s.is_finite() && s > 0.0));
    assert!(con_160.contrasts[0].p_value_unadjusted.is_some_and(|p| p.is_finite() && p > 0.0));

    // 7. Derived scalar Span on 4PL at Y ~ 1e-160 must have strictly positive finite SE (no cov underflow).
    let logx = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let y_4pl: Vec<f64> =
        logx.iter().enumerate().map(|(i, &x)| (5.0 + 95.0 / (1.0 + 10.0_f64.powf(-7.0 - x)) + if i % 2 == 0 { 1.2 } else { -1.2 }) * s160).collect();
    let ds_4pl = [DatasetSeries {
        data_set_index: 0,
        label: "4PL".to_owned(),
        points: logx.iter().zip(y_4pl.iter()).map(|(&x, &y)| DataPoint::xy(x, y)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let fit_4pl_160 = fit_nonlinear(four_pl.as_ref(), &ds_4pl, &hooks, &cfg_fast).unwrap();
    let span_160 = fit_4pl_160.derived_scalars[0].iter().find(|d| d.name == "Span").unwrap();
    assert!(span_160.se.is_some_and(|se| se.is_finite() && se > 0.0), "span_160={span_160:?}");

    // 8. F29: polynomial_3 at X ~ 1e160 must never emit Converged with underflowed B3 = 0, SE = 0, CI = [0, 0].
    let huge_x_ds = [DatasetSeries {
        data_set_index: 0,
        label: "HugeX".to_owned(),
        points: (1..=8).map(|i| DataPoint::xy(f64::from(i) * 1e160, f64::from(i * i) + 0.3 * f64::from(i % 2))).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    if let Ok(fit_p3) = fit_nonlinear(poly3.as_ref(), &huge_x_ds, &hooks, &cfg_fast) {
        assert!(
            fit_p3.status != FitStatus::Converged || fit_p3.parameters[3].se.is_nan() || fit_p3.parameters[3].se > 0.0,
            "underflowed poly3 B3: {:?}",
            fit_p3.parameters[3]
        );
    }

    // 9. F28: Non-finite F statistic in model_comparison_f tab must never render literal "inf (DFn, DFd)".
    let exact_quad = [DatasetSeries {
        data_set_index: 0,
        label: "ExactQuad".to_owned(),
        points: (1..=8).map(|i| DataPoint::xy(f64::from(i), f64::from(i * i))).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, exact_quad[0].points.len()).unwrap();
    for (r, pt) in exact_quad[0].points.iter().enumerate() {
        xy.x_cells[r][0] = curvebook_doc::Cell::number(pt.x0());
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(pt.y);
    }
    let sheet = curvebook_doc::DataSheet::new("s-f28", "F28", curvebook_doc::TableArchetype::Xy(xy)).unwrap();
    let mut nl = curvebook_doc::NonlinearFitSpec::new("straight_line");
    nl.profile_likelihood_ci = false;
    nl.comparison = Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "polynomial_2".to_owned() });
    let spec = curvebook_doc::AnalysisSpec::new("a-f28", "s-f28", curvebook_doc::AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let rs = crate::execute_nonlinear_analysis(&spec, &nl, &sheet, &hooks).unwrap();
    let cmp_tab = rs.tabs.iter().find(|t| t.id == "model_comparison_f").expect("model_comparison_f tab");
    let f_row_idx = cmp_tab.row_labels.iter().position(|l| l == "F (DFn, DFd)").expect("F row");
    assert!(!matches!(&cmp_tab.rows[f_row_idx][0], curvebook_doc::ResultCell::Text(s) if s.to_ascii_lowercase().contains("inf")));
}

#[test]
fn nonlinear_two_distinct_x_exact_fit_omits_zero_width_inverse_and_param_cis() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, CiBound, DataSheet, NonlinearFitSpec, ResultCell, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_fit_models::types::UnknownResponse;

    let straight = get_builtin_model("straight_line").unwrap();
    let hooks = HookContext::default();

    // Pass-3 Blind F57: 2-distinct-X zero-residual fits (both dyadic and non-dyadic Y) must not
    // emit zero-width `[x_hat, x_hat]` inverse CI/PI or zero-width parameter CIs.
    for (tag, ys, target_y, expected_x) in
        [("dyadic", [5.0_f64, 5.0, 5.0, 5.0, 10.0], 7.5_f64, 5e11_f64), ("non_dyadic", [0.1_f64, 0.1, 0.1, 0.1, 0.3], 0.2_f64, 5e11_f64)]
    {
        let ds = [DatasetSeries {
            data_set_index: 0,
            label: tag.to_owned(),
            points: [0.0, 0.0, 0.0, 0.0, 1e12].into_iter().zip(ys).map(|(x, y)| DataPoint::xy(x, y)).collect(),
            unknowns_y: vec![UnknownResponse::Single((5, target_y))],
            unknowns_x: vec![(6, 5e11)],
            is_pre_summarized: false,
            column_title_value: None,
        }];
        for compute_profile_ci in [true, false] {
            let cfg = SolverConfig { interpolate_unknowns: true, compute_profile_ci, ..SolverConfig::default() };
            let fit = fit_nonlinear(straight.as_ref(), &ds, &hooks, &cfg).unwrap();
            assert_eq!(fit.interpolated_x.len(), 1);
            let ix = &fit.interpolated_x[0];
            assert!(
                ix.output_estimate.is_finite() && ((ix.output_estimate - expected_x).abs() / expected_x) < 1e-9,
                "{tag} profile={compute_profile_ci}: expected x_hat ~ {expected_x}, got {}",
                ix.output_estimate
            );
            assert_eq!((ix.ci_lower, ix.ci_upper), (CiBound::Unavailable, CiBound::Unavailable), "{tag} profile={compute_profile_ci} inverse CI");
            assert_eq!((ix.pred_lower, ix.pred_upper), (CiBound::Unavailable, CiBound::Unavailable), "{tag} profile={compute_profile_ci} inverse PI");
            let iy = &fit.interpolated_y[0];
            assert_eq!((iy.ci_lower, iy.ci_upper), (CiBound::Unavailable, CiBound::Unavailable), "{tag} profile={compute_profile_ci} forward CI");
            for p in &fit.parameters {
                assert!(p.se.is_nan(), "{tag} profile={compute_profile_ci} param {} SE must be NaN, got {}", p.name, p.se);
                assert_eq!(
                    (p.ci_lower, p.ci_upper),
                    (CiBound::Unavailable, CiBound::Unavailable),
                    "{tag} profile={compute_profile_ci} param {} CI must be Unavailable",
                    p.name
                );
            }
        }
    }

    // End-to-end ResultSheet for the 2-distinct-X exact dataset emits zero zero-width CI cells.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 7).unwrap();
    for (r, (x, y)) in [(0.0, 5.0), (0.0, 5.0), (0.0, 5.0), (0.0, 5.0), (1e12, 10.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    xy.data_sets[0].cells[5][0] = Cell::number(7.5);
    xy.x_cells[6][0] = Cell::number(5e11);
    let sheet = DataSheet::new("nl-f57", "F57", TableArchetype::Xy(xy)).unwrap();
    for profile_ci in [true, false] {
        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.interpolate_unknowns = true;
        nl.profile_likelihood_ci = profile_ci;
        let spec = AnalysisSpec::new("a-f57", "nl-f57", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let rs = crate::execute_nonlinear_analysis(&spec, &nl, &sheet, &hooks).unwrap();
        for tab in &rs.tabs {
            for row in &tab.rows {
                for cell in row {
                    if let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = *cell {
                        assert!(lo < hi, "tab `{}` profile={profile_ci} emitted zero-width CI [{lo}, {hi}]", tab.id);
                    }
                }
            }
        }
    }

    // Positive control: 2 distinct X levels WITH genuine replicate noise still compute positive-width CIs.
    let noisy_ds = [DatasetSeries {
        data_set_index: 0,
        label: "Noisy2X".to_owned(),
        points: [0.0, 0.0, 0.0, 0.0, 1e12].into_iter().zip([4.8, 5.2, 4.9, 5.1, 10.0]).map(|(x, y)| DataPoint::xy(x, y)).collect(),
        unknowns_y: vec![UnknownResponse::Single((5, 7.5))],
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let noisy_fit = fit_nonlinear(
        straight.as_ref(),
        &noisy_ds,
        &hooks,
        &SolverConfig { interpolate_unknowns: true, compute_profile_ci: false, ..SolverConfig::default() },
    )
    .unwrap();
    assert!(
        matches!((noisy_fit.interpolated_x[0].ci_lower, noisy_fit.interpolated_x[0].ci_upper), (CiBound::Finite(lo), CiBound::Finite(hi)) if lo < hi)
    );
    assert!(noisy_fit.parameters.iter().all(|p| p.se.is_finite() && p.se > 0.0));
}

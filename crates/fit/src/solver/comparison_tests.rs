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

    // Explicit constant scope fixes parameter (case-insensitive).
    let explicit_const = [rule("top", ParameterScope::Constant(100.0), None, None)];
    assert!(is_fixed_parameter_for_model("Top", 0, &explicit_const, &[], &[]));

    // Default constant scope fixes parameter unless overridden by explicit Local rule.
    let default_const = [rule("Top", ParameterScope::Constant(100.0), None, None)];
    assert!(is_fixed_parameter_for_model("Top", 0, &[], &default_const, &[]));
    let explicit_local = [rule("TOP", ParameterScope::Local, None, None)];
    assert!(!is_fixed_parameter_for_model("Top", 0, &explicit_local, &default_const, &[]));

    // Equal lower/upper bounds fix parameter whether from explicit, default rules, or default_bounds.
    let explicit_eq = [rule("Hill", ParameterScope::Local, Some(1.0), Some(1.0))];
    let explicit_open = [rule("Hill", ParameterScope::Local, Some(0.5), Some(2.0))];
    assert!(is_fixed_parameter_for_model("Hill", 0, &explicit_eq, &[], &[]));
    assert!(!is_fixed_parameter_for_model("Hill", 0, &explicit_open, &[], &[]));

    let default_eq = [rule("Hill", ParameterScope::Local, Some(1.0), Some(1.0))];
    assert!(is_fixed_parameter_for_model("Hill", 0, &[], &default_eq, &[]));

    assert!(is_fixed_parameter_for_model("Hill", 1, &[], &[], &[(None, None), (Some(2.0), Some(2.0))]));
    assert!(!is_fixed_parameter_for_model("Hill", 1, &[], &[], &[(None, None), (Some(1.0), Some(2.0))]));

    // Mixed bound sources: lower from explicit rule, upper from default_bounds.
    let explicit_lb = [rule("Hill", ParameterScope::Local, Some(3.0), None)];
    assert!(is_fixed_parameter_for_model("Hill", 0, &explicit_lb, &[], &[(None, Some(3.0))]));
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

    // HV-134: Nanomolar linear signal (|Y| ~ 1e-9, horizontal SS ~ 1e-17) must not be declared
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

    // HV-134: `ensure_nested_ss_order` must still reject a strictly worse complex fit at small SS.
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

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]
#![deny(missing_docs)]
//! Linear, Deming (Model II), and Nonlinear Regression + Custom Bytecode/ODE Equation DSL
//! engine for CurveBook (`Layer L2`).
//!
//! # Example
//!
//! ```
//! use curvebook_fit::{
//!     DataPoint, DatasetSeries, FitStatus, HookContext, SolverConfig, fit_nonlinear,
//!     get_builtin_model,
//! };
//!
//! let model = get_builtin_model("michaelis_menten").expect("built-in enzyme kinetics model");
//! let substrate_conc = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0];
//! let points: Vec<DataPoint> = substrate_conc
//!     .iter()
//!     .map(|&s| DataPoint::xy(s, 100.0 * s / (2.5 + s)))
//!     .collect();
//! let series = DatasetSeries {
//!     data_set_index: 0,
//!     label: "Enzyme A".to_owned(),
//!     points,
//!     unknowns_y: Vec::new(),
//!     unknowns_x: Vec::new(),
//!     is_pre_summarized: false,
//!     column_title_value: None,
//! };
//!
//! let fit = fit_nonlinear(model.as_ref(), &[series], &HookContext::default(), &SolverConfig::default())
//!     .expect("nonlinear least-squares fit succeeds");
//! assert_eq!(fit.status, FitStatus::Converged);
//!
//! let vmax = fit.parameters.iter().find(|p| p.name == "Vmax").expect("Vmax parameter");
//! let km = fit.parameters.iter().find(|p| p.name == "Km").expect("Km parameter");
//! assert!((vmax.estimate - 100.0).abs() < 1e-6);
//! assert!((km.estimate - 2.5).abs() < 1e-6);
//! assert!(fit.datasets[0].r_squared > 0.999_999);
//! ```

pub use curvebook_fit_models::{dsl, error, library, tex_format, types};
pub mod diagnostics;
pub mod distribution_plot;
pub mod linear;
mod linear_deming;
pub mod result;
pub mod solver;

pub use curvebook_fit_models::{
    BuiltinEquationFormula, CompiledDslModel, DataPoint, DatasetSeries, DerivedScalar, DslDiagnostic, DslEquationKind, DslSpan, EquationCatalogEntry,
    EquationCategory, FitError, FitIdentifiability, FitStatus, HookContext, MAX_DSL_PARAMETERS, MultivarExtractionSpec, NESTED_EQUATION_EDGES,
    NestedEquationEdge, NestingRelation, ParameterNote, ParametricModel, UnknownResponse, builtin_equation_formula, builtin_nesting_relation,
    canonical_builtin_equation_id, check_duplicate_definitions, collapse_datasets_to_row_means, diagnose_expression, enforce_summary_mode_matrix,
    extract_datasets_from_sheet, extract_datasets_from_sheet_multi, extract_datasets_from_sheet_with_options, extract_mv_curve_keys,
    filter_datasets_by_range, format_linear_regression_equation_tex, format_model_equation_tex, format_model_equation_tex_for_dataset,
    format_number_sig_figs, format_polynomial_equation_tex, get_builtin_model, integrate_rk45, list_builtin_equations, nested_builtin_partners,
};
pub use diagnostics::{
    AiccComparisonResult, BatesWattsCurvature, CovarianceDiagnostics, ExtraSumOfSquaresResult, HomoscedasticityResult, InformationCriteria,
    LackOfFitResult, LikelihoodRatioResult, NormalityTestResult, RoutDetectionResult, RoutPointAudit, RunsTestResult, anderson_darling_test,
    anderson_darling_test_at_alpha, compare_models_aicc, compare_models_f_test, compare_models_lrt, compute_bates_watts_curvature,
    compute_covariance_diagnostics, compute_deviance_profile_likelihood_cis, compute_hougaard_skewness, compute_information_criteria,
    compute_profile_likelihood_cis, compute_relative_offset_orthogonality, compute_rsdr, dagostino_pearson_test, dagostino_pearson_test_at_alpha,
    homoscedasticity_spearman_test, lilliefors_ks_test, lilliefors_ks_test_at_alpha, replicates_lack_of_fit, replicates_lack_of_fit_at_alpha,
    rout_detect_outliers, runs_test, runs_test_at_alpha, shapiro_wilk_test, shapiro_wilk_test_at_alpha,
};
pub use distribution_plot::{ShadedDistributionSeries, TheoreticalDistributionPlot, evaluate_theoretical_distribution};
pub use linear::{
    DemingDuplicatePairResult, DemingOptions, DemingRepeatabilityEstimate, DemingResult, InverseCalibrationResult, InverseIntervalSet,
    LinearComparisonResult, LinearInterpolation, LinearResidual, SimpleLinearOptions, SimpleLinearResult, compare_linear_lines,
    compare_linear_lines_at_alpha, deming_regression, deming_regression_from_duplicate_pairs, deming_repeatability_from_duplicate_pairs,
    duplicate_pair_repeatability_sd, interpolate_x_from_y, simple_linear_regression, working_hotelling_multiplier,
};
pub use result::{
    ActiveConstraintSummary, RawXScaleWarning, compare_nonlinear_analysis_vs_horizontal_line, detect_dose_response_x_scale_mismatch,
    detect_log_x_scale_mismatch, detect_log_x_scale_mismatch_datasets, detect_raw_non_log10_x_scale, execute_analysis, execute_analysis_cancellable,
    execute_linear_analysis, execute_nonlinear_analysis, execute_nonlinear_analysis_cancellable, format_constraint_number, is_log_x_equation_id,
    log_x_counterpart_equation_id, non_log_counterpart_equation_id, resolve_model_from_spec, suggested_default_dose_response_equation,
    summarize_active_constraints,
};
pub use solver::{
    ContrastCiMethod, CurveParameterContrastReport, FitFlagOutcome, FittedDatasetResult, FittedParameterSummary, GreedyHessianReduction,
    HorizontalLineClassification, HorizontalLineComparisonReport, HorizontalLineDatasetDiagnostic, HorizontalLineModel, InferenceAvailability,
    InterpolatedUnknown, LikelihoodCriteriaAvailability, MAX_FIT_FREE_PARAMETERS, MAX_MODEL_PARAMETERS, MAX_PLOT_ONLY_FREE_PARAMETERS,
    ModelComparisonOutcome, ModelComparisonQuestionRequest, ModelComparisonQuestionResult, ModelComparisonResult, NonlinearFitResult,
    ParallelismTestSummary, ParameterContrastEntry, PoissonNonlinearGof, PotencyScaleKind, SolverConfig, SynchronizedComparisonRequest,
    adjust_contrast_p_values, classify_potency_parameter, compare_models, compare_models_checked, compare_models_question,
    compare_models_question_cancellable, compare_models_synchronized, compare_vs_horizontal_line, compute_curve_parameter_contrasts,
    compute_curve_parameter_contrasts_cancellable, evaluate_fit_flags, fit_nonlinear, fit_nonlinear_cancellable,
    greedy_hessian_reduction_from_jacobian, hessian_condition_number, hessian_kappa_threshold, is_fit_well_defined, is_log10_potency_parameter,
    ordered_nested_roles,
};

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellCoord, DataSheet, FitMethod, LinearRegressionSpec, NonlinearFitSpec, ParameterRule, ParameterScope,
        SubcolumnMode, TableArchetype, WeightingScheme, XyTable,
    };
    use curvebook_math::ConfidenceLevel;

    use super::*;

    fn sample_xy_points(xs: &[f64], ys: &[f64]) -> Vec<DataPoint> {
        xs.iter().zip(ys.iter()).map(|(&x, &y)| DataPoint::xy(x, y)).collect()
    }

    #[test]
    fn simple_linear_and_deming_roundtrip() {
        let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let ys = [3.0, 5.0, 7.0, 9.0, 11.0, 13.0];
        let pts = sample_xy_points(&xs, &ys);

        let opts = SimpleLinearOptions { unknown_y_values: vec![8.0], unknown_x_values: vec![3.5], ..SimpleLinearOptions::default() };
        let res = simple_linear_regression(&pts, &opts).unwrap();
        assert!((res.slope - 2.0).abs() < 1e-12);
        assert!((res.intercept - 1.0).abs() < 1e-12);
        assert!((res.r_squared - 1.0).abs() < 1e-12);
        assert!((res.interpolated_x_from_y[0].estimate - 3.5).abs() < 1e-10);
        assert!((res.interpolated_y_from_x[0].estimate - 8.0).abs() < 1e-10);

        let dem = deming_regression(&pts, &DemingOptions::default()).unwrap();
        assert!((dem.slope - 2.0).abs() < 1e-12);
        assert!((dem.intercept - 1.0).abs() < 1e-12);
    }

    #[test]
    fn ancova_line_comparison_detects_parallel_shift() {
        let line1 = sample_xy_points(&[1.0, 2.0, 3.0, 4.0, 5.0], &[3.1, 4.9, 7.0, 9.1, 10.9]);
        let line2 = sample_xy_points(&[1.0, 2.0, 3.0, 4.0, 5.0], &[8.0, 10.1, 12.0, 13.9, 16.0]);
        let cmp = compare_linear_lines(&[&line1, &line2], false).unwrap();
        assert!(!cmp.slopes_significantly_different);
        assert_eq!(cmp.intercepts_significantly_different, Some(true));
    }

    #[test]
    fn dsl_if_conditional_and_global_dataset_selector() {
        let src = "\
            <A> Y = Top * X / (Kd + X)\n\
            <B> Y = IF(X < X0, Base, Base + Slope * (X - X0))\n\
        ";
        let model = CompiledDslModel::compile("mixed_ds", src).unwrap();
        // Order of first appearance: Top, Kd, X0, Base, Slope
        assert_eq!(model.param_names(), &["Top", "Kd", "X0", "Base", "Slope"]);
        let params = vec![100.0, 2.0, 5.0, 10.0, 3.0];
        // DS 0: Top * X / (Kd + X) at X=2 -> 100*2/(2+2) = 50
        let y_a = model.eval(&[2.0], &params, 0).unwrap();
        assert!((y_a - 50.0).abs() < 1e-12);
        // DS 1: Base=10, X0=5, Slope=3 at X=7 -> 10 + 3*(7-5) = 16
        let y_b1 = model.eval(&[7.0], &params, 1).unwrap();
        assert!((y_b1 - 16.0).abs() < 1e-12);
        let y_b0 = model.eval(&[2.0], &params, 1).unwrap();
        assert!((y_b0 - 10.0).abs() < 1e-12);
    }

    #[test]
    fn dsl_implicit_equation_solves_kepler_like_curve() {
        // Y + a * sin(Y) = X  => implicit equation Y + a*sin(Y) - X = 0
        let model = CompiledDslModel::compile("kepler", "Y + a * sin(Y) = X").unwrap();
        assert_eq!(model.kind(), DslEquationKind::Implicit);
        let a = 0.5_f64;
        let y_true = 1.2_f64;
        let x_val = y_true + a * y_true.sin();
        let y_solved = model.eval(&[x_val], &[a], 0).unwrap();
        assert!((y_solved - y_true).abs() < 1e-9);
    }

    #[test]
    fn dsl_ode_rk45_matches_analytical_decay() {
        let model = CompiledDslModel::compile("ode_decay", "Y0 = A0\ndY/dt = -k * Y").unwrap();
        assert_eq!(model.kind(), DslEquationKind::OdeFirstOrder);
        let ts = [0.0, 0.5, 1.0, 2.0, 4.0, 6.0];
        let a0_true = 120.0_f64;
        let k_true = 0.45_f64;
        let pts: Vec<DataPoint> = ts.iter().map(|&t| DataPoint::xy(t, a0_true * (-k_true * t).exp())).collect();
        let ds = DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: pts,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let fit = fit_nonlinear(&model, &[ds], &HookContext::default(), &SolverConfig::default()).unwrap();
        assert_eq!(fit.status, FitStatus::Converged);
        let k_hat = fit.parameters.iter().find(|p| p.name == "k").unwrap().estimate;
        let a0_hat = fit.parameters.iter().find(|p| p.name == "A0").unwrap().estimate;
        assert!((k_hat - k_true).abs() < 1e-6);
        assert!((a0_hat - a0_true).abs() < 1e-5);
    }

    #[test]
    fn rout_detects_injected_outlier_and_recovers_4pl() {
        let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
        let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
        let true_p = [10.0, 100.0, -6.5, 1.2];
        let mut pts: Vec<DataPoint> = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let mut y = model.eval(&[x], &true_p, 0).unwrap();
                if i == 3 {
                    y += 85.0; // Severe positive spike outlier
                }
                DataPoint { row: i, ..DataPoint::xy(x, y) }
            })
            .collect();
        let ds = DatasetSeries {
            data_set_index: 0,
            label: "Curve".to_owned(),
            points: std::mem::take(&mut pts),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let cfg = SolverConfig { method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, ..SolverConfig::default() };
        let fit = fit_nonlinear(model.as_ref(), &[ds], &HookContext::default(), &cfg).unwrap();
        assert_eq!(fit.n_outliers_excluded, 1);
        assert!((fit.parameters[2].estimate - (-6.5)).abs() < 1e-3);
    }

    #[test]
    fn poisson_deviance_and_global_shared_fit_work() {
        let model = get_builtin_model("one_phase_decay").unwrap();
        let xs = [0.0, 1.0, 2.0, 4.0, 8.0, 12.0];
        let p0 = [100.0, 10.0, 0.3];
        let p1 = [200.0, 20.0, 0.3];
        let make_ds = |idx: usize, lbl: &str, params: &[f64]| DatasetSeries {
            data_set_index: idx,
            label: lbl.to_owned(),
            points: xs
                .iter()
                .enumerate()
                .map(|(r, &x)| DataPoint { row: r, data_set_index: idx, ..DataPoint::xy(x, model.eval(&[x], params, idx).unwrap()) })
                .collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let ds0 = make_ds(0, "A", &p0);
        let ds1 = make_ds(1, "B", &p1);
        let cfg = SolverConfig {
            method: FitMethod::PoissonDeviance,
            parameter_rules: vec![ParameterRule {
                name: "K".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: None,
                lower_bound: Some(0.0),
                upper_bound: None,
            }],
            ..SolverConfig::default()
        };
        let fit = fit_nonlinear(model.as_ref(), &[ds0, ds1], &HookContext::default(), &cfg).unwrap();
        let k_shared = fit.parameters.iter().find(|p| p.name == "K").unwrap();
        assert!(k_shared.notes.contains(&ParameterNote::SharedGlobal));
        assert!((k_shared.estimate - 0.3).abs() < 1e-4);
    }

    #[test]
    fn execute_analysis_builds_complete_result_sheet() {
        let xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
        let mut sheet = DataSheet::new("sheet-1", "Dose-Response", TableArchetype::Xy(xy)).unwrap();
        let xs = [-8.0, -7.0, -6.0, -5.0, -4.0];
        let ys = [5.0, 20.0, 52.0, 88.0, 98.0];
        for r in 0..5 {
            sheet.set_x_or_time_cell(r, 0, Cell::number(xs[r])).unwrap();
            sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(ys[r])).unwrap();
        }

        let nl = NonlinearFitSpec {
            equation_id: "log_agonist_vs_response_4pl".to_owned(),
            weighting: WeightingScheme::None,
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        };
        let mut spec = AnalysisSpec::new("fit-1", "sheet-1", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
        spec.confidence_level = ConfidenceLevel::DEFAULT_95;
        let out = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
        assert_eq!(out.fitted_curves.len(), 1);
        assert!(out.lookup_scalar("LogEC50", Some(0)).is_some());

        let lin_spec = AnalysisSpec::new("lin-1", "sheet-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
        let lin_out = execute_analysis(&lin_spec, &sheet, &HookContext::default()).unwrap();
        assert!(lin_out.lookup_scalar("Slope", Some(0)).is_some());
    }

    #[test]
    fn v9_mean_sd_sem_and_imported_result_hooks_are_refused() {
        use curvebook_doc::{GroupedTable, HookSource, ResultScalarEntry, ResultSheet, SheetId};

        for mode in [SubcolumnMode::MeanSd, SubcolumnMode::MeanSem] {
            let mut xy = XyTable::new(mode, 1, 3).unwrap();
            xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
            xy.data_sets[0].cells = vec![
                vec![Cell::number(10.0), Cell::number(1.0)],
                vec![Cell::number(20.0), Cell::number(2.0)],
                vec![Cell::number(30.0), Cell::number(3.0)],
            ]
            .into();
            let xy_sheet = DataSheet::new("xy-no-n", "XY", TableArchetype::Xy(xy)).unwrap();
            assert!(matches!(extract_datasets_from_sheet(&xy_sheet, &[0]), Err(FitError::UnsupportedSubcolumnMode { .. })));

            let mut grp = GroupedTable::new(mode, 1, 2).unwrap();
            grp.data_sets[0].cells = vec![vec![Cell::number(5.0), Cell::number(0.5)], vec![Cell::number(8.0), Cell::number(0.8)]].into();
            let grp_sheet = DataSheet::new("grp-no-n", "Grouped", TableArchetype::Grouped(grp)).unwrap();
            assert!(matches!(extract_datasets_from_sheet(&grp_sheet, &[0]), Err(FitError::UnsupportedSubcolumnMode { .. })));
        }

        let mut imp = ResultSheet::new_imported(
            AnalysisSpec::new_imported_snapshot("imp-1", None, "Imported Fit").unwrap(),
            "external_archive",
            "Fit",
            "Cached",
        )
        .unwrap();
        imp.scalars.push(ResultScalarEntry { key: String::from("Top"), data_set_index: Some(0), value: 100.0, units: None });
        let ctx = HookContext { result_sheets: &[imp], ..HookContext::default() };
        let hook = HookSource::ResultScalar { result_sheet_id: SheetId::new("imp-1"), parameter_key: String::from("Top"), data_set_index: Some(0) };
        assert!(matches!(ctx.resolve(&hook), Err(FitError::HookResolutionError { .. })));
    }
}

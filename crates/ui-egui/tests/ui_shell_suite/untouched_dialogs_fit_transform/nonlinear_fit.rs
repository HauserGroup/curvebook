#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Systematic non-default untouched-dialog guard tests for `NonlinearFitSpec` (`fit_modal`),
//! covering model families, custom DSL (explicit/implicit/ODE), all constraint scopes (including
//! very small and high-precision floats, hooks, per-dataset constants, column-title constants),
//! relational constraints, initial guesses, Compare tab (Extra-SS F, AICc, LRT, parameter
//! invariance, global vs separate, parameter-equals-theoretical, parameter contrasts), Weight tab
//! (all fit methods, weighting schemes, IRLS, ROUT outlier handling, replicates, convergence),
//! Range tab (X/Y filters, plot function only, distribution plotting, max iters), Output tab
//! (Wald/Profile CI, confidence levels, bands, diagnostics, flags, summary graph, sig figs,
//! P-value formats), MV `Data` tab, Cancel, and both `dot_comma` and `comma_semicolon` locales.

use curvebook_doc::{
    AnalysisKind, ConvergenceStrictness, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DistributionTailShade,
    FileConstantKind, FitFlagRules, FitMethod, HookSource, IdentifiabilityMode, ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec,
    OutlierHandling, ParameterRule, ParameterScope, PotencyRatioDirection, RelationalConstraint, RelationalConstraintOp, ReplicateFitMode, SheetId,
    StudyIntent, TheoreticalDistributionFamily, TheoreticalDistributionSpec, WeightingScheme, WeightingSource,
};
use curvebook_math::PValueFormat;

use super::{
    SHEET_INFO_CONSTANTS, SHEET_MV_LONG, SHEET_RES_UPSTREAM, SHEET_XY_COUNTS, SHEET_XY_LINEAR_CONC, SHEET_XY_LOG_4PL, SHEET_XY_SUMMARY,
    SavedDialogCase, SeededRng, SpecMetaOverrides, run_case_batch,
};

fn witness_fit_method(m: FitMethod) -> &'static str {
    match m {
        FitMethod::LeastSquares => "LeastSquares",
        FitMethod::PoissonDeviance => "PoissonDeviance",
        FitMethod::RobustCauchy => "RobustCauchy",
        FitMethod::RoutOutlierElimination { .. } => "RoutOutlierElimination",
    }
}

fn witness_weighting_scheme(w: WeightingScheme) -> &'static str {
    match w {
        WeightingScheme::None => "None",
        WeightingScheme::RelativeSquare => "RelativeSquare",
        WeightingScheme::Relative => "Relative",
        WeightingScheme::GeneralPowerY(_) => "GeneralPowerY",
        WeightingScheme::InverseX => "InverseX",
        WeightingScheme::InverseX2 => "InverseX2",
        WeightingScheme::ObservedSd => "ObservedSd",
    }
}

fn witness_weighting_source(s: WeightingSource) -> &'static str {
    match s {
        WeightingSource::ObservedY => "ObservedY",
        WeightingSource::PredictedY => "PredictedY",
    }
}

fn witness_outlier_handling(o: OutlierHandling) -> &'static str {
    match o {
        OutlierHandling::None => "None",
        OutlierHandling::IdentifyAndCountOnly => "IdentifyAndCountOnly",
        OutlierHandling::Eliminate => "Eliminate",
    }
}

fn witness_replicate_mode(r: ReplicateFitMode) -> &'static str {
    match r {
        ReplicateFitMode::IndividualReplicates => "IndividualReplicates",
        ReplicateFitMode::RowMeansOnly => "RowMeansOnly",
    }
}

fn witness_convergence(c: ConvergenceStrictness) -> &'static str {
    match c {
        ConvergenceStrictness::Default => "Default",
        ConvergenceStrictness::Quick => "Quick",
        ConvergenceStrictness::Medium => "Medium",
        ConvergenceStrictness::Strict => "Strict",
    }
}

fn witness_param_scope(s: &ParameterScope) -> &'static str {
    match s {
        ParameterScope::Local => "Local",
        ParameterScope::SharedGlobal => "SharedGlobal",
        ParameterScope::Constant(_) => "Constant",
        ParameterScope::HookedConstant(_) => "HookedConstant",
        ParameterScope::PerDatasetConstant(_) => "PerDatasetConstant",
        ParameterScope::ColumnTitleConstant => "ColumnTitleConstant",
    }
}

fn witness_identifiability(m: IdentifiabilityMode) -> &'static str {
    match m {
        IdentifiabilityMode::IdentifyUnstableParameters => "IdentifyUnstableParameters",
        IdentifiabilityMode::IdentifyAmbiguousFits => "IdentifyAmbiguousFits",
        IdentifiabilityMode::ReportAll => "ReportAll",
    }
}

fn witness_comparison_method(m: ModelComparisonMethod) -> &'static str {
    match m {
        ModelComparisonMethod::ExtraSumOfSquaresF => "ExtraSumOfSquaresF",
        ModelComparisonMethod::Aicc => "Aicc",
        ModelComparisonMethod::LikelihoodRatioTest => "LikelihoodRatioTest",
    }
}

fn witness_comparison_question(q: &ModelComparisonQuestion) -> &'static str {
    match q {
        ModelComparisonQuestion::AlternativeEquation { .. } => "AlternativeEquation",
        ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { .. } => "ParameterInvarianceAcrossDatasets",
        ModelComparisonQuestion::SingleGlobalCurveVsSeparate => "SingleGlobalCurveVsSeparate",
        ModelComparisonQuestion::ParameterEqualsTheoretical { .. } => "ParameterEqualsTheoretical",
    }
}

fn witness_rel_op(op: RelationalConstraintOp) -> &'static str {
    match op {
        RelationalConstraintOp::GreaterThan => "GreaterThan",
        RelationalConstraintOp::GreaterOrEqual => "GreaterOrEqual",
        RelationalConstraintOp::LessThan => "LessThan",
        RelationalConstraintOp::LessOrEqual => "LessOrEqual",
    }
}

fn witness_potency_ratio_direction(d: PotencyRatioDirection) -> &'static str {
    match d {
        PotencyRatioDirection::RelativePotencyAOverB => "RelativePotencyAOverB",
        PotencyRatioDirection::FoldChangeBOverA => "FoldChangeBOverA",
    }
}

fn witness_contrast_family(f: CurveContrastFamily) -> &'static str {
    match f {
        CurveContrastFamily::AllPairs => "AllPairs",
        CurveContrastFamily::VsControl { .. } => "VsControl",
    }
}

fn witness_contrast_adj(a: CurveContrastAdjustment) -> &'static str {
    match a {
        CurveContrastAdjustment::Holm => "Holm",
        CurveContrastAdjustment::Unadjusted => "Unadjusted",
        CurveContrastAdjustment::BenjaminiHochbergFdr => "BenjaminiHochbergFdr",
    }
}

fn witness_dist_family(f: TheoreticalDistributionFamily) -> &'static str {
    match f {
        TheoreticalDistributionFamily::Normal => "Normal",
        TheoreticalDistributionFamily::StudentT => "StudentT",
        TheoreticalDistributionFamily::FisherF => "FisherF",
        TheoreticalDistributionFamily::ChiSquare => "ChiSquare",
        TheoreticalDistributionFamily::Binomial => "Binomial",
        TheoreticalDistributionFamily::Poisson => "Poisson",
    }
}

fn witness_tail_shade(t: DistributionTailShade) -> &'static str {
    match t {
        DistributionTailShade::None => "None",
        DistributionTailShade::LowerTail { .. } => "LowerTail",
        DistributionTailShade::UpperTail { .. } => "UpperTail",
        DistributionTailShade::TwoTailed { .. } => "TwoTailed",
        DistributionTailShade::Between { .. } => "Between",
    }
}

fn fit_case(label: impl Into<String>, sheet: &str, nl: NonlinearFitSpec, min_tabs: usize) -> SavedDialogCase {
    let _ = witness_fit_method(nl.method);
    let _ = witness_weighting_scheme(nl.weighting);
    let _ = witness_weighting_source(nl.weighting_source);
    let _ = witness_outlier_handling(nl.outlier_handling);
    let _ = witness_replicate_mode(nl.replicate_fit_mode);
    let _ = witness_convergence(nl.convergence_strictness);
    for rule in &nl.parameter_rules {
        let _ = witness_param_scope(&rule.scope);
    }
    if let Some(m) = nl.identifiability_mode {
        let _ = witness_identifiability(m);
    }
    if let Some(m) = nl.comparison_method {
        let _ = witness_comparison_method(m);
    }
    if let Some(ref q) = nl.comparison_question {
        let _ = witness_comparison_question(q);
    }
    for rc in &nl.relational_constraints {
        let _ = witness_rel_op(rc.op);
    }
    if let Some(ref pc) = nl.parameter_contrasts {
        let _ = witness_contrast_family(pc.family);
        let _ = witness_contrast_adj(pc.adjustment);
        let _ = witness_potency_ratio_direction(pc.potency_ratio_direction);
    }
    if let Some(ref dist) = nl.plot_distribution {
        let _ = witness_dist_family(dist.family);
        let _ = witness_tail_shade(dist.tail_shade);
    }
    SavedDialogCase::new(label, sheet, AnalysisKind::NonlinearRegression(Box::new(nl))).with_min_tabs(min_tabs)
}

fn build_nonlinear_models_and_constraints_cases() -> Vec<SavedDialogCase> {
    let mut cases = Vec::new();

    // 1. 4PL dose-response with tiny/negative/high-precision constants, bounds, initial overrides, shared global,
    //    and non-default top-level AnalysisSpec metadata (99% CI, APA p-values, stars, study fields, subset).
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Bottom"),
                scope: ParameterScope::Constant(1e-9),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: String::from("Top"),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(97.654_321_09),
                lower_bound: Some(50.000_123),
                upper_bound: Some(150.987_654),
            },
            ParameterRule {
                name: String::from("LogEC50"),
                scope: ParameterScope::Local,
                initial_override: Some(-7.890_123_456),
                lower_bound: Some(-12.5),
                upper_bound: Some(-4.123_456_789),
            },
            ParameterRule {
                name: String::from("HillSlope"),
                scope: ParameterScope::Local,
                initial_override: Some(1.15),
                lower_bound: Some(1e-12),
                upper_bound: Some(5.0),
            },
        ];
        nl.profile_likelihood_ci = false;
        nl.confidence_bands = false;
        nl.prediction_bands = true;
        nl.interpolate_unknowns = true;
        nl.replicates_lack_of_fit_test = true;
        nl.normality_of_residuals = true;
        nl.homoscedasticity_test = true;
        nl.emit_residuals_tab = false;
        nl.emit_covariance_tab = true;
        nl.emit_extra_gof = true;
        nl.flag_r_squared_below = Some(0.875);
        nl.identifiability_mode = Some(IdentifiabilityMode::IdentifyUnstableParameters);
        nl.identify_unstable_parameters = true;
        nl.show_standard_errors = Some(true);
        nl.output_significant_digits = Some(6);
        nl.summary_parameter = Some(String::from("LogEC50"));
        nl.create_summary_graph = true;
        nl.fit_flag_rules = Some(FitFlagRules {
            min_r_squared: Some(0.85),
            min_observations: Some(5),
            max_dependency: Some(0.995),
            min_normality_p: Some(0.025),
            min_runs_or_lof_p: Some(0.01),
            max_rout_outliers: Some(2),
            exclude_flagged_from_summary: true,
        });
        cases.push(fit_case("nl_4pl_tiny_bounds_full_output", SHEET_XY_LOG_4PL, nl, 7).with_meta(SpecMetaOverrides {
            custom_title: Some(String::from("Custom 4PL Constrained")),
            confidence_percent: Some(99.0),
            selected_data_sets: vec![0, 2],
            p_value_format: Some(PValueFormat::Apa),
            show_significance_stars: Some(true),
            experimental_unit: Some(String::from("Well")),
            target_estimand: Some(String::from("LogEC50 shift")),
            study_intent: Some(StudyIntent::PreSpecified),
        }));
    }

    // 2. HookedConstant (InfoConstant & ResultScalar), ColumnTitleConstant, and PerDatasetConstant.
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Vmax"),
                scope: ParameterScope::HookedConstant(HookSource::InfoConstant {
                    info_sheet_id: Some(SheetId::new(SHEET_INFO_CONSTANTS)),
                    constant_name: String::from("MaxPlate"),
                }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: String::from("Km"),
                scope: ParameterScope::Local,
                initial_override: Some(0.000_012_3),
                lower_bound: Some(1e-12),
                upper_bound: Some(500.0),
            },
        ];
        nl.identifiability_mode = Some(IdentifiabilityMode::IdentifyAmbiguousFits);
        nl.show_standard_errors = Some(false);
        cases.push(fit_case("nl_mm_hooked_info_and_tiny_init", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Vmax"),
                scope: ParameterScope::ColumnTitleConstant,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule { name: String::from("Km"), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: None },
        ];
        nl.identifiability_mode = Some(IdentifiabilityMode::ReportAll);
        cases.push(fit_case("nl_mm_col_title_constant", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Vmax"),
                scope: ParameterScope::PerDatasetConstant(vec![(0, 100.0), (1, 120.0), (2, 140.0)]),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule { name: String::from("Km"), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: None },
        ];
        cases.push(fit_case("nl_mm_per_dataset_constant", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("one_phase_decay");
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Plateau"),
                scope: ParameterScope::HookedConstant(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new(SHEET_RES_UPSTREAM),
                    parameter_key: String::from("Km"),
                    data_set_index: Some(0),
                }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: String::from("K"),
                scope: ParameterScope::Constant(0.000_012_3),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ];
        cases.push(fit_case("nl_decay_hooked_result_and_small_const", SHEET_XY_COUNTS, nl, 7));
    }

    // 3. Two-phase decay with all 4 RelationalConstraintOp variants and tiny/precise margins.
    {
        let mut nl = NonlinearFitSpec::new("two_phase_decay");
        nl.relational_constraints = vec![
            RelationalConstraint {
                lhs_param: String::from("KFast"),
                op: RelationalConstraintOp::GreaterThan,
                rhs_param: String::from("KSlow"),
                margin: 1e-6,
            },
            RelationalConstraint {
                lhs_param: String::from("Y0"),
                op: RelationalConstraintOp::GreaterOrEqual,
                rhs_param: String::from("Plateau"),
                margin: 0.123_456_789,
            },
        ];
        cases.push(fit_case("nl_two_phase_relational_gt_ge", SHEET_XY_COUNTS, nl, 7).with_allow_failed(true));
    }
    {
        let mut nl = NonlinearFitSpec::new("two_phase_decay");
        nl.relational_constraints = vec![
            RelationalConstraint {
                lhs_param: String::from("KSlow"),
                op: RelationalConstraintOp::LessThan,
                rhs_param: String::from("KFast"),
                margin: 1e-9,
            },
            RelationalConstraint {
                lhs_param: String::from("Plateau"),
                op: RelationalConstraintOp::LessOrEqual,
                rhs_param: String::from("Y0"),
                margin: 0.0,
            },
        ];
        cases.push(fit_case("nl_two_phase_relational_lt_le", SHEET_XY_COUNTS, nl, 7).with_allow_failed(true));
    }

    // 4. Custom DSL equations (Explicit algebraic, Implicit F(X,Y)=0, First-order ODE) with constraints & tiny constants.
    {
        let mut nl = NonlinearFitSpec::new("custom_hyperbola");
        nl.custom_dsl = Some(String::from("Y = Top * X / (Kd + X)"));
        nl.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("michaelis_menten") });
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Kd"),
                scope: ParameterScope::Local,
                initial_override: Some(3.5),
                lower_bound: Some(1e-9),
                upper_bound: Some(1e4),
            },
            ParameterRule {
                name: String::from("Top"),
                scope: ParameterScope::Constant(115.125),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ];
        cases.push(fit_case("nl_custom_dsl_explicit_with_aicc", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    // 4b. Model with default shared & column-title parameters (`ec50_shift_gaddum_schild`) + initial override (pitfall #36).
    {
        let mut nl = NonlinearFitSpec::new("ec50_shift_gaddum_schild");
        nl.parameter_rules = vec![ParameterRule {
            name: String::from("LogEC50"),
            scope: ParameterScope::SharedGlobal,
            initial_override: Some(-7.5),
            lower_bound: Some(-12.0),
            upper_bound: Some(-3.0),
        }];
        cases.push(fit_case("nl_schild_shared_and_initial_override", SHEET_XY_LOG_4PL, nl, 7).with_allow_failed(true));
    }
    // 4b2. Implicit custom DSL equation + non-preset confidence level (97.5%).
    {
        let mut nl = NonlinearFitSpec::new("custom_implicit");
        nl.custom_dsl = Some(String::from("Y + Km * ln(Y / Y0) - Y0 + Vmax * X = 0"));
        nl.parameter_rules = vec![ParameterRule {
            name: String::from("Km"),
            scope: ParameterScope::Local,
            initial_override: Some(1.5),
            lower_bound: Some(1e-9),
            upper_bound: None,
        }];
        cases.push(
            fit_case("nl_custom_dsl_implicit_97_5_ci", SHEET_XY_LINEAR_CONC, nl, 7)
                .with_allow_failed(true)
                .with_meta(SpecMetaOverrides { confidence_percent: Some(97.5), ..Default::default() }),
        );
    }
    // 4c. Legacy comparison/identifiability fields (`comparison` without `comparison_question`, `identify_unstable_parameters` without `identifiability_mode`).
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.comparison_question =
            Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("log_agonist_vs_response_3pl") });
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.identify_unstable_parameters = true;
        nl.flag_r_squared_below = Some(0.876_543_21);
        nl.outlier_handling = OutlierHandling::Eliminate;
        cases.push(fit_case("nl_legacy_comparison_and_unstable_flag", SHEET_XY_LOG_4PL, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("custom_ode_decay");
        nl.custom_dsl = Some(String::from("dy/dt = -k_el * Y\ny(0) = Y0"));
        nl.parameter_rules = vec![ParameterRule {
            name: String::from("k_el"),
            scope: ParameterScope::Local,
            initial_override: Some(0.25),
            lower_bound: Some(1e-6),
            upper_bound: Some(10.0),
        }];
        cases.push(fit_case("nl_custom_dsl_ode", SHEET_XY_COUNTS, nl, 7));
    }

    // 5. Multiple-Variables source table (exercises the 8th `Data` tab `fit.tab.data`!).
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.mv_x_columns = vec![2];
        nl.mv_y_columns = vec![3, 4];
        nl.mv_group_columns = vec![0];
        nl.max_iters = 750;
        cases.push(fit_case("nl_mv_source_data_tab", SHEET_MV_LONG, nl, 8));
    }

    cases
}

fn build_nonlinear_compare_weight_range_cases() -> Vec<SavedDialogCase> {
    let mut cases = Vec::new();

    // 1. Compare tab: Extra-SS F (nested AlternativeEquation) + VsControl parameter contrasts with subset.
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.comparison_question =
            Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("log_agonist_vs_response_3pl") });
        nl.prefer_well_defined_fit = true;
        nl.parameter_contrasts = Some(CurveParameterContrastSpec {
            family: CurveContrastFamily::VsControl { control_dataset_index: 2 },
            adjustment: CurveContrastAdjustment::BenjaminiHochbergFdr,
            prefer_profile_ci: false,
            potency_ratio_direction: PotencyRatioDirection::FoldChangeBOverA,
            include_parallelism_test: false,
        });
        cases.push(fit_case("nl_cmp_extra_f_nested_and_vs_control_subset", SHEET_XY_LOG_4PL, nl, 7).with_meta(SpecMetaOverrides {
            selected_data_sets: vec![1, 2],
            confidence_percent: Some(90.0),
            p_value_format: Some(PValueFormat::Nejm),
            ..Default::default()
        }));
    }

    // 2. Compare tab: AICc with non-nested alternative equation + AllPairs Unadjusted contrasts.
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        nl.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("straight_line") });
        nl.parameter_contrasts = Some(CurveParameterContrastSpec {
            family: CurveContrastFamily::AllPairs,
            adjustment: CurveContrastAdjustment::Unadjusted,
            prefer_profile_ci: true,
            potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
            include_parallelism_test: true,
        });
        cases.push(fit_case("nl_cmp_aicc_non_nested_and_all_pairs", SHEET_XY_LINEAR_CONC, nl, 7));
    }

    // 3. Compare tab: ParameterInvarianceAcrossDatasets + SingleGlobalCurveVsSeparate + ParameterEqualsTheoretical (tiny & exact!).
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.comparison_question =
            Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec![String::from("HillSlope"), String::from("Top")] });
        cases.push(fit_case("nl_cmp_param_invariance", SHEET_XY_LOG_4PL, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        nl.comparison_question = Some(ModelComparisonQuestion::SingleGlobalCurveVsSeparate);
        cases.push(fit_case("nl_cmp_single_global_vs_separate", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.comparison_question =
            Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 1.000_000_123 });
        cases.push(fit_case("nl_cmp_param_equals_theoretical_precise", SHEET_XY_LOG_4PL, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.comparison_question = Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("Km"), theoretical_value: 1e-9 });
        cases.push(fit_case("nl_cmp_param_equals_theoretical_tiny", SHEET_XY_LINEAR_CONC, nl, 7));
    }

    // 4. Weight tab: PoissonDeviance + LRT nested comparison, RobustCauchy, ROUT (IdentifyAndCountOnly vs Eliminate + cleaned tab),
    //    and every WeightingScheme (RelativeSquare, Relative, GeneralPowerY, InverseX, InverseX2, ObservedSd), PredictedY IRLS,
    //    RowMeansOnly, and every ConvergenceStrictness!
    {
        let mut nl = NonlinearFitSpec::new("one_phase_decay");
        nl.method = FitMethod::PoissonDeviance;
        nl.comparison_method = Some(ModelComparisonMethod::LikelihoodRatioTest);
        nl.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("horizontal_line") });
        nl.convergence_strictness = ConvergenceStrictness::Strict;
        cases.push(fit_case("nl_wt_poisson_lrt_strict", SHEET_XY_COUNTS, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.method = FitMethod::RobustCauchy;
        nl.weighting = WeightingScheme::RelativeSquare;
        nl.weighting_source = WeightingSource::ObservedY;
        nl.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
        nl.convergence_strictness = ConvergenceStrictness::Quick;
        cases.push(fit_case("nl_wt_robust_rel_sq_row_means_quick", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 2.5 };
        nl.outlier_handling = OutlierHandling::IdentifyAndCountOnly;
        nl.emit_cleaned_data_tab = true;
        nl.weighting = WeightingScheme::Relative;
        nl.weighting_source = WeightingSource::PredictedY;
        nl.convergence_strictness = ConvergenceStrictness::Medium;
        cases.push(fit_case("nl_wt_rout_count_only_predicted_y_medium", SHEET_XY_LOG_4PL, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 0.5 };
        nl.outlier_handling = OutlierHandling::Eliminate;
        nl.emit_cleaned_data_tab = true;
        nl.weighting = WeightingScheme::InverseX2;
        cases.push(fit_case("nl_wt_rout_eliminate_inv_x2", SHEET_XY_LOG_4PL, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.weighting = WeightingScheme::GeneralPowerY(1.75);
        cases.push(fit_case("nl_wt_general_power_y", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.weighting = WeightingScheme::InverseX;
        cases.push(fit_case("nl_wt_inverse_x", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.weighting = WeightingScheme::ObservedSd;
        cases.push(fit_case("nl_wt_observed_sd_summary", SHEET_XY_SUMMARY, nl, 7));
    }

    // 5. Range tab: high-precision X range filter (CB-1908 style), tiny bounds, one-sided bounds,
    //    Y range filter, plot_function_only + plot_x_min/max, plot_distribution, custom max_iters, Custom PValueFormat.
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.x_range_filter = Some((Some(-10.123_456_789), Some((3e-5_f64).log10())));
        nl.y_range_filter = Some((Some(0.0), Some(115.5)));
        nl.plot_x_min = Some(-11.5);
        nl.plot_x_max = Some(-4.25);
        nl.max_iters = 2400;
        cases.push(fit_case("nl_range_exact_x_y_plot_bounds", SHEET_XY_LOG_4PL, nl, 7).with_meta(SpecMetaOverrides {
            p_value_format: Some(PValueFormat::Custom { decimals: 5, scientific_below: Some(1e-6) }),
            ..Default::default()
        }));
    }
    {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.x_range_filter = Some((Some(1e-9), None));
        nl.plot_function_only = true;
        nl.plot_x_min = Some(1e-9);
        nl.plot_x_max = Some(50.0);
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Vmax"),
                scope: ParameterScope::Constant(100.0),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: String::from("Km"),
                scope: ParameterScope::Constant(5e-6),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ];
        cases.push(fit_case("nl_range_one_sided_plot_function_only", SHEET_XY_LINEAR_CONC, nl, 7));
    }
    {
        let mut nl = NonlinearFitSpec::new("gaussian");
        nl.plot_function_only = true;
        nl.plot_x_min = Some(-4.0);
        nl.plot_x_max = Some(4.0);
        nl.plot_distribution = Some(TheoreticalDistributionSpec {
            family: TheoreticalDistributionFamily::StudentT,
            parameters: vec![12.0],
            parameter_hooks: vec![None],
            tail_shade: DistributionTailShade::TwoTailed { lower: -2.1788, upper: 2.1788 },
            cumulative: true,
        });
        cases.push(fit_case("nl_plot_theoretical_distribution", SHEET_XY_LOG_4PL, nl, 7));
    }

    // 6. Seeded multi-model sweep across diverse built-in families.
    let mut rng = SeededRng::new(0x4649_5453_5045_0002);
    let model_pool = [
        ("polynomial_2", SHEET_XY_LINEAR_CONC),
        ("gaussian", SHEET_XY_LOG_4PL),
        ("one_site_specific_binding", SHEET_XY_LINEAR_CONC),
        ("allosteric_sigmoidal_kinetics", SHEET_XY_LINEAR_CONC),
        ("boltzmann_sigmoid", SHEET_XY_LOG_4PL),
        ("power_law", SHEET_XY_LINEAR_CONC),
    ];
    let weight_pool = [WeightingScheme::None, WeightingScheme::RelativeSquare, WeightingScheme::Relative, WeightingScheme::InverseX2];
    let conv_pool = [ConvergenceStrictness::Default, ConvergenceStrictness::Quick, ConvergenceStrictness::Medium, ConvergenceStrictness::Strict];
    let ident_pool = [
        None,
        Some(IdentifiabilityMode::IdentifyUnstableParameters),
        Some(IdentifiabilityMode::IdentifyAmbiguousFits),
        Some(IdentifiabilityMode::ReportAll),
    ];
    for (idx, &(eq_id, sheet)) in model_pool.iter().enumerate() {
        let mut nl = NonlinearFitSpec::new(eq_id);
        nl.weighting = *rng.choose(&weight_pool);
        nl.convergence_strictness = *rng.choose(&conv_pool);
        nl.identifiability_mode = *rng.choose(&ident_pool);
        nl.identify_unstable_parameters = nl.identifiability_mode == Some(IdentifiabilityMode::IdentifyUnstableParameters);
        nl.profile_likelihood_ci = rng.next_bool();
        nl.confidence_bands = rng.next_bool();
        nl.prediction_bands = rng.next_bool();
        nl.normality_of_residuals = rng.next_bool();
        nl.emit_covariance_tab = rng.next_bool();
        nl.max_iters = 500 + rng.next_usize(10) * 150;
        cases.push(fit_case(format!("nl_seeded_family_{idx}_{eq_id}"), sheet, nl, 7).with_allow_failed(true));
    }

    // Cover remaining witness enum variants in case metadata checks.
    let _ = witness_dist_family(TheoreticalDistributionFamily::Normal);
    let _ = witness_dist_family(TheoreticalDistributionFamily::FisherF);
    let _ = witness_dist_family(TheoreticalDistributionFamily::ChiSquare);
    let _ = witness_dist_family(TheoreticalDistributionFamily::Binomial);
    let _ = witness_dist_family(TheoreticalDistributionFamily::Poisson);
    let _ = witness_tail_shade(DistributionTailShade::None);
    let _ = witness_tail_shade(DistributionTailShade::LowerTail { cutoff: -1.96 });
    let _ = witness_tail_shade(DistributionTailShade::UpperTail { cutoff: 1.96 });
    let _ = witness_tail_shade(DistributionTailShade::Between { lower: -1.0, upper: 1.0 });
    let _ = witness_contrast_adj(CurveContrastAdjustment::Holm);
    let _ = HookSource::FileConstant(FileConstantKind::CurveBookVersion);

    cases
}

#[test]
fn untouched_nonlinear_fit_models_and_constraints_dot_comma_and_cancel() {
    let cases = build_nonlinear_models_and_constraints_cases();
    run_case_batch("nl-models", &cases, "en", true);
}

#[test]
fn untouched_nonlinear_fit_models_and_constraints_comma_semicolon() {
    let cases = build_nonlinear_models_and_constraints_cases();
    run_case_batch("nl-models-de", &cases, "de", false);
}

#[test]
fn untouched_nonlinear_fit_compare_weight_range_dot_comma_and_cancel() {
    let cases = build_nonlinear_compare_weight_range_cases();
    run_case_batch("nl-cmp-wt-rng", &cases, "en", true);
}

#[test]
fn untouched_nonlinear_fit_compare_weight_range_comma_semicolon() {
    let cases = build_nonlinear_compare_weight_range_cases();
    run_case_batch("nl-cmp-wt-rng-de", &cases, "de", false);
}

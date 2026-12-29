#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Adversarial untouched-dialog guards for curve-fitting & transform dialogs:
//! 1. Scroll-inclusive focus + blur on every visible textbox/spinbutton/disclosure in `en` and `de`
//!    with `>2`-decimal, repeating, scientific, and subnormal floats (`137.125`, `1/3`, `1e-9`, `5e-324`).
//! 2. `Apply` -> verify open & identical -> `OK` -> verify closed & identical -> re-open -> `OK`.
//! 3. Confirming `TransformValues` with a saved `pharmacology_preset` directly from the `Standard Functions` tab.
//! 4. Cross-open state-leak guards (`open A -> visit tabs -> Cancel -> open B -> visit tabs -> OK`)
//!    and standalone-to-edit leak guards (`open standalone dirty -> Cancel -> open saved edit -> OK`).

use crate::prelude::*;
use curvebook_doc::{
    AreaUnderCurveSpec, AsymmetricCiTransformPolicy, AucBaseline, AucReplicateMode, BaselineKind, BaselineOperation, ColumnSimulationSpec,
    CurveCalculusOp, CurveCalculusSpec, DemingErrorSpec, DerivedColumnFormula, ErrorPropagationMode, ExtractColumnRef, ExtractRoleBindings,
    FitFlagRules, FitMethod, HookSource, IdentifiabilityMode, LinearRegressionSpec, LowessPreset, MathTransformPreset, ModelComparisonMethod,
    ModelComparisonQuestion, ModelComparisonSpec, NonlinearFitSpec, NormalizeAnchor, OutlierHandling, ParameterRule, ParameterScope,
    PharmacologyTransformPreset, RelationalConstraint, RelationalConstraintOp, ReplicateFitMode, RowStatisticsSpec, RowSummaryKind,
    SimpleLogisticSpec, SimulationMode, SimulationNoise, SplineLowessMethod, SplineLowessSpec, TableKind, TransformAnalysisSpec, WeightingScheme,
    WeightingSource,
};
use curvebook_math::PValueFormat;

use super::{
    DialogExitAction, RoundTripOptions, SHEET_COL_4, SHEET_GRP_3X4, SHEET_INFO_CONSTANTS, SHEET_MV_LONG, SHEET_XY_BINARY, SHEET_XY_DOSE_ZERO,
    SHEET_XY_LINEAR_CONC, SHEET_XY_LOG_4PL, SHEET_XY_SINGLE_ZERO, SavedDialogCase, SpecMetaOverrides, build_fixture_app,
    run_untouched_round_trip_with_options, save_case_via_command,
};

struct AdversarialCase {
    case: SavedDialogCase,
    min_focused_inputs: usize,
    stay_on_last_tab: bool,
}

fn build_high_precision_transform_cases() -> Vec<AdversarialCase> {
    vec![
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_math_precise_k_and_zero_x",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-9 }),
                    y_transform: Some(MathTransformPreset::LinearScale { slope: 1.0 / 3.0, intercept: 0.0 }),
                    error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                    pharmacology_preset: None,
                    interchange_xy: false,
                    zero_x_substitute: Some(137.125e-9),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::AsymmetricEndpoints,
                }),
            )
            .with_min_tabs(2),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_math_general_affine_and_subnormal_zero",
                SHEET_XY_SINGLE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: Some(MathTransformPreset::Log10),
                    y_transform: Some(MathTransformPreset::LinearScale { slope: 137.125, intercept: -1.0 / 7.0 }),
                    error_propagation: ErrorPropagationMode::ReplicateEndpoints,
                    pharmacology_preset: None,
                    interchange_xy: true,
                    zero_x_substitute: Some(1.0 / 3.0),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::Omit,
                }),
            )
            .with_min_tabs(2),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_math_pharmacology_confirm_from_standard_tab",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: None,
                    y_transform: None,
                    error_propagation: ErrorPropagationMode::ReplicateEndpoints,
                    pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                    interchange_xy: false,
                    zero_x_substitute: Some(1e-9),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
                }),
            )
            .with_min_tabs(2),
            min_focused_inputs: 2,
            stay_on_last_tab: true,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_math_pharmacology_hill_precise_ymax_confirm_from_standard_tab",
                SHEET_XY_SINGLE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: None,
                    y_transform: None,
                    error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                    pharmacology_preset: Some(PharmacologyTransformPreset::Hill { y_max: Some(137.125) }),
                    interchange_xy: false,
                    zero_x_substitute: Some(1.0 / 3.0),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
                }),
            )
            .with_min_tabs(2),
            min_focused_inputs: 2,
            stay_on_last_tab: true,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_normalize_precise_fixed_anchors",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(1e-9),
                    hundred_anchor: NormalizeAnchor::FixedValue(137.125),
                    output_percent: false,
                    per_data_set: false,
                }),
            ),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_normalize_repeating_and_subnormal_fixed_anchors",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(5e-324),
                    hundred_anchor: NormalizeAnchor::FixedValue(1.0 / 3.0),
                    output_percent: true,
                    per_data_set: true,
                }),
            ),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_remove_baseline_precise_constant_and_legacy_cols",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0],
                    operation: BaselineOperation::PercentChange,
                    baseline_kind: Some(BaselineKind::Constant(137.125)),
                    retain_unselected_columns: true,
                }),
            ),
            min_focused_inputs: 1,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_remove_baseline_repeating_constant_and_explicit_rowwise",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0, 1],
                    operation: BaselineOperation::Ratio,
                    baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0, 1])),
                    retain_unselected_columns: false,
                }),
            ),
            min_focused_inputs: 0,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_remove_baseline_subnormal_constant",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![],
                    operation: BaselineOperation::Difference,
                    baseline_kind: Some(BaselineKind::Constant(1.0 / 3.0)),
                    retain_unselected_columns: false,
                }),
            ),
            min_focused_inputs: 1,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_remove_baseline_row_range",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0],
                    operation: BaselineOperation::Add,
                    baseline_kind: Some(BaselineKind::RowRangeMean { start_row: 1, end_row: 4 }),
                    retain_unselected_columns: true,
                }),
            ),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_prune_rows_above_ui_cap",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows: 1500, average_window: true }),
            ),
            min_focused_inputs: 1,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_extract_rearrange_mv_roles_empty_selected",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("[Dose] >= 1.0")),
                    target_archetype: TableKind::Grouped,
                    derived_columns: vec![DerivedColumnFormula::new("Scaled", "[Response] * 1.125")],
                    complete_rows_only: true,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: true,
                    roles: Some(ExtractRoleBindings {
                        row_factor: Some(ExtractColumnRef::Name(String::from("Group"))),
                        column_factor: Some(ExtractColumnRef::Name(String::from("Batch"))),
                        response: Some(ExtractColumnRef::Name(String::from("Scaled"))),
                        subject: Some(ExtractColumnRef::Name(String::from("Subject"))),
                        ..Default::default()
                    }),
                }),
            )
            .with_min_tabs(2)
            .with_meta(SpecMetaOverrides { selected_data_sets: vec![0, 2, 3], ..Default::default() }),
            min_focused_inputs: 0,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_mv_filter_4tab_focus_blur",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("[Dose] > 0.5 && [Response] > 10")),
                    target_archetype: TableKind::MultipleVariables,
                    derived_columns: vec![DerivedColumnFormula::new("LogDose", "log10([Dose])")],
                    complete_rows_only: false,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: false,
                    roles: None,
                }),
            )
            .with_min_tabs(4),
            min_focused_inputs: 3,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_simulate_high_precision_floats",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                    seed: 987_654_321,
                    row_count: 15,
                    replicates: 2,
                    x_min: 1.0 / 3.0,
                    x_max: 137.125,
                    equation_id: String::from("michaelis_menten"),
                    parameters: vec![(String::from("Vmax"), 137.125), (String::from("Km"), 1.0 / 3.0)],
                    noise: SimulationNoise::Gaussian { sd: 1e-9 },
                    simulation_mode: None,
                }),
            ),
            min_focused_inputs: 8,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_random_sample_large_seed",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
                    seed: u64::MAX - 42,
                    sample_size: 4,
                    stratify_column: Some(0),
                    proportional_allocation: false,
                }),
            ),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
    ]
}

fn build_high_precision_nonlinear_fit_cases() -> Vec<AdversarialCase> {
    let mut cases = Vec::new();

    // 1. 4PL packing >2-decimal / repeating / scientific / irrational floats into EVERY fit_modal textbox.
    {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Bottom"),
                scope: ParameterScope::Constant(1.234_567_89e-9),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: String::from("Top"),
                scope: ParameterScope::SharedGlobal,
                initial_override: Some(137.125),
                lower_bound: Some(1.0 / 3.0),
                upper_bound: Some(250.123_456_789),
            },
            ParameterRule {
                name: String::from("LogEC50"),
                scope: ParameterScope::Local,
                initial_override: Some(-7.123_456_789),
                lower_bound: Some(-11.987_654_321),
                upper_bound: Some((3e-5_f64).log10()),
            },
            ParameterRule {
                name: String::from("HillSlope"),
                scope: ParameterScope::Local,
                initial_override: Some(1.0 / 3.0 + 1.0),
                lower_bound: Some(1e-9),
                upper_bound: Some(5.125),
            },
        ];
        nl.relational_constraints = vec![RelationalConstraint {
            lhs_param: String::from("Top"),
            op: RelationalConstraintOp::GreaterThan,
            rhs_param: String::from("Bottom"),
            margin: 1.0 / 3.0,
        }];
        nl.x_range_filter = Some((Some(-10.123_456_789), Some((3e-5_f64).log10())));
        nl.comparison = Some(ModelComparisonSpec::Aicc { alternative_equation_id: String::from("straight_line") });
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        nl.comparison_question =
            Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 1.0 / 3.0 + 1.0 });
        nl.flag_r_squared_below = Some(1.0 - 1.0 / 7.0);
        nl.identifiability_mode = Some(IdentifiabilityMode::IdentifyAmbiguousFits);
        nl.fit_flag_rules = Some(FitFlagRules { min_r_squared: Some(0.875), ..FitFlagRules::default() });
        nl.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.25 };
        nl.outlier_handling = OutlierHandling::IdentifyAndCountOnly;
        nl.weighting = WeightingScheme::RelativeSquare;
        nl.weighting_source = WeightingSource::ObservedY;
        nl.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
        nl.output_significant_digits = Some(7);
        cases.push(AdversarialCase {
            case: SavedDialogCase::new("adv_fit_4pl_all_textboxes_high_precision", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl)))
                .with_min_tabs(7)
                .with_meta(SpecMetaOverrides {
                    confidence_percent: Some(99.0),
                    p_value_format: Some(PValueFormat::Apa),
                    show_significance_stars: Some(true),
                    ..Default::default()
                }),
            min_focused_inputs: 12,
            stay_on_last_tab: false,
        });
    }

    // 2. Custom DSL equation with subnormal constant + MV Data tab (8 tabs).
    {
        let mut nl = NonlinearFitSpec::new("custom_mm_adv");
        nl.custom_dsl = Some(String::from("Y = Vmax * X / (Km + X)"));
        nl.mv_x_columns = vec![2];
        nl.mv_y_column = Some(3);
        nl.mv_group_columns = vec![0];
        nl.parameter_rules = vec![
            ParameterRule {
                name: String::from("Vmax"),
                scope: ParameterScope::Local,
                initial_override: Some(137.125),
                lower_bound: Some(5e-324),
                upper_bound: Some(500.375),
            },
            ParameterRule {
                name: String::from("Km"),
                scope: ParameterScope::Constant(1.0 / 3.0 + 3.0),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ];
        nl.flag_r_squared_below = Some(0.912_345_678);
        cases.push(AdversarialCase {
            case: SavedDialogCase::new("adv_fit_mv_custom_dsl_high_precision", SHEET_MV_LONG, AnalysisKind::NonlinearRegression(Box::new(nl)))
                .with_min_tabs(8),
            min_focused_inputs: 5,
            stay_on_last_tab: false,
        });
    }

    cases
}

fn build_high_precision_curve_analysis_cases() -> Vec<AdversarialCase> {
    vec![
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_linear_reg_high_precision",
                SHEET_XY_LINEAR_CONC,
                AnalysisKind::LinearRegression(LinearRegressionSpec {
                    deming_model_ii: false,
                    fixed_point: Some((1e-9, -1.0 / 3.0)),
                    x_range_filter: Some((Some(1.0 / 3.0), Some(137.125))),
                    plot_x_min: Some(1.0 / 7.0),
                    plot_x_max: Some(137.125),
                    plot_segments: Some(250),
                    working_hotelling_bands: true,
                    prediction_bands: true,
                    ..LinearRegressionSpec::default()
                }),
            )
            .with_min_tabs(4),
            min_focused_inputs: 4,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_linear_deming_high_precision",
                SHEET_XY_LINEAR_CONC,
                AnalysisKind::LinearRegression(LinearRegressionSpec {
                    deming_model_ii: true,
                    deming_error: DemingErrorSpec::StandardDeviations { sd_x: 1e-6, sd_y: 137.125 },
                    ..LinearRegressionSpec::default()
                }),
            )
            .with_min_tabs(4),
            min_focused_inputs: 2,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_spline_lowess_high_precision",
                SHEET_XY_LINEAR_CONC,
                AnalysisKind::FitSplineLowess(SplineLowessSpec {
                    method: SplineLowessMethod::Lowess,
                    segment_count: 350,
                    lowess_preset: LowessPreset::Fine,
                    lowess_fraction: Some(1.0 / 3.0),
                    lowess_robustness_iters: 4,
                    plot_x_min: Some(1.0 / 7.0),
                    plot_x_max: Some(137.125),
                    emit_curve_coordinates_tab: true,
                    ..SplineLowessSpec::default()
                }),
            )
            .with_min_tabs(3),
            min_focused_inputs: 1,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_simple_logistic_high_precision",
                SHEET_XY_BINARY,
                AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec {
                    emit_row_classification: false,
                    confidence_bands: false,
                    classification_cutoff: 1.0 / 3.0,
                    plot_x_min: Some(1.0 / 7.0),
                    plot_x_max: Some(137.125),
                    plot_segments: Some(150),
                }),
            )
            .with_min_tabs(3),
            min_focused_inputs: 1,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_curve_calculus_integral_high_precision",
                SHEET_XY_LINEAR_CONC,
                AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::CumulativeIntegral { baseline: 137.125 } }),
            )
            .with_min_tabs(2),
            min_focused_inputs: 0,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_auc_high_precision",
                SHEET_XY_LINEAR_CONC,
                AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
                    baseline: AucBaseline::Fixed { value: 137.125 },
                    x_min: Some(1.0 / 3.0),
                    x_max: Some(32.125),
                    independent_time_points: true,
                    replicate_mode: Some(AucReplicateMode::IndependentCohortsBailer),
                    min_peak_height: 0.125,
                    min_area_fraction: 0.075,
                }),
            )
            .with_min_tabs(3),
            min_focused_inputs: 1,
            stay_on_last_tab: false,
        },
        AdversarialCase {
            case: SavedDialogCase::new(
                "adv_row_stats_percentile_high_precision",
                SHEET_GRP_3X4,
                AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianPercentiles, upper_percentile: Some(92.125) }),
            )
            .with_min_tabs(2),
            min_focused_inputs: 0,
            stay_on_last_tab: false,
        },
    ]
}

fn run_adversarial_batch(suite_name: &str, cases: &[AdversarialCase], locale: &str) {
    let mut app = build_fixture_app(locale);
    let mut saved = Vec::with_capacity(cases.len());
    let mut failures = Vec::new();

    for (idx, item) in cases.iter().enumerate() {
        let res_id = format!("res-{suite_name}-{locale}-{idx}");
        match save_case_via_command(&mut app, &res_id, &item.case) {
            Ok(sid) => saved.push((sid, item)),
            Err(err) => failures.push(err),
        }
    }

    let mut driver = make_commit_driver(app);
    for (sid, item) in &saved {
        let opts = RoundTripOptions {
            action: DialogExitAction::ConfirmOk,
            focus_blur_inputs: true,
            click_apply_first: true,
            stay_on_last_visited_tab: item.stay_on_last_tab,
        };
        match run_untouched_round_trip_with_options(&mut driver, sid, &item.case, locale, opts) {
            Ok(stats) => {
                if stats.focused_inputs < item.min_focused_inputs {
                    failures.push(format!(
                        "[{} | locale={locale}] expected >= {} focused+blurred inputs, got {}",
                        item.case.label, item.min_focused_inputs, stats.focused_inputs
                    ));
                }
                if !stats.applied {
                    failures.push(format!("[{} | locale={locale}] expected modal.apply to be present and exercised", item.case.label));
                }
            }
            Err(err) => {
                failures.push(err);
                continue;
            }
        }
        // Re-open the exact same result sheet after confirm and verify untouched OK again.
        let reopen_opts = RoundTripOptions {
            action: DialogExitAction::ConfirmOk,
            focus_blur_inputs: false,
            click_apply_first: false,
            stay_on_last_visited_tab: item.stay_on_last_tab,
        };
        if let Err(err) = run_untouched_round_trip_with_options(&mut driver, sid, &item.case, locale, reopen_opts) {
            failures.push(format!("[re-open after confirm] {err}"));
        }
    }

    assert!(
        failures.is_empty(),
        "{suite_name} (locale={locale}): {} failure(s) out of {} case(s):\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n\n")
    );
}

#[test]
fn adversarial_focus_blur_apply_reopen_transforms_en_and_de() {
    let cases = build_high_precision_transform_cases();
    for locale in ["en", "de"] {
        run_adversarial_batch("adv-tr", &cases, locale);
    }
}

#[test]
fn adversarial_focus_blur_apply_reopen_nonlinear_fit_en_and_de() {
    let cases = build_high_precision_nonlinear_fit_cases();
    for locale in ["en", "de"] {
        run_adversarial_batch("adv-fit", &cases, locale);
    }
}

#[test]
fn adversarial_focus_blur_apply_reopen_curve_analyses_en_and_de() {
    let cases = build_high_precision_curve_analysis_cases();
    for locale in ["en", "de"] {
        run_adversarial_batch("adv-curve", &cases, locale);
    }
}

#[test]
fn adversarial_cross_open_cancel_then_open_and_standalone_leak_guards() {
    let pairs: Vec<(&str, SavedDialogCase, SavedDialogCase)> = vec![
        (
            "math_pharm_to_standard",
            SavedDialogCase::new(
                "pair_a_math_lb",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: None,
                    y_transform: None,
                    error_propagation: ErrorPropagationMode::ReplicateEndpoints,
                    pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
                    interchange_xy: false,
                    zero_x_substitute: Some(1e-9),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
                }),
            )
            .with_min_tabs(2),
            SavedDialogCase::new(
                "pair_b_math_std",
                SHEET_XY_SINGLE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: Some(MathTransformPreset::Log10),
                    y_transform: Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: 1e-9 }),
                    error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
                    pharmacology_preset: None,
                    interchange_xy: true,
                    zero_x_substitute: Some(137.125e-6),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::Omit,
                }),
            )
            .with_min_tabs(2),
        ),
        (
            "extract_to_mv_filter",
            SavedDialogCase::new(
                "pair_a_extract_mv",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("[Dose] > 0.5")),
                    target_archetype: TableKind::Grouped,
                    derived_columns: Vec::new(),
                    complete_rows_only: true,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: true,
                    roles: Some(ExtractRoleBindings {
                        row_factor: Some(ExtractColumnRef::Name(String::from("Group"))),
                        column_factor: Some(ExtractColumnRef::Name(String::from("Batch"))),
                        response: Some(ExtractColumnRef::Name(String::from("Response"))),
                        subject: Some(ExtractColumnRef::Name(String::from("Subject"))),
                        ..Default::default()
                    }),
                }),
            )
            .with_min_tabs(2),
            SavedDialogCase::new(
                "pair_b_mv_filter",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("[Response] > 15")),
                    target_archetype: TableKind::MultipleVariables,
                    derived_columns: vec![DerivedColumnFormula::new("HalfResp", "[Response] / 2")],
                    complete_rows_only: false,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: false,
                    roles: None,
                }),
            )
            .with_min_tabs(4),
        ),
        (
            "baseline_constant_to_explicit_rowwise",
            SavedDialogCase::new(
                "pair_a_rb_const",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0],
                    operation: BaselineOperation::Difference,
                    baseline_kind: Some(BaselineKind::Constant(137.125)),
                    retain_unselected_columns: true,
                }),
            ),
            SavedDialogCase::new(
                "pair_b_rb_rowwise",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0, 1],
                    operation: BaselineOperation::PercentChange,
                    baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0, 1])),
                    retain_unselected_columns: false,
                }),
            ),
        ),
        (
            "normalize_fixed_to_hooked",
            SavedDialogCase::new(
                "pair_a_norm_fixed",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(137.125),
                    hundred_anchor: NormalizeAnchor::FixedValue(500.375),
                    output_percent: false,
                    per_data_set: false,
                }),
            ),
            SavedDialogCase::new(
                "pair_b_norm_hooked",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                        info_sheet_id: Some(SheetId::new(SHEET_INFO_CONSTANTS)),
                        constant_name: String::from("MinPlate"),
                    }),
                    hundred_anchor: NormalizeAnchor::ControlColumnMean { column: 1 },
                    output_percent: true,
                    per_data_set: true,
                }),
            ),
        ),
        (
            "simulate_column_to_xy",
            SavedDialogCase::new(
                "pair_a_sim_col",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                    seed: 101,
                    row_count: 10,
                    replicates: 1,
                    x_min: 0.0,
                    x_max: 0.0,
                    equation_id: String::new(),
                    parameters: Vec::new(),
                    noise: SimulationNoise::None,
                    simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
                        column_means: vec![10.125, 20.375],
                        within_sd: 1.25,
                        ..Default::default()
                    })),
                }),
            ),
            SavedDialogCase::new(
                "pair_b_sim_xy",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                    seed: 202,
                    row_count: 12,
                    replicates: 2,
                    x_min: 1.0 / 3.0,
                    x_max: 137.125,
                    equation_id: String::from("michaelis_menten"),
                    parameters: vec![(String::from("Vmax"), 137.125), (String::from("Km"), 1.0 / 3.0)],
                    noise: SimulationNoise::Gaussian { sd: 1e-9 },
                    simulation_mode: None,
                }),
            ),
        ),
        (
            "fit_mv_dsl_to_xy_4pl",
            {
                let mut nl = NonlinearFitSpec::new("custom_cross_a");
                nl.custom_dsl = Some(String::from("Y = Vmax * X / (Km + X)"));
                nl.mv_x_columns = vec![2];
                nl.mv_y_column = Some(3);
                nl.mv_group_columns = vec![0];
                nl.flag_r_squared_below = Some(0.912_345);
                SavedDialogCase::new("pair_a_fit_mv_dsl", SHEET_MV_LONG, AnalysisKind::NonlinearRegression(Box::new(nl))).with_min_tabs(8)
            },
            {
                let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
                nl.parameter_rules = vec![ParameterRule {
                    name: String::from("Bottom"),
                    scope: ParameterScope::Constant(1e-9),
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                }];
                nl.x_range_filter = Some((Some(-10.125), Some((3e-5_f64).log10())));
                nl.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
                SavedDialogCase::new("pair_b_fit_xy_4pl", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl))).with_min_tabs(7)
            },
        ),
    ];

    for locale in ["en", "de"] {
        let mut app = build_fixture_app(locale);
        let mut saved_pairs = Vec::new();
        for (idx, (name, case_a, case_b)) in pairs.iter().enumerate() {
            let sid_a = save_case_via_command(&mut app, &format!("res-xopen-a-{locale}-{idx}"), case_a).expect("save A");
            let sid_b = save_case_via_command(&mut app, &format!("res-xopen-b-{locale}-{idx}"), case_b).expect("save B");
            saved_pairs.push((*name, sid_a, case_a, sid_b, case_b));
        }
        let mut driver = make_commit_driver(app);
        let mut failures = Vec::new();

        for (name, sid_a, case_a, sid_b, case_b) in &saved_pairs {
            // Open A -> visit tabs + focus/blur -> Cancel.
            let cancel_opts = RoundTripOptions {
                action: DialogExitAction::Cancel,
                focus_blur_inputs: true,
                click_apply_first: false,
                stay_on_last_visited_tab: false,
            };
            if let Err(err) = run_untouched_round_trip_with_options(&mut driver, sid_a, case_a, locale, cancel_opts) {
                failures.push(format!("[pair={name} step=cancel-A] {err}"));
                continue;
            }
            // Immediately open B -> visit tabs + focus/blur -> Apply -> OK.
            let ok_opts = RoundTripOptions {
                action: DialogExitAction::ConfirmOk,
                focus_blur_inputs: true,
                click_apply_first: true,
                stay_on_last_visited_tab: false,
            };
            if let Err(err) = run_untouched_round_trip_with_options(&mut driver, sid_b, case_b, locale, ok_opts) {
                failures.push(format!("[pair={name} step=ok-B] {err}"));
            }
            // Immediately open B -> Cancel -> open A -> OK (reverse direction!).
            if let Err(err) = run_untouched_round_trip_with_options(&mut driver, sid_b, case_b, locale, cancel_opts) {
                failures.push(format!("[pair={name} step=cancel-B] {err}"));
                continue;
            }
            if let Err(err) = run_untouched_round_trip_with_options(&mut driver, sid_a, case_a, locale, ok_opts) {
                failures.push(format!("[pair={name} step=ok-A] {err}"));
            }
        }

        // Standalone-to-edit state leak check 1: standalone Normalize with `create_new_graph = true` -> Cancel -> edit Normalize -> OK.
        let norm_sid = saved_pairs[3].1.clone();
        let norm_case = saved_pairs[3].2;
        let graphs_before = driver.state().app.document().graph_sheets.len();
        driver.state_mut().app.egui_views.transform_modals.open_kind = Some(TransformModalKind::Normalize);
        driver.state_mut().app.egui_views.transform_modals.target_sheet_id = Some(SheetId::new(SHEET_COL_4));
        sync_app_to_driver(&mut driver);
        scroll_modal_until_visible(&mut driver, "edit.transform.normalize.create_graph");
        if driver.frame_meta().find_by_widget_id("edit.transform.normalize.create_graph").is_none() {
            failures.push(format!("[standalone-norm-leak | locale={locale}] missing probe widget edit.transform.normalize.create_graph"));
        } else if let Err(err) = driver.click_widget_id("edit.transform.normalize.create_graph") {
            failures.push(format!("[standalone-norm-leak | locale={locale}] click edit.transform.normalize.create_graph failed: {err}"));
        } else {
            driver.run_settled();
            if !driver.state().app.egui_views.transform_modals.create_new_graph {
                failures.push(format!("[standalone-norm-leak | locale={locale}] probe click did not arm create_new_graph"));
            }
        }
        if let Err(err) = driver.click_widget_id("modal.cancel") {
            failures.push(format!("[standalone-norm-leak | locale={locale}] click modal.cancel failed: {err}"));
        }
        driver.run_settled();
        if let Err(err) =
            run_untouched_round_trip_with_options(&mut driver, &norm_sid, norm_case, locale, RoundTripOptions::standard(DialogExitAction::ConfirmOk))
        {
            failures.push(format!("[standalone-norm-leak | locale={locale}] {err}"));
        }
        let graphs_after = driver.state().app.document().graph_sheets.len();
        if graphs_after != graphs_before {
            failures.push(format!(
                "[standalone-norm-leak | locale={locale}] standalone create_new_graph leaked into edit Normalize (graphs {graphs_before} -> {graphs_after})"
            ));
        }

        // Standalone-to-edit state leak check 2: standalone TransformValues clicking Pharmacology -> Cancel -> edit standard Math -> OK.
        let std_math_sid = saved_pairs[0].3.clone();
        let std_math_case = saved_pairs[0].4;
        driver.state_mut().app.egui_views.transform_modals.open_kind = Some(TransformModalKind::TransformValues);
        driver.state_mut().app.egui_views.transform_modals.target_sheet_id = Some(SheetId::new(SHEET_XY_DOSE_ZERO));
        sync_app_to_driver(&mut driver);
        if driver.frame_meta().find_by_widget_id("edit.transform.mode.pharmacology").is_none() {
            failures.push(format!("[standalone-math-pharm-leak | locale={locale}] missing probe widget edit.transform.mode.pharmacology"));
        } else if let Err(err) = driver.click_widget_id("edit.transform.mode.pharmacology") {
            failures.push(format!("[standalone-math-pharm-leak | locale={locale}] click edit.transform.mode.pharmacology failed: {err}"));
        } else {
            driver.run_settled();
            if !driver.state().app.egui_views.transform_modals.values.pharmacology_mode {
                failures.push(format!("[standalone-math-pharm-leak | locale={locale}] probe click did not arm pharmacology_mode"));
            }
        }
        if let Err(err) = driver.click_widget_id("modal.cancel") {
            failures.push(format!("[standalone-math-pharm-leak | locale={locale}] click modal.cancel failed: {err}"));
        }
        driver.run_settled();
        if let Err(err) = run_untouched_round_trip_with_options(
            &mut driver,
            &std_math_sid,
            std_math_case,
            locale,
            RoundTripOptions::standard(DialogExitAction::ConfirmOk),
        ) {
            failures.push(format!("[standalone-math-pharm-leak | locale={locale}] {err}"));
        }

        assert!(failures.is_empty(), "adversarial_cross_open (locale={locale}): {} failure(s):\n\n{}", failures.len(), failures.join("\n\n"));
    }
}

#[test]
fn adversarial_same_sheet_cancel_close_and_reopen_invalid_draft_leak_guards() {
    #[derive(Clone, Copy)]
    enum DismissPath {
        ModalCancelButton,
        CloseActiveModalEscapePath,
        DirectSameSheetReopen,
    }

    struct LeakProbe {
        label: &'static str,
        case: SavedDialogCase,
        tab_before_edit: Option<&'static str>,
        edit_wid: &'static str,
        invalid_text: &'static str,
        expect_ok_disabled_before_cancel: bool,
        extra_click_wid: Option<&'static str>,
    }

    let mut fit_nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    fit_nl.parameter_rules = vec![ParameterRule {
        name: String::from("Bottom"),
        scope: ParameterScope::Constant(1e-9),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    }];
    fit_nl.x_range_filter = Some((Some(-10.125), Some(-4.5)));
    fit_nl.flag_r_squared_below = Some(0.875);

    let probes = vec![
        LeakProbe {
            label: "fit_con_const_invalid",
            case: SavedDialogCase::new("leak_fit_const", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(fit_nl.clone())))
                .with_min_tabs(7),
            tab_before_edit: Some("fit.tab.constraints"),
            edit_wid: "fit.con.const.Bottom",
            invalid_text: "not_a_number",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: Some("fit.con.hook.Bottom"),
        },
        LeakProbe {
            label: "fit_range_xmin_invalid",
            case: SavedDialogCase::new("leak_fit_range", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(fit_nl))).with_min_tabs(7),
            tab_before_edit: Some("fit.tab.weights_range"),
            edit_wid: "fit.wr.x_min",
            invalid_text: "NaN",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "math_constant_k_divide_zero_invalid",
            case: SavedDialogCase::new(
                "leak_math_k",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Math {
                    x_transform: Some(MathTransformPreset::Log10),
                    y_transform: Some(MathTransformPreset::LinearScale { slope: 0.25, intercept: 0.0 }),
                    error_propagation: ErrorPropagationMode::ReplicateEndpoints,
                    pharmacology_preset: None,
                    interchange_xy: false,
                    zero_x_substitute: Some(1e-6),
                    asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
                }),
            )
            .with_min_tabs(2),
            tab_before_edit: None,
            edit_wid: "edit.transform.constant_k",
            invalid_text: "0",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "normalize_zero_custom_invalid",
            case: SavedDialogCase::new(
                "leak_norm",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(137.125),
                    hundred_anchor: NormalizeAnchor::FixedValue(500.0),
                    output_percent: true,
                    per_data_set: true,
                }),
            ),
            tab_before_edit: None,
            edit_wid: "edit.transform.norm_zero.custom_value",
            invalid_text: "NaN",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "remove_baseline_constant_invalid",
            case: SavedDialogCase::new(
                "leak_rb",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0],
                    operation: BaselineOperation::Difference,
                    baseline_kind: Some(BaselineKind::Constant(137.125)),
                    retain_unselected_columns: true,
                }),
            ),
            tab_before_edit: None,
            edit_wid: "edit.transform.baseline.constant",
            invalid_text: "abc",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "prune_rows_every_k_invalid",
            case: SavedDialogCase::new(
                "leak_prune",
                SHEET_COL_4,
                AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows: 3, average_window: true }),
            ),
            tab_before_edit: None,
            edit_wid: "edit.transform.prune.every_k_rows",
            invalid_text: "0",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "mv_filter_formula_invalid",
            case: SavedDialogCase::new(
                "leak_mv_filter",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("[Dose] > 0.5")),
                    target_archetype: TableKind::MultipleVariables,
                    derived_columns: vec![DerivedColumnFormula::new("Half", "[Response] / 2")],
                    complete_rows_only: false,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: false,
                    roles: None,
                }),
            )
            .with_min_tabs(4),
            tab_before_edit: None,
            edit_wid: "edit.transform.formula",
            invalid_text: "ln([",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "extract_rearrange_toggle_prefix_cancel",
            case: SavedDialogCase::new(
                "leak_extract",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("[Dose] > 0.5")),
                    target_archetype: TableKind::Grouped,
                    derived_columns: Vec::new(),
                    complete_rows_only: true,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: false,
                    roles: Some(ExtractRoleBindings {
                        row_factor: Some(ExtractColumnRef::Name(String::from("Group"))),
                        column_factor: Some(ExtractColumnRef::Name(String::from("Batch"))),
                        response: Some(ExtractColumnRef::Name(String::from("Response"))),
                        ..Default::default()
                    }),
                }),
            )
            .with_min_tabs(2),
            tab_before_edit: None,
            edit_wid: "",
            invalid_text: "",
            expect_ok_disabled_before_cancel: false,
            extra_click_wid: Some("edit.transform.extract.include_prefixes"),
        },
        LeakProbe {
            label: "simulate_seed_invalid",
            case: SavedDialogCase::new(
                "leak_sim",
                SHEET_XY_DOSE_ZERO,
                AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                    seed: 42,
                    row_count: 10,
                    replicates: 2,
                    x_min: 1.0,
                    x_max: 20.0,
                    equation_id: String::from("michaelis_menten"),
                    parameters: vec![(String::from("Vmax"), 100.0), (String::from("Km"), 5.0)],
                    noise: SimulationNoise::Gaussian { sd: 1.0 },
                    simulation_mode: None,
                }),
            ),
            tab_before_edit: None,
            edit_wid: "edit.transform.simulate.seed",
            invalid_text: "not_an_int",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
        LeakProbe {
            label: "random_sample_seed_invalid",
            case: SavedDialogCase::new(
                "leak_rsample",
                SHEET_MV_LONG,
                AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
                    seed: 777,
                    sample_size: 4,
                    stratify_column: Some(0),
                    proportional_allocation: true,
                }),
            ),
            tab_before_edit: None,
            edit_wid: "edit.transform.random_sample.seed",
            invalid_text: "abc",
            expect_ok_disabled_before_cancel: true,
            extra_click_wid: None,
        },
    ];

    let mut app = build_fixture_app("en");
    let mut saved = Vec::new();
    for (idx, probe) in probes.iter().enumerate() {
        let sid = save_case_via_command(&mut app, &format!("res-same-leak-{idx}"), &probe.case).expect("save probe");
        saved.push((sid, probe));
    }

    let mut driver = make_commit_driver(app);
    let mut failures = Vec::new();

    for (path_name, dismiss_path) in [
        ("modal.cancel", DismissPath::ModalCancelButton),
        ("close_active_modal_escape", DismissPath::CloseActiveModalEscapePath),
        ("direct_same_sheet_reopen", DismissPath::DirectSameSheetReopen),
    ] {
        for (sid, probe) in &saved {
            let tag = format!("[{} | dismiss={path_name}]", probe.label);
            let before_spec = driver.state().app.document().result_sheet(sid).expect("before rs").analysis.clone();
            let before_json = serde_json::to_value(&before_spec).expect("before json");

            // 1. Open dialog for `sid`.
            driver.state_mut().last_intent_error = None;
            select_sheet_app_synced(&mut driver.state_mut().app, sid.as_str()).expect("select");
            ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("open");
            sync_app_to_driver(&mut driver);

            if let Some(tab) = probe.tab_before_edit {
                if let Err(err) = driver.click_widget_id(tab) {
                    failures.push(format!("{tag} open tab `{tab}` failed: {err}"));
                    continue;
                }
                driver.run_settled();
            }

            // 2. Dirty the dialog with an invalid value (or edited checkbox/inline hook picker).
            if let Some(extra_wid) = probe.extra_click_wid {
                scroll_modal_until_visible(&mut driver, extra_wid);
                if let Err(err) = driver.click_widget_id(extra_wid) {
                    failures.push(format!("{tag} click `{extra_wid}` failed: {err}"));
                    continue;
                }
                driver.run_settled();
            }
            if !probe.edit_wid.is_empty() {
                scroll_modal_until_visible(&mut driver, probe.edit_wid);
                if let Err(err) = set_textbox(&mut driver, probe.edit_wid, probe.invalid_text) {
                    failures.push(format!("{tag} set_textbox `{}` failed: {err}", probe.edit_wid));
                    continue;
                }
                driver.run_settled();
            }
            if probe.expect_ok_disabled_before_cancel {
                let ok_enabled = driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| e.enabled);
                if ok_enabled {
                    failures.push(format!("{tag} expected `modal.ok` disabled after typing invalid `{}`", probe.invalid_text));
                    continue;
                }
            }

            // 3. Dismiss via the chosen path, settle idle frames, and reopen the EXACT SAME sheet.
            match dismiss_path {
                DismissPath::ModalCancelButton => {
                    if let Err(err) = driver.click_widget_id("modal.cancel") {
                        failures.push(format!("{tag} click `modal.cancel` failed: {err}"));
                        continue;
                    }
                    driver.run_settled();
                    driver.run_settled();
                }
                DismissPath::CloseActiveModalEscapePath => {
                    // Exact close path invoked by `interaction::keyboard::handle_modal_key_down` on Escape.
                    driver.state_mut().app.canvas_dialogs.edit_params.clear_session();
                    driver.state_mut().app.canvas_dialogs.close_dialog();
                    sync_app_to_driver(&mut driver);
                    driver.run_settled();
                }
                DismissPath::DirectSameSheetReopen => {
                    // No cancel/closed frame in between: directly reopen the exact same result sheet.
                }
            }

            // 4. Reopen the SAME sheet via `ui.editParams.open` and confirm untouched!
            ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("reopen");
            sync_app_to_driver(&mut driver);

            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing/none>"));
                let alerts: Vec<String> = driver
                    .frame_meta()
                    .entries
                    .iter()
                    .filter(|e| e.z_layer == ZLayer::ModalDialog && e.role == "alert")
                    .map(|e| format!("{}={}", e.widget_id, e.label))
                    .collect();
                failures.push(format!("{tag} `modal.ok` remained DISABLED after reopen (reason={reason}, alerts={alerts:?})"));
                // Reset so later probes still run cleanly.
                let _ = driver.click_widget_id("modal.cancel");
                driver.run_settled();
                continue;
            }
            if probe.extra_click_wid == Some("fit.con.hook.Bottom") && driver.state().app.egui_views.fit_modal.inline_hook_param.is_some() {
                failures.push(format!(
                    "{tag} `fit_modal.inline_hook_param` leaked across reopen: {:?}",
                    driver.state().app.egui_views.fit_modal.inline_hook_param
                ));
            }
            if let Err(err) = driver.click_widget_id("modal.ok") {
                failures.push(format!("{tag} click `modal.ok` after reopen failed: {err}"));
                continue;
            }
            driver.run_settled();
            if let Some(err) = driver.state().last_intent_error.clone() {
                failures.push(format!("{tag} intent error on `modal.ok` after reopen: {err}"));
                continue;
            }
            let after_spec = driver.state().app.document().result_sheet(sid).expect("after rs").analysis.clone();
            let after_json = serde_json::to_value(&after_spec).expect("after json");
            let mut diffs = Vec::new();
            super::collect_json_diffs("$", &before_json, &after_json, &mut diffs);
            if !diffs.is_empty() || before_spec != after_spec {
                failures.push(format!("{tag} saved spec mutated after reopen+OK:\n  {}", diffs.join("\n  ")));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "adversarial_same_sheet_cancel_close_and_reopen_invalid_draft_leak_guards: {} failure(s):\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

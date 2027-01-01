//! Adversarial untouched-dialog tests hunting subtle Pitfall #36 faults across stats, ANOVA,
//! and Power Studio dialogs:
//! 1. Modal-vs-engine validation bound mismatches & high-precision/tiny floats with focus+blur (`en` & `de`).
//! 2. Reordered `selected_data_sets`, reversed `selected_pairs`, legacy/interacting fields.
//! 3. Power Studio tricky family/target/effect combinations and `modal.next` / `modal.back` traversal.
//! 4. Cross-open transient state leaks (edit/error -> cancel or direct switch -> untouched OK) and
//!    double re-open after confirm.
//! 5. Entry-point parity (`ui.editParams.open` command and Results View `result.edit_params` button).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AncovaSpec, AreaUnderCurveSpec, AucBaseline, BayesFactorSpec, CompetingRisksSpec, CurveCalculusOp, CurveCalculusSpec,
    DemingErrorSpec, DescriptiveMetricVisibility, DescriptiveSpec, EquivalenceBoundsUnit, EquivalenceSpec, FactorialAnovaSpec,
    FactorialComparisonFamilyMode, FormulaTerm, FrequencyBinningRule, FrequencyDistributionSpec, FrequencyOutputMode, GlmDispersionMode, GlmFamily,
    GlmSpec, LinearRegressionSpec, ModelFormulaSpec, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, MultivariateSpec, OneWayAnovaSpec,
    OneWayMethod, OutlierSpec, PValueFormat, PcaRetentionRule, PowerAnalysisSpec, PowerEffectSpec, PowerOneSidedDirection, PowerSolveTarget,
    PowerTailMode, PowerTestFamily, RemlZeroVariancePolicy, RepeatedMeasuresDesign, RmSphericityCorrection, RowStatisticsSpec, RowSummaryKind,
    SheetId, SimpleLogisticSpec, StudyIntent, SubcolumnAggregation, SumOfSquaresType, SurvivalAnalysisSpec, SurvivalOtherValuePolicy,
    SurvivalPowerMethod, TwoGroupMethod, TwoGroupSpec, TwoProportionsMethod,
};
use curvebook_ui_egui::control_io::dispatch_ui_command;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, HybridModalSurface};
use serde_json::json;

use crate::prelude::*;

use super::fixtures::{
    self, DS_COL_PAIRED, DS_COL_PAIRED_2G, DS_COL_UNPAIRED, DS_GRP_2X3, DS_GRP_3WAY, DS_MV_RICH, DS_SURV_3, DS_XY_BIN, DS_XY_MULTI, DS_XY_REP,
    INFO_STUDY, INFO_STUDY_2,
};
use super::{
    CloseAction, SpecMeta, StatsDialogCase, build_run_params, diff_json, force_close_dialog, make_driver_for_locale, run_case_batch,
    run_case_batch_with_opts, run_single_case, visit_all_dialog_tabs,
};

fn adv_meta() -> SpecMeta {
    SpecMeta {
        confidence_percent: 97.375,
        p_value_format: PValueFormat::new_custom(5, Some(0.000125)),
        show_significance_stars: true,
        custom_title: Some(String::from("Adversarial 97.375%")),
        experimental_unit: Some(String::from("subject-unit")),
        target_estimand: Some(String::from("contrast \u{0394}")),
        study_intent: Some(StudyIntent::PreSpecified),
        selected_data_sets: Vec::new(),
    }
}

fn adv_case(name: &'static str, source_sheet_id: &'static str, kind: AnalysisKind, meta: SpecMeta) -> StatsDialogCase {
    StatsDialogCase { name, source_sheet_id, kind, meta, allow_failed: false }
}

fn build_bounds_and_precision_cases() -> Vec<StatsDialogCase> {
    vec![
        // Engine accepts CumulativeVariancePercent in (0, 100]; test 0.5% below 1.0%.
        adv_case(
            "adv_pca_cum_var_below_one_percent",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: Some(42),
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::CumulativeVariancePercent(0.5),
                emit_extra_matrices: false,
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2, 3, 7]),
        ),
        // Engine accepts SmoothLowess span in (0, 1]; test 0.025 below 0.05.
        adv_case(
            "adv_curve_calc_lowess_span_below_005",
            DS_XY_MULTI,
            AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::SmoothLowess { span: 0.025, robustness_iters: 2 } }),
            SpecMeta::default_meta(),
        ),
        // High-precision floats across DescriptiveStats, Outlier, TwoGroup, Frequency, RowStats, AUC,
        // LinearRegression, SimpleLogistic, CompetingRisks, Survival KM (auto RMST), and GLM.
        adv_case(
            "adv_descriptive_high_precision_all",
            DS_COL_UNPAIRED,
            AnalysisKind::DescriptiveStats(DescriptiveSpec {
                custom_upper_percentile: Some(87.125),
                hypothetical_value: Some(1.37125),
                visible_metrics: DescriptiveMetricVisibility { trimmed_mean: true, robust_spread: true, ..DescriptiveMetricVisibility::all() },
                trim_proportion: 0.012345,
                ..DescriptiveSpec::default()
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_outlier_rout_1_375_pct",
            DS_COL_UNPAIRED,
            AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.375 }),
            adv_meta(),
        ),
        adv_case(
            "adv_outlier_grubbs_0_012345",
            DS_COL_UNPAIRED,
            AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.012345, iterative: true }),
            adv_meta(),
        ),
        adv_case(
            "adv_two_group_bf_frac_sqrt2_and_tost_precision",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::PairedT,
                equivalence: Some(EquivalenceSpec {
                    lower: -1.37125,
                    upper: 1.37125,
                    unit: EquivalenceBoundsUnit::Raw,
                    reason: Some(String::from("high-precision margin")),
                }),
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: std::f64::consts::FRAC_1_SQRT_2 }),
                ..TwoGroupSpec::default()
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_two_group_bf_sqrt2_and_sci_small_r",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleT { hypothetical: 1e-5 },
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: 1e-5 }),
                ..TwoGroupSpec::default()
            }),
            adv_meta().with_selected(vec![0]),
        ),
        adv_case(
            "adv_two_group_bf_large_r_1e7",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: 1e7 }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        adv_case(
            "adv_two_group_yuen_trim_0_012345",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::YuenT, trim_proportion: 0.012345, ..TwoGroupSpec::default() }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        adv_case(
            "adv_freq_width_1_375_centers",
            DS_COL_UNPAIRED,
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
                binning_rule: FrequencyBinningRule::ExplicitWidth { width: 1.375 },
                first_bin_center: Some(9.125),
                last_bin_center: Some(20.375),
                output_mode: FrequencyOutputMode::Counts,
                overlay_gaussian: true,
                aggregation: SubcolumnAggregation::PooledGrandSample,
                create_histogram_graph: false,
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_row_stats_upper_87_125",
            DS_GRP_2X3,
            AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianPercentiles, upper_percentile: Some(87.125) }),
            adv_meta(),
        ),
        adv_case(
            "adv_auc_precision_floats",
            DS_XY_REP,
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
                baseline: AucBaseline::Fixed { value: 1.37125 },
                x_min: Some(0.125),
                x_max: Some(12.375),
                min_peak_height: 0.012345,
                min_area_fraction: 0.012345,
                ..AreaUnderCurveSpec::default()
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_linear_reg_high_precision",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                fixed_point: Some((1.37125, 0.012345)),
                x_range_filter: Some((Some(0.375), Some(25.125))),
                plot_x_min: Some(0.125),
                plot_x_max: Some(28.375),
                plot_segments: Some(125),
                ..LinearRegressionSpec::default()
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_linear_reg_deming_high_precision_sds",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.012345, sd_y: 1.37125 },
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0]),
        ),
        adv_case(
            "adv_simple_logistic_cutoff_0_37125",
            DS_XY_BIN,
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec {
                classification_cutoff: 0.37125,
                plot_x_min: Some(0.125),
                plot_x_max: Some(10.375),
                ..SimpleLogisticSpec::default()
            }),
            adv_meta().with_selected(vec![0]),
        ),
        adv_case(
            "adv_competing_risks_rho_1_375",
            DS_MV_RICH,
            AnalysisKind::CompetingRisks(CompetingRisksSpec {
                time_column: Some(3),
                status_column: Some(9),
                group_column: Some(1),
                gray_rho: 1.375,
                log_log_ci: false,
                ..CompetingRisksSpec::default()
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_survival_km_rmst_horizon_12_375",
            DS_SURV_3,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: SurvivalOtherValuePolicy::Exclude,
                status_codes: None,
                ratio_median_ci: true,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: true,
                rmst_horizon: Some(12.375),
                reference_group: None,
                display_metric: None,
            }),
            SpecMeta::default_meta(),
        ),
        adv_case(
            "adv_glm_no_intercept_transforms_formula",
            DS_MV_RICH,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![2, 7],
                formula: Some(ModelFormulaSpec {
                    include_intercept: false,
                    terms: vec![FormulaTerm::Main(2), FormulaTerm::Power { column: 2, degree: 2 }, FormulaTerm::Sqrt(7), FormulaTerm::Ln(2)],
                }),
                dispersion_mode: GlmDispersionMode::RobustSandwich,
                ..GlmSpec::default()
            }),
            adv_meta(),
        ),
        adv_case(
            "adv_glm_logistic_cutoff_0_37125",
            DS_MV_RICH,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 4,
                predictor_columns: vec![0, 2],
                classification_cutoff: Some(0.37125),
                ..GlmSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
    ]
}

fn build_reordered_and_legacy_cases() -> Vec<StatsDialogCase> {
    vec![
        // Reordered selected_data_sets [2, 0] (sign-sensitive in two-group t-tests!).
        adv_case(
            "adv_reordered_two_group_2_0",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WelchT,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![2, 0]),
        ),
        adv_case(
            "adv_reordered_one_way_anova_subset_dunnett_ctrl2",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 2 },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![2, 0]),
        ),
        adv_case(
            "adv_one_way_anova_reversed_selected_pairs",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::WelchAnova,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::HolmBonferroni,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: Some(vec![(2, 0), (2, 1)]),
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        adv_case(
            "adv_one_way_anova_holm_with_control_col",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::WelchAnova,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::HolmBonferroni,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: Some(2),
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        adv_case(
            "adv_reordered_descriptive_2_0",
            DS_COL_UNPAIRED,
            AnalysisKind::DescriptiveStats(DescriptiveSpec::default()),
            SpecMeta::default_meta().with_selected(vec![2, 0]),
        ),
        adv_case(
            "adv_reordered_row_t_2_0",
            DS_GRP_2X3,
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()),
            SpecMeta::default_meta().with_selected(vec![2, 0]),
        ),
        adv_case(
            "adv_reordered_ancova_xy_2_0",
            DS_XY_MULTI,
            AnalysisKind::Ancova(AncovaSpec { ss_type: SumOfSquaresType::TypeI, ..AncovaSpec::default() }),
            SpecMeta::default_meta().with_selected(vec![2, 0]),
        ),
        adv_case(
            "adv_reordered_mv_corr_7_2_0",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }),
            SpecMeta::default_meta().with_selected(vec![7, 2, 0]),
        ),
        adv_case(
            "adv_factorial_2way_ctrl_factor_0_reml_keep_boundary",
            DS_GRP_2X3,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
                mixed_effects_reml: true,
                reml_zero_variance_policy: RemlZeroVariancePolicy::LegacyFallback,
                control_factor: Some(0),
                all_pairs_factor: None,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 1 },
                    threshold: 0.05,
                    ..MultiplicitySpec::default()
                },
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        adv_case(
            "adv_factorial_2way_reversed_preselected_pairs",
            DS_GRP_2X3,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
                preselected_pairs: vec![(3, 0), (5, 1)],
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, threshold: 0.05, ..MultiplicitySpec::default() },
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        adv_case(
            "adv_factorial_3way_rm_middle_factor_only",
            DS_GRP_3WAY,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                three_way: true,
                max_interaction_order: 3,
                repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
                sphericity_correction: RmSphericityCorrection::HuynhFeldt,
                three_way_rm_factors: Some([false, true, false]),
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        // LinearRegression: extend_line_to_x_intercept + x_range_filter [5, 20] + plot_x_min: None + plot_x_max: Some(4.0).
        // Valid in engine (x_intercept < 4.0 extends plot start below 4.0), check modal Range tab doesn't falsely block OK!
        adv_case(
            "adv_linear_reg_extend_x_int_with_filter_and_plot_max",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                extend_line_to_x_intercept: true,
                x_range_filter: Some((Some(5.0), Some(20.0))),
                plot_x_min: None,
                plot_x_max: Some(4.0),
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
    ]
}

fn build_adversarial_power_cases() -> Vec<StatsDialogCase> {
    let pcase = |name: &'static str, spec: PowerAnalysisSpec| StatsDialogCase {
        name,
        source_sheet_id: DS_COL_UNPAIRED,
        kind: AnalysisKind::PowerAnalysis(spec),
        meta: SpecMeta::default_meta(),
        allow_failed: false,
    };
    vec![
        // TwoProportions + DetectableEffect with TwoProportions { p1, p2 } effect spec
        pcase(
            "adv_power_two_prop_mde_two_props_effect",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoProportions,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.85),
                sample_size: Some(80.0),
                two_proportions_mode: TwoProportionsMethod::PooledNullUnpooledAlt,
                effect: PowerEffectSpec::TwoProportions { p1: 0.30, p2: 0.50 },
                ..Default::default()
            },
        ),
        // OneSampleT + SampleSize with GroupMeansAndSd two-element [10.0, 14.5]
        pcase(
            "adv_power_one_sample_group_means_two",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneSampleT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.85),
                effect: PowerEffectSpec::GroupMeansAndSd { means: vec![10.0, 14.5], within_sd: 4.0 },
                ..Default::default()
            },
        ),
        // OneSampleT + DetectableEffect with MeanDiffAndSd scale
        pcase(
            "adv_power_one_sample_mde_mean_diff_sd",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneSampleT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: Some(0.90),
                sample_size: Some(25.0),
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 3.5, sd_group2: None, within_pair_correlation: None },
                ..Default::default()
            },
        ),
        // LogRankSurvival + DetectableEffect with target_events
        pcase(
            "adv_power_log_rank_mde_target_events",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.85),
                sample_size: None,
                target_events: Some(90.0),
                survival_method: SurvivalPowerMethod::Schoenfeld,
                effect: PowerEffectSpec::Unspecified,
                ..Default::default()
            },
        ),
        // LogRankSurvival + Power with explicit n1 != n2 & both arm event probs
        pcase(
            "adv_power_log_rank_power_explicit_n2_probs",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: None,
                sample_size: Some(120.0),
                sample_size_group2: Some(180.0),
                allocation_ratio: 1.5,
                survival_method: SurvivalPowerMethod::Freedman,
                event_prob_group1: Some(0.55),
                event_prob_group2: Some(0.40),
                effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.65, event_prob_group1: Some(0.55), event_prob_group2: Some(0.40) },
                ..Default::default()
            },
        ),
        // LogRankSurvival + SampleSize with Standardized HR > 1.0 & OneSided(Greater)
        pcase(
            "adv_power_log_rank_standardized_hr_gt_1",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                alpha: 0.025,
                target_power: Some(0.85),
                effect: PowerEffectSpec::Standardized(1.65),
                ..Default::default()
            },
        ),
        // OneWayAnova + Power with Standardized f & 4 groups
        pcase(
            "adv_power_one_way_anova_power_standardized_4grp",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneWayAnova,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: None,
                sample_size: Some(18.0),
                num_groups: Some(4),
                effect: PowerEffectSpec::Standardized(0.35),
                ..Default::default()
            },
        ),
        // TwoSampleUnpairedT linked to SECOND InfoSheet + assumed effect & source citation
        pcase(
            "adv_power_second_info_sheet_and_source",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.012345,
                target_power: Some(0.87125),
                effect: PowerEffectSpec::Standardized(0.625),
                info_sheet_id: Some(SheetId::new(INFO_STUDY_2)),
                assumed_true_effect: Some(0.55),
                assumed_true_effect_range: None,
                assumed_effect_source: Some(String::from("citation with point assumption")),
                ..Default::default()
            },
        ),
        // Correlation OneSided(Less) with negative r
        pcase(
            "adv_power_correlation_one_sided_less_neg_r",
            PowerAnalysisSpec {
                family: PowerTestFamily::Correlation,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Less),
                alpha: 0.025,
                target_power: Some(0.85),
                effect: PowerEffectSpec::Standardized(-0.38),
                ..Default::default()
            },
        ),
        // SimpleLinearRegression OneSided(Less) with negative slope
        pcase(
            "adv_power_linear_reg_one_sided_less_neg_slope",
            PowerAnalysisSpec {
                family: PowerTestFamily::SimpleLinearRegression,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Less),
                alpha: 0.025,
                target_power: Some(0.90),
                effect: PowerEffectSpec::RegressionSlope { beta1: -0.75, sigma_x: 2.4, sigma_eps: 3.8 },
                ..Default::default()
            },
        ),
    ]
}

#[test]
fn untouched_stats_adversarial_bounds_and_high_precision_en_de() -> TestRes {
    let cases = build_bounds_and_precision_cases();
    let (ran_en, touched_en) = run_case_batch_with_opts(&cases, "en", CloseAction::ConfirmOk, "res-adv-en", true)?;
    let (ran_de, touched_de) = run_case_batch_with_opts(&cases, "de", CloseAction::ConfirmOk, "res-adv-de", true)?;
    ensure(ran_en == cases.len() && ran_de == cases.len(), "all adversarial precision/bound cases must run")?;
    ensure(touched_en >= 25 && touched_de >= 25, format!("expected >=25 focused inputs per locale, got en={touched_en}, de={touched_de}"))
}

#[test]
fn untouched_stats_adversarial_reordered_and_legacy_fields() -> TestRes {
    let cases = build_reordered_and_legacy_cases();
    let ran = run_case_batch(&cases, "en", CloseAction::ConfirmOk, "res-adv-leg")?;
    ensure(ran == cases.len(), format!("expected {} legacy/reordered cases, ran {ran}", cases.len()))
}

#[test]
fn untouched_power_studio_adversarial_combos_and_next_back() -> TestRes {
    let cases = build_adversarial_power_cases();
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");
    let mut failures = Vec::new();
    for (idx, case) in cases.iter().enumerate() {
        let res_id = format!("res-adv-pwr-{idx:02}");
        if let Err(err) = run_single_case(&mut driver, case, &res_id, "en", CloseAction::ConfirmOk, true) {
            failures.push(err);
            continue;
        }
        // Also step through using real `modal.next` and `modal.back` footer buttons on the first 3 cases.
        if idx < 3 {
            let rs_id = SheetId::new(&res_id);
            let before_json = serde_json::to_value(&driver.state().app.document().result_sheet(&rs_id).unwrap().analysis).unwrap();
            let doc = driver.state().app.document().clone();
            assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc, &rs_id));
            sync_app_to_driver(&mut driver);
            let mut step_err = None;
            for step_wid in ["modal.next", "modal.next", "modal.next", "modal.back", "modal.next", "modal.ok"] {
                let Some(entry) = driver.frame_meta().find_by_widget_id(step_wid) else {
                    step_err = Some(format!("{} [next/back]: missing `{step_wid}`", case.name));
                    break;
                };
                if !entry.enabled {
                    let reason = entry.disabled_reason.as_deref().unwrap_or("<none>").to_owned();
                    step_err = Some(format!("{} [next/back]: `{step_wid}` disabled (reason=`{reason}`)", case.name));
                    break;
                }
                if let Err(e) = driver.click_widget_id(step_wid) {
                    step_err = Some(format!("{} [next/back]: click `{step_wid}`: {e}", case.name));
                    break;
                }
                if let Some(err) = driver.state().last_intent_error.clone() {
                    step_err = Some(format!("{} [next/back]: intent error on `{step_wid}`: {err}", case.name));
                    break;
                }
            }
            if let Some(err) = step_err {
                force_close_dialog(&mut driver);
                failures.push(err);
                continue;
            }
            let after_json = serde_json::to_value(&driver.state().app.document().result_sheet(&rs_id).unwrap().analysis).unwrap();
            let mut diffs = Vec::new();
            diff_json("", &before_json, &after_json, &mut diffs);
            if !diffs.is_empty() {
                failures.push(format!("{} [next/back]: spec mutated:\n  {}", case.name, diffs.join("\n  ")));
            }
        }
    }
    // Legacy saved file guard: `analysis.run` refuses `assumed_effect_source` without an assumed effect
    // (`same-everywhere`), while an already-saved legacy `.curvebook` Power sheet with `source_only`
    // must survive untouched open/step/confirm in Power Studio without dropping `assumed_effect_source`.
    let legacy_source_only = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.012345,
        target_power: Some(0.87125),
        effect: PowerEffectSpec::Standardized(0.625),
        info_sheet_id: Some(SheetId::new(INFO_STUDY_2)),
        assumed_true_effect: None,
        assumed_true_effect_range: None,
        assumed_effect_source: Some(String::from("citation without point assumption")),
        ..Default::default()
    };
    let legacy_case =
        adv_case("adv_power_legacy_source_only", DS_COL_UNPAIRED, AnalysisKind::PowerAnalysis(legacy_source_only.clone()), SpecMeta::default_meta());
    let legacy_params = build_run_params("res-adv-pwr-legacy-reject", &legacy_case)?;
    let reject_err = driver
        .state_mut()
        .app
        .execute_command("analysis.run", legacy_params)
        .expect_err("analysis.run must refuse assumed_effect_source without assumed_true_effect");
    if reject_err.code != curvebook_doc::ErrorCode::BadInput {
        failures.push(format!("adv_power_legacy_source_only: expected BadInput, got {reject_err:?}"));
    }
    let mut legacy_doc = fixtures::build_all_stats_archetypes_doc()?;
    let legacy_id = SheetId::new("res-adv-pwr-legacy-src");
    let legacy_spec =
        curvebook_doc::AnalysisSpec::new(legacy_id.clone(), SheetId::new(DS_COL_UNPAIRED), AnalysisKind::PowerAnalysis(legacy_source_only))
            .map_err(|e| e.to_string())?;
    legacy_doc.add_result_sheet(curvebook_doc::ResultSheet::new(legacy_spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut legacy_driver = make_driver_for_locale(legacy_doc, "en");
    legacy_driver.state_mut().app.execute_command("project.recalculate", serde_json::json!({})).map_err(|e| e.to_string())?;
    let legacy_before = serde_json::to_value(&legacy_driver.state().app.document().result_sheet(&legacy_id).unwrap().analysis).unwrap();
    let doc_snap = legacy_driver.state().app.document().clone();
    assert!(legacy_driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_snap, &legacy_id));
    sync_app_to_driver(&mut legacy_driver);
    for step_wid in ["modal.next", "modal.next", "modal.next", "modal.ok"] {
        if let Err(e) = legacy_driver.click_widget_id(step_wid) {
            failures.push(format!("adv_power_legacy_source_only: click `{step_wid}`: {e}"));
            break;
        }
    }
    let legacy_after = serde_json::to_value(&legacy_driver.state().app.document().result_sheet(&legacy_id).unwrap().analysis).unwrap();
    let mut legacy_diffs = Vec::new();
    diff_json("", &legacy_before, &legacy_after, &mut legacy_diffs);
    if !legacy_diffs.is_empty() {
        failures.push(format!("adv_power_legacy_source_only: spec mutated:\n  {}", legacy_diffs.join("\n  ")));
    }
    if !failures.is_empty() {
        return Err(format!("{} adversarial Power Studio case(s) FAILED:\n\n{}", failures.len(), failures.join("\n\n")));
    }
    Ok(())
}

#[test]
fn untouched_stats_adversarial_cross_open_leaks_and_double_reopen() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");
    let mut failures = Vec::new();

    let setup_case = |drv: &mut EguiHumanPathDriver<'_, ShellTestState>, id: &str, c: &StatsDialogCase| -> Result<serde_json::Value, String> {
        let params = build_run_params(id, c)?;
        drv.state_mut().app.execute_command("analysis.run", params).map_err(|e| format!("setup `{id}`: {e}"))?;
        let rs_id = SheetId::new(id);
        serde_json::to_value(&drv.state().app.document().result_sheet(&rs_id).ok_or("missing sheet")?.analysis).map_err(|e| e.to_string())
    };

    // --- Leak 1: PowerStudio mid-edit `power.sidebar.alpha` + Escape -> open P2 -> untouched OK ---
    let p1 = adv_case(
        "leak_p1",
        DS_COL_UNPAIRED,
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            alpha: 0.05,
            target_power: Some(0.80),
            effect: PowerEffectSpec::Standardized(0.65),
            ..Default::default()
        }),
        SpecMeta::default_meta(),
    );
    let p2 = adv_case(
        "leak_p2",
        DS_COL_UNPAIRED,
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            alpha: 0.025,
            target_power: Some(0.90),
            effect: PowerEffectSpec::Standardized(0.55),
            info_sheet_id: Some(SheetId::new(INFO_STUDY)),
            assumed_true_effect: Some(0.55),
            ..Default::default()
        }),
        SpecMeta::default_meta(),
    );
    let _p1_before = setup_case(&mut driver, "res-leak-p1", &p1)?;
    let p2_before = setup_case(&mut driver, "res-leak-p2", &p2)?;

    // Open P1, click `power.sidebar.alpha` to enter inline text edit, type `"0.01"` WITHOUT pressing Enter,
    // then cancel via `modal.cancel` (or direct open of P2).
    {
        let doc = driver.state().app.document().clone();
        ensure(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc, &SheetId::new("res-leak-p1")), "open p1")?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("power.sidebar.alpha")?;
        driver.type_text("0.01")?;
        // Directly switch to P2 via `ui.editParams.open` (simulates opening another sheet while P1 was mid-edit).
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-p2" }))
            .map_err(|e| format!("open p2: {e}"))?;
        sync_app_to_driver(&mut driver);
        if let Err(err) = visit_all_dialog_tabs(&mut driver, HybridModalSurface::EguiPowerStudio, "leak_power_alpha_switch", false) {
            force_close_dialog(&mut driver);
            failures.push(err);
        } else {
            let ok_en = driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| e.enabled);
            if !ok_en {
                let reason = driver
                    .frame_meta()
                    .find_by_widget_id("modal.ok")
                    .and_then(|e| e.disabled_reason.clone())
                    .unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!("leak_power_alpha_switch: `modal.ok` disabled on P2 after P1 mid-edit (reason=`{reason}`)"));
            } else {
                driver.click_widget_id("modal.ok")?;
                let p2_after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-leak-p2")).unwrap().analysis)
                    .map_err(|e| e.to_string())?;
                let mut diffs = Vec::new();
                diff_json("", &p2_before, &p2_after, &mut diffs);
                if !diffs.is_empty() {
                    failures.push(format!("leak_power_alpha_switch: P2 spec mutated by leaked P1 spinner draft:\n  {}", diffs.join("\n  ")));
                }
            }
        }
    }

    // --- Leak 2: PowerStudio invalid Stage 2 effect input on P1 -> direct `ui.editParams.open` on P2 -> untouched OK ---
    {
        let doc = driver.state().app.document().clone();
        ensure(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc, &SheetId::new("res-leak-p1")), "open p1 stage2")?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("power.stage.2")?;
        driver.click_widget_id("power.pilot.std.input")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("not_a_num")?;
        driver.run_settled();
        // Switch directly to P2 via `ui.editParams.open`.
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-p2" }))
            .map_err(|e| format!("open p2 after err: {e}"))?;
        sync_app_to_driver(&mut driver);
        if let Err(err) = visit_all_dialog_tabs(&mut driver, HybridModalSurface::EguiPowerStudio, "leak_power_effect_err_switch", false) {
            force_close_dialog(&mut driver);
            failures.push(err);
        } else {
            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!(
                    "leak_power_effect_err_switch: `modal.ok` disabled on untouched P2 due to leaked P1 effect error (reason=`{reason}`)"
                ));
            } else {
                driver.click_widget_id("modal.ok")?;
                let p2_after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-leak-p2")).unwrap().analysis)
                    .map_err(|e| e.to_string())?;
                let mut diffs = Vec::new();
                diff_json("", &p2_before, &p2_after, &mut diffs);
                if !diffs.is_empty() {
                    failures.push(format!("leak_power_effect_err_switch: P2 spec mutated:\n  {}", diffs.join("\n  ")));
                }
            }
        }
    }

    // --- Leak 2b: PowerStudio invalid Stage 4 Retrodesign input on P1 -> normal `modal.cancel` + idle frames -> open P2 -> untouched OK ---
    {
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-p1" }))
            .map_err(|e| format!("open p1 retro: {e}"))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("power.stage.4")?;
        driver.click_widget_id("power.tab.retrodesign")?;
        driver.click_widget_id("power.retrodesign.enable")?;
        driver.click_widget_id("power.retrodesign.assumed_effect")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("bad_retro")?;
        driver.run_settled();
        // Dismiss via top-right close-X (`modal.close`) + settled idle frames!
        driver.click_widget_id("modal.close")?;
        driver.run_settled();
        // First reopen SAME P1 untouched (exercises `PowerStudioEguiState::last_open_session_seq` on same-sheet cancel+reopen)!
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-p1" }))
            .map_err(|e| format!("reopen p1 after retro cancel: {e}"))?;
        sync_app_to_driver(&mut driver);
        if let Err(err) = visit_all_dialog_tabs(&mut driver, HybridModalSurface::EguiPowerStudio, "leak_power_retro_cancel_reopen_same", false) {
            force_close_dialog(&mut driver);
            failures.push(err);
        } else {
            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!(
                    "leak_power_retro_cancel_reopen_same: `modal.ok` disabled on same-sheet reopen of P1 after retrodesign close (reason=`{reason}`)"
                ));
            } else {
                driver.click_widget_id("modal.ok")?;
            }
        }
        // Now open P2 untouched!
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-p2" }))
            .map_err(|e| format!("open p2 after retro cancel: {e}"))?;
        sync_app_to_driver(&mut driver);
        if let Err(err) = visit_all_dialog_tabs(&mut driver, HybridModalSurface::EguiPowerStudio, "leak_power_retro_cancel_then_p2", false) {
            force_close_dialog(&mut driver);
            failures.push(err);
        } else {
            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!(
                    "leak_power_retro_cancel_then_p2: `modal.ok` disabled on untouched P2 after P1 retrodesign Cancel (reason=`{reason}`)"
                ));
            } else {
                driver.click_widget_id("modal.ok")?;
                let p2_after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-leak-p2")).unwrap().analysis)
                    .map_err(|e| e.to_string())?;
                let mut diffs = Vec::new();
                diff_json("", &p2_before, &p2_after, &mut diffs);
                if !diffs.is_empty() {
                    failures.push(format!("leak_power_retro_cancel_then_p2: P2 spec mutated:\n  {}", diffs.join("\n  ")));
                }
            }
        }
    }

    // --- Leak 3: OneWayAnova TrimmedMeans invalid trim on A -> normal `modal.cancel` + idle frames -> reopen A ---
    let anova_trim = adv_case(
        "leak_anova_trim",
        DS_COL_UNPAIRED,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::TrimmedMeansAnova, trim_proportion: 0.15, ..OneWayAnovaSpec::default() }),
        SpecMeta::non_default_a(),
    );
    let anova_before = setup_case(&mut driver, "res-leak-anova", &anova_trim)?;
    {
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-anova" }))
            .map_err(|e| format!("open anova: {e}"))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.anova.trim_percent")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("999")?;
        driver.run_settled();
        // Normal UI Cancel button click + settled idle frames, then reopen SAME sheet!
        driver.click_widget_id("modal.cancel")?;
        driver.run_settled();
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-anova" }))
            .map_err(|e| format!("reopen anova: {e}"))?;
        sync_app_to_driver(&mut driver);
        let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
            let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
            force_close_dialog(&mut driver);
            failures.push(format!("leak_anova_cancel_reopen: `modal.ok` disabled after cancel+reopen (reason=`{reason}`)"));
        } else {
            driver.click_widget_id("modal.ok")?;
            let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-leak-anova")).unwrap().analysis)
                .map_err(|e| e.to_string())?;
            let mut diffs = Vec::new();
            diff_json("", &anova_before, &after, &mut diffs);
            if !diffs.is_empty() {
                failures.push(format!("leak_anova_cancel_reopen: spec mutated:\n  {}", diffs.join("\n  ")));
            }
        }
    }

    // --- Leak 4: LinearRegression invalid Range tab draft on A -> Cancel -> open B -> untouched OK ---
    let lr_a = adv_case(
        "leak_lr_a",
        DS_XY_MULTI,
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            x_range_filter: Some((Some(1.0), Some(20.0))),
            plot_x_min: Some(0.5),
            plot_x_max: Some(25.0),
            ..LinearRegressionSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let lr_b = adv_case(
        "leak_lr_b",
        DS_XY_MULTI,
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            x_range_filter: Some((Some(2.5), Some(18.5))),
            plot_x_min: Some(1.25),
            plot_x_max: Some(27.75),
            ..LinearRegressionSpec::default()
        }),
        SpecMeta::non_default_b(),
    );
    let lr_a_before = setup_case(&mut driver, "res-leak-lr-a", &lr_a)?;
    let lr_b_before = setup_case(&mut driver, "res-leak-lr-b", &lr_b)?;
    {
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-lr-a" }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.tab.range")?;
        driver.click_widget_id("fit.lr.range.input.x_min")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("999.5")?;
        driver.click_widget_id("modal.cancel")?;
        driver.run_settled();
        // First reopen SAME LR A untouched (exercises `StatsModalsEguiState::last_open_session_seq` on same-sheet cancel+reopen)!
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-lr-a" }))?;
        sync_app_to_driver(&mut driver);
        if let Err(err) = visit_all_dialog_tabs(&mut driver, HybridModalSurface::EguiStatParams, "leak_lr_cancel_reopen_same", true) {
            force_close_dialog(&mut driver);
            failures.push(err);
        } else {
            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!("leak_lr_cancel_reopen_same: `modal.ok` disabled on same-sheet reopen of LR A (reason=`{reason}`)"));
            } else {
                driver.click_widget_id("modal.ok")?;
                let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-leak-lr-a")).unwrap().analysis)
                    .map_err(|e| e.to_string())?;
                let mut diffs = Vec::new();
                diff_json("", &lr_a_before, &after, &mut diffs);
                if !diffs.is_empty() {
                    failures.push(format!("leak_lr_cancel_reopen_same: LR A spec mutated:\n  {}", diffs.join("\n  ")));
                }
            }
        }
        // Now open LR B and confirm untouched!
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-leak-lr-b" }))?;
        sync_app_to_driver(&mut driver);
        if let Err(err) = visit_all_dialog_tabs(&mut driver, HybridModalSurface::EguiStatParams, "leak_lr_cancel_then_b", true) {
            force_close_dialog(&mut driver);
            failures.push(err);
        } else {
            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!("leak_lr_cancel_then_b: `modal.ok` disabled on B (reason=`{reason}`)"));
            } else {
                driver.click_widget_id("modal.ok")?;
                let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-leak-lr-b")).unwrap().analysis)
                    .map_err(|e| e.to_string())?;
                let mut diffs = Vec::new();
                diff_json("", &lr_b_before, &after, &mut diffs);
                if !diffs.is_empty() {
                    failures.push(format!("leak_lr_cancel_then_b: LR B spec mutated:\n  {}", diffs.join("\n  ")));
                }
            }
        }
    }

    // --- Double re-open after confirm across OneWayAnova, TwoGroup, LinearRegression, PowerStudio ---
    for (sheet_id, surface) in [
        ("res-leak-anova", HybridModalSurface::EguiOneWayAnova),
        ("res-leak-lr-b", HybridModalSurface::EguiStatParams),
        ("res-leak-p2", HybridModalSurface::EguiPowerStudio),
    ] {
        let rs_id = SheetId::new(sheet_id);
        let before = serde_json::to_value(&driver.state().app.document().result_sheet(&rs_id).unwrap().analysis).map_err(|e| e.to_string())?;
        for pass in 1..=2 {
            dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": sheet_id }))?;
            sync_app_to_driver(&mut driver);
            if let Err(err) = visit_all_dialog_tabs(&mut driver, surface, &format!("double_reopen_{sheet_id}_pass{pass}"), false) {
                force_close_dialog(&mut driver);
                failures.push(err);
                break;
            }
            let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_entry.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_entry.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                force_close_dialog(&mut driver);
                failures.push(format!("double_reopen_{sheet_id}_pass{pass}: `modal.ok` disabled (reason=`{reason}`)"));
                break;
            }
            if let Err(err) = driver.click_widget_id("modal.ok") {
                force_close_dialog(&mut driver);
                failures.push(format!("double_reopen_{sheet_id}_pass{pass}: click `modal.ok`: {err}"));
                break;
            }
            let after = serde_json::to_value(&driver.state().app.document().result_sheet(&rs_id).unwrap().analysis).map_err(|e| e.to_string())?;
            let mut diffs = Vec::new();
            diff_json("", &before, &after, &mut diffs);
            if !diffs.is_empty() {
                failures.push(format!("double_reopen_{sheet_id}_pass{pass}: spec mutated:\n  {}", diffs.join("\n  ")));
                break;
            }
        }
    }

    if !failures.is_empty() {
        return Err(format!("{} cross-open leak / double-reopen check(s) FAILED:\n\n{}", failures.len(), failures.join("\n\n")));
    }
    Ok(())
}

#[test]
fn untouched_stats_adversarial_entry_point_parity_results_button_and_command() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");

    let specs = [
        (
            "res-ep-anova",
            adv_case(
                "ep_anova",
                DS_COL_PAIRED,
                AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                    method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                    sphericity_correction: Some(RmSphericityCorrection::HuynhFeldt),
                    multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, threshold: 0.01, ..MultiplicitySpec::default() },
                    ..OneWayAnovaSpec::default()
                }),
                SpecMeta::non_default_a(),
            ),
        ),
        (
            "res-ep-tg",
            adv_case(
                "ep_two_group",
                DS_COL_PAIRED_2G,
                AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::PairedT,
                    equivalence: Some(EquivalenceSpec { lower: -2.0, upper: 2.0, unit: EquivalenceBoundsUnit::Raw, reason: None }),
                    ..TwoGroupSpec::default()
                }),
                SpecMeta::non_default_b(),
            ),
        ),
        (
            "res-ep-power",
            adv_case(
                "ep_power",
                DS_COL_UNPAIRED,
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                    family: PowerTestFamily::TwoSamplePairedT,
                    solve_target: PowerSolveTarget::SampleSize,
                    alpha: 0.01,
                    target_power: Some(0.90),
                    effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 3.0, sd: 5.0, sd_group2: None, within_pair_correlation: None },
                    ..Default::default()
                }),
                SpecMeta::non_default_a(),
            ),
        ),
    ];

    for (res_id_str, case) in &specs {
        let params = build_run_params(res_id_str, case)?;
        driver.state_mut().app.execute_command("analysis.run", params).map_err(|e| format!("setup `{res_id_str}`: {e}"))?;
        let rs_id = SheetId::new(res_id_str);
        let before = serde_json::to_value(&driver.state().app.document().result_sheet(&rs_id).unwrap().analysis).map_err(|e| e.to_string())?;

        // Select the result sheet and open via the REAL top toolbar `toolbar.edit_params` button!
        driver
            .state_mut()
            .app
            .execute_command("sheet.select", json!({ "sheet_id": res_id_str }))
            .map_err(|e| format!("select `{res_id_str}`: {e}"))?;
        sync_app_to_driver(&mut driver);
        ensure(
            driver.frame_meta().find_by_widget_id("toolbar.edit_params").is_some_and(|e| e.enabled),
            format!("expected enabled `toolbar.edit_params` button on result sheet `{res_id_str}`"),
        )?;
        driver.click_widget_id("toolbar.edit_params")?;
        let surface = HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface;
        ensure(
            matches!(surface, HybridModalSurface::EguiOneWayAnova | HybridModalSurface::EguiStatParams | HybridModalSurface::EguiPowerStudio),
            format!("`toolbar.edit_params` opened unexpected surface {surface:?}"),
        )?;
        let _ = visit_all_dialog_tabs(&mut driver, surface, &format!("ep_btn_{res_id_str}"), false)?;
        driver.click_widget_id("modal.ok")?;
        ensure(driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::None, format!("dialog failed to close for `{res_id_str}`"))?;
        let after = serde_json::to_value(&driver.state().app.document().result_sheet(&rs_id).unwrap().analysis).map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        ensure(diffs.is_empty(), format!("`toolbar.edit_params` roundtrip mutated `{res_id_str}`:\n  {}", diffs.join("\n  ")))?;
    }
    Ok(())
}

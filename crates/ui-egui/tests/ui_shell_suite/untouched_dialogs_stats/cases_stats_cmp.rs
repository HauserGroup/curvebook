//! Rich non-default test case generators for Descriptive, Outlier, Two-Group, Bland-Altman,
//! Multiple Row t-Tests, Passing-Bablok, One-Way ANOVA, Factorial ANOVA, and Nested Comparison
//! analyses.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, BayesFactorSpec, BlandAltmanSpec, BootstrapCiMethod, BootstrapCiSpec, DescriptiveMetricVisibility, DescriptiveSpec,
    EquivalenceBoundsUnit, EquivalenceSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode, FormulaTerm, LognormalRowTestMode, MixedModelDfMethod,
    ModelFormulaSpec, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, OutlierSpec,
    PairedTrimmedEstimand, PassingBablokSpec, QuantileEstimator, RemlZeroVariancePolicy, RepeatedMeasuresDesign, ResidualCovariance,
    RmSphericityCorrection, SubcolumnAggregation, SumOfSquaresType, TwoGroupMethod, TwoGroupSpec,
};

use super::fixtures::{
    DS_COL_PAIRED, DS_COL_PAIRED_2G, DS_COL_SUMMARY_SD, DS_COL_SUMMARY_SEM, DS_COL_UNPAIRED, DS_GRP_2X3, DS_GRP_3WAY, DS_MV_RICH, DS_NESTED_3,
    DS_XY_MULTI, DS_XY_REP,
};
use super::{SpecMeta, StatsDialogCase};

fn case(name: &'static str, source_sheet_id: &'static str, kind: AnalysisKind, meta: SpecMeta) -> StatsDialogCase {
    StatsDialogCase { name, source_sheet_id, kind, meta, allow_failed: false }
}

/// Systematic non-default cases for Descriptive, Outlier, Two-Group, Bland-Altman, Multiple Row
/// t-Tests, Passing-Bablok, One-Way ANOVA (`stat_anova_modal`), Factorial ANOVA, and Nested
/// Comparison.
pub(super) fn build_comparison_and_anova_cases() -> Vec<StatsDialogCase> {
    vec![
        // ------------------------------------------------------------------
        // 1. DescriptiveStats (full non-default, normality-only, XY include_x, summary table)
        // ------------------------------------------------------------------
        case(
            "descriptive_full_non_default_col",
            DS_COL_UNPAIRED,
            AnalysisKind::DescriptiveStats(DescriptiveSpec {
                aggregation: SubcolumnAggregation::PooledGrandSample,
                custom_upper_percentile: Some(90.0),
                run_normality_battery: true,
                hypothetical_value: Some(12.25),
                normality_only: false,
                emit_qq_tabs: true,
                visible_metrics: DescriptiveMetricVisibility {
                    min_max_range: true,
                    quartiles: true,
                    mean_sd_sem: true,
                    ci_of_mean: true,
                    ci_of_sd: false,
                    ci_of_median: true,
                    cv_percent: false,
                    geometric_mean: false,
                    harmonic_mean: false,
                    quadratic_mean: false,
                    skewness_kurtosis: true,
                    sum: false,
                    robust_spread: true,
                    trimmed_mean: true,
                },
                significant_digits: Some(6),
                save_as_default: false,
                bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 400, seed: 314 }),
                quantile_estimator: QuantileEstimator::HarrellDavis,
                trim_proportion: 0.15,
                include_x_column: false,
            }),
            SpecMeta::non_default_a().with_selected(vec![0, 2]),
        ),
        case(
            "descriptive_normality_only",
            DS_COL_UNPAIRED,
            AnalysisKind::DescriptiveStats(DescriptiveSpec {
                aggregation: SubcolumnAggregation::PerSubcolumn,
                run_normality_battery: true,
                normality_only: true,
                emit_qq_tabs: true,
                ..DescriptiveSpec::default()
            }),
            SpecMeta::non_default_b(),
        ),
        case(
            "descriptive_xy_include_x",
            DS_XY_REP,
            AnalysisKind::DescriptiveStats(DescriptiveSpec {
                aggregation: SubcolumnAggregation::PerSubcolumn,
                custom_upper_percentile: Some(95.0),
                include_x_column: true,
                ..DescriptiveSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "descriptive_summary_sd_n",
            DS_COL_SUMMARY_SD,
            AnalysisKind::DescriptiveStats(DescriptiveSpec { significant_digits: Some(5), ..DescriptiveSpec::default() }),
            SpecMeta::default_meta(),
        ),
        case(
            "descriptive_small_floats_high_precision",
            DS_COL_UNPAIRED,
            AnalysisKind::DescriptiveStats(DescriptiveSpec {
                custom_upper_percentile: Some(90.0 + 1.0 / 3.0),
                hypothetical_value: Some(1e-9),
                visible_metrics: DescriptiveMetricVisibility { trimmed_mean: true, robust_spread: true, ..DescriptiveMetricVisibility::all() },
                trim_proportion: 1.0 / 7.0,
                ..DescriptiveSpec::default()
            }),
            SpecMeta::unicode_custom_conf(),
        ),
        // ------------------------------------------------------------------
        // 2. OutlierDetection (Grubbs iterative & non-iterative, ROUT custom Q)
        // ------------------------------------------------------------------
        case(
            "outlier_grubbs_iterative",
            DS_COL_UNPAIRED,
            AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.0005, iterative: true }),
            SpecMeta::non_default_a().with_selected(vec![1, 2]),
        ),
        case(
            "outlier_rout_custom_q",
            DS_COL_UNPAIRED,
            AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 0.125 }),
            SpecMeta::non_default_b(),
        ),
        // ------------------------------------------------------------------
        // 3. TwoGroupComparison (paired, unpaired, summary SD/SEM, MV, one-sample, specialist)
        // ------------------------------------------------------------------
        case(
            "two_group_paired_t_tost_bf_boot",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::PairedT,
                two_tailed: true,
                alternative: Some(AlternativeHypothesis::TwoSided),
                compute_effect_sizes: true,
                equivalence: Some(EquivalenceSpec {
                    lower: -2.5,
                    upper: 2.5,
                    unit: EquivalenceBoundsUnit::Raw,
                    reason: Some(String::from("minimal clinically important difference")),
                }),
                bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 300, seed: 77 }),
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: 1.0 }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "two_group_paired_ratio_one_sided",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::RatioPairedT,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Less),
                compute_effect_sizes: false,
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_b(),
        ),
        case(
            "two_group_paired_yuen_marginal",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::PairedYuenT,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                trim_proportion: 0.15,
                paired_trimmed_estimand: PairedTrimmedEstimand::MarginalTrimmedMeans,
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "two_group_paired_wilcoxon",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WilcoxonSignedRank,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Less),
                compute_effect_sizes: true,
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "two_group_summary_sd_welch",
            DS_COL_SUMMARY_SD,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WelchT,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                compute_effect_sizes: true,
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        case(
            "two_group_summary_sem_unpaired",
            DS_COL_SUMMARY_SEM,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                two_tailed: true,
                alternative: Some(AlternativeHypothesis::TwoSided),
                compute_effect_sizes: false,
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: 0.5 }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 1]),
        ),
        case(
            "two_group_brunner_munzel_perm",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::BrunnerMunzel,
                two_tailed: false,
                alternative: Some(AlternativeHypothesis::Greater),
                permutation_p: true,
                permutation_count: Some(500),
                permutation_seed: Some(909),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 1]),
        ),
        case(
            "two_group_one_sample_t_multiplicity",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleT { hypothetical: 10.5 },
                two_tailed: true,
                alternative: Some(AlternativeHypothesis::TwoSided),
                equivalence: Some(EquivalenceSpec { lower: -0.6, upper: 0.6, unit: EquivalenceBoundsUnit::Standardized, reason: None }),
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Hommel, threshold: 0.01, ..MultiplicitySpec::default() },
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "two_group_mv_explicit_cols",
            DS_MV_RICH,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::LognormalWelchT,
                two_tailed: true,
                alternative: Some(AlternativeHypothesis::TwoSided),
                mv_group_column: Some(6),
                mv_response_column: Some(7),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "two_group_paired_t_on_unpaired_hint_table",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::PairedT,
                two_tailed: false,
                alternative: None, // legacy one-sided flag without explicit alternative
                compute_effect_sizes: true,
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 1]),
        ),
        case(
            "two_group_tiny_floats_tost_bf_onesample",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleT { hypothetical: 1e-9 },
                two_tailed: true,
                alternative: Some(AlternativeHypothesis::TwoSided),
                equivalence: Some(EquivalenceSpec {
                    lower: -1e-7,
                    upper: 1e-7,
                    unit: EquivalenceBoundsUnit::Raw,
                    reason: Some(String::from("micro-tolerance")),
                }),
                bayes_factor: Some(BayesFactorSpec::default()),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::unicode_custom_conf(),
        ),
        case(
            "two_group_yuen_four_decimal_trim",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::YuenT, trim_proportion: 1.0 / 7.0, ..TwoGroupSpec::default() }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        case(
            "two_group_one_sample_ratio_tiny",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleRatioT { hypothetical: 0.0025 },
                ..TwoGroupSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0]),
        ),
        case(
            "two_group_ks_and_shift",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::ShiftFunction, ..TwoGroupSpec::default() }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        // ------------------------------------------------------------------
        // 4. BlandAltman (Column & XY)
        // ------------------------------------------------------------------
        case(
            "bland_altman_col_percent",
            DS_COL_UNPAIRED,
            AnalysisKind::BlandAltman(BlandAltmanSpec {
                column_a: 1,
                column_b: 2,
                percent_difference: true,
                xy_compare_x_vs_y: None,
                ..Default::default()
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "bland_altman_xy_explicit_mode",
            DS_XY_MULTI,
            AnalysisKind::BlandAltman(BlandAltmanSpec {
                column_a: 0,
                column_b: 2,
                percent_difference: true,
                xy_compare_x_vs_y: Some(false),
                ..Default::default()
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 5. MultipleRowTTests (paired, nonparametric, lognormal)
        // ------------------------------------------------------------------
        case(
            "multiple_row_t_ratio_paired_hommel",
            DS_GRP_2X3,
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                paired: true,
                nonparametric: false,
                assume_equal_sd: false,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Hommel, threshold: 0.01, ..MultiplicitySpec::default() },
                lognormal_mode: LognormalRowTestMode::RatioPaired,
                difference_direction: None,
            }),
            SpecMeta::non_default_a().with_selected(vec![0, 2]),
        ),
        case(
            "multiple_row_t_nonparam_bky",
            DS_GRP_2X3,
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                paired: false,
                nonparametric: true,
                assume_equal_sd: false,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TwoStageBkyFdr, threshold: 0.02, ..MultiplicitySpec::default() },
                lognormal_mode: LognormalRowTestMode::None,
                difference_direction: None,
            }),
            SpecMeta::non_default_b().with_selected(vec![0, 1]),
        ),
        case(
            "multiple_row_t_lognormal_equal_sd",
            DS_GRP_2X3,
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                paired: false,
                nonparametric: false,
                assume_equal_sd: true,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, threshold: 0.05, ..MultiplicitySpec::default() },
                lognormal_mode: LognormalRowTestMode::Lognormal,
                difference_direction: None,
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        // ------------------------------------------------------------------
        // 6. PassingBablok (XY non-default columns & Column)
        // ------------------------------------------------------------------
        case(
            "passing_bablok_xy_cols",
            DS_XY_MULTI,
            AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 1, y_column: 2 }),
            SpecMeta::non_default_a(),
        ),
        case(
            "passing_bablok_col_cols",
            DS_COL_UNPAIRED,
            AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 1, y_column: 2 }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 7. OneWayAnova (`stat_anova_modal`: ordinary+Dunnett, RM+HF+REML, summary SD/SEM, trimmed, selected pairs)
        // ------------------------------------------------------------------
        case(
            "one_way_anova_ordinary_dunnett_ctrl1",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                compute_effect_sizes: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 1 },
                    threshold: 0.01,
                    report_confidence_intervals: false,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "one_way_anova_rm_hf_sphericity",
            DS_COL_PAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                mixed_effects_reml: false,
                df_method: MixedModelDfMethod::Satterthwaite,
                residual_covariance: ResidualCovariance::CompoundSymmetry,
                compute_effect_sizes: true,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::HolmSidak,
                    threshold: 0.10,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: Some(vec![(0, 2), (1, 2)]),
                },
                trim_proportion: 0.20,
                sphericity_correction: Some(RmSphericityCorrection::HuynhFeldt),
                reference_group: None,
                fit_reml_on_missing: true,
            }),
            SpecMeta::non_default_b(),
        ),
        case(
            "one_way_anova_rm_reml_ar1_satterthwaite",
            DS_COL_PAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true },
                mixed_effects_reml: true,
                df_method: MixedModelDfMethod::Satterthwaite,
                residual_covariance: ResidualCovariance::Ar1,
                compute_effect_sizes: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Scheffe,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                trim_proportion: 0.20,
                sphericity_correction: Some(RmSphericityCorrection::GreenhouseGeisser),
                reference_group: None,
                fit_reml_on_missing: true,
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_trimmed_means",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::TrimmedMeansAnova,
                trim_proportion: 0.12,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::BenjaminiHochbergFdr,
                    threshold: 0.03,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_summary_sd_welch",
            DS_COL_SUMMARY_SD,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::BrownForsytheAndWelch,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::DunnettT3,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_summary_sem_ordinary",
            DS_COL_SUMMARY_SEM,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::TukeyHsd,
                    threshold: 0.01,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "one_way_anova_kruskal_dunn_ctrl",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::KruskalWallis,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::DunnRankSum,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: Some(2),
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_rm_sphericity_override_none",
            DS_COL_PAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                sphericity_correction: Some(RmSphericityCorrection::None),
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.025, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::unicode_custom_conf(),
        ),
        case(
            "one_way_anova_rm_legacy_gg_none_field",
            DS_COL_PAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                sphericity_correction: None,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_trimmed_4dec",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::TrimmedMeansAnova,
                trim_proportion: 0.1234,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Hommel, threshold: 0.05, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_friedman_selected_pairs",
            DS_COL_PAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::Friedman,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::DunnRankSum,
                    threshold: 0.05,
                    report_confidence_intervals: false,
                    control_column: None,
                    selected_pairs: Some(vec![(0, 2)]),
                },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "one_way_anova_mv_table",
            DS_MV_RICH,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::WelchAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, threshold: 0.05, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2, 7]),
        ),
        // ------------------------------------------------------------------
        // 8. FactorialAnova (2-way RM + REML + preselected pairs, 3-way RM, MV multifactor)
        // ------------------------------------------------------------------
        case(
            "factorial_anova_2way_rm_hf_dunnett",
            DS_GRP_2X3,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                three_way: false,
                max_interaction_order: 2,
                ss_type: SumOfSquaresType::TypeI,
                repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
                mixed_effects_reml: false,
                df_method: MixedModelDfMethod::Satterthwaite,
                residual_covariance: ResidualCovariance::CompoundSymmetry,
                fit_reml_on_missing: false,
                compute_effect_sizes: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 1 },
                    threshold: 0.01,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                control_factor: Some(1),
                all_pairs_factor: None,
                sphericity_correction: RmSphericityCorrection::HuynhFeldt,
                reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
                comparison_family_mode: FactorialComparisonFamilyMode::PerSliceFamilies,
                swap_direction: true,
                heteroscedasticity_test: true,
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "factorial_anova_2way_reml_preselected_pairs",
            DS_GRP_2X3,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
                mixed_effects_reml: true,
                df_method: MixedModelDfMethod::Satterthwaite,
                residual_covariance: ResidualCovariance::Ar1,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
                comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
                preselected_pairs: vec![(0, 1), (0, 3)],
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "factorial_anova_3way_rm_flags",
            DS_GRP_3WAY,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                three_way: true,
                max_interaction_order: 3,
                repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
                sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
                three_way_rm_factors: Some([true, false, true]),
                emit_consolidated_data_tab: true,
                all_pairs_factor: Some(1),
                comparison_family_mode: FactorialComparisonFamilyMode::TwoFactorFamilies,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "factorial_anova_mv_multifactor",
            DS_MV_RICH,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                multifactor_columns: vec![1, 5],
                response_column: Some(0),
                max_interaction_order: 2,
                ss_type: SumOfSquaresType::TypeI,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, threshold: 0.05, ..MultiplicitySpec::default() },
                formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1), FormulaTerm::Main(5)] }),
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 9. NestedComparison (ANOVA + Dunnett, and 2-group t-test)
        // ------------------------------------------------------------------
        case(
            "nested_anova_satterthwaite_dunnett",
            DS_NESTED_3,
            AnalysisKind::NestedComparison(NestedAnalysisSpec {
                two_group_t_test: false,
                df_method: MixedModelDfMethod::Satterthwaite,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 1 },
                    threshold: 0.01,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                difference_direction: None,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "nested_two_group_t",
            DS_NESTED_3,
            AnalysisKind::NestedComparison(NestedAnalysisSpec {
                two_group_t_test: true,
                df_method: MixedModelDfMethod::KenwardRoger,
                multiplicity: MultiplicitySpec::default(),
                difference_direction: None,
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
    ]
}

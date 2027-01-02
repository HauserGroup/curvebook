//! Rich non-default test case generators for Contingency, Survival, ROC, GLM, Multivariate,
//! Linear Regression, Spline/LOWESS, P-Value Stack, Simple Logistic, Levene, AUC, Row Statistics,
//! Fraction of Total, Curve Calculus, Monte Carlo, Frequency Distribution, ANCOVA, MANOVA,
//! Competing Risks, and Cochran-Mantel-Haenszel analyses.

use curvebook_doc::{
    AnalysisKind, AncovaSpec, AreaUnderCurveSpec, AucBaseline, AucReplicateMode, ClusterDirection, ClusterDistance, ClusterLinkage, CmhSpec,
    CompetingRisksSpec, ContingencyMethod, ContingencySpec, CorrelationMethod, CovariateProfile, CoxTieMethod, CurveCalculusOp, CurveCalculusSpec,
    DemingErrorSpec, DiagnosticCiMethod, FormulaTerm, FractionDenominator, FractionOfTotalSpec, FrequencyBinningRule, FrequencyDistributionSpec,
    FrequencyOutputMode, GlmDispersionMode, GlmFamily, GlmSpec, GlmWeightSpec, KMeansAlgorithm, KappaWeighting, LeveneCenter, LeveneTestSpec,
    LinearRegressionSpec, LowessPreset, ManovaSpec, ModelFormulaSpec, MonteCarloHitOp, MonteCarloHitRule, MonteCarloSpec, MonteCarloTrackedScalar,
    MultiplicityMethod, MultiplicitySpec, MultivariateSpec, PValueStackMethod, PValueStackSpec, PcaRetentionRule, ProportionCiMethod,
    RegressionCiMethod, ReplicateFitMode, RocCiMethod, RocSpec, RowStatisticsSpec, RowSummaryKind, SimpleLogisticSpec, SplineLowessMethod,
    SplineLowessSpec, SubcolumnAggregation, SumOfSquaresType, SurvivalAnalysisSpec, SurvivalOtherValuePolicy,
};

use super::fixtures::{
    DS_COL_PVAL, DS_COL_ROC, DS_COL_UNPAIRED, DS_CONT_2X2, DS_CONT_3X3, DS_CONT_CMH, DS_GRP_2X3, DS_MV_RICH, DS_POW_2, DS_POW_3, DS_SURV_3,
    DS_XY_BIN, DS_XY_DUP_DEMING, DS_XY_MULTI, DS_XY_REP, DS_XY_SUMMARY_SD,
};
use super::{SpecMeta, StatsDialogCase};

fn case(name: &'static str, source_sheet_id: &'static str, kind: AnalysisKind, meta: SpecMeta) -> StatsDialogCase {
    StatsDialogCase { name, source_sheet_id, kind, meta, allow_failed: false }
}

/// Systematic non-default cases for Contingency, Survival, ROC, GLM, Multivariate, Linear
/// Regression, Spline/LOWESS, P-Value Stack, Simple Logistic, Levene, AUC, Row Statistics,
/// Fraction of Total, Curve Calculus, Monte Carlo, Frequency Distribution, ANCOVA, MANOVA,
/// Competing Risks, and CMH.
pub(super) fn build_other_stats_cases() -> Vec<StatsDialogCase> {
    vec![
        // ------------------------------------------------------------------
        // 10. Contingency (2x2 Yates + OR/RR + Diag ClopperPearson + NNT, Kappa, ExactBinomial)
        // ------------------------------------------------------------------
        case(
            "contingency_2x2_yates_or_diag_nnt",
            DS_CONT_2X2,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: true },
                compute_odds_and_risk_ratios: true,
                compute_sensitivity_specificity: true,
                diagnostic_ci_method: DiagnosticCiMethod::ClopperPearson,
                compute_phi_and_cramers_v: true,
                expected_proportions: None,
                expected_input_mode: None,
                null_proportion: None,
                nnt_treatment_row: Some(1),
                nnt_outcome_column: Some(1),
                nnt_outcome_is_adverse: Some(false),
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "contingency_3x3_cohen_kappa_quadratic",
            DS_CONT_3X3,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic },
                compute_phi_and_cramers_v: true,
                ..ContingencySpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "contingency_pow_exact_binomial",
            DS_POW_2,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::ExactBinomial,
                null_proportion: Some(0.375),
                ..ContingencySpec::default()
            }),
            SpecMeta::non_default_b(),
        ),
        case(
            "contingency_pow_gof_expected_props",
            DS_POW_3,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                expected_proportions: Some(vec![0.2, 0.5, 0.3]),
                ..ContingencySpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "contingency_2x2_barnard_exact",
            DS_CONT_2X2,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::BarnardExact,
                compute_odds_and_risk_ratios: true,
                ..ContingencySpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "contingency_2x2_mcnemar",
            DS_CONT_2X2,
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::McNemarPaired, ..ContingencySpec::default() }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 11. Survival (KM on Survival table, KM on MV table, Cox PH on MV table)
        // ------------------------------------------------------------------
        case(
            "survival_km_3cohort_rmst_trend_mult",
            DS_SURV_3,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: true,
                trend_test: true,
                asymmetrical_greenwood_ci: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::HolmBonferroni,
                    threshold: 0.01,
                    report_confidence_intervals: true,
                    control_column: Some(1),
                    selected_pairs: None,
                },
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                treat_other_as: SurvivalOtherValuePolicy::Censor,
                status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                    event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                    censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
                }),
                ratio_median_ci: true,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: true,
                rmst_horizon: Some(18.5),
                reference_group: None,
                display_metric: None,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "survival_km_mv_rmst",
            DS_MV_RICH,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: true,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
                mv_time_column: Some(3),
                mv_status_column: Some(4),
                mv_group_column: Some(1),
                treat_other_as: SurvivalOtherValuePolicy::Exclude,
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: true,
                rmst_horizon: Some(15.0),
                reference_group: None,
                display_metric: None,
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "survival_cox_ph_exact_profile",
            DS_MV_RICH,
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 3,
                status_column: 4,
                predictor_columns: vec![0, 1, 2],
                reference_levels: vec![(1, String::from("Low"))],
                tie_method: CoxTieMethod::Exact,
                formula: Some(ModelFormulaSpec {
                    include_intercept: true,
                    terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1), FormulaTerm::Main(2)],
                }),
                covariate_profiles: vec![CovariateProfile {
                    label: String::from("High-Risk Profile"),
                    numeric_values: vec![(0, 16.5), (2, 4.25)],
                    categorical_values: vec![(1, String::from("High"))],
                }],
                nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] }),
                emit_cox_snell_residuals: true,
                ci_method: RegressionCiMethod::ProfileLikelihood,
                treat_other_as: SurvivalOtherValuePolicy::Censor,
                status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                    event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                    censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
                }),
            }),
            SpecMeta::non_default_b(),
        ),
        case(
            "survival_km_mv_stratified_group_cols",
            DS_MV_RICH,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: false,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, threshold: 0.05, ..MultiplicitySpec::default() },
                mv_time_column: Some(3),
                mv_status_column: Some(4),
                mv_group_column: None,
                treat_other_as: SurvivalOtherValuePolicy::Exclude,
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: vec![1, 5],
                compute_rmst: true,
                rmst_horizon: Some(12.345),
                reference_group: None,
                display_metric: None,
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 12. RocCurve (HanleyMcNeil + Newcombe + prespecified cutpoint)
        // ------------------------------------------------------------------
        case(
            "roc_hanley_cutpoint",
            DS_COL_ROC,
            AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: Some(7.75), ..RocSpec::default() }),
            SpecMeta::non_default_a(),
        ),
        case(
            "roc_newcombe_small_cutpoint",
            DS_COL_ROC,
            AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::Newcombe, prespecified_cutpoint: Some(1e-9), ..RocSpec::default() }),
            SpecMeta::non_default_b(),
        ),
        // ------------------------------------------------------------------
        // 13. GeneralizedLinearModel (Linear weighted/sandwich, Logistic cutoff/profile, Poisson Quasi, NegBin)
        // ------------------------------------------------------------------
        case(
            "glm_linear_weighted_sandwich_profile",
            DS_MV_RICH,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2, 7],
                reference_levels: vec![(1, String::from("Low"))],
                compute_vif: false,
                formula: Some(ModelFormulaSpec {
                    include_intercept: true,
                    terms: vec![FormulaTerm::Main(1), FormulaTerm::Main(2), FormulaTerm::Main(7), FormulaTerm::Interaction2(1, 2)],
                }),
                nested_comparison: Some(ModelFormulaSpec {
                    include_intercept: true,
                    terms: vec![FormulaTerm::Main(1), FormulaTerm::Main(2), FormulaTerm::Main(7)],
                }),
                weights: GlmWeightSpec::Column(8),
                dispersion_mode: GlmDispersionMode::RobustSandwich,
                classification_cutoff: None,
                ci_method: RegressionCiMethod::ProfileLikelihood,
                emit_influence_diagnostics: true,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "glm_logistic_cutoff",
            DS_MV_RICH,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 4,
                predictor_columns: vec![0, 2],
                reference_levels: Vec::new(),
                compute_vif: true,
                classification_cutoff: Some(0.35),
                ci_method: RegressionCiMethod::ProfileLikelihood,
                emit_influence_diagnostics: true,
                ..GlmSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "glm_poisson_quasipoisson",
            DS_MV_RICH,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 8,
                predictor_columns: vec![1, 2],
                compute_vif: false,
                dispersion_mode: GlmDispersionMode::QuasiPoisson,
                ..GlmSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "glm_negative_binomial",
            DS_MV_RICH,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::NegativeBinomial,
                response_column: 8,
                predictor_columns: vec![1, 2],
                compute_vif: false,
                emit_influence_diagnostics: true,
                ..GlmSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 14. Multivariate (PCA, PCR, CorrelationMatrix, Clustering, MultipleImputation)
        // ------------------------------------------------------------------
        case(
            "multivariate_pca_non_default",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: false,
                parallel_analysis_seed: Some(1234),
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::CumulativeVariancePercent(85.0),
                emit_extra_matrices: true,
            }),
            SpecMeta::non_default_a().with_selected(vec![0, 2, 3, 7]),
        ),
        case(
            "multivariate_pcr_fixed_count",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: Some(77),
                pcr_outcome_column: Some(0),
                retention_rule: PcaRetentionRule::FixedCount(2),
                emit_extra_matrices: true,
            }),
            SpecMeta::default_meta().with_selected(vec![2, 3, 7]),
        ),
        case(
            "multivariate_corr_kendall",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method: CorrelationMethod::KendallTauB }),
            SpecMeta::non_default_b().with_selected(vec![0, 2, 3, 7]),
        ),
        case(
            "multivariate_corr_legacy_spearman",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method: CorrelationMethod::Spearman }),
            SpecMeta::default_meta().with_selected(vec![0, 2, 7]),
        ),
        case(
            "multivariate_clustering_full_non_default",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(3),
                distance: ClusterDistance::Manhattan,
                linkage: ClusterLinkage::Complete,
                k_sweep_max: Some(5),
                consensus_optimal_k: true,
                kmeans_algorithm: KMeansAlgorithm::HartiganWong,
                cluster_direction: ClusterDirection::Both,
                cut_height: Some(4.5),
                emit_anova_tab: true,
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2, 3, 7]),
        ),
        case(
            "multivariate_imputation_pooled",
            DS_MV_RICH,
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 6,
                max_iters: 10,
                seed: 9876,
                response_column: Some(11),
                predictor_columns: vec![0, 2, 7],
            }),
            SpecMeta::non_default_a(),
        ),
        // ------------------------------------------------------------------
        // 15. LinearRegression (OLS fixed point + range + plot window + RowMeansOnly, Deming SDs, Deming duplicates)
        // ------------------------------------------------------------------
        case(
            "linear_regression_ols_fixed_point_range",
            DS_XY_REP,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: false,
                force_through_origin: false,
                fixed_point: Some((1.5, 4.25)),
                standard_addition: true,
                extend_line_to_x_intercept: true,
                deming_error: DemingErrorSpec::EqualError,
                deming_error_from_duplicates: false,
                confidence_bands: true,
                working_hotelling_bands: true,
                prediction_bands: true,
                interpolate_unknowns: true,
                x_range_filter: Some((Some(0.5), Some(13.5))),
                plot_x_min: Some(0.25),
                plot_x_max: Some(15.75),
                plot_segments: Some(240),
                replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "linear_regression_deming_sds",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.35, sd_y: 0.85 },
                confidence_bands: false,
                prediction_bands: false,
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::non_default_b().with_selected(vec![0, 2]),
        ),
        case(
            "linear_regression_deming_variance_ratio",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::VarianceRatio { lambda: 1.75 },
                deming_error_from_duplicates: false,
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "linear_regression_deming_duplicates",
            DS_XY_DUP_DEMING,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::EqualError,
                deming_error_from_duplicates: true,
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        case(
            "linear_regression_small_floats_and_summary_sd",
            DS_XY_SUMMARY_SD,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: false,
                fixed_point: Some((1e-9, 1.0 / 3.0)),
                x_range_filter: Some((Some(1e-9), Some(11.0 + 1.0 / 3.0))),
                plot_x_min: Some(1e-9),
                plot_x_max: Some(12.0 + 1.0 / 7.0),
                plot_segments: Some(150),
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::unicode_custom_conf(),
        ),
        case(
            "linear_regression_deming_tiny_sds",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: 1e-8, sd_y: 1.0 / 3.0 },
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0]),
        ),
        // ------------------------------------------------------------------
        // 16. FitSplineLowess (SmoothingSpline df + window, LOWESS custom fraction + iters)
        // ------------------------------------------------------------------
        case(
            "spline_lowess_smoothing_df",
            DS_XY_MULTI,
            AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::SmoothingSpline,
                segment_count: 320,
                smoothing_knots: None,
                smoothing_df: Some(4.5),
                lowess_preset: LowessPreset::Fine,
                lowess_fraction: None,
                lowess_robustness_iters: 4,
                plot_x_min: Some(1.5),
                plot_x_max: Some(27.5),
                emit_curve_coordinates_tab: true,
                interpolate_unknowns: true,
            }),
            SpecMeta::non_default_a().with_selected(vec![0, 2]),
        ),
        case(
            "spline_lowess_smoothing_knots",
            DS_XY_MULTI,
            AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::SmoothingSpline,
                segment_count: 320,
                smoothing_knots: Some(6),
                smoothing_df: None,
                lowess_preset: LowessPreset::Fine,
                lowess_fraction: None,
                lowess_robustness_iters: 4,
                plot_x_min: Some(1.5),
                plot_x_max: Some(27.5),
                emit_curve_coordinates_tab: true,
                interpolate_unknowns: true,
            }),
            SpecMeta::non_default_a().with_selected(vec![0, 2]),
        ),
        case(
            "spline_lowess_custom_fraction",
            DS_XY_MULTI,
            AnalysisKind::FitSplineLowess(SplineLowessSpec {
                method: SplineLowessMethod::Lowess,
                segment_count: 160,
                lowess_preset: LowessPreset::Coarse,
                lowess_fraction: Some(0.42),
                lowess_robustness_iters: 5,
                emit_curve_coordinates_tab: true,
                ..SplineLowessSpec::default()
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 17. PValueStack (HolmSidak + explicit column, TwoStageBky + selected_data_sets)
        // ------------------------------------------------------------------
        case(
            "pvalue_stack_holm_sidak_col",
            DS_COL_PVAL,
            AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::HolmSidak, threshold: 0.025, column: Some(1) }),
            SpecMeta::non_default_a(),
        ),
        case(
            "pvalue_stack_bky_selected",
            DS_COL_PVAL,
            AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::TwoStageBky, threshold: 0.08, column: None }),
            SpecMeta::default_meta().with_selected(vec![0]),
        ),
        // ------------------------------------------------------------------
        // 18. SimpleLogisticRegression
        // ------------------------------------------------------------------
        case(
            "simple_logistic_cutoff_window",
            DS_XY_BIN,
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec {
                emit_row_classification: false,
                confidence_bands: false,
                classification_cutoff: 1.0 / 3.0,
                plot_x_min: Some(1.0 / 3.0),
                plot_x_max: Some(10.0 + 1.0 / 7.0),
                plot_segments: Some(180),
            }),
            SpecMeta::non_default_a().with_selected(vec![1]),
        ),
        // ------------------------------------------------------------------
        // 19. LeveneTest
        // ------------------------------------------------------------------
        case(
            "levene_mean_centered_subset",
            DS_COL_UNPAIRED,
            AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean }),
            SpecMeta::non_default_b().with_selected(vec![0, 2]),
        ),
        // ------------------------------------------------------------------
        // 20. AreaUnderCurve (fixed baseline + bounds + PerSubject, FirstPoint + Bailer)
        // ------------------------------------------------------------------
        case(
            "auc_fixed_baseline_bounds_per_subject",
            DS_XY_REP,
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
                baseline: AucBaseline::Fixed { value: 3.25 },
                x_min: Some(1.5),
                x_max: Some(12.5),
                replicate_mode: AucReplicateMode::PerSubject,
                min_peak_height: 1.5,
                min_area_fraction: 0.12,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "auc_first_point_bailer",
            DS_XY_REP,
            AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
                baseline: AucBaseline::FirstPoint,
                x_min: None,
                x_max: Some(10.0),
                replicate_mode: AucReplicateMode::IndependentCohortsBailer,
                min_peak_height: 1e-9,
                min_area_fraction: 1.0 / 7.0,
            }),
            SpecMeta::non_default_b(),
        ),
        // ------------------------------------------------------------------
        // 21. RowStatistics
        // ------------------------------------------------------------------
        case(
            "row_stats_median_percentiles",
            DS_GRP_2X3,
            AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianPercentiles, upper_percentile: Some(92.5) }),
            SpecMeta::non_default_a(),
        ),
        case(
            "row_stats_geomean_ci",
            DS_GRP_2X3,
            AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::GeometricMeanCi, upper_percentile: None }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 22. FractionOfTotal
        // ------------------------------------------------------------------
        case(
            "fraction_of_total_all_three_wilson",
            DS_CONT_2X2,
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec {
                denominator: FractionDenominator::AllThree,
                output_percent: false,
                ci_method: ProportionCiMethod::Wilson,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "fraction_of_total_row_clopper_pearson",
            DS_CONT_3X3,
            AnalysisKind::FractionOfTotal(FractionOfTotalSpec {
                denominator: FractionDenominator::RowTotal,
                output_percent: false,
                ci_method: ProportionCiMethod::ClopperPearson,
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 23. CurveCalculus (CumulativeIntegral, SavitzkyGolay, Lowess)
        // ------------------------------------------------------------------
        case(
            "curve_calculus_integral_baseline",
            DS_XY_MULTI,
            AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::CumulativeIntegral { baseline: 4.75 } }),
            SpecMeta::non_default_a().with_selected(vec![0, 2]),
        ),
        case(
            "curve_calculus_savitzky_golay",
            DS_XY_MULTI,
            AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::SmoothSavitzkyGolay { window: 7, order: 3 } }),
            SpecMeta::default_meta(),
        ),
        case(
            "curve_calculus_lowess",
            DS_XY_MULTI,
            AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::SmoothLowess { span: 0.45, robustness_iters: 4 } }),
            SpecMeta::non_default_b(),
        ),
        // ------------------------------------------------------------------
        // 24. MonteCarloSimulation
        // ------------------------------------------------------------------
        StatsDialogCase {
            name: "monte_carlo_non_default_spec",
            source_sheet_id: DS_COL_UNPAIRED,
            kind: AnalysisKind::MonteCarloSimulation(MonteCarloSpec {
                seed: 1337,
                iterations: 25,
                downstream_result_sheet_id: None,
                tracked_scalars: vec![MonteCarloTrackedScalar {
                    label: String::from("Mean"),
                    result_sheet_id: None,
                    parameter_key: String::from("mean"),
                    data_set_index: Some(0),
                }],
                hit_rules: vec![MonteCarloHitRule { scalar_index: 0, op: MonteCarloHitOp::Between, threshold: 8.0, upper_threshold: Some(15.0) }],
                exclude_flagged_fits: true,
            }),
            meta: SpecMeta::non_default_a(),
            allow_failed: true,
        },
        // ------------------------------------------------------------------
        // 25. FrequencyDistribution (ExplicitWidth + centers + CumulativePercentages + Gaussian)
        // ------------------------------------------------------------------
        case(
            "frequency_explicit_width_centers_gaussian",
            DS_COL_UNPAIRED,
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
                binning_rule: FrequencyBinningRule::ExplicitWidth { width: 1.5 },
                first_bin_center: Some(9.5),
                last_bin_center: Some(20.0),
                output_mode: FrequencyOutputMode::CumulativePercentages,
                overlay_gaussian: true,
                aggregation: SubcolumnAggregation::RowMeans,
                create_histogram_graph: false,
            }),
            SpecMeta::non_default_a().with_selected(vec![0, 2]),
        ),
        case(
            "frequency_scott_density",
            DS_COL_UNPAIRED,
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
                binning_rule: FrequencyBinningRule::AutoScott,
                first_bin_center: None,
                last_bin_center: None,
                output_mode: FrequencyOutputMode::Density,
                overlay_gaussian: true,
                aggregation: SubcolumnAggregation::PerSubcolumn,
                create_histogram_graph: true,
            }),
            SpecMeta::default_meta(),
        ),
        // ------------------------------------------------------------------
        // 26. Ancova (MV + Dunnett + TypeI, and XY + HolmBonferroni)
        // ------------------------------------------------------------------
        case(
            "ancova_mv_type1_dunnett",
            DS_MV_RICH,
            AnalysisKind::Ancova(AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![2, 7],
                ss_type: SumOfSquaresType::TypeI,
                test_homogeneity_of_slopes: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 1 },
                    threshold: 0.01,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                compute_effect_sizes: false,
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "ancova_xy_holm",
            DS_XY_MULTI,
            AnalysisKind::Ancova(AncovaSpec {
                ss_type: SumOfSquaresType::TypeI,
                test_homogeneity_of_slopes: false,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..MultiplicitySpec::default() },
                compute_effect_sizes: true,
                ..AncovaSpec::default()
            }),
            SpecMeta::default_meta().with_selected(vec![0, 2]),
        ),
        // ------------------------------------------------------------------
        // 27. Manova
        // ------------------------------------------------------------------
        case(
            "manova_mv_explicit_responses",
            DS_MV_RICH,
            AnalysisKind::Manova(ManovaSpec { group_column: Some(1), response_columns: vec![0, 2, 7] }),
            SpecMeta::non_default_a(),
        ),
        // ------------------------------------------------------------------
        // 28. CompetingRisks
        // ------------------------------------------------------------------
        case(
            "competing_risks_rho_linear_ci",
            DS_MV_RICH,
            AnalysisKind::CompetingRisks(CompetingRisksSpec {
                time_column: Some(3),
                status_column: Some(9),
                group_column: Some(1),
                censored_code: 0.0,
                primary_event_code: 1.0,
                competing_event_code: Some(2.0),
                gray_rho: 1.25,
                log_log_ci: false,
            }),
            SpecMeta::non_default_b(),
        ),
        // ------------------------------------------------------------------
        // 29. CochranMantelHaenszel (MV with counts & 4-col Contingency)
        // ------------------------------------------------------------------
        case(
            "cmh_mv_uncorrected_with_counts",
            DS_MV_RICH,
            AnalysisKind::CochranMantelHaenszel(CmhSpec {
                continuity_correction: false,
                exposure_column: Some(6),
                outcome_column: Some(10),
                stratum_column: Some(5),
                count_column: Some(8),
            }),
            SpecMeta::non_default_a(),
        ),
        case(
            "cmh_contingency_uncorrected",
            DS_CONT_CMH,
            AnalysisKind::CochranMantelHaenszel(CmhSpec { continuity_correction: false, ..CmhSpec::default() }),
            SpecMeta::default_meta(),
        ),
    ]
}

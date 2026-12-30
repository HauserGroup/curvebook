//! Rich non-default [`PowerAnalysisSpec`] cases across all 9 [`PowerTestFamily`] variants,
//! all 3 [`PowerSolveTarget`] variants, all [`PowerEffectSpec`] parameterizations, and
//! retrodesign / tail / allocation / info-sheet options.

use curvebook_doc::{
    AnalysisKind, CorrelationPowerMethod, PowerAnalysisSpec, PowerEffectSpec, PowerOneSidedDirection, PowerSolveTarget, PowerTailMode,
    PowerTestFamily, SheetId, SurvivalPowerMethod, TwoProportionsMethod,
};

use super::fixtures::{DS_COL_UNPAIRED, INFO_STUDY};
use super::{SpecMeta, StatsDialogCase};

fn power_case(name: &'static str, spec: PowerAnalysisSpec, meta: SpecMeta) -> StatsDialogCase {
    StatsDialogCase { name, source_sheet_id: DS_COL_UNPAIRED, kind: AnalysisKind::PowerAnalysis(spec), meta, allow_failed: false }
}

/// Systematic non-default Power Studio cases covering every family, solve target, effect input mode,
/// tail mode, allocation ratio, unequal SDs, paired correlation, survival event probabilities, and
/// retrodesign assumptions.
pub(super) fn build_power_studio_cases() -> Vec<StatsDialogCase> {
    vec![
        // 1. TwoSampleUnpairedT — SampleSize, MeanDiffAndSd with unequal sd_group2, one-sided Less, unequal allocation
        power_case(
            "power_unpaired_t_mean_diff_unequal_sd_samplesize",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Less),
                alpha: 0.01,
                target_power: Some(0.90),
                sample_size: None,
                sample_size_group2: None,
                allocation_ratio: 2.0,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: -3.5, sd: 2.2, sd_group2: Some(3.8), within_pair_correlation: None },
                info_sheet_id: Some(SheetId::new(INFO_STUDY)),
                assumed_true_effect: Some(0.65),
                assumed_effect_source: Some(String::from("prior phase II cohort")),
                ..Default::default()
            },
            SpecMeta::non_default_a(),
        ),
        // 2. TwoSampleUnpairedT — Power solve with explicit sample_size_group2 & Standardized effect
        power_case(
            "power_unpaired_t_power_explicit_n2_range_retro",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                alpha: 0.025,
                target_power: None,
                sample_size: Some(24.0),
                sample_size_group2: Some(36.0),
                allocation_ratio: 1.5,
                effect: PowerEffectSpec::Standardized(0.62),
                assumed_true_effect_range: Some([0.35, 0.85]),
                assumed_effect_source: Some(String::from("meta-analysis CI")),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 3. TwoSampleUnpairedT — DetectableEffect with MeanDiffAndSd scale & tiny alpha (0.0004)
        power_case(
            "power_unpaired_t_mde_unequal_sd_small_alpha",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.0004,
                target_power: Some(0.85),
                sample_size: Some(28.0),
                sample_size_group2: None,
                allocation_ratio: 1.5,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 2.5, sd_group2: Some(4.2), within_pair_correlation: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 4. TwoSamplePairedT — SampleSize, MeanDiffAndSd with sd_group2 AND within_pair_correlation
        power_case(
            "power_paired_t_mean_diff_sd_corr_samplesize",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                alpha: 0.01,
                target_power: Some(0.92),
                sample_size: None,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 4.2, sd: 6.5, sd_group2: Some(7.8), within_pair_correlation: Some(0.65) },
                ..Default::default()
            },
            SpecMeta::non_default_b(),
        ),
        // 5. TwoSamplePairedT — Power solve, PairedDiff direct (mean_diff, sd_diff)
        power_case(
            "power_paired_t_paired_diff_direct_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.02,
                target_power: None,
                sample_size: Some(18.0),
                effect: PowerEffectSpec::PairedDiff { mean_diff: 2.4, sd_diff: 3.1 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 6. TwoSamplePairedT — DetectableEffect with PairedDiff scale
        power_case(
            "power_paired_t_mde_paired_diff",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.005,
                target_power: Some(0.90),
                sample_size: Some(22.0),
                effect: PowerEffectSpec::PairedDiff { mean_diff: 0.0, sd_diff: 4.5 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 7. TwoSamplePairedT — MeanDiffAndSd with within_pair_correlation = None (saved without r)
        power_case(
            "power_paired_t_mean_diff_no_corr_saved",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.85),
                sample_size: None,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 3.0, sd: 5.0, sd_group2: None, within_pair_correlation: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 8. OneSampleT — Power solve with MeanDiffAndSd & one-sided Less
        power_case(
            "power_one_sample_t_mean_diff_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneSampleT,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Less),
                alpha: 0.01,
                target_power: None,
                sample_size: Some(30.0),
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.75, sd: 3.25, sd_group2: None, within_pair_correlation: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 9. OneWayAnova — SampleSize with GroupMeansAndSd (4 groups)
        power_case(
            "power_one_way_anova_group_means_4grp",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneWayAnova,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.90),
                sample_size: None,
                num_groups: Some(4),
                effect: PowerEffectSpec::GroupMeansAndSd { means: vec![10.0, 12.5, 15.0, 18.5], within_sd: 4.2 },
                ..Default::default()
            },
            SpecMeta::non_default_a(),
        ),
        // 10. OneWayAnova — DetectableEffect with 5 groups
        power_case(
            "power_one_way_anova_mde_5grp",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneWayAnova,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: Some(0.85),
                sample_size: Some(16.0),
                num_groups: Some(5),
                effect: PowerEffectSpec::Unspecified,
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 11. TwoProportions — SampleSize, TwoProportions (p1, p2), Unpooled, continuity_correction: true, allocation 2.0
        power_case(
            "power_two_proportions_unpooled_cc_samplesize",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoProportions,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                alpha: 0.025,
                target_power: Some(0.90),
                sample_size: None,
                allocation_ratio: 2.0,
                two_proportions_mode: TwoProportionsMethod::Unpooled,
                continuity_correction: true,
                effect: PowerEffectSpec::TwoProportions { p1: 0.44, p2: 0.22 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 12. TwoProportions — DetectableEffect with BaselineProportion & CohensH
        power_case(
            "power_two_proportions_mde_baseline_cohens_h",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoProportions,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.85),
                sample_size: Some(60.0),
                sample_size_group2: Some(90.0),
                allocation_ratio: 1.5,
                two_proportions_mode: TwoProportionsMethod::CohensH,
                continuity_correction: false,
                effect: PowerEffectSpec::BaselineProportion { p1: 0.30 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 13. Correlation — SampleSize with ExactTTransform & one-sided Greater
        power_case(
            "power_correlation_exact_t_samplesize",
            PowerAnalysisSpec {
                family: PowerTestFamily::Correlation,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                alpha: 0.01,
                target_power: Some(0.90),
                sample_size: None,
                correlation_method: CorrelationPowerMethod::ExactTTransform,
                effect: PowerEffectSpec::Standardized(0.38),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 14. Correlation — Power with FisherZWithTCrit
        power_case(
            "power_correlation_fisher_tcrit_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::Correlation,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: None,
                sample_size: Some(45.0),
                correlation_method: CorrelationPowerMethod::FisherZWithTCrit,
                effect: PowerEffectSpec::Standardized(0.32),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 15. ChiSquare — SampleSize with df = 4.0 & non-default w
        power_case(
            "power_chi_square_df4_samplesize",
            PowerAnalysisSpec {
                family: PowerTestFamily::ChiSquare,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.95),
                sample_size: None,
                chi_square_df: 4.0,
                effect: PowerEffectSpec::Standardized(0.28),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 16. SimpleLinearRegression — SampleSize with RegressionSlope
        power_case(
            "power_linear_reg_slope_samplesize",
            PowerAnalysisSpec {
                family: PowerTestFamily::SimpleLinearRegression,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
                alpha: 0.025,
                target_power: Some(0.90),
                sample_size: None,
                effect: PowerEffectSpec::RegressionSlope { beta1: 0.75, sigma_x: 2.4, sigma_eps: 3.8 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 17. SimpleLinearRegression — Power with RSquared
        power_case(
            "power_linear_reg_r_squared_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::SimpleLinearRegression,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: None,
                sample_size: Some(42.0),
                effect: PowerEffectSpec::RSquared(0.22),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 18. LogRankSurvival — SampleSize, Freedman, HazardRatio with explicit arm event probs & allocation 1.5
        power_case(
            "power_log_rank_freedman_hr_event_probs",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Less),
                alpha: 0.025,
                target_power: Some(0.90),
                sample_size: None,
                allocation_ratio: 1.5,
                survival_method: SurvivalPowerMethod::Freedman,
                event_prob_group1: Some(0.60),
                event_prob_group2: Some(0.42),
                effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.62, event_prob_group1: Some(0.60), event_prob_group2: Some(0.42) },
                ..Default::default()
            },
            SpecMeta::non_default_b(),
        ),
        // 19. LogRankSurvival — Power solve with target_events (events-only mode)
        power_case(
            "power_log_rank_target_events_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: None,
                sample_size: None,
                allocation_ratio: 1.0,
                survival_method: SurvivalPowerMethod::Schoenfeld,
                target_events: Some(84.0),
                effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.65, event_prob_group1: None, event_prob_group2: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 20. TwoSamplePairedT — small fractional values & tiny alpha & high correlation
        power_case(
            "power_paired_t_small_floats_high_corr",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.0000125,
                target_power: Some(0.9255),
                sample_size: None,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 1e-6, sd: 2e-6, sd_group2: Some(3e-6), within_pair_correlation: Some(1.0 / 3.0) },
                assumed_true_effect: Some(0.0005),
                assumed_effect_source: Some(String::from("pilot micro-assay")),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 29. TwoSampleUnpairedT — alpha above sidebar scrub range (0.30) and non-round target_power
        power_case(
            "power_unpaired_t_wide_alpha_and_precise_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.30,
                target_power: Some(0.9255),
                sample_size: None,
                effect: PowerEffectSpec::Standardized(0.65),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 21. TwoSamplePairedT — DetectableEffect with MeanDiffAndSd (unequal SDs + correlation)
        power_case(
            "power_paired_t_mde_mean_diff_sd_corr",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.85),
                sample_size: Some(25.0),
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 3.2, sd_group2: Some(4.8), within_pair_correlation: Some(0.55) },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 22. TwoSampleUnpairedT — DetectableEffect with non-zero saved mean_diff & unequal SDs
        power_case(
            "power_unpaired_t_mde_nonzero_meandiff",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: Some(0.90),
                sample_size: Some(26.5),
                allocation_ratio: 1.375,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.5, sd: 2.0, sd_group2: Some(4.0), within_pair_correlation: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 23. LogRankSurvival — DetectableEffect with arm-1 event_prob only & small HR/prob
        power_case(
            "power_log_rank_mde_arm1_prob_only",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.85),
                sample_size: Some(120.0),
                allocation_ratio: 1.5,
                survival_method: SurvivalPowerMethod::Schoenfeld,
                event_prob_group1: Some(0.0213),
                event_prob_group2: None,
                effect: PowerEffectSpec::Unspecified,
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 24. LogRankSurvival — SampleSize with small HR (0.05) and small arm probs
        power_case(
            "power_log_rank_small_hr_and_probs",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.005,
                target_power: Some(0.90),
                sample_size: None,
                survival_method: SurvivalPowerMethod::Freedman,
                event_prob_group1: Some(0.0213),
                event_prob_group2: Some(0.0187),
                effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.05, event_prob_group1: Some(0.0213), event_prob_group2: Some(0.0187) },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 25. Correlation — DetectableEffect with ConditionalSlopeT & retrodesign range
        power_case(
            "power_correlation_mde_conditional_slope_retro",
            PowerAnalysisSpec {
                family: PowerTestFamily::Correlation,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.02,
                target_power: Some(0.85),
                sample_size: Some(38.0),
                correlation_method: CorrelationPowerMethod::ConditionalSlopeT,
                effect: PowerEffectSpec::Unspecified,
                assumed_true_effect_range: Some([0.0002, 0.0015]),
                assumed_effect_source: Some(String::from("small-signal prior")),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 26. SimpleLinearRegression — DetectableEffect with RegressionSlope scale
        power_case(
            "power_linear_reg_mde_slope_scale",
            PowerAnalysisSpec {
                family: PowerTestFamily::SimpleLinearRegression,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.90),
                sample_size: Some(34.0),
                effect: PowerEffectSpec::RegressionSlope { beta1: 0.0, sigma_x: 1.75, sigma_eps: 2.85 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 27. ChiSquare — Power solve with fractional df = 2.5
        power_case(
            "power_chi_square_fractional_df_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::ChiSquare,
                solve_target: PowerSolveTarget::Power,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: None,
                sample_size: Some(75.0),
                chi_square_df: 2.5,
                effect: PowerEffectSpec::Standardized(0.31),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 28. TwoSampleUnpairedT — GroupMeansAndSd two-element variant
        power_case(
            "power_unpaired_t_group_means_variant",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.85),
                sample_size: None,
                effect: PowerEffectSpec::GroupMeansAndSd { means: vec![10.0, 14.5], within_sd: 3.2 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 30. TwoSamplePairedT — DetectableEffect with MeanDiffAndSd & within_pair_correlation: None
        power_case(
            "power_paired_t_mde_mean_diff_no_corr",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSamplePairedT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.85),
                sample_size: Some(24.0),
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 4.0, sd_group2: Some(6.0), within_pair_correlation: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 31. OneWayAnova — DetectableEffect with GroupMeansAndSd scale
        power_case(
            "power_one_way_anova_mde_group_means_scale",
            PowerAnalysisSpec {
                family: PowerTestFamily::OneWayAnova,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.01,
                target_power: Some(0.90),
                sample_size: Some(18.0),
                num_groups: Some(3),
                effect: PowerEffectSpec::GroupMeansAndSd { means: vec![10.0, 14.0, 18.0], within_sd: 3.5 },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 32. TwoSampleUnpairedT — target_power above sidebar scrub range (99.8%) & repeating alpha
        power_case(
            "power_unpaired_t_high_target_power_repeating_alpha",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 1.0 / 300.0,
                target_power: Some(0.998),
                sample_size: None,
                effect: PowerEffectSpec::Standardized(0.75),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 33. TwoSampleUnpairedT — target_power below sidebar scrub range (45%)
        power_case(
            "power_unpaired_t_low_target_power",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.45),
                sample_size: None,
                effect: PowerEffectSpec::Standardized(0.55),
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 34. TwoSampleUnpairedT — DetectableEffect with explicit n1 != n2 AND unequal SDs
        power_case(
            "power_unpaired_t_mde_explicit_n2_unequal_sd",
            PowerAnalysisSpec {
                family: PowerTestFamily::TwoSampleUnpairedT,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: Some(0.85),
                sample_size: Some(25.0),
                sample_size_group2: Some(40.0),
                allocation_ratio: 1.6,
                effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 3.0, sd_group2: Some(5.0), within_pair_correlation: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 35. LogRankSurvival — DetectableEffect with BOTH arm event probs explicitly set
        power_case(
            "power_log_rank_mde_both_arm_probs",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::DetectableEffect,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.025,
                target_power: Some(0.85),
                sample_size: Some(150.0),
                allocation_ratio: 1.25,
                survival_method: SurvivalPowerMethod::Freedman,
                event_prob_group1: Some(0.50),
                event_prob_group2: Some(0.35),
                effect: PowerEffectSpec::Unspecified,
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
        // 36. LogRankSurvival — SampleSize with arm-1 event prob only (arm-2 derived by engine)
        power_case(
            "power_log_rank_samplesize_arm1_only",
            PowerAnalysisSpec {
                family: PowerTestFamily::LogRankSurvival,
                solve_target: PowerSolveTarget::SampleSize,
                tail_mode: PowerTailMode::TwoSided,
                alpha: 0.05,
                target_power: Some(0.85),
                sample_size: None,
                allocation_ratio: 1.0,
                survival_method: SurvivalPowerMethod::Schoenfeld,
                event_prob_group1: Some(0.55),
                event_prob_group2: None,
                effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.65, event_prob_group1: Some(0.55), event_prob_group2: None },
                ..Default::default()
            },
            SpecMeta::default_meta(),
        ),
    ]
}

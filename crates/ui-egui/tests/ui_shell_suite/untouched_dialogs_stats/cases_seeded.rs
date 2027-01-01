//! Deterministic seeded generator (`SplitMix64`) sweeping randomized non-default combinations of
//! statistical analysis specs, confidence levels, p-value formats, study fields, and methods.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AreaUnderCurveSpec, AucBaseline, AucReplicateMode, FactorialAnovaSpec, FrequencyBinningRule, FrequencyDistributionSpec,
    FrequencyOutputMode, LinearRegressionSpec, MixedModelDfMethod, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, PValueFormat,
    RepeatedMeasuresDesign, ResidualCovariance, RmSphericityCorrection, StudyIntent, SubcolumnAggregation, SumOfSquaresType, TwoGroupMethod,
    TwoGroupSpec,
};

use super::fixtures::{DS_COL_PAIRED, DS_COL_PAIRED_2G, DS_COL_SUMMARY_SD, DS_COL_UNPAIRED, DS_GRP_2X3, DS_XY_MULTI, DS_XY_REP};
use super::{SpecMeta, StatsDialogCase};

/// Tiny deterministic PRNG (`SplitMix64`) with zero external dependencies for reproducible
/// randomized non-default spec generation.
struct SplitMix64(u64);

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn pick_index(&mut self, len: usize) -> usize {
        (self.next_u64() as usize) % len
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

fn random_non_default_meta(rng: &mut SplitMix64, idx: usize) -> SpecMeta {
    let confs = [90.0_f64, 95.0, 99.0, 97.5];
    let p_fmts = [
        PValueFormat::Apa,
        PValueFormat::Nejm,
        PValueFormat::FourDecimal,
        PValueFormat::new_custom(5, Some(1e-4)),
        PValueFormat::new_custom(3, None),
    ];
    let intents = [None, Some(StudyIntent::PreSpecified), Some(StudyIntent::Exploratory)];
    SpecMeta {
        confidence_percent: confs[rng.pick_index(confs.len())],
        p_value_format: p_fmts[rng.pick_index(p_fmts.len())],
        show_significance_stars: rng.next_bool(),
        custom_title: rng.next_bool().then(|| format!("Saved Study #{idx}")),
        experimental_unit: rng.next_bool().then(|| String::from("animal")),
        target_estimand: rng.next_bool().then(|| String::from("adjusted contrast")),
        study_intent: intents[rng.pick_index(intents.len())],
        selected_data_sets: Vec::new(),
    }
}

/// Deterministically generate randomized non-default statistical/ANOVA configurations so unexpected
/// combinations of flags, confidence levels, p-value formats, study fields, and methods are swept
/// on every run without hardcoding individual past bugs.
pub(super) fn build_seeded_random_cases(seed: u64) -> Vec<StatsDialogCase> {
    let mut rng = SplitMix64::new(seed);
    let mut out = Vec::new();

    // 4 randomized One-Way ANOVA specs (unpaired, RM, summary SD, lognormal)
    let anova_methods = [
        (DS_COL_UNPAIRED, OneWayMethod::WelchAnova, MultiplicityMethod::GamesHowell),
        (DS_COL_PAIRED, OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }, MultiplicityMethod::HolmBonferroni),
        (DS_COL_SUMMARY_SD, OneWayMethod::OrdinaryAnova, MultiplicityMethod::Dunnett { control_column: 2 }),
        (DS_COL_UNPAIRED, OneWayMethod::LognormalOrdinary, MultiplicityMethod::Bonferroni),
    ];
    for (i, &(src, method, mult_method)) in anova_methods.iter().enumerate() {
        let meta = random_non_default_meta(&mut rng, i);
        let alpha = 1.0 - meta.confidence_percent / 100.0;
        let sph = if matches!(method, OneWayMethod::RepeatedMeasures { .. }) {
            Some([RmSphericityCorrection::None, RmSphericityCorrection::GreenhouseGeisser, RmSphericityCorrection::HuynhFeldt][rng.pick_index(3)])
        } else {
            None
        };
        out.push(StatsDialogCase {
            name: match i {
                0 => "seeded_anova_0",
                1 => "seeded_anova_1",
                2 => "seeded_anova_2",
                _ => "seeded_anova_3",
            },
            source_sheet_id: src,
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method,
                mixed_effects_reml: matches!(method, OneWayMethod::RepeatedMeasures { .. }) && rng.next_bool(),
                df_method: if rng.next_bool() { MixedModelDfMethod::Satterthwaite } else { MixedModelDfMethod::KenwardRoger },
                residual_covariance: [ResidualCovariance::CompoundSymmetry, ResidualCovariance::Ar1][rng.pick_index(2)],
                compute_effect_sizes: rng.next_bool(),
                multiplicity: MultiplicitySpec {
                    method: mult_method,
                    threshold: alpha,
                    report_confidence_intervals: rng.next_bool(),
                    control_column: None,
                    selected_pairs: None,
                },
                trim_proportion: 0.20,
                sphericity_correction: sph,
                reference_group: None,
                fit_reml_on_missing: true,
            }),
            meta,
            allow_failed: false,
        });
    }

    // 4 randomized Two-Group specs (paired, unpaired, summary SD, one-sample)
    let tg_templates: &[(&'static str, &'static str, TwoGroupMethod)] = &[
        ("seeded_tg_paired", DS_COL_PAIRED_2G, TwoGroupMethod::PairedT),
        ("seeded_tg_unpaired", DS_COL_UNPAIRED, TwoGroupMethod::YuenT),
        ("seeded_tg_summary", DS_COL_SUMMARY_SD, TwoGroupMethod::WelchT),
        ("seeded_tg_onesample", DS_COL_UNPAIRED, TwoGroupMethod::OneSampleWilcoxon { hypothetical: 11.75 }),
    ];
    for (i, &(name, src, method)) in tg_templates.iter().enumerate() {
        let mut meta = random_non_default_meta(&mut rng, 10 + i);
        if src == DS_COL_UNPAIRED && !method.is_one_sample() || src == DS_COL_SUMMARY_SD {
            meta.selected_data_sets = vec![0, 2];
        }
        let alt = [AlternativeHypothesis::TwoSided, AlternativeHypothesis::Greater, AlternativeHypothesis::Less][rng.pick_index(3)];
        let two_tailed = alt == AlternativeHypothesis::TwoSided;
        let alpha = 1.0 - meta.confidence_percent / 100.0;
        out.push(StatsDialogCase {
            name,
            source_sheet_id: src,
            kind: AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                two_tailed,
                alternative: Some(alt),
                compute_effect_sizes: rng.next_bool(),
                trim_proportion: if matches!(method, TwoGroupMethod::YuenT) { 0.125 } else { 0.20 },
                multiplicity: if method.is_one_sample() {
                    MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: alpha, ..MultiplicitySpec::default() }
                } else {
                    MultiplicitySpec::default()
                },
                ..TwoGroupSpec::default()
            }),
            meta,
            allow_failed: false,
        });
    }

    // 4 randomized specs across Factorial, LinearRegression, AUC, FrequencyDistribution
    {
        let meta = random_non_default_meta(&mut rng, 20);
        let alpha = 1.0 - meta.confidence_percent / 100.0;
        out.push(StatsDialogCase {
            name: "seeded_factorial_rm",
            source_sheet_id: DS_GRP_2X3,
            kind: AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                ss_type: if rng.next_bool() { SumOfSquaresType::TypeI } else { SumOfSquaresType::TypeIII },
                repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
                mixed_effects_reml: rng.next_bool(),
                sphericity_correction: [RmSphericityCorrection::GreenhouseGeisser, RmSphericityCorrection::HuynhFeldt][rng.pick_index(2)],
                compute_effect_sizes: rng.next_bool(),
                swap_direction: rng.next_bool(),
                heteroscedasticity_test: rng.next_bool(),
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, threshold: alpha, ..MultiplicitySpec::default() },
                ..FactorialAnovaSpec::default()
            }),
            meta,
            allow_failed: false,
        });
    }
    {
        let meta = random_non_default_meta(&mut rng, 21);
        out.push(StatsDialogCase {
            name: "seeded_linear_reg",
            source_sheet_id: DS_XY_MULTI,
            kind: AnalysisKind::LinearRegression(LinearRegressionSpec {
                force_through_origin: true,
                extend_line_to_x_intercept: rng.next_bool(),
                confidence_bands: rng.next_bool(),
                prediction_bands: rng.next_bool(),
                x_range_filter: Some((Some(2.5), Some(25.5))),
                plot_x_min: Some(1.5),
                plot_x_max: Some(29.5),
                plot_segments: Some(175),
                ..LinearRegressionSpec::default()
            }),
            meta,
            allow_failed: false,
        });
    }
    {
        let meta = random_non_default_meta(&mut rng, 22);
        out.push(StatsDialogCase {
            name: "seeded_auc",
            source_sheet_id: DS_XY_REP,
            kind: AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
                baseline: AucBaseline::Fixed { value: 2.75 },
                x_min: Some(2.0),
                x_max: Some(12.0),
                independent_time_points: false,
                replicate_mode: Some(AucReplicateMode::RowMeanOnly),
                min_peak_height: 0.75,
                min_area_fraction: 0.08,
            }),
            meta,
            allow_failed: false,
        });
    }
    {
        let meta = random_non_default_meta(&mut rng, 23);
        out.push(StatsDialogCase {
            name: "seeded_frequency",
            source_sheet_id: DS_COL_UNPAIRED,
            kind: AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
                binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.25 },
                first_bin_center: Some(9.25),
                last_bin_center: Some(20.5),
                output_mode: FrequencyOutputMode::RelativeFrequency,
                overlay_gaussian: rng.next_bool(),
                aggregation: SubcolumnAggregation::PooledGrandSample,
                create_histogram_graph: false,
            }),
            meta,
            allow_failed: false,
        });
    }

    out
}

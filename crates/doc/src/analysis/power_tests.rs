use super::*;

fn base_populated_power_spec() -> PowerAnalysisSpec {
    PowerAnalysisSpec {
        alpha: 0.05,
        target_power: Some(0.80),
        sample_size: Some(20.0),
        sample_size_group2: Some(20.0),
        allocation_ratio: 1.0,
        chi_square_df: 2.0,
        target_events: Some(50.0),
        event_prob_group1: Some(0.5),
        event_prob_group2: Some(0.6),
        assumed_true_effect: Some(0.5),
        assumed_true_effect_range: Some([0.2, 0.8]),
        effect: PowerEffectSpec::Standardized(0.5),
        ..PowerAnalysisSpec::default()
    }
}

#[test]
fn first_non_finite_float_detects_each_scalar_and_range_clause() {
    let base = base_populated_power_spec();
    assert_eq!(base.first_non_finite_float(), None);

    type PowerMut = fn(&mut PowerAnalysisSpec);
    let cases: [(&str, PowerMut, &str); 12] = [
        ("alpha", |s| s.alpha = f64::NAN, "power.alpha"),
        ("target_power", |s| s.target_power = Some(f64::NAN), "power.target_power"),
        ("sample_size", |s| s.sample_size = Some(f64::INFINITY), "power.sample_size"),
        ("sample_size_group2", |s| s.sample_size_group2 = Some(f64::NEG_INFINITY), "power.sample_size_group2"),
        ("allocation_ratio", |s| s.allocation_ratio = f64::NAN, "power.allocation_ratio"),
        ("chi_square_df", |s| s.chi_square_df = f64::INFINITY, "power.chi_square_df"),
        ("target_events", |s| s.target_events = Some(f64::NAN), "power.target_events"),
        ("event_prob_group1", |s| s.event_prob_group1 = Some(f64::NAN), "power.event_prob_group1"),
        ("event_prob_group2", |s| s.event_prob_group2 = Some(f64::INFINITY), "power.event_prob_group2"),
        ("assumed_true_effect", |s| s.assumed_true_effect = Some(f64::NAN), "power.assumed_true_effect"),
        ("assumed_range_lo", |s| s.assumed_true_effect_range = Some([f64::NAN, 0.8]), "power.assumed_true_effect_range"),
        ("assumed_range_hi", |s| s.assumed_true_effect_range = Some([0.2, f64::INFINITY]), "power.assumed_true_effect_range"),
    ];
    for (label, mutate, expected) in cases {
        let mut s = base.clone();
        mutate(&mut s);
        assert_eq!(s.first_non_finite_float(), Some(expected), "failed for {label}");
    }
}

#[test]
fn first_non_finite_float_detects_each_effect_variant_clause() {
    let with_effect = |effect: PowerEffectSpec| PowerAnalysisSpec { effect, ..base_populated_power_spec() };

    // Standardized
    assert_eq!(with_effect(PowerEffectSpec::Standardized(0.5)).first_non_finite_float(), None);
    assert_eq!(with_effect(PowerEffectSpec::Standardized(f64::NAN)).first_non_finite_float(), Some("power.effect.standardized"));

    // MeanDiffAndSd: all finite Some -> None, then single-fault each of 4 fields
    let ok_md = PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: Some(2.5), within_pair_correlation: Some(0.3) };
    assert_eq!(with_effect(ok_md).first_non_finite_float(), None);
    for (label, eff) in [
        ("mean_diff", PowerEffectSpec::MeanDiffAndSd { mean_diff: f64::NAN, sd: 2.0, sd_group2: Some(2.5), within_pair_correlation: Some(0.3) }),
        ("sd", PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: f64::NAN, sd_group2: Some(2.5), within_pair_correlation: Some(0.3) }),
        ("sd_group2", PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: Some(f64::NAN), within_pair_correlation: Some(0.3) }),
        (
            "within_pair_correlation",
            PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: Some(2.5), within_pair_correlation: Some(f64::INFINITY) },
        ),
    ] {
        assert_eq!(with_effect(eff).first_non_finite_float(), Some("power.effect.mean_diff_and_sd"), "failed for {label}");
    }

    // PairedDiff
    assert_eq!(with_effect(PowerEffectSpec::PairedDiff { mean_diff: 1.0, sd_diff: 2.0 }).first_non_finite_float(), None);
    assert_eq!(
        with_effect(PowerEffectSpec::PairedDiff { mean_diff: f64::NAN, sd_diff: 2.0 }).first_non_finite_float(),
        Some("power.effect.paired_diff")
    );
    assert_eq!(
        with_effect(PowerEffectSpec::PairedDiff { mean_diff: 1.0, sd_diff: f64::INFINITY }).first_non_finite_float(),
        Some("power.effect.paired_diff")
    );

    // GroupMeansAndSd
    assert_eq!(with_effect(PowerEffectSpec::GroupMeansAndSd { means: vec![1.0, 2.0], within_sd: 1.0 }).first_non_finite_float(), None);
    assert_eq!(
        with_effect(PowerEffectSpec::GroupMeansAndSd { means: vec![1.0, 2.0], within_sd: f64::NAN }).first_non_finite_float(),
        Some("power.effect.group_means_and_sd")
    );
    assert_eq!(
        with_effect(PowerEffectSpec::GroupMeansAndSd { means: vec![1.0, f64::NAN], within_sd: 1.0 }).first_non_finite_float(),
        Some("power.effect.group_means_and_sd")
    );

    // TwoProportions
    assert_eq!(with_effect(PowerEffectSpec::TwoProportions { p1: 0.2, p2: 0.5 }).first_non_finite_float(), None);
    assert_eq!(with_effect(PowerEffectSpec::TwoProportions { p1: f64::NAN, p2: 0.5 }).first_non_finite_float(), Some("power.effect.two_proportions"));
    assert_eq!(with_effect(PowerEffectSpec::TwoProportions { p1: 0.2, p2: f64::NAN }).first_non_finite_float(), Some("power.effect.two_proportions"));

    // BaselineProportion
    assert_eq!(with_effect(PowerEffectSpec::BaselineProportion { p1: 0.3 }).first_non_finite_float(), None);
    assert_eq!(with_effect(PowerEffectSpec::BaselineProportion { p1: f64::NAN }).first_non_finite_float(), Some("power.effect.baseline_proportion"));

    // RSquared
    assert_eq!(with_effect(PowerEffectSpec::RSquared(0.25)).first_non_finite_float(), None);
    assert_eq!(with_effect(PowerEffectSpec::RSquared(f64::NAN)).first_non_finite_float(), Some("power.effect.r_squared"));

    // RegressionSlope
    assert_eq!(with_effect(PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: 2.0, sigma_eps: 3.0 }).first_non_finite_float(), None);
    for (label, eff) in [
        ("beta1", PowerEffectSpec::RegressionSlope { beta1: f64::NAN, sigma_x: 2.0, sigma_eps: 3.0 }),
        ("sigma_x", PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: f64::NAN, sigma_eps: 3.0 }),
        ("sigma_eps", PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: 2.0, sigma_eps: f64::INFINITY }),
    ] {
        assert_eq!(with_effect(eff).first_non_finite_float(), Some("power.effect.regression_slope"), "failed for {label}");
    }

    // HazardRatio
    let ok_hr = PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.5), event_prob_group2: Some(0.6) };
    assert_eq!(with_effect(ok_hr).first_non_finite_float(), None);
    for (label, eff) in [
        ("hazard_ratio", PowerEffectSpec::HazardRatio { hazard_ratio: f64::NAN, event_prob_group1: Some(0.5), event_prob_group2: Some(0.6) }),
        ("ep1", PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(f64::NAN), event_prob_group2: Some(0.6) }),
        ("ep2", PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.5), event_prob_group2: Some(f64::INFINITY) }),
    ] {
        assert_eq!(with_effect(eff).first_non_finite_float(), Some("power.effect.hazard_ratio"), "failed for {label}");
    }
}

#[test]
fn validate_domain_multi_clause_guards_single_faults() {
    let base = base_populated_power_spec();
    assert!(base.validate_domain().is_ok());

    // Valid combinations that must pass (killing && -> || on tail_mode/family)
    let mut one_sided_t = base.clone();
    one_sided_t.tail_mode = PowerTailMode::ONE_SIDED_GREATER;
    one_sided_t.family = PowerTestFamily::TwoSampleUnpairedT;
    assert!(one_sided_t.validate_domain().is_ok());

    let mut two_sided_anova = base.clone();
    two_sided_anova.tail_mode = PowerTailMode::TwoSided;
    two_sided_anova.family = PowerTestFamily::OneWayAnova;
    assert!(two_sided_anova.validate_domain().is_ok());

    let mut one_sided_anova = base.clone();
    one_sided_anova.tail_mode = PowerTailMode::ONE_SIDED_GREATER;
    one_sided_anova.family = PowerTestFamily::OneWayAnova;
    assert!(one_sided_anova.validate_domain().is_err());

    // Scalar multi-clause bounds
    type PowerMut = fn(&mut PowerAnalysisSpec);
    let scalar_faults: [(&str, PowerMut); 8] = [
        ("alpha_low", |s| s.alpha = 0.0),
        ("alpha_high", |s| s.alpha = 1.0),
        ("target_power_low", |s| s.target_power = Some(0.0)),
        ("target_power_high", |s| s.target_power = Some(1.0)),
        ("ep1_low", |s| s.event_prob_group1 = Some(0.0)),
        ("ep1_high", |s| s.event_prob_group1 = Some(1.1)),
        ("ep2_low", |s| s.event_prob_group2 = Some(0.0)),
        ("ep2_high", |s| s.event_prob_group2 = Some(1.1)),
    ];
    for (label, mutate) in scalar_faults {
        let mut s = base.clone();
        mutate(&mut s);
        assert!(s.validate_domain().is_err(), "expected validate_domain err for {label}");
    }

    // Effect multi-clause bounds (valid first, then single-fault each clause)
    let valid_effects = [
        PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: Some(0.5) },
        PowerEffectSpec::TwoProportions { p1: 0.2, p2: 0.8 },
        PowerEffectSpec::BaselineProportion { p1: 0.4 },
        PowerEffectSpec::RSquared(0.3),
        PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: 1.0, sigma_eps: 2.0 },
        PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.5), event_prob_group2: Some(0.6) },
    ];
    for eff in valid_effects {
        let s = PowerAnalysisSpec { effect: eff, ..base.clone() };
        assert!(s.validate_domain().is_ok());
    }

    let bad_effects: [(&str, PowerEffectSpec); 14] = [
        ("md_sd_zero", PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 0.0, sd_group2: Some(2.0), within_pair_correlation: Some(0.5) }),
        ("md_sd2_zero", PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(0.0), within_pair_correlation: Some(0.5) }),
        ("md_corr_low", PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: Some(-1.01) }),
        ("md_corr_one", PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: Some(1.0) }),
        ("two_prop_p1_bad", PowerEffectSpec::TwoProportions { p1: -0.1, p2: 0.5 }),
        ("two_prop_p2_bad", PowerEffectSpec::TwoProportions { p1: 0.5, p2: 1.1 }),
        ("base_prop_bad", PowerEffectSpec::BaselineProportion { p1: 1.2 }),
        ("r2_neg", PowerEffectSpec::RSquared(-0.01)),
        ("r2_one", PowerEffectSpec::RSquared(1.0)),
        ("slope_sx_zero", PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: 0.0, sigma_eps: 1.0 }),
        ("slope_seps_zero", PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: 1.0, sigma_eps: 0.0 }),
        ("hr_ep1_zero", PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.0), event_prob_group2: Some(0.6) }),
        ("hr_ep1_gt_one", PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(1.1), event_prob_group2: Some(0.6) }),
        ("hr_ep2_gt_one", PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.5), event_prob_group2: Some(1.1) }),
    ];
    for (label, eff) in bad_effects {
        let s = PowerAnalysisSpec { effect: eff, ..base.clone() };
        assert!(s.validate_domain().is_err(), "expected validate_domain err for {label}");
    }
    let hr_ep2_zero = PowerAnalysisSpec {
        effect: PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.5), event_prob_group2: Some(0.0) },
        ..base
    };
    assert!(hr_ep2_zero.validate_domain().is_err());
}

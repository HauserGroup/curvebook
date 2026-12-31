use super::{
    CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, TailMode,
    TwoProportionsMethod, cohens_d_from_means, cohens_dz_from_correlation, cohens_f_from_means, cohens_f2_from_r_squared, cohens_f2_from_slope,
    cohens_h, compute_power_curve, compute_sensitivity_table, paired_sd_from_correlation, solve_power,
};

#[test]
fn effect_size_conversions_match_analytical_identities() {
    assert!((cohens_d_from_means(12.0, 10.0, 4.0).unwrap() - 0.5).abs() < 1e-14);
    let sd_d = paired_sd_from_correlation(4.0, 0.7).unwrap();
    assert!((sd_d - 4.0 * (2.0 * 0.3_f64).sqrt()).abs() < 1e-14);
    let dz = cohens_dz_from_correlation(2.0, 4.0, 0.7).unwrap();
    assert!((dz - 2.0 / sd_d).abs() < 1e-14);

    let f = cohens_f_from_means(&[10.0, 10.0, 12.0, 12.0], 4.0).unwrap();
    assert!((f - 0.25).abs() < 1e-14);

    let h = cohens_h(0.5, 0.3).unwrap();
    assert!((h - (2.0 * 0.5_f64.sqrt().asin() - 2.0 * 0.3_f64.sqrt().asin())).abs() < 1e-14);

    assert!((cohens_f2_from_r_squared(0.2).unwrap() - 0.25).abs() < 1e-14);
    assert!((cohens_f2_from_slope(0.5, 2.0, 2.0).unwrap() - 0.25).abs() < 1e-14);
}

#[test]
fn family_catalog_and_invalid_inputs_handled_cleanly() {
    assert_eq!(PowerTestFamily::ALL.len(), 9);
    assert!(!PowerTestFamily::OneWayAnova.supports_one_sided());
    assert!(!PowerTestFamily::ChiSquare.supports_one_sided());
    assert!(PowerTestFamily::TwoSampleUnpairedT.supports_one_sided());

    let bad_tail = PowerAnalysisRequest::one_way_anova(3, 0.25, 0.05, 0.80).with_tail(TailMode::ONE_SIDED_GREATER);
    assert!(solve_power(&bad_tail).is_err());

    let bad_alpha = PowerAnalysisRequest::unpaired_t(0.5, 1.2, 0.80);
    assert!(solve_power(&bad_alpha).is_err());

    let zero_eff = PowerAnalysisRequest::unpaired_t(0.0, 0.05, 0.80);
    assert!(solve_power(&zero_eff).is_err());

    let wrong_dir = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_tail(TailMode::OneSided(OneSidedDirection::Less));
    assert!(solve_power(&wrong_dir).is_err());

    let zero_power = PowerAnalysisRequest::unpaired_t(0.0, 0.05, 0.80).with_target(PowerSolveTarget::Power).with_sample_size(25.0);
    let res_null = solve_power(&zero_power).unwrap();
    assert!((res_null.achieved_power - 0.05).abs() < 1e-12);
}

#[test]
fn power_curve_and_sensitivity_table_work_across_targets() {
    let req = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80);
    let res = solve_power(&req).unwrap();
    assert!(!res.power_curve.is_empty());
    assert_eq!(res.sensitivity_table.len(), 16);

    let curve = compute_power_curve(&req, 5, 100, 20).unwrap();
    assert_eq!(curve.first().unwrap().n, 5.0);
    assert_eq!(curve.last().unwrap().n, 100.0);
    for w in curve.windows(2) {
        assert!(w[1].n > w[0].n);
        assert!(w[1].power > w[0].power);
    }

    let mde_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(64.0)
        .with_alpha(0.05)
        .with_target_power(0.80);
    let table = compute_sensitivity_table(&mde_req, &[0.05, 0.01], &[0.80, 0.90]).unwrap();
    assert_eq!(table.len(), 4);
    assert!(table[0].effect_size < table[1].effect_size); // higher power needs larger detectable d
    assert!(table[0].effect_size < table[2].effect_size); // stricter alpha needs larger detectable d

    let p2_req = PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(100.0)
        .with_effect(PowerEffectSpec::BaselineProportion { p1: 0.30 })
        .with_two_proportions_mode(TwoProportionsMethod::PooledNullUnpooledAlt);
    let p2_res = solve_power(&p2_req).unwrap();
    assert!(p2_res.implied_p2.is_some());

    let r_pwr = PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::FisherZWithTCrit);
    let r_res = solve_power(&r_pwr).unwrap();
    assert_eq!(r_res.n_per_group, 85);
}

#[test]
fn one_sided_logrank_detectable_effect_handles_target_power_le_alpha() {
    use super::SurvivalPowerMethod;

    let alpha = 0.05;
    for &method in &[SurvivalPowerMethod::Schoenfeld, SurvivalPowerMethod::Freedman] {
        for &dir in &[OneSidedDirection::Greater, OneSidedDirection::Less] {
            // Fixed events: target_power == alpha yields HR == 1.0.
            let eq_req = PowerAnalysisRequest::log_rank_survival(1.5, alpha, alpha)
                .with_survival_method(method)
                .with_tail(TailMode::OneSided(dir))
                .with_target(PowerSolveTarget::DetectableEffect)
                .with_target_events(120.0);
            let eq_res = solve_power(&eq_req).unwrap();
            assert!((eq_res.effect_size - 1.0).abs() < 1e-12, "{method:?} {dir:?} power==alpha: hr={}", eq_res.effect_size);

            // Fixed events: target_power < alpha yields opposite-side HR that round-trips to target_power.
            let sub_power = 0.01;
            let sub_req = PowerAnalysisRequest::log_rank_survival(1.5, alpha, sub_power)
                .with_survival_method(method)
                .with_tail(TailMode::OneSided(dir))
                .with_target(PowerSolveTarget::DetectableEffect)
                .with_target_events(120.0);
            let sub_res = solve_power(&sub_req).unwrap();
            match dir {
                OneSidedDirection::Greater => assert!(sub_res.effect_size < 1.0, "{method:?} Greater sub-alpha must give HR < 1"),
                OneSidedDirection::Less => assert!(sub_res.effect_size > 1.0, "{method:?} Less sub-alpha must give HR > 1"),
            }
            let rt_req = PowerAnalysisRequest::log_rank_survival(sub_res.effect_size, alpha, sub_power)
                .with_survival_method(method)
                .with_tail(TailMode::OneSided(dir))
                .with_target(PowerSolveTarget::Power)
                .with_target_events(120.0);
            let rt_res = solve_power(&rt_req).unwrap();
            assert!(
                (rt_res.achieved_power - sub_power).abs() < 1e-9,
                "{method:?} {dir:?} fixed-events round-trip: {} vs {sub_power}",
                rt_res.achieved_power
            );

            // Single-arm event probability (D depends on HR): target_power < alpha brackets opposite side cleanly.
            let arm_req = PowerAnalysisRequest::new(PowerTestFamily::LogRankSurvival)
                .with_survival_method(method)
                .with_tail(TailMode::OneSided(dir))
                .with_target(PowerSolveTarget::DetectableEffect)
                .with_alpha(alpha)
                .with_target_power(sub_power)
                .with_sample_size(200.0)
                .with_effect(PowerEffectSpec::HazardRatio { hazard_ratio: 1.5, event_prob_group1: Some(0.5), event_prob_group2: None });
            let arm_res = solve_power(&arm_req).unwrap();
            let arm_rt = PowerAnalysisRequest::new(PowerTestFamily::LogRankSurvival)
                .with_survival_method(method)
                .with_tail(TailMode::OneSided(dir))
                .with_target(PowerSolveTarget::Power)
                .with_alpha(alpha)
                .with_target_power(sub_power)
                .with_sample_size(200.0)
                .with_effect(PowerEffectSpec::HazardRatio {
                    hazard_ratio: arm_res.effect_size,
                    event_prob_group1: Some(0.5),
                    event_prob_group2: None,
                });
            let arm_rt_res = solve_power(&arm_rt).unwrap();
            assert!(
                (arm_rt_res.achieved_power - sub_power).abs() < 1e-9,
                "{method:?} {dir:?} single-arm round-trip: {} vs {sub_power}",
                arm_rt_res.achieved_power
            );
        }
    }
}

#[test]
fn pooled_unpaired_t_unequal_allocation_matches_r_oracle_and_guards_extremes() {
    use curvebook_stats_core::error::StatsError;

    // Independent R oracle: two-sided alpha = 0.05, power = 0.80, mean_diff = 5, pooled SD = 10 (d = 0.5).
    // Note: r = 0.5 rounds ceil(n1_cont) = 96, n2 = 48 (symmetric with r = 2.0 -> 48, 96), matching R's exact power for (96, 48).
    for (ratio, exp_n1, exp_n2, exp_total, exp_power) in [
        (1.0, 64_usize, 64_usize, 128_usize, 0.801_459_557_922_327_f64),
        (2.0, 48, 96, 144, 0.802_139_549_667_809),
        (3.0, 43, 129, 172, 0.806_046_091_345_258),
        (0.5, 96, 48, 144, 0.802_139_549_667_809),
    ] {
        let req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_allocation_ratio(ratio)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 5.0, sd: 10.0, sd_group2: None, within_pair_correlation: None });
        let res = solve_power(&req).expect("valid pooled-SD allocation ratio");
        assert_eq!(res.n_per_group, exp_n1, "r={ratio} n1");
        assert_eq!(res.n_group2, Some(exp_n2), "r={ratio} n2");
        assert_eq!(res.total_n, exp_total, "r={ratio} total");
        assert!((res.achieved_power - exp_power).abs() < 1e-10, "r={ratio} achieved_power={} expected={exp_power}", res.achieved_power);
    }

    // Extreme allocation ratios (r < 0.05 or r > 20) keep both arms >= 2 so df >= 2.
    for ratio in [0.02_f64, 50.0] {
        let req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_allocation_ratio(ratio)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 5.0, sd: 1.0, sd_group2: None, within_pair_correlation: None });
        let res = solve_power(&req).expect("extreme allocation ratio succeeds with n1, n2 >= 2");
        let n2 = res.n_group2.expect("unpaired t reports n2");
        assert!(res.n_per_group >= 2, "r={ratio} must keep n1 >= 2, got {}", res.n_per_group);
        assert!(n2 >= 2, "r={ratio} must keep n2 >= 2, got {n2}");
        assert!(res.n_per_group + n2 - 2 >= 2, "r={ratio} must keep df >= 2");
        assert!(res.achieved_power >= 0.80 - 1e-12, "r={ratio} power={}", res.achieved_power);
    }

    // Degenerate allocation ratios must return typed InvalidParameter errors.
    for bad_ratio in [0.0_f64, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let req = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_allocation_ratio(bad_ratio);
        assert!(
            matches!(solve_power(&req), Err(StatsError::InvalidParameter { name: "allocation_ratio", .. })),
            "expected InvalidParameter for r={bad_ratio}"
        );
    }
}

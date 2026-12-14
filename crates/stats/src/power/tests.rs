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

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Decision D1 Numerical Verification Oracle Suite for `curvebook_stats_power::power`.
//!
//! Reference provenance:
//! - Independent base `R 4.5.2 (2025-10-31)` `stats::power.t.test`, `stats::power.anova.test`,
//!   `stats::power.prop.test`, and base-R noncentral distribution inversion via `pt`/`qt`,
//!   `pf`/`qf`, `pchisq`/`qchisq`, `pnorm`/`qnorm` + `uniroot` (`crates/stats/tests/reference/stats_extended_oracles.R`, 2026-11-27).
//! - Published analytical power & sample-size benchmarks: Cohen (1988) *Statistical Power Analysis
//!   for the Behavioral Sciences* (2nd ed., Lawrence Erlbaum); Fleiss (1981) *Statistical Methods
//!   for Rates and Proportions* (2nd ed., Wiley); Fisher (1921) *Metron* 1:3–32.

use curvebook_stats_power::StatsError;
use curvebook_stats_power::power::{
    CorrelationPowerMethod, DesignAnalysisOutcome, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily,
    TailMode, TwoProportionsMethod, cohens_h, compute_power_curve, compute_sensitivity_table, retrodesign, retrodesign_range, solve_power,
};

use curvebook_testkit::oracle::CaseFile;

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("power.json", include_str!("../../../stats/tests/oracles/power.json")).unwrap()
}

#[test]
fn oracle_unpaired_t_equal_and_unequal_allocation() {
    let oracles = load_oracles();
    let req = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80);
    let res = solve_power(&req).unwrap();

    assert_eq!(res.n_per_group, 64);
    assert_eq!(res.n_group2, Some(64));
    assert_eq!(res.total_n, 128);
    assert_eq!(res.actual_df, Some(126.0));
    assert!((res.power_at_continuous_n - 0.80).abs() < 1e-10);

    // Raw means and pooled SD yield identical output.
    let raw_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_effect(PowerEffectSpec::GroupMeansAndSd { means: vec![12.0, 10.0], within_sd: 4.0 });
    let raw_res = solve_power(&raw_req).unwrap();
    assert!((raw_res.continuous_n - res.continuous_n).abs() < 1e-12);
    assert!((raw_res.achieved_power - res.achieved_power).abs() < 1e-12);
    assert!((raw_res.raw_effect_size.unwrap() - 2.0).abs() < 1e-12);

    // Unequal allocation k = n2 / n1 = 2.0:
    let k2_req = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_allocation_ratio(2.0);
    let k2_res = solve_power(&k2_req).unwrap();
    assert_eq!(k2_res.n_per_group, 48);
    assert_eq!(k2_res.n_group2, Some(96));
    assert_eq!(k2_res.total_n, 144);
    assert!(k2_res.total_n > res.total_n);

    // Explicit (n1 = 48, n2 = 96) in Power mode matches k2_res.achieved_power exactly.
    let explicit_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_target(PowerSolveTarget::Power)
        .with_sample_size(48.0)
        .with_sample_size_group2(96.0)
        .with_effect(PowerEffectSpec::Standardized(0.5));
    let explicit_res = solve_power(&explicit_req).unwrap();
    assert!((explicit_res.achieved_power - k2_res.achieved_power).abs() < 1e-12);

    // One-sided unpaired t:
    let onesided_pos = solve_power(&req.clone().with_tail(TailMode::ONE_SIDED_GREATER)).unwrap();
    assert_eq!(onesided_pos.n_per_group, 51);
    assert!(onesided_pos.achieved_power >= 0.80);

    let onesided_neg =
        solve_power(&PowerAnalysisRequest::unpaired_t(-0.5, 0.05, 0.80).with_tail(TailMode::OneSided(OneSidedDirection::Less))).unwrap();
    assert!((onesided_neg.continuous_n - onesided_pos.continuous_n).abs() < 1e-10);
    assert_eq!(onesided_neg.n_per_group, onesided_pos.n_per_group);

    oracles.assert_case(
        "unpaired_t_equal_unequal_and_onesided",
        &[
            ("equal_continuous_n", res.continuous_n.into()),
            ("equal_achieved_power", res.achieved_power.into()),
            ("k2_continuous_n", k2_res.continuous_n.into()),
            ("k2_achieved_power", k2_res.achieved_power.into()),
            ("onesided_continuous_n", onesided_pos.continuous_n.into()),
        ],
    );
}

#[test]
fn oracle_paired_t_correlation_reduction_and_identity() {
    let oracles = load_oracles();
    let dz_res = solve_power(&PowerAnalysisRequest::paired_t(0.5, 0.05, 0.80)).unwrap();
    oracles.assert_assertion("paired_t_and_one_sample_t", "paired_continuous_n", dz_res.continuous_n);
    assert_eq!(dz_res.n_per_group, 34);
    assert_eq!(dz_res.n_group2, None);
    assert_eq!(dz_res.total_n, 34);
    assert_eq!(dz_res.actual_df, Some(33.0));
    assert!(dz_res.achieved_power >= 0.80);

    // Correlation r = 0.7 vs r = 0.2 with mean_diff = 2.0, group sigma = 4.0:
    let req_r07 = PowerAnalysisRequest::paired_t_correlated(2.0, 4.0, 0.7, 0.05, 0.80);
    let req_r02 = PowerAnalysisRequest::paired_t_correlated(2.0, 4.0, 0.2, 0.05, 0.80);
    let res_r07 = solve_power(&req_r07).unwrap();
    let res_r02 = solve_power(&req_r02).unwrap();

    assert!(res_r07.n_per_group < res_r02.n_per_group, "r=0.7 n={} should be < r=0.2 n={}", res_r07.n_per_group, res_r02.n_per_group);
    assert_eq!(res_r07.n_per_group, 21);
    assert_eq!(res_r02.n_per_group, 53);

    // Exact algebraic identity: sigma_d = sigma * sqrt(2 * (1 - r)).
    let sigma_d_07 = 4.0 * (2.0 * (1.0 - 0.7_f64)).sqrt();
    let direct_req =
        PowerAnalysisRequest::new(PowerTestFamily::TwoSamplePairedT).with_effect(PowerEffectSpec::PairedDiff { mean_diff: 2.0, sd_diff: sigma_d_07 });
    let direct_res = solve_power(&direct_req).unwrap();
    assert!((direct_res.continuous_n - res_r07.continuous_n).abs() < 1e-12);
    assert!((direct_res.effect_size - res_r07.effect_size).abs() < 1e-12);
    assert!((direct_res.achieved_power - res_r07.achieved_power).abs() < 1e-12);
    assert!((direct_res.noncentrality_param - res_r07.noncentrality_param).abs() < 1e-12);
    assert!((direct_res.critical_value - res_r07.critical_value).abs() < 1e-12);

    // At r = 0.5, sigma_d == sigma, so dz == mean_diff / sigma = 0.5.
    let res_r05 = solve_power(&PowerAnalysisRequest::paired_t_correlated(2.0, 4.0, 0.5, 0.05, 0.80)).unwrap();
    assert!((res_r05.continuous_n - dz_res.continuous_n).abs() < 1e-12);
}

#[test]
fn oracle_one_sample_t_and_one_way_anova() {
    let oracles = load_oracles();
    let res_1s = solve_power(&PowerAnalysisRequest::one_sample_t(0.5, 0.05, 0.80)).unwrap();
    oracles.assert_assertion("paired_t_and_one_sample_t", "one_sample_continuous_n", res_1s.continuous_n);
    assert_eq!(res_1s.n_per_group, 34);
    assert_eq!(res_1s.total_n, 34);

    let res_1s_gt = solve_power(&PowerAnalysisRequest::one_sample_t(0.5, 0.05, 0.80).with_tail(TailMode::ONE_SIDED_GREATER)).unwrap();
    oracles.assert_assertion("paired_t_and_one_sample_t", "one_sample_onesided_continuous_n", res_1s_gt.continuous_n);
    assert_eq!(res_1s_gt.n_per_group, 27);

    let anova_res = solve_power(&PowerAnalysisRequest::one_way_anova(4, 0.25, 0.05, 0.80)).unwrap();
    oracles.assert_case(
        "one_way_anova_4groups",
        &[("continuous_n", anova_res.continuous_n.into()), ("achieved_power", anova_res.achieved_power.into())],
    );
    assert_eq!(anova_res.n_per_group, 45);
    assert_eq!(anova_res.n_group2, None);
    assert_eq!(anova_res.total_n, 180);
    assert_eq!(anova_res.numerator_df, Some(3.0));
    assert_eq!(anova_res.actual_df, Some(176.0));

    // One-way ANOVA from group means [10, 10, 12, 12] and within_sd = 4.0 -> f = 0.25.
    let anova_means = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::OneWayAnova)
            .with_effect(PowerEffectSpec::GroupMeansAndSd { means: vec![10.0, 10.0, 12.0, 12.0], within_sd: 4.0 }),
    )
    .unwrap();
    assert!((anova_means.effect_size - 0.25).abs() < 1e-12);
    assert!((anova_means.continuous_n - anova_res.continuous_n).abs() < 1e-12);
    assert_eq!(anova_means.n_per_group, 45);
}

#[test]
fn oracle_two_proportions() {
    let oracles = load_oracles();
    let prop_pooled = solve_power(&PowerAnalysisRequest::two_proportions(0.50, 0.30, 0.05, 0.80)).unwrap();
    assert_eq!(prop_pooled.n_per_group, 93);
    assert_eq!(prop_pooled.n_group2, Some(93));
    assert_eq!(prop_pooled.total_n, 186);

    // Continuity-corrected Fleiss formula -> ceil 103 per group.
    let prop_cc = solve_power(&PowerAnalysisRequest::two_proportions(0.50, 0.30, 0.05, 0.80).with_continuity_correction(true)).unwrap();
    assert_eq!(prop_cc.n_per_group, 103);
    assert!(prop_cc.achieved_power >= 0.80);

    // Unpooled Wald SE -> ceil 91 per group.
    let prop_unpooled =
        solve_power(&PowerAnalysisRequest::two_proportions(0.50, 0.30, 0.05, 0.80).with_two_proportions_mode(TwoProportionsMethod::Unpooled))
            .unwrap();
    assert_eq!(prop_unpooled.n_per_group, 91);

    // Cohen's h mode -> matches Standardized(cohens_h(0.5, 0.3)), n ~ 92.696, ceil 93.
    let prop_h =
        solve_power(&PowerAnalysisRequest::two_proportions(0.50, 0.30, 0.05, 0.80).with_two_proportions_mode(TwoProportionsMethod::CohensH)).unwrap();
    let h_direct = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
            .with_effect(PowerEffectSpec::Standardized(cohens_h(0.50, 0.30).unwrap()))
            .with_two_proportions_mode(TwoProportionsMethod::CohensH),
    )
    .unwrap();
    assert!((prop_h.continuous_n - h_direct.continuous_n).abs() < 1e-12);
    assert_eq!(prop_h.n_per_group, 93);

    oracles.assert_case(
        "two_proportions_pooled_cc_and_cohens_h",
        &[
            ("pooled_continuous_n", prop_pooled.continuous_n.into()),
            ("pooled_achieved_power", prop_pooled.achieved_power.into()),
            ("cc_continuous_n", prop_cc.continuous_n.into()),
            ("cohens_h_continuous_n", prop_h.continuous_n.into()),
        ],
    );
}

#[test]
fn oracle_correlation() {
    let oracles = load_oracles();
    let corr_fz = solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80)).unwrap();
    assert_eq!(corr_fz.n_per_group, 85);
    assert_eq!(corr_fz.actual_df, Some(83.0));

    let corr_fzt =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::FisherZWithTCrit)).unwrap();
    assert_eq!(corr_fzt.n_per_group, 85);

    let corr_t =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    assert_eq!(corr_t.n_per_group, 84);
    assert!(corr_t.continuous_n > 83.0 && corr_t.continuous_n <= 84.0);
    assert!(corr_t.achieved_power >= 0.80);
    oracles.assert_case(
        "correlation_power_methods",
        &[
            ("fisher_z_continuous_n", corr_fz.continuous_n.into()),
            ("fisher_z_achieved_power", corr_fz.achieved_power.into()),
            ("fisher_z_tcrit_continuous_n", corr_fzt.continuous_n.into()),
            ("exact_t_achieved_power", corr_t.achieved_power.into()),
        ],
    );
    let corr_t_83 = solve_power(
        &PowerAnalysisRequest::correlation(0.3, 0.05, 0.80)
            .with_correlation_method(CorrelationPowerMethod::ExactTTransform)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(83.0),
    )
    .unwrap();
    assert!(corr_t_83.achieved_power < 0.80);

    // ConditionalSlopeT aligns with SimpleLinearRegression's Cohen (1988) lambda = n * f^2 convention (n = 82 at r = 0.3).
    let corr_cond =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)).unwrap();
    assert_eq!(corr_cond.n_per_group, 82);
    assert!(corr_cond.achieved_power >= 0.80);

    // Null correlation r = 0 yields exact alpha under FisherZ, ExactTTransform, and ConditionalSlopeT.
    for method in [CorrelationPowerMethod::FisherZ, CorrelationPowerMethod::ExactTTransform, CorrelationPowerMethod::ConditionalSlopeT] {
        let null_c = solve_power(
            &PowerAnalysisRequest::correlation(0.0, 0.05, 0.80)
                .with_target(PowerSolveTarget::Power)
                .with_sample_size(50.0)
                .with_correlation_method(method),
        )
        .unwrap();
        assert!((null_c.achieved_power - 0.05).abs() < 1e-12);
    }
}

#[test]
fn oracle_chi_square_and_regression() {
    let oracles = load_oracles();
    let chi2_res = solve_power(&PowerAnalysisRequest::chi_square(0.3, 3.0, 0.05, 0.80)).unwrap();
    assert_eq!(chi2_res.n_per_group, 122);
    assert_eq!(chi2_res.total_n, 122);
    assert_eq!(chi2_res.actual_df, Some(3.0));

    let reg_res = solve_power(&PowerAnalysisRequest::simple_linear_regression(0.15, 0.05, 0.80)).unwrap();
    assert_eq!(reg_res.n_per_group, 55);
    assert_eq!(reg_res.numerator_df, Some(1.0));
    assert_eq!(reg_res.actual_df, Some(53.0));

    oracles.assert_case(
        "chi_square_and_simple_linear_regression",
        &[
            ("chi2_continuous_n", chi2_res.continuous_n.into()),
            ("chi2_achieved_power", chi2_res.achieved_power.into()),
            ("reg_continuous_n", reg_res.continuous_n.into()),
            ("reg_achieved_power", reg_res.achieved_power.into()),
        ],
    );

    // Verify RSquared and RegressionSlope parameterizations match f2 = 0.25 (R^2 = 0.20):
    let reg_f2 = solve_power(&PowerAnalysisRequest::simple_linear_regression(0.25, 0.05, 0.80)).unwrap();
    let reg_r2 =
        solve_power(&PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression).with_effect(PowerEffectSpec::RSquared(0.20))).unwrap();
    let reg_slope = solve_power(&PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression).with_effect(PowerEffectSpec::RegressionSlope {
        beta1: 0.5,
        sigma_x: 2.0,
        sigma_eps: 2.0,
    }))
    .unwrap();
    assert!((reg_f2.continuous_n - reg_r2.continuous_n).abs() < 1e-12);
    assert!((reg_f2.continuous_n - reg_slope.continuous_n).abs() < 1e-12);
    assert!((reg_slope.raw_effect_size.unwrap() - 0.5).abs() < 1e-12);
}

#[test]
fn roundtrip_sample_size_power_and_detectable_effect_across_all_families() {
    let cases: Vec<PowerAnalysisRequest> = vec![
        PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80),
        PowerAnalysisRequest::unpaired_t(0.5, 0.01, 0.90).with_allocation_ratio(2.0),
        PowerAnalysisRequest::unpaired_t(0.45, 0.05, 0.85).with_tail(TailMode::ONE_SIDED_GREATER),
        PowerAnalysisRequest::paired_t(0.5, 0.05, 0.80),
        PowerAnalysisRequest::paired_t(-0.4, 0.05, 0.80).with_tail(TailMode::ONE_SIDED_LESS),
        PowerAnalysisRequest::one_sample_t(0.6, 0.05, 0.80),
        PowerAnalysisRequest::one_way_anova(4, 0.25, 0.05, 0.80),
        PowerAnalysisRequest::two_proportions(0.55, 0.35, 0.05, 0.80),
        PowerAnalysisRequest::two_proportions(0.55, 0.35, 0.05, 0.80).with_continuity_correction(true),
        PowerAnalysisRequest::two_proportions(0.55, 0.35, 0.05, 0.80).with_two_proportions_mode(TwoProportionsMethod::CohensH),
        PowerAnalysisRequest::correlation(0.3, 0.05, 0.80),
        PowerAnalysisRequest::correlation(-0.35, 0.05, 0.80).with_tail(TailMode::ONE_SIDED_LESS),
        PowerAnalysisRequest::chi_square(0.3, 3.0, 0.05, 0.80),
        PowerAnalysisRequest::simple_linear_regression(0.15, 0.05, 0.80),
    ];

    for req in cases {
        let target_p = req.target_power.unwrap();
        let sol_n = solve_power(&req).unwrap();
        assert!((sol_n.power_at_continuous_n - target_p).abs() < 1e-6, "family {:?}: {}", req.family, sol_n.power_at_continuous_n);
        assert!(sol_n.achieved_power >= target_p - 1e-12);

        // Re-solve for Power at continuous_n -> matches target_p to < 1e-6.
        let mut p_req = req.clone();
        p_req.solve_target = PowerSolveTarget::Power;
        p_req.sample_size = Some(sol_n.continuous_n);
        let sol_p = solve_power(&p_req).unwrap();
        assert!(
            (sol_p.power_at_continuous_n - target_p).abs() < 1e-6,
            "power roundtrip failed for {:?}: {} vs {}",
            req.family,
            sol_p.power_at_continuous_n,
            target_p
        );

        // Re-solve for DetectableEffect at continuous_n -> recovers effect_size to < 1e-6.
        let mut mde_req = req.clone();
        mde_req.solve_target = PowerSolveTarget::DetectableEffect;
        mde_req.sample_size = Some(sol_n.continuous_n);
        if req.family != PowerTestFamily::TwoProportions || req.two_proportions_mode == TwoProportionsMethod::CohensH {
            mde_req.effect = PowerEffectSpec::Unspecified;
        }
        let sol_e = solve_power(&mde_req).unwrap();
        assert!(
            (sol_e.effect_size - sol_n.effect_size).abs() < 1e-6,
            "MDE roundtrip failed for {:?}: {} vs {}",
            req.family,
            sol_e.effect_size,
            sol_n.effect_size
        );
    }
}

#[test]
fn power_monotonically_increases_with_n_effect_and_alpha_across_all_families() {
    let base_requests: Vec<PowerAnalysisRequest> = vec![
        PowerAnalysisRequest::unpaired_t(0.4, 0.05, 0.80),
        PowerAnalysisRequest::paired_t(0.4, 0.05, 0.80),
        PowerAnalysisRequest::one_sample_t(0.4, 0.05, 0.80),
        PowerAnalysisRequest::one_way_anova(3, 0.25, 0.05, 0.80),
        PowerAnalysisRequest::two_proportions(0.50, 0.30, 0.05, 0.80),
        PowerAnalysisRequest::correlation(0.30, 0.05, 0.80),
        PowerAnalysisRequest::chi_square(0.30, 3.0, 0.05, 0.80),
        PowerAnalysisRequest::simple_linear_regression(0.15, 0.05, 0.80),
    ];

    for base in base_requests {
        // 1. Monotone in n
        let curve = compute_power_curve(&base, 10, 120, 12).unwrap();
        for w in curve.windows(2) {
            assert!(w[1].power > w[0].power, "{:?}: power({})={} <= power({})={}", base.family, w[1].n, w[1].power, w[0].n, w[0].power);
        }

        // 2. Monotone in |effect| at fixed n = 40
        let effects: &[f64] = match base.family {
            PowerTestFamily::TwoProportions => &[0.40, 0.30, 0.20], // p2 moving further below p1=0.50
            _ => &[0.15, 0.30, 0.50],
        };
        let mut p_eff = Vec::new();
        for &e in effects {
            let mut r = base.clone();
            r.solve_target = PowerSolveTarget::Power;
            r.sample_size = Some(40.0);
            r.effect = match base.family {
                PowerTestFamily::TwoProportions => PowerEffectSpec::TwoProportions { p1: 0.50, p2: e },
                _ => PowerEffectSpec::Standardized(e),
            };
            p_eff.push(solve_power(&r).unwrap().achieved_power);
        }
        assert!(p_eff[0] < p_eff[1] && p_eff[1] < p_eff[2], "{:?} effect monotonicity: {:?}", base.family, p_eff);

        // 3. Monotone in alpha at fixed n = 40
        let mut p_alpha = Vec::new();
        for &a in &[0.005, 0.01, 0.05, 0.10] {
            let mut r = base.clone();
            r.solve_target = PowerSolveTarget::Power;
            r.sample_size = Some(40.0);
            r.alpha = a;
            p_alpha.push(solve_power(&r).unwrap().achieved_power);
        }
        for w in p_alpha.windows(2) {
            assert!(w[1] > w[0], "{:?} alpha monotonicity: {:?}", base.family, p_alpha);
        }

        // 4. Sensitivity table monotonicity
        let table = compute_sensitivity_table(&base, &[0.01, 0.05], &[0.80, 0.90]).unwrap();
        assert_eq!(table.len(), 4);
        assert!(table[0].continuous_n < table[1].continuous_n); // power 0.80 < 0.90 at alpha 0.01
        assert!(table[2].continuous_n < table[3].continuous_n); // power 0.80 < 0.90 at alpha 0.05
        assert!(table[2].continuous_n < table[0].continuous_n); // alpha 0.05 < alpha 0.01 at power 0.80
    }
}

#[test]
fn regression_logrank_target_events_mutual_exclusivity() {
    // SM-7: Reject target_events on non-survival families, when solving SampleSize, or when
    // combined with sample_size / sample_size_group2; accept standalone target_events consistently.
    let mut bad_family = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80);
    bad_family.solve_target = PowerSolveTarget::Power;
    bad_family.sample_size = Some(30.0);
    bad_family.target_events = Some(50.0);
    assert!(matches!(solve_power(&bad_family), Err(StatsError::IncompatibleAnalysisSpec { .. })));

    let mut bad_solve_n = PowerAnalysisRequest::log_rank_survival(0.7, 0.05, 0.80);
    bad_solve_n.target_events = Some(100.0);
    assert!(matches!(solve_power(&bad_solve_n), Err(StatsError::IncompatibleAnalysisSpec { .. })));

    let mut bad_both_mde = PowerAnalysisRequest::log_rank_survival(0.7, 0.05, 0.80);
    bad_both_mde.solve_target = PowerSolveTarget::DetectableEffect;
    bad_both_mde.effect = PowerEffectSpec::Unspecified;
    bad_both_mde.sample_size = Some(40.0);
    bad_both_mde.target_events = Some(200.0);
    assert!(matches!(solve_power(&bad_both_mde), Err(StatsError::IncompatibleAnalysisSpec { .. })));

    let mut bad_n2 = PowerAnalysisRequest::log_rank_survival(0.7, 0.05, 0.80);
    bad_n2.solve_target = PowerSolveTarget::Power;
    bad_n2.sample_size_group2 = Some(50.0);
    bad_n2.target_events = Some(120.0);
    assert!(matches!(solve_power(&bad_n2), Err(StatsError::IncompatibleAnalysisSpec { .. })));

    let mut clean_mde = PowerAnalysisRequest::log_rank_survival(0.7, 0.05, 0.80);
    clean_mde.solve_target = PowerSolveTarget::DetectableEffect;
    clean_mde.effect = PowerEffectSpec::Unspecified;
    clean_mde.target_events = Some(200.0);
    clean_mde.event_prob_group1 = Some(0.5);
    clean_mde.event_prob_group2 = Some(0.5);
    let res = solve_power(&clean_mde).unwrap();
    assert!((res.required_events.unwrap() - 200.0).abs() < 1e-12);
    assert!((res.power_at_continuous_n - 0.80).abs() < 1e-6);
    assert!(res.achieved_power >= 0.80 - 1e-9);
}

#[test]
fn oracle_retrodesign_gelman_carlin_published_and_scipy_finite_df() {
    let oracles = CaseFile::from_json_str("retrodesign.json", include_str!("../../../stats/tests/oracles/retrodesign.json")).unwrap();

    // Published Gelman & Carlin (2014) normal-case benchmarks (pp. 643, 646)
    let p643 = retrodesign(2.8, 1.0, 0.05, f64::INFINITY).unwrap();
    oracles.assert_case(
        "gelman_carlin_2014_p643_published_normal",
        &[("power", p643.power.into()), ("type_s", p643.type_s.unwrap().into()), ("exaggeration", p643.exaggeration.unwrap().into())],
    );

    let p646 = retrodesign(2.0, 8.1, 0.05, f64::INFINITY).unwrap();
    oracles.assert_case("gelman_carlin_2014_p646_published_normal", &[("power", p646.power.into()), ("type_s", p646.type_s.unwrap().into())]);

    // Every SciPy exact numerical integration case (normal & finite df)
    let scipy_cases: &[(&str, f64, f64, f64, f64)] = &[
        ("scipy_normal_d2p8_s1", 2.8, 1.0, 0.05, f64::INFINITY),
        ("scipy_normal_d2_s8p1", 2.0, 8.1, 0.05, f64::INFINITY),
        ("scipy_t_df2_low_power", 0.5, 1.0, 0.05, 2.0),
        ("scipy_t_df5_moderate", 1.2, 0.8, 0.05, 5.0),
        ("scipy_t_df10_high_power", 2.5, 0.9, 0.05, 10.0),
        ("scipy_t_df14p37_welch_fractional", 0.75, 0.55, 0.05, 14.37),
        ("scipy_t_df18_negative_d_symmetry", -0.5, 0.4, 0.05, 18.0),
        ("scipy_t_df12_power_near_alpha", 0.05, 1.0, 0.05, 12.0),
        ("scipy_t_df20_strict_alpha_0p01", 1.5, 0.7, 0.01, 20.0),
        ("scipy_t_df30_regression_slope", 0.4, 0.25, 0.05, 30.0),
        ("scipy_t_df1e6_normal_convergence", 2.8, 1.0, 0.05, 1e6),
    ];

    for &(case_id, d, s, alpha, df) in scipy_cases {
        let got = retrodesign(d, s, alpha, df).unwrap();
        oracles.assert_case(
            case_id,
            &[
                ("critical_value", got.critical_value.into()),
                ("power", got.power.into()),
                ("type_s", got.type_s.unwrap().into()),
                ("exaggeration", got.exaggeration.unwrap().into()),
            ],
        );
    }
}

#[test]
fn retrodesign_d1_edge_cases() {
    // D = 0: power equals alpha; both Type S error and exaggeration ratio are undefined (None).
    let zero = retrodesign(0.0, 1.0, 0.05, 20.0).unwrap();
    assert!((zero.power - 0.05).abs() < 1e-12);
    assert!(zero.type_s.is_none());
    assert!(zero.exaggeration.is_none());

    // D < 0 symmetry: identical power, Type S, and exaggeration to +|D|.
    let pos = retrodesign(0.6, 0.5, 0.05, 15.0).unwrap();
    let neg = retrodesign(-0.6, 0.5, 0.05, 15.0).unwrap();
    assert!((pos.power - neg.power).abs() < 1e-14);
    assert!((pos.type_s.unwrap() - neg.type_s.unwrap()).abs() < 1e-14);
    assert!((pos.exaggeration.unwrap() - neg.exaggeration.unwrap()).abs() < 1e-12);

    // df <= 1 (Cauchy): power & Type S are finite; exaggeration is undefined (None).
    let df1 = retrodesign(1.0, 1.0, 0.05, 1.0).unwrap();
    assert!(df1.power > 0.05 && df1.power < 1.0);
    assert!(df1.type_s.is_some());
    assert!(df1.exaggeration.is_none());

    // Convergence to normal limit for very large df.
    let norm_lim = retrodesign(1.5, 1.0, 0.05, f64::INFINITY).unwrap();
    let huge_df = retrodesign(1.5, 1.0, 0.05, 1e12).unwrap();
    assert!((norm_lim.power - huge_df.power).abs() < 1e-11);
    assert!((norm_lim.type_s.unwrap() - huge_df.type_s.unwrap()).abs() < 1e-11);
    assert!((norm_lim.exaggeration.unwrap() - huge_df.exaggeration.unwrap()).abs() < 1e-10);

    // Invalid inputs rejected cleanly with typed StatsError.
    let bad_inputs = [
        (f64::NAN, 1.0, 0.05, 10.0),
        (f64::INFINITY, 1.0, 0.05, 10.0),
        (1.0, 0.0, 0.05, 10.0),
        (1.0, -2.0, 0.05, 10.0),
        (1.0, f64::NAN, 0.05, 10.0),
        (1.0, 1.0, 0.0, 10.0),
        (1.0, 1.0, 1.0, 10.0),
        (1.0, 1.0, 0.05, 0.0),
        (1.0, 1.0, 0.05, f64::NAN),
    ];
    for (d, s, alpha, df) in bad_inputs {
        assert!(matches!(retrodesign(d, s, alpha, df), Err(StatsError::InvalidParameter { .. })));
    }

    // Range sweep includes endpoints and reports D=0 cleanly if range crosses zero.
    let rng = retrodesign_range(-0.5, 0.5, 5, 0.5, 0.05, 20.0).unwrap();
    assert_eq!(rng.len(), 5);
    assert_eq!(rng[0].assumed_true_effect, -0.5);
    assert_eq!(rng[2].assumed_true_effect, 0.0);
    assert!(rng[2].type_s.is_none());
    assert!(rng[2].exaggeration.is_none());
    assert_eq!(rng[4].assumed_true_effect, 0.5);
}

#[test]
fn retrodesign_power_family_scoping() {
    // Power integration: supported families compute design analysis + curve sweep;
    // unsupported families return DesignAnalysisOutcome::NotApplicable; omitted D returns None.
    let no_d = solve_power(&PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80)).unwrap();
    assert!(no_d.design_analysis.is_none(), "never auto-fill D");

    let unpaired = solve_power(
        &PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80)
            .with_assumed_true_effect(0.25)
            .with_assumed_true_effect_range(0.1, 0.5)
            .with_assumed_effect_source("Prior meta-analysis"),
    )
    .unwrap();
    let DesignAnalysisOutcome::Computed(summary) = unpaired.design_analysis.as_ref().unwrap() else {
        panic!("unpaired t must be supported");
    };
    assert_eq!(summary.assumed_effect_source.as_deref(), Some("Prior meta-analysis"));
    let single = summary.single.unwrap();
    assert!(single.power > 0.05 && single.power < 0.80);
    assert!(single.type_s.unwrap() > 0.0 && single.type_s.unwrap() < 0.5);
    assert!(single.exaggeration.unwrap() > 1.0);
    assert_eq!(summary.range_points.len(), 11);
    assert!(!summary.curve_sweep.is_empty());

    // Welch unpaired t, paired t, one-sample t, and simple linear regression all supported.
    let welch = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(20.0)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 2.0, sd: 3.0, sd_group2: Some(5.0), within_pair_correlation: None })
            .with_assumed_true_effect(1.5),
    )
    .unwrap();
    assert!(matches!(welch.design_analysis, Some(DesignAnalysisOutcome::Computed(_))));

    let paired = solve_power(&PowerAnalysisRequest::paired_t(0.5, 0.05, 0.80).with_assumed_true_effect(0.3)).unwrap();
    assert!(matches!(paired.design_analysis, Some(DesignAnalysisOutcome::Computed(_))));

    let one_sample = solve_power(&PowerAnalysisRequest::one_sample_t(0.5, 0.05, 0.80).with_assumed_true_effect(0.3)).unwrap();
    assert!(matches!(one_sample.design_analysis, Some(DesignAnalysisOutcome::Computed(_))));

    let slr = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(30.0)
            .with_effect(PowerEffectSpec::RegressionSlope { beta1: 0.5, sigma_x: 1.0, sigma_eps: 1.5 })
            .with_assumed_true_effect(0.3),
    )
    .unwrap();
    assert!(matches!(slr.design_analysis, Some(DesignAnalysisOutcome::Computed(_))));

    // Unsupported families -> NotApplicable.
    let anova = solve_power(&PowerAnalysisRequest::one_way_anova(3, 0.25, 0.05, 0.80).with_assumed_true_effect(0.2)).unwrap();
    assert!(matches!(anova.design_analysis, Some(DesignAnalysisOutcome::NotApplicable { family: PowerTestFamily::OneWayAnova })));
}

#[test]
fn oracle_complete_study_plans() {
    let oracles = CaseFile::from_json_str("planning_scenarios.json", include_str!("../oracles/planning_scenarios.json")).unwrap();
    let hazard = |hazard_ratio, event_prob_group1| PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2: None };
    let log_rank = PowerAnalysisRequest::new(PowerTestFamily::LogRankSurvival);

    for (case, hr, p1) in [("logrank_n_hr05_p04", 0.5, 0.4), ("logrank_n_hr08_p04", 0.8, 0.4), ("logrank_n_hr05_p002", 0.5, 0.02)] {
        let res = solve_power(&log_rank.clone().with_effect(hazard(hr, Some(p1)))).unwrap();
        oracles.assert_case(case, &[("continuous_n", res.continuous_n.into())]);
    }

    let detectable = log_rank.clone().with_target(PowerSolveTarget::DetectableEffect).with_sample_size(100.0);
    let res = solve_power(&detectable.with_survival_event_probs(Some(0.4), None)).unwrap();
    oracles.assert_case("logrank_detectable_n100_p04", &[("hazard_ratio", res.effect_size.into())]);

    let events = log_rank.with_target(PowerSolveTarget::Power).with_target_events(66.0).with_effect(hazard(0.5, None));
    oracles.assert_case("logrank_power_66_events_hr05", &[("power", solve_power(&events).unwrap().achieved_power.into())]);

    let paired = PowerAnalysisRequest::new(PowerTestFamily::TwoSamplePairedT).with_effect(PowerEffectSpec::MeanDiffAndSd {
        mean_diff: 1.0,
        sd: 2.0,
        sd_group2: None,
        within_pair_correlation: None,
    });
    oracles.assert_case("paired_n_uncorrelated", &[("continuous_n", solve_power(&paired).unwrap().continuous_n.into())]);

    let proportions = PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(50.0)
        .with_effect(PowerEffectSpec::BaselineProportion { p1: 0.5 });
    oracles.assert_case("two_proportions_detectable_n50_p05", &[("p2", solve_power(&proportions).unwrap().implied_p2.unwrap().into())]);

    // CorrelationPowerMethod::ConditionalSlopeT verified against Base R stats::power.t.test
    // via the exact binary-predictor two-sample equivalence (d = 2*r/sqrt(1 - r^2), N = 2*n_arm).
    let cond_two_sided =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)).unwrap();
    assert_eq!(cond_two_sided.n_per_group, 82);
    assert_eq!(cond_two_sided.total_n, 82);
    assert_eq!(cond_two_sided.actual_df, Some(80.0));
    oracles.assert_case("correlation_conditional_slope_t_n_two_sided", &[("continuous_n", cond_two_sided.continuous_n.into())]);
    oracles.assert_case("correlation_conditional_slope_t_power_two_sided_n82", &[("power", cond_two_sided.achieved_power.into())]);

    let cond_power_82 = solve_power(
        &PowerAnalysisRequest::correlation(0.3, 0.05, 0.80)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(82.0),
    )
    .unwrap();
    assert_eq!(cond_power_82.actual_df, Some(80.0));
    oracles.assert_case("correlation_conditional_slope_t_power_two_sided_n82", &[("power", cond_power_82.achieved_power.into())]);

    let cond_one_sided_gt = solve_power(
        &PowerAnalysisRequest::correlation(0.35, 0.05, 0.85)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_tail(TailMode::ONE_SIDED_GREATER),
    )
    .unwrap();
    assert_eq!(cond_one_sided_gt.n_per_group, 53);
    assert_eq!(cond_one_sided_gt.total_n, 53);
    assert_eq!(cond_one_sided_gt.actual_df, Some(51.0));
    assert!(cond_one_sided_gt.achieved_power >= 0.85);
    oracles.assert_case("correlation_conditional_slope_t_n_one_sided", &[("continuous_n", cond_one_sided_gt.continuous_n.into())]);

    let cond_one_sided_lt = solve_power(
        &PowerAnalysisRequest::correlation(-0.35, 0.05, 0.85)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_tail(TailMode::OneSided(OneSidedDirection::Less)),
    )
    .unwrap();
    assert_eq!(cond_one_sided_lt.n_per_group, 53);
    assert_eq!(cond_one_sided_lt.actual_df, Some(51.0));
    oracles.assert_case("correlation_conditional_slope_t_n_one_sided", &[("continuous_n", cond_one_sided_lt.continuous_n.into())]);
}

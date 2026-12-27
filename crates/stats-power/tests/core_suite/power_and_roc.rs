//! Power & sample-size analysis (MDE, allocation bounds, chi-square caps).

use crate::common::{assert_close, col_sheet, run_kind};
use curvebook_doc::{AnalysisKind, PowerAnalysisSpec};
use curvebook_stats_power::StatsError;
use curvebook_stats_power::power::{
    CorrelationPowerMethod, MAX_POWER_CURVE_POINTS, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily,
    TailMode, TwoProportionsMethod, compute_power_curve, compute_sensitivity_table, solve_power,
};
use std::f64::consts::PI;

#[test]
fn audit_41_power_cohens_h_welch_allocation_bounds_and_mde() {
    // 1. Cohen's |h| <= pi & unreachable DetectableEffect (#41).
    for bad_h in [5.0, -5.0, PI + 1e-6, -PI - 1e-6] {
        let req = PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
            .with_two_proportions_mode(TwoProportionsMethod::CohensH)
            .with_effect(PowerEffectSpec::Standardized(bad_h));
        assert!(matches!(solve_power(&req), Err(StatsError::InvalidParameter { name: "cohens_h", .. })));
        assert!(matches!(
            solve_power(&req.with_target(PowerSolveTarget::Power).with_sample_size(20.0)),
            Err(StatsError::InvalidParameter { name: "cohens_h", .. })
        ));
    }
    assert_close(
        solve_power(
            &PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
                .with_two_proportions_mode(TwoProportionsMethod::CohensH)
                .with_effect(PowerEffectSpec::Standardized(PI)),
        )
        .unwrap()
        .effect_size,
        PI,
        1e-12,
        "h=pi",
    );
    let unr = PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_two_proportions_mode(TwoProportionsMethod::CohensH)
        .with_sample_size(2.0)
        .with_alpha(0.05)
        .with_target_power(0.90);
    assert!(matches!(solve_power(&unr), Err(StatsError::InvalidParameter { name: "target_power", .. })));
    for dir in [OneSidedDirection::Greater, OneSidedDirection::Less] {
        assert!(matches!(
            solve_power(&unr.clone().with_tail(TailMode::OneSided(dir)).with_target_power(0.99)),
            Err(StatsError::InvalidParameter { name: "target_power", .. })
        ));
    }
    let ok_h = solve_power(&unr.with_sample_size(10.0)).unwrap();
    assert!(ok_h.effect_size.abs() <= PI && ok_h.achieved_power >= 0.90 - 1e-9);

    // 2. Exact unconditional Welch unpaired t power (Jan & Shieh 2011 Eq. 3) & MDE round-trip.
    let welch = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(5.0)
            .with_sample_size_group2(25.0)
            .with_alpha(0.05)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 10.0, sd: 10.0, sd_group2: Some(1.0), within_pair_correlation: None }),
    )
    .unwrap();
    let sm_oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
        "scipy_statsmodels_oracles.json",
        include_str!("../../../stats/tests/oracles/scipy_statsmodels_oracles.json"),
    )
    .unwrap();
    sm_oracles.assert_case(
        "welch_unpaired_t_power_n5_n25",
        &[
            ("df", welch.actual_df.unwrap().into()),
            ("ncp", welch.noncentrality_param.into()),
            ("crit", welch.critical_value.into()),
            ("power", welch.achieved_power.into()),
        ],
    );

    // Small-sample endpoint-singularity (n1 = n2 = 2) and one-sided exact Welch power checks.
    let w_n2 = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(2.0)
            .with_sample_size_group2(2.0)
            .with_alpha(0.05)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 3.0, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: None }),
    )
    .unwrap();
    let w_6_10 = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(6.0)
            .with_sample_size_group2(10.0)
            .with_alpha(0.05)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.5, sd: 1.0, sd_group2: Some(3.0), within_pair_correlation: None }),
    )
    .unwrap();
    let w_gt = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(6.0)
            .with_sample_size_group2(10.0)
            .with_alpha(0.05)
            .with_tail(TailMode::OneSided(OneSidedDirection::Greater))
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.5, sd: 1.0, sd_group2: Some(3.0), within_pair_correlation: None }),
    )
    .unwrap();
    let w_lt = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(6.0)
            .with_sample_size_group2(10.0)
            .with_alpha(0.05)
            .with_tail(TailMode::OneSided(OneSidedDirection::Less))
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: -1.5, sd: 1.0, sd_group2: Some(3.0), within_pair_correlation: None }),
    )
    .unwrap();
    sm_oracles.assert_case(
        "welch_unpaired_t_exact_small_and_onesided",
        &[
            ("n2_n2_two_sided", w_n2.achieved_power.into()),
            ("n6_n10_two_sided", w_6_10.achieved_power.into()),
            ("n6_n10_greater", w_gt.achieved_power.into()),
            ("n6_n10_less", w_lt.achieved_power.into()),
        ],
    );

    // Degenerate Welch inputs: extreme variance ratio, sigma -> 0 saturation, and NaN/Inf/<=0 guards.
    let w_extreme = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(10.0)
            .with_sample_size_group2(10.0)
            .with_alpha(0.05)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1e-10, sd_group2: Some(1.0), within_pair_correlation: None }),
    )
    .unwrap();
    let one_sample = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::OneSampleT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(10.0)
            .with_alpha(0.05)
            .with_effect(PowerEffectSpec::Standardized(1.0)),
    )
    .unwrap();
    assert_close(w_extreme.achieved_power, one_sample.achieved_power, 1e-10, "extreme variance ratio -> one-sample t(n2-1)");

    let w_tiny_sd = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(5.0)
            .with_sample_size_group2(5.0)
            .with_alpha(0.05)
            .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1e-200, sd_group2: Some(1e-200), within_pair_correlation: None }),
    )
    .unwrap();
    assert_close(w_tiny_sd.achieved_power, 1.0, 1e-12, "sigma -> 0 saturates cleanly to 1");

    for bad in [
        PowerEffectSpec::MeanDiffAndSd { mean_diff: f64::NAN, sd: 1.0, sd_group2: Some(1.0), within_pair_correlation: None },
        PowerEffectSpec::MeanDiffAndSd { mean_diff: f64::INFINITY, sd: 1.0, sd_group2: Some(1.0), within_pair_correlation: None },
        PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 0.0, sd_group2: Some(1.0), within_pair_correlation: None },
        PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(f64::NAN), within_pair_correlation: None },
        PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(f64::INFINITY), within_pair_correlation: None },
    ] {
        assert!(matches!(
            solve_power(
                &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
                    .with_target(PowerSolveTarget::Power)
                    .with_sample_size(5.0)
                    .with_sample_size_group2(5.0)
                    .with_alpha(0.05)
                    .with_effect(bad),
            ),
            Err(StatsError::InvalidParameter { .. })
        ));
    }
    let wmde = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(8.0)
        .with_sample_size_group2(20.0)
        .with_alpha(0.05)
        .with_target_power(0.80)
        .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 8.0, sd_group2: Some(2.0), within_pair_correlation: None });
    let wr = solve_power(&wmde).unwrap();
    assert_close(
        solve_power(&wmde.with_target(PowerSolveTarget::Power).with_effect(PowerEffectSpec::MeanDiffAndSd {
            mean_diff: wr.raw_effect_size.unwrap(),
            sd: 8.0,
            sd_group2: Some(2.0),
            within_pair_correlation: None,
        }))
        .unwrap()
        .achieved_power,
        0.80,
        1e-9,
        "Welch MDE",
    );
}
#[test]
fn audit_fa_sec05_08_power_one_sided_mde_and_bounds() {
    // 3. One-sided MDE with target_power <= alpha (FA-SEC05-08) & SampleSize power <= alpha rejection (R2-S02-11).
    for tp in [0.02, 0.05] {
        for tail in [TailMode::OneSided(OneSidedDirection::Greater), TailMode::OneSided(OneSidedDirection::Less)] {
            for fam in [
                PowerTestFamily::OneSampleT,
                PowerTestFamily::TwoSamplePairedT,
                PowerTestFamily::TwoSampleUnpairedT,
                PowerTestFamily::SimpleLinearRegression,
            ] {
                let r = solve_power(
                    &PowerAnalysisRequest::new(fam)
                        .with_target(PowerSolveTarget::DetectableEffect)
                        .with_tail(tail)
                        .with_alpha(0.05)
                        .with_target_power(tp)
                        .with_sample_size(20.0),
                )
                .unwrap();
                assert_close(r.achieved_power, tp, 1e-7, "1-sided MDE tp<=alpha");
            }
            for cm in [
                CorrelationPowerMethod::FisherZ,
                CorrelationPowerMethod::FisherZWithTCrit,
                CorrelationPowerMethod::ExactTTransform,
                CorrelationPowerMethod::ConditionalSlopeT,
            ] {
                let r = solve_power(
                    &PowerAnalysisRequest::new(PowerTestFamily::Correlation)
                        .with_correlation_method(cm)
                        .with_target(PowerSolveTarget::DetectableEffect)
                        .with_tail(tail)
                        .with_alpha(0.05)
                        .with_target_power(tp)
                        .with_sample_size(25.0),
                )
                .unwrap();
                assert_close(r.achieved_power, tp, 1e-6, "Corr 1-sided MDE");
            }
            let rp1 = solve_power(
                &PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
                    .with_two_proportions_mode(TwoProportionsMethod::CohensH)
                    .with_target(PowerSolveTarget::DetectableEffect)
                    .with_tail(tail)
                    .with_alpha(0.05)
                    .with_target_power(tp)
                    .with_sample_size(50.0),
            )
            .unwrap();
            let rp2 = solve_power(
                &PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
                    .with_two_proportions_mode(TwoProportionsMethod::PooledNullUnpooledAlt)
                    .with_effect(PowerEffectSpec::BaselineProportion { p1: 0.5 })
                    .with_target(PowerSolveTarget::DetectableEffect)
                    .with_tail(tail)
                    .with_alpha(0.05)
                    .with_target_power(tp)
                    .with_sample_size(50.0),
            )
            .unwrap();
            assert_close(rp1.achieved_power, tp, 1e-7, "2P h MDE");
            assert_close(rp2.achieved_power, tp, 1e-7, "2P base MDE");
        }
    }
    for fam in [PowerTestFamily::OneSampleT, PowerTestFamily::Correlation] {
        assert!(matches!(
            solve_power(
                &PowerAnalysisRequest::new(fam)
                    .with_target(PowerSolveTarget::DetectableEffect)
                    .with_alpha(0.05)
                    .with_target_power(0.02)
                    .with_sample_size(20.0)
            ),
            Err(StatsError::InvalidParameter { name: "target_power", .. })
        ));
    }
    for (tail, sign) in [(TailMode::OneSided(OneSidedDirection::Greater), 1.0), (TailMode::OneSided(OneSidedDirection::Less), -1.0)] {
        for tp in [0.05, 0.10] {
            assert!(matches!(
                solve_power(&PowerAnalysisRequest::unpaired_t(2.0 * sign, 0.10, tp).with_tail(tail)),
                Err(StatsError::InvalidParameter { name: "target_power", .. })
            ));
        }
    }

    // 4. Allocation ratio, small k, non-monotone (51,3) R oracle, checked bounds, Regression Less MDE, & RV-74 fixed/ULP n2.
    assert!(solve_power(&PowerAnalysisRequest::two_proportions(0.6, 0.3, 0.05, 0.80).with_allocation_ratio(0.5)).unwrap().achieved_power >= 0.80);
    assert!(solve_power(&PowerAnalysisRequest::unpaired_t(0.8, 0.05, 0.80).with_allocation_ratio(0.25)).unwrap().achieved_power >= 0.80);
    let trap = solve_power(
        &PowerAnalysisRequest::two_proportions(0.001, 0.20, 0.05, 0.70)
            .with_two_proportions_mode(TwoProportionsMethod::PooledNullUnpooledAlt)
            .with_allocation_ratio(0.05),
    )
    .unwrap();
    assert_eq!((trap.n_per_group, trap.n_group2), (51, Some(3)));
    let oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
        "scipy_statsmodels_oracles.json",
        include_str!("../../../stats/tests/oracles/scipy_statsmodels_oracles.json"),
    )
    .unwrap();
    oracles.assert_single("two_proportions_pooled_null_unpooled_alt_51_3", trap.achieved_power);

    assert!(matches!(
        solve_power(
            &PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_target(PowerSolveTarget::Power).with_sample_size(1e8).with_allocation_ratio(1e12)
        ),
        Err(StatsError::InvalidParameter { name: "allocation_ratio", .. })
    ));
    assert!(matches!(
        solve_power(
            &PowerAnalysisRequest::one_way_anova(usize::MAX / 2, 0.3, 0.05, 0.80).with_target(PowerSolveTarget::Power).with_sample_size(10.0)
        ),
        Err(StatsError::InvalidParameter { name: "num_groups", .. })
    ));
    assert!(matches!(
        compute_power_curve(&PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_allocation_ratio(1e9), 10, 100, 10),
        Err(StatsError::InvalidParameter { .. })
    ));

    let reg_less = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
            .with_target(PowerSolveTarget::DetectableEffect)
            .with_tail(TailMode::OneSided(OneSidedDirection::Less))
            .with_sample_size(40.0)
            .with_alpha(0.05)
            .with_target_power(0.80),
    )
    .unwrap();
    assert!(reg_less.effect_size > 0.0 && !reg_less.power_curve.is_empty());
    let reg_sl = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
            .with_target(PowerSolveTarget::DetectableEffect)
            .with_tail(TailMode::OneSided(OneSidedDirection::Less))
            .with_sample_size(40.0)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_effect(PowerEffectSpec::RegressionSlope { beta1: 0.0, sigma_x: 2.0, sigma_eps: 3.0 }),
    )
    .unwrap();
    assert!(reg_sl.raw_effect_size.unwrap() < 0.0);
    assert_eq!(
        solve_power(
            &PowerAnalysisRequest::new(PowerTestFamily::OneWayAnova)
                .with_target(PowerSolveTarget::DetectableEffect)
                .with_sample_size(20.0)
                .with_alpha(0.05)
                .with_target_power(0.80)
                .with_effect(PowerEffectSpec::GroupMeansAndSd { means: vec![0.0, 1.0, 2.0], within_sd: 1.0 })
        )
        .unwrap()
        .total_n,
        60
    );

    // Fixed n2=60/80 + explicit (11, 25) IEEE-754 1-ULP overshoot guard + k=2.5 curve propagation (RV-74 + R2-S02-04).
    let fixed60 = compute_power_curve(&PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_sample_size_group2(60.0), 10, 50, 5).unwrap();
    assert!(fixed60.iter().all(|pt| (pt.total_n - (pt.n + 60.0)).abs() < 1e-12));
    let solved80 = solve_power(&PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_sample_size_group2(80.0)).unwrap();
    assert_eq!((solved80.n_group2, solved80.total_n), (Some(80), solved80.n_per_group + 80));

    let pair_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_target(PowerSolveTarget::Power)
        .with_sample_size(11.0)
        .with_sample_size_group2(25.0)
        .with_allocation_ratio(1.0)
        .with_alpha(0.05)
        .with_effect(PowerEffectSpec::Standardized(0.7));
    let pr = solve_power(&pair_req).unwrap();
    assert_eq!((pr.n_per_group, pr.n_group2, pr.total_n), (11, Some(25), 36));
    let p11 = pr.power_curve.iter().find(|pt| (pt.n - 11.0).abs() < 0.5).unwrap();
    assert_close(p11.total_n, 36.0, 1e-12, "ULP curve total_n=36");
    assert_close(compute_power_curve(&pair_req, 11, 22, 12).unwrap()[0].total_n, 36.0, 1e-12, "direct curve total_n=36");
    let mde11 = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(11.0)
        .with_sample_size_group2(25.0)
        .with_allocation_ratio(1.0)
        .with_alpha(0.05)
        .with_target_power(0.80);
    assert!(solve_power(&mde11).unwrap().sensitivity_table.iter().all(|c| (c.sample_size, c.total_n) == (11, 36)));
    assert!(compute_sensitivity_table(&mde11, &[0.05, 0.01], &[0.80, 0.90]).unwrap().iter().all(|c| (c.sample_size, c.total_n) == (11, 36)));
    let p25 = PowerAnalysisRequest::unpaired_t(0.6, 0.05, 0.80)
        .with_target(PowerSolveTarget::Power)
        .with_sample_size(20.0)
        .with_sample_size_group2(50.0)
        .with_allocation_ratio(1.0);
    assert_close(compute_power_curve(&p25, 10, 30, 5).unwrap()[0].total_n, 35.0, 1e-12, "k=2.5 curve");
}
#[test]
fn audit_aud05_power_min_n_asinh_partial_sensitivity_and_chisquare_cap() {
    // AUD-05-11: Contextual min integer n for Correlation (n=3) & homoscedastic UnpairedT (n1=1, n2=10).
    let cp = solve_power(
        &PowerAnalysisRequest::correlation(0.99, 0.05, 0.80)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(3.0),
    )
    .unwrap();
    assert_eq!((cp.n_per_group, cp.total_n, cp.actual_df, cp.power_curve[0].n), (3, 3, Some(1.0), 3.0));
    assert_close(cp.achieved_power, cp.power_at_continuous_n, 1e-12, "Corr n=3 power");
    assert!(cp.achieved_power < 0.70);
    let cn =
        solve_power(&PowerAnalysisRequest::correlation(0.999, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    assert!((cn.n_per_group, cn.total_n, cn.actual_df) == (3, 3, Some(1.0)) && cn.achieved_power >= 0.80);
    let cmde = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::Correlation)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_target(PowerSolveTarget::DetectableEffect)
            .with_sample_size(3.0)
            .with_alpha(0.05)
            .with_target_power(0.80),
    )
    .unwrap();
    assert_eq!((cmde.n_per_group, cmde.actual_df), (3, Some(1.0)));
    assert_close(cmde.achieved_power, 0.80, 1e-9, "Corr n=3 MDE");
    assert!(
        solve_power(
            &PowerAnalysisRequest::correlation(0.99, 0.05, 0.80)
                .with_correlation_method(CorrelationPowerMethod::FisherZ)
                .with_target(PowerSolveTarget::Power)
                .with_sample_size(3.0)
        )
        .is_err()
    );

    let tp = solve_power(
        &PowerAnalysisRequest::unpaired_t(1.0, 0.05, 0.80).with_target(PowerSolveTarget::Power).with_sample_size(1.0).with_sample_size_group2(10.0),
    )
    .unwrap();
    assert_eq!((tp.n_per_group, tp.n_group2, tp.total_n, tp.actual_df, tp.power_curve[0].n), (1, Some(10), 11, Some(9.0), 1.0));
    assert_close(tp.achieved_power, tp.power_at_continuous_n, 1e-12, "UnpairedT (1,10)");
    let tn = solve_power(&PowerAnalysisRequest::unpaired_t(6.0, 0.05, 0.80).with_sample_size_group2(10.0)).unwrap();
    assert!((tn.n_per_group, tn.n_group2, tn.total_n, tn.actual_df) == (1, Some(10), 11, Some(9.0)) && tn.achieved_power >= 0.80);
    assert!(
        solve_power(
            &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
                .with_target(PowerSolveTarget::Power)
                .with_sample_size(1.0)
                .with_sample_size_group2(10.0)
                .with_effect(PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: None })
        )
        .is_err()
    );
    assert_eq!((PowerTestFamily::Correlation.min_integer_n(), PowerTestFamily::TwoSampleUnpairedT.min_integer_n()), (4, 2));

    // AUD-05-35: Correlation power asinh(t / sqrt(df)) avoids atanh(1.0) saturation at tiny alpha/df.
    let r_sa = solve_power(
        &PowerAnalysisRequest::correlation(0.999_999_999, 1e-9, 0.80)
            .with_correlation_method(CorrelationPowerMethod::ExactTTransform)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(3.0),
    )
    .unwrap();
    assert!(r_sa.achieved_power.is_finite() && r_sa.achieved_power > 0.0);
    let r_df =
        solve_power(&PowerAnalysisRequest::correlation(0.99, 0.001, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    assert!(r_df.n_per_group >= 3 && (0.80..=1.0).contains(&r_df.achieved_power));
    let r_fz = solve_power(
        &PowerAnalysisRequest::correlation(0.99999, 1e-12, 0.80)
            .with_correlation_method(CorrelationPowerMethod::FisherZWithTCrit)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(3.005),
    )
    .unwrap();
    assert!(
        r_fz.power_at_continuous_n.is_finite() && r_fz.power_at_continuous_n > 0.0 && r_fz.achieved_power.is_finite() && r_fz.achieved_power > 0.0
    );

    // AUD-05-49: Sensitivity table keeps achievable cells & notes omitted ones; AUD-05-50: ChiSquare MAX_CONTINUOUS_N cap.
    let req49 = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_sample_size_group2(50.0);
    let res49 = solve_power(&req49).unwrap();
    assert!(res49.n_per_group == 88 && res49.achieved_power >= 0.80);
    assert!(
        solve_power(
            &PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80)
                .with_target(PowerSolveTarget::Power)
                .with_sample_size(87.0)
                .with_sample_size_group2(50.0)
        )
        .unwrap()
        .achieved_power
            < 0.80
    );
    assert!(!res49.sensitivity_table.is_empty() && res49.sensitivity_table.len() < 16);
    assert!(res49.sensitivity_table.iter().any(|c| (c.alpha - 0.05).abs() < 1e-12 && (c.target_power - 0.80).abs() < 1e-12));
    assert!(res49.notes.iter().any(|n| n.contains("Sensitivity table omitted")));
    let sh_pow = col_sheet("pow-src", &[("A", &[1.0, 2.0])]);
    let rs_pow = run_kind(
        &sh_pow,
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
            family: curvebook_doc::PowerTestFamily::TwoSampleUnpairedT,
            solve_target: curvebook_doc::PowerSolveTarget::SampleSize,
            alpha: 0.05,
            target_power: Some(0.80),
            sample_size_group2: Some(50.0),
            effect: curvebook_doc::PowerEffectSpec::Standardized(0.5),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(rs_pow.tabs.iter().any(|t| t.id == "power-sensitivity"));
    assert!(compute_sensitivity_table(&req49, &[1.5], &[0.80]).is_err());
    assert!(compute_sensitivity_table(&req49, &[0.001], &[0.95]).is_err());

    for tiny_w in [1e-8_f64, 1e-200_f64] {
        assert!(matches!(
            solve_power(&PowerAnalysisRequest::chi_square(tiny_w, 1.0, 0.05, 0.80)),
            Err(StatsError::NotConverged { algorithm: "solve_continuous_n" })
        ));
    }
    assert_eq!(solve_power(&PowerAnalysisRequest::chi_square(0.30, 1.0, 0.05, 0.80)).unwrap().total_n, 88);
}

fn welch_effect(mean_diff: f64, sd1: f64, sd2: f64) -> PowerEffectSpec {
    PowerEffectSpec::MeanDiffAndSd { mean_diff, sd: sd1, sd_group2: Some(sd2), within_pair_correlation: None }
}

#[test]
fn welch_exact_power_sample_size_bounds_and_sub_two_rejection() {
    // 1. Large mean_diff Welch SampleSize solve: clamps cleanly at n1 = n2 = 2.0 (nu1 = nu2 = 1).
    let large_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_alpha(0.05)
        .with_target_power(0.80)
        .with_effect(welch_effect(50.0, 1.0, 2.0));
    let large_res = solve_power(&large_req).unwrap();
    assert_close(large_res.continuous_n, 2.0, 1e-12, "large mean_diff Welch continuous_n");
    assert_eq!((large_res.n_per_group, large_res.n_group2, large_res.total_n), (2, Some(2), 4));
    assert!(large_res.power_at_continuous_n >= 0.80 && large_res.achieved_power >= 0.80);
    assert_close(large_res.power_curve[0].n, 2.0, 1e-12, "large mean_diff Welch curve start");
    assert!(!large_res.sensitivity_table.is_empty());

    let large_gt = solve_power(&large_req.clone().with_tail(TailMode::ONE_SIDED_GREATER)).unwrap();
    assert_eq!((large_gt.n_per_group, large_gt.n_group2), (2, Some(2)));
    assert!(large_gt.achieved_power >= 0.80);

    let large_lt = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_tail(TailMode::OneSided(OneSidedDirection::Less))
            .with_effect(welch_effect(-50.0, 1.0, 2.0)),
    )
    .unwrap();
    assert_eq!((large_lt.n_per_group, large_lt.n_group2), (2, Some(2)));
    assert!(large_lt.achieved_power >= 0.80);

    // 2. Small target_power just above alpha where initial lo = 0.25 * guess > n_min and f(lo) > 0,
    //    exercising the lo = n_min clamp branch in solve_continuous_n (both floor-hit and interior root).
    let small_tp_floor = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_tail(TailMode::ONE_SIDED_GREATER)
            .with_alpha(0.20)
            .with_target_power(0.21)
            .with_effect(welch_effect(0.30, 1.0, 2.0)),
    )
    .unwrap();
    assert_close(small_tp_floor.continuous_n, 2.0, 1e-12, "small target_power floor Welch continuous_n");
    assert!(small_tp_floor.power_at_continuous_n >= 0.21 && small_tp_floor.achieved_power >= 0.21);

    let small_tp_root = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.052)
            .with_effect(welch_effect(0.10, 1.0, 2.0)),
    )
    .unwrap();
    assert!(
        small_tp_root.continuous_n > 2.0 && small_tp_root.continuous_n < 31.25,
        "expected interior root in (2, 31.25) after lo=n_min clamp, got {}",
        small_tp_root.continuous_n
    );
    assert_close(small_tp_root.power_at_continuous_n, 0.052, 1e-7, "small target_power Welch interior root");
    assert!(small_tp_root.achieved_power >= 0.052 - 1e-9);

    // 3. Direct n1 / n2 in (1.0, 2.0) rejected consistently across Power, DetectableEffect,
    //    SampleSize, and sensitivity table entry points.
    for bad_n in [1.0 + 1e-6, 1.5, 1.999_999] {
        for target in [PowerSolveTarget::Power, PowerSolveTarget::DetectableEffect] {
            let mut single_arm = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
                .with_target(target)
                .with_alpha(0.05)
                .with_target_power(0.80)
                .with_sample_size(bad_n)
                .with_effect(welch_effect(1.5, 1.0, 2.0));
            assert!(
                matches!(solve_power(&single_arm), Err(StatsError::InvalidParameter { name: "sample_size", .. })),
                "expected sample_size rejection for target={target:?}, n1={bad_n}"
            );

            single_arm.sample_size_group2 = Some(10.0);
            assert!(
                matches!(solve_power(&single_arm), Err(StatsError::InvalidParameter { name: "sample_size", .. })),
                "expected paired n1 rejection for target={target:?}, n1={bad_n}"
            );

            let bad_n2_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
                .with_target(target)
                .with_alpha(0.05)
                .with_target_power(0.80)
                .with_sample_size(10.0)
                .with_sample_size_group2(bad_n)
                .with_effect(welch_effect(1.5, 1.0, 2.0));
            assert!(
                matches!(solve_power(&bad_n2_req), Err(StatsError::InvalidParameter { name: "sample_size_group2", .. })),
                "expected n2 rejection for target={target:?}, n2={bad_n}"
            );
        }

        let fixed_bad_n2 = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_sample_size_group2(bad_n)
            .with_effect(welch_effect(1.5, 1.0, 2.0));
        assert!(matches!(solve_power(&fixed_bad_n2), Err(StatsError::InvalidParameter { name: "sample_size_group2", .. })));

        let paired_bad_n1 = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_sample_size(bad_n)
            .with_sample_size_group2(10.0)
            .with_effect(welch_effect(1.5, 1.0, 2.0));
        assert!(matches!(solve_power(&paired_bad_n1), Err(StatsError::InvalidParameter { name: "sample_size", .. })));
        assert!(matches!(compute_sensitivity_table(&paired_bad_n1, &[0.05], &[0.80]), Err(StatsError::InvalidParameter { name: "sample_size", .. })));

        let paired_bad_n2 = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_sample_size(10.0)
            .with_sample_size_group2(bad_n)
            .with_effect(welch_effect(1.5, 1.0, 2.0));
        assert!(matches!(
            compute_sensitivity_table(&paired_bad_n2, &[0.05], &[0.80]),
            Err(StatsError::InvalidParameter { name: "sample_size_group2", .. })
        ));
    }

    // Exact boundary n1 = 2.0, n2 = 2.0 succeeds in fixed-n2 SampleSize and DetectableEffect.
    let fixed_n2_eq_2 = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_sample_size_group2(2.0)
            .with_effect(welch_effect(50.0, 1.0, 2.0)),
    )
    .unwrap();
    assert_eq!((fixed_n2_eq_2.n_per_group, fixed_n2_eq_2.n_group2, fixed_n2_eq_2.total_n), (2, Some(2), 4));

    let mde_2_2 = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::DetectableEffect)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_sample_size(2.0)
            .with_sample_size_group2(2.0)
            .with_effect(welch_effect(0.0, 1.0, 2.0)),
    )
    .unwrap();
    assert_close(mde_2_2.achieved_power, 0.80, 1e-8, "Welch MDE at boundary (2, 2)");
}

#[test]
fn welch_exact_power_allocation_ratio_below_one_consistency() {
    // 1. Allocation ratio k < 1: n2_cont = k * n1_cont >= 2.0 and min_curve_integer_n aligns.
    let k05_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_alpha(0.05)
        .with_target_power(0.80)
        .with_allocation_ratio(0.5)
        .with_effect(welch_effect(50.0, 1.0, 2.0));
    let k05_res = solve_power(&k05_req).unwrap();
    assert_close(k05_res.continuous_n, 4.0, 1e-12, "Welch k=0.5 continuous_n");
    assert_eq!((k05_res.n_per_group, k05_res.n_group2, k05_res.total_n), (4, Some(2), 6));
    assert_close(k05_res.power_curve[0].n, 4.0, 1e-12, "Welch k=0.5 curve min n");
    assert_close(k05_res.power_curve[0].total_n, 6.0, 1e-12, "Welch k=0.5 curve min total_n");

    // n1 = 3.5 with k = 0.5 implies n2 = 1.75 < 2.0 -> rejected; n1 = 4.0 matches explicit (4, 2).
    assert!(matches!(
        solve_power(&k05_req.clone().with_target(PowerSolveTarget::Power).with_sample_size(3.5)),
        Err(StatsError::InvalidParameter { name: "sample_size", .. })
    ));
    let k05_p4 = solve_power(&k05_req.clone().with_target(PowerSolveTarget::Power).with_sample_size(4.0)).unwrap();
    let explicit_4_2 = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_alpha(0.05)
            .with_sample_size(4.0)
            .with_sample_size_group2(2.0)
            .with_effect(welch_effect(50.0, 1.0, 2.0)),
    )
    .unwrap();
    assert_close(k05_p4.achieved_power, explicit_4_2.achieved_power, 1e-12, "Welch k=0.5 n1=4 matches (4, 2)");

    // Curve for k = 0.5 rejects n_max = 3 (< min_curve_integer_n = 4) and starts at 4 for n_min = 2.
    assert!(matches!(compute_power_curve(&k05_req, 2, 3, 5), Err(StatsError::InvalidParameter { name: "n_max", .. })));
    let k05_curve = compute_power_curve(&k05_req, 2, 10, 10).unwrap();
    assert_close(k05_curve[0].n, 4.0, 1e-12, "Welch k=0.5 direct curve start");
    assert_close(k05_curve[0].total_n, 6.0, 1e-12, "Welch k=0.5 direct curve total_n");

    // 2. Non-dyadic k < 1 including IEEE-754 rounding edge cases (2/93, 2/161) and explicit (49, 2).
    for k in [0.3, 2.0 / 93.0, 2.0 / 161.0] {
        let req_k = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_alpha(0.05)
            .with_target_power(0.80)
            .with_allocation_ratio(k)
            .with_effect(welch_effect(50.0, 1.0, 2.0));
        let res_k = solve_power(&req_k).unwrap();
        assert!(res_k.continuous_n >= 2.0 && res_k.continuous_n * k >= 2.0, "k={k}: continuous_n={}", res_k.continuous_n);
        assert!(res_k.n_group2.unwrap() >= 2 && res_k.achieved_power >= 0.80);
        assert!(res_k.power_curve[0].n * k >= 2.0, "k={k}: curve start={}", res_k.power_curve[0].n);
    }

    let explicit_49_2 = solve_power(
        &PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::Power)
            .with_alpha(0.05)
            .with_sample_size(49.0)
            .with_sample_size_group2(2.0)
            .with_effect(welch_effect(1.5, 1.0, 2.0)),
    )
    .unwrap();
    assert_eq!((explicit_49_2.n_per_group, explicit_49_2.n_group2, explicit_49_2.total_n), (49, Some(2), 51));
    assert!(explicit_49_2.achieved_power.is_finite() && (0.0..=1.0).contains(&explicit_49_2.achieved_power));

    // 3. Moderate k = 0.5 Welch SampleSize -> Power round-trip.
    let mod_k05 = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        .with_alpha(0.05)
        .with_target_power(0.80)
        .with_allocation_ratio(0.5)
        .with_effect(welch_effect(1.5, 1.0, 3.0));
    let sol_n = solve_power(&mod_k05).unwrap();
    assert!(sol_n.continuous_n >= 4.0 && sol_n.continuous_n * 0.5 >= 2.0);
    assert_close(sol_n.power_at_continuous_n, 0.80, 1e-6, "Welch k=0.5 moderate power_at_continuous_n");
    assert!(sol_n.achieved_power >= 0.80);
    let sol_p = solve_power(&mod_k05.clone().with_target(PowerSolveTarget::Power).with_sample_size(sol_n.continuous_n)).unwrap();
    assert_close(sol_p.power_at_continuous_n, 0.80, 1e-6, "Welch k=0.5 power roundtrip");
}

#[test]
fn compute_power_curve_rejects_hostile_point_counts_and_n_max() {
    let unpaired = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80);
    let one_sample = PowerAnalysisRequest::one_sample_t(0.5, 0.05, 0.80);

    // Hostile num_points > MAX_POWER_CURVE_POINTS rejected without panic or OOM.
    for bad_points in [MAX_POWER_CURVE_POINTS + 1, usize::MAX / 2, usize::MAX] {
        assert!(
            matches!(compute_power_curve(&unpaired, 5, 100, bad_points), Err(StatsError::InvalidParameter { name: "num_points", .. })),
            "expected num_points rejection for {bad_points}"
        );
    }

    // Exact MAX_POWER_CURVE_POINTS cap accepted (and small span stays compact).
    let at_cap = compute_power_curve(&unpaired, 5, 10, MAX_POWER_CURVE_POINTS).unwrap();
    assert_eq!(at_cap.len(), 6);
    assert_close(at_cap[0].n, 5.0, 1e-12, "at_cap start");
    assert_close(at_cap[5].n, 10.0, 1e-12, "at_cap end");

    // Zero points returns empty curve cleanly when bounds are valid.
    assert!(compute_power_curve(&unpaired, 5, 100, 0).unwrap().is_empty());

    // Hostile n_max exceeding MAX_CONTINUOUS_N (1e12) or below lo rejected across single- and two-arm families.
    for req in [&unpaired, &one_sample] {
        if let Ok(over_cap) = usize::try_from(1_000_000_000_001_u64) {
            assert!(matches!(compute_power_curve(req, 5, over_cap, 10), Err(StatsError::InvalidParameter { name: "n_max", .. })));
            assert!(matches!(compute_power_curve(req, 5, usize::MAX, 10), Err(StatsError::InvalidParameter { name: "n_max", .. })));
            assert!(matches!(compute_power_curve(req, usize::MAX, usize::MAX, 10), Err(StatsError::InvalidParameter { name: "n_max", .. })));
        }
        assert!(matches!(compute_power_curve(req, 100, 10, 10), Err(StatsError::InvalidParameter { name: "n_max", .. })));
    }
}

#[test]
fn planned_power_labels_and_planning_only_note_replace_achieved_power() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, PowerAnalysisSpec, PowerEffectSpec as DocPowerEffectSpec, SheetId,
        TableArchetype,
    };
    use curvebook_stats_power::power::{POWER_PLANNING_ONLY_NOTE, run_power_analysis};

    // 1. Equal two-group design -> "Power at n = ..."
    let eq = solve_power(&PowerAnalysisRequest::unpaired_t(0.8, 0.05, 0.80)).unwrap();
    assert_eq!(eq.planned_power_label(), format!("Power at n = {}", eq.n_per_group));
    assert!(eq.notes.iter().any(|n| n.contains("For study planning only") && n.contains("confidence intervals or equivalence tests")));

    // 2. Unequal two-group design -> "Power at n₁ = ..., n₂ = ..."
    let uneq = solve_power(&PowerAnalysisRequest::unpaired_t(0.8, 0.05, 0.80).with_allocation_ratio(2.0)).unwrap();
    let n2 = uneq.n_group2.expect("two-group n2");
    assert_ne!(uneq.n_per_group, n2);
    assert_eq!(uneq.planned_power_label(), format!("Power at n\u{2081} = {}, n\u{2082} = {n2}", uneq.n_per_group));

    // 3. Single-sample / total-N design -> "Power at N = ..."
    let one = solve_power(&PowerAnalysisRequest::one_sample_t(0.5, 0.05, 0.80)).unwrap();
    assert_eq!(one.planned_power_label(), format!("Power at N = {}", one.total_n));

    // 4. ResultSheet summary row uses "Power at n = ...", never "Achieved power", and checklist includes planning-only note.
    let ds =
        DataSheet::new(SheetId::new("ds-pow"), "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap()))
            .unwrap();
    let doc_spec = PowerAnalysisSpec { effect: DocPowerEffectSpec::Standardized(0.8), ..Default::default() };
    let analysis_spec = AnalysisSpec::new("res-pow", "ds-pow", AnalysisKind::PowerAnalysis(doc_spec.clone())).unwrap();
    let sheet = run_power_analysis(&ds, &analysis_spec, &doc_spec).unwrap();
    let summary_tab = sheet.tabs.iter().find(|t| t.id == "power-summary").expect("power-summary tab");
    assert!(
        !summary_tab.row_labels.iter().any(|l| l.eq_ignore_ascii_case("achieved power")),
        "ResultSheet must not use 'Achieved power' label: {:?}",
        summary_tab.row_labels
    );
    assert!(
        summary_tab.row_labels.iter().any(|l| l.starts_with("Power at n = ")),
        "ResultSheet must label planned power as 'Power at n = ...': {:?}",
        summary_tab.row_labels
    );
    assert!(
        sheet.checklist.iter().any(|item| item.explanation.contains(POWER_PLANNING_ONLY_NOTE)),
        "ResultSheet checklist must include planning-only note"
    );
}

#[test]
fn power_scale_invariance_max_n_bracket_and_adaptive_checklist_formatting() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, PowerAnalysisSpec, PowerEffectSpec as DocPowerEffectSpec,
        PowerSolveTarget as DocSolveTarget, PowerTailMode as DocTailMode, SheetId, TableArchetype,
    };
    use curvebook_stats_power::DesignAnalysisOutcome;
    use curvebook_stats_power::power::{cohens_f_from_means, run_power_analysis};

    // 1. Scale invariance across 1e-200 .. 1e200 for all 6 stats-power sites.
    let expected_f = (2.0_f64 / 3.0).sqrt();
    let base_welch_n = solve_power(&PowerAnalysisRequest {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.5, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: None },
        alpha: 0.05,
        target_power: Some(0.80),
        ..PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
    })
    .unwrap();
    let base_welch_mde = solve_power(&PowerAnalysisRequest {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::DetectableEffect,
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: None },
        sample_size: Some(25.0),
        alpha: 0.05,
        target_power: Some(0.80),
        ..PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
    })
    .unwrap();
    let base_paired = solve_power(&PowerAnalysisRequest {
        family: PowerTestFamily::TwoSamplePairedT,
        solve_target: PowerSolveTarget::SampleSize,
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.5, sd: 1.0, sd_group2: Some(1.5), within_pair_correlation: Some(0.5) },
        alpha: 0.05,
        target_power: Some(0.80),
        ..PowerAnalysisRequest::new(PowerTestFamily::TwoSamplePairedT)
    })
    .unwrap();
    let base_retro = solve_power(&PowerAnalysisRequest {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::Power,
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.5, sd: 1.0, sd_group2: Some(2.0), within_pair_correlation: None },
        sample_size: Some(20.0),
        alpha: 0.05,
        assumed_true_effect: Some(0.5),
        ..PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
    })
    .unwrap();
    let DesignAnalysisOutcome::Computed(base_da) = base_retro.design_analysis.as_ref().unwrap() else {
        panic!("expected computed Welch design analysis");
    };
    let base_pt = base_da.single.unwrap();

    for scale in [1e-200_f64, 1e-160, 1e160, 1e200] {
        // cohens_f_from_means
        let f_scaled = cohens_f_from_means(&[0.0, scale, 2.0 * scale], scale).unwrap();
        assert_close(f_scaled, expected_f, 1e-12, "scale-invariant Cohen's f");

        // Welch SampleSize (resolve_unpaired_t_effect)
        let w_n = solve_power(&PowerAnalysisRequest {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.5 * scale, sd: scale, sd_group2: Some(2.0 * scale), within_pair_correlation: None },
            alpha: 0.05,
            target_power: Some(0.80),
            ..PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        })
        .unwrap();
        assert_eq!(w_n.n_per_group, base_welch_n.n_per_group);
        assert_close(w_n.effect_size, base_welch_n.effect_size, 1e-12, "scale-invariant Welch d");

        // Welch DetectableEffect (solve_welch_mean_diff + solve_detectable_effect)
        let w_mde = solve_power(&PowerAnalysisRequest {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::DetectableEffect,
            effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.0, sd: scale, sd_group2: Some(2.0 * scale), within_pair_correlation: None },
            sample_size: Some(25.0),
            alpha: 0.05,
            target_power: Some(0.80),
            ..PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        })
        .unwrap();
        assert_close(w_mde.effect_size, base_welch_mde.effect_size, 1e-10, "scale-invariant Welch MDE d");
        assert_close(w_mde.raw_effect_size.unwrap() / scale, base_welch_mde.raw_effect_size.unwrap(), 1e-10, "scale-invariant Welch MDE raw diff");

        // Paired t with unequal SDs + correlation (resolve_paired_t_effect)
        let p_res = solve_power(&PowerAnalysisRequest {
            family: PowerTestFamily::TwoSamplePairedT,
            solve_target: PowerSolveTarget::SampleSize,
            effect: PowerEffectSpec::MeanDiffAndSd {
                mean_diff: 0.5 * scale,
                sd: scale,
                sd_group2: Some(1.5 * scale),
                within_pair_correlation: Some(0.5),
            },
            alpha: 0.05,
            target_power: Some(0.80),
            ..PowerAnalysisRequest::new(PowerTestFamily::TwoSamplePairedT)
        })
        .unwrap();
        assert_eq!(p_res.n_per_group, base_paired.n_per_group);
        assert_close(p_res.effect_size, base_paired.effect_size, 1e-12, "scale-invariant paired dz");

        // Welch retrodesign (design_se_and_df)
        let r_res = solve_power(&PowerAnalysisRequest {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::Power,
            effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 0.5 * scale, sd: scale, sd_group2: Some(2.0 * scale), within_pair_correlation: None },
            sample_size: Some(20.0),
            alpha: 0.05,
            assumed_true_effect: Some(0.5 * scale),
            ..PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
        })
        .unwrap();
        let DesignAnalysisOutcome::Computed(da) = r_res.design_analysis.as_ref().unwrap() else {
            panic!("expected computed Welch design analysis at scale {scale:e}");
        };
        let pt = da.single.unwrap();
        assert_close(pt.standard_error / scale, base_pt.standard_error, 1e-12, "scale-invariant Welch retrodesign SE");
        assert_close(pt.power, base_pt.power, 1e-12, "scale-invariant Welch retrodesign power");
        assert_close(pt.exaggeration.unwrap(), base_pt.exaggeration.unwrap(), 1e-10, "scale-invariant Welch retrodesign Type M");
    }

    // 2. MAX_CONTINUOUS_N enforcement: > 1e12 returns NotConverged (not InvalidParameter("n_max")),
    //    while valid roots in (0.5e12, 1e12] succeed cleanly.
    let too_small_d = PowerAnalysisRequest::unpaired_t(1e-6, 0.05, 0.80);
    assert!(matches!(solve_power(&too_small_d), Err(StatsError::NotConverged { algorithm: "solve_continuous_n" })));

    let near_cap = PowerAnalysisRequest::unpaired_t(4.7e-6, 0.05, 0.80);
    let near_cap_res = solve_power(&near_cap).expect("valid root in (0.5e12, 1e12] must converge");
    assert!(near_cap_res.n_per_group > 500_000_000_000 && near_cap_res.n_per_group <= 1_000_000_000_000);
    assert!(near_cap_res.achieved_power >= 0.80 - 1e-9);

    // 3. Adaptive formatting for small allocation ratio (n2/n1) and extreme achieved power in checklist.
    let small_alloc = solve_power(&PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_allocation_ratio(1e-5)).unwrap();
    assert!(
        small_alloc.notes.iter().any(|n| n.contains("n2/n1 = 1e-5") && !n.contains("n2/n1 = 0.000")),
        "small allocation ratio must not collapse to 0.000: {:?}",
        small_alloc.notes
    );

    let ds = DataSheet::new(
        SheetId::new("ds-pow-fmt"),
        "Data",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap()),
    )
    .unwrap();
    let high_spec = PowerAnalysisSpec {
        solve_target: DocSolveTarget::Power,
        effect: DocPowerEffectSpec::Standardized(10.0),
        sample_size: Some(50.0),
        ..Default::default()
    };
    let high_sheet =
        run_power_analysis(&ds, &AnalysisSpec::new("res-hi", "ds-pow-fmt", AnalysisKind::PowerAnalysis(high_spec.clone())).unwrap(), &high_spec)
            .unwrap();
    let hi_metric =
        high_sheet.checklist.iter().find(|c| c.assumption == "Power & sample-size calculation").unwrap().diagnostic_metric.as_deref().unwrap_or("");
    assert!(hi_metric.contains("power > 0.9999") && !hi_metric.contains("power = 1.0000"), "extreme high power checklist: {hi_metric}");

    let low_spec = PowerAnalysisSpec {
        solve_target: DocSolveTarget::Power,
        tail_mode: DocTailMode::OneSided(curvebook_doc::PowerOneSidedDirection::Greater),
        effect: DocPowerEffectSpec::Standardized(-2.0),
        sample_size: Some(50.0),
        ..Default::default()
    };
    let low_sheet =
        run_power_analysis(&ds, &AnalysisSpec::new("res-lo", "ds-pow-fmt", AnalysisKind::PowerAnalysis(low_spec.clone())).unwrap(), &low_spec)
            .unwrap();
    let lo_metric =
        low_sheet.checklist.iter().find(|c| c.assumption == "Power & sample-size calculation").unwrap().diagnostic_metric.as_deref().unwrap_or("");
    assert!(lo_metric.contains("power < 0.0001") && !lo_metric.contains("power = 0.0000"), "extreme low power checklist: {lo_metric}");
}

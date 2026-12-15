//! Power & sample-size analysis (MDE, allocation bounds, chi-square caps) and ROC / DeLong tests.

use crate::common::{assert_close, col_sheet, run_kind, scalar};
use curvebook_doc::{AnalysisKind, ChecklistStatus, PowerAnalysisSpec, RocCiMethod, RocSpec};
use curvebook_math::{ConfidenceLevel, MathError};
use curvebook_stats::StatsError;
use curvebook_stats::power::{
    CorrelationPowerMethod, MAX_POWER_CURVE_POINTS, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily,
    TailMode, TwoProportionsMethod, compute_power_curve, compute_sensitivity_table, solve_power,
};
use curvebook_stats::roc::{compare_roc_delong_paired, roc_curve_analysis};
use std::f64::consts::PI;

#[test]
fn audit_38_roc_single_subject_separation_and_paired_delong() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let c10: Vec<f64> = (1..=10).map(f64::from).collect();
    assert!(matches!(
        roc_curve_analysis(&c10, &[9.5], RocCiMethod::DeLong, conf),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));
    assert!(matches!(
        roc_curve_analysis(&[9.5], &c10, RocCiMethod::DeLong, conf),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));
    let roc_sh = col_sheet("roc1", &[("Ctrl", &c10), ("Case", &[9.5])]);
    assert!(matches!(
        run_kind(&roc_sh, AnalysisKind::RocCurve(RocSpec::default())),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));

    let hm = roc_curve_analysis(&c10, &[9.5], RocCiMethod::HanleyMcNeil, conf).unwrap();
    assert_close(hm.auc, 0.9, 1e-12, "HM single-case AUC");
    assert_close(hm.p_value_vs_05, 4.0 / 11.0, 1e-12, "HM exact MW P");
    assert!(hm.se > 0.2 && hm.ci.0 < 0.5 && hm.ci.1 > 0.5);
    assert!(roc_curve_analysis(&[10.0], &c10, RocCiMethod::HanleyMcNeil, conf).unwrap().p_value_vs_05 >= 0.05);
    // With n0 = 100 and 1 case, Hanley-McNeil delegates to exact Mann-Whitney U (uniform over
    // 101 ranks: 4/101 at rank 100, 8/101 >= 0.05 at rank 98) rather than invalid Wald Z (~3.7e-12 / ~8.6e-5).
    let c100: Vec<f64> = (1..=100).map(f64::from).collect();
    assert_close(
        roc_curve_analysis(&c100, &[99.5], RocCiMethod::HanleyMcNeil, conf).unwrap().p_value_vs_05,
        4.0 / 101.0,
        1e-12,
        "HM exact MW P (n0=100, n1=1, rank 100)",
    );
    let hm_100_98 = roc_curve_analysis(&c100, &[97.5], RocCiMethod::HanleyMcNeil, conf).unwrap();
    assert_close(hm_100_98.p_value_vs_05, 8.0 / 101.0, 1e-12, "HM exact MW P (n0=100, n1=1, rank 98)");
    assert!(hm_100_98.p_value_vs_05 >= 0.05);
    let hm_out = run_kind(&roc_sh, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None })).unwrap();
    assert!(scalar(&hm_out, "P value (vs. 0.5)") >= 0.05);
    assert!(hm_out.checklist.iter().any(|c| c.assumption == "ROC small-sample inference" && c.status == ChecklistStatus::Warn));

    // Perfect, reverse, and all-tied separation (R1-S02-03).
    let (ctrl, case) = ([1.0, 2.0, 3.0, 4.0, 5.0], [10.0, 20.0, 30.0, 40.0, 50.0]);
    for method in [RocCiMethod::DeLong, RocCiMethod::HanleyMcNeil] {
        let sep = roc_curve_analysis(&ctrl, &case, method, conf).unwrap();
        assert_close(sep.auc, 1.0, 1e-12, "sep AUC");
        assert_close(sep.p_value_vs_05, 2.0 / 252.0, 1e-12, "sep MW P");
        assert!(sep.ci.0 > 0.3 && sep.ci.0 < 1.0 && sep.ci.1 <= 1.0);
        let rev = roc_curve_analysis(&case, &ctrl, method, conf).unwrap();
        assert_close(rev.auc, 0.0, 1e-12, "rev AUC");
        assert_close(rev.p_value_vs_05, 2.0 / 252.0, 1e-12, "rev MW P");
        assert!(rev.ci.0 >= 0.0 && rev.ci.1 > 0.0 && rev.ci.1 < 0.7);
    }
    let tied = roc_curve_analysis(&[5.0; 5], &[5.0; 5], RocCiMethod::DeLong, conf).unwrap();
    assert_close(tied.auc, 0.5, 1e-12, "tied AUC");
    assert_close(tied.p_value_vs_05, 1.0, 1e-12, "tied P");
    assert!(tied.ci.0 < 0.5 && tied.ci.1 > 0.5);

    // Paired DeLong v10/v01 validation (RV-35).
    let ra = roc_curve_analysis(&[1.0, 1.5, 2.0, 2.4, 3.0], &[2.2, 3.1, 3.8, 4.5, 5.2], RocCiMethod::DeLong, conf).unwrap();
    let rb = roc_curve_analysis(&[1.0, 1.5, 2.0, 2.4, 3.0], &[2.0, 2.9, 3.9, 4.1, 5.5], RocCiMethod::DeLong, conf).unwrap();
    assert!(compare_roc_delong_paired(&ra, &rb).is_ok());
    let mut bad = rb.clone();
    bad.delong_v10.pop();
    assert!(matches!(compare_roc_delong_paired(&ra, &bad), Err(StatsError::DimensionMismatch { expected: 5, actual: 4 })));
    let mut bad2 = ra.clone();
    bad2.delong_v01.pop();
    assert!(matches!(compare_roc_delong_paired(&bad2, &rb), Err(StatsError::DimensionMismatch { expected: 5, actual: 4 })));
    let mut bad3 = rb.clone();
    bad3.delong_v01.push(0.5);
    assert!(matches!(compare_roc_delong_paired(&ra, &bad3), Err(StatsError::DimensionMismatch { expected: 5, actual: 6 })));
    let mut bad4 = rb;
    bad4.delong_v10[2] = f64::NAN;
    assert!(matches!(compare_roc_delong_paired(&ra, &bad4), Err(StatsError::Math(MathError::DomainError { .. }))));
}

#[test]
fn roc_newcombe_degenerate_and_boundary_cases() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Empty groups return InsufficientSampleSize cleanly (no NaN or division by zero).
    assert!(matches!(
        roc_curve_analysis(&[], &[1.0, 2.0], RocCiMethod::Newcombe, conf),
        Err(StatsError::InsufficientSampleSize { required: 1, actual: 0, .. })
    ));
    assert!(matches!(
        roc_curve_analysis(&[1.0, 2.0], &[], RocCiMethod::Newcombe, conf),
        Err(StatsError::InsufficientSampleSize { required: 1, actual: 0, .. })
    ));
    assert!(matches!(
        roc_curve_analysis(&[], &[1.0, 2.0], RocCiMethod::HanleyMcNeil, conf),
        Err(StatsError::InsufficientSampleSize { required: 1, actual: 0, .. })
    ));
    assert!(matches!(
        roc_curve_analysis(&[], &[1.0, 2.0], RocCiMethod::DeLong, conf),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 0, .. })
    ));

    // 2. Non-finite inputs rejected.
    assert!(roc_curve_analysis(&[1.0, f64::NAN], &[2.0, 3.0], RocCiMethod::Newcombe, conf).is_err());
    assert!(roc_curve_analysis(&[1.0, 2.0], &[2.0, f64::INFINITY], RocCiMethod::Newcombe, conf).is_err());

    // 3. Single-subject groups (n0 == 1 or n1 == 1) are supported natively without Wilson fallback.
    let c10: Vec<f64> = (1..=10).map(f64::from).collect();
    let nc_1case = roc_curve_analysis(&c10, &[9.5], RocCiMethod::Newcombe, conf).unwrap();
    let hm_1case = roc_curve_analysis(&c10, &[9.5], RocCiMethod::HanleyMcNeil, conf).unwrap();
    assert_close(nc_1case.auc, 0.9, 1e-12, "Newcombe single-case AUC");
    assert_close(nc_1case.p_value_vs_05, 4.0 / 11.0, 1e-12, "Newcombe single-case exact MW P");
    assert!(nc_1case.ci.0 > 0.0 && nc_1case.ci.0 < nc_1case.auc && nc_1case.ci.1 > nc_1case.auc && nc_1case.ci.1 < 1.0);
    // Must differ from Hanley-McNeil's Wilson fallback on n_eff = 1.
    assert!((nc_1case.ci.0 - hm_1case.ci.0).abs() > 0.1, "Newcombe single-case must not fall back to Wilson");

    let nc_1ctrl = roc_curve_analysis(&[1.5], &c10, RocCiMethod::Newcombe, conf).unwrap();
    assert_close(nc_1ctrl.auc, 0.9, 1e-12, "Newcombe single-control AUC");
    assert_close(nc_1ctrl.ci.0, nc_1case.ci.0, 1e-12, "Newcombe symmetry in (n0, n1) lo");
    assert_close(nc_1ctrl.ci.1, nc_1case.ci.1, 1e-12, "Newcombe symmetry in (n0, n1) hi");

    let roc_sh = col_sheet("roc-nc-1", &[("Ctrl", &c10), ("Case", &[9.5])]);
    let nc_out = run_kind(&roc_sh, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::Newcombe, prespecified_cutpoint: None })).unwrap();
    assert!(
        nc_out
            .checklist
            .iter()
            .any(|c| c.assumption == "ROC small-sample inference" && c.status == ChecklistStatus::Warn && c.explanation.contains("Newcombe")),
        "expected Newcombe small-sample checklist warning"
    );

    // 4. Complete separation (AUC == 1.0) and reverse separation (AUC == 0.0) stay strictly inside [0, 1]
    //    via analytical factoring without Wilson fallback, and satisfy exact reflection symmetry.
    let (ctrl, case) = ([1.0, 2.0, 3.0, 4.0, 5.0], [10.0, 20.0, 30.0, 40.0, 50.0]);
    let sep = roc_curve_analysis(&ctrl, &case, RocCiMethod::Newcombe, conf).unwrap();
    let sep_hm = roc_curve_analysis(&ctrl, &case, RocCiMethod::HanleyMcNeil, conf).unwrap();
    let rev = roc_curve_analysis(&case, &ctrl, RocCiMethod::Newcombe, conf).unwrap();
    assert_close(sep.auc, 1.0, 1e-12, "sep AUC");
    assert_close(sep.ci.1, 1.0, 1e-12, "sep CI hi");
    assert!(sep.ci.0 > 0.0 && sep.ci.0 < 1.0);
    assert!((sep.ci.0 - sep_hm.ci.0).abs() > 0.05, "Newcombe AUC=1 must not use Wilson fallback");
    assert_close(rev.auc, 0.0, 1e-12, "rev AUC");
    assert_close(rev.ci.0, 0.0, 1e-12, "rev CI lo");
    assert_close(sep.ci.0 + rev.ci.1, 1.0, 1e-12, "Newcombe boundary reflection symmetry");

    // 5. Heavy ties and all-tied (AUC == 0.5).
    let tied = roc_curve_analysis(&[5.0; 5], &[5.0; 5], RocCiMethod::Newcombe, conf).unwrap();
    assert_close(tied.auc, 0.5, 1e-12, "all-tied AUC");
    assert_close(tied.p_value_vs_05, 1.0, 1e-12, "all-tied P");
    assert_close(tied.ci.0 + tied.ci.1, 1.0, 1e-12, "all-tied symmetric CI");
    assert!(tied.ci.0 > 0.0 && tied.ci.0 < 0.5 && tied.ci.1 > 0.5 && tied.ci.1 < 1.0);

    let heavy = roc_curve_analysis(&[1.0, 1.0, 1.0, 2.0, 2.0, 2.0], &[1.0, 2.0, 2.0, 2.0, 3.0, 3.0], RocCiMethod::Newcombe, conf).unwrap();
    assert_close(heavy.auc, 0.75, 1e-12, "heavy ties AUC");
    assert!(heavy.ci.0 > 0.0 && heavy.ci.0 < heavy.auc && heavy.ci.1 > heavy.auc && heavy.ci.1 < 1.0);
}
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
        include_str!("../oracles/scipy_statsmodels_oracles.json"),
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
        include_str!("../oracles/scipy_statsmodels_oracles.json"),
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

#[test]
fn cb004_cb005_roc_newcombe_score_pvalue_method_label_and_exact_singleton_mw() {
    use curvebook_doc::ResultCell;
    use curvebook_stats::roc::RocPValueMethod;

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. CB-004: Newcombe uses matching score test at null AUC = 0.5 and reports method explicitly.
    let controls: Vec<f64> = (0..=9).map(f64::from).collect();
    let cases = [10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 4.5, -1.0, -2.0];
    let nc = roc_curve_analysis(&controls, &cases, RocCiMethod::Newcombe, conf).unwrap();
    assert_close(nc.auc, 0.75, 1e-12, "CB-004 AUC");
    assert!(nc.ci.0 < 0.5 && nc.ci.1 > 0.5, "95% Newcombe score CI {:?} includes 0.5", nc.ci);
    let oracles = curvebook_testkit::oracle::CaseFile::from_json_str("power_and_roc.json", include_str!("../oracles/power_and_roc.json")).unwrap();
    oracles.assert_single("roc_newcombe_score_pvalue_null_05", nc.p_value_vs_05);
    assert!(nc.p_value_vs_05 >= 0.05, "score P must agree with 95% score CI containing 0.5");
    assert_eq!(nc.p_value_method, RocPValueMethod::NewcombeScoreTest);

    let dl = roc_curve_analysis(&controls, &cases, RocCiMethod::DeLong, conf).unwrap();
    let hm = roc_curve_analysis(&controls, &cases, RocCiMethod::HanleyMcNeil, conf).unwrap();
    assert_eq!(dl.p_value_method, RocPValueMethod::DeLongZTest);
    assert_eq!(hm.p_value_method, RocPValueMethod::HanleyMcNeilZTest);

    let sh = col_sheet("cb004-roc", &[("Controls", &controls), ("Cases", &cases)]);
    for (ci_method, expected_method) in [
        (RocCiMethod::DeLong, RocPValueMethod::DeLongZTest),
        (RocCiMethod::HanleyMcNeil, RocPValueMethod::HanleyMcNeilZTest),
        (RocCiMethod::Newcombe, RocPValueMethod::NewcombeScoreTest),
    ] {
        let rs = run_kind(&sh, AnalysisKind::RocCurve(RocSpec { ci_method, prespecified_cutpoint: None })).unwrap();
        let tab = crate::common::tab_by_id(&rs, "roc-summary");
        assert_eq!(tab.column_headers.last().map(String::as_str), Some("P-value method"));
        assert_eq!(tab.rows[0].last(), Some(&ResultCell::Text(String::from(expected_method.label()))));
        assert!(
            rs.checklist
                .iter()
                .any(|c| c.assumption == "ROC significance test"
                    && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains(expected_method.label())))
        );
    }

    // 2. CB-005: Exact O(N) singleton Mann-Whitney P for any N and arbitrary ties.
    let c250: Vec<f64> = (1..=250).map(f64::from).collect();
    for ci_method in [RocCiMethod::HanleyMcNeil, RocCiMethod::Newcombe] {
        let res_hi = roc_curve_analysis(&c250, &[251.0], ci_method, conf).unwrap();
        assert_close(res_hi.p_value_vs_05, 2.0 / 251.0, 1e-12, "CB-005 250 controls + 1 extreme case exact P");
        assert_eq!(res_hi.p_value_method, RocPValueMethod::ExactMannWhitneyRankTest);

        let res_lo = roc_curve_analysis(&[0.0], &c250, ci_method, conf).unwrap();
        assert_close(res_lo.p_value_vs_05, 2.0 / 251.0, 1e-12, "CB-005 1 extreme control + 250 cases exact P");
        assert_eq!(res_lo.p_value_method, RocPValueMethod::ExactMannWhitneyRankTest);
    }

    // Tied singleton cases: exact doubled-midrank verification.
    let tied_ctrl = [1.0, 2.0, 3.0, 4.0];
    let tied_res = roc_curve_analysis(&tied_ctrl, &[4.0], RocCiMethod::Newcombe, conf).unwrap();
    assert_close(tied_res.p_value_vs_05, 3.0 / 5.0, 1e-12, "CB-005 tied singleton [1,2,3,4] vs [4]");
    assert_eq!(tied_res.p_value_method, RocPValueMethod::ExactMannWhitneyRankTest);

    // Large N = 301 with ties: exact singleton P = (count of tied-or-more-extreme ranks) / 301.
    let mut c300_tied: Vec<f64> = (1..=295).map(f64::from).collect();
    c300_tied.extend(std::iter::repeat_n(300.0, 5));
    let res_301_tied = roc_curve_analysis(&c300_tied, &[300.0], RocCiMethod::HanleyMcNeil, conf).unwrap();
    // 6 observations at 300.0 (lt=295, gt=0 -> |d|=295); lower tail has {1, 2, 3, 4, 5, 6} (all with |lt - gt| >= 295?
    // Wait: for y=1..=6: |0-300|=300, |1-299|=298, |2-298|=296, |3-297|=294 < 295 -> 3 in lower + 6 at 300 = 9 / 301).
    assert_close(res_301_tied.p_value_vs_05, 9.0 / 301.0, 1e-12, "CB-005 N=301 tied singleton exact P");
    assert_eq!(res_301_tied.p_value_method, RocPValueMethod::ExactMannWhitneyRankTest);

    let all_tied_251 = roc_curve_analysis(&vec![7.0; 250], &[7.0], RocCiMethod::Newcombe, conf).unwrap();
    assert_close(all_tied_251.p_value_vs_05, 1.0, 1e-12, "CB-005 all-tied N=251 exact P");
}

#[test]
fn roc_newcombe_score_ci_pvalue_inversion_duality() {
    use curvebook_stats::roc::RocPValueMethod;

    // For n_controls >= 2 and n_cases >= 2, Newcombe (2006) score CI and Newcombe score test at
    // null AUC = 0.5 invert the exact same score variance V(theta):
    //   p_value_vs_05 < alpha  <=>  0.5 lies strictly outside (ci.0, ci.1).
    let conf_levels = [ConfidenceLevel::new(90.0).unwrap(), ConfidenceLevel::DEFAULT_95, ConfidenceLevel::new(99.0).unwrap()];

    let controls: Vec<f64> = (0..10).map(f64::from).collect();
    let case_sets: &[(&str, Vec<f64>)] = &[
        ("complete_sep_hi", (20..30).map(f64::from).collect()),
        ("complete_sep_lo", (-20..-10).map(f64::from).collect()),
        ("borderline_hi", vec![10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 4.5, -1.0, -2.0]),
        ("moderate_hi", vec![10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 4.5, -1.0]),
        ("borderline_lo", vec![-1.0, -2.0, -3.0, -4.0, -5.0, -6.0, -7.0, 4.5, 10.0, 11.0]),
        ("moderate_lo", vec![-1.0, -2.0, -3.0, -4.0, -5.0, -6.0, -7.0, -8.0, 4.5, 10.0]),
        ("null_half", controls.clone()),
        ("unbalanced_strong", vec![8.5, 9.5, 10.5, 11.5, 12.5, 13.5]),
        ("unbalanced_weak", vec![2.5, 4.5, 5.5, 6.5, 7.5, 8.5]),
    ];

    for (label, cases) in case_sets {
        for &c in &conf_levels {
            let alpha = c.alpha();
            let res = roc_curve_analysis(&controls, cases, RocCiMethod::Newcombe, c).unwrap();
            assert_eq!(res.p_value_method, RocPValueMethod::NewcombeScoreTest, "{label}: expected NewcombeScoreTest");
            curvebook_testkit::assert_ci_pvalue_duality(res.p_value_vs_05, res.ci, 0.5, alpha, &format!("{label} conf={}", c.percent()));
        }
    }
}

#[test]
fn roc_wilson_ci_and_mw_pvalue_fallback_recorded_on_result_sheet() {
    use curvebook_doc::ResultCell;

    let read_method_cells = |rs: &curvebook_doc::ResultSheet| -> (String, String, String) {
        let tab = crate::common::tab_by_id(rs, "roc-summary");
        let ci_idx = tab.column_headers.iter().position(|h| h == "CI method").expect("CI method column");
        let p_idx = tab.column_headers.iter().position(|h| h == "P-value method").expect("P-value method column");
        let ci_text = match &tab.rows[0][ci_idx] {
            ResultCell::Text(s) => s.clone(),
            other => panic!("expected Text in CI method column, got {other:?}"),
        };
        let p_text = match &tab.rows[0][p_idx] {
            ResultCell::Text(s) => s.clone(),
            other => panic!("expected Text in P-value method column, got {other:?}"),
        };
        let footnote = tab.footnotes.iter().find(|f| f.starts_with("CI estimator:")).cloned().expect("CI estimator footnote");
        (ci_text, p_text, footnote)
    };

    // 1. Single-observation Hanley-McNeil ROC -> Wilson score CI + Exact Mann-Whitney rank test.
    let sh_single_case = col_sheet("roc-hm-single-case", &[("Controls", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Cases", &[6.0])]);
    let rs_single_case =
        run_kind(&sh_single_case, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None })).unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_single_case);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Exact Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");
    assert!(foot.contains("Exact Mann-Whitney rank test"), "unexpected footnote: {foot}");

    let sh_single_ctrl = col_sheet("roc-hm-single-ctrl", &[("Controls", &[0.0]), ("Cases", &[1.0, 2.0, 3.0, 4.0, 5.0])]);
    let rs_single_ctrl =
        run_kind(&sh_single_ctrl, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None })).unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_single_ctrl);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Exact Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");

    // 2. Zero-SE complete-separation DeLong ROC (small N -> Exact Mann-Whitney rank test).
    let sh_sep_small = col_sheet("roc-dl-sep-small", &[("Controls", &[1.0, 2.0, 3.0, 4.0]), ("Cases", &[10.0, 11.0, 12.0, 13.0])]);
    let rs_sep_small =
        run_kind(&sh_sep_small, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None })).unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_sep_small);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Exact Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");
    assert!(foot.contains("Exact Mann-Whitney rank test"), "unexpected footnote: {foot}");

    // 3. Zero-SE complete-separation DeLong ROC (large N exceeding exact MW budget -> Asymptotic Mann-Whitney rank test).
    let ctrl_large: Vec<f64> = (0..150).map(f64::from).collect();
    let case_large: Vec<f64> = (1000..1150).map(f64::from).collect();
    let sh_sep_large = col_sheet("roc-dl-sep-large", &[("Controls", &ctrl_large), ("Cases", &case_large)]);
    let rs_sep_large =
        run_kind(&sh_sep_large, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None })).unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_sep_large);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Asymptotic Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");
    assert!(foot.contains("Asymptotic Mann-Whitney rank test"), "unexpected footnote: {foot}");

    // 4. Non-fallback ROC curves retain their configured CI estimator label in both column and footnote.
    let sh_normal = col_sheet("roc-normal", &[("Controls", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Cases", &[3.5, 4.5, 5.5, 6.5, 7.5])]);
    for (method, expected_ci, expected_p) in [
        (RocCiMethod::DeLong, "DeLong (1988)", "DeLong z-test"),
        (RocCiMethod::HanleyMcNeil, "Hanley-McNeil (1982)", "Hanley-McNeil z-test"),
        (RocCiMethod::Newcombe, "Newcombe (2006) score", "Newcombe score test at AUC = 0.5"),
    ] {
        let rs = run_kind(&sh_normal, AnalysisKind::RocCurve(RocSpec { ci_method: method, prespecified_cutpoint: None })).unwrap();
        let (ci_m, p_m, foot) = read_method_cells(&rs);
        assert_eq!(ci_m, expected_ci);
        assert_eq!(p_m, expected_p);
        assert!(foot.contains(&format!("CI estimator: {expected_ci};")), "unexpected footnote: {foot}");
    }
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
    use curvebook_stats::power::{POWER_PLANNING_ONLY_NOTE, run_power_analysis};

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
fn roc_prespecified_cutpoint_and_exploratory_youden_optimism_note() {
    use curvebook_doc::ChecklistStatus;
    use curvebook_stats::categorical::wilson_score_ci;
    use curvebook_stats::roc::{ROC_YOUDEN_OPTIMISM_MIN_N, evaluate_roc_prespecified_cutpoint};

    let controls = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let cases = [4.0, 6.0, 8.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0];

    // 1. Exact pre-specified cutpoint evaluation (value >= cutpoint is positive; exact tie counts as positive).
    let ev = evaluate_roc_prespecified_cutpoint(&controls, &cases, 8.0, ConfidenceLevel::default()).unwrap();
    assert_eq!((ev.tp, ev.fn_count, ev.tn, ev.fp), (8, 2, 7, 3));
    assert_close(ev.sensitivity, 0.8, 1e-12, "prespecified sensitivity");
    assert_close(ev.specificity, 0.7, 1e-12, "prespecified specificity");
    assert_close(ev.youden_j, 0.5, 1e-12, "prespecified youden j");
    let exp_sens_ci = wilson_score_ci(8, 10, ConfidenceLevel::default());
    let exp_spec_ci = wilson_score_ci(7, 10, ConfidenceLevel::default());
    assert_close(ev.sensitivity_ci.0, exp_sens_ci.0, 1e-12, "sens ci lo");
    assert_close(ev.sensitivity_ci.1, exp_sens_ci.1, 1e-12, "sens ci hi");
    assert_close(ev.specificity_ci.0, exp_spec_ci.0, 1e-12, "spec ci lo");
    assert_close(ev.specificity_ci.1, exp_spec_ci.1, 1e-12, "spec ci hi");

    // Boundary cutpoints and non-finite cutpoint rejection.
    let all_pos = evaluate_roc_prespecified_cutpoint(&controls, &cases, 0.0, ConfidenceLevel::default()).unwrap();
    assert_close(all_pos.sensitivity, 1.0, 1e-12, "all-pos sens");
    assert_close(all_pos.specificity, 0.0, 1e-12, "all-pos spec");
    let all_neg = evaluate_roc_prespecified_cutpoint(&controls, &cases, 100.0, ConfidenceLevel::default()).unwrap();
    assert_close(all_neg.sensitivity, 0.0, 1e-12, "all-neg sens");
    assert_close(all_neg.specificity, 1.0, 1e-12, "all-neg spec");
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            evaluate_roc_prespecified_cutpoint(&controls, &cases, bad, ConfidenceLevel::default()),
            Err(StatsError::InvalidParameter { name: "prespecified_cutpoint", .. })
        ));
    }

    // 2. ResultSheet surfaces confirmatory pre-specified tab, exploratory Youden labels, and Ewald (2006) optimism note at min(n) <= 50.
    let sh_small = col_sheet("roc-small", &[("Controls", &controls), ("Cases", &cases)]);
    let rs_small = run_kind(&sh_small, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: Some(8.0) })).unwrap();
    assert_close(rs_small.lookup_scalar("Pre-specified cutpoint", None).unwrap(), 8.0, 1e-12, "scalar cutpoint");
    assert_close(rs_small.lookup_scalar("Pre-specified sensitivity", None).unwrap(), 0.8, 1e-12, "scalar sens");
    assert_close(rs_small.lookup_scalar("Pre-specified specificity", None).unwrap(), 0.7, 1e-12, "scalar spec");

    let summary = crate::common::tab_by_id(&rs_small, "roc-summary");
    assert!(summary.column_headers.iter().any(|h| h == "Optimal cutoff (Youden J, exploratory)"));
    assert!(summary.footnotes.iter().any(|f| f.contains("exploratory / post-selection") && f.contains("Ewald 2006")));
    let pre_tab = crate::common::tab_by_id(&rs_small, "roc-prespecified-cutpoint");
    assert_eq!(pre_tab.rows.len(), 1);
    assert!(pre_tab.footnotes.iter().any(|f| f.contains("Wilson (1927)")));
    let opt_item = rs_small.checklist.iter().find(|c| c.assumption == "Youden J cutpoint (exploratory)").expect("exploratory checklist item");
    assert_eq!(opt_item.status, ChecklistStatus::Info);
    assert!(opt_item.explanation.contains("Ewald 2006"));

    // 3. When min(n_cases, n_controls) > 50 (e.g. 51 vs 51), Youden stays exploratory without the <= 50 optimism note.
    let big_ctrl: Vec<f64> = (0..=ROC_YOUDEN_OPTIMISM_MIN_N).map(|i| i as f64).collect();
    let big_case: Vec<f64> = (0..=ROC_YOUDEN_OPTIMISM_MIN_N).map(|i| (i + 20) as f64).collect();
    let sh_big = col_sheet("roc-big", &[("Controls", &big_ctrl), ("Cases", &big_case)]);
    let rs_big = run_kind(&sh_big, AnalysisKind::RocCurve(RocSpec::default())).unwrap();
    assert!(rs_big.tabs.iter().all(|t| t.id != "roc-prespecified-cutpoint"));
    let big_item = rs_big.checklist.iter().find(|c| c.assumption == "Youden J cutpoint (exploratory)").expect("big exploratory checklist item");
    assert_eq!(big_item.status, ChecklistStatus::Info);
    assert!(!big_item.explanation.contains("Ewald 2006"));
}

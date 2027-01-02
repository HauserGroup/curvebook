//! ROC curves, DeLong / Hanley–McNeil / Newcombe CIs, singleton Mann–Whitney P-values,
//! and pre-specified cutpoint tests (`curvebook_stats_categorical::roc`).

use crate::common::{assert_close, col_sheet, run_kind, scalar};
use curvebook_doc::{AnalysisKind, ChecklistStatus, RocCiMethod, RocSpec};
use curvebook_math::{ConfidenceLevel, MathError};
use curvebook_stats_categorical::StatsError;
use curvebook_stats_categorical::roc::{compare_roc_delong_paired, roc_curve_analysis};

#[test]
fn roc_single_subject_separation_and_paired_delong() {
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
    let hm_out = run_kind(
        &roc_sh,
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None, ..RocSpec::default() }),
    )
    .unwrap();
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
    let nc_out =
        run_kind(&roc_sh, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::Newcombe, prespecified_cutpoint: None, ..RocSpec::default() }))
            .unwrap();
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
fn roc_newcombe_score_pvalue_method_label_and_exact_singleton_mw() {
    use curvebook_doc::ResultCell;
    use curvebook_stats_categorical::roc::RocPValueMethod;

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Newcombe uses matching score test at null AUC = 0.5 and reports method explicitly.
    let controls: Vec<f64> = (0..=9).map(f64::from).collect();
    let cases = [10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 4.5, -1.0, -2.0];
    let nc = roc_curve_analysis(&controls, &cases, RocCiMethod::Newcombe, conf).unwrap();
    assert_close(nc.auc, 0.75, 1e-12, "CB-004 AUC");
    assert!(nc.ci.0 < 0.5 && nc.ci.1 > 0.5, "95% Newcombe score CI {:?} includes 0.5", nc.ci);
    let oracles =
        curvebook_testkit::oracle::CaseFile::from_json_str("power_and_roc.json", include_str!("../../../stats/tests/oracles/power_and_roc.json"))
            .unwrap();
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
        let rs = run_kind(&sh, AnalysisKind::RocCurve(RocSpec { ci_method, prespecified_cutpoint: None, ..RocSpec::default() })).unwrap();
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

    // 2. Exact O(N) singleton Mann-Whitney P for any N and arbitrary ties.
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
    assert_close(res_301_tied.p_value_vs_05, 9.0 / 301.0, 1e-12, "CB-005 N=301 tied singleton exact P");
    assert_eq!(res_301_tied.p_value_method, RocPValueMethod::ExactMannWhitneyRankTest);

    let all_tied_251 = roc_curve_analysis(&vec![7.0; 250], &[7.0], RocCiMethod::Newcombe, conf).unwrap();
    assert_close(all_tied_251.p_value_vs_05, 1.0, 1e-12, "CB-005 all-tied N=251 exact P");
}

#[test]
fn roc_newcombe_score_ci_pvalue_inversion_duality() {
    use curvebook_stats_categorical::roc::RocPValueMethod;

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
    let rs_single_case = run_kind(
        &sh_single_case,
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None, ..RocSpec::default() }),
    )
    .unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_single_case);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Exact Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");
    assert!(foot.contains("Exact Mann-Whitney rank test"), "unexpected footnote: {foot}");

    let sh_single_ctrl = col_sheet("roc-hm-single-ctrl", &[("Controls", &[0.0]), ("Cases", &[1.0, 2.0, 3.0, 4.0, 5.0])]);
    let rs_single_ctrl = run_kind(
        &sh_single_ctrl,
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None, ..RocSpec::default() }),
    )
    .unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_single_ctrl);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Exact Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");

    // 2. Zero-SE complete-separation DeLong ROC (small N -> Exact Mann-Whitney rank test).
    let sh_sep_small = col_sheet("roc-dl-sep-small", &[("Controls", &[1.0, 2.0, 3.0, 4.0]), ("Cases", &[10.0, 11.0, 12.0, 13.0])]);
    let rs_sep_small = run_kind(
        &sh_sep_small,
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    )
    .unwrap();
    let (ci_m, p_m, foot) = read_method_cells(&rs_sep_small);
    assert_eq!(ci_m, "Wilson score");
    assert_eq!(p_m, "Exact Mann-Whitney rank test");
    assert!(foot.contains("CI estimator: Wilson score;"), "unexpected footnote: {foot}");
    assert!(foot.contains("Exact Mann-Whitney rank test"), "unexpected footnote: {foot}");

    // 3. Zero-SE complete-separation DeLong ROC (large N exceeding exact MW budget -> Asymptotic Mann-Whitney rank test).
    let ctrl_large: Vec<f64> = (0..150).map(f64::from).collect();
    let case_large: Vec<f64> = (1000..1150).map(f64::from).collect();
    let sh_sep_large = col_sheet("roc-dl-sep-large", &[("Controls", &ctrl_large), ("Cases", &case_large)]);
    let rs_sep_large = run_kind(
        &sh_sep_large,
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    )
    .unwrap();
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
        let rs =
            run_kind(&sh_normal, AnalysisKind::RocCurve(RocSpec { ci_method: method, prespecified_cutpoint: None, ..RocSpec::default() })).unwrap();
        let (ci_m, p_m, foot) = read_method_cells(&rs);
        assert_eq!(ci_m, expected_ci);
        assert_eq!(p_m, expected_p);
        assert!(foot.contains(&format!("CI estimator: {expected_ci};")), "unexpected footnote: {foot}");
    }
}

#[test]
fn roc_prespecified_cutpoint_and_exploratory_youden_optimism_note() {
    use curvebook_doc::ChecklistStatus;
    use curvebook_stats_categorical::categorical::wilson_score_ci;
    use curvebook_stats_categorical::roc::{ROC_YOUDEN_OPTIMISM_MIN_N, evaluate_roc_prespecified_cutpoint};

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
    let rs_small = run_kind(
        &sh_small,
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: Some(8.0), ..RocSpec::default() }),
    )
    .unwrap();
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

#[test]
fn roc_accounting_excluded_cells_checklist_formatting_and_large_sentinel_cutoff() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, SheetId, TableArchetype};

    // 1. Observation accounting, excluded-cells checklist item, adaptive P-value & cutoff formatting.
    let n = 60;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, n + 2).unwrap();
    col.data_sets[0].title = String::from("Controls");
    col.data_sets[1].title = String::from("Cases");
    for i in 0..n {
        // Tiny nanomolar scale so hardcoded {:.4} would collapse cutoff to 0.0000, and clean separation so P < 1e-4.
        col.data_sets[0].cells[i][0] = Cell::number((i as f64) * 1e-8);
        col.data_sets[1].cells[i][0] = Cell::number(((i + 40) as f64) * 1e-8);
    }
    col.data_sets[0].cells[n][0] = Cell::excluded_number(999.0);
    col.data_sets[1].cells[n][0] = Cell::excluded_number(-999.0);
    col.data_sets[0].cells[n + 1][0] = Cell::text("missing");
    let ds = DataSheet::new(SheetId::new("roc-acc"), "ROC Accounting", TableArchetype::Column(col)).unwrap();
    let rs = run_kind(&ds, AnalysisKind::RocCurve(RocSpec::default())).unwrap();

    let acc = rs.observation_accounting.as_ref().expect("ROC must populate observation_accounting");
    assert_eq!(acc.analyzed, 2 * n);
    assert_eq!(acc.excluded_cells, 2);
    assert_eq!(acc.ignored_non_numeric_cells, 1);

    let excl_item = rs.checklist.iter().find(|c| c.assumption == "Excluded cells").expect("ROC excluded-cells checklist item");
    assert_eq!(excl_item.status, ChecklistStatus::Info);
    assert!(excl_item.diagnostic_metric.as_deref().unwrap_or("").contains("2 excluded"));

    let sig_item = rs.checklist.iter().find(|c| c.assumption == "ROC significance test").expect("ROC significance checklist item");
    let sig_metric = sig_item.diagnostic_metric.as_deref().unwrap_or("");
    assert!(sig_metric.contains("P < 0.0001"), "tiny ROC P must not collapse to 0.0000: {sig_metric}");
    assert!(!sig_metric.contains("0.0000"), "tiny ROC P must not render 0.0000: {sig_metric}");

    let cut_item = rs.checklist.iter().find(|c| c.assumption == "Youden J cutpoint (exploratory)").expect("ROC Youden checklist item");
    let cut_metric = cut_item.diagnostic_metric.as_deref().unwrap_or("");
    assert!(!cut_metric.contains("0.0000"), "small-scale ROC cutoff must not collapse to 0.0000: {cut_metric}");
    assert!(cut_metric.contains("e-"), "small-scale ROC cutoff should use adaptive scientific format: {cut_metric}");

    // 2. Sentinel cutoff strictly exceeds max_val even when |max_val| >= 2^53, and AUC/SE/CI/P are scale-invariant.
    let base_ctrl = [1.0, 2.0, 3.0, 4.0, 5.0];
    let base_case = [3.5, 4.5, 5.5, 6.5, 7.5];
    let base = roc_curve_analysis(&base_ctrl, &base_case, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    for scale in [1e-160_f64, 1e20, 1e160, 1e200] {
        let ctrl: Vec<f64> = base_ctrl.iter().map(|&v| v * scale).collect();
        let cases: Vec<f64> = base_case.iter().map(|&v| v * scale).collect();
        let res = roc_curve_analysis(&ctrl, &cases, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(res.points[0].cutoff.is_finite(), "sentinel cutoff must be finite at scale {scale:e}");
        assert!(
            res.points[0].cutoff > res.points[1].cutoff,
            "sentinel cutoff must strictly exceed max_val at scale {scale:e}: {} vs {}",
            res.points[0].cutoff,
            res.points[1].cutoff
        );
        assert_close(res.auc, base.auc, 1e-12, "scale-invariant AUC");
        assert_close(res.se, base.se, 1e-12, "scale-invariant DeLong SE");
        assert_close(res.p_value_vs_05, base.p_value_vs_05, 1e-12, "scale-invariant ROC P");
    }
    // f64::MAX fallback remains finite rather than overflowing to +inf.
    let max_res = roc_curve_analysis(&[1e307, 2e307], &[1e308, f64::MAX], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(max_res.points[0].cutoff.is_finite());
    assert_eq!(max_res.points[0].cutoff, f64::MAX);
}

#[test]
fn roc_ulp_jitter_constant_scores_reports_null_auc_and_unit_p() {
    let controls = [0.3_f64; 10];
    let cases = [0.1_f64 + 0.2_f64; 10];
    for method in [RocCiMethod::DeLong, RocCiMethod::HanleyMcNeil, RocCiMethod::Newcombe] {
        let res = roc_curve_analysis(&controls, &cases, method, ConfidenceLevel::DEFAULT_95).unwrap();
        assert_close(res.auc, 0.5, 1e-12, "1-ULP tied ROC AUC must be 0.5");
        assert_close(res.p_value_vs_05, 1.0, 1e-12, "1-ULP tied ROC P must be 1.0");
        assert!(res.ci.1 > res.ci.0 + 0.05, "{method:?} CI must not collapse to zero width: {:?}", res.ci);
    }
}

#[test]
fn roc_youden_j_and_hanley_mcneil_1982_table1_match_oracles() {
    use curvebook_testkit::oracle::CaseFile;

    let tool_oracles =
        CaseFile::from_json_str("clustering_kde_roc_oracles.json", include_str!("../../../stats/tests/oracles/clustering_kde_roc_oracles.json"))
            .unwrap();
    let pub_oracles =
        CaseFile::from_json_str("hanley_mcneil_1982_published.json", include_str!("../../../stats/tests/oracles/hanley_mcneil_1982_published.json"))
            .unwrap();

    // 1. Tied continuous data: SciPy `mannwhitneyu` AUC oracle + exact rational 2x2 Youden's J checks
    //    at unique optimal cutoff >= 5.0 (TP=7, FN=2, TN=6, FP=2).
    let c_cont = tool_oracles.case("roc_auc_tied_continuous_scipy").unwrap();
    let ctrl1 = c_cont.input_f64_vec(&tool_oracles.file, "controls").unwrap();
    let case1 = c_cont.input_f64_vec(&tool_oracles.file, "cases").unwrap();
    let res1 = roc_curve_analysis(&ctrl1, &case1, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    tool_oracles.assert_case("roc_auc_tied_continuous_scipy", &[("auc", res1.auc.into())]);
    let opt1 = &res1.optimal_cutoff;
    assert_close(opt1.cutoff, 5.0, 1e-12, "tied continuous optimal cutoff");
    assert_close(opt1.sensitivity, 7.0 / 9.0, 1e-12, "tied continuous sensitivity");
    assert_close(opt1.specificity, 6.0 / 8.0, 1e-12, "tied continuous specificity");
    assert_close(opt1.youden_j, 19.0 / 36.0, 1e-12, "tied continuous Youden J");
    assert_close(opt1.ppv, 7.0 / 9.0, 1e-12, "tied continuous PPV");
    assert_close(opt1.npv, 6.0 / 8.0, 1e-12, "tied continuous NPV");
    assert_close(opt1.likelihood_ratio_pos.expect("LR+"), 28.0 / 9.0, 1e-12, "tied continuous LR+");
    assert_close(opt1.likelihood_ratio_neg.expect("LR-"), 8.0 / 27.0, 1e-12, "tied continuous LR-");

    // 2. Hanley & McNeil (1982) Radiology 143(1):29-36, Table I (p. 30) & Table II (p. 31).
    let c_t12 = pub_oracles.case("hanley_mcneil_1982_table1_table2").unwrap();
    let normal_counts = c_t12.input_usize_vec(&pub_oracles.file, "normal_counts").unwrap();
    let abnormal_counts = c_t12.input_usize_vec(&pub_oracles.file, "abnormal_counts").unwrap();
    let mut ctrl_t1 = Vec::new();
    let mut case_t1 = Vec::new();
    for (idx, (&nc, &ac)) in normal_counts.iter().zip(abnormal_counts.iter()).enumerate() {
        let rating = (idx + 1) as f64;
        ctrl_t1.extend(std::iter::repeat_n(rating, nc));
        case_t1.extend(std::iter::repeat_n(rating, ac));
    }
    let res_hm = roc_curve_analysis(&ctrl_t1, &case_t1, RocCiMethod::HanleyMcNeil, ConfidenceLevel::DEFAULT_95).unwrap();
    let res_dl = roc_curve_analysis(&ctrl_t1, &case_t1, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_close(res_hm.auc, 2642.0 / 2958.0, 1e-12, "Table I exact AUC 2642/2958");
    assert_close(res_dl.auc, res_hm.auc, 1e-12, "DeLong and Hanley-McNeil AUC agree");
    pub_oracles.assert_case(
        "hanley_mcneil_1982_table1_table2",
        &[("auc", res_hm.auc.into()), ("se_hanley_mcneil", res_hm.se.into()), ("se_delong_vs_table2", res_dl.se.into())],
    );
    // Exact rational 2x2 operating-point check on Table I counts at cutoff >= 4 (TP=44, FN=7, TN=45, FP=13).
    let opt_t1 = &res_hm.optimal_cutoff;
    assert_close(opt_t1.cutoff, 4.0, 1e-12, "Table I optimal cutoff");
    assert_close(opt_t1.sensitivity, 44.0 / 51.0, 1e-12, "Table I sensitivity");
    assert_close(opt_t1.specificity, 45.0 / 58.0, 1e-12, "Table I specificity");
    assert_close(opt_t1.youden_j, 1889.0 / 2958.0, 1e-12, "Table I Youden J");
    assert_close(opt_t1.ppv, 44.0 / 57.0, 1e-12, "Table I PPV");
    assert_close(opt_t1.npv, 45.0 / 52.0, 1e-12, "Table I NPV");
    assert_close(opt_t1.likelihood_ratio_pos.expect("LR+"), 2552.0 / 663.0, 1e-12, "Table I LR+");
    assert_close(opt_t1.likelihood_ratio_neg.expect("LR-"), 406.0 / 2295.0, 1e-12, "Table I LR-");

    // Helper constructing tie-free (controls, cases) with exact concordant pair count U out of n0 * n1.
    let build_exact_u = |n0: usize, n1: usize, u_pairs: usize| -> (Vec<f64>, Vec<f64>) {
        let ctrls: Vec<f64> = (1..=n0).map(|i| i as f64).collect();
        let full = u_pairs / n0;
        let rem = u_pairs % n0;
        let mut cases = vec![(n0 + 1) as f64; full];
        if rem > 0 {
            cases.push((rem as f64) + 0.5);
        }
        cases.resize(n1, 0.0);
        (ctrls, cases)
    };

    // 3 & 4. Hanley & McNeil (1982) Section V (p. 33, col. 2): n=40 and n=60 at AUC=0.85.
    for case_id in ["hanley_mcneil_1982_sec5_n40", "hanley_mcneil_1982_sec5_n60"] {
        let c = pub_oracles.case(case_id).unwrap();
        let n0 = usize::try_from(c.input_i64(&pub_oracles.file, "n_controls").unwrap()).unwrap();
        let n1 = usize::try_from(c.input_i64(&pub_oracles.file, "n_cases").unwrap()).unwrap();
        let u = usize::try_from(c.input_i64(&pub_oracles.file, "concordant_pairs").unwrap()).unwrap();
        let (ctrls, cases) = build_exact_u(n0, n1, u);
        let res = roc_curve_analysis(&ctrls, &cases, RocCiMethod::HanleyMcNeil, ConfidenceLevel::DEFAULT_95).unwrap();
        pub_oracles.assert_case(case_id, &[("auc", res.auc.into()), ("se", res.se.into())]);
    }

    // 5. Hanley & McNeil (1982) Footnote 4 (p. 33) & p. 34 (col. 2): n_N=58, n_A=51, theta=0.905.
    let c_fn4 = pub_oracles.case("hanley_mcneil_1982_fn4_unequal_n").unwrap();
    let n0 = usize::try_from(c_fn4.input_i64(&pub_oracles.file, "n_controls").unwrap()).unwrap();
    let n1 = usize::try_from(c_fn4.input_i64(&pub_oracles.file, "n_cases").unwrap()).unwrap();
    let u = usize::try_from(c_fn4.input_i64(&pub_oracles.file, "concordant_pairs").unwrap()).unwrap();
    let (ctrls, cases) = build_exact_u(n0, n1, u);
    let res_fn4 = roc_curve_analysis(&ctrls, &cases, RocCiMethod::HanleyMcNeil, ConfidenceLevel::DEFAULT_95).unwrap();
    pub_oracles.assert_case(
        "hanley_mcneil_1982_fn4_unequal_n",
        &[("se", res_fn4.se.into()), ("ci_lo", res_fn4.ci.0.into()), ("ci_hi", res_fn4.ci.1.into())],
    );
}

#[test]
fn roc_fawcett_2006_and_youden_1950_match_published_oracles() {
    use curvebook_testkit::oracle::CaseFile;

    let oracles =
        CaseFile::from_json_str("roc_fawcett_youden_published.json", include_str!("../../../stats/tests/oracles/roc_fawcett_youden_published.json"))
            .unwrap();
    let f = &oracles.file;

    // 1. Fawcett (2006) Fig. 3: 20-instance continuous-score ROC curve & step trajectory.
    let c3 = oracles.case("fawcett_2006_fig3_20instance_curve").unwrap();
    let cases3 = c3.input_f64_vec(f, "cases").unwrap();
    let ctrls3 = c3.input_f64_vec(f, "controls").unwrap();
    let r3 = roc_curve_analysis(&ctrls3, &cases3, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    let opt3 = &r3.optimal_cutoff;
    let tp3 = opt3.sensitivity * (cases3.len() as f64);
    let tn3 = opt3.specificity * (ctrls3.len() as f64);
    let acc3 = (tp3 + tn3) / ((cases3.len() + ctrls3.len()) as f64);
    let traj_fpr3: Vec<f64> = r3.points.iter().map(|p| p.one_minus_specificity).collect();
    let traj_tpr3: Vec<f64> = r3.points.iter().map(|p| p.sensitivity).collect();
    oracles.assert_case(
        "fawcett_2006_fig3_20instance_curve",
        &[
            ("optimal_cutoff", opt3.cutoff.into()),
            ("fpr", opt3.one_minus_specificity.into()),
            ("specificity", opt3.specificity.into()),
            ("sensitivity", opt3.sensitivity.into()),
            ("youden_j", opt3.youden_j.into()),
            ("accuracy", acc3.into()),
            ("trajectory_fpr", traj_fpr3.into()),
            ("trajectory_tpr", traj_tpr3.into()),
        ],
    );

    // 2. Fawcett (2006) Fig. 4: perfect separation with tied top scores [0.99999, 0.99999].
    let c4 = oracles.case("fawcett_2006_fig4_perfect_separation_tied_top").unwrap();
    let cases4 = c4.input_f64_vec(f, "cases").unwrap();
    let ctrls4 = c4.input_f64_vec(f, "controls").unwrap();
    let r4 = roc_curve_analysis(&ctrls4, &cases4, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    let opt4 = &r4.optimal_cutoff;
    // Vertical rise (0,0) -> (0,1) -> (1,1): every point up to cutoff 0.99955 has FPR == 0,
    // and every point after has TPR == 1.
    let corner_idx = r4.points.iter().position(|p| (p.cutoff - 0.99955).abs() < 1e-12).expect("corner point");
    assert!(r4.points[..=corner_idx].iter().all(|p| p.one_minus_specificity == 0.0));
    assert!(r4.points[corner_idx..].iter().all(|p| p.sensitivity == 1.0));
    oracles.assert_case(
        "fawcett_2006_fig4_perfect_separation_tied_top",
        &[
            ("auc", r4.auc.into()),
            ("optimal_cutoff", opt4.cutoff.into()),
            ("sensitivity", opt4.sensitivity.into()),
            ("specificity", opt4.specificity.into()),
            ("youden_j", opt4.youden_j.into()),
            ("n_operating_points", (r4.points.len() as i64).into()),
        ],
    );

    // 3. Fawcett (2006) Fig. 6: tied-score diagonal rule (Algorithm 1).
    let c6 = oracles.case("fawcett_2006_fig6_tied_score_diagonal_rule").unwrap();
    let n_cases6 = usize::try_from(c6.input_i64(f, "n_cases").unwrap()).unwrap();
    let n_ctrls6 = usize::try_from(c6.input_i64(f, "n_controls").unwrap()).unwrap();
    let score6 = c6.input_f64(f, "tied_score").unwrap();
    let r6 = roc_curve_analysis(&vec![score6; n_ctrls6], &vec![score6; n_cases6], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
    let traj_fpr6: Vec<f64> = r6.points.iter().map(|p| p.one_minus_specificity).collect();
    let traj_tpr6: Vec<f64> = r6.points.iter().map(|p| p.sensitivity).collect();
    oracles.assert_case(
        "fawcett_2006_fig6_tied_score_diagonal_rule",
        &[
            ("auc", r6.auc.into()),
            ("n_operating_points", (r6.points.len() as i64).into()),
            ("trajectory_fpr", traj_fpr6.into()),
            ("trajectory_tpr", traj_tpr6.into()),
        ],
    );

    // Helper encoding binary diagnostic 2x2 table [TP, FN, FP, TN] as 1.0 positive / 0.0 negative
    // so cutoff t = 1.0 recovers the exact 2x2 operating point.
    let binary_youden_j = |counts: &[usize]| -> f64 {
        let [tp, fn_c, fp, tn] = [counts[0], counts[1], counts[2], counts[3]];
        let mut cases = vec![1.0; tp];
        cases.extend(std::iter::repeat_n(0.0, fn_c));
        let mut ctrls = vec![1.0; fp];
        ctrls.extend(std::iter::repeat_n(0.0, tn));
        let res = roc_curve_analysis(&ctrls, &cases, RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).unwrap();
        let pt_pos = res.points.iter().find(|p| p.cutoff == 1.0).expect("t = 1.0 operating point");
        assert_close(res.optimal_cutoff.youden_j, pt_pos.youden_j, 1e-12, "binary table optimal J matches t = 1.0");
        pt_pos.youden_j
    };

    // 4. Youden (1950) p. 34 Homburger clinical cancer tests.
    let c_homb = oracles.case("youden_1950_homburger_cancer_tests").unwrap();
    let orig_j = binary_youden_j(&c_homb.input_usize_vec(f, "original_counts").unwrap());
    let mod_j = binary_youden_j(&c_homb.input_usize_vec(f, "modified_counts").unwrap());
    oracles.assert_case("youden_1950_homburger_cancer_tests", &[("original_j", orig_j.into()), ("modified_j", mod_j.into())]);

    // 5. Youden (1950) p. 33 items 2-5 invariance fixtures.
    let c_inv = oracles.case("youden_1950_invariance_fixtures").unwrap();
    let worthless_j = binary_youden_j(&c_inv.input_usize_vec(f, "worthless").unwrap());
    let one_sided_j = binary_youden_j(&c_inv.input_usize_vec(f, "one_sided").unwrap());
    let prev_hi_j = binary_youden_j(&c_inv.input_usize_vec(f, "prevalence_high").unwrap());
    let prev_lo_j = binary_youden_j(&c_inv.input_usize_vec(f, "prevalence_low").unwrap());
    let scale_sm_j = binary_youden_j(&c_inv.input_usize_vec(f, "scale_small").unwrap());
    let scale_10_j = binary_youden_j(&c_inv.input_usize_vec(f, "scale_10x").unwrap());
    assert_close(prev_hi_j, prev_lo_j, 1e-12, "Youden J prevalence invariance");
    assert_close(scale_sm_j, scale_10_j, 1e-12, "Youden J scale invariance");
    oracles.assert_case(
        "youden_1950_invariance_fixtures",
        &[
            ("worthless_j", worthless_j.into()),
            ("one_sided_j", one_sided_j.into()),
            ("prevalence_high_j", prev_hi_j.into()),
            ("prevalence_low_j", prev_lo_j.into()),
            ("scale_small_j", scale_sm_j.into()),
            ("scale_10x_j", scale_10_j.into()),
        ],
    );
}

#[test]
fn roc_provenance_separates_apparent_external_missing_and_constant_scores() {
    use curvebook_stats_categorical::roc::{RocEvaluationProvenance, RocInferenceOmissionReason, roc_curve_analysis_with_provenance};

    let conf = ConfidenceLevel::DEFAULT_95;
    let controls = [0.12, 0.25, 0.31, 0.42, 0.55, 0.61];
    let cases = [0.35, 0.48, 0.66, 0.72, 0.84, 0.91];

    // 1. Identical non-degenerate scores under three distinct provenances:
    //    only ExternalIndependent yields DeLong SE, CI, and AUC=0.5 P-value.
    let ext = roc_curve_analysis_with_provenance(&controls, &cases, RocCiMethod::DeLong, conf, RocEvaluationProvenance::ExternalIndependent).unwrap();
    let app = roc_curve_analysis_with_provenance(&controls, &cases, RocCiMethod::DeLong, conf, RocEvaluationProvenance::ApparentInSample).unwrap();
    let unk = roc_curve_analysis_with_provenance(&controls, &cases, RocCiMethod::DeLong, conf, RocEvaluationProvenance::Unspecified).unwrap();
    let legacy = roc_curve_analysis(&controls, &cases, RocCiMethod::DeLong, conf).unwrap();

    assert_close(ext.auc, legacy.auc, 1e-12, "external AUC matches legacy");
    assert_close(app.auc, ext.auc, 1e-12, "apparent AUC matches external on identical scores");
    assert_close(unk.auc, ext.auc, 1e-12, "unspecified AUC matches external on identical scores");
    assert_eq!(app.points, ext.points);
    assert_eq!(unk.points, ext.points);

    assert_eq!(ext.inference_omission, None);
    assert_close(ext.se.expect("external SE"), legacy.se, 1e-12, "external SE");
    assert_eq!(ext.ci, Some(legacy.ci));
    assert_close(ext.p_value_vs_05.expect("external P"), legacy.p_value_vs_05, 1e-12, "external P");
    assert_eq!(ext.p_value_method, Some(legacy.p_value_method));

    for (label, rep, expected_reason) in [
        ("apparent", &app, RocInferenceOmissionReason::ApparentInSampleOptimism),
        ("unspecified", &unk, RocInferenceOmissionReason::MissingProvenance),
    ] {
        assert_eq!(rep.se, None, "{label} must omit SE");
        assert_eq!(rep.ci, None, "{label} must omit CI");
        assert_eq!(rep.p_value_vs_05, None, "{label} must omit P-value");
        assert_eq!(rep.p_value_method, None, "{label} must omit P-value method");
        assert_eq!(rep.inference_omission, Some(expected_reason));
    }

    // 2. Constant predictions (exact and 1-ULP tied) omit SE/CI/P with ConstantPredictions across ALL provenances & methods (no Wilson fallback).
    for prov in [RocEvaluationProvenance::ExternalIndependent, RocEvaluationProvenance::ApparentInSample, RocEvaluationProvenance::Unspecified] {
        for method in [RocCiMethod::DeLong, RocCiMethod::HanleyMcNeil, RocCiMethod::Newcombe] {
            let c_rep = roc_curve_analysis_with_provenance(&[0.3; 8], &[0.1_f64 + 0.2_f64; 8], method, conf, prov).unwrap();
            assert_close(c_rep.auc, 0.5, 1e-12, "constant predictions AUC == 0.5");
            assert_eq!(c_rep.se, None);
            assert_eq!(c_rep.ci, None);
            assert_eq!(c_rep.p_value_vs_05, None);
            assert_eq!(c_rep.inference_omission, Some(RocInferenceOmissionReason::ConstantPredictions));
        }
    }

    // 3. External DeLong perfect separation and singleton groups omit SE/CI/P cleanly with typed SP10.3 reasons.
    let sep = roc_curve_analysis_with_provenance(
        &[1.0, 2.0, 3.0],
        &[10.0, 11.0, 12.0],
        RocCiMethod::DeLong,
        conf,
        RocEvaluationProvenance::ExternalIndependent,
    )
    .unwrap();
    assert_close(sep.auc, 1.0, 1e-12, "perfect sep AUC");
    assert_eq!((sep.se, sep.ci, sep.p_value_vs_05), (None, None, None));
    assert_eq!(sep.inference_omission, Some(RocInferenceOmissionReason::PerfectSeparation));

    let single =
        roc_curve_analysis_with_provenance(&[1.0, 2.0, 3.0], &[2.5], RocCiMethod::DeLong, conf, RocEvaluationProvenance::ExternalIndependent)
            .unwrap();
    assert_eq!((single.se, single.ci, single.p_value_vs_05), (None, None, None));
    assert_eq!(single.inference_omission, Some(RocInferenceOmissionReason::InsufficientGroupSize));
}

#[test]
fn roc_prespecified_direction_reversal_ties_constant_and_apparent_scope() {
    use crate::common::tab_by_id;
    use curvebook_doc::{ChecklistStatus, CiBound, ResultCell, RocAbnormalDirection, RocEvaluationScope};
    let sh = col_sheet("roc-dir", &[("Controls", &[2.0, 4.0, 4.0, 6.0, 8.0]), ("Cases", &[1.0, 2.0, 4.0, 5.0, 7.0])]);
    let hi = run_kind(
        &sh,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: Some(4.0),
            abnormal_direction: RocAbnormalDirection::HigherIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        }),
    )
    .unwrap();
    let lo = run_kind(
        &sh,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: Some(4.0),
            abnormal_direction: RocAbnormalDirection::LowerIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        }),
    )
    .unwrap();
    let (auc_hi, auc_lo) = (scalar(&hi, "Area under ROC curve (AUC)"), scalar(&lo, "Area under ROC curve (AUC)"));
    assert!(auc_hi < 0.5, "higher-is-positive must NOT auto-flip when AUC < 0.5, got {auc_hi}");
    assert_close(auc_hi + auc_lo, 1.0, 1e-12, "direction symmetry AUC_hi + AUC_lo == 1");
    assert_close(scalar(&hi, "AUC Std. Error"), scalar(&lo, "AUC Std. Error"), 1e-12, "symmetric SE");
    assert_close(scalar(&hi, "P value (vs. 0.5)"), scalar(&lo, "P value (vs. 0.5)"), 1e-12, "symmetric P");
    assert!(hi.checklist.iter().any(|c| c.assumption == "ROC discrimination direction" && c.status == ChecklistStatus::Warn));
    let ci_hi = match &tab_by_id(&hi, "roc-summary").rows[0][2] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(l), upper: CiBound::Finite(u) } => (*l, *u),
        other => panic!("expected CI hi, got {other:?}"),
    };
    let ci_lo = match &tab_by_id(&lo, "roc-summary").rows[0][2] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(l), upper: CiBound::Finite(u) } => (*l, *u),
        other => panic!("expected CI lo, got {other:?}"),
    };
    assert_close(ci_hi.0 + ci_lo.1, 1.0, 1e-12, "CI lower/upper reflection");
    assert_close(ci_hi.1 + ci_lo.0, 1.0, 1e-12, "CI upper/lower reflection");
    assert_eq!(tab_by_id(&lo, "roc-prespecified-cutpoint").column_headers[0], "Cutpoint (<= positive)");

    let app = run_kind(
        &sh,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: None,
            abnormal_direction: RocAbnormalDirection::HigherIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ApparentInSample),
        }),
    )
    .unwrap();
    assert!(app.lookup_scalar("AUC Std. Error", None).is_none() && app.lookup_scalar("P value (vs. 0.5)", None).is_none());
    assert!(matches!(&tab_by_id(&app, "roc-summary").rows[0][2], ResultCell::Text(s) if s.contains("apparent in-sample ROC")));

    let sh_const = col_sheet("roc-const", &[("Controls", &[5.0; 6]), ("Cases", &[5.0; 6])]);
    let cst = run_kind(&sh_const, AnalysisKind::RocCurve(RocSpec::default())).unwrap();
    assert_close(scalar(&cst, "Area under ROC curve (AUC)"), 0.5, 1e-12, "constant AUC == 0.5");
    assert!(cst.lookup_scalar("AUC Std. Error", None).is_none() && cst.lookup_scalar("P value (vs. 0.5)", None).is_none());
    assert!(matches!(&tab_by_id(&cst, "roc-summary").rows[0][2], ResultCell::Text(s) if s.contains("constant predictions")));
}

#[test]
fn roc_apparent_scope_with_prespecified_cutpoint_withholds_wilson_ci_and_confirmatory_label() {
    use crate::common::tab_by_id;
    use curvebook_doc::{ResultCell, RocAbnormalDirection, RocEvaluationScope};

    // 1. Minimal F1 fixture: controls [1, 2], cases [3, 4], prespecified_cutpoint = 3, ApparentInSample.
    let sh_min = col_sheet("roc-f1-min", &[("Controls", &[1.0, 2.0]), ("Cases", &[3.0, 4.0])]);
    let rs_app = run_kind(
        &sh_min,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: Some(3.0),
            abnormal_direction: RocAbnormalDirection::HigherIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ApparentInSample),
        }),
    )
    .unwrap();

    // Main ROC summary suppresses inferential AUC SE/CI/P.
    assert_close(scalar(&rs_app, "Area under ROC curve (AUC)"), 1.0, 1e-12, "apparent AUC preserved");
    assert!(rs_app.lookup_scalar("AUC Std. Error", None).is_none());
    assert!(rs_app.lookup_scalar("P value (vs. 0.5)", None).is_none());
    assert_eq!(rs_app.p_value_method, None);

    // Pre-specified cutpoint tab keeps descriptive counts & point estimates, labels apparent,
    // never says "Confirmatory", and withholds Wilson CIs.
    assert_close(scalar(&rs_app, "Pre-specified cutpoint"), 3.0, 1e-12, "apparent cutpoint scalar");
    assert_close(scalar(&rs_app, "Pre-specified sensitivity"), 1.0, 1e-12, "apparent sensitivity scalar");
    assert_close(scalar(&rs_app, "Pre-specified specificity"), 1.0, 1e-12, "apparent specificity scalar");

    let pre_tab = tab_by_id(&rs_app, "roc-prespecified-cutpoint");
    assert!(pre_tab.title.to_ascii_lowercase().contains("apparent"), "title must label apparent: {}", pre_tab.title);
    assert!(!pre_tab.title.to_ascii_lowercase().contains("confirmatory"), "title must not say confirmatory: {}", pre_tab.title);
    assert_eq!(pre_tab.column_headers[1], "Sensitivity (apparent)");
    assert!(!pre_tab.column_headers[2].contains("Wilson"), "CI header must not claim Wilson when withheld: {}", pre_tab.column_headers[2]);
    assert_eq!(pre_tab.column_headers[3], "Specificity (apparent)");
    assert!(!pre_tab.column_headers[4].contains("Wilson"), "CI header must not claim Wilson when withheld: {}", pre_tab.column_headers[4]);
    assert_eq!(pre_tab.column_headers[5], "Youden J (apparent)");

    let row = &pre_tab.rows[0];
    assert!(matches!(&row[0], ResultCell::Number { value: v, .. } if (*v - 3.0).abs() < 1e-12));
    assert!(matches!(&row[1], ResultCell::Number { value: v, .. } if (*v - 1.0).abs() < 1e-12));
    assert!(
        matches!(&row[2], ResultCell::Text(s) if s.to_ascii_lowercase().contains("apparent") && s.to_ascii_lowercase().contains("omitted")),
        "sensitivity CI cell must withhold Wilson CI with apparent explanation, got {:?}",
        row[2]
    );
    assert!(matches!(&row[3], ResultCell::Number { value: v, .. } if (*v - 1.0).abs() < 1e-12));
    assert!(
        matches!(&row[4], ResultCell::Text(s) if s.to_ascii_lowercase().contains("apparent") && s.to_ascii_lowercase().contains("omitted")),
        "specificity CI cell must withhold Wilson CI with apparent explanation, got {:?}",
        row[4]
    );
    assert!(matches!(&row[5], ResultCell::Number { value: v, .. } if (*v - 1.0).abs() < 1e-12));
    assert_eq!(row[6], ResultCell::Text(String::from("2 / 2")));
    assert_eq!(row[7], ResultCell::Text(String::from("2 / 2")));

    assert!(
        pre_tab.footnotes.iter().any(|f| f.contains("Apparent") && f.contains("TP = 2, FN = 0, TN = 2, FP = 0")),
        "footnote must state apparent classification and TP/FN/TN/FP counts: {:?}",
        pre_tab.footnotes
    );
    assert!(
        pre_tab.footnotes.iter().all(|f| !f.to_ascii_lowercase().contains("confirmatory")),
        "apparent cutpoint footnotes must never say confirmatory: {:?}",
        pre_tab.footnotes
    );

    // 2. Non-separated LowerIsPositive apparent fixture: counts and direction match, CIs withheld.
    let sh_overlap = col_sheet("roc-f1-overlap", &[("Controls", &[1.0, 3.0, 5.0, 7.0]), ("Cases", &[2.0, 4.0, 6.0, 8.0])]);
    let rs_app_lo = run_kind(
        &sh_overlap,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: Some(4.0),
            abnormal_direction: RocAbnormalDirection::LowerIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ApparentInSample),
        }),
    )
    .unwrap();
    let pre_lo = tab_by_id(&rs_app_lo, "roc-prespecified-cutpoint");
    assert_eq!(pre_lo.column_headers[0], "Cutpoint (<= positive)");
    assert_eq!(pre_lo.rows[0][6], ResultCell::Text(String::from("2 / 4")));
    assert_eq!(pre_lo.rows[0][7], ResultCell::Text(String::from("2 / 4")));
    assert!(matches!(&pre_lo.rows[0][2], ResultCell::Text(_)));
    assert!(matches!(&pre_lo.rows[0][4], ResultCell::Text(_)));
    assert!(pre_lo.footnotes.iter().all(|f| !f.to_ascii_lowercase().contains("confirmatory")));

    // 3. Contrast: ExternalValidation at the same prespecified cutpoint retains Wilson CIs and confirmatory wording.
    let rs_ext = run_kind(
        &sh_overlap,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: Some(4.0),
            abnormal_direction: RocAbnormalDirection::LowerIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        }),
    )
    .unwrap();
    let pre_ext = tab_by_id(&rs_ext, "roc-prespecified-cutpoint");
    assert!(matches!(&pre_ext.rows[0][2], ResultCell::ConfidenceInterval { .. }));
    assert!(matches!(&pre_ext.rows[0][4], ResultCell::ConfidenceInterval { .. }));
    assert!(pre_ext.footnotes.iter().any(|f| f.contains("Confirmatory classification") && f.contains("Wilson (1927)")));
}

#[test]
fn roc_external_validation_delong_boundary_honors_typed_guard() {
    use crate::common::tab_by_id;
    use curvebook_doc::{ResultCell, RocAbnormalDirection, RocEvaluationScope};
    use curvebook_stats_categorical::roc::{RocEvaluationProvenance, RocInferenceOmissionReason, roc_curve_analysis_with_provenance};

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Perfect separation (AUC = 1.0): ExternalValidation DeLong sheet matches typed API
    //    (omits SE, Wilson fallback CI, and Mann-Whitney P with PerfectSeparation reason).
    let sh_sep = col_sheet("roc-f2-sep", &[("Controls", &[1.0, 2.0]), ("Cases", &[3.0, 4.0])]);
    let typed_sep =
        roc_curve_analysis_with_provenance(&[1.0, 2.0], &[3.0, 4.0], RocCiMethod::DeLong, conf, RocEvaluationProvenance::ExternalIndependent)
            .unwrap();
    assert_eq!(typed_sep.inference_omission, Some(RocInferenceOmissionReason::PerfectSeparation));

    let rs_sep = run_kind(
        &sh_sep,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: None,
            abnormal_direction: RocAbnormalDirection::HigherIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        }),
    )
    .unwrap();
    assert_close(scalar(&rs_sep, "Area under ROC curve (AUC)"), typed_sep.auc, 1e-12, "external sep AUC");
    assert!(rs_sep.lookup_scalar("AUC Std. Error", None).is_none(), "external DeLong perfect sep must omit SE scalar");
    assert!(rs_sep.lookup_scalar("P value (vs. 0.5)", None).is_none(), "external DeLong perfect sep must omit P scalar");
    assert_eq!(rs_sep.p_value_method, None, "external DeLong perfect sep must not record Mann-Whitney p_value_method");

    let sum_sep = tab_by_id(&rs_sep, "roc-summary");
    for col_idx in [1, 2, 3, 8] {
        assert!(
            matches!(&sum_sep.rows[0][col_idx], ResultCell::Text(s) if s.to_ascii_lowercase().contains("perfect separation") && !s.contains("Wilson")),
            "col {col_idx} must record perfect-separation omission without Wilson fallback, got {:?}",
            sum_sep.rows[0][col_idx]
        );
    }
    assert_eq!(sum_sep.rows[0][9], ResultCell::Text(String::from("Omitted")));
    assert!(
        rs_sep.checklist.iter().any(|c| c.assumption == "ROC inference omitted" && c.explanation.to_ascii_lowercase().contains("perfect separation"))
    );

    // 2. Reverse perfect separation (AUC = 0.0) and LowerIsPositive perfect separation also honor the guard.
    let rs_rev = run_kind(
        &sh_sep,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: None,
            abnormal_direction: RocAbnormalDirection::LowerIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        }),
    )
    .unwrap();
    assert_close(scalar(&rs_rev, "Area under ROC curve (AUC)"), 0.0, 1e-12, "external reverse sep AUC");
    assert!(rs_rev.lookup_scalar("AUC Std. Error", None).is_none());
    assert!(rs_rev.lookup_scalar("P value (vs. 0.5)", None).is_none());
    assert_eq!(rs_rev.p_value_method, None);
    assert!(matches!(&tab_by_id(&rs_rev, "roc-summary").rows[0][2], ResultCell::Text(s) if s.to_ascii_lowercase().contains("perfect separation")));

    // 3. Singleton external case/control under DeLong preserves AUC and omits inference cleanly
    //    (matching typed API InsufficientGroupSize) instead of returning a hard InsufficientSampleSize error.
    for (id, ctrls, cases, expected_auc) in
        [("roc-f2-single-case", &[1.0, 2.0, 3.0][..], &[2.5][..], 2.0 / 3.0), ("roc-f2-single-ctrl", &[2.5][..], &[1.0, 2.0, 3.0][..], 1.0 / 3.0)]
    {
        let typed_s =
            roc_curve_analysis_with_provenance(ctrls, cases, RocCiMethod::DeLong, conf, RocEvaluationProvenance::ExternalIndependent).unwrap();
        assert_eq!(typed_s.inference_omission, Some(RocInferenceOmissionReason::InsufficientGroupSize));
        let sh_s = col_sheet(id, &[("Controls", ctrls), ("Cases", cases)]);
        let rs_s = run_kind(
            &sh_s,
            AnalysisKind::RocCurve(RocSpec {
                ci_method: RocCiMethod::DeLong,
                prespecified_cutpoint: None,
                abnormal_direction: RocAbnormalDirection::HigherIsPositive,
                evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
            }),
        )
        .expect("external singleton DeLong must preserve AUC rather than hard-failing");
        assert_close(scalar(&rs_s, "Area under ROC curve (AUC)"), expected_auc, 1e-12, "external singleton AUC");
        assert!(rs_s.lookup_scalar("AUC Std. Error", None).is_none());
        assert!(rs_s.lookup_scalar("P value (vs. 0.5)", None).is_none());
        assert_eq!(rs_s.p_value_method, None);
        let sum_s = tab_by_id(&rs_s, "roc-summary");
        assert!(
            matches!(&sum_s.rows[0][2], ResultCell::Text(s) if s.to_ascii_lowercase().contains("insufficient group size")),
            "expected insufficient group size omission text, got {:?}",
            sum_s.rows[0][2]
        );
        assert_eq!(sum_s.rows[0][9], ResultCell::Text(String::from("Omitted")));
        assert!(
            rs_s.checklist
                .iter()
                .any(|c| c.assumption == "ROC inference omitted" && c.explanation.to_ascii_lowercase().contains("insufficient group size"))
        );
    }

    // 4. Non-degenerate external DeLong still produces full DeLong inference matching typed API.
    let ctrls_ok = [1.0, 2.0, 4.0, 5.0];
    let cases_ok = [3.0, 4.0, 6.0, 7.0];
    let typed_ok =
        roc_curve_analysis_with_provenance(&ctrls_ok, &cases_ok, RocCiMethod::DeLong, conf, RocEvaluationProvenance::ExternalIndependent).unwrap();
    let sh_ok = col_sheet("roc-f2-ok", &[("Controls", &ctrls_ok), ("Cases", &cases_ok)]);
    let rs_ok = run_kind(
        &sh_ok,
        AnalysisKind::RocCurve(RocSpec {
            ci_method: RocCiMethod::DeLong,
            prespecified_cutpoint: None,
            abnormal_direction: RocAbnormalDirection::HigherIsPositive,
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        }),
    )
    .unwrap();
    assert_close(scalar(&rs_ok, "Area under ROC curve (AUC)"), typed_ok.auc, 1e-12, "external ok AUC");
    assert_close(scalar(&rs_ok, "AUC Std. Error"), typed_ok.se.expect("SE"), 1e-12, "external ok SE");
    assert_close(scalar(&rs_ok, "P value (vs. 0.5)"), typed_ok.p_value_vs_05.expect("P"), 1e-12, "external ok P");
    assert_eq!(tab_by_id(&rs_ok, "roc-summary").rows[0][8], ResultCell::Text(String::from("DeLong (1988)")));
}

//! Contingency tables, Fisher/Boschloo/CSM/Barnard exact tests, McNemar, Cohen's kappa,
//! Altman NNT, exact binomial, and parts-of-whole regression & overflow-guard tests.

use crate::common::{
    assert_all_sheet_numbers_finite, assert_close, cell_num, cell_p, col_sheet, contingency_sheet, parts_multi_sheet, parts_sheet, row_cell,
    run_kind, run_kind_sel, scalar, scalar_ds, scalar_opt, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, CiBound, ContingencyMethod, ContingencySpec, KappaWeighting, ResultCell, ResultTabKind, SheetId,
    TableKind,
};
use curvebook_math::dist::norm_sf;
use curvebook_math::rng::DeterministicRng;
use curvebook_math::{ConfidenceLevel, SafeClamp};
use curvebook_stats_categorical::StatsError;
use curvebook_stats_categorical::categorical::{
    BarnardOrdering, NntKind, agresti_coull_ci, altman_nnt_from_rd, analyze_2x2_ratios, analyze_contingency, baptista_pike_or_ci,
    barnard_exact_2x2_with_ordering, clopper_pearson_ci, cochran_armitage_trend, cohens_kappa, exact_binomial_test, fisher_exact_2x2,
    fisher_exact_rxc, fleiss_kappa, mcnemar_detailed, mcnemar_test, wilson_score_ci,
};
use std::sync::{LazyLock, mpsc};
use std::thread;
use std::time::Duration;

fn contingency_oracles() -> &'static curvebook_testkit::oracle::CaseFile {
    static ORACLES: LazyLock<curvebook_testkit::oracle::CaseFile> = LazyLock::new(|| {
        curvebook_testkit::oracle::CaseFile::from_json_str("contingency.json", include_str!("../../../stats/tests/oracles/contingency.json"))
            .expect("valid contingency.json")
    });
    &ORACLES
}

fn run_with_timeout<F, R>(timeout: Duration, f: F) -> R
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(timeout).expect("operation exceeded timeout (possible hang)")
}
fn ct_kind(method: ContingencyMethod) -> AnalysisKind {
    AnalysisKind::Contingency(ContingencySpec { method, ..Default::default() })
}
#[test]
fn audit_security_categorical_overflow_hang_and_dos_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Huge 2x2 counts must return Err cleanly without CPU hang + u64 overflow guards + exact accuracy.
    for (a, b, c, d, expected_name) in [
        (1_000_000_000_u64, 1_000_000_000, 1_000_000_000, 1_000_000_000, "fisher_exact_max_total"),
        (1_000_000_000_000, 1_000_000_000_000, 1_000_000_000_000, 1_000_000_000_000, "fisher_exact_max_total"),
        (1, 1_000_000_000_000, 1, 1_000_000_000_000, "fisher_exact_max_total"),
        (u64::MAX, 1, 0, 0, "fisher_exact_row1_total"),
        (0, 0, u64::MAX, 1, "fisher_exact_row2_total"),
        (1_u64 << 63, 0, 1_u64 << 63, 0, "fisher_exact_col1_total"),
        (1_u64 << 63, 0, 0, 1_u64 << 63, "fisher_exact_table_total"),
    ] {
        let res = run_with_timeout(Duration::from_secs(3), move || fisher_exact_2x2(a, b, c, d));
        assert!(matches!(res, Err(StatsError::InvalidParameter { name, .. }) if name == expected_name), "({a},{b},{c},{d}) -> {res:?}");
    }
    assert_close(fisher_exact_2x2(0, 0, 0, 0).unwrap(), 1.0, 1e-12, "fisher 0");
    // oracle: tests/oracles/reference_categorical_survival_glm.json (contingency_fisher_chi2_mcnemar_kappa_ratios_koopman::fisher_2x2)
    assert_close(fisher_exact_2x2(14, 6, 5, 15).unwrap(), 0.010_386_702_198_860_637, 1e-12, "fisher 14,6,5,15");

    // Large-N symmetric / twin-mode / mirror Fisher 2x2 & modal 3x3 (RV-01).
    assert_eq!(fisher_exact_2x2(50_000, 50_000, 50_000, 50_000).unwrap(), 1.0);
    assert_eq!(fisher_exact_2x2(50_000, 50_001, 50_000, 49_999).unwrap(), 1.0);
    assert_eq!(fisher_exact_2x2(50_001, 50_000, 49_999, 50_000).unwrap(), 1.0);
    for k in [0_u64, 150, 300, 450] {
        let p1 = fisher_exact_2x2(40_000 - k, 40_000 + k, 60_000 + k, 60_000 - k).unwrap();
        let p2 = fisher_exact_2x2(40_000 + k, 40_000 - k, 60_000 - k, 60_000 + k).unwrap();
        assert!((p1 - p2).abs() <= 1e-13);
    }
    assert_eq!(fisher_exact_rxc(&vec![vec![1_000; 3]; 3]).unwrap(), 1.0);

    // 2. RxC panic/OOM/overflow/ragged guards & cap checks.
    let overflow_rxc = vec![vec![1_u64 << 63, 1_u64 << 63], vec![0, 5], vec![0, 0]];
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| analyze_contingency(&overflow_rxc, false, conf)));
    assert!(caught.is_ok() && caught.unwrap().is_err());
    assert!(fisher_exact_rxc(&overflow_rxc).is_err());
    for over in [
        vec![vec![1_u64 << 62, 1_u64 << 62], vec![0, 5], vec![0, 0]],
        vec![vec![10_000, 10_000, 10_000], vec![10_000, 5_000, 5_001]],
        vec![vec![2_000_000, 2_000_000], vec![1_000_000, 1_000_000]],
    ] {
        assert!(matches!(fisher_exact_rxc(&over), Err(StatsError::InvalidParameter { name: "fisher_exact_max_total", .. })));
    }
    assert!(matches!(fisher_exact_rxc(&[vec![1, 2], vec![3]]), Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })));
    assert!((0.0..=0.01).contains(&fisher_exact_rxc(&[vec![10, 2, 1], vec![2, 10, 2], vec![1, 2, 10]]).unwrap()));
}
#[test]
fn audit_security_mcnemar_contingency_and_proportion_overflow_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;
    // 3. McNemar overflow guards + O(1) reg_beta evaluation at arbitrary valid counts + exact accuracy.
    assert!(matches!(mcnemar_test(u64::MAX, 1), Err(StatsError::InvalidParameter { name: "mcnemar_discordant_total", .. })));
    assert!(matches!(mcnemar_detailed(u64::MAX, 1, conf), Err(StatsError::InvalidParameter { name: "mcnemar_discordant_total", .. })));
    assert_eq!(run_with_timeout(Duration::from_secs(2), || mcnemar_test(1_000_000_000, 1_000_000_000)).unwrap(), (0.0, 1.0));
    let huge_mc = run_with_timeout(Duration::from_secs(2), move || mcnemar_detailed(3_000_000, 3_000_000, conf)).unwrap();
    assert_close(huge_mc.exact_p_value, 1.0, 1e-12, "O(1) large symmetric McNemar exact P");
    assert_eq!(mcnemar_test(2_000_000, 2_000_000).unwrap(), (0.0, 1.0));
    let (mc_chi2, mc_p) = mcnemar_test(18, 5).unwrap();
    assert_close(mc_chi2, 144.0 / 23.0, 1e-12, "McNemar chi2");
    assert_close(mc_p, 89_104.0 / 8_388_608.0, 1e-12, "McNemar exact p");
}
#[test]
fn audit_security_contingency_ratios_kappa_and_binomial_overflow_guards() {
    let conf = ConfidenceLevel::DEFAULT_95;
    // 4. analyze_contingency & run_analysis huge/overflowing counts + proportion/kappa/ratio/CA guards.
    for bad in [
        vec![vec![u64::MAX, 1], vec![0, 5]],
        vec![vec![1_u64 << 63, 0], vec![1_u64 << 63, 0]],
        vec![vec![1_u64 << 63, 0], vec![0, 1_u64 << 63]],
        vec![vec![1, 2], vec![3]],
    ] {
        assert!(analyze_contingency(&bad, false, conf).is_err());
    }
    let huge = vec![vec![1_000_000_000_000_u64; 2]; 2];
    let r_huge = run_with_timeout(Duration::from_secs(2), move || analyze_contingency(&huge, false, conf).unwrap());
    assert_eq!(
        (r_huge.total_count, r_huge.chi_square, r_huge.chi_square_p, r_huge.fisher_exact_p, r_huge.mcnemar_exact_p),
        (4_000_000_000_000, 0.0, 1.0, None, Some(1.0))
    );

    for (rows, method) in [
        (&[&[1_u64 << 63, 1_u64 << 63][..], &[0, 5], &[0, 0]][..], ContingencyMethod::PearsonChiSquare { yates_continuity: false }),
        (&[&[1_u64 << 63, 1_u64 << 63][..], &[0, 5]][..], ContingencyMethod::FisherExact),
        (&[&[0_u64, u64::MAX][..], &[1, 0]][..], ContingencyMethod::McNemarPaired),
        (&[&[1_u64 << 63, 1_u64 << 63][..]][..], ContingencyMethod::ExactBinomial),
        (&[&[3_000_000_u64, 3_000_000][..]][..], ContingencyMethod::ExactBinomial),
        (&[&[1_u64 << 63, 1_u64 << 63][..], &[0, 5]][..], ContingencyMethod::BarnardExact),
    ] {
        assert!(run_kind(&contingency_sheet("sec-ct", rows), ct_kind(method)).is_err());
    }
    assert!(
        run_kind(
            &contingency_sheet("sec-ok", &[&[1_000_000_000_000, 1_000_000_000_000], &[1_000_000_000_000, 1_000_000_000_000]]),
            ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: false })
        )
        .is_ok()
    );

    assert_eq!(baptista_pike_or_ci(u64::MAX, 1, 1, 1, conf), None);
    let (bp_lo, bp_hi) = run_with_timeout(Duration::from_secs(2), move || {
        baptista_pike_or_ci(1_000_000_000_000, 1_000_000_000_000, 1_000_000_000_000, 1_000_000_000_000, conf)
    })
    .unwrap();
    assert!(bp_lo > 0.999_99 && bp_lo < 1.0 && bp_hi > 1.0 && bp_hi < 1.000_01 && (bp_lo * bp_hi - 1.0).abs() < 1e-11);
    assert!(analyze_2x2_ratios(u64::MAX, 1, 1, 1, conf).is_err());
    assert!(analyze_2x2_ratios(1_u64 << 63, 0, 0, 1_u64 << 63, conf).is_err());
    let r_big = run_with_timeout(Duration::from_secs(2), move || {
        analyze_2x2_ratios(1_000_000_000, 1_000_000_000, 1_000_000_000, 1_000_000_000, conf).unwrap()
    });
    let (rlo, rhi) = r_big.or_baptista_pike_ci.unwrap();
    assert!(rlo > 0.999_8 && rhi < 1.000_2 && (rlo * rhi - 1.0).abs() < 1e-10);
    assert!(clopper_pearson_ci(10, 5, conf).is_err());
    assert!(matches!(exact_binomial_test(1, 5_000_001, 0.5, conf), Err(StatsError::InvalidParameter { name: "binomial_max_total", .. })));
    assert!(cohens_kappa(&[vec![1_u64 << 63, 1_u64 << 63], vec![0, 0]], KappaWeighting::Unweighted, conf).is_err());
    assert!(matches!(cohens_kappa(&[vec![0, 0], vec![0, 0]], KappaWeighting::Unweighted, conf), Err(StatsError::EmptyInput)));
    assert!(fleiss_kappa(&[vec![1_u64 << 63, 1_u64 << 63], vec![1_u64 << 63, 1_u64 << 63]], conf).is_err());
    assert!(fleiss_kappa(&[vec![0, 0, 2], vec![1_u64 << 63, 1_u64 << 63, 2]], conf).is_err());
    assert!(matches!(cochran_armitage_trend(&[vec![1, 2], vec![3], vec![4, 5]]), Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })));
}
#[test]
fn audit_17_18_22_88_89_contingency_parts_boschloo_csm_and_baptista_pike() {
    let conf = ConfidenceLevel::DEFAULT_95;

    let oracles = contingency_oracles();
    // 1. Empty margin reduction (#17) against R 4.5.2 oracles + <2x2 rejection.
    let r_pr = analyze_contingency(&[vec![10, 2], vec![3, 9], vec![0, 0]], false, conf).unwrap();
    assert_eq!((r_pr.n_rows, r_pr.n_cols, r_pr.dropped_empty_rows, r_pr.dropped_empty_cols), (2, 2, 1, 0));
    let r_pc = analyze_contingency(&[vec![10, 2, 0], vec![3, 9, 0], vec![4, 4, 0]], false, conf).unwrap();
    assert_eq!((r_pc.n_rows, r_pc.n_cols, r_pc.dropped_empty_rows, r_pc.dropped_empty_cols), (3, 2, 0, 1));
    oracles.assert_case(
        "empty_margin_chisq_2x2_and_3x2",
        &[
            ("padded_row_chi2", r_pr.chi_square.into()),
            ("padded_row_p", r_pr.chi_square_p.into()),
            ("padded_col_chi2", r_pc.chi_square.into()),
            ("padded_col_p", r_pc.chi_square_p.into()),
            ("padded_col_v", r_pc.cramers_v.into()),
        ],
    );

    let sh_sub = contingency_sheet("ct-sub", &[&[10, 2, 1], &[3, 9, 1], &[0, 0, 8]]);
    let out_sub = run_kind_sel(&sh_sub, ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: true }), vec![0, 1]).unwrap();
    let mt = tab_by_id(&out_sub, "contingency-main");
    assert_eq!(mt.row_labels[0], "Chi-square (Yates)");
    assert!(mt.footnotes.iter().any(|f| f.contains("empty (all-zero) row(s)") && f.contains("2 x 2")));
    assert!(out_sub.checklist.iter().any(|c| c.assumption == "Empty margin reduction" && c.status == ChecklistStatus::Info));

    for bad in [vec![vec![5_u64, 0], vec![3, 0]], vec![vec![5, 3], vec![0, 0]], vec![vec![0, 0, 0], vec![0, 5, 0], vec![0, 0, 0]]] {
        assert!(matches!(analyze_contingency(&bad, false, conf), Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })));
        let rows: Vec<&[u64]> = bad.iter().map(Vec::as_slice).collect();
        assert!(matches!(
            run_kind(&contingency_sheet("b", &rows), ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: false })),
            Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
        ));
    }
    assert!(matches!(cochran_armitage_trend(&[vec![5, 0], vec![3, 0], vec![2, 0]]), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(cochran_armitage_trend(&[vec![10, 2], vec![3, 9], vec![0, 0]]), Err(StatsError::InvalidParameter { .. })));

    // 2. Undefined 0/0 2x2 ratios (#18) + extreme Baptista-Pike OR CI (S3 #2).
    let r_c2 = analyze_2x2_ratios(5, 0, 3, 0, conf).unwrap();
    assert_eq!((r_c2.odds_ratio, r_c2.or_baptista_pike_ci, r_c2.specificity, r_c2.specificity_wilson_ci), (None, None, None, None));
    assert_close(r_c2.relative_risk.unwrap(), 1.0, 1e-12, "5,0,3,0 RR");
    let r_c1 = analyze_2x2_ratios(0, 5, 0, 3, conf).unwrap();
    assert_eq!((r_c1.odds_ratio, r_c1.relative_risk, r_c1.sensitivity, r_c1.sensitivity_wilson_ci), (None, None, None, None));
    assert_eq!(analyze_2x2_ratios(5, 0, 1, 3, conf).unwrap().odds_ratio, Some(f64::INFINITY));
    assert_eq!(analyze_2x2_ratios(5, 5, 0, 3, conf).unwrap().relative_risk, Some(f64::INFINITY));

    let (bp_t_lo, bp_t_hi) = baptista_pike_or_ci(1, 1000, 1000, 1, conf).unwrap();
    assert!(bp_t_lo > 0.0 && bp_t_lo < 1e-6 && bp_t_hi > 1e-6 && bp_t_hi < 1.0);
    let ((l1, h1), (l2, h2)) = (baptista_pike_or_ci(1, 100, 100, 1, conf).unwrap(), baptista_pike_or_ci(100, 1, 1, 100, conf).unwrap());
    assert!((l1 * h2 - 1.0).abs() < 1e-6 && (h1 * l2 - 1.0).abs() < 1e-6);
    assert_eq!(baptista_pike_or_ci(0, 50, 2, 100, conf).unwrap().0, 0.0);
    assert!(baptista_pike_or_ci(2, 0, 50, 50, conf).unwrap().1.is_infinite());
    let bp_sh = run_kind(
        &contingency_sheet("bp-z", &[&[2, 0], &[50, 50]]),
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_odds_and_risk_ratios: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert_all_sheet_numbers_finite(&bp_sh, "BP zero cell");
}
#[test]
fn audit_22_contingency_method_df_yates_label_and_no_silent_fallback() {
    // 3. Method-specific df, Yates label (#22), & no silent chi-square fallback (R1-S02-02).
    let ca_res =
        run_kind(&contingency_sheet("ca", &[&[15, 5], &[10, 10], &[8, 12], &[3, 17]]), ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
    let ca_t = tab_by_id(&ca_res, "contingency-main");
    assert_eq!(ca_t.row_labels[0], "Cochran-Armitage trend");
    let oracles = contingency_oracles();
    // AUD-05-60: Cochran-Armitage emits signed standard normal z (not z^2), so df is Empty.
    assert_eq!(ca_t.rows[0][1], ResultCell::Empty);
    oracles
        .assert_case("cochran_armitage_4dose", &[("abs_z", cell_num(&ca_t.rows[0][0]).abs().into()), ("p_value", cell_p(&ca_t.rows[0][2]).into())]);

    let s2 = contingency_sheet("s2", &[&[14, 6], &[5, 15]]);
    let s3 = contingency_sheet("s3", &[&[10, 4, 2], &[3, 12, 5], &[1, 3, 14]]);
    for (sh, m) in [(&s2, ContingencyMethod::FisherExact), (&s2, ContingencyMethod::BarnardExact), (&s3, ContingencyMethod::FisherExact)] {
        assert_eq!(tab_by_id(&run_kind(sh, ct_kind(m)).unwrap(), "contingency-main").rows[0][1], ResultCell::Empty);
    }
    let y3 = run_kind(&s3, ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: true })).unwrap();
    assert_eq!(tab_by_id(&y3, "contingency-main").row_labels[0], "Pearson chi-square");
    assert_close(cell_num(&tab_by_id(&y3, "contingency-main").rows[0][1]), 4.0, 1e-12, "3x3 df");

    for (rows, method) in [
        (&[&[10_u64, 5, 2][..], &[4, 8, 6], &[1, 3, 9]][..], ContingencyMethod::CochranArmitageTrend),
        (&[&[10_u64, 5][..], &[4, 8]][..], ContingencyMethod::CochranArmitageTrend),
        (&[&[5_u64, 10, 15][..], &[12, 8, 5]][..], ContingencyMethod::BarnardExact),
        (&[&[1_500_u64, 1_500][..], &[1_500, 1_500]][..], ContingencyMethod::BarnardExact),
        (&[&[1_600_u64, 1_400][..], &[1_400, 1_600]][..], ContingencyMethod::BarnardExact),
    ] {
        assert!(matches!(run_kind(&contingency_sheet("bad-ct", rows), ct_kind(method)), Err(StatsError::InvalidParameter { .. })));
    }
    let r7 = [2_u64; 7];
    let f7 = run_kind(&contingency_sheet("s7", &[&r7[..]; 7]), ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert_eq!(f7.tabs[0].row_labels[0], "Fisher's exact test (Monte Carlo)");
    assert_eq!(scalar_opt(&f7, "Fisher's exact Monte Carlo draws", None), Some(10_000.0));
}
#[test]
fn audit_88_89_parts_of_whole_and_extreme_tail_boschloo_csm() {
    // 4. PartsOfWhole method compatibility, G2 dispatch, G^2 clamp, structural zero df, integer & multi-series (#88/#89/FA-SEC05-01/R2-S02-12).
    let pow3 = parts_sheet("pow3", &[("A", 50.0), ("B", 30.0), ("C", 20.0)]);
    for bad_m in [
        ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted },
        ContingencyMethod::CohenKappa { weighting: KappaWeighting::Linear },
        ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic },
        ContingencyMethod::FleissKappa,
        ContingencyMethod::FisherExact,
        ContingencyMethod::BarnardExact,
        ContingencyMethod::CochranArmitageTrend,
        ContingencyMethod::McNemarPaired,
        ContingencyMethod::PearsonChiSquare { yates_continuity: true },
    ] {
        assert!(matches!(run_kind(&pow3, ct_kind(bad_m)), Err(StatsError::IncompatibleTable { actual: TableKind::PartsOfWhole, .. })));
    }
    let exp_g2 = 2.0 * (50.0 * (50.0 / (100.0 / 3.0_f64)).ln() + 30.0 * (30.0 / (100.0 / 3.0_f64)).ln() + 20.0 * (20.0 / (100.0 / 3.0_f64)).ln());
    let rg2 = run_kind(&pow3, ct_kind(ContingencyMethod::LikelihoodRatioG2)).unwrap();
    assert_eq!(tab_by_id(&rg2, "parts-gof").row_labels, vec!["Likelihood-ratio G2", "Pearson chi-square"]);
    assert_close(scalar_ds(&rg2, "P value", None), (-exp_g2 / 2.0).exp(), 1e-12, "PoW G2 P");
    assert_close(scalar_ds(&rg2, "Chi-square P value", None), (-7.0_f64).exp(), 1e-12, "PoW Chi2 P");

    let pow_g2_exact = parts_sheet("pow-ex", &[("S1", 1.0), ("S2", 5.0), ("S3", 29.0)]);
    let r_ex = run_kind(
        &pow_g2_exact,
        AnalysisKind::Contingency(ContingencySpec { expected_proportions: Some(vec![1.0, 5.0, 29.0]), ..Default::default() }),
    )
    .unwrap();
    assert_eq!(scalar_ds(&r_ex, "Likelihood-ratio G-squared", None), 0.0);
    let pow_sz = parts_sheet("pow-sz", &[("C1", 10.0), ("C2", 20.0), ("C3", 30.0), ("C4", 0.0)]);
    let r_sz =
        run_kind(&pow_sz, AnalysisKind::Contingency(ContingencySpec { expected_proportions: Some(vec![1.0, 1.0, 1.0, 0.0]), ..Default::default() }))
            .unwrap();
    assert_close(cell_num(&tab_by_id(&r_sz, "parts-gof").rows[0][1]), 2.0, 1e-12, "structural zero df");

    for (sh, m) in [
        (parts_sheet("f1", &[("A", 0.5), ("B", 0.3), ("C", 0.2)]), ContingencyMethod::PearsonChiSquare { yates_continuity: false }),
        (parts_sheet("f2", &[("A", 10.0), ("B", 20.5), ("C", 30.0)]), ContingencyMethod::LikelihoodRatioG2),
    ] {
        assert!(matches!(run_kind(&sh, ct_kind(m)), Err(StatsError::InvalidParameter { name: "goodness_of_fit_count", .. })));
    }
    let oracles = contingency_oracles();
    let multi_gof = parts_multi_sheet("mg", &["A", "B", "C"], &[("S0", &[50.0, 30.0, 20.0]), ("S1", &[34.0, 33.0, 33.0])]);
    let r0 = run_kind_sel(&multi_gof, ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: false }), vec![0]).unwrap();
    assert_close(scalar_ds(&r0, "Goodness-of-fit chi-square", None), 14.0, 1e-12, "GOF S0 chi2");
    let r1 = run_kind_sel(&multi_gof, ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: false }), vec![1]).unwrap();
    assert_close(scalar_ds(&r1, "Goodness-of-fit chi-square", None), 0.02, 1e-12, "GOF S1 chi2");
    for (sel, is_oob) in [(vec![0, 1], false), (vec![], false), (vec![5], true)] {
        let err = run_kind_sel(&multi_gof, ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: false }), sel).unwrap_err();
        assert!(if is_oob {
            matches!(err, StatsError::MissingColumn { index: 5 })
        } else {
            matches!(err, StatsError::InvalidParameter { name: "selected_data_sets", .. })
        });
    }
    let multi_bin = parts_multi_sheet("mb", &["S", "F"], &[("Skew", &[9.0, 1.0]), ("Bal", &[5.0, 5.0])]);
    let b0 = run_kind_sel(&multi_bin, ct_kind(ContingencyMethod::ExactBinomial), vec![0]).unwrap();
    assert_close(scalar_ds(&b0, "successes", None), 9.0, 1e-12, "Bin S0 successes");
    let b1 = run_kind_sel(&multi_bin, ct_kind(ContingencyMethod::ExactBinomial), vec![1]).unwrap();
    assert_close(scalar_ds(&b1, "successes", None), 5.0, 1e-12, "Bin S1 successes");
    assert_close(scalar_ds(&b1, "p_value", None), 1.0, 1e-12, "Bin S1 P");
    oracles.assert_case(
        "parts_of_whole_gof_and_binomial",
        &[
            ("gof_s0_p", scalar_ds(&r0, "P value", None).into()),
            ("gof_s1_p", scalar_ds(&r1, "P value", None).into()),
            ("bin_9_10_p", scalar_ds(&b0, "p_value", None).into()),
        ],
    );
    for (sel, is_oob) in [(vec![0, 1], false), (vec![], false), (vec![3], true)] {
        let err = run_kind_sel(&multi_bin, ct_kind(ContingencyMethod::ExactBinomial), sel).unwrap_err();
        assert!(if is_oob {
            matches!(err, StatsError::MissingColumn { index: 3 })
        } else {
            matches!(err, StatsError::InvalidParameter { name: "selected_data_sets", .. })
        });
    }

    // 5. Extreme-tail Boschloo & CSM D1 Python oracles (FA-SEC05-04) + signed Z symmetry (FA-SEC05-13).
    oracles.assert_assertion("extreme_tail_fisher_boschloo_csm", "fisher_40_0_0_40", fisher_exact_2x2(40, 0, 0, 40).unwrap());
    for (a, b, c, d, ord, p_name, pi_name) in [
        (40, 0, 0, 40, BarnardOrdering::Boschloo, "boschloo_40_0_0_40_p", Some("boschloo_40_0_0_40_pi")),
        (30, 0, 1, 30, BarnardOrdering::Boschloo, "boschloo_30_0_1_30_p", None),
        (25, 0, 0, 40, BarnardOrdering::Boschloo, "boschloo_25_0_0_40_p", Some("boschloo_25_0_0_40_pi")),
        (30, 0, 1, 15, BarnardOrdering::Boschloo, "boschloo_30_0_1_15_p", Some("boschloo_30_0_1_15_pi")),
        (30, 5, 0, 35, BarnardOrdering::Csm, "csm_30_5_0_35_p", None),
        (28, 3, 0, 31, BarnardOrdering::Csm, "csm_28_3_0_31_p", None),
    ] {
        let r = barnard_exact_2x2_with_ordering(a, b, c, d, ord).unwrap();
        assert!(!r.used_asymptotic_fallback);
        oracles.assert_assertion("extreme_tail_fisher_boschloo_csm", p_name, r.p_value);
        if let Some(pin) = pi_name {
            oracles.assert_assertion("extreme_tail_fisher_boschloo_csm", pin, r.nuisance_pi);
        }
    }
    let bp = barnard_exact_2x2_with_ordering(10, 2, 3, 9, BarnardOrdering::Boschloo).unwrap();
    let bn = barnard_exact_2x2_with_ordering(2, 10, 9, 3, BarnardOrdering::Boschloo).unwrap();
    assert!(bp.statistic > 0.0 && bn.statistic < 0.0);
    assert_close(bp.statistic, -bn.statistic, 1e-12, "Barnard signed Z");
}
#[test]
fn audit_90_kappa_se_coverage_pe_one_and_erfc_tail() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let z95 = 1.959_963_984_540_054;

    let oracles = contingency_oracles();
    // 1. Cohen's kappa Fleiss-Cohen-Everitt (1969) SE oracles (R2-S02-02) + p_e == 1 ZeroVariance + erfc tail (S3 #3/#5).
    let k2 = cohens_kappa(&[vec![45, 5], vec![5, 45]], KappaWeighting::Unweighted, conf).unwrap();
    assert_close(k2.kappa, 0.8, 1e-12, "2x2 kappa");
    oracles.assert_assertion("cohens_kappa_fleiss_cohen_everitt_1969", "k2_se", k2.se);
    assert_close(k2.ci.0, 0.8 - z95 * 0.06, 1e-10, "2x2 kappa CI lo");
    let m3 = vec![vec![40, 8, 2], vec![6, 30, 4], vec![1, 3, 26]];
    for (wt, k_name, se_name) in [
        (KappaWeighting::Unweighted, "m3_unweighted_k", "m3_unweighted_se"),
        (KappaWeighting::Linear, "m3_linear_k", "m3_linear_se"),
        (KappaWeighting::Quadratic, "m3_quadratic_k", "m3_quadratic_se"),
    ] {
        let r = cohens_kappa(&m3, wt, conf).unwrap();
        oracles.assert_assertion("cohens_kappa_fleiss_cohen_everitt_1969", k_name, r.kappa);
        oracles.assert_assertion("cohens_kappa_fleiss_cohen_everitt_1969", se_name, r.se);
    }
    let sh_k = run_kind(
        &contingency_sheet("k3", &[&[40, 8, 2], &[6, 30, 4], &[1, 3, 26]]),
        ct_kind(ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic }),
    )
    .unwrap();
    oracles.assert_assertion("cohens_kappa_fleiss_cohen_everitt_1969", "m3_quadratic_se", scalar_ds(&sh_k, "se", None));

    let single = [vec![12_u64, 0, 0], vec![0, 0, 0], vec![0, 0, 0]];
    for wt in [KappaWeighting::Unweighted, KappaWeighting::Linear, KappaWeighting::Quadratic] {
        assert!(matches!(cohens_kappa(&single, wt, conf), Err(StatsError::ZeroVariance { .. })));
    }
    assert!(matches!(fleiss_kappa(&vec![vec![5, 0]; 6], conf), Err(StatsError::ZeroVariance { .. })));
    assert!(matches!(
        run_kind(&contingency_sheet("k1", &[&[12, 0], &[0, 0]]), ct_kind(ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted })),
        Err(StatsError::ZeroVariance { .. })
    ));
    let strong = cohens_kappa(&[vec![100, 0], vec![0, 100]], KappaWeighting::Unweighted, conf).unwrap();
    assert!(strong.z_statistic > 14.0 && strong.p_value > 0.0 && strong.p_value < 1e-40);
    assert!((strong.p_value - 2.0 * norm_sf(strong.z_statistic.abs())).abs() <= 1e-55);

    // 2. Fleiss's kappa non-null SE (Fleiss, Levin & Paik 2003) & 3,000-rep Monte Carlo coverage (#90).
    let null_se = |counts: &[Vec<u64>]| -> f64 {
        let (n, k, mf) = (counts.len() as f64, counts[0].len(), counts[0].iter().sum::<u64>() as f64);
        let mut cs = vec![0.0; k];
        for row in counts {
            for (j, &c) in row.iter().enumerate() {
                cs[j] += c as f64;
            }
        }
        let pj: Vec<f64> = cs.iter().map(|&s| s / (n * mf)).collect();
        let pe: f64 = pj.iter().map(|&p| p * p).sum();
        let pj3: f64 = pj.iter().map(|&p| p * p * p).sum();
        // AUD-05-04: Fleiss, Nee & Landis (1979) asymptotic null variance under H0: kappa = 0.
        (2.0 * (pe + pe * pe - 2.0 * pj3) / (n * mf * (mf - 1.0) * (1.0 - pe).powi(2))).max(0.0).sqrt()
    };
    let fixed: Vec<Vec<u64>> = [
        [4, 0, 0],
        [3, 1, 0],
        [4, 0, 0],
        [2, 2, 0],
        [4, 0, 0],
        [3, 0, 1],
        [4, 0, 0],
        [3, 1, 0],
        [2, 1, 1],
        [4, 0, 0],
        [0, 4, 0],
        [0, 3, 1],
        [1, 3, 0],
        [0, 4, 0],
        [0, 2, 2],
        [1, 2, 1],
        [0, 4, 0],
        [0, 3, 1],
        [1, 3, 0],
        [0, 4, 0],
        [0, 0, 4],
        [0, 1, 3],
        [1, 0, 3],
        [0, 0, 4],
        [0, 2, 2],
        [1, 1, 2],
        [0, 0, 4],
        [0, 1, 3],
        [1, 0, 3],
        [0, 0, 4],
    ]
    .into_iter()
    .map(Vec::from)
    .collect();
    let rf = fleiss_kappa(&fixed, conf).unwrap();
    let se0 = null_se(&fixed);
    assert_close(rf.z_statistic, rf.kappa / se0, 1e-12, "Fleiss z uses SE_0");
    assert!(rf.se > se0);
    assert_close(rf.ci.0, (rf.kappa - z95 * rf.se).clamp_or_lo(-1.0, 1.0), 1e-12, "Fleiss CI lo");
    assert_close(rf.ci.1, (rf.kappa + z95 * rf.se).clamp_or_lo(-1.0, 1.0), 1e-12, "Fleiss CI hi");

    let pop_k = (0.66 - 0.3562) / (1.0 - 0.3562);
    let mut rng = DeterministicRng::from_seed(0xF1E1_55CA_99A0_2026);
    let (mut ks, mut se_sum, mut cov, mut cov0) = (Vec::with_capacity(3_000), 0.0, 0_usize, 0_usize);
    for _ in 0..3_000 {
        let mut tbl = Vec::with_capacity(60);
        for _ in 0..60 {
            let u = rng.next_f64();
            let tc = if u < 0.5 {
                0
            } else if u < 0.8 {
                1
            } else {
                2
            };
            let mut row = vec![0_u64; 3];
            for _ in 0..4 {
                let ur = rng.next_f64();
                row[if ur < 0.80 {
                    tc
                } else if ur < 0.90 {
                    (tc + 1) % 3
                } else {
                    (tc + 2) % 3
                }] += 1;
            }
            tbl.push(row);
        }
        let fk = fleiss_kappa(&tbl, conf).unwrap();
        let s0 = null_se(&tbl);
        ks.push(fk.kappa);
        se_sum += fk.se;
        cov += usize::from(fk.ci.0 <= pop_k && pop_k <= fk.ci.1);
        cov0 += usize::from(fk.kappa - z95 * s0 <= pop_k && pop_k <= fk.kappa + z95 * s0);
    }
    let mk = ks.iter().sum::<f64>() / 3_000.0;
    let emp_sd = (ks.iter().map(|&k| (k - mk).powi(2)).sum::<f64>() / 2_999.0).sqrt();
    assert!((se_sum / 3_000.0 - emp_sd).abs() < 0.1 * emp_sd);
    assert!((0.925..=0.975).contains(&(cov as f64 / 3_000.0)) && (cov0 as f64 / 3_000.0) < 0.88);
}
#[test]
fn audit_aud05_categorical_kappa_mcnemar_ca_barnard_fisher_and_nnt() {
    let conf = ConfidenceLevel::DEFAULT_95;

    // AUD-05-04 (Fleiss, Nee & Landis 1979): Exact null variance SE_0 for K=2 (0.85, 0.15) & K=3 (0.7, 0.2, 0.1).
    let tbl2: Vec<Vec<u64>> = (0..100)
        .map(|i| {
            if i < 80 {
                vec![10, 0]
            } else if i < 90 {
                vec![5, 5]
            } else {
                vec![0, 10]
            }
        })
        .collect();
    let r2 = fleiss_kappa(&tbl2, conf).unwrap();
    assert_close(r2.kappa / r2.z_statistic, (2.0_f64 / (100.0 * 10.0 * 9.0)).sqrt(), 1e-12, "Fleiss 1979 K=2 SE_0");
    let tbl3: Vec<Vec<u64>> = (0..100)
        .map(|i| {
            if i < 65 {
                vec![10, 0, 0]
            } else if i < 75 {
                vec![5, 5, 0]
            } else if i < 90 {
                vec![0, 10, 0]
            } else {
                vec![0, 0, 10]
            }
        })
        .collect();
    let r3 = fleiss_kappa(&tbl3, conf).unwrap();
    let (pe, pj3) = (0.7_f64.powi(2) + 0.2_f64.powi(2) + 0.1_f64.powi(2), 0.7_f64.powi(3) + 0.2_f64.powi(3) + 0.1_f64.powi(3));
    assert_close(
        r3.kappa / r3.z_statistic,
        (2.0 * (pe + pe * pe - 2.0 * pj3) / (100.0 * 10.0 * 9.0 * (1.0 - pe).powi(2))).sqrt(),
        1e-12,
        "Fleiss 1979 K=3 SE_0",
    );

    // AUD-05-05 (McNemar 1947; Cochran-Armitage): Zero-margin 2x2 McNemar, asymmetric 3x3 guard, & interior empty dose gap.
    let res_zm = run_kind(&contingency_sheet("mc-zm", &[&[0, 10], &[0, 5]]), ct_kind(ContingencyMethod::McNemarPaired)).unwrap();
    assert_close(scalar(&res_zm, "McNemar exact P"), 2.0 * 0.5_f64.powi(10), 1e-12, "McNemar zero-margin P");
    assert_close(scalar(&res_zm, "McNemar chi-square"), 8.1, 1e-12, "McNemar zero-margin Yates chi2");

    let asym_3x3 = vec![vec![10_u64, 2, 0], vec![0, 0, 0], vec![3, 15, 0]];
    assert!(matches!(
        run_kind(&contingency_sheet("mc-3x3", &[&[10, 2, 0], &[0, 0, 0], &[3, 15, 0]]), ct_kind(ContingencyMethod::McNemarPaired)),
        Err(StatsError::InvalidParameter { name: "mcnemar_dimensions", .. })
    ));
    let ac_3x3 = analyze_contingency(&asym_3x3, false, conf).unwrap();
    assert_eq!((ac_3x3.mcnemar_chi2, ac_3x3.mcnemar_exact_p), (None, None));

    let oracles = contingency_oracles();
    let with_gap = vec![vec![20_u64, 0], vec![0, 0], vec![5, 15], vec![5, 15]];
    let ca_gap = cochran_armitage_trend(&with_gap).unwrap().0;
    oracles.assert_assertion("cochran_armitage_gap_and_csm_boundary", "ca_gap_z", ca_gap);
    oracles.assert_assertion(
        "cochran_armitage_gap_and_csm_boundary",
        "ca_contig_z",
        cochran_armitage_trend(&[vec![20, 0], vec![5, 15], vec![5, 15]]).unwrap().0,
    );
    oracles.assert_assertion(
        "cochran_armitage_gap_and_csm_boundary",
        "ca_gap_z",
        analyze_contingency(&with_gap, false, conf).unwrap().cochran_armitage_z.unwrap(),
    );
    for (id, rows) in
        [("ca42", &[&[20_u64, 0][..], &[0, 0], &[5, 15], &[5, 15]][..]), ("ca43", &[&[20_u64, 0, 0][..], &[0, 0, 0], &[5, 15, 0], &[5, 15, 0]][..])]
    {
        let rs = run_kind(&contingency_sheet(id, rows), ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
        let tab = tab_by_id(&rs, "contingency-main");
        assert_eq!(tab.rows[0][1], ResultCell::Empty);
        oracles.assert_assertion("cochran_armitage_gap_and_csm_boundary", "ca_gap_z", cell_num(&tab.rows[0][0]));
    }

    // AUD-05-06 (Barnard 1947 CSM), AUD-05-16 (Fisher RxC cell cap), AUD-05-51/52/60 (symmetry, "∞" ratios, signed NNT).
    let csm = barnard_exact_2x2_with_ordering(2, 0, 19, 481, BarnardOrdering::Csm).unwrap();
    assert!(!csm.used_asymptotic_fallback);
    oracles.assert_assertion("cochran_armitage_gap_and_csm_boundary", "csm_2_0_19_481_p", csm.p_value);

    let mut diag100 = vec![vec![0_u64; 100]; 100];
    for (i, row) in diag100.iter_mut().enumerate() {
        row[i] = 1;
    }
    assert!(matches!(fisher_exact_rxc(&diag100), Err(StatsError::InvalidParameter { name: "fisher_exact_max_cells", .. })));

    for (id, rows) in [
        ("ct25", &[&[5_u64, 25, 25, 25, 25][..], &[4, 25, 25, 25, 25]][..]),
        ("ct52", &[&[5_u64, 4][..], &[25, 25], &[25, 25], &[25, 25], &[25, 25]][..]),
    ] {
        let r = run_kind(&contingency_sheet(id, rows), AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
        assert_eq!(r.checklist.iter().find(|c| c.assumption == "Minimum expected cell count").unwrap().status, ChecklistStatus::Info);
    }
    let r_inf = run_kind(
        &contingency_sheet("ct-inf", &[&[10, 0], &[0, 5]]),
        AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() }),
    )
    .unwrap();
    let rt = tab_by_id(&r_inf, "contingency-ratios");
    assert_eq!((&rt.rows[0][0], &rt.rows[1][0]), (&ResultCell::Text("∞".into()), &ResultCell::Text("∞".into())));
    let r_harm = analyze_2x2_ratios(2, 8, 7, 3, conf).unwrap();
    assert!(r_harm.nnt.unwrap() < 0.0);
    assert_close(r_harm.nnt.unwrap().abs(), r_harm.nnt_value.unwrap(), 1e-12, "signed NNT magnitude");
}
#[test]
fn pillar2_kappa_wiring_tabs_and_scalars() {
    let matrix = [vec![20_u64, 2, 1], vec![3, 18, 2], vec![0, 1, 25]];
    let sheet = contingency_sheet("ct-1", &[&[20, 2, 1], &[3, 18, 2], &[0, 1, 25]]);

    for weighting in [KappaWeighting::Unweighted, KappaWeighting::Linear, KappaWeighting::Quadratic] {
        let direct = cohens_kappa(&matrix, weighting, ConfidenceLevel::DEFAULT_95).unwrap();
        let res = run_kind(
            &sheet,
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::CohenKappa { weighting }, ..Default::default() }),
        )
        .unwrap();
        for (k, exp) in [
            ("kappa", direct.kappa),
            ("se", direct.se),
            ("z", direct.z_statistic),
            ("p_value", direct.p_value),
            ("ci_lower", direct.ci.0),
            ("ci_upper", direct.ci.1),
        ] {
            assert_close(scalar(&res, k), exp, 1e-12, k);
        }
        assert_eq!(tab_by_id(&res, "contingency-kappa").kind, ResultTabKind::MainSummary);
        assert_eq!(tab_by_id(&res, "contingency-kappa-diagnostics").kind, ResultTabKind::Diagnostics);
        assert!(res.checklist.iter().all(|c| c.remediation.is_none()));
    }

    let fleiss_counts = [vec![3_u64, 0, 0], vec![0, 3, 0], vec![2, 1, 0], vec![0, 0, 3], vec![1, 1, 1]];
    let f_sheet = contingency_sheet("ct-f", &[&[3, 0, 0], &[0, 3, 0], &[2, 1, 0], &[0, 0, 3], &[1, 1, 1]]);
    let f_direct = fleiss_kappa(&fleiss_counts, ConfidenceLevel::DEFAULT_95).unwrap();
    let f_res =
        run_kind(&f_sheet, AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FleissKappa, ..Default::default() })).unwrap();
    for (k, exp) in [
        ("kappa", f_direct.kappa),
        ("se", f_direct.se),
        ("z", f_direct.z_statistic),
        ("p_value", f_direct.p_value),
        ("ci_lower", f_direct.ci.0),
        ("ci_upper", f_direct.ci.1),
    ] {
        assert_close(scalar(&f_res, k), exp, 1e-12, k);
    }
    assert_eq!(tab_by_id(&f_res, "contingency-kappa").kind, ResultTabKind::MainSummary);
    assert_eq!(tab_by_id(&f_res, "contingency-kappa-diagnostics").kind, ResultTabKind::Diagnostics);
}
#[test]
fn pillar2_altman_nnt_all_branches() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let r_ben = analyze_2x2_ratios(40, 10, 10, 40, conf).unwrap();
    assert_eq!((r_ben.nnt_kind, r_ben.nnt_point_label.as_str()), (NntKind::Benefit, "NNTB 1.67"));
    assert_close(r_ben.nnt_value.unwrap(), 1.0 / 0.6, 1e-12, "NNTB point");
    let (lo, hi) = r_ben.nnt_ci_bounds.unwrap();
    assert!(lo < r_ben.nnt_value.unwrap() && r_ben.nnt_value.unwrap() < hi && r_ben.nnt_ci_label.starts_with("NNTB "));

    let out = run_kind(
        &contingency_sheet("ct-1", &[&[40, 10], &[10, 40]]),
        AnalysisKind::Contingency(ContingencySpec {
            compute_odds_and_risk_ratios: true,
            nnt_treatment_row: Some(0),
            nnt_outcome_column: Some(0),
            nnt_outcome_is_adverse: Some(false),
            ..Default::default()
        }),
    )
    .unwrap();
    let ratios_tab = tab_by_id(&out, "contingency-ratios");
    for pat in ["Baptista-Pike", "Koopman", "Newcombe"] {
        assert!(ratios_tab.row_labels.iter().any(|l| l.contains(pat)));
    }
    assert_eq!(*row_cell(ratios_tab, "Number needed to treat (NNT)", 0), ResultCell::Text(String::from("NNTB 1.67")));
    assert!(matches!(row_cell(ratios_tab, "Number needed to treat (NNT)", 1), ResultCell::Text(s) if s.starts_with("NNTB ")));

    // CB-073: [[10, 90], [20, 80]] (treated 10% events vs control 20% events) must never label benefit as NNTH
    // when orientation is omitted (neutral 1/|RD| + higher-risk row), and gives NNTB 10.00 when specified.
    let ct_cb073 = contingency_sheet("cb073-ct", &[&[10, 90], &[20, 80]]);
    let r_neutral =
        run_kind(&ct_cb073, AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() })).unwrap();
    let tab_neutral = tab_by_id(&r_neutral, "contingency-ratios");
    let ResultCell::Text(ref neutral_pt) = *row_cell(tab_neutral, "Number needed to treat (NNT)", 0) else {
        panic!("expected NNT text");
    };
    assert!(neutral_pt.starts_with("1/|RD| = 10.00") && neutral_pt.contains("Row 2"), "got {neutral_pt}");
    assert!(!neutral_pt.contains("NNTH"), "unspecified orientation must stay neutral: {neutral_pt}");

    let r_oriented = run_kind(
        &ct_cb073,
        AnalysisKind::Contingency(ContingencySpec {
            compute_odds_and_risk_ratios: true,
            nnt_treatment_row: Some(0),
            nnt_outcome_column: Some(0),
            nnt_outcome_is_adverse: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    let tab_oriented = tab_by_id(&r_oriented, "contingency-ratios");
    assert_eq!(*row_cell(tab_oriented, "Number needed to treat (NNT)", 0), ResultCell::Text(String::from("NNTB 10.00")));
    assert!(matches!(row_cell(tab_oriented, "Number needed to treat (NNT)", 1), ResultCell::Text(s) if s.starts_with("NNTB ")));

    let r_harm = analyze_2x2_ratios(10, 40, 40, 10, conf).unwrap();
    assert_eq!((r_harm.nnt_kind, r_harm.nnt_point_label.as_str()), (NntKind::Harm, "NNTH 1.67"));
    assert_close(r_harm.nnt_value.unwrap(), 1.0 / 0.6, 1e-12, "NNTH point");
    assert!(r_harm.nnt_ci_label.starts_with("NNTH "));

    let r_zero = analyze_2x2_ratios(10, 10, 10, 10, conf).unwrap();
    assert_eq!((r_zero.nnt_kind, r_zero.nnt_value, r_zero.nnt_point_label.as_str(), r_zero.nnt_ci_bounds), (NntKind::Infinite, None, "∞", None));
    assert!(r_zero.nnt_ci_label.starts_with("NNTH ") && r_zero.nnt_ci_label.contains(" to ∞ to NNTB "));

    let r_cross = analyze_2x2_ratios(12, 8, 10, 10, conf).unwrap();
    assert_eq!((r_cross.nnt_kind, r_cross.nnt_ci_bounds), (NntKind::Benefit, None));
    assert!(r_cross.nnt_ci_label.contains(" to ∞ to NNTB "));

    for (rd, l, h, exp_lbl) in [(0.2, 0.0, 0.4, "NNTH ∞ to ∞ to NNTB 2.50"), (-0.2, -0.4, 0.0, "NNTH 2.50 to ∞ to NNTB ∞")] {
        let (_, _, _, lbl, bounds) = altman_nnt_from_rd(rd, l, h);
        assert!(bounds.is_none() && lbl == exp_lbl);
    }
}
#[test]
fn pillar2_mcnemar_discordant_or_and_clopper_pearson_ci() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let mc = mcnemar_detailed(18, 5, conf).unwrap();
    assert_close(mc.discordant_odds_ratio.unwrap(), 18.0 / 5.0, 1e-12, "McNemar OR");
    let (p_lo, p_hi) = clopper_pearson_ci(18, 23, conf).unwrap();
    let (or_lo, or_hi) = mc.discordant_or_ci.unwrap();
    assert_close(or_lo, p_lo / (1.0 - p_lo), 1e-12, "McNemar OR CI lo");
    assert_close(or_hi, p_hi / (1.0 - p_hi), 1e-12, "McNemar OR CI hi");

    let res_inf = run_kind(
        &contingency_sheet("ct-1", &[&[20, 8], &[0, 15]]),
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::McNemarPaired, ..Default::default() }),
    )
    .unwrap();
    let mc_tab = tab_by_id(&res_inf, "contingency-mcnemar");
    assert_eq!(mc_tab.rows[1][0], ResultCell::Text(String::from("∞")));
    assert!(matches!(mc_tab.rows[1][1], ResultCell::ConfidenceInterval { lower: CiBound::Finite(l), upper: CiBound::Open, .. } if l > 0.0));

    let mc_zero = mcnemar_detailed(0, 8, conf).unwrap();
    assert_eq!(mc_zero.discordant_odds_ratio, Some(0.0));
    let (z_lo, z_hi) = mc_zero.discordant_or_ci.unwrap();
    assert!(z_lo == 0.0 && z_hi.is_finite() && z_hi > 0.0);

    let mc_none = mcnemar_detailed(0, 0, conf).unwrap();
    assert_eq!((mc_none.discordant_odds_ratio, mc_none.exact_p_value), (None, 1.0));
}
#[test]
fn pillar2_parts_of_whole_custom_expected_proportions_and_validation() {
    let sheet = parts_sheet("pow-1", &[("Yellow Round", 315.0), ("Yellow Wrinkled", 101.0), ("Green Round", 108.0), ("Green Wrinkled", 32.0)]);
    let res = run_kind(
        &sheet,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
            expected_proportions: Some(vec![9.0, 3.0, 3.0, 1.0]),
            ..Default::default()
        }),
    )
    .unwrap();
    let oracles = contingency_oracles();
    oracles.assert_assertion("mendel_gof_and_binomial_sterne", "mendel_chi2", scalar(&res, "Goodness-of-fit chi-square"));
    oracles.assert_assertion("mendel_gof_and_binomial_sterne", "mendel_g2", scalar(&res, "Likelihood-ratio G-squared"));
    assert_eq!(tab_by_id(&res, "parts-gof-categories").rows.len(), 4);

    for bad in [vec![0.5, 0.5], vec![0.3, 0.3, 0.4, -0.1], vec![0.0, 0.0, 0.0, 0.0], vec![1.0, 1.0, 1.0, 0.0]] {
        assert!(run_kind(&sheet, AnalysisKind::Contingency(ContingencySpec { expected_proportions: Some(bad), ..Default::default() })).is_err());
    }
}
#[test]
fn pillar2_exact_binomial_all_table_inputs_p_methods_and_cis() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let asym = exact_binomial_test(0, 10, 0.2, conf).unwrap();
    assert_close(asym.p_value_lower, 0.8_f64.powi(10), 1e-12, "lower P(X<=0)");
    let oracles = contingency_oracles();
    oracles.assert_assertion("mendel_gof_and_binomial_sterne", "binom_0_10_02_sterne", asym.p_value_sterne);
    assert_close(asym.p_value_doubled_tail, 2.0 * 0.8_f64.powi(10), 1e-12, "doubled tail P");

    let kind =
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::ExactBinomial, null_proportion: Some(0.3), ..Default::default() });
    let pow_sheet = parts_sheet("src", &[("Success", 7.0), ("Failure", 3.0)]);
    let ct_1x2 = contingency_sheet("src", &[&[7, 3]]);
    let ct_2x1 = contingency_sheet("src", &[&[7], &[3]]);
    let col_bin = col_sheet("src", &[("Outcome", &[1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0])]);

    let direct = exact_binomial_test(7, 10, 0.3, conf).unwrap();
    let (cp, ws, ac) = (clopper_pearson_ci(7, 10, conf).unwrap(), wilson_score_ci(7, 10, conf), agresti_coull_ci(7, 10, conf));
    for sh in [&pow_sheet, &ct_1x2, &ct_2x1, &col_bin] {
        let res = run_kind(sh, kind.clone()).unwrap();
        for (k, exp) in [
            ("proportion", 0.7),
            ("p_value", direct.p_value_sterne),
            ("p_value_doubled_tail", direct.p_value_doubled_tail),
            ("clopper_pearson_lower", cp.0),
            ("clopper_pearson_upper", cp.1),
            ("wilson_lower", ws.0),
            ("wilson_upper", ws.1),
            ("agresti_coull_lower", ac.0),
            ("agresti_coull_upper", ac.1),
        ] {
            assert_close(scalar(&res, k), exp, 1e-12, k);
        }
        assert_eq!(tab_by_id(&res, "exact-binomial-main").kind, ResultTabKind::MainSummary);
        assert_eq!(tab_by_id(&res, "exact-binomial-cis").kind, ResultTabKind::ParametersAndConfidenceIntervals);
        assert_eq!(tab_by_id(&res, "exact-binomial-diagnostics").kind, ResultTabKind::Diagnostics);
    }

    assert!(matches!(run_kind(&col_sheet("src", &[("Outcome", &[0.0, 1.0, 2.0])]), kind), Err(StatsError::InvalidParameter { .. })));
    for bad_p in [0.0, 1.0, -0.2, 1.5] {
        let bad_k = AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::ExactBinomial,
            null_proportion: Some(bad_p),
            ..Default::default()
        });
        assert!(matches!(run_kind(&pow_sheet, bad_k), Err(StatsError::InvalidParameter { .. })));
    }
    assert!(
        AnalysisSpec::new(
            SheetId::new("r-badp-nan"),
            SheetId::new("src"),
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::ExactBinomial,
                null_proportion: Some(f64::NAN),
                ..Default::default()
            }),
        )
        .is_err()
    );
}

#[test]
fn d1_contingency_reciprocal_or_percentages_and_large_n_fallback() {
    use curvebook_doc::{CiBound, RuntimePValueMethod};
    use curvebook_stats_categorical::categorical::analyze_2x2_ratios;

    let oracles = contingency_oracles();
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Reciprocal OR and inverted CI bounds on [[14, 6], [5, 15]].
    let ratios = analyze_2x2_ratios(14, 6, 5, 15, conf).unwrap();
    let rec_or = ratios.reciprocal_odds_ratio.unwrap();
    let (or_lo, or_hi) = ratios.or_baptista_pike_ci.unwrap();
    let (rec_lo, rec_hi) = ratios.reciprocal_or_ci.unwrap();
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "reciprocal_or", rec_or);
    assert_close(rec_lo, 1.0 / or_hi, 1e-12, "1/OR CI lower");
    assert_close(rec_hi, 1.0 / or_lo, 1e-12, "1/OR CI upper");

    // Zero-cell edge cases: OR = 0 => 1/OR = +inf, CI upper = +inf; OR = +inf => 1/OR = 0, CI lower = 0.
    let zero_a = analyze_2x2_ratios(0, 10, 5, 15, conf).unwrap();
    assert_eq!(zero_a.odds_ratio, Some(0.0));
    assert_eq!(zero_a.reciprocal_odds_ratio, Some(f64::INFINITY));
    let (z_lo, z_hi) = zero_a.reciprocal_or_ci.unwrap();
    assert!(z_lo.is_finite() && z_lo > 0.0 && z_hi.is_infinite() && z_hi.is_sign_positive());

    let zero_b = analyze_2x2_ratios(10, 0, 5, 15, conf).unwrap();
    assert_eq!(zero_b.odds_ratio, Some(f64::INFINITY));
    assert_eq!(zero_b.reciprocal_odds_ratio, Some(0.0));
    let (inf_lo, inf_hi) = zero_b.reciprocal_or_ci.unwrap();
    assert_eq!(inf_lo, 0.0);
    assert!(inf_hi.is_finite() && inf_hi > 0.0);

    // 2. ResultSheet: 1/OR row + Row/Col/Total % sub-tables (including 0-denominator Empty guard).
    let fisher_with_ratios = AnalysisKind::Contingency(ContingencySpec {
        method: ContingencyMethod::FisherExact,
        compute_odds_and_risk_ratios: true,
        ..Default::default()
    });
    let sh = run_kind(&contingency_sheet("ct-r34", &[&[14, 6], &[5, 15]]), fisher_with_ratios.clone()).unwrap();
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "reciprocal_or", scalar(&sh, "Reciprocal odds ratio"));
    let ratios_tab = tab_by_id(&sh, "contingency-ratios");
    let rec_row_idx = ratios_tab.row_labels.iter().position(|l| l == "Reciprocal of odds ratio (1/OR)").unwrap();
    match &ratios_tab.rows[rec_row_idx][0] {
        ResultCell::Number { value, .. } => oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "reciprocal_or", *value),
        other => panic!("expected numeric 1/OR cell, got {other:?}"),
    }
    match &ratios_tab.rows[rec_row_idx][1] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
            assert_close(*lo, rec_lo, 1e-12, "sheet 1/OR CI lower");
            assert_close(*hi, rec_hi, 1e-12, "sheet 1/OR CI upper");
        }
        other => panic!("expected finite CI for 1/OR, got {other:?}"),
    }

    let pct_row = tab_by_id(&sh, "contingency-pct-row");
    let pct_col = tab_by_id(&sh, "contingency-pct-col");
    let pct_tot = tab_by_id(&sh, "contingency-pct-total");
    let cell_num = |c: &ResultCell| match c {
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected number cell, got {other:?}"),
    };
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "row_pct_00", cell_num(&pct_row.rows[0][0]));
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "col_pct_00", cell_num(&pct_col.rows[0][0]));
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "total_pct_11", cell_num(&pct_tot.rows[1][1]));

    // Padded zero row/column produces Empty cells where denominator == 0 without failing float sanitization.
    let sh_pad = run_kind(&contingency_sheet("ct-pad", &[&[10, 0, 5], &[0, 0, 0], &[4, 0, 6]]), ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert_eq!(tab_by_id(&sh_pad, "contingency-pct-row").rows[1][0], ResultCell::Empty);
    assert_eq!(tab_by_id(&sh_pad, "contingency-pct-col").rows[0][1], ResultCell::Empty);

    // Zero-cell table sheet sanitization: +inf 1/OR renders as "∞" text and CI upper as CiBound::Open.
    let sh_zero_a = run_kind(&contingency_sheet("ct-za", &[&[0, 10], &[5, 15]]), fisher_with_ratios).unwrap();
    let rt_za = tab_by_id(&sh_zero_a, "contingency-ratios");
    let rec_idx_za = rt_za.row_labels.iter().position(|l| l == "Reciprocal of odds ratio (1/OR)").unwrap();
    assert_eq!(rt_za.rows[rec_idx_za][0], ResultCell::Text(String::from("∞")));
    assert!(matches!(rt_za.rows[rec_idx_za][1], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Open }));

    // 3. Automatic Fisher-to-Chi-square fallback when N > 1_000_000.
    let sh_big =
        run_kind(&contingency_sheet("ct-big", &[&[300_000, 200_000], &[299_000, 201_001]]), ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert_eq!(sh_big.p_value_method, Some(RuntimePValueMethod::AsymptoticChiSquare));
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "large_n_chi2", scalar(&sh_big, "Chi-square"));
    oracles.assert_assertion("reciprocal_or_percentages_and_large_n_fallback", "large_n_p", scalar(&sh_big, "Chi-square P value"));
    let main_tab = tab_by_id(&sh_big, "contingency-main");
    assert!(main_tab.footnotes.iter().any(|f| f.contains("1,000,000")));
    assert!(sh_big.checklist.iter().any(|c| c.assumption == "Fisher exact large-N fallback"));
}

#[test]
fn contingency_selected_data_sets_skips_unselected_column() {
    let ct_full = contingency_sheet("ctf", &[&[30, 999, 12], &[10, 1, 28]]);
    let ct_ref = contingency_sheet("ctr", &[&[30, 12], &[10, 28]]);
    assert_eq!(
        scalar(&run_kind_sel(&ct_full, AnalysisKind::Contingency(ContingencySpec::default()), vec![0, 2]).unwrap(), "Chi-square"),
        scalar(&run_kind(&ct_ref, AnalysisKind::Contingency(ContingencySpec::default())).unwrap(), "Chi-square")
    );
}

#[test]
fn categorical_sheet_accounting_and_excluded_cell_warnings() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, PartsOfWholeTable, TableArchetype};

    // 1. All 6 ResultSheet builders populate observation_accounting and warn when excluded contingency cells are coerced to 0.
    let mut ct = ContingencyTable::new(2, 2).unwrap();
    ct.data_sets[0].cells[0][0] = Cell::number(15.0);
    ct.data_sets[1].cells[0][0] = Cell::excluded_number(99.0);
    ct.data_sets[0].cells[1][0] = Cell::number(8.0);
    ct.data_sets[1].cells[1][0] = Cell::number(20.0);
    let ds_ct = DataSheet::new(SheetId::new("ct-excl"), "CT Excl", TableArchetype::Contingency(ct)).unwrap();
    for method in [
        ContingencyMethod::PearsonChiSquare { yates_continuity: false },
        ContingencyMethod::McNemarPaired,
        ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted },
    ] {
        let rs = run_kind(&ds_ct, ct_kind(method)).unwrap();
        let acc = rs.observation_accounting.as_ref().expect("contingency builder must populate observation_accounting");
        assert_eq!((acc.analyzed, acc.excluded_cells, acc.ignored_non_numeric_cells), (3, 1, 0));
        let warn = rs.checklist.iter().find(|c| c.assumption == "Excluded contingency cells").expect("excluded contingency warning");
        assert_eq!(warn.status, ChecklistStatus::Warn);
    }

    // Fleiss' kappa (each row must sum to equal rater count m = 4; exclude a zero-effect cell in row 1 col 2).
    let mut fk_ct = ContingencyTable::new(3, 2).unwrap();
    for (r, row) in [[4.0, 0.0, 0.0], [2.0, 2.0, 0.0]].iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            fk_ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    fk_ct.data_sets[2].cells[1][0] = Cell::excluded_number(7.0);
    let ds_fk = DataSheet::new(SheetId::new("fk-excl"), "FK Excl", TableArchetype::Contingency(fk_ct)).unwrap();
    let rs_fk = run_kind(&ds_fk, ct_kind(ContingencyMethod::FleissKappa)).unwrap();
    let acc_fk = rs_fk.observation_accounting.as_ref().expect("Fleiss kappa accounting");
    assert_eq!((acc_fk.analyzed, acc_fk.excluded_cells), (5, 1));
    assert!(rs_fk.checklist.iter().any(|c| c.assumption == "Excluded contingency cells" && c.status == ChecklistStatus::Warn));

    // Exact binomial on Contingency (1x2 with excluded cell), PartsOfWhole (with excluded + text), and Column (binary with excluded + text).
    let mut eb_ct = ContingencyTable::new(2, 1).unwrap();
    eb_ct.data_sets[0].cells[0][0] = Cell::number(10.0);
    eb_ct.data_sets[1].cells[0][0] = Cell::excluded_number(5.0);
    let ds_eb_ct = DataSheet::new(SheetId::new("eb-ct"), "EB CT", TableArchetype::Contingency(eb_ct)).unwrap();
    let rs_eb_ct = run_kind(&ds_eb_ct, ct_kind(ContingencyMethod::ExactBinomial)).unwrap();
    let acc_eb_ct = rs_eb_ct.observation_accounting.as_ref().expect("exact binomial contingency accounting");
    assert_eq!((acc_eb_ct.analyzed, acc_eb_ct.excluded_cells), (1, 1));
    assert!(rs_eb_ct.checklist.iter().any(|c| c.assumption == "Excluded contingency cells" && c.status == ChecklistStatus::Warn));

    let mut pow = PartsOfWholeTable::new(1, 4).unwrap();
    pow.slice_labels = vec!["A".into(), "B".into(), "Excl".into(), "Note".into()];
    pow.data_sets[0].cells[0][0] = Cell::number(12.0);
    pow.data_sets[0].cells[1][0] = Cell::number(8.0);
    pow.data_sets[0].cells[2][0] = Cell::excluded_number(4.0);
    pow.data_sets[0].cells[3][0] = Cell::text("ignored");
    let ds_pow = DataSheet::new(SheetId::new("pow-acc"), "PoW Acc", TableArchetype::PartsOfWhole(pow)).unwrap();
    let rs_eb_pow = run_kind(&ds_pow, ct_kind(ContingencyMethod::ExactBinomial)).unwrap();
    let acc_eb_pow = rs_eb_pow.observation_accounting.as_ref().expect("exact binomial PoW accounting");
    assert_eq!((acc_eb_pow.analyzed, acc_eb_pow.excluded_cells, acc_eb_pow.ignored_non_numeric_cells), (2, 1, 1));
    assert!(rs_eb_pow.checklist.iter().any(|c| c.assumption == "Excluded cells"));

    let rs_gof = run_kind(&ds_pow, ct_kind(ContingencyMethod::PearsonChiSquare { yates_continuity: false })).unwrap();
    let acc_gof = rs_gof.observation_accounting.as_ref().expect("PoW GOF accounting");
    assert_eq!((acc_gof.analyzed, acc_gof.excluded_cells, acc_gof.ignored_non_numeric_cells), (2, 1, 1));
    assert!(rs_gof.checklist.iter().any(|c| c.assumption == "Excluded cells"));

    let mut bin_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5).unwrap();
    bin_col.data_sets[0].cells[0][0] = Cell::number(1.0);
    bin_col.data_sets[0].cells[1][0] = Cell::number(0.0);
    bin_col.data_sets[0].cells[2][0] = Cell::number(1.0);
    bin_col.data_sets[0].cells[3][0] = Cell::excluded_number(0.0);
    bin_col.data_sets[0].cells[4][0] = Cell::text("NA");
    let ds_col = DataSheet::new(SheetId::new("eb-col"), "EB Col", TableArchetype::Column(bin_col)).unwrap();
    let rs_eb_col = run_kind(&ds_col, ct_kind(ContingencyMethod::ExactBinomial)).unwrap();
    let acc_eb_col = rs_eb_col.observation_accounting.as_ref().expect("exact binomial binary column accounting");
    assert_eq!((acc_eb_col.analyzed, acc_eb_col.excluded_cells, acc_eb_col.ignored_non_numeric_cells), (3, 1, 1));
}

#[test]
fn categorical_scalars_barnard_p_mcnemar_reg_beta_and_rxc_fallback() {
    use curvebook_doc::RuntimePValueMethod;

    // 1. Scalar gating in append_2x2_ratios_tab & G-squared P / Cochran-Armitage scalars.
    let s2x2 = contingency_sheet("s2x2-sc", &[&[18, 2], &[4, 16]]);
    let diag_only = run_kind(
        &s2x2,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_odds_and_risk_ratios: false,
            compute_sensitivity_specificity: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(scalar_opt(&diag_only, "Odds ratio", None), None);
    assert_eq!(scalar_opt(&diag_only, "Reciprocal odds ratio", None), None);
    assert_eq!(scalar_opt(&diag_only, "Relative risk", None), None);
    assert_eq!(scalar_opt(&diag_only, "Risk difference", None), None);
    assert_eq!(scalar_opt(&diag_only, "NNT", None), None);
    assert_close(scalar(&diag_only, "Sensitivity"), 18.0 / 22.0, 1e-12, "Sensitivity scalar");
    assert_close(scalar(&diag_only, "Specificity"), 16.0 / 18.0, 1e-12, "Specificity scalar");
    assert_close(scalar(&diag_only, "PPV"), 18.0 / 20.0, 1e-12, "PPV scalar");
    assert_close(scalar(&diag_only, "NPV"), 16.0 / 20.0, 1e-12, "NPV scalar");
    assert!(scalar_opt(&diag_only, "G-squared P value", None).is_some());

    let ratios_only = run_kind(
        &s2x2,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::LikelihoodRatioG2,
            compute_odds_and_risk_ratios: true,
            compute_sensitivity_specificity: false,
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(scalar_opt(&ratios_only, "Odds ratio", None).is_some());
    assert_eq!(scalar_opt(&ratios_only, "Sensitivity", None), None);
    assert_eq!(scalar_opt(&ratios_only, "Specificity", None), None);
    assert_eq!(scalar_opt(&ratios_only, "PPV", None), None);
    assert_eq!(scalar_opt(&ratios_only, "NPV", None), None);

    let ca_sh = contingency_sheet("ca-sc", &[&[2, 18], &[8, 12], &[16, 4]]);
    let ca_rs = run_kind(&ca_sh, ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
    assert!(scalar_opt(&ca_rs, "G-squared P value", None).is_some());
    assert!(scalar_opt(&ca_rs, "Cochran-Armitage Z", None).is_some());
    assert!(scalar_opt(&ca_rs, "Cochran-Armitage P", None).is_some());

    // 3. Barnard exact tiny P-value checklist uses adaptive formatting (< 0.0001, never 0.0000).
    let barnard_extreme = run_kind(&contingency_sheet("br-ext", &[&[40, 0], &[0, 40]]), ct_kind(ContingencyMethod::BarnardExact)).unwrap();
    let br_item =
        barnard_extreme.checklist.iter().find(|c| c.assumption == "Barnard unconditional nuisance maximization").expect("Barnard checklist item");
    let br_metric = br_item.diagnostic_metric.as_deref().unwrap_or("");
    assert!(br_metric.contains("max P < 0.0001"), "tiny Barnard P must not collapse to 0.0000: {br_metric}");

    // 4. O(1) reg_beta McNemar edge cases and large discordant counts.
    assert_eq!(mcnemar_test(0, 0).unwrap(), (0.0, 1.0));
    let (chi2_zero, p_zero) = mcnemar_test(0, 10).unwrap();
    assert_close(chi2_zero, 81.0 / 10.0, 1e-12, "McNemar (0,10) chi2");
    assert_close(p_zero, 2.0 / 1024.0, 1e-12, "McNemar (0,10) exact P = 2 * 2^-10");
    let (chi2_big, p_big) = run_with_timeout(Duration::from_secs(2), || mcnemar_test(5_001_000, 4_999_000)).unwrap();
    assert_close(chi2_big, 1999.0_f64.powi(2) / 10_000_000.0, 1e-12, "McNemar large-N chi2");
    assert!((0.0..1.0).contains(&p_big));
    let p_norm_approx = 2.0 * norm_sf(2000.0 / (10_000_000.0_f64).sqrt());
    assert_close(p_big, p_norm_approx, 1e-3, "McNemar large-N exact P agrees with normal approx");

    // 5. CB-1354: R x C Fisher exact boundary at N = 50,000 (Monte Carlo) vs N = 50,001 (chi-square fallback).
    let rxc_at_cap = contingency_sheet("rxc-50k", &[&[6_000, 6_000, 6_000], &[6_000, 6_000, 6_000], &[5_000, 5_000, 4_000]]);
    let rs_50k = run_kind(&rxc_at_cap, ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert!(matches!(rs_50k.p_value_method, Some(RuntimePValueMethod::MonteCarloPermutation { .. })));

    let rxc_over_cap = contingency_sheet("rxc-50k1", &[&[6_000, 6_000, 6_000], &[6_000, 6_000, 6_000], &[5_000, 5_000, 4_001]]);
    let rs_50k1 = run_kind(&rxc_over_cap, ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert_eq!(rs_50k1.p_value_method, Some(RuntimePValueMethod::AsymptoticChiSquare));
    let main_50k1 = tab_by_id(&rs_50k1, "contingency-main");
    assert_eq!(main_50k1.row_labels[0], "Pearson chi-square (Fisher large-N fallback)");
    assert!(main_50k1.footnotes.iter().any(|f| f.contains("50,000")));
    assert!(rs_50k1.checklist.iter().any(|c| c.assumption == "Fisher exact large-N fallback"));

    // 2x2 table with N = 60,000 stays ExactHypergeometric (threshold is 1,000,000 for 2x2).
    let s2x2_60k = contingency_sheet("ct-2x2-60k", &[&[15_000, 15_000], &[15_000, 15_000]]);
    let rs_2x2_60k = run_kind(&s2x2_60k, ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert_eq!(rs_2x2_60k.p_value_method, Some(RuntimePValueMethod::ExactHypergeometric));
}

#[test]
fn fisher_rxc_cell_cap_fallback_binomial_sterne_large_n_and_mcnemar_titles() {
    use curvebook_doc::{Cell, ContingencyTable, DataSheet, RuntimePValueMethod, TableArchetype};
    use curvebook_stats_categorical::categorical::exact_binomial_test;

    // 1. 65x65 table (4,225 cells > 4,096) with N = 4,225 (<= 50,000) falls back to Pearson chi-square.
    let row_data = vec![1_u64; 65];
    let rows_ref: Vec<&[u64]> = (0..65).map(|_| row_data.as_slice()).collect();
    let big_cells = contingency_sheet("rxc-65x65", &rows_ref);
    let rs_cells = run_kind(&big_cells, ct_kind(ContingencyMethod::FisherExact)).unwrap();
    assert_eq!(rs_cells.p_value_method, Some(RuntimePValueMethod::AsymptoticChiSquare));
    let main_cells = tab_by_id(&rs_cells, "contingency-main");
    assert_eq!(main_cells.row_labels[0], "Pearson chi-square (Fisher large-table fallback)");
    assert!(main_cells.footnotes.iter().any(|f| f.contains("4,096")));
    assert!(rs_cells.checklist.iter().any(|c| c.assumption == "Fisher exact large-table fallback"));

    // 2. Exact binomial Sterne tie tolerance in log space includes symmetric mirror outcome at large n.
    let bin_sym = exact_binomial_test(249_500, 500_000, 0.5, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_close(bin_sym.p_value_sterne, bin_sym.p_value_doubled_tail, 1e-12, "large-n symmetric Sterne P must include mirror outcome");

    // 3. McNemar 2x2 ratios tab uses actual table row/column titles rather than hardcoded Row 1/Row 2/Column 1.
    let mut table = ContingencyTable::new(2, 2).unwrap();
    table.row_titles = vec![String::from("Before Drug"), String::from("After Drug")];
    table.data_sets[0].title = String::from("Positive");
    table.data_sets[1].title = String::from("Negative");
    table.data_sets[0].cells[0][0] = Cell::number(30.0);
    table.data_sets[1].cells[0][0] = Cell::number(18.0);
    table.data_sets[0].cells[1][0] = Cell::number(6.0);
    table.data_sets[1].cells[1][0] = Cell::number(46.0);
    let mc_sheet = DataSheet::new(SheetId::new("mcnemar-labels"), "McNemar Labels", TableArchetype::Contingency(table)).unwrap();
    let mc_kind = AnalysisKind::Contingency(ContingencySpec {
        method: ContingencyMethod::McNemarPaired,
        compute_odds_and_risk_ratios: true,
        compute_sensitivity_specificity: false,
        diagnostic_ci_method: curvebook_doc::DiagnosticCiMethod::Wilson,
        compute_phi_and_cramers_v: true,
        expected_proportions: None,
        expected_input_mode: None,
        null_proportion: None,
        nnt_treatment_row: None,
        nnt_outcome_column: None,
        nnt_outcome_is_adverse: None,
    });
    let mc_res = run_kind(&mc_sheet, mc_kind).unwrap();
    let ratios_tab = tab_by_id(&mc_res, "contingency-ratios");
    let has_custom_labels = ratios_tab.footnotes.iter().any(|f| f.contains("Before Drug") && f.contains("After Drug") && f.contains("Positive"))
        || ratios_tab
            .rows
            .iter()
            .flat_map(|r| r.iter())
            .any(|c| matches!(c, ResultCell::Text(s) if s.contains("Before Drug") || s.contains("Positive")));
    assert!(has_custom_labels, "McNemar 2x2 ratios tab must use table row/column titles: footnotes={:?}", ratios_tab.footnotes);
    assert!(!ratios_tab.footnotes.iter().any(|f| f.contains("Row 1") || f.contains("Column 1")));
}

#[test]
fn diagnostic_2x2_clopper_pearson_cis_match_r_4_6_1_oracle_and_edge_cases() {
    use curvebook_doc::DiagnosticCiMethod;
    use curvebook_stats_categorical::categorical::{analyze_2x2_ratios, clopper_pearson_ci};
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str(
        "crates/stats/tests/oracles/diagnostic_and_rm_hf.json",
        include_str!("../../../stats/tests/oracles/diagnostic_and_rm_hf.json"),
    )
    .expect("valid diagnostic_and_rm_hf.json");

    for case_id in [
        "diagnostic_cp_standard_95",
        "diagnostic_cp_standard_99",
        "diagnostic_cp_zero_top_left_95",
        "diagnostic_cp_perfect_diag_95",
        "diagnostic_cp_zero_col1_95",
        "diagnostic_cp_zero_col2_95",
    ] {
        let case = oracles.case(case_id).unwrap();
        let a = case.input_i64(&oracles.file, "a").unwrap() as u64;
        let b = case.input_i64(&oracles.file, "b").unwrap() as u64;
        let c = case.input_i64(&oracles.file, "c").unwrap() as u64;
        let d = case.input_i64(&oracles.file, "d").unwrap() as u64;
        let conf = ConfidenceLevel::from_percent(case.input_f64(&oracles.file, "confidence_percent").unwrap()).unwrap();

        let res = analyze_2x2_ratios(a, b, c, d, conf).unwrap();
        let mut actuals = vec![
            ("ppv", ActualValue::from(res.ppv)),
            ("ppv_cp_lo", ActualValue::from(res.ppv_clopper_pearson_ci.0)),
            ("ppv_cp_hi", ActualValue::from(res.ppv_clopper_pearson_ci.1)),
            ("npv", ActualValue::from(res.npv)),
            ("npv_cp_lo", ActualValue::from(res.npv_clopper_pearson_ci.0)),
            ("npv_cp_hi", ActualValue::from(res.npv_clopper_pearson_ci.1)),
        ];
        if a + c > 0 {
            let (s_lo, s_hi) = res.sensitivity_clopper_pearson_ci.expect("sens CP CI");
            actuals.push(("sensitivity", ActualValue::from(res.sensitivity.unwrap())));
            actuals.push(("sens_cp_lo", ActualValue::from(s_lo)));
            actuals.push(("sens_cp_hi", ActualValue::from(s_hi)));
        } else {
            assert!(res.sensitivity.is_none() && res.sensitivity_clopper_pearson_ci.is_none());
        }
        if b + d > 0 {
            let (sp_lo, sp_hi) = res.specificity_clopper_pearson_ci.expect("spec CP CI");
            actuals.push(("specificity", ActualValue::from(res.specificity.unwrap())));
            actuals.push(("spec_cp_lo", ActualValue::from(sp_lo)));
            actuals.push(("spec_cp_hi", ActualValue::from(sp_hi)));
        } else {
            assert!(res.specificity.is_none() && res.specificity_clopper_pearson_ci.is_none());
        }
        oracles.assert_case(case_id, &actuals);
    }

    // Direct n = 0 edge cases.
    assert_eq!(clopper_pearson_ci(0, 0, ConfidenceLevel::DEFAULT_95).unwrap(), (0.0, 1.0));
    assert!(matches!(analyze_2x2_ratios(0, 0, 5, 5, ConfidenceLevel::DEFAULT_95), Err(StatsError::EmptyInput)));

    // End-to-end sheet switches between Wilson (default) and Clopper-Pearson exact CIs.
    use curvebook_doc::{Cell, ContingencyTable, DataSheet, TableArchetype};
    let mut tbl = ContingencyTable::new(2, 2).unwrap();
    tbl.data_sets[0].cells[0][0] = Cell::number(42.0);
    tbl.data_sets[1].cells[0][0] = Cell::number(8.0);
    tbl.data_sets[0].cells[1][0] = Cell::number(5.0);
    tbl.data_sets[1].cells[1][0] = Cell::number(45.0);
    let sheet = DataSheet::new(SheetId::new("diag-cp"), "Diag CP", TableArchetype::Contingency(tbl)).unwrap();

    let rs_wilson = run_kind(
        &sheet,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_sensitivity_specificity: true,
            ..ContingencySpec::default()
        }),
    )
    .unwrap();
    let rs_cp = run_kind(
        &sheet,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_sensitivity_specificity: true,
            diagnostic_ci_method: DiagnosticCiMethod::ClopperPearson,
            ..ContingencySpec::default()
        }),
    )
    .unwrap();
    let tab_w = tab_by_id(&rs_wilson, "contingency-ratios");
    let tab_cp = tab_by_id(&rs_cp, "contingency-ratios");
    assert!(tab_w.row_labels.iter().any(|l| l == "Sensitivity (Wilson CI)"));
    assert!(tab_cp.row_labels.iter().any(|l| l == "Sensitivity (Clopper-Pearson CI)"));
    assert!(tab_cp.row_labels.iter().any(|l| l == "Specificity (Clopper-Pearson CI)"));
    assert!(tab_cp.row_labels.iter().any(|l| l == "PPV (Clopper-Pearson CI)"));
    assert!(tab_cp.row_labels.iter().any(|l| l == "NPV (Clopper-Pearson CI)"));

    // Verify exact sheet CI bounds match R 4.6.1 binom.test oracle for standard 95% case.
    let extract_ci = |tab: &curvebook_doc::ResultTab, label: &str| -> (f64, f64) {
        let idx = tab.row_labels.iter().position(|l| l == label).unwrap();
        match tab.rows[idx][1] {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => (lo, hi),
            ref other => panic!("expected finite CI for {label}, got {other:?}"),
        }
    };
    let (s_lo, s_hi) = extract_ci(tab_cp, "Sensitivity (Clopper-Pearson CI)");
    let (sp_lo, sp_hi) = extract_ci(tab_cp, "Specificity (Clopper-Pearson CI)");
    let (p_lo, p_hi) = extract_ci(tab_cp, "PPV (Clopper-Pearson CI)");
    let (n_lo, n_hi) = extract_ci(tab_cp, "NPV (Clopper-Pearson CI)");
    let sc = |k: &str| rs_cp.scalars.iter().find(|s| s.key == k).unwrap().value;
    oracles.assert_case(
        "diagnostic_cp_standard_95",
        &[
            ("sensitivity", ActualValue::from(sc("Sensitivity"))),
            ("specificity", ActualValue::from(sc("Specificity"))),
            ("ppv", ActualValue::from(sc("PPV"))),
            ("npv", ActualValue::from(sc("NPV"))),
            ("sens_cp_lo", ActualValue::from(s_lo)),
            ("sens_cp_hi", ActualValue::from(s_hi)),
            ("spec_cp_lo", ActualValue::from(sp_lo)),
            ("spec_cp_hi", ActualValue::from(sp_hi)),
            ("ppv_cp_lo", ActualValue::from(p_lo)),
            ("ppv_cp_hi", ActualValue::from(p_hi)),
            ("npv_cp_lo", ActualValue::from(n_lo)),
            ("npv_cp_hi", ActualValue::from(n_hi)),
        ],
    );
}

#[test]
fn contingency_percentages_as_counts_warning_and_decimal_rejection() {
    use curvebook_doc::{
        Cell, ChecklistStatus, ContingencyMethod, ContingencySpec, ContingencyTable, DataSheet, DocError, TableArchetype, TableKind,
    };
    use curvebook_stats_core::error::StatsError;

    // 1. Positive (rows total 100 — e.g. genuine n = 100 per arm or entered row percentages):
    // analysis SUCCEEDS non-blocking and emits dismissible Warn phrased as a question.
    let sh_row = contingency_sheet("pct-rows", &[&[30, 70], &[55, 45]]);
    let rs_row = run_kind(&sh_row, AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..Default::default() }))
        .expect("genuine n = 100 per row must still succeed");
    assert!(rs_row.lookup_scalar("Fisher's exact P", None).is_some());
    let warn_row =
        rs_row.checklist.iter().find(|c| c.assumption == "Possible percentages entered as counts").expect("expected row-percentage warning");
    assert_eq!(warn_row.status, ChecklistStatus::Warn);
    assert_eq!(warn_row.diagnostic_metric.as_deref(), Some("row totals: 100, 100"));
    assert_eq!(
        warn_row.explanation,
        "Every row totals ~100 — are these raw counts rather than percentages? Contingency tests require raw counts, not percentages."
    );

    // 2. Positive (rounded row totals in 99..=101): also triggers row warning.
    let sh_round = contingency_sheet("pct-round", &[&[33, 66], &[51, 50]]);
    let rs_round = run_kind(&sh_round, AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
    assert!(rs_round.checklist.iter().any(|c| c.assumption == "Possible percentages entered as counts" && c.status == ChecklistStatus::Warn));

    // 3. Positive (columns total 100, rows do not): column variant.
    let sh_col = contingency_sheet("pct-cols", &[&[40, 65], &[60, 35]]);
    let rs_col = run_kind(&sh_col, AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
    let warn_col = rs_col.checklist.iter().find(|c| c.assumption == "Possible percentages entered as counts").expect("expected column warning");
    assert_eq!(warn_col.diagnostic_metric.as_deref(), Some("column totals: 100, 100"));
    assert_eq!(
        warn_col.explanation,
        "Every column totals ~100 — are these raw counts rather than percentages? Contingency tests require raw counts, not percentages."
    );

    // 4. Positive (both rows and columns total 100): row-and-column variant.
    let sh_both = contingency_sheet("pct-both", &[&[40, 60], &[60, 40]]);
    let rs_both = run_kind(&sh_both, AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
    let warn_both = rs_both.checklist.iter().find(|c| c.assumption == "Possible percentages entered as counts").expect("expected both warning");
    assert_eq!(warn_both.diagnostic_metric.as_deref(), Some("row totals: 100, 100; column totals: 100, 100"));
    assert_eq!(
        warn_both.explanation,
        "Every row and column totals ~100 — are these raw counts rather than percentages? Contingency tests require raw counts, not percentages."
    );

    // 5. Negative: ordinary raw counts and mixed totals (one row 100, another 50) emit NO warning.
    for (id, rows) in [("raw-ok", [&[12_u64, 28][..], &[25, 15][..]]), ("mixed-ok", [&[40_u64, 60][..], &[20, 30][..]])] {
        let sh = contingency_sheet(id, &rows);
        let rs = run_kind(&sh, AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
        assert!(rs.checklist.iter().all(|c| c.assumption != "Possible percentages entered as counts"), "{id}: must not warn");
    }

    // 6. Decimal values rejected with clear percentages/decimals explanation.
    let mut ct_dec = ContingencyTable::new(2, 2).unwrap();
    ct_dec.data_sets[0].cells[0][0] = Cell::number(34.5);
    ct_dec.data_sets[1].cells[0][0] = Cell::number(65.5);
    ct_dec.data_sets[0].cells[1][0] = Cell::number(50.0);
    ct_dec.data_sets[1].cells[1][0] = Cell::number(50.0);
    let sh_dec = DataSheet::new("pct-dec", "pct-dec", TableArchetype::Contingency(ct_dec)).unwrap();
    let err = run_kind(&sh_dec, AnalysisKind::Contingency(ContingencySpec::default())).expect_err("decimal counts must be rejected");
    match err {
        StatsError::Doc(DocError::InvalidCellValue { archetype: TableKind::Contingency, row: 0, col: 0, reason }) => {
            assert!(reason.contains("whole-number raw counts") && reason.contains("percentages") && reason.contains("decimals"), "reason={reason}");
        }
        other => panic!("expected DocError::InvalidCellValue for Contingency, got {other:?}"),
    }
}

#[test]
fn cochran_armitage_skips_all_blank_columns_and_preserves_explicit_zeros() {
    use curvebook_doc::{Cell, CellValue, ContingencyTable, DataSheet, TableArchetype};

    // Baseline 2x3 ordered table: Low=(20, 0), Mid=(5, 15), High=(5, 15).
    let base_sh = contingency_sheet("ca-2x3-base", &[&[20, 5, 5], &[0, 15, 15]]);
    let base_rs = run_kind(&base_sh, ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
    let base_z = scalar(&base_rs, "Cochran-Armitage Z");
    let base_p = scalar(&base_rs, "Cochran-Armitage P");

    // (a) Inserting a completely blank column in the middle keeps z and P identical and emits a named warning/note.
    let mut with_blank = ContingencyTable::new(4, 2).unwrap();
    for (c, title) in ["Low", "BlankMid", "Mid", "High"].into_iter().enumerate() {
        with_blank.data_sets[c].title = title.to_owned();
    }
    for (c, (r0, r1)) in [(0, (20.0, 0.0)), (2, (5.0, 15.0)), (3, (5.0, 15.0))] {
        with_blank.data_sets[c].cells[0][0] = Cell::number(r0);
        with_blank.data_sets[c].cells[1][0] = Cell::number(r1);
    }
    let blank_sh = DataSheet::new("ca-blank-mid", "CA Blank", TableArchetype::Contingency(with_blank.clone())).unwrap();
    let blank_rs = run_kind(&blank_sh, ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
    assert_close(scalar(&blank_rs, "Cochran-Armitage Z"), base_z, 1e-12, "all-blank column keeps Z");
    assert_close(scalar(&blank_rs, "Cochran-Armitage P"), base_p, 1e-12, "all-blank column keeps P");
    let warn = blank_rs.checklist.iter().find(|c| c.assumption == "Blank columns skipped").expect("expected skipped-blank-columns checklist note");
    assert_eq!(warn.status, ChecklistStatus::Warn);
    assert!(warn.explanation.contains("BlankMid"), "explanation={}", warn.explanation);
    assert!(tab_by_id(&blank_rs, "contingency-main").footnotes.iter().any(|f| f.contains("BlankMid")));

    // All-excluded column is also skipped as having no active counts and named explicitly.
    let mut with_excl = with_blank;
    with_excl.data_sets[1].title = String::from("ExcludedMid");
    with_excl.data_sets[1].cells[0][0] = Cell { value: CellValue::Number(9.0), excluded: true };
    with_excl.data_sets[1].cells[1][0] = Cell { value: CellValue::Number(4.0), excluded: true };
    let excl_sh = DataSheet::new("ca-excl-mid", "CA Excl", TableArchetype::Contingency(with_excl)).unwrap();
    let excl_rs = run_kind(&excl_sh, ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
    assert_close(scalar(&excl_rs, "Cochran-Armitage P"), base_p, 1e-12, "all-excluded column keeps P");
    assert!(excl_rs.checklist.iter().any(|c| c.assumption == "Blank columns skipped" && c.explanation.contains("ExcludedMid")));

    // (b) Explicit `0` counts keep their ordinal slot (matching the 1, 3, 4 gap score oracle, distinct from base).
    let explicit_zero_sh = contingency_sheet("ca-explicit-zero", &[&[20, 0, 5, 5], &[0, 0, 15, 15]]);
    let zero_rs = run_kind(&explicit_zero_sh, ct_kind(ContingencyMethod::CochranArmitageTrend)).unwrap();
    let zero_z = scalar(&zero_rs, "Cochran-Armitage Z");
    let (oracle_gap_z, oracle_gap_p) = cochran_armitage_trend(&[vec![20, 0, 5, 5], vec![0, 0, 15, 15]]).unwrap();
    assert_close(zero_z, oracle_gap_z, 1e-12, "explicit zero column retains ordinal slot Z");
    assert_close(scalar(&zero_rs, "Cochran-Armitage P"), oracle_gap_p, 1e-12, "explicit zero column retains ordinal slot P");
    assert!((zero_z - base_z).abs() > 1e-3, "explicit 0 slot must shift ordinal score relative to 3-level table");
    assert!(zero_rs.checklist.iter().all(|c| c.assumption != "Blank columns skipped"));
}

#[test]
fn kappa_perfect_agreement_marks_zero_se_ci_unavailable() {
    use curvebook_doc::CiBound;

    let cohen = cohens_kappa(&[vec![50, 0], vec![0, 50]], KappaWeighting::Unweighted, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(cohen.se, 0.0);
    assert!(cohen.ci.0.is_nan() && cohen.ci.1.is_nan(), "perfect-agreement Cohen CI must be NaN, got {:?}", cohen.ci);

    let fleiss = fleiss_kappa(&[vec![5, 0], vec![5, 0], vec![0, 5], vec![0, 5]], ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(fleiss.se, 0.0);
    assert!(fleiss.ci.0.is_nan() && fleiss.ci.1.is_nan(), "perfect-agreement Fleiss CI must be NaN, got {:?}", fleiss.ci);

    let sh_c = contingency_sheet("cohen-perf", &[&[50, 0], &[0, 50]]);
    let rs_c = run_kind(
        &sh_c,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted },
            ..ContingencySpec::default()
        }),
    )
    .unwrap();
    assert!(rs_c.lookup_scalar("ci_lower", None).is_none() && rs_c.lookup_scalar("ci_upper", None).is_none());
    let tab_c = rs_c.tabs.iter().find(|t| t.id == "contingency-kappa").expect("contingency-kappa");
    assert_eq!(tab_c.rows[0][2], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert!(tab_c.footnotes.iter().any(|f| f.contains("unavailable")));

    let sh_f = contingency_sheet("fleiss-perf", &[&[5, 0], &[5, 0], &[0, 5], &[0, 5]]);
    let rs_f =
        run_kind(&sh_f, AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FleissKappa, ..ContingencySpec::default() })).unwrap();
    let tab_f = rs_f.tabs.iter().find(|t| t.id == "contingency-kappa").expect("contingency-kappa");
    assert_eq!(tab_f.rows[0][2], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });

    // Non-uniform diagonal Cohen tables & identical-profile Fleiss tables must yield exact SE = 0.0 (no cancellation dust).
    let cohen_3x3 = cohens_kappa(&[vec![1, 0, 0], vec![0, 4, 0], vec![0, 0, 1]], KappaWeighting::Unweighted, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(cohen_3x3.se, 0.0, "diagonal 3x3 Cohen SE must be exact 0");
    assert!(cohen_3x3.ci.0.is_nan() && cohen_3x3.ci.1.is_nan());

    let eye6: Vec<Vec<u64>> = (0..6).map(|i| (0..6).map(|j| u64::from(i == j)).collect()).collect();
    let cohen_i6 = cohens_kappa(&eye6, KappaWeighting::Quadratic, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(cohen_i6.se, 0.0, "I_6 Cohen SE must be exact 0");

    let fleiss_ident = fleiss_kappa(&[vec![1, 4, 1], vec![1, 4, 1], vec![1, 4, 1]], ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(fleiss_ident.se, 0.0, "identical-row Fleiss SE must be exact 0, got {}", fleiss_ident.se);
    assert!(fleiss_ident.ci.0.is_nan() && fleiss_ident.ci.1.is_nan());
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Earned tests for R33.19: stated null hypotheses & supporting/uncheckable assumptions (`SP8.3`),
//! Wilcoxon signed-rank Hodges–Lehmann symmetry labelling & sample median of paired differences,
//! and declarative `"Why this default?"` rationales (`SP4.1`, `SP10.4`).

use curvebook_doc::{
    ALL_STATISTICAL_DEFAULT_RATIONALES, AnalysisKind, ChecklistStatus, CorrelationMethod, MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec,
    OneWayMethod, SurvivalAnalysisSpec, TwoGroupMethod, TwoGroupSpec, default_rationales_for_kind, statistical_default_rationale,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::two_group::wilcoxon_matched_pairs;

use crate::common::{col_sheet, run_kind, scalar, survival_sheet, tab_by_id};

#[test]
fn sp8_3_stated_null_and_assumptions_attached_across_test_families() {
    let two_col = col_sheet("sp83-2", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0, 10.1]), ("Trt", &[14.0, 15.5, 13.8, 16.2, 14.9, 15.1])]);
    let three_col =
        col_sheet("sp83-3", &[("A", &[10.0, 10.2, 9.8, 10.1, 9.9]), ("B", &[12.0, 12.5, 11.8, 12.1, 12.3]), ("C", &[15.0, 15.8, 14.7, 15.2, 15.4])]);
    let surv = survival_sheet(
        "sp83-surv",
        &[
            ("Ctrl", &[(5.0, true), (8.0, true), (12.0, false), (15.0, true), (20.0, false)]),
            ("Trt", &[(10.0, false), (14.0, true), (18.0, false), (22.0, true), (25.0, false)]),
        ],
    );

    let cases: [(&str, _, AnalysisKind, &str); 5] = [
        (
            "Welch t",
            &two_col,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
            "does not assume equal variances",
        ),
        (
            "Mann-Whitney U",
            &two_col,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
            "stochastic equality",
        ),
        (
            "Kruskal-Wallis",
            &three_col,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }),
            "similarly shaped distributions",
        ),
        (
            "Pearson",
            &two_col,
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::Pearson) }),
            "rho = 0",
        ),
        (
            "Kaplan-Meier",
            &surv,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: Default::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
            "non-informative censoring",
        ),
    ];

    for (name, sheet, kind, expected_snippet) in cases {
        let res = run_kind(sheet, kind).unwrap();
        let item = res
            .checklist
            .iter()
            .find(|c| c.assumption == "Null hypothesis and supporting assumptions")
            .unwrap_or_else(|| panic!("{name}: missing SP8.3 checklist item"));
        assert_eq!(item.status, ChecklistStatus::Info, "{name}: SP8.3 note must be Info (not Warn/Violated banner)");
        assert!(item.explanation.contains("Null hypothesis: H0:"), "{name}: missing H0 in {}", item.explanation);
        assert!(item.explanation.contains("Uncheckable design assumptions:"), "{name}: missing uncheckable assumptions in {}", item.explanation);
        assert!(
            item.explanation.to_ascii_lowercase().contains(&expected_snippet.to_ascii_lowercase()),
            "{name}: expected `{expected_snippet}` in `{}`",
            item.explanation
        );
    }
}

#[test]
fn sp8_3_wilcoxon_reports_median_of_paired_differences_and_symmetry_hl_ci() {
    // Construct paired data where median(a - b) != median(a) - median(b):
    // a = [1, 2, 10, 20, 30, 40] -> median(a) = 15
    // b = [10, 1, 2, 30, 20, 35] -> median(b) = 15
    // d = a - b = [-9, 1, 8, -10, 10, 5] -> sorted [-10, -9, 1, 5, 8, 10] -> median(d) = 3.0 != 0.0!
    let a = [1.0, 2.0, 10.0, 20.0, 30.0, 40.0];
    let b = [10.0, 1.0, 2.0, 30.0, 20.0, 35.0];
    let raw = wilcoxon_matched_pairs(&a, &b, true, ConfidenceLevel::DEFAULT_95, true).unwrap();
    assert!((raw.sample_median_diff - 3.0).abs() < 1e-12, "expected median(a - b) = 3.0, got {}", raw.sample_median_diff);

    let sheet = col_sheet("wil-sym", &[("A", &a), ("B", &b)]);
    let paired_res =
        run_kind(&sheet, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WilcoxonSignedRank, ..Default::default() }))
            .unwrap();
    assert!((scalar(&paired_res, "MedianOfPairedDifferences") - 3.0).abs() < 1e-12);
    let tab = tab_by_id(&paired_res, "wilcoxon-paired");
    assert!(tab.row_labels.iter().any(|l| l == "Median of paired differences"), "labels={:?}", tab.row_labels);
    assert!(
        tab.row_labels.iter().any(|l| l.contains("CI of pseudomedian (assumes symmetric differences)")),
        "Wilcoxon HL CI row must state symmetry assumption; labels={:?}",
        tab.row_labels
    );
    assert!(tab.footnotes.iter().any(|f| f.contains("symmetrically distributed")), "footnotes={:?}", tab.footnotes);

    let one_s = run_kind(
        &col_sheet("wil-1s", &[("Obs", &[1.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0])]),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 }, ..Default::default() }),
    )
    .unwrap();
    let one_tab = tab_by_id(&one_s, "one-sample-w");
    assert!(
        one_tab.row_labels.iter().any(|l| l.contains("CI of pseudomedian (assumes symmetry)")),
        "One-sample Wilcoxon HL CI row must state symmetry assumption; labels={:?}",
        one_tab.row_labels
    );
}

#[test]
fn sp4_1_sp10_4_statistical_default_rationales_cover_defaults_with_reviewer_sentences() {
    assert!(ALL_STATISTICAL_DEFAULT_RATIONALES.len() >= 7);
    for r in ALL_STATISTICAL_DEFAULT_RATIONALES {
        assert!(!r.id.is_empty());
        assert!(!r.title.is_empty());
        assert!(!r.brief_rationale.is_empty());
        assert!(!r.when_it_applies.is_empty());
        assert!(!r.reviewer_sentence.is_empty());
        assert_eq!(statistical_default_rationale(r.id), Some(r));
    }

    let welch_rats =
        default_rationales_for_kind(&AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }));
    assert!(welch_rats.iter().any(|r| r.id == "welch_unpaired"));
    assert!(welch_rats.iter().any(|r| r.id == "numeric_p_values"));

    let rm_rats = default_rationales_for_kind(&AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
        mixed_effects_reml: true,
        ..Default::default()
    }));
    assert!(rm_rats.iter().any(|r| r.id == "reml_kenward_roger"));
    assert!(rm_rats.iter().any(|r| r.id == "fwer_follow_ups"));

    let nl_rats = default_rationales_for_kind(&AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))));
    assert!(nl_rats.iter().any(|r| r.id == "profile_likelihood_ci"));
}

#[test]
fn difference_direction_two_group_and_multiple_row_reverses_twice_and_preserves_legacy_default() {
    use curvebook_doc::{
        Cell, CiBound, DataSheet, DifferenceDirection, GroupedTable, LognormalRowTestMode, MultipleRowTestsSpec, ResultCell, SubcolumnMode,
        TableArchetype,
    };

    let ci_bounds = |cell: &ResultCell| -> (f64, f64) {
        match cell {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => (*lo, *hi),
            other => panic!("expected finite CI, got {other:?}"),
        }
    };
    let num = |cell: &ResultCell| -> f64 {
        match cell {
            ResultCell::Number { value, .. } => *value,
            other => panic!("expected number, got {other:?}"),
        }
    };

    // Legacy omitted `difference_direction` (`None`) matches explicit `FirstMinusSecond` (A - B).
    let raw_legacy = TwoGroupSpec { method: TwoGroupMethod::WelchT, difference_direction: None, ..Default::default() };
    assert_eq!(raw_legacy.difference_direction, None);
    assert_eq!(raw_legacy.effective_difference_direction(), DifferenceDirection::FirstMinusSecond);

    // 1. Two-group Welch t-test: reversal negates diff & t, flips CI (-hi, -lo), swaps labels, keeps P.
    let col = col_sheet("dir-2g", &[("Vehicle", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[14.0, 15.5, 13.8, 16.2, 14.9])]);
    let run_tg = |method: TwoGroupMethod, dir: Option<DifferenceDirection>| {
        run_kind(&col, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, difference_direction: dir, ..Default::default() })).unwrap()
    };
    let r_def = run_tg(TwoGroupMethod::WelchT, None);
    let r_ab = run_tg(TwoGroupMethod::WelchT, Some(DifferenceDirection::FirstMinusSecond));
    let r_ba = run_tg(TwoGroupMethod::WelchT, Some(DifferenceDirection::SecondMinusFirst));
    let r_rev2 = run_tg(TwoGroupMethod::WelchT, Some(DifferenceDirection::SecondMinusFirst.flipped()));

    assert!((scalar(&r_def, "t") - scalar(&r_ab, "t")).abs() < 1e-12);
    assert!((scalar(&r_ab, "t") + scalar(&r_ba, "t")).abs() < 1e-12);
    assert!((scalar(&r_ab, "PValue") - scalar(&r_ba, "PValue")).abs() < 1e-12);
    assert!((scalar(&r_ab, "t") - scalar(&r_rev2, "t")).abs() < 1e-12);
    let (lo_ab, hi_ab) = ci_bounds(&tab_by_id(&r_ab, "two-group").rows[2][0]);
    let (lo_ba, hi_ba) = ci_bounds(&tab_by_id(&r_ba, "two-group").rows[2][0]);
    assert!((lo_ba + hi_ab).abs() < 1e-12 && (hi_ba + lo_ab).abs() < 1e-12);
    assert_eq!(r_ab.pairwise_comparisons[0].label_a, "Vehicle");
    assert_eq!(r_ba.pairwise_comparisons[0].label_a, "Drug");
    assert_eq!(r_rev2.pairwise_comparisons[0].label_a, "Vehicle");

    // 2. Lognormal two-group: reversal inverts GMR (1/r) and CI (1/hi, 1/lo).
    let ln_ab = run_tg(TwoGroupMethod::LognormalWelchT, Some(DifferenceDirection::FirstMinusSecond));
    let ln_ba = run_tg(TwoGroupMethod::LognormalWelchT, Some(DifferenceDirection::SecondMinusFirst));
    let gmr_ab = scalar(&ln_ab, "GeometricMeanRatio");
    let gmr_ba = scalar(&ln_ba, "GeometricMeanRatio");
    assert!((gmr_ba - 1.0 / gmr_ab).abs() < 1e-12, "gmr_ab={gmr_ab}, gmr_ba={gmr_ba}");
    let (g_lo_ab, g_hi_ab) = ci_bounds(&tab_by_id(&ln_ab, "two-group").rows[1][0]);
    let (g_lo_ba, g_hi_ba) = ci_bounds(&tab_by_id(&ln_ba, "two-group").rows[1][0]);
    assert!((g_lo_ba - 1.0 / g_hi_ab).abs() < 1e-12 && (g_hi_ba - 1.0 / g_lo_ab).abs() < 1e-12);

    // 3. Directional one-sided alternative does not branch on observed sample sign.
    let mut tg_greater_ba =
        TwoGroupSpec { method: TwoGroupMethod::WelchT, difference_direction: Some(DifferenceDirection::SecondMinusFirst), ..Default::default() };
    tg_greater_ba.set_alternative(Some(curvebook_doc::analysis::AlternativeHypothesis::Greater));
    let mut tg_less_ba = tg_greater_ba.clone();
    tg_less_ba.set_alternative(Some(curvebook_doc::analysis::AlternativeHypothesis::Less));
    let p_gr = scalar(&run_kind(&col, AnalysisKind::TwoGroupComparison(tg_greater_ba)).unwrap(), "PValue");
    let p_le = scalar(&run_kind(&col, AnalysisKind::TwoGroupComparison(tg_less_ba)).unwrap(), "PValue");
    assert!((p_gr + p_le - 1.0).abs() < 1e-12 && p_gr < 0.01 && p_le > 0.99, "p_gr={p_gr}, p_le={p_le}");

    // 4. Multiple row-wise lognormal comparisons: reversal inverts ratio & CI and negates log2 FC.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    gt.row_titles = vec![String::from("Gene1"), String::from("Gene2")];
    gt.data_sets[0].title = String::from("Ctrl");
    gt.data_sets[1].title = String::from("Trt");
    for (r, (a, b)) in [([2.0, 2.2, 1.8], [4.0, 4.4, 3.6]), ([5.0, 5.5, 4.5], [10.0, 10.5, 9.5])].into_iter().enumerate() {
        for s in 0..3 {
            gt.data_sets[0].cells[r][s] = Cell::number(a[s]);
            gt.data_sets[1].cells[r][s] = Cell::number(b[s]);
        }
    }
    let grp = DataSheet::new("mr-dir", "mr-dir", TableArchetype::Grouped(gt)).unwrap();
    let mr_ab = run_kind(
        &grp,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            lognormal_mode: LognormalRowTestMode::Lognormal,
            difference_direction: Some(DifferenceDirection::FirstMinusSecond),
            ..Default::default()
        }),
    )
    .unwrap();
    let mr_ba = run_kind(
        &grp,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            lognormal_mode: LognormalRowTestMode::Lognormal,
            difference_direction: Some(DifferenceDirection::SecondMinusFirst),
            ..Default::default()
        }),
    )
    .unwrap();
    let t_ab = tab_by_id(&mr_ab, "multiple-row-comparisons");
    let t_ba = tab_by_id(&mr_ba, "multiple-row-comparisons");
    assert!((num(&t_ba.rows[0][2]) - 1.0 / num(&t_ab.rows[0][2])).abs() < 1e-12);
    assert!((num(&t_ba.rows[0][5]) + num(&t_ab.rows[0][5])).abs() < 1e-12);
    let (r_lo_ab, r_hi_ab) = ci_bounds(&t_ab.rows[0][3]);
    let (r_lo_ba, r_hi_ba) = ci_bounds(&t_ba.rows[0][3]);
    assert!((r_lo_ba - 1.0 / r_hi_ab).abs() < 1e-12 && (r_hi_ba - 1.0 / r_lo_ab).abs() < 1e-12);
    assert!(t_ab.column_headers[0].contains("Ctrl") && t_ba.column_headers[0].contains("Trt"));
}

/// D1 R 4.x oracle (`SC-A1.4`, Welch 1947; Benjamini & Hochberg 1995):
/// validates per-row SE and labelled marginal 99.9% CI across Welch, Student, paired, and
/// ratio-paired row *t*-tests, reversed direction (`B - A`), and the canonical 10-row fixture with
/// 2 unestimable rows (`ZeroVarRow`, `ShortRow`) -> 10 planned, 8 estimable, 8 tested, 2 skipped.
#[test]
fn sc_a1_4_multiple_row_contrasts_se_marginal_ci_oracle_and_ten_row_fixture() {
    use crate::common::grouped_sheet;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DifferenceDirection, LognormalRowTestMode, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec,
        ResultCell, SubcolumnMode,
    };
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats::two_group::run_multiple_row_t_tests_analysis;

    let a_row = [10.2, 11.5, 9.8, 12.1, 10.9];
    let b_row = [7.4, 8.1, 7.9, 9.2, 8.5];
    let labels = ["R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "ZeroVarRow", "ShortRow"];
    let rows_a = vec![
        a_row.as_slice(),
        &[2.0, 2.5, 2.1, 2.8, 2.4],
        &[5.0, 5.4, 5.2, 5.6, 5.1],
        &[8.0, 8.3, 8.1, 8.7, 8.2],
        &[12.0, 12.4, 12.2, 12.8, 12.1],
        &[15.0, 15.5, 15.1, 15.9, 15.3],
        &[20.0, 20.6, 20.2, 20.9, 20.4],
        &[25.0, 25.5, 25.1, 25.8, 25.2],
        &[5.0, 5.0, 5.0, 5.0, 5.0],
        &[3.0],
    ];
    let rows_b = vec![
        b_row.as_slice(),
        &[1.8, 2.2, 2.0, 2.5, 2.1],
        &[4.0, 4.3, 4.1, 4.5, 4.2],
        &[6.5, 6.9, 6.6, 7.0, 6.8],
        &[10.0, 10.2, 10.1, 10.5, 10.3],
        &[13.0, 13.4, 13.2, 13.6, 13.1],
        &[18.0, 18.2, 18.1, 18.5, 18.3],
        &[22.0, 22.4, 22.2, 22.6, 22.3],
        &[5.0, 5.0, 5.0, 5.0, 5.0],
        &[4.0, 5.0, 6.0, 7.0, 8.0],
    ];
    let grp10 = grouped_sheet("mr-10", SubcolumnMode::RawReplicates(5), &labels, &[("Ctrl", &rows_a), ("Trt", &rows_b)]);

    let run_mr = |mr: MultipleRowTestsSpec| {
        let mut spec = AnalysisSpec::new("res-mr10", "mr-10", AnalysisKind::MultipleRowTTests(mr.clone())).unwrap();
        spec.confidence_level = ConfidenceLevel::new(99.9).unwrap();
        run_multiple_row_t_tests_analysis(&grp10, &spec, &mr).unwrap()
    };
    let cell_f = |c: &ResultCell| match *c {
        ResultCell::Number { value, .. } => value,
        ResultCell::PValue { raw, .. } => raw,
        _ => f64::NAN,
    };
    let col = |t: &curvebook_doc::ResultTab, h: &str| {
        t.column_headers.iter().position(|x| x == h).unwrap_or_else(|| panic!("missing col `{h}` in {:?}", t.column_headers))
    };
    let sum_i = |rs: &curvebook_doc::ResultSheet, lbl: &str| -> i64 {
        let t = tab_by_id(rs, "multiple-row-summary");
        let r = t.row_labels.iter().position(|x| x == lbl).unwrap();
        match t.rows[r][0] {
            ResultCell::Integer(n) => n,
            ref other => panic!("expected Integer for {lbl}, got {other:?}"),
        }
    };

    // 1. Welch unpaired at 99.9% CI + canonical 10-row accounting (10 planned, 8 estimable, 8 tested, 2 skipped).
    let welch_mr = MultipleRowTestsSpec {
        assume_equal_sd: false,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.05, ..Default::default() },
        ..Default::default()
    };
    let rs_w = run_mr(welch_mr);
    assert_eq!(
        (sum_i(&rs_w, "Rows planned"), sum_i(&rs_w, "Rows estimable"), sum_i(&rs_w, "Rows tested"), sum_i(&rs_w, "Rows skipped")),
        (10, 8, 8, 2)
    );
    let tw = tab_by_id(&rs_w, "multiple-row-comparisons");
    assert_eq!(tw.rows.len(), 8);
    // oracle: exact closed-form Welch t-test verified against R 4.x t.test(a, b, var.equal=FALSE, conf.level=0.999)
    assert!((cell_f(&tw.rows[0][col(tw, "SE of difference")]) - 0.516139516023).abs() < 1e-10);
    assert!((cell_f(&tw.rows[0][col(tw, "99.9% CI lower (marginal)")]) - (-0.050365035061)).abs() < 1e-9);
    assert!((cell_f(&tw.rows[0][col(tw, "99.9% CI upper (marginal)")]) - 5.410365035061).abs() < 1e-9);

    // 2. Student unpaired at 99.9% CI.
    let rs_s = run_mr(MultipleRowTestsSpec { assume_equal_sd: true, ..Default::default() });
    let ts = tab_by_id(&rs_s, "multiple-row-comparisons");
    // oracle: exact closed-form Student t-test verified against R 4.x t.test(a, b, var.equal=TRUE, conf.level=0.999)
    assert!((cell_f(&ts.rows[0][col(ts, "SE of difference")]) - 0.516139516023).abs() < 1e-10);
    assert!((cell_f(&ts.rows[0][col(ts, "99.9% CI lower (marginal)")]) - 0.077983053497).abs() < 1e-9);
    assert!((cell_f(&ts.rows[0][col(ts, "99.9% CI upper (marginal)")]) - 5.282016946503).abs() < 1e-9);

    // 3. Paired t-test at 99.9% CI + reversed direction sign flip.
    let rs_p = run_mr(MultipleRowTestsSpec { paired: true, ..Default::default() });
    let tp = tab_by_id(&rs_p, "multiple-row-comparisons");
    // oracle: exact closed-form paired t-test verified against R 4.x t.test(a, b, paired=TRUE, conf.level=0.999)
    assert!((cell_f(&tp.rows[0][col(tp, "SE of difference")]) - 0.251793566240).abs() < 1e-10);
    assert!((cell_f(&tp.rows[0][col(tp, "99.9% CI lower (marginal)")]) - 0.511981458420).abs() < 1e-9);
    assert!((cell_f(&tp.rows[0][col(tp, "99.9% CI upper (marginal)")]) - 4.848018541580).abs() < 1e-9);

    let rs_rev =
        run_mr(MultipleRowTestsSpec { paired: true, difference_direction: Some(DifferenceDirection::SecondMinusFirst), ..Default::default() });
    let trv = tab_by_id(&rs_rev, "multiple-row-comparisons");
    // oracle: exact sign-flip identity from R 4.x paired t.test(a, b, paired=TRUE, conf.level=0.999)
    assert!((cell_f(&trv.rows[0][col(trv, "99.9% CI lower (marginal)")]) + 4.848018541580).abs() < 1e-9);
    assert!((cell_f(&trv.rows[0][col(trv, "99.9% CI upper (marginal)")]) + 0.511981458420).abs() < 1e-9);

    // 4. Ratio paired t-test at 99.9% CI: no duplicate ratio CI columns, actual group labels in headers.
    let rs_r = run_mr(MultipleRowTestsSpec { lognormal_mode: LognormalRowTestMode::RatioPaired, ..Default::default() });
    let tr = tab_by_id(&rs_r, "multiple-row-comparisons");
    assert_eq!(tr.column_headers.len(), 12, "duplicate ratio CI columns must be removed: {:?}", tr.column_headers);
    assert!(tr.column_headers.iter().all(|h| !h.contains("CI lower (marginal)") && !h.contains("CI upper (marginal)")));
    assert!(tr.column_headers[2].contains('(') && !tr.column_headers[2].contains("(A / B)"), "must use actual group names: {}", tr.column_headers[2]);
    // oracle: exact closed-form ratio paired t-test verified against R 4.x t.test(log(a), log(b), paired=TRUE, conf.level=0.999)
    assert!((cell_f(&tr.rows[0][col(tr, "SE of log difference")]) - 0.024286231822).abs() < 1e-10);
    match &tr.rows[0][col(tr, "99.9% Marginal CI of Ratio")] {
        curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } => {
            // oracle: exact closed-form ratio paired t-test verified against R 4.x exp(t.test(log(a), log(b), paired=TRUE, conf.level=0.999)$conf.int)
            assert!((lo - 1.075526170314).abs() < 1e-9, "lo={lo}");
            assert!((hi - 1.634004193955).abs() < 1e-9, "hi={hi}");
        }
        other => panic!("expected finite ratio CI cell, got {other:?}"),
    }
    assert!(tw.column_headers[2].starts_with("Difference (") && !tw.column_headers[2].contains("(A - B)"), "{}", tw.column_headers[2]);
}

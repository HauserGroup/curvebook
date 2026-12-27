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
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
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

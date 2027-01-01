//! Tests for the shared `Uncheckable assumptions` checklist block (`SP8.3`) and the unified
//! `Small-sample note (n <= 5)` details-drawer helper (`SP7.5` / `SP10.1`).

use curvebook_doc::{
    AnalysisKind, Cell, ChecklistStatus, DataSheet, DescriptiveSpec, FactorialAnovaSpec, GroupedTable, LeveneTestSpec, MultiplicitySpec,
    OneWayAnovaSpec, SubcolumnMode, SurvivalAnalysisSpec, SurvivalTable, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
const UNCHECKABLE_ASSUMPTIONS_TITLE: &str = "Uncheckable assumptions";
const SMALL_SAMPLE_NOTE_TITLE: &str = "Small-sample note (n <= 5)";

use crate::common::{col_sheet, run_kind};

fn assert_uncheckable_present<'a>(res: &'a curvebook_doc::ResultSheet, ctx: &str) -> &'a curvebook_doc::ChecklistItem {
    let matches: Vec<&curvebook_doc::ChecklistItem> = res.checklist.iter().filter(|c| c.assumption == UNCHECKABLE_ASSUMPTIONS_TITLE).collect();
    assert_eq!(matches.len(), 1, "{ctx}: expected exactly one `{UNCHECKABLE_ASSUMPTIONS_TITLE}` item");
    let item = matches[0];
    assert_eq!(item.status, ChecklistStatus::Info, "{ctx}: uncheckable assumptions must be Info (details drawer only)");
    let lower = item.explanation.to_ascii_lowercase();
    assert!(lower.contains("independence"), "{ctx}: missing independence mention");
    assert!(lower.contains("sampling"), "{ctx}: missing sampling mention");
    assert!(lower.contains("replicate"), "{ctx}: missing replicate-level mention");
    item
}

fn assert_small_n_present(res: &curvebook_doc::ResultSheet, ctx: &str) {
    let matches: Vec<&curvebook_doc::ChecklistItem> = res.checklist.iter().filter(|c| c.assumption == SMALL_SAMPLE_NOTE_TITLE).collect();
    assert_eq!(matches.len(), 1, "{ctx}: expected exactly one `{SMALL_SAMPLE_NOTE_TITLE}` item");
    let item = matches[0];
    assert_eq!(item.status, ChecklistStatus::Info, "{ctx}: small-sample note must be Info (details drawer only)");
    let lower = item.explanation.to_ascii_lowercase();
    assert!(lower.contains("variance") && lower.contains("uncertainty"), "{ctx}: missing variance/uncertainty clause");
    assert!(lower.contains("skew") && lower.contains("unreliable"), "{ctx}: missing skew/approximate-P clause");
    assert!(lower.contains("overstate"), "{ctx}: missing overstatement clause");
    assert!(
        !res.checklist.iter().any(|c| c.assumption == "Sample size adequacy" || c.assumption == "Group sample size"),
        "{ctx}: legacy scattered small-sample item must not appear"
    );
}

#[test]
fn uncheckable_assumptions_and_small_n_boundary_across_two_group_and_anova() {
    // Boundary n = 5 triggers the shared small-sample note; n = 6 does not.
    let a5 = [10.0, 12.0, 14.0, 16.0, 18.0];
    let b5 = [13.5, 14.8, 17.6, 18.9, 22.1];
    let sh5 = col_sheet("n5", &[("Ctrl", &a5), ("Drug", &b5)]);

    for method in [
        TwoGroupMethod::WelchT,
        TwoGroupMethod::UnpairedT,
        TwoGroupMethod::PairedT,
        TwoGroupMethod::MannWhitneyU,
        TwoGroupMethod::WilcoxonSignedRank,
        TwoGroupMethod::OneSampleT { hypothetical: 10.0 },
    ] {
        let rs = run_kind(&sh5, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() })).expect("n=5 two-group");
        assert_uncheckable_present(&rs, &format!("{method:?} n=5"));
        assert_small_n_present(&rs, &format!("{method:?} n=5"));
    }

    let a6 = [10.0, 11.0, 12.0, 13.0, 14.0, 15.0];
    let b6 = [14.0, 15.0, 16.0, 17.0, 18.0, 19.0];
    let sh6 = col_sheet("n6", &[("Ctrl", &a6), ("Drug", &b6)]);
    let rs6 =
        run_kind(&sh6, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() })).expect("n=6 welch");
    assert_uncheckable_present(&rs6, "WelchT n=6");
    assert!(!rs6.checklist.iter().any(|c| c.assumption == SMALL_SAMPLE_NOTE_TITLE), "n=6 must not emit small-sample note");

    // One-way ANOVA, Levene variance homogeneity, and Descriptive at n = 4.
    let c4 = [20.0, 22.0, 24.0, 26.0];
    let sh_ow = col_sheet("ow4", &[("A", &a5[..4]), ("B", &b5[..4]), ("C", &c4)]);
    let rs_ow = run_kind(&sh_ow, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("one-way n=4");
    assert_uncheckable_present(&rs_ow, "OneWayAnova n=4");
    assert_small_n_present(&rs_ow, "OneWayAnova n=4");

    let rs_lev = run_kind(&sh_ow, AnalysisKind::LeveneTest(LeveneTestSpec::default())).expect("levene n=4");
    assert_uncheckable_present(&rs_lev, "Levene n=4");
    assert_small_n_present(&rs_lev, "Levene n=4");

    let rs_desc = run_kind(&sh_ow, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("descriptive n=4");
    assert_uncheckable_present(&rs_desc, "Descriptive n=4");
    assert_small_n_present(&rs_desc, "Descriptive n=4");

    // Factorial 2x2 ANOVA with n = 3 per cell.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).expect("2x2x3");
    gt.row_titles = vec![String::from("A1"), String::from("A2")];
    gt.data_sets[0].title = String::from("B1");
    gt.data_sets[1].title = String::from("B2");
    for (c, ds) in gt.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 3.0 + (c as f64) * 2.0 + (s as f64) * 0.5);
            }
        }
    }
    let fac_sheet = DataSheet::new("fac3", "fac3", TableArchetype::Grouped(gt)).expect("fac sheet");
    let rs_fac = run_kind(&fac_sheet, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).expect("factorial n=3");
    assert_uncheckable_present(&rs_fac, "FactorialAnova n=3");
    assert_small_n_present(&rs_fac, "FactorialAnova n=3");
}

#[test]
fn survival_uncheckable_assumptions_include_followup_extent_and_censoring() {
    let mut st = SurvivalTable::new(2, 8).expect("survival table");
    st.cohorts[0].title = String::from("Ctrl");
    st.cohorts[1].title = String::from("Treat");
    for (r, &(t, ev)) in [(2.0, 1.0), (4.0, 1.0), (6.0, 0.0), (8.0, 1.0)].iter().enumerate() {
        st.times[r] = Cell::number(t);
        st.cohorts[0].cells[r][0] = Cell::number(ev);
    }
    for (i, &(t, ev)) in [(5.0, 0.0), (9.0, 1.0), (12.0, 0.0), (15.0, 1.0)].iter().enumerate() {
        st.times[4 + i] = Cell::number(t);
        st.cohorts[1].cells[4 + i][0] = Cell::number(ev);
    }
    let sheet = DataSheet::new("km-s", "km-s", TableArchetype::Survival(st)).expect("survival sheet");
    let km = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: false,
        multiplicity: MultiplicitySpec::default(),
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
    });
    let rs = run_kind(&sheet, km).expect("km result");

    let item = assert_uncheckable_present(&rs, "Kaplan-Meier");
    assert!(item.explanation.to_ascii_lowercase().contains("non-informative censoring"), "survival must mention non-informative censoring");
    let metric = item.diagnostic_metric.as_deref().expect("survival uncheckable assumptions must report follow-up metric");
    assert!(metric.contains("median follow-up") && metric.contains("N at risk (start) = 8"), "unexpected follow-up metric: {metric}");
    assert_small_n_present(&rs, "Kaplan-Meier n=4");
}

#[test]
fn zero_variance_group_detector_and_welch_error_context_in_two_group_tests() {
    use curvebook_stats::StatsError;

    // 1. Positive (constant 100): pooled Student's t and Welch's t both succeed non-blocking and emit
    // a Warn naming the zero-variance group and 100, never suggesting a one-sample test.
    let sh_norm = col_sheet("zv-100", &[("Control", &[100.0, 100.0, 100.0, 100.0]), ("Drug", &[118.0, 124.0, 131.0, 127.0])]);
    for method in [TwoGroupMethod::UnpairedT, TwoGroupMethod::WelchT] {
        let rs = run_kind(&sh_norm, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }))
            .expect("one constant group must succeed");
        let zv = rs
            .checklist
            .iter()
            .find(|c| c.assumption == "Zero-variance group")
            .unwrap_or_else(|| panic!("{method:?}: expected Zero-variance group warning"));
        assert_eq!(zv.status, ChecklistStatus::Warn);
        let metric = zv.diagnostic_metric.as_deref().unwrap_or("");
        assert!(metric.contains("Control") && metric.contains("100"), "metric={metric}");
        assert!(zv.explanation.contains("Control") && zv.explanation.contains("100"), "expl={}", zv.explanation);
        assert!(zv.explanation.contains("control normalization"), "US English expected: {}", zv.explanation);
        assert!(!zv.explanation.to_ascii_lowercase().contains("one-sample"), "must never offer one-sample test: {}", zv.explanation);
        assert!(
            !zv.explanation.contains("paired, blocked, or ratio"),
            "data-only zero-variance check must not name replacement analyses (SP3.3): {}",
            zv.explanation
        );
    }

    // 2. Non-dyadic constant 0.1 and 1-ULP dust (0.3 - 0.2): detected cleanly without 1/100 note.
    let sh_dust = col_sheet("zv-dust", &[("Baseline", &[0.1, 0.3 - 0.2, 0.1, 0.1]), ("Treated", &[0.4, 0.5, 0.6, 0.7])]);
    let rs_dust = run_kind(&sh_dust, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }))
        .expect("0.1 dust group succeeds");
    let zv_dust = rs_dust.checklist.iter().find(|c| c.assumption == "Zero-variance group").expect("expected 0.1 dust warning");
    assert_eq!(zv_dust.status, ChecklistStatus::Warn);
    assert!(zv_dust.explanation.contains("Baseline") && zv_dust.explanation.contains("0.1"), "expl={}", zv_dust.explanation);
    assert!(!zv_dust.explanation.contains("Constant 1 or 100"), "0.1 must not trigger 1/100 wording: {}", zv_dust.explanation);

    // 3. Welch's t test with BOTH groups constant names both groups in ZeroVarianceGroups error.
    let sh_both = col_sheet("zv-both", &[("Placebo", &[1.0, 1.0, 1.0]), ("Compound", &[2.0, 2.0, 2.0])]);
    let err = run_kind(&sh_both, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }))
        .expect_err("Welch with two constant groups must fail");
    match err {
        StatsError::ZeroVarianceGroups { ref groups, .. } => {
            assert_eq!(groups, &vec![String::from("Placebo"), String::from("Compound")]);
            let msg = err.to_string();
            assert!(msg.contains("Placebo") && msg.contains("Compound"), "msg={msg}");
        }
        other => panic!("expected ZeroVarianceGroups, got {other:?}"),
    }

    // 4. Negative: varying groups emit no Zero-variance group warning.
    let sh_ok = col_sheet("zv-ok", &[("Control", &[100.0, 101.2, 98.9, 100.5]), ("Drug", &[118.0, 124.0, 131.0, 127.0])]);
    let rs_ok = run_kind(&sh_ok, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    assert!(rs_ok.checklist.iter().all(|c| c.assumption != "Zero-variance group"));
}

#[test]
fn two_group_primary_summary_tables_lead_with_raw_unit_effects_and_cis_ahead_of_p_values() {
    let sh = col_sheet("ef-tg", &[("Control", &[10.0, 11.2, 12.1, 10.8, 11.5, 12.4]), ("Drug", &[14.1, 15.6, 16.0, 14.9, 15.2, 16.8])]);
    let cases: &[(TwoGroupMethod, &str, &str, &str)] = &[
        (TwoGroupMethod::WelchT, "two-group", "Difference between means (A - B)", "95% CI of difference"),
        (TwoGroupMethod::UnpairedT, "two-group", "Difference between means (A - B)", "95% CI of difference"),
        (TwoGroupMethod::LognormalWelchT, "two-group", "Geometric mean ratio (A / B)", "95% CI of geometric ratio"),
        (TwoGroupMethod::PairedT, "paired-t", "Mean of differences (A - B)", "95% CI of difference"),
        (TwoGroupMethod::RatioPairedT, "paired-t", "Geometric mean of ratios (A / B)", "95% CI of ratio"),
        (TwoGroupMethod::OneSampleT { hypothetical: 10.0 }, "one-sample-t", "Discrepancy", "95% CI of discrepancy"),
        (TwoGroupMethod::MannWhitneyU, "mann-whitney", "Hodges-Lehmann median diff.", "CI of median diff."),
        (TwoGroupMethod::WilcoxonSignedRank, "wilcoxon-paired", "Hodges-Lehmann pseudomedian", "CI of pseudomedian"),
        (TwoGroupMethod::BrunnerMunzel, "brunner-munzel", "Relative effect (p_hat = P(A < B) + 0.5*P(A = B))", "95% CI of relative effect"),
        (TwoGroupMethod::PairedSignTest, "paired-sign-test", "Median difference (A - B)", "95% CI of median difference"),
        (TwoGroupMethod::YuenT, "yuen-t", "Difference of trimmed means (A - B)", "95% CI of trimmed-mean difference"),
        (TwoGroupMethod::PairedYuenT, "paired-yuen-t", "Trimmed-mean contrast estimate", "95% CI of trimmed-mean contrast"),
    ];
    for &(method, tab_id, effect_row, ci_substr) in cases {
        let rs = run_kind(&sh, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }))
            .unwrap_or_else(|e| panic!("{method:?} failed: {e}"));
        let tab = rs.tabs.iter().find(|t| t.id == tab_id).unwrap_or_else(|| panic!("{method:?}: missing tab {tab_id}"));
        let eff_idx = tab.row_labels.iter().position(|l| l == effect_row).unwrap_or_else(|| panic!("{method:?}: missing {effect_row}"));
        let ci_idx = tab.row_labels.iter().position(|l| l.contains(ci_substr)).unwrap_or_else(|| panic!("{method:?}: missing CI `{ci_substr}`"));
        let p_idx = tab.row_labels.iter().position(|l| l == "P value").unwrap_or_else(|| panic!("{method:?}: missing P value"));
        assert!(eff_idx < p_idx, "{method:?}: effect row ({eff_idx}) must lead ahead of P value ({p_idx}); labels={:?}", tab.row_labels);
        assert!(ci_idx < p_idx, "{method:?}: CI row ({ci_idx}) must lead ahead of P value ({p_idx}); labels={:?}", tab.row_labels);
        // Pinned scalar keys remain intact.
        let p_key = if method == TwoGroupMethod::PairedSignTest { "p_value" } else { "PValue" };
        assert!(rs.lookup_scalar(p_key, None).is_some(), "{method:?}: pinned scalar `{p_key}` missing");
    }
}

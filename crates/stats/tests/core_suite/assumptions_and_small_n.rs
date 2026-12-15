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
    for r in 0..2 {
        for c in 0..2 {
            for s in 0..3 {
                gt.data_sets[c].cells[r][s] = Cell::number(10.0 + (r as f64) * 3.0 + (c as f64) * 2.0 + (s as f64) * 0.5);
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
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
    });
    let rs = run_kind(&sheet, km).expect("km result");

    let item = assert_uncheckable_present(&rs, "Kaplan-Meier");
    assert!(item.explanation.to_ascii_lowercase().contains("non-informative censoring"), "survival must mention non-informative censoring");
    let metric = item.diagnostic_metric.as_deref().expect("survival uncheckable assumptions must report follow-up metric");
    assert!(metric.contains("median follow-up") && metric.contains("N at risk (start) = 8"), "unexpected follow-up metric: {metric}");
    assert_small_n_present(&rs, "Kaplan-Meier n=4");
}

//! D1 SciPy 1.18.1 + Holm (1979) oracle and regression tests for `OneWayMethod::TrimmedMeansAnova`
//! pairwise Yuen (1974) trimmed-mean contrasts (`CB-1306`; Wilcox 2017, §7.6).

use curvebook_doc::{AnalysisKind, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResultCell};
use curvebook_stats_core::error::StatsError;
use curvebook_testkit::oracle::CaseFile;

use crate::common::{col_sheet, run_kind, tab_by_id};

fn load_trimmed_yuen_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/trimmed_yuen_oracles.json",
        include_str!("../../../stats/tests/oracles/trimmed_yuen_oracles.json"),
    )
    .expect("valid trimmed_yuen_oracles.json")
}

fn cell_num(cell: &ResultCell) -> f64 {
    cell.as_f64().unwrap_or_else(|| panic!("expected numeric cell, got {cell:?}"))
}

fn cell_p(cell: &ResultCell) -> f64 {
    match cell {
        ResultCell::PValue { raw, .. } => *raw,
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected PValue cell, got {other:?}"),
    }
}

#[test]
fn trimmed_means_anova_executes_pairwise_yuen_contrasts_matching_scipy_oracle() {
    let oracles = load_trimmed_yuen_oracles();
    let case_id = "trimmed_means_posthoc_holm_20pct";
    let case = oracles.case(case_id).unwrap();
    let g1 = case.input_f64_vec(&oracles.file, "g1").unwrap();
    let g2 = case.input_f64_vec(&oracles.file, "g2").unwrap();
    let g3 = case.input_f64_vec(&oracles.file, "g3").unwrap();
    let sheet = col_sheet("trimmed-posthoc", &[("G1", &g1), ("G2", &g2), ("G3", &g3)]);

    // 1. Default OneWayAnovaSpec::for_method(TrimmedMeansAnova) -> Holm-Bonferroni all-pairs Yuen contrasts.
    let spec_default = OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova);
    assert_eq!(spec_default.multiplicity.method, MultiplicityMethod::HolmBonferroni);
    let rs = run_kind(&sheet, AnalysisKind::OneWayAnova(spec_default)).expect("trimmed means anova");
    let mc_tab = tab_by_id(&rs, "multiple-comparisons");
    assert_eq!(mc_tab.rows.len(), 3);
    assert_eq!(rs.pairwise_comparisons.len(), 3);
    assert!(mc_tab.column_headers.iter().any(|h| h == "Adjusted P"), "headers={:?}", mc_tab.column_headers);

    let pair_diff: Vec<f64> = (0..3).map(|i| cell_num(&mc_tab.rows[i][0])).collect();
    let pair_t: Vec<f64> = (0..3).map(|i| cell_num(&mc_tab.rows[i][2])).collect();
    let pair_df: Vec<f64> = (0..3).map(|i| cell_num(&mc_tab.rows[i][3])).collect();
    let pair_raw_p: Vec<f64> = (0..3).map(|i| cell_p(&mc_tab.rows[i][4])).collect();
    let pair_holm_p: Vec<f64> = (0..3).map(|i| cell_p(&mc_tab.rows[i][5])).collect();

    oracles.assert_case(
        case_id,
        &[
            ("pair_diff", pair_diff.into()),
            ("pair_t", pair_t.into()),
            ("pair_df", pair_df.into()),
            ("pair_raw_p", pair_raw_p.clone().into()),
            ("pair_holm_p", pair_holm_p.clone().into()),
        ],
    );

    // 2. Vs-control default (control_column = 0 -> G2 vs G1, G3 vs G1) yields 2 comparisons.
    let spec_ctrl = OneWayAnovaSpec {
        method: OneWayMethod::TrimmedMeansAnova,
        multiplicity: OneWayMethod::TrimmedMeansAnova.default_vs_control_multiplicity(0),
        ..OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova)
    };
    let rs_ctrl = run_kind(&sheet, AnalysisKind::OneWayAnova(spec_ctrl)).expect("trimmed means vs control");
    let ctrl_tab = tab_by_id(&rs_ctrl, "multiple-comparisons");
    assert_eq!(ctrl_tab.row_labels, vec!["G2 vs. G1", "G3 vs. G1"]);
    assert_eq!(rs_ctrl.pairwise_comparisons.len(), 2);

    // 3. SelectedPairs restricts family cleanly.
    let spec_sel = OneWayAnovaSpec {
        method: OneWayMethod::TrimmedMeansAnova,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, selected_pairs: Some(vec![(0, 2)]), ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova)
    };
    let rs_sel = run_kind(&sheet, AnalysisKind::OneWayAnova(spec_sel)).expect("trimmed means selected pairs");
    let sel_tab = tab_by_id(&rs_sel, "multiple-comparisons");
    assert_eq!(sel_tab.row_labels, vec!["G1 vs. G3"]);
    assert!(sel_tab.column_headers.iter().any(|h| h == "95% Marginal CI of Diff."), "headers={:?}", sel_tab.column_headers);

    // 4. MultiplicityMethod::None omits the pairwise tab.
    let spec_none = OneWayAnovaSpec {
        method: OneWayMethod::TrimmedMeansAnova,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova)
    };
    let rs_none = run_kind(&sheet, AnalysisKind::OneWayAnova(spec_none)).expect("trimmed means none");
    assert!(rs_none.tabs.iter().all(|t| t.id != "multiple-comparisons"));
    assert!(rs_none.pairwise_comparisons.is_empty());

    // 5. Incompatible DunnRankSum rejects cleanly.
    let spec_bad = OneWayAnovaSpec {
        method: OneWayMethod::TrimmedMeansAnova,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova)
    };
    let err = run_kind(&sheet, AnalysisKind::OneWayAnova(spec_bad)).expect_err("DunnRankSum incompatible with TrimmedMeansAnova");
    assert!(matches!(err, StatsError::IncompatibleAnalysisSpec { .. }));
}

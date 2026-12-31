use curvebook_doc::{AnalysisKind, Cell, CellValue, ContingencyMethod, ContingencySpec, ContingencyTable, DataSheet, ResultCell, TableArchetype};
use curvebook_stats_core::error::StatsError;

use crate::common::{contingency_sheet, run_kind, tab_by_id};

#[test]
fn f62_nnt_translates_indices_across_blank_and_excluded_margins() {
    let run_nnt = |sheet: &DataSheet, t_row: Option<usize>, o_col: Option<usize>| {
        run_kind(
            sheet,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                compute_odds_and_risk_ratios: true,
                nnt_treatment_row: t_row,
                nnt_outcome_column: o_col,
                nnt_outcome_is_adverse: Some(true),
                ..ContingencySpec::default()
            }),
        )
    };
    let nnt_label = |rs: &curvebook_doc::ResultSheet| -> String {
        let tab = tab_by_id(rs, "contingency-ratios");
        let idx = tab.row_labels.iter().position(|r| r.starts_with("Number needed to treat")).expect("NNT row");
        match &tab.rows[idx][0] {
            ResultCell::Text(s) => s.clone(),
            other => panic!("expected text NNT cell, got {other:?}"),
        }
    };

    // 1. Leading blank/excluded row 0 (`Arm0`) compacts `Treatment` (row 1) -> 0, `Control` (row 2) -> 1.
    let mut t_row = ContingencyTable::new(2, 3).unwrap();
    t_row.row_titles = vec![String::from("Arm0"), String::from("Treatment"), String::from("Control")];
    t_row.data_sets[0].title = String::from("Adverse");
    t_row.data_sets[1].title = String::from("None");
    t_row.data_sets[0].cells[0][0] = Cell { value: CellValue::Number(5.0), excluded: true };
    t_row.data_sets[1].cells[0][0] = Cell { value: CellValue::Number(5.0), excluded: true };
    t_row.data_sets[0].cells[1][0] = Cell::number(10.0);
    t_row.data_sets[1].cells[1][0] = Cell::number(90.0);
    t_row.data_sets[0].cells[2][0] = Cell::number(30.0);
    t_row.data_sets[1].cells[2][0] = Cell::number(70.0);
    let sh_row = DataSheet::new("f62-row", "F62 Row", TableArchetype::Contingency(t_row)).unwrap();

    assert!(nnt_label(&run_nnt(&sh_row, Some(1), Some(0)).expect("row 1 = Treatment")).contains("NNTB 5.00"));
    assert!(nnt_label(&run_nnt(&sh_row, Some(2), Some(0)).expect("row 2 = Control")).contains("NNTH 5.00"));
    let err_row = run_nnt(&sh_row, Some(0), Some(0)).expect_err("excluded row 0 must fail");
    assert!(matches!(err_row, StatsError::InvalidParameter { name: "nnt_treatment_row", value } if value == 0.0), "{err_row:?}");

    // 2. Leading excluded col 0 (`ExcludedCol`) compacts `Adverse` (col 1) -> 0, `None` (col 2) -> 1.
    let mut t_col = ContingencyTable::new(3, 2).unwrap();
    t_col.row_titles = vec![String::from("Treatment"), String::from("Control")];
    t_col.data_sets[0].title = String::from("ExcludedCol");
    t_col.data_sets[1].title = String::from("Adverse");
    t_col.data_sets[2].title = String::from("None");
    t_col.data_sets[0].cells[0][0] = Cell { value: CellValue::Number(2.0), excluded: true };
    t_col.data_sets[0].cells[1][0] = Cell { value: CellValue::Number(2.0), excluded: true };
    t_col.data_sets[1].cells[0][0] = Cell::number(10.0);
    t_col.data_sets[2].cells[0][0] = Cell::number(90.0);
    t_col.data_sets[1].cells[1][0] = Cell::number(30.0);
    t_col.data_sets[2].cells[1][0] = Cell::number(70.0);
    let sh_col = DataSheet::new("f62-col", "F62 Col", TableArchetype::Contingency(t_col)).unwrap();

    assert!(nnt_label(&run_nnt(&sh_col, Some(0), Some(1)).expect("col 1 = Adverse")).contains("NNTB 5.00"));
    assert!(nnt_label(&run_nnt(&sh_col, Some(0), Some(2)).expect("col 2 = None")).contains("NNTH 5.00"));
    let err_col = run_nnt(&sh_col, Some(0), Some(0)).expect_err("excluded col 0 must fail");
    assert!(matches!(err_col, StatsError::InvalidParameter { name: "nnt_outcome_column", value } if value == 0.0), "{err_col:?}");

    // 3. Non-empty `selected_data_sets`: `nnt_outcome_column` stays in selected-column space (0 | 1).
    let run_selected = |sheet: &DataSheet, sel: Vec<usize>, o_col: usize| {
        crate::common::run_kind_sel(
            sheet,
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                compute_odds_and_risk_ratios: true,
                nnt_treatment_row: Some(0),
                nnt_outcome_column: Some(o_col),
                nnt_outcome_is_adverse: Some(true),
                ..ContingencySpec::default()
            }),
            sel,
        )
    };
    // `selected_data_sets = [1, 2]` -> pos 0 = Adverse (NNTB 5.00), pos 1 = None (NNTH 5.00).
    assert!(nnt_label(&run_selected(&sh_col, vec![1, 2], 0).expect("sel [1,2] col 0 = Adverse")).contains("NNTB 5.00"));
    assert!(nnt_label(&run_selected(&sh_col, vec![1, 2], 1).expect("sel [1,2] col 1 = None")).contains("NNTH 5.00"));
    // Reordered `selected_data_sets = [2, 1]` -> pos 0 = None (NNTH 5.00), pos 1 = Adverse (NNTB 5.00).
    assert!(nnt_label(&run_selected(&sh_col, vec![2, 1], 0).expect("sel [2,1] col 0 = None")).contains("NNTH 5.00"));
    assert!(nnt_label(&run_selected(&sh_col, vec![2, 1], 1).expect("sel [2,1] col 1 = Adverse")).contains("NNTB 5.00"));
    // Reordered 2-col table `selected_data_sets = [1, 0]` (`None` first, `Adverse` second): pos 0 = None (NNTH 5.00).
    let sh_2x2 = contingency_sheet("f62-2x2-reord", &[&[10, 90], &[30, 70]]);
    assert!(nnt_label(&run_selected(&sh_2x2, vec![1, 0], 0).expect("sel [1,0] col 0 = col1")).contains("NNTH 5.00"));
    assert!(nnt_label(&run_selected(&sh_2x2, vec![1, 0], 1).expect("sel [1,0] col 1 = col0")).contains("NNTB 5.00"));
}

#[test]
fn sparse_and_zero_cell_2x2_tables_explain_unavailable_and_unbounded_effect_cis() {
    use curvebook_doc::{CiBound, ContingencyMethod};

    let run_2x2 = |id: &str, rows: &[&[u64]], method: ContingencyMethod| {
        run_kind(
            &contingency_sheet(id, rows),
            AnalysisKind::Contingency(ContingencySpec {
                method,
                compute_odds_and_risk_ratios: true,
                compute_sensitivity_specificity: true,
                compute_phi_and_cramers_v: true,
                ..ContingencySpec::default()
            }),
        )
        .expect("contingency result")
    };

    // 1. McNemar with zero column margin [[5, 0], [3, 0]] preserves 2x2 alignment: OR and Specificity CIs are unavailable with explicit reason, while RD/PPV/NPV stay numeric.
    let zero_col = run_2x2("sc-a17-zero-col", &[&[5, 0], &[3, 0]], ContingencyMethod::McNemarPaired);
    let rt_col = tab_by_id(&zero_col, "contingency-ratios");
    let or_idx = rt_col.row_labels.iter().position(|l| l == "Odds ratio (Baptista-Pike CI)").unwrap();
    let spec_idx = rt_col.row_labels.iter().position(|l| l.starts_with("Specificity")).unwrap();
    let rd_idx = rt_col.row_labels.iter().position(|l| l == "Risk difference (Newcombe CI)").unwrap();
    assert!(
        matches!(&rt_col.rows[or_idx][1], ResultCell::Text(s) if s.contains("Undefined:") && s.contains("zero column margin")),
        "zero-column-margin OR CI cell must explain reason instead of Empty, got {:?}",
        rt_col.rows[or_idx][1]
    );
    assert!(
        matches!(&rt_col.rows[spec_idx][1], ResultCell::Text(s) if s.contains("Undefined:") && s.contains("zero column margin")),
        "zero-column-margin Specificity CI cell must explain reason, got {:?}",
        rt_col.rows[spec_idx][1]
    );
    assert!(matches!(rt_col.rows[rd_idx][0], ResultCell::Number { value, .. } if value.is_finite()), "available RD estimate must be retained");
    assert!(rt_col.footnotes.iter().any(|f| f.contains("zero column margin")));
    assert!(zero_col.checklist.iter().any(|c| c.assumption == "Unavailable or unbounded effect-size intervals"));

    // 2. McNemar with zero discordant pairs [[5, 0], [0, 4]]: discordant OR CI cell explains b = c = 0.
    let zero_disc = run_2x2("sc-a17-zero-disc", &[&[5, 0], &[0, 4]], ContingencyMethod::McNemarPaired);
    let mc_tab = tab_by_id(&zero_disc, "contingency-mcnemar");
    let dor_idx = mc_tab.row_labels.iter().position(|l| l == "Discordant odds ratio (Clopper-Pearson)").unwrap();
    assert!(
        matches!(&mc_tab.rows[dor_idx][1], ResultCell::Text(s) if s.contains("Undefined:") && s.contains("zero discordant pairs")),
        "zero-discordant-pairs OR CI cell must explain reason, got {:?}",
        mc_tab.rows[dor_idx][1]
    );
    assert!(mc_tab.footnotes.iter().any(|f| f.contains("zero discordant pairs")));

    // 3. Single zero cell in reference group [[5, 2], [0, 4]]: OR and RR retain ∞ & Open upper CI with explicit footnote.
    let zero_ref = run_2x2("sc-a17-zero-ref", &[&[5, 2], &[0, 4]], ContingencyMethod::FisherExact);
    let rt_ref = tab_by_id(&zero_ref, "contingency-ratios");
    let rr_idx = rt_ref.row_labels.iter().position(|l| l == "Relative risk (Koopman CI)").unwrap();
    assert_eq!(rt_ref.rows[rr_idx][0], ResultCell::Text(String::from("∞")));
    assert!(matches!(rt_ref.rows[rr_idx][1], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Open }));
    assert!(rt_ref.footnotes.iter().any(|f| f.contains("Relative risk") && f.contains("zero cell in reference group")));

    // 4. Perfect separation [[10, 0], [0, 5]]: OR retains ∞ & Open upper CI with perfect-separation footnote.
    let sep = run_2x2("sc-a17-sep", &[&[10, 0], &[0, 5]], ContingencyMethod::FisherExact);
    let rt_sep = tab_by_id(&sep, "contingency-ratios");
    assert!(rt_sep.footnotes.iter().any(|f| f.contains("perfect separation") && f.contains("∞")));
}

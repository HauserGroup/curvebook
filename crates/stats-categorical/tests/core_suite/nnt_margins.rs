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

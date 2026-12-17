use super::*;
use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, SheetId, TableArchetype, VariableRole};

#[test]
fn resolve_mv_columns_excludes_label_and_categorical_from_x_and_y() {
    let mut mv = MultipleVariablesTable::new(4, 6).unwrap();
    for (c, (title, role)) in [
        ("Well", VariableRole::Label),
        ("Compound", VariableRole::Categorical),
        ("LogConcM", VariableRole::Continuous),
        ("Response", VariableRole::Continuous),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[c].title = String::from(title);
        mv.variables[c].lock_role(role);
    }

    let rows = [
        ("A1", "InhibitorA", -9.0, 98.0),
        ("A2", "InhibitorA", -7.0, 50.0),
        ("A3", "InhibitorA", -5.0, 2.0),
        ("B1", "InhibitorB", -9.0, 99.0),
        ("B2", "InhibitorB", -6.0, 76.0),
        ("B3", "InhibitorB", -4.0, 3.0),
    ];
    for (r, &(well, cmpd, x, y)) in rows.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(well);
        mv.variables[1].cells[r] = Cell::text(cmpd);
        mv.variables[2].cells[r] = Cell::number(x);
        mv.variables[3].cells[r] = Cell::number(y);
    }

    let (x_cols, y_col, group_cols) = resolve_mv_columns(&mv, &[], &MultivarExtractionSpec::default()).unwrap();
    assert_eq!(x_cols, vec![2]);
    assert_eq!(y_col, 3);
    assert_eq!(group_cols, vec![1]);

    let ds = DataSheet::new(SheetId::new("mv-4pl"), "MV 4PL", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    let series = extract_datasets_from_sheet(&ds, &[]).unwrap();
    assert_eq!(series.len(), 2);
    assert_eq!(series[0].label, "InhibitorA");
    assert_eq!(series[1].label, "InhibitorB");
    assert_eq!(series[0].points.len(), 3);
    assert_eq!(series[0].points[1].x, vec![-7.0]);
    assert_eq!(series[0].points[1].y, 50.0);

    // Even when selected_data_sets includes Label + Categorical indices, numeric X/Y + grouping still resolve cleanly.
    let (x_all, y_all, g_all) = resolve_mv_columns(&mv, &[0, 1, 2, 3], &MultivarExtractionSpec::default()).unwrap();
    assert_eq!(x_all, vec![2]);
    assert_eq!(y_all, 3);
    assert_eq!(g_all, vec![1]);

    // Trailing Label column and numeric Label tokens must also be excluded.
    let mut mv_trailing = MultipleVariablesTable::new(5, 6).unwrap();
    for c in 0..4 {
        mv_trailing.variables[c] = mv.variables[c].clone();
    }
    mv_trailing.variables[0].cells = (0..6).map(|i| Cell::number((100 + i) as f64)).collect();
    mv_trailing.variables[4].title = String::from("Notes");
    mv_trailing.variables[4].lock_role(VariableRole::Label);
    mv_trailing.variables[4].cells = (0..6).map(|i| Cell::number((900 + i) as f64)).collect();

    let (xt, yt, gt) = resolve_mv_columns(&mv_trailing, &[], &MultivarExtractionSpec::default()).unwrap();
    assert_eq!(xt, vec![2]);
    assert_eq!(yt, 3);
    assert_eq!(gt, vec![1]);

    // Explicit 2-column numeric subset remains ungrouped.
    let (x_sub, y_sub, g_sub) = resolve_mv_columns(&mv, &[2, 3], &MultivarExtractionSpec::default()).unwrap();
    assert_eq!(x_sub, vec![2]);
    assert_eq!(y_sub, 3);
    assert!(g_sub.is_empty());
}

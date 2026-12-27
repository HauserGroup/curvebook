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

#[test]
fn cell_has_entry_distinguishes_empty_excluded_and_populated_cells() {
    assert!(!cell_has_entry(None));
    let empty = Cell::empty();
    assert!(!cell_has_entry(Some(&empty)));
    let num = Cell::number(4.2);
    assert!(cell_has_entry(Some(&num)));
    let mut excluded_empty = Cell::empty();
    excluded_empty.excluded = true;
    assert!(cell_has_entry(Some(&excluded_empty)));
}

#[test]
fn collapse_datasets_to_row_means_preserving_n_clears_sd_only_for_pre_summarized() {
    let mut datasets = vec![
        DatasetSeries {
            data_set_index: 0,
            label: "PreSum".to_owned(),
            points: vec![DataPoint {
                x: vec![1.0],
                y: 10.0,
                sd: Some(1.5),
                n: Some(4.0),
                explicit_weight: None,
                source_subcolumn: 0,
                data_set_index: 0,
                row: 0,
            }],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: true,
            column_title_value: None,
        },
        DatasetSeries {
            data_set_index: 1,
            label: "Raw".to_owned(),
            points: vec![DataPoint {
                x: vec![1.0],
                y: 10.0,
                sd: Some(0.8),
                n: Some(1.0),
                explicit_weight: None,
                source_subcolumn: 0,
                data_set_index: 1,
                row: 0,
            }],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        },
    ];

    collapse_datasets_to_row_means_preserving_n(&mut datasets);

    assert_eq!(datasets[0].points[0].sd, None);
    assert_eq!(datasets[0].points[0].n, Some(4.0));
    assert!(datasets[0].is_pre_summarized);
    assert_eq!(datasets[1].points[0].sd, Some(0.8));
    assert_eq!(datasets[1].points[0].n, Some(1.0));
}

#[test]
fn scan_mv_fit_column_audit_counts_excluded_and_non_numeric_across_roles() {
    let mut mv = MultipleVariablesTable::new(4, 3).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[1].title = String::from("Dose");
    mv.variables[2].title = String::from("RespA");
    mv.variables[3].title = String::from("RespB");

    // Group col 0: 1 excluded cell.
    mv.variables[0].cells[0] = Cell::text("Ctrl");
    mv.variables[0].cells[0].excluded = true;
    mv.variables[0].cells[1] = Cell::text("Ctrl");
    mv.variables[0].cells[2] = Cell::text("Treated");

    // X col 1: 2 excluded cells + 1 non-numeric text cell.
    mv.variables[1].cells[0] = Cell::number(1.0);
    mv.variables[1].cells[0].excluded = true;
    mv.variables[1].cells[1] = Cell::number(2.0);
    mv.variables[1].cells[1].excluded = true;
    mv.variables[1].cells[2] = Cell::text("bad_x");

    // Y col 2: 1 excluded cell + 2 non-numeric text cells.
    mv.variables[2].cells[0] = Cell::number(5.0);
    mv.variables[2].cells[0].excluded = true;
    mv.variables[2].cells[1] = Cell::text("nd");
    mv.variables[2].cells[2] = Cell::text("na");

    // Y col 3: all valid numbers (0 excluded, 0 non-numeric).
    mv.variables[3].cells[0] = Cell::number(1.0);
    mv.variables[3].cells[1] = Cell::number(2.0);
    mv.variables[3].cells[2] = Cell::number(3.0);

    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Regression, 0);
    let ignored = scan_mv_fit_column_audit(&mv, &[0], &[1], &[2, 3], &mut accounting);

    assert_eq!(accounting.excluded_cells, 4);
    assert_eq!(accounting.ignored_non_numeric_cells, 3);
    assert_eq!(ignored, vec![(String::from("Dose"), 1), (String::from("RespA"), 2)]);
}

#[test]
fn grouped_extraction_omits_non_numeric_rows_when_numeric_titles_exist_and_falls_back_when_none_do() {
    // When at least one row has a finite numeric spacing or numeric row title, non-numeric rows
    // (such as "control" or "Vehicle") are omitted and recorded in accounting instead of receiving
    // their row index as X.
    let mut g = curvebook_doc::GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 4).unwrap();
    g.row_numeric_spacing = Some(vec![Some(f64::NAN), Some(f64::INFINITY), Some(f64::NEG_INFINITY), Some(42.5)]);
    g.row_titles = vec!["10 mg".to_owned(), "control".to_owned(), "20 mg".to_owned(), "99 mg".to_owned()];
    for (row, y) in [1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        g.data_sets[0].cells[row][0] = Cell::number(y);
    }
    let extracted = extract_from_grouped_with_accounting(&g, &[]).unwrap();
    let xs: Vec<f64> = extracted.datasets[0].points.iter().map(|p| p.x0()).collect();
    assert_eq!(xs, vec![10.0, 20.0, 42.5]);
    assert_eq!(extracted.accounting.omitted_non_numeric, 1);

    // When NO row has finite numeric spacing or a numeric title, row indices (0, 1, 2, ...) remain the fallback.
    let mut g_ord = curvebook_doc::GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 3).unwrap();
    g_ord.row_numeric_spacing = Some(vec![Some(f64::NAN), Some(f64::INFINITY), Some(f64::NEG_INFINITY)]);
    g_ord.row_titles = vec!["Low".to_owned(), "Medium".to_owned(), "High".to_owned()];
    for (row, y) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        g_ord.data_sets[0].cells[row][0] = Cell::number(y);
    }
    let extracted_ord = extract_from_grouped_with_accounting(&g_ord, &[]).unwrap();
    let xs_ord: Vec<f64> = extracted_ord.datasets[0].points.iter().map(|p| p.x0()).collect();
    assert_eq!(xs_ord, vec![0.0, 1.0, 2.0]);
    assert_eq!(extracted_ord.accounting.omitted_non_numeric, 0);
}

#[test]
fn grouped_row_titles_with_different_units_share_one_x_scale() {
    let xs = |titles: [&str; 3]| {
        let mut table = curvebook_doc::GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 3).unwrap();
        for (r, title) in titles.iter().enumerate() {
            table.row_titles[r] = (*title).to_owned();
            table.data_sets[0].cells[r][0] = Cell::number(1.0 + r as f64);
        }
        let sheet = DataSheet::new(SheetId::new("g"), "Doses", TableArchetype::Grouped(table)).unwrap();
        extract_datasets_from_sheet(&sheet, &[]).map(|sets| sets[0].points.iter().map(|p| p.x[0]).collect::<Vec<_>>())
    };
    let near = |got: Vec<f64>, want: [f64; 3]| {
        assert!(got.len() == 3 && got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 1e-12 * w), "{got:?} is not {want:?}");
    };
    near(xs(["0 nM", "100 nM", "1 uM"]).unwrap(), [0.0, 100.0, 1000.0]);
    near(xs(["0", "10", "20"]).unwrap(), [0.0, 10.0, 20.0]);
    near(xs(["10 nM", "20", "30 nM"]).unwrap(), [10.0, 20.0, 30.0]);
    let err = xs(["1 nM", "10 nM", "1 mg"]).unwrap_err();
    assert!(matches!(&err, FitError::HookResolutionError { message } if message.contains("`1 mg`")), "{err}");
}

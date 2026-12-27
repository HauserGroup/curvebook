use super::{GridViewState, ImportOriginKind, MoveDirection};
use curvebook_doc::{
    Cell, CellCoord, DataSheet, LinkBorderColor, MultipleVariablesTable, ProjectDocument, SubcolumnMode, TableArchetype, VariableRole, XyTable,
};
use curvebook_tools::{GridCellCoord, SelectionQuickStats};

#[test]
fn quick_stats_computes_n_excluded_mean_sd_sem_median_sum() {
    let xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    let mut sheet = DataSheet::new("d1", "Assay", TableArchetype::Xy(xy)).unwrap();
    for (r, v) in [10.0, 12.0, 14.0, 16.0, 999.0].iter().enumerate() {
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(*v)).unwrap();
    }
    sheet.set_excluded(CellCoord::new(4, 0, 0), true).unwrap();

    let stats = SelectionQuickStats::from_data_sheet(&sheet, GridCellCoord::new(0, 0, 0), GridCellCoord::new(5, 0, 0));
    assert_eq!(stats.selected_cells, 6);
    assert_eq!(stats.numeric_count, 4);
    assert_eq!(stats.excluded_count, 1);
    assert!((stats.sum.unwrap() - 52.0).abs() < 1e-12);
    assert!((stats.mean.unwrap() - 13.0).abs() < 1e-12);
    assert!((stats.median.unwrap() - 13.0).abs() < 1e-12);
    let expected_sd = (20.0_f64 / 3.0).sqrt();
    assert!((stats.sd.unwrap() - expected_sd).abs() < 1e-12);
    assert!((stats.sem.unwrap() - expected_sd / 2.0).abs() < 1e-12);
}

#[test]
fn formula_bar_autocompletes_columns_and_functions() {
    let mut doc = ProjectDocument::default();
    let mut mv = MultipleVariablesTable::new(3, 4).unwrap();
    mv.variables[0].title = String::from("Body Mass");
    mv.variables[1].title = String::from("Height_m");
    mv.variables[2].title = String::from("BMI");
    let sheet = DataSheet::new("mv-1", "Cohort", TableArchetype::MultipleVariables(mv)).unwrap();
    doc.add_data_sheet(sheet).unwrap();

    let mut grid = GridViewState::default();
    let ds = doc.data_sheet(&"mv-1".into()).unwrap();
    grid.formula_bar.open_for_column(ds, 2, Some(&doc));
    grid.formula_bar.set_input("= [Body", None, &doc);
    assert!(grid.formula_bar.completions.iter().any(|c| c.insert_text == "[Body Mass]"));
    assert!(grid.formula_bar.accept_completion(&doc));
    assert_eq!(grid.formula_bar.input, "= [Body Mass]");
    assert!(grid.formula_bar.is_valid);

    grid.formula_bar.set_input("= zsc", None, &doc);
    assert!(grid.formula_bar.completions.iter().any(|c| c.insert_text == "zscore("));
}

#[test]
fn variables_dialog_and_import_wizard_and_boundary_navigation() {
    let mut doc = ProjectDocument::default();
    let mut mv = MultipleVariablesTable::new(2, 5).unwrap();
    mv.variables[0].title = String::from("EyeColor");
    for (r, s) in ["Hzel", "Blue", "Hazel", "Blue", ""].iter().enumerate() {
        if !s.is_empty() {
            mv.variables[0].cells[r] = Cell::text(*s);
        }
    }
    mv.variables[0].refresh_inferred_role();
    let sheet = DataSheet::new("mv-1", "Cohort", TableArchetype::MultipleVariables(mv)).unwrap();
    doc.add_data_sheet(sheet).unwrap();

    let ds = doc.data_sheet(&"mv-1".into()).unwrap();
    let mut grid = GridViewState::default();
    let strip = grid.variable_role_strip(ds);
    assert_eq!(strip[0].role, VariableRole::Categorical);
    assert!(strip[0].role_inferred);

    grid.variables_dialog.open_for_column(ds, 0);
    grid.variables_dialog.merge_levels_into(&["Hzel"], "Hazel");
    let (edited, levels) = grid.variables_dialog.preview_recode(ds).unwrap();
    assert_eq!(edited, 1);
    assert_eq!(levels.len(), 2);

    // Boundary navigation stops at row 3 (last filled cell before blank row 4).
    grid.tool.select_single(GridCellCoord::new(0, 0, 0));
    grid.navigate(ds, MoveDirection::Down, true, true);
    assert_eq!(grid.tool.active, Some(GridCellCoord::new(3, 0, 0)));

    // 4-stage Import & Paste Special / Paste Link preview.
    grid.import.is_live_link = true;
    grid.import.origin_kind = ImportOriginKind::ExternalDelimitedFile;
    grid.import.delimiter = ',';
    grid.import.decimal_separator = ',';
    grid.import.raw_text = String::from("12,5*;14,0");
    grid.import.delimiter = ';';
    assert_eq!(grid.import.preview_border_color(Some(&doc)), Some(LinkBorderColor::Charcoal));
    let preview = grid.import.preview_grid(Some(&doc));
    assert!(preview[0][0].excluded);
    assert_eq!(preview[0][0].value.finite_f64(), Some(12.5));
}

#[test]
fn rv50_one_million_row_range_selection_and_brushing_completes_under_5ms_without_giant_alloc() {
    use std::time::Instant;

    use curvebook_doc::MAX_ROWS;

    // Allocate a 1,000,000-row sheet with 25 populated rows (outside timed selection/brushing region).
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, MAX_ROWS).expect("1M-row XyTable");
    for r in 0..25 {
        xy.x_cells[r][0] = Cell::number(r as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r as f64) * 2.0);
        xy.data_sets[1].cells[r][0] = Cell::number((r as f64) * 3.0);
    }
    let sheet = DataSheet::new("xy-rv50-1m", "1M Sheet", TableArchetype::Xy(xy)).expect("datasheet");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(sheet).expect("add sheet");
    doc.active_sheet_id = Some("xy-rv50-1m".into());
    let ds = doc.data_sheet(&"xy-rv50-1m".into()).expect("active ds");

    let mut grid = GridViewState::default();
    let t0 = Instant::now();
    grid.select_single_for_sheet(&ds.id, GridCellCoord::new(0, 0, 0));
    grid.extend_shift_range(ds, GridCellCoord::new(MAX_ROWS - 1, 1, 0));
    grid.refresh_selection_stats(&doc);
    let coords = grid.all_selected_coords(ds);
    let targets = grid.selected_graph_point_targets(ds, 2);
    let frame = grid.visible_frame(&doc).expect("visible frame");
    let elapsed = t0.elapsed();

    if !cfg!(debug_assertions) {
        assert!(elapsed < std::time::Duration::from_millis(5), "1,000,000-row selection + brushing exceeded 5 ms release budget: {elapsed:?}");
    }
    // Contiguous range selection stays in O(1) bounds (`selected_coords` unmaterialized) while `is_cell_selected` covers all 1M rows.
    assert!(grid.selected_coords.is_empty(), "rectangular range must not materialize millions of selected_coords");
    assert!(grid.is_cell_selected(ds, GridCellCoord::new(0, 0, 0)));
    assert!(grid.is_cell_selected(ds, GridCellCoord::new(MAX_ROWS - 1, 1, 0)));
    assert!(grid.quick_stats.is_none());
    // Materialized brushing / coordinates intersect `0..populated_rows` (`25 * 2 = 50` cells, not 2,000,000).
    assert_eq!(coords.len(), 50);
    assert_eq!(targets.len(), 50);
    assert!(frame.rows.iter().all(|r| r.cells.iter().all(|c| c.visual.is_selected)));
}

#[test]
fn one_million_row_selection_block_scan_handles_late_columns_distant_tail_and_sparse_windows() {
    use std::time::Instant;

    use curvebook_doc::{ColumnDesignHint, ColumnTable, MAX_ROWS};

    // 1. 1M-row XY sheet where `x_cells` and `data_sets[0]` are empty, `data_sets[1]` has rows 0..25
    //    plus a distant tail row at 500_000: block-scanning must find row 0 immediately without
    //    scanning 1M empty cells in earlier columns, and trim trailing empty rows within the window.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, MAX_ROWS).expect("1M-row XyTable");
    for r in 0..25 {
        xy.data_sets[1].cells[r][0] = Cell::number(r as f64);
    }
    xy.data_sets[1].cells[500_000][0] = Cell::number(999.0);
    let sheet = DataSheet::new("xy-1m-late-col", "1M Late Col", TableArchetype::Xy(xy)).expect("datasheet");
    let mut grid = GridViewState::default();
    let t0 = Instant::now();
    grid.select_single_for_sheet(&sheet.id, GridCellCoord::new(0, 0, 0));
    grid.extend_shift_range(&sheet, GridCellCoord::new(MAX_ROWS - 1, 1, 0));
    let coords = grid.all_selected_coords(&sheet);
    let targets = grid.selected_graph_point_targets(&sheet, 2);
    let elapsed = t0.elapsed();
    if !cfg!(debug_assertions) {
        assert!(elapsed < std::time::Duration::from_millis(5), "late-column 1M selection exceeded 5 ms release budget: {elapsed:?}");
    }
    assert_eq!(coords.len(), 50);
    assert_eq!(targets.len(), 50);

    // 2. Sparse/windowed range boundaries on a 6,000-row table (`max_rows_for_cols = 2,048` for 2 cols).
    struct SparseCase {
        name: &'static str,
        populated: &'static [(usize, f64)],
        expected_len: usize,
        expected_row_bounds: Option<(usize, usize)>,
    }
    let cases = [
        SparseCase { name: "leading_blanks_within_cap", populated: &[(5, 1.0), (24, 2.0)], expected_len: 50, expected_row_bounds: Some((0, 24)) },
        SparseCase {
            name: "leading_blanks_crossing_cap",
            populated: &[(1_000, 1.0), (3_000, 2.0)],
            expected_len: 4_002,
            expected_row_bounds: Some((1_000, 3_000)),
        },
        SparseCase {
            name: "sparse_tail_past_cap",
            populated: &[(5_500, 1.0), (5_502, 2.0)],
            expected_len: 6,
            expected_row_bounds: Some((5_500, 5_502)),
        },
        SparseCase { name: "completely_empty", populated: &[], expected_len: 0, expected_row_bounds: None },
    ];
    for case in cases {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6_000).expect("6k column table");
        for &(row, val) in case.populated {
            col.data_sets[1].cells[row][0] = Cell::number(val);
        }
        let ds = DataSheet::new(case.name, case.name, TableArchetype::Column(col)).expect("datasheet");
        let mut g = GridViewState::default();
        g.select_single_for_sheet(&ds.id, GridCellCoord::new(0, 0, 0));
        g.extend_shift_range(&ds, GridCellCoord::new(5_999, 1, 0));
        let c = g.all_selected_coords(&ds);
        let t = g.selected_graph_point_targets(&ds, 2);
        assert_eq!((c.len(), t.len()), (case.expected_len, case.expected_len), "case {} len mismatch", case.name);
        let actual_bounds = c.first().zip(c.last()).map(|(a, b)| (a.row, b.row));
        assert_eq!(actual_bounds, case.expected_row_bounds, "case {} row bounds mismatch", case.name);
    }
}

#[test]
fn audit_14_conditional_aggregate_hints_match_evaluator_arg_order() {
    use curvebook_doc::{VariableColumn, VariableSource};
    use curvebook_engine::Session;
    use serde_json::json;

    use super::FORMULA_BUILTINS;
    use crate::UiApp;
    use crate::egui_shell::trailing_studio::studio_formula_signature;

    let find_builtin = |name: &str| {
        FORMULA_BUILTINS.iter().find(|(label, _, _, _)| label.starts_with(&format!("{name}("))).map(|(label, insert, _, _)| (*label, *insert))
    };
    assert_eq!(find_builtin("countif"), Some(("countif(cond)", "countif(")));
    assert_eq!(find_builtin("sumif"), Some(("sumif(var, cond)", "sumif(")));
    assert_eq!(find_builtin("meanif"), Some(("meanif(var, cond)", "meanif(")));
    assert!(
        !FORMULA_BUILTINS.iter().any(|(label, _, _, _)| label.contains("(cond, var)")),
        "FORMULA_BUILTINS must not suggest reversed (cond, var) hints"
    );

    assert_eq!(studio_formula_signature("countif"), Some("countif(cond)"));
    assert_eq!(studio_formula_signature("sumif"), Some("sumif(var, cond)"));
    assert_eq!(studio_formula_signature("meanif"), Some("meanif(var, cond)"));

    let mut mv = MultipleVariablesTable::new(2, 2).unwrap();
    mv.variables[0] = VariableColumn {
        title: String::from("Reading"),
        role: VariableRole::Continuous,
        role_inferred: false,
        source: VariableSource::Entered,
        level_order: Default::default(),
        cells: vec![Cell::number(1.0), Cell::number(10.0)].into(),
        display_decimals: None,
    };
    mv.variables[1] = VariableColumn {
        title: String::from("Flag"),
        role: VariableRole::Continuous,
        role_inferred: false,
        source: VariableSource::Entered,
        level_order: Default::default(),
        cells: vec![Cell::number(1.0), Cell::number(0.0)].into(),
        display_decimals: None,
    };
    let sheet = DataSheet::new("mv-14", "Conditional", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(sheet).unwrap();
    doc.active_sheet_id = Some("mv-14".into());

    let mut grid = GridViewState::default();
    let ds = doc.data_sheet(&"mv-14".into()).unwrap();
    grid.formula_bar.open_for_new_column(ds, "CondSum", Some(&doc));
    grid.formula_bar.set_input("= sumi", None, &doc);
    assert!(grid.formula_bar.completions.iter().any(|c| c.label == "sumif(var, cond)" && c.insert_text == "sumif("));
    grid.formula_bar.set_input("= meani", None, &doc);
    assert!(grid.formula_bar.completions.iter().any(|c| c.label == "meanif(var, cond)" && c.insert_text == "meanif("));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("table.setCalculatedVariable", json!({ "sheet_id": "mv-14", "title": "CondSum", "formula": "= sumif(Reading, Flag)" }))
        .expect("evaluate sumif(Reading, Flag)");
    let updated_ds = app.document().data_sheet(&"mv-14".into()).unwrap();
    let TableArchetype::MultipleVariables(updated_mv) = &updated_ds.archetype else {
        panic!("expected MultipleVariables table");
    };
    let cond_sum = updated_mv.variables.iter().find(|v| v.title == "CondSum").expect("CondSum variable");
    assert_eq!(cond_sum.cells[0].active_number(), Some(1.0));
    assert_eq!(cond_sum.cells[1].active_number(), Some(1.0));
}

#[test]
fn localized_draft_formatting_and_x_append_preserve_comma_decimal_values() {
    use crate::i18n::LocalePreset;
    let de = LocalePreset::for_locale("de");
    assert_eq!(crate::grid_view::format_localized_draft_f64(0.7075, &de), "0,7075");
    assert_eq!(crate::grid_view::format_localized_draft_f64(1.125, &de), "1,125");
    assert_eq!(crate::grid_view::format_localized_draft_f64(12.345, &de), "12,345");
    for v in [0.7075_f64, 1.125, 12.345, -0.5] {
        let draft = crate::grid_view::format_localized_draft_f64(v, &de);
        let parsed = crate::grid_view::parse_localized_number_input(&draft, &de).expect("comma-decimal draft must parse");
        assert!((parsed - v).abs() < 1e-12, "round-trip mismatch for {v}: draft={draft}, parsed={parsed}");
    }
    // CB-394: appending digits to an existing X cell under de-DE must not scale by 1000x
    let existing = crate::grid_view::formatting::cell_existing_text(Some(&Cell::number(1.1)), &de);
    assert_eq!(existing, "1,1");
    let appended = format!("{existing}23");
    let parsed = crate::grid_view::parse_grid_scalar_value(&appended, &de);
    assert_eq!(parsed, serde_json::json!(1.123));
}

#[test]
fn discontiguous_selection_and_sparse_linked_region_overlap_stay_consistent() {
    let sheet_id = curvebook_doc::SheetId::new("s-sel");
    let mut grid = GridViewState::default();
    grid.select_single_for_sheet(&sheet_id, GridCellCoord::new(0, 0, 0));
    grid.tool.extend_selection(GridCellCoord::new(3, 2, 0));
    // CB-397: setting a single coord syncs tool.anchor and tool.active
    grid.set_selected_coords_for_sheet(&sheet_id, vec![GridCellCoord::new(2, 1, 0)]);
    assert_eq!(grid.tool.anchor, Some(GridCellCoord::new(2, 1, 0)));
    assert_eq!(grid.tool.active, Some(GridCellCoord::new(2, 1, 0)));
    assert!(!grid.has_discontiguous_selection_for_sheet(&sheet_id));

    grid.set_selected_coords_for_sheet(&sheet_id, vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 1, 0)]);
    assert!(grid.has_discontiguous_selection_for_sheet(&sheet_id));

    // CB-396: sparse owned_cells gap must NOT be treated as overlapping
    let reg = curvebook_doc::LinkedDataRegion {
        id: String::from("lnk-sparse"),
        spec: curvebook_doc::ImportLinkSpec {
            source: curvebook_doc::LinkSource::Clipboard,
            filter: curvebook_doc::ImportFilterSpec::default(),
            placement: curvebook_doc::ImportPlacementSpec::default(),
        },
        target_range: curvebook_doc::SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(4, 0, 0)),
        provenance_summary: String::new(),
        owned_cells: Some(vec![CellCoord::new(0, 0, 0), CellCoord::new(4, 0, 0)]),
        source_digest: None,
        record_source_constants: false,
    };
    let gap = curvebook_doc::SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(2, 0, 0));
    assert!(!crate::grid_view::range_overlaps_linked_region(gap, &reg));
    let hit = curvebook_doc::SheetCellRange::new(CellCoord::new(4, 0, 0), CellCoord::new(4, 0, 0));
    assert!(crate::grid_view::range_overlaps_linked_region(hit, &reg));
}

#[test]
fn copying_a_large_ctrl_click_selection_keeps_columns_aligned() {
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 6, 1100).unwrap();
    for c in 0..6 {
        for r in 0..1100 {
            col.data_sets[c].cells[r][0] = Cell::number((c * 10_000 + r) as f64);
        }
    }
    let sheet = DataSheet::new("d1", "Large", TableArchetype::Column(col)).unwrap();
    let mut grid = GridViewState::default();
    grid.select_single_for_sheet(&sheet.id, GridCellCoord::new(0, 0, 0));
    grid.extend_shift_range(&sheet, GridCellCoord::new(1023, 3, 0));
    grid.toggle_cmd_selection(&sheet, GridCellCoord::new(5, 5, 0));
    grid.toggle_cmd_selection(&sheet, GridCellCoord::new(2, 0, 0));

    let plan = grid.prepare_clipboard_selection(&sheet, '.').unwrap();
    let lines: Vec<&str> = plan.tsv.lines().collect();
    assert_eq!(lines.len(), 1024);
    assert_eq!(lines[0], "0\t10000\t20000\t30000\t");
    assert_eq!(lines[2], "\t10002\t20002\t30002\t");
    assert_eq!(lines[5], "5\t10005\t20005\t30005\t50005");
}

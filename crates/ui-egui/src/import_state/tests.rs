use curvebook_doc::{CellCoord, DataSheet, SubcolumnMode, TableArchetype};

use super::preview_eval::parse_plate_cell_opt;
use super::*;
use crate::UiApp;
use crate::egui_shell::UiIntentOutcome;
use crate::i18n::LocalePreset;

#[test]
fn delta_ui_1_2_7_import_preview_plate_window_and_raw_filter() {
    // Non-plate shape (110x2) must be refused by `extract_plate_values_for_editor` (`CB-1820`).
    let mut non_plate_csv = String::from("Label,C1,C2\n");
    for i in 0..110 {
        non_plate_csv.push_str(&format!("Row{i},{i},{}\n", i * 2));
    }
    let mut st = ImportState {
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: non_plate_csv,
        header_rows: 1,
        has_row_titles: false,
        ..ImportState::default()
    };
    assert!(st.extract_plate_values_for_editor().is_none(), "110x2 non-plate shape must be refused");

    // Genuine 16x24 (384-well) plate extracts all 24 columns without MAX_PREVIEW_COLS truncation.
    let mut plate384_csv = String::from("Row,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24\n");
    for r in 0..16 {
        let row_lbl = (b'A' + (r as u8)) as char;
        plate384_csv.push(row_lbl);
        for c in 0..24 {
            plate384_csv.push_str(&format!(",{}", r * 100 + c));
        }
        plate384_csv.push('\n');
    }
    let plate_st = ImportState {
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: plate384_csv,
        header_rows: 1,
        has_row_titles: false,
        ..ImportState::default()
    };
    let (vals, is_384) = plate_st.extract_plate_values_for_editor().expect("384-well plate extraction should succeed");
    assert!(is_384);
    assert_eq!(vals.len(), 384);
    assert_eq!(vals[0], Some(0.0));
    assert_eq!(vals[23], Some(23.0));
    assert_eq!(vals[15 * 24 + 23], Some(1523.0));

    st.skip_rows = 2;
    st.row_filter.row_end = Some(5);
    let prep = st.prepare_delimited_for_import().expect("delimited prepare must succeed");
    assert_eq!(prep.raw_filter.row_window, Some((2, 5)));
    assert!(prep.skipped_notices.iter().any(|n| n.contains("3..=6")), "1-based row window notice expected, got {:?}", prep.skipped_notices);
}

#[test]
fn preview_and_unlinked_commit_slice_raw_window_before_blank_drop_and_gate_live_link() {
    let dir = std::env::temp_dir().join(format!("cb_t1e3_blank_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let csv_path = dir.join("sample.csv");
    let raw_csv = "Preamble1\nPreamble2\nA,B\n,\n10,20\n30,40\n50,60\n70,80\n";
    std::fs::write(&csv_path, raw_csv).expect("write csv");

    let mut st = ImportState {
        file_path: csv_path.to_string_lossy().into_owned(),
        file_name: String::from("sample.csv"),
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: raw_csv.to_owned(),
        skip_rows: 2,
        header_rows: 1,
        has_row_titles: false,
        target_kind: Some(TableKind::Column),
        is_live_link: true,
        ..ImportState::default()
    };
    st.row_filter.row_end = Some(5);
    st.reshape.skip_blank_rows = true;

    assert!(!st.supports_live_link(), "skip_blank_rows differs from ImportLinkSpec::skip_contiguous_blanks and must gate live-link");
    let prep = st.prepare_delimited_for_import().expect("prepare delimited");
    assert_eq!(prep.filter.row_window, None, "transformed text must not be windowed a second time");
    assert_eq!(prep.raw_filter.row_window, Some((2, 5)));
    assert!(prep.skipped_notices.iter().any(|n| n.contains("3..=6.")), "expected 1-based notice 3..=6, got {:?}", prep.skipped_notices);

    let preview = st.compute_preview();
    assert!(preview.error.is_none(), "preview error: {:?}", preview.error);
    let ptable = preview.table.expect("preview table");
    assert_eq!(ptable.headers, vec!["A", "B"]);
    assert_eq!(ptable.rows, vec![vec!["10", "20"], vec!["30", "40"]]);

    let mut app = UiApp::new();
    app.grid.import = st;
    let outcome = commit_spreadsheet_import_preview(&mut app).expect("unlinked commit must succeed");
    match outcome {
        UiIntentOutcome::Engine { command_id, .. } => {
            assert_eq!(command_id, "table.importCsv");
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    let ds = app.document().data_sheets.last().expect("imported sheet");
    assert!(ds.linked_regions.is_empty(), "live link must be gated off");
    assert_eq!(ds.archetype.row_count(), 2, "raw rows 6..=7 must be excluded by row_end=5 before blank drop");
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.value.finite_f64()), Some(10.0));
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)).and_then(|c| c.value.finite_f64()), Some(40.0));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transpose_with_row_window_matches_across_preview_unlinked_and_live_link() {
    let dir = std::env::temp_dir().join(format!("cb_t1e3_transpose_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let csv_path = dir.join("transposed.csv");
    let raw_csv = "Instrument Export\nGroupA,10,20\nGroupB,30,40\nGroupC,50,60\nGroupD,70,80\n";
    std::fs::write(&csv_path, raw_csv).expect("write csv");

    let mut st = ImportState {
        file_path: csv_path.to_string_lossy().into_owned(),
        file_name: String::from("transposed.csv"),
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: raw_csv.to_owned(),
        skip_rows: 1,
        header_rows: 1,
        has_row_titles: false,
        target_kind: Some(TableKind::Column),
        ..ImportState::default()
    };
    st.row_filter.row_end = Some(3);
    st.reshape.kind = SpreadsheetReshapeKind::Transpose;

    assert!(st.supports_live_link(), "pure Transpose + row_window should support live-link");
    let prep = st.prepare_delimited_for_import().expect("prepare transpose");
    assert_eq!(prep.filter.row_window, None);
    assert_eq!(prep.raw_filter.row_window, Some((1, 3)));
    assert!(prep.skipped_notices.iter().any(|n| n.contains("2..=4.")), "notices={:?}", prep.skipped_notices);

    let preview = st.compute_preview();
    let ptable = preview.table.expect("preview table");
    assert_eq!(ptable.headers, vec!["GroupA", "GroupB", "GroupC"]);
    assert_eq!(ptable.rows, vec![vec!["10", "30", "50"], vec!["20", "40", "60"]]);

    let mut unlinked_app = UiApp::new();
    unlinked_app.grid.import = st.clone();
    commit_spreadsheet_import_preview(&mut unlinked_app).expect("unlinked transpose commit");
    let unlinked_ds = unlinked_app.document().data_sheets.last().expect("unlinked sheet");

    st.is_live_link = true;
    let mut linked_app = UiApp::new();
    linked_app.grid.import = st;
    let linked_out = commit_spreadsheet_import_preview(&mut linked_app).expect("linked transpose commit");
    match linked_out {
        UiIntentOutcome::Engine { command_id, .. } => {
            assert_eq!(command_id, "table.pasteLink");
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    let linked_ds = linked_app.document().data_sheets.last().expect("linked sheet");
    assert_eq!(linked_ds.linked_regions.len(), 1);

    let titles = |ds: &DataSheet| match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.iter().map(|c| c.title.clone()).collect::<Vec<_>>(),
        other => panic!("expected Column, got {other:?}"),
    };
    assert_eq!(titles(unlinked_ds), vec!["GroupA", "GroupB", "GroupC"]);
    assert_eq!(titles(linked_ds), vec!["GroupA", "GroupB", "GroupC"]);
    for r in 0..2 {
        for c in 0..3 {
            assert_eq!(
                unlinked_ds.cell(CellCoord::new(r, c, 0)).and_then(|x| x.value.finite_f64()),
                linked_ds.cell(CellCoord::new(r, c, 0)).and_then(|x| x.value.finite_f64()),
                "cell parity mismatch at ({r}, {c})"
            );
        }
    }
    assert_eq!(unlinked_ds.archetype.row_count(), 2);
    for r in 2..linked_ds.archetype.row_count() {
        for c in 0..3 {
            assert!(
                linked_ds.cell(CellCoord::new(r, c, 0)).is_none_or(|x| x.value.is_empty()),
                "unexpected non-empty trailing cell at ({r}, {c}): excluded GroupD leaked into live link"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transpose_with_col_window_row_match_or_decimate_gates_live_link_for_parity() {
    let mut base = ImportState {
        file_path: String::from("example.csv"),
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: String::from("Group,A,B\nG1,1,2\nG2,3,4\n"),
        header_rows: 1,
        ..ImportState::default()
    };
    base.reshape.kind = SpreadsheetReshapeKind::Transpose;
    assert!(base.supports_live_link());

    let mut with_col = base.clone();
    with_col.row_filter.col_start = Some(1);
    assert!(!with_col.supports_live_link());

    let mut with_match = base.clone();
    with_match.row_filter.mode = SpreadsheetRowFilterMode::MatchColumnValue;
    with_match.row_filter.column_index = 0;
    with_match.row_filter.match_equals = String::from("1");
    assert!(!with_match.supports_live_link());

    let mut with_decimate = base.clone();
    with_decimate.row_filter.decimate_every_k = Some(2);
    assert!(!with_decimate.supports_live_link());

    let mut std_match_and_decimate = base;
    std_match_and_decimate.reshape.kind = SpreadsheetReshapeKind::StandardGrid;
    std_match_and_decimate.row_filter.mode = SpreadsheetRowFilterMode::MatchColumnValue;
    std_match_and_decimate.row_filter.column_index = 0;
    std_match_and_decimate.row_filter.match_equals = String::from("1");
    std_match_and_decimate.row_filter.decimate_every_k = Some(2);
    assert!(!std_match_and_decimate.supports_live_link());
}

#[test]
fn cb760_plate_cell_opt_preserves_english_thousands_and_rejects_ambiguous_comma() {
    let en = LocalePreset::period_comma("en");
    assert_eq!(parse_plate_cell_opt("1,234", &en), Some(1234.0));
    assert_eq!(parse_plate_cell_opt("1,234,567.5", &en), Some(1_234_567.5));
    assert_eq!(parse_plate_cell_opt("1.234", &en), Some(1.234));
    assert_eq!(parse_plate_cell_opt("1,2", &en), None);

    let de = LocalePreset::comma_semicolon("de");
    assert_eq!(parse_plate_cell_opt("1,234", &de), Some(1.234));
    assert_eq!(parse_plate_cell_opt("1.5", &de), Some(1.5));
}

#[test]
fn cb815_subcolumn_suffix_orders_minus_plus_err_and_lower_upper_limits() {
    let mut grp_err = curvebook_doc::GroupedTable::new(SubcolumnMode::MeanLowHigh, 1, 1).unwrap();
    grp_err.data_sets[0].title = String::from("A");
    grp_err.data_sets[0].subcolumn_titles.clear();
    let ds_err = DataSheet::new("g-err", "Err", TableArchetype::Grouped(grp_err)).unwrap();
    let preview_err = datasheet_to_preview_table(&ds_err, 5, 10);
    assert_eq!(preview_err.headers, vec!["A:Mean", "A:-Err", "A:+Err"]);

    let mut grp_lim = curvebook_doc::GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 1).unwrap();
    grp_lim.data_sets[0].title = String::from("A");
    grp_lim.data_sets[0].subcolumn_titles.clear();
    let ds_lim = DataSheet::new("g-lim", "Lim", TableArchetype::Grouped(grp_lim)).unwrap();
    let preview_lim = datasheet_to_preview_table(&ds_lim, 5, 10);
    assert_eq!(preview_lim.headers, vec!["A:Mean", "A:Lower", "A:Upper"]);
}

#[test]
fn issue_cb886_close_wizard_releases_raw_buffers() {
    let mut st = ImportState {
        raw_text: "a,b\n1,2\n".repeat(1000),
        raw_bytes_cache: std::sync::Arc::from(vec![1_u8; 4096]),
        open: true,
        ..ImportState::default()
    };
    st.close_wizard();
    assert!(!st.open);
    assert!(st.raw_text.is_empty());
    assert!(st.raw_bytes_cache.is_empty());
}

#[test]
fn build_csv_import_params_forwards_skip_rows_row_match_archetype_and_row_titles() {
    let mut st = ImportState {
        file_path: String::from("/tmp/sample.csv"),
        skip_rows: 3,
        has_row_titles: true,
        target_kind: Some(curvebook_doc::TableKind::Column),
        ..ImportState::default()
    };
    st.filter.row_match = Some(curvebook_doc::ColumnEqualsFilter { column: 1, equals: String::from("Treated"), drop_column: false });
    let params = st.build_csv_import_params("/tmp/sample.csv").expect("csv import params");
    assert_eq!(params["has_row_titles"], serde_json::json!(true));
    assert_eq!(params["archetype"], serde_json::json!("Column"));
    assert_eq!(params["filter"]["row_window"], serde_json::json!([3, usize::MAX / 2]));
    assert_eq!(params["filter"]["row_match"]["column"], serde_json::json!(1));
    assert_eq!(params["filter"]["row_match"]["equals"], serde_json::json!("Treated"));
}

#[test]
fn reshape_clears_colliding_thousands_sep_and_rejects_non_finite_plate_values() {
    use super::{ImportReshapeMode, ImportReshapeState};
    let mut rs = ImportReshapeState {
        mode: ImportReshapeMode::Plate96,
        decimal_separator: ',',
        plate_roles: vec![serde_json::json!("blank"); 96],
        plate_values: vec![Some(1.0); 96],
        ..ImportReshapeState::default()
    };
    rs.plate_values[5] = Some(f64::NAN);
    assert!(rs.build_import_intent().is_err(), "non-finite plate value must fail closed");

    rs.plate_values[5] = Some(2.5);
    let intent = rs.build_import_intent().expect("finite plate values should build intent");
    assert_eq!(intent.command_id, "table.importPlateMap");

    // Comma decimal separator with colliding thousands_separator parses "1,25" as 1.25.
    let mut preset = LocalePreset::period_comma("en");
    preset.decimal_separator = ',';
    assert_eq!(rs.parse_plate_values_text("1,25;2,50", &preset).expect("comma parse"), vec![Some(1.25), Some(2.5)]);
}

#[test]
fn non_reshape_paste_uses_import_state_delimiters_and_ignores_stale_tidy_csv() {
    let mut app = UiApp::new();
    // Stale Reshape state from a previous Tidy Long Pivot session.
    app.grid.import_reshape.tidy_csv = String::from("Group,Value\nStale,999\n");
    app.grid.import_reshape.tidy_delimiter = ',';
    app.grid.import_reshape.decimal_separator = '.';
    app.grid.import_reshape.target_kind = TableKind::Column;

    // Subsequent Clipboard import with semicolon delimiter & comma decimal separator.
    app.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ';',
        decimal_separator: ',',
        header_rows: 1,
        raw_text: String::from("Ctrl;Treated\n1,25;2,50\n"),
        target_existing_sheet: false,
        ..ImportState::default()
    };

    let payload = commit_import_paste_dialog(&mut app).expect("clipboard semicolon import");
    let sid = payload["sheet_id"].as_str().expect("sheet_id");
    let ds = app.document().data_sheet(&curvebook_doc::SheetId::new(sid)).expect("imported sheet");
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.value.finite_f64()), Some(1.25));
    assert_eq!(ds.cell(CellCoord::new(0, 1, 0)).and_then(|c| c.value.finite_f64()), Some(2.5));

    // ExternalDelimitedFile with empty raw_text must not fall back to stale tidy_csv.
    app.grid.import = ImportState {
        origin_kind: ImportOriginKind::ExternalDelimitedFile,
        raw_text: String::new(),
        file_path: String::new(),
        ..ImportState::default()
    };
    let err = commit_import_paste_dialog(&mut app).expect_err("empty external CSV must not import stale tidy_csv");
    assert!(err.contains("requires a file path"), "unexpected error: {err}");
}

#[test]
fn load_xlsx_bytes_lists_sheets_without_full_worksheet_parse() {
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Visible" sheetId="1" r:id="rId1"/>
    <sheet name="Secret" sheetId="2" state="hidden" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    let mut zw = curvebook_format::ZipWriter::new();
    zw.add_file("xl/workbook.xml", wb.as_bytes().to_vec()).expect("add workbook");
    zw.add_file("xl/_rels/workbook.xml.rels", rels.as_bytes().to_vec()).expect("add rels");
    let bytes = zw.finish().expect("finish zip");

    let mut st = ImportState::default();
    let count = st.load_xlsx_bytes(&bytes).expect("manifest-only sheet enumeration must succeed");
    assert_eq!(count, 2);
    assert_eq!(st.xlsx_sheets.len(), 2);
    assert_eq!(
        (st.xlsx_sheets[0].name.as_str(), st.xlsx_sheets[0].rows, st.xlsx_sheets[0].cols, st.xlsx_sheets[0].selected),
        ("Visible", 0, 0, true)
    );
    assert_eq!((st.xlsx_sheets[1].name.as_str(), st.xlsx_sheets[1].hidden, st.xlsx_sheets[1].selected), ("Secret", true, false));
}

#[test]
fn plate_extract_maps_by_row_col_strips_labels_and_refuses_non_plates_cb1820() {
    // 8x10 plate: B1 (row 1, col 0) must land at index 12, leaving A11/A12 (indices 10, 11) empty.
    let mut csv8x10 = String::new();
    for r in 0..8 {
        let row: Vec<String> = (0..10).map(|c| format!("{}", r * 100 + c + 1)).collect();
        csv8x10.push_str(&row.join(","));
        csv8x10.push('\n');
    }
    let st8x10 = ImportState { file_kind: SpreadsheetFileKind::Csv, delimiter: ',', raw_text: csv8x10, header_rows: 0, ..ImportState::default() };
    let (vals, is_384) = st8x10.extract_plate_values_for_editor().expect("8x10 plate");
    assert!(!is_384 && vals.len() == 96);
    assert_eq!(vals[0], Some(1.0));
    assert_eq!(vals[9], Some(10.0));
    assert_eq!(vals[10], None, "A11 must stay empty");
    assert_eq!(vals[11], None, "A12 must stay empty");
    assert_eq!(vals[12], Some(101.0), "B1 must land at index 12, not A11");

    // 96-well plate with explicit 1..12 column header row and A..H row labels (header_rows=0).
    let mut labeled = String::from(",1,2,3,4,5,6,7,8,9,10,11,12\n");
    for r in 0..8 {
        labeled.push((b'A' + (r as u8)) as char);
        for c in 0..12 {
            labeled.push_str(&format!(",{}", (r + 1) * 10 + c + 1));
        }
        labeled.push('\n');
    }
    let st_lbl = ImportState { file_kind: SpreadsheetFileKind::Csv, delimiter: ',', raw_text: labeled, header_rows: 0, ..ImportState::default() };
    let (vals_lbl, is_384_lbl) = st_lbl.extract_plate_values_for_editor().expect("labeled 96-well");
    assert!(!is_384_lbl && vals_lbl.len() == 96, "labeled 8x12 plate must stay 96-well");
    assert_eq!(vals_lbl[0], Some(11.0), "A1 must be first data value, not column header `1`");
    assert_eq!(vals_lbl[12], Some(21.0));

    // 10x12 matrix exceeds 8 rows -> selects 384-well and maps row 1 to index 24.
    let mut csv10x12 = String::new();
    for r in 0..10 {
        let row: Vec<String> = (0..12).map(|c| format!("{}", r * 100 + c)).collect();
        csv10x12.push_str(&row.join(","));
        csv10x12.push('\n');
    }
    let st10x12 = ImportState { file_kind: SpreadsheetFileKind::Csv, delimiter: ',', raw_text: csv10x12, header_rows: 0, ..ImportState::default() };
    let (vals10, is_384_10) = st10x12.extract_plate_values_for_editor().expect("10x12 -> 384-well");
    assert!(is_384_10 && vals10.len() == 384);
    assert_eq!(vals10[24], Some(100.0), "row B col 1 must land at index 24 in 384-well layout");
}

#[test]
fn row_wrap_block_drops_blank_lines_and_keeps_interior_empty_cells_cb1675() {
    let st = ImportState {
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: String::from("1,,3,4\n\n5,6\n"),
        header_rows: 0,
        reshape: SpreadsheetReshapeOptions { kind: SpreadsheetReshapeKind::RowWrapBlock, values_per_row: 2, ..Default::default() },
        ..ImportState::default()
    };
    let prep = st.prepare_delimited_for_import().expect("prepare");
    let lines: Vec<&str> = prep.csv_text.lines().collect();
    assert_eq!(lines, vec!["1,", "3,4", "5,6"], "interior missing cell must stay empty without shifting `3`");
}

#[test]
fn plate_defaults_have_no_blanks_and_parse_empty_corners_and_rows_cb1834_cb1835() {
    let st = ImportReshapeState::default();
    assert!(!st.subtract_blank_mean, "blank subtraction must default to off (CB-1834)");

    // Full 8x12 tab-delimited plate with empty A1 corner and empty row C (interior all-tab row).
    let mut rows: Vec<String> = Vec::new();
    for r in 0..8 {
        if r == 2 {
            rows.push(String::new());
            continue;
        }
        let mut cells: Vec<String> = (0..12).map(|c| format!("{}", r * 12 + c + 1)).collect();
        if r == 0 {
            cells[0].clear();
        }
        if r == 7 {
            cells[11].clear();
        }
        rows.push(cells.join("\t"));
    }
    let raw = format!("{}\n", rows.join("\n"));
    let parsed = reshape::parse_plate_values_text_with_locale(&raw, &LocalePreset::for_locale("en")).expect("parse plate");
    assert_eq!(parsed.len(), 96, "empty A1, H12, and interior empty row must still yield all 96 wells");
    assert_eq!(parsed[0], None, "A1 must stay None");
    assert_eq!(parsed[1], Some(2.0), "A2 must stay at index 1");
    assert!(parsed[24..36].iter().all(Option::is_none), "row C must be 12 empty wells");
    assert_eq!(parsed[95], None, "H12 must stay None");
}

#[test]
fn failed_wizard_commit_restores_settings_and_open_wizard_resets_state_cb1822_cb1823() {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-frz", "kind": "column", "cols": 2, "rows": 2, "auto_graph": false }))
        .expect("ds");
    app.execute_command("sheet.select", serde_json::json!({ "sheet_id": "ds-frz" })).expect("sel");
    app.execute_command("sheet.freeze", serde_json::json!({ "sheet_id": "ds-frz" })).expect("freeze");

    // Configure wizard with transpose + raw_text, then stage a pre-serialized commit_state (CB-1822).
    app.grid.import.open_wizard(ImportOriginKind::Clipboard, false, Some(curvebook_doc::SheetId::new("ds-frz")), Default::default());
    app.grid.import.raw_text = String::from("1\t2\n3\t4");
    app.grid.import.placement.transpose = true;
    let mut stripped = app.grid.import.clone();
    stripped.raw_text = String::from("1\t3\n2\t4");
    stripped.placement.transpose = false;
    app.egui_views.import_wizard.wizard.pending_commit = Some(crate::egui_shell::import_wizard::PendingImportWizardCommit {
        extracted_kv_json: Vec::new(),
        info_note_text: None,
        commit_state: Some(Box::new(stripped)),
    });
    let err = commit_import(&mut app, ImportCommitMode::Wizard);
    assert!(err.is_err(), "commit onto frozen table must fail");
    assert!(app.grid.import.open, "wizard must remain open after failure");
    assert!(app.grid.import.placement.transpose, "failed commit must restore user's transpose setting");
    assert_eq!(app.grid.import.raw_text, "1\t2\n3\t4", "failed commit must restore original raw_text");

    // Re-opening wizard via `UiIntent::OpenImportWizard` resets stale settings AND seeds
    // `placement.anchor` from the selected cell B5 (`row=4, col=1`, `CB-1823`).
    app.grid.select_single_for_sheet(&curvebook_doc::SheetId::new("ds-frz"), curvebook_tools::GridCellCoord::new(4, 1, 0));
    let mut open_intents = crate::egui_shell::PendingUiIntents::new();
    open_intents.push(crate::egui_shell::UiIntent::OpenImportWizard {
        origin: ImportOriginKind::Clipboard,
        is_live_link: false,
        target_sheet_id: Some(curvebook_doc::SheetId::new("ds-frz")),
    });
    let _ = open_intents.commit_all_if_settled(&mut app, false);
    assert!(!app.grid.import.placement.transpose, "open_wizard must reset prior transpose");
    assert!(app.grid.import.raw_text.is_empty(), "open_wizard must clear prior raw_text");
    assert_eq!(app.grid.import.placement.anchor, CellCoord::new(4, 1, 0), "OpenImportWizard must seed placement.anchor from selected cell B5");
}

#[test]
fn switching_xlsx_worksheet_updates_auto_header_rows_cb1832() {
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="WithHeader" sheetId="1" r:id="rId1"/>
    <sheet name="PureNumeric" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Resp</t></is></c></row>
  <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>10</v></c></row>
</sheetData></worksheet>"#;
    let sheet2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row>
  <row r="2"><c r="A2"><v>3</v></c><c r="B2"><v>4</v></c></row>
</sheetData></worksheet>"#;
    let mut zw = curvebook_format::ZipWriter::new();
    zw.add_file("xl/workbook.xml", wb.as_bytes().to_vec()).expect("wb");
    zw.add_file("xl/_rels/workbook.xml.rels", rels.as_bytes().to_vec()).expect("rels");
    zw.add_file("xl/worksheets/sheet1.xml", sheet1.as_bytes().to_vec()).expect("s1");
    zw.add_file("xl/worksheets/sheet2.xml", sheet2.as_bytes().to_vec()).expect("s2");
    let bytes = zw.finish().expect("zip");

    let mut st = ImportState::default();
    st.load_xlsx_bytes(&bytes).expect("load");
    assert_eq!((st.detected_header_rows, st.header_rows), (1, 1));
    st.select_single_worksheet(1);
    assert_eq!((st.detected_header_rows, st.header_rows), (0, 0), "switching to headerless sheet must update header_rows to 0");
    // Manual override is preserved when switching back.
    st.header_rows = 2;
    st.select_single_worksheet(0);
    assert_eq!((st.detected_header_rows, st.header_rows), (1, 2), "explicit user header_rows override must be preserved");
}

fn plate_csv(rows: usize, cols: usize, lead: impl Fn(usize) -> Option<String>, well: impl Fn(usize, usize) -> String) -> String {
    let mut out = String::new();
    for r in 0..rows {
        let cells: Vec<String> = lead(r).into_iter().chain((0..cols).map(|c| well(r, c))).collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

fn editor_plate(raw_text: String, header_rows: usize) -> (Vec<Option<f64>>, bool) {
    let st = ImportState { file_kind: SpreadsheetFileKind::Csv, delimiter: ',', raw_text, header_rows, ..ImportState::default() };
    st.extract_plate_values_for_editor().expect("plate")
}

#[test]
fn plate_editor_keeps_wells_in_place_when_plate_column_one_is_blank() {
    let value = |r: usize, c: usize| ((r + 1) * 100 + c + 1).to_string();
    let blank_first = |r: usize, c: usize| if c == 0 { String::new() } else { value(r, c) };
    let letter = |r: usize| Some(char::from(b'A' + u8::try_from(r).unwrap()).to_string());
    let blank = |_: usize| Some(String::new());
    let expected: Vec<Option<f64>> = (0..96).map(|i| (i % 12 != 0).then(|| ((i / 12 + 1) * 100 + i % 12 + 1) as f64)).collect();

    assert_eq!(editor_plate(plate_csv(8, 12, |_| None, blank_first), 0), (expected.clone(), false), "unlabelled plate");
    assert_eq!(editor_plate(plate_csv(8, 12, letter, blank_first), 0), (expected.clone(), false), "row letters");
    let numbered = (1..=12).map(|c| c.to_string()).collect::<Vec<_>>().join(",");
    let body = plate_csv(8, 12, |_| None, blank_first);
    assert_eq!(editor_plate(format!("{numbered}\n{body}"), 1), (expected.clone(), false), "column numbers as titles");
    assert_eq!(editor_plate(format!("{numbered}\n{body}"), 0), (expected.clone(), false), "column numbers as data");
    // The same reader message in every well of column 1 is not a set of row titles.
    let overflow = |r: usize, c: usize| if c == 0 { String::from("OVRFLW") } else { value(r, c) };
    assert_eq!(editor_plate(plate_csv(8, 12, |_| None, overflow), 0), (expected.clone(), false), "text wells");
    // A blank label column makes the block one column wider than the plate.
    assert_eq!(editor_plate(plate_csv(8, 12, blank, blank_first), 0), (expected.clone(), false), "blank label column");
    let narrow = format!(",1,2,3\n{}", plate_csv(8, 3, blank, value));
    let (vals, _) = editor_plate(narrow.clone(), 0);
    assert_eq!((vals[0], vals[2], vals[3], vals[12]), (Some(101.0), Some(103.0), None, Some(201.0)), "blank corner, numbers as data");
    let (vals, _) = editor_plate(narrow, 1);
    assert_eq!((vals[0], vals[2], vals[3], vals[12]), (Some(101.0), Some(103.0), None, Some(201.0)), "blank corner, numbers as titles");

    let (vals, is_384) = editor_plate(plate_csv(16, 24, |_| None, blank_first), 0);
    assert!(is_384);
    assert_eq!((vals[0], vals[1], vals[24], vals[25]), (None, Some(102.0), None, Some(202.0)), "384-well plate");

    let comma_decimals = plate_csv(8, 12, |_| None, |r, c| if c == 0 { String::new() } else { format!("{}.5", value(r, c)) });
    let mut st = ImportState { raw_text: comma_decimals.replace(',', ";").replace('.', ","), ..ImportState::default() };
    st.redetect_pasted_or_typed_format();
    assert_eq!((st.delimiter, st.decimal_separator, st.header_rows), (';', ',', 0));
    let (vals, _) = st.extract_plate_values_for_editor().expect("plate");
    assert_eq!((vals[0], vals[1], vals[12], vals[13]), (None, Some(102.5), None, Some(202.5)), "decimal commas");
}

/// First preview column as text, and the column count.
fn preview_first_column(st: &ImportState) -> (Vec<String>, usize) {
    let table = st.compute_preview().table.expect("preview table");
    (table.rows.iter().map(|r| r[0].clone()).collect(), table.total_cols)
}

#[test]
fn choosing_a_decimal_comma_frees_the_comma_from_the_detected_delimiter() {
    let single = (vec![String::from("1.5"), String::from("2.5"), String::from("3.5")], 1);
    let mut st = ImportState { raw_text: String::from("1,5\n2,5\n3,5"), ..ImportState::default() };
    st.redetect_pasted_or_typed_format();
    assert_eq!((st.delimiter, st.decimal_separator), (',', '.'));
    st.choose_decimal_separator(',');
    assert_eq!((st.delimiter, st.decimal_separator, st.header_rows), ('\t', ',', 0));
    assert_eq!(preview_first_column(&st), single);
    // Back to a decimal point: the comma separates columns again.
    st.choose_decimal_separator('.');
    assert_eq!((st.delimiter, st.decimal_separator), (',', '.'));

    // Choosing before the text arrives gives the same result, typed or pasted with the button.
    let mut typed = ImportState::default();
    typed.choose_decimal_separator(',');
    let mut pasted = typed.clone();
    typed.raw_text = String::from("1,5\n2,5\n3,5");
    typed.redetect_pasted_or_typed_format();
    pasted.apply_pasted_clipboard_text(String::from("1,5\n2,5\n3,5"));
    assert_eq!(preview_first_column(&typed), single);
    assert_eq!(preview_first_column(&pasted), single);

    // Choosing the tab delimiter alone shows that the comma is the decimal mark.
    let mut tab = ImportState { raw_text: String::from("1,5\n2,5\n3,5"), ..ImportState::default() };
    tab.redetect_pasted_or_typed_format();
    tab.choose_delimiter('\t');
    assert_eq!((tab.delimiter, tab.decimal_separator), ('\t', ','));
    assert_eq!(preview_first_column(&tab), single);

    // A detected decimal comma does not outlive the text it was detected in.
    let mut next = ImportState::default();
    next.apply_pasted_clipboard_text(String::from("1,5;2,5\n3,5;4,5"));
    assert_eq!((next.delimiter, next.decimal_separator), (';', ','));
    next.apply_pasted_clipboard_text(String::from("1.5\n2.5"));
    assert_eq!(next.decimal_separator, '.');
    assert_eq!(preview_first_column(&next).0, ["1.5", "2.5"]);
}

#[test]
fn chosen_separators_survive_the_paste_button() {
    let mut st = ImportState::default();
    st.choose_delimiter(';');
    st.choose_decimal_separator(',');
    st.choose_header_rows(0);
    st.apply_pasted_clipboard_text(String::from("a,b\n1.5,2.5"));
    assert_eq!((st.delimiter, st.decimal_separator, st.header_rows), (';', ',', 0));
}

#[test]
fn plate_cell_opt_rejects_nonzero_scientific_underflow_across_locales() {
    let en = LocalePreset::period_comma("en");
    let de = LocalePreset::comma_semicolon("de");
    for preset in [&en, &de] {
        assert_eq!(parse_plate_cell_opt("1e-999", preset), None);
        assert_eq!(parse_plate_cell_opt("-1e-999", preset), None);
        assert_eq!(parse_plate_cell_opt("0", preset), Some(0.0));
        assert_eq!(parse_plate_cell_opt("0e-999", preset), Some(0.0));
        assert_eq!(parse_plate_cell_opt("5e-324", preset), Some(5e-324));
    }
    assert_eq!(parse_plate_cell_opt("1,234e-999", &en), None);
}

#[test]
fn first_column_holds_row_labels_respects_row_width_mismatches() {
    let en = LocalePreset::period_comma("en");
    // Missing row-label header cell: headers 1..=12 (len 12) while rows carry label + 12 wells (width 13).
    let mut row_wider = vec![String::from("A")];
    row_wider.extend((101..=112).map(|v| v.to_string()));
    let tbl_wider = SpreadsheetPreviewTable {
        headers: (1..=12).map(|c| c.to_string()).collect(),
        rows: vec![row_wider],
        total_rows: 1,
        total_cols: 13,
        ..SpreadsheetPreviewTable::default()
    };
    assert!(preview_eval::first_column_holds_row_labels(&tbl_wider, &en));

    // Header has leading "Row" (len 13) while rows carry only 12 numeric wells (width 12).
    let mut tbl_narrow = SpreadsheetPreviewTable {
        headers: std::iter::once(String::from("Row")).chain((1..=12).map(|c| c.to_string())).collect(),
        rows: vec![(101..=112).map(|v| v.to_string()).collect()],
        total_rows: 1,
        total_cols: 13,
        ..SpreadsheetPreviewTable::default()
    };
    assert!(!preview_eval::first_column_holds_row_labels(&tbl_narrow, &en));

    // Matching 13-col header + 13-col rows with numeric row label still strips the label column.
    let mut row13 = vec![String::from("1")];
    row13.extend((101..=112).map(|v| v.to_string()));
    tbl_narrow.rows = vec![row13];
    assert!(preview_eval::first_column_holds_row_labels(&tbl_narrow, &en));

    // F39a: headers 1..=12 (len 12) + width-13 rows with numeric row label "1" must return true.
    let mut row13_num = vec![String::from("1")];
    row13_num.extend((101..=112).map(|v| v.to_string()));
    let tbl_wider_num = SpreadsheetPreviewTable {
        headers: (1..=12).map(|c| c.to_string()).collect(),
        rows: vec![row13_num],
        total_rows: 1,
        total_cols: 13,
        ..SpreadsheetPreviewTable::default()
    };
    assert!(preview_eval::first_column_holds_row_labels(&tbl_wider_num, &en));

    // F39b: headers ["Row", 1..=12] (len 13) + width-12 rows with "OVRFLW" in col 0 must return false.
    let mut row12_ovr = vec![String::from("OVRFLW")];
    row12_ovr.extend((102..=112).map(|v| v.to_string()));
    let tbl_narrow_ovr = SpreadsheetPreviewTable {
        headers: std::iter::once(String::from("Row")).chain((1..=12).map(|c| c.to_string())).collect(),
        rows: vec![row12_ovr],
        total_rows: 1,
        total_cols: 12,
        ..SpreadsheetPreviewTable::default()
    };
    assert!(!preview_eval::first_column_holds_row_labels(&tbl_narrow_ovr, &en));
}

#[test]
fn f26_wizard_and_reshape_commits_record_import_warnings() {
    // External CSV Reshape commit with a decimal-comma split warning must record it onto `app.import_warnings`.
    let dir = std::env::temp_dir().join(format!("cb_f26_warn_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let csv_path = dir.join("split.csv");
    std::fs::write(&csv_path, "A,B\n1,5,2,5\n").expect("write csv");

    let mut app = UiApp::new();
    app.grid.import = ImportState {
        origin_kind: ImportOriginKind::ExternalDelimitedFile,
        file_path: csv_path.to_string_lossy().into_owned(),
        delimiter: ',',
        decimal_separator: ',',
        header_rows: 1,
        target_existing_sheet: false,
        ..ImportState::default()
    };
    let res = commit_import(&mut app, ImportCommitMode::Reshape);
    let _ = std::fs::remove_dir_all(&dir);
    res.expect("reshape commit succeeds with warning");
    assert_eq!(app.import_warnings.command_id, "table.importCsv");
    assert!(!app.import_warnings.warnings.is_empty(), "Reshape commit must record engine/format import warnings");
    assert!(
        app.import_warnings.warnings.iter().any(|w| w.message.to_ascii_lowercase().contains("column")
            || w.message.to_ascii_lowercase().contains("comma")
            || w.message.to_ascii_lowercase().contains("decimal")),
        "expected decimal-comma/column mismatch warning, got {:?}",
        app.import_warnings.warnings
    );

    // Wizard split-by-column commit must also record warnings with message/source metadata.
    let mut wiz_app = UiApp::new();
    wiz_app.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        decimal_separator: ',',
        header_rows: 1,
        split_by_column: Some(0),
        raw_text: String::from("Grp,Val\nA,1,5\nB,2,5\n"),
        ..ImportState::default()
    };
    commit_import(&mut wiz_app, ImportCommitMode::Wizard).expect("wizard split commit succeeds with warning");
    assert_eq!(wiz_app.import_warnings.command_id, "table.importCsv");
    assert!(!wiz_app.import_warnings.warnings.is_empty(), "Wizard commit must record engine/format import warnings");
    assert!(
        wiz_app.import_warnings.warnings.iter().any(|w| w.message.to_ascii_lowercase().contains("column")
            || w.message.to_ascii_lowercase().contains("comma")
            || w.message.to_ascii_lowercase().contains("decimal")),
        "expected decimal-comma/column mismatch warning, got {:?}",
        wiz_app.import_warnings.warnings
    );
}

#[test]
fn f26_serialization_preserves_excluded_empty_na_and_starred_text() {
    let mut app = UiApp::new();
    let mut mv = curvebook_doc::MultipleVariablesTable::new(4, 1).expect("mv");
    mv.variables[0].cells[0] = curvebook_doc::Cell { value: curvebook_doc::CellValue::Empty, excluded: true };
    mv.variables[1].cells[0] = curvebook_doc::Cell::text("NA");
    mv.variables[2].cells[0] = curvebook_doc::Cell::excluded_text("foo*");
    mv.variables[3].cells[0] = curvebook_doc::Cell::excluded_text("NA");
    let expected =
        [mv.variables[0].cells[0].clone(), mv.variables[1].cells[0].clone(), mv.variables[2].cells[0].clone(), mv.variables[3].cells[0].clone()];
    let src_id = curvebook_doc::SheetId::new("src-f26");
    let ds = DataSheet::new(src_id.clone(), "SrcF26", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mut doc = app.document().clone();
    doc.add_data_sheet(ds).expect("add");
    app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.grid.import = ImportState {
        origin_kind: ImportOriginKind::InternalDataSheet,
        source_sheet_id: Some(src_id),
        target_existing_sheet: false,
        ..ImportState::default()
    };
    app.grid.import_reshape.target_kind = TableKind::MultipleVariables;
    let payload = commit_import(&mut app, ImportCommitMode::Reshape).expect("reshape commit");
    let new_sid = payload["sheet_id"].as_str().expect("sheet_id");
    let out_ds = app.document().data_sheet(&curvebook_doc::SheetId::new(new_sid)).expect("out ds");
    let actual: Vec<_> = (0..4).map(|c| out_ds.cell(CellCoord::new(0, c, 0)).cloned().unwrap_or_default()).collect();
    assert_eq!(actual, expected, "reshape TSV round-trip lost fidelity");
}

#[test]
fn f28_parse_asterisk_false_preserves_excluded_cells_and_active_stars() {
    use curvebook_doc::Cell;
    // Build a MultipleVariables sheet with already-excluded cells and active starred literal text.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(5, 1).expect("mv");
    mv.variables[0].cells[0] = Cell { value: curvebook_doc::CellValue::Empty, excluded: true };
    mv.variables[1].cells[0] = Cell::excluded_number(20.0);
    mv.variables[2].cells[0] = Cell::excluded_text("bad");
    mv.variables[3].cells[0] = Cell::excluded_text("foo*");
    mv.variables[4].cells[0] = Cell::text("foo*");
    let expected: Vec<Cell> = (0..5).map(|c| mv.variables[c].cells[0].clone()).collect();
    let src_id = curvebook_doc::SheetId::new("src-f28");
    let ds = DataSheet::new(src_id.clone(), "SrcF28", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mut doc = UiApp::new().document().clone();
    doc.add_data_sheet(ds).expect("add src");
    let mut dst_mv = curvebook_doc::MultipleVariablesTable::new(5, 1).expect("dst mv");
    for (i, v) in dst_mv.variables.iter_mut().enumerate() {
        v.title = format!("V{i}");
    }
    let dst_id = curvebook_doc::SheetId::new("dst-f28");
    doc.add_data_sheet(DataSheet::new(dst_id.clone(), "DstF28", TableArchetype::MultipleVariables(dst_mv)).expect("dst")).expect("add dst");

    // 1. New sheet (`table.importCsv`) path.
    let mut app_new = UiApp::from_session(curvebook_engine::Session::from_document(doc.clone()));
    app_new.grid.import = ImportState {
        origin_kind: ImportOriginKind::InternalDataSheet,
        source_sheet_id: Some(src_id.clone()),
        target_existing_sheet: false,
        ..ImportState::default()
    };
    app_new.grid.import.filter.parse_asterisk_exclusions = false;
    app_new.grid.import_reshape.target_kind = TableKind::MultipleVariables;
    let payload = commit_import(&mut app_new, ImportCommitMode::Reshape).expect("new sheet commit");
    let new_sid = payload["sheet_id"].as_str().expect("sheet_id");
    let out_new = app_new.document().data_sheet(&curvebook_doc::SheetId::new(new_sid)).expect("out new");
    let actual_new: Vec<_> = (0..5).map(|c| out_new.cell(CellCoord::new(0, c, 0)).cloned().unwrap_or_default()).collect();
    assert_eq!(actual_new, expected, "new-sheet commit with parse_asterisk_exclusions=false must preserve excluded flags and active stars");

    // 2. Existing sheet (`table.paste`) path.
    let mut app_exist = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app_exist.grid.import = ImportState {
        origin_kind: ImportOriginKind::InternalDataSheet,
        source_sheet_id: Some(src_id),
        target_sheet_id: Some(dst_id.clone()),
        target_existing_sheet: true,
        ..ImportState::default()
    };
    app_exist.grid.import.filter.parse_asterisk_exclusions = false;
    commit_import(&mut app_exist, ImportCommitMode::Reshape).expect("existing sheet paste");
    let out_exist = app_exist.document().data_sheet(&dst_id).expect("out exist");
    let actual_exist: Vec<_> = (0..5).map(|c| out_exist.cell(CellCoord::new(0, c, 0)).cloned().unwrap_or_default()).collect();
    assert_eq!(actual_exist, expected, "existing-sheet paste with parse_asterisk_exclusions=false must preserve excluded flags and active stars");
}

#[test]
fn f37_whitespace_formula_guards_non_finite_and_delim_comma_roundtrip() {
    use curvebook_doc::Cell;
    // Direct delimiter/decimal coverage (`delim=','`, `dec=','`, `preserve_asterisk=false`).
    let row = vec![
        Cell::text(" NA "),
        Cell::text(" * "),
        Cell::text(" foo* "),
        Cell::text("   "),
        Cell::text(" foo "),
        Cell::text("'=1+1"),
        Cell::text("'+x"),
        Cell::text("'-x"),
        Cell::text("'@x"),
        Cell::text("'\tx"),
        Cell::text("'\rx"),
        Cell::number(1.5),
    ];
    let serialized = commit::serialize_delimited_rows(std::slice::from_ref(&row), ',', ',', false);
    for expected_quoted in ["\" NA \"", "\" * \"", "\" foo* \"", "\"   \"", "\" foo \""] {
        assert!(serialized.contains(expected_quoted), "expected {expected_quoted} to be quoted in {serialized:?}");
    }
    assert!(serialized.contains("\"1,5\""), "decimal comma number must be quoted when delim=',': {serialized:?}");

    // Full Reshape new-sheet (`table.importCsv`) round-trip of whitespace-padded and formula-guard cells.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(11, 1).expect("mv");
    let expected: Vec<Cell> = row[..11].to_vec();
    for (i, c) in expected.iter().enumerate() {
        mv.variables[i].cells[0] = c.clone();
    }
    let src_id = curvebook_doc::SheetId::new("src-f37");
    let mut doc = UiApp::new().document().clone();
    doc.add_data_sheet(DataSheet::new(src_id.clone(), "SrcF37", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.grid.import = ImportState {
        origin_kind: ImportOriginKind::InternalDataSheet,
        source_sheet_id: Some(src_id),
        target_existing_sheet: false,
        ..ImportState::default()
    };
    app.grid.import_reshape.target_kind = TableKind::MultipleVariables;
    let payload = commit_import(&mut app, ImportCommitMode::Reshape).expect("commit f37");
    let out_sid = payload["sheet_id"].as_str().expect("sheet_id");
    let out_ds = app.document().data_sheet(&curvebook_doc::SheetId::new(out_sid)).expect("out ds");
    let actual: Vec<_> = (0..11).map(|c| out_ds.cell(CellCoord::new(0, c, 0)).cloned().unwrap_or_default()).collect();
    assert_eq!(actual, expected, "whitespace-padded and formula-guard cells must round-trip losslessly via table.importCsv");

    // Non-finite numbers serialize as quoted text rather than silently dropping to empty.
    // Note: `Cell::number` sanitizes NaN/Inf to `Empty`, so construct raw `CellValue::Number` directly.
    let nf = vec![
        Cell { value: curvebook_doc::CellValue::Number(f64::NAN), excluded: false },
        Cell { value: curvebook_doc::CellValue::Number(f64::INFINITY), excluded: false },
        Cell { value: curvebook_doc::CellValue::Number(f64::NEG_INFINITY), excluded: false },
    ];
    let nf_ser = commit::serialize_delimited_rows(&[nf], '\t', '.', false);
    assert!(nf_ser.contains("\"NaN\"") && nf_ser.contains("\"Inf\"") && nf_ser.contains("\"-Inf\""), "non-finite serialization: {nf_ser:?}");

    // `table.paste` onto an existing `Xy` sheet keeps `import_layout = false`, so col 0 targets
    // data col 0 (Y) — NOT X — when restoring active `"foo*"` and excluded cells.
    let mut xy_doc = UiApp::new().document().clone();
    let src_xy_mv = curvebook_doc::MultipleVariablesTable::new(2, 1).expect("src mv");
    let mut src_xy_mv = src_xy_mv;
    src_xy_mv.variables[0].title = String::from("Y1");
    src_xy_mv.variables[1].title = String::from("Y2");
    src_xy_mv.variables[0].cells[0] = Cell::text("foo*");
    src_xy_mv.variables[1].cells[0] = Cell::excluded_number(20.0);
    let src_xy_id = curvebook_doc::SheetId::new("src-xy-f37");
    xy_doc.add_data_sheet(DataSheet::new(src_xy_id.clone(), "SrcXY", TableArchetype::MultipleVariables(src_xy_mv)).expect("src")).expect("add");
    let mut xy_table = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 2, 1).expect("xy");
    xy_table.x_cells[0][0] = Cell::number(1.0);
    let dst_xy_id = curvebook_doc::SheetId::new("dst-xy-f37");
    xy_doc.add_data_sheet(DataSheet::new(dst_xy_id.clone(), "DstXY", TableArchetype::Xy(xy_table)).expect("dst")).expect("add");
    let mut xy_app = UiApp::from_session(curvebook_engine::Session::from_document(xy_doc));
    xy_app.grid.import = ImportState {
        origin_kind: ImportOriginKind::InternalDataSheet,
        source_sheet_id: Some(src_xy_id),
        target_sheet_id: Some(dst_xy_id.clone()),
        target_existing_sheet: true,
        ..ImportState::default()
    };
    xy_app.grid.import.filter.parse_asterisk_exclusions = false;
    xy_app.grid.import_reshape.target_kind = TableKind::Xy;
    commit_import(&mut xy_app, ImportCommitMode::Reshape).expect("paste into existing Xy");
    let out_xy = xy_app.document().data_sheet(&dst_xy_id).expect("out xy");
    assert_eq!(out_xy.x_or_time_cell(0, 0).cloned(), Some(Cell::number(1.0)), "X col 0 must not be overwritten by data restore");
    assert_eq!(out_xy.cell(CellCoord::new(0, 0, 0)).cloned(), Some(Cell::text("foo*")), "active foo* must stay in Y col 0");
    assert_eq!(out_xy.cell(CellCoord::new(0, 1, 0)).cloned(), Some(Cell::excluded_number(20.0)), "excluded 20.0 must stay excluded in Y col 1");
}

#[test]
fn f31_tidy_pivot_fast_path_rejects_multi_header_and_aux_col_buffers() {
    let mut app = UiApp::new();
    app.grid.import = ImportState { origin_kind: ImportOriginKind::Reshape, header_rows: 2, target_existing_sheet: false, ..ImportState::default() };
    app.grid.import_reshape = ImportReshapeState {
        mode: ImportReshapeMode::TidyLongPivot,
        target_kind: TableKind::Column,
        tidy_csv: String::from("Group,Value\nSubGroup,SubVal\nCtrl,10\nCtrl,20\n"),
        tidy_delimiter: ',',
        decimal_separator: '.',
        group_col: String::from("Group"),
        value_col: String::from("Value"),
        ..ImportReshapeState::default()
    };
    // With `header_rows=2`, fast path must NOT route to `table.importTidyLong` (which treats row 1 as data).
    let err = commit_import(&mut app, ImportCommitMode::Reshape).expect_err("unmerged header names must fail instead of importing row 1 as data");
    assert!(err.to_string().contains("not found in headers"), "unexpected error: {err}");

    // Matching the merged header names (`Group - SubGroup`, `Value - SubVal`) imports only `Ctrl`.
    app.grid.import_reshape.group_col = String::from("Group - SubGroup");
    app.grid.import_reshape.value_col = String::from("Value - SubVal");
    let payload = commit_import(&mut app, ImportCommitMode::Reshape).expect("header_rows=2 tidy pivot with merged header names");
    let sid = payload["sheet_id"].as_str().expect("sheet_id");
    let ds = app.document().data_sheet(&curvebook_doc::SheetId::new(sid)).expect("ds");
    let col_titles: Vec<String> = match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.iter().map(|c| c.title.clone()).collect(),
        other => panic!("expected Column, got {other:?}"),
    };
    assert_eq!(col_titles, vec!["Ctrl"], "header row 1 ('SubGroup') must not be imported as a data group");
    assert_eq!(ds.archetype.row_count(), 2);

    // Non-empty excluded_col text buffer must not route to fast-path (which ignores the unsynced buffer).
    let mut app_buf = UiApp::new();
    app_buf.grid.import = ImportState { origin_kind: ImportOriginKind::Reshape, header_rows: 1, ..ImportState::default() };
    app_buf.grid.import_reshape = ImportReshapeState {
        mode: ImportReshapeMode::TidyLongPivot,
        target_kind: TableKind::Column,
        tidy_csv: String::from("Group,Value,Excl\nCtrl,10,false\nCtrl,99,true\n"),
        tidy_delimiter: ',',
        decimal_separator: '.',
        group_col: String::from("Group"),
        value_col: String::from("Value"),
        excluded_col: None,
        ..ImportReshapeState::default()
    };
    app_buf
        .interaction
        .text_field_buffers
        .insert(String::from("import_paste.input.excluded_col"), crate::interaction::TextFieldEditState::new("Excl", false));
    let payload2 = commit_import(&mut app_buf, ImportCommitMode::Reshape).expect("tidy pivot with excluded_col buffer");
    let sid2 = payload2["sheet_id"].as_str().expect("sheet_id");
    let ds2 = app_buf.document().data_sheet(&curvebook_doc::SheetId::new(sid2)).expect("ds2");
    assert!(ds2.cell(CellCoord::new(1, 0, 0)).expect("row 1").excluded, "excluded_col buffer must mark 99 as excluded");
}

#[test]
fn f32_missing_sentinels_preview_and_non_live_warnings() {
    let mut st = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        header_rows: 0,
        raw_text: String::from("1,BDL,3\n"),
        ..ImportState::default()
    };
    st.filter.missing_sentinels = vec![String::from("BDL")];
    let grid = st.try_preview_grid(None).expect("preview grid");
    assert!(grid[0][1].is_empty(), "custom missing_sentinel 'BDL' must parse as empty in try_preview_grid, got {:?}", grid[0][1]);

    // Non-live external CSV commit with missing_sentinels/filter_pattern must emit explicit warning, never drop silently.
    let dir = std::env::temp_dir().join(format!("cb_f32_warn_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let csv_path = dir.join("f32.csv");
    std::fs::write(&csv_path, "A,B\n1,BDL\n").expect("write");
    let mut app = UiApp::new();
    app.grid.import = ImportState {
        origin_kind: ImportOriginKind::ExternalDelimitedFile,
        file_path: csv_path.to_string_lossy().into_owned(),
        delimiter: ',',
        header_rows: 1,
        target_existing_sheet: false,
        ..ImportState::default()
    };
    app.grid.import.filter.missing_sentinels = vec![String::from("BDL")];
    app.grid.import.filter.filter_pattern = Some(String::from("outlier"));
    let res = commit_import(&mut app, ImportCommitMode::Reshape);
    let _ = std::fs::remove_dir_all(&dir);
    res.expect("non-live commit");
    let msgs: Vec<&str> = app.import_warnings.warnings.iter().map(|w| w.message.as_str()).collect();
    assert!(
        msgs.iter().any(|m| m.contains("filter_pattern")) && msgs.iter().all(|m| !m.contains("does not accept custom filter.missing_sentinels")),
        "expected missing_sentinels to be applied directly and only filter_pattern warned, got {msgs:?}"
    );
    let imported = app.document().data_sheets.iter().last().expect("imported sheet");
    assert!(
        imported.cell(curvebook_doc::CellCoord::new(0, 1, 0)).is_some_and(|c| c.is_empty()),
        "custom missing_sentinel 'BDL' must be applied on non-live CSV commit, got {:?}",
        imported.cell(curvebook_doc::CellCoord::new(0, 1, 0))
    );
}

#[test]
fn f33_tidy_preview_validates_aux_cols_keeps_col_window_and_applies_row_match_and_blank_wrap() {
    let mut app = UiApp::new();
    app.grid.import = ImportState { origin_kind: ImportOriginKind::Reshape, header_rows: 1, ..ImportState::default() };
    app.grid.import_reshape = ImportReshapeState {
        mode: ImportReshapeMode::TidyLongPivot,
        target_kind: TableKind::Column,
        tidy_csv: String::from("Group,Value,Excl\nA,10,false\nB,20,true\n"),
        tidy_delimiter: ',',
        decimal_separator: '.',
        group_col: String::from("Group"),
        value_col: String::from("Value"),
        excluded_col: Some(String::from("TypoExcl")),
        ..ImportReshapeState::default()
    };
    let err = commit_import(&mut app, ImportCommitMode::Reshape).expect_err("misspelled excluded_col must fail");
    assert!(err.to_string().contains("TypoExcl"), "error should name missing column: {err}");

    // Tidy pivot with col_window=(1, 1) keeps only second group column (`B`).
    app.grid.import_reshape.excluded_col = Some(String::from("Excl"));
    app.grid.import.filter.col_window = Some((1, 1));
    let payload = commit_import(&mut app, ImportCommitMode::Reshape).expect("tidy pivot col_window");
    let sid = payload["sheet_id"].as_str().expect("sheet_id");
    let ds = app.document().data_sheet(&curvebook_doc::SheetId::new(sid)).expect("ds");
    let titles: Vec<String> = match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.iter().map(|c| c.title.clone()).collect(),
        other => panic!("expected Column, got {other:?}"),
    };
    assert_eq!(titles, vec!["B"], "col_window must be applied to tidy pivot preview/commit");

    // Non-tidy preview honors state.filter.row_match.
    let mut app_rm = UiApp::new();
    app_rm.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 1,
        raw_text: String::from("Grp,Val\nA,10\nB,20\nA,30\n"),
        ..ImportState::default()
    };
    app_rm.grid.import.filter.row_match = Some(curvebook_doc::ColumnEqualsFilter { column: 0, equals: String::from("A"), drop_column: true });
    app_rm.grid.import_reshape.target_kind = TableKind::Column;
    let payload_rm = commit_import(&mut app_rm, ImportCommitMode::Reshape).expect("row_match commit");
    let sid_rm = payload_rm["sheet_id"].as_str().expect("sheet_id");
    let ds_rm = app_rm.document().data_sheet(&curvebook_doc::SheetId::new(sid_rm)).expect("ds_rm");
    assert_eq!(ds_rm.archetype.row_count(), 2);
    assert_eq!(ds_rm.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.value.finite_f64()), Some(10.0));
    assert_eq!(ds_rm.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.value.finite_f64()), Some(30.0));

    // row_wrap_width drops completely blank lines while preserving interior empty cells.
    let mut app_wrap = UiApp::new();
    app_wrap.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 0,
        row_wrap_width: 2,
        raw_text: String::from("1,,3,4\n\n5,6\n"),
        ..ImportState::default()
    };
    app_wrap.grid.import_reshape.target_kind = TableKind::Column;
    let payload_w = commit_import(&mut app_wrap, ImportCommitMode::Reshape).expect("row_wrap commit");
    let sid_w = payload_w["sheet_id"].as_str().expect("sheet_id");
    let ds_w = app_wrap.document().data_sheet(&curvebook_doc::SheetId::new(sid_w)).expect("ds_w");
    assert_eq!(ds_w.archetype.row_count(), 3, "blank source line must be dropped before wrapping");
    assert_eq!(ds_w.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.value.finite_f64()), Some(1.0));
    assert!(ds_w.cell(CellCoord::new(0, 1, 0)).is_none_or(|c| c.is_empty()), "interior empty cell must remain empty");
    assert_eq!(ds_w.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.value.finite_f64()), Some(3.0));
    assert_eq!(ds_w.cell(CellCoord::new(2, 1, 0)).and_then(|c| c.value.finite_f64()), Some(6.0));
}

fn make_existing_mv_app_for_f35() -> (UiApp, curvebook_doc::SheetId) {
    let mut app = UiApp::new();
    let created = app
        .execute_command("sheet.createData", serde_json::json!({ "sheet_id": "mv-dst", "kind": "multiple_variables", "cols": 2, "rows": 2 }))
        .expect("create mv");
    let sid = curvebook_doc::SheetId::new(created.payload["sheet_id"].as_str().expect("sid"));
    app.execute_command("table.setVariableRole", serde_json::json!({ "sheet_id": sid.as_str(), "col": 0, "role": "continuous" }))
        .expect("lock col 0 continuous");
    (app, sid)
}

#[test]
fn f35_mv_reshape_preview_and_commit_handles_infer_append_and_filters() {
    use curvebook_doc::{Cell, ColumnEqualsFilter, ImportFilterSpec, PlacementMode, VariableRole};
    use curvebook_format::CsvOptions;

    // 1. `infer_delimited_table_kind` classifies leading-zero IDs as `MultipleVariables`, keeping plain zeros numeric (`Xy`).
    let csv_opts = CsvOptions { delimiter: ',', header_rows: 1, ..CsvOptions::default() };
    assert_eq!(
        preview_infer::infer_delimited_table_kind("SampleID,Value\n00123,12.5\n0007,25.0\n", &csv_opts, &ImportFilterSpec::default(), None),
        TableKind::MultipleVariables
    );
    assert_eq!(
        preview_infer::infer_delimited_table_kind("X,Y\n0,1.5\n-0,2.5\n0.5,3.5\n", &csv_opts, &ImportFilterSpec::default(), None),
        TableKind::Xy
    );

    // 2. Existing MV + `PlacementMode::AppendColumns` preserves leading-zero IDs in preview and commit.
    let (mut app_app, sid_app) = make_existing_mv_app_for_f35();
    app_app.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 1,
        raw_text: String::from("BatchID,Score\n00123,1.5\n0007,2.5\n"),
        target_existing_sheet: true,
        target_sheet_id: Some(sid_app.clone()),
        ..ImportState::default()
    };
    app_app.grid.import.placement.mode = PlacementMode::AppendColumns;
    let prev_app = commit::compute_reshape_preview(&app_app, &app_app.grid.import);
    assert_eq!(prev_app.rows[0][0], Cell::text("00123"));
    assert_eq!(prev_app.rows[1][0], Cell::text("0007"));
    assert_eq!(prev_app.rows[0][1], Cell::number(1.5));
    commit_import(&mut app_app, ImportCommitMode::Reshape).expect("append columns commit");
    let TableArchetype::MultipleVariables(mv_app) = &app_app.document().data_sheet(&sid_app).expect("mv").archetype else { panic!("expected MV") };
    assert_eq!(mv_app.variables[2].role, VariableRole::Categorical);
    assert_eq!(mv_app.variables[2].cells[0], Cell::text("00123"));
    assert_eq!(mv_app.variables[2].cells[1], Cell::text("0007"));
    assert_eq!(mv_app.variables[3].role, VariableRole::Continuous);
    assert_eq!(mv_app.variables[3].cells[0], Cell::number(1.5));

    // 3. Existing MV + `row_match { drop_column: true }` + `col_window` aligns post-filter columns with target roles:
    // source cols [Grp, Pad, LockedNum, UntypedID] -> drop Grp -> col_window(1, 2) keeps [LockedNum -> col 0, UntypedID -> col 1].
    let (mut app_flt, sid_flt) = make_existing_mv_app_for_f35();
    app_flt.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 1,
        raw_text: String::from("Grp,Pad,LockedNum,UntypedID\nA,999,0007,0007\nB,888,0012,0012\nA,777,0042,0042\n"),
        target_existing_sheet: true,
        target_sheet_id: Some(sid_flt.clone()),
        ..ImportState::default()
    };
    app_flt.grid.import.filter.row_match = Some(ColumnEqualsFilter { column: 0, equals: String::from("A"), drop_column: true });
    app_flt.grid.import.filter.col_window = Some((1, 2));
    let prev_flt = commit::compute_reshape_preview(&app_flt, &app_flt.grid.import);
    assert_eq!(prev_flt.rows.len(), 2);
    assert_eq!(prev_flt.rows[0], vec![Cell::number(7.0), Cell::text("0007")]);
    assert_eq!(prev_flt.rows[1], vec![Cell::number(42.0), Cell::text("0042")]);
    commit_import(&mut app_flt, ImportCommitMode::Reshape).expect("filtered commit");
    let TableArchetype::MultipleVariables(mv_flt) = &app_flt.document().data_sheet(&sid_flt).expect("mv").archetype else { panic!("expected MV") };
    assert_eq!(mv_flt.variables[0].role, VariableRole::Continuous);
    assert_eq!(mv_flt.variables[0].cells[0], Cell::number(7.0));
    assert_eq!(mv_flt.variables[1].role, VariableRole::Categorical);
    assert_eq!(mv_flt.variables[1].cells[0], Cell::text("0007"));
    assert_eq!(mv_flt.variables[1].cells[1], Cell::text("0042"));
}

#[test]
fn f35_mv_reshape_preview_and_commit_handles_transpose() {
    use curvebook_doc::{Cell, SheetId, VariableRole};

    // 4. New MV + `placement.transpose == true` preserves leading-zero row as Categorical without stringifying numeric row.
    let mut app_new_tr = UiApp::new();
    app_new_tr.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 0,
        has_row_titles: true,
        raw_text: String::from("ID,00123,0007\nVal,12.5,25.0\n"),
        target_existing_sheet: false,
        ..ImportState::default()
    };
    app_new_tr.grid.import.placement.transpose = true;
    app_new_tr.grid.import_reshape.target_kind = TableKind::MultipleVariables;
    let prev_new_tr = commit::compute_reshape_preview(&app_new_tr, &app_new_tr.grid.import);
    assert_eq!(prev_new_tr.headers, vec!["ID", "Val"]);
    assert_eq!(prev_new_tr.rows[0], vec![Cell::text("00123"), Cell::number(12.5)]);
    assert_eq!(prev_new_tr.rows[1], vec![Cell::text("0007"), Cell::number(25.0)]);
    let payload_tr = commit_import(&mut app_new_tr, ImportCommitMode::Reshape).expect("new transposed mv commit");
    let sid_tr = SheetId::new(payload_tr["sheet_id"].as_str().expect("sid"));
    let TableArchetype::MultipleVariables(mv_new_tr) = &app_new_tr.document().data_sheet(&sid_tr).expect("mv").archetype else {
        panic!("expected MV")
    };
    assert_eq!(mv_new_tr.variables[0].role, VariableRole::Categorical);
    assert_eq!(mv_new_tr.variables[0].cells[0], Cell::text("00123"));
    assert_eq!(mv_new_tr.variables[1].role, VariableRole::Continuous);
    assert_eq!(mv_new_tr.variables[1].cells[0], Cell::number(12.5));

    // 5. Existing MV + `placement.transpose == true`: row 0 -> col 0 (locked Continuous -> numeric), row 1 -> col 1 (untyped -> Text).
    let (mut app_ex_tr, sid_ex_tr) = make_existing_mv_app_for_f35();
    app_ex_tr.grid.import = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 0,
        raw_text: String::from("0007,0042\n00123,0099\n"),
        target_existing_sheet: true,
        target_sheet_id: Some(sid_ex_tr.clone()),
        ..ImportState::default()
    };
    app_ex_tr.grid.import.placement.transpose = true;
    let prev_ex_tr = commit::compute_reshape_preview(&app_ex_tr, &app_ex_tr.grid.import);
    assert_eq!(prev_ex_tr.rows[0], vec![Cell::number(7.0), Cell::text("00123")]);
    assert_eq!(prev_ex_tr.rows[1], vec![Cell::number(42.0), Cell::text("0099")]);
    commit_import(&mut app_ex_tr, ImportCommitMode::Reshape).expect("existing transposed mv commit");
    let TableArchetype::MultipleVariables(mv_ex_tr) = &app_ex_tr.document().data_sheet(&sid_ex_tr).expect("mv").archetype else {
        panic!("expected MV")
    };
    assert_eq!(mv_ex_tr.variables[0].role, VariableRole::Continuous);
    assert_eq!(mv_ex_tr.variables[0].cells[0], Cell::number(7.0));
    assert_eq!(mv_ex_tr.variables[1].role, VariableRole::Categorical);
    assert_eq!(mv_ex_tr.variables[1].cells[0], Cell::text("00123"));
    assert_eq!(mv_ex_tr.variables[1].cells[1], Cell::text("0099"));
}

#[test]
fn import_preview_roles_malformed_cells_override_cancel_undo_and_clean_paste() {
    use curvebook_doc::{Cell, TableArchetype, TableKind, VariableRole};

    for (locale, delim, dec, csv_text) in [
        ("en", ',', '.', "Code,Concentration\n00123,1.5\n1e2,oops\nNA,2.5\n*tag,3.5\n"),
        ("de", ';', ',', "Code;Concentration\n00123;1,5\n1e2;oops\nNA;2,5\n*tag;3,5\n"),
    ] {
        let mut app = UiApp::new();
        app.locale = String::from(locale);
        app.grid.import = ImportState {
            file_kind: SpreadsheetFileKind::Csv,
            file_name: String::from("samples.csv"),
            delimiter: delim,
            decimal_separator: dec,
            header_rows: 1,
            raw_text: String::from(csv_text),
            target_kind: Some(TableKind::MultipleVariables),
            ..ImportState::default()
        };
        app.grid.import.column_roles.insert(0, VariableRole::Categorical);
        app.grid.import.column_roles.insert(1, VariableRole::Continuous);

        // Preview reflects exact role overrides, verbatim literal text, and malformed-cell warning summary.
        let snap = app.grid.import.compute_preview();
        let tbl = snap.table.expect("preview table");
        assert_eq!(tbl.headers, vec!["Code", "Concentration"]);
        assert_eq!(tbl.column_roles, vec![Some(VariableRole::Categorical), Some(VariableRole::Continuous)]);
        assert_eq!(tbl.column_role_inferred, vec![false, false]);
        assert_eq!(tbl.column_non_numeric_counts, vec![0, 1]);
        assert!(tbl.malformed_cells[1][1] && !tbl.malformed_cells[1][0]);
        assert_eq!(tbl.rows[0][0], "00123");
        assert_eq!(tbl.rows[1][0], "1e2");
        assert_eq!(tbl.rows[2][0], "NA");
        assert_eq!(tbl.rows[3][0], "*tag");
        assert!(
            snap.warnings.iter().any(|w| w.contains("1 non-numeric cell(s) in column `Concentration`")),
            "expected malformed-cell warning for locale={locale}, got {:?}",
            snap.warnings
        );

        // Cancel clears overrides and leaves zero imported sheets (no partial table).
        app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::ImportDataPreview;
        let mut close_intents = crate::egui_shell::PendingUiIntents::new();
        close_intents.push(crate::egui_shell::UiIntent::CloseImportDataPreview);
        let _ = close_intents.commit_all_if_settled(&mut app, false);
        assert!(app.grid.import.column_roles.is_empty());
        assert!(app.document().data_sheets.is_empty());

        // Re-apply overrides and commit; committed table matches preview 1:1, and undo removes it cleanly.
        app.grid.import.column_roles.insert(0, VariableRole::Categorical);
        app.grid.import.column_roles.insert(1, VariableRole::Continuous);
        commit_spreadsheet_import_preview(&mut app).expect("commit preview");
        assert_eq!(app.document().data_sheets.len(), 1);
        let TableArchetype::MultipleVariables(mv) = &app.document().data_sheets[0].archetype else { panic!("expected MV") };
        assert_eq!(mv.variables[0].role, VariableRole::Categorical);
        assert_eq!(mv.variables[0].cells.as_slice(), &[Cell::text("00123"), Cell::text("1e2"), Cell::text("NA"), Cell::text("*tag")]);
        assert_eq!(mv.variables[1].cells[0], Cell::number(1.5));
        assert_eq!(mv.variables[1].cells[1], Cell::text("oops"));

        app.execute_command("edit.undo", serde_json::json!({})).expect("undo import");
        assert!(app.document().data_sheets.is_empty());
    }

    // Clean ordinary paste completes immediately with zero dialog interruption.
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 2 })).unwrap();
    app.execute_command("table.paste", serde_json::json!({ "sheet_id": "d1", "text": "1\t2\n3\t4\n" })).unwrap();
    assert_eq!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::None);
    let TableArchetype::Column(col) = &app.document().data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets[0].cells[0][0], Cell::number(1.0));
    assert_eq!(col.data_sets[1].cells[1][0], Cell::number(4.0));
}

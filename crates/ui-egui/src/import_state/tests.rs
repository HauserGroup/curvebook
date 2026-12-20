use curvebook_doc::{CellCoord, DataSheet, SubcolumnMode, TableArchetype};

use super::preview_eval::parse_plate_cell_opt;
use super::*;
use crate::UiApp;
use crate::egui_shell::UiIntentOutcome;
use crate::i18n::LocalePreset;

#[test]
fn delta_ui_1_2_7_import_preview_plate_window_and_raw_filter() {
    let mut csv = String::from("Label,C1,C2\n");
    for i in 0..110 {
        csv.push_str(&format!("Row{i},{i},{}\n", i * 2));
    }
    let mut st = ImportState {
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: csv,
        header_rows: 1,
        has_row_titles: false,
        ..ImportState::default()
    };
    let (vals, is_384) = st.extract_plate_values_for_editor().expect("plate extraction should succeed");
    assert!(is_384);
    assert_eq!(vals.len(), 384);
    assert_eq!(vals[0], Some(0.0));
    assert_eq!(vals[210], Some(105.0));
    assert_eq!(vals[211], Some(210.0));
    assert_eq!(vals[383], None);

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
fn hv644_build_csv_import_params_forwards_skip_rows_row_match_archetype_and_row_titles() {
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
fn hv645_reshape_clears_colliding_thousands_sep_and_rejects_non_finite_plate_values() {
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
fn hv170_hv171_non_reshape_paste_uses_import_state_delimiters_and_ignores_stale_tidy_csv() {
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
fn hv172_load_xlsx_bytes_lists_sheets_without_full_worksheet_parse() {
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

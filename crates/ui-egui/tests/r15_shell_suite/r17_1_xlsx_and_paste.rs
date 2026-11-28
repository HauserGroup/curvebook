#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use std::fs;

use curvebook_doc::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype, TableKind};
use curvebook_format::zip::ZipWriter;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::{Tokens, UiIntent};
use curvebook_ui_egui::grid_view::ImportOriginKind;
use curvebook_ui_egui::import_preview_state::{
    SpreadsheetImportDestination, SpreadsheetImportPreviewState, SpreadsheetImportRequest, SpreadsheetImportTrigger,
};
use curvebook_ui_egui::interaction::ViewportMetrics;
use egui::{Event, Key, Modifiers};

use crate::common::{ShellTestState, assert_clean_parity, commit_shell_intents, make_shell_driver_with_state, set_textbox, temp_dir};

fn build_xlsx_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zw = ZipWriter::new();
    for (name, xml) in entries {
        zw.add_file(name, xml.as_bytes().to_vec()).expect("add zip entry");
    }
    zw.finish().expect("finish zip")
}

#[test]
fn human_path_import_wizard_handles_messy_paste_quoted_newlines_thousands_and_multirow_headers() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::default();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2)?;
    doc.add_data_sheet(DataSheet::new("col-1", "Messy Target", TableArchetype::Column(col))?)?;
    doc.active_sheet_id = Some(SheetId::new("col-1"));

    let mut driver = make_shell_driver_with_state(ShellTestState::from_doc_human(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());
    driver.state_mut().intents.push(UiIntent::OpenImportWizard {
        origin: ImportOriginKind::Clipboard,
        is_live_link: false,
        target_sheet_id: Some(SheetId::new("col-1")),
    });
    commit_shell_intents(&mut driver)?;

    let messy = concat!("\u{FEFF}Group A\tGroup A\tGroup B\n", "Rep 1\tRep 2\tCtrl\n", "\"1.234,56\"\t\"Line 1\nLine 2\"\t2,5*\n", "3,75\n",);
    driver.click_widget_id("import_paste.input.csv")?;
    driver.press_egui_key(Key::A, Modifiers::COMMAND);
    driver.dispatch_events(vec![Event::Paste(messy.to_owned())]);
    driver.run_settled();

    for wid in ["import_paste.delim.tab", "import_paste.decimal.comma", "import_paste.header_rows.2", "import_paste.tab.view"] {
        driver.click_widget_id(wid)?;
    }
    let summary = driver
        .frame_meta()
        .find_by_widget_id("import_paste.preview.summary")
        .and_then(|e| e.value.as_ref().and_then(|v| v.as_str()).map(str::to_owned))
        .ok_or("missing preview summary")?;
    assert!(summary.contains("3 rows × 3 cols") && summary.contains("1 excluded"), "unexpected preview summary: {summary}");

    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert!(!driver.state().app.grid.import_wizard.open);

    let ds = driver.state().app.document().data_sheet(&SheetId::new("col-1")).unwrap();
    // With `header_rows == 2` (`propagate_title_header = true`), collapsed multi-row headers are
    // promoted to ColumnTable column titles (`AUD-04-43`) and data begins at row 0.
    let TableArchetype::Column(col_tbl) = &ds.archetype else {
        return Err("expected ColumnTable".into());
    };
    assert_eq!(col_tbl.data_sets.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), vec!["Group A - Rep 1", "Group A - Rep 2", "Group B - Ctrl"]);
    for (r, c, expected) in [
        (0, 0, Cell::number(1234.56)),
        (0, 1, Cell::text("Line 1\nLine 2")),
        (0, 2, Cell { value: curvebook_doc::CellValue::Number(2.5), excluded: true }),
        (1, 0, Cell::number(3.75)),
        (1, 1, Cell::empty()),
    ] {
        assert_eq!(ds.cell(CellCoord::new(r, c, 0)), Some(&expected), "mismatch at ({r},{c})");
    }
    Ok(())
}

#[test]
fn human_path_import_wizard_loads_and_selects_multiple_xlsx_worksheets() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("cb-r17-1-ui-xlsx")?;
    let xlsx_path = dir.path().join("multi.xlsx");
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Alpha" sheetId="1" r:id="rId1"/><sheet name="Beta" sheetId="2" r:id="rId2"/><sheet name="Gamma" sheetId="3" r:id="rId3"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/></Relationships>"#;
    let mk_sheet = |val: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Signal</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>{val}</v></c></row></sheetData></worksheet>"#
        )
    };
    let (s1, s2, s3) = (mk_sheet("10"), mk_sheet("20"), mk_sheet("30"));
    fs::write(
        &xlsx_path,
        build_xlsx_zip(&[
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", &s1),
            ("xl/worksheets/sheet2.xml", &s2),
            ("xl/worksheets/sheet3.xml", &s3),
        ]),
    )?;

    let mut driver = make_shell_driver_with_state(
        ShellTestState::from_doc_human(ProjectDocument::default()),
        ViewportMetrics::new(1280.0, 800.0, 1.0),
        Tokens::default(),
    );
    driver
        .state_mut()
        .intents
        .push(UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::choose_file(SpreadsheetImportTrigger::MenuOrCommand)));
    commit_shell_intents(&mut driver)?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);

    set_textbox(&mut driver, "import_preview.input.path", &xlsx_path.to_string_lossy())?;
    driver.click_widget_id("import_preview.btn.load_path")?;

    assert_eq!(driver.state().app.grid.import_preview.xlsx_sheets.len(), 3);
    // Toggle multi-sheet selection mode and uncheck "Beta" (index 1) so only "Alpha" & "Gamma" import.
    driver.click_widget_id("import_preview.sheets.multi_toggle")?;
    driver.click_widget_id("import_preview.sheet.1")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let titles: Vec<&str> = driver.state().app.document().data_sheets.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, vec!["Alpha", "Gamma"]);
    Ok(())
}

#[test]
fn r10_38_unified_import_preview_xlsx_csv_tsv_warnings_unsaved_guard_and_cancel() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("cb-r10-38-preview")?;
    let xlsx_path = dir.path().join("assay_workbook.xlsx");
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Overview" sheetId="1" r:id="rId1"/>
    <sheet name="AssayData" sheetId="2" r:id="rId2"/>
    <sheet name="ChartTab" sheetId="3" r:id="rId3"/>
  </sheets>
</workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/>
</Relationships>"#;
    let s1 = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Note</t></is></c></row><row r="2"><c r="A2"><v>99</v></c></row></sheetData></worksheet>"#;
    let s2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Experiment: Dose Titration</t></is></c></row>
    <row r="2"><c r="A2" t="inlineStr"><is><t>GroupA</t></is></c><c r="B2" t="inlineStr"><is><t>GroupB</t></is></c></row>
    <row r="3"><c r="A3"><v>10.5</v></c><c r="B3"><v>20.25</v></c></row>
    <row r="4"><c r="A4"><v>30.5</v></c><c r="B4"><v>40.75</v></c></row>
  </sheetData>
</worksheet>"#;
    fs::write(
        &xlsx_path,
        build_xlsx_zip(&[
            ("xl/workbook.xml", wb),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/worksheets/sheet1.xml", s1),
            ("xl/worksheets/sheet2.xml", s2),
        ]),
    )?;

    let tsv_path = dir.path().join("plate_read.tsv");
    fs::write(&tsv_path, "Run: 2026-11\nTime\tSignal\n0\t12.5\n10\t48.25\n")?;
    let csv_path = dir.path().join("cancel_me.csv");
    fs::write(&csv_path, "Ctrl,Drug\n1,2\n3,4\n")?;

    // Start with a populated dirty project containing "Existing Study".
    let mut doc = ProjectDocument::default();
    let mut existing_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
    existing_col.data_sets[0].title = String::from("Baseline");
    existing_col.data_sets[0].cells[0][0] = Cell::number(7.0);
    doc.add_data_sheet(DataSheet::new("existing-1", "Existing Study", TableArchetype::Column(existing_col))?)?;
    doc.active_sheet_id = Some(SheetId::new("existing-1"));

    let mut driver = make_shell_driver_with_state(ShellTestState::from_doc_human(doc), ViewportMetrics::new(1440.0, 820.0, 1.0), Tokens::default());
    // Make project dirty via a real command.
    driver.state_mut().app.execute_command("table.setCell", serde_json::json!({ "sheet_id": "existing-1", "row": 1, "col": 0, "value": 8.0 }))?;
    driver.state_mut().app.sync_views();
    assert!(driver.state().app.session().is_dirty());

    // 1. Open unified preview for multi-sheet .xlsx workbook.
    driver.state_mut().intents.push(UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::for_path(
        xlsx_path.to_string_lossy(),
        SpreadsheetImportTrigger::MenuOrCommand,
    )));
    commit_shell_intents(&mut driver)?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(driver.state().app.grid.import_preview.destination, SpreadsheetImportDestination::AddToCurrentProject);
    // Inline import warnings (chartsheet skipped) surface directly on preview before commit.
    assert!(driver.frame_meta().find_by_widget_id("import_preview.warnings_banner").is_some());
    assert!(driver.frame_meta().find_by_widget_id("import_preview.warning.0").is_some());
    assert_clean_parity(&driver, "import preview initial 1440x820")?;

    // Select worksheet 2 ("AssayData"), skip title row 1, change headers 0 -> 1, force Column archetype.
    driver.click_widget_id("import_preview.sheet.1")?;
    set_textbox(&mut driver, "import_preview.input.skip_rows", "1")?;
    assert!(driver.frame_meta().find_by_widget_id("import_preview.skipped.0").is_some(), "expected skipped-rows notice on preview");
    driver.click_widget_id("import_preview.kind.column")?;
    driver.click_widget_id("import_preview.header_rows.0")?;
    let h0_no_hdr = driver.frame_meta().find_by_widget_id("import_preview.header.0").map(|e| e.label.clone()).unwrap_or_default();
    assert_ne!(h0_no_hdr, "GroupA", "header_rows=0 should not promote GroupA to column title");
    driver.click_widget_id("import_preview.header_rows.1")?;

    // Capture exact rendered preview headers & cells before commit.
    let preview_headers = [
        driver.frame_meta().find_by_widget_id("import_preview.header.0").ok_or("missing header 0")?.label.clone(),
        driver.frame_meta().find_by_widget_id("import_preview.header.1").ok_or("missing header 1")?.label.clone(),
    ];
    let preview_cells = [
        [
            driver.frame_meta().find_by_widget_id("import_preview.cell.0.0").ok_or("missing cell 0,0")?.label.clone(),
            driver.frame_meta().find_by_widget_id("import_preview.cell.0.1").ok_or("missing cell 0,1")?.label.clone(),
        ],
        [
            driver.frame_meta().find_by_widget_id("import_preview.cell.1.0").ok_or("missing cell 1,0")?.label.clone(),
            driver.frame_meta().find_by_widget_id("import_preview.cell.1.1").ok_or("missing cell 1,1")?.label.clone(),
        ],
    ];
    assert_eq!(preview_headers, ["GroupA", "GroupB"]);
    assert_eq!(preview_cells, [["10.5", "20.25"], ["30.5", "40.75"]]);

    // Render full-window software-rasterized screenshot of the live Import Data preview.
    {
        let (png, w, h) = driver.state_mut().app.render_egui_shell_screenshot_png(
            curvebook_ui_egui::RenderTargetSpec { width_px: 1440, height_px: 820, dpi: 96 },
            curvebook_ui_egui::inspect::ScreenshotRegionTarget::FullWindow,
        )?;
        assert!((w, h) == (1440, 820) && png.starts_with(b"\x89PNG"));
        if let Some(dest) = std::env::var_os("CB_CAPTURE_R10_38_PNG") {
            fs::write(dest, &png)?;
        }
    }

    // Commit with default "Add to current project": preserves Existing Study & matches preview 1-for-1.
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let titles: Vec<&str> = driver.state().app.document().data_sheets.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, vec!["Existing Study", "AssayData"]);
    let imported = driver.state().app.document().data_sheets.iter().find(|s| s.title == "AssayData").ok_or("missing AssayData")?;
    assert_eq!(imported.kind(), TableKind::Column);
    let TableArchetype::Column(col_tbl) = &imported.archetype else {
        return Err("expected ColumnTable after commit".into());
    };
    assert_eq!(col_tbl.data_sets.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), vec!["GroupA", "GroupB"]);
    assert_eq!(imported.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(10.5)));
    assert_eq!(imported.cell(CellCoord::new(0, 1, 0)), Some(&Cell::number(20.25)));
    assert_eq!(imported.cell(CellCoord::new(1, 0, 0)), Some(&Cell::number(30.5)));
    assert_eq!(imported.cell(CellCoord::new(1, 1, 0)), Some(&Cell::number(40.75)));

    verify_r10_38_delimited_cancel_and_unsaved_guard(&mut driver, &tsv_path, &csv_path)
}

fn verify_r10_38_delimited_cancel_and_unsaved_guard(
    driver: &mut curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, ShellTestState>,
    tsv_path: &std::path::Path,
    csv_path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    // 2. Delimited .tsv path + collapsible More options (source link) + parity check.
    driver.state_mut().intents.push(UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::for_path(
        tsv_path.to_string_lossy(),
        SpreadsheetImportTrigger::MenuOrCommand,
    )));
    commit_shell_intents(driver)?;
    set_textbox(driver, "import_preview.input.skip_rows", "1")?;
    driver.click_widget_id("import_preview.more_options.toggle")?;
    assert!(driver.frame_meta().find_by_widget_id("import_preview.opt.link_source").is_some());
    assert_clean_parity(driver, "import preview expanded more options 1440x820")?;
    driver.click_widget_id("import_preview.opt.link_source")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("import_preview.header.0").ok_or("tsv h0")?.label, "Time");
    assert_eq!(driver.frame_meta().find_by_widget_id("import_preview.header.1").ok_or("tsv h1")?.label, "Signal");
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let tsv_ds = driver.state().app.document().data_sheets.iter().find(|s| s.title == "plate_read").ok_or("missing plate_read")?;
    assert!(!tsv_ds.linked_regions.is_empty(), "enabling Link to source file should persist an ExternalDelimitedFile link");

    // 3. Cancellation before commit on .csv leaves document and undo history completely untouched.
    let count_before_cancel = driver.state().app.document().data_sheets.len();
    let undo_before_cancel = driver.state().app.session().undo_depth();
    driver
        .state_mut()
        .intents
        .push(UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::for_path(csv_path.to_string_lossy(), SpreadsheetImportTrigger::FileDrop)));
    commit_shell_intents(driver)?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    driver.click_widget_id("modal.cancel")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().data_sheets.len(), count_before_cancel);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before_cancel);

    // 4. Open as new project on dirty project reuses the existing unsaved-changes guard.
    driver.state_mut().intents.push(UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::for_path(
        csv_path.to_string_lossy(),
        SpreadsheetImportTrigger::MenuOrCommand,
    )));
    commit_shell_intents(driver)?;
    driver.click_widget_id("import_preview.dest.new")?;
    assert!(driver.frame_meta().find_by_widget_id("import_preview.unsaved_notice").is_some());
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().views.app_modals.unsaved_changes_open);
    assert!(driver.frame_meta().find_by_widget_id("dialog.unsaved_changes").is_some());
    // Cancel on unsaved-changes guard returns to the open preview with OpenAsNewProject intact.
    driver.click_widget_id("dialog.button.cancel")?;
    assert!(!driver.state().views.app_modals.unsaved_changes_open);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(driver.state().app.grid.import_preview.destination, SpreadsheetImportDestination::OpenAsNewProject);
    assert_eq!(driver.state().app.document().data_sheets.len(), count_before_cancel);

    // Confirming Don't Save commits Open as new project cleanly.
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().views.app_modals.unsaved_changes_open);
    assert!(driver.frame_meta().find_by_widget_id("dialog.unsaved_changes").is_some());
    driver.click_widget_id("dialog.button.dont_save")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let final_titles: Vec<&str> = driver.state().app.document().data_sheets.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(final_titles, vec!["cancel_me"]);
    Ok(())
}

#[test]
fn aud_07_01_and_13_02_xlsx_wizard_enforces_external_path_policy() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_ui_egui::UiApp;
    use curvebook_ui_egui::grid_view::ImportPasteWizardState;

    let root = temp_dir("cb-aud07-01-xlsx")?;
    let (workdir, outside) = (root.path().join("workdir"), root.path().join("outside"));
    fs::create_dir_all(&workdir)?;
    fs::create_dir_all(&outside)?;
    let xlsx_bytes = build_xlsx_zip(&[
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="SheetA" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Val</t></is></c></row><row r="2"><c r="A2"><v>1.0</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    let (outside_xlsx, inside_xlsx) = (outside.join("secret.xlsx"), workdir.join("allowed.xlsx"));
    fs::write(&outside_xlsx, &xlsx_bytes)?;
    fs::write(&inside_xlsx, &xlsx_bytes)?;

    let mut sess = Session::new();
    sess.set_path_policy(ExternalPathPolicy::RejectExternal);
    let mut app_rej = UiApp::from_session(sess);
    app_rej.grid.import_wizard.external_file_path = inside_xlsx.to_string_lossy().into_owned();
    assert!(app_rej.grid.import_wizard.load_xlsx_from_path_str().is_err());

    let mut sess2 = Session::new();
    sess2.set_path_policy(ExternalPathPolicy::workdir(&workdir)?);
    let mut app_wd = UiApp::from_session(sess2);
    app_wd.grid.import_wizard.external_file_path = outside_xlsx.to_string_lossy().into_owned();
    assert!(app_wd.grid.import_wizard.load_xlsx_from_path_str().is_err());

    app_wd.grid.import_wizard.external_file_path = inside_xlsx.to_string_lossy().into_owned();
    assert_eq!(app_wd.grid.import_wizard.load_xlsx_from_path_str()?, 1);
    let params = app_wd.grid.import_wizard.build_xlsx_import_params().ok_or("missing params")?;
    assert!(params.get("path").is_some() && params.get("bytes_base64").is_none());

    let mut wiz = ImportPasteWizardState::default();
    let _ = wiz.load_xlsx_bytes(&xlsx_bytes)?;
    assert!(wiz.build_xlsx_import_params().ok_or("bytes params")?.get("bytes_base64").is_some());

    // Unified Import Data preview enforces the exact same ExternalPathPolicy boundaries.
    let mut prev = SpreadsheetImportPreviewState::default();
    assert!(prev.load_from_path(&inside_xlsx.to_string_lossy(), &ExternalPathPolicy::RejectExternal, false).is_err());
    let wd_policy = ExternalPathPolicy::workdir(&workdir)?;
    assert!(prev.load_from_path(&outside_xlsx.to_string_lossy(), &wd_policy, false).is_err());
    prev.load_from_path(&inside_xlsx.to_string_lossy(), &wd_policy, false)?;
    assert_eq!(prev.xlsx_sheets.len(), 1);
    Ok(())
}

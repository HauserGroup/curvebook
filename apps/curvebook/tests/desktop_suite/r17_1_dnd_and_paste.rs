#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use curvebook::desktop_host::{
    DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, NativeFileDialogAdapter, NativeFileDialogRequest,
    execute_native_import_at_path_with_params,
};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook_doc::{Cell, CellCoord, CellValue};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{save_project_file, save_template_file};
use curvebook_ui_egui::StubPlatformClipboardAdapter;
use curvebook_ui_egui::interaction::ViewportMetrics;
use eframe::egui;
use serde_json::json;

use crate::common::{NativeHarness, TempDirGuard, build_col_doc, build_xy_doc, build_zip_entries};

#[test]
fn desktop_drag_and_drop_supports_all_project_and_table_formats_and_hover_overlay() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-r17-1-dnd")?;
    let doc = build_xy_doc("dnd-xy", "Project Seed", &[(1.0, 10.0)])?;

    let curvebook_path = tmp.child("sample.curvebook");
    save_project_file(&curvebook_path, &doc)?;
    let template_path = tmp.child("sample.cbtemplate");
    save_template_file(&template_path, &doc)?;

    let prism_path = tmp.child("legacy.prism");
    let doc_json = serde_json::to_string(&doc)?;
    fs::write(&prism_path, build_zip_entries(&[("manifest.json", r#"{"title":"Legacy Imported Project"}"#), ("document.json", &doc_json)])?)?;

    let pzfx_path = tmp.child("legacy.pzfx");
    fs::write(
        &pzfx_path,
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile Version="2.0" Title="Drop Check"><TableSequence><Table ID="Table0" TableType="XY" XFormat="numbers" Replicates="1"><Title>PZFX Curve</Title><XColumn><Title>X</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn><YColumn><Title>Y</Title><Subcolumn><d>5</d><d>9</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#,
    )?;

    let xlsx_path = tmp.child("multi.xlsx");
    fs::write(
        &xlsx_path,
        build_zip_entries(&[
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="WorkbookTabA" sheetId="1" r:id="rId1"/><sheet name="WorkbookTabB" sheetId="2" r:id="rId2"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Resp</t></is></c></row><row r="2"><c r="A2"><v>0.1</v></c><c r="B2"><v>12.5</v></c></row></sheetData></worksheet>"#,
            ),
            (
                "xl/worksheets/sheet2.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl</t></is></c></row><row r="2"><c r="A2"><v>3.25</v></c></row></sheetData></worksheet>"#,
            ),
        ])?,
    )?;

    let (csv_path, tsv_path) = (tmp.child("points.csv"), tmp.child("eu_points.tsv"));
    fs::write(&csv_path, "Dose,Resp\n1,10\n")?;
    fs::write(&tsv_path, "Dose\tResp\n\"1.234,56\"\t\"2,50\"\n")?;

    for (idx, path) in [&curvebook_path, &template_path, &prism_path, &pzfx_path].into_iter().enumerate() {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        assert!(rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: path.clone() })?.handled);
        let win = rt.window(wid)?;
        assert!(!win.app().document().data_sheets.is_empty());
        if idx == 0 {
            assert_eq!(win.app().session().file_path().map(std::path::Path::to_path_buf), Some(curvebook_path.clone()));
        } else {
            assert!(win.app().session().file_path().is_none());
        }
    }

    // Hover overlay & unified preview drop flow for .xlsx, .csv, and .tsv into CurveBookNativeApp (`R10.38`).
    let cfg = DesktopHostConfig { in_window_menus: true, initial_viewport: ViewportMetrics::new(1280.0, 820.0, 1.0), ..DesktopHostConfig::default() };
    let (mut h, w1) = NativeHarness::from_config(cfg, None)?;
    let _ = h.step_raw(egui::RawInput {
        hovered_files: vec![egui::HoveredFile { path: Some(xlsx_path.clone()), mime: String::new() }],
        ..Default::default()
    });
    assert!(h.app.is_drop_hover_active() && h.app.runtime().window(w1)?.hovered_files() == std::slice::from_ref(&xlsx_path));
    let _ = h.step_raw(egui::RawInput {
        hovered_files: vec![egui::HoveredFile { path: None, mime: String::from("application/octet-stream") }],
        ..Default::default()
    });
    assert!(h.app.is_drop_hover_active());
    let _ = h.step_events(Vec::new());
    assert!(!h.app.is_drop_hover_active());

    for dropped in [&xlsx_path, &csv_path, &tsv_path] {
        let out = h.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w1, path: dropped.clone() })?;
        assert!(out.handled && out.command_id.as_deref() == Some("ui.import.data.open"));
        assert_eq!(
            h.app.runtime().window(w1)?.app().canvas_dialogs.active_dialog,
            curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportDataPreview
        );
        h.settle(2);
        let _ = h.click_widget("modal.ok")?;
    }
    let titles: Vec<String> = h.app.runtime().window(w1)?.app().document().data_sheets.iter().map(|s| s.title.clone()).collect();
    assert_eq!(titles, vec!["WorkbookTabA", "WorkbookTabB", "points", "eu_points"]);

    let bad_path = tmp.child("notes.json");
    fs::write(&bad_path, "{}")?;
    let err = h.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w1, path: bad_path }).unwrap_err();
    assert!(err.contains(".xlsx") && err.contains(".tsv"));
    Ok(())
}

#[test]
fn desktop_clipboard_paste_handles_locale_decimal_commas_and_thousands_grouping() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = build_col_doc("col-1", "Paste Sheet", &[("A", &[]), ("B", &[]), ("C", &[])])?;
    doc.active_sheet_id = Some("col-1".into());
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    clip.seed_text("\u{FEFF}1,23\t\"1.234,56\"\n4,56\t\"Line 1\nLine 2\"\n");

    let cfg = DesktopHostConfig {
        clipboard_adapter: Some(clip),
        initial_viewport: ViewportMetrics::new(1024.0, 640.0, 1.0),
        ..DesktopHostConfig::default()
    };
    let (mut h, w1) = NativeHarness::from_config(cfg, Some(Session::from_document(doc)))?;
    h.settle(2);
    let _ = h.click_widget("grid.cell.0.0.0")?;
    let _ = h.key_down(egui::Key::V, egui::Modifiers::COMMAND);

    let ds = h.app.runtime().window(w1)?.app().document().data_sheet(&"col-1".into()).unwrap();
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(1.23)));
    assert_eq!(ds.cell(CellCoord::new(0, 1, 0)), Some(&Cell::number(1234.56)));
    assert_eq!(ds.cell(CellCoord::new(1, 0, 0)), Some(&Cell::number(4.56)));
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)), Some(&Cell::text("Line 1\nLine 2")));
    let _ = CellValue::Empty;
    Ok(())
}

#[test]
fn host_clipboard_isolation_xlsx_selection_path_policy_and_multi_file_dnd() -> Result<(), Box<dyn std::error::Error>> {
    // 1. `human_path_only` isolates OS clipboard writes while preserving in-process copy/paste.
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { human_path_only: true, recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "d1", "kind": "Column", "rows": 2, "cols": 1 }))?;
    rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 }))?;
    let copy = rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?;
    assert_eq!(copy.command_result.as_ref().and_then(|v| v.get("os_clipboard")).and_then(|v| v.get("available")), Some(&json!(false)));
    assert!(rt.clipboard_text().is_some());
    assert!(rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: wid, text_override: None })?.handled);

    // 2. Native import forwards XLSX sheet selection.
    let td = TempDirGuard::new("host-dnd-policy")?;
    let xlsx = td.child("multi.xlsx");
    fs::write(
        &xlsx,
        build_zip_entries(&[
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="First" sheetId="1" r:id="rId1"/><sheet name="Second" sheetId="2" r:id="rId2"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>A</t></is></c></row><row r="2"><c r="A2"><v>1</v></c></row></sheetData></worksheet>"#,
            ),
            (
                "xl/worksheets/sheet2.xml",
                r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>B</t></is></c></row><row r="2"><c r="A2"><v>42</v></c></row></sheetData></worksheet>"#,
            ),
        ])?,
    )?;
    let mut rt2 = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let w2 = rt2.open_window(None, ViewportMetrics::default())?;
    let win2 = rt2.window_mut(w2)?;
    execute_native_import_at_path_with_params(win2, "table.importXlsx", &xlsx, false, &json!({ "sheets": ["Second"] }))?;
    assert_eq!((win2.app().document().data_sheets.len(), win2.app().document().data_sheets[0].title.as_str()), (1, "Second"));

    // 3. `ui.export.allTablesCsv`, `FileDropped`, `open_window(Some)`, and `project.open` enforce workdir policy BEFORE fs ops.
    #[derive(Debug)]
    struct FixedPick(PathBuf);
    impl NativeFileDialogAdapter for FixedPick {
        fn pick(&self, _: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
            Ok(Some(self.0.clone()))
        }
    }
    let wd = td.child("wd");
    fs::create_dir_all(&wd)?;
    let (outside_dir, outside_csv) = (td.child("outside_export"), td.child("outside.csv"));
    fs::write(&outside_csv, "X,Y\n1,2\n")?;
    let mut rt_pol = DesktopHostRuntime::new(DesktopHostConfig {
        recovery_root: None,
        path_policy: ExternalPathPolicy::workdir(&wd)?,
        ..DesktopHostConfig::default()
    });
    let wp = rt_pol.open_window(None, ViewportMetrics::default())?;
    rt_pol.window_mut(wp)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "d1", "kind": "Column" }))?;
    rt_pol.set_file_dialog_adapter(Arc::new(FixedPick(outside_dir.clone())));
    assert!(rt_pol.dispatch_native_file_command(wp, "ui.export.allTablesCsv").is_err() && !outside_dir.exists());
    assert!(rt_pol.dispatch(DesktopHostEvent::FileDropped { window_id: wp, path: outside_csv.clone() }).is_err());
    assert!(rt_pol.open_window(Some(outside_csv.clone()), ViewportMetrics::default()).is_err());
    assert!(rt_pol.dispatch_native_file_command_with_params(wp, "project.open", &json!({ "path": outside_csv.display().to_string() })).is_err());

    // 4. Multi-file DnD targets newly opened project window & aggregates all invalid-file errors in status banner.
    #[derive(Debug)]
    struct TestDrop(PathBuf);
    impl egui::DroppedFile for TestDrop {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    let proj_path = td.child("dropped_study.curvebook");
    save_project_file(&proj_path, &build_col_doc("orig", "Original", &[("A", &[1.0])])?)?;
    let extra_csv = td.child("extra_table.csv");
    fs::write(&extra_csv, "A,B\n1,2\n3,4\n")?;
    let mut rt_dnd =
        DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, in_window_menus: true, new_instance: true, ..DesktopHostConfig::default() });
    let d1 = rt_dnd.open_window(None, ViewportMetrics::default())?;
    rt_dnd.window_mut(d1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "dirty1", "kind": "Column" }))?;
    assert!(rt_dnd.window(d1)?.has_unsaved_changes());
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt_dnd, d1, None), egui::vec2(1024.0, 680.0));
    let _ = h.step_raw(egui::RawInput { dropped_files: vec![Arc::new(TestDrop(proj_path)), Arc::new(TestDrop(extra_csv))], ..Default::default() });
    assert_eq!(h.app.runtime().window_count(), 2);
    let d2 = h.app.runtime().focused_window_id().ok_or("missing focused window")?;
    assert_ne!(d2, d1);
    assert_eq!(h.app.runtime().window(d2)?.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportDataPreview);
    h.settle(2);
    let _ = h.click_widget("modal.ok")?;
    assert!(
        h.app.runtime().window(d1)?.app().document().data_sheets.len() == 1 && h.app.runtime().window(d2)?.app().document().data_sheets.len() == 2
    );
    let _ = h.step_raw(egui::RawInput {
        dropped_files: vec![Arc::new(TestDrop(td.child("missing_alpha.unknownext"))), Arc::new(TestDrop(td.child("missing_beta.unknownext")))],
        ..Default::default()
    });
    let banner = h.app.status_banner().ok_or("expected aggregated error banner")?;
    assert!(banner.contains("missing_alpha") && banner.contains("missing_beta"), "{banner}");
    Ok(())
}

fn verify_r10_38_preview_edit_commit_and_cancel(
    h_drop: &mut NativeHarness,
    w_drop: curvebook::desktop_host::DesktopWindowId,
    cmd_mods: egui::Modifiers,
    csv_path: PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
    use curvebook_ui_egui::import_preview_state::SpreadsheetImportDestination;

    h_drop.settle(2);
    let _ = h_drop.click_widget("import_preview.sheet.1")?;
    let _ = h_drop.click_widget("import_preview.input.skip_rows")?;
    let _ = h_drop.step_events(vec![
        egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: cmd_mods },
        egui::Event::Text(String::from("1")),
    ]);
    h_drop.settle(2);
    let live = h_drop.app.runtime().window(w_drop)?.app().grid.import_preview.compute_preview().table.ok_or("missing live table")?;
    assert_eq!(live.headers, vec!["Conc", "Lum"]);
    assert_eq!(live.rows, vec![vec!["0.1", "15.5"], vec!["1", "82.25"]]);
    assert_eq!(h_drop.app.runtime().window(w_drop)?.app().grid.import_preview.destination, SpreadsheetImportDestination::AddToCurrentProject);
    let _ = h_drop.click_widget("modal.ok")?;

    let doc = h_drop.app.runtime().window(w_drop)?.app().document();
    let titles: Vec<&str> = doc.data_sheets.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, vec!["Existing Sheet", "Titration"]);
    let titr = doc.data_sheets.iter().find(|s| s.title == "Titration").ok_or("missing Titration")?;
    assert_eq!(titr.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(15.5)));
    assert_eq!(titr.cell(CellCoord::new(1, 0, 0)), Some(&Cell::number(82.25)));

    // Dropping .csv then cancelling before commit preserves document cleanly.
    let _ = h_drop.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w_drop, path: csv_path })?;
    h_drop.settle(2);
    assert_eq!(h_drop.app.runtime().window(w_drop)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    let _ = h_drop.click_widget("modal.cancel")?;
    assert_eq!(h_drop.app.runtime().window(w_drop)?.app().canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(h_drop.app.runtime().window(w_drop)?.app().document().data_sheets.len(), 2);
    Ok(())
}

#[test]
fn r10_38_desktop_host_unified_request_menu_shortcut_palette_drop_parity() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::desktop_host::{NativeFileDialogKind, StubNativeFileDialogAdapter};
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
    use curvebook_ui_egui::import_preview_state::{SpreadsheetImportRequest, SpreadsheetImportTrigger};

    let tmp = TempDirGuard::new("cb-r10-38-host-parity")?;
    let xlsx_path = tmp.child("multi_assay.xlsx");
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Summary" sheetId="1" r:id="rId1"/>
    <sheet name="Titration" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    let s1 = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Info</t></is></c></row><row r="2"><c r="A2"><v>1</v></c></row></sheetData></worksheet>"#;
    let s2 = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Plate Run 42</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Conc</t></is></c><c r="B2" t="inlineStr"><is><t>Lum</t></is></c></row><row r="3"><c r="A3"><v>0.1</v></c><c r="B3"><v>15.5</v></c></row><row r="4"><c r="A4"><v>1.0</v></c><c r="B4"><v>82.25</v></c></row></sheetData></worksheet>"#;
    fs::write(
        &xlsx_path,
        build_zip_entries(&[
            ("xl/workbook.xml", wb),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/worksheets/sheet1.xml", s1),
            ("xl/worksheets/sheet2.xml", s2),
        ])?,
    )?;
    let csv_path = tmp.child("quick.csv");
    fs::write(&csv_path, "Ctrl,Treated\n5.5,11.25\n6.5,12.75\n")?;

    // Verify typed SpreadsheetImportRequest::needs_file() contract.
    assert!(SpreadsheetImportRequest::choose_file(SpreadsheetImportTrigger::MenuOrCommand).needs_file());
    assert!(!SpreadsheetImportRequest::for_path(xlsx_path.to_string_lossy(), SpreadsheetImportTrigger::FileDrop).needs_file());

    // Helper: spawn a populated native window with a scripted file chooser.
    let make_harness = |script_pick: bool| -> Result<(NativeHarness, _, Arc<StubNativeFileDialogAdapter>), Box<dyn std::error::Error>> {
        let doc = build_col_doc("existing-col", "Existing Sheet", &[("Ctrl", &[10.0, 12.0])])?;
        let adapter = Arc::new(StubNativeFileDialogAdapter::new());
        if script_pick {
            adapter.push_response("ui.import.data.open", Some(xlsx_path.clone()));
        }
        let cfg =
            DesktopHostConfig { in_window_menus: true, initial_viewport: ViewportMetrics::new(1280.0, 820.0, 1.0), ..DesktopHostConfig::default() };
        let mut rt = DesktopHostRuntime::new(cfg);
        rt.set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn NativeFileDialogAdapter>);
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 820.0, 1.0), false)?;
        let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, wid, None), egui::vec2(1280.0, 820.0));
        h.settle(2);
        Ok((h, wid, adapter))
    };

    // 1. Desktop file drop bypasses the chooser (0 chooser calls) and opens unified preview.
    let (mut h_drop, w_drop, ad_drop) = make_harness(false)?;
    let drop_out = h_drop.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w_drop, path: xlsx_path.clone() })?;
    assert!(drop_out.handled && drop_out.command_id.as_deref() == Some("ui.import.data.open"));
    assert_eq!(ad_drop.requests().len(), 0, "dropped path must not invoke file chooser");
    let drop_snap = h_drop.app.runtime().window(w_drop)?.app().grid.import_preview.compute_preview();
    let drop_sheets = h_drop.app.runtime().window(w_drop)?.app().grid.import_preview.xlsx_sheets.clone();
    assert_eq!(h_drop.app.runtime().window(w_drop)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);

    // 2. Native MenuAction (`ui.import.data.open`) invokes chooser ONCE and reaches the exact same preview.
    let (mut h_native, w_native, ad_native) = make_harness(true)?;
    let _ =
        h_native.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: w_native, command_id: String::from("ui.import.data.open") })?;
    assert_eq!(ad_native.requests().len(), 1);
    assert_eq!(ad_native.requests()[0].kind, NativeFileDialogKind::OpenFile);
    assert_eq!(ad_native.requests()[0].extensions, vec!["xlsx", "csv", "tsv"]);
    assert_eq!(h_native.app.runtime().window(w_native)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(h_native.app.runtime().window(w_native)?.app().grid.import_preview.compute_preview(), drop_snap);
    assert_eq!(h_native.app.runtime().window(w_native)?.app().grid.import_preview.xlsx_sheets, drop_sheets);

    // 3. In-window menu (`File > Import > Import Data`) invokes chooser ONCE and reaches the exact same preview.
    let (mut h_menu, w_menu, ad_menu) = make_harness(true)?;
    h_menu.open_menu_item("menu.file", Some("menu.file.import"), "menu.ui.import.data.open")?;
    assert_eq!(ad_menu.requests().len(), 1);
    assert_eq!(h_menu.app.runtime().window(w_menu)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(h_menu.app.runtime().window(w_menu)?.app().grid.import_preview.compute_preview(), drop_snap);

    // 4. Keyboard shortcut (`Cmd+I`) invokes chooser ONCE and reaches the exact same preview.
    let (mut h_key, w_key, ad_key) = make_harness(true)?;
    let cmd_mods = egui::Modifiers { command: true, mac_cmd: cfg!(target_os = "macos"), ctrl: !cfg!(target_os = "macos"), ..Default::default() };
    let _ = h_key.key_down(egui::Key::I, cmd_mods);
    assert_eq!(ad_key.requests().len(), 1);
    assert_eq!(h_key.app.runtime().window(w_key)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(h_key.app.runtime().window(w_key)?.app().grid.import_preview.compute_preview(), drop_snap);

    // 5. Command Palette (`Import Data`) invokes chooser ONCE and reaches the exact same preview.
    let (mut h_pal, w_pal, ad_pal) = make_harness(true)?;
    let _ = h_pal.key_down(egui::Key::K, cmd_mods);
    let _ = h_pal.step_events(vec![egui::Event::Text(String::from("Import Data"))]);
    let _ = h_pal.key_down(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(ad_pal.requests().len(), 1);
    assert_eq!(h_pal.app.runtime().window(w_pal)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(h_pal.app.runtime().window(w_pal)?.app().grid.import_preview.compute_preview(), drop_snap);

    // 6. Welcome Hub (`Import > Import Data`) invokes chooser ONCE and reaches the exact same preview.
    let (mut h_wel, w_wel, ad_wel) = make_harness(true)?;
    let _ = h_wel.click_widget("toolbar.home")?;
    let _ = h_wel.click_widget("welcome.mode.import")?;
    let _ = h_wel.click_widget("welcome.import.data")?;
    let _ = h_wel.click_widget("welcome.btn.import")?;
    assert_eq!(ad_wel.requests().len(), 1);
    assert_eq!(h_wel.app.runtime().window(w_wel)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    assert_eq!(h_wel.app.runtime().window(w_wel)?.app().grid.import_preview.compute_preview(), drop_snap);

    // 7 & 8. On the dropped-workbook preview: select worksheet 2 ("Titration"), skip 1 title row, confirm
    //        default Add to current project, commit, and verify .csv drop + cancel.
    verify_r10_38_preview_edit_commit_and_cancel(&mut h_drop, w_drop, cmd_mods, csv_path)
}

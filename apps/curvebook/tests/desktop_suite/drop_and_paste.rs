//! Desktop drag-and-drop, import-mode prompt, clipboard copy/paste, and path-policy isolation tests.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use curvebook::desktop_host::{
    DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId, NativeFileDialogAdapter, NativeFileDialogKind, NativeFileDialogRequest,
    OsClipboardAdapter, StubNativeFileDialogAdapter, execute_native_import_at_path_with_params,
};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook_doc::{Cell, CellCoord, DataSheet, ProjectDocument, SheetId};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{save_project_file, save_project_unpacked_dir, save_template_file};
use curvebook_platform::sync::RwLock;
use curvebook_testkit::wf_datasets::{ColumnFixture, column_three_group};
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::import_state::{SpreadsheetImportDestination, SpreadsheetImportRequest, SpreadsheetImportTrigger};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{ClipboardBundle, OsAdapterAvailability, OsAdapterStatus, StubPlatformClipboardAdapter, UiApp};
use eframe::egui;
use serde_json::json;

use crate::common::{
    NativeHarness, TempDirGuard, build_col_doc, build_xy_doc, cmd_modifiers, saved_occupied_runtime, write_prism_zip_fixture,
    write_pzfx_column_fixture, write_pzfx_xy_fixture, write_xlsx_fixture,
};

const BASE_SHEET_ID: &str = "base-assay";
const INCOMING_TITLE: &str = "Incoming Assay";

fn incoming_fixture() -> ColumnFixture {
    let mut fx = column_three_group();
    fx.title = INCOMING_TITLE;
    fx
}

fn write_interchange_set(dir: &Path) -> Result<(PathBuf, PathBuf, PathBuf), Box<dyn std::error::Error>> {
    let fx = incoming_fixture();
    let (container, pzfx, xlsx) = (dir.join("incoming.prism"), dir.join("incoming.pzfx"), dir.join("incoming.xlsx"));
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(fx.to_data_sheet("incoming-container")?)?;
    write_prism_zip_fixture(&container, INCOMING_TITLE, &doc, &[])?;
    write_pzfx_column_fixture(&pzfx, INCOMING_TITLE)?;

    let headers: Vec<String> = fx.group_titles.iter().map(|s| (*s).to_owned()).collect();
    let n_rows = fx.columns.iter().map(Vec::len).max().unwrap_or(0);
    let mut rows_owned: Vec<Vec<String>> = vec![headers];
    for r in 0..n_rows {
        rows_owned.push(fx.columns.iter().map(|c| c.get(r).map_or_else(String::new, ToString::to_string)).collect());
    }
    let row_refs: Vec<Vec<&str>> = rows_owned.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
    let slice_refs: Vec<&[&str]> = row_refs.iter().map(Vec::as_slice).collect();
    write_xlsx_fixture(&xlsx, &[(INCOMING_TITLE, &slice_refs)], None)?;
    Ok((container, pzfx, xlsx))
}

fn sheet_titles(rt: &DesktopHostRuntime, wid: DesktopWindowId) -> Result<Vec<String>, String> {
    Ok(rt.window(wid)?.app().document().data_sheets.iter().map(|s| s.title.clone()).collect())
}

fn assert_sheet_matches_fixture(sheet: &DataSheet, fx: &ColumnFixture) {
    for (c, col) in fx.columns.iter().enumerate() {
        for (r, &want) in col.iter().enumerate() {
            assert_eq!(sheet.cell(CellCoord::new(r, c, 0)).and_then(|cell| cell.active_number()), Some(want), "sheet `{}` r={r} c={c}", sheet.title);
        }
    }
}

#[derive(Debug)]
struct ScriptedOsClipboard {
    available: bool,
    fail_write: Option<&'static str>,
    fail_read: Option<&'static str>,
    read_queue: RwLock<VecDeque<Option<String>>>,
    written_bundles: RwLock<Vec<ClipboardBundle>>,
}

impl ScriptedOsClipboard {
    fn new(available: bool, fail_write: Option<&'static str>, fail_read: Option<&'static str>) -> Self {
        Self { available, fail_write, fail_read, read_queue: RwLock::new(VecDeque::new()), written_bundles: RwLock::new(Vec::new()) }
    }
    fn available() -> Self {
        Self::new(true, None, None)
    }
    fn set_external_text(&self, text: &str) {
        if let Ok(mut q) = self.read_queue.write() {
            q.push_back(Some(text.to_owned()));
        }
    }
    fn status(availability: OsAdapterAvailability, text: Option<String>) -> OsAdapterStatus {
        OsAdapterStatus { available: true, availability, backend: String::from("mock"), detail: String::from("ok"), text, job_id: None }
    }
}

impl OsClipboardAdapter for ScriptedOsClipboard {
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        if let Some(err) = self.fail_write {
            return Err(curvebook_ui_egui::UiOsError::Clipboard(err.to_owned()));
        }
        if !self.available {
            return Ok(OsAdapterStatus::unavailable("mock", "no clipboard daemon"));
        }
        if let Ok(mut q) = self.read_queue.write() {
            q.clear();
            q.push_back(Some(text.to_owned()));
        }
        Ok(Self::status(OsAdapterAvailability::Submitted, None))
    }
    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        if !self.available {
            return Ok(OsAdapterStatus::unavailable("mock", "no clipboard daemon"));
        }
        if let Ok(mut g) = self.written_bundles.write() {
            g.push(bundle.clone());
        }
        if let Ok(mut q) = self.read_queue.write() {
            q.clear();
        }
        Ok(Self::status(OsAdapterAvailability::Submitted, None))
    }
    fn read_text(&self) -> Result<OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        if let Some(err) = self.fail_read {
            return Err(curvebook_ui_egui::UiOsError::Clipboard(err.to_owned()));
        }
        if !self.available {
            return Ok(OsAdapterStatus::unavailable("mock", "no clipboard daemon"));
        }
        Ok(Self::status(OsAdapterAvailability::Read, self.read_queue.write().ok().and_then(|mut q| q.pop_front()).flatten()))
    }
}

#[derive(Debug)]
struct SharedClip(Arc<ScriptedOsClipboard>);
impl OsClipboardAdapter for SharedClip {
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        self.0.write_text(text)
    }
    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        self.0.write_bundle(bundle)
    }
    fn read_text(&self) -> Result<OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        self.0.read_text()
    }
}

#[test]
fn desktop_drag_and_drop_supports_all_project_and_table_formats_and_hover_overlay() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-dnd-all")?;
    let doc = build_xy_doc("dnd-xy", "Project Seed", &[(1.0, 10.0)])?;
    let (curvebook_path, template_path, prism_path, pzfx_path, xlsx_path, csv_path, tsv_path) = (
        tmp.child("sample.curvebook"),
        tmp.child("sample.cbtemplate"),
        tmp.child("legacy.prism"),
        tmp.child("legacy.pzfx"),
        tmp.child("multi.xlsx"),
        tmp.child("points.csv"),
        tmp.child("eu_points.tsv"),
    );
    save_project_file(&curvebook_path, &doc)?;
    save_template_file(&template_path, &doc)?;
    write_prism_zip_fixture(&prism_path, "Legacy Imported Project", &doc, &[])?;
    write_pzfx_xy_fixture(&pzfx_path, "PZFX Curve", false)?;
    write_xlsx_fixture(&xlsx_path, &[("WorkbookTabA", &[&["Dose", "Resp"], &["0.1", "12.5"]]), ("WorkbookTabB", &[&["Ctrl"], &["3.25"]])], None)?;
    fs::write(&csv_path, "Dose,Resp\n1,10\n")?;
    fs::write(&tsv_path, "Dose\tResp\n\"1.234,56\"\t\"2,50\"\n")?;

    for (idx, path) in [&curvebook_path, &template_path, &prism_path, &pzfx_path].into_iter().enumerate() {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        assert!(rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: path.clone() })?.handled);
        let win = rt.window(wid)?;
        assert!(!win.app().document().data_sheets.is_empty());
        assert_eq!(win.app().session().file_path().map(Path::to_path_buf), if idx == 0 { Some(curvebook_path.clone()) } else { None });
    }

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
        assert!(
            out.handled
                && out.command_id.as_deref() == Some("ui.import.data.open")
                && h.ui_app(w1)?.canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview
        );
        h.settle(2);
        let _ = h.click_widget("modal.ok")?;
    }
    assert_eq!(sheet_titles(h.app.runtime(), w1)?, vec!["WorkbookTabA", "WorkbookTabB", "points", "eu_points"]);

    let bad_path = tmp.child("notes.json");
    fs::write(&bad_path, "{}")?;
    let err = h.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w1, path: bad_path }).unwrap_err().to_string();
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

    let ds = h.ui_app(w1)?.document().data_sheet(&"col-1".into()).unwrap();
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(1.23)));
    assert_eq!(ds.cell(CellCoord::new(0, 1, 0)), Some(&Cell::number(1234.56)));
    assert_eq!(ds.cell(CellCoord::new(1, 0, 0)), Some(&Cell::number(4.56)));
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)), Some(&Cell::text("Line 1\nLine 2")));
    Ok(())
}

#[test]
fn host_clipboard_isolation_xlsx_selection_path_policy_and_multi_file_dnd() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { human_path_only: true, recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "d1", "kind": "Column", "rows": 2, "cols": 1 }))?;
    rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 }))?;
    let copy = rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?;
    assert_eq!(copy.command_result.as_ref().and_then(|v| v.pointer("/os_clipboard/available")), Some(&json!(false)));
    rt.window_mut(wid)?.app_mut().grid.select_single_for_sheet(&SheetId::from("d1"), CellCoord::new(0, 0, 0).into());
    assert!(rt.clipboard_text().is_some() && rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: wid, text_override: None })?.handled);

    let td = TempDirGuard::new("host-dnd-policy")?;
    let xlsx = td.child("multi.xlsx");
    write_xlsx_fixture(&xlsx, &[("First", &[&["A"], &["1"]]), ("Second", &[&["B"], &["42"]])], None)?;
    let mut rt2 = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let w2 = rt2.open_window(None, ViewportMetrics::default())?;
    execute_native_import_at_path_with_params(rt2.window_mut(w2)?, "table.importXlsx", &xlsx, false, &json!({ "sheets": ["Second"] }))?;
    assert_eq!((rt2.window(w2)?.app().document().data_sheets.len(), rt2.window(w2)?.app().document().data_sheets[0].title.as_str()), (1, "Second"));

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

    let (proj_path, extra_csv) = (td.child("dropped_study.curvebook"), td.child("extra_table.csv"));
    save_project_file(&proj_path, &build_col_doc("orig", "Original", &[("A", &[1.0])])?)?;
    fs::write(&extra_csv, "A,B\n1,2\n3,4\n")?;
    let mut rt_dnd =
        DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, in_window_menus: true, new_instance: true, ..DesktopHostConfig::default() });
    let d1 = rt_dnd.open_window(None, ViewportMetrics::default())?;
    rt_dnd.window_mut(d1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "dirty1", "kind": "Column" }))?;
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt_dnd, d1, None), egui::vec2(1024.0, 680.0));
    h.drop_files(&[&proj_path, &extra_csv]);
    let d2 = h.app.runtime().focused_window_id().ok_or("missing focused window")?;
    assert!(h.app.runtime().window_count() == 2 && d2 != d1 && h.ui_app(d2)?.canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview);
    let _ = h.click_widget("modal.ok")?;
    assert!(h.ui_app(d1)?.document().data_sheets.len() == 1 && h.ui_app(d2)?.document().data_sheets.len() == 2);

    h.drop_files(&[&td.child("missing_alpha.unknownext"), &td.child("missing_beta.unknownext")]);
    let banner = h.app.status_banner().ok_or("expected aggregated error banner")?;
    assert!(banner.contains("missing_alpha") && banner.contains("missing_beta"));
    Ok(())
}

#[test]
fn desktop_host_unified_request_menu_shortcut_palette_drop_parity() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-unified-parity")?;
    let (xlsx_path, csv_path) = (tmp.child("multi_assay.xlsx"), tmp.child("quick.csv"));
    write_xlsx_fixture(
        &xlsx_path,
        &[("Summary", &[&["Info"], &["1"]]), ("Titration", &[&["Plate Run 42"], &["Conc", "Lum"], &["0.1", "15.5"], &["1.0", "82.25"]])],
        None,
    )?;
    fs::write(&csv_path, "Ctrl,Treated\n5.5,11.25\n6.5,12.75\n")?;
    assert!(SpreadsheetImportRequest::choose_file(SpreadsheetImportTrigger::MenuOrCommand).needs_file());
    assert!(!SpreadsheetImportRequest::for_path(xlsx_path.to_string_lossy(), SpreadsheetImportTrigger::FileDrop).needs_file());

    let make_harness = |script_pick: bool| -> Result<(NativeHarness, DesktopWindowId, Arc<StubNativeFileDialogAdapter>), Box<dyn std::error::Error>> {
        let doc = build_col_doc("existing-col", "Existing Sheet", &[("Ctrl", &[10.0, 12.0])])?;
        let adapter = Arc::new(StubNativeFileDialogAdapter::new());
        if script_pick {
            adapter.push_response("ui.import.data.open", Some(xlsx_path.clone()));
        }
        let vp = ViewportMetrics::new(1280.0, 820.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: true, initial_viewport: vp, ..DesktopHostConfig::default() });
        rt.set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn NativeFileDialogAdapter>);
        let wid = rt.open_window_with_session(Session::from_document(doc), vp, false)?;
        let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, wid, None), egui::vec2(1280.0, 820.0));
        h.settle(2);
        Ok((h, wid, adapter))
    };

    let (mut h_drop, w_drop, ad_drop) = make_harness(false)?;
    let drop_out = h_drop.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w_drop, path: xlsx_path.clone() })?;
    assert!(drop_out.handled && drop_out.command_id.as_deref() == Some("ui.import.data.open") && ad_drop.requests().is_empty());
    let drop_snap = h_drop.ui_app(w_drop)?.grid.import.compute_preview();
    let drop_sheets = h_drop.ui_app(w_drop)?.grid.import.xlsx_sheets.clone();
    assert_eq!(h_drop.ui_app(w_drop)?.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);

    let cmd_mods = cmd_modifiers();
    for entry in 0..5 {
        let (mut h, w, ad) = make_harness(true)?;
        match entry {
            0 => {
                h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: w, command_id: String::from("ui.import.data.open") })?;
                assert_eq!(ad.requests()[0].kind, NativeFileDialogKind::OpenFile);
                assert_eq!(ad.requests()[0].extensions, vec!["xlsx", "csv", "tsv"]);
                assert_eq!(h.ui_app(w)?.grid.import.xlsx_sheets, drop_sheets);
            }
            1 => h.open_menu_item("menu.file", Some("menu.file.import"), "menu.ui.import.data.open")?,
            2 => {
                let cmd_shift_mods = egui::Modifiers { shift: true, ..cmd_mods };
                let _ = h.key_down(egui::Key::D, cmd_shift_mods);
            }
            3 => {
                let _ = h.key_down(egui::Key::K, cmd_mods);
                let _ = h.step_events(vec![egui::Event::Text(String::from("Import Data"))]);
                let _ = h.key_down(egui::Key::Enter, egui::Modifiers::NONE);
            }
            _ => {
                for wid in ["toolbar.home", "welcome.mode.import", "welcome.import.data", "welcome.btn.import"] {
                    let _ = h.click_widget(wid)?;
                }
            }
        }
        assert!(ad.requests().len() == 1 && h.ui_app(w)?.canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview);
        assert_eq!(h.ui_app(w)?.grid.import.compute_preview(), drop_snap);
    }

    h_drop.settle(2);
    let _ = h_drop.click_widget("import_preview.sheet.1")?;
    let _ = h_drop.click_widget("import_preview.input.skip_rows")?;
    let _ = h_drop.step_events(vec![
        egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: cmd_mods },
        egui::Event::Text(String::from("1")),
    ]);
    h_drop.settle(2);
    let live = h_drop.ui_app(w_drop)?.grid.import.compute_preview().table.ok_or("missing live table")?;
    assert_eq!(live.headers, vec!["Conc", "Lum"]);
    assert_eq!(live.rows, vec![vec!["0.1", "15.5"], vec!["1", "82.25"]]);
    assert_eq!(h_drop.ui_app(w_drop)?.grid.import.destination, SpreadsheetImportDestination::AddToCurrentProject);
    let _ = h_drop.click_widget("modal.ok")?;
    let titr = h_drop.ui_app(w_drop)?.document().data_sheets.iter().find(|s| s.title == "Titration").ok_or("missing Titration")?;
    assert_eq!((titr.cell(CellCoord::new(0, 0, 0)), titr.cell(CellCoord::new(1, 0, 0))), (Some(&Cell::number(15.5)), Some(&Cell::number(82.25))));

    h_drop.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w_drop, path: csv_path })?;
    h_drop.settle(2);
    assert_eq!(h_drop.ui_app(w_drop)?.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    let _ = h_drop.click_widget("modal.cancel")?;
    assert!(h_drop.ui_app(w_drop)?.canvas_dialogs.active_dialog == ActiveDialog::None && h_drop.ui_app(w_drop)?.document().data_sheets.len() == 2);
    Ok(())
}

#[test]
fn drop_interchange_prompts_cancel_merge_and_empty_window_behaviors() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-drop-prompt")?;
    let (container, pzfx, xlsx) = write_interchange_set(tmp.path())?;
    let base_title = column_three_group().title;

    // 1. Non-empty project prompts ImportProjectMode for .prism / .pzfx and ImportDataPreview for .xlsx.
    for (path, command_id) in [(&container, "table.importPrism"), (&pzfx, "table.importPzfx")] {
        let (mut rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
        let out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: path.clone() })?;
        assert!(
            out.handled
                && out.action == format!("file.dropped_confirm_import_mode:{command_id}")
                && out.opened_window_id.is_none()
                && rt.window_count() == 1
        );
        let win = rt.window(wid)?;
        assert!(matches!(
            &win.app().canvas_dialogs.active_dialog,
            ActiveDialog::ImportProjectMode { command_id: cmd, path: p, has_unsaved_changes: false } if cmd == command_id && *p == path.to_string_lossy()
        ));
        assert!(
            sheet_titles(&rt, wid)? == vec![base_title] && win.app().session().file_path() == Some(saved.as_path()) && !win.has_unsaved_changes()
        );
    }
    {
        let (mut rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
        let out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: xlsx.clone() })?;
        let win = rt.window(wid)?;
        assert!(
            out.handled
                && out.command_id.as_deref() == Some("ui.import.data.open")
                && rt.window_count() == 1
                && win.app().canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview
                && win.app().grid.import.destination == SpreadsheetImportDestination::AddToCurrentProject
                && win.app().session().file_path() == Some(saved.as_path())
                && !win.has_unsaved_changes()
        );
    }

    // 2. Drop .pzfx on dirty project -> Cancel preserves edits & undo stack.
    {
        let (mut rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
        rt.window_mut(wid)?.execute_and_journal("sheet.rename", json!({ "sheet_id": BASE_SHEET_ID, "title": "Edited Before Drop" }))?;
        let undo_before = rt.window(wid)?.app().session().undo_depth();
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&pzfx]);
        assert!(
            matches!(&h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::ImportProjectMode { command_id, has_unsaved_changes: true, .. } if command_id == "table.importPzfx")
        );
        let _ = h.click_widget("modal.cancel")?;
        let win = h.app.runtime().window(wid)?;
        assert!(
            matches!(win.app().canvas_dialogs.active_dialog, ActiveDialog::None)
                && sheet_titles(h.app.runtime(), wid)? == vec!["Edited Before Drop"]
                && (win.app().session().undo_depth(), win.app().session().file_path(), win.has_unsaved_changes())
                    == (undo_before, Some(saved.as_path()), true)
                && win.app().import_warnings.warnings.is_empty()
        );
        h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.undo") })?;
        assert_eq!(sheet_titles(h.app.runtime(), wid)?, vec![base_title]);
    }

    // 3. Drop .pzfx -> Merge adds imported sheet preserving existing data & file_path.
    {
        let (rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&pzfx]);
        let _ = h.click_widget("import_project_mode.merge")?;
        let win = h.app.runtime().window(wid)?;
        let doc = win.app().document();
        assert_sheet_matches_fixture(doc.data_sheet(&BASE_SHEET_ID.into()).ok_or("existing lost")?, &column_three_group());
        assert_sheet_matches_fixture(doc.data_sheets.iter().find(|s| s.title == INCOMING_TITLE).ok_or("incoming lost")?, &incoming_fixture());
        assert_eq!((win.app().session().file_path(), win.has_unsaved_changes(), h.app.runtime().window_count()), (Some(saved.as_path()), true, 1));
    }

    // 4. Drop onto empty window loads directly (.prism/.pzfx) or commits via preview (.xlsx).
    for path in [&container, &pzfx] {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 1.0))?;
        let out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: path.clone() })?;
        let win = rt.window(wid)?;
        let sheet = win.app().document().data_sheets.first().ok_or("missing sheet")?;
        assert!(
            out.action == "file.dropped_loaded_in_window"
                && rt.window_count() == 1
                && sheet.title == INCOMING_TITLE
                && win.app().session().file_path().is_none()
        );
        assert_sheet_matches_fixture(sheet, &incoming_fixture());
    }
    {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 1.0))?;
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&xlsx]);
        assert_eq!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
        let _ = h.click_widget("modal.ok")?;
        assert_eq!(sheet_titles(h.app.runtime(), wid)?, vec![INCOMING_TITLE]);
        assert!(h.ui_app(wid)?.session().file_path().is_none());
    }
    Ok(())
}

#[test]
fn drop_curvebook_onto_non_empty_project_prompts_replace_merge_or_new_window() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-drop-curvebook")?;
    let base_title = column_three_group().title;
    let mut other = ProjectDocument::default();
    other.add_data_sheet(incoming_fixture().to_data_sheet("other-assay")?)?;
    let other_path = tmp.child("other.curvebook");
    save_project_file(&other_path, &other)?;

    for (dirty, button, expect_wins, expect_titles) in [
        (false, "import_project_mode.merge", 1usize, vec![base_title, INCOMING_TITLE]),
        (false, "import_project_mode.replace", 1, vec![INCOMING_TITLE]),
        (true, "import_project_mode.new_window", 2, vec!["Dirty Base"]),
    ] {
        let (mut rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
        if dirty {
            rt.window_mut(wid)?.execute_and_journal("sheet.rename", json!({ "sheet_id": BASE_SHEET_ID, "title": "Dirty Base" }))?;
        }
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&other_path]);
        assert!(matches!(
            &h.ui_app(wid)?.canvas_dialogs.active_dialog,
            ActiveDialog::ImportProjectMode { command_id, has_unsaved_changes, .. } if command_id == "project.open" && *has_unsaved_changes == dirty
        ));
        let _ = h.click_widget(button)?;
        assert_eq!(
            (h.app.runtime().window_count(), sheet_titles(h.app.runtime(), wid)?),
            (expect_wins, expect_titles.iter().map(|s| (*s).to_owned()).collect())
        );
        if button == "import_project_mode.merge" {
            let win = h.app.runtime().window(wid)?;
            assert_eq!(win.app().session().file_path(), Some(saved.as_path()));
            assert_eq!(
                win.app().document().data_sheets[1].origin.as_ref().map(|o| (o.source_label.as_str(), o.source_format.as_str())),
                Some(("other.curvebook", "curvebook"))
            );
        } else if button == "import_project_mode.replace" {
            assert!(h.ui_app(wid)?.document().data_sheets.iter().all(|s| s.origin.is_none()));
        }
    }
    Ok(())
}

#[test]
fn import_with_open_modal_never_replaces_document_or_pending_prompt() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-import-modal-guard")?;
    let (first, second) = (tmp.child("first.pzfx"), tmp.child("second.pzfx"));
    write_pzfx_column_fixture(&first, "First PZFX")?;
    write_pzfx_column_fixture(&second, "Second PZFX")?;

    let (mut rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
    let adapter = Arc::new(StubNativeFileDialogAdapter::new());
    rt.set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn NativeFileDialogAdapter>);
    rt.window_mut(wid)?.execute_and_journal("sheet.rename", json!({ "sheet_id": BASE_SHEET_ID, "title": "Unsaved Work" }))?;
    assert_eq!(
        rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: first.clone() })?.action,
        "file.dropped_confirm_import_mode:table.importPzfx"
    );
    let first_str = first.to_string_lossy().into_owned();

    let intact = |rt: &DesktopHostRuntime| -> Result<bool, String> {
        let win = rt.window(wid)?;
        Ok(
            matches!(&win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportProjectMode { command_id, path, has_unsaved_changes: true } if command_id == "table.importPzfx" && *path == first_str)
                && sheet_titles(rt, wid)? == ["Unsaved Work"]
                && win.app().session().file_path() == Some(saved.as_path())
                && win.has_unsaved_changes(),
        )
    };
    assert!(intact(&rt)?);

    adapter.push_response("table.importPzfx", Some(second.clone()));
    adapter.push_response("project.open", Some(saved.clone()));
    for err in [
        rt.dispatch_native_file_command(wid, "table.importPzfx").unwrap_err(),
        rt.dispatch_native_file_command_with_params(wid, "project.open", &json!({ "path": second.to_string_lossy() })).unwrap_err(),
        rt.dispatch_native_file_command(wid, "project.open").unwrap_err(),
        rt.dispatch_native_file_command_with_params(wid, "project.open", &json!({ "path": saved.to_string_lossy() })).unwrap_err(),
    ] {
        assert!(err.to_string().contains("dialog is open") && adapter.requests().is_empty() && intact(&rt)? && rt.window_count() == 1);
    }

    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);
    let ctx = h.ctx.clone();
    h.app.trigger_menu_action(&ctx, "table.importPzfx");
    h.settle(2);
    assert!(h.app.status_banner().is_some_and(|s| s.contains("dialog is open")) && adapter.requests().is_empty() && intact(h.app.runtime())?);

    h.app.runtime_mut().dispatch_native_file_command_with_params(wid, "table.importPzfx", &json!({ "path": first_str, "merge": true }))?;
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::None) && h.ui_app(wid)?.document().data_sheets.len() == 2);
    Ok(())
}

#[test]
fn import_mode_offers_open_in_new_window_and_respects_new_instance() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-import-new-win")?;
    let (container_path, pzfx_path, _) = write_interchange_set(tmp.path())?;
    {
        let (mut rt, wid, saved) = saved_occupied_runtime(tmp.path(), false)?;
        rt.window_mut(wid)?.execute_and_journal("sheet.rename", json!({ "sheet_id": BASE_SHEET_ID, "title": "Unsaved Work" }))?;
        let undo_before = rt.window(wid)?.app().session().undo_depth();
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&pzfx_path]);
        let _ = h.click_widget("import_project_mode.new_window")?;
        h.settle(2);
        assert_eq!(h.app.runtime().window_count(), 2);
        let orig = h.app.runtime().window(wid)?;
        assert!(
            matches!(orig.app().canvas_dialogs.active_dialog, ActiveDialog::None)
                && sheet_titles(h.app.runtime(), wid)? == ["Unsaved Work"]
                && orig.app().session().file_path() == Some(saved.as_path())
                && orig.app().session().undo_depth() == undo_before
                && orig.has_unsaved_changes()
        );
        let new_wid = h.app.runtime().window_ids().into_iter().find(|&id| id != wid).expect("second window");
        assert_eq!(sheet_titles(h.app.runtime(), new_wid)?, vec![INCOMING_TITLE]);
    }
    {
        let (mut rt, wid, _) = saved_occupied_runtime(tmp.path(), true)?;
        let out_drop = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: container_path })?;
        let new_drop_id = out_drop.opened_window_id.expect("new window");
        assert!(out_drop.action == "file.dropped_opened_new_window" && rt.window_count() == 2 && sheet_titles(&rt, new_drop_id)? == [INCOMING_TITLE]);
        let out_open =
            rt.dispatch_native_file_command_with_params(wid, "project.open", &json!({ "path": pzfx_path.to_string_lossy() }))?.expect("open");
        assert!(out_open.action == "file.dropped_opened_new_window" && out_open.opened_window_id.is_some() && rt.window_count() == 3);
    }
    Ok(())
}

#[test]
fn file_drops_blocked_by_open_modals_and_mixed_multi_file_drop_safe() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-modal-drop")?;
    let (container_a, pzfx_b, _) = write_interchange_set(tmp.path())?;
    let extra_csv = tmp.child("extra.csv");
    fs::write(&extra_csv, "A,B\n1,2\n3,4\n")?;

    {
        let (mut rt, wid, _) = saved_occupied_runtime(tmp.path(), false)?;
        let rs_out = rt.window_mut(wid)?.execute_and_journal(
            "analysis.run",
            json!({ "source_sheet_id": BASE_SHEET_ID, "kind": "one_way_anova", "sheet_id": "rs-anova", "alpha": 0.05 }),
        )?;
        let rs_id = SheetId::new(rs_out.payload["sheet_id"].as_str().expect("rs id"));
        let doc_snap = rt.window(wid)?.app().document().clone();
        assert!(rt.window_mut(wid)?.app_mut().canvas_dialogs.open_edit_parameters(&doc_snap, &rs_id));
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&container_a]);
        assert!(
            matches!(&h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { result_sheet_id } if *result_sheet_id == rs_id)
        );
        assert!(
            h.ui_app(wid)?.canvas_dialogs.edit_params.draft.is_some()
                && h.app.status_banner().is_some_and(|s| s.to_ascii_lowercase().contains("dialog is open"))
        );
    }
    {
        let (rt, wid, _) = saved_occupied_runtime(tmp.path(), false)?;
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&container_a]);
        h.drop_files(&[&pzfx_b]);
        assert!(
            matches!(&h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::ImportProjectMode { command_id, path, .. } if command_id == "table.importPrism" && *path == container_a.to_string_lossy())
        );
    }
    {
        let (rt, wid, _) = saved_occupied_runtime(tmp.path(), false)?;
        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
        h.settle(2);
        h.drop_files(&[&container_a, &extra_csv]);
        let win = h.app.runtime().window(wid)?;
        assert!(
            matches!(&win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportProjectMode { command_id, has_unsaved_changes: false, .. } if command_id == "table.importPrism")
                && win.app().document().data_sheets.len() == 1
                && !win.has_unsaved_changes()
                && h.app.status_banner().is_some_and(|s| s.contains("extra.csv"))
        );
    }
    Ok(())
}

#[test]
fn plain_directory_drop_reports_unsupported_directory_instead_of_manifest_error() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-plain-dir")?;
    let plain_dir = dir.child("not-a-project");
    fs::create_dir_all(&plain_dir)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 2.0))?;
    let err = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: plain_dir }).expect_err("plain dir").to_string();
    assert!(err.contains("unsupported directory") && !err.contains("failed to open unpacked"));

    let unpacked_dir = dir.child("valid.curvebook.d");
    save_project_unpacked_dir(&build_col_doc("u1", "Unpacked", &[("A", &[1.0, 2.0])])?, &unpacked_dir)?;
    assert!(rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: unpacked_dir })?.handled);
    assert!(rt.window(wid)?.app().document().data_sheet(&SheetId::new("u1")).is_some());
    Ok(())
}

#[test]
fn clipboard_reads_os_first_blocks_bundle_into_table_and_surfaces_os_status() -> Result<(), Box<dyn std::error::Error>> {
    let vp = ViewportMetrics::new(1280.0, 800.0, 2.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window(None, vp)?;
    {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "cb-ds", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "cb-ds", "row": 0, "col": 0, "value": 10.0 }))?;
        win.app_mut().grid.select_single_for_sheet(&SheetId::new("cb-ds"), CellCoord::new(0, 0, 0).into());
    }

    let mock = ScriptedOsClipboard::available();
    mock.set_external_text("555.25");
    rt.set_clipboard_adapter(Box::new(mock));
    let copy_ok = rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?;
    assert_eq!(
        (copy_ok.action.as_str(), copy_ok.command_result.as_ref().and_then(|v| v.pointer("/os_clipboard/available"))),
        ("clipboard.copied_tsv", Some(&json!(true)))
    );

    let ext = ScriptedOsClipboard::available();
    ext.set_external_text("777.5");
    rt.set_clipboard_adapter(Box::new(ext));
    assert!(rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: wid, text_override: None })?.handled);
    assert_eq!(
        rt.window(wid)?
            .app()
            .document()
            .data_sheet(&SheetId::new("cb-ds"))
            .and_then(|ds| ds.cell(CellCoord::new(0, 0, 0)))
            .and_then(|c| c.active_number()),
        Some(777.5)
    );

    let gid = rt.window(wid)?.app().document().graph_sheets.first().ok_or("missing graph")?.id.clone();
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": gid.as_str() }))?;
    assert!(
        rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?.action == "clipboard.copied_bundle"
            && rt.clipboard_bundle().is_some()
            && rt.clipboard_text().is_none()
    );
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "cb-ds" }))?;
    let paste_bundle = rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: wid, text_override: None })?;
    assert!(!paste_bundle.handled && paste_bundle.action == "clipboard.paste_bundle_not_tabular");

    rt.set_clipboard_adapter(Box::new(ScriptedOsClipboard::new(false, None, None)));
    let copy_unavail = rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?;
    assert_eq!(
        (copy_unavail.action.as_str(), copy_unavail.command_result.as_ref().and_then(|v| v.pointer("/os_clipboard/available"))),
        ("clipboard.copied_tsv_os_unavailable", Some(&json!(false)))
    );
    assert!(rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: wid, text_override: None })?.handled);

    rt.set_clipboard_adapter(Box::new(ScriptedOsClipboard::new(true, Some("pbcopy exited 1"), Some("pbpaste exited 1"))));
    let copy_err = rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?;
    assert_eq!(
        (copy_err.action.as_str(), copy_err.command_result.as_ref().and_then(|v| v.pointer("/os_clipboard/error"))),
        ("clipboard.copied_tsv_os_failed", Some(&json!("pbcopy exited 1")))
    );
    // CB-1967: When a system clipboard exists (`available == true`) but reading fails, refuse to
    // substitute an older in-process CurveBook copy and surface the OS clipboard error.
    let paste_fb = rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: wid, text_override: None })?;
    assert!(
        !paste_fb.handled
            && paste_fb.action == "clipboard.paste_os_failed"
            && paste_fb.command_result.as_ref().and_then(|v| v.pointer("/os_clipboard/error")) == Some(&json!("pbpaste exited 1"))
    );

    let mut fresh_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let fresh_wid = fresh_rt.open_window(None, vp)?;
    fresh_rt
        .window_mut(fresh_wid)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "fresh-ds", "kind": "column", "cols": 1, "rows": 2 }))?;
    fresh_rt.set_clipboard_adapter(Box::new(ScriptedOsClipboard::new(true, None, Some("pbpaste exited 1"))));
    let paste_err = fresh_rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: fresh_wid, text_override: None })?;
    assert!(
        !paste_err.handled
            && paste_err.action == "clipboard.paste_os_failed"
            && paste_err.command_result.as_ref().and_then(|v| v.pointer("/os_clipboard/error")) == Some(&json!("pbpaste exited 1"))
    );
    Ok(())
}

#[test]
fn desktop_host_ordinary_copy_routes_figures_at_300_dpi_and_preserves_text_and_tables() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let clip = Arc::new(ScriptedOsClipboard::available());
    rt.set_clipboard_adapter(Box::new(SharedClip(Arc::clone(&clip))));
    let win_id = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 2.0))?;
    let (gid, rs_id) = {
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-slides", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "ds-slides", "row": 0, "col": 0, "value": 42.5 }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "ds-slides", "row": 1, "col": 0, "value": 48.0 }))?;
        let res = win.execute_and_journal("analysis.run", json!({
            "source_sheet_id": "ds-slides",
            "kind": { "DescriptiveStats": { "aggregation": "PerSubcolumn", "custom_upper_percentile": null, "run_normality_battery": false, "hypothetical_value": null } }
        }))?;
        let rs_id = res.payload["sheet_id"].as_str().ok_or("missing rs")?.to_owned();
        let gid = win.app().document().graph_sheets.first().ok_or("missing graph")?.id.clone();
        win.execute_and_journal("layout.create", json!({ "sheet_id": "ls-slides", "title": "Layout", "preset": "double_column" }))?;
        win.execute_and_journal("layout.addPanel", json!({ "sheet_id": "ls-slides", "kind": "graph", "graph_sheet_id": gid.as_str(), "bounds_pt": { "x": 12.0, "y": 12.0, "width": 180.0, "height": 140.0 } }))?;
        win.execute_and_journal("sheet.select", json!({ "sheet_id": gid.as_str() }))?;
        (gid, rs_id)
    };

    let graph_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("edit.copy") })?;
    let res = graph_out.command_result.as_ref().ok_or("missing res")?;
    assert!(
        graph_out.handled
            && graph_out.action == "clipboard.copied_bundle"
            && rt.clipboard_text().is_none()
            && (res["sheet_id"].as_str(), res["dpi"].as_u64(), res["omits_plain_text_svg"].as_bool()) == (Some(gid.as_str()), Some(300), Some(true))
    );

    rt.window_mut(win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": "ls-slides" }))?;
    let layout_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("edit.copy") })?;
    assert!(
        layout_out.handled
            && layout_out.action == "clipboard.copied_bundle"
            && layout_out.command_result.as_ref().and_then(|v| v["sheet_id"].as_str()) == Some("ls-slides")
    );

    rt.window_mut(win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": "ds-slides" }))?;
    rt.window_mut(win_id)?.app_mut().grid.select_single_for_sheet(&SheetId::new("ds-slides"), CellCoord::new(0, 0, 0).into());
    assert!(
        rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("edit.copy") })?.action == "clipboard.copied_tsv"
            && rt.clipboard_text().map(str::trim) == Some("42.5")
    );

    rt.window_mut(win_id)?.app_mut().inline_editor.active = true;
    rt.window_mut(win_id)?.app_mut().inline_editor.buffer = String::from("inline-snippet");
    assert!(
        rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("edit.copy") })?.action
            == "clipboard.copied_inline_text"
            && rt.clipboard_text() == Some("inline-snippet")
    );
    rt.window_mut(win_id)?.app_mut().inline_editor.active = false;

    rt.window_mut(win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": rs_id }))?;
    assert!(
        rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("edit.copy") })?.action == "clipboard.copied_tsv"
            && rt.clipboard_text().is_some_and(|t| !t.trim().is_empty() && !t.contains("<svg"))
    );

    rt.window_mut(win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": gid.as_str() }))?;
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, win_id, None));
    h.settle(1);
    let _ = h.key_down(egui::Key::C, egui::Modifiers { command: true, ..Default::default() });
    let bundles = clip.written_bundles.read().map_err(|_| "clip lock")?;
    assert_eq!(bundles.len(), 3);
    for b in bundles.iter() {
        assert!(
            b.dpi == 300
                && b.pdf_bytes.starts_with(b"%PDF-1.7")
                && b.tiff_bytes.as_deref().is_some_and(|t| t.starts_with(b"II*\0"))
                && b.emf_bytes.as_deref().is_some_and(|e| e.len() >= 88)
                && b.html.contains("<img src=\"data:image/png;base64,")
                && !b.html.contains("<svg ")
        );
    }
    Ok(())
}

#[test]
fn paste_intent_executes_cleanly_via_session() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();
    session.execute(
        "sheet.createData",
        json!({ "sheet_id": "ds-paste", "title": "Paste", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }),
    )?;
    let mut app = UiApp::from_session(session.clone());
    app.grid.tool.decimal_separator = ',';
    app.grid.tool.select_single(CellCoord::new(0, 0, 0).into());
    let intent = app.grid.tool.emit_paste_intent(&SheetId::new("ds-paste"), "1,5\t2,5*\n3,5\t4,5", false, true)?;
    assert!(
        intent.command_id == "table.paste"
            && intent.params.get("cells").is_none()
            && intent.params.get("parse_asterisk_exclusions").is_none()
            && intent.params["filter"]["parse_asterisk_exclusions"] == json!(true)
    );
    session.execute(&intent.command_id, intent.params)?;
    let ds = session.document().data_sheet(&SheetId::new("ds-paste")).ok_or("missing ds-paste")?;
    assert_eq!((ds.cell(CellCoord::new(0, 0, 0)), ds.cell(CellCoord::new(0, 1, 0))), (Some(&Cell::number(1.5)), Some(&Cell::excluded_number(2.5))));
    Ok(())
}

#[test]
fn desktop_paste_uses_top_left_of_multicell_selection_and_save_flushes_grid_edit_cb1819_cb1831() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let win_id = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 1.0))?;
    {
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-p", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false }))?;
        win.execute_and_journal("sheet.select", json!({ "sheet_id": "ds-p" }))?;
        let ds = win.app().document().data_sheet(&SheetId::new("ds-p")).ok_or("missing ds")?.clone();
        win.app_mut().grid.select_single_for_sheet(&SheetId::new("ds-p"), CellCoord::new(1, 1, 0).into());
        win.app_mut().grid.extend_shift_range(&ds, CellCoord::new(3, 2, 0).into());
    }
    let _ = rt.dispatch(DesktopHostEvent::ClipboardPaste { window_id: win_id, text_override: Some(String::from("55\t66")) })?;
    let ds = rt.window(win_id)?.app().document().data_sheet(&SheetId::new("ds-p")).ok_or("missing ds")?;
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)).and_then(|c| c.active_number()), Some(55.0));
    assert_eq!(ds.cell(CellCoord::new(1, 2, 0)).and_then(|c| c.active_number()), Some(66.0));
    assert_eq!(ds.cell(CellCoord::new(3, 2, 0)).and_then(|c| c.active_number()), None);

    // Open an uncommitted data-grid inline edit and trigger `project.save` -> must flush edit first (`CB-1831`).
    let mut native = CurveBookNativeApp::new(rt, win_id, None);
    {
        let win = native.runtime_mut().window_mut(win_id)?;
        win.app_mut().egui_views.column_grid.inline_edit = Some(curvebook_ui_egui::egui_shell::data_grid::GridInlineEditBuffer {
            sheet_id: SheetId::new("ds-p"),
            target: curvebook_ui_egui::egui_shell::data_grid::GridInlineEditTarget::Cell(CellCoord::new(0, 0, 0).into()),
            draft: String::from("777"),
            focused_once: true,
        });
    }
    let dialogs = Arc::new(StubNativeFileDialogAdapter::new());
    native.runtime_mut().set_file_dialog_adapter(dialogs.clone());
    let mut h = NativeHarness::new(native);
    h.settle(1);
    let _ = h.key_down(egui::Key::S, egui::Modifiers { command: true, ..Default::default() });
    let ds_after = h.ui_app(win_id)?.document().data_sheet(&SheetId::new("ds-p")).ok_or("missing ds")?;
    assert_eq!(ds_after.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(777.0));
    assert!(h.ui_app(win_id)?.egui_views.column_grid.inline_edit.is_none());
    assert!(!dialogs.requests().is_empty(), "Save must ask where to save the untitled project");
    Ok(())
}

#[test]
fn issue_647_reopen_prompt_open_in_new_window_opens_second_window() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-issue-647-reopen-new-win")?;
    let shared_path = dir.child("shared.curvebook");
    save_project_file(&shared_path, &build_col_doc("original", "Original", &[("A", &[1.0, 2.0])])?)?;

    let vp = ViewportMetrics::new(1120.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let w1 = rt.open_window(Some(shared_path.clone()), vp)?;
    rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "mine", "title": "Mine" }))?;
    assert!(rt.window(w1)?.has_unsaved_changes());

    // Modify the already-open project on disk, then reopen it to trigger the reopen prompt.
    save_project_file(&shared_path, &build_col_doc("theirs", "Theirs", &[("A", &[9.0, 10.0])])?)?;
    let prompt_out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: w1, path: shared_path.clone() })?;
    assert_eq!(prompt_out.action, "file.changed_confirm_import_mode:project.open");
    assert!(matches!(
        &rt.window(w1)?.app().canvas_dialogs.active_dialog,
        ActiveDialog::ImportProjectMode { command_id, has_unsaved_changes: true, .. } if command_id == "project.open"
    ));

    // Render the real modal in `CurveBookNativeApp` and click "Open in new window".
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), egui::vec2(1120.0, 720.0));
    h.settle(2);
    assert!(h.app.inspect_meta().find_by_widget_id("import_project_mode.new_window").is_some(), "reopen prompt must render Open in new window");
    let _ = h.click_widget("import_project_mode.new_window")?;
    h.settle(2);

    assert_eq!(
        h.app.runtime().window_count(),
        2,
        "clicking Open in new window in the reopen prompt must open a second window instead of only focusing the current window"
    );
    let active_id = h.app.runtime().focused_window_id().ok_or("missing focused window")?;
    assert_ne!(active_id, w1, "newly opened window must become active");
    assert!(
        h.ui_app(active_id)?.document().data_sheet(&SheetId::new("theirs")).is_some()
            && h.ui_app(active_id)?.document().data_sheet(&SheetId::new("mine")).is_none(),
        "new window must load the updated on-disk project"
    );
    assert!(
        h.ui_app(w1)?.document().data_sheet(&SheetId::new("mine")).is_some()
            && h.ui_app(w1)?.document().data_sheet(&SheetId::new("theirs")).is_none(),
        "original window must keep its unsaved edits untouched"
    );
    assert_eq!(h.ui_app(w1)?.canvas_dialogs.active_dialog, ActiveDialog::None, "reopen prompt must close on original window");
    Ok(())
}

#[test]
fn default_handler_tip_counts_import_prompt_answers_and_shows_in_the_live_window() -> Result<(), Box<dyn std::error::Error>> {
    const DONT_ASK: &str = "project.default_handler_tip_banner.dont_ask";
    let tmp = TempDirGuard::new("cb-default-handler-tip-prompt")?;
    let (_, pzfx, _) = write_interchange_set(tmp.path())?;
    let (rt, wid, _) = saved_occupied_runtime(tmp.path(), false)?;
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);

    // Answering the replace-or-merge prompt is an open like any other, whichever answer is given.
    for (answer, expected_count) in [("import_project_mode.merge", 1), ("import_project_mode.replace", 2)] {
        assert!(h.app.inspect_meta().find_by_widget_id(DONT_ASK).is_none(), "tip must stay hidden before open {expected_count}");
        h.drop_files(&[&pzfx]);
        let _ = h.click_widget(answer)?;
        h.settle(2);
        assert_eq!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::None);
        assert_eq!(h.ui_app(wid)?.egui_views.center_stage.external_scientific_open_count, expected_count, "after {answer}");
    }

    // The second open arms the tip on macOS and Windows only; arm it by hand elsewhere so the
    // rendered frame below is checked on every platform.
    let armed = h.ui_app(wid)?.egui_views.center_stage.external_default_handler_tip_armed;
    assert_eq!(armed, cfg!(any(target_os = "macos", target_os = "windows")));
    h.ui_app_mut(wid)?.egui_views.center_stage.external_default_handler_tip_armed = true;
    h.settle(2);

    let _ = h.click_widget(DONT_ASK)?;
    h.settle(2);
    assert_eq!(h.ui_app(wid)?.egui_views.center_stage.external_default_handler_tip_at_open, None);
    assert!(h.app.inspect_meta().find_by_widget_id(DONT_ASK).is_none(), "the tip must close once dismissed");
    Ok(())
}

#[test]
fn opening_a_file_in_the_same_window_keeps_default_handler_tip_state() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-default-handler-tip-open")?;
    let (container, pzfx, _) = write_interchange_set(tmp.path())?;
    let project = tmp.path().join("other.curvebook");
    save_project_file(&project, &build_col_doc("other", "Other", &[("A", &[1.0, 2.0])])?)?;

    // (saved count, saved threshold, file to open, count afterwards)
    for (count, tip_at, path, expected_count) in
        [(4, None, &project, 4), (4, Some(9), &project, 4), (1, Some(2), &pzfx, 2), (1, Some(2), &container, 2), (6, None, &pzfx, 7)]
    {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 1.0))?;
        {
            let cs = &mut rt.window_mut(wid)?.app_mut().egui_views.center_stage;
            cs.external_scientific_open_count = count;
            cs.external_default_handler_tip_at_open = tip_at;
        }
        let out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: path.clone() })?;
        assert_eq!(out.action, "file.dropped_loaded_in_window");
        let cs = &rt.window(wid)?.app().egui_views.center_stage;
        assert_eq!(
            (cs.external_scientific_open_count, cs.external_default_handler_tip_at_open),
            (expected_count, tip_at),
            "opening {} from count {count}",
            path.display()
        );
    }
    Ok(())
}

fn write_tiny_png_fixture(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = curvebook_render::png::encode_png(&curvebook_render::RasterImage {
        width_px: 8,
        height_px: 6,
        dpi: 96,
        rgba: [32, 110, 210, 255].repeat(8 * 6),
    })?;
    fs::write(path, bytes)?;
    Ok(())
}

fn seed_data_graph_layout_window(rt: &mut DesktopHostRuntime) -> Result<DesktopWindowId, Box<dyn std::error::Error>> {
    let wid = rt.open_window(None, ViewportMetrics::new(1120.0, 720.0, 1.0))?;
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "d-img", "title": "Drop Data", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false })),
        ("graph.create", json!({ "sheet_id": "g-img", "data_sheet_id": "d-img", "kind": "xy" })),
        ("layout.create", json!({ "sheet_id": "l-img", "title": "Drop Layout" })),
    ] {
        rt.window_mut(wid)?.execute_and_journal(cmd_id, params)?;
    }
    Ok(wid)
}

#[test]
fn desktop_drop_image_on_graph_sheet_inserts_image_and_supports_undo() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-dnd-img-graph")?;
    let png_path = tmp.child("panel.png");
    write_tiny_png_fixture(&png_path)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = seed_data_graph_layout_window(&mut rt)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "g-img" }))?;

    let out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: png_path })?;
    assert!(out.handled);
    assert_eq!(out.command_id.as_deref(), Some("graph.insertImage"));
    assert_eq!(out.action, "file.dropped_inserted_image:graph.insertImage");
    let graph = rt.window(wid)?.app().document().graph_sheet(&SheetId::new("g-img")).ok_or("missing g-img")?;
    assert!(
        graph.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })),
        "dropping a PNG onto an active GraphSheet must insert an EmbeddedImage annotation"
    );

    rt.window_mut(wid)?.execute_and_journal("edit.undo", json!({}))?;
    let graph_after_undo = rt.window(wid)?.app().document().graph_sheet(&SheetId::new("g-img")).ok_or("missing g-img")?;
    assert!(
        !graph_after_undo.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })),
        "undoing a dropped image must remove the EmbeddedImage annotation"
    );
    Ok(())
}

#[test]
fn desktop_drop_image_on_layout_sheet_inserts_image() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-dnd-img-layout")?;
    let png_path = tmp.child("FIGURE.PNG");
    write_tiny_png_fixture(&png_path)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = seed_data_graph_layout_window(&mut rt)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "l-img" }))?;

    let out = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: png_path })?;
    assert!(out.handled);
    assert_eq!(out.command_id.as_deref(), Some("layout.insertImage"));
    assert_eq!(out.action, "file.dropped_inserted_image:layout.insertImage");
    let layout = rt.window(wid)?.app().document().layout_sheet(&SheetId::new("l-img")).ok_or("missing l-img")?;
    assert!(
        layout.spec.items.iter().any(|it| matches!(it, curvebook_doc::LayoutItem::EmbeddedImage { .. })),
        "dropping an uppercase .PNG onto an active LayoutSheet must insert an EmbeddedImage item"
    );
    Ok(())
}

#[test]
fn desktop_drop_image_on_data_sheet_shows_clear_notice() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-dnd-img-data")?;
    let png_path = tmp.child("blot.png");
    write_tiny_png_fixture(&png_path)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = seed_data_graph_layout_window(&mut rt)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "d-img" }))?;

    let err = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: png_path.clone() }).unwrap_err().to_string();
    assert_eq!(err, "Switch to a Graph or Page Layout to drop an image.");

    // Also verify the native app surfaces the exact notice banner without touching the background GraphSheet.
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, wid, None), egui::vec2(1120.0, 720.0));
    h.settle(2);
    h.drop_files(&[png_path.as_path()]);
    let notice = h.app.window_notice(wid).ok_or("expected error notice after dropping image on DataSheet")?;
    assert_eq!(notice.message, "Switch to a Graph or Page Layout to drop an image.");
    let graph = h.ui_app(wid)?.document().graph_sheet(&SheetId::new("g-img")).ok_or("missing g-img")?;
    assert!(
        !graph.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })),
        "dropping an image on a DataSheet must not silently insert onto a background GraphSheet"
    );
    Ok(())
}

#[test]
fn desktop_drop_image_refuses_frozen_sheet_overlays_and_modals() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-dnd-img-refuse")?;
    let png_path = tmp.child("gel.png");
    write_tiny_png_fixture(&png_path)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = seed_data_graph_layout_window(&mut rt)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.freeze", json!({ "sheet_id": "d-img" }))?;
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "d-img" }))?;
    let frozen_err = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: png_path.clone() }).unwrap_err().to_string();
    assert_eq!(frozen_err, "Switch to a Graph or Page Layout to drop an image.");

    // Stage-hiding overlay (Gallery) and blocking modal (Preferences) must both refuse image drops on an active GraphSheet.
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "g-img" }))?;
    rt.window_mut(wid)?.app_mut().nav.gallery.open = true;
    let overlay_err = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: png_path.clone() }).unwrap_err().to_string();
    assert_eq!(overlay_err, "Switch to a Graph or Page Layout to drop an image.");
    rt.window_mut(wid)?.app_mut().nav.gallery.open = false;

    rt.window_mut(wid)?.app_mut().egui_views.app_modals.preferences_open = true;
    let modal_err = rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: png_path }).unwrap_err().to_string();
    assert!(modal_err.contains("dialog is open"), "expected modal block error, got: {modal_err}");
    rt.window_mut(wid)?.app_mut().egui_views.app_modals.preferences_open = false;

    let graph = rt.window(wid)?.app().document().graph_sheet(&SheetId::new("g-img")).ok_or("missing g-img")?;
    assert!(
        !graph.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })),
        "refused drops must leave GraphSheet annotations untouched"
    );
    Ok(())
}

/// `CB-2132`: in the real window an image dropped on a figure reaches both the canvas and the host.
/// It is inserted once, where it was dropped.
#[test]
fn desktop_window_inserts_a_dropped_image_once() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-dnd-img-once")?;
    let png_path = tmp.child("panel.png");
    write_tiny_png_fixture(&png_path)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, in_window_menus: true, ..DesktopHostConfig::default() });
    let wid = seed_data_graph_layout_window(&mut rt)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "g-img" }))?;
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, wid, None), egui::vec2(1120.0, 720.0));
    h.settle(3);
    for (pos, expected) in [(egui::pos2(560.0, 400.0), 1_usize), (egui::pos2(560.0, 2.0), 2)] {
        let _ = h.step_events(vec![egui::Event::PointerMoved(pos)]);
        h.drop_files(&[&png_path]);
        let graph = h.ui_app(wid)?.document().graph_sheet(&SheetId::new("g-img")).ok_or("missing g-img")?;
        let images = graph.spec.annotations.iter().filter(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })).count();
        assert_eq!(images, expected, "dropped at {pos:?}");
    }
    Ok(())
}

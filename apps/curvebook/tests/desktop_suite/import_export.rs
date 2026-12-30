//! Desktop import/export workflows, native file dialog routing, figure export modals, and batch CSV export.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use curvebook::desktop_host::{
    DesktopCommandRoute, DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId, NativeFileDialogAdapter, NativeFileDialogKind,
    StubNativeFileDialogAdapter, resolve_desktop_command_route,
};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ColumnDesignHint, ColumnTable, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphAnnotation,
    GraphKind, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, NonlinearFitSpec, ProjectDocument, RegressionOverlaySpec, ResultProvenance,
    ResultSheet, ResultStatus, SheetId, TableArchetype,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{open_project_file, save_project_file, save_template_bytes};
use curvebook_render::{RasterImage, png::encode_png};
use curvebook_ui_egui::StubPlatformClipboardAdapter;
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, CsvExportOptionsState, ExportFigureFormat, ExportFigureState, PptxSlideSizeChoice};
use curvebook_ui_egui::interaction::ViewportMetrics;
use eframe::egui::Vec2;
use serde_json::json;

use crate::common::{
    NativeHarness, TempDirGuard, build_col_doc, build_xy_doc, build_zip_entries, encode_base64, png_dimensions, spawn_runtime_with_adapter,
    write_prism_zip_fixture, write_pzfx_xy_fixture, write_xlsx_fixture,
};

fn build_anova_session() -> Result<Session, Box<dyn std::error::Error>> {
    let doc = build_col_doc(
        "anova-data",
        "Enzyme Activity",
        &[("Control", &[10.5, 11.2, 10.8, 11.5]), ("Low", &[14.1, 14.8, 13.9, 14.4]), ("High", &[19.2, 18.7, 19.6, 19.1])],
    )?;
    let mut session = Session::from_document(doc);
    session.execute("analysis.run", json!({ "source_sheet_id": "anova-data", "kind": "one_way_anova", "sheet_id": "rs-anova", "alpha": 0.05 }))?;
    session.execute("sheet.select", json!({ "sheet_id": "rs-anova" }))?;
    Ok(session)
}

fn build_rich_export_project() -> Result<ProjectDocument, Box<dyn std::error::Error>> {
    let mut doc = build_xy_doc("ds-xy", "Dose Response", &[(1.0, 10.0), (2.0, 22.0), (4.0, 48.0)])?;
    let mut ds_col = DataSheet::new("ds-col", "Column Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?))?;
    ds_col.set_cell(CellCoord::new(0, 0, 0), Cell::number(5.0))?;
    ds_col.set_cell(CellCoord::new(0, 1, 0), Cell::number(15.0))?;
    doc.add_data_sheet(ds_col)?;
    let ds_ref = doc.data_sheet(&"ds-xy".into()).ok_or("missing ds-xy")?;
    let mut graph = GraphSheet::new_uninitialized_for_data("gs-1", ds_ref)?;
    graph.initialized = true;
    graph.title = String::from("Response Graph");
    graph.spec.kind = GraphKind::Xy;
    doc.add_graph_sheet(graph)?;
    doc.add_layout_sheet(LayoutSheet::new("ls-1", "Summary Layout", LayoutSpec::default())?)?;
    let _ = doc.select_in_navigator(&"gs-1".into());
    Ok(doc)
}

fn open_rich_export_window(
    path_policy: Option<ExternalPathPolicy>,
) -> Result<(DesktopHostRuntime, DesktopWindowId, Arc<StubNativeFileDialogAdapter>), Box<dyn std::error::Error>> {
    let mut cfg = DesktopHostConfig {
        in_window_menus: true,
        locale_override: Some(String::from("en")),
        initial_viewport: ViewportMetrics::new(1280.0, 820.0, 1.0),
        ..DesktopHostConfig::default()
    };
    if let Some(p) = path_policy {
        cfg.path_policy = p;
    }
    let mut rt = DesktopHostRuntime::new(cfg);
    let adapter = Arc::new(StubNativeFileDialogAdapter::new());
    rt.set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn NativeFileDialogAdapter>);
    let mut sess = Session::from_document(build_rich_export_project()?);
    sess.execute("analysis.run", json!({ "source_sheet_id": "ds-xy", "kind": "linear_regression" }))?;
    let wid = rt.open_window_with_session(sess, ViewportMetrics::new(1280.0, 820.0, 1.0), false)?;
    Ok((rt, wid, adapter))
}

fn write_warning_zip_project(path: &Path, table_title: &str) -> Result<(), Box<dyn std::error::Error>> {
    let doc = build_xy_doc("zip-xy", table_title, &[(1.0, 11.0)])?;
    write_prism_zip_fixture(path, "Imported Archive", &doc, &[("analyses/skipped_anova.json", r#"{"kind":"unsupported"}"#)])
}

/// On builds with bundled export fonts (`R32.1`), clean figure exports produce no status banner.
/// On font-free dev/CI builds, `R32.1` records `missing_export_font` (and the resulting host,
/// runtime-dir, or cleanroom fallback notice) on figure exports; reject any error banner or
/// non-font warning.
fn export_banner_is_clean(banner: Option<&str>) -> bool {
    let Some(msg) = banner else {
        return true;
    };
    if !curvebook_text::EXPORT_FONTS.is_empty() {
        return false;
    }
    let Some((_, body)) = msg.split_once("warning(s): ") else {
        return false;
    };
    if !msg.starts_with(curvebook_ui_egui::FIGURE_EXPORT_WARNING_PREFIX) {
        return false;
    }
    let allowed = ["missing_export_font", "font_fallback_runtime_dir", "font_fallback_host_system", "font_fallback_cleanroom_outline"];
    let mut saw_missing = false;
    for part in body.split("; ") {
        if let Some((code, _)) = part.split_once(": ")
            && !code.is_empty()
            && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
        {
            if !allowed.contains(&code) {
                return false;
            }
            if code == "missing_export_font" {
                saw_missing = true;
            }
        }
    }
    saw_missing
}

#[test]
fn pzfx_and_archive_import_warnings_captured_in_ui_app_and_ui_inspect_including_dnd() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-import-warnings")?;
    let (pzfx_warn, archive_warn, pzfx_clean) = (tmp.child("warn.pzfx"), tmp.child("warn.prism"), tmp.child("clean.pzfx"));
    write_pzfx_xy_fixture(&pzfx_warn, "WarnPZFX", true)?;
    write_warning_zip_project(&archive_warn, "WarnArchive")?;
    write_pzfx_xy_fixture(&pzfx_clean, "CleanPZFX", false)?;

    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::new())?;
    adapter.push_response("table.importPzfx", Some(pzfx_warn.clone()));
    assert_eq!(rt.dispatch_native_file_command(wid, "table.importPzfx")?.expect("handled").action, "native_file_dialog.completed:table.importPzfx");

    let win = rt.window(wid)?;
    assert!(
        !win.app().import_warnings.warnings.is_empty()
            && win.app().import_warnings.command_id == "table.importPzfx"
            && win.app().import_warnings.source_label == "warn.pzfx"
            && matches!(win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings)
    );
    let snap = curvebook_ui_egui::inspect::inspect_ui_tree_for_metrics(win.app(), ViewportMetrics::new(1280.0, 800.0, 1.0), None, false);
    let iw = snap.import_warnings.as_ref().expect("ui.inspect import_warnings");
    assert!(iw.open && iw.command_id == "table.importPzfx" && iw.source_label == "warn.pzfx" && !iw.warnings.is_empty());

    // Clean import clears stale warnings.
    let (mut rt_clean, wid_clean, adapter_clean) = spawn_runtime_with_adapter(Session::new())?;
    adapter_clean.push_response("table.importPzfx", Some(pzfx_warn));
    let _ = rt_clean.dispatch_native_file_command(wid_clean, "table.importPzfx")?;
    assert!(!rt_clean.window(wid_clean)?.app().import_warnings.warnings.is_empty());
    let _ = rt_clean.dispatch_native_file_command_with_params(
        wid_clean,
        "table.importPzfx",
        &json!({ "path": pzfx_clean.to_string_lossy(), "merge": false }),
    )?;
    assert!(
        rt_clean.window(wid_clean)?.app().import_warnings.warnings.is_empty()
            && !matches!(rt_clean.window(wid_clean)?.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings)
    );

    // Drag-and-drop of .prism captures warnings.
    let (mut rt_dnd, wid_dnd, _) = spawn_runtime_with_adapter(Session::new())?;
    assert_eq!(rt_dnd.dispatch(DesktopHostEvent::FileDropped { window_id: wid_dnd, path: archive_warn })?.action, "file.dropped_loaded_in_window");
    let win_dnd = rt_dnd.window(wid_dnd)?;
    assert!(
        !win_dnd.app().import_warnings.warnings.is_empty()
            && win_dnd.app().import_warnings.command_id == "table.importPrism"
            && win_dnd.app().import_warnings.source_label == "warn.prism"
    );
    let dnd_snap = curvebook_ui_egui::inspect::inspect_ui_tree_for_metrics(win_dnd.app(), ViewportMetrics::new(1280.0, 800.0, 1.0), None, false);
    assert!(dnd_snap.import_warnings.as_ref().is_some_and(|w| !w.warnings.is_empty()));
    Ok(())
}

#[test]
fn tsv_auto_delimiter_and_methods_report_extensions_and_export_all_tables() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-exports")?;
    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(build_anova_session()?)?;

    let (table_tsv, results_tsv) = (tmp.child("enzyme.TSV"), tmp.child("anova_results.tsv"));
    adapter.push_response("table.exportCsv", Some(table_tsv.clone()));
    rt.dispatch_native_file_command_with_params(
        wid,
        "table.exportCsv",
        &json!({ "sheet_id": "anova-data", "delimiter": ",", "decimal_separator": "." }),
    )?;
    assert!(fs::read_to_string(&table_tsv)?.contains('\t'));

    adapter.push_response("analysis.exportCsv", Some(results_tsv.clone()));
    rt.dispatch_native_file_command_with_params(wid, "analysis.exportCsv", &json!({ "delimiter": ",", "decimal_separator": "," }))?;
    assert!(fs::read_to_string(&results_tsv)?.contains('\t'));
    let analysis_req = adapter.requests().into_iter().find(|r| r.command_id == "analysis.exportCsv").expect("analysis request");
    assert!(analysis_req.extensions.iter().any(|e| e == "csv") && analysis_req.extensions.iter().any(|e| e == "tsv"));

    let (md_path, txt_path, tex_path) = (tmp.child("report.md"), tmp.child("report.txt"), tmp.child("report.tex"));
    for p in [&md_path, &txt_path, &tex_path] {
        adapter.push_response("result.generateReport", Some(p.clone()));
        let _ = rt.dispatch_native_file_command(wid, "result.generateReport")?;
    }
    assert!(
        fs::read_to_string(&md_path)?.contains('#')
            && !fs::read_to_string(&txt_path)?.trim().is_empty()
            && fs::read_to_string(&tex_path)?.contains('\\')
    );

    for title in ["Dose / Response: A?", "Dose / Response: A?", "dose / response: a?"] {
        rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "title": title }))?;
    }
    let out_dir = tmp.child("all-tables-csv");
    adapter.push_response("ui.export.allTablesCsv", Some(out_dir.clone()));
    assert_eq!(
        rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "delimiter": ";", "decimal_separator": "," }))?
            .expect("out")
            .action,
        "native_file_dialog.completed:ui.export.allTablesCsv"
    );
    assert_eq!(
        adapter.requests().into_iter().find(|r| r.command_id == "ui.export.allTablesCsv").expect("folder req").kind,
        NativeFileDialogKind::PickFolder
    );
    for name in ["Enzyme Activity.csv", "Dose _ Response_ A.csv", "Dose _ Response_ A-2.csv", "dose _ response_ a-3.csv"] {
        assert!(out_dir.join(name).exists(), "missing {name}");
    }
    let enzyme_csv = fs::read_to_string(out_dir.join("Enzyme Activity.csv"))?;
    assert!(enzyme_csv.contains(';') && enzyme_csv.contains("10,5"));

    let out_tsv_dir = tmp.child("all-tables-tsv");
    adapter.push_response("ui.export.allTablesCsv", Some(out_tsv_dir.clone()));
    rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "delimiter": "\t", "decimal_separator": "." }))?;
    assert!(out_tsv_dir.join("Enzyme Activity.tsv").exists());
    Ok(())
}

#[test]
fn export_all_tables_existing_file_is_never_replaced_without_asking() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-export-existing")?;
    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(build_anova_session()?)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "title": "Second Table" }))?;
    let out_dir = tmp.child("exports");
    fs::create_dir_all(&out_dir)?;
    // The prompt names the resolved folder; compare against the canonical spelling (macOS `/var`).
    let out_dir = fs::canonicalize(&out_dir)?;
    let (kept, second) = (out_dir.join("Enzyme Activity.csv"), out_dir.join("Second Table.csv"));
    let kept_bytes: &[u8] = b"earlier export the user edited by hand\n\xEF\xBB\xBFnot,regenerated\n";
    fs::write(&kept, kept_bytes)?;
    let export_params = json!({ "delimiter": ",", "decimal_separator": "." });

    adapter.push_response("ui.export.allTablesCsv", Some(out_dir.clone()));
    let prompt = rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &export_params)?.expect("prompt");
    assert_eq!(
        (prompt.action.as_str(), prompt.command_result.as_ref().and_then(|r| r.get("existing_files"))),
        ("native_file_dialog.confirm_existing_files:ui.export.allTablesCsv", Some(&json!(["Enzyme Activity.csv"])))
    );
    assert!(
        matches!(&rt.window(wid)?.app().canvas_dialogs.active_dialog, ActiveDialog::ExportAllTablesExistingFiles { dir, existing_files } if *dir == out_dir.to_string_lossy() && existing_files == &vec![String::from("Enzyme Activity.csv")])
    );
    assert!(fs::read(&kept)? == kept_bytes && !second.exists());

    assert_eq!(
        rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "on_existing": "cancel" }))?.map(|o| o.action).as_deref(),
        Some("native_file_dialog.cancelled:ui.export.allTablesCsv")
    );
    assert!(rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "on_existing": "replace" })).is_err());
    assert!(fs::read(&kept)? == kept_bytes && !second.exists());

    adapter.push_response("ui.export.allTablesCsv", Some(out_dir.clone()));
    rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &export_params)?;
    assert!(rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "on_existing": "overwrite_all" })).is_err());
    assert_eq!(
        rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "on_existing": "keep_both" }))?.expect("keep").action,
        "native_file_dialog.completed:ui.export.allTablesCsv"
    );
    let copy = out_dir.join("Enzyme Activity-2.csv");
    assert!(fs::read(&kept)? == kept_bytes && fs::read_to_string(&copy)?.contains("10.5") && second.exists());

    let copy_bytes = fs::read(&copy)?;
    adapter.push_response("ui.export.allTablesCsv", Some(out_dir.clone()));
    let prompt2 = rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &export_params)?.expect("prompt2");
    assert_eq!(prompt2.command_result.as_ref().and_then(|r| r.get("existing_files")), Some(&json!(["Enzyme Activity.csv", "Second Table.csv"])));
    assert_eq!(
        rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "on_existing": "replace" }))?.expect("replace").action,
        "native_file_dialog.completed:ui.export.allTablesCsv"
    );
    assert!(fs::read(&kept)? == copy_bytes && fs::read(&copy)? == copy_bytes && !out_dir.join("Enzyme Activity-3.csv").exists());

    let fresh_dir = tmp.child("fresh");
    adapter.push_response("ui.export.allTablesCsv", Some(fresh_dir.clone()));
    assert_eq!(
        rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &export_params)?.expect("fresh").action,
        "native_file_dialog.completed:ui.export.allTablesCsv"
    );
    assert!(fresh_dir.join("Enzyme Activity.csv").exists() && fresh_dir.join("Second Table.csv").exists());
    Ok(())
}

#[test]
fn file_open_interchange_on_occupied_project_prompts_replace_or_merge() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-file-open-prompt")?;
    let (saved_project, other_project) = (tmp.child("existing.curvebook"), tmp.child("other.curvebook"));
    let (incoming_pzfx, incoming_archive, incoming_xlsx) = (tmp.child("incoming.pzfx"), tmp.child("incoming.prism"), tmp.child("incoming.xlsx"));
    write_pzfx_xy_fixture(&incoming_pzfx, "Opened PZFX", true)?;
    write_warning_zip_project(&incoming_archive, "Opened Archive")?;
    write_xlsx_fixture(&incoming_xlsx, &[("Opened XLSX", &[&["Dose", "Signal"], &["1", "12.5"], &["2", "24.5"]])], Some("ChartTab"))?;

    let base_doc = build_col_doc("base-1", "Base Sheet", &[("A", &[7.0])])?;
    save_project_file(&saved_project, &base_doc)?;
    save_project_file(&other_project, &build_col_doc("other-1", "Other CurveBook", &[("A", &[1.0])])?)?;

    for (open_cmd, path, import_cmd, expected_title) in [
        ("table.importPzfx", &incoming_pzfx, "table.importPzfx", "Opened PZFX"),
        ("project.open", &incoming_pzfx, "table.importPzfx", "Opened PZFX"),
        ("file.open", &incoming_archive, "table.importPrism", "Opened Archive"),
    ] {
        let mut session = Session::from_document(base_doc.clone());
        session.set_file_path(Some(saved_project.clone()), true);
        let (mut rt, wid, adapter) = spawn_runtime_with_adapter(session)?;
        adapter.push_response(open_cmd, Some(path.clone()));
        let out = rt.dispatch_native_file_command(wid, open_cmd)?.expect("handled");
        assert!(
            out.action == format!("native_file_dialog.confirm_import_mode:{import_cmd}") && out.opened_window_id.is_none() && rt.window_count() == 1
        );
        assert!(matches!(
            &rt.window(wid)?.app().canvas_dialogs.active_dialog,
            ActiveDialog::ImportProjectMode { command_id, path: p, has_unsaved_changes: false } if command_id == import_cmd && *p == path.to_string_lossy()
        ));
        let _ = rt.dispatch_native_file_command_with_params(wid, import_cmd, &json!({ "path": path.to_string_lossy(), "merge": true }))?;
        let win = rt.window(wid)?;
        let titles: Vec<&str> = win.app().document().data_sheets.iter().map(|s| s.title.as_str()).collect();
        assert!(titles.contains(&"Base Sheet") && titles.contains(&expected_title));
        assert!(win.app().session().file_path() == Some(saved_project.as_path()) && !win.app().import_warnings.warnings.is_empty());
    }

    // File > Open (.xlsx) on occupied project opens unified Import Data preview with inline warnings.
    {
        let mut session = Session::from_document(base_doc.clone());
        session.set_file_path(Some(saved_project.clone()), true);
        let (mut rt, wid, adapter) = spawn_runtime_with_adapter(session)?;
        adapter.push_response("project.open", Some(incoming_xlsx.clone()));
        let out = rt.dispatch_native_file_command(wid, "project.open")?.expect("handled");
        assert!(out.command_id.as_deref() == Some("ui.import.data.open") && out.opened_window_id.is_none() && rt.window_count() == 1);
        let win = rt.window(wid)?;
        assert!(
            win.app().canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview && !win.app().grid.import.compute_preview().warnings.is_empty()
        );
        rt.dispatch_native_file_command_with_params(wid, "table.importXlsx", &json!({ "path": incoming_xlsx.to_string_lossy(), "merge": true }))?;
        let win = rt.window(wid)?;
        let titles: Vec<&str> = win.app().document().data_sheets.iter().map(|s| s.title.as_str()).collect();
        assert!(
            titles.contains(&"Base Sheet") && titles.contains(&"Opened XLSX") && win.app().session().file_path() == Some(saved_project.as_path())
        );
        assert!(!win.app().import_warnings.warnings.is_empty());
    }

    // Dirty project + explicit path prompts in-window with has_unsaved_changes=true.
    {
        let mut dirty = Session::from_document(base_doc.clone());
        dirty.set_file_path(Some(saved_project.clone()), false);
        dirty.execute("sheet.rename", json!({ "sheet_id": "base-1", "title": "Dirty Base" }))?;
        let (mut rt, wid, _) = spawn_runtime_with_adapter(dirty)?;
        let out =
            rt.dispatch_native_file_command_with_params(wid, "project.open", &json!({ "path": incoming_pzfx.to_string_lossy() }))?.expect("prompted");
        assert!(out.action == "native_file_dialog.confirm_import_mode:table.importPzfx" && rt.window_count() == 1);
        assert!(matches!(
            &rt.window(wid)?.app().canvas_dialogs.active_dialog,
            ActiveDialog::ImportProjectMode { command_id, has_unsaved_changes: true, .. } if command_id == "table.importPzfx"
        ));
        rt.dispatch_native_file_command_with_params(wid, "table.importPzfx", &json!({ "path": incoming_pzfx.to_string_lossy(), "merge": false }))?;
        let win = rt.window(wid)?;
        assert_eq!(win.app().document().data_sheets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["Opened PZFX"]);
        assert_eq!(win.app().session().file_path(), None);
    }

    // Empty window opens .xlsx through unified preview; clean occupied window opens .curvebook directly.
    {
        let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::new())?;
        adapter.push_response("project.open", Some(incoming_xlsx));
        assert_eq!(rt.dispatch_native_file_command(wid, "project.open")?.expect("loaded").command_id.as_deref(), Some("ui.import.data.open"));
        let win = rt.window(wid)?;
        assert!(
            win.app().canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview
                && !win.app().grid.import.compute_preview().warnings.is_empty()
                && win.app().session().file_path().is_none()
        );
    }
    {
        let mut session = Session::from_document(base_doc);
        session.set_file_path(Some(saved_project), true);
        let (mut rt, wid, adapter) = spawn_runtime_with_adapter(session)?;
        adapter.push_response("project.open", Some(other_project.clone()));
        assert_eq!(rt.dispatch_native_file_command(wid, "project.open")?.expect("loaded").action, "file.dropped_loaded_in_window");
        let win = rt.window(wid)?;
        assert!(
            matches!(win.app().canvas_dialogs.active_dialog, ActiveDialog::None) && win.app().session().file_path() == Some(other_project.as_path())
        );
    }
    Ok(())
}

#[test]
fn csv_locale_default_and_command_palette_import_export_routing() -> Result<(), Box<dyn std::error::Error>> {
    let mut opts = CsvExportOptionsState::default();
    opts.reset_for_locale(',');
    assert_eq!((opts.delimiter, opts.decimal_separator), (';', ','));
    opts.reset_for_locale('.');
    assert_eq!((opts.delimiter, opts.decimal_separator), (',', '.'));

    let tmp = TempDirGuard::new("cb-palette-route")?;
    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(build_anova_session()?)?;
    let route_params = match resolve_desktop_command_route(rt.window(wid)?.app(), None, "result.generateReport")? {
        DesktopCommandRoute::EngineCommand { engine_command_id, params } => {
            assert!(engine_command_id == "result.generateReport" && params.get("format").is_none());
            params
        }
        other => return Err(format!("expected EngineCommand route, got {other:?}").into()),
    };
    let (tex_path, txt_path) = (tmp.child("palette_report.tex"), tmp.child("palette_report.txt"));
    adapter.push_response("result.generateReport", Some(tex_path.clone()));
    adapter.push_response("result.generateReport", Some(txt_path.clone()));
    for _ in 0..2 {
        rt.dispatch_native_file_command_with_params(wid, "result.generateReport", &route_params)?;
    }
    assert!(fs::read_to_string(&tex_path)?.contains('\\'));
    let txt = fs::read_to_string(&txt_path)?;
    assert!(!txt.trim().is_empty() && !txt.contains("\\section"));
    Ok(())
}

#[test]
fn native_file_picker_filters_use_extension_naming() -> Result<(), Box<dyn std::error::Error>> {
    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::new())?;
    for (locale, expected_pzfx, expected_archive) in
        [("en", ".pzfx files", ".prism files"), ("de", ".pzfx-Dateien", ".prism-Dateien"), ("ja", ".pzfx ファイル", ".prism ファイル")]
    {
        rt.window_mut(wid)?.app_mut().set_locale(locale);
        for cmd in ["table.importPzfx", "table.importPrism"] {
            adapter.push_response(cmd, None);
            let _ = rt.dispatch_native_file_command(wid, cmd)?;
        }
        let reqs = adapter.requests();
        let pzfx_req = reqs.iter().rev().find(|r| r.command_id == "table.importPzfx").expect("pzfx req");
        let arch_req = reqs.iter().rev().find(|r| r.command_id == "table.importPrism").expect("archive req");
        assert_eq!((pzfx_req.filter_label.as_str(), pzfx_req.extensions.as_slice()), (expected_pzfx, &[String::from("pzfx")][..]));
        assert_eq!((arch_req.filter_label.as_str(), arch_req.extensions.as_slice()), (expected_archive, &[String::from("prism")][..]));
    }
    rt.window_mut(wid)?.app_mut().set_locale("en");
    adapter.push_response("project.open", None);
    let _ = rt.dispatch_native_file_command(wid, "project.open")?;
    let open_req = adapter.requests().into_iter().rev().find(|r| r.command_id == "project.open").expect("open req");
    assert_eq!(open_req.filter_label, "CurveBook, .pzfx, .prism & Data files");
    assert!(open_req.extensions.iter().any(|e| e == "pzfx") && open_req.extensions.iter().any(|e| e.ends_with("ism")));
    Ok(())
}

fn write_promoted_archive_fixture(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let ttest_params = r#"{"content":{"experimentalDesign":"UNPAIRED_T_TEST","options":{"pValueTailType":"P_VALUE_TWO_TAILED"}}}"#;
    let col_meta = |title: &str, value_type: &str| format!(r#"{{"title":"{title}","replicates":[{{"valueType":"{value_type}"}}]}}"#);
    let (ds_a, ds_b, ds_only) = (col_meta("Control", "real"), col_meta("Treated", "real"), col_meta("Only", "real"));
    let (ds_fb_rt, ds_fb_v) = (col_meta("Metric", "string"), col_meta("Value", "string"));
    fs::write(
        path,
        build_zip_entries(&[
            (
                "document.json",
                r#"{"formatVersion":"1-6-0","title":"Desktop Promoted Archive","sheets":{"data":["d-groups","d-single"],"analyses":["an-ttest","an-stale","an-fallback"]},"sheetAttributesMap":{"d-groups":{"title":"Groups"},"d-single":{"title":"Single"},"an-ttest":{"title":"Agreeing T-Test"},"an-stale":{"title":"Stale T-Test"},"an-fallback":{"title":"Degenerate T-Test"}}}"#,
            ),
            (
                "data/sheets/d-groups/sheet.json",
                r#"{"uid":"d-groups","title":"Groups","table":{"uid":"t-groups","format":"column","dataFormat":"y_single","dataSets":["ds-a","ds-b"]}}"#,
            ),
            ("data/sets/ds-a.json", &ds_a),
            ("data/sets/ds-b.json", &ds_b),
            ("data/tables/t-groups/data.csv", "10,20\n12,22\n14,24\n"),
            (
                "data/sheets/d-single/sheet.json",
                r#"{"uid":"d-single","title":"Single","table":{"uid":"t-single","format":"column","dataFormat":"y_single","dataSets":["ds-only"]}}"#,
            ),
            ("data/sets/ds-only.json", &ds_only),
            ("data/tables/t-single/data.csv", "1\n2\n3\n"),
            (
                "analyses/an-ttest/sheet.json",
                r#"{"uid":"an-ttest","title":"Agreeing T-Test","analysisClass":"T_TESTS_AND_NONPARAMETRIC","inputSheets":[{"uid":"d-groups"}]}"#,
            ),
            ("analyses/an-ttest/parameters.json", ttest_params),
            (
                "analyses/an-ttest/results.json",
                r#"{"content":{"unpairedTTestModel":{"unpairedTTest":{"t":-6.123724356957945,"pValue":{"state":"P_VALUE_EQUAL","value":0.0036022326091}}}}}"#,
            ),
            (
                "analyses/an-stale/sheet.json",
                r#"{"uid":"an-stale","title":"Stale T-Test","analysisClass":"T_TESTS_AND_NONPARAMETRIC","inputSheets":[{"uid":"d-groups"}]}"#,
            ),
            ("analyses/an-stale/parameters.json", ttest_params),
            (
                "analyses/an-stale/results.json",
                r#"{"content":{"unpairedTTestModel":{"unpairedTTest":{"t":-6.123724356957945,"pValue":{"state":"P_VALUE_EQUAL","value":0.156}}}}}"#,
            ),
            (
                "analyses/an-fallback/sheet.json",
                r#"{"uid":"an-fallback","title":"Degenerate T-Test","analysisClass":"T_TESTS_AND_NONPARAMETRIC","inputSheets":[{"uid":"d-single"}],"preferredResultSheet":"rs-fb","resultSheets":[{"uid":"rs-fb","title":"Cached Fallback"}]}"#,
            ),
            ("analyses/an-fallback/parameters.json", ttest_params),
            ("analyses/an-fallback/result_sheets/rs-fb.json", r#"{"uid":"rs-fb","name":"Cached Fallback","dataSheet":"view-fb"}"#),
            (
                "data/sheets/view-fb/sheet.json",
                r#"{"uid":"view-fb","flags":["ANALYSIS_VIEW"],"table":{"uid":"t-view-fb","format":"view","dataFormat":"text","rowTitlesDataSet":"ds-fb-rt","dataSets":["ds-fb-v"]}}"#,
            ),
            ("data/sets/ds-fb-rt.json", &ds_fb_rt),
            ("data/sets/ds-fb-v.json", &ds_fb_v),
            ("data/tables/t-view-fb/data.csv", "P value,0.042\n"),
        ])?,
    )?;
    Ok(())
}

#[test]
fn desktop_host_open_promoted_archive_recomputes_live_surfaces_warnings_and_tracks_edits() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-desktop-promoted")?;
    let archive_path = tmp.child("promoted.prism");
    write_promoted_archive_fixture(&archive_path)?;

    let (mut rt, wid, _) = spawn_runtime_with_adapter(Session::new())?;
    assert_eq!(rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: archive_path.clone() })?.action, "file.dropped_loaded_in_window");
    {
        let win = rt.window(wid)?;
        let warnings = &win.app().import_warnings.warnings;
        assert!(matches!(win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings));
        assert!(
            warnings.iter().any(|w| w.kind == "RecomputedResultDisagreement" && w.message.contains("Stale T-Test") && w.message.contains("0.156"))
        );
        assert!(warnings.iter().any(|w| w.kind == "AnalysisRecomputeFallback" && w.message.contains("Degenerate T-Test")));
        let snap = curvebook_ui_egui::inspect::inspect_ui_tree_for_metrics(win.app(), ViewportMetrics::new(1280.0, 800.0, 1.0), None, false);
        let iw = snap.import_warnings.as_ref().expect("ui.inspect import_warnings");
        assert!(iw.open && iw.command_id == "table.importPrism" && iw.source_label == "promoted.prism");
        assert!(
            iw.warnings.iter().any(|w| w.kind == "RecomputedResultDisagreement") && iw.warnings.iter().any(|w| w.kind == "AnalysisRecomputeFallback")
        );
        let doc = win.app().document();
        assert_eq!(doc.result_sheet(&SheetId::new("an-ttest")).expect("an-ttest").status, ResultStatus::UpToDate);
        let stale = doc.result_sheet(&SheetId::new("an-stale")).expect("an-stale");
        assert_eq!((&stale.status, &stale.provenance), (&ResultStatus::UpToDate, &ResultProvenance::Computed));
        let fb = doc.result_sheet(&SheetId::new("an-fallback")).expect("an-fallback");
        assert!(fb.status == ResultStatus::Imported && matches!(fb.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && fb.tabs.len() == 1);
    }

    let p_before =
        rt.window(wid)?.app().document().result_sheet(&SheetId::new("an-ttest")).expect("an-ttest").lookup_scalar("PValue", None).expect("p");
    rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": "d-groups", "row": 0, "col": 0, "value": 19.0 }))?;
    let p_after =
        rt.window(wid)?.app().document().result_sheet(&SheetId::new("an-ttest")).expect("an-ttest").lookup_scalar("PValue", None).expect("p");
    assert!((p_after - p_before).abs() > 1e-3);

    let mut startup_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let startup_wid = startup_rt.open_window(Some(archive_path.clone()), ViewportMetrics::new(1280.0, 800.0, 1.0))?;
    let startup_win = startup_rt.window(startup_wid)?;
    assert!(matches!(startup_win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings));
    assert!(startup_win.app().import_warnings.warnings.iter().any(|w| w.kind == "RecomputedResultDisagreement"));
    assert!(startup_win.app().import_warnings.warnings.iter().any(|w| w.kind == "AnalysisRecomputeFallback"));
    assert_eq!(startup_win.app().document().result_sheet(&SheetId::new("an-ttest")).expect("an-ttest").status, ResultStatus::UpToDate);
    assert_eq!(startup_win.app().document().result_sheet(&SheetId::new("an-fallback")).expect("an-fallback").status, ResultStatus::Imported);

    let (cli_session, cli_warnings) = curvebook::desktop_host::open_document_from_files_with_warnings(&[archive_path])?;
    let mut main_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let main_wid = main_rt.open_window_with_session(cli_session, ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
    main_rt.record_startup_import_warnings(main_wid, &cli_warnings.expect("startup warnings"));
    let main_win = main_rt.window(main_wid)?;
    assert!(
        matches!(main_win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings)
            && main_win.app().import_warnings.warnings.iter().any(|w| w.kind == "RecomputedResultDisagreement")
            && main_win.app().import_warnings.warnings.iter().any(|w| w.kind == "AnalysisRecomputeFallback")
    );
    Ok(())
}

#[test]
fn native_archive_loader_warnings_surface_in_startup_and_os_open_banners() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-native-archive-warnings")?;

    // Build a project containing both:
    // 1. a PartsOfWhole Donut graph (rewritten on disk to legacy `Waffle10x10` to trigger an archive loader warning), and
    // 2. a legacy `MultipleRowTTests` result sheet using unsupported `Dunnett` multiplicity (to trigger engine normalization).
    let mut doc = ProjectDocument::new("Native Loader Warnings")?;
    let parts_ds = DataSheet::new("d-parts", "Parts", TableArchetype::PartsOfWhole(curvebook_doc::PartsOfWholeTable::new(1, 3)?))?;
    doc.add_data_sheet(parts_ds)?;
    let mut g_parts = curvebook_doc::GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    g_parts.series[0].gdo =
        curvebook_doc::GraphicalDataObject::PartsOfWhole { layout: curvebook_doc::PartsOfWholeLayout::Donut, show_center_total: true };
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-parts"),
        title: String::from("Parts Graph"),
        initialized: true,
        spec: g_parts,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })?;
    let mut mr_spec = curvebook_doc::MultipleRowTestsSpec::default();
    mr_spec.multiplicity.method = curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("r-mr", "d-parts", AnalysisKind::MultipleRowTTests(mr_spec))?)?)?;

    let crc32_ieee = |data: &[u8]| -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    };

    // Packed `.curvebook` with legacy `Waffle10x10` rewritten in document.json + updated manifest CRC.
    let packed_path = dir.child("legacy_packed.curvebook");
    let saved_bytes = curvebook_format::save_project_bytes(&doc)?;
    let orig_zip = curvebook_format::ZipArchive::from_bytes(&saved_bytes)?;
    let legacy_doc_text = std::str::from_utf8(orig_zip.get("document.json").expect("document.json"))?.replace("\"Donut\"", "\"Waffle10x10\"");
    let mut manifest: serde_json::Value = serde_json::from_str(orig_zip.get_utf8("manifest.json")?.expect("manifest.json"))?;
    manifest["document_crc32"] = json!(crc32_ieee(legacy_doc_text.as_bytes()));
    let mut zw = curvebook_format::ZipWriter::new();
    for (name, bytes) in orig_zip.iter() {
        if name != "manifest.json" && name != "document.json" {
            zw.add_file(name, bytes.to_vec())?;
        }
    }
    zw.add_file("manifest.json", serde_json::to_vec(&manifest)?)?;
    zw.add_file("document.json", legacy_doc_text.clone().into_bytes())?;
    fs::write(&packed_path, zw.finish()?)?;

    // Unpacked `.curvebook.d` with the same legacy `Waffle10x10` + engine normalization warning.
    let unpacked_path = dir.child("legacy_unpacked.curvebook.d");
    curvebook_format::save_project_unpacked_dir(&doc, &unpacked_path)?;
    let unpacked_doc_text = fs::read_to_string(unpacked_path.join("document.json"))?.replace("\"Donut\"", "\"Waffle10x10\"");
    let mut unpacked_manifest: serde_json::Value = serde_json::from_str(&fs::read_to_string(unpacked_path.join("manifest.json"))?)?;
    unpacked_manifest["document_crc32"] = json!(crc32_ieee(unpacked_doc_text.as_bytes()));
    fs::write(unpacked_path.join("document.json"), unpacked_doc_text)?;
    fs::write(unpacked_path.join("manifest.json"), serde_json::to_vec(&unpacked_manifest)?)?;

    for target in [&packed_path, &unpacked_path] {
        // 1. CLI / startup loader returns both archive loader and engine normalization warnings.
        let (_session, startup_warnings) = curvebook::desktop_host::open_document_from_files_with_warnings(std::slice::from_ref(target))?;
        let sw = startup_warnings.expect("native archive warnings must be returned at startup");
        assert_eq!(sw.command_id, Some("project.open"));
        assert!(
            sw.warnings.iter().any(|w| w.message.contains("Waffle10x10") && w.message.contains("Donut")),
            "missing archive loader warning for {}: {:?}",
            target.display(),
            sw.warnings
        );
        assert!(
            sw.warnings.iter().any(|w| w.message.contains("MultipleRowTTests") && w.message.contains("Dunnett")),
            "missing engine normalization warning for {}: {:?}",
            target.display(),
            sw.warnings
        );

        // 2. DesktopHostRuntime::open_window surfaces both warnings in the window's ImportWarnings dialog.
        let mut startup_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let startup_wid = startup_rt.open_window(Some(target.clone()), ViewportMetrics::new(1280.0, 800.0, 1.0))?;
        let startup_win = startup_rt.window(startup_wid)?;
        assert!(matches!(startup_win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings));
        assert!(
            startup_win.app().import_warnings.warnings.iter().any(|w| w.message.contains("Waffle10x10")),
            "startup banner missing loader warning for {}: {:?}",
            target.display(),
            startup_win.app().import_warnings.warnings
        );
        assert!(
            startup_win.app().import_warnings.warnings.iter().any(|w| w.message.contains("MultipleRowTTests")),
            "startup banner missing normalization warning for {}: {:?}",
            target.display(),
            startup_win.app().import_warnings.warnings
        );

        // 3. OS-open (`handle_os_open_file`) surfaces both warnings in the target window banner.
        let (mut os_rt, os_wid, _) = spawn_runtime_with_adapter(Session::new())?;
        let _ = os_rt.handle_os_open_file(os_wid, target.clone(), false)?;
        let os_win = os_rt.window(os_wid)?;
        assert!(matches!(os_win.app().canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings));
        assert!(
            os_win.app().import_warnings.warnings.iter().any(|w| w.message.contains("Waffle10x10")),
            "OS-open banner missing loader warning for {}: {:?}",
            target.display(),
            os_win.app().import_warnings.warnings
        );
        assert!(
            os_win.app().import_warnings.warnings.iter().any(|w| w.message.contains("MultipleRowTTests")),
            "OS-open banner missing normalization warning for {}: {:?}",
            target.display(),
            os_win.app().import_warnings.warnings
        );
    }
    Ok(())
}

#[test]
fn export_figure_modal_all_formats_write_files_and_preserve_options() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-export-modal")?;
    let (rt, w1, adapter) = open_rich_export_window(None)?;
    let paths: Vec<(&str, PathBuf, &[&str])> = vec![
        ("graph.exportPng", dir.child("modal-graph.png"), &["export.fmt.png", "export.journal_width", "export.journal_width.174mm"]),
        ("export.tiff", dir.child("modal-graph.tiff"), &["export.fmt.tiff", "export.fmt.tiff_lzw"]),
        ("graph.exportSvg", dir.child("modal-graph.svg"), &["export.fmt.svg"]),
        ("graph.exportPdf", dir.child("modal-graph.pdf"), &["export.fmt.pdf", "export.more_options_toggle", "export.cs.cmyk"]),
        ("graph.exportEmf", dir.child("modal-graph.emf"), &["export.more_options_toggle", "export.fmt.emf"]),
    ];
    for (cmd, p, _) in &paths {
        adapter.push_response(*cmd, Some(p.clone()));
    }

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), Vec2::new(1280.0, 820.0));
    h.settle(4);
    let mut expected_png_w = 0u32;
    for (idx, (_, _, clicks)) in paths.iter().enumerate() {
        h.ui_app_mut(w1)?.canvas_dialogs.open_export_figure(&"gs-1".into());
        h.settle(4);
        for wid in *clicks {
            let _ = h.click_widget(wid)?;
        }
        if idx == 0 {
            expected_png_w = h.ui_app(w1)?.canvas_dialogs.export_figure.width_px;
        }
        let _ = h.click_widget("modal.ok")?;
        assert!(
            export_banner_is_clean(h.app.status_banner()) && h.ui_app(w1)?.canvas_dialogs.active_dialog == ActiveDialog::None,
            "format idx {idx}: banner={:?}, dialog={:?}",
            h.app.status_banner(),
            h.ui_app(w1)?.canvas_dialogs.active_dialog
        );
    }

    let (actual_w, actual_h) = png_dimensions(&fs::read(&paths[0].1)?).ok_or("invalid PNG")?;
    assert!(actual_w == expected_png_w && actual_h > 0);
    let tiff_bytes = fs::read(&paths[1].1)?;
    assert!(tiff_bytes.starts_with(b"II*\0") || tiff_bytes.starts_with(b"MM\0*"));
    assert!(fs::read_to_string(&paths[2].1)?.contains("<svg"));
    assert!(fs::read(&paths[3].1)?.starts_with(b"%PDF-"));
    let emf_bytes = fs::read(&paths[4].1)?;
    assert!(emf_bytes.len() > 80 && emf_bytes.starts_with(&[1, 0, 0, 0]));

    let (custom_png, custom_rgb, custom_cmyk) = (dir.child("custom-777x444.png"), dir.child("custom-rgb.pdf"), dir.child("custom-cmyk.pdf"));
    for (cmd, p) in [("graph.exportPng", &custom_png), ("graph.exportPdf", &custom_rgb), ("graph.exportPdf", &custom_cmyk)] {
        adapter.push_response(cmd, Some(p.clone()));
    }
    h.app.runtime_mut().dispatch_native_file_command_with_params(
        w1,
        "graph.exportPng",
        &json!({ "sheet_id": "gs-1", "width_px": 777, "height_px": 444, "dpi": 150 }),
    )?;
    assert_eq!(png_dimensions(&fs::read(&custom_png)?), Some((777, 444)));
    for cs in ["srgb", "cmyk"] {
        h.app.runtime_mut().dispatch_native_file_command_with_params(
            w1,
            "graph.exportPdf",
            &json!({ "sheet_id": "gs-1", "color_space": cs, "compress_streams": false }),
        )?;
    }
    let rgb_text = String::from_utf8_lossy(&fs::read(&custom_rgb)?).into_owned();
    let cmyk_bytes = fs::read(&custom_cmyk)?;
    let cmyk_text = String::from_utf8_lossy(&cmyk_bytes);
    assert!(cmyk_bytes.starts_with(b"%PDF-") && rgb_text.contains(" rg\n") && cmyk_text.contains(" k\n") && !cmyk_text.contains(" rg\n"));
    let reqs = adapter.requests();
    assert!(reqs.len() == 8 && reqs.iter().all(|r| r.kind == NativeFileDialogKind::SaveFile));
    Ok(())
}

#[test]
fn in_window_menus_and_intents_route_to_native_dialogs_respecting_inline_payloads() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-menu-routing")?;
    let (rt, w1, adapter) = open_rich_export_window(None)?;
    let (out_tiff, out_csv, out_json, out_res_csv, out_report, out_tpl, in_csv, seed_png, layout_emf) = (
        dir.child("menu-out.tiff"),
        dir.child("menu-table.csv"),
        dir.child("menu-res.json"),
        dir.child("menu-res.csv"),
        dir.child("cmd-report.md"),
        dir.child("menu-template.cbtpl"),
        dir.child("in-data.csv"),
        dir.child("seed-img.png"),
        dir.child("layout.emf"),
    );
    fs::write(&in_csv, "X,Y\n1.0,2.0\n3.0,6.0\n")?;
    for (cmd, resp) in [
        ("graph.exportPng", Some(seed_png.clone())),
        ("export.tiff", Some(out_tiff.clone())),
        ("project.saveTemplate", Some(out_tpl.clone())),
        ("ui.import.data.open", Some(in_csv)),
        ("graph.insertImage", Some(seed_png.clone())),
        ("table.exportCsv", Some(out_csv.clone())),
        ("analysis.exportJson", Some(out_json.clone())),
        ("analysis.exportCsv", Some(out_res_csv.clone())),
        ("result.generateReport", Some(out_report.clone())),
        ("layout.exportEmf", Some(layout_emf.clone())),
        ("layout.insertImage", Some(seed_png.clone())),
        ("project.instantiateTemplate", Some(out_tpl.clone())),
        ("table.importPrism", None),
        ("table.importPzfx", None),
        ("ui.import.data.open", None),
    ] {
        adapter.push_response(cmd, resp);
    }

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), Vec2::new(1280.0, 820.0));
    h.settle(4);
    for fmt_wid in ["export.fmt.png", "export.fmt.tiff"] {
        h.open_menu_item("menu.file", Some("menu.file.export"), "menu.ui.export.figure.open")?;
        let _ = h.click_widget(fmt_wid)?;
        let _ = h.click_widget("modal.ok")?;
    }
    for (top, sub, item) in [
        ("menu.file", None, "menu.project.saveTemplate"),
        ("menu.file", Some("menu.file.import"), "menu.ui.import.data.open"),
        ("menu.insert", Some("menu.insert.object"), "menu.graph.insertImage"),
    ] {
        if item == "menu.graph.insertImage" {
            h.ui_app_mut(w1)?.execute_command("sheet.select", json!({ "sheet_id": "gs-1" }))?;
            h.settle(2);
        }
        h.open_menu_item(top, sub, item)?;
        if item == "menu.ui.import.data.open" {
            let _ = h.click_widget("modal.ok")?;
        }
    }
    assert!(
        seed_png.exists()
            && out_tiff.exists()
            && out_tpl.exists()
            && h.ui_app(w1)?.document().data_sheets.len() >= 3
            && export_banner_is_clean(h.app.status_banner())
    );

    for cmd_id in [
        "table.exportCsv",
        "analysis.exportJson",
        "analysis.exportCsv",
        "result.generateReport",
        "layout.exportEmf",
        "layout.insertImage",
        "project.instantiateTemplate",
        "table.importPrism",
        "table.importPzfx",
        "table.importXlsx",
    ] {
        let fid = h.app.runtime().focused_window_id().ok_or("missing focused window")?;
        if cmd_id == "layout.insertImage" {
            h.app.runtime_mut().window_mut(fid)?.app_mut().execute_command("sheet.select", json!({ "sheet_id": "ls-1" }))?;
        }
        assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(fid, cmd_id, &json!({}))?.is_some(), "`{cmd_id}` must be routed");
    }
    for expected in [&out_csv, &out_json, &out_res_csv, &out_report, &layout_emf] {
        assert!(expected.exists(), "expected `{}`", expected.display());
    }
    let reqs = adapter.requests();
    assert_eq!(reqs.len(), 15);
    for cmd in ["table.importPrism", "table.importPzfx", "ui.import.data.open"] {
        assert!(reqs.iter().any(|r| r.command_id == cmd && r.kind == NativeFileDialogKind::OpenFile));
    }

    let b64 = encode_base64(&save_template_bytes(&build_rich_export_project()?)?);
    let reqs_before = adapter.requests().len();
    let fid = h.app.runtime().focused_window_id().ok_or("missing focused window")?;
    assert!(h.app.runtime_mut().window_mut(fid)?.execute_and_journal("project.instantiateTemplate", json!({ "bytes_base64": b64 }))?.mutated);
    assert_eq!(adapter.requests().len(), reqs_before);
    Ok(())
}

#[test]
fn export_figure_stays_open_on_cancel_and_error_and_closes_on_ok() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-export-seam")?;
    let wd = dir.child("workdir");
    fs::create_dir_all(&wd)?;
    let (outside_emf, inside_emf) = (dir.child("outside.emf"), wd.join("inside.emf"));
    let (mut rt, w1, adapter) = open_rich_export_window(Some(ExternalPathPolicy::workdir(&wd)?))?;
    let previous_default = ExportFigureState { format: ExportFigureFormat::Svg, ..ExportFigureState::default() };
    rt.window_mut(w1)?.app_mut().set_saved_export_figure_default(Some(previous_default.clone()));
    let writes = Arc::new(AtomicUsize::new(0));
    let writes_for_hook = Arc::clone(&writes);
    rt.set_preferences_persist_hook(move |_| {
        writes_for_hook.fetch_add(1, Ordering::Relaxed);
    });
    for resp in [None, Some(outside_emf.clone()), Some(inside_emf.clone())] {
        adapter.push_response("graph.exportEmf", resp);
    }

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), Vec2::new(1280.0, 820.0));
    h.settle(4);
    h.ui_app_mut(w1)?.canvas_dialogs.open_export_figure(&"gs-1".into());
    h.settle(4);
    let _ = h.click_widget("export.more_options_toggle")?;
    let _ = h.click_widget("export.fmt.emf")?;
    let writes_before_export = writes.load(Ordering::Relaxed);

    // 1. Cancel keeps modal open & preserves EMF selection.
    let _ = h.click_widget("modal.ok")?;
    assert!(
        h.app.status_banner().is_none()
            && matches!(h.ui_app(w1)?.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. })
            && h.ui_app(w1)?.canvas_dialogs.export_figure.format == ExportFigureFormat::Emf
    );
    assert_eq!(h.ui_app(w1)?.saved_export_figure_default(), Some(&previous_default));
    assert_eq!(writes.load(Ordering::Relaxed), writes_before_export);
    // 2. Policy error surfaces banner, keeps modal open & preserves EMF selection.
    let _ = h.click_widget("modal.ok")?;
    assert!(
        h.app.status_banner().is_some()
            && !outside_emf.exists()
            && matches!(h.ui_app(w1)?.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. })
            && h.ui_app(w1)?.canvas_dialogs.export_figure.format == ExportFigureFormat::Emf
    );
    assert_eq!(h.ui_app(w1)?.saved_export_figure_default(), Some(&previous_default));
    assert_eq!(writes.load(Ordering::Relaxed), writes_before_export);

    // 3. Valid export writes the file and remembers EMF.
    let _ = h.click_widget("modal.ok")?;
    assert!(
        export_banner_is_clean(h.app.status_banner())
            && inside_emf.exists()
            && h.ui_app(w1)?.canvas_dialogs.active_dialog == ActiveDialog::None
            && h.ui_app(w1)?.saved_export_figure_default().is_some_and(|saved| saved.format == ExportFigureFormat::Emf)
    );
    assert_eq!(writes.load(Ordering::Relaxed), writes_before_export + 1);
    h.ui_app_mut(w1)?.canvas_dialogs.open_export_figure(&"gs-1".into());
    h.settle(4);
    assert_eq!(h.ui_app(w1)?.canvas_dialogs.export_figure.format, ExportFigureFormat::Emf);
    let _ = h.click_widget("export.fmt.emf")?;
    Ok(())
}

/// `CB-1151`: the PowerPoint and Word modals' Export button must reach the native Save dialog and
/// write the chosen file; a cancelled dialog keeps the modal open with its options.
#[test]
fn office_export_modals_save_through_native_dialog_and_stay_open_on_cancel() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-office-export")?;
    let (out_pptx, out_docx) = (dir.child("modal-deck.pptx"), dir.child("modal-report.docx"));
    let (rt, w1, adapter) = open_rich_export_window(None)?;
    for (cmd, resp) in [("export.pptx", None), ("export.pptx", Some(out_pptx.clone())), ("export.docx", Some(out_docx.clone()))] {
        adapter.push_response(cmd, resp);
    }

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), Vec2::new(1280.0, 820.0));
    h.settle(4);
    let doc = h.ui_app(w1)?.document().clone();
    assert!(h.ui_app_mut(w1)?.canvas_dialogs.open_export_pptx_for_doc(&doc, &[SheetId::new("gs-1")]));
    h.settle(4);
    let _ = h.click_widget("export_pptx.size.4x3")?;

    // 1. Cancelling the Save dialog writes nothing and keeps the modal open with its options.
    let _ = h.click_widget("modal.ok")?;
    assert!(
        !out_pptx.exists()
            && h.ui_app(w1)?.canvas_dialogs.active_dialog == ActiveDialog::ExportPptx
            && h.ui_app(w1)?.canvas_dialogs.export_pptx.slide_size == PptxSlideSizeChoice::Standard4x3,
        "dialog={:?}",
        h.ui_app(w1)?.canvas_dialogs.active_dialog
    );

    // 2. Choosing a path writes the deck and closes the modal.
    let _ = h.click_widget("modal.ok")?;
    assert!(
        export_banner_is_clean(h.app.status_banner()) && h.ui_app(w1)?.canvas_dialogs.active_dialog == ActiveDialog::None,
        "banner={:?}, dialog={:?}",
        h.app.status_banner(),
        h.ui_app(w1)?.canvas_dialogs.active_dialog
    );
    assert!(fs::read(&out_pptx)?.starts_with(b"PK\x03\x04"));

    // 3. The Word modal saves the same way.
    let doc = h.ui_app(w1)?.document().clone();
    assert!(h.ui_app_mut(w1)?.canvas_dialogs.open_export_docx_for_doc(&doc));
    h.settle(4);
    let _ = h.click_widget("modal.ok")?;
    assert!(h.ui_app(w1)?.canvas_dialogs.active_dialog == ActiveDialog::None, "dialog={:?}", h.ui_app(w1)?.canvas_dialogs.active_dialog);
    assert!(fs::read(&out_docx)?.starts_with(b"PK\x03\x04"));

    let reqs = adapter.requests();
    assert!(reqs.len() == 3 && reqs.iter().all(|r| r.kind == NativeFileDialogKind::SaveFile), "requests={reqs:?}");
    Ok(())
}

#[test]
fn desktop_native_figure_export_surfaces_pending_regression_warnings() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-export-warn")?;
    let mut doc = build_xy_doc("xy-1", "Dose Response", &[(0.1, 5.0), (1.0, 15.0), (10.0, 50.0), (100.0, 85.0), (1000.0, 95.0)])?;
    let ds = doc.data_sheet(&SheetId::new("xy-1")).expect("xy-1").clone();
    let mut res =
        ResultSheet::new(AnalysisSpec::new("rs-fit", "xy-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))))?)?;
    res.status = ResultStatus::Dirty;
    let pt = |x, y| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![pt(0.1, 5.0), pt(1000.0, 95.0)],
    });
    doc.add_result_sheet(res)?;
    let mut graph = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("rs-fit"),
        sample_segments: 32,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    doc.add_graph_sheet(graph)?;
    doc.active_sheet_id = Some(SheetId::new("g-1"));

    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::from_document(doc))?;
    let (out_svg, out_svg_2) = (tmp.child("dirty_fit.svg"), tmp.child("dirty_fit_toast.svg"));
    adapter.push_response("export.svg", Some(out_svg.clone()));
    let outcome = rt.dispatch_native_file_command(wid, "export.svg")?.expect("handled");
    assert!(outcome.action == "native_file_dialog.completed:export.svg" && out_svg.exists());
    let warnings = outcome.command_result.as_ref().and_then(|v| v.get("warnings")).and_then(serde_json::Value::as_array).expect("warnings");
    assert!(warnings.iter().any(|w| w.as_str().is_some_and(|s| s.contains("pending_regression_result"))));
    assert!(rt.window(wid)?.app().canvas_dialogs.figure_export_warning.as_deref().is_some_and(|s| s.contains("pending_regression_result")));
    assert!(rt.window(wid)?.app().canvas_dialogs.status_banner.is_none());

    adapter.push_response("export.svg", Some(out_svg_2.clone()));
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);
    let ctx = h.ctx.clone();
    h.app.trigger_menu_action(&ctx, "export.svg");
    h.settle(2);
    assert!(out_svg_2.exists() && h.app.status_banner().is_some_and(|s| s.contains("pending_regression_result")));
    assert!(
        h.ui_app(wid)?.canvas_dialogs.figure_export_warning.is_none()
            && h.app.inspect_meta().find_by_widget_id("status.figure_export_warning").is_none()
    );
    Ok(())
}

#[test]
fn all_tables_export_handles_unicode_long_titles_reserved_names_and_dir_conflict() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-all-tables-unicode")?;
    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::new())?;
    let long_title = "α".repeat(1500);
    for (idx, title) in ["Überblick", "überblick", "CON", "nul.csv", long_title.as_str()].into_iter().enumerate() {
        let sid = format!("t-{idx}");
        rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "sheet_id": sid, "title": title, "auto_graph": false }))?;
        rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": sid, "row": 0, "col": 0, "value": (idx + 1) as f64 }))?;
    }

    let out_dir = tmp.child("export-ok");
    adapter.push_response("ui.export.allTablesCsv", Some(out_dir.clone()));
    let out = rt
        .dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "delimiter": ",", "decimal_separator": "." }))?
        .expect("exported");
    let exported = out.command_result.as_ref().and_then(|v| v.get("exported_files")).and_then(serde_json::Value::as_array).expect("exported_files");
    assert!(out.action == "native_file_dialog.completed:ui.export.allTablesCsv" && exported.len() == 5);
    let mut seen_folded = std::collections::HashSet::new();
    for entry in exported {
        let path = PathBuf::from(entry.as_str().expect("path str"));
        let fname = path.file_name().unwrap().to_str().unwrap();
        assert!(path.is_file() && fname.len() < 255 && seen_folded.insert(fname.to_lowercase()));
    }
    assert!(out_dir.join("Überblick.csv").is_file() && out_dir.join("überblick-2.csv").is_file());
    assert!(out_dir.join("table_CON.csv").is_file() && out_dir.join("table_nul.csv.csv").is_file());

    let conflict_dir = tmp.child("export-dir-conflict");
    fs::create_dir_all(conflict_dir.join("überblick-2.csv"))?;
    let sentinel = conflict_dir.join("Überblick.csv");
    fs::write(&sentinel, b"DO_NOT_OVERWRITE")?;
    adapter.push_response("ui.export.allTablesCsv", Some(conflict_dir.clone()));
    assert_eq!(
        rt.dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "delimiter": ",", "decimal_separator": "." }))?
            .expect("prompt")
            .action,
        "native_file_dialog.confirm_existing_files:ui.export.allTablesCsv"
    );
    let replace_err = rt
        .dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "on_existing": "replace" }))
        .expect_err("dir collision")
        .to_string();
    assert!(replace_err.contains("directory") && fs::read(&sentinel)? == b"DO_NOT_OVERWRITE" && !conflict_dir.join("table_CON.csv").exists());

    rt.window_mut(wid)?.app_mut().nav.welcome.open = false;
    rt.window_mut(wid)?.app_mut().egui_views.launcher_open = false;
    adapter.push_response("ui.export.allTablesCsv", Some(conflict_dir));
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);
    let ctx = h.ctx.clone();
    h.app.trigger_menu_action(&ctx, "ui.export.allTablesCsv");
    h.settle(2);
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::ExportAllTablesExistingFiles { .. }));
    h.ui_app_mut(wid)?.canvas_dialogs.close_dialog();
    h.ui_app_mut(wid)?.canvas_dialogs.publish_notice(
        curvebook_ui_egui::NoticeSeverity::Error,
        replace_err,
        None,
        Some(curvebook_ui_egui::NoticeKey::Operation(String::from("ui.export.allTablesCsv"))),
    );
    h.settle(2);
    assert!(h.app.status_banner().is_some_and(|s| s.contains("directory")));
    Ok(())
}

#[test]
fn all_tables_export_keeps_nfc_and_nfd_titles_apart() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-nfc-nfd")?;
    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::new())?;
    for (idx, title) in ["Caf\u{e9}", "Cafe\u{301}"].into_iter().enumerate() {
        let sid = format!("t-{idx}");
        rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "sheet_id": sid, "title": title, "auto_graph": false }))?;
        rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": sid, "row": 0, "col": 0, "value": 1000.0 + idx as f64 }))?;
    }
    let out_dir = tmp.child("export-nfc-nfd");
    adapter.push_response("ui.export.allTablesCsv", Some(out_dir));
    let out = rt
        .dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "delimiter": ",", "decimal_separator": "." }))?
        .expect("exported");
    let exported: Vec<PathBuf> = out
        .command_result
        .as_ref()
        .and_then(|v| v.get("exported_files"))
        .and_then(serde_json::Value::as_array)
        .expect("files")
        .iter()
        .map(|v| PathBuf::from(v.as_str().expect("path")))
        .collect();
    assert!(exported.len() == 2 && exported[1].file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with("-2.csv")));
    let (first, second) = (fs::read_to_string(&exported[0])?, fs::read_to_string(&exported[1])?);
    assert!(first.contains("1000") && !first.contains("1001") && second.contains("1001"));
    Ok(())
}

#[test]
fn drawn_file_menu_routes_open_save_save_as_and_exports_through_adapter() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-drawn-file-dlg")?;
    let (cb_path, pzfx_path, zip_path, csv_path) =
        (tmp.child("sample.curvebook"), tmp.child("cohort.pzfx"), tmp.child("kinetics.prism"), tmp.child("extra.csv"));
    save_project_file(&cb_path, &build_col_doc("ds-cb", "Native Archive Sheet", &[("A", &[42.5])])?)?;
    write_pzfx_xy_fixture(&pzfx_path, "PZFX Imported Columns", false)?;
    let manifest = serde_json::to_string(
        &json!({ "title": "Archive Container Assay", "sheets": [{ "id": "sheet-kin", "title": "Archive Zip Kinetics", "kind": "XY", "subcolumn_mode": "Single", "csv_path": "data/kin.csv" }] }),
    )?;
    fs::write(&zip_path, build_zip_entries(&[("manifest.json", &manifest), ("data/kin.csv", "Time,Resp\n0,2.5\n5,8.5\n")])?)?;
    fs::write(&csv_path, "GroupA,GroupB\n10.25,20.75\n")?;

    let (save_path, save_as_path, svg_path, pdf_path, png_path) =
        (tmp.child("saved.curvebook"), tmp.child("saved-as.curvebook"), tmp.child("out.svg"), tmp.child("out.pdf"), tmp.child("out.png"));
    let adapter = Arc::new(StubNativeFileDialogAdapter::new());
    for (cmd, p) in [
        ("project.open", &cb_path),
        ("project.open", &pzfx_path),
        ("project.open", &zip_path),
        ("project.open", &csv_path),
        ("project.save", &save_path),
        ("file.save_as", &save_as_path),
        ("graph.exportSvg", &svg_path),
        ("graph.exportPdf", &pdf_path),
        ("graph.exportPng", &png_path),
    ] {
        adapter.push_response(cmd, Some(p.clone()));
    }
    let metrics = ViewportMetrics::new(1280.0, 820.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        initial_viewport: metrics,
        clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
        ..DesktopHostConfig::default()
    });
    rt.set_file_dialog_adapter(adapter.clone());
    let wid = rt.open_window(None, metrics)?;
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, wid, None), Vec2::new(1280.0, 820.0));
    h.settle(2);

    for (expected_title, expects_prompt, expects_preview) in [
        ("Native Archive Sheet", false, false),
        ("PZFX Imported Columns", true, false),
        ("Archive Zip Kinetics", true, false),
        ("extra", false, true),
    ] {
        h.open_menu_item("menu.file", None, "menu.project.open")?;
        let cur = h.app.runtime().focused_window_id().unwrap_or(wid);
        if expects_prompt {
            assert!(matches!(h.ui_app(cur)?.canvas_dialogs.active_dialog, ActiveDialog::ImportProjectMode { .. }));
            let _ = h.click_widget("import_project_mode.replace")?;
        } else if expects_preview {
            assert_eq!(h.ui_app(cur)?.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
            let _ = h.click_widget("modal.ok")?;
        }
        let cur = h.app.runtime().focused_window_id().unwrap_or(wid);
        assert!(h.ui_app(cur)?.document().data_sheets.iter().any(|ds| ds.title == expected_title));
    }

    let active_wid = h.app.runtime().focused_window_id().unwrap_or(wid);
    {
        let win = h.app.runtime_mut().window_mut(active_wid)?;
        let mut doc = win.app().document().clone();
        let mut graph = GraphSheet::new_uninitialized_for_data("g-export", doc.data_sheets.first().ok_or("missing data")?)?;
        graph.initialized = true;
        graph.title = String::from("Export Plot");
        graph.spec.kind = GraphKind::Column;
        doc.add_graph_sheet(graph)?;
        let _ = doc.select_in_navigator(&"g-export".into());
        let tmp_seed = tmp.child("seed-export.curvebook");
        save_project_file(&tmp_seed, &doc)?;
        win.execute_and_journal("project.open", json!({ "path": tmp_seed.to_string_lossy() }))?;
        win.app_mut().session_mut().set_file_path(None, false);
        win.app_mut().sync_views();
    }

    let reqs_before = adapter.requests().len();
    h.open_menu_item("menu.file", None, "menu.project.save")?;
    assert!(
        save_path.is_file()
            && h.ui_app(active_wid)?.session().file_path() == Some(Path::new(&save_path))
            && adapter.requests().len() == reqs_before + 1
    );
    h.open_menu_item("menu.file", None, "menu.project.save")?;
    assert_eq!(adapter.requests().len(), reqs_before + 1);
    h.open_menu_item("menu.file", None, "menu.file.save_as")?;
    assert!(
        save_as_path.is_file()
            && h.ui_app(active_wid)?.session().file_path() == Some(Path::new(&save_as_path))
            && !open_project_file(&save_as_path)?.data_sheets.is_empty()
    );

    for (fmt_wid, expected_path) in [("export.fmt.svg", &svg_path), ("export.fmt.pdf", &pdf_path), ("export.fmt.png", &png_path)] {
        h.open_menu_item("menu.file", Some("menu.file.export"), "menu.ui.export.figure.open")?;
        let _ = h.click_widget(fmt_wid)?;
        let _ = h.click_widget("modal.ok")?;
        assert!(expected_path.is_file());
    }
    assert!(
        fs::read_to_string(&svg_path)?.contains("<svg") && fs::read(&pdf_path)?.starts_with(b"%PDF") && fs::read(&png_path)?.starts_with(b"\x89PNG")
    );
    let recorded = adapter.requests();
    assert!(
        recorded.len() == 9
            && recorded[..4].iter().all(|r| r.kind == NativeFileDialogKind::OpenFile && r.extensions.iter().any(|e| e == "pzfx"))
            && (recorded[4].kind, recorded[5].command_id.as_str()) == (NativeFileDialogKind::SaveFile, "file.save_as")
            && recorded[6].extensions == ["svg"]
            && recorded[7].extensions == ["pdf"]
            && recorded[8].extensions == ["png"]
    );
    Ok(())
}

#[test]
fn native_rfd_image_picker_inserts_png_on_graph_and_layout() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-insert-img")?;
    let png_path = tmp.child("insert.png");
    fs::write(&png_path, encode_png(&RasterImage { width_px: 16, height_px: 8, dpi: 96, rgba: [40, 120, 220, 255].repeat(16 * 8) })?)?;

    let (mut rt, wid, adapter) = spawn_runtime_with_adapter(Session::new())?;
    adapter.push_response("graph.insertImage", Some(png_path.clone()));
    adapter.push_response("layout.insertImage", Some(png_path));
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "data-xy", "title": "Image Host Data", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false })),
        ("graph.create", json!({ "sheet_id": "g-img", "data_sheet_id": "data-xy", "kind": "xy" })),
        ("layout.create", json!({ "sheet_id": "lay-img", "title": "Img Layout" })),
        ("sheet.select", json!({ "sheet_id": "g-img" })),
    ] {
        rt.window_mut(wid)?.app_mut().execute_command(cmd_id, params)?;
    }
    assert!(rt.dispatch_native_file_command(wid, "graph.insertImage")?.ok_or("missing graph dialog")?.handled);
    rt.window_mut(wid)?.app_mut().execute_command("sheet.select", json!({ "sheet_id": "lay-img" }))?;
    assert!(rt.dispatch_native_file_command(wid, "layout.insertImage")?.ok_or("missing layout dialog")?.handled);

    let reqs = adapter.requests();
    assert!(
        reqs.len() == 2 && reqs.iter().all(|r| r.kind == NativeFileDialogKind::OpenFile && r.extensions == ["png", "jpg", "jpeg", "tif", "tiff"])
    );
    let doc = rt.window(wid)?.app().document();
    assert!(
        doc.graph_sheet(&SheetId::new("g-img"))
            .ok_or("missing g-img")?
            .spec
            .annotations
            .iter()
            .any(|a| matches!(a, GraphAnnotation::EmbeddedImage { .. }))
    );
    assert!(
        doc.layout_sheet(&SheetId::new("lay-img"))
            .ok_or("missing lay-img")?
            .spec
            .items
            .iter()
            .any(|it| matches!(it, LayoutItem::EmbeddedImage { .. }))
    );
    Ok(())
}

#[test]
fn embedded_v8_archive_import_migrates_formula_recomputes_and_roundtrips() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, ProjectDocument, TableArchetype, VariableColumn, VariableRole, VariableSource};
    use curvebook_format::ZipWriter;

    let tmp = TempDirGuard::new("cb013-v8-archive")?;
    let archive_path = tmp.child("embedded-v8.prism");
    let saved_path = tmp.child("migrated.curvebook");

    let mut mv = MultipleVariablesTable::new(0, 1)?;
    mv.variables.push(VariableColumn {
        title: String::from("A"),
        role: VariableRole::Continuous,
        role_inferred: false,
        source: VariableSource::Entered,
        cells: vec![Cell::number(10.0)].into(),
        display_decimals: None,
        level_order: Default::default(),
    });
    mv.variables.push(VariableColumn {
        title: String::from("B"),
        role: VariableRole::Calculated,
        role_inferred: false,
        source: VariableSource::Calculated { formula: String::from("log(A) + int(-1.5)") },
        cells: vec![Cell::number(0.0)].into(),
        display_decimals: None,
        level_order: Default::default(),
    });
    let mut doc = ProjectDocument::new("Embedded V8 Calc")?;
    doc.add_data_sheet(DataSheet::new("mv-v8", "MV V8", TableArchetype::MultipleVariables(mv))?)?;
    let mut doc_json = serde_json::to_value(&doc)?;
    doc_json["schema_version"] = json!(8);
    let doc_bytes = serde_json::to_vec(&doc_json)?;
    let mut writer = ZipWriter::new();
    writer.add_file("document.json", doc_bytes)?;
    fs::write(&archive_path, writer.finish()?)?;

    let (mut rt, wid, _) = spawn_runtime_with_adapter(Session::new())?;
    {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("table.importPrism", json!({ "path": archive_path.to_string_lossy() }))?;
        win.execute_and_journal("project.recalculate", json!({}))?;
        let expected_val = 10.0_f64.ln() + (-1.5_f64).floor();
        let TableArchetype::MultipleVariables(imported_mv) = &win.app().document().data_sheets[0].archetype else {
            return Err("expected MultipleVariables".into());
        };
        assert_eq!(imported_mv.variables[1].source, VariableSource::Calculated { formula: String::from("ln(A) + floor(-1.5)") });
        let actual_val = imported_mv.variables[1].cells[0].active_number().ok_or("missing recomputed value")?;
        assert!((actual_val - expected_val).abs() < 1e-12, "expected {expected_val}, got {actual_val}");

        win.execute_and_journal("project.save", json!({ "path": saved_path.to_string_lossy() }))?;
        win.execute_and_journal("project.new", json!({}))?;
        win.execute_and_journal("project.open", json!({ "path": saved_path.to_string_lossy() }))?;
        let TableArchetype::MultipleVariables(reopened_mv) = &win.app().document().data_sheets[0].archetype else {
            return Err("expected MultipleVariables after reopen".into());
        };
        assert_eq!(reopened_mv.variables[1].source, VariableSource::Calculated { formula: String::from("ln(A) + floor(-1.5)") });
        let reopened_val = reopened_mv.variables[1].cells[0].active_number().ok_or("missing reopened value")?;
        assert!((reopened_val - expected_val).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn native_export_rejects_missing_or_incompatible_explicit_sheet_id_before_dialog() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb046-export-sheet-hint")?;
    let (mut rt, wid, adapter) = open_rich_export_window(None)?;
    let fallback_svg = dir.child("fallback.svg");
    let empty_hint_svg = dir.child("empty-hint.svg");
    let unexpected_out = dir.child("should-not-write.svg");

    // Seed an unused response: missing/incompatible explicit IDs must fail BEFORE adapter.pick runs.
    adapter.push_response("graph.exportSvg", Some(unexpected_out.clone()));

    let err_missing = rt
        .dispatch_native_file_command_with_params(wid, "graph.exportSvg", &json!({ "sheet_id": "missing-graph" }))
        .expect_err("explicit missing sheet_id must return an error")
        .to_string();
    assert!(err_missing.contains("missing-graph") && err_missing.contains("not found"), "unexpected error: {err_missing}");
    assert!(adapter.requests().is_empty(), "file picker must not open on missing sheet_id");
    assert!(!unexpected_out.exists(), "must not write output on error");

    let err_wrong_type = rt
        .dispatch_native_file_command_with_params(wid, "graph.exportSvg", &json!({ "sheet_id": "ds-rich" }))
        .expect_err("explicit data-sheet id on graph.exportSvg must fail instead of falling back")
        .to_string();
    assert!(err_wrong_type.contains("ds-rich"), "unexpected error: {err_wrong_type}");
    assert!(adapter.requests().is_empty(), "file picker must not open on wrong-type sheet_id");
    assert!(!unexpected_out.exists());

    let err_result_wrong_type = rt
        .dispatch_native_file_command_with_params(wid, "result.generateReport", &json!({ "result_sheet_id": "g-rich" }))
        .expect_err("explicit graph id on result.generateReport must fail instead of falling back")
        .to_string();
    assert!(err_result_wrong_type.contains("g-rich"), "unexpected error: {err_result_wrong_type}");
    assert!(adapter.requests().is_empty(), "file picker must not open on wrong-type result_sheet_id");

    // Confirm omitted and empty hints still fall back cleanly on export.svg.
    adapter.push_response("export.svg", Some(fallback_svg.clone()));
    let omitted_res = rt.dispatch_native_file_command_with_params(wid, "export.svg", &json!({}))?;
    assert!(omitted_res.is_some() && fallback_svg.exists(), "omitted sheet_id should fall back");

    // Empty hint on export.svg should also fall back to active/first renderable sheet.
    adapter.push_response("export.svg", Some(empty_hint_svg.clone()));
    let empty_res = rt.dispatch_native_file_command_with_params(wid, "export.svg", &json!({ "sheet_id": "" }))?;
    assert!(empty_res.is_some() && empty_hint_svg.exists(), "empty sheet_id should fall back");
    Ok(())
}

#[test]
fn desktop_write_guard_focuses_existing_window_and_prompts_on_external_or_readonly_conflict() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::egui_shell::app_modals::WriteConflictKind;

    let tmp = TempDirGuard::new("desktop-write-guard")?;
    let project_path = tmp.child("shared.curvebook");
    let tpl_path = tmp.child("template.cbtemplate");

    let (mut rt, w1, adapter) = spawn_runtime_with_adapter(Session::new())?;
    rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "rows": 2, "cols": 1 }))?;
    rt.window_mut(w1)?.execute_and_journal(
        "table.setCells",
        json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }] }),
    )?;
    adapter.push_response("project.save", Some(project_path.clone()));
    let saved = rt.dispatch_native_file_command(w1, "project.save")?.ok_or("missing save outcome")?;
    assert!(saved.action.starts_with("native_file_dialog.completed:"));
    assert!(!rt.window(w1)?.has_unsaved_changes());

    // 1. Opening the same path again focuses window 1 instead of creating a duplicate window (CB-179).
    let reopened_id = rt.open_window(Some(project_path.clone()), ViewportMetrics::new(1280.0, 800.0, 1.0))?;
    assert_eq!(reopened_id, w1, "opening an already-open project path must focus the existing window");
    assert_eq!(rt.focused_window_id(), Some(w1));

    // 2. External process modifies shared.curvebook on disk.
    let mut external = Session::new();
    external.execute("project.open", json!({ "path": project_path.to_string_lossy() }))?;
    external.execute("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 1, "col": 0, "value": 222.0 }] }))?;
    external.execute("project.save", json!({ "path": project_path.to_string_lossy() }))?;
    let external_bytes = fs::read(&project_path)?;

    // Window 1 edits and tries to save -> surfaces ExternalModification write-conflict prompt without clobbering disk.
    rt.window_mut(w1)?.execute_and_journal("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 111.0 }] }))?;
    assert!(rt.window(w1)?.has_unsaved_changes());
    let conflict_out = rt.dispatch_native_file_command(w1, "project.save")?.ok_or("missing conflict outcome")?;
    assert_eq!(conflict_out.action, "native_file_dialog.write_conflict:external_modification");
    assert!(rt.window(w1)?.has_unsaved_changes(), "conflicted save must keep window dirty");
    assert_eq!(fs::read(&project_path)?, external_bytes, "external bytes must stay intact until confirmed");
    let prompt = rt.window(w1)?.app().egui_views.app_modals.write_conflict_prompt.as_ref().ok_or("expected WriteConflictPrompt modal")?;
    assert_eq!(prompt.kind, WriteConflictKind::ExternalModification);

    // Dismissing prompt and saving a template to another path must NOT clear dirty state (CB-180).
    rt.window_mut(w1)?.app_mut().egui_views.app_modals.write_conflict_prompt = None;
    adapter.push_response("project.saveTemplate", Some(tpl_path.clone()));
    let tpl_out = rt.dispatch_native_file_command(w1, "project.saveTemplate")?.ok_or("missing template outcome")?;
    assert!(tpl_out.action.starts_with("native_file_dialog.completed:"));
    assert!(tpl_path.is_file());
    assert!(rt.window(w1)?.has_unsaved_changes(), "saving a template must never clear project dirty state");

    // Explicit overwrite confirmation succeeds and clears dirty flag.
    let overwrite_out = rt.dispatch_native_save_overwrite(w1, project_path.clone())?;
    assert!(overwrite_out.action.starts_with("native_file_dialog.completed:"));
    assert!(!rt.window(w1)?.has_unsaved_changes());
    assert_ne!(fs::read(&project_path)?, external_bytes);

    // 3. Read-only target surfaces ReadOnlyTarget conflict prompt (Save As only, never clobbers) (CB-181).
    let before_ro_bytes = fs::read(&project_path)?;
    let mut perms = fs::metadata(&project_path)?.permissions();
    perms.set_readonly(true);
    fs::set_permissions(&project_path, perms)?;
    rt.window_mut(w1)?.execute_and_journal("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 333.0 }] }))?;
    let ro_out = rt.dispatch_native_file_command(w1, "project.save")?.ok_or("missing readonly conflict outcome")?;
    assert_eq!(ro_out.action, "native_file_dialog.write_conflict:read_only_target");
    assert!(rt.window(w1)?.has_unsaved_changes());
    assert_eq!(fs::read(&project_path)?, before_ro_bytes);
    let ro_prompt = rt.window(w1)?.app().egui_views.app_modals.write_conflict_prompt.as_ref().ok_or("expected ReadOnlyTarget modal")?;
    assert_eq!(ro_prompt.kind, WriteConflictKind::ReadOnlyTarget);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&project_path, fs::Permissions::from_mode(0o644));
    }
    Ok(())
}

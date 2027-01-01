//! Desktop command routing, registry sweep, keyboard shortcuts, mouse-wheel dispatch, and bracket intents.
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use curvebook::desktop_host::{
    DesktopCommandRoute, DesktopDialogOpener, DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId,
    match_routed_desktop_shortcut, resolve_desktop_command_route,
};
use curvebook::gui_window::{
    CurveBookNativeApp, DEFAULT_TEMPLATE_FILE_NAME, NATIVE_OPEN_FILE_EXTENSIONS, NATIVE_TEMPLATE_FILE_EXTENSIONS, execute_native_import_at_path,
    menu_action_triggers_native_file_dialog, native_import_replaces_project_file_path,
};
use curvebook_chart::{PointPt, compile_graph};
use curvebook_doc::{
    BracketLabelMode, CellCoord, FigureCanvasPreset, GraphAnnotation, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource,
    LinkedDataRegion, ProjectDocument, SheetCellRange, SheetId,
};
use curvebook_engine::{Session, cmd};
use curvebook_format::{FormatRegistry, save_project_file};
use curvebook_render::{RasterImage, png::encode_png};
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, ActiveInspector};
use curvebook_ui_egui::interaction::{InlineEditorTarget, KeyModifiers, ViewportMetrics};
use curvebook_ui_egui::menus::{TOOLBAR_BUTTONS, UI_COMMANDS, menu_bar_tooltips};
use curvebook_ui_egui::theme::UiThemeMode;
use curvebook_ui_egui::{CanvasPreviewFilter, StubPlatformClipboardAdapter, UiApp};
use eframe::egui;
use serde_json::{Value, json};

use crate::common::{NativeHarness, TempDirGuard, cmd_modifiers, encode_base64, key_ev};

fn build_populated_routing_app() -> Result<UiApp, Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    for (cmd_id, params) in [
        (
            "sheet.createData",
            json!({ "sheet_id": "data-xy", "title": "Dose Response", "kind": "xy", "cols": 2, "rows": 5, "auto_info": true, "auto_graph": false }),
        ),
        ("table.setXCells", json!({ "sheet_id": "data-xy", "values": [1.0, 2.0, 4.0, 8.0, 16.0] })),
        ("table.setCells", json!({ "sheet_id": "data-xy", "rows": [[10.0, 11.0], [20.0, 22.0], [40.0, 39.0], [78.0, 81.0], [95.0, 96.0]] })),
        (
            "sheet.createData",
            json!({ "sheet_id": "data-col", "title": "Column Data", "kind": "column", "cols": 2, "rows": 4, "auto_info": false, "auto_graph": false }),
        ),
        ("table.setCells", json!({ "sheet_id": "data-col", "rows": [[1.0, 2.0], [1.5, 2.5], [1.2, 2.7], [1.4, 2.4]] })),
        (
            "sheet.createData",
            json!({ "sheet_id": "data-mv", "title": "MV Features", "kind": "multiple_variables", "variables": [{ "title": "F1", "role": "continuous" }, { "title": "F2", "role": "continuous" }, { "title": "F3", "role": "continuous" }], "rows": 6, "auto_info": false, "auto_graph": false }),
        ),
        (
            "table.setCells",
            json!({ "sheet_id": "data-mv", "rows": [[1.0, 1.0, 2.0], [1.1, 0.9, 2.1], [0.9, 1.1, 1.9], [10.0, 10.0, 8.0], [10.2, 9.8, 8.2], [9.9, 10.1, 7.9]] }),
        ),
        ("sheet.select", json!({ "sheet_id": "data-mv" })),
    ] {
        let _ = app.execute_command(cmd_id, params)?;
    }

    curvebook_ui_egui::dispatch_ui_command(&mut app, "ui.analyze.open", &json!({ "sheet_id": "data-mv" }))
        .map_err(|e| format!("open Analyze: {e}"))?;
    app.canvas_dialogs.analyze.select_catalog_entry("stats.clustering");
    app.canvas_dialogs.analyze.cluster_k_means_k = Some(2);
    let cluster_intent = app.canvas_dialogs.analyze.build_create_new_intent().ok_or("clustering intent")?;
    let _ = app.execute_command(&cluster_intent.command_id, cluster_intent.params)?;
    app.canvas_dialogs.close_dialog();

    let result_id = app.document().result_sheets.first().map(|r| r.id.as_str().to_owned()).ok_or("expected result sheet")?;
    let tiny_png_b64 = encode_base64(&encode_png(&RasterImage { width_px: 2, height_px: 2, dpi: 96, rgba: vec![255u8; 16] })?);
    for (cmd_id, params) in [
        ("graph.create", json!({ "data_sheet_id": "data-xy", "sheet_id": "graph-xy", "title": "XY Curve", "kind": "xy", "initialized": true })),
        (
            "graph.create",
            json!({ "data_sheet_id": "data-col", "sheet_id": "graph-uninit", "title": "Uninitialized Column Graph", "initialized": false }),
        ),
        ("layout.create", json!({ "sheet_id": "layout-1", "title": "Figure 1" })),
        ("layout.addPanel", json!({ "sheet_id": "layout-1", "graph_sheet_id": "graph-xy" })),
        ("edit.pasteResultTable", json!({ "source_sheet_id": result_id, "target_sheet_id": "graph-xy" })),
        ("graph.insertImage", json!({ "sheet_id": "graph-xy", "bytes_base64": tiny_png_b64.clone() })),
        ("layout.insertImage", json!({ "sheet_id": "layout-1", "bytes_base64": tiny_png_b64 })),
        (
            "sheet.createData",
            json!({ "sheet_id": "data-linked", "title": "Linked Data", "kind": "column", "cols": 2, "rows": 2, "auto_info": false, "auto_graph": false }),
        ),
        ("sheet.select", json!({ "sheet_id": "data-xy" })),
    ] {
        let _ = app.execute_command(cmd_id, params)?;
    }
    let mut doc = app.document().clone();
    let ext_csv_path = std::env::temp_dir().join("curvebook_routing_sample.csv").to_string_lossy().into_owned();
    if let Some(ds) = doc.data_sheets.iter_mut().find(|ds| ds.id.as_str() == "data-linked") {
        ds.linked_regions.push(LinkedDataRegion::new(
            "ext-link-1",
            ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile { path: ext_csv_path, relative_path: None, delimiter: ',', decimal_separator: '.' },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec::default(),
            },
            SheetCellRange { start: CellCoord::new(0, 0, 0), end: CellCoord::new(1, 0, 0) },
            "curvebook_routing_sample.csv",
            None,
        ));
    }
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.grid.select_single_for_sheet(&SheetId::new("data-xy"), CellCoord::new(0, 0, 0).into());
    app.sync_views();
    Ok(app)
}

fn spawn_routing_window(session: Session) -> Result<(DesktopHostRuntime, DesktopWindowId), String> {
    let vp = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        initial_viewport: vp,
        clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window_with_session(session, vp, false)?;
    Ok((rt, wid))
}

fn collect_all_desktop_command_ids(sample_app: &UiApp) -> BTreeSet<String> {
    let mut ids: BTreeSet<String> = cmd::registry().specs().map(|s| s.id.to_owned()).collect();
    ids.extend(UI_COMMANDS.iter().map(|s| s.id.to_owned()));
    for btn in TOOLBAR_BUTTONS {
        ids.insert(btn.id.to_owned());
        ids.insert(btn.command_id.to_owned());
    }
    ids.extend(menu_bar_tooltips(sample_app).into_iter().flat_map(|s| s.items.into_iter().map(|i| i.command_id.to_owned())));
    ids.extend(
        [
            "window.new",
            "window.close",
            "file.newWindow",
            "file.close",
            "file.open",
            "file.save",
            "file.save_as",
            "project.saveAs",
            "file.export_svg",
            "file.export_pdf",
            "file.export_png",
            "file.print",
            "edit.copy",
            "edit.paste",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    ids
}

fn build_anova_bracket_session() -> Result<Session, Box<dyn std::error::Error>> {
    let mut session = Session::new();
    session.execute(
        "sheet.createData",
        json!({ "sheet_id": "col-1", "title": "Groups", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false }),
    )?;
    for col in 0..3 {
        let base = f64::from((col + 1) * 10);
        for row in 0..4 {
            session.execute("table.setCell", json!({ "sheet_id": "col-1", "row": row, "col": col, "value": base + f64::from(row) }))?;
        }
    }
    session.execute(
        "stats.run",
        json!({ "kind": "one_way_anova", "source_sheet_id": "col-1", "sheet_id": "res-anova", "confidence_percent": 95.0, "multiplicity": "tukey", "alpha": 0.05, "report_confidence_intervals": false }),
    )?;
    session.execute("graph.create", json!({ "sheet_id": "gr-col", "data_sheet_id": "col-1", "kind": "column" }))?;
    Ok(session)
}

#[test]
fn registry_sweep_routes_every_engine_and_ui_command_without_null_params() -> Result<(), Box<dyn std::error::Error>> {
    let base_app = build_populated_routing_app()?;
    let base_doc = base_app.document().clone();
    let all_ids = collect_all_desktop_command_ids(&base_app);
    assert!(all_ids.len() >= cmd::registry().len() + UI_COMMANDS.len());

    let target_sheet_for = |cmd_id: &str| match cmd_id {
        "table.setVariableRole"
        | "table.recodeLevels"
        | "table.setCategoricalOrder"
        | "table.unlinkCalculatedVariable"
        | "table.setCalculatedVariable"
        | "ui.table.recodeLevels.open"
        | "ui.table.openFormulaBar" => "data-mv",
        "edit.pasteResultTable"
        | "graph.addAnnotation"
        | "graph.applyCanvasPreset"
        | "ui.canvas.applyPreset"
        | "graph.insertImage"
        | "graph.updateFigureStyle"
        | "graph.restoreAdvisories"
        | "graph.dismissAdvisory"
        | "graph.editCaption"
        | "graph.setDirectLabelOffset"
        | "graph.linkAxes"
        | "graph.unlinkAxes" => "graph-xy",
        "layout.addPanel"
        | "layout.alignOrigins"
        | "layout.applyCanvasPreset"
        | "layout.distribute"
        | "layout.equalizeScaling"
        | "layout.insertImage"
        | "layout.reorderPanel"
        | "layout.removePanel" => "layout-1",
        _ => "data-xy",
    };
    let build_app_on = |sheet_id: &str| -> Result<UiApp, Box<dyn std::error::Error>> {
        let mut app = build_populated_routing_app()?;
        app.execute_command("sheet.select", json!({ "sheet_id": sheet_id }))?;
        if sheet_id.starts_with("data-") {
            app.grid.select_single_for_sheet(&SheetId::new(sheet_id), CellCoord::new(0, 0, 0).into());
        }
        Ok(app)
    };
    let mv_app = build_app_on("data-mv")?;
    let graph_app = build_app_on("graph-xy")?;
    let layout_app = build_app_on("layout-1")?;

    let empty_app = UiApp::new();
    for cmd_id in &all_ids {
        if let Ok(DesktopCommandRoute::EngineCommand { params, .. } | DesktopCommandRoute::UiCommand { params, .. }) =
            resolve_desktop_command_route(&empty_app, None, cmd_id)
        {
            assert!(!params.is_null(), "`{cmd_id}` resolved to Null on empty doc");
        }
        let route_app = match target_sheet_for(cmd_id) {
            "data-mv" => &mv_app,
            "graph-xy" => &graph_app,
            "layout-1" => &layout_app,
            _ => &base_app,
        };
        match resolve_desktop_command_route(route_app, None, cmd_id).map_err(|e| format!("`{cmd_id}` route: {e}"))? {
            DesktopCommandRoute::EngineCommand { engine_command_id, params } => {
                assert!(params.is_object(), "`{cmd_id}` -> `{engine_command_id}` params must be object");
                let spec = cmd::registry().get(&engine_command_id).ok_or_else(|| format!("unknown `{engine_command_id}`"))?;
                if let Some(req) = (spec.input_schema)().get("required").and_then(Value::as_array) {
                    for k in req.iter().filter_map(Value::as_str) {
                        assert!(params.get(k).is_some_and(|v| !v.is_null()), "`{cmd_id}` missing `{k}` in {params}");
                    }
                }
            }
            DesktopCommandRoute::UiCommand { ui_command_id, params } => assert!(!params.is_null(), "`{cmd_id}` -> `{ui_command_id}` null"),
            DesktopCommandRoute::HostAction { .. } | DesktopCommandRoute::UiDialogOpener { .. } => {}
        }
    }

    for cmd_id in &all_ids {
        let mut fresh = Session::from_document(base_doc.clone());
        let _ = fresh.execute("table.setCell", json!({ "sheet_id": "data-xy", "row": 0, "col": 0, "value": 10.5 }));
        let active_sheet = target_sheet_for(cmd_id);
        if active_sheet != "data-xy" {
            let _ = fresh.execute("sheet.select", json!({ "sheet_id": active_sheet }));
        }
        let (mut rt, wid) = spawn_routing_window(fresh)?;
        if active_sheet.starts_with("data-") {
            rt.window_mut(wid)?.app_mut().grid.select_single_for_sheet(&SheetId::new(active_sheet), CellCoord::new(0, 0, 0).into());
        }
        if matches!(cmd_id.as_str(), "edit.paste" | "table.pasteTranspose") {
            rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.copy") })?;
        }
        if cmd_id == "ui.select.excludedCells" {
            rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.excludeCells") })?;
        }
        let outcome =
            rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: cmd_id.clone() }).map_err(|e| format!("`{cmd_id}`: {e}"))?;
        assert!(outcome.handled, "MenuAction `{cmd_id}` unhandled");
    }

    for cmd_id in &all_ids {
        let (mut rt, wid) = spawn_routing_window(Session::from_document(ProjectDocument::default()))?;
        if let Err(err) = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: cmd_id.clone() }) {
            assert!(!err.to_string().contains("expected object, got null"), "empty-doc `{cmd_id}` leaked null error: {err}");
        }
    }
    Ok(())
}

#[test]
fn parameterized_commands_open_expected_dialogs_and_wizards() -> Result<(), Box<dyn std::error::Error>> {
    let base_app = build_populated_routing_app()?;
    let base_doc = base_app.document().clone();

    type DialogCase = (&'static str, &'static [&'static str], fn(&UiApp) -> bool);
    let cases: &[DialogCase] = &[
        ("data-xy", &["analysis.add", "analysis.run", "stats.run", "transform.run", "fit.run", "stats.pvalueStack", "sheet.extractResultTab"], |a| {
            matches!(a.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. })
        }),
        ("data-xy", &["analysis.updateParams"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. })),
        ("data-xy", &["analysis.retargetData"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::ChangeDataAnalyzed { .. })),
        ("graph-xy", &["graph.setKind"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::ChangeGraphType { .. })),
        ("graph-xy", &["graph.setSpec", "graph.setSeries", "toolbar.format"], |a| {
            a.nav.inspector_open
                && !a.egui_views.trailing_collapsed_rail
                && a.canvas_dialogs.active_inspector == ActiveInspector::GraphInspector
                && a.egui_views.trailing_studio.graph_tab == curvebook_ui_egui::egui_shell::trailing_studio::GraphStudioTab::Data
        }),
        ("graph-xy", &["graph.setAxes", "graph.setAdditionalTicks"], |a| {
            a.nav.inspector_open
                && !a.egui_views.trailing_collapsed_rail
                && a.canvas_dialogs.active_inspector == ActiveInspector::GraphInspector
                && a.egui_views.trailing_studio.graph_tab == curvebook_ui_egui::egui_shell::trailing_studio::GraphStudioTab::Axes
        }),
        ("graph-xy", &["graph.addComparisonBrackets", "graph.setCompactLetterDisplay"], |a| {
            matches!(a.canvas_dialogs.active_dialog, ActiveDialog::PairwiseComparisons { .. })
                || a.canvas_dialogs.active_inspector == ActiveInspector::PairwiseComparisons
        }),
        ("graph-xy", &["graph.formatSelectedPoints"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::FormatSelectedPoints { .. })),
        ("graph-xy", &["graph.applyStyleFrom"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::ApplyStyleFrom { .. })),
        ("data-xy", &["sheet.createData", "sheet.clonePipeline"], |a| a.nav.welcome.open),
        ("data-xy", &["table.importPlateMap", "table.importTidyLong"], |a| a.canvas_dialogs.active_dialog == ActiveDialog::ImportReshape),
        ("data-xy", &["table.excludeCellsWithReason"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. })),
        ("data-xy", &["table.randomizeGroups"], |a| a.canvas_dialogs.active_dialog == ActiveDialog::RandomizeGroups),
        ("data-xy", &["table.randomSampleRows"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::RandomSampleRows { .. })),
        ("data-xy", &["table.simulateDistributions"], |a| a.canvas_dialogs.active_dialog == ActiveDialog::SimulateDistributions),
        ("data-xy", &["table.convertArchetype"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::ConvertArchetype { .. })),
        ("data-mv", &["table.setCalculatedVariable"], |a| a.grid.formula_bar.active),
        ("data-mv", &["table.setVariableRole", "table.recodeLevels", "table.setCategoricalOrder"], |a| a.grid.variables_dialog.open),
        ("data-xy", &["table.pasteLink"], |a| a.grid.import.open && a.grid.import.is_live_link),
        ("layout-1", &["layout.setSpec", "layout.addPanel"], |a| {
            matches!(a.canvas_dialogs.active_dialog, ActiveDialog::PageLayoutComposer { .. })
                || a.canvas_dialogs.active_inspector == ActiveInspector::PageLayout
        }),
        ("data-xy", &["info.setNote"], |a| a.inline_editor.active && matches!(a.inline_editor.target, Some(InlineEditorTarget::InfoNotes { .. }))),
        ("data-xy", &["info.setConstant"], |a| matches!(a.canvas_dialogs.active_dialog, ActiveDialog::ConstantHookPicker { .. })),
    ];
    for &(sheet, cmds, check) in cases {
        for &cmd_id in cmds {
            let mut session = Session::from_document(base_doc.clone());
            let _ = session.execute("sheet.select", json!({ "sheet_id": sheet }));
            let (mut rt, wid) = spawn_routing_window(session)?;
            rt.window_mut(wid)?.app_mut().grid.select_single_for_sheet(&SheetId::new(sheet), CellCoord::new(0, 0, 0).into());
            let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: cmd_id.to_owned() })?;
            assert!(check(rt.window(wid)?.app()), "`{cmd_id}` on `{sheet}` did not open expected dialog/wizard");
        }
    }

    assert_eq!(
        resolve_desktop_command_route(&base_app, None, "table.simulateXy")?,
        DesktopCommandRoute::EngineCommand { engine_command_id: String::from("table.simulateXy"), params: json!({}) }
    );
    assert_eq!(
        resolve_desktop_command_route(&base_app, None, "sheet.rename")?,
        DesktopCommandRoute::UiDialogOpener {
            kind: DesktopDialogOpener::CommandPalette,
            target_sheet_id: Some(String::from("data-xy")),
            query: Some(String::from("sheet.rename"))
        }
    );
    Ok(())
}

#[test]
fn submenu_variants_and_diagnostics_route_and_persist_preferences() -> Result<(), Box<dyn std::error::Error>> {
    let (mut rt, wid) = spawn_routing_window(Session::from_document(build_populated_routing_app()?.document().clone()))?;
    let persist_calls = Arc::new(AtomicUsize::new(0));
    let persist_cb = Arc::clone(&persist_calls);
    rt.set_preferences_persist_hook(move |_| {
        persist_cb.fetch_add(1, Ordering::Relaxed);
    });

    rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("ui.theme.set:high_contrast") })?;
    assert_eq!(rt.window(wid)?.app().theme.mode, UiThemeMode::HighContrast);
    rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("ui.previewFilter.set:deuteranopia") })?;
    assert_eq!(rt.window(wid)?.app().preview_filter, CanvasPreviewFilter::Deuteranopia);
    rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("ui.locale.set:de") })?;
    assert!(rt.window(wid)?.app().locale == "de" && persist_calls.load(Ordering::Relaxed) >= 2);

    rt.window_mut(wid)?.app_mut().execute_command("sheet.select", json!({ "sheet_id": "graph-xy" }))?;
    rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("ui.canvas.applyPreset:DoubleColumn180mm") })?;
    let g_size = rt.window(wid)?.app().document().graph_sheet(&SheetId::new("graph-xy")).ok_or("missing graph-xy")?.spec.canvas_size_pt;
    let exp = FigureCanvasPreset::DoubleColumn180mm.dimensions_pt();
    assert!((g_size.width - exp.width).abs() < 1e-3 && (g_size.height - exp.height).abs() < 1e-3);

    let before = rt.window(wid)?.app().document().clone();
    let rem = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("ui.result.applyRemediation") })?;
    let rem_res = rem.command_result.ok_or("missing remediation result")?;
    assert!(
        rem.handled && rt.window(wid)?.app().document() == &before && rem_res["mutated"] == json!(false) && rem_res["result_sheet_id"].is_string()
    );
    Ok(())
}

#[test]
fn keyboard_shortcuts_route_context_and_dialogs_correctly() -> Result<(), Box<dyn std::error::Error>> {
    let (rt, wid) = spawn_routing_window(Session::from_document(build_populated_routing_app()?.document().clone()))?;
    let cmd_mods = cmd_modifiers();
    let ctrl_mods = egui::Modifiers { ctrl: true, ..Default::default() };
    let cmd_shift_mods = egui::Modifiers { shift: true, ..cmd_mods };
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(1);

    let xy_sheet = h.ui_app(wid)?.document().data_sheet(&SheetId::new("data-xy")).cloned().ok_or("missing data-xy")?;
    h.ui_app_mut(wid)?.grid.select_single_for_sheet(&xy_sheet.id, CellCoord::new(0, 0, 0).into());
    h.ui_app_mut(wid)?.grid.extend_shift_range(&xy_sheet, CellCoord::new(1, 0, 0).into());
    let _ = h.key_down(egui::Key::E, cmd_mods);
    let ds = h.ui_app(wid)?.document().data_sheet(&SheetId::new("data-xy")).ok_or("missing data-xy")?;
    assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded) && ds.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| c.excluded));

    h.ui_app_mut(wid)?.shortcuts.set_shortcut("sheet.freeze", "Ctrl+L")?;
    let _ = h.key_down(egui::Key::L, ctrl_mods);
    assert!(h.ui_app(wid)?.document().data_sheet(&SheetId::new("data-xy")).is_some_and(|s| s.frozen));

    let _ = h.key_down(egui::Key::T, cmd_shift_mods);
    assert!(h.ui_app(wid)?.nav.welcome.open);
    h.ui_app_mut(wid)?.nav.welcome.open = false;

    let rs_id = h.ui_app(wid)?.document().result_sheets.first().ok_or("missing result")?.id.clone();
    let _ = h.ui_app_mut(wid)?.execute_command("sheet.select", json!({ "sheet_id": rs_id.as_str() }))?;
    let _ = h.key_down(egui::Key::R, cmd_shift_mods);
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    h.ui_app_mut(wid)?.canvas_dialogs.close_dialog();

    let tmp = TempDirGuard::new("cb-shortcut-save")?;
    let save_path = tmp.child("shortcut-save.curvebook");
    h.ui_app_mut(wid)?.session_mut().set_file_path(Some(save_path.clone()), false);
    let _ = h.key_down(egui::Key::S, cmd_mods);
    assert!(save_path.exists());
    Ok(())
}

#[test]
fn wheel_pans_on_unmodified_scroll_zooms_with_ctrl_meta_and_scrolls_split_grid() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 1.0))?;
    let gid = {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "b4-ds", "kind": "column", "cols": 2, "rows": 80, "auto_graph": true }))?;
        win.app().document().graph_sheets.first().ok_or("missing graph")?.id.clone()
    };
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);

    // 1. Wheel over DataGrid scrolls grid without zooming; wheel over Navigator ignores canvas.
    let zoom0 = h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom;
    let cell_pt = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing cell")?.clipped_rect.center();
    h.send_wheel(cell_pt, egui::vec2(0.0, -48.0), egui::Modifiers::NONE);
    assert!((h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom - zoom0).abs() < 1e-9 && h.ui_app(wid)?.egui_views.column_grid.scroll_offset_pt.y > 0.0);

    let nav_pt = h.app.inspect_meta().find_by_widget_id("nav.sheet.b4-ds").ok_or("missing nav")?.clipped_rect.center();
    let pan_nav = h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt;
    h.send_wheel(nav_pt, egui::vec2(0.0, -48.0), egui::Modifiers::NONE);
    assert!((h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom - zoom0).abs() < 1e-9 && h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt == pan_nav);

    // 2. Graph canvas: unmodified vertical & horizontal wheel pans without zooming; Ctrl/Meta wheel zooms.
    h.app.runtime_mut().window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": gid.as_str() }))?;
    h.settle(2);
    let center = h.app.inspect_meta().find_by_widget_id("canvas.viewport").ok_or("missing canvas.viewport")?.clipped_rect.center();
    let pan0 = h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt;
    h.send_wheel(center, egui::vec2(0.0, -36.0), egui::Modifiers::NONE);
    let pan1 = h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt;
    assert!((h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom - zoom0).abs() < 1e-9 && pan1 != pan0);
    h.send_wheel(center, egui::vec2(24.0, 0.0), egui::Modifiers::NONE);
    assert!((h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom - zoom0).abs() < 1e-9 && h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt != pan1);

    let ctrl_mods = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
    let meta_mods = egui::Modifiers { mac_cmd: true, command: true, ..Default::default() };
    h.send_wheel(center, egui::vec2(0.0, 48.0), ctrl_mods);
    let zoom1 = h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom;
    assert!(zoom1 > zoom0);
    h.send_wheel(center, egui::vec2(0.0, 48.0), meta_mods);
    let zoom2 = h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom;
    assert!(zoom2 > zoom1);
    h.send_wheel(center, egui::vec2(0.0, -48.0), ctrl_mods);
    assert!(h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom < zoom2);

    // 3. Open modal suppresses wheel; split-pane DataGrid scrolls grid without altering graph zoom.
    h.ui_app_mut(wid)?.canvas_dialogs.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::new("b4-ds") };
    h.settle(1);
    let (zm, pm) = (h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom, h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt);
    h.send_wheel(center, egui::vec2(0.0, 48.0), ctrl_mods);
    assert!((h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom - zm).abs() < 1e-9 && h.ui_app(wid)?.canvas_dialogs.pan_zoom.pan_pt == pm);
    h.ui_app_mut(wid)?.canvas_dialogs.active_dialog = ActiveDialog::None;
    h.settle(1);

    h.ui_app_mut(wid)?.egui_views.column_grid.scroll_offset_pt = egui::Vec2::ZERO;
    h.app.runtime_mut().window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "b4-ds" }))?;
    h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("ui.split.toggle") })?;
    h.settle(2);
    let hdr_pt = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing split grid cell")?.clipped_rect.center();
    let zoom_split = h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom;
    h.send_wheel(hdr_pt, egui::vec2(0.0, -48.0), egui::Modifiers::NONE);
    assert!(
        (h.ui_app(wid)?.canvas_dialogs.pan_zoom.zoom - zoom_split).abs() < 1e-9 && h.ui_app(wid)?.egui_views.column_grid.scroll_offset_pt.y > 0.0
    );
    Ok(())
}

#[test]
fn native_file_dialog_routing_and_open_filters_match_format_registry() -> Result<(), Box<dyn std::error::Error>> {
    for cmd_id in [
        "project.open",
        "file.open",
        "file.open_unpacked_dir",
        "project.save",
        "file.save",
        "project.saveAs",
        "file.save_as",
        "project.saveTemplate",
        "project.instantiateTemplate",
        "export.svg",
        "export.pdf",
        "export.png",
        "export.tiff",
        "graph.exportSvg",
        "graph.exportPdf",
        "graph.exportPng",
        "graph.exportEmf",
        "layout.exportEmf",
        "graph.insertImage",
        "layout.insertImage",
        "ui.import.data.open",
        "table.importCsv",
        "table.importPrism",
        "table.importPzfx",
        "table.importXlsx",
        "table.exportCsv",
        "analysis.exportJson",
        "analysis.exportCsv",
        "result.generateReport",
        "file.export_svg",
        "file.export_pdf",
        "file.export_png",
    ] {
        assert!(menu_action_triggers_native_file_dialog(cmd_id), "missing native dialog for `{cmd_id}`");
    }
    assert!(!menu_action_triggers_native_file_dialog("edit.undo") && !menu_action_triggers_native_file_dialog("ui.analyze.open"));

    for desc in FormatRegistry::default_registry().supported_import_formats().into_iter().filter(|d| d.id != "curvebook.d" && d.id != "cbplate") {
        for ext in desc.extensions {
            assert!(NATIVE_OPEN_FILE_EXTENSIONS.contains(ext), "missing registry ext `{ext}`");
        }
    }
    assert_eq!(NATIVE_OPEN_FILE_EXTENSIONS, ["curvebook", "cbtemplate", "prism", "pzfx", "xlsx", "csv", "tsv"]);
    assert!(!NATIVE_OPEN_FILE_EXTENSIONS.contains(&"json"));
    assert_eq!((NATIVE_TEMPLATE_FILE_EXTENSIONS, DEFAULT_TEMPLATE_FILE_NAME), (["cbtemplate"].as_slice(), "untitled.cbtemplate"));
    for cmd in ["project.instantiateTemplate", "table.importPrism", "table.importPzfx", "table.importXlsx"] {
        assert!(native_import_replaces_project_file_path(cmd));
    }
    assert!(!native_import_replaces_project_file_path("table.importCsv"));

    let tmp = TempDirGuard::new("cb-filters")?;
    let (project_path, template_path, csv_path) = (tmp.child("origin.curvebook"), tmp.child("origin.cbtemplate"), tmp.child("append.csv"));
    fs::write(&csv_path, "X,Y\n1,2\n3,4\n")?;
    let (mut rt, wid) = spawn_routing_window(Session::from_document(build_populated_routing_app()?.document().clone()))?;
    let win = rt.window_mut(wid)?;
    win.execute_and_journal("project.save", json!({ "path": project_path.to_string_lossy(), "unpacked": false }))?;
    win.app_mut().session_mut().set_file_path(Some(project_path.clone()), true);
    win.execute_and_journal("project.saveTemplate", json!({ "path": template_path.to_string_lossy() }))?;
    assert!(template_path.exists());
    execute_native_import_at_path(win, "table.importCsv", &csv_path, false)?;
    assert_eq!(win.app().session().file_path(), Some(project_path.as_path()));
    execute_native_import_at_path(win, "project.instantiateTemplate", &template_path, false)?;
    assert!(win.app().session().file_path().is_none() && win.app().session().is_dirty());
    Ok(())
}

#[test]
fn welcome_open_file_dialog_hook_invoked_and_escape_closes_welcome() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb-welcome-open")?;
    let archive_path = tmp.child("welcome-open.curvebook");
    save_project_file(&archive_path, build_populated_routing_app()?.document())?;

    let (mut rt, wid) = spawn_routing_window(Session::new())?;
    let hook_calls = Arc::new(AtomicUsize::new(0));
    let (hook_cb, archive_cb) = (Arc::clone(&hook_calls), archive_path);
    rt.set_open_file_dialog_hook(move |_| {
        hook_cb.fetch_add(1, Ordering::SeqCst);
        Ok(Some(archive_cb.clone()))
    });

    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);
    let _ = h.click_widget("welcome.action.open_existing")?;
    if h.app.inspect_meta().find_by_widget_id("welcome.btn.open_file").is_some() {
        let _ = h.click_widget("welcome.btn.open_file")?;
    }
    assert!(hook_calls.load(Ordering::SeqCst) == 1 && h.ui_app(wid)?.document().total_sheet_count() >= 1);

    h.ui_app_mut(wid)?.nav.welcome.open = true;
    h.settle(1);
    let _ = h.key_down(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!h.ui_app(wid)?.nav.welcome.open);

    h.open_menu_item("menu.file", None, "menu.project.open")?;
    assert_eq!(hook_calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn bracket_intents_are_flat_and_execute_cleanly() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = build_anova_bracket_session()?;
    let g_id = SheetId::new("gr-col");
    let mut ui_app = UiApp::from_session(session.clone());
    let canvas = &mut ui_app.canvas_dialogs.canvas;
    canvas.set_mode(serde_json::from_value(json!("Bracket"))?);

    let mk_anchor = |x: f64, y: f64, g: usize, res: Option<&str>| {
        serde_json::from_value(json!({ "pt": { "x": x, "y": y }, "group_index": g, "data_value": null, "result_sheet_id": res }))
    };
    assert!(canvas.click_bracket(&g_id, mk_anchor(100.0, 90.0, 0, Some("res-anova"))?, BracketLabelMode::SummaryStars).is_none());
    assert!(canvas.click_bracket(&g_id, mk_anchor(102.0, 91.0, 0, Some("res-anova"))?, BracketLabelMode::SummaryStars).is_none());
    assert_eq!(canvas.pending_bracket_start.as_ref().and_then(|a| a.group_index), Some(0));

    let intent = canvas.click_bracket(&g_id, mk_anchor(220.0, 98.0, 2, None)?, BracketLabelMode::NumericPOrQ).ok_or("expected bracket intent")?;
    assert!(intent.command_id == "graph.addComparisonBrackets" && intent.params.get("brackets").is_none());
    session.execute(&intent.command_id, intent.params)?;
    let gs = session.document().graph_sheet(&g_id).ok_or("missing gr-col")?.clone();
    assert!(gs.spec.comparisons.len() == 1 && (gs.spec.comparisons[0].group_a, gs.spec.comparisons[0].group_b) == (0, 2));

    let scene = compile_graph(&gs, session.document())?;
    let mid_y = scene.plot_rect_pt.y + scene.plot_rect_pt.height * 0.5;
    let p_left = PointPt::new(scene.plot_rect_pt.x + scene.plot_rect_pt.width * (1.0 / 6.0), mid_y);
    let p_right = PointPt::new(scene.plot_rect_pt.x + scene.plot_rect_pt.width * (5.0 / 6.0), mid_y);
    canvas.begin_drag(p_left);
    assert_eq!(
        canvas.end_drag_on_graph(&scene, &gs, session.document(), p_right).ok_or("drag intent")?.params["result_sheet_id"],
        json!("res-anova")
    );

    let mut no_res_doc = session.document().clone();
    no_res_doc.result_sheets.clear();
    canvas.begin_drag(p_left);
    assert!(canvas.end_drag_on_graph(&compile_graph(&gs, &no_res_doc)?, &gs, &no_res_doc, p_right).is_none());
    Ok(())
}

#[test]
fn shortcuts_routing_fkeys_alt_cmd_x_and_cmd_zero_collision() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    for (cmd_id, combo) in [("ui.analyze.open", "F8"), ("ui.editParams.open", "F4"), ("ui.print.open", "Alt+P"), ("ui.changeGraphType.open", "Alt+G")]
    {
        app.shortcuts.set_shortcut(cmd_id, combo)?;
    }
    let (alt_mods, no_mods) = (KeyModifiers { alt: true, ..Default::default() }, KeyModifiers::default());
    assert_eq!(match_routed_desktop_shortcut(&app, "F8", no_mods).as_deref(), Some("ui.analyze.open"));
    assert_eq!(match_routed_desktop_shortcut(&app, "P", alt_mods).as_deref(), Some("ui.print.open"));
    assert_eq!(match_routed_desktop_shortcut(&app, "G", alt_mods).as_deref(), Some("ui.changeGraphType.open"));

    let mut rs_app = UiApp::from_session(build_anova_bracket_session()?);
    rs_app.session_mut().execute("sheet.select", json!({ "sheet_id": "res-anova" }))?;
    rs_app.shortcuts.set_shortcut("ui.editParams.open", "F4")?;
    assert_eq!(match_routed_desktop_shortcut(&rs_app, "F4", no_mods).as_deref(), Some("ui.editParams.open"));
    assert_eq!(match_routed_desktop_shortcut(&app, "0", KeyModifiers { meta: true, ..Default::default() }).as_deref(), Some("ui.zoom.fitSheet"));

    let mut sess = build_anova_bracket_session()?;
    sess.execute("sheet.select", json!({ "sheet_id": "col-1" }))?;
    let cfg = DesktopHostConfig {
        in_window_menus: true,
        clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
        initial_viewport: ViewportMetrics::new(1280.0, 800.0, 1.0),
        ..DesktopHostConfig::default()
    };
    let (mut h, wid) = NativeHarness::from_config(cfg, Some(sess))?;
    h = h.with_scale(1.0);
    h.ui_app_mut(wid)?.grid.select_single_for_sheet(&SheetId::new("col-1"), CellCoord::new(0, 0, 0).into());
    let _ = h.step_events(Vec::new());
    let _ = h.step_events(vec![key_ev(egui::Key::X, cmd_modifiers())]);
    assert!(h.ui_app(wid)?.document().data_sheet(&SheetId::new("col-1")).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).is_none_or(|c| c.is_empty()));

    {
        let sc = &mut h.ui_app_mut(wid)?.shortcuts;
        sc.set_shortcut("ui.print.open", "F8")?;
        sc.set_shortcut("project.open", "")?;
        sc.set_shortcut("ui.analyze.open", "Cmd+O")?;
    }
    let _ = h.step_events(Vec::new());
    let cmd_mods = egui::Modifiers { command: true, ctrl: true, ..Default::default() };
    for (key, mods, expect_print) in [(egui::Key::F8, egui::Modifiers::NONE, true), (egui::Key::O, cmd_mods, false)] {
        let _ = h.step_events(vec![key_ev(key, mods)]);
        assert!(if expect_print {
            matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::Print { .. })
        } else {
            matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. })
        });
        h.ui_app_mut(wid)?.canvas_dialogs.close_dialog();
    }

    h.ui_app_mut(wid)?.shortcuts.set_shortcut("ui.analyze.open", "Alt+P")?;
    let _ = h.step_events(vec![key_ev(egui::Key::P, egui::Modifiers::ALT)]);
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    h.ui_app_mut(wid)?.canvas_dialogs.close_dialog();

    h.ui_app_mut(wid)?.canvas_dialogs.canvas.set_zoom(2.5);
    let _ = h.step_events(vec![key_ev(egui::Key::Num0, cmd_mods)]);
    assert!((h.ui_app(wid)?.canvas_dialogs.canvas.zoom - 1.0).abs() < 1e-6);

    let _ = h.step_events(vec![key_ev(egui::Key::Plus, cmd_mods)]);
    assert!((h.ui_app(wid)?.ui_scale() - 1.1).abs() < 1e-4);
    let _ = h.step_events(vec![key_ev(egui::Key::Num0, cmd_mods)]);
    assert!((h.ui_app(wid)?.ui_scale() - 1.0).abs() < 1e-4);
    Ok(())
}

#[test]
fn menu_paste_on_a_graph_places_the_copied_result_table_there() -> Result<(), Box<dyn std::error::Error>> {
    let doc = build_populated_routing_app()?.document().clone();
    let result_id = doc.result_sheets.first().map(|r| r.id.clone()).ok_or("missing result sheet")?;
    let graph_id = SheetId::new("graph-xy");
    let tables_on_graph = |d: &ProjectDocument| {
        d.graph_sheet(&graph_id).map(|g| {
            let is_table = |a: &&GraphAnnotation| matches!(a, GraphAnnotation::EmbeddedResultTable { .. });
            g.spec.annotations.iter().filter(is_table).count()
        })
    };
    let (mut rt, wid) = spawn_routing_window(Session::from_document(doc))?;
    let paste = |rt: &mut DesktopHostRuntime| rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.paste") });

    let app = rt.window_mut(wid)?.app_mut();
    app.execute_command("sheet.select", json!({ "sheet_id": graph_id.as_str() }))?;
    let tables_before = app.document().data_sheets.clone();
    let on_graph_before = tables_on_graph(app.document()).ok_or("missing graph")?;
    app.interaction.last_copied_result_table = Some(curvebook_ui_egui::interaction::ResultTableClipboard {
        source_sheet_id: result_id,
        tab_id: None,
        selected_rows: None,
        selected_cols: None,
        has_unselected_cells: false,
        copied_tsv: String::new(),
    });

    let outcome = paste(&mut rt)?;
    assert!(outcome.handled);
    assert_eq!(outcome.action, "clipboard.pasted_figure_object");
    let app = rt.window(wid)?.app();
    assert_eq!(tables_on_graph(app.document()), Some(on_graph_before + 1));
    assert_eq!(app.document().data_sheets, tables_before, "a paste on a graph must not write into a data table");

    // Nothing to place: report it instead of pasting somewhere else.
    rt.window_mut(wid)?.app_mut().interaction.last_copied_result_table = None;
    let outcome = paste(&mut rt)?;
    assert!(!outcome.handled);
    assert_eq!(rt.window(wid)?.app().document().data_sheets, tables_before);
    Ok(())
}

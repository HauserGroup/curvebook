use std::io::{BufReader, Cursor};

use curvebook_doc::{CellCoord, SheetCellRange};
use serde_json::{Value, json};

use super::menus::ui_commands::UI_COMMANDS;
use super::{ClipboardBundle, ControlAuth, PrintJobSpec, UiApp, parse_control_port, serve_control_stream};

#[test]
fn ui_commands_table_covers_parity_surface() {
    assert_eq!(UI_COMMANDS.len(), 129);
    for required in [
        "ui.project.openExample",
        "ui.import.data.open",
        "ui.links.refreshExternal",
        "ui.links.authorizeExternal",
        "ui.links.relinkExternal",
        "ui.links.unlinkRegion",
        "ui.export.pzfx.open",
        "ui.export.archive.open",
        "ui.export.pptx.open",
        "ui.export.docx.open",
        "ui.navigator.toggle",
        "ui.inspector.toggle",
        "ui.inspector.open",
        "ui.family.toggle",
        "ui.palette.open",
        "ui.sheet.find",
        "ui.analyze.open",
        "ui.editParams.open",
        "ui.changeGraphType.open",
        "ui.clonePipeline.open",
        "ui.applyStyleFrom.open",
        "edit.copyGraphStyle",
        "edit.pasteGraphStyle",
        "ui.applyPipeline.open",
        "ui.graph.updateFigureStyle",
        "ui.graph.create.open",
        "ui.layout.equalizeScaling.open",
        "ui.layout.distribute",
        "ui.view.rowTitles.toggle",
        "ui.gridOverlay.toggle",
        "ui.embeddedTable.format.open",
        "ui.image.format.open",
        "ui.zoom.in",
        "ui.zoom.out",
        "ui.zoom.fitSheet",
        "view.zoomActualSize",
        "ui.gallery.toggle",
        "ui.rulers.toggle",
        "ui.pane.cycle",
        "ui.shortcut.set",
        "ui.shortcut.reset",
        "ui.locale.set",
        "ui.theme.set",
        "ui.screenshot",
        "ui.event.dispatch",
        "ui.split.toggle",
        "ui.brush.point",
        "ui.result.copyMethodsReport",
        "ui.result.applyRemediation",
        "ui.result.copyAiBundle",
        "ui.canvas.applyPreset",
        "ui.canvas.preflight",
        "ui.previewFilter.set",
        "ui.grid.excludeWithReason",
        "ui.table.convertArchetype.open",
        "ui.import.reshape.open",
        "app.about",
        "app.cite",
        "app.feedback",
        "app.manual",
        "app.preferences",
        "app.quit",
        "file.open",
        "file.save_as",
        "file.open_unpacked_dir",
        "help.copy_troubleshooting_info",
        "ui.table.clear",
        "ui.sheet.reorder.open",
        "ui.sheet.rename.open",
        "ui.table.decimalFormat.open",
        "ui.table.recodeLevels.open",
        "ui.info.create",
        "ui.info.removeConstant",
        "ui.graph.compactLetterDisplay",
        "ui.layout.bringToFront",
        "ui.layout.bringForward",
        "ui.layout.sendBackward",
        "ui.layout.sendToBack",
        "ui.table.insertColumnOrRows.open",
        "ui.graph.goToSourceData",
        "ui.graph.linkConstant.open",
        "ui.text.setFont",
        "ui.text.setSize",
        "ui.text.larger",
        "ui.text.smaller",
        "ui.text.toggleBold",
        "ui.text.toggleItalic",
        "ui.text.toggleUnderline",
        "ui.text.setColor",
        "ui.text.setAlign",
        "ui.analyze.quick",
    ] {
        assert!(UI_COMMANDS.iter().any(|spec| spec.id == required), "missing UI command {required}");
    }
    let locale_doc = UI_COMMANDS.iter().find(|spec| spec.id == "ui.locale.set").map(|spec| spec.params_doc).unwrap_or("");
    for tag in ["it", "nl", "pl", "ru", "tr", "da", "ar", "he"] {
        assert!(locale_doc.contains(tag), "ui.locale.set params doc missing `{tag}`: {locale_doc}");
    }
}

#[test]
fn ui_app_facade_and_control_line_smoke() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let reply = app.dispatch_control_line("{\"id\":\"1\",\"method\":\"ui.navigator.toggle\"}");
    let v: Value = serde_json::from_str(&reply)?;
    assert_eq!(v["ok"], json!(true));
    assert_eq!(v["id"], json!("1"));
    assert!(!app.nav.navigator_open);

    let create = app.dispatch_control_line(
        "{\"id\":\"2\",\"method\":\"sheet.createData\",\"params\":{\"sheet_id\":\"data-1\",\"title\":\"Assay\",\"kind\":\"xy\",\"auto_graph\":true}}",
    );
    let c: Value = serde_json::from_str(&create)?;
    assert_eq!(c["ok"], json!(true));
    assert!(!app.nav.entries.is_empty());
    assert!(app.visible_grid_window().is_some());
    Ok(())
}

#[test]
fn control_commands_ui_parity_clipboard_and_print_spool() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();

    // Populate data + graph
    let script = [
        json!({"id": 1, "op": "ping"}),
        json!({"id": 2, "op": "command.list"}),
        json!({"id": 3, "op": "command.run", "command": "sheet.createData", "params": {"sheet_id": "xy-1", "graph_sheet_id": "graph-xy-1", "title": "Dose", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": true}}),
        json!({"id": 4, "op": "table.setXCells", "params": {"sheet_id": "xy-1", "values": [1.0, 2.0, 3.0]}}),
        json!({"id": 5, "op": "table.setCell", "params": {"sheet_id": "xy-1", "row": 0, "col": 0, "subcol": 0, "value": 10.0}}),
        json!({"id": 6, "op": "table.setCell", "params": {"sheet_id": "xy-1", "row": 1, "col": 0, "subcol": 0, "value": 20.0}}),
        json!({"id": 7, "op": "table.setCell", "params": {"sheet_id": "xy-1", "row": 2, "col": 0, "subcol": 0, "value": 30.0}}),
        json!({"id": 8, "op": "ui.family.toggle"}),
        json!({"id": 9, "op": "ui.palette.open"}),
        json!({"id": 10, "op": "ui.analyze.open", "params": {"sheet_id": "xy-1"}}),
        json!({"id": 11, "op": "ui.changeGraphType.open", "params": {"sheet_id": "graph-xy-1"}}),
        json!({"id": 12, "op": "ui.clonePipeline.open", "params": {"sheet_id": "xy-1"}}),
        json!({"id": 13, "op": "ui.zoom.fitSheet"}),
        json!({"id": 14, "op": "ui.locale.set", "params": {"locale": "de"}}),
        json!({"id": 15, "op": "ui.theme.set", "params": {"mode": "dark"}}),
        json!({"id": 16, "op": "ui.screenshot", "params": {"width_px": 256, "height_px": 160, "dpi": 72}}),
        json!({"id": 17, "op": "render.svg", "sheetId": "graph-xy-1"}),
        json!({"id": 18, "op": "render.pdf", "sheetId": "graph-xy-1"}),
        json!({"id": 19, "op": "doc.inspect"}),
        json!({"id": 20, "op": "ui.state"}),
        json!({"id": 21, "op": "app.about"}),
        json!({"id": 22, "op": "app.quit"}),
    ];

    let auth = ControlAuth::from_token("sample-lib-parity-token")?;
    let mut input = format!("{{\"id\": 0, \"method\": \"auth\", \"params\": {{\"token\": \"{}\"}}}}\n", auth.as_str());
    for req in &script {
        input.push_str(&serde_json::to_string(req)?);
        input.push('\n');
    }
    input.push_str("{\"id\": 99, \"op\": \"ping\"}\n");

    let mut reader = BufReader::new(Cursor::new(input.as_bytes()));
    let mut output = Vec::new();
    serve_control_stream(&mut app, &mut reader, &mut output, &auth)?;

    let out_str = String::from_utf8(output)?;
    let lines: Vec<&str> = out_str.lines().collect();
    assert_eq!(lines.len(), script.len() + 1, "stream must stop immediately after app.quit");
    for line in &lines {
        let parsed: Value = serde_json::from_str(line)?;
        assert_eq!(parsed["ok"], json!(true), "unexpected error response: {parsed}");
    }

    let screenshot: Value = serde_json::from_str(lines[16])?;
    assert_eq!(screenshot["result"]["format"], json!("png"));
    assert_eq!(screenshot["result"]["width_px"], json!(256));
    assert!(screenshot["result"]["data_base64"].as_str().is_some_and(|b64| b64.starts_with("iVBORw0K")));

    let svg_resp: Value = serde_json::from_str(lines[17])?;
    assert!(svg_resp["result"]["svg"].as_str().is_some_and(|s| s.contains("<svg")));

    let ui_state: Value = serde_json::from_str(lines[20])?;
    assert_eq!(ui_state["result"]["locale"], json!("de"));
    assert_eq!(ui_state["result"]["theme_mode"], json!("dark"));
    assert_eq!(ui_state["result"]["family_open"], json!(false));

    // Hardware payloads
    let graph_id = app.document().graph_sheets.first().map(|g| g.id.clone()).ok_or("missing auto graph")?;
    let bundle = ClipboardBundle::from_sheet(app.session(), &graph_id, 144)?;
    assert!(bundle.pdf_bytes.starts_with(b"%PDF-"));
    assert!(bundle.svg.contains("<svg"));
    assert!(bundle.html.contains("<div class=\"curvebook-figure\""));
    assert!(bundle.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let data_sheet = app.document().data_sheets.first().ok_or("missing data sheet")?;
    let tsv = ClipboardBundle::tsv_from_datasheet(data_sheet, ',')?;
    assert!(tsv.contains('\t'));

    // PR118-04: platform-aware parent derivation, Windows drive root, and significant whitespace.
    let mut recents = super::RecentItemsPreferences::default();
    recents.record_file(r"/lab/marker\set.curvebook");
    assert_eq!(recents.folders.first().map(String::as_str), Some("/lab"));
    recents.record_file(r"C:\assay.curvebook");
    assert_eq!(recents.folders.first().map(String::as_str), Some(r"C:\"));
    recents.record_file("/lab/ data /assay.curvebook");
    assert_eq!(recents.folders.first().map(String::as_str), Some("/lab/ data "));
    let block = ClipboardBundle::tsv_from_datasheet_range(data_sheet, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)), '.');
    assert!(block.contains("10"));

    let print_out = PrintJobSpec::publication_100_percent().with_crop_and_bleed(9.0).spool_pdf(app.session())?;
    assert!(print_out.pdf_bytes.starts_with(b"%PDF-"));
    assert_eq!(print_out.page_count, 1);
    assert!((print_out.scale_percent - 100.0).abs() < 1e-9);

    assert!(parse_control_port("0").is_err());
    assert_eq!(parse_control_port("9001").ok(), Some(9001));
    Ok(())
}

#[test]
fn atomic_batch_rolls_back_state_on_failure() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let req = json!({
        "id": "b1",
        "method": "command.batch",
        "params": {
            "atomic": true,
            "commands": [
                {"command": "sheet.createData", "params": {"sheet_id": "temp-1", "title": "Temp"}},
                {"command": "nonexistent.command", "params": {}}
            ]
        }
    });
    let reply = app.dispatch_control_line(&serde_json::to_string(&req)?);
    let v: Value = serde_json::from_str(&reply)?;
    assert_eq!(v["ok"], json!(false));
    assert_eq!(app.document().total_sheet_count(), 0);
    Ok(())
}

#[test]
fn r16_22_ui_execute_typed_matches_wire_bookkeeping() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_engine::EngineCommand;
    use curvebook_engine::cmd::{project, sheet, table};

    let mut wire = UiApp::new();
    let mut typed = UiApp::new();

    wire.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "d1", "title": "Bookkeeping", "kind": "column", "rows": 3, "cols": 1, "auto_graph": false }),
    )?;
    typed.execute_typed(EngineCommand::SheetCreateData(sheet::CreateDataParams {
        sheet_id: Some(String::from("d1")),
        title: Some(String::from("Bookkeeping")),
        kind: Some(String::from("column")),
        rows: Some(3),
        cols: Some(1),
        auto_graph: Some(false),
        ..Default::default()
    }))?;

    wire.execute_command("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 7.5 }))?;
    typed.execute_typed(EngineCommand::TableSetCell(table::SetCellParams {
        sheet_id: String::from("d1"),
        coord: table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
        cell: table::CellPayloadFields { value: json!(7.5), decimal_separator: None, parse_asterisk_exclusion: None, excluded: None },
    }))?;

    wire.execute_command("project.exportPzfx", json!({}))?;
    typed.execute_typed(EngineCommand::ProjectExportPzfx(project::ExportPzfxParams { path: None, return_bytes: None }))?;

    assert_eq!(typed.mutation_seq(), wire.mutation_seq());
    assert_eq!(typed.document().total_sheet_count(), wire.document().total_sheet_count());
    assert_eq!(typed.document().active_sheet_id, wire.document().active_sheet_id);
    assert_eq!(typed.canvas_dialogs.status_banner, wire.canvas_dialogs.status_banner);
    assert!(typed.canvas_dialogs.status_banner.is_some(), "pzfx export status banner must be populated");

    let tmp_dir = std::env::temp_dir().join(format!("cb-ui-r16-22-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;
    let p_wire = tmp_dir.join("wire.curvebook");
    let p_typed = tmp_dir.join("typed.curvebook");
    wire.execute_command("project.save", json!({ "path": p_wire.to_string_lossy() }))?;
    typed.execute_typed(EngineCommand::ProjectSave(project::SaveProjectParams {
        path: Some(p_typed.to_string_lossy().into_owned()),
        ..Default::default()
    }))?;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    assert_eq!(typed.recent_items().files.len(), 1);
    assert_eq!(wire.recent_items().files.len(), 1);
    assert!(!typed.session().is_dirty());
    assert!(!wire.session().is_dirty());
    Ok(())
}

#[test]
fn graph_style_copy_and_paste_ui_commands_roundtrip_without_touching_data() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "title": "Assay", "kind": "xy", "auto_graph": false }))?;
    app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy", "title": "Donor" }))?;
    app.execute_command("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1", "kind": "xy", "title": "Target" }))?;
    app.execute_command("graph.setAxes", json!({ "sheet_id": "g2", "x_axis": { "title": "Keep X", "min": 1.0, "max": 9.0 } }))?;
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": "g1",
            "spec": { "palette": "PaulTolMuted", "frame_preset": "PlainBoxed", "legend": { "visible": true, "bordered": true } }
        }),
    )?;

    // Pasting before copying is a clean no-op.
    let before = app.dispatch_control_line(r#"{"id":"p0","method":"edit.pasteGraphStyle","params":{"sheet_id":"g2"}}"#);
    let before_v: Value = serde_json::from_str(&before)?;
    assert_eq!(before_v["ok"], json!(true));
    assert_eq!(before_v["result"]["applied"], json!(false));

    // Copy from g1, paste onto g2.
    let copied = app.dispatch_control_line(r#"{"id":"c1","method":"edit.copyGraphStyle","params":{"sheet_id":"g1"}}"#);
    let copied_v: Value = serde_json::from_str(&copied)?;
    assert_eq!(copied_v["ok"], json!(true));
    assert_eq!(copied_v["result"]["copied"], json!(true));
    assert!(app.copied_graph_style.is_some());

    let pasted = app.dispatch_control_line(r#"{"id":"p1","method":"edit.pasteGraphStyle","params":{"sheet_id":"g2"}}"#);
    let pasted_v: Value = serde_json::from_str(&pasted)?;
    assert_eq!(pasted_v["ok"], json!(true));

    let g2 = &app.document().graph_sheet(&curvebook_doc::SheetId::new("g2")).expect("g2").spec;
    assert_eq!(g2.palette, curvebook_palette::PaletteId::PaulTolMuted);
    assert_eq!(g2.frame_preset, curvebook_doc::FramePreset::PlainBoxed);
    assert!(g2.legend.bordered);
    assert_eq!(g2.title, "Target");
    assert_eq!(g2.x_axis.title, "Keep X");
    assert_eq!(g2.x_axis.segments[0].min, Some(1.0));
    assert_eq!(g2.x_axis.segments[0].max, Some(9.0));
    Ok(())
}

#[test]
fn ui_layout_distribute_command_equalizes_panel_gaps() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "title": "Assay", "kind": "xy", "auto_graph": false }))?;
    app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" }))?;
    app.execute_command("layout.create", json!({ "sheet_id": "lay1", "width": 500.0, "height": 300.0, "unit": "pt" }))?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1", "bounds_pt": [10.0, 20.0, 60.0, 50.0] }))?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1", "bounds_pt": [80.0, 20.0, 60.0, 50.0] }))?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1", "bounds_pt": [250.0, 20.0, 60.0, 50.0] }))?;

    let resp = app
        .dispatch_control_line(r#"{"id":"d1","method":"ui.layout.distribute","params":{"sheet_id":"lay1","axis":"horizontal","mode":"even_span"}}"#);
    let v: Value = serde_json::from_str(&resp)?;
    assert_eq!(v["ok"], json!(true));
    assert_eq!(v["result"]["moved_panels"], json!(1));
    let items = &app.document().layout_sheet(&curvebook_doc::SheetId::new("lay1")).expect("lay1").spec.items;
    assert!((items[1].bounds_pt().x - 130.0).abs() < 1e-6);
    Ok(())
}

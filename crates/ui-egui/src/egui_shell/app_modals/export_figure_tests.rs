//! Unit tests for figure export modal preflight and batch dimension calculation.

use super::*;

#[test]
fn export_preflight_surfaces_raster_shrink_warnings_before_export() {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
        .expect("create data");
    app.execute_command("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "title": "G1" })).expect("create graph");
    let gs_id = app.document().graph_sheets.first().expect("created graph").id.clone();
    let ctx = Context::default();
    let issues = collect_export_preflight_issues(&ctx, &app, &[(gs_id, (120, 80))], false, 600);
    assert!(!issues.is_empty(), "expected preflight warnings for tiny high-DPI raster export");
}

#[test]
fn cb_1865_batch_export_computes_per_sheet_pixel_dimensions() {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
        .expect("create data");
    app.execute_command("graph.create", json!({ "sheet_id": "g-wide", "data_sheet_id": "ds-1", "title": "Wide" })).expect("wide");
    app.execute_command("graph.create", json!({ "sheet_id": "g-sq", "data_sheet_id": "ds-1", "title": "Square" })).expect("sq");
    app.execute_command("graph.setSpec", json!({ "sheet_id": "g-wide", "spec": { "canvas_size_pt": { "width": 432.0, "height": 288.0 } } }))
        .expect("6x4 in");
    app.execute_command("graph.setSpec", json!({ "sheet_id": "g-sq", "spec": { "canvas_size_pt": { "width": 288.0, "height": 288.0 } } }))
        .expect("4x4 in");
    let wide_id = SheetId::new("g-wide");
    let sq_id = SheetId::new("g-sq");
    app.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
    app.canvas_dialogs.export_figure.dpi = 300;
    app.canvas_dialogs.export_figure.width_px = 1800;
    app.canvas_dialogs.export_figure.height_px = 1200;

    let cmds = build_export_figure_commands(&app, &wide_id, true, &[wide_id.clone(), sq_id.clone()]);
    assert_eq!(cmds.len(), 2);
    assert_eq!(
        (cmds[0].1["sheet_id"].as_str(), cmds[0].1["width_px"].as_u64(), cmds[0].1["height_px"].as_u64()),
        (Some("g-wide"), Some(1800), Some(1200))
    );
    assert_eq!(
        (cmds[1].1["sheet_id"].as_str(), cmds[1].1["width_px"].as_u64(), cmds[1].1["height_px"].as_u64()),
        (Some("g-sq"), Some(1200), Some(1200))
    );
}

fn two_graph_export_app(second_size_pt: (f64, f64)) -> (UiApp, [SheetId; 2]) {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
        .expect("create data");
    for (id, (w, h)) in [("g-a", (432.0, 288.0)), ("g-b", second_size_pt)] {
        app.execute_command("graph.create", json!({ "sheet_id": id, "data_sheet_id": "ds-1", "title": id })).expect("graph");
        app.execute_command("graph.setSpec", json!({ "sheet_id": id, "spec": { "canvas_size_pt": { "width": w, "height": h } } })).expect("size");
    }
    let ids = [SheetId::new("g-a"), SheetId::new("g-b")];
    let doc = app.document().clone();
    app.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
    app.canvas_dialogs.open_export_figure_for_doc(&doc, &ids[0]);
    (app, ids)
}

fn batch_sizes(app: &UiApp, ids: &[SheetId; 2]) -> Vec<(u64, u64)> {
    build_export_figure_commands(app, &ids[0], true, ids)
        .iter()
        .map(|(_, p)| (p["width_px"].as_u64().expect("width"), p["height_px"].as_u64().expect("height")))
        .collect()
}

#[test]
fn batch_raster_export_honours_chosen_width_and_keeps_each_aspect() {
    let (mut app, ids) = two_graph_export_app((288.0, 288.0));
    // 85 mm at 300 DPI.
    app.canvas_dialogs.export_figure.set_width_preserving_aspect(1004, 1.5);
    assert_eq!(batch_sizes(&app, &ids), vec![(1004, 669), (1004, 1004)]);

    app.canvas_dialogs.export_figure.lock_aspect_ratio = false;
    app.canvas_dialogs.export_figure.set_height_preserving_aspect(700, 1.5);
    assert_eq!(batch_sizes(&app, &ids), vec![(1004, 700), (1004, 700)]);
}

#[test]
fn batch_raster_export_applies_a_chosen_width_equal_to_the_active_sheet_width() {
    let (mut app, ids) = two_graph_export_app((288.0, 288.0));
    app.canvas_dialogs.export_figure.set_width_preserving_aspect(1800, 1.5);
    assert_eq!(batch_sizes(&app, &ids), vec![(1800, 1200), (1800, 1800)]);
}

#[test]
fn batch_raster_export_keeps_aspect_when_a_tall_sheet_hits_the_pixel_limit() {
    let (mut app, ids) = two_graph_export_app((100.0, 1000.0));
    app.canvas_dialogs.export_figure.set_width_preserving_aspect(1800, 1.5);
    assert_eq!(batch_sizes(&app, &ids), vec![(1800, 1200), (960, 9600)]);
}

#[test]
fn matched_journal_width_preset_honours_half_millimeter_tolerance_and_clamps() {
    let mut ef = crate::dialogs_canvas::ExportFigureState { dpi: 300, ..Default::default() };
    for mm in [85.0_f64, 114.0_f64, 174.0_f64] {
        ef.width_px = ((mm / 25.4) * 300.0).round() as u32;
        assert_eq!(matched_journal_width_preset(&ef), Some(mm), "exact {mm} mm at 300 DPI");
    }
    // Within ±0.5 mm still matches 85 mm; beyond 0.5 mm switches to Custom (`None`).
    ef.width_px = ((85.45_f64 / 25.4) * 300.0).round() as u32;
    assert_eq!(matched_journal_width_preset(&ef), Some(85.0));
    ef.width_px = ((85.65_f64 / 25.4) * 300.0).round() as u32;
    assert_eq!(matched_journal_width_preset(&ef), None);

    // Clamped 2400 DPI export (`9600 px` = `101.6 mm`) honestly reports `Custom` (`None`).
    ef.dpi = 2400;
    ef.width_px = 9600;
    assert_eq!(matched_journal_width_preset(&ef), None);
}

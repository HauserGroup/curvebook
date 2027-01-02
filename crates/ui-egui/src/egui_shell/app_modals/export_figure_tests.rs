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
    for mm in [85.0_f64, 89.0_f64, 114.0_f64, 174.0_f64] {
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

#[test]
fn svg_and_pdf_export_commands_emit_crop_text_mode_embed_fonts_and_target_width() {
    let (mut app, ids) = two_graph_export_app((360.0, 240.0));
    let ef = &mut app.canvas_dialogs.export_figure;
    ef.format = crate::dialogs_canvas::ExportFigureFormat::Svg;
    ef.dpi = 300;
    ef.set_width_f64_preserving_aspect((89.0 / 25.4) * 300.0, 1.5);
    ef.crop_to_content = true;
    ef.crop_margin_pt = 6;
    ef.outline_text = false;
    ef.embed_fonts = true;

    let (cmd, params) = export_figure_command_and_params(&app, false, &ids[0]);
    assert_eq!(cmd, "graph.exportSvg");
    assert_eq!(params["crop_to_content"], serde_json::json!(true));
    assert_eq!(params["crop_margin_pt"], serde_json::json!(6.0));
    assert_eq!(params["outline_text"], serde_json::json!(false));
    assert_eq!(params["embed_fonts"], serde_json::json!(true));
    let tw = params["target_width_pt"].as_f64().expect("target_width_pt");
    assert!((tw - (89.0 * 72.0 / 25.4)).abs() < 0.25, "expected ~89 mm in pt, got {tw}");

    // Switching to outlined PDF omits embed_fonts and passes outline_text: true.
    let ef = &mut app.canvas_dialogs.export_figure;
    ef.format = crate::dialogs_canvas::ExportFigureFormat::Pdf;
    ef.outline_text = true;
    let (pdf_cmd, pdf_params) = export_figure_command_and_params(&app, false, &ids[0]);
    assert_eq!(pdf_cmd, "graph.exportPdf");
    assert_eq!(pdf_params["outline_text"], serde_json::json!(true));
    assert!(pdf_params.get("embed_fonts").is_none());
    assert_eq!(pdf_params["crop_to_content"], serde_json::json!(true));
    assert!(pdf_params["target_width_pt"].as_f64().is_some());

    // Cropped raster export omits height_px so cropped aspect ratio stays uniform (circular stays circular).
    {
        let ef = &mut app.canvas_dialogs.export_figure;
        ef.format = crate::dialogs_canvas::ExportFigureFormat::Png;
        ef.crop_to_content = true;
    }
    let (png_cmd, png_params) = export_figure_command_and_params(&app, false, &ids[0]);
    assert_eq!(png_cmd, "graph.exportPng");
    assert_eq!(png_params["crop_to_content"], serde_json::json!(true));
    assert!(png_params.get("height_px").is_none(), "cropped raster export must omit height_px: {png_params}");
    let commit = app.canvas_dialogs.export_figure.commit_intent(&ids[0]);
    assert!(commit.params.get("height_px").is_none(), "commit_intent must omit height_px when cropped");
}

#[test]
fn export_fidelity_cropped_raster_preflight_matches_the_saved_figure() {
    use curvebook_doc::{LayoutItem, LayoutSheet, LayoutSpec, PhysicalUnit, ProjectDocument, RectPt};

    let mut doc = ProjectDocument::default();
    let spec = LayoutSpec {
        width: 576.0,
        height: 432.0,
        unit: PhysicalUnit::Points,
        items: [("top", 48.0), ("bottom", 350.0)]
            .into_iter()
            .map(|(id, y)| LayoutItem::TextCallout {
                id: id.into(),
                markdown: "Dose".into(),
                bounds_pt: RectPt::new(220.0, y, 80.0, 30.0),
                font_size_pt: 14.0,
            })
            .collect(),
        ..LayoutSpec::default()
    };
    let id = SheetId::new("publication");
    doc.add_layout_sheet(LayoutSheet::new(id.clone(), "Publication", spec).expect("layout")).expect("add layout");
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    for (width_px, warns_about_text) in [(140, false), (20, true)] {
        let state = &mut app.canvas_dialogs.export_figure;
        state.format = ExportFigureFormat::Png;
        state.crop_to_content = true;
        state.dpi = 144;
        state.set_width_preserving_aspect(width_px, 576.0 / 432.0);
        let dimensions = (state.width_px, state.height_px);

        let issues = collect_export_preflight_issues(&Context::default(), &app, &[(id.clone(), dimensions)], false, 144);
        let (command, params) = export_figure_command_and_params_at_size(&app, true, &id, dimensions);
        let exported = app.execute_command(command, params).expect("export layout");
        let png_height = exported.payload["height_px"].as_u64().expect("raster height");
        assert!(png_height > 3 * u64::from(dimensions.1), "fixture needs a substantially taller crop: {png_height}");
        assert_eq!(
            exported.warnings.iter().any(|message| message.starts_with("min_font_size:")),
            warns_about_text,
            "small-type warning in the saved PNG at {width_px} px: {:?}",
            exported.warnings
        );
        assert_eq!(
            issues.iter().any(|(code, _)| code == "min_font_size"),
            warns_about_text,
            "small-type warning in preflight at {width_px} px: {issues:?}"
        );
    }
}

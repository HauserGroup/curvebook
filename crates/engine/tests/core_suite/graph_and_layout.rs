#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Graph creation, presets, styling, annotations, embedded images, point overrides, brackets, and layout command tests.

use std::fs;
use std::io::Cursor;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use curvebook_chart::{ChartScene, ScenePrimitive, compile_graph, compile_layout};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AnnotationShapeKind, BracketLabelMode, BracketStyle, BreakOrnament, CartesianOrientation, Cell, CellCoord,
    CompactLetterDisplaySpec, ConstantValue, DataSheet, DescriptiveSpec, DiagnosticPlotKind, EquationDisplayMode, ErrorBarMetric, ErrorCode,
    FigureCanvasPreset, FramePreset, GraphAnnotation, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement,
    HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapRowLabelMode, HistogramDisplayStyle, HookSource, InfoSheet, LayoutItem, LayoutSheet,
    LayoutSpec, LinearRegressionSpec, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, PairwiseBracketSpec, PairwiseDisplayMode,
    PowerAnalysisSpec, ProjectDocument, RectPt, RegressionOverlaySpec, ReplicateLineMode, ResultSheet, SeriesSpec, SheetId, SubcolumnMode,
    SummaryMeasure, SurvivalDisplayMetric, TableArchetype, TickDirection, TickLabelFormat, TransformAnalysisSpec, XColumnMode, XyTable,
};
use curvebook_engine::dag::{self, recalculate_project};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{FormatError, detect_dependency_cycles};
use curvebook_palette::{LineDashStyle, PaletteId, Rgba8};
use curvebook_pdf::{PdfColorSpace, PdfExportOptions, render_pdf};
use curvebook_render::{RenderTargetSpec, encode_png, render_scene};
use curvebook_svg::{SvgExportOptions, render_svg, validate_svg_structure};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::{Value, json};

use crate::common::{
    TempDir, TempWorkspace, assert_bad_input, assert_bad_inputs, assert_bad_ptr_cases, assert_err_cases, assert_err_code, col_sheet, decode_base64,
    ds, encode_base64, err_cmd, fill_to_cap, grouped_rep_sheet, gs, ls, mv_sheet, ok_cmd, ok_typed, redo_cmd, rs, run_analysis, run_cmds,
    run_wire_as_typed, save_and_reopen, session_with, undo_cmd, xy_sheet,
};

fn encode_quadrant_png(w: u32, h: u32) -> Vec<u8> {
    let img = RgbaImage::from_fn(w, h, |x, y| match (x >= w / 2, y >= h / 2) {
        (false, false) => Rgba([220, 30, 30, 140]),
        (true, false) => Rgba([30, 180, 40, 255]),
        (false, true) => Rgba([30, 60, 220, 255]),
        (true, true) => Rgba([230, 190, 20, 180]),
    });
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).expect("encode png");
    out
}

fn encode_rgb_jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x * 3) as u8, 120, (y * 4) as u8]));
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg).expect("encode jpeg");
    out
}

fn encode_rgba_tiff(w: u32, h: u32) -> Vec<u8> {
    let img = RgbaImage::from_fn(w, h, |x, y| Rgba([40, (x * 5) as u8, (y * 7) as u8, 220]));
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Tiff).expect("encode tiff");
    out
}

fn find_emf_record(emf: &[u8], expected_record_type: u32) -> bool {
    let mut offset = 0usize;
    while let Some(header) = emf.get(offset..offset.saturating_add(8)) {
        let rec_type = u32::from_le_bytes(header[0..4].try_into().unwrap());
        let rec_size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if rec_size < 8 || offset.checked_add(rec_size).is_none_or(|end| end > emf.len()) {
            return false;
        }
        if rec_type == expected_record_type {
            return true;
        }
        if rec_type == 14 {
            break;
        }
        offset += rec_size;
    }
    false
}

fn scene_texts(scene: &ChartScene) -> Vec<String> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect()
}

fn live_table_item(id: &str, source: &str) -> LayoutItem {
    LayoutItem::LiveTable {
        id: id.into(),
        source_sheet_id: SheetId::new(source),
        tab_id: None,
        bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
        selected_rows: None,
        selected_cols: None,
        style: Default::default(),
    }
}

fn live_graph_item(id: &str, graph: &str) -> LayoutItem {
    LayoutItem::LiveGraph {
        id: id.into(),
        graph_sheet_id: SheetId::new(graph),
        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 100.0),
        scale_percent: 100.0,
        badge_override: None,
    }
}

fn run_with_small_stack<F: FnOnce() + Send + 'static>(name: &str, f: F) {
    let (tx, rx) = mpsc::channel();
    let handle = thread::Builder::new()
        .name(name.into())
        .stack_size(512 * 1024)
        .spawn(move || {
            f();
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|e| panic!("timed out `{name}`: {e}"));
    handle.join().unwrap_or_else(|_| panic!("thread `{name}` panicked"));
}

fn seed_images_session() -> Session {
    let mut s = session_with("Images", vec![xy_sheet("xy-1", "XY", "X", &[1.0, 2.0, 3.0], &[("Y", &[10.0, 25.0, 40.0])])]);
    run_wire_as_typed(
        &mut s,
        &[
            ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "xy-1", "kind": "xy" })),
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Composite Fig" })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-1", "panel_id": "panel-graph", "kind": "graph", "graph_sheet_id": "g-2", "bounds_pt": [20.0, 20.0, 180.0, 130.0] }),
            ),
        ],
    );
    s
}

fn seed_column_doc() -> ProjectDocument {
    session_with(
        "R13 Phase A",
        vec![col_sheet("d-col", "Groups", &[("A", &[10.0, 12.0, 11.0, 13.0]), ("B", &[24.0, 26.0, 25.0, 27.0]), ("C", &[40.0, 44.0, 42.0, 46.0])])],
    )
    .document()
    .clone()
}

fn seed_preset_session() -> Session {
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-1", "title": "XY", "kind": "xy", "cols": 2, "rows": 4, "replicates": 2 })),
            ("sheet.createData", json!({ "sheet_id": "grp-1", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 3 })),
            ("sheet.createData", json!({ "sheet_id": "col-1", "title": "Column", "kind": "column", "cols": 2, "rows": 5 })),
            ("sheet.createData", json!({ "sheet_id": "surv-1", "title": "Survival", "kind": "survival", "cols": 2, "rows": 4 })),
        ],
    );
    s
}

fn seed_two_group_col(id: &str) -> DataSheet {
    col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
}

fn seed_xy_grid(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> DataSheet {
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows).unwrap();
    let subs = y_sub.subcolumn_count();
    for r in 0..rows {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        for c in 0..data_sets {
            for s in 0..subs {
                xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
            }
        }
    }
    DataSheet::new(id, title, TableArchetype::Xy(xy)).unwrap()
}

// ---------------------------------------------------------------------------
// Embedded image commands & rendering
// ---------------------------------------------------------------------------

#[test]
fn five_image_commands_sources_dedup_aspect_crop_border_zorder_and_undo() {
    let mut s = seed_images_session();
    let dir = TempWorkspace::new("cmds");
    let png_b64 = encode_base64(&encode_quadrant_png(80, 60));
    let jpg_path = dir.workdir.join("blot.jpg");
    fs::write(&jpg_path, encode_rgb_jpeg(64, 48)).unwrap();
    let tif_b64 = encode_base64(&encode_rgba_tiff(32, 32));

    let r1 = ok_cmd(
        &mut s,
        "graph.insertImage",
        json!({ "sheet_id": "g-1", "bytes_base64": png_b64, "bounds_pt": [20.0, 20.0, 80.0, 60.0], "border": { "width_pt": 1.5, "color": "#112233", "dash": "dashed" } }),
    );
    let asset_png_id = r1.payload["asset_id"].as_str().unwrap().to_owned();
    assert_eq!((&r1.payload["media_type"], &r1.payload["pixel_size"], s.document().image_assets.len()), (&json!("image/png"), &json!([80, 60]), 1));

    let r2 =
        ok_cmd(&mut s, "graph.insertImage", json!({ "sheet_id": "g-1", "path": jpg_path.to_string_lossy(), "bounds_pt": [120.0, 25.0, 64.0, 48.0] }));
    assert_eq!((&r2.payload["media_type"], s.document().image_assets.len()), (&json!("image/jpeg"), 2));

    let ann_idx = r1.payload["annotation_index"].as_u64().unwrap();
    ok_cmd(&mut s, "graph.updateImage", json!({ "sheet_id": "g-1", "annotation_index": ann_idx, "width_pt": 40.0 }));
    let GraphAnnotation::EmbeddedImage { bounds_pt, .. } = &gs(&s, "g-1").spec.annotations[ann_idx as usize] else {
        panic!("expected EmbeddedImage")
    };
    assert!((bounds_pt.width - 40.0).abs() < 1e-9 && (bounds_pt.height - 30.0).abs() < 1e-9);

    ok_cmd(
        &mut s,
        "graph.updateImage",
        json!({ "sheet_id": "g-1", "annotation_index": ann_idx, "lock_aspect_ratio": false, "width_pt": 100.0, "rotation_deg": 22.5, "crop": { "left_pt": 4.0, "right_pt": 6.0, "top_pt": 2.0, "bottom_pt": 4.0 }, "border": null }),
    );
    let GraphAnnotation::EmbeddedImage { bounds_pt, rotation_deg, lock_aspect_ratio, crop, border, .. } =
        &gs(&s, "g-1").spec.annotations[ann_idx as usize]
    else {
        panic!("expected EmbeddedImage")
    };
    assert!(
        !*lock_aspect_ratio
            && (bounds_pt.width - 100.0).abs() < 1e-9
            && (bounds_pt.height - 30.0).abs() < 1e-9
            && (*rotation_deg - 22.5).abs() < 1e-9
            && (crop.left_pt - 4.0).abs() < 1e-9
            && (crop.bottom_pt - 4.0).abs() < 1e-9
            && border.is_none()
    );

    let l1 = ok_cmd(
        &mut s,
        "layout.insertImage",
        json!({ "sheet_id": "lay-1", "panel_id": "img-reused", "asset_id": asset_png_id, "bounds_pt": [15.0, 160.0, 60.0, 45.0], "badge_override": "B" }),
    );
    assert_eq!((&l1.payload["panel_id"], s.document().image_assets.len()), (&json!("img-reused"), 2));

    let p_g = ok_cmd(&mut s, "edit.pasteImage", json!({ "target_sheet_id": "g-1", "bytes_base64": tif_b64, "bounds_pt": [30.0, 90.0, 32.0, 32.0] }));
    assert_eq!((&p_g.payload["media_type"], s.document().image_assets.len()), (&json!("image/tiff"), 3));
    let p_l = ok_cmd(
        &mut s,
        "edit.pasteImage",
        json!({ "target_sheet_id": "lay-1", "panel_id": "img-pasted", "asset_id": asset_png_id, "bounds_pt": [90.0, 160.0, 40.0, 30.0], "badge_override": "C" }),
    );
    assert_eq!(p_l.payload["panel_id"], "img-pasted");

    ok_cmd(
        &mut s,
        "layout.updateImage",
        json!({ "sheet_id": "lay-1", "panel_id": "img-pasted", "height_pt": 60.0, "rotation_deg": -15.0, "crop": { "left_pt": 2.0, "top_pt": 3.0 }, "border": { "width_pt": 2.0, "color": "#AA1100", "dash": "dotted" }, "badge_override": null }),
    );
    let pasted = ls(&s, "lay-1").spec.items.iter().find(|it| it.id() == "img-pasted").unwrap();
    let LayoutItem::EmbeddedImage { bounds_pt: lb, badge_override, border: lborder, rotation_deg: lrot, .. } = pasted else {
        panic!("expected EmbeddedImage")
    };
    assert!(
        (lb.height - 60.0).abs() < 1e-9
            && (lb.width - 80.0).abs() < 1e-9
            && (*lrot + 15.0).abs() < 1e-9
            && badge_override.is_none()
            && lborder.is_some()
    );

    assert_eq!(ls(&s, "lay-1").spec.items.iter().position(|it| it.id() == "img-pasted"), Some(2));
    ok_cmd(&mut s, "layout.reorderPanel", json!({ "sheet_id": "lay-1", "panel_index": 2, "action": "send_to_back" }));
    assert_eq!(ls(&s, "lay-1").spec.items[0].id(), "img-pasted");
    ok_typed(&mut s, undo_cmd());
    assert_eq!(ls(&s, "lay-1").spec.items[2].id(), "img-pasted");
    ok_typed(&mut s, redo_cmd());
    assert_eq!(ls(&s, "lay-1").spec.items[0].id(), "img-pasted");
}

#[test]
fn image_commands_reject_urls_svg_unknown_fields_and_workdir_escapes() {
    let ws = TempWorkspace::new("policy");
    let png_bytes = encode_quadrant_png(16, 12);
    let (inside_png, inside_svg, outside_png) = (ws.workdir.join("sub").join("ok.png"), ws.workdir.join("bad.svg"), ws.outside.join("secret.png"));
    fs::create_dir_all(inside_png.parent().unwrap()).unwrap();
    fs::write(&inside_png, &png_bytes).unwrap();
    fs::write(&inside_svg, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();
    fs::write(&outside_png, &png_bytes).unwrap();

    let mut s = seed_images_session().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    let mut s_plain = seed_images_session();
    let targets =
        [("graph.insertImage", "sheet_id", "g-1"), ("layout.insertImage", "sheet_id", "lay-1"), ("edit.pasteImage", "target_sheet_id", "g-1")];
    for (cmd, key, target) in targets {
        for bad_url in ["https://example.com/x.png", "http://127.0.0.1/x.png", "file:///tmp/x.png", "data:image/png;base64,AA=="] {
            let _ = assert_bad_input(&mut s_plain, cmd, json!({ (key): target, "path": bad_url }));
            let err_wd = err_cmd(&mut s, cmd, json!({ (key): target, "path": bad_url }));
            assert!(
                matches!(err_wd.code, ErrorCode::BadInput | ErrorCode::IoError | ErrorCode::PathEscape),
                "{cmd} `{bad_url}` -> {:?}",
                err_wd.code
            );
        }
    }

    assert!(
        assert_bad_input(
            &mut s,
            "graph.insertImage",
            json!({ "sheet_id": "g-1", "bytes_base64": encode_base64(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>") })
        )
        .to_string()
        .to_ascii_lowercase()
        .contains("permissive-only")
    );
    assert!(
        assert_bad_input(&mut s, "layout.insertImage", json!({ "sheet_id": "lay-1", "path": "bad.svg" }))
            .to_string()
            .to_ascii_lowercase()
            .contains("permissive-only")
    );

    let b64 = encode_base64(&png_bytes);
    assert_bad_inputs(
        &mut s,
        &[
            ("graph.insertImage", json!({ "sheet_id": "g-1", "bytes_base64": b64, "extra_bogus": 1 })),
            ("edit.pasteImage", json!({ "target_sheet_id": "lay-1", "path": "sub/ok.png", "bytes_base64": b64 })),
        ],
    );
    ok_cmd(&mut s, "graph.insertImage", json!({ "sheet_id": "g-1", "path": "sub/ok.png", "bounds_pt": [10.0, 10.0, 20.0, 15.0] }));
    assert_bad_input(&mut s, "graph.updateImage", json!({ "sheet_id": "g-1", "annotation_index": 0, "crop": { "left_pt": 12.0, "right_pt": 10.0 } }));

    let mut escapes = vec![String::from("../outside/secret.png"), outside_png.to_string_lossy().into_owned()];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_png, ws.workdir.join("link_escape.png")).unwrap();
        escapes.push(String::from("link_escape.png"));
    }
    for esc in &escapes {
        for (cmd, key, target) in targets {
            assert_err_code(&mut s, cmd, json!({ (key): target, "path": esc }), ErrorCode::PathEscape);
        }
    }
}

#[test]
fn embedded_images_render_deterministically_across_rgba_svg_pdf_and_emf() {
    let mut s = seed_images_session();
    let (png_b64, jpg_b64, tif_b64) =
        (encode_base64(&encode_quadrant_png(64, 48)), encode_base64(&encode_rgb_jpeg(48, 36)), encode_base64(&encode_rgba_tiff(40, 40)));
    run_cmds(
        &mut s,
        &[
            (
                "graph.insertImage",
                json!({ "sheet_id": "g-1", "bytes_base64": png_b64, "bounds_pt": [40.0, 40.0, 80.0, 60.0], "rotation_deg": 0.0, "border": { "width_pt": 1.0, "color": "#000000", "dash": "solid" } }),
            ),
            ("graph.insertImage", json!({ "sheet_id": "g-1", "bytes_base64": jpg_b64, "bounds_pt": [140.0, 40.0, 48.0, 36.0] })),
            (
                "layout.insertImage",
                json!({ "sheet_id": "lay-1", "panel_id": "lay-png", "bytes_base64": png_b64, "bounds_pt": [220.0, 20.0, 80.0, 60.0], "rotation_deg": 20.0, "crop": { "left_pt": 8.0, "top_pt": 6.0 } }),
            ),
            (
                "layout.insertImage",
                json!({ "sheet_id": "lay-1", "panel_id": "lay-tif", "bytes_base64": tif_b64, "bounds_pt": [220.0, 90.0, 50.0, 50.0] }),
            ),
        ],
    );

    let exp_b64 = |sess: &mut Session, cmd: &str, params: Value| decode_base64(ok_cmd(sess, cmd, params).payload["base64"].as_str().unwrap());
    assert_eq!(
        exp_b64(&mut s, "export.png", json!({ "sheet_id": "g-1", "width_px": 300, "height_px": 220, "dpi": 72 })),
        exp_b64(&mut s, "export.png", json!({ "sheet_id": "g-1", "width_px": 300, "height_px": 220, "dpi": 72 }))
    );

    let spec = RenderTargetSpec { width_px: 360, height_px: 260, dpi: 72 };
    let scene_base = s.render_sheet_scene(&SheetId::new("g-1")).unwrap();
    let raster_base = render_scene(&scene_base, spec).unwrap();
    let (tl_x, tl_y) = ((60.0 / scene_base.width_pt * 360.0) as u32, (52.0 / scene_base.height_pt * 260.0) as u32);
    let px = |img: &curvebook_render::RasterImage| -> [u8; 4] {
        let idx = ((tl_y * img.width_px + tl_x) * 4) as usize;
        [img.rgba[idx], img.rgba[idx + 1], img.rgba[idx + 2], img.rgba[idx + 3]]
    };
    let p_tl = px(&raster_base);
    assert!(p_tl[0] > p_tl[1] + 40 && p_tl[1] > 50, "alpha blend failed: {p_tl:?}");

    ok_cmd(&mut s, "graph.updateImage", json!({ "sheet_id": "g-1", "annotation_index": 0, "crop": { "left_pt": 35.0, "top_pt": 25.0 } }));
    let raster_cropped = render_scene(&s.render_sheet_scene(&SheetId::new("g-1")).unwrap(), spec).unwrap();
    assert_ne!(raster_cropped.rgba, raster_base.rgba);
    let p_tl_c = px(&raster_cropped);
    assert!(p_tl_c[0] > 230 && p_tl_c[1] > 230, "cropped region not paper: {p_tl_c:?}");

    ok_cmd(
        &mut s,
        "graph.updateImage",
        json!({ "sheet_id": "g-1", "annotation_index": 0, "crop": { "left_pt": 0.0, "top_pt": 0.0 }, "rotation_deg": 90.0 }),
    );
    assert_ne!(render_scene(&s.render_sheet_scene(&SheetId::new("g-1")).unwrap(), spec).unwrap().rgba, raster_base.rgba);

    for target in ["g-1", "lay-1"] {
        let s1 = ok_cmd(&mut s, "export.svg", json!({ "sheet_id": target }));
        let s2 = ok_cmd(&mut s, "export.svg", json!({ "sheet_id": target }));
        let svg_txt = s1.payload["svg"].as_str().unwrap();
        assert_eq!(svg_txt, s2.payload["svg"].as_str().unwrap());
        validate_svg_structure(svg_txt).unwrap();
        assert!(svg_txt.contains("<image ") && svg_txt.contains("data:image/png;base64,") && svg_txt.contains("rotate("));

        let b1 = exp_b64(&mut s, "export.pdf", json!({ "sheet_id": target }));
        assert_eq!(b1, exp_b64(&mut s, "export.pdf", json!({ "sheet_id": target })));
        let text = String::from_utf8_lossy(&b1);
        assert!(
            text.starts_with("%PDF-1.7\n")
                && text.contains("/XObject")
                && text.contains("/Subtype /Image")
                && text.contains("/SMask")
                && text.contains("/FlateDecode")
        );
    }
    let scene_lay = s.render_sheet_scene(&SheetId::new("lay-1")).unwrap();
    assert!(render_svg(&scene_lay, &SvgExportOptions::default()).unwrap().contains("<clipPath"));
    for (cs, marker) in [(PdfColorSpace::Grayscale, "/DeviceGray"), (PdfColorSpace::Cmyk, "/DeviceCMYK")] {
        let opts = PdfExportOptions { color_space: cs, ..PdfExportOptions::default() };
        let b1 = render_pdf(&scene_lay, &opts).unwrap();
        assert_eq!(b1, render_pdf(&scene_lay, &opts).unwrap());
        assert!(String::from_utf8_lossy(&b1).contains(marker));
    }
    for (cmd_id, sheet_id) in [("graph.exportEmf", "g-1"), ("layout.exportEmf", "lay-1")] {
        let e1 = exp_b64(&mut s, cmd_id, json!({ "sheet_id": sheet_id }));
        assert_eq!(e1, exp_b64(&mut s, cmd_id, json!({ "sheet_id": sheet_id })));
        assert!(e1.len() >= 88 && &e1[40..44] == b" EMF" && (find_emf_record(&e1, 81) || find_emf_record(&e1, 114)));
    }
}

// ---------------------------------------------------------------------------
// Batch graph & layout commands
// ---------------------------------------------------------------------------

#[test]
fn graph_create_one_per_data_set_y_title_atomic_cap_and_undo() {
    let mut session = Session::from_document(seed_column_doc());
    let res = ok_cmd(
        &mut session,
        "graph.create",
        json!({ "data_sheet_id": "d-col", "one_per_data_set": true, "y_axis_title": "Normalized Signal", "kind": "column" }),
    );
    assert_eq!(res.payload["created_count"], 3);
    let ids = res.payload["sheet_ids"].as_array().unwrap();
    assert_eq!(ids.len(), 3);
    for (idx, v) in ids.iter().enumerate() {
        let g = gs(&session, v.as_str().unwrap());
        assert_eq!((g.spec.series.len(), g.spec.series[0].data_set_index, g.spec.y_axis.title.as_str()), (1, idx, "Normalized Signal"));
        assert!(!g.title.is_empty(), "navigator graph.title should be populated");
        assert!(g.spec.title.is_empty(), "figure paper spec.title must stay empty when params.title is None (§2.1)");
        assert!(!g.spec.custom_title);
    }
    assert_eq!(session.document().graph_sheets.len(), 3);
    ok_typed(&mut session, undo_cmd());
    assert_eq!(session.document().graph_sheets.len(), 0);
    ok_typed(&mut session, redo_cmd());
    assert_eq!(session.document().graph_sheets.len(), 3);

    let mut capped_doc = seed_column_doc();
    fill_to_cap(&mut capped_doc, 2);
    let mut capped_sess = Session::from_document(capped_doc);
    let before = capped_sess.document().total_sheet_count();
    assert_err_code(&mut capped_sess, "graph.create", json!({ "data_sheet_id": "d-col", "one_per_data_set": true }), ErrorCode::ResourceLimit);
    assert_eq!(capped_sess.document().total_sheet_count(), before);
}

#[test]
fn graph_apply_style_from_batch_skips_donor_atomic_and_single_undo() {
    let mut session = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-donor", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-t1", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-t2", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.setSpec", json!({ "sheet_id": "g-donor", "paper_fill": "#F2F4F8" })),
            ("graph.setAxes", json!({ "sheet_id": "g-donor", "axis": "y", "tick_direction": "inside", "show_tick_labels": false })),
        ],
    );
    assert_err_code(
        &mut session,
        "graph.applyStyleFrom",
        json!({ "donor_sheet_id": "g-donor", "target_sheet_ids": ["g-t1", "missing-target"] }),
        ErrorCode::NotFound,
    );
    assert!(gs(&session, "g-t1").spec.y_axis.show_tick_labels);

    let out = ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "donor_sheet_id": "g-donor", "target_sheet_ids": ["g-donor", "g-t1", "g-t2"] }));
    assert_eq!((&out.payload["skipped_sheet_ids"], &out.payload["applied_sheet_ids"]), (&json!(["g-donor"]), &json!(["g-t1", "g-t2"])));
    assert!(!gs(&session, "g-t1").spec.y_axis.show_tick_labels && !gs(&session, "g-t2").spec.y_axis.show_tick_labels);
    ok_typed(&mut session, undo_cmd());
    assert!(gs(&session, "g-t1").spec.y_axis.show_tick_labels && gs(&session, "g-t2").spec.y_axis.show_tick_labels);
}

#[test]
fn graph_set_spec_axes_and_series_cover_all_r13_fields() {
    let mut session = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-xy", "title": "XY", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2 })),
            ("sheet.createData", json!({ "sheet_id": "d-surv", "title": "Surv", "kind": "survival", "cols": 2, "rows": 3 })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "d-xy", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-surv", "data_sheet_id": "d-surv", "kind": "survival" })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g-xy", "paper_fill": null, "orientation": "horizontal", "forest_show_pooled_diamond": false, "heatmap_labels": { "row_labels": "row_numbers", "column_labels": "column_letters", "column_angle": "vertical_90" } }),
            ),
            (
                "graph.setAxes",
                json!({ "sheet_id": "g-xy", "x_axis": { "tick_direction": "both", "show_tick_labels": false, "tick_format": "absolute_decimal" } }),
            ),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-xy", "all_series": true, "offset": { "x_data": 0.25, "x_pt": 6.0, "y_pt": -4.0 }, "bar_width_pt": 16.0, "show_raw_data": false, "replicate_lines": "individual_replicate_trajectories", "alpha": 0.5 }),
            ),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-surv", "all_series": true, "display_metric": "percent_cumulative_event", "staircase": false, "error_display": "sem" }),
            ),
        ],
    );

    let g_xy = gs(&session, "g-xy");
    assert_eq!(
        (
            g_xy.spec.paper_fill,
            g_xy.spec.orientation,
            g_xy.spec.forest_show_pooled_diamond,
            g_xy.spec.heatmap_labels.row_labels,
            g_xy.spec.heatmap_labels.column_labels,
            g_xy.spec.heatmap_labels.column_angle,
            g_xy.spec.x_axis.tick_direction,
            g_xy.spec.x_axis.show_tick_labels,
            g_xy.spec.x_axis.tick_format
        ),
        (
            None,
            CartesianOrientation::Horizontal,
            false,
            HeatmapRowLabelMode::RowNumbers,
            HeatmapColumnLabelMode::ColumnLetters,
            HeatmapColumnLabelAngle::Vertical90,
            TickDirection::Both,
            false,
            TickLabelFormat::AbsoluteDecimal
        )
    );
    for s in &g_xy.spec.series {
        assert!(
            (s.offset.x_data - 0.25).abs() < 1e-9
                && (s.offset.x_pt - 6.0).abs() < 1e-9
                && (s.offset.y_pt + 4.0).abs() < 1e-9
                && s.bar_width_override_pt == Some(16.0)
                && !s.show_raw_data
        );
        if let GraphicalDataObject::ScatterAndLine { replicate_lines, line, .. } = s.gdo {
            assert_eq!((replicate_lines, line.unwrap().color.a), (ReplicateLineMode::IndividualReplicateTrajectories, 128));
        }
    }
    let GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, .. } = gs(&session, "g-surv").spec.series[0].gdo else {
        panic!("expected KaplanMeierStep GDO")
    };
    assert_eq!((display_metric, staircase, error_display), (SurvivalDisplayMetric::PercentCumulativeEvent, false, Some(ErrorBarMetric::Sem)));
}

#[test]
fn transform_run_create_graph_reactive_undo_and_atomic_cap() {
    let mut session = Session::from_document(seed_column_doc());
    let out = ok_cmd(
        &mut session,
        "transform.run",
        json!({ "sheet_id": "res-norm", "source_sheet_id": "d-col", "kind": "normalize", "create_graph": true, "graph_sheet_id": "g-norm" }),
    );
    assert_eq!((&out.payload["graph_sheet_id"], gs(&session, "g-norm").spec.primary_source_sheet_id.as_str()), (&json!("g-norm"), "res-norm"));
    assert!(compile_graph(gs(&session, "g-norm"), session.document()).is_ok());

    ok_typed(&mut session, undo_cmd());
    assert!(
        session.document().result_sheet(&SheetId::new("res-norm")).is_none() && session.document().graph_sheet(&SheetId::new("g-norm")).is_none()
    );
    ok_typed(&mut session, redo_cmd());
    assert!(session.document().graph_sheet(&SheetId::new("g-norm")).is_some());

    let mut capped_doc = seed_column_doc();
    fill_to_cap(&mut capped_doc, 1);
    let mut capped = Session::from_document(capped_doc);
    let before = capped.document().total_sheet_count();
    assert_err_code(
        &mut capped,
        "transform.run",
        json!({ "sheet_id": "res-over", "source_sheet_id": "d-col", "kind": "normalize", "create_graph": true }),
        ErrorCode::ResourceLimit,
    );
    assert_eq!(capped.document().total_sheet_count(), before);
}

#[test]
fn edit_paste_result_table_renders_across_png_svg_pdf_and_updates_on_upstream_edit() {
    let mut session = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "d-col", "kind": "one_way_anova" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "d-col", "kind": "column" })),
            ("layout.create", json!({ "sheet_id": "lay-tbl", "preset": "double_column" })),
            (
                "edit.pasteResultTable",
                json!({ "source_sheet_id": "res-anova", "target_sheet_id": "g-col", "bounds_pt": [60.0, 30.0, 260.0, 120.0], "transpose": true, "style": { "bold_headers": true, "outer_border_width_pt": 1.0, "border_color": "#202020" } }),
            ),
            (
                "edit.pasteResultTable",
                json!({ "source_sheet_id": "res-anova", "target_sheet_id": "lay-tbl", "bounds_pt": [20.0, 20.0, 320.0, 140.0], "panel_id": "p-anova-tbl" }),
            ),
        ],
    );

    let g_scene = compile_graph(gs(&session, "g-col"), session.document()).unwrap();
    let l_scene = compile_layout(ls(&session, "lay-tbl"), session.document()).unwrap();
    for scene in [&g_scene, &l_scene] {
        assert!(
            encode_png(&render_scene(scene, RenderTargetSpec { width_px: 360, height_px: 220, dpi: 96 }).unwrap())
                .unwrap()
                .starts_with(b"\x89PNG\r\n\x1a\n")
        );
        let svg = render_svg(scene, &SvgExportOptions::default()).unwrap();
        validate_svg_structure(&svg).unwrap();
        assert!(svg.contains("<text") && render_pdf(scene, &PdfExportOptions::default()).unwrap().starts_with(b"%PDF-1.7"));
    }

    let svg_before = render_svg(&g_scene, &SvgExportOptions::default()).unwrap();
    ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d-col", "edits": [{ "row": 0, "col": 2, "value": 999.0 }] }));
    assert_ne!(svg_before, render_svg(&compile_graph(gs(&session, "g-col"), session.document()).unwrap(), &SvgExportOptions::default()).unwrap());

    ok_typed(&mut session, undo_cmd());
    ok_typed(&mut session, undo_cmd());
    assert!(ls(&session, "lay-tbl").spec.items.is_empty());
    ok_typed(&mut session, redo_cmd());
    assert_eq!(ls(&session, "lay-tbl").spec.items.len(), 1);
}

#[test]
fn layout_equalize_scaling_and_reorder_panel_with_undo_redo() {
    let mut session = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "d-col", "kind": "column" })),
            ("layout.create", json!({ "sheet_id": "lay-eq", "preset": "double_column" })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-eq", "panel_id": "p1", "kind": "graph", "graph_sheet_id": "g-1", "bounds_pt": [10.0, 10.0, 240.0, 160.0] }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-eq", "panel_id": "p2", "kind": "graph", "graph_sheet_id": "g-2", "bounds_pt": [260.0, 10.0, 140.0, 95.0] }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "kind": "text", "markdown": "FrontLabel", "bounds_pt": [30.0, 30.0, 90.0, 24.0] }),
            ),
        ],
    );

    for eq_params in [
        json!({ "sheet_id": "lay-eq", "mode": "match_smallest" }),
        json!({ "sheet_id": "lay-eq", "mode": "match_largest" }),
        json!({ "sheet_id": "lay-eq", "mode": "explicit_percent", "percent": 60.0 }),
    ] {
        let out = ok_cmd(&mut session, "layout.equalizeScaling", eq_params);
        let panels = out.payload["panels"].as_array().unwrap();
        assert!((panels[0]["rendered_plot_width_pt"].as_f64().unwrap() - panels[1]["rendered_plot_width_pt"].as_f64().unwrap()).abs() <= 0.25);
        let (sub0, sub1) =
            (compile_graph(gs(&session, "g-1"), session.document()).unwrap(), compile_graph(gs(&session, "g-2"), session.document()).unwrap());
        let [LayoutItem::LiveGraph { bounds_pt: b0, scale_percent: sp0, .. }, LayoutItem::LiveGraph { bounds_pt: b1, scale_percent: sp1, .. }, _] =
            &ls(&session, "lay-eq").spec.items[..]
        else {
            panic!("expected 3 items")
        };
        let eff0 = (b0.width / sub0.width_pt).min(b0.height / sub0.height_pt) * (sp0 / 100.0);
        let eff1 = (b1.width / sub1.width_pt).min(b1.height / sub1.height_pt) * (sp1 / 100.0);
        assert!((sub0.plot_rect_pt.width * eff0 - sub1.plot_rect_pt.width * eff1).abs() <= 0.25);
    }

    let callout_pos =
        |s: &Session| ls(s, "lay-eq").spec.items.iter().position(|it| matches!(it, LayoutItem::TextCallout { id, .. } if id == "p3-callout"));
    let front_label_prim = |s: &Session| {
        compile_layout(ls(s, "lay-eq"), s.document())
            .unwrap()
            .primitives
            .iter()
            .position(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "FrontLabel"))
            .unwrap()
    };

    ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "send_to_back" }));
    let idx_back = front_label_prim(&session);
    ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_index": 0, "action": "bring_to_front" }));
    assert!(front_label_prim(&session) > idx_back);

    ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "send_backward" }));
    assert_eq!(callout_pos(&session), Some(1));
    ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "bring_forward" }));
    assert_eq!(callout_pos(&session), Some(2));
    ok_typed(&mut session, undo_cmd());
    assert_eq!(callout_pos(&session), Some(1));
    ok_typed(&mut session, redo_cmd());
    assert_eq!(callout_pos(&session), Some(2));
}

// ---------------------------------------------------------------------------
// Sheet delete pruning, cycle guards, ref validation, and title limits
// ---------------------------------------------------------------------------

#[test]
fn rv61_sheet_delete_checks_and_prunes_result_backed_graph_overlays_and_annotations() {
    let mut doc = ProjectDocument::new("RV-61 Graph Result Deps").unwrap();
    let ds_xy = xy_sheet("d-xy", "XY Data", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.1, 3.9, 6.2, 8.0])]);
    let ds_col = col_sheet("d-col", "Col Data", &[("A", &[10.0, 11.0, 12.0]), ("B", &[20.0, 21.0, 22.0]), ("C", &[30.0, 31.0, 32.0])]);

    let mut gspec = GraphSpec::default_for_data_sheet(&ds_col);
    gspec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-fit"),
        sample_segments: 128,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    gspec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-anova"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 9.0,
        bracket_step_pt: 14.0,
    });
    gspec.compact_letter_display = Some(CompactLetterDisplaySpec::new("res-anova"));
    gspec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
    gspec.annotations = vec![
        GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("res-anova"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 60.0),
            selected_rows: None,
            selected_cols: None,
            style: Default::default(),
        },
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-fit"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(20.0, 20.0, 120.0, 40.0),
            font_size_pt: 10.0,
            bordered: true,
        },
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(5.0, 5.0, 80.0, 20.0), markdown: "Keep me".into(), bordered: false },
    ];

    doc.add_data_sheet(ds_xy).unwrap();
    doc.add_data_sheet(ds_col).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new("res-fit", "d-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-anova", "d-col", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap()).unwrap(),
    )
    .unwrap();
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-1"),
        title: "Combined Plot".into(),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();
    dag::recalculate_project(&mut doc).unwrap();
    assert_eq!(doc.upstream_dependencies(&SheetId::new("g-1")), vec![SheetId::new("d-col"), SheetId::new("res-anova"), SheetId::new("res-fit")]);

    let mut session = Session::from_document(doc);
    for rid in ["res-fit", "res-anova"] {
        assert!(
            assert_err_code(&mut session, "sheet.delete", json!({ "sheet_id": rid, "cascade": false }), ErrorCode::Conflict)
                .message()
                .contains("g-1")
        );
    }

    ok_cmd(&mut session, "sheet.delete", json!({ "sheet_id": "res-fit", "cascade": true }));
    let g1 = gs(&session, "g-1");
    assert!(
        g1.spec.series[0].regression_overlay.is_none()
            && g1.spec.comparisons.len() == 1
            && g1.spec.compact_letter_display.is_some()
            && g1.spec.annotations.len() == 2
    );
    assert_eq!(session.document().upstream_dependencies(&SheetId::new("g-1")), vec![SheetId::new("d-col"), SheetId::new("res-anova")]);

    ok_cmd(&mut session, "sheet.delete", json!({ "sheet_id": "res-anova", "cascade": true }));
    let g2 = gs(&session, "g-1");
    assert!(
        g2.spec.comparisons.is_empty()
            && g2.spec.compact_letter_display.is_none()
            && g2.spec.pairwise_display_mode == PairwiseDisplayMode::BracketsOnly
            && g2.spec.annotations.len() == 1
    );
    assert!(matches!(&g2.spec.annotations[0], GraphAnnotation::TextBox { markdown, .. } if markdown == "Keep me"));
    assert_eq!(session.document().upstream_dependencies(&SheetId::new("g-1")), vec![SheetId::new("d-col")]);

    ok_cmd(&mut session, "sheet.delete", json!({ "sheet_id": "d-col", "cascade": true }));
    assert!(session.document().graph_sheet(&SheetId::new("g-1")).is_none());
}

#[test]
fn r1_s07_10_duplicate_family_and_clone_pipeline_terminate_on_self_and_mutual_graph_cycles() {
    run_with_small_stack("s07-10-self-graph", || {
        let mut base = Session::new();
        ok_cmd(&mut base, "sheet.createData", json!({ "sheet_id": "d", "graph_sheet_id": "g" }));
        let mut doc = base.document().clone();
        doc.graph_sheets[0].spec.primary_source_sheet_id = "g".into();
        let mut session = Session::from_document(doc);
        assert_err_cases(
            &mut session,
            &[
                ("sheet.duplicateFamily", json!({ "sheet_id": "g" }), ErrorCode::CycleDetected),
                ("sheet.clonePipeline", json!({ "sheet_id": "g" }), ErrorCode::CycleDetected),
            ],
        );
    });

    run_with_small_stack("s07-10-mutual-graphs", || {
        let mut doc = ProjectDocument::new("Mutual Graphs").unwrap();
        let d = col_sheet("d1", "d1", &[("A", &[]), ("B", &[])]);
        let (mut g1, mut g2) = (GraphSheet::new_uninitialized_for_data("g1", &d).unwrap(), GraphSheet::new_uninitialized_for_data("g2", &d).unwrap());
        g1.spec.primary_source_sheet_id = SheetId::new("g2");
        g2.spec.primary_source_sheet_id = SheetId::new("g1");
        doc.add_data_sheet(d).unwrap();
        doc.add_graph_sheet(g1).unwrap();
        doc.add_graph_sheet(g2).unwrap();
        let mut session = Session::from_document(doc);
        assert_err_code(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "g1" }), ErrorCode::CycleDetected);
    });
}

#[test]
fn r1_s07_10_duplicate_family_terminates_on_layout_and_mixed_cycles_while_allowing_valid_fallback() {
    run_with_small_stack("s07-10-layout-and-mixed", || {
        let mut doc = ProjectDocument::new("Layout Cycle").unwrap();
        let d = col_sheet("d1", "d1", &[("A", &[]), ("B", &[])]);
        let mut g1 = GraphSheet::new_uninitialized_for_data("g1", &d).unwrap();
        g1.spec.primary_source_sheet_id = SheetId::new("l1");
        let l1 = LayoutSheet::new("l1", "L1", LayoutSpec { items: vec![live_graph_item("p1", "g1")], ..Default::default() }).unwrap();
        let l2 = LayoutSheet::new("l2", "L2", LayoutSpec { items: vec![live_table_item("t2", "l3")], ..Default::default() }).unwrap();
        let l3 = LayoutSheet::new("l3", "L3", LayoutSpec { items: vec![live_table_item("t3", "l2")], ..Default::default() }).unwrap();
        let mut r1 = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
        r1.analysis.source_sheet_id = Some(SheetId::new("g_res"));
        let mut g_res = GraphSheet::new_uninitialized_for_data("g_res", &d).unwrap();
        g_res.spec.primary_source_sheet_id = SheetId::new("r1");

        doc.add_data_sheet(d).unwrap();
        doc.add_graph_sheet(g1).unwrap();
        doc.add_graph_sheet(g_res).unwrap();
        for l in [l1, l2, l3] {
            doc.add_layout_sheet(l).unwrap();
        }
        doc.add_result_sheet(r1).unwrap();

        let mut session = Session::from_document(doc);
        for sid in ["l1", "l2", "r1"] {
            assert_err_code(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": sid }), ErrorCode::CycleDetected);
        }
    });

    run_with_small_stack("s07-10-layout-fallback", || {
        let mut doc = ProjectDocument::new("Layout Fallback").unwrap();
        doc.add_data_sheet(col_sheet("d1", "d1", &[("A", &[]), ("B", &[])])).unwrap();
        doc.add_info_sheet(InfoSheet::new_preseeded("info_orphan", "Orphan Info").unwrap()).unwrap();
        let l_mixed = LayoutSheet::new(
            "l_mixed",
            "Mixed Layout",
            LayoutSpec { items: vec![live_table_item("bad", "info_orphan"), live_table_item("good", "d1")], ..Default::default() },
        )
        .unwrap();
        doc.add_layout_sheet(l_mixed).unwrap();
        let mut session = Session::from_document(doc);
        let outcome = ok_cmd(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "l_mixed", "prefix": "copy" }));
        assert_eq!(outcome.payload.get("source_sheet_id").and_then(Value::as_str), Some("d1"));
    });
}

#[test]
fn r1_s07_04_graph_and_layout_reject_self_refs_wrong_sections_and_cycles() {
    let dir = TempDir::new("s4a-eng");
    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 2, "rows": 3, "auto_info": true })),
            ("table.setCells", json!({ "sheet_id": "d", "rows": [[10.0, 20.0], [12.0, 24.0]] })),
            ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "title": "Main Graph" })),
            ("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d", "title": "Other Graph" })),
            ("layout.create", json!({ "sheet_id": "l", "title": "Main Layout" })),
            ("stats.run", json!({ "sheet_id": "res", "source_sheet_id": "d", "kind": "descriptive", "selected_data_sets": [0, 1] })),
        ],
    );
    let before_graph = gs(&session, "g").clone();
    let gdo = &before_graph.spec.series[0].gdo;

    assert_err_cases(
        &mut session,
        &[
            ("graph.setSpec", json!({ "sheet_id": "g", "primary_source_sheet_id": "g" }), ErrorCode::CycleDetected),
            ("graph.setSpec", json!({ "sheet_id": "g", "spec": { "primary_source_sheet_id": "g" } }), ErrorCode::CycleDetected),
            ("graph.setSpec", json!({ "sheet_id": "g", "spec": { "primary_source_sheet_id": "nope" } }), ErrorCode::NotFound),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g", "series": [{ "source_sheet_id": "g", "data_set_index": 0, "legend_label": null, "bind_to_right_y2": false, "gdo": gdo }] }),
                ErrorCode::CycleDetected,
            ),
            ("graph.setSeries", json!({ "sheet_id": "g", "series_index": 0, "source_sheet_id": "g" }), ErrorCode::CycleDetected),
            ("graph.setSeries", json!({ "sheet_id": "g", "series": [{ "source_sheet_id": "g", "data_set_index": 0 }] }), ErrorCode::CycleDetected),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g", "series_index": 0, "regression_overlay": { "result_sheet_id": "g", "sample_segments": 256, "show_confidence_band": false, "show_prediction_band": false, "shaded_ribbon": false } }),
                ErrorCode::CycleDetected,
            ),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g", "series": [{ "source_sheet_id": "d", "data_set_index": 0, "legend_label": null, "bind_to_right_y2": false, "gdo": gdo, "regression_overlay": { "result_sheet_id": "g", "sample_segments": 256, "show_confidence_band": false, "show_prediction_band": false, "shaded_ribbon": false } }] }),
                ErrorCode::CycleDetected,
            ),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g", "comparisons": [{ "result_sheet_id": "g", "group_a": 0, "group_b": 1, "style": "Square", "label_mode": "SummaryStars", "hide_if_non_significant": false, "stroke_width_pt": 1.0, "font_size_pt": 9.0, "bracket_step_pt": 10.0 }] }),
                ErrorCode::CycleDetected,
            ),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g", "annotations": [{ "EmbeddedResultTable": { "result_sheet_id": "g", "tab_id": null, "bounds_pt": { "x": 10.0, "y": 10.0, "width": 100.0, "height": 50.0 } } }] }),
                ErrorCode::CycleDetected,
            ),
            ("graph.setSpec", json!({ "sheet_id": "g", "spec": { "title": "Fit {{result:g:mean}}" } }), ErrorCode::CycleDetected),
            ("graph.setAxes", json!({ "sheet_id": "g", "axis": "y", "title": "Y {{info:g:dose}}" }), ErrorCode::CycleDetected),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g", "annotation": { "TextBox": { "bounds_pt": { "x": 5.0, "y": 5.0, "width": 80.0, "height": 20.0 }, "markdown": "{{result:g:EC50}}", "bordered": false } } }),
                ErrorCode::CycleDetected,
            ),
            ("graph.setSpec", json!({ "sheet_id": "g", "primary_source_sheet_id": "g2" }), ErrorCode::BadInput),
            ("graph.setSpec", json!({ "sheet_id": "g", "primary_source_sheet_id": "missing-sheet" }), ErrorCode::NotFound),
            (
                "layout.addPanel",
                json!({ "sheet_id": "l", "kind": "table", "source_sheet_id": "l", "bounds_pt": [10.0, 10.0, 100.0, 80.0] }),
                ErrorCode::CycleDetected,
            ),
            (
                "layout.setSpec",
                json!({ "sheet_id": "l", "items": [{ "LiveTable": { "id": "bad", "source_sheet_id": "g", "tab_id": null, "bounds_pt": { "x": 10.0, "y": 10.0, "width": 100.0, "height": 80.0 } } }] }),
                ErrorCode::BadInput,
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "l", "kind": "text", "markdown": "Bad {{info:l:key}}", "bounds_pt": [10.0, 10.0, 100.0, 40.0] }),
                ErrorCode::CycleDetected,
            ),
        ],
    );
    assert_ne!(
        err_cmd(&mut session, "graph.setRegressionOverlay", json!({ "sheet_id": "g", "series_index": 0, "result_sheet_id": "d" })).code,
        ErrorCode::CycleDetected
    );
    assert_eq!(gs(&session, "g").spec, before_graph.spec);
    let _ = save_and_reopen(&mut session, &dir.child("valid.curvebook"));

    let mut cycle_doc = ProjectDocument::new("Cycle").unwrap();
    cycle_doc.add_data_sheet(DataSheet::new("d", "D", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap()).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data("g", &cycle_doc.data_sheets[0]).unwrap();
    g.spec.primary_source_sheet_id = SheetId::new("res-cycle");
    cycle_doc.add_graph_sheet(g).unwrap();
    cycle_doc
        .add_result_sheet(
            ResultSheet::new(AnalysisSpec::new("res-cycle", "g", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap(),
        )
        .unwrap();
    assert_eq!(
        (dag::topological_order(&cycle_doc).unwrap_err().code, dag::recalculate_project(&mut cycle_doc).unwrap_err().code),
        (ErrorCode::CycleDetected, ErrorCode::CycleDetected)
    );
}

#[test]
fn r1_s07_09_title_validation_enforced_across_all_sheets_tables_graphs_and_layouts() {
    let dir = TempDir::new("s4a-eng");
    let (over_ascii, over_utf8, border_4095) = ("T".repeat(4097), "é".repeat(2049), "B".repeat(4095));
    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "d-xy", "title": "XY Data", "kind": "xy", "cols": 2, "replicates": 2, "rows": 3, "auto_info": true, "info_sheet_id": "i-1", "auto_graph": true, "graph_sheet_id": "g-1" }),
            ),
            ("table.setXCells", json!({ "sheet_id": "d-xy", "values": [1.0, 2.0] })),
            (
                "table.setCells",
                json!({ "sheet_id": "d-xy", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 20.0 }] }),
            ),
            ("stats.run", json!({ "sheet_id": "r-1", "source_sheet_id": "d-xy", "kind": "descriptive", "selected_data_sets": [0] })),
            ("layout.create", json!({ "sheet_id": "l-1", "title": "Layout Title" })),
            ("sheet.createData", json!({ "sheet_id": "d-grp", "title": "Grouped", "kind": "grouped", "cols": 2, "replicates": 2, "rows": 2 })),
            ("sheet.createData", json!({ "sheet_id": "d-nest", "title": "Nested", "kind": "nested", "cols": 2, "replicates": 2, "rows": 2 })),
            ("sheet.createData", json!({ "sheet_id": "d-mv", "title": "MV", "kind": "multiple_variables", "cols": 2, "rows": 2 })),
        ],
    );

    for sid in ["d-xy", "i-1", "r-1", "g-1", "l-1"] {
        assert_err_cases(
            &mut session,
            &[
                ("sheet.rename", json!({ "sheet_id": sid, "title": over_ascii }), ErrorCode::ResourceLimit),
                ("sheet.rename", json!({ "sheet_id": sid, "title": over_utf8 }), ErrorCode::ResourceLimit),
            ],
        );
    }
    assert_err_cases(
        &mut session,
        &[
            ("table.setGroupTitles", json!({ "sheet_id": "d-xy", "titles": ["GoodFirstCol", over_ascii] }), ErrorCode::ResourceLimit),
            ("table.setTitles", json!({ "sheet_id": "d-xy", "col": 0, "title": over_utf8 }), ErrorCode::ResourceLimit),
            ("table.setGroupTitles", json!({ "sheet_id": "d-xy", "x_title": over_ascii }), ErrorCode::ResourceLimit),
            ("table.setGroupTitles", json!({ "sheet_id": "d-grp", "row_factor_title": over_ascii }), ErrorCode::ResourceLimit),
            ("table.setGroupTitles", json!({ "sheet_id": "d-grp", "column_factor_title": over_utf8 }), ErrorCode::ResourceLimit),
            ("table.setSubcolumnTitles", json!({ "sheet_id": "d-nest", "col": 0, "titles": ["FirstSubOk", over_ascii] }), ErrorCode::ResourceLimit),
            ("table.setRowTitles", json!({ "sheet_id": "d-xy", "row": 0, "title": over_ascii }), ErrorCode::ResourceLimit),
            ("table.setCalculatedVariable", json!({ "sheet_id": "d-mv", "title": over_ascii, "formula": "1 + 1" }), ErrorCode::ResourceLimit),
            ("graph.create", json!({ "sheet_id": "g-bad", "data_sheet_id": "d-xy", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("graph.initialize", json!({ "sheet_id": "g-1", "title": over_utf8 }), ErrorCode::ResourceLimit),
            ("graph.setSpec", json!({ "sheet_id": "g-1", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("graph.setSpec", json!({ "sheet_id": "g-1", "spec": { "title": over_utf8 } }), ErrorCode::ResourceLimit),
            ("graph.setAxes", json!({ "sheet_id": "g-1", "axis": "x", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("layout.create", json!({ "sheet_id": "l-bad", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("layout.setSpec", json!({ "sheet_id": "l-1", "title": over_utf8 }), ErrorCode::ResourceLimit),
            ("table.importCsv", json!({ "sheet_id": "d-csv-bad", "csv": "A,B\n1,2\n", "title": over_ascii }), ErrorCode::ResourceLimit),
            (
                "table.importCsv",
                json!({ "sheet_id": "d-csv-bad-hdr", "csv": format!("{over_ascii},B\n1,2\n"), "has_header": true }),
                ErrorCode::ResourceLimit,
            ),
        ],
    );
    assert!(matches!(&ds(&session, "d-xy").archetype, TableArchetype::Xy(xy) if xy.data_sets[0].title != "GoodFirstCol"));
    assert!(matches!(&ds(&session, "d-nest").archetype, TableArchetype::Nested(nt) if nt.groups[0].subcolumn_titles[0] != "FirstSubOk"));
    assert!(
        session.document().graph_sheet(&SheetId::new("g-bad")).is_none() && session.document().data_sheet(&SheetId::new("d-csv-bad-hdr")).is_none()
    );

    // HV-629: derived titles (`Info`, `(Copy)`, `(Clone)`) from valid near-MAX_TITLE_BYTES titles clip safely to <= MAX_TITLE_BYTES,
    // while explicit oversized `title` overrides continue to be rejected with ResourceLimit.
    let info_ok =
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-4095-info", "title": border_4095, "kind": "column", "auto_info": true }));
    let paired_info_id = SheetId::new(info_ok.payload["info_sheet_id"].as_str().unwrap());
    assert!(session.document().info_sheet(&paired_info_id).unwrap().title.len() <= curvebook_doc::MAX_TITLE_BYTES);

    for (sid, copy_id) in [("d-xy", "d-copy"), ("i-1", "i-copy"), ("r-1", "r-copy"), ("g-1", "g-copy"), ("l-1", "l-copy")] {
        assert_err_code(
            &mut session,
            "sheet.duplicate",
            json!({ "sheet_id": sid, "new_sheet_id": copy_id, "title": over_ascii }),
            ErrorCode::ResourceLimit,
        );
        ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": sid, "title": border_4095 }));
        ok_cmd(&mut session, "sheet.duplicate", json!({ "sheet_id": sid, "new_sheet_id": copy_id }));
        assert!(session.document().sheet_section(&SheetId::new(copy_id)).is_some());
    }
    assert_err_code(
        &mut session,
        "sheet.duplicateFamily",
        json!({ "sheet_id": "d-xy", "new_sheet_id": "d-fam-bad", "title": over_ascii }),
        ErrorCode::ResourceLimit,
    );
    ok_cmd(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "d-xy", "new_sheet_id": "d-fam" }));
    assert!(session.document().data_sheet(&SheetId::new("d-fam")).unwrap().title.len() <= curvebook_doc::MAX_TITLE_BYTES);
    let _ = save_and_reopen(&mut session, &dir.child("titles.curvebook"));
}

// ---------------------------------------------------------------------------
// Model equation annotation, graph kinds, presets, and broken axis segments
// ---------------------------------------------------------------------------

#[test]
fn graph_add_annotation_model_equation_resize_clone_and_live_recalc() {
    let mut session = session_with(
        "Model Equation Workflow",
        vec![xy_sheet("xy-1", "Calibration", "X", &[0.0, 1.0, 2.0, 3.0, 4.0], &[("Linear Series", &[1.0, 3.0, 5.0, 7.0, 9.0])])],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("fit.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "xy-1", "kind": "linear" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy" })),
        ],
    );
    assert_err_code(
        &mut session,
        "graph.addAnnotation",
        json!({ "sheet_id": "g-xy", "kind": "equation", "result_sheet_id": "missing-res" }),
        ErrorCode::NotFound,
    );

    run_wire_as_typed(
        &mut session,
        &[
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-xy", "kind": "equation", "result_sheet_id": "res-lin", "data_set_index": 0, "mode": "substituted", "bounds_pt": [64.0, 42.0, 200.0, 40.0], "font_size_pt": 11.0, "bordered": true }),
            ),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-xy", "kind": "model_equation", "result_sheet_id": "res-lin", "mode": "symbolic", "bounds_pt": [64.0, 90.0, 180.0, 32.0] }),
            ),
        ],
    );
    detect_dependency_cycles(session.document()).unwrap();
    let g_v1 = gs(&session, "g-xy");
    assert_eq!(g_v1.spec.annotations.len(), 2);
    assert!(matches!(&g_v1.spec.annotations[1], GraphAnnotation::ModelEquation { mode: EquationDisplayMode::Symbolic, .. }));

    let texts_v1 = scene_texts(&compile_graph(g_v1, session.document()).unwrap()).join("\n");
    assert!(texts_v1.contains("Y = "));

    ok_cmd(
        &mut session,
        "table.setCells",
        json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "value": 3.0 }, { "row": 1, "col": 0, "value": 8.0 }, { "row": 2, "col": 0, "value": 13.0 }, { "row": 3, "col": 0, "value": 18.0 }, { "row": 4, "col": 0, "value": 23.0 }] }),
    );
    let texts_v2 = scene_texts(&compile_graph(gs(&session, "g-xy"), session.document()).unwrap()).join("\n");
    assert!(texts_v2 != texts_v1 && texts_v2.contains('5') && texts_v2.contains('3'));

    let eq_box = |s: &Session| match gs(s, "g-xy").spec.annotations[0] {
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, .. } => (bounds_pt, font_size_pt),
        _ => panic!("expected ModelEquation"),
    };
    let size_before = eq_box(&session);
    ok_cmd(&mut session, "graph.applyCanvasPreset", json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }));
    let size_after = eq_box(&session);
    assert!(
        size_after.0.width < size_before.0.width && FigureCanvasPreset::SingleColumn88mm.dimensions_pt().width > 0.0 && size_after.1 < size_before.1
    );

    let cloned = ok_cmd(&mut session, "sheet.clonePipeline", json!({ "sheet_id": "xy-1", "prefix": "clone", "clear_data": false }));
    let (cg, cr) = (cloned.payload["graph_sheet_ids"][0].as_str().unwrap(), cloned.payload["result_sheet_ids"][0].as_str().unwrap());
    assert!(
        matches!(&gs(&session, cg).spec.annotations[0], GraphAnnotation::ModelEquation { result_sheet_id, .. } if result_sheet_id.as_str() == cr)
    );

    let mut cyclic = session.document().clone();
    let g_id = SheetId::new("g-xy");
    cyclic.graph_sheet_mut(&g_id).unwrap().spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: g_id.clone(),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 80.0, 20.0),
        font_size_pt: 9.0,
        bordered: false,
    });
    assert!(matches!(detect_dependency_cycles(&cyclic), Err(FormatError::DependencyCycle { .. })) && recalculate_project(&mut cyclic).is_err());
}

#[test]
fn graph_set_kind_honors_option_id_and_preserves_kind_compat() {
    let mv = mv_sheet(
        "mv-1",
        "MV Calc",
        &[],
        &[
            ("A", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]),
            ("B", None, &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::number(40.0)]),
            ("C", None, &[]),
        ],
    );
    let mut session = session_with("Graph OptionId", vec![mv]);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "mv-1", "kind": "xy" }));

    for (option_id, kind_arg, expected) in [
        ("diag.residual", "xy", GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot)),
        ("diag.normal_qq", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot)),
        ("diag.heatmap", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)),
        ("diag.volcano", "xy", GraphKind::Diagnostic(DiagnosticPlotKind::Volcano)),
        ("diag.bland_altman", "column", GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman)),
        ("diag.roc", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve)),
        ("diag.forest", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot)),
    ] {
        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": kind_arg, "option_id": option_id }));
        assert_eq!(gs(&session, "g-1").spec.kind, expected, "mismatch for `{option_id}`");
    }

    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "column", "option_id": "col.violin" }));
    assert_eq!(gs(&session, "g-1").spec.kind, GraphKind::Column);
    assert!(matches!(gs(&session, "g-1").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }));
    ok_cmd(
        &mut session,
        "graph.setKind",
        json!({ "sheet_id": "g-1", "kind": "column", "option_id": "col.box_whisker", "reset_series_style": false }),
    );
    assert!(matches!(gs(&session, "g-1").spec.series[0].gdo, GraphicalDataObject::Violin { .. }));

    for (kind, expected) in [("grouped", GraphKind::Grouped), ("contingency", GraphKind::Contingency)] {
        for (option_id, arr) in [
            ("grouped.interleaved", GroupedArrangement::Interleaved),
            ("grouped.stacked", GroupedArrangement::Stacked),
            ("grouped.superimposed", GroupedArrangement::Superimposed),
        ] {
            ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": kind, "option_id": option_id }));
            assert_eq!((gs(&session, "g-1").spec.kind, gs(&session, "g-1").spec.grouped_arrangement), (expected, arr));
        }
    }
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "survival" }));
    assert_eq!(gs(&session, "g-1").spec.kind, GraphKind::Survival);
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "xy", "option_id": "xy_points_connecting" }));
    assert_eq!(gs(&session, "g-1").spec.kind, GraphKind::Xy);
    assert_bad_input(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "option_id": "diag.residual" }));
}

#[test]
fn r16_20_graph_presets_unified_create_initialize_and_set_kind() {
    let mut session = seed_preset_session();
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-create-violin", "data_sheet_id": "col-1", "option_id": "col.violin" })),
            ("graph.create", json!({ "sheet_id": "g-init-violin", "data_sheet_id": "col-1", "initialized": false })),
            ("graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "col.violin" })),
            ("graph.create", json!({ "sheet_id": "g-set-violin", "data_sheet_id": "col-1", "kind": "column" })),
            ("graph.setKind", json!({ "sheet_id": "g-set-violin", "kind": "column", "option_id": "col.violin" })),
        ],
    );
    assert_eq!(gs(&session, "g-create-violin").spec, gs(&session, "g-init-violin").spec);
    assert_eq!(gs(&session, "g-create-violin").spec, gs(&session, "g-set-violin").spec);
    assert!(matches!(gs(&session, "g-create-violin").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }));
    assert!(gs(&session, "g-create-violin").spec.series[0].y_error_bars.is_none());

    let (graphs_before, undo_before) = (session.document().graph_sheets.len(), session.undo_depth());
    assert_bad_inputs(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-bad", "data_sheet_id": "col-1", "option_id": "parts.waffle" })),
            ("graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "parts.waffle" })),
        ],
    );
    assert_eq!((session.document().graph_sheets.len(), session.undo_depth()), (graphs_before, undo_before));
}

#[test]
fn r16_20_graph_set_kind_atomic_undo_across_families() {
    let mut session = seed_preset_session();
    for (gid, src, kind) in [
        ("g-xy", "xy-1", "xy"),
        ("g-grp", "grp-1", "grouped"),
        ("g-hist", "col-1", "column"),
        ("g-diag", "grp-1", "grouped"),
        ("g-surv", "surv-1", "survival"),
    ] {
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind }));
    }

    type KindCase = (&'static str, Value, fn(&GraphSpec));
    let cases: [KindCase; 9] = [
        ("g-xy", json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem" }), |s| {
            assert!(matches!(s.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: None, .. }));
            assert_eq!(s.series[0].y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::Sem));
        }),
        ("g-xy", json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter_line", "error_bar_metric": "none" }), |s| {
            assert!(matches!(s.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: Some(_), .. }));
            assert!(s.series[0].y_error_bars.is_none());
        }),
        (
            "g-grp",
            json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved", "summary_measure": "median", "error_bar_metric": "ci95" }),
            |s| {
                assert_eq!(s.grouped_arrangement, GroupedArrangement::Interleaved);
                assert!(matches!(s.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::Median, .. }));
                assert_eq!(s.series[0].y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
            },
        ),
        ("g-grp", json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "summary_measure": "geometric_mean" }), |s| {
            assert_eq!(s.grouped_arrangement, GroupedArrangement::Stacked);
            assert!(matches!(s.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::GeometricMean, .. }));
            assert!(s.series.iter().all(|ser| ser.y_error_bars.is_none()));
        }),
        ("g-hist", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }), |s| {
            assert_eq!((s.kind, s.histogram.display_style, s.histogram.cumulative), (GraphKind::Histogram, HistogramDisplayStyle::XyCurve, true));
            assert!(s.series.iter().all(|ser| ser.y_error_bars.is_none()));
        }),
        (
            "g-hist",
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "histogram_display_style": "step_outline", "histogram_cumulative": true }),
            |s| {
                assert_eq!((s.histogram.display_style, s.histogram.cumulative), (HistogramDisplayStyle::StepOutline, true));
            },
        ),
        ("g-diag", json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest" }), |s| {
            assert_eq!(s.kind, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot));
            assert!(s.series.iter().all(|ser| ser.y_error_bars.is_none()));
        }),
        (
            "g-surv",
            json!({ "sheet_id": "g-surv", "kind": "survival", "option_id": "survival.km", "survival_metric": "percent_cumulative_event", "survival_staircase": false, "survival_error_display": "sem" }),
            |s| {
                assert!(matches!(
                    s.series[0].gdo,
                    GraphicalDataObject::KaplanMeierStep {
                        display_metric: SurvivalDisplayMetric::PercentCumulativeEvent,
                        staircase: false,
                        error_display: Some(ErrorBarMetric::Sem),
                        show_greenwood_ci: false,
                        ..
                    }
                ));
            },
        ),
        ("g-surv", json!({ "sheet_id": "g-surv", "kind": "survival", "option_id": "survival.km", "survival_error_display": "ci95" }), |s| {
            assert!(matches!(
                s.series[0].gdo,
                GraphicalDataObject::KaplanMeierStep { error_display: Some(ErrorBarMetric::ConfidenceInterval95), show_greenwood_ci: true, .. }
            ));
        }),
    ];
    for (gid, params, verify) in cases {
        let (orig, undo_before) = (gs(&session, gid).spec.clone(), session.undo_depth());
        ok_cmd(&mut session, "graph.setKind", params);
        assert_eq!(session.undo_depth(), undo_before + 1);
        verify(&gs(&session, gid).spec);
        ok_typed(&mut session, undo_cmd());
        assert_eq!(gs(&session, gid).spec, orig);
    }

    run_wire_as_typed(
        &mut session,
        &[
            ("graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" })),
            ("graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "reset_series_style": false })),
            ("graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked" })),
            ("graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "reset_series_style": false })),
        ],
    );
    assert_eq!(
        (
            gs(&session, "g-hist").spec.histogram.display_style,
            gs(&session, "g-hist").spec.histogram.cumulative,
            gs(&session, "g-grp").spec.grouped_arrangement
        ),
        (HistogramDisplayStyle::XyCurve, true, GroupedArrangement::Stacked)
    );
}

#[test]
fn r16_20_graph_set_kind_rejects_invalid_or_incompatible_options_without_mutation() {
    let mut session = seed_preset_session();
    for (gid, src, kind) in [("g-xy", "xy-1", "xy"), ("g-grp", "grp-1", "grouped"), ("g-hist", "col-1", "column"), ("g-diag", "grp-1", "grouped")] {
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind }));
    }
    let snaps: Vec<_> = ["g-xy", "g-grp", "g-hist", "g-diag"].into_iter().map(|id| (id, gs(&session, id).spec.clone())).collect();
    let undo_snap = session.undo_depth();

    assert_bad_ptr_cases(
        &mut session,
        &[
            ("graph.setKind", json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "unknown.preset" }), "/option_id"),
            ("graph.setKind", json!({ "sheet_id": "g-xy", "kind": "not_a_kind" }), "/kind"),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "grouped_arrangement": "stacked" }),
                "/grouped_arrangement",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_display_style": "bars" }),
                "/histogram_display_style",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_cumulative": true }),
                "/histogram_cumulative",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "summary_measure": "median" }),
                "/summary_measure",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "survival_metric": "fraction" }),
                "/survival_metric",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "bogus" }),
                "/error_bar_metric",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "error_bar_metric": "sd" }),
                "/error_bar_metric",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved", "grouped_arrangement": "diagonal" }),
                "/grouped_arrangement",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "error_bar_metric": "sem" }),
                "/error_bar_metric",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest", "error_bar_metric": "ci95" }),
                "/error_bar_metric",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-grp", "kind": "column", "option_id": "col.bar_replicates", "summary_measure": "median", "reset_series_style": false }),
                "/summary_measure",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem", "reset_series_style": false }),
                "/error_bar_metric",
            ),
            (
                "graph.setKind",
                json!({ "sheet_id": "g-xy", "kind": "survival", "option_id": "survival.km", "survival_error_display": "Range" }),
                "/survival_error_display",
            ),
        ],
    );
    for (gid, before) in snaps {
        assert_eq!(gs(&session, gid).spec, before);
    }
    assert_eq!(session.undo_depth(), undo_snap);
}

#[test]
fn da02_06_broken_axis_segments_do_not_leak_segment_zero() {
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "xy1", "title": "Data", "kind": "xy", "rows": 3, "cols": 1, "auto_graph": true }));
    let gid = session.document().graph_sheets[0].id.as_str().to_owned();
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.setAxes", json!({ "sheet_id": gid, "y_axis": { "min": 0.0, "max": 10.0, "major_tick_interval": 2.0 } })),
            (
                "graph.setAxes",
                json!({ "sheet_id": gid, "y_axis": { "segments": [{ "min": 0.0, "max": 5.0, "length_share": 0.4 }, { "min": 50.0, "length_share": 0.6 }] } }),
            ),
        ],
    );
    let segs = &gs(&session, &gid).spec.y_axis.segments;
    assert_eq!(
        (segs.len(), segs[0].min, segs[0].max, segs[1].min, segs[1].max, segs[1].major_tick_interval),
        (2, Some(0.0), Some(5.0), Some(50.0), None, None)
    );
}

// ---------------------------------------------------------------------------
// Family duplication, downstream hooks, series patching, and strict validation
// ---------------------------------------------------------------------------

#[test]
fn audit_76_duplicate_family_remaps_overlays_cld_hooks_anchors_and_power_info() {
    let mut doc = ProjectDocument::new("Audit 76").unwrap();
    let mut info1 = InfoSheet::new_preseeded("info-1", "Cohort Info").unwrap();
    info1.set_constant("NormAnchor", ConstantValue::Number(200.0), None).unwrap();
    info1.set_constant("Alpha", ConstantValue::Number(0.05), None).unwrap();
    info1.linked_data_sheets.push(SheetId::new("xy-1"));
    doc.add_info_sheet(info1).unwrap();

    let mut d = xy_sheet("xy-1", "Curve", "X", &[1.0, 2.0, 3.0], &[("Y", &[100.0, 200.0, 300.0])]);
    d.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(d).unwrap();

    let mut norm_spec = AnalysisSpec::new(
        "norm-1",
        "xy-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ColumnMin,
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                info_sheet_id: Some(SheetId::new("info-1")),
                constant_name: "NormAnchor".into(),
            }),
            output_percent: true,
            per_data_set: false,
        }),
    )
    .unwrap();
    norm_spec.custom_title = Some("Norm".into());
    doc.add_result_sheet(ResultSheet::new(norm_spec).unwrap()).unwrap();

    let mut pow_spec = AnalysisSpec::new(
        "pow-1",
        "xy-1",
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec { info_sheet_id: Some(SheetId::new("info-1")), target_power: Some(0.8), ..Default::default() }),
    )
    .unwrap();
    pow_spec.custom_title = Some("Power".into());
    doc.add_result_sheet(ResultSheet::new(pow_spec).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    run_wire_as_typed(
        &mut session,
        &[
            ("fit.run", json!({ "sheet_id": "fit-1", "source_sheet_id": "xy-1", "kind": "linear" })),
            ("stats.run", json!({ "sheet_id": "desc-1", "source_sheet_id": "xy-1", "kind": "descriptive_stats" })),
            ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "kind": "xy" })),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-1", "result_sheet_id": "fit-1", "series_index": 0 })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g-1", "spec": { "title": "Anchor={{info:info-1:NormAnchor}}", "compact_letter_display": { "enabled": true, "result_sheet_id": "desc-1" } } }),
            ),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-1", "kind": "text", "text": "Slope={{scalar:fit-1:Slope:0}}", "x_pt": 10.0, "y_pt": 10.0 }),
            ),
            ("layout.create", json!({ "sheet_id": "lay-1" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-1", "bounds_pt": [10.0, 10.0, 100.0, 80.0] })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-1", "kind": "text", "markdown": "Val={{info:info-1:NormAnchor}}", "bounds_pt": [10.0, 95.0, 100.0, 20.0] }),
            ),
        ],
    );

    let cloned = ok_cmd(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "new_sheet_id": "xy-2" })).payload;
    let (c_info, c_graph, c_layout) =
        (cloned["info_sheet_id"].as_str().unwrap(), cloned["graph_sheet_ids"][0].as_str().unwrap(), cloned["layout_sheet_ids"][0].as_str().unwrap());
    ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": c_info, "name": "NormAnchor", "value": 400.0 }));

    let c_norm = session
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&SheetId::new("xy-2")) && matches!(r.analysis.kind, AnalysisKind::Transform(_)))
        .unwrap();
    let last_val =
        c_norm.analyzable_data.as_ref().and_then(|d| d.archetype.data_cell(CellCoord::new(2, 0, 0))).and_then(Cell::active_number).unwrap();
    assert!((last_val - (200.0 / 300.0 * 100.0)).abs() < 1e-4);

    let c_pow = session
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&SheetId::new("xy-2")) && matches!(r.analysis.kind, AnalysisKind::PowerAnalysis(_)))
        .unwrap();
    assert!(matches!(&c_pow.analysis.kind, AnalysisKind::PowerAnalysis(p) if p.info_sheet_id.as_ref().map(SheetId::as_str) == Some(c_info)));

    let c_gs = gs(&session, c_graph);
    let (ov_id, cld_id) = (
        &c_gs.spec.series[0].regression_overlay.as_ref().unwrap().result_sheet_id,
        &c_gs.spec.compact_letter_display.as_ref().unwrap().result_sheet_id,
    );
    assert!(ov_id.as_str() != "fit-1" && cld_id.as_str() != "desc-1" && c_gs.spec.title.contains(c_info));
    assert!(matches!(&c_gs.spec.annotations[0], GraphAnnotation::TextBox { markdown, .. } if markdown.contains(ov_id.as_str())));
    assert!(ls(&session, c_layout).spec.items.iter().any(|it| matches!(it, LayoutItem::TextCallout { markdown, .. } if markdown.contains(c_info))));
}

#[test]
fn audit_122_graph_set_series_patches_in_place_by_default() {
    let mut session = session_with(
        "Audit 122",
        vec![xy_sheet(
            "xy",
            "Multi",
            "X",
            &[1.0, 2.0, 3.0],
            &[("A", &[1.0, 2.0, 3.0]), ("B", &[2.0, 4.0, 6.0]), ("C", &[3.0, 6.0, 9.0]), ("D", &[4.0, 8.0, 12.0])],
        )],
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "xy", "kind": "xy" }));
    let orig_eb1 = gs(&session, "g").spec.series[1].y_error_bars;

    let res = ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "y_error_bars": { "metric": "Sem" } }] })).payload;
    assert_eq!(
        (
            res["series_count"].as_u64(),
            gs(&session, "g").spec.series.len(),
            gs(&session, "g").spec.series[0].y_error_bars.map(|e| e.metric),
            gs(&session, "g").spec.series[1].y_error_bars
        ),
        (Some(4), 4, Some(ErrorBarMetric::Sem), orig_eb1)
    );

    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "series_index": 2, "legend_label": "Target Two" }] }));
    assert_eq!(
        (gs(&session, "g").spec.series[2].legend_label.as_deref(), gs(&session, "g").spec.series[0].legend_label.as_deref()),
        (Some("Target Two"), None)
    );
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "data_set_index": 3, "legend_label": "Target Three" }] }));
    assert_eq!(gs(&session, "g").spec.series[3].legend_label.as_deref(), Some("Target Three"));

    assert_bad_inputs(
        &mut session,
        &[
            (
                "graph.setSeries",
                json!({ "sheet_id": "g", "series": [{ "color": "#111111" }, { "color": "#222222" }, { "color": "#333333" }, { "color": "#444444" }, { "color": "#555555" }] }),
            ),
            ("graph.setSeries", json!({ "sheet_id": "g", "series": [{ "series_index": 9, "color": "#111111" }] })),
        ],
    );

    run_wire_as_typed(
        &mut session,
        &[
            (
                "graph.setSeries",
                json!({ "sheet_id": "g", "series": [{ "legend_label": "S0" }, { "legend_label": "S1" }, { "legend_label": "S2" }, { "legend_label": "S3" }] }),
            ),
            ("graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "bind_to_right_y2": true })),
        ],
    );
    assert!(gs(&session, "g").spec.series.len() == 4 && gs(&session, "g").spec.series.iter().all(|s| s.bind_to_right_y2));
    let rep = ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "mode": "replace", "series": [{ "data_set_index": 0 }] })).payload;
    assert_eq!((rep["series_count"].as_u64(), gs(&session, "g").spec.series.len()), (Some(1), 1));
}

#[test]
fn fa_sec11_06_clone_downstream_graphs_covers_annotations_and_inline_hooks() {
    let mut doc = ProjectDocument::new("Graph Hooks Clone").unwrap();
    let mut info1 = InfoSheet::new_preseeded("info-1", "Main Info").unwrap();
    info1.set_constant("Alpha", ConstantValue::Number(0.05), None).unwrap();
    info1.linked_data_sheets.push(SheetId::new("xy-1"));
    doc.add_info_sheet(info1).unwrap();
    let mut xy1 = xy_sheet("xy-1", "Method XY", "Dose", &[1.0, 2.0, 3.0, 4.0], &[("Response", &[1.5, 2.6, 3.5, 4.6])]);
    xy1.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(xy1).unwrap();
    doc.add_data_sheet(xy_sheet("xy-other", "Method XY", "Other X", &[1.0, 2.0, 3.0, 4.0], &[("Other Y", &[1.5, 2.6, 3.5, 4.6])])).unwrap();

    let mut session = Session::from_document(doc);
    run_analysis(&mut session, "fit-1", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()));
    let mut working = session.document().clone();
    let other_ds = working.data_sheet(&SheetId::new("xy-other")).unwrap().clone();

    let mut add_g = |id: &str, f: fn(&mut GraphSheet)| {
        let mut g = GraphSheet::new_uninitialized_for_data(id, &other_ds).unwrap();
        f(&mut g);
        working.add_graph_sheet(g).unwrap();
    };
    add_g("g-table", |g| {
        g.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("fit-1"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 80.0, 40.0),
            selected_rows: None,
            selected_cols: None,
            style: Default::default(),
        })
    });
    add_g("g-eq", |g| {
        g.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("fit-1"),
            data_set_index: 0,
            mode: Default::default(),
            bounds_pt: RectPt::new(10.0, 10.0, 80.0, 30.0),
            font_size_pt: 10.0,
            bordered: false,
        })
    });
    add_g("g-box", |g| {
        g.spec.annotations.push(GraphAnnotation::TextBox {
            bounds_pt: RectPt::new(10.0, 10.0, 80.0, 30.0),
            markdown: "Slope={{result:fit-1:Slope}}".into(),
            bordered: false,
        })
    });
    add_g("g-title", |g| {
        g.spec.title = "Alpha={{info:info-1:Alpha}}".into();
        g.spec.x_axis.title = "X ({{info:info-1:Alpha}})".into();
    });
    add_g("g-legend", |g| {
        let s = &mut g.spec.series[0];
        s.source_sheet_id = SheetId::new("xy-other");
        s.legend_label = Some("Fit={{result:fit-1:Slope}}".into());
        s.gdo = GraphicalDataObject::ScatterAndLine { marker: None, line: None, area_fill: None, replicate_lines: Default::default() };
        s.y_error_bars = None;
        s.palette_slot = None;
    });
    add_g("g-unrelated", |g| g.spec.title = "Unrelated {{info:Alpha}}".into());
    working
        .add_layout_sheet(
            LayoutSheet::new("lay-1", "Figure", LayoutSpec { items: vec![live_graph_item("panel-1", "g-title")], ..Default::default() }).unwrap(),
        )
        .unwrap();

    let mut clone_sess = Session::from_document(working);
    let dup = ok_cmd(&mut clone_sess, "sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "prefix": "dup" })).payload;
    let (new_info, new_res) = (dup["info_sheet_id"].as_str().unwrap(), dup["result_sheet_ids"][0].as_str().unwrap());
    let graph_ids: Vec<&str> = dup["graph_sheet_ids"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!((graph_ids.len(), dup["layout_sheet_ids"].as_array().unwrap().len()), (5, 1));

    let (mut saw_t, mut saw_e, mut saw_b, mut saw_ti, mut saw_l) = (false, false, false, false, false);
    for gid in &graph_ids {
        let g = gs(&clone_sess, gid);
        for ann in &g.spec.annotations {
            match ann {
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } => {
                    assert_eq!(result_sheet_id.as_str(), new_res);
                    saw_t = true;
                }
                GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                    assert_eq!(result_sheet_id.as_str(), new_res);
                    saw_e = true;
                }
                GraphAnnotation::TextBox { markdown, .. } => {
                    assert_eq!(markdown, &format!("Slope={{{{result:{new_res}:Slope}}}}"));
                    saw_b = true;
                }
                _ => {}
            }
        }
        if g.spec.title.starts_with("Alpha=") {
            assert_eq!(
                (&g.spec.title, &g.spec.x_axis.title),
                (&format!("Alpha={{{{info:{new_info}:Alpha}}}}"), &format!("X ({{{{info:{new_info}:Alpha}}}})"))
            );
            saw_ti = true;
        }
        if let Some(lbl) = g.spec.series.first().and_then(|s| s.legend_label.as_deref()) {
            assert_eq!(lbl, format!("Fit={{{{result:{new_res}:Slope}}}}"));
            saw_l = true;
        }
    }
    assert!(saw_t && saw_e && saw_b && saw_ti && saw_l);
    assert_eq!(
        ok_cmd(&mut clone_sess, "sheet.clonePipeline", json!({ "sheet_id": "xy-1", "prefix": "pipe" })).payload["graph_sheet_ids"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn fa_sec12_05_graph_patchers_reject_omitted_axis_unknown_keys_and_mistyped_values() {
    let mut session = session_with("SEC12-05", vec![seed_xy_grid("xy1", "XY", 1, SubcolumnMode::Single, 4)]);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" }));
    assert_bad_inputs(
        &mut session,
        &[
            ("graph.setAxes", json!({ "sheet_id": "g1", "title": "Orphan Title" })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "bogus": 1 } })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "stroke_width_pt": "thick" } })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "minor_ticks_per_interval": "two" } })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "segments": "bad" } })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "segments": [{ "scale": "linear", "bogus": 1 }] } })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "thresholds": [{ "value": 1.0, "bogus": 1 }] } })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "additional_ticks": [{ "value": 1.0, "bogus": 1 }] } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "bogus": 1 })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series": [{ "series_index": 0, "bogus": 1 }] })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "bind_to_right_y2": "yes" })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "marker": 5 })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "marker": { "bogus": 1 } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "marker": { "size_pt": "big" } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "connecting_line": 5 })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "connecting_line": { "bogus": 1 } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "connecting_line": { "stroke_width_pt": "wide" } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "connecting_line": { "stroke_width_pt": null, "width_pt": 2.0 } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "y_error_bars": 5 })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "y_error_bars": { "bogus": 1 } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "y_error_bars": { "stroke_width_pt": "wide" } })),
            ("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "offset": { "x_pt": 1.0, "bogus": 1 } })),
            ("graph.setSpec", json!({ "sheet_id": "g1", "multivariate": { "x_column": 0, "y_column": 0, "bogus": 1 } })),
            ("graph.setSpec", json!({ "sheet_id": "g1", "heatmap_labels": { "annotate_cells": true, "bogus": 1 } })),
        ],
    );
}

#[test]
fn fa_sec12_06_set_spec_rejects_shorthand_conflict_and_unknown_nested_keys() {
    let mut session = session_with("SEC12-06", vec![seed_xy_grid("xy1", "XY", 1, SubcolumnMode::Single, 4)]);
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "desc1", "source_sheet_id": "xy1", "kind": "descriptive_stats" })),
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" })),
            ("layout.create", json!({ "sheet_id": "l1" })),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("layout.setSpec", json!({ "sheet_id": "l1", "spec": { "width": 180.0 }, "height": 120.0 })),
            ("layout.setSpec", json!({ "sheet_id": "l1", "spec": { "bogus": 1 } })),
            ("layout.setSpec", json!({ "sheet_id": "l1", "spec": { "width": "bad" } })),
            ("graph.setSpec", json!({ "sheet_id": "g1", "spec": { "title": "X" }, "orientation": "horizontal" })),
            ("graph.setSpec", json!({ "sheet_id": "g1", "spec": { "bogus": 1 } })),
            ("graph.setSpec", json!({ "sheet_id": "g1", "spec": { "x_axis": { "bogus": 1 } } })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g1", "spec": { "compact_letter_display": { "enabled": true, "result_sheet_id": "desc1", "bogus": 1 } } }),
            ),
        ],
    );
    ok_cmd(
        &mut session,
        "graph.setSpec",
        json!({ "sheet_id": "g1", "spec": { "title": "CLD Plot", "compact_letter_display": { "enabled": true, "result_sheet_id": "desc1" } } }),
    );
}

// ---------------------------------------------------------------------------
// Point overrides, canvas presets, style cloning, brackets, and checkpoints
// ---------------------------------------------------------------------------

#[test]
fn fa_x2_06_override_series_slot_contract_insert_rows_shift_and_prune() {
    let mut session = session_with(
        "FA-X2-06 Overrides",
        vec![
            xy_sheet(
                "xy-main",
                "Main",
                "X",
                &[1.0, 2.0, 3.0, 4.0],
                &[("A", &[10.0, 11.0, 12.0, 13.0]), ("B", &[20.0, 21.0, 22.0, 23.0]), ("C", &[30.0, 31.0, 32.0, 33.0])],
            ),
            col_sheet("col-src", "ColSrc", &[("S", &[10.0, 20.0, 30.0, 40.0])]),
            col_sheet("col-dst", "ColDst", &[("D", &[0.0, 0.0, 0.0, 0.0])]),
        ],
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-main", "kind": "xy" }));
    let base_series = gs(&session, "g-xy").spec.series.clone();
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.setSeries", json!({ "sheet_id": "g-xy", "mode": "replace", "series": [base_series[2], base_series[0]] })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-xy", "points": [{ "series_index": 0, "point_index": 1 }], "hidden": true })),
        ],
    );
    assert!(
        session
            .execute("graph.formatSelectedPoints", json!({ "sheet_id": "g-xy", "points": [{ "series_index": 2, "point_index": 0 }], "hidden": true }))
            .is_err()
    );

    let scene_xy = compile_graph(gs(&session, "g-xy"), session.document()).unwrap();
    assert!(!scene_xy.plotted_points.iter().any(|p| p.source_cell.col == 2 && p.source_cell.row == 1));
    assert_eq!(scene_xy.plotted_points.iter().filter(|p| p.source_cell.col == 0).count(), 4);

    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g-xy", "mode": "replace", "series": [base_series[0], base_series[2]] }));
    assert_eq!(gs(&session, "g-xy").spec.point_overrides[0].series_index, 1);

    run_wire_as_typed(
        &mut session,
        &[
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-xy", "points": [{ "series_index": 1, "point_index": 0 }], "color": "#ff0000" })),
            ("table.paste", json!({ "sheet_id": "xy-main", "mode": "insert_rows", "start_row": 1, "start_col": 0, "text": "99\t100\n98\t101\n" })),
        ],
    );
    let ovs = &gs(&session, "g-xy").spec.point_overrides;
    assert!(
        ovs.iter().any(|o| o.series_index == 1 && o.point_index == 0) && ovs.iter().any(|o| o.series_index == 1 && o.point_index == 3 && o.hidden)
    );

    ok_cmd(
        &mut session,
        "table.importCsv",
        json!({ "sheet_id": "xy-main", "mode": "insert_rows", "start_row": 2, "has_header": false, "csv": "50,51,52,53\n" }),
    );
    assert!(gs(&session, "g-xy").spec.point_overrides.iter().any(|o| o.series_index == 1 && o.point_index == 4 && o.hidden));
    ok_cmd(
        &mut session,
        "table.importCsv",
        json!({ "sheet_id": "xy-main", "replace": true, "archetype": "xy", "csv": "X,A,B,C\n1,10,20,30\n2,11,21,31\n" }),
    );
    assert!(!gs(&session, "g-xy").spec.point_overrides.iter().any(|o| o.point_index >= 2));

    run_wire_as_typed(
        &mut session,
        &[
            ("table.pasteLink", json!({ "target_sheet_id": "col-dst", "source_sheet_id": "col-src" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-dst", "kind": "column" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-col", "points": [{ "series_index": 0, "point_index": 3 }], "hidden": true })),
        ],
    );
    assert_eq!(gs(&session, "g-col").spec.point_overrides.len(), 1);
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "col-src", "row": 3, "col": 0, "value": null }));
    assert!(gs(&session, "g-col").spec.point_overrides.is_empty());
}

#[test]
fn r2_s07_08_and_17_canvas_preset_overflow_guard_and_scales_point_overrides() {
    let mut session = session_with("CanvasPreset", vec![seed_two_group_col("col-c")]);
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-c", "data_sheet_id": "col-c", "kind": "column" })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g-c", "spec": { "canvas_size_pt": { "width": 500.0, "height": 400.0 }, "point_overrides": [{ "series_index": 0, "point_index": 0, "size_pt": 10.0, "border_width_pt": 2.0 }] } }),
            ),
        ],
    );
    let res = ok_cmd(
        &mut session,
        "graph.applyCanvasPreset",
        json!({ "sheet_id": "g-c", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }),
    );
    let (w_new, h_new) = (res.payload["width_pt"].as_f64().unwrap(), res.payload["height_pt"].as_f64().unwrap());
    let ratio = (w_new / 500.0).min(h_new / 400.0);
    let ov = &gs(&session, "g-c").spec.point_overrides[0];
    assert!((ov.size_pt.unwrap() - 10.0 * ratio).abs() < 1e-6 && (ov.border_width_pt.unwrap() - 2.0 * ratio).abs() < 1e-6);

    let mut ovf_doc = session.document().clone();
    ovf_doc.graph_sheet_mut(&SheetId::new("g-c")).unwrap().spec.annotations.push(GraphAnnotation::Shape {
        kind: AnnotationShapeKind::Rectangle,
        bounds_pt: RectPt::new(1e308, 0.0, 10.0, 10.0),
        stroke_color: Rgba8::BLACK,
        stroke_width_pt: 1.0,
        dash: LineDashStyle::Solid,
        fill_color: None,
    });
    let mut ovf_sess = Session::from_document(ovf_doc);
    assert_bad_input(
        &mut ovf_sess,
        "graph.applyCanvasPreset",
        json!({ "sheet_id": "g-c", "preset": "DoubleColumn174mm", "resize_mode": "ProportionalScale" }),
    );
    assert!((gs(&ovf_sess, "g-c").spec.canvas_size_pt.width - w_new).abs() < 1e-6);
}

#[test]
fn r2_s07_09_graph_apply_style_from_honors_selective_toggles() {
    let mut session = session_with("StyleSelect", vec![seed_two_group_col("d1"), seed_two_group_col("d2")]);
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d2", "kind": "column" })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g2", "spec": { "palette": "PaulTolVibrant", "frame_preset": "PlainBoxed", "x_axis": { "stroke_width_pt": 2.75, "break_ornament": "Zigzag" }, "legend": { "visible": false, "bordered": true } } }),
            ),
            (
                "graph.applyStyleFrom",
                json!({ "sheet_id": "g1", "donor_sheet_id": "g2", "clone_palette": false, "clone_frame_and_axes": true, "clone_error_bars_and_legend": false }),
            ),
        ],
    );
    let g1 = &gs(&session, "g1").spec;
    assert_eq!(
        (g1.palette, g1.frame_preset, g1.x_axis.break_ornament, g1.legend.bordered, g1.legend.visible),
        (PaletteId::OkabeIto, FramePreset::PlainBoxed, BreakOrnament::Zigzag, false, true)
    );
}

#[test]
fn r2_s07_15_graph_create_accepts_result_sheet() {
    let mut session =
        session_with("GraphResult", vec![xy_sheet("xy-src", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[3.5, 6.0, 8.5, 11.0, 13.5])])]);
    run_wire_as_typed(
        &mut session,
        &[
            ("fit.run", json!({ "source_sheet_id": "xy-src", "sheet_id": "res-lin", "kind": "linear" })),
            ("graph.create", json!({ "sheet_id": "g-from-res", "data_sheet_id": "res-lin" })),
        ],
    );
    assert!(session.document().graph_sheet(&SheetId::new("g-from-res")).is_some());
}

#[test]
fn r2_s07_16_graph_set_spec_and_add_annotation_validate_strictly() {
    let mut session = session_with("GraphValidate", vec![seed_two_group_col("col-gv")]);
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "col-gv", "sheet_id": "res-gv", "kind": "unpaired_t" })),
            ("graph.create", json!({ "sheet_id": "g-v", "data_sheet_id": "col-gv", "kind": "column" })),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("graph.setSpec", json!({ "sheet_id": "g-v", "spec": { "point_overrides": [{ "series_index": 0, "point_index": 0, "size_pt": 0.0 }] } })),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-v", "annotation": GraphAnnotation::ModelEquation { result_sheet_id: SheetId::new("res-gv"), data_set_index: 0, mode: EquationDisplayMode::Substituted, bounds_pt: RectPt::new(10.0, 10.0, 100.0, 30.0), font_size_pt: 0.0, bordered: false } }),
            ),
        ],
    );
    assert!(gs(&session, "g-v").spec.annotations.is_empty());
}

#[test]
fn coord_357_format_selected_points_supports_optional_subcol() {
    let grp = grouped_rep_sheet(
        "grp-pts",
        "Grouped",
        &["R0", "R1"],
        &[("A", &[&[10.0, 11.0, 12.0], &[10.0, 11.0, 12.0]]), ("B", &[&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]])],
    );
    let mut session = session_with("SubcolPts", vec![grp]);
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-pts", "data_sheet_id": "grp-pts", "kind": "grouped" })),
            (
                "graph.formatSelectedPoints",
                json!({ "sheet_id": "g-pts", "points": [{ "series_index": 0, "point_index": 1, "subcol": 2 }], "color": "#D55E00", "size_pt": 9.0 }),
            ),
        ],
    );
    let g = &gs(&session, "g-pts").spec;
    assert_eq!((g.point_override_with_subcol(0, 1, Some(2)).and_then(|o| o.size_pt), g.point_override_with_subcol(0, 1, Some(0))), (Some(9.0), None));
}

#[test]
fn rv82_comparison_brackets_reject_partial_endpoints_and_dedup_upserts() {
    let mut session = session_with(
        "RV82",
        vec![col_sheet(
            "col-1",
            "Groups",
            &[("Vehicle", &[10.0, 11.0, 9.5, 10.5]), ("Low Dose", &[20.0, 21.0, 19.5, 20.5]), ("High Dose", &[40.0, 42.0, 41.0, 43.0])],
        )],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "anova-1", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "tukey" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column" })),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "Vehicle" })),
            ("graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_b": "High Dose" })),
            ("graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "Vehicle", "group_b": "Vehicle" })),
        ],
    );
    assert!(gs(&session, "g-col").spec.comparisons.is_empty());

    let p1 = ok_cmd(&mut session, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "Vehicle", "group_b": "High Dose", "style": "flat_line", "label_mode": "stars" })).payload;
    assert_eq!((&p1["added"], &p1["updated"], &p1["total_brackets"]), (&json!(1), &json!(0), &json!(1)));
    let p2 = ok_cmd(&mut session, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "High Dose", "group_b": "Vehicle", "style": "curly", "label_mode": "numeric" })).payload;
    assert_eq!((&p2["added"], &p2["updated"], &p2["total_brackets"]), (&json!(0), &json!(1), &json!(1)));
    let p3 =
        ok_cmd(&mut session, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "significant_only": false }))
            .payload;
    assert_eq!(p3["total_brackets"], json!(3));
    let p4 =
        ok_cmd(&mut session, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "significant_only": false }))
            .payload;
    assert_eq!((&p4["added"], &p4["updated"], &p4["total_brackets"]), (&json!(0), &json!(3), &json!(3)));
}

#[test]
fn rv84_layout_set_spec_validates_geometry_and_matches_shorthand() {
    let mut session = Session::new();
    ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "lay-1", "title": "Figure 1", "grid_template": [1, 2] }));
    for bad_spec in [
        json!({ "width": 0.0 }),
        json!({ "height": -5.0 }),
        json!({ "width": 0.005 }),
        json!({ "grid_template": [0, 2] }),
        json!({ "items": [{ "TextCallout": { "id": "t1", "markdown": "Hello", "bounds_pt": { "x": 0.0, "y": 0.0, "width": 0.0, "height": 20.0 }, "font_size_pt": 10.0 } }] }),
        json!({ "items": [{ "TextCallout": { "id": "t1", "markdown": "Hello", "bounds_pt": { "x": 0.0, "y": 0.0, "width": 80.0, "height": 20.0 }, "font_size_pt": 0.1 } }] }),
    ] {
        assert_bad_input(&mut session, "layout.setSpec", json!({ "sheet_id": "lay-1", "spec": bad_spec }));
    }
    run_wire_as_typed(
        &mut session,
        &[
            ("layout.setSpec", json!({ "sheet_id": "lay-1", "spec": { "width": 120.0, "height": 90.0 } })),
            ("layout.applyCanvasPreset", json!({ "sheet_id": "lay-1", "preset": "SingleColumn88mm" })),
        ],
    );
}

#[test]
fn rv85_point_overrides_range_check_and_prune_on_series_and_row_shorten() {
    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 4, "cols": 2 })),
            ("table.setXCells", json!({ "sheet_id": "d1", "values": [1.0, 2.0, 3.0, 4.0] })),
            ("table.setCells", json!({ "sheet_id": "d1", "rows": [[10.0, 20.0], [11.0, 21.0], [12.0, 22.0], [13.0, 23.0]] })),
            ("sheet.createData", json!({ "sheet_id": "d2", "kind": "xy", "rows": 2, "cols": 1 })),
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" })),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "points": [{ "series_index": 99, "point_index": 0 }], "color": "#FF0000" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 99 }], "color": "#FF0000" })),
            (
                "graph.formatSelectedPoints",
                json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 0, "subcol": 3 }], "color": "#FF0000" }),
            ),
            ("graph.setSpec", json!({ "sheet_id": "g1", "spec": { "point_overrides": [{ "series_index": 42, "point_index": 0, "hidden": true }] } })),
        ],
    );

    ok_cmd(
        &mut session,
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 1 }, { "series_index": 0, "point_index": 3 }, { "series_index": 1, "point_index": 2 }], "color": "#0072B2" }),
    );
    assert_eq!(gs(&session, "g1").spec.point_overrides.len(), 3);

    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "mode": "replace", "series": [{ "data_set_index": 0 }] }));
    assert!(gs(&session, "g1").spec.point_overrides.len() == 2 && gs(&session, "g1").spec.point_overrides.iter().all(|ov| ov.series_index == 0));

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "d1", "row": 3, "col": 0 }));
    assert_eq!((gs(&session, "g1").spec.point_overrides.len(), gs(&session, "g1").spec.point_overrides[0].point_index), (1, 1));

    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series": [{ "source_sheet_id": "d2", "data_set_index": 0 }] }));
    assert!(gs(&session, "g1").spec.point_overrides.is_empty());

    run_wire_as_typed(
        &mut session,
        &[
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 1 }], "hidden": true })),
            ("table.importCsv", json!({ "sheet_id": "d2", "replace": true, "archetype": "xy", "csv": "X,Y\n1,5\n" })),
        ],
    );
    assert!(gs(&session, "g1").spec.point_overrides.is_empty());
}

#[test]
fn s4_checkpoint_timestamp_and_overlay_and_keep_typography_floor() {
    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-xy", "kind": "xy", "rows": 4, "cols": 1 })),
            ("table.setXCells", json!({ "sheet_id": "d-xy", "values": [1.0, 2.0, 3.0, 4.0] })),
            ("table.setCells", json!({ "sheet_id": "d-xy", "rows": [[2.0], [4.0], [6.0], [8.0]] })),
            ("fit.run", json!({ "sheet_id": "fit-lin", "source_sheet_id": "d-xy", "kind": "linear" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "d-xy", "kind": "xy" })),
        ],
    );
    for bad_ts in ["not-a-timestamp", "2026-02-30T00:00:00Z", "2026-13-01T00:00:00Z", "2026-11-17T25:00:00Z"] {
        assert_bad_input(&mut session, "project.createCheckpoint", json!({ "name": "Bad", "timestamp_utc": bad_ts }));
    }
    run_wire_as_typed(
        &mut session,
        &[
            ("project.createCheckpoint", json!({ "name": "ValidISO", "timestamp_utc": "2026-11-17T12:30:00Z" })),
            ("project.createCheckpoint", json!({ "name": "ValidUnix", "timestamp_utc": "unix:1700000000" })),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-xy", "result_sheet_id": "fit-lin", "series_index": 0, "sample_segments": 32 })),
            ("graph.setAxes", json!({ "sheet_id": "g-xy", "axis": "y", "stroke_width_pt": 0.1 })),
            ("graph.applyCanvasPreset", json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" })),
        ],
    );
    // Overlay segment count clamps to [256, 1024] per documented schema behavior.
    assert_eq!(gs(&session, "g-xy").spec.series[0].regression_overlay.as_ref().map(|ov| ov.sample_segments), Some(256));
    // KeepTypographyPt canvas resize enforces intentional 0.25 pt print stroke floor on thin positive strokes.
    assert_eq!(gs(&session, "g-xy").spec.y_axis.stroke_width_pt, 0.25);
}

#[test]
fn set_regression_overlay_preserves_other_sources_and_rejects_mismatched_targets() {
    let mut session = session_with(
        "Overlay Eligibility",
        vec![
            xy_sheet("xy-a", "A", "X", &[1.0, 2.0, 3.0, 4.0], &[("YA", &[2.0, 4.0, 6.0, 8.0])]),
            xy_sheet("xy-b", "B", "X", &[1.0, 2.0, 3.0, 4.0], &[("YB0", &[10.0, 20.0, 30.0, 40.0]), ("YB1", &[5.0, 15.0, 25.0, 35.0])]),
            xy_sheet("xy-c", "C", "X", &[1.0, 2.0, 3.0, 4.0], &[("YC", &[1.0, 1.0, 1.0, 1.0])]),
        ],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("fit.run", json!({ "sheet_id": "fit-a", "source_sheet_id": "xy-a", "kind": "linear" })),
            ("fit.run", json!({ "sheet_id": "fit-b0", "source_sheet_id": "xy-b", "kind": "linear", "selected_data_sets": [0] })),
            ("stats.run", json!({ "sheet_id": "stats-a", "source_sheet_id": "xy-a", "kind": "descriptive_stats" })),
            ("graph.create", json!({ "sheet_id": "g-mix", "data_sheet_id": "xy-a", "kind": "xy" })),
            (
                "graph.setSeries",
                json!({
                    "sheet_id": "g-mix",
                    "mode": "replace",
                    "series": [
                        { "source_sheet_id": "xy-a", "data_set_index": 0 },
                        { "source_sheet_id": "xy-b", "data_set_index": 0 },
                        { "source_sheet_id": "xy-b", "data_set_index": 1 }
                    ]
                }),
            ),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-a", "series_index": 0 })),
        ],
    );

    let out = ok_cmd(&mut session, "graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-b0", "all_series": true }));
    assert_eq!(out.payload["updated_series_indices"], json!([1]));
    assert_eq!(out.payload["updated_count"], json!(1));
    assert_eq!(out.payload["preserved_series_indices"], json!([0, 2]));

    let g = gs(&session, "g-mix");
    assert_eq!(g.spec.series[0].regression_overlay.as_ref().map(|o| o.result_sheet_id.as_str()), Some("fit-a"));
    assert_eq!(g.spec.series[1].regression_overlay.as_ref().map(|o| o.result_sheet_id.as_str()), Some("fit-b0"));
    assert!(g.spec.series[2].regression_overlay.is_none());

    let scene = compile_graph(g, session.document()).unwrap();
    assert!(
        scene.warnings.iter().all(|w| w.code != "mismatched_fitted_curve_source" && w.code != "missing_fitted_curve"),
        "unexpected overlay warnings: {:?}",
        scene.warnings
    );

    assert_err_cases(
        &mut session,
        &[
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-b0", "series_index": 0 }), ErrorCode::Conflict),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-b0", "series_index": 2 }), ErrorCode::Conflict),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "stats-a", "series_index": 0 }), ErrorCode::Conflict),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "stats-a", "all_series": true }), ErrorCode::Conflict),
        ],
    );

    ok_cmd(&mut session, "fit.run", json!({ "sheet_id": "fit-c", "source_sheet_id": "xy-c", "kind": "linear" }));
    assert_err_code(
        &mut session,
        "graph.setRegressionOverlay",
        json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-c", "all_series": true }),
        ErrorCode::Conflict,
    );
    assert_eq!(rs(&session, "fit-a").status, curvebook_doc::ResultStatus::UpToDate);
}

#[test]
fn set_series_full_length_selector_patch_preserves_bindings_and_legends() {
    let mut session = session_with(
        "Series Selectors",
        vec![
            xy_sheet("xy-a", "Source A", "X", &[1.0, 2.0, 3.0], &[("YA", &[2.0, 4.0, 6.0])]),
            xy_sheet("xy-b", "Source B", "X", &[1.0, 2.0, 3.0], &[("YB", &[3.0, 6.0, 9.0])]),
            xy_sheet("xy-multi", "Multi", "X", &[1.0, 2.0, 3.0], &[("M0", &[1.0, 2.0, 3.0]), ("M1", &[4.0, 5.0, 6.0])]),
        ],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-cross", "data_sheet_id": "xy-a", "kind": "xy" })),
            (
                "graph.setSeries",
                json!({
                    "sheet_id": "g-cross",
                    "mode": "replace",
                    "series": [
                        { "source_sheet_id": "xy-a", "data_set_index": 0, "legend_label": "Legend A" },
                        { "source_sheet_id": "xy-b", "data_set_index": 0, "legend_label": "Legend B" }
                    ]
                }),
            ),
            (
                "graph.setSeries",
                json!({
                    "sheet_id": "g-cross",
                    "series": [
                        { "source_sheet_id": "xy-b", "data_set_index": 0, "color": "#00AA55" },
                        { "source_sheet_id": "xy-a", "data_set_index": 0, "color": "#CC2200" }
                    ]
                }),
            ),
            ("graph.create", json!({ "sheet_id": "g-multi", "data_sheet_id": "xy-multi", "kind": "xy" })),
            ("graph.setSeries", json!({ "sheet_id": "g-multi", "series_index": 0, "legend_label": "Legend M0" })),
            ("graph.setSeries", json!({ "sheet_id": "g-multi", "series_index": 1, "legend_label": "Legend M1" })),
            (
                "graph.setSeries",
                json!({
                    "sheet_id": "g-multi",
                    "series": [
                        { "data_set_index": 1, "color": "#1144AA" },
                        { "data_set_index": 0, "color": "#EE7700" }
                    ]
                }),
            ),
        ],
    );

    let series_color = |s: &SeriesSpec| match &s.gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => marker.map(|m| m.fill_color).or_else(|| line.map(|l| l.color)).unwrap(),
        other => panic!("unexpected gdo: {other:?}"),
    };

    let gc = gs(&session, "g-cross");
    assert_eq!(gc.spec.series[0].source_sheet_id.as_str(), "xy-a");
    assert_eq!(gc.spec.series[0].legend_label.as_deref(), Some("Legend A"));
    assert_eq!(series_color(&gc.spec.series[0]), Rgba8::rgb(0xCC, 0x22, 0x00));
    assert_eq!(gc.spec.series[1].source_sheet_id.as_str(), "xy-b");
    assert_eq!(gc.spec.series[1].legend_label.as_deref(), Some("Legend B"));
    assert_eq!(series_color(&gc.spec.series[1]), Rgba8::rgb(0x00, 0xAA, 0x55));

    let gm = gs(&session, "g-multi");
    assert_eq!(gm.spec.series[0].data_set_index, 0);
    assert_eq!(gm.spec.series[0].legend_label.as_deref(), Some("Legend M0"));
    assert_eq!(series_color(&gm.spec.series[0]), Rgba8::rgb(0xEE, 0x77, 0x00));
    assert_eq!(gm.spec.series[1].data_set_index, 1);
    assert_eq!(gm.spec.series[1].legend_label.as_deref(), Some("Legend M1"));
    assert_eq!(series_color(&gm.spec.series[1]), Rgba8::rgb(0x11, 0x44, 0xAA));
}

#[test]
fn set_series_color_preserves_point_overrides_on_identical_series() {
    let mut session = session_with("Identical Series Overrides", vec![xy_sheet("xy", "XY", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 4.0, 6.0])])]);
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-dup", "data_sheet_id": "xy", "kind": "xy" })),
            (
                "graph.setSeries",
                json!({
                    "sheet_id": "g-dup",
                    "mode": "replace",
                    "series": [
                        { "source_sheet_id": "xy", "data_set_index": 0, "legend_label": "Copy 0" },
                        { "source_sheet_id": "xy", "data_set_index": 0, "legend_label": "Copy 1" }
                    ]
                }),
            ),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-dup", "points": [{ "series_index": 1, "point_index": 1 }], "hidden": true })),
            ("graph.setSeries", json!({ "sheet_id": "g-dup", "series_index": 1, "color": "#D55E00" })),
        ],
    );

    let g = gs(&session, "g-dup");
    assert_eq!(g.spec.point_overrides.len(), 1);
    assert_eq!((g.spec.point_overrides[0].series_index, g.spec.point_overrides[0].point_index, g.spec.point_overrides[0].hidden), (1, 1, true));
    let GraphicalDataObject::ScatterAndLine { marker, line, .. } = g.spec.series[1].gdo else { panic!("expected ScatterAndLine") };
    assert_eq!(marker.map(|m| m.fill_color).or_else(|| line.map(|l| l.color)), Some(Rgba8::rgb(0xD5, 0x5E, 0x00)));
}

#[test]
fn cb_107_two_way_anova_brackets_target_simple_effects_and_skip_marginal_main_effects() {
    let mut g = curvebook_doc::GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 2).unwrap();
    g.row_titles = vec![String::from("R0"), String::from("R1")];
    g.data_sets[0].title = String::from("A");
    g.data_sets[1].title = String::from("B");
    g.data_sets[2].title = String::from("C");
    for c in 0..3 {
        g.data_sets[c].cells[0] = vec![Cell::number(10.0), Cell::number(11.0), Cell::number(12.0)];
    }
    g.data_sets[0].cells[1] = vec![Cell::number(10.0), Cell::number(11.0), Cell::number(12.0)];
    g.data_sets[1].cells[1] = vec![Cell::number(20.0), Cell::number(21.0), Cell::number(22.0)];
    g.data_sets[2].cells[1] = vec![Cell::number(30.0), Cell::number(31.0), Cell::number(32.0)];

    let ds = DataSheet::new(SheetId::new("grp-2w"), "TwoWay", TableArchetype::Grouped(g)).unwrap();
    let mut session = session_with("CB-107 TwoWay", vec![ds]);

    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-2w", "source_sheet_id": "grp-2w", "kind": "two_way_anova", "multiplicity": "tukey" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-int", "data_sheet_id": "grp-2w", "kind": "grouped" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-sep", "data_sheet_id": "grp-2w", "kind": "grouped" }));
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g-sep", "spec": { "grouped_arrangement": "Separated" } }));

    // Explicit marginal main-effect bracket must be refused on grouped cell graphs.
    assert_bad_inputs(
        &mut session,
        &[
            ("graph.addComparisonBrackets", json!({ "sheet_id": "g-int", "result_sheet_id": "res-2w", "group_a": "A", "group_b": "B" })),
            ("graph.addComparisonBrackets", json!({ "sheet_id": "g-int", "result_sheet_id": "res-2w", "group_a": "R0", "group_b": "R1" })),
        ],
    );

    // Adding all significant comparisons skips the 4 marginal main-effect records with a warning
    // and keeps only the significant simple-effect cell brackets.
    for gid in ["g-int", "g-sep"] {
        let out = ok_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({ "sheet_id": gid, "result_sheet_id": "res-2w", "significant_only": true, "label_mode": "numeric" }),
        );
        assert_eq!(out.payload["skipped_marginal"], json!(4));
        assert!(out.warnings.iter().any(|w| w.contains("marginal")), "expected marginal warning for {gid}: {:?}", out.warnings);
    }

    let s_int = compile_graph(gs(&session, "g-int"), session.document()).unwrap();
    assert!(!s_int.warnings.iter().any(|w| w.code == "missing_comparison_group"), "unexpected missing_comparison_group: {:?}", s_int.warnings);

    // Collect bracket leg segments [x0, x1] drawn by render_pairwise_brackets.
    let bracket_spans: Vec<(f64, f64)> = s_int
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(_), fill: None, clip: None } if path.commands.len() == 4 => {
                if let (curvebook_chart::PathCmd::MoveTo(p0), curvebook_chart::PathCmd::LineTo(p3)) = (path.commands[0], path.commands[3])
                    && (p0.y - p3.y).abs() < 1e-6
                {
                    Some((p0.x.min(p3.x), p0.x.max(p3.x)))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(bracket_spans.len(), 5, "expected 3 within-R1 + 2 cross-row significant brackets, got {bracket_spans:?}");

    let mid_x = s_int.plot_rect_pt.x + 0.5 * s_int.plot_rect_pt.width;
    // R0 bars all sit left of mid_x; zero brackets may lie entirely inside the identical R0 half.
    assert!(!bracket_spans.iter().any(|&(_x0, x1)| x1 < mid_x), "no bracket may span identical R0 cells left of mid_x={mid_x}: {bracket_spans:?}");
    // All 3 within-R1 brackets (A-B, A-C, B-C) must lie entirely in the R1 half (> mid_x).
    let r1_within_count = bracket_spans.iter().filter(|&&(x0, _)| x0 > mid_x).count();
    assert_eq!(r1_within_count, 3, "expected 3 within-R1 brackets right of mid_x={mid_x}: {bracket_spans:?}");

    // Even if a marginal record (A vs B) is injected directly into GraphSpec, compilation skips it
    // with `marginal_comparison_bracket_skipped` instead of attaching to R0 bars.
    let mut manual_graph = gs(&session, "g-int").clone();
    manual_graph.spec.comparisons = vec![PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-2w"),
        group_a: 2,
        group_b: 3,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: 12.0,
    }];
    let manual_scene = compile_graph(&manual_graph, session.document()).unwrap();
    assert!(manual_scene.warnings.iter().any(|w| w.code == "marginal_comparison_bracket_skipped"));
    assert!(!manual_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("P "))));

    // Separated arrangement also compiles cleanly with zero missing-group skips.
    let s_sep = compile_graph(gs(&session, "g-sep"), session.document()).unwrap();
    assert!(!s_sep.warnings.iter().any(|w| w.code == "missing_comparison_group"), "unexpected warnings on separated: {:?}", s_sep.warnings);
}

#[test]
fn cb_158_retargeting_analysis_omits_live_brackets_and_cld_with_warning_preserving_custom() {
    let make_study = |id: &str, treat_vals: [f64; 3]| {
        let mut t = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        t.data_sets[0].title = String::from("Control");
        t.data_sets[1].title = String::from("Treatment");
        t.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(11.0)], vec![Cell::number(12.0)]].into();
        t.data_sets[1].cells = treat_vals.into_iter().map(|v| vec![Cell::number(v)]).collect();
        DataSheet::new(SheetId::new(id), id, TableArchetype::Column(t)).unwrap()
    };

    let mut session = session_with("CB-158 Retarget", vec![make_study("study-a", [10.0, 11.0, 12.0]), make_study("study-b", [50.0, 51.0, 52.0])]);

    run_cmds(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "res-a", "source_sheet_id": "study-a", "kind": "unpaired_t" })),
            ("graph.create", json!({ "sheet_id": "g-br", "data_sheet_id": "study-a", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-cld", "data_sheet_id": "study-a", "kind": "column" })),
            (
                "graph.addComparisonBrackets",
                json!({ "sheet_id": "g-br", "result_sheet_id": "res-a", "group_a": "Control", "group_b": "Treatment", "label_mode": "stars" }),
            ),
            (
                "graph.setCompactLetterDisplay",
                json!({ "sheet_id": "g-cld", "result_sheet_id": "res-a", "enabled": true, "pairwise_display_mode": "compact_letter_display_only" }),
            ),
            ("graph.create", json!({ "sheet_id": "g-custom", "data_sheet_id": "study-a", "kind": "column" })),
            (
                "graph.addComparisonBrackets",
                json!({ "sheet_id": "g-custom", "result_sheet_id": "res-a", "group_a": "Control", "group_b": "Treatment", "label_mode": "Manual note" }),
            ),
        ],
    );

    let scene_br_before = compile_graph(gs(&session, "g-br"), session.document()).unwrap();
    let texts_br_before: Vec<String> = scene_br_before
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(texts_br_before.iter().any(|t| t == "ns"));

    let retarget_out = ok_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "res-a", "source_sheet_id": "study-b" }));
    assert!(
        retarget_out.warnings.iter().any(|w| w.contains("g-br")) && retarget_out.warnings.iter().any(|w| w.contains("g-cld")),
        "retarget should warn about affected graphs: {:?}",
        retarget_out.warnings
    );

    let scene_br_after = compile_graph(gs(&session, "g-br"), session.document()).unwrap();
    assert!(scene_br_after.warnings.iter().any(|w| w.code == "mismatched_comparison_source"));
    let texts_br_after: Vec<String> = scene_br_after
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(!texts_br_after.iter().any(|t| t.contains('*') || t == "ns"), "stale Study B stars/ns must be omitted: {texts_br_after:?}");

    let scene_custom_after = compile_graph(gs(&session, "g-custom"), session.document()).unwrap();
    let texts_custom_after: Vec<String> = scene_custom_after
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(texts_custom_after.iter().any(|t| t == "Manual note"), "deliberate custom bracket annotation must be preserved: {texts_custom_after:?}");

    let scene_cld_after = compile_graph(gs(&session, "g-cld"), session.document()).unwrap();
    assert!(scene_cld_after.warnings.iter().any(|w| w.code == "mismatched_cld_source"));
    let cld_texts: Vec<String> = scene_cld_after
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(!cld_texts.iter().any(|t| t == "a" || t == "b"), "stale Study B CLD letters must be omitted: {cld_texts:?}");
}

#[test]
fn cb_062_cb_123_layout_orientation_swap_and_missing_tab_omission() {
    use curvebook_chart::{ScenePrimitive, compile_layout};

    let mut t = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    t.data_sets[0].title = String::from("Ctrl");
    t.data_sets[1].title = String::from("Trt");
    t.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)], vec![Cell::number(4.0)]].into();
    t.data_sets[1].cells = vec![vec![Cell::number(3.0)], vec![Cell::number(4.0)], vec![Cell::number(6.0)], vec![Cell::number(7.0)]].into();
    let ds = DataSheet::new(SheetId::new("col-boot"), "col-boot", TableArchetype::Column(t)).unwrap();
    let mut session = session_with("CB-062 & CB-123", vec![ds]);

    // CB-123: A4 Portrait -> orientation="landscape" swaps width/height and compiled canvas;
    // Letter Landscape -> orientation="portrait" swaps back to portrait.
    run_cmds(&mut session, &[("layout.create", json!({ "sheet_id": "lay-ori", "preset": "a4_portrait" }))]);
    let init_ls = session.document().layout_sheet(&SheetId::new("lay-ori")).unwrap();
    let init_pt = init_ls.spec.page_size_pt();
    assert!(init_pt.height > init_pt.width, "a4_portrait starts portrait: {init_pt:?}");

    run_cmds(&mut session, &[("layout.setSpec", json!({ "sheet_id": "lay-ori", "orientation": "landscape" }))]);
    let land_ls = session.document().layout_sheet(&SheetId::new("lay-ori")).unwrap();
    let land_pt = land_ls.spec.page_size_pt();
    assert!(land_pt.width > land_pt.height && (land_pt.width - init_pt.height).abs() < 1e-6, "landscape must swap pt: {land_pt:?}");
    let sc_land = compile_layout(land_ls, session.document()).unwrap();
    assert!((sc_land.width_pt - land_pt.width).abs() < 1e-6 && (sc_land.height_pt - land_pt.height).abs() < 1e-6);

    run_cmds(
        &mut session,
        &[
            ("layout.setSpec", json!({ "sheet_id": "lay-ori", "preset": "letter_landscape" })),
            ("layout.setSpec", json!({ "sheet_id": "lay-ori", "orientation": "portrait" })),
        ],
    );
    let port_ls = session.document().layout_sheet(&SheetId::new("lay-ori")).unwrap();
    let port_pt = port_ls.spec.page_size_pt();
    assert!((port_pt.width - 612.0).abs() < 0.5 && (port_pt.height - 792.0).abs() < 0.5, "letter portrait expected 612x792: {port_pt:?}");

    // CB-062: Embed `bootstrap-ci` tab in layout, disable bootstrap via `analysis.updateParams`,
    // then verify layout scene never substitutes the summary t-test tab.
    run_cmds(
        &mut session,
        &[
            (
                "stats.run",
                json!({
                    "sheet_id": "res-boot",
                    "source_sheet_id": "col-boot",
                    "kind": "unpaired_t",
                    "bootstrap_ci": { "method": "percentile", "resamples": 200, "seed": 7 }
                }),
            ),
            (
                "layout.addPanel",
                json!({
                    "sheet_id": "lay-ori",
                    "panel_id": "tbl-boot",
                    "kind": "live_table",
                    "source_sheet_id": "res-boot",
                    "tab_id": "bootstrap-ci",
                    "bounds_pt": [40.0, 40.0, 320.0, 140.0]
                }),
            ),
        ],
    );
    let ls_before = session.document().layout_sheet(&SheetId::new("lay-ori")).unwrap();
    let sc_before = compile_layout(ls_before, session.document()).unwrap();
    assert!(sc_before.warnings.is_empty(), "bootstrap-ci tab should resolve cleanly: {:?}", sc_before.warnings);

    run_cmds(&mut session, &[("analysis.updateParams", json!({ "sheet_id": "res-boot", "bootstrap_ci": null }))]);
    let ls_after = session.document().layout_sheet(&SheetId::new("lay-ori")).unwrap();
    let sc_after = compile_layout(ls_after, session.document()).unwrap();
    assert!(sc_after.warnings.iter().any(|w| w.code == "missing_result_tab"), "warnings: {:?}", sc_after.warnings);
    let after_texts: Vec<String> = sc_after
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(
        !after_texts.iter().any(|t| t.contains("P value") || t.contains("Unpaired")),
        "missing bootstrap-ci tab must NOT show ordinary t-test table in layout: {after_texts:?}"
    );
}

#[test]
fn cb_131_engine_rejects_reversed_and_overlapping_broken_axis_segments() {
    let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 3).unwrap();
    for (r, (xv, yv)) in [(1.0, 2.0), (2.0, 500.0), (3.0, 1050.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(xv);
        xy.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let ds = DataSheet::new(SheetId::new("xy-brk"), "Broken", TableArchetype::Xy(xy)).unwrap();
    let mut session = session_with("CB-131 Broken Axis", vec![ds]);
    run_cmds(&mut session, &[("graph.create", json!({ "sheet_id": "g-brk", "data_sheet_id": "xy-brk", "kind": "xy" }))]);

    for (min0, max0, min1, max1) in [(990.0, 1110.0, 0.0, 12.0), (0.0, 12.0, 10.0, 20.0)] {
        let err = session
            .execute(
                "graph.setSpec",
                json!({
                    "sheet_id": "g-brk",
                    "y_axis": {
                        "segments": [
                            json!(curvebook_doc::AxisSegment { min: Some(min0), max: Some(max0), scale: curvebook_doc::AxisScale::Linear, length_share: 0.5, ..curvebook_doc::AxisSegment::default() }),
                            json!(curvebook_doc::AxisSegment { min: Some(min1), max: Some(max1), scale: curvebook_doc::AxisScale::Linear, length_share: 0.5, ..curvebook_doc::AxisSegment::default() })
                        ]
                    }
                }),
            )
            .expect_err("reversed or overlapping broken axis segments must be rejected");
        assert!(err.message().contains("segment 0") && err.message().contains("segment 1"), "error must name both segments: {err:?}");
    }
}

#[test]
fn cb_081_cb_122_emf_translucent_warning_and_layout_off_page_warnings() {
    let ds = col_sheet("ds-122", "Groups", &[("A", &[10.0, 12.0]), ("B", &[20.0, 22.0])]);
    let mut session = session_with("CB-122 + CB-081", vec![ds]);
    run_cmds(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-bar", "data_sheet_id": "ds-122", "kind": "column" })),
            ("layout.create", json!({ "sheet_id": "lay-oob", "title": "OOB" })),
        ],
    );

    // CB-081: Translucent bar fill on EMF export emits `emf_translucent_fill_flattened` warning.
    ok_cmd(
        &mut session,
        "graph.setSeries",
        json!({
            "sheet_id": "g-bar",
            "series": [{
                "series_index": 0,
                "alpha": 0.5
            }]
        }),
    );
    let emf_out = ok_cmd(&mut session, "graph.exportEmf", json!({ "sheet_id": "g-bar" }));
    assert!(
        emf_out.warnings.iter().any(|w| w.contains("emf_translucent_fill_flattened")),
        "expected emf_translucent_fill_flattened warning: {:?}",
        emf_out.warnings
    );

    // CB-122: Adding an off-page panel emits a warning from `layout.addPanel` and from figure export.
    let add_out = ok_cmd(
        &mut session,
        "layout.addPanel",
        json!({ "sheet_id": "lay-oob", "kind": "graph", "graph_sheet_id": "g-bar", "bounds_pt": [20.0, 280.0, 200.0, 160.0] }),
    );
    assert!(
        add_out.warnings.iter().any(|w| w.contains("layout_item_out_of_bounds")),
        "layout.addPanel must warn for off-page panel: {:?}",
        add_out.warnings
    );

    // `layout.setSpec` also warns when any panel extends beyond the page.
    let spec_json = json!(session.document().layout_sheet(&SheetId::new("lay-oob")).unwrap().spec);
    let set_out = ok_cmd(
        &mut session,
        "layout.setSpec",
        json!({
            "sheet_id": "lay-oob",
            "spec": spec_json
        }),
    );
    assert!(
        set_out.warnings.iter().any(|w| w.contains("layout_item_out_of_bounds")),
        "layout.setSpec must warn for off-page panel: {:?}",
        set_out.warnings
    );

    // `export.png` and `export.svg` include layout out-of-bounds / preflight warnings.
    let png_out = ok_cmd(&mut session, "export.png", json!({ "sheet_id": "lay-oob" }));
    assert!(
        png_out.warnings.iter().any(|w| w.contains("layout_item_out_of_bounds") || w.contains("outside canvas")),
        "layout PNG export must include out-of-bounds/preflight warnings: {:?}",
        png_out.warnings
    );
}

#[test]
fn graph_create_uses_unified_v1_defaults_and_hides_auto_title() {
    use curvebook_doc::{FigureStyleProfile, SizePt};

    let ds = xy_sheet("xy-fs", "Dose Response", "Dose", &[1.0, 2.0, 3.0], &[("Resp", &[2.0, 4.0, 6.0])]);
    let mut doc = ProjectDocument::new("UnifiedV1 Defaults").unwrap();
    doc.add_data_sheet(ds).unwrap();
    let mut session = Session::from_document(doc);

    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-new", "data_sheet_id": "xy-fs", "kind": "xy" }));
    let g_new = gs(&session, "g-new");
    assert_eq!(g_new.spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(g_new.spec.canvas_size_pt, SizePt::new(252.0, 180.0));
    assert_eq!(g_new.title, "Dose Response", "sheet name stays visible in navigator");
    assert!(!g_new.spec.custom_title);
    let new_scene = compile_graph(g_new, session.document()).unwrap();
    assert!(
        !new_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Dose Response")),
        "automatic sheet-name title must be hidden on UnifiedV1 figure paper"
    );

    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-custom", "data_sheet_id": "xy-fs", "kind": "xy", "title": "Explicit Heading" }));
    let g_custom = gs(&session, "g-custom");
    assert!(g_custom.spec.custom_title);
    let custom_scene = compile_graph(g_custom, session.document()).unwrap();
    assert!(
        custom_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Explicit Heading")),
        "explicit user title must render on UnifiedV1 figure paper"
    );
}

#[test]
fn graph_update_figure_style_single_batch_and_undo() {
    use curvebook_doc::{CompactLetterDisplaySpec, EquationDisplayMode, FigureStyle, FigureStyleProfile, GraphAnnotation, SizePt};

    let ds = xy_sheet("xy-fs", "Dose Response", "Dose", &[1.0, 2.0, 3.0], &[("Resp", &[2.0, 4.0, 6.0])]);
    let mut doc = ProjectDocument::new("FigureStyle Upgrade").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    let res =
        ResultSheet::new(AnalysisSpec::new("res-fit", "xy-fs", AnalysisKind::DescriptiveStats(curvebook_doc::DescriptiveSpec::default())).unwrap())
            .unwrap();
    doc.add_result_sheet(res).unwrap();

    let g_unified = GraphSheet::new_uninitialized_for_data("g-new", &ds).unwrap();
    let mut leg1 = GraphSheet::new_uninitialized_for_data("g-leg-1", &ds).unwrap();
    leg1.spec.figure_style = FigureStyle::legacy_v1();
    leg1.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    let mut cld1 = CompactLetterDisplaySpec::new(SheetId::new("res-fit"));
    cld1.font_size_pt = 9.5; // exact legacy default -> should inherit UnifiedV1 (8.5)
    leg1.spec.compact_letter_display = Some(cld1);
    leg1.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-fit"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(40.0, 40.0, 120.0, 30.0),
        font_size_pt: 10.0, // exact legacy default -> should inherit UnifiedV1 (8.5)
        bordered: false,
    });
    if let Some(eb) = leg1.spec.series[0].y_error_bars.as_mut() {
        eb.stroke_width_pt = 1.75; // explicit override -> preserved!
        eb.cap_width_pt = 4.0; // exact legacy default -> inherited
    }

    let mut leg2 = GraphSheet::new_uninitialized_for_data("g-leg-2", &ds).unwrap();
    leg2.spec.figure_style = FigureStyle::legacy_v1();
    leg2.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    let mut cld2 = CompactLetterDisplaySpec::new(SheetId::new("res-fit"));
    cld2.font_size_pt = 11.0; // explicit override -> preserved!
    leg2.spec.compact_letter_display = Some(cld2);

    doc.add_graph_sheet(g_unified).unwrap();
    doc.add_graph_sheet(leg1).unwrap();
    doc.add_graph_sheet(leg2).unwrap();
    let mut session = Session::from_document(doc);

    let out1 = ok_cmd(&mut session, "graph.updateFigureStyle", json!({ "sheet_id": "g-leg-1" }));
    assert!(out1.mutated);
    assert_eq!(out1.payload["updated_sheet_ids"], json!(["g-leg-1"]));
    assert_eq!(out1.payload["preserved_override_count"], json!(1));
    let g1 = gs(&session, "g-leg-1");
    assert_eq!(g1.spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(g1.spec.compact_letter_display.as_ref().unwrap().font_size_pt, 8.5);
    assert!(matches!(g1.spec.annotations[0], GraphAnnotation::ModelEquation { font_size_pt, .. } if (font_size_pt - 8.5).abs() < 1e-9));
    assert_eq!(g1.spec.series[0].y_error_bars.as_ref().unwrap().stroke_width_pt, 1.75);
    assert_eq!(gs(&session, "g-leg-2").spec.figure_style.profile, FigureStyleProfile::LegacyV1);

    ok_cmd(&mut session, "edit.undo", json!({}));
    assert_eq!(gs(&session, "g-leg-1").spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    assert_eq!(gs(&session, "g-leg-1").spec.compact_letter_display.as_ref().unwrap().font_size_pt, 9.5);

    let out_all = ok_cmd(&mut session, "graph.updateFigureStyle", json!({ "all_graphs": true }));
    assert!(out_all.mutated);
    assert_eq!(out_all.payload["updated_sheet_ids"], json!(["g-leg-1", "g-leg-2"]));
    assert_eq!(out_all.payload["skipped_sheet_ids"], json!(["g-new"]));
    assert_eq!(out_all.payload["preserved_override_count"], json!(2));
    assert_eq!(gs(&session, "g-leg-2").spec.compact_letter_display.as_ref().unwrap().font_size_pt, 11.0);

    ok_cmd(&mut session, "edit.undo", json!({}));
    assert_eq!(gs(&session, "g-leg-1").spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    assert_eq!(gs(&session, "g-leg-2").spec.figure_style.profile, FigureStyleProfile::LegacyV1);

    ok_cmd(&mut session, "edit.redo", json!({}));
    assert_eq!(gs(&session, "g-leg-1").spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(gs(&session, "g-leg-2").spec.figure_style.profile, FigureStyleProfile::UnifiedV1);

    let out_noop = ok_cmd(&mut session, "graph.updateFigureStyle", json!({ "all_graphs": true }));
    assert!(!out_noop.mutated);
}

#[test]
fn graph_apply_style_from_four_groups_isolation_and_full_copy() {
    let ds = seed_two_group_col("d-4g");
    let mut doc = ProjectDocument::new("FourGroups").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut donor = GraphSheet::new_uninitialized_for_data("g-donor", &ds).unwrap();
    donor.spec.palette = PaletteId::PaulTolVibrant;
    donor.spec.paper_fill = Some(Rgba8::rgba(245, 245, 245, 255));
    donor.spec.canvas_size_pt = curvebook_doc::SizePt::new(300.0, 210.0);
    donor.spec.frame_preset = FramePreset::PlainBoxed;
    donor.spec.figure_style.type_roles.title_pt = Some(13.0);
    donor.spec.figure_style.type_roles.tick_pt = Some(9.0);
    donor.spec.figure_style.stroke_roles.axis_pt = Some(1.4);
    donor.spec.figure_style.stroke_roles.grid_pt = Some(0.6);
    donor.spec.legend.visible = false;
    donor.spec.legend.bordered = true;
    donor.spec.figure_style.type_roles.legend_pt = Some(7.0);
    donor.spec.figure_style.stroke_roles.error_bar_pt = Some(1.3);
    donor.spec.figure_style.marker_role.diameter_pt = Some(6.5);
    donor.spec.figure_style.stroke_roles.data_line_pt = Some(1.6);
    donor.spec.figure_style.stroke_roles.arrow_pt = Some(1.4);
    donor.spec.figure_style.type_roles.annotation_pt = Some(9.5);
    donor.spec.figure_style.spacing.md_pt = Some(8.0);
    doc.add_graph_sheet(donor).unwrap();

    for id in ["g-pal", "g-frame", "g-eb", "g-marks", "g-full"] {
        doc.add_graph_sheet(GraphSheet::new_uninitialized_for_data(id, &ds).unwrap()).unwrap();
    }
    let mut session = Session::from_document(doc);

    // 1. Palette only
    ok_cmd(
        &mut session,
        "graph.applyStyleFrom",
        json!({ "sheet_id": "g-pal", "donor_sheet_id": "g-donor", "clone_palette": true, "clone_frame_and_axes": false, "clone_error_bars_and_legend": false, "clone_marks_and_annotations": false }),
    );
    assert_eq!(gs(&session, "g-pal").spec.palette, PaletteId::PaulTolVibrant);
    assert_eq!(gs(&session, "g-pal").spec.figure_style.type_roles.title_pt, None);
    assert_eq!(gs(&session, "g-pal").spec.figure_style.marker_role.diameter_pt, None);

    // 2. Frame & axes only
    ok_cmd(
        &mut session,
        "graph.applyStyleFrom",
        json!({ "sheet_id": "g-frame", "donor_sheet_id": "g-donor", "clone_palette": false, "clone_frame_and_axes": true, "clone_error_bars_and_legend": false, "clone_marks_and_annotations": false }),
    );
    let g_frame = &gs(&session, "g-frame").spec;
    assert_eq!(g_frame.palette, PaletteId::OkabeIto);
    assert_eq!(g_frame.figure_style.type_roles.title_pt, Some(13.0));
    assert_eq!(g_frame.figure_style.type_roles.tick_pt, Some(9.0));
    assert_eq!(g_frame.figure_style.stroke_roles.axis_pt, Some(1.4));
    assert_eq!(g_frame.figure_style.type_roles.legend_pt, None);
    assert_eq!(g_frame.figure_style.marker_role.diameter_pt, None);

    // 3. Error bars & legend only
    ok_cmd(
        &mut session,
        "graph.applyStyleFrom",
        json!({ "sheet_id": "g-eb", "donor_sheet_id": "g-donor", "clone_palette": false, "clone_frame_and_axes": false, "clone_error_bars_and_legend": true, "clone_marks_and_annotations": false }),
    );
    let g_eb = &gs(&session, "g-eb").spec;
    assert_eq!(g_eb.figure_style.type_roles.legend_pt, Some(7.0));
    assert_eq!(g_eb.figure_style.stroke_roles.error_bar_pt, Some(1.3));
    assert_eq!(g_eb.figure_style.type_roles.title_pt, None);
    assert_eq!(g_eb.figure_style.marker_role.diameter_pt, None);

    // 4. Marks & annotations only
    ok_cmd(
        &mut session,
        "graph.applyStyleFrom",
        json!({ "sheet_id": "g-marks", "donor_sheet_id": "g-donor", "clone_palette": false, "clone_frame_and_axes": false, "clone_error_bars_and_legend": false, "clone_marks_and_annotations": true }),
    );
    let g_marks = &gs(&session, "g-marks").spec;
    assert_eq!(g_marks.palette, PaletteId::OkabeIto);
    assert_eq!(g_marks.figure_style.type_roles.title_pt, None);
    assert_eq!(g_marks.figure_style.type_roles.legend_pt, None);
    assert_eq!(g_marks.figure_style.marker_role.diameter_pt, Some(6.5));
    assert_eq!(g_marks.figure_style.stroke_roles.data_line_pt, Some(1.6));
    assert_eq!(g_marks.figure_style.stroke_roles.arrow_pt, Some(1.4));
    assert_eq!(g_marks.figure_style.type_roles.annotation_pt, Some(9.5));
    assert_eq!(g_marks.figure_style.spacing.md_pt, Some(8.0));

    // 5. Full copy (all flags omitted -> all 4 true)
    let out_full = ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "sheet_id": "g-full", "donor_sheet_id": "g-donor" }));
    assert_eq!(out_full.payload["clone_marks_and_annotations"], json!(true));
    let g_full = &gs(&session, "g-full").spec;
    assert_eq!(g_full.palette, PaletteId::PaulTolVibrant);
    assert_eq!(g_full.figure_style.type_roles.title_pt, Some(13.0));
    assert_eq!(g_full.figure_style.type_roles.legend_pt, Some(7.0));
    assert_eq!(g_full.figure_style.marker_role.diameter_pt, Some(6.5));
    assert_eq!(g_full.figure_style.spacing.md_pt, Some(8.0));
}

#[test]
fn graph_apply_style_from_inheritance_and_cross_family_materialisation() {
    use curvebook_doc::{FigureStyle, FigureStyleProfile, PartsOfWholeTable};
    let ds_col = seed_two_group_col("d-col");
    let ds_xy = xy_sheet("d-xy", "XY", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 4.0, 6.0])]);
    let ds_pow = DataSheet::new("d-pow", "PoW", TableArchetype::PartsOfWhole(PartsOfWholeTable::new(1, 3).unwrap())).unwrap();
    let mut doc = ProjectDocument::new("InheritAndCrossFamily").unwrap();
    doc.add_data_sheet(ds_col.clone()).unwrap();
    doc.add_data_sheet(ds_xy.clone()).unwrap();
    doc.add_data_sheet(ds_pow.clone()).unwrap();

    // Same-profile inheritance carry-over: donor inherits (None), target had override (Some(14.0)) -> target becomes None.
    let donor_u = GraphSheet::new_uninitialized_for_data("g-u-donor", &ds_col).unwrap();
    let mut target_u = GraphSheet::new_uninitialized_for_data("g-u-target", &ds_col).unwrap();
    target_u.spec.figure_style.type_roles.title_pt = Some(14.0);

    // Mixed-profile: UnifiedV1 donor (arrow_pt=1.0, leader_pt=0.5) -> LegacyV1 XY target (arrow_pt=1.25, leader_pt=0.65, data_line_pt=1.5).
    let mut target_leg_xy = GraphSheet::new_uninitialized_for_data("g-leg-xy", &ds_xy).unwrap();
    target_leg_xy.spec.figure_style = FigureStyle::legacy_v1();

    // Cross-family within LegacyV1: PartsOfWhole donor (tick_pt=8.0, axis_pt=0.9, data_line_pt=0.9) -> LegacyV1 XY target (tick_pt=8.5, axis_pt=1.0, data_line_pt=1.5).
    let mut donor_leg_pow = GraphSheet::new_uninitialized_for_data("g-leg-pow", &ds_pow).unwrap();
    donor_leg_pow.spec.figure_style = FigureStyle::legacy_v1();
    let mut target_leg_xy2 = GraphSheet::new_uninitialized_for_data("g-leg-xy-2", &ds_xy).unwrap();
    target_leg_xy2.spec.figure_style = FigureStyle::legacy_v1();

    doc.add_graph_sheet(donor_u).unwrap();
    doc.add_graph_sheet(target_u).unwrap();
    doc.add_graph_sheet(target_leg_xy).unwrap();
    doc.add_graph_sheet(donor_leg_pow).unwrap();
    doc.add_graph_sheet(target_leg_xy2).unwrap();
    let mut session = Session::from_document(doc);

    // 1. Inheritance carry-over when effective defaults match.
    ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "sheet_id": "g-u-target", "donor_sheet_id": "g-u-donor" }));
    assert_eq!(gs(&session, "g-u-target").spec.figure_style.type_roles.title_pt, None);

    // 2. Mixed-profile materialisation without changing target's profile.
    ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "sheet_id": "g-leg-xy", "donor_sheet_id": "g-u-donor" }));
    let leg1 = &gs(&session, "g-leg-xy").spec.figure_style;
    assert_eq!(leg1.profile, FigureStyleProfile::LegacyV1);
    assert_eq!(leg1.stroke_roles.arrow_pt, Some(1.0));
    assert_eq!(leg1.stroke_roles.leader_pt, Some(0.5));
    assert_eq!(leg1.stroke_roles.data_line_pt, Some(1.0));
    assert_eq!(leg1.type_roles.tick_pt, None); // both 8.5 -> stays inherited!

    // 3. Cross-family LegacyV1 materialisation (PartsOfWhole -> XY).
    ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "sheet_id": "g-leg-xy-2", "donor_sheet_id": "g-leg-pow" }));
    let leg2 = &gs(&session, "g-leg-xy-2").spec.figure_style;
    assert_eq!(leg2.profile, FigureStyleProfile::LegacyV1);
    assert_eq!(leg2.type_roles.tick_pt, Some(8.0));
    assert_eq!(leg2.stroke_roles.axis_pt, Some(0.9));
    assert_eq!(leg2.stroke_roles.data_line_pt, Some(0.9));
    assert_eq!(leg2.type_roles.title_pt, None); // both 12.0 -> stays inherited!
}

#[test]
fn graph_apply_style_from_journal_replay_and_preserved_overrides() {
    let ds = seed_two_group_col("d-jr");
    let mut doc = ProjectDocument::new("JournalAndOverrides").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut donor = GraphSheet::new_uninitialized_for_data("g-donor", &ds).unwrap();
    donor.spec.palette = PaletteId::PaulTolVibrant;
    donor.spec.frame_preset = FramePreset::PlainBoxed;
    donor.spec.figure_style.marker_role.diameter_pt = Some(7.0);

    let mut target_legacy_call = GraphSheet::new_uninitialized_for_data("g-legacy-call", &ds).unwrap();
    target_legacy_call.spec.figure_style.marker_role.diameter_pt = Some(4.5);

    let mut target_ov = GraphSheet::new_uninitialized_for_data("g-ov", &ds).unwrap();
    // 1) Custom per-series fill color override (does not match OkabeIto swatch 0)
    if let GraphicalDataObject::BarWithReplicates { fill_color, .. } = &mut target_ov.spec.series[0].gdo {
        *fill_color = Rgba8::rgba(255, 0, 128, 255);
    }
    // 2) Per-series bar width override
    target_ov.spec.series[0].bar_width_override_pt = Some(18.0);
    // 3) Per-point override
    target_ov.spec.point_overrides.push(curvebook_doc::PointStyleOverride {
        series_index: 0,
        point_index: 0,
        size_pt: Some(9.0),
        ..curvebook_doc::PointStyleOverride::default()
    });

    doc.add_graph_sheet(donor).unwrap();
    doc.add_graph_sheet(target_legacy_call).unwrap();
    doc.add_graph_sheet(target_ov).unwrap();
    let mut session = Session::from_document(doc);

    // Older selective call omitting `clone_marks_and_annotations` -> defaults to false (journal replay safety).
    let out_old = ok_cmd(
        &mut session,
        "graph.applyStyleFrom",
        json!({ "sheet_id": "g-legacy-call", "donor_sheet_id": "g-donor", "clone_palette": false, "clone_frame_and_axes": true, "clone_error_bars_and_legend": false }),
    );
    assert_eq!(out_old.payload["clone_marks_and_annotations"], json!(false));
    assert_eq!(gs(&session, "g-legacy-call").spec.frame_preset, FramePreset::PlainBoxed);
    assert_eq!(gs(&session, "g-legacy-call").spec.figure_style.marker_role.diameter_pt, Some(4.5));

    // Preserved target overrides: kept intact and counted.
    let out_ov = ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "sheet_id": "g-ov", "donor_sheet_id": "g-donor" }));
    assert_eq!(out_ov.payload["preserved_override_count"], json!(3));
    let ov_spec = &gs(&session, "g-ov").spec;
    assert_eq!(ov_spec.palette, PaletteId::PaulTolVibrant);
    assert!(
        matches!(ov_spec.series[0].gdo, GraphicalDataObject::BarWithReplicates { fill_color, .. } if fill_color == Rgba8::rgba(255, 0, 128, 255))
    );
    assert_eq!(ov_spec.series[0].bar_width_override_pt, Some(18.0));
    assert_eq!(ov_spec.point_overrides.len(), 1);
}

#[test]
fn axis_link_groups_f5_3_lifecycle_validation_and_union_autorange() {
    let mut doc = ProjectDocument::new("Axis Link Groups").unwrap();
    let ds_xy = xy_sheet(
        "d-xy",
        "Dose",
        "X",
        &[1.0, 2.0, 3.0, 4.0],
        &[("S1", &[2.0, 4.0, 5.0, 3.0]), ("S2", &[3.0, 6.0, 8.0, 7.0]), ("S3", &[1.5, 2.5, 3.5, 2.0])],
    );
    doc.add_data_sheet(ds_xy).unwrap();
    let mut session = Session::from_document(doc);

    // 1. `one_per_data_set` auto-links X and Y on XY graphs.
    let created =
        ok_cmd(&mut session, "graph.create", json!({ "data_sheet_id": "d-xy", "sheet_id": "g-set", "one_per_data_set": true, "kind": "xy" }));
    let link_ids = created.payload["axis_link_group_ids"].as_array().expect("axis_link_group_ids array");
    assert_eq!(link_ids.len(), 2, "XY one_per_data_set should create X and Y link groups");
    assert_eq!(session.document().axis_link_groups.len(), 2);

    // Union autorange: g-set_1 (max Y=5) and g-set_2 (max Y=8) share identical resolved Y domain.
    let sc1 = compile_graph(gs(&session, "g-set_1"), session.document()).expect("compile g-set_1");
    let sc2 = compile_graph(gs(&session, "g-set_2"), session.document()).expect("compile g-set_2");
    assert_eq!(sc1.resolved_y_domain, sc2.resolved_y_domain);
    let initial_y_hi = sc1.resolved_y_domain.expect("y domain").1;
    assert!(initial_y_hi >= 8.0);

    // 2. Adding a larger observation to g-set_2 extends g-set_1's Y domain too; excluding shrinks both.
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d-xy", "row": 3, "col": 1, "value": 45.0 }));
    let sc1_ext = compile_graph(gs(&session, "g-set_1"), session.document()).expect("compile ext g-set_1");
    let sc2_ext = compile_graph(gs(&session, "g-set_2"), session.document()).expect("compile ext g-set_2");
    assert_eq!(sc1_ext.resolved_y_domain, sc2_ext.resolved_y_domain);
    assert!(sc1_ext.resolved_y_domain.expect("ext y domain").1 >= 45.0);

    ok_cmd(&mut session, "table.excludeCells", json!({ "sheet_id": "d-xy", "cells": [{ "row": 3, "col": 1, "subcol": 0 }], "excluded": true }));
    let sc1_shrunk = compile_graph(gs(&session, "g-set_1"), session.document()).expect("compile shrunk g-set_1");
    assert!(sc1_shrunk.resolved_y_domain.expect("shrunk y domain").1 < 20.0);

    // 3. Transform / break edits while linked fail with typed BadInput unless `propagate_to_link_group: true`.
    assert_err_code(&mut session, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "scale": "log10" } }), ErrorCode::BadInput);
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "scale": "log10" }, "propagate_to_link_group": true }));
    assert_eq!(gs(&session, "g-set_2").spec.y_axis.segments[0].scale, curvebook_doc::GraphAxisScale::Log10);
    // Revert back to linear for manual limit tests.
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "scale": "linear" }, "propagate_to_link_group": true }));

    // 4. Manual limit propagation & unlink isolation.
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "min": 0.0, "max": 25.0 } }));
    assert_eq!(gs(&session, "g-set_2").spec.y_axis.segments[0].min, Some(0.0));
    assert_eq!(gs(&session, "g-set_2").spec.y_axis.segments[0].max, Some(25.0));

    ok_cmd(&mut session, "graph.unlinkAxes", json!({ "sheet_id": "g-set_3", "axis": "y" }));
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "min": 0.0, "max": 60.0 } }));
    assert_eq!(gs(&session, "g-set_2").spec.y_axis.segments[0].max, Some(60.0));
    assert_eq!(gs(&session, "g-set_3").spec.y_axis.segments[0].max, Some(25.0));

    // 5. Duplicating a linked graph creates an unlinked copy by default; deleting a member prunes the group.
    ok_cmd(&mut session, "sheet.duplicate", json!({ "sheet_id": "g-set_1", "new_sheet_id": "g-copy" }));
    assert!(session.document().axis_link_group_for_graph(&SheetId::new("g-copy"), curvebook_doc::AxisSlot::Y).is_none());

    ok_cmd(&mut session, "sheet.delete", json!({ "sheet_id": "g-set_2" }));
    let y_group = session.document().axis_link_group_for_graph(&SheetId::new("g-set_1"), curvebook_doc::AxisSlot::Y).expect("y group");
    assert!(!y_group.members.contains(&SheetId::new("g-set_2")));

    // 6. Refusal on categorical axis, mismatched scale transform, and mismatched axis breaks.
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-col", "title": "Groups", "kind": "column", "cols": 2, "rows": 3 }));
    ok_cmd(&mut session, "graph.create", json!({ "data_sheet_id": "d-col", "sheet_id": "g-col-1", "kind": "column" }));
    ok_cmd(&mut session, "graph.create", json!({ "data_sheet_id": "d-col", "sheet_id": "g-col-2", "kind": "column" }));
    assert_err_code(&mut session, "graph.linkAxes", json!({ "axis": "x", "sheet_ids": ["g-col-1", "g-col-2"] }), ErrorCode::BadInput);
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-col-2", "y_axis": { "scale": "log10" } }));
    assert_err_code(&mut session, "graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g-col-1", "g-col-2"] }), ErrorCode::BadInput);
    ok_cmd(
        &mut session,
        "graph.setAxes",
        json!({ "sheet_id": "g-col-2", "y_axis": { "segments": [{ "scale": "linear", "max": 5.0, "length_share": 0.5 }, { "scale": "linear", "min": 20.0, "length_share": 0.5 }] } }),
    );
    assert_err_code(&mut session, "graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g-col-1", "g-col-2"] }), ErrorCode::BadInput);
}

#[test]
fn graph_dismiss_restore_advisories_and_direct_label_offset_are_undoable() {
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-xy", "title": "XY", "kind": "xy", "cols": 2, "rows": 4 }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "d-xy", "title": "XY Graph" }));

    // 1. Dismiss advisory (undoable + idempotent).
    let d1 = ok_cmd(&mut session, "graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "advisory_angle_encoding" }));
    assert!(d1.mutated);
    assert_eq!(gs(&session, "g-xy").spec.dismissed_advisories, vec!["advisory_angle_encoding"]);

    let d1_repeat = ok_cmd(&mut session, "graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "advisory_angle_encoding" }));
    assert!(!d1_repeat.mutated);

    ok_cmd(&mut session, "graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "advisory_overplotting" }));
    assert_eq!(gs(&session, "g-xy").spec.dismissed_advisories.len(), 2);

    // Restore single code, then restore all, then undo/redo.
    let r1 = ok_cmd(&mut session, "graph.restoreAdvisories", json!({ "sheet_id": "g-xy", "code": "advisory_angle_encoding" }));
    assert!(r1.mutated);
    assert_eq!(gs(&session, "g-xy").spec.dismissed_advisories, vec!["advisory_overplotting"]);

    let r_all = ok_cmd(&mut session, "graph.restoreAdvisories", json!({ "sheet_id": "g-xy" }));
    assert!(r_all.mutated);
    assert!(gs(&session, "g-xy").spec.dismissed_advisories.is_empty());

    ok_cmd(&mut session, "edit.undo", json!({}));
    assert_eq!(gs(&session, "g-xy").spec.dismissed_advisories, vec!["advisory_overplotting"]);

    // 2. Direct label offset set + reset + undo/redo + validation.
    let mv = ok_cmd(&mut session, "graph.setDirectLabelOffset", json!({ "sheet_id": "g-xy", "series_index": 0, "offset_pt": [12.5, -6.0] }));
    assert!(mv.mutated);
    assert_eq!(gs(&session, "g-xy").spec.series[0].direct_label_offset_pt, Some((12.5, -6.0)));

    ok_cmd(&mut session, "edit.undo", json!({}));
    assert_eq!(gs(&session, "g-xy").spec.series[0].direct_label_offset_pt, None);

    ok_cmd(&mut session, "edit.redo", json!({}));
    assert_eq!(gs(&session, "g-xy").spec.series[0].direct_label_offset_pt, Some((12.5, -6.0)));

    let reset = ok_cmd(&mut session, "graph.setDirectLabelOffset", json!({ "sheet_id": "g-xy", "series_index": 0, "offset_pt": null }));
    assert!(reset.mutated);
    assert_eq!(gs(&session, "g-xy").spec.series[0].direct_label_offset_pt, None);

    assert!(session.execute("graph.setDirectLabelOffset", json!({ "sheet_id": "g-xy", "series_index": 99, "offset_pt": [1.0, 2.0] })).is_err());
    assert!(session.execute("graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "   " })).is_err());
}

#[test]
fn graph_link_axes_rejects_manual_limits_on_broken_axis_and_format_selected_points_rejects_unknown_mode() {
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "title": "XY1", "kind": "xy", "cols": 1, "rows": 4 }));
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d2", "title": "XY2", "kind": "xy", "cols": 1, "rows": 4 }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d2", "title": "G2" }));

    // CB-990: Broken Y-axis on both graphs + manual_limits must fail with BadInput at /manual_limits.
    let broken_y = json!({
        "segments": [
            { "scale": "linear", "max": 5.0, "length_share": 0.5 },
            { "scale": "linear", "min": 20.0, "length_share": 0.5 }
        ]
    });
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g1", "y_axis": broken_y }));
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g2", "y_axis": broken_y }));

    let link_err = session
        .execute("graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g1", "g2"], "manual_limits": [0.0, 30.0] }))
        .expect_err("manual_limits on broken axis must be rejected");
    assert_eq!(link_err.code, ErrorCode::BadInput);
    assert_eq!(link_err.details.as_ref().and_then(|d| d.get("pointer")).and_then(|v| v.as_str()), Some("/manual_limits"));

    // CB-991: Unknown mode in graph.formatSelectedPoints must fail with BadInput at /mode.
    let mode_err = session
        .execute(
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g1", "mode": "delete", "points": [{ "series_index": 0, "point_index": 0 }], "color": "#FF0000" }),
        )
        .expect_err("unknown mode must be rejected");
    assert_eq!(mode_err.code, ErrorCode::BadInput);
    assert_eq!(mode_err.details.as_ref().and_then(|d| d.get("pointer")).and_then(|v| v.as_str()), Some("/mode"));
}

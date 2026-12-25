#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Graph creation, presets, styling, annotations, embedded images, point overrides, brackets, and layout command tests.

use std::fs;
use std::io::Cursor;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use curvebook_chart::{ChartScene, PathCmd, ScenePrimitive, compile_graph, compile_layout};
use curvebook_doc::{
    AxisScale, AxisSegment, AxisSlot, FigureStyle, FigureStyleProfile, GraphAxisScale, PartsOfWholeTable, PointStyleOverride, SizePt,
};
use curvebook_engine::dag::{self, recalculate_project};
use curvebook_format::{FormatError, detect_dependency_cycles};
use curvebook_palette::{LineDashStyle, PaletteId, Rgba8};
use curvebook_pdf::{PdfColorSpace, PdfExportOptions, render_pdf};
use curvebook_render::{RenderTargetSpec, encode_png, render_scene};
use curvebook_svg::{SvgExportOptions, render_svg, validate_svg_structure};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

use crate::common::{
    TempDir, TempWorkspace, add_graph_with_spec, add_result, apply_style_flags, assert_bad_input, assert_bad_inputs, assert_bad_ptr_named,
    assert_cmd_bad_ptr_matrix, assert_cmd_err_matrix, assert_err_cases, assert_err_code, assert_err_matrix, assert_err_named,
    assert_sheet_bad_inputs, assert_sheet_err_matrix, col_sheet, decode_base64, ds, encode_base64, err_cmd, fill_to_cap, grouped_rep_sheet, gs, ls,
    mk_graph, mv_sheet, num_cells, ok_cmd, redo, rs, run_analysis, run_cmds, run_wire_as_typed, save_and_reopen, session_with, set_cell, set_kind,
    undo, xy_sheet,
};
use crate::prelude::*;

pub(crate) fn encode_quadrant_png(w: u32, h: u32) -> Vec<u8> {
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
    let LayoutItem::EmbeddedImage { bounds_pt: lb, badge_override, border: lborder, rotation_deg: lrot, .. } =
        ls(&s, "lay-1").spec.items.iter().find(|it| it.id() == "img-pasted").unwrap()
    else {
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
    undo(&mut s);
    assert_eq!(ls(&s, "lay-1").spec.items[2].id(), "img-pasted");
    redo(&mut s);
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
        let i = ((tl_y * img.width_px + tl_x) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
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
        assert!(b1 == render_pdf(&scene_lay, &opts).unwrap() && String::from_utf8_lossy(&b1).contains(marker));
    }
    for (cmd_id, sheet_id) in [("graph.exportEmf", "g-1"), ("layout.exportEmf", "lay-1")] {
        let e1 = exp_b64(&mut s, cmd_id, json!({ "sheet_id": sheet_id }));
        assert!(
            e1 == exp_b64(&mut s, cmd_id, json!({ "sheet_id": sheet_id }))
                && e1.len() >= 88
                && &e1[40..44] == b" EMF"
                && (find_emf_record(&e1, 81) || find_emf_record(&e1, 114))
        );
    }
}

// ---------------------------------------------------------------------------
// Batch graph, axes/series, transform create_graph, pasteResultTable, & layouts
// ---------------------------------------------------------------------------

#[test]
fn graph_create_defaults_one_per_data_set_result_source_and_cap() {
    // 1. one_per_data_set, y_axis_title, undo/redo, & atomic cap.
    let mut s = Session::from_document(seed_column_doc());
    let res = ok_cmd(
        &mut s,
        "graph.create",
        json!({ "data_sheet_id": "d-col", "one_per_data_set": true, "y_axis_title": "Normalized Signal", "kind": "column" }),
    );
    assert_eq!(res.payload["created_count"], 3);
    let ids = res.payload["sheet_ids"].as_array().unwrap();
    assert_eq!(ids.len(), 3);
    for (idx, v) in ids.iter().enumerate() {
        let g = gs(&s, v.as_str().unwrap());
        assert_eq!((g.spec.series.len(), g.spec.series[0].data_set_index, g.spec.y_axis.title.as_str()), (1, idx, "Normalized Signal"));
        assert!(!g.title.is_empty() && g.spec.title.is_empty() && !g.spec.custom_title);
    }
    assert_eq!(s.document().graph_sheets.len(), 3);
    undo(&mut s);
    assert_eq!(s.document().graph_sheets.len(), 0);
    redo(&mut s);
    assert_eq!(s.document().graph_sheets.len(), 3);

    let mut capped_doc = seed_column_doc();
    fill_to_cap(&mut capped_doc, 2);
    let mut capped = Session::from_document(capped_doc);
    let before = capped.document().total_sheet_count();
    assert_err_code(&mut capped, "graph.create", json!({ "data_sheet_id": "d-col", "one_per_data_set": true }), ErrorCode::ResourceLimit);
    assert_eq!(capped.document().total_sheet_count(), before);

    // 2. R2-S07-15 (result sheet source) & UnifiedV1 defaults / auto-title hiding.
    let mut su = session_with(
        "UnifiedV1",
        vec![xy_sheet("xy-fs", "Dose Response", "Dose", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Resp", &[3.5, 6.0, 8.5, 11.0, 13.5])])],
    );
    run_wire_as_typed(
        &mut su,
        &[
            ("fit.run", json!({ "source_sheet_id": "xy-fs", "sheet_id": "res-lin", "kind": "linear" })),
            ("graph.create", json!({ "sheet_id": "g-from-res", "data_sheet_id": "res-lin" })),
            ("graph.create", json!({ "sheet_id": "g-new", "data_sheet_id": "xy-fs", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-custom", "data_sheet_id": "xy-fs", "kind": "xy", "title": "Explicit Heading" })),
        ],
    );
    assert!(su.document().graph_sheet(&SheetId::new("g-from-res")).is_some());
    let g_new = gs(&su, "g-new");
    assert_eq!(
        (g_new.spec.figure_style.profile, g_new.spec.canvas_size_pt, g_new.title.as_str(), g_new.spec.custom_title),
        (FigureStyleProfile::UnifiedV1, SizePt::new(252.0, 180.0), "Dose Response", false)
    );
    assert!(!scene_texts(&compile_graph(g_new, su.document()).unwrap()).iter().any(|t| t == "Dose Response"));
    assert!(
        gs(&su, "g-custom").spec.custom_title
            && scene_texts(&compile_graph(gs(&su, "g-custom"), su.document()).unwrap()).iter().any(|t| t == "Explicit Heading")
    );
}

#[test]
fn graph_set_spec_axes_series_and_broken_axis_segments() {
    // 1. All R13 fields on setSpec / setAxes / setSeries.
    let mut s = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut s,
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
    let g_xy = gs(&s, "g-xy");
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
    for ser in &g_xy.spec.series {
        assert!(
            (ser.offset.x_data - 0.25).abs() < 1e-9
                && (ser.offset.x_pt - 6.0).abs() < 1e-9
                && (ser.offset.y_pt + 4.0).abs() < 1e-9
                && ser.bar_width_override_pt == Some(16.0)
                && !ser.show_raw_data
        );
        if let GraphicalDataObject::ScatterAndLine { replicate_lines, line, .. } = ser.gdo {
            assert_eq!((replicate_lines, line.unwrap().color.a), (ReplicateLineMode::IndividualReplicateTrajectories, 128));
        }
    }
    let GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, .. } = gs(&s, "g-surv").spec.series[0].gdo else {
        panic!("expected KaplanMeierStep")
    };
    assert_eq!((display_metric, staircase, error_display), (SurvivalDisplayMetric::PercentCumulativeEvent, false, Some(ErrorBarMetric::Sem)));

    // 2. DA-02-06 (broken axis segments don't leak segment 0) & CB-131 (reversed/overlapping segments rejected).
    let mut sb = session_with("BrokenAxis", vec![xy_sheet("xy-brk", "Broken", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 500.0, 1050.0])])]);
    run_wire_as_typed(
        &mut sb,
        &[
            ("graph.create", json!({ "sheet_id": "g-brk", "data_sheet_id": "xy-brk", "kind": "xy" })),
            ("graph.setAxes", json!({ "sheet_id": "g-brk", "y_axis": { "min": 0.0, "max": 10.0, "major_tick_interval": 2.0 } })),
            (
                "graph.setAxes",
                json!({ "sheet_id": "g-brk", "y_axis": { "segments": [{ "min": 0.0, "max": 5.0, "length_share": 0.4 }, { "min": 50.0, "length_share": 0.6 }] } }),
            ),
        ],
    );
    let segs = &gs(&sb, "g-brk").spec.y_axis.segments;
    assert_eq!(
        (segs.len(), segs[0].min, segs[0].max, segs[1].min, segs[1].max, segs[1].major_tick_interval),
        (2, Some(0.0), Some(5.0), Some(50.0), None, None)
    );
    for (name, min0, max0, min1, max1) in [("reversed", 990.0, 1110.0, 0.0, 12.0), ("overlapping", 0.0, 12.0, 10.0, 20.0)] {
        let seg = |lo, hi| json!(AxisSegment { min: Some(lo), max: Some(hi), scale: AxisScale::Linear, length_share: 0.5, ..AxisSegment::default() });
        let err = err_cmd(&mut sb, "graph.setSpec", json!({ "sheet_id": "g-brk", "y_axis": { "segments": [seg(min0, max0), seg(min1, max1)] } }));
        assert!(err.message().contains("segment 0") && err.message().contains("segment 1"), "case `{name}`: {err:?}");
    }
}

#[test]
fn transform_create_graph_and_paste_result_table_workflows() {
    // 1. transform.run create_graph + reactive undo + atomic cap.
    let mut s = Session::from_document(seed_column_doc());
    let out = ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "res-norm", "source_sheet_id": "d-col", "kind": "normalize", "create_graph": true, "graph_sheet_id": "g-norm" }),
    );
    assert_eq!((&out.payload["graph_sheet_id"], gs(&s, "g-norm").spec.primary_source_sheet_id.as_str()), (&json!("g-norm"), "res-norm"));
    assert!(compile_graph(gs(&s, "g-norm"), s.document()).is_ok());
    undo(&mut s);
    assert!(s.document().result_sheet(&SheetId::new("res-norm")).is_none() && s.document().graph_sheet(&SheetId::new("g-norm")).is_none());
    redo(&mut s);
    assert!(s.document().graph_sheet(&SheetId::new("g-norm")).is_some());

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

    // 2. edit.pasteResultTable renders PNG/SVG/PDF & updates on upstream edit.
    let mut sp = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut sp,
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
    let g_scene = compile_graph(gs(&sp, "g-col"), sp.document()).unwrap();
    let l_scene = compile_layout(ls(&sp, "lay-tbl"), sp.document()).unwrap();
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
    ok_cmd(&mut sp, "table.setCells", json!({ "sheet_id": "d-col", "edits": [{ "row": 0, "col": 2, "value": 999.0 }] }));
    assert_ne!(svg_before, render_svg(&compile_graph(gs(&sp, "g-col"), sp.document()).unwrap(), &SvgExportOptions::default()).unwrap());
    undo(&mut sp);
    undo(&mut sp);
    assert!(ls(&sp, "lay-tbl").spec.items.is_empty());
    redo(&mut sp);
    assert_eq!(ls(&sp, "lay-tbl").spec.items.len(), 1);
}

#[test]
fn layout_equalize_reorder_orientation_missing_tab_and_warnings() {
    // 1. Equalize scaling & reorderPanel with undo/redo.
    let mut s = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut s,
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
    for eq in [
        json!({ "sheet_id": "lay-eq", "mode": "match_smallest" }),
        json!({ "sheet_id": "lay-eq", "mode": "match_largest" }),
        json!({ "sheet_id": "lay-eq", "mode": "explicit_percent", "percent": 60.0 }),
    ] {
        let panels = ok_cmd(&mut s, "layout.equalizeScaling", eq).payload["panels"].as_array().unwrap().clone();
        assert!((panels[0]["rendered_plot_width_pt"].as_f64().unwrap() - panels[1]["rendered_plot_width_pt"].as_f64().unwrap()).abs() <= 0.25);
        let (sub0, sub1) = (compile_graph(gs(&s, "g-1"), s.document()).unwrap(), compile_graph(gs(&s, "g-2"), s.document()).unwrap());
        let [LayoutItem::LiveGraph { bounds_pt: b0, scale_percent: sp0, .. }, LayoutItem::LiveGraph { bounds_pt: b1, scale_percent: sp1, .. }, _] =
            &ls(&s, "lay-eq").spec.items[..]
        else {
            panic!("expected 3 items")
        };
        let eff0 = (b0.width / sub0.width_pt).min(b0.height / sub0.height_pt) * (sp0 / 100.0);
        let eff1 = (b1.width / sub1.width_pt).min(b1.height / sub1.height_pt) * (sp1 / 100.0);
        assert!((sub0.plot_rect_pt.width * eff0 - sub1.plot_rect_pt.width * eff1).abs() <= 0.25);
    }
    let callout_pos =
        |sess: &Session| ls(sess, "lay-eq").spec.items.iter().position(|it| matches!(it, LayoutItem::TextCallout { id, .. } if id == "p3-callout"));
    let front_label_prim = |sess: &Session| {
        compile_layout(ls(sess, "lay-eq"), sess.document())
            .unwrap()
            .primitives
            .iter()
            .position(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "FrontLabel"))
            .unwrap()
    };
    ok_cmd(&mut s, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "send_to_back" }));
    let idx_back = front_label_prim(&s);
    ok_cmd(&mut s, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_index": 0, "action": "bring_to_front" }));
    assert!(front_label_prim(&s) > idx_back);
    ok_cmd(&mut s, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "send_backward" }));
    assert_eq!(callout_pos(&s), Some(1));
    ok_cmd(&mut s, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "bring_forward" }));
    assert_eq!(callout_pos(&s), Some(2));
    undo(&mut s);
    assert_eq!(callout_pos(&s), Some(1));
    redo(&mut s);
    assert_eq!(callout_pos(&s), Some(2));

    // 2. CB-123 (orientation swap), CB-062 (missing bootstrap-ci tab omission), CB-081 (EMF translucent), CB-122 (off-page warnings).
    let mut s2 = session_with(
        "CB-062/081/122/123",
        vec![col_sheet("col-boot", "col-boot", &[("Ctrl", &[1.0, 2.0, 3.0, 4.0]), ("Trt", &[3.0, 4.0, 6.0, 7.0])])],
    );
    ok_cmd(&mut s2, "layout.create", json!({ "sheet_id": "lay-ori", "preset": "a4_portrait" }));
    let init_pt = ls(&s2, "lay-ori").spec.page_size_pt();
    assert!(init_pt.height > init_pt.width);
    ok_cmd(&mut s2, "layout.setSpec", json!({ "sheet_id": "lay-ori", "orientation": "landscape" }));
    let land_pt = ls(&s2, "lay-ori").spec.page_size_pt();
    assert!(land_pt.width > land_pt.height && (land_pt.width - init_pt.height).abs() < 1e-6);
    let sc_land = compile_layout(ls(&s2, "lay-ori"), s2.document()).unwrap();
    assert!((sc_land.width_pt - land_pt.width).abs() < 1e-6 && (sc_land.height_pt - land_pt.height).abs() < 1e-6);
    run_cmds(
        &mut s2,
        &[
            ("layout.setSpec", json!({ "sheet_id": "lay-ori", "preset": "letter_landscape" })),
            ("layout.setSpec", json!({ "sheet_id": "lay-ori", "orientation": "portrait" })),
        ],
    );
    let port_pt = ls(&s2, "lay-ori").spec.page_size_pt();
    assert!((port_pt.width - 612.0).abs() < 0.5 && (port_pt.height - 792.0).abs() < 0.5);

    run_cmds(
        &mut s2,
        &[
            (
                "stats.run",
                json!({ "sheet_id": "res-boot", "source_sheet_id": "col-boot", "kind": "unpaired_t", "bootstrap_ci": { "method": "percentile", "resamples": 200, "seed": 7 } }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-ori", "panel_id": "tbl-boot", "kind": "live_table", "source_sheet_id": "res-boot", "tab_id": "bootstrap-ci", "bounds_pt": [40.0, 40.0, 320.0, 140.0] }),
            ),
        ],
    );
    assert!(compile_layout(ls(&s2, "lay-ori"), s2.document()).unwrap().warnings.is_empty());
    ok_cmd(&mut s2, "analysis.updateParams", json!({ "sheet_id": "res-boot", "bootstrap_ci": null }));
    let sc_after = compile_layout(ls(&s2, "lay-ori"), s2.document()).unwrap();
    assert!(sc_after.warnings.iter().any(|w| w.code == "missing_result_tab"));
    assert!(!scene_texts(&sc_after).iter().any(|t| t.contains("P value") || t.contains("Unpaired")));

    run_cmds(
        &mut s2,
        &[
            ("graph.create", json!({ "sheet_id": "g-bar", "data_sheet_id": "col-boot", "kind": "column" })),
            ("layout.create", json!({ "sheet_id": "lay-oob", "title": "OOB" })),
            ("graph.setSeries", json!({ "sheet_id": "g-bar", "series": [{ "series_index": 0, "alpha": 0.5 }] })),
        ],
    );
    assert!(ok_cmd(&mut s2, "graph.exportEmf", json!({ "sheet_id": "g-bar" })).warnings.iter().any(|w| w.contains("emf_translucent_fill_flattened")));
    assert!(
        ok_cmd(
            &mut s2,
            "layout.addPanel",
            json!({ "sheet_id": "lay-oob", "kind": "graph", "graph_sheet_id": "g-bar", "bounds_pt": [20.0, 280.0, 200.0, 160.0] })
        )
        .warnings
        .iter()
        .any(|w| w.contains("layout_item_out_of_bounds"))
    );
    let spec_json = json!(ls(&s2, "lay-oob").spec);
    assert!(
        ok_cmd(&mut s2, "layout.setSpec", json!({ "sheet_id": "lay-oob", "spec": spec_json }))
            .warnings
            .iter()
            .any(|w| w.contains("layout_item_out_of_bounds"))
    );
    assert!(
        ok_cmd(&mut s2, "export.png", json!({ "sheet_id": "lay-oob" }))
            .warnings
            .iter()
            .any(|w| w.contains("layout_item_out_of_bounds") || w.contains("outside canvas"))
    );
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
        bracket_step_pt: Some(14.0),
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
    add_result(&mut doc, "res-fit", "d-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line"))));
    add_result(&mut doc, "res-anova", "d-col", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    add_graph_with_spec(&mut doc, "g-1", "Combined Plot", gspec);
    dag::recalculate_project(&mut doc).unwrap();
    assert_eq!(doc.upstream_dependencies(&SheetId::new("g-1")), vec![SheetId::new("d-col"), SheetId::new("res-anova"), SheetId::new("res-fit")]);

    let mut s = Session::from_document(doc);
    for rid in ["res-fit", "res-anova"] {
        assert!(assert_err_code(&mut s, "sheet.delete", json!({ "sheet_id": rid, "cascade": false }), ErrorCode::Conflict).message().contains("g-1"));
    }
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-fit", "cascade": true }));
    let g1 = gs(&s, "g-1");
    assert!(
        g1.spec.series[0].regression_overlay.is_none()
            && g1.spec.comparisons.len() == 1
            && g1.spec.compact_letter_display.is_some()
            && g1.spec.annotations.len() == 2
    );
    assert_eq!(s.document().upstream_dependencies(&SheetId::new("g-1")), vec![SheetId::new("d-col"), SheetId::new("res-anova")]);

    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-anova", "cascade": true }));
    let g2 = gs(&s, "g-1");
    assert!(
        g2.spec.comparisons.is_empty()
            && g2.spec.compact_letter_display.is_none()
            && g2.spec.pairwise_display_mode == PairwiseDisplayMode::BracketsOnly
            && g2.spec.annotations.len() == 1
    );
    assert!(matches!(&g2.spec.annotations[0], GraphAnnotation::TextBox { markdown, .. } if markdown == "Keep me"));
    assert_eq!(s.document().upstream_dependencies(&SheetId::new("g-1")), vec![SheetId::new("d-col")]);
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "d-col", "cascade": true }));
    assert!(s.document().graph_sheet(&SheetId::new("g-1")).is_none());
}

#[test]
fn r1_s07_10_duplicate_family_and_clone_pipeline_cycle_guards_and_fallback() {
    run_with_small_stack("s07-10-self-graph", || {
        let mut base = Session::new();
        ok_cmd(&mut base, "sheet.createData", json!({ "sheet_id": "d", "graph_sheet_id": "g" }));
        let mut doc = base.document().clone();
        doc.graph_sheets[0].spec.primary_source_sheet_id = "g".into();
        let mut s = Session::from_document(doc);
        assert_err_cases(
            &mut s,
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
        let mut s = Session::from_document(doc);
        assert_err_code(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": "g1" }), ErrorCode::CycleDetected);
    });

    run_with_small_stack("s07-10-layout-and-mixed", || {
        let mut doc = ProjectDocument::new("Layout Cycle").unwrap();
        let d = col_sheet("d1", "d1", &[("A", &[]), ("B", &[])]);
        let mut g1 = GraphSheet::new_uninitialized_for_data("g1", &d).unwrap();
        g1.spec.primary_source_sheet_id = SheetId::new("l1");
        let mut g_res = GraphSheet::new_uninitialized_for_data("g_res", &d).unwrap();
        g_res.spec.primary_source_sheet_id = SheetId::new("r1");
        let mut r1 = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
        r1.analysis.source_sheet_id = Some(SheetId::new("g_res"));
        doc.add_data_sheet(d).unwrap();
        doc.add_graph_sheet(g1).unwrap();
        doc.add_graph_sheet(g_res).unwrap();
        for (id, item) in [("l1", live_graph_item("p1", "g1")), ("l2", live_table_item("t2", "l3")), ("l3", live_table_item("t3", "l2"))] {
            doc.add_layout_sheet(LayoutSheet::new(id, id, LayoutSpec { items: vec![item], ..Default::default() }).unwrap()).unwrap();
        }
        doc.add_result_sheet(r1).unwrap();
        let mut s = Session::from_document(doc);
        for sid in ["l1", "l2", "r1"] {
            assert_err_code(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": sid }), ErrorCode::CycleDetected);
        }
    });

    run_with_small_stack("s07-10-layout-fallback", || {
        let mut doc = ProjectDocument::new("Layout Fallback").unwrap();
        doc.add_data_sheet(col_sheet("d1", "d1", &[("A", &[]), ("B", &[])])).unwrap();
        doc.add_info_sheet(InfoSheet::new_preseeded("info_orphan", "Orphan Info").unwrap()).unwrap();
        doc.add_layout_sheet(
            LayoutSheet::new(
                "l_mixed",
                "Mixed Layout",
                LayoutSpec { items: vec![live_table_item("bad", "info_orphan"), live_table_item("good", "d1")], ..Default::default() },
            )
            .unwrap(),
        )
        .unwrap();
        let mut s = Session::from_document(doc);
        assert_eq!(
            ok_cmd(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": "l_mixed", "prefix": "copy" }))
                .payload
                .get("source_sheet_id")
                .and_then(Value::as_str),
            Some("d1")
        );
    });
}

#[test]
fn r1_s07_04_graph_and_layout_reject_self_refs_wrong_sections_and_cycles() {
    let dir = TempDir::new("s4a-eng");
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 2, "rows": 3, "auto_info": true })),
            ("table.setCells", json!({ "sheet_id": "d", "rows": [[10.0, 20.0], [12.0, 24.0]] })),
            ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "title": "Main Graph" })),
            ("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d", "title": "Other Graph" })),
            ("layout.create", json!({ "sheet_id": "l", "title": "Main Layout" })),
            ("stats.run", json!({ "sheet_id": "res", "source_sheet_id": "d", "kind": "descriptive", "selected_data_sets": [0, 1] })),
        ],
    );
    let before_graph = gs(&s, "g").clone();
    let gdo = &before_graph.spec.series[0].gdo;
    let ov_self = json!({ "result_sheet_id": "g", "sample_segments": 256, "show_confidence_band": false, "show_prediction_band": false, "shaded_ribbon": false });

    assert_sheet_err_matrix(
        &mut s,
        "g",
        &[
            ("primary_self", "graph.setSpec", json!({ "primary_source_sheet_id": "g" }), ErrorCode::CycleDetected),
            ("spec_primary_self", "graph.setSpec", json!({ "spec": { "primary_source_sheet_id": "g" } }), ErrorCode::CycleDetected),
            ("spec_primary_missing", "graph.setSpec", json!({ "spec": { "primary_source_sheet_id": "nope" } }), ErrorCode::NotFound),
            (
                "spec_series_self",
                "graph.setSpec",
                json!({ "series": [{ "source_sheet_id": "g", "data_set_index": 0, "legend_label": null, "bind_to_right_y2": false, "gdo": gdo }] }),
                ErrorCode::CycleDetected,
            ),
            ("setSeries_idx_self", "graph.setSeries", json!({ "series_index": 0, "source_sheet_id": "g" }), ErrorCode::CycleDetected),
            (
                "setSeries_arr_self",
                "graph.setSeries",
                json!({ "series": [{ "source_sheet_id": "g", "data_set_index": 0 }] }),
                ErrorCode::CycleDetected,
            ),
            ("setSeries_ov_self", "graph.setSeries", json!({ "series_index": 0, "regression_overlay": ov_self }), ErrorCode::CycleDetected),
            (
                "spec_ov_self",
                "graph.setSpec",
                json!({ "series": [{ "source_sheet_id": "d", "data_set_index": 0, "legend_label": null, "bind_to_right_y2": false, "gdo": gdo, "regression_overlay": ov_self }] }),
                ErrorCode::CycleDetected,
            ),
            (
                "spec_comp_self",
                "graph.setSpec",
                json!({ "comparisons": [{ "result_sheet_id": "g", "group_a": 0, "group_b": 1, "style": "Square", "label_mode": "SummaryStars", "hide_if_non_significant": false, "stroke_width_pt": 1.0, "font_size_pt": 9.0, "bracket_step_pt": 10.0 }] }),
                ErrorCode::CycleDetected,
            ),
            (
                "spec_ann_self",
                "graph.setSpec",
                json!({ "annotations": [{ "EmbeddedResultTable": { "result_sheet_id": "g", "tab_id": null, "bounds_pt": { "x": 10.0, "y": 10.0, "width": 100.0, "height": 50.0 } } }] }),
                ErrorCode::CycleDetected,
            ),
            ("spec_title_hook", "graph.setSpec", json!({ "spec": { "title": "Fit {{result:g:mean}}" } }), ErrorCode::CycleDetected),
            ("axis_title_hook", "graph.setAxes", json!({ "axis": "y", "title": "Y {{info:g:dose}}" }), ErrorCode::CycleDetected),
            (
                "ann_text_hook",
                "graph.addAnnotation",
                json!({ "annotation": { "TextBox": { "bounds_pt": { "x": 5.0, "y": 5.0, "width": 80.0, "height": 20.0 }, "markdown": "{{result:g:EC50}}", "bordered": false } } }),
                ErrorCode::CycleDetected,
            ),
            ("primary_other_graph", "graph.setSpec", json!({ "primary_source_sheet_id": "g2" }), ErrorCode::BadInput),
            ("primary_missing", "graph.setSpec", json!({ "primary_source_sheet_id": "missing-sheet" }), ErrorCode::NotFound),
        ],
    );
    assert_sheet_err_matrix(
        &mut s,
        "l",
        &[
            (
                "layout_table_self",
                "layout.addPanel",
                json!({ "kind": "table", "source_sheet_id": "l", "bounds_pt": [10.0, 10.0, 100.0, 80.0] }),
                ErrorCode::CycleDetected,
            ),
            (
                "layout_table_graph",
                "layout.setSpec",
                json!({ "items": [{ "LiveTable": { "id": "bad", "source_sheet_id": "g", "tab_id": null, "bounds_pt": { "x": 10.0, "y": 10.0, "width": 100.0, "height": 80.0 } } }] }),
                ErrorCode::BadInput,
            ),
            (
                "layout_text_hook",
                "layout.addPanel",
                json!({ "kind": "text", "markdown": "Bad {{info:l:key}}", "bounds_pt": [10.0, 10.0, 100.0, 40.0] }),
                ErrorCode::CycleDetected,
            ),
        ],
    );
    assert_ne!(
        err_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "g", "series_index": 0, "result_sheet_id": "d" })).code,
        ErrorCode::CycleDetected
    );
    assert_eq!(gs(&s, "g").spec, before_graph.spec);
    let _ = save_and_reopen(&mut s, &dir.child("valid.curvebook"));

    let mut cycle_doc = ProjectDocument::new("Cycle").unwrap();
    cycle_doc.add_data_sheet(DataSheet::new("d", "D", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap()).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data("g", &cycle_doc.data_sheets[0]).unwrap();
    g.spec.primary_source_sheet_id = SheetId::new("res-cycle");
    cycle_doc.add_graph_sheet(g).unwrap();
    add_result(&mut cycle_doc, "res-cycle", "g", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()));
    assert_eq!(
        (dag::topological_order(&cycle_doc).unwrap_err().code, dag::recalculate_project(&mut cycle_doc).unwrap_err().code),
        (ErrorCode::CycleDetected, ErrorCode::CycleDetected)
    );
}

#[test]
fn r1_s07_09_title_validation_enforced_across_all_sheets_tables_graphs_and_layouts() {
    let dir = TempDir::new("s4a-eng");
    let (over_ascii, over_utf8, border_4095) = ("T".repeat(4097), "é".repeat(2049), "B".repeat(4095));
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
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
        assert_cmd_err_matrix(
            &mut s,
            "sheet.rename",
            ErrorCode::ResourceLimit,
            &[("over_ascii", json!({ "sheet_id": sid, "title": over_ascii })), ("over_utf8", json!({ "sheet_id": sid, "title": over_utf8 }))],
        );
    }
    assert_err_matrix(
        &mut s,
        &[
            ("group_titles", "table.setGroupTitles", json!({ "sheet_id": "d-xy", "titles": ["GoodFirstCol", over_ascii] }), ErrorCode::ResourceLimit),
            ("single_title", "table.setTitles", json!({ "sheet_id": "d-xy", "col": 0, "title": over_utf8 }), ErrorCode::ResourceLimit),
            ("x_title", "table.setGroupTitles", json!({ "sheet_id": "d-xy", "x_title": over_ascii }), ErrorCode::ResourceLimit),
            ("row_factor", "table.setGroupTitles", json!({ "sheet_id": "d-grp", "row_factor_title": over_ascii }), ErrorCode::ResourceLimit),
            ("col_factor", "table.setGroupTitles", json!({ "sheet_id": "d-grp", "column_factor_title": over_utf8 }), ErrorCode::ResourceLimit),
            (
                "subcol_title",
                "table.setSubcolumnTitles",
                json!({ "sheet_id": "d-nest", "col": 0, "titles": ["FirstSubOk", over_ascii] }),
                ErrorCode::ResourceLimit,
            ),
            ("row_title", "table.setRowTitles", json!({ "sheet_id": "d-xy", "row": 0, "title": over_ascii }), ErrorCode::ResourceLimit),
            (
                "calc_title",
                "table.setCalculatedVariable",
                json!({ "sheet_id": "d-mv", "title": over_ascii, "formula": "1 + 1" }),
                ErrorCode::ResourceLimit,
            ),
            ("graph_create", "graph.create", json!({ "sheet_id": "g-bad", "data_sheet_id": "d-xy", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("graph_init", "graph.initialize", json!({ "sheet_id": "g-1", "title": over_utf8 }), ErrorCode::ResourceLimit),
            ("graph_spec_top", "graph.setSpec", json!({ "sheet_id": "g-1", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("graph_spec_nested", "graph.setSpec", json!({ "sheet_id": "g-1", "spec": { "title": over_utf8 } }), ErrorCode::ResourceLimit),
            ("axis_title", "graph.setAxes", json!({ "sheet_id": "g-1", "axis": "x", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("layout_create", "layout.create", json!({ "sheet_id": "l-bad", "title": over_ascii }), ErrorCode::ResourceLimit),
            ("layout_spec", "layout.setSpec", json!({ "sheet_id": "l-1", "title": over_utf8 }), ErrorCode::ResourceLimit),
            ("csv_title", "table.importCsv", json!({ "sheet_id": "d-csv-bad", "csv": "A,B\n1,2\n", "title": over_ascii }), ErrorCode::ResourceLimit),
            (
                "csv_hdr",
                "table.importCsv",
                json!({ "sheet_id": "d-csv-bad-hdr", "csv": format!("{over_ascii},B\n1,2\n"), "has_header": true }),
                ErrorCode::ResourceLimit,
            ),
        ],
    );
    assert!(matches!(&ds(&s, "d-xy").archetype, TableArchetype::Xy(xy) if xy.data_sets[0].title != "GoodFirstCol"));
    assert!(matches!(&ds(&s, "d-nest").archetype, TableArchetype::Nested(nt) if nt.groups[0].subcolumn_titles[0] != "FirstSubOk"));
    assert!(s.document().graph_sheet(&SheetId::new("g-bad")).is_none() && s.document().data_sheet(&SheetId::new("d-csv-bad-hdr")).is_none());

    let info_ok = ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d-4095-info", "title": border_4095, "kind": "column", "auto_info": true }));
    assert!(
        s.document().info_sheet(&SheetId::new(info_ok.payload["info_sheet_id"].as_str().unwrap())).unwrap().title.len()
            <= curvebook_doc::MAX_TITLE_BYTES
    );
    for (sid, copy_id) in [("d-xy", "d-copy"), ("i-1", "i-copy"), ("r-1", "r-copy"), ("g-1", "g-copy"), ("l-1", "l-copy")] {
        assert_err_code(
            &mut s,
            "sheet.duplicate",
            json!({ "sheet_id": sid, "new_sheet_id": copy_id, "title": over_ascii }),
            ErrorCode::ResourceLimit,
        );
        ok_cmd(&mut s, "sheet.rename", json!({ "sheet_id": sid, "title": border_4095 }));
        ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": sid, "new_sheet_id": copy_id }));
        assert!(s.document().sheet_section(&SheetId::new(copy_id)).is_some());
    }
    assert_err_code(
        &mut s,
        "sheet.duplicateFamily",
        json!({ "sheet_id": "d-xy", "new_sheet_id": "d-fam-bad", "title": over_ascii }),
        ErrorCode::ResourceLimit,
    );
    ok_cmd(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": "d-xy", "new_sheet_id": "d-fam" }));
    assert!(ds(&s, "d-fam").title.len() <= curvebook_doc::MAX_TITLE_BYTES);
    let _ = save_and_reopen(&mut s, &dir.child("titles.curvebook"));
}

// ---------------------------------------------------------------------------
// Model equation annotation, graph kinds, & R16.20 presets
// ---------------------------------------------------------------------------

#[test]
fn graph_add_annotation_model_equation_resize_clone_and_live_recalc() {
    let mut s = session_with(
        "Model Equation",
        vec![xy_sheet("xy-1", "Calibration", "X", &[0.0, 1.0, 2.0, 3.0, 4.0], &[("Linear Series", &[1.0, 3.0, 5.0, 7.0, 9.0])])],
    );
    run_wire_as_typed(
        &mut s,
        &[
            ("fit.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "xy-1", "kind": "linear" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy" })),
        ],
    );
    assert_err_code(
        &mut s,
        "graph.addAnnotation",
        json!({ "sheet_id": "g-xy", "kind": "equation", "result_sheet_id": "missing-res" }),
        ErrorCode::NotFound,
    );
    run_wire_as_typed(
        &mut s,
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
    detect_dependency_cycles(s.document()).unwrap();
    assert_eq!(gs(&s, "g-xy").spec.annotations.len(), 2);
    assert!(matches!(&gs(&s, "g-xy").spec.annotations[1], GraphAnnotation::ModelEquation { mode: EquationDisplayMode::Symbolic, .. }));
    let texts_v1 = scene_texts(&compile_graph(gs(&s, "g-xy"), s.document()).unwrap()).join("\n");
    assert!(texts_v1.contains("Y = "));

    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "value": 3.0 }, { "row": 1, "col": 0, "value": 8.0 }, { "row": 2, "col": 0, "value": 13.0 }, { "row": 3, "col": 0, "value": 18.0 }, { "row": 4, "col": 0, "value": 23.0 }] }),
    );
    let texts_v2 = scene_texts(&compile_graph(gs(&s, "g-xy"), s.document()).unwrap()).join("\n");
    assert!(texts_v2 != texts_v1 && texts_v2.contains('5') && texts_v2.contains('3'));

    let eq_box = |sess: &Session| match gs(sess, "g-xy").spec.annotations[0] {
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, .. } => (bounds_pt, font_size_pt),
        _ => panic!("expected ModelEquation"),
    };
    let size_before = eq_box(&s);
    ok_cmd(&mut s, "graph.applyCanvasPreset", json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }));
    let size_after = eq_box(&s);
    assert!(
        size_after.0.width < size_before.0.width && FigureCanvasPreset::SingleColumn88mm.dimensions_pt().width > 0.0 && size_after.1 < size_before.1
    );

    let cloned = ok_cmd(&mut s, "sheet.clonePipeline", json!({ "sheet_id": "xy-1", "prefix": "clone", "clear_data": false }));
    let (cg, cr) = (cloned.payload["graph_sheet_ids"][0].as_str().unwrap(), cloned.payload["result_sheet_ids"][0].as_str().unwrap());
    assert!(matches!(&gs(&s, cg).spec.annotations[0], GraphAnnotation::ModelEquation { result_sheet_id, .. } if result_sheet_id.as_str() == cr));

    let mut cyclic = s.document().clone();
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
fn r16_20_graph_presets_set_kind_atomic_undo_and_option_compat() {
    // 1. option_id mapping & kind compat.
    let mv = mv_sheet(
        "mv-1",
        "MV Calc",
        &[],
        &[("A", None, &num_cells(&[1.0, 2.0, 3.0, 4.0])), ("B", None, &num_cells(&[10.0, 20.0, 30.0, 40.0])), ("C", None, &[])],
    );
    let mut s1 = session_with("Graph OptionId", vec![mv]);
    mk_graph(&mut s1, "g-1", "mv-1", "xy");
    for (option_id, kind_arg, expected) in [
        ("diag.residual", "xy", GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot)),
        ("diag.normal_qq", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot)),
        ("diag.heatmap", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)),
        ("diag.volcano", "xy", GraphKind::Diagnostic(DiagnosticPlotKind::Volcano)),
        ("diag.bland_altman", "column", GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman)),
        ("diag.roc", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve)),
        ("diag.forest", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot)),
    ] {
        set_kind(&mut s1, "g-1", kind_arg, option_id);
        assert_eq!(gs(&s1, "g-1").spec.kind, expected, "mismatch for `{option_id}`");
    }
    set_kind(&mut s1, "g-1", "column", "col.violin");
    assert!(
        gs(&s1, "g-1").spec.kind == GraphKind::Column
            && matches!(gs(&s1, "g-1").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. })
    );
    ok_cmd(&mut s1, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "column", "option_id": "col.box_whisker", "reset_series_style": false }));
    assert!(matches!(gs(&s1, "g-1").spec.series[0].gdo, GraphicalDataObject::Violin { .. }));
    for (kind, expected) in [("grouped", GraphKind::Grouped), ("contingency", GraphKind::Contingency)] {
        for (option_id, arr) in [
            ("grouped.interleaved", GroupedArrangement::Interleaved),
            ("grouped.stacked", GroupedArrangement::Stacked),
            ("grouped.superimposed", GroupedArrangement::Superimposed),
        ] {
            set_kind(&mut s1, "g-1", kind, option_id);
            assert_eq!((gs(&s1, "g-1").spec.kind, gs(&s1, "g-1").spec.grouped_arrangement), (expected, arr), "case `{kind}/{option_id}`");
        }
    }
    ok_cmd(&mut s1, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "survival" }));
    assert_eq!(gs(&s1, "g-1").spec.kind, GraphKind::Survival);
    set_kind(&mut s1, "g-1", "xy", "xy_points_connecting");
    assert_eq!(gs(&s1, "g-1").spec.kind, GraphKind::Xy);
    assert_bad_input(&mut s1, "graph.setKind", json!({ "sheet_id": "g-1", "option_id": "diag.residual" }));

    // 2. Unified create / initialize / setKind parity & atomic invalid option rejection.
    let mut s2 = seed_preset_session();
    run_wire_as_typed(
        &mut s2,
        &[
            ("graph.create", json!({ "sheet_id": "g-create-violin", "data_sheet_id": "col-1", "option_id": "col.violin" })),
            ("graph.create", json!({ "sheet_id": "g-init-violin", "data_sheet_id": "col-1", "initialized": false })),
            ("graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "col.violin" })),
            ("graph.create", json!({ "sheet_id": "g-set-violin", "data_sheet_id": "col-1", "kind": "column" })),
            ("graph.setKind", json!({ "sheet_id": "g-set-violin", "kind": "column", "option_id": "col.violin" })),
        ],
    );
    assert_eq!(gs(&s2, "g-create-violin").spec, gs(&s2, "g-init-violin").spec);
    assert_eq!(gs(&s2, "g-create-violin").spec, gs(&s2, "g-set-violin").spec);
    assert!(
        matches!(gs(&s2, "g-create-violin").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. })
            && gs(&s2, "g-create-violin").spec.series[0].y_error_bars.is_none()
    );
    let (graphs_before, undo_before) = (s2.document().graph_sheets.len(), s2.undo_depth());
    assert_bad_inputs(
        &mut s2,
        &[
            ("graph.create", json!({ "sheet_id": "g-bad", "data_sheet_id": "col-1", "option_id": "parts.waffle" })),
            ("graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "parts.waffle" })),
        ],
    );
    assert_eq!((s2.document().graph_sheets.len(), s2.undo_depth()), (graphs_before, undo_before));

    // 3. Atomic undo matrix across families.
    let mut s3 = seed_preset_session();
    for (gid, src, kind) in [
        ("g-xy", "xy-1", "xy"),
        ("g-grp", "grp-1", "grouped"),
        ("g-hist", "col-1", "column"),
        ("g-diag", "grp-1", "grouped"),
        ("g-surv", "surv-1", "survival"),
    ] {
        mk_graph(&mut s3, gid, src, kind);
    }
    type KindCase = (&'static str, &'static str, Value, fn(&str, &GraphSpec));
    let cases: [KindCase; 9] = [
        ("xy_scatter_sem", "g-xy", json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem" }), |n, sp| {
            assert!(
                matches!(sp.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: None, .. })
                    && sp.series[0].y_error_bars.map(|e| e.metric) == Some(ErrorBarMetric::Sem),
                "case `{n}`"
            );
        }),
        (
            "xy_scatter_line_none",
            "g-xy",
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter_line", "error_bar_metric": "none" }),
            |n, sp| {
                assert!(
                    matches!(sp.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: Some(_), .. })
                        && sp.series[0].y_error_bars.is_none(),
                    "case `{n}`"
                );
            },
        ),
        (
            "grp_interleaved_med_ci95",
            "g-grp",
            json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved", "summary_measure": "median", "error_bar_metric": "ci95" }),
            |n, sp| {
                assert!(
                    sp.grouped_arrangement == GroupedArrangement::Interleaved
                        && matches!(sp.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::Median, .. })
                        && sp.series[0].y_error_bars.map(|e| e.metric) == Some(ErrorBarMetric::ConfidenceInterval95),
                    "case `{n}`"
                );
            },
        ),
        (
            "grp_stacked_geomean",
            "g-grp",
            json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "summary_measure": "geometric_mean" }),
            |n, sp| {
                assert!(
                    sp.grouped_arrangement == GroupedArrangement::Stacked
                        && matches!(sp.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::GeometricMean, .. })
                        && sp.series.iter().all(|s| s.y_error_bars.is_none()),
                    "case `{n}`"
                );
            },
        ),
        ("hist_cumulative", "g-hist", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }), |n, sp| {
            assert_eq!(
                (sp.kind, sp.histogram.display_style, sp.histogram.cumulative),
                (GraphKind::Histogram, HistogramDisplayStyle::XyCurve, true),
                "case `{n}`"
            );
            assert!(sp.series.iter().all(|s| s.y_error_bars.is_none()), "case `{n}`");
        }),
        (
            "hist_step_outline",
            "g-hist",
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "histogram_display_style": "step_outline", "histogram_cumulative": true }),
            |n, sp| {
                assert_eq!((sp.histogram.display_style, sp.histogram.cumulative), (HistogramDisplayStyle::StepOutline, true), "case `{n}`");
            },
        ),
        ("diag_forest", "g-diag", json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest" }), |n, sp| {
            assert!(
                sp.kind == GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) && sp.series.iter().all(|s| s.y_error_bars.is_none()),
                "case `{n}`"
            );
        }),
        (
            "surv_pct_event_sem",
            "g-surv",
            json!({ "sheet_id": "g-surv", "kind": "survival", "option_id": "survival.km", "survival_metric": "percent_cumulative_event", "survival_staircase": false, "survival_error_display": "sem" }),
            |n, sp| {
                assert!(
                    matches!(
                        sp.series[0].gdo,
                        GraphicalDataObject::KaplanMeierStep {
                            display_metric: SurvivalDisplayMetric::PercentCumulativeEvent,
                            staircase: false,
                            error_display: Some(ErrorBarMetric::Sem),
                            show_greenwood_ci: false,
                            ..
                        }
                    ),
                    "case `{n}`"
                );
            },
        ),
        (
            "surv_ci95_greenwood",
            "g-surv",
            json!({ "sheet_id": "g-surv", "kind": "survival", "option_id": "survival.km", "survival_error_display": "ci95" }),
            |n, sp| {
                assert!(
                    matches!(
                        sp.series[0].gdo,
                        GraphicalDataObject::KaplanMeierStep {
                            error_display: Some(ErrorBarMetric::ConfidenceInterval95),
                            show_greenwood_ci: true,
                            ..
                        }
                    ),
                    "case `{n}`"
                );
            },
        ),
    ];
    for (name, gid, params, verify) in cases {
        let (orig, undo_before) = (gs(&s3, gid).spec.clone(), s3.undo_depth());
        ok_cmd(&mut s3, "graph.setKind", params);
        assert_eq!(s3.undo_depth(), undo_before + 1, "case `{name}` undo depth");
        verify(name, &gs(&s3, gid).spec);
        undo(&mut s3);
        assert_eq!(gs(&s3, gid).spec, orig, "case `{name}` undo restore");
    }
    run_wire_as_typed(
        &mut s3,
        &[
            ("graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" })),
            ("graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "reset_series_style": false })),
            ("graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked" })),
            ("graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "reset_series_style": false })),
        ],
    );
    assert_eq!(
        (gs(&s3, "g-hist").spec.histogram.display_style, gs(&s3, "g-hist").spec.histogram.cumulative, gs(&s3, "g-grp").spec.grouped_arrangement),
        (HistogramDisplayStyle::XyCurve, true, GroupedArrangement::Stacked)
    );
}

#[test]
fn r16_20_graph_set_kind_rejects_invalid_or_incompatible_options_without_mutation() {
    let mut s = seed_preset_session();
    for (gid, src, kind) in [("g-xy", "xy-1", "xy"), ("g-grp", "grp-1", "grouped"), ("g-hist", "col-1", "column"), ("g-diag", "grp-1", "grouped")] {
        mk_graph(&mut s, gid, src, kind);
    }
    let snaps: Vec<_> = ["g-xy", "g-grp", "g-hist", "g-diag"].into_iter().map(|id| (id, gs(&s, id).spec.clone())).collect();
    let undo_snap = s.undo_depth();

    assert_cmd_bad_ptr_matrix(
        &mut s,
        "graph.setKind",
        &[
            ("unknown_option", json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "unknown.preset" }), "/option_id"),
            ("unknown_kind", json!({ "sheet_id": "g-xy", "kind": "not_a_kind" }), "/kind"),
            (
                "xy_with_grouped_arr",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "grouped_arrangement": "stacked" }),
                "/grouped_arrangement",
            ),
            (
                "xy_with_hist_style",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_display_style": "bars" }),
                "/histogram_display_style",
            ),
            (
                "xy_with_hist_cum",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_cumulative": true }),
                "/histogram_cumulative",
            ),
            (
                "xy_with_summary",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "summary_measure": "median" }),
                "/summary_measure",
            ),
            (
                "xy_with_surv_metric",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "survival_metric": "fraction" }),
                "/survival_metric",
            ),
            ("xy_bogus_eb", json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "bogus" }), "/error_bar_metric"),
            (
                "stacked_with_eb",
                json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "error_bar_metric": "sd" }),
                "/error_bar_metric",
            ),
            (
                "bogus_grouped_arr",
                json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved", "grouped_arrangement": "diagonal" }),
                "/grouped_arrangement",
            ),
            (
                "hist_with_eb",
                json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "error_bar_metric": "sem" }),
                "/error_bar_metric",
            ),
            (
                "diag_with_eb",
                json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest", "error_bar_metric": "ci95" }),
                "/error_bar_metric",
            ),
            (
                "no_reset_summary",
                json!({ "sheet_id": "g-grp", "kind": "column", "option_id": "col.bar_replicates", "summary_measure": "median", "reset_series_style": false }),
                "/summary_measure",
            ),
            (
                "no_reset_eb",
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem", "reset_series_style": false }),
                "/error_bar_metric",
            ),
            (
                "surv_range_eb",
                json!({ "sheet_id": "g-xy", "kind": "survival", "option_id": "survival.km", "survival_error_display": "Range" }),
                "/survival_error_display",
            ),
        ],
    );
    for (gid, before) in snaps {
        assert_eq!(gs(&s, gid).spec, before);
    }
    assert_eq!(s.undo_depth(), undo_snap);
}

// ---------------------------------------------------------------------------
// Family duplication, downstream hooks, series patching, & strict validation
// ---------------------------------------------------------------------------

#[test]
fn audit_76_and_fa_sec11_06_duplicate_family_and_clone_pipeline_remap_hooks_and_annotations() {
    // 1. Audit #76: overlays, CLD, hooks, anchors, & power info.
    let mut doc = ProjectDocument::new("Audit 76").unwrap();
    let mut info1 = InfoSheet::new_preseeded("info-1", "Cohort Info").unwrap();
    info1.set_constant("NormAnchor", ConstantValue::Number(200.0), None).unwrap();
    info1.set_constant("Alpha", ConstantValue::Number(0.05), None).unwrap();
    info1.linked_data_sheets.push(SheetId::new("xy-1"));
    doc.add_info_sheet(info1).unwrap();
    let mut d = xy_sheet("xy-1", "Curve", "X", &[1.0, 2.0, 3.0], &[("Y", &[100.0, 200.0, 300.0])]);
    d.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(d).unwrap();
    add_result(
        &mut doc,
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
    );
    add_result(
        &mut doc,
        "pow-1",
        "xy-1",
        AnalysisKind::PowerAnalysis(PowerAnalysisSpec { info_sheet_id: Some(SheetId::new("info-1")), target_power: Some(0.8), ..Default::default() }),
    );

    let mut s = Session::from_document(doc);
    run_wire_as_typed(
        &mut s,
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
    let cloned = ok_cmd(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "new_sheet_id": "xy-2" })).payload;
    let (c_info, c_graph, c_layout) =
        (cloned["info_sheet_id"].as_str().unwrap(), cloned["graph_sheet_ids"][0].as_str().unwrap(), cloned["layout_sheet_ids"][0].as_str().unwrap());
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": c_info, "name": "NormAnchor", "value": 400.0 }));
    let c_norm = s
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&SheetId::new("xy-2")) && matches!(r.analysis.kind, AnalysisKind::Transform(_)))
        .unwrap();
    let last_val =
        c_norm.analyzable_data.as_ref().and_then(|d| d.archetype.data_cell(CellCoord::new(2, 0, 0))).and_then(Cell::active_number).unwrap();
    assert!((last_val - (200.0 / 300.0 * 100.0)).abs() < 1e-4);
    let c_pow = s
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&SheetId::new("xy-2")) && matches!(r.analysis.kind, AnalysisKind::PowerAnalysis(_)))
        .unwrap();
    assert!(matches!(&c_pow.analysis.kind, AnalysisKind::PowerAnalysis(p) if p.info_sheet_id.as_ref().map(SheetId::as_str) == Some(c_info)));
    let c_gs = gs(&s, c_graph);
    let (ov_id, cld_id) = (
        &c_gs.spec.series[0].regression_overlay.as_ref().unwrap().result_sheet_id,
        &c_gs.spec.compact_letter_display.as_ref().unwrap().result_sheet_id,
    );
    assert!(ov_id.as_str() != "fit-1" && cld_id.as_str() != "desc-1" && c_gs.spec.title.contains(c_info));
    assert!(matches!(&c_gs.spec.annotations[0], GraphAnnotation::TextBox { markdown, .. } if markdown.contains(ov_id.as_str())));
    assert!(ls(&s, c_layout).spec.items.iter().any(|it| matches!(it, LayoutItem::TextCallout { markdown, .. } if markdown.contains(c_info))));

    // 2. FA-SEC11-06: downstream graphs referencing fit-1 / info-1 via annotations, titles, & legends.
    let mut doc2 = ProjectDocument::new("Graph Hooks Clone").unwrap();
    let mut info2 = InfoSheet::new_preseeded("info-1", "Main Info").unwrap();
    info2.set_constant("Alpha", ConstantValue::Number(0.05), None).unwrap();
    info2.linked_data_sheets.push(SheetId::new("xy-1"));
    doc2.add_info_sheet(info2).unwrap();
    let mut xy1 = xy_sheet("xy-1", "Method XY", "Dose", &[1.0, 2.0, 3.0, 4.0], &[("Response", &[1.5, 2.6, 3.5, 4.6])]);
    xy1.info_sheet_id = Some(SheetId::new("info-1"));
    doc2.add_data_sheet(xy1).unwrap();
    doc2.add_data_sheet(xy_sheet("xy-other", "Method XY", "Other X", &[1.0, 2.0, 3.0, 4.0], &[("Other Y", &[1.5, 2.6, 3.5, 4.6])])).unwrap();
    let mut s2 = Session::from_document(doc2);
    run_analysis(&mut s2, "fit-1", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()));
    let mut w = s2.document().clone();
    let other_ds = w.data_sheet(&SheetId::new("xy-other")).unwrap().clone();
    let mut add_g = |id: &str, f: fn(&mut GraphSheet)| {
        let mut g = GraphSheet::new_uninitialized_for_data(id, &other_ds).unwrap();
        f(&mut g);
        w.add_graph_sheet(g).unwrap();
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
        let ser = &mut g.spec.series[0];
        ser.source_sheet_id = SheetId::new("xy-other");
        ser.legend_label = Some("Fit={{result:fit-1:Slope}}".into());
        ser.gdo = GraphicalDataObject::ScatterAndLine { marker: None, line: None, area_fill: None, replicate_lines: Default::default() };
        ser.y_error_bars = None;
        ser.palette_slot = None;
    });
    add_g("g-unrelated", |g| g.spec.title = "Unrelated {{info:Alpha}}".into());
    w.add_layout_sheet(
        LayoutSheet::new("lay-1", "Figure", LayoutSpec { items: vec![live_graph_item("panel-1", "g-title")], ..Default::default() }).unwrap(),
    )
    .unwrap();

    let mut cs = Session::from_document(w);
    let dup = ok_cmd(&mut cs, "sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "prefix": "dup" })).payload;
    let (new_info, new_res) = (dup["info_sheet_id"].as_str().unwrap(), dup["result_sheet_ids"][0].as_str().unwrap());
    let gids: Vec<&str> = dup["graph_sheet_ids"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!((gids.len(), dup["layout_sheet_ids"].as_array().unwrap().len()), (5, 1));
    let (mut saw_t, mut saw_e, mut saw_b, mut saw_ti, mut saw_l) = (false, false, false, false, false);
    for gid in &gids {
        let g = gs(&cs, gid);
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
        if let Some(lbl) = g.spec.series.first().and_then(|ser| ser.legend_label.as_deref()) {
            assert_eq!(lbl, format!("Fit={{{{result:{new_res}:Slope}}}}"));
            saw_l = true;
        }
    }
    assert!(saw_t && saw_e && saw_b && saw_ti && saw_l);
    assert_eq!(
        ok_cmd(&mut cs, "sheet.clonePipeline", json!({ "sheet_id": "xy-1", "prefix": "pipe" })).payload["graph_sheet_ids"].as_array().unwrap().len(),
        5
    );
}

#[test]
fn audit_122_and_set_series_selector_patching_and_override_preservation() {
    // 1. Audit #122: in-place patch by default + replace mode.
    let mut s = session_with(
        "Audit 122",
        vec![xy_sheet(
            "xy",
            "Multi",
            "X",
            &[1.0, 2.0, 3.0],
            &[("A", &[1.0, 2.0, 3.0]), ("B", &[2.0, 4.0, 6.0]), ("C", &[3.0, 6.0, 9.0]), ("D", &[4.0, 8.0, 12.0])],
        )],
    );
    mk_graph(&mut s, "g", "xy", "xy");
    let orig_eb1 = gs(&s, "g").spec.series[1].y_error_bars;
    let res = ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "y_error_bars": { "metric": "Sem" } }] })).payload;
    assert_eq!(
        (
            res["series_count"].as_u64(),
            gs(&s, "g").spec.series.len(),
            gs(&s, "g").spec.series[0].y_error_bars.map(|e| e.metric),
            gs(&s, "g").spec.series[1].y_error_bars
        ),
        (Some(4), 4, Some(ErrorBarMetric::Sem), orig_eb1)
    );
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "series_index": 2, "legend_label": "Target Two" }] }));
    assert_eq!((gs(&s, "g").spec.series[2].legend_label.as_deref(), gs(&s, "g").spec.series[0].legend_label.as_deref()), (Some("Target Two"), None));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "data_set_index": 3, "legend_label": "Target Three" }] }));
    assert_eq!(gs(&s, "g").spec.series[3].legend_label.as_deref(), Some("Target Three"));
    assert_sheet_bad_inputs(
        &mut s,
        "g",
        &[
            (
                "too_many_entries",
                "graph.setSeries",
                json!({ "series": [{ "color": "#111111" }, { "color": "#222222" }, { "color": "#333333" }, { "color": "#444444" }, { "color": "#555555" }] }),
            ),
            ("oob_series_idx", "graph.setSeries", json!({ "series": [{ "series_index": 9, "color": "#111111" }] })),
        ],
    );
    run_wire_as_typed(
        &mut s,
        &[
            (
                "graph.setSeries",
                json!({ "sheet_id": "g", "series": [{ "legend_label": "S0" }, { "legend_label": "S1" }, { "legend_label": "S2" }, { "legend_label": "S3" }] }),
            ),
            ("graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "bind_to_right_y2": true })),
        ],
    );
    assert!(gs(&s, "g").spec.series.len() == 4 && gs(&s, "g").spec.series.iter().all(|ser| ser.bind_to_right_y2));
    let rep = ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "mode": "replace", "series": [{ "data_set_index": 0 }] })).payload;
    assert_eq!((rep["series_count"].as_u64(), gs(&s, "g").spec.series.len()), (Some(1), 1));

    // 2. Full-length selector patch preserves bindings & legends + identical series preserves point overrides.
    let mut s2 = session_with(
        "Series Selectors",
        vec![
            xy_sheet("xy-a", "A", "X", &[1.0, 2.0, 3.0], &[("YA", &[2.0, 4.0, 6.0])]),
            xy_sheet("xy-b", "B", "X", &[1.0, 2.0, 3.0], &[("YB", &[3.0, 6.0, 9.0])]),
            xy_sheet("xy-multi", "Multi", "X", &[1.0, 2.0, 3.0], &[("M0", &[1.0, 2.0, 3.0]), ("M1", &[4.0, 5.0, 6.0])]),
        ],
    );
    run_wire_as_typed(
        &mut s2,
        &[
            ("graph.create", json!({ "sheet_id": "g-cross", "data_sheet_id": "xy-a", "kind": "xy" })),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-cross", "mode": "replace", "series": [{ "source_sheet_id": "xy-a", "data_set_index": 0, "legend_label": "Legend A" }, { "source_sheet_id": "xy-b", "data_set_index": 0, "legend_label": "Legend B" }] }),
            ),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-cross", "series": [{ "source_sheet_id": "xy-b", "data_set_index": 0, "color": "#00AA55" }, { "source_sheet_id": "xy-a", "data_set_index": 0, "color": "#CC2200" }] }),
            ),
            ("graph.create", json!({ "sheet_id": "g-multi", "data_sheet_id": "xy-multi", "kind": "xy" })),
            ("graph.setSeries", json!({ "sheet_id": "g-multi", "series_index": 0, "legend_label": "Legend M0" })),
            ("graph.setSeries", json!({ "sheet_id": "g-multi", "series_index": 1, "legend_label": "Legend M1" })),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-multi", "series": [{ "data_set_index": 1, "color": "#1144AA" }, { "data_set_index": 0, "color": "#EE7700" }] }),
            ),
            ("graph.create", json!({ "sheet_id": "g-dup", "data_sheet_id": "xy-a", "kind": "xy" })),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-dup", "mode": "replace", "series": [{ "source_sheet_id": "xy-a", "data_set_index": 0, "legend_label": "Copy 0" }, { "source_sheet_id": "xy-a", "data_set_index": 0, "legend_label": "Copy 1" }] }),
            ),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-dup", "points": [{ "series_index": 1, "point_index": 1 }], "hidden": true })),
            ("graph.setSeries", json!({ "sheet_id": "g-dup", "series_index": 1, "color": "#D55E00" })),
        ],
    );
    let ser_color = |ser: &SeriesSpec| match &ser.gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => marker.map(|m| m.fill_color).or_else(|| line.map(|l| l.color)).unwrap(),
        other => panic!("unexpected: {other:?}"),
    };
    let gc = gs(&s2, "g-cross");
    assert_eq!(
        (gc.spec.series[0].source_sheet_id.as_str(), gc.spec.series[0].legend_label.as_deref(), ser_color(&gc.spec.series[0])),
        ("xy-a", Some("Legend A"), Rgba8::rgb(0xCC, 0x22, 0x00))
    );
    assert_eq!(
        (gc.spec.series[1].source_sheet_id.as_str(), gc.spec.series[1].legend_label.as_deref(), ser_color(&gc.spec.series[1])),
        ("xy-b", Some("Legend B"), Rgba8::rgb(0x00, 0xAA, 0x55))
    );
    let gm = gs(&s2, "g-multi");
    assert_eq!(
        (gm.spec.series[0].data_set_index, gm.spec.series[0].legend_label.as_deref(), ser_color(&gm.spec.series[0])),
        (0, Some("Legend M0"), Rgba8::rgb(0xEE, 0x77, 0x00))
    );
    assert_eq!(
        (gm.spec.series[1].data_set_index, gm.spec.series[1].legend_label.as_deref(), ser_color(&gm.spec.series[1])),
        (1, Some("Legend M1"), Rgba8::rgb(0x11, 0x44, 0xAA))
    );
    let gd = gs(&s2, "g-dup");
    assert_eq!(
        (
            gd.spec.point_overrides.len(),
            gd.spec.point_overrides[0].series_index,
            gd.spec.point_overrides[0].point_index,
            gd.spec.point_overrides[0].hidden,
            ser_color(&gd.spec.series[1])
        ),
        (1, 1, 1, true, Rgba8::rgb(0xD5, 0x5E, 0x00))
    );
}

#[test]
fn fa_sec12_r2_s07_and_rv84_strict_validation_matrix() {
    let mut s = session_with("StrictValidation", vec![seed_xy_grid("xy1", "XY", 1, SubcolumnMode::Single, 4), seed_two_group_col("col-gv")]);
    run_wire_as_typed(
        &mut s,
        &[
            ("stats.run", json!({ "sheet_id": "desc1", "source_sheet_id": "xy1", "kind": "descriptive_stats" })),
            ("stats.run", json!({ "source_sheet_id": "col-gv", "sheet_id": "res-gv", "kind": "unpaired_t" })),
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-v", "data_sheet_id": "col-gv", "kind": "column" })),
            ("layout.create", json!({ "sheet_id": "l1", "title": "Figure 1", "grid_template": [1, 2] })),
        ],
    );
    assert_sheet_bad_inputs(
        &mut s,
        "g1",
        &[
            ("axes_orphan_title", "graph.setAxes", json!({ "title": "Orphan Title" })),
            ("axes_bogus_key", "graph.setAxes", json!({ "x_axis": { "bogus": 1 } })),
            ("axes_stroke_str", "graph.setAxes", json!({ "x_axis": { "stroke_width_pt": "thick" } })),
            ("axes_minor_str", "graph.setAxes", json!({ "x_axis": { "minor_ticks_per_interval": "two" } })),
            ("axes_segs_str", "graph.setAxes", json!({ "x_axis": { "segments": "bad" } })),
            ("axes_seg_bogus", "graph.setAxes", json!({ "x_axis": { "segments": [{ "scale": "linear", "bogus": 1 }] } })),
            ("axes_thresh_bogus", "graph.setAxes", json!({ "x_axis": { "thresholds": [{ "value": 1.0, "bogus": 1 }] } })),
            ("axes_addtick_bogus", "graph.setAxes", json!({ "x_axis": { "additional_ticks": [{ "value": 1.0, "bogus": 1 }] } })),
            ("series_top_bogus", "graph.setSeries", json!({ "bogus": 1 })),
            ("series_item_bogus", "graph.setSeries", json!({ "series": [{ "series_index": 0, "bogus": 1 }] })),
            ("series_y2_str", "graph.setSeries", json!({ "series_index": 0, "bind_to_right_y2": "yes" })),
            ("series_marker_num", "graph.setSeries", json!({ "series_index": 0, "marker": 5 })),
            ("series_marker_bogus", "graph.setSeries", json!({ "series_index": 0, "marker": { "bogus": 1 } })),
            ("series_marker_size_str", "graph.setSeries", json!({ "series_index": 0, "marker": { "size_pt": "big" } })),
            ("series_line_num", "graph.setSeries", json!({ "series_index": 0, "connecting_line": 5 })),
            ("series_line_bogus", "graph.setSeries", json!({ "series_index": 0, "connecting_line": { "bogus": 1 } })),
            ("series_line_stroke_str", "graph.setSeries", json!({ "series_index": 0, "connecting_line": { "stroke_width_pt": "wide" } })),
            (
                "series_line_conflict",
                "graph.setSeries",
                json!({ "series_index": 0, "connecting_line": { "stroke_width_pt": null, "width_pt": 2.0 } }),
            ),
            ("series_eb_num", "graph.setSeries", json!({ "series_index": 0, "y_error_bars": 5 })),
            ("series_eb_bogus", "graph.setSeries", json!({ "series_index": 0, "y_error_bars": { "bogus": 1 } })),
            ("series_eb_stroke_str", "graph.setSeries", json!({ "series_index": 0, "y_error_bars": { "stroke_width_pt": "wide" } })),
            ("series_offset_bogus", "graph.setSeries", json!({ "series_index": 0, "offset": { "x_pt": 1.0, "bogus": 1 } })),
            ("spec_mv_bogus", "graph.setSpec", json!({ "multivariate": { "x_column": 0, "y_column": 0, "bogus": 1 } })),
            ("spec_hm_bogus", "graph.setSpec", json!({ "heatmap_labels": { "annotate_cells": true, "bogus": 1 } })),
            ("spec_shorthand_conflict", "graph.setSpec", json!({ "spec": { "title": "X" }, "orientation": "horizontal" })),
            ("spec_nested_bogus", "graph.setSpec", json!({ "spec": { "bogus": 1 } })),
            ("spec_xaxis_bogus", "graph.setSpec", json!({ "spec": { "x_axis": { "bogus": 1 } } })),
            (
                "spec_cld_bogus",
                "graph.setSpec",
                json!({ "spec": { "compact_letter_display": { "enabled": true, "result_sheet_id": "desc1", "bogus": 1 } } }),
            ),
        ],
    );
    ok_cmd(
        &mut s,
        "graph.setSpec",
        json!({ "sheet_id": "g1", "spec": { "title": "CLD Plot", "compact_letter_display": { "enabled": true, "result_sheet_id": "desc1" } } }),
    );

    // R2-S07-16: point_overrides size_pt=0 & ModelEquation font_size_pt=0 rejected.
    assert_sheet_bad_inputs(
        &mut s,
        "g-v",
        &[
            (
                "point_override_zero_size",
                "graph.setSpec",
                json!({ "spec": { "point_overrides": [{ "series_index": 0, "point_index": 0, "size_pt": 0.0 }] } }),
            ),
            (
                "model_eq_zero_font",
                "graph.addAnnotation",
                json!({ "annotation": GraphAnnotation::ModelEquation { result_sheet_id: SheetId::new("res-gv"), data_set_index: 0, mode: EquationDisplayMode::Substituted, bounds_pt: RectPt::new(10.0, 10.0, 100.0, 30.0), font_size_pt: 0.0, bordered: false } }),
            ),
        ],
    );
    assert!(gs(&s, "g-v").spec.annotations.is_empty());

    // FA-SEC12-06 + RV-84: layout.setSpec geometry & shorthand conflict validation.
    assert_sheet_bad_inputs(
        &mut s,
        "l1",
        &[
            ("layout_shorthand_conflict", "layout.setSpec", json!({ "spec": { "width": 180.0 }, "height": 120.0 })),
            ("layout_bogus", "layout.setSpec", json!({ "spec": { "bogus": 1 } })),
            ("layout_width_str", "layout.setSpec", json!({ "spec": { "width": "bad" } })),
            ("layout_width_zero", "layout.setSpec", json!({ "spec": { "width": 0.0 } })),
            ("layout_height_neg", "layout.setSpec", json!({ "spec": { "height": -5.0 } })),
            ("layout_width_tiny", "layout.setSpec", json!({ "spec": { "width": 0.005 } })),
            ("layout_grid_zero", "layout.setSpec", json!({ "spec": { "grid_template": [0, 2] } })),
            (
                "layout_item_zero_w",
                "layout.setSpec",
                json!({ "spec": { "items": [{ "TextCallout": { "id": "t1", "markdown": "Hello", "bounds_pt": { "x": 0.0, "y": 0.0, "width": 0.0, "height": 20.0 }, "font_size_pt": 10.0 } }] } }),
            ),
            (
                "layout_item_tiny_font",
                "layout.setSpec",
                json!({ "spec": { "items": [{ "TextCallout": { "id": "t1", "markdown": "Hello", "bounds_pt": { "x": 0.0, "y": 0.0, "width": 80.0, "height": 20.0 }, "font_size_pt": 0.1 } }] } }),
            ),
        ],
    );
    run_wire_as_typed(
        &mut s,
        &[
            ("layout.setSpec", json!({ "sheet_id": "l1", "spec": { "width": 120.0, "height": 90.0 } })),
            ("layout.applyCanvasPreset", json!({ "sheet_id": "l1", "preset": "SingleColumn88mm" })),
        ],
    );
}

// ---------------------------------------------------------------------------
// Point overrides, canvas presets, checkpoints, overlays, brackets, & CLD
// ---------------------------------------------------------------------------

#[test]
fn point_overrides_slot_contract_subcol_range_check_shift_and_prune() {
    // 1. FA-X2-06: series slot contract, insert_rows shift, CSV replace prune, & link null prune.
    let mut s = session_with(
        "FA-X2-06",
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
    mk_graph(&mut s, "g-xy", "xy-main", "xy");
    let base_series = gs(&s, "g-xy").spec.series.clone();
    run_wire_as_typed(
        &mut s,
        &[
            ("graph.setSeries", json!({ "sheet_id": "g-xy", "mode": "replace", "series": [base_series[2], base_series[0]] })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-xy", "points": [{ "series_index": 0, "point_index": 1 }], "hidden": true })),
        ],
    );
    assert!(
        s.execute("graph.formatSelectedPoints", json!({ "sheet_id": "g-xy", "points": [{ "series_index": 2, "point_index": 0 }], "hidden": true }))
            .is_err()
    );
    let scene_xy = compile_graph(gs(&s, "g-xy"), s.document()).unwrap();
    assert!(
        !scene_xy.plotted_points.iter().any(|p| p.source_cell.col == 2 && p.source_cell.row == 1)
            && scene_xy.plotted_points.iter().filter(|p| p.source_cell.col == 0).count() == 4
    );
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g-xy", "mode": "replace", "series": [base_series[0], base_series[2]] }));
    assert_eq!(gs(&s, "g-xy").spec.point_overrides[0].series_index, 1);
    run_wire_as_typed(
        &mut s,
        &[
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-xy", "points": [{ "series_index": 1, "point_index": 0 }], "color": "#ff0000" })),
            ("table.paste", json!({ "sheet_id": "xy-main", "mode": "insert_rows", "start_row": 1, "start_col": 0, "text": "99\t100\n98\t101\n" })),
        ],
    );
    let ovs = &gs(&s, "g-xy").spec.point_overrides;
    assert!(
        ovs.iter().any(|o| o.series_index == 1 && o.point_index == 0) && ovs.iter().any(|o| o.series_index == 1 && o.point_index == 3 && o.hidden)
    );
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "xy-main", "mode": "insert_rows", "start_row": 2, "has_header": false, "csv": "50,51,52,53\n" }),
    );
    assert!(gs(&s, "g-xy").spec.point_overrides.iter().any(|o| o.series_index == 1 && o.point_index == 4 && o.hidden));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "xy-main", "replace": true, "archetype": "xy", "csv": "X,A,B,C\n1,10,20,30\n2,11,21,31\n" }),
    );
    assert!(!gs(&s, "g-xy").spec.point_overrides.iter().any(|o| o.point_index >= 2));
    run_wire_as_typed(
        &mut s,
        &[
            ("table.pasteLink", json!({ "target_sheet_id": "col-dst", "source_sheet_id": "col-src" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-dst", "kind": "column" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g-col", "points": [{ "series_index": 0, "point_index": 3 }], "hidden": true })),
        ],
    );
    assert_eq!(gs(&s, "g-col").spec.point_overrides.len(), 1);
    set_cell(&mut s, "col-src", 3, 0, json!(null));
    assert!(gs(&s, "g-col").spec.point_overrides.is_empty());

    // 2. COORD-357: optional subcol point override on grouped replicates.
    let grp = grouped_rep_sheet(
        "grp-pts",
        "Grouped",
        &["R0", "R1"],
        &[("A", &[&[10.0, 11.0, 12.0], &[10.0, 11.0, 12.0]]), ("B", &[&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]])],
    );
    let mut sg = session_with("SubcolPts", vec![grp]);
    run_wire_as_typed(
        &mut sg,
        &[
            ("graph.create", json!({ "sheet_id": "g-pts", "data_sheet_id": "grp-pts", "kind": "grouped" })),
            (
                "graph.formatSelectedPoints",
                json!({ "sheet_id": "g-pts", "points": [{ "series_index": 0, "point_index": 1, "subcol": 2 }], "color": "#D55E00", "size_pt": 9.0 }),
            ),
        ],
    );
    assert_eq!(
        (
            gs(&sg, "g-pts").spec.point_override_with_subcol(0, 1, Some(2)).and_then(|o| o.size_pt),
            gs(&sg, "g-pts").spec.point_override_with_subcol(0, 1, Some(0))
        ),
        (Some(9.0), None)
    );

    // 3. RV-85: range checks and pruning on series replace, clearCells, source swap, & CSV shorten.
    let mut sr = Session::new();
    run_wire_as_typed(
        &mut sr,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 4, "cols": 2 })),
            ("table.setXCells", json!({ "sheet_id": "d1", "values": [1.0, 2.0, 3.0, 4.0] })),
            ("table.setCells", json!({ "sheet_id": "d1", "rows": [[10.0, 20.0], [11.0, 21.0], [12.0, 22.0], [13.0, 23.0]] })),
            ("sheet.createData", json!({ "sheet_id": "d2", "kind": "xy", "rows": 2, "cols": 1 })),
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" })),
        ],
    );
    assert_sheet_bad_inputs(
        &mut sr,
        "g1",
        &[
            ("oob_series", "graph.formatSelectedPoints", json!({ "points": [{ "series_index": 99, "point_index": 0 }], "color": "#FF0000" })),
            ("oob_point", "graph.formatSelectedPoints", json!({ "points": [{ "series_index": 0, "point_index": 99 }], "color": "#FF0000" })),
            (
                "oob_subcol",
                "graph.formatSelectedPoints",
                json!({ "points": [{ "series_index": 0, "point_index": 0, "subcol": 3 }], "color": "#FF0000" }),
            ),
            (
                "spec_oob_series",
                "graph.setSpec",
                json!({ "spec": { "point_overrides": [{ "series_index": 42, "point_index": 0, "hidden": true }] } }),
            ),
        ],
    );
    ok_cmd(
        &mut sr,
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 1 }, { "series_index": 0, "point_index": 3 }, { "series_index": 1, "point_index": 2 }], "color": "#0072B2" }),
    );
    assert_eq!(gs(&sr, "g1").spec.point_overrides.len(), 3);
    ok_cmd(&mut sr, "graph.setSeries", json!({ "sheet_id": "g1", "mode": "replace", "series": [{ "data_set_index": 0 }] }));
    assert!(gs(&sr, "g1").spec.point_overrides.len() == 2 && gs(&sr, "g1").spec.point_overrides.iter().all(|ov| ov.series_index == 0));
    ok_cmd(&mut sr, "table.clearCells", json!({ "sheet_id": "d1", "row": 3, "col": 0 }));
    assert_eq!((gs(&sr, "g1").spec.point_overrides.len(), gs(&sr, "g1").spec.point_overrides[0].point_index), (1, 1));
    ok_cmd(&mut sr, "graph.setSeries", json!({ "sheet_id": "g1", "series": [{ "source_sheet_id": "d2", "data_set_index": 0 }] }));
    assert!(gs(&sr, "g1").spec.point_overrides.is_empty());
    run_wire_as_typed(
        &mut sr,
        &[
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 1 }], "hidden": true })),
            ("table.importCsv", json!({ "sheet_id": "d2", "replace": true, "archetype": "xy", "csv": "X,Y\n1,5\n" })),
        ],
    );
    assert!(gs(&sr, "g1").spec.point_overrides.is_empty());
}

#[test]
fn canvas_preset_scaling_overflow_guard_checkpoints_and_regression_overlays() {
    // 1. R2-S07-08 & 17: canvas preset scales point overrides & rejects overflow without mutation.
    let mut s = session_with("CanvasPreset", vec![seed_two_group_col("col-c")]);
    run_wire_as_typed(
        &mut s,
        &[
            ("graph.create", json!({ "sheet_id": "g-c", "data_sheet_id": "col-c", "kind": "column" })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g-c", "spec": { "canvas_size_pt": { "width": 500.0, "height": 400.0 }, "point_overrides": [{ "series_index": 0, "point_index": 0, "size_pt": 10.0, "border_width_pt": 2.0 }] } }),
            ),
        ],
    );
    let res =
        ok_cmd(&mut s, "graph.applyCanvasPreset", json!({ "sheet_id": "g-c", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }));
    let (w_new, h_new) = (res.payload["width_pt"].as_f64().unwrap(), res.payload["height_pt"].as_f64().unwrap());
    let ratio = (w_new / 500.0).min(h_new / 400.0);
    let ov = &gs(&s, "g-c").spec.point_overrides[0];
    assert!((ov.size_pt.unwrap() - 10.0 * ratio).abs() < 1e-6 && (ov.border_width_pt.unwrap() - 2.0 * ratio).abs() < 1e-6);

    let mut ovf_doc = s.document().clone();
    ovf_doc.graph_sheet_mut(&SheetId::new("g-c")).unwrap().spec.annotations.push(GraphAnnotation::Shape {
        kind: AnnotationShapeKind::Rectangle,
        bounds_pt: RectPt::new(1e308, 0.0, 10.0, 10.0),
        stroke_color: Rgba8::BLACK,
        stroke_width_pt: 1.0,
        dash: LineDashStyle::Solid,
        fill_color: None,
    });
    let mut ovf_s = Session::from_document(ovf_doc);
    assert_bad_input(
        &mut ovf_s,
        "graph.applyCanvasPreset",
        json!({ "sheet_id": "g-c", "preset": "DoubleColumn174mm", "resize_mode": "ProportionalScale" }),
    );
    assert!((gs(&ovf_s, "g-c").spec.canvas_size_pt.width - w_new).abs() < 1e-6);

    // 2. S4: checkpoint timestamp validation, overlay clamp, & KeepTypographyPt 0.25pt floor.
    let mut s4 = session_with("S4", vec![xy_sheet("d-xy", "XY", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.0, 4.0, 6.0, 8.0])])]);
    run_wire_as_typed(
        &mut s4,
        &[
            ("fit.run", json!({ "sheet_id": "fit-lin", "source_sheet_id": "d-xy", "kind": "linear" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "d-xy", "kind": "xy" })),
        ],
    );
    for bad_ts in ["not-a-timestamp", "2026-02-30T00:00:00Z", "2026-13-01T00:00:00Z", "2026-11-17T25:00:00Z"] {
        assert_err_named(&mut s4, bad_ts, "project.createCheckpoint", json!({ "name": "Bad", "timestamp_utc": bad_ts }), ErrorCode::BadInput);
    }
    run_wire_as_typed(
        &mut s4,
        &[
            ("project.createCheckpoint", json!({ "name": "ValidISO", "timestamp_utc": "2026-11-17T12:30:00Z" })),
            ("project.createCheckpoint", json!({ "name": "ValidUnix", "timestamp_utc": "unix:1700000000" })),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-xy", "result_sheet_id": "fit-lin", "series_index": 0, "sample_segments": 32 })),
            ("graph.setAxes", json!({ "sheet_id": "g-xy", "axis": "y", "stroke_width_pt": 0.1 })),
            ("graph.applyCanvasPreset", json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" })),
        ],
    );
    assert_eq!(
        (gs(&s4, "g-xy").spec.series[0].regression_overlay.as_ref().map(|o| o.sample_segments), gs(&s4, "g-xy").spec.y_axis.stroke_width_pt),
        (Some(256), 0.25)
    );

    // 3. setRegressionOverlay eligibility: preserves other sources & rejects mismatched targets.
    let mut so = session_with(
        "Overlay Eligibility",
        vec![
            xy_sheet("xy-a", "A", "X", &[1.0, 2.0, 3.0, 4.0], &[("YA", &[2.0, 4.0, 6.0, 8.0])]),
            xy_sheet("xy-b", "B", "X", &[1.0, 2.0, 3.0, 4.0], &[("YB0", &[10.0, 20.0, 30.0, 40.0]), ("YB1", &[5.0, 15.0, 25.0, 35.0])]),
            xy_sheet("xy-c", "C", "X", &[1.0, 2.0, 3.0, 4.0], &[("YC", &[1.0, 1.0, 1.0, 1.0])]),
        ],
    );
    run_wire_as_typed(
        &mut so,
        &[
            ("fit.run", json!({ "sheet_id": "fit-a", "source_sheet_id": "xy-a", "kind": "linear" })),
            ("fit.run", json!({ "sheet_id": "fit-b0", "source_sheet_id": "xy-b", "kind": "linear", "selected_data_sets": [0] })),
            ("fit.run", json!({ "sheet_id": "fit-c", "source_sheet_id": "xy-c", "kind": "linear" })),
            ("stats.run", json!({ "sheet_id": "stats-a", "source_sheet_id": "xy-a", "kind": "descriptive_stats" })),
            ("graph.create", json!({ "sheet_id": "g-mix", "data_sheet_id": "xy-a", "kind": "xy" })),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-mix", "mode": "replace", "series": [{ "source_sheet_id": "xy-a", "data_set_index": 0 }, { "source_sheet_id": "xy-b", "data_set_index": 0 }, { "source_sheet_id": "xy-b", "data_set_index": 1 }] }),
            ),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-a", "series_index": 0 })),
        ],
    );
    let out = ok_cmd(&mut so, "graph.setRegressionOverlay", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-b0", "all_series": true }));
    assert_eq!(
        (&out.payload["updated_series_indices"], &out.payload["updated_count"], &out.payload["preserved_series_indices"]),
        (&json!([1]), &json!(1), &json!([0, 2]))
    );
    let g = gs(&so, "g-mix");
    assert_eq!(
        (
            g.spec.series[0].regression_overlay.as_ref().map(|o| o.result_sheet_id.as_str()),
            g.spec.series[1].regression_overlay.as_ref().map(|o| o.result_sheet_id.as_str()),
            g.spec.series[2].regression_overlay.is_none()
        ),
        (Some("fit-a"), Some("fit-b0"), true)
    );
    let scene = compile_graph(g, so.document()).unwrap();
    assert!(scene.warnings.iter().all(|w| w.code != "mismatched_fitted_curve_source" && w.code != "missing_fitted_curve"));
    assert_cmd_err_matrix(
        &mut so,
        "graph.setRegressionOverlay",
        ErrorCode::Conflict,
        &[
            ("wrong_source_idx0", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-b0", "series_index": 0 })),
            ("unselected_ds_idx2", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-b0", "series_index": 2 })),
            ("non_fit_idx0", json!({ "sheet_id": "g-mix", "result_sheet_id": "stats-a", "series_index": 0 })),
            ("non_fit_all", json!({ "sheet_id": "g-mix", "result_sheet_id": "stats-a", "all_series": true })),
            ("unrelated_source_all", json!({ "sheet_id": "g-mix", "result_sheet_id": "fit-c", "all_series": true })),
        ],
    );
    assert_eq!(rs(&so, "fit-a").status, ResultStatus::UpToDate);
}

#[test]
fn comparison_brackets_dedup_two_way_simple_effects_and_retarget_warnings() {
    // 1. RV-82: partial endpoints rejected & upserts deduplicated.
    let mut s1 = session_with(
        "RV82",
        vec![col_sheet(
            "col-1",
            "Groups",
            &[("Vehicle", &[10.0, 11.0, 9.5, 10.5]), ("Low Dose", &[20.0, 21.0, 19.5, 20.5]), ("High Dose", &[40.0, 42.0, 41.0, 43.0])],
        )],
    );
    run_wire_as_typed(
        &mut s1,
        &[
            ("stats.run", json!({ "sheet_id": "anova-1", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "tukey" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column" })),
        ],
    );
    assert_sheet_bad_inputs(
        &mut s1,
        "g-col",
        &[
            ("only_group_a", "graph.addComparisonBrackets", json!({ "result_sheet_id": "anova-1", "group_a": "Vehicle" })),
            ("only_group_b", "graph.addComparisonBrackets", json!({ "result_sheet_id": "anova-1", "group_b": "High Dose" })),
            ("same_group", "graph.addComparisonBrackets", json!({ "result_sheet_id": "anova-1", "group_a": "Vehicle", "group_b": "Vehicle" })),
        ],
    );
    assert!(gs(&s1, "g-col").spec.comparisons.is_empty());
    let p1 = ok_cmd(&mut s1, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "Vehicle", "group_b": "High Dose", "style": "flat_line", "label_mode": "stars" })).payload;
    assert_eq!((&p1["added"], &p1["updated"], &p1["total_brackets"]), (&json!(1), &json!(0), &json!(1)));
    let p2 = ok_cmd(&mut s1, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "High Dose", "group_b": "Vehicle", "style": "curly", "label_mode": "numeric" })).payload;
    assert_eq!((&p2["added"], &p2["updated"], &p2["total_brackets"]), (&json!(0), &json!(1), &json!(1)));
    let p3 = ok_cmd(&mut s1, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "significant_only": false }))
        .payload;
    assert_eq!(p3["total_brackets"], json!(3));
    let p4 = ok_cmd(&mut s1, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "significant_only": false }))
        .payload;
    assert_eq!((&p4["added"], &p4["updated"], &p4["total_brackets"]), (&json!(0), &json!(3), &json!(3)));

    // 2. CB-107: two-way ANOVA brackets target simple effects & skip marginal main effects.
    let grp_2w = grouped_rep_sheet(
        "grp-2w",
        "TwoWay",
        &["R0", "R1"],
        &[
            ("A", &[&[10.0, 11.0, 12.0], &[10.0, 11.0, 12.0]]),
            ("B", &[&[10.0, 11.0, 12.0], &[20.0, 21.0, 22.0]]),
            ("C", &[&[10.0, 11.0, 12.0], &[30.0, 31.0, 32.0]]),
        ],
    );
    let mut s2 = session_with("CB-107", vec![grp_2w]);
    run_wire_as_typed(
        &mut s2,
        &[
            ("stats.run", json!({ "sheet_id": "res-2w", "source_sheet_id": "grp-2w", "kind": "two_way_anova", "multiplicity": "tukey" })),
            ("graph.create", json!({ "sheet_id": "g-int", "data_sheet_id": "grp-2w", "kind": "grouped" })),
            ("graph.create", json!({ "sheet_id": "g-sep", "data_sheet_id": "grp-2w", "kind": "grouped" })),
            ("graph.setSpec", json!({ "sheet_id": "g-sep", "spec": { "grouped_arrangement": "Separated" } })),
        ],
    );
    assert_sheet_bad_inputs(
        &mut s2,
        "g-int",
        &[
            ("marginal_cols", "graph.addComparisonBrackets", json!({ "result_sheet_id": "res-2w", "group_a": "A", "group_b": "B" })),
            ("marginal_rows", "graph.addComparisonBrackets", json!({ "result_sheet_id": "res-2w", "group_a": "R0", "group_b": "R1" })),
        ],
    );
    for gid in ["g-int", "g-sep"] {
        let out = ok_cmd(
            &mut s2,
            "graph.addComparisonBrackets",
            json!({ "sheet_id": gid, "result_sheet_id": "res-2w", "significant_only": true, "label_mode": "numeric" }),
        );
        assert!(out.payload["skipped_marginal"] == json!(4) && out.warnings.iter().any(|w| w.contains("marginal")));
    }
    let s_int = compile_graph(gs(&s2, "g-int"), s2.document()).unwrap();
    assert!(!s_int.warnings.iter().any(|w| w.code == "missing_comparison_group"));
    let bracket_spans: Vec<(f64, f64)> = s_int
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(_), fill: None, clip: None } if path.commands.len() == 4 => {
                if let (PathCmd::MoveTo(p0), PathCmd::LineTo(p3)) = (path.commands[0], path.commands[3])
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
    let mid_x = s_int.plot_rect_pt.x + 0.5 * s_int.plot_rect_pt.width;
    assert_eq!(bracket_spans.len(), 5);
    assert!(!bracket_spans.iter().any(|&(_, x1)| x1 < mid_x));
    assert_eq!(bracket_spans.iter().filter(|&&(x0, _)| x0 > mid_x).count(), 3);

    let mut manual_graph = gs(&s2, "g-int").clone();
    manual_graph.spec.comparisons = vec![PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-2w"),
        group_a: 2,
        group_b: 3,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(12.0),
    }];
    let manual_scene = compile_graph(&manual_graph, s2.document()).unwrap();
    assert!(
        manual_scene.warnings.iter().any(|w| w.code == "marginal_comparison_bracket_skipped")
            && !scene_texts(&manual_scene).iter().any(|t| t.starts_with("P "))
    );
    assert!(!compile_graph(gs(&s2, "g-sep"), s2.document()).unwrap().warnings.iter().any(|w| w.code == "missing_comparison_group"));

    // 3. CB-158: retargeting analysis omits live brackets & CLD with warnings while preserving custom label.
    let mut s3 = session_with(
        "CB-158",
        vec![
            col_sheet("study-a", "study-a", &[("Control", &[10.0, 11.0, 12.0]), ("Treatment", &[10.0, 11.0, 12.0])]),
            col_sheet("study-b", "study-b", &[("Control", &[10.0, 11.0, 12.0]), ("Treatment", &[50.0, 51.0, 52.0])]),
        ],
    );
    run_cmds(
        &mut s3,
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
    assert!(scene_texts(&compile_graph(gs(&s3, "g-br"), s3.document()).unwrap()).iter().any(|t| t == "ns"));
    let retarget = ok_cmd(&mut s3, "analysis.retargetData", json!({ "sheet_id": "res-a", "source_sheet_id": "study-b" }));
    assert!(retarget.warnings.iter().any(|w| w.contains("g-br")) && retarget.warnings.iter().any(|w| w.contains("g-cld")));
    let sc_br = compile_graph(gs(&s3, "g-br"), s3.document()).unwrap();
    assert!(
        sc_br.warnings.iter().any(|w| w.code == "mismatched_comparison_source") && !scene_texts(&sc_br).iter().any(|t| t.contains('*') || t == "ns")
    );
    assert!(scene_texts(&compile_graph(gs(&s3, "g-custom"), s3.document()).unwrap()).iter().any(|t| t == "Manual note"));
    let sc_cld = compile_graph(gs(&s3, "g-cld"), s3.document()).unwrap();
    assert!(sc_cld.warnings.iter().any(|w| w.code == "mismatched_cld_source") && !scene_texts(&sc_cld).iter().any(|t| t == "a" || t == "b"));
}

// ---------------------------------------------------------------------------
// Figure style, applyStyleFrom, axis link groups, advisories, & direct labels
// ---------------------------------------------------------------------------

#[test]
fn graph_update_figure_style_single_batch_and_undo() {
    let ds = xy_sheet("xy-fs", "Dose Response", "Dose", &[1.0, 2.0, 3.0], &[("Resp", &[2.0, 4.0, 6.0])]);
    let mut doc = ProjectDocument::new("FigureStyle Upgrade").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    add_result(&mut doc, "res-fit", "xy-fs", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()));

    let g_unified = GraphSheet::new_uninitialized_for_data("g-new", &ds).unwrap();
    let mut leg1 = GraphSheet::new_uninitialized_for_data("g-leg-1", &ds).unwrap();
    leg1.spec.figure_style = FigureStyle::legacy_v1();
    leg1.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    let mut cld1 = CompactLetterDisplaySpec::new(SheetId::new("res-fit"));
    cld1.font_size_pt = 9.5;
    leg1.spec.compact_letter_display = Some(cld1);
    leg1.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-fit"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(40.0, 40.0, 120.0, 30.0),
        font_size_pt: 10.0,
        bordered: false,
    });
    if let Some(eb) = leg1.spec.series[0].y_error_bars.as_mut() {
        eb.stroke_width_pt = Some(1.75);
        eb.cap_width_pt = Some(4.0);
    }
    let mut leg2 = GraphSheet::new_uninitialized_for_data("g-leg-2", &ds).unwrap();
    leg2.spec.figure_style = FigureStyle::legacy_v1();
    leg2.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    let mut cld2 = CompactLetterDisplaySpec::new(SheetId::new("res-fit"));
    cld2.font_size_pt = 11.0;
    leg2.spec.compact_letter_display = Some(cld2);
    for g in [g_unified, leg1, leg2] {
        doc.add_graph_sheet(g).unwrap();
    }

    let mut s = Session::from_document(doc);
    let out1 = ok_cmd(&mut s, "graph.updateFigureStyle", json!({ "sheet_id": "g-leg-1" }));
    assert!(out1.mutated && out1.payload["updated_sheet_ids"] == json!(["g-leg-1"]) && out1.payload["preserved_override_count"] == json!(1));
    let g1 = gs(&s, "g-leg-1");
    assert_eq!(
        (
            g1.spec.figure_style.profile,
            g1.spec.compact_letter_display.as_ref().unwrap().font_size_pt,
            g1.spec.series[0].y_error_bars.as_ref().unwrap().stroke_width_pt,
            gs(&s, "g-leg-2").spec.figure_style.profile
        ),
        (FigureStyleProfile::UnifiedV1, 8.5, Some(1.75), FigureStyleProfile::LegacyV1)
    );
    assert!(matches!(g1.spec.annotations[0], GraphAnnotation::ModelEquation { font_size_pt, .. } if (font_size_pt - 8.5).abs() < 1e-9));

    undo(&mut s);
    assert_eq!(
        (gs(&s, "g-leg-1").spec.figure_style.profile, gs(&s, "g-leg-1").spec.compact_letter_display.as_ref().unwrap().font_size_pt),
        (FigureStyleProfile::LegacyV1, 9.5)
    );

    let out_all = ok_cmd(&mut s, "graph.updateFigureStyle", json!({ "all_graphs": true }));
    assert!(
        out_all.mutated
            && out_all.payload["updated_sheet_ids"] == json!(["g-leg-1", "g-leg-2"])
            && out_all.payload["skipped_sheet_ids"] == json!(["g-new"])
            && out_all.payload["preserved_override_count"] == json!(2)
    );
    assert_eq!(gs(&s, "g-leg-2").spec.compact_letter_display.as_ref().unwrap().font_size_pt, 11.0);

    undo(&mut s);
    assert_eq!(
        (gs(&s, "g-leg-1").spec.figure_style.profile, gs(&s, "g-leg-2").spec.figure_style.profile),
        (FigureStyleProfile::LegacyV1, FigureStyleProfile::LegacyV1)
    );
    redo(&mut s);
    assert_eq!(
        (gs(&s, "g-leg-1").spec.figure_style.profile, gs(&s, "g-leg-2").spec.figure_style.profile),
        (FigureStyleProfile::UnifiedV1, FigureStyleProfile::UnifiedV1)
    );
    assert!(!ok_cmd(&mut s, "graph.updateFigureStyle", json!({ "all_graphs": true })).mutated);
}

#[test]
fn graph_apply_style_from_batch_toggles_four_groups_inheritance_and_overrides() {
    // 1. Batch skips donor, atomic NotFound, & single undo.
    let mut sb = Session::from_document(seed_column_doc());
    run_wire_as_typed(
        &mut sb,
        &[
            ("graph.create", json!({ "sheet_id": "g-donor", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-t1", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-t2", "data_sheet_id": "d-col", "kind": "column" })),
            ("graph.setSpec", json!({ "sheet_id": "g-donor", "paper_fill": "#F2F4F8" })),
            ("graph.setAxes", json!({ "sheet_id": "g-donor", "axis": "y", "tick_direction": "inside", "show_tick_labels": false })),
        ],
    );
    assert_err_code(
        &mut sb,
        "graph.applyStyleFrom",
        json!({ "donor_sheet_id": "g-donor", "target_sheet_ids": ["g-t1", "missing-target"] }),
        ErrorCode::NotFound,
    );
    assert!(gs(&sb, "g-t1").spec.y_axis.show_tick_labels);
    let out = ok_cmd(&mut sb, "graph.applyStyleFrom", json!({ "donor_sheet_id": "g-donor", "target_sheet_ids": ["g-donor", "g-t1", "g-t2"] }));
    assert_eq!((&out.payload["skipped_sheet_ids"], &out.payload["applied_sheet_ids"]), (&json!(["g-donor"]), &json!(["g-t1", "g-t2"])));
    assert!(!gs(&sb, "g-t1").spec.y_axis.show_tick_labels && !gs(&sb, "g-t2").spec.y_axis.show_tick_labels);
    undo(&mut sb);
    assert!(gs(&sb, "g-t1").spec.y_axis.show_tick_labels && gs(&sb, "g-t2").spec.y_axis.show_tick_labels);

    // 2. Four groups isolation + full copy + R2-S07-09 selective toggles + journal replay + preserved overrides.
    let ds = seed_two_group_col("d-4g");
    let mut doc = ProjectDocument::new("FourGroups").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut donor = GraphSheet::new_uninitialized_for_data("g-donor", &ds).unwrap();
    donor.spec.palette = PaletteId::PaulTolVibrant;
    donor.spec.paper_fill = Some(Rgba8::rgba(245, 245, 245, 255));
    donor.spec.canvas_size_pt = SizePt::new(300.0, 210.0);
    donor.spec.frame_preset = FramePreset::PlainBoxed;
    donor.spec.x_axis.break_ornament = BreakOrnament::Zigzag;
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
    for id in ["g-pal", "g-frame", "g-eb", "g-marks", "g-full", "g-legacy-call", "g-ov"] {
        let mut g = GraphSheet::new_uninitialized_for_data(id, &ds).unwrap();
        if id == "g-legacy-call" {
            g.spec.figure_style.marker_role.diameter_pt = Some(4.5);
        } else if id == "g-ov" {
            if let GraphicalDataObject::AlignedDotPlot { marker, .. } = &mut g.spec.series[0].gdo {
                marker.fill_color = Rgba8::rgba(255, 0, 128, 255);
                marker.stroke_color = Rgba8::rgba(255, 0, 128, 255);
            }
            g.spec.series[0].bar_width_override_pt = Some(18.0);
            g.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 0, size_pt: Some(9.0), ..Default::default() });
        }
        doc.add_graph_sheet(g).unwrap();
    }
    let mut s = Session::from_document(doc);
    type StyleGroupCase = (&'static str, &'static str, (bool, bool, bool, bool), fn(&str, &GraphSpec));
    let cases: [StyleGroupCase; 4] = [
        ("palette_only", "g-pal", (true, false, false, false), |n, sp| {
            assert_eq!(
                (sp.palette, sp.figure_style.type_roles.title_pt, sp.figure_style.marker_role.diameter_pt),
                (PaletteId::PaulTolVibrant, None, None),
                "case `{n}`"
            );
        }),
        ("frame_only", "g-frame", (false, true, false, false), |n, sp| {
            let fs = &sp.figure_style;
            assert_eq!(
                (sp.palette, sp.frame_preset, sp.x_axis.break_ornament, sp.legend.bordered, sp.legend.visible),
                (PaletteId::OkabeIto, FramePreset::PlainBoxed, BreakOrnament::Zigzag, false, true),
                "case `{n}`"
            );
            assert_eq!(
                (fs.type_roles.title_pt, fs.type_roles.tick_pt, fs.stroke_roles.axis_pt, fs.type_roles.legend_pt, fs.marker_role.diameter_pt),
                (Some(13.0), Some(9.0), Some(1.4), None, None),
                "case `{n}`"
            );
        }),
        ("eb_legend_only", "g-eb", (false, false, true, false), |n, sp| {
            let fs = &sp.figure_style;
            assert_eq!(
                (fs.type_roles.legend_pt, fs.stroke_roles.error_bar_pt, fs.type_roles.title_pt, fs.marker_role.diameter_pt),
                (Some(7.0), Some(1.3), None, None),
                "case `{n}`"
            );
        }),
        ("marks_only", "g-marks", (false, false, false, true), |n, sp| {
            let fs = &sp.figure_style;
            assert_eq!(
                (sp.palette, fs.type_roles.title_pt, fs.type_roles.legend_pt, fs.marker_role.diameter_pt),
                (PaletteId::OkabeIto, None, None, Some(6.5)),
                "case `{n}`"
            );
            assert_eq!(
                (fs.stroke_roles.data_line_pt, fs.stroke_roles.arrow_pt, fs.type_roles.annotation_pt, fs.spacing.md_pt),
                (Some(1.6), Some(1.4), Some(9.5), Some(8.0)),
                "case `{n}`"
            );
        }),
    ];
    for (name, gid, (pal, frame, eb, marks), check) in cases {
        apply_style_flags(&mut s, gid, "g-donor", pal, frame, eb, marks);
        check(name, &gs(&s, gid).spec);
    }
    let out_full = ok_cmd(&mut s, "graph.applyStyleFrom", json!({ "sheet_id": "g-full", "donor_sheet_id": "g-donor" }));
    let gf = &gs(&s, "g-full").spec;
    assert_eq!(
        (
            &out_full.payload["clone_marks_and_annotations"],
            gf.palette,
            gf.figure_style.type_roles.title_pt,
            gf.figure_style.type_roles.legend_pt,
            gf.figure_style.marker_role.diameter_pt,
            gf.figure_style.spacing.md_pt
        ),
        (&json!(true), PaletteId::PaulTolVibrant, Some(13.0), Some(7.0), Some(6.5), Some(8.0))
    );

    let out_old = ok_cmd(
        &mut s,
        "graph.applyStyleFrom",
        json!({ "sheet_id": "g-legacy-call", "donor_sheet_id": "g-donor", "clone_palette": false, "clone_frame_and_axes": true, "clone_error_bars_and_legend": false }),
    );
    assert_eq!(
        (
            &out_old.payload["clone_marks_and_annotations"],
            gs(&s, "g-legacy-call").spec.frame_preset,
            gs(&s, "g-legacy-call").spec.figure_style.marker_role.diameter_pt
        ),
        (&json!(false), FramePreset::PlainBoxed, Some(4.5))
    );

    let out_ov = ok_cmd(&mut s, "graph.applyStyleFrom", json!({ "sheet_id": "g-ov", "donor_sheet_id": "g-donor" }));
    let ov_spec = &gs(&s, "g-ov").spec;
    assert_eq!(
        (&out_ov.payload["preserved_override_count"], ov_spec.palette, ov_spec.series[0].bar_width_override_pt, ov_spec.point_overrides.len()),
        (&json!(3), PaletteId::PaulTolVibrant, Some(18.0), 1)
    );
    assert!(
        matches!(ov_spec.series[0].gdo, GraphicalDataObject::AlignedDotPlot { marker, .. } if marker.fill_color == Rgba8::rgba(255, 0, 128, 255))
    );

    // 3. Inheritance carry-over & cross-family / mixed-profile materialisation.
    let ds_col = seed_two_group_col("d-col");
    let ds_xy = xy_sheet("d-xy", "XY", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 4.0, 6.0])]);
    let ds_pow = DataSheet::new("d-pow", "PoW", TableArchetype::PartsOfWhole(PartsOfWholeTable::new(1, 3).unwrap())).unwrap();
    let mut doc2 = ProjectDocument::new("Inherit").unwrap();
    for d in [&ds_col, &ds_xy, &ds_pow] {
        doc2.add_data_sheet(d.clone()).unwrap();
    }
    let donor_u = GraphSheet::new_uninitialized_for_data("g-u-donor", &ds_col).unwrap();
    let mut target_u = GraphSheet::new_uninitialized_for_data("g-u-target", &ds_col).unwrap();
    target_u.spec.figure_style.type_roles.title_pt = Some(14.0);
    let make_leg = |id: &str, d: &DataSheet| {
        let mut g = GraphSheet::new_uninitialized_for_data(id, d).unwrap();
        g.spec.figure_style = FigureStyle::legacy_v1();
        g
    };
    for g in [donor_u, target_u, make_leg("g-leg-xy", &ds_xy), make_leg("g-leg-pow", &ds_pow), make_leg("g-leg-xy-2", &ds_xy)] {
        doc2.add_graph_sheet(g).unwrap();
    }
    let mut s2 = Session::from_document(doc2);
    ok_cmd(&mut s2, "graph.applyStyleFrom", json!({ "sheet_id": "g-u-target", "donor_sheet_id": "g-u-donor" }));
    assert_eq!(gs(&s2, "g-u-target").spec.figure_style.type_roles.title_pt, None);
    ok_cmd(&mut s2, "graph.applyStyleFrom", json!({ "sheet_id": "g-leg-xy", "donor_sheet_id": "g-u-donor" }));
    let leg1 = &gs(&s2, "g-leg-xy").spec.figure_style;
    assert_eq!(
        (leg1.profile, leg1.stroke_roles.arrow_pt, leg1.stroke_roles.leader_pt, leg1.stroke_roles.data_line_pt, leg1.type_roles.tick_pt),
        (FigureStyleProfile::LegacyV1, Some(1.0), Some(0.5), Some(1.0), None)
    );
    ok_cmd(&mut s2, "graph.applyStyleFrom", json!({ "sheet_id": "g-leg-xy-2", "donor_sheet_id": "g-leg-pow" }));
    let leg2 = &gs(&s2, "g-leg-xy-2").spec.figure_style;
    assert_eq!(
        (leg2.profile, leg2.type_roles.tick_pt, leg2.stroke_roles.axis_pt, leg2.stroke_roles.data_line_pt, leg2.type_roles.title_pt),
        (FigureStyleProfile::LegacyV1, Some(8.0), Some(0.9), Some(0.9), None)
    );
}

#[test]
fn axis_link_groups_f5_3_advisories_direct_label_offset_and_pointer_guards() {
    // 1. Axis link groups lifecycle, union autorange, propagation, unlink, duplicate, delete, & refusals.
    let d = xy_sheet(
        "d-xy",
        "Dose",
        "X",
        &[1.0, 2.0, 3.0, 4.0],
        &[("S1", &[2.0, 4.0, 5.0, 3.0]), ("S2", &[3.0, 6.0, 8.0, 7.0]), ("S3", &[1.5, 2.5, 3.5, 2.0])],
    );
    let mut s = session_with("Axis Link Groups", vec![d]);
    let created = ok_cmd(&mut s, "graph.create", json!({ "data_sheet_id": "d-xy", "sheet_id": "g-set", "one_per_data_set": true, "kind": "xy" }));
    assert_eq!((created.payload["axis_link_group_ids"].as_array().unwrap().len(), s.document().axis_link_groups.len()), (2, 2));
    let (sc1, sc2) = (compile_graph(gs(&s, "g-set_1"), s.document()).unwrap(), compile_graph(gs(&s, "g-set_2"), s.document()).unwrap());
    assert!(sc1.resolved_y_domain == sc2.resolved_y_domain && sc1.resolved_y_domain.unwrap().1 >= 8.0);
    set_cell(&mut s, "d-xy", 3, 1, json!(45.0));
    let (sc1e, sc2e) = (compile_graph(gs(&s, "g-set_1"), s.document()).unwrap(), compile_graph(gs(&s, "g-set_2"), s.document()).unwrap());
    assert!(sc1e.resolved_y_domain == sc2e.resolved_y_domain && sc1e.resolved_y_domain.unwrap().1 >= 45.0);
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "d-xy", "cells": [{ "row": 3, "col": 1, "subcol": 0 }], "excluded": true }));
    // CB-1747: shown excluded points on linked member `g-set_2` (col 1 = S2) remain inside auto-range until hidden.
    assert!(compile_graph(gs(&s, "g-set_1"), s.document()).unwrap().resolved_y_domain.unwrap().1 >= 45.0);
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g-set_2", "spec": { "hide_excluded_points": true } }));
    assert!(compile_graph(gs(&s, "g-set_1"), s.document()).unwrap().resolved_y_domain.unwrap().1 < 20.0);
    assert_bad_input(&mut s, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "scale": "log10" } }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "scale": "log10" }, "propagate_to_link_group": true }));
    assert_eq!(gs(&s, "g-set_2").spec.y_axis.segments[0].scale, GraphAxisScale::Log10);
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "scale": "linear" }, "propagate_to_link_group": true }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "min": 0.0, "max": 25.0 } }));
    assert_eq!((gs(&s, "g-set_2").spec.y_axis.segments[0].min, gs(&s, "g-set_2").spec.y_axis.segments[0].max), (Some(0.0), Some(25.0)));
    ok_cmd(&mut s, "graph.unlinkAxes", json!({ "sheet_id": "g-set_3", "axis": "y" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-set_1", "y_axis": { "min": 0.0, "max": 60.0 } }));
    assert_eq!((gs(&s, "g-set_2").spec.y_axis.segments[0].max, gs(&s, "g-set_3").spec.y_axis.segments[0].max), (Some(60.0), Some(25.0)));

    ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": "g-set_1", "new_sheet_id": "g-copy" }));
    assert!(s.document().axis_link_group_for_graph(&SheetId::new("g-copy"), AxisSlot::Y).is_none());
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "g-set_2" }));
    assert!(!s.document().axis_link_group_for_graph(&SheetId::new("g-set_1"), AxisSlot::Y).unwrap().members.contains(&SheetId::new("g-set_2")));

    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-col", "title": "Groups", "kind": "column", "cols": 2, "rows": 3 })),
            ("graph.create", json!({ "data_sheet_id": "d-col", "sheet_id": "g-col-1", "kind": "column" })),
            ("graph.create", json!({ "data_sheet_id": "d-col", "sheet_id": "g-col-2", "kind": "column" })),
        ],
    );
    assert_bad_input(&mut s, "graph.linkAxes", json!({ "axis": "x", "sheet_ids": ["g-col-1", "g-col-2"] }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-col-2", "y_axis": { "scale": "log10" } }));
    assert_bad_input(&mut s, "graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g-col-1", "g-col-2"] }));
    let broken_y =
        json!({ "segments": [{ "scale": "linear", "max": 5.0, "length_share": 0.5 }, { "scale": "linear", "min": 20.0, "length_share": 0.5 }] });
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-col-2", "y_axis": broken_y }));
    assert_bad_input(&mut s, "graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g-col-1", "g-col-2"] }));

    // CB-990 & CB-991: manual_limits on broken axis (/manual_limits) & unknown mode in formatSelectedPoints (/mode).
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-col-1", "y_axis": broken_y }));
    assert_bad_ptr_named(
        &mut s,
        "cb990_broken_manual_limits",
        "graph.linkAxes",
        json!({ "axis": "y", "sheet_ids": ["g-col-1", "g-col-2"], "manual_limits": [0.0, 30.0] }),
        "/manual_limits",
    );
    assert_bad_ptr_named(
        &mut s,
        "cb991_unknown_mode",
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g-col-1", "mode": "delete", "points": [{ "series_index": 0, "point_index": 0 }], "color": "#FF0000" }),
        "/mode",
    );

    // 2. Dismiss/restore advisories & direct label offset undo/redo + validation.
    let mut sa = Session::new();
    run_wire_as_typed(
        &mut sa,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-xy", "title": "XY", "kind": "xy", "cols": 2, "rows": 4 })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "d-xy", "title": "XY Graph" })),
        ],
    );
    assert!(ok_cmd(&mut sa, "graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "advisory_angle_encoding" })).mutated);
    assert_eq!(gs(&sa, "g-xy").spec.dismissed_advisories, vec!["advisory_angle_encoding"]);
    assert!(!ok_cmd(&mut sa, "graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "advisory_angle_encoding" })).mutated);
    ok_cmd(&mut sa, "graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "advisory_overplotting" }));
    assert_eq!(gs(&sa, "g-xy").spec.dismissed_advisories.len(), 2);
    assert!(ok_cmd(&mut sa, "graph.restoreAdvisories", json!({ "sheet_id": "g-xy", "code": "advisory_angle_encoding" })).mutated);
    assert_eq!(gs(&sa, "g-xy").spec.dismissed_advisories, vec!["advisory_overplotting"]);
    assert!(
        ok_cmd(&mut sa, "graph.restoreAdvisories", json!({ "sheet_id": "g-xy" })).mutated && gs(&sa, "g-xy").spec.dismissed_advisories.is_empty()
    );
    undo(&mut sa);
    assert_eq!(gs(&sa, "g-xy").spec.dismissed_advisories, vec!["advisory_overplotting"]);

    assert!(ok_cmd(&mut sa, "graph.setDirectLabelOffset", json!({ "sheet_id": "g-xy", "series_index": 0, "offset_pt": [12.5, -6.0] })).mutated);
    assert_eq!(gs(&sa, "g-xy").spec.series[0].direct_label_offset_pt, Some((12.5, -6.0)));
    undo(&mut sa);
    assert_eq!(gs(&sa, "g-xy").spec.series[0].direct_label_offset_pt, None);
    redo(&mut sa);
    assert_eq!(gs(&sa, "g-xy").spec.series[0].direct_label_offset_pt, Some((12.5, -6.0)));
    assert!(ok_cmd(&mut sa, "graph.setDirectLabelOffset", json!({ "sheet_id": "g-xy", "series_index": 0, "offset_pt": null })).mutated);
    assert_eq!(gs(&sa, "g-xy").spec.series[0].direct_label_offset_pt, None);
    assert!(sa.execute("graph.setDirectLabelOffset", json!({ "sheet_id": "g-xy", "series_index": 99, "offset_pt": [1.0, 2.0] })).is_err());
    assert!(sa.execute("graph.dismissAdvisory", json!({ "sheet_id": "g-xy", "code": "   " })).is_err());
}

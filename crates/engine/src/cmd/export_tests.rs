use curvebook_doc::{
    Cell, DataSheet, ErrorCode, GraphKind, GraphSheet, LayoutSheet, LayoutSpec, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use serde_json::json;

use crate::cmd::{CommandGroup, Effects};

use super::*;
use crate::Session;

fn doc_with_graph_and_layout() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Export Test").unwrap();
    let mut table = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    table.x_cells[0][0] = Cell::number(1.0);
    table.x_cells[1][0] = Cell::number(2.0);
    table.data_sets[0].cells[0][0] = Cell::number(10.0);
    table.data_sets[0].cells[1][0] = Cell::number(20.0);
    let ds = DataSheet::new("d1", "Data", TableArchetype::Xy(table)).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data("g1", &ds).unwrap();
    graph.spec.kind = GraphKind::Xy;
    graph.initialized = true;
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(graph).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("l1", "Layout", LayoutSpec::default()).unwrap()).unwrap();
    doc
}

#[test]
fn registry_contains_all_export_commands_with_effects() {
    assert_eq!(specs().len(), 12);
    for spec in specs() {
        assert_eq!(spec.group, CommandGroup::Export);
        assert!(spec.effects.contains(Effects::WRITES_FILESYSTEM));
        assert!(spec.effects.contains(Effects::IDEMPOTENT));
        assert!(!spec.effects.contains(Effects::MUTATES_DOCUMENT));
        assert!(!spec.summary.is_empty());
        assert!(!spec.beginner.is_empty());
    }
}

#[test]
fn export_commands_handle_float_dpi_and_atomic_file_writes() {
    let mut session = Session::from_document(doc_with_graph_and_layout());
    let out_dir = std::env::temp_dir().join(format!("cb_exp_test_{}", std::process::id()));
    let svg_path = out_dir.join("nested").join("fig.svg");
    let png_res = session
        .execute("export.png", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 300.0 }))
        .expect("whole float dpi must parse cleanly");
    assert_eq!(png_res.payload["dpi"], json!(300));

    let svg_res = session
        .execute("graph.exportSvg", json!({ "sheet_id": "g1", "path": svg_path.to_string_lossy() }))
        .expect("atomic SVG export must create parent dirs and write");
    assert_eq!(svg_res.command_id, "graph.exportSvg");
    assert!(svg_path.exists());
    let _ = std::fs::remove_dir_all(&out_dir);

    let err = session.execute("export.png", json!({ "sheet_id": "g1", "dpi": 0 })).expect_err("zero dpi must fail");
    assert_eq!(err.code, ErrorCode::BadInput);
    let limit = session
        .execute("export.tiff", json!({ "sheet_id": "g1", "width_px": 16_384, "height_px": 16_384 }))
        .expect_err("over-budget raster must fail");
    assert_eq!(limit.code, ErrorCode::ResourceLimit);
    let emf_wrong = session.execute("layout.exportEmf", json!({ "sheet_id": "g1" })).expect_err("wrong sheet kind");
    assert_eq!(emf_wrong.code, ErrorCode::NotFound);
}

#[test]
fn export_jpg_and_grayscale_raster_flags_produce_valid_outputs() {
    let mut session = Session::from_document(doc_with_graph_and_layout());
    let jpg_res = session
        .execute("export.jpg", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 150, "quality": 85 }))
        .expect("export.jpg must succeed");
    assert_eq!(jpg_res.command_id, "export.jpg");
    assert_eq!(jpg_res.payload["quality"], json!(85));
    assert!(jpg_res.payload["byte_len"].as_u64().unwrap_or(0) > 0);

    let jpg_gray = session
        .execute("export.jpg", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 150, "grayscale": true }))
        .expect("grayscale export.jpg must succeed");
    assert!(jpg_gray.payload["byte_len"].as_u64().unwrap_or(0) > 0);

    let png_gray = session
        .execute("export.png", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 150, "grayscale": true }))
        .expect("grayscale export.png must succeed");
    assert!(png_gray.payload["byte_len"].as_u64().unwrap_or(0) > 0);

    let tiff_gray = session
        .execute("export.tiff", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 150, "grayscale": true }))
        .expect("grayscale export.tiff must succeed");
    assert!(tiff_gray.payload["byte_len"].as_u64().unwrap_or(0) > 0);

    let bad_q = session.execute("export.jpg", json!({ "sheet_id": "g1", "quality": 0 }));
    assert!(bad_q.is_err(), "quality=0 must be rejected");
}

#[test]
fn empty_session_disables_export_commands() {
    let empty = Session::new();
    for spec in specs() {
        assert!(!(spec.enabled)(&empty), "{} should be disabled when doc has no figures", spec.id);
    }
    let populated = Session::from_document(doc_with_graph_and_layout());
    for spec in specs() {
        assert!((spec.enabled)(&populated), "{} should be enabled when graph & layout exist", spec.id);
    }
    let mut s = Session::from_document(doc_with_graph_and_layout());
    let bad = s.execute("export.pdf", json!({ "color_space": "lab" })).expect_err("invalid pdf color space");
    assert_eq!(bad.code, ErrorCode::BadInput);
    assert!(SheetId::try_new("g1").is_ok());
}

fn parse_png_ihdr_and_phys(bytes: &[u8]) -> (u32, u32, Option<(u32, u32, u8)>) {
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "PNG signature missing");
    let mut pos = 8_usize;
    let mut width = 0_u32;
    let mut height = 0_u32;
    let mut phys = None;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let tag = &bytes[pos + 4..pos + 8];
        let data = &bytes[pos + 8..pos + 8 + len];
        if tag == b"IHDR" && data.len() >= 8 {
            width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        } else if tag == b"pHYs" && data.len() == 9 {
            let x = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            let y = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            phys = Some((x, y, data[8]));
        }
        pos += 12 + len;
    }
    (width, height, phys)
}

fn parse_tiff_dimensions_and_dpi(bytes: &[u8]) -> (u32, u32, (u32, u32), (u32, u32), u16) {
    assert!(bytes.starts_with(b"II\x2a\x00"), "little-endian TIFF header missing");
    let u16_le = |off: usize| u16::from_le_bytes([bytes[off], bytes[off + 1]]);
    let u32_le = |off: usize| u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
    let ifd = u32_le(4) as usize;
    let count = u16_le(ifd) as usize;
    let mut width = 0_u32;
    let mut height = 0_u32;
    let mut x_res = (0_u32, 0_u32);
    let mut y_res = (0_u32, 0_u32);
    let mut res_unit = 0_u16;
    for idx in 0..count {
        let entry = ifd + 2 + idx * 12;
        let tag = u16_le(entry);
        let field_type = u16_le(entry + 2);
        let val_or_off = u32_le(entry + 8);
        match tag {
            256 => width = val_or_off,
            257 => height = val_or_off,
            282 if field_type == 5 => {
                let off = val_or_off as usize;
                x_res = (u32_le(off), u32_le(off + 4));
            }
            283 if field_type == 5 => {
                let off = val_or_off as usize;
                y_res = (u32_le(off), u32_le(off + 4));
            }
            296 => res_unit = u16_le(entry + 8),
            _ => {}
        }
    }
    (width, height, x_res, y_res, res_unit)
}

#[test]
fn dpi_raster_export_preserves_aspect_ratio_and_enforces_limits() {
    let mut doc = doc_with_graph_and_layout();
    let wide_spec =
        LayoutSpec { width: 2000.0, height: 60.0, unit: curvebook_doc::PhysicalUnit::Points, grid_template: None, ..LayoutSpec::default() };
    doc.add_layout_sheet(LayoutSheet::new("l_wide", "Wide Banner", wide_spec).unwrap()).unwrap();
    let sq_spec =
        LayoutSpec { width: 1000.0, height: 1000.0, unit: curvebook_doc::PhysicalUnit::Points, grid_template: None, ..LayoutSpec::default() };
    doc.add_layout_sheet(LayoutSheet::new("l_sq", "Large Square", sq_spec).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    let png_res = session
        .execute("export.png", json!({ "sheet_id": "l_wide", "dpi": 360 }))
        .expect("wide 360 DPI layout fits MAX_RASTER_DIM_PX and MAX_RASTER_PIXELS");
    assert_eq!(png_res.payload["width_px"], json!(10_000));
    assert_eq!(png_res.payload["height_px"], json!(300));
    assert_eq!(png_res.payload["dpi"], json!(360));
    let png_bytes = crate::cmd::helpers::decode_base64(png_res.payload["base64"].as_str().expect("base64 string")).expect("decode png base64");
    let (pw, ph, phys) = parse_png_ihdr_and_phys(&png_bytes);
    assert_eq!((pw, ph), (10_000, 300));
    let expected_ppm = (360.0_f64 / 0.0254).round() as u32;
    assert_eq!(phys, Some((expected_ppm, expected_ppm, 1)));

    let graph_png = session.execute("graph.exportPng", json!({ "sheet_id": "g1", "dpi": 360 })).expect("graph.exportPng honors uniform DPI scaling");
    assert_eq!(graph_png.payload["dpi"], json!(360));
    let graph_png_bytes =
        crate::cmd::helpers::decode_base64(graph_png.payload["base64"].as_str().expect("base64 string")).expect("decode graph png base64");
    let (gw, gh, g_phys) = parse_png_ihdr_and_phys(&graph_png_bytes);
    assert_eq!(gw, graph_png.payload["width_px"].as_u64().expect("width_px") as u32);
    assert_eq!(gh, graph_png.payload["height_px"].as_u64().expect("height_px") as u32);
    assert_eq!(g_phys, Some((expected_ppm, expected_ppm, 1)));

    let tiff_res = session
        .execute("export.tiff", json!({ "sheet_id": "l_wide", "dpi": 360 }))
        .expect("wide 360 DPI TIFF fits MAX_RASTER_DIM_PX and MAX_RASTER_PIXELS");
    assert_eq!(tiff_res.payload["width_px"], json!(10_000));
    assert_eq!(tiff_res.payload["height_px"], json!(300));
    assert_eq!(tiff_res.payload["dpi"], json!(360));
    let tiff_bytes = crate::cmd::helpers::decode_base64(tiff_res.payload["base64"].as_str().expect("base64 string")).expect("decode tiff base64");
    let (tw, th, xr, yr, ru) = parse_tiff_dimensions_and_dpi(&tiff_bytes);
    assert_eq!((tw, th), (10_000, 300));
    assert_eq!((xr, yr, ru), ((360, 1), (360, 1), 2));

    // 720 DPI on 2000x60 pt asks for 20,000x600 (> MAX_RASTER_DIM_PX = 16,384): must fail cleanly.
    let err_png_dim =
        session.execute("export.png", json!({ "sheet_id": "l_wide", "dpi": 720 })).expect_err("oversized DPI width must return ResourceLimit");
    assert_eq!(err_png_dim.code, ErrorCode::ResourceLimit);
    let err_tiff_dim =
        session.execute("export.tiff", json!({ "sheet_id": "l_wide", "dpi": 720 })).expect_err("oversized TIFF DPI width must return ResourceLimit");
    assert_eq!(err_tiff_dim.code, ErrorCode::ResourceLimit);

    // 600 DPI on 1000x1000 pt asks for 8333x8333 = 69,438,889 px (> MAX_RASTER_PIXELS): must fail cleanly.
    let err_png_pixels =
        session.execute("export.png", json!({ "sheet_id": "l_sq", "dpi": 600 })).expect_err("over-pixel-budget PNG DPI must return ResourceLimit");
    assert_eq!(err_png_pixels.code, ErrorCode::ResourceLimit);
    let err_tiff_pixels =
        session.execute("export.tiff", json!({ "sheet_id": "l_sq", "dpi": 600 })).expect_err("over-pixel-budget TIFF DPI must return ResourceLimit");
    assert_eq!(err_tiff_pixels.code, ErrorCode::ResourceLimit);

    let err_graph_dpi = session
        .execute("graph.exportPng", json!({ "sheet_id": "g1", "dpi": 5000 }))
        .expect_err("graph.exportPng oversized DPI must return ResourceLimit");
    assert_eq!(err_graph_dpi.code, ErrorCode::ResourceLimit);
}

fn tiff_first_pixel_rgba(tiff_bytes: &[u8]) -> [u8; 4] {
    let ifd_off = u32::from_le_bytes(tiff_bytes[4..8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(tiff_bytes[ifd_off..ifd_off + 2].try_into().unwrap()) as usize;
    let mut strip_off = 0usize;
    let mut samples_per_pixel = 4u16;
    for i in 0..count {
        let e = ifd_off + 2 + i * 12;
        let tag = u16::from_le_bytes(tiff_bytes[e..e + 2].try_into().unwrap());
        let val_count = u32::from_le_bytes(tiff_bytes[e + 4..e + 8].try_into().unwrap());
        let val_or_off = u32::from_le_bytes(tiff_bytes[e + 8..e + 12].try_into().unwrap()) as usize;
        if tag == 273 {
            strip_off =
                if val_count <= 1 { val_or_off } else { u32::from_le_bytes(tiff_bytes[val_or_off..val_or_off + 4].try_into().unwrap()) as usize };
        } else if tag == 277 {
            samples_per_pixel = u16::from_le_bytes(tiff_bytes[e + 8..e + 10].try_into().unwrap());
        }
    }
    if samples_per_pixel == 3 {
        [tiff_bytes[strip_off], tiff_bytes[strip_off + 1], tiff_bytes[strip_off + 2], 255]
    } else {
        [tiff_bytes[strip_off], tiff_bytes[strip_off + 1], tiff_bytes[strip_off + 2], tiff_bytes[strip_off + 3]]
    }
}

#[test]
fn transparent_bg_command_flag_works_for_png_tiff_and_svg() {
    let doc = doc_with_graph_and_layout();
    let mut session = Session::from_document(doc);

    // SVG: default (opaque) includes white paper fill; transparent_bg=true omits full-canvas background rect.
    let svg_opaque = session.execute("graph.exportSvg", json!({ "sheet_id": "g1" })).expect("opaque svg");
    let svg_opaque_str = svg_opaque.payload["svg"].as_str().expect("opaque svg str");
    let svg_trans = session.execute("graph.exportSvg", json!({ "sheet_id": "g1", "transparent_bg": true })).expect("transparent svg");
    let svg_trans_str = svg_trans.payload["svg"].as_str().expect("transparent svg str");
    assert!(svg_opaque_str.contains("d=\"M0 0 H252 V180 H0 Z\" fill=\"#FFFFFF\""), "opaque SVG must include white paper fill: {svg_opaque_str}");
    assert!(
        !svg_trans_str.contains("d=\"M0 0 H252 V180 H0 Z\" fill=\"#FFFFFF\""),
        "transparent SVG must omit full-canvas white paper fill: {svg_trans_str}"
    );

    // TIFF (uncompressed): corner pixel alpha == 255 when opaque, alpha == 0 when transparent_bg=true.
    let tiff_opaque = session
        .execute("export.tiff", json!({ "sheet_id": "g1", "width_px": 180, "height_px": 130, "dpi": 72, "compression": "none" }))
        .expect("opaque tiff");
    let tiff_opaque_bytes = crate::cmd::helpers::decode_base64(tiff_opaque.payload["base64"].as_str().expect("base64")).expect("decode opaque tiff");
    assert_eq!(tiff_first_pixel_rgba(&tiff_opaque_bytes)[3], 255, "opaque TIFF corner alpha must be 255");

    let tiff_trans = session
        .execute(
            "export.tiff",
            json!({ "sheet_id": "g1", "width_px": 180, "height_px": 130, "dpi": 72, "compression": "none", "transparent_bg": true }),
        )
        .expect("transparent tiff");
    let tiff_trans_bytes =
        crate::cmd::helpers::decode_base64(tiff_trans.payload["base64"].as_str().expect("base64")).expect("decode transparent tiff");
    assert_eq!(tiff_first_pixel_rgba(&tiff_trans_bytes), [0, 0, 0, 0], "transparent TIFF corner pixel must have alpha=0");

    // PNG: opaque vs transparent_bg=true differ in encoded payload and both have valid PNG headers.
    let png_opaque = session
        .execute("graph.exportPng", json!({ "sheet_id": "g1", "width_px": 180, "height_px": 130, "dpi": 72, "transparent_bg": false }))
        .expect("opaque png");
    let png_trans = session
        .execute("graph.exportPng", json!({ "sheet_id": "g1", "width_px": 180, "height_px": 130, "dpi": 72, "transparent_bg": true }))
        .expect("transparent png");
    let png_opaque_bytes = crate::cmd::helpers::decode_base64(png_opaque.payload["base64"].as_str().expect("base64")).expect("decode opaque png");
    let png_trans_bytes = crate::cmd::helpers::decode_base64(png_trans.payload["base64"].as_str().expect("base64")).expect("decode trans png");
    assert!(png_opaque_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(png_trans_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_ne!(png_opaque_bytes, png_trans_bytes, "transparent_bg=true PNG must differ from opaque PNG");
}

#[test]
fn parse_tiff_compression_delegates_and_rewrites_pointer() {
    assert_eq!(parse_tiff_compression(None).expect("default"), ("deflate", TiffCompression::Deflate));
    assert_eq!(parse_tiff_compression(Some("none")).expect("none"), ("none", TiffCompression::None));
    assert_eq!(parse_tiff_compression(Some(" DEFLATE ")).expect("deflate"), ("deflate", TiffCompression::Deflate));
    assert_eq!(parse_tiff_compression(Some("Lzw")).expect("lzw"), ("lzw", TiffCompression::Lzw));

    let err = parse_tiff_compression(Some("zip")).expect_err("unsupported codec");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/compression"));
    assert_eq!(err.details.as_ref().and_then(|d| d.get("compression")).and_then(Value::as_str), Some("zip"));
}

#[test]
fn cropped_and_target_width_exports_keep_uniform_scale_and_pdf_png_parity() {
    let doc = doc_with_graph_and_layout();
    let target_w_pt = 89.0 * 72.0 / 25.4; // 89 mm
    let dpi = 300_u16;
    let width_px = ((89.0 / 25.4) * f64::from(dpi)).round() as u32;
    let typography = curvebook_text::ExportTypography::global_default();

    // 1. Crop-first then uniform-scale scene matches PDF and PNG target dimensions identically.
    let opts = crate::services::ExportSceneOptions { crop_to_content: true, crop_margin_pt: Some(4.0), target_width_pt: Some(target_w_pt) };
    let uncropped = crate::services::compile_visual_scene_for_export_with_options(
        &doc,
        &SheetId::new("g1"),
        typography,
        &crate::services::ExportSceneOptions { crop_to_content: true, crop_margin_pt: Some(4.0), target_width_pt: None },
    )
    .expect("cropped unscaled");
    let scaled = crate::services::compile_visual_scene_for_export_with_options(&doc, &SheetId::new("g1"), typography, &opts).expect("cropped scaled");
    let s_expected = target_w_pt / uncropped.width_pt;
    assert!((scaled.width_pt - target_w_pt).abs() < 1e-6);
    assert!((scaled.height_pt / uncropped.height_pt - s_expected).abs() < 1e-6, "uniform aspect ratio must be preserved");
    let (u_text, s_text) = (
        uncropped.primitives.iter().find_map(|p| match p {
            curvebook_chart::ScenePrimitive::Text(t) => Some(t),
            _ => None,
        }),
        scaled.primitives.iter().find_map(|p| match p {
            curvebook_chart::ScenePrimitive::Text(t) => Some(t),
            _ => None,
        }),
    );
    if let (Some(ut), Some(st)) = (u_text, s_text) {
        assert!((st.font_size_pt / ut.font_size_pt - s_expected).abs() < 1e-6, "relative text size must scale uniformly");
        assert!((st.anchor_pt.x / scaled.width_pt - ut.anchor_pt.x / uncropped.width_pt).abs() < 1e-6);
        assert!((st.anchor_pt.y / scaled.height_pt - ut.anchor_pt.y / uncropped.height_pt).abs() < 1e-6);
    }

    // 2. Cropped PNG with omitted height_px preserves aspect ratio matching PDF at 89 mm.
    let mut session = Session::from_document(doc);
    let pdf_res = session
        .execute("graph.exportPdf", json!({ "sheet_id": "g1", "crop_to_content": true, "crop_margin_pt": 4.0, "target_width_pt": target_w_pt }))
        .expect("cropped pdf");
    let png_res = session
        .execute("graph.exportPng", json!({ "sheet_id": "g1", "width_px": width_px, "dpi": dpi, "crop_to_content": true, "crop_margin_pt": 4.0 }))
        .expect("cropped png without height_px");
    let pw = png_res.payload["width_px"].as_u64().expect("png width") as f64;
    let ph = png_res.payload["height_px"].as_u64().expect("png height") as f64;
    let pdf_w = pdf_res.payload["width_pt"].as_f64().expect("pdf width");
    let pdf_h = pdf_res.payload["height_pt"].as_f64().expect("pdf height");
    assert!(((pw / ph) - (pdf_w / pdf_h)).abs() < 0.01, "PNG aspect {} vs PDF aspect {}", pw / ph, pdf_w / pdf_h);
}

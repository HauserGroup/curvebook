#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Graph creation, presets, styling, annotations, embedded images, point overrides, brackets, and layout command tests.

mod image_commands {
    use crate::common::{
        TempWorkspace, assert_bad_input, assert_err_code, decode_base64, encode_base64, err_cmd, gs, ls, ok_cmd, run_cmds, session_with, xy_sheet,
    };
    use curvebook_doc::{ErrorCode, GraphAnnotation, LayoutItem, SheetId};
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_pdf::{PdfColorSpace, PdfExportOptions, render_pdf};
    use curvebook_render::{RenderTargetSpec, render_scene};
    use curvebook_svg::{SvgExportOptions, render_svg, validate_svg_structure};
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
    use serde_json::json;
    use std::fs;
    use std::io::Cursor;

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

    fn seed_session_with_graphs_and_layout() -> Session {
        let mut s = session_with("Images", vec![xy_sheet("xy-1", "XY", "X", &[1.0, 2.0, 3.0], &[("Y", &[10.0, 25.0, 40.0])])]);
        run_cmds(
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

    #[test]
    fn five_image_commands_sources_dedup_aspect_crop_border_zorder_and_undo() {
        let mut s = seed_session_with_graphs_and_layout();
        let dir = TempWorkspace::new("cmds");
        let png_b64 = encode_base64(&encode_quadrant_png(80, 60));
        let jpg_path = dir.workdir.join("blot.jpg");
        fs::write(&jpg_path, encode_rgb_jpeg(64, 48)).unwrap();
        let tif_b64 = encode_base64(&encode_rgba_tiff(32, 32));

        // 1. graph.insertImage from base64 (alpha PNG, 80x60) & file path (JPEG)
        let r1 = ok_cmd(
            &mut s,
            "graph.insertImage",
            json!({ "sheet_id": "g-1", "bytes_base64": png_b64, "bounds_pt": [20.0, 20.0, 80.0, 60.0], "border": { "width_pt": 1.5, "color": "#112233", "dash": "dashed" } }),
        );
        let asset_png_id = r1.payload["asset_id"].as_str().unwrap().to_owned();
        assert_eq!(r1.payload["media_type"], "image/png");
        assert_eq!(r1.payload["pixel_size"], json!([80, 60]));
        assert_eq!(s.document().image_assets.len(), 1);

        let r2 = ok_cmd(
            &mut s,
            "graph.insertImage",
            json!({ "sheet_id": "g-1", "path": jpg_path.to_string_lossy(), "bounds_pt": [120.0, 25.0, 64.0, 48.0] }),
        );
        assert_eq!(r2.payload["media_type"], "image/jpeg");
        assert_eq!(s.document().image_assets.len(), 2);

        // 2. graph.updateImage with lock_aspect_ratio=true then false, crop, rotation, and border:null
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
            panic!("expected EmbeddedImage");
        };
        assert!(!*lock_aspect_ratio && (bounds_pt.width - 100.0).abs() < 1e-9 && (bounds_pt.height - 30.0).abs() < 1e-9);
        assert!((*rotation_deg - 22.5).abs() < 1e-9 && (crop.left_pt - 4.0).abs() < 1e-9 && (crop.bottom_pt - 4.0).abs() < 1e-9 && border.is_none());

        // 3. layout.insertImage reusing asset_id deduplicates; edit.pasteImage onto both Graph & Layout
        let l1 = ok_cmd(
            &mut s,
            "layout.insertImage",
            json!({ "sheet_id": "lay-1", "panel_id": "img-reused", "asset_id": asset_png_id, "bounds_pt": [15.0, 160.0, 60.0, 45.0], "badge_override": "B" }),
        );
        assert_eq!(l1.payload["panel_id"], "img-reused");
        assert_eq!(s.document().image_assets.len(), 2);

        let p_g =
            ok_cmd(&mut s, "edit.pasteImage", json!({ "target_sheet_id": "g-1", "bytes_base64": tif_b64, "bounds_pt": [30.0, 90.0, 32.0, 32.0] }));
        assert_eq!(p_g.payload["media_type"], "image/tiff");
        assert_eq!(s.document().image_assets.len(), 3);

        let p_l = ok_cmd(
            &mut s,
            "edit.pasteImage",
            json!({ "target_sheet_id": "lay-1", "panel_id": "img-pasted", "asset_id": asset_png_id, "bounds_pt": [90.0, 160.0, 40.0, 30.0], "badge_override": "C" }),
        );
        assert_eq!(p_l.payload["panel_id"], "img-pasted");

        // 4. layout.updateImage & z-order via layout.reorderPanel + undo/redo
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
        ok_cmd(&mut s, "edit.undo", json!({}));
        assert_eq!(ls(&s, "lay-1").spec.items[2].id(), "img-pasted");
        ok_cmd(&mut s, "edit.redo", json!({}));
        assert_eq!(ls(&s, "lay-1").spec.items[0].id(), "img-pasted");
    }

    #[test]
    fn image_commands_reject_urls_svg_unknown_fields_and_workdir_escapes() {
        let ws = TempWorkspace::new("policy");
        let png_bytes = encode_quadrant_png(16, 12);
        let (inside_png, inside_svg, outside_png) =
            (ws.workdir.join("sub").join("ok.png"), ws.workdir.join("bad.svg"), ws.outside.join("secret.png"));
        fs::create_dir_all(inside_png.parent().unwrap()).unwrap();
        fs::write(&inside_png, &png_bytes).unwrap();
        fs::write(&inside_svg, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();
        fs::write(&outside_png, &png_bytes).unwrap();

        let mut s = seed_session_with_graphs_and_layout().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        let mut s_plain = seed_session_with_graphs_and_layout();

        for cmd in ["graph.insertImage", "layout.insertImage", "edit.pasteImage"] {
            let (key, target) = if cmd == "edit.pasteImage" {
                ("target_sheet_id", "g-1")
            } else if cmd == "layout.insertImage" {
                ("sheet_id", "lay-1")
            } else {
                ("sheet_id", "g-1")
            };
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

        // Reject SVG/XML via base64 and local file path
        let err_b64 = assert_bad_input(
            &mut s,
            "graph.insertImage",
            json!({ "sheet_id": "g-1", "bytes_base64": encode_base64(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>") }),
        );
        assert!(err_b64.to_string().to_ascii_lowercase().contains("permissive-only"));
        let err_path = assert_bad_input(&mut s, "layout.insertImage", json!({ "sheet_id": "lay-1", "path": "bad.svg" }));
        assert!(err_path.to_string().to_ascii_lowercase().contains("permissive-only"));

        // Reject unknown fields, mutually exclusive sources, and collapsed crop
        let _ =
            assert_bad_input(&mut s, "graph.insertImage", json!({ "sheet_id": "g-1", "bytes_base64": encode_base64(&png_bytes), "extra_bogus": 1 }));
        let _ = assert_bad_input(
            &mut s,
            "edit.pasteImage",
            json!({ "target_sheet_id": "lay-1", "path": "sub/ok.png", "bytes_base64": encode_base64(&png_bytes) }),
        );
        ok_cmd(&mut s, "graph.insertImage", json!({ "sheet_id": "g-1", "path": "sub/ok.png", "bounds_pt": [10.0, 10.0, 20.0, 15.0] }));
        let _ = assert_bad_input(
            &mut s,
            "graph.updateImage",
            json!({ "sheet_id": "g-1", "annotation_index": 0, "crop": { "left_pt": 12.0, "right_pt": 10.0 } }),
        );

        // Reject --workdir escapes (relative .., absolute outside, and Unix symlink escape)
        let mut escapes = vec![String::from("../outside/secret.png"), outside_png.to_string_lossy().into_owned()];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_png, ws.workdir.join("link_escape.png")).unwrap();
            escapes.push(String::from("link_escape.png"));
        }
        for esc in &escapes {
            for (cmd, key, target) in
                [("graph.insertImage", "sheet_id", "g-1"), ("layout.insertImage", "sheet_id", "lay-1"), ("edit.pasteImage", "target_sheet_id", "g-1")]
            {
                let _ = assert_err_code(&mut s, cmd, json!({ (key): target, "path": esc }), ErrorCode::PathEscape);
            }
        }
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

    #[test]
    fn embedded_images_render_deterministically_across_rgba_svg_pdf_and_emf() {
        let mut s = seed_session_with_graphs_and_layout();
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

        // 1. RGBA repeatability + alpha blending + crop/rotation pixel diffs
        let p1 = decode_base64(
            ok_cmd(&mut s, "export.png", json!({ "sheet_id": "g-1", "width_px": 300, "height_px": 220, "dpi": 72 })).payload["base64"]
                .as_str()
                .unwrap(),
        );
        let p2 = decode_base64(
            ok_cmd(&mut s, "export.png", json!({ "sheet_id": "g-1", "width_px": 300, "height_px": 220, "dpi": 72 })).payload["base64"]
                .as_str()
                .unwrap(),
        );
        assert_eq!(p1, p2);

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

        // 2. SVG determinism & structure
        for target in ["g-1", "lay-1"] {
            let s1 = ok_cmd(&mut s, "export.svg", json!({ "sheet_id": target }));
            let s2 = ok_cmd(&mut s, "export.svg", json!({ "sheet_id": target }));
            let svg_txt = s1.payload["svg"].as_str().unwrap();
            assert_eq!(svg_txt, s2.payload["svg"].as_str().unwrap());
            validate_svg_structure(svg_txt).unwrap();
            assert!(svg_txt.contains("<image ") && svg_txt.contains("data:image/png;base64,") && svg_txt.contains("rotate("));
        }
        let scene_lay = s.render_sheet_scene(&SheetId::new("lay-1")).unwrap();
        assert!(render_svg(&scene_lay, &SvgExportOptions::default()).unwrap().contains("<clipPath"));

        // 3. PDF export across RGB/Gray/CMYK
        for target in ["g-1", "lay-1"] {
            let b1 = decode_base64(ok_cmd(&mut s, "export.pdf", json!({ "sheet_id": target })).payload["base64"].as_str().unwrap());
            let b2 = decode_base64(ok_cmd(&mut s, "export.pdf", json!({ "sheet_id": target })).payload["base64"].as_str().unwrap());
            assert_eq!(b1, b2);
            let text = String::from_utf8_lossy(&b1);
            assert!(
                text.starts_with("%PDF-1.7\n")
                    && text.contains("/XObject")
                    && text.contains("/Subtype /Image")
                    && text.contains("/SMask")
                    && text.contains("/FlateDecode")
            );
        }
        for (cs, marker) in [(PdfColorSpace::Grayscale, "/DeviceGray"), (PdfColorSpace::Cmyk, "/DeviceCMYK")] {
            let opts = PdfExportOptions { color_space: cs, ..PdfExportOptions::default() };
            let b1 = render_pdf(&scene_lay, &opts).unwrap();
            assert_eq!(b1, render_pdf(&scene_lay, &opts).unwrap());
            assert!(String::from_utf8_lossy(&b1).contains(marker));
        }

        // 4. EMF export (`graph.exportEmf`, `layout.exportEmf`) + EMR_STRETCHDIBITS (`81`)
        for (cmd_id, sheet_id) in [("graph.exportEmf", "g-1"), ("layout.exportEmf", "lay-1")] {
            let e1 = decode_base64(ok_cmd(&mut s, cmd_id, json!({ "sheet_id": sheet_id })).payload["base64"].as_str().unwrap());
            let e2 = decode_base64(ok_cmd(&mut s, cmd_id, json!({ "sheet_id": sheet_id })).payload["base64"].as_str().unwrap());
            assert_eq!(e1, e2);
            assert!(e1.len() >= 88 && &e1[40..44] == b" EMF" && find_emf_record(&e1, 81));
        }
    }
}

mod batch_graph_and_layout_commands {
    use crate::common::{assert_err_code, col_sheet, gs, ls, ok_cmd, run_cmds, session_with};
    use curvebook_chart::{ScenePrimitive, compile_graph, compile_layout};
    use curvebook_doc::{
        CartesianOrientation, ErrorBarMetric, ErrorCode, GraphicalDataObject, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapRowLabelMode,
        LayoutItem, MAX_SHEETS_PER_PROJECT, ProjectDocument, ReplicateLineMode, SheetId, SurvivalDisplayMetric, TickDirection, TickLabelFormat,
    };
    use curvebook_engine::Session;
    use curvebook_pdf::{PdfExportOptions, render_pdf};
    use curvebook_render::{RenderTargetSpec, encode_png, render_scene};
    use curvebook_svg::{SvgExportOptions, render_svg, validate_svg_structure};
    use serde_json::json;

    fn seed_column_doc() -> ProjectDocument {
        session_with(
            "R13 Phase A",
            vec![col_sheet(
                "d-col",
                "Groups",
                &[("A", &[10.0, 12.0, 11.0, 13.0]), ("B", &[24.0, 26.0, 25.0, 27.0]), ("C", &[40.0, 44.0, 42.0, 46.0])],
            )],
        )
        .document()
        .clone()
    }

    fn fill_to_cap(doc: &mut ProjectDocument, leave_slots: usize) {
        let needed = MAX_SHEETS_PER_PROJECT - doc.total_sheet_count() - leave_slots;
        for i in 0..needed {
            doc.add_data_sheet(col_sheet(&format!("fill-{i}"), "Fill", &[("A", &[])])).unwrap();
        }
    }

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
            assert_eq!(g.spec.series.len(), 1);
            assert_eq!(g.spec.series[0].data_set_index, idx);
            assert_eq!(g.spec.y_axis.title, "Normalized Signal");
        }

        assert_eq!(session.document().graph_sheets.len(), 3);
        ok_cmd(&mut session, "edit.undo", json!({}));
        assert_eq!(session.document().graph_sheets.len(), 0);
        ok_cmd(&mut session, "edit.redo", json!({}));
        assert_eq!(session.document().graph_sheets.len(), 3);

        // Upfront MAX_SHEETS_PER_PROJECT check prevents partial insertion.
        let mut capped_doc = seed_column_doc();
        fill_to_cap(&mut capped_doc, 2);
        let mut capped_sess = Session::from_document(capped_doc);
        let before = capped_sess.document().total_sheet_count();
        let _ = assert_err_code(
            &mut capped_sess,
            "graph.create",
            json!({ "data_sheet_id": "d-col", "one_per_data_set": true }),
            ErrorCode::ResourceLimit,
        );
        assert_eq!(capped_sess.document().total_sheet_count(), before);
    }

    #[test]
    fn graph_apply_style_from_batch_skips_donor_atomic_and_single_undo() {
        let mut session = Session::from_document(seed_column_doc());
        run_cmds(
            &mut session,
            &[
                ("graph.create", json!({ "sheet_id": "g-donor", "data_sheet_id": "d-col", "kind": "column" })),
                ("graph.create", json!({ "sheet_id": "g-t1", "data_sheet_id": "d-col", "kind": "column" })),
                ("graph.create", json!({ "sheet_id": "g-t2", "data_sheet_id": "d-col", "kind": "column" })),
                ("graph.setSpec", json!({ "sheet_id": "g-donor", "paper_fill": "#F2F4F8" })),
                ("graph.setAxes", json!({ "sheet_id": "g-donor", "axis": "y", "tick_direction": "inside", "show_tick_labels": false })),
            ],
        );

        let _ = assert_err_code(
            &mut session,
            "graph.applyStyleFrom",
            json!({ "donor_sheet_id": "g-donor", "target_sheet_ids": ["g-t1", "missing-target"] }),
            ErrorCode::NotFound,
        );
        assert!(gs(&session, "g-t1").spec.y_axis.show_tick_labels);

        let out =
            ok_cmd(&mut session, "graph.applyStyleFrom", json!({ "donor_sheet_id": "g-donor", "target_sheet_ids": ["g-donor", "g-t1", "g-t2"] }));
        assert_eq!(out.payload["skipped_sheet_ids"], json!(["g-donor"]));
        assert_eq!(out.payload["applied_sheet_ids"], json!(["g-t1", "g-t2"]));
        assert!(!gs(&session, "g-t1").spec.y_axis.show_tick_labels && !gs(&session, "g-t2").spec.y_axis.show_tick_labels);

        ok_cmd(&mut session, "edit.undo", json!({}));
        assert!(gs(&session, "g-t1").spec.y_axis.show_tick_labels && gs(&session, "g-t2").spec.y_axis.show_tick_labels);
    }

    #[test]
    fn graph_set_spec_axes_and_series_cover_all_r13_fields() {
        let mut session = Session::from_document(seed_column_doc());
        run_cmds(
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
        assert_eq!(g_xy.spec.paper_fill, None);
        assert_eq!(g_xy.spec.orientation, CartesianOrientation::Horizontal);
        assert!(!g_xy.spec.forest_show_pooled_diamond);
        assert_eq!(g_xy.spec.heatmap_labels.row_labels, HeatmapRowLabelMode::RowNumbers);
        assert_eq!(g_xy.spec.heatmap_labels.column_labels, HeatmapColumnLabelMode::ColumnLetters);
        assert_eq!(g_xy.spec.heatmap_labels.column_angle, HeatmapColumnLabelAngle::Vertical90);
        assert_eq!(g_xy.spec.x_axis.tick_direction, TickDirection::Both);
        assert!(!g_xy.spec.x_axis.show_tick_labels);
        assert_eq!(g_xy.spec.x_axis.tick_format, TickLabelFormat::AbsoluteDecimal);
        for s in &g_xy.spec.series {
            assert!((s.offset.x_data - 0.25).abs() < 1e-9 && (s.offset.x_pt - 6.0).abs() < 1e-9 && (s.offset.y_pt + 4.0).abs() < 1e-9);
            assert_eq!(s.bar_width_override_pt, Some(16.0));
            assert!(!s.show_raw_data);
            if let GraphicalDataObject::ScatterAndLine { replicate_lines, line, .. } = s.gdo {
                assert_eq!(replicate_lines, ReplicateLineMode::IndividualReplicateTrajectories);
                assert_eq!(line.unwrap().color.a, 128);
            }
        }

        let GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, .. } = gs(&session, "g-surv").spec.series[0].gdo else {
            panic!("expected KaplanMeierStep GDO");
        };
        assert_eq!(display_metric, SurvivalDisplayMetric::PercentCumulativeEvent);
        assert!(!staircase);
        assert_eq!(error_display, Some(ErrorBarMetric::Sem));
    }

    #[test]
    fn transform_run_create_graph_reactive_undo_and_atomic_cap() {
        let mut session = Session::from_document(seed_column_doc());
        let out = ok_cmd(
            &mut session,
            "transform.run",
            json!({ "sheet_id": "res-norm", "source_sheet_id": "d-col", "kind": "normalize", "create_graph": true, "graph_sheet_id": "g-norm" }),
        );
        assert_eq!(out.payload["graph_sheet_id"], "g-norm");
        let g = gs(&session, "g-norm");
        assert_eq!(g.spec.primary_source_sheet_id.as_str(), "res-norm");
        assert!(compile_graph(g, session.document()).is_ok());

        ok_cmd(&mut session, "edit.undo", json!({}));
        assert!(
            session.document().result_sheet(&SheetId::new("res-norm")).is_none() && session.document().graph_sheet(&SheetId::new("g-norm")).is_none()
        );
        ok_cmd(&mut session, "edit.redo", json!({}));
        assert!(session.document().graph_sheet(&SheetId::new("g-norm")).is_some());

        let mut capped_doc = seed_column_doc();
        fill_to_cap(&mut capped_doc, 1);
        let mut capped = Session::from_document(capped_doc);
        let before = capped.document().total_sheet_count();
        let _ = assert_err_code(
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
        run_cmds(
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
            let png = encode_png(&render_scene(scene, RenderTargetSpec { width_px: 360, height_px: 220, dpi: 96 }).expect("rgba")).expect("png");
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            let svg = render_svg(scene, &SvgExportOptions::default()).expect("svg");
            validate_svg_structure(&svg).expect("valid svg");
            assert!(svg.contains("<text"));
            assert!(render_pdf(scene, &PdfExportOptions::default()).expect("pdf").starts_with(b"%PDF-1.7"));
        }

        let svg_before = render_svg(&g_scene, &SvgExportOptions::default()).unwrap();
        ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d-col", "edits": [{ "row": 0, "col": 2, "value": 999.0 }] }));
        let svg_after = render_svg(&compile_graph(gs(&session, "g-col"), session.document()).unwrap(), &SvgExportOptions::default()).unwrap();
        assert_ne!(svg_before, svg_after);

        run_cmds(&mut session, &[("edit.undo", json!({})), ("edit.undo", json!({}))]);
        assert!(ls(&session, "lay-tbl").spec.items.is_empty());
        ok_cmd(&mut session, "edit.redo", json!({}));
        assert_eq!(ls(&session, "lay-tbl").spec.items.len(), 1);
    }

    #[test]
    fn layout_equalize_scaling_and_reorder_panel_with_undo_redo() {
        let mut session = Session::from_document(seed_column_doc());
        run_cmds(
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
            let sub0 = compile_graph(gs(&session, "g-1"), session.document()).unwrap();
            let sub1 = compile_graph(gs(&session, "g-2"), session.document()).unwrap();
            let [LayoutItem::LiveGraph { bounds_pt: b0, scale_percent: sp0, .. }, LayoutItem::LiveGraph { bounds_pt: b1, scale_percent: sp1, .. }, _] =
                &ls(&session, "lay-eq").spec.items[..]
            else {
                panic!("expected 3 layout items");
            };
            let eff0 = (b0.width / sub0.width_pt).min(b0.height / sub0.height_pt) * (sp0 / 100.0);
            let eff1 = (b1.width / sub1.width_pt).min(b1.height / sub1.height_pt) * (sp1 / 100.0);
            assert!((sub0.plot_rect_pt.width * eff0 - sub1.plot_rect_pt.width * eff1).abs() <= 0.25);
        }

        let callout_pos =
            |s: &Session| ls(s, "lay-eq").spec.items.iter().position(|it| matches!(it, LayoutItem::TextCallout { id, .. } if id == "p3-callout"));

        ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "send_to_back" }));
        let idx_back = compile_layout(ls(&session, "lay-eq"), session.document())
            .unwrap()
            .primitives
            .iter()
            .position(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "FrontLabel"))
            .unwrap();
        ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_index": 0, "action": "bring_to_front" }));
        let idx_front = compile_layout(ls(&session, "lay-eq"), session.document())
            .unwrap()
            .primitives
            .iter()
            .position(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "FrontLabel"))
            .unwrap();
        assert!(idx_front > idx_back);

        ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "send_backward" }));
        assert_eq!(callout_pos(&session), Some(1));
        ok_cmd(&mut session, "layout.reorderPanel", json!({ "sheet_id": "lay-eq", "panel_id": "p3-callout", "action": "bring_forward" }));
        assert_eq!(callout_pos(&session), Some(2));
        ok_cmd(&mut session, "edit.undo", json!({}));
        assert_eq!(callout_pos(&session), Some(1));
        ok_cmd(&mut session, "edit.redo", json!({}));
        assert_eq!(callout_pos(&session), Some(2));
    }
}

mod sheet_delete_graph_pruning {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, CompactLetterDisplaySpec, EquationDisplayMode, ErrorCode, GraphAnnotation,
        GraphSheet, GraphSpec, NonlinearFitSpec, OneWayAnovaSpec, PairwiseBracketSpec, PairwiseDisplayMode, ProjectDocument, RectPt,
        RegressionOverlaySpec, ResultSheet, SheetId,
    };
    use curvebook_engine::{Session, dag};

    use crate::common::{assert_err_code, col_sheet, gs, ok_cmd, xy_sheet};
    use serde_json::json;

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
                AnalysisSpec::new("res-fit", "d-xy", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("straight_line"))).unwrap(),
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
}

mod graph_clone_cycle_guards {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, ErrorCode, GraphSheet, InfoSheet, LayoutItem, LayoutSheet, LayoutSpec,
        ProjectDocument, RectPt, ResultSheet, SheetId, TableArchetype,
    };
    use curvebook_engine::Session;
    use serde_json::{Value, json};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    type TestResult = Result<(), String>;

    fn run_with_small_stack<F>(name: &str, f: F) -> TestResult
    where
        F: FnOnce() -> TestResult + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .stack_size(512 * 1024)
            .spawn(move || {
                let res = f();
                let _ = tx.send(res);
            })
            .map_err(|err| format!("spawn thread `{name}`: {err}"))?;

        let outcome = rx.recv_timeout(Duration::from_secs(10)).map_err(|err| format!("timed out or channel closed waiting for `{name}`: {err}"))?;
        handle.join().map_err(|_| format!("thread `{name}` panicked"))?;
        outcome
    }

    fn make_col_sheet(id: &str) -> Result<DataSheet, String> {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?;
        DataSheet::new(id, id, TableArchetype::Column(col)).map_err(|e| e.to_string())
    }

    #[test]
    fn r1_s07_10_duplicate_family_and_clone_pipeline_terminate_on_self_and_mutual_graph_cycles() -> TestResult {
        // 1. Self-referential GraphSheet via graph.setSpec (`g -> g`).
        run_with_small_stack("s07-10-self-graph", || {
            let mut base = Session::new();
            base.execute("sheet.createData", json!({ "sheet_id": "d", "graph_sheet_id": "g" })).map_err(|e| e.to_string())?;
            let mut doc = base.document().clone();
            doc.graph_sheets[0].spec.primary_source_sheet_id = "g".into();
            let mut session = Session::from_document(doc);

            let err_dup = session
                .execute("sheet.duplicateFamily", json!({ "sheet_id": "g" }))
                .err()
                .ok_or_else(|| String::from("expected duplicateFamily on self-referential graph to fail"))?;
            if err_dup.code != ErrorCode::CycleDetected {
                return Err(format!("expected CycleDetected for self-graph duplicateFamily, got {:?}", err_dup.code));
            }

            let err_clone = session
                .execute("sheet.clonePipeline", json!({ "sheet_id": "g" }))
                .err()
                .ok_or_else(|| String::from("expected clonePipeline on self-referential graph to fail"))?;
            if err_clone.code != ErrorCode::CycleDetected {
                return Err(format!("expected CycleDetected for self-graph clonePipeline, got {:?}", err_clone.code));
            }
            Ok(())
        })?;

        // 2. Mutual 2-hop graph cycle (`g1 -> g2 -> g1`).
        run_with_small_stack("s07-10-mutual-graphs", || {
            let mut doc = ProjectDocument::new("Mutual Graphs").map_err(|e| e.to_string())?;
            let ds = make_col_sheet("d1")?;
            let mut g1 = GraphSheet::new_uninitialized_for_data("g1", &ds).map_err(|e| e.to_string())?;
            let mut g2 = GraphSheet::new_uninitialized_for_data("g2", &ds).map_err(|e| e.to_string())?;
            g1.spec.primary_source_sheet_id = SheetId::new("g2");
            g2.spec.primary_source_sheet_id = SheetId::new("g1");
            doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
            doc.add_graph_sheet(g1).map_err(|e| e.to_string())?;
            doc.add_graph_sheet(g2).map_err(|e| e.to_string())?;

            let mut session = Session::from_document(doc);
            let err = session
                .execute("sheet.duplicateFamily", json!({ "sheet_id": "g1" }))
                .err()
                .ok_or_else(|| String::from("expected mutual graph cycle to fail"))?;
            if err.code != ErrorCode::CycleDetected {
                return Err(format!("expected CycleDetected for mutual graphs, got {:?}", err.code));
            }
            Ok(())
        })?;

        Ok(())
    }

    #[test]
    fn r1_s07_10_duplicate_family_terminates_on_layout_and_mixed_cycles_while_allowing_valid_fallback() -> TestResult {
        // 1. Cross-section cycle (`l1 -> l2 -> l1` and `l1 -> g1 -> l1`) and result->graph->result cycle.
        run_with_small_stack("s07-10-layout-and-mixed", || {
            let mut doc = ProjectDocument::new("Layout Cycle").map_err(|e| e.to_string())?;
            let ds = make_col_sheet("d1")?;
            let mut g1 = GraphSheet::new_uninitialized_for_data("g1", &ds).map_err(|e| e.to_string())?;
            g1.spec.primary_source_sheet_id = SheetId::new("l1");
            let l1 = LayoutSheet::new(
                "l1",
                "L1",
                LayoutSpec {
                    items: vec![LayoutItem::LiveGraph {
                        id: String::from("p1"),
                        graph_sheet_id: SheetId::new("g1"),
                        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 100.0),
                        scale_percent: 100.0,
                        badge_override: None,
                    }],
                    ..LayoutSpec::default()
                },
            )
            .map_err(|e| e.to_string())?;

            let mut l2 = LayoutSheet::new("l2", "L2", LayoutSpec::default()).map_err(|e| e.to_string())?;
            l2.spec.items.push(LayoutItem::LiveTable {
                id: String::from("t2"),
                source_sheet_id: SheetId::new("l3"),
                tab_id: None,
                bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
                selected_rows: None,
                selected_cols: None,
                style: curvebook_doc::EmbeddedTableStyle::default(),
            });
            let l3 = LayoutSheet::new(
                "l3",
                "L3",
                LayoutSpec {
                    items: vec![LayoutItem::LiveTable {
                        id: String::from("t3"),
                        source_sheet_id: SheetId::new("l2"),
                        tab_id: None,
                        bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
                        selected_rows: None,
                        selected_cols: None,
                        style: curvebook_doc::EmbeddedTableStyle::default(),
                    }],
                    ..LayoutSpec::default()
                },
            )
            .map_err(|e| e.to_string())?;

            let mut r1 =
                ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(Default::default())).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            r1.analysis.source_sheet_id = Some(SheetId::new("g_res"));
            let mut g_res = GraphSheet::new_uninitialized_for_data("g_res", &ds).map_err(|e| e.to_string())?;
            g_res.spec.primary_source_sheet_id = SheetId::new("r1");

            doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
            doc.add_graph_sheet(g1).map_err(|e| e.to_string())?;
            doc.add_graph_sheet(g_res).map_err(|e| e.to_string())?;
            doc.add_layout_sheet(l1).map_err(|e| e.to_string())?;
            doc.add_layout_sheet(l2).map_err(|e| e.to_string())?;
            doc.add_layout_sheet(l3).map_err(|e| e.to_string())?;
            doc.add_result_sheet(r1).map_err(|e| e.to_string())?;

            let mut session = Session::from_document(doc);
            for sheet_id in ["l1", "l2", "r1"] {
                let err = session
                    .execute("sheet.duplicateFamily", json!({ "sheet_id": sheet_id }))
                    .err()
                    .ok_or_else(|| format!("expected cycle error when duplicating `{sheet_id}`"))?;
                if err.code != ErrorCode::CycleDetected {
                    return Err(format!("expected CycleDetected for `{sheet_id}`, got {:?}", err.code));
                }
            }
            Ok(())
        })?;

        // 2. Layout whose first item cannot resolve (`InfoSheet` with no owning data sheet),
        // followed by a valid data-backed item, recovers cleanly via item 1.
        run_with_small_stack("s07-10-layout-fallback", || {
            let mut doc = ProjectDocument::new("Layout Fallback").map_err(|e| e.to_string())?;
            let ds = make_col_sheet("d1")?;
            let orphan_info = InfoSheet::new_preseeded("info_orphan", "Orphan Info").map_err(|e| e.to_string())?;
            let l_mixed = LayoutSheet::new(
                "l_mixed",
                "Mixed Layout",
                LayoutSpec {
                    items: vec![
                        LayoutItem::LiveTable {
                            id: String::from("bad"),
                            source_sheet_id: SheetId::new("info_orphan"),
                            tab_id: None,
                            bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
                            selected_rows: None,
                            selected_cols: None,
                            style: curvebook_doc::EmbeddedTableStyle::default(),
                        },
                        LayoutItem::LiveTable {
                            id: String::from("good"),
                            source_sheet_id: SheetId::new("d1"),
                            tab_id: None,
                            bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
                            selected_rows: None,
                            selected_cols: None,
                            style: curvebook_doc::EmbeddedTableStyle::default(),
                        },
                    ],
                    ..LayoutSpec::default()
                },
            )
            .map_err(|e| e.to_string())?;

            doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
            doc.add_info_sheet(orphan_info).map_err(|e| e.to_string())?;
            doc.add_layout_sheet(l_mixed).map_err(|e| e.to_string())?;

            let mut session = Session::from_document(doc);
            let outcome = session.execute("sheet.duplicateFamily", json!({ "sheet_id": "l_mixed", "prefix": "copy" })).map_err(|e| e.to_string())?;
            if outcome.payload.get("source_sheet_id").and_then(Value::as_str) != Some("d1") {
                return Err(format!("expected source_sheet_id `d1`, got {}", outcome.payload));
            }
            Ok(())
        })
    }
}

mod graph_layout_refs_and_titles {
    use crate::common::{TempDir, assert_err_cases, assert_err_code, ds, err_cmd, gs, ok_cmd, run_cmds, save_and_reopen};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DataSheet, DescriptiveSpec, GraphSheet, ProjectDocument, ResultSheet, SheetId, SubcolumnMode, TableArchetype,
        XyTable,
    };
    use curvebook_engine::{ErrorCode, Session, dag};
    use serde_json::json;

    #[test]
    fn r1_s07_04_graph_and_layout_reject_self_refs_wrong_sections_and_cycles() -> Result<(), String> {
        let dir = TempDir::try_new("s4a-eng")?;
        let mut session = Session::new();
        run_cmds(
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
                (
                    "graph.setSeries",
                    json!({ "sheet_id": "g", "series": [{ "source_sheet_id": "g", "data_set_index": 0 }] }),
                    ErrorCode::CycleDetected,
                ),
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

        // Multi-hop cycle detection in dag::topological_order & dag::recalculate_project.
        let mut cycle_doc = ProjectDocument::new("Cycle").map_err(|e| e.to_string())?;
        cycle_doc
            .add_data_sheet(
                DataSheet::new("d", "D", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).map_err(|e| e.to_string())?))
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        let mut g = GraphSheet::new_uninitialized_for_data("g", &cycle_doc.data_sheets[0]).map_err(|e| e.to_string())?;
        g.spec.primary_source_sheet_id = SheetId::new("res-cycle");
        cycle_doc.add_graph_sheet(g).map_err(|e| e.to_string())?;
        cycle_doc
            .add_result_sheet(
                ResultSheet::new(
                    AnalysisSpec::new("res-cycle", "g", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        assert_eq!(dag::topological_order(&cycle_doc).unwrap_err().code, ErrorCode::CycleDetected);
        assert_eq!(dag::recalculate_project(&mut cycle_doc).unwrap_err().code, ErrorCode::CycleDetected);
        Ok(())
    }

    #[test]
    fn r1_s07_09_title_validation_enforced_across_all_sheets_tables_graphs_and_layouts() -> Result<(), String> {
        let dir = TempDir::try_new("s4a-eng")?;
        let (over_ascii, over_utf8, border_4095) = ("T".repeat(4097), "é".repeat(2049), "B".repeat(4095));

        let mut session = Session::new();
        run_cmds(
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
            assert_err_code(&mut session, "sheet.rename", json!({ "sheet_id": sid, "title": over_ascii }), ErrorCode::ResourceLimit);
            assert_err_code(&mut session, "sheet.rename", json!({ "sheet_id": sid, "title": over_utf8 }), ErrorCode::ResourceLimit);
        }

        assert_err_cases(
            &mut session,
            &[
                ("table.setGroupTitles", json!({ "sheet_id": "d-xy", "titles": ["GoodFirstCol", over_ascii] }), ErrorCode::ResourceLimit),
                ("table.setTitles", json!({ "sheet_id": "d-xy", "col": 0, "title": over_utf8 }), ErrorCode::ResourceLimit),
                ("table.setGroupTitles", json!({ "sheet_id": "d-xy", "x_title": over_ascii }), ErrorCode::ResourceLimit),
                ("table.setGroupTitles", json!({ "sheet_id": "d-grp", "row_factor_title": over_ascii }), ErrorCode::ResourceLimit),
                ("table.setGroupTitles", json!({ "sheet_id": "d-grp", "column_factor_title": over_utf8 }), ErrorCode::ResourceLimit),
                (
                    "table.setSubcolumnTitles",
                    json!({ "sheet_id": "d-nest", "col": 0, "titles": ["FirstSubOk", over_ascii] }),
                    ErrorCode::ResourceLimit,
                ),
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
                (
                    "sheet.createData",
                    json!({ "sheet_id": "d-4095-info", "title": border_4095, "kind": "column", "auto_info": true }),
                    ErrorCode::ResourceLimit,
                ),
            ],
        );
        assert!(matches!(&ds(&session, "d-xy").archetype, TableArchetype::Xy(xy) if xy.data_sets[0].title != "GoodFirstCol"));
        assert!(matches!(&ds(&session, "d-nest").archetype, TableArchetype::Nested(nt) if nt.groups[0].subcolumn_titles[0] != "FirstSubOk"));
        assert!(
            session.document().graph_sheet(&SheetId::new("g-bad")).is_none()
                && session.document().data_sheet(&SheetId::new("d-csv-bad-hdr")).is_none()
                && session.document().data_sheet(&SheetId::new("d-4095-info")).is_none()
        );

        for (sid, copy_id) in [("d-xy", "d-copy"), ("i-1", "i-copy"), ("r-1", "r-copy"), ("g-1", "g-copy"), ("l-1", "l-copy")] {
            assert_err_code(
                &mut session,
                "sheet.duplicate",
                json!({ "sheet_id": sid, "new_sheet_id": copy_id, "title": over_ascii }),
                ErrorCode::ResourceLimit,
            );
            ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": sid, "title": border_4095 }));
            assert_err_code(&mut session, "sheet.duplicate", json!({ "sheet_id": sid, "new_sheet_id": copy_id }), ErrorCode::ResourceLimit);
            assert!(session.document().sheet_section(&SheetId::new(copy_id)).is_none());
        }
        let count_before = session.document().total_sheet_count();
        assert_err_code(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "d-xy", "new_sheet_id": "d-fam" }), ErrorCode::ResourceLimit);
        assert_eq!(session.document().total_sheet_count(), count_before);
        let _ = save_and_reopen(&mut session, &dir.child("titles.curvebook"));
        Ok(())
    }
}

mod model_equation_annotation {
    use curvebook_chart::{ChartScene, ScenePrimitive, compile_graph};
    use curvebook_doc::{EquationDisplayMode, FigureCanvasPreset, GraphAnnotation, RectPt, SheetId};
    use curvebook_engine::dag::recalculate_project;

    use crate::common::{assert_err_code, gs, ok_cmd as exec_ok, run_cmds, session_with, xy_sheet};
    use curvebook_engine::{ErrorCode, Session};
    use curvebook_format::{FormatError, detect_dependency_cycles};
    use serde_json::json;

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

    #[test]
    fn graph_add_annotation_model_equation_resize_clone_and_live_recalc() {
        let mut session = session_with(
            "Model Equation Workflow",
            vec![xy_sheet("xy-1", "Calibration", "X", &[0.0, 1.0, 2.0, 3.0, 4.0], &[("Linear Series", &[1.0, 3.0, 5.0, 7.0, 9.0])])],
        );
        run_cmds(
            &mut session,
            &[
                ("fit.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "xy-1", "kind": "linear" })),
                ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy" })),
            ],
        );
        let _ = assert_err_code(
            &mut session,
            "graph.addAnnotation",
            json!({ "sheet_id": "g-xy", "kind": "equation", "result_sheet_id": "missing-res" }),
            ErrorCode::NotFound,
        );

        run_cmds(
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

        exec_ok(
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
        exec_ok(
            &mut session,
            "graph.applyCanvasPreset",
            json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }),
        );
        let size_after = eq_box(&session);
        assert!(
            size_after.0.width < size_before.0.width
                && FigureCanvasPreset::SingleColumn88mm.dimensions_pt().width > 0.0
                && size_after.1 < size_before.1
        );

        let cloned = exec_ok(&mut session, "sheet.clonePipeline", json!({ "sheet_id": "xy-1", "prefix": "clone", "clear_data": false }));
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
}

mod graph_kind_and_presets {
    use crate::common::{assert_bad_input, gs, mv_sheet, ok_cmd, session_with};
    use curvebook_doc::{Cell, DataSheet, DiagnosticPlotKind, GraphKind, GraphicalDataObject, GroupedArrangement};
    use curvebook_engine::Session;
    use serde_json::json;

    fn make_mv_sheet(id: &str) -> DataSheet {
        mv_sheet(
            id,
            "MV Calc",
            &[],
            &[
                ("A", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]),
                ("B", None, &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::number(40.0)]),
                ("C", None, &[]),
            ],
        )
    }

    fn seed_r16_20_preset_session() -> Session {
        let mut session = Session::new();
        for (id, title, arch, cols, rows, reps) in [
            ("xy-1", "XY", "xy", 2, 4, Some(2)),
            ("grp-1", "Grouped", "grouped", 2, 3, Some(3)),
            ("col-1", "Column", "column", 2, 5, None),
            ("surv-1", "Survival", "survival", 2, 4, None),
        ] {
            let mut params = json!({ "sheet_id": id, "title": title, "kind": arch, "cols": cols, "rows": rows });
            if let Some(r) = reps {
                params["replicates"] = json!(r);
            }
            ok_cmd(&mut session, "sheet.createData", params);
        }
        session
    }

    #[test]
    fn graph_set_kind_honors_option_id_and_preserves_kind_compat() {
        let mut session = session_with("Graph OptionId", vec![make_mv_sheet("mv-1")]);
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
        let _ = assert_bad_input(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "option_id": "diag.residual" }));
    }

    #[test]
    fn r16_20_graph_presets_unified_create_initialize_and_set_kind() {
        let mut session = seed_r16_20_preset_session();
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-create-violin", "data_sheet_id": "col-1", "option_id": "col.violin" }));
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-init-violin", "data_sheet_id": "col-1", "initialized": false }));
        ok_cmd(&mut session, "graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "col.violin" }));
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-set-violin", "data_sheet_id": "col-1", "kind": "column" }));
        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-set-violin", "kind": "column", "option_id": "col.violin" }));

        assert_eq!(gs(&session, "g-create-violin").spec, gs(&session, "g-init-violin").spec);
        assert_eq!(gs(&session, "g-create-violin").spec, gs(&session, "g-set-violin").spec);
        assert!(matches!(gs(&session, "g-create-violin").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }));
        assert!(gs(&session, "g-create-violin").spec.series[0].y_error_bars.is_none());

        let graphs_before = session.document().graph_sheets.len();
        let undo_before = session.undo_depth();
        let _ = assert_bad_input(&mut session, "graph.create", json!({ "sheet_id": "g-bad", "data_sheet_id": "col-1", "option_id": "parts.waffle" }));
        let _ = assert_bad_input(&mut session, "graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "parts.waffle" }));
        assert_eq!(session.document().graph_sheets.len(), graphs_before);
        assert_eq!(session.undo_depth(), undo_before);
    }

    #[test]
    fn r16_20_graph_set_kind_atomic_undo_across_families() {
        use curvebook_doc::{ErrorBarMetric, HistogramDisplayStyle, SummaryMeasure, SurvivalDisplayMetric};

        let mut session = seed_r16_20_preset_session();
        for (gid, src, kind) in [
            ("g-xy", "xy-1", "xy"),
            ("g-grp", "grp-1", "grouped"),
            ("g-hist", "col-1", "column"),
            ("g-diag", "grp-1", "grouped"),
            ("g-surv", "surv-1", "survival"),
        ] {
            ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind }));
        }

        let assert_single_undo = |sess: &mut Session, gid: &str, params: serde_json::Value, verify: &dyn Fn(&curvebook_doc::GraphSpec)| {
            let orig = gs(sess, gid).spec.clone();
            let undo_before = sess.undo_depth();
            ok_cmd(sess, "graph.setKind", params);
            assert_eq!(sess.undo_depth(), undo_before + 1);
            verify(&gs(sess, gid).spec);
            ok_cmd(sess, "edit.undo", json!({}));
            assert_eq!(gs(sess, gid).spec, orig);
        };

        assert_single_undo(
            &mut session,
            "g-xy",
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem" }),
            &|spec| {
                assert!(matches!(spec.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: None, .. }));
                assert_eq!(spec.series[0].y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::Sem));
            },
        );
        assert_single_undo(
            &mut session,
            "g-xy",
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter_line", "error_bar_metric": "none" }),
            &|spec| {
                assert!(matches!(spec.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: Some(_), .. }));
                assert!(spec.series[0].y_error_bars.is_none());
            },
        );
        assert_single_undo(
            &mut session,
            "g-grp",
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.interleaved",
                "summary_measure": "median",
                "error_bar_metric": "ci95"
            }),
            &|spec| {
                assert_eq!(spec.grouped_arrangement, GroupedArrangement::Interleaved);
                assert!(matches!(spec.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::Median, .. }));
                assert_eq!(spec.series[0].y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
            },
        );
        assert_single_undo(
            &mut session,
            "g-grp",
            json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "summary_measure": "geometric_mean" }),
            &|spec| {
                assert_eq!(spec.grouped_arrangement, GroupedArrangement::Stacked);
                assert!(matches!(spec.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::GeometricMean, .. }));
                assert!(spec.series.iter().all(|s| s.y_error_bars.is_none()));
            },
        );
        assert_single_undo(&mut session, "g-hist", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }), &|spec| {
            assert_eq!(spec.kind, GraphKind::Histogram);
            assert_eq!(spec.histogram.display_style, HistogramDisplayStyle::XyCurve);
            assert!(spec.histogram.cumulative);
            assert!(spec.series.iter().all(|s| s.y_error_bars.is_none()));
        });
        assert_single_undo(
            &mut session,
            "g-hist",
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "histogram_display_style": "step_outline", "histogram_cumulative": true }),
            &|spec| {
                assert_eq!(spec.histogram.display_style, HistogramDisplayStyle::StepOutline);
                assert!(spec.histogram.cumulative);
            },
        );
        assert_single_undo(&mut session, "g-diag", json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest" }), &|spec| {
            assert_eq!(spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot));
            assert!(spec.series.iter().all(|s| s.y_error_bars.is_none()));
        });
        assert_single_undo(
            &mut session,
            "g-surv",
            json!({
                "sheet_id": "g-surv",
                "kind": "survival",
                "option_id": "survival.km",
                "survival_metric": "percent_cumulative_event",
                "survival_staircase": false,
                "survival_error_display": "sem"
            }),
            &|spec| {
                assert!(matches!(
                    spec.series[0].gdo,
                    GraphicalDataObject::KaplanMeierStep {
                        display_metric: SurvivalDisplayMetric::PercentCumulativeEvent,
                        staircase: false,
                        error_display: Some(ErrorBarMetric::Sem),
                        show_greenwood_ci: false,
                        ..
                    }
                ));
            },
        );
        assert_single_undo(
            &mut session,
            "g-surv",
            json!({
                "sheet_id": "g-surv",
                "kind": "survival",
                "option_id": "survival.km",
                "survival_error_display": "ci95"
            }),
            &|spec| {
                assert!(matches!(
                    spec.series[0].gdo,
                    GraphicalDataObject::KaplanMeierStep { error_display: Some(ErrorBarMetric::ConfidenceInterval95), show_greenwood_ci: true, .. }
                ));
            },
        );

        // PR110-01: kind-only graph.setKind preserves existing histogram mode and grouped arrangement.
        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }));
        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "reset_series_style": false }));
        assert_eq!(gs(&session, "g-hist").spec.histogram.display_style, HistogramDisplayStyle::XyCurve);
        assert!(gs(&session, "g-hist").spec.histogram.cumulative);

        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked" }));
        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "reset_series_style": false }));
        assert_eq!(gs(&session, "g-grp").spec.grouped_arrangement, GroupedArrangement::Stacked);
    }

    #[test]
    fn r16_20_graph_set_kind_rejects_invalid_or_incompatible_options_without_mutation() {
        let mut session = seed_r16_20_preset_session();
        for (gid, src, kind) in [("g-xy", "xy-1", "xy"), ("g-grp", "grp-1", "grouped"), ("g-hist", "col-1", "column"), ("g-diag", "grp-1", "grouped")]
        {
            ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind }));
        }

        let snaps = [
            ("g-xy", gs(&session, "g-xy").spec.clone()),
            ("g-grp", gs(&session, "g-grp").spec.clone()),
            ("g-hist", gs(&session, "g-hist").spec.clone()),
            ("g-diag", gs(&session, "g-diag").spec.clone()),
        ];
        let undo_snap = session.undo_depth();

        for (params, expected_ptr) in [
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "unknown.preset" }), "/option_id"),
            (json!({ "sheet_id": "g-xy", "kind": "not_a_kind" }), "/kind"),
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "grouped_arrangement": "stacked" }), "/grouped_arrangement"),
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_display_style": "bars" }), "/histogram_display_style"),
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_cumulative": true }), "/histogram_cumulative"),
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "summary_measure": "median" }), "/summary_measure"),
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "survival_metric": "fraction" }), "/survival_metric"),
            (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "bogus" }), "/error_bar_metric"),
            (json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "error_bar_metric": "sd" }), "/error_bar_metric"),
            (
                json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved", "grouped_arrangement": "diagonal" }),
                "/grouped_arrangement",
            ),
            (json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "error_bar_metric": "sem" }), "/error_bar_metric"),
            (json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest", "error_bar_metric": "ci95" }), "/error_bar_metric"),
            // PR110-02: reject series-level overrides when reset_series_style is false.
            (
                json!({ "sheet_id": "g-grp", "kind": "column", "option_id": "col.bar_replicates", "summary_measure": "median", "reset_series_style": false }),
                "/summary_measure",
            ),
            (
                json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem", "reset_series_style": false }),
                "/error_bar_metric",
            ),
            // PR110-03: reject unsupported survival_error_display metrics.
            (
                json!({ "sheet_id": "g-xy", "kind": "survival", "option_id": "survival.km", "survival_error_display": "Range" }),
                "/survival_error_display",
            ),
        ] {
            let err = assert_bad_input(&mut session, "graph.setKind", params.clone());
            assert_eq!(
                err.details.as_ref().and_then(|d| d.get("pointer")).and_then(|v| v.as_str()),
                Some(expected_ptr),
                "expected pointer `{expected_ptr}` for {params}: {err:?}"
            );
        }

        for (gid, before) in snaps {
            assert_eq!(gs(&session, gid).spec, before);
        }
        assert_eq!(session.undo_depth(), undo_snap);
    }
}

mod broken_axis_segments {

    use curvebook_engine::Session;

    use crate::common::{gs, ok_cmd, run_cmds};
    use serde_json::json;

    #[test]
    fn da02_06_broken_axis_segments_do_not_leak_segment_zero() {
        let mut session = Session::new();
        ok_cmd(
            &mut session,
            "sheet.createData",
            json!({ "sheet_id": "xy1", "title": "Data", "kind": "xy", "rows": 3, "cols": 1, "auto_graph": true }),
        );
        let gid = session.document().graph_sheets[0].id.as_str().to_owned();
        run_cmds(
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
        assert_eq!(segs.len(), 2);
        assert_eq!((segs[0].min, segs[0].max, segs[1].min, segs[1].max, segs[1].major_tick_interval), (Some(0.0), Some(5.0), Some(50.0), None, None));
    }
}

mod duplicate_family_and_series_patch {
    use crate::common::{assert_bad_inputs, gs, ls, ok_payload as ok_cmd, run_cmds, session_with, xy_sheet};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellCoord, ConstantValue, ErrorBarMetric, GraphAnnotation, HookSource, InfoSheet, LayoutItem,
        NormalizeAnchor, PowerAnalysisSpec, ProjectDocument, ResultSheet, SheetId, TransformAnalysisSpec,
    };
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn audit_76_duplicate_family_remaps_overlays_cld_hooks_anchors_and_power_info() -> TestResult {
        let mut doc = ProjectDocument::new("Audit 76")?;
        let mut info1 = InfoSheet::new_preseeded("info-1", "Cohort Info")?;
        info1.set_constant("NormAnchor", ConstantValue::Number(200.0), None)?;
        info1.set_constant("Alpha", ConstantValue::Number(0.05), None)?;
        info1.linked_data_sheets.push(SheetId::new("xy-1"));
        doc.add_info_sheet(info1)?;

        let mut d = xy_sheet("xy-1", "Curve", "X", &[1.0, 2.0, 3.0], &[("Y", &[100.0, 200.0, 300.0])]);
        d.info_sheet_id = Some(SheetId::new("info-1"));
        doc.add_data_sheet(d)?;

        let mut norm_spec = AnalysisSpec::new(
            "norm-1",
            "xy-1",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::ColumnMin,
                hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                    info_sheet_id: Some(SheetId::new("info-1")),
                    constant_name: String::from("NormAnchor"),
                }),
                output_percent: true,
                per_data_set: false,
            }),
        )?;
        norm_spec.custom_title = Some(String::from("Norm"));
        doc.add_result_sheet(ResultSheet::new(norm_spec)?)?;

        let mut pow_spec = AnalysisSpec::new(
            "pow-1",
            "xy-1",
            AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                info_sheet_id: Some(SheetId::new("info-1")),
                target_power: Some(0.8),
                ..PowerAnalysisSpec::default()
            }),
        )?;
        pow_spec.custom_title = Some(String::from("Power"));
        doc.add_result_sheet(ResultSheet::new(pow_spec)?)?;

        let mut session = Session::from_document(doc);
        run_cmds(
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

        let cloned = ok_cmd(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "new_sheet_id": "xy-2" }))?;
        let (c_info, c_graph, c_layout) = (
            cloned["info_sheet_id"].as_str().ok_or("info")?,
            cloned["graph_sheet_ids"][0].as_str().ok_or("graph")?,
            cloned["layout_sheet_ids"][0].as_str().ok_or("layout")?,
        );
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": c_info, "name": "NormAnchor", "value": 400.0 }))?;

        let c_norm = session
            .document()
            .result_sheets
            .iter()
            .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&SheetId::new("xy-2")) && matches!(r.analysis.kind, AnalysisKind::Transform(_)))
            .ok_or("cloned norm")?;
        let last_val = c_norm
            .analyzable_data
            .as_ref()
            .and_then(|d| d.archetype.data_cell(CellCoord::new(2, 0, 0)))
            .and_then(Cell::active_number)
            .ok_or("norm val")?;
        assert!((last_val - (200.0 / 300.0 * 100.0)).abs() < 1e-4);

        let c_pow = session
            .document()
            .result_sheets
            .iter()
            .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&SheetId::new("xy-2")) && matches!(r.analysis.kind, AnalysisKind::PowerAnalysis(_)))
            .ok_or("cloned pow")?;
        assert!(matches!(&c_pow.analysis.kind, AnalysisKind::PowerAnalysis(p) if p.info_sheet_id.as_ref().map(SheetId::as_str) == Some(c_info)));

        let c_gs = gs(&session, c_graph);
        let ov_id = &c_gs.spec.series[0].regression_overlay.as_ref().ok_or("ov")?.result_sheet_id;
        let cld_id = &c_gs.spec.compact_letter_display.as_ref().ok_or("cld")?.result_sheet_id;
        assert!(ov_id.as_str() != "fit-1" && cld_id.as_str() != "desc-1" && c_gs.spec.title.contains(c_info));
        assert!(matches!(&c_gs.spec.annotations[0], GraphAnnotation::TextBox { markdown, .. } if markdown.contains(ov_id.as_str())));
        assert!(
            ls(&session, c_layout).spec.items.iter().any(|it| matches!(it, LayoutItem::TextCallout { markdown, .. } if markdown.contains(c_info)))
        );
        Ok(())
    }

    #[test]
    fn audit_122_graph_set_series_patches_in_place_by_default() -> TestResult {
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
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "xy", "kind": "xy" }))?;
        let orig_eb1 = gs(&session, "g").spec.series[1].y_error_bars;

        let res = ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "y_error_bars": { "metric": "Sem" } }] }))?;
        assert_eq!(
            (
                res["series_count"].as_u64(),
                gs(&session, "g").spec.series.len(),
                gs(&session, "g").spec.series[0].y_error_bars.map(|e| e.metric),
                gs(&session, "g").spec.series[1].y_error_bars
            ),
            (Some(4), 4, Some(ErrorBarMetric::Sem), orig_eb1)
        );

        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "series_index": 2, "legend_label": "Target Two" }] }))?;
        assert_eq!(
            (gs(&session, "g").spec.series[2].legend_label.as_deref(), gs(&session, "g").spec.series[0].legend_label.as_deref()),
            (Some("Target Two"), None)
        );
        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "series": [{ "data_set_index": 3, "legend_label": "Target Three" }] }))?;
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

        ok_cmd(
            &mut session,
            "graph.setSeries",
            json!({ "sheet_id": "g", "series": [{ "legend_label": "S0" }, { "legend_label": "S1" }, { "legend_label": "S2" }, { "legend_label": "S3" }] }),
        )?;
        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "bind_to_right_y2": true }))?;
        assert!(gs(&session, "g").spec.series.len() == 4 && gs(&session, "g").spec.series.iter().all(|s| s.bind_to_right_y2));

        let rep = ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g", "mode": "replace", "series": [{ "data_set_index": 0 }] }))?;
        assert_eq!((rep["series_count"].as_u64(), gs(&session, "g").spec.series.len()), (Some(1), 1));
        Ok(())
    }
}

mod clone_downstream_graph_hooks {
    use std::error::Error;

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ConstantValue, DataSheet, GraphAnnotation, GraphSheet, GraphicalDataObject, InfoSheet, LayoutItem, LayoutSheet,
        LayoutSpec, LinearRegressionSpec, ProjectDocument, RectPt, SeriesSpec, SheetId,
    };

    use curvebook_engine::Session;

    use crate::common::{gs, try_cmd as ok_cmd, xy_sheet};
    use serde_json::{Value, json};

    type TestResult = Result<(), Box<dyn Error>>;

    fn build_xy_sheet(id: &str, x_title: &str, y_titles: &[&str]) -> DataSheet {
        let ys: Vec<(&str, Vec<f64>)> = y_titles
            .iter()
            .enumerate()
            .map(|(c, &t)| (t, (0..4).map(|r| (r + 1) as f64 + (c as f64 + 1.0) * 0.5 + (r % 2) as f64 * 0.1).collect()))
            .collect();
        let refs: Vec<(&str, &[f64])> = ys.iter().map(|(t, v)| (*t, v.as_slice())).collect();
        xy_sheet(id, "Method XY", x_title, &[1.0, 2.0, 3.0, 4.0], &refs)
    }

    #[test]
    fn fa_sec11_06_clone_downstream_graphs_covers_annotations_and_inline_hooks() -> TestResult {
        let mut doc = ProjectDocument::new("Graph Hooks Clone")?;
        let mut info1 = InfoSheet::new_preseeded("info-1", "Main Info")?;
        info1.set_constant("Alpha", ConstantValue::Number(0.05), None)?;
        info1.linked_data_sheets.push(SheetId::new("xy-1"));
        doc.add_info_sheet(info1)?;
        let mut xy1 = build_xy_sheet("xy-1", "Dose", &["Response"]);
        xy1.info_sheet_id = Some(SheetId::new("info-1"));
        doc.add_data_sheet(xy1)?;
        doc.add_data_sheet(build_xy_sheet("xy-other", "Other X", &["Other Y"]))?;

        let mut session = Session::from_document(doc);
        ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "spec": AnalysisSpec::new("fit-1", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))? }),
        )?;
        let mut working = session.document().clone();
        let other_ds = working.data_sheet(&SheetId::new("xy-other")).ok_or("xy-other")?.clone();

        let mut add_g = |id: &str, f: fn(&mut GraphSheet)| -> TestResult {
            let mut g = GraphSheet::new_uninitialized_for_data(id, &other_ds)?;
            f(&mut g);
            working.add_graph_sheet(g)?;
            Ok(())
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
        })?;
        add_g("g-eq", |g| {
            g.spec.annotations.push(GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("fit-1"),
                data_set_index: 0,
                mode: Default::default(),
                bounds_pt: RectPt::new(10.0, 10.0, 80.0, 30.0),
                font_size_pt: 10.0,
                bordered: false,
            })
        })?;
        add_g("g-box", |g| {
            g.spec.annotations.push(GraphAnnotation::TextBox {
                bounds_pt: RectPt::new(10.0, 10.0, 80.0, 30.0),
                markdown: String::from("Slope={{result:fit-1:Slope}}"),
                bordered: false,
            })
        })?;
        add_g("g-title", |g| {
            g.spec.title = String::from("Alpha={{info:info-1:Alpha}}");
            g.spec.x_axis.title = String::from("X ({{info:info-1:Alpha}})");
        })?;
        add_g("g-legend", |g| {
            g.spec.series = vec![SeriesSpec {
                source_sheet_id: SheetId::new("xy-other"),
                data_set_index: 0,
                legend_label: Some(String::from("Fit={{result:fit-1:Slope}}")),
                bind_to_right_y2: false,
                gdo: GraphicalDataObject::ScatterAndLine { marker: None, line: None, area_fill: None, replicate_lines: Default::default() },
                y_error_bars: None,
                x_error_bars: None,
                regression_overlay: None,
                offset: Default::default(),
                bar_width_override_pt: None,
                show_raw_data: true,
            }]
        })?;
        add_g("g-unrelated", |g| g.spec.title = String::from("Unrelated {{info:Alpha}}"))?;

        let mut lay_spec = LayoutSpec::default();
        lay_spec.items.push(LayoutItem::LiveGraph {
            id: String::from("panel-1"),
            graph_sheet_id: SheetId::new("g-title"),
            bounds_pt: RectPt::new(0.0, 0.0, 100.0, 100.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        working.add_layout_sheet(LayoutSheet::new("lay-1", "Figure", lay_spec)?)?;

        let mut clone_sess = Session::from_document(working);
        let dup = ok_cmd(&mut clone_sess, "sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "prefix": "dup" }))?;
        let (new_info, new_res) = (dup.payload["info_sheet_id"].as_str().ok_or("info")?, dup.payload["result_sheet_ids"][0].as_str().ok_or("res")?);
        let graph_ids: Vec<&str> = dup.payload["graph_sheet_ids"].as_array().ok_or("graphs")?.iter().filter_map(Value::as_str).collect();
        assert_eq!((graph_ids.len(), dup.payload["layout_sheet_ids"].as_array().ok_or("layouts")?.len()), (5, 1));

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
            ok_cmd(&mut clone_sess, "sheet.clonePipeline", json!({ "sheet_id": "xy-1", "prefix": "pipe" }))?.payload["graph_sheet_ids"]
                .as_array()
                .ok_or("pipe")?
                .len(),
            5
        );
        Ok(())
    }
}

mod graph_patcher_strict_validation {

    use curvebook_doc::{Cell, DataSheet, SubcolumnMode, TableArchetype, XColumnMode, XyTable};
    use std::error::Error;

    use crate::common::{assert_bad_inputs, ok_payload as ok_cmd, run_cmds, session_with};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn Error>>;

    fn seed_xy_sheet(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> Result<DataSheet, Box<dyn Error>> {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows)?;
        let subs = y_sub.subcolumn_count();
        for r in 0..rows {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            for c in 0..data_sets {
                for s in 0..subs {
                    xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
                }
            }
        }
        Ok(DataSheet::new(id, title, TableArchetype::Xy(xy))?)
    }

    #[test]
    fn fa_sec12_05_graph_patchers_reject_omitted_axis_unknown_keys_and_mistyped_values() -> TestResult {
        let mut session = session_with("SEC12-05", vec![seed_xy_sheet("xy1", "XY", 1, SubcolumnMode::Single, 4)?]);
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" }))?;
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
        Ok(())
    }

    #[test]
    fn fa_sec12_06_set_spec_rejects_shorthand_conflict_and_unknown_nested_keys() -> TestResult {
        let mut session = session_with("SEC12-06", vec![seed_xy_sheet("xy1", "XY", 1, SubcolumnMode::Single, 4)?]);
        run_cmds(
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
        )?;
        Ok(())
    }
}

mod override_series_slot_contract {

    use curvebook_chart::compile_graph;

    use crate::common::{col_sheet, gs, ok_cmd, run_cmds, session_with, xy_sheet};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn fa_x2_06_override_series_slot_contract_insert_rows_shift_and_prune() -> TestResult {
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
        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g-xy", "mode": "replace", "series": [base_series[2], base_series[0]] }));
        ok_cmd(
            &mut session,
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g-xy", "points": [{ "series_index": 0, "point_index": 1 }], "hidden": true }),
        );
        assert!(
            session
                .execute(
                    "graph.formatSelectedPoints",
                    json!({ "sheet_id": "g-xy", "points": [{ "series_index": 2, "point_index": 0 }], "hidden": true })
                )
                .is_err()
        );

        let scene_xy = compile_graph(gs(&session, "g-xy"), session.document())?;
        assert!(!scene_xy.plotted_points.iter().any(|p| p.source_cell.col == 2 && p.source_cell.row == 1));
        assert_eq!(scene_xy.plotted_points.iter().filter(|p| p.source_cell.col == 0).count(), 4);

        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g-xy", "mode": "replace", "series": [base_series[0], base_series[2]] }));
        assert_eq!(gs(&session, "g-xy").spec.point_overrides[0].series_index, 1);

        run_cmds(
            &mut session,
            &[
                (
                    "graph.formatSelectedPoints",
                    json!({ "sheet_id": "g-xy", "points": [{ "series_index": 1, "point_index": 0 }], "color": "#ff0000" }),
                ),
                (
                    "table.paste",
                    json!({ "sheet_id": "xy-main", "mode": "insert_rows", "start_row": 1, "start_col": 0, "text": "99\t100\n98\t101\n" }),
                ),
            ],
        );
        let ovs = &gs(&session, "g-xy").spec.point_overrides;
        assert!(
            ovs.iter().any(|o| o.series_index == 1 && o.point_index == 0)
                && ovs.iter().any(|o| o.series_index == 1 && o.point_index == 3 && o.hidden)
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

        run_cmds(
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
        Ok(())
    }
}

mod canvas_style_and_point_overrides {

    use curvebook_doc::{AnnotationShapeKind, BreakOrnament, DataSheet, EquationDisplayMode, FramePreset, GraphAnnotation, RectPt, SheetId};

    use crate::common::{assert_bad_input, assert_bad_inputs, col_sheet, grouped_rep_sheet, gs, ok_cmd, run_cmds, session_with, xy_sheet};
    use curvebook_engine::Session;
    use curvebook_palette::{LineDashStyle, PaletteId, Rgba8};
    use serde_json::json;

    fn seed_two_group_col(id: &str) -> DataSheet {
        col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
    }

    #[test]
    fn r2_s07_08_and_17_canvas_preset_overflow_guard_and_scales_point_overrides() {
        let mut session = session_with("CanvasPreset", vec![seed_two_group_col("col-c")]);
        run_cmds(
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
        run_cmds(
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
        assert_eq!((g1.palette, g1.frame_preset, g1.x_axis.break_ornament), (PaletteId::OkabeIto, FramePreset::PlainBoxed, BreakOrnament::Zigzag));
        assert!(!g1.legend.bordered && g1.legend.visible);
    }

    #[test]
    fn r2_s07_15_graph_create_accepts_result_sheet() {
        let mut session =
            session_with("GraphResult", vec![xy_sheet("xy-src", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[3.5, 6.0, 8.5, 11.0, 13.5])])]);
        run_cmds(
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
        run_cmds(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "col-gv", "sheet_id": "res-gv", "kind": "unpaired_t" })),
                ("graph.create", json!({ "sheet_id": "g-v", "data_sheet_id": "col-gv", "kind": "column" })),
            ],
        );
        assert_bad_inputs(
            &mut session,
            &[
                (
                    "graph.setSpec",
                    json!({ "sheet_id": "g-v", "spec": { "point_overrides": [{ "series_index": 0, "point_index": 0, "size_pt": 0.0 }] } }),
                ),
                (
                    "graph.addAnnotation",
                    json!({
                        "sheet_id": "g-v",
                        "annotation": GraphAnnotation::ModelEquation {
                            result_sheet_id: SheetId::new("res-gv"),
                            data_set_index: 0,
                            mode: EquationDisplayMode::Substituted,
                            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 30.0),
                            font_size_pt: 0.0,
                            bordered: false,
                        }
                    }),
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
        run_cmds(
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
        assert_eq!(g.point_override_with_subcol(0, 1, Some(2)).and_then(|o| o.size_pt), Some(9.0));
        assert!(g.point_override_with_subcol(0, 1, Some(0)).is_none());
    }
}

mod brackets_layout_and_point_overrides {
    use crate::common::{ok_payload as ok_cmd, try_err_cmd as err_cmd};
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, ErrorCode, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    fn seed_three_group_column_session() -> Result<Session, Box<dyn Error>> {
        let mut doc = ProjectDocument::new("RV82")?;
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
        if let [ds0, ds1, ds2] = col.data_sets.as_mut_slice() {
            ds0.title = String::from("Vehicle");
            ds1.title = String::from("Low Dose");
            ds2.title = String::from("High Dose");
            for (r, (v0, v1, v2)) in [(10.0, 20.0, 40.0), (11.0, 21.0, 42.0), (9.5, 19.5, 41.0), (10.5, 20.5, 43.0)].into_iter().enumerate() {
                if let Some(c0) = ds0.cells.get_mut(r).and_then(|row| row.first_mut()) {
                    *c0 = Cell::number(v0);
                }
                if let Some(c1) = ds1.cells.get_mut(r).and_then(|row| row.first_mut()) {
                    *c1 = Cell::number(v1);
                }
                if let Some(c2) = ds2.cells.get_mut(r).and_then(|row| row.first_mut()) {
                    *c2 = Cell::number(v2);
                }
            }
        }
        let ds = DataSheet::new("col-1", "Groups", TableArchetype::Column(col))?;
        doc.add_data_sheet(ds)?;
        let mut session = Session::from_document(doc);
        ok_cmd(
            &mut session,
            "stats.run",
            json!({ "sheet_id": "anova-1", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "tukey" }),
        )?;
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column" }))?;
        Ok(session)
    }

    #[test]
    fn rv82_comparison_brackets_reject_partial_endpoints_and_dedup_upserts() -> TestResult {
        let mut session = seed_three_group_column_session()?;

        // 1. Single endpoint without partner must fail with BadInput (never fall back to add-all).
        let err_a_only =
            err_cmd(&mut session, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "Vehicle" }))?;
        assert_eq!(err_a_only.code, ErrorCode::BadInput);
        let g = session.document().graph_sheet(&SheetId::new("g-col")).ok_or("missing g-col")?;
        assert!(g.spec.comparisons.is_empty());

        let err_b_only = err_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_b": "High Dose" }),
        )?;
        assert_eq!(err_b_only.code, ErrorCode::BadInput);
        let g = session.document().graph_sheet(&SheetId::new("g-col")).ok_or("missing g-col")?;
        assert!(g.spec.comparisons.is_empty());

        // Same group for both ends is rejected.
        let err_same = err_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "group_a": "Vehicle", "group_b": "Vehicle" }),
        )?;
        assert_eq!(err_same.code, ErrorCode::BadInput);

        // 2. Repeated additions for the same pair without `clear_existing: true` upsert in place instead of stacking duplicates.
        let p1 = ok_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({
                "sheet_id": "g-col",
                "result_sheet_id": "anova-1",
                "group_a": "Vehicle",
                "group_b": "High Dose",
                "style": "flat_line",
                "label_mode": "stars"
            }),
        )?;
        assert_eq!(p1["added"], json!(1));
        assert_eq!(p1["updated"], json!(0));
        assert_eq!(p1["total_brackets"], json!(1));

        let p2 = ok_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({
                "sheet_id": "g-col",
                "result_sheet_id": "anova-1",
                "group_a": "High Dose",
                "group_b": "Vehicle",
                "style": "curly",
                "label_mode": "numeric"
            }),
        )?;
        assert_eq!(p2["added"], json!(0));
        assert_eq!(p2["updated"], json!(1));
        assert_eq!(p2["total_brackets"], json!(1));

        // Add-all twice updates existing bracket and adds missing pairs without duplicates.
        let p3 = ok_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "significant_only": false }),
        )?;
        assert_eq!(p3["total_brackets"], json!(3));
        let p4 = ok_cmd(
            &mut session,
            "graph.addComparisonBrackets",
            json!({ "sheet_id": "g-col", "result_sheet_id": "anova-1", "significant_only": false }),
        )?;
        assert_eq!(p4["added"], json!(0));
        assert_eq!(p4["updated"], json!(3));
        assert_eq!(p4["total_brackets"], json!(3));
        Ok(())
    }

    #[test]
    fn rv84_layout_set_spec_validates_geometry_and_matches_shorthand() -> TestResult {
        let mut session = Session::new();
        ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "lay-1", "title": "Figure 1", "grid_template": [1, 2] }))?;

        for bad_spec in [
            json!({ "width": 0.0 }),
            json!({ "height": -5.0 }),
            json!({ "width": 0.005 }),
            json!({ "grid_template": [0, 2] }),
            json!({
                "items": [{
                    "TextCallout": {
                        "id": "t1",
                        "markdown": "Hello",
                        "bounds_pt": { "x": 0.0, "y": 0.0, "width": 0.0, "height": 20.0 },
                        "font_size_pt": 10.0
                    }
                }]
            }),
            json!({
                "items": [{
                    "TextCallout": {
                        "id": "t1",
                        "markdown": "Hello",
                        "bounds_pt": { "x": 0.0, "y": 0.0, "width": 80.0, "height": 20.0 },
                        "font_size_pt": 0.1
                    }
                }]
            }),
        ] {
            let err = err_cmd(&mut session, "layout.setSpec", json!({ "sheet_id": "lay-1", "spec": bad_spec }))?;
            assert_eq!(err.code, ErrorCode::BadInput);
        }

        // Valid spec update and preset application work cleanly.
        ok_cmd(&mut session, "layout.setSpec", json!({ "sheet_id": "lay-1", "spec": { "width": 120.0, "height": 90.0 } }))?;
        ok_cmd(&mut session, "layout.applyCanvasPreset", json!({ "sheet_id": "lay-1", "preset": "SingleColumn88mm" }))?;
        Ok(())
    }

    #[test]
    fn rv85_point_overrides_range_check_and_prune_on_series_and_row_shorten() -> TestResult {
        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 4, "cols": 2 }))?;
        ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "d1", "values": [1.0, 2.0, 3.0, 4.0] }))?;
        ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d1", "rows": [[10.0, 20.0], [11.0, 21.0], [12.0, 22.0], [13.0, 23.0]] }))?;
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d2", "kind": "xy", "rows": 2, "cols": 1 }))?;
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" }))?;

        // Out-of-bounds series_index, point_index, and subcol must fail with BadInput.
        let err_series = err_cmd(
            &mut session,
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g1", "points": [{ "series_index": 99, "point_index": 0 }], "color": "#FF0000" }),
        )?;
        assert_eq!(err_series.code, ErrorCode::BadInput);

        let err_point = err_cmd(
            &mut session,
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 99 }], "color": "#FF0000" }),
        )?;
        assert_eq!(err_point.code, ErrorCode::BadInput);

        let err_subcol = err_cmd(
            &mut session,
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 0, "subcol": 3 }], "color": "#FF0000" }),
        )?;
        assert_eq!(err_subcol.code, ErrorCode::BadInput);

        // Also validate point_overrides supplied via graph.setSpec.
        let err_spec = err_cmd(
            &mut session,
            "graph.setSpec",
            json!({ "sheet_id": "g1", "spec": { "point_overrides": [{ "series_index": 42, "point_index": 0, "hidden": true }] } }),
        )?;
        assert_eq!(err_spec.code, ErrorCode::BadInput);

        // Format points across series 0 and series 1.
        ok_cmd(
            &mut session,
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g1",
                "points": [
                    { "series_index": 0, "point_index": 1 },
                    { "series_index": 0, "point_index": 3 },
                    { "series_index": 1, "point_index": 2 }
                ],
                "color": "#0072B2"
            }),
        )?;
        assert_eq!(session.document().graph_sheet(&SheetId::new("g1")).map_or(0, |g| g.spec.point_overrides.len()), 3);

        // Removing series 1 via graph.setSeries (`mode: "replace"`) prunes override for series 1 immediately.
        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "mode": "replace", "series": [{ "data_set_index": 0 }] }))?;
        let overrides = &session.document().graph_sheet(&SheetId::new("g1")).ok_or("missing g1")?.spec.point_overrides;
        assert_eq!(overrides.len(), 2);
        assert!(overrides.iter().all(|ov| ov.series_index == 0));

        // Clearing trailing row 3 prunes point_index == 3 override while preserving point_index == 1.
        ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "d1", "row": 3, "col": 0 }))?;
        let overrides = &session.document().graph_sheet(&SheetId::new("g1")).ok_or("missing g1")?.spec.point_overrides;
        assert_eq!(overrides.len(), 1);
        assert_eq!(overrides[0].point_index, 1);

        // Replacing series source sheet from d1 -> d2 prunes stale overrides targeting d1.
        ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series": [{ "source_sheet_id": "d2", "data_set_index": 0 }] }))?;
        assert!(
            session.document().graph_sheet(&SheetId::new("g1")).ok_or("missing g1")?.spec.point_overrides.is_empty(),
            "switching series source sheet must prune overrides referencing the previous table"
        );

        // Structural row-count shrink via importCsv { replace: true } prunes out-of-range overrides.
        ok_cmd(
            &mut session,
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 1 }], "hidden": true }),
        )?;
        ok_cmd(&mut session, "table.importCsv", json!({ "sheet_id": "d2", "replace": true, "archetype": "xy", "csv": "X,Y\n1,5\n" }))?;
        assert!(
            session.document().graph_sheet(&SheetId::new("g1")).ok_or("missing g1")?.spec.point_overrides.is_empty(),
            "structural row shortening via importCsv replace must prune out-of-bounds overrides"
        );
        Ok(())
    }

    #[test]
    fn s4_checkpoint_timestamp_and_overlay_and_keep_typography_floor() -> TestResult {
        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-xy", "kind": "xy", "rows": 4, "cols": 1 }))?;
        ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "d-xy", "values": [1.0, 2.0, 3.0, 4.0] }))?;
        ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d-xy", "rows": [[2.0], [4.0], [6.0], [8.0]] }))?;
        ok_cmd(&mut session, "fit.run", json!({ "sheet_id": "fit-lin", "source_sheet_id": "d-xy", "kind": "linear" }))?;
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "d-xy", "kind": "xy" }))?;

        // Checkpoint timestamp_utc rejects non-ISO / invalid calendar timestamps while accepting UTC ISO-8601 & unix:<secs>.
        for bad_ts in ["not-a-timestamp", "2026-02-30T00:00:00Z", "2026-13-01T00:00:00Z", "2026-11-17T25:00:00Z"] {
            let err = err_cmd(&mut session, "project.createCheckpoint", json!({ "name": "Bad", "timestamp_utc": bad_ts }))?;
            assert_eq!(err.code, ErrorCode::BadInput, "expected BadInput for `{bad_ts}`");
        }
        ok_cmd(&mut session, "project.createCheckpoint", json!({ "name": "ValidISO", "timestamp_utc": "2026-11-17T12:30:00Z" }))?;
        ok_cmd(&mut session, "project.createCheckpoint", json!({ "name": "ValidUnix", "timestamp_utc": "unix:1700000000" }))?;

        // Overlay segment count clamps to [256, 1024] per documented schema behavior.
        ok_cmd(
            &mut session,
            "graph.setRegressionOverlay",
            json!({ "sheet_id": "g-xy", "result_sheet_id": "fit-lin", "series_index": 0, "sample_segments": 32 }),
        )?;
        let ov_segs = session
            .document()
            .graph_sheet(&SheetId::new("g-xy"))
            .and_then(|g| g.spec.series[0].regression_overlay.as_ref())
            .map(|ov| ov.sample_segments);
        assert_eq!(ov_segs, Some(256));

        // KeepTypographyPt canvas resize enforces intentional 0.25 pt print stroke floor on thin positive strokes.
        ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-xy", "axis": "y", "stroke_width_pt": 0.1 }))?;
        ok_cmd(
            &mut session,
            "graph.applyCanvasPreset",
            json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" }),
        )?;
        let y_stroke = session.document().graph_sheet(&SheetId::new("g-xy")).map(|g| g.spec.y_axis.stroke_width_pt);
        assert_eq!(y_stroke, Some(0.25));
        Ok(())
    }
}

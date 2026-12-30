#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Cross-OS figure export parity and OOXML LibreOffice QA regression tests.

#[path = "../../examples/export_parity/main.rs"]
#[allow(dead_code)]
mod export_parity_cli;

mod export_parity_regression {
    use crate::prelude::*;
    use std::fs;
    use std::io::{Cursor, Write};
    use std::path::Path;

    use super::export_parity_cli::{
        compare_pdf::compare_pdf_files,
        fixtures::run_generate,
        manifest::ComparisonMetrics,
        qa_ooxml::{analyze_rendered_png, check_required_text, expectation_for_entry, is_ooxml_mode, sort_pdftoppm_pages, validate_page_stats},
        run_compare_with_report,
    };
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_pdf::{PdfExportOptions, render_pdf_with_typography};
    use curvebook_text::{ExportTypography, build_minimal_truetype_font, parse_markup};
    use flate2::{Compression, write::ZlibEncoder};
    use image::ImageFormat;

    fn copy_dir_recursive(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).expect("create dst dir");
        for entry in fs::read_dir(src).expect("read src dir") {
            let entry = entry.expect("dir entry");
            let from = entry.path();
            let to = dst.join(entry.file_name());
            if from.is_dir() {
                copy_dir_recursive(&from, &to);
            } else {
                fs::copy(&from, &to).expect("copy file");
            }
        }
    }

    fn bump_first_svg_path_coord(svg: &str, delta: f64) -> String {
        let marker = "d=\"M";
        let idx = svg.find(marker).expect("svg must contain path d=\"M");
        let mut num_start = idx + marker.len();
        let bytes = svg.as_bytes();
        while bytes.get(num_start).is_some_and(u8::is_ascii_whitespace) {
            num_start += 1;
        }
        let rest = svg.get(num_start..).expect("num_start in bounds");
        let num_len = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(rest.len());
        let orig: f64 = rest.get(..num_len).expect("num slice").parse().expect("parse svg path x");
        let mutated = format!("{:.3}", orig + delta);
        let prefix = svg.get(..num_start).expect("prefix slice");
        let suffix = rest.get(num_len..).expect("suffix slice");
        format!("{prefix}{mutated}{suffix}")
    }

    #[test]
    fn export_parity_self_compare_and_mutations_fail_with_context() {
        let tmp = TempDir::new("export-parity-reg");
        let base_dir = tmp.path().join("base");
        let report_path = tmp.path().join("report.json");
        let summary_path = tmp.path().join("summary.md");

        // 1. Self-comparison passes (works in both bundled-fonts and font-free test runs).
        let manifest = run_generate(&base_dir, true).expect("generate parity fixtures");
        assert_eq!(manifest.entries.len(), 19, "expected 19 parity fixture/mode entries");
        let ooxml_entries: Vec<_> = manifest.entries.iter().filter(|e| is_ooxml_mode(&e.mode)).collect();
        assert_eq!(ooxml_entries.len(), 8, "expected 8 OOXML (.pptx/.docx) entries across xy_scientific and multipage_layout");
        for mode in ["pptx_svg", "pptx_emf"] {
            let entry = manifest.entries.iter().find(|e| e.fixture == "multipage_layout" && e.mode == mode).expect("multipage_layout pptx entry");
            assert_eq!(entry.page_count, 3, "multipage_layout {mode} must have 3 slides (graph + 2 layouts)");
        }

        let self_report =
            run_compare_with_report(&base_dir, &base_dir, "test-self", false, Some(&report_path), Some(&summary_path)).expect("self-compare");
        assert!(self_report.passed, "self-comparison must pass: {self_report:?}");
        assert_eq!(self_report.passed_entries, 19);
        assert_eq!(self_report.byte_exact_entries, 19);
        assert!(report_path.is_file(), "JSON report must be written");
        assert!(summary_path.is_file(), "Markdown summary must be written");

        // 2. Mutated SVG coordinate fails with fixture, mode, os_label, and first difference.
        let cand_coord = tmp.path().join("cand-coord");
        copy_dir_recursive(&base_dir, &cand_coord);
        let svg_path = cand_coord.join("xy_scientific/figure_outlined.svg");
        let svg_raw = fs::read_to_string(&svg_path).expect("read svg");
        let svg_mut = bump_first_svg_path_coord(&svg_raw, 2.5);
        fs::write(&svg_path, svg_mut).expect("write mutated svg");

        let coord_report = run_compare_with_report(&base_dir, &cand_coord, "test-coord", false, None, None).expect("compare coord");
        assert!(!coord_report.passed, "mutated SVG coordinate must fail");
        let svg_entry = coord_report.entries.iter().find(|e| e.fixture == "xy_scientific" && e.mode == "svg_outlined").expect("svg_outlined entry");
        assert!(!svg_entry.passed);
        let svg_diff = svg_entry.first_diff.as_deref().unwrap_or("");
        assert!(
            svg_diff.contains("xy_scientific") && svg_diff.contains("svg_outlined") && svg_diff.contains("coordinate"),
            "unexpected svg coordinate diff message: {svg_diff}"
        );

        // 3. Mutated PNG pixel fails with fixture, mode, os_label, and first difference.
        let cand_px = tmp.path().join("cand-pixel");
        copy_dir_recursive(&base_dir, &cand_px);
        let png_path = cand_px.join("xy_scientific/figure.png");
        let mut rgba = image::open(&png_path).expect("open png").to_rgba8();
        let p0 = rgba.get_pixel_mut(0, 0);
        p0.0[0] = p0.0[0].wrapping_add(20);
        let mut encoded = Vec::new();
        image::DynamicImage::ImageRgba8(rgba).write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png).expect("encode mutated png");
        fs::write(&png_path, encoded).expect("write mutated png");

        let px_report = run_compare_with_report(&base_dir, &cand_px, "test-pixel", false, None, None).expect("compare pixel");
        assert!(!px_report.passed, "mutated PNG pixel must fail");
        let png_entry = px_report.entries.iter().find(|e| e.fixture == "xy_scientific" && e.mode == "png").expect("png entry");
        assert!(!png_entry.passed);
        let png_diff = png_entry.first_diff.as_deref().unwrap_or("");
        assert!(
            png_diff.contains("xy_scientific") && png_diff.contains("png") && png_diff.contains("pixel"),
            "unexpected png pixel diff message: {png_diff}"
        );

        // 4. Mutated PDF embedded font hash (/FontFile2) and mutated glyph CID (<XXXX>) both fail cleanly.
        let ttf = build_minimal_truetype_font();
        let typo = ExportTypography::from_export_faces(&[("ParityTest-Regular.ttf", &ttf)]).without_fallbacks();
        let mut scene = ChartScene::new("pdf-mut", "PDF Mutation Probe", 200.0, 100.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup("ABC 123"),
            anchor_pt: PointPt::new(20.0, 50.0),
            anchor: TextAnchor::Start,
            font_size_pt: 12.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        let pdf_opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
        let pdf_bytes = render_pdf_with_typography(&scene, &pdf_opts, &typo, None).expect("render embedded-font pdf");
        let base_pdf_path = tmp.path().join("probe_base.pdf");
        fs::write(&base_pdf_path, &pdf_bytes).expect("write probe base pdf");

        // 4a. Mutate /FontFile2 compressed stream bytes (re-zlib a modified payload).
        let mut font_mut_bytes = pdf_bytes.clone();
        let ff2_marker = b"/Length1 ";
        let ff2_pos = font_mut_bytes.windows(ff2_marker.len()).position(|w| w == ff2_marker).expect("probe pdf must contain /FontFile2 /Length1");
        let stream_kw = b"stream\n";
        let s_rel = font_mut_bytes[ff2_pos..].windows(stream_kw.len()).position(|w| w == stream_kw).expect("FontFile2 stream start");
        let s_start = ff2_pos + s_rel + stream_kw.len();
        let endstream_kw = b"\nendstream";
        let e_rel = font_mut_bytes[s_start..].windows(endstream_kw.len()).position(|w| w == endstream_kw).expect("FontFile2 endstream");
        let s_end = s_start + e_rel;
        let mut altered_ttf = ttf.clone();
        if let Some(last) = altered_ttf.last_mut() {
            *last ^= 0x55;
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&altered_ttf).expect("zlib write");
        let altered_zlib = enc.finish().expect("zlib finish");
        font_mut_bytes.splice(s_start..s_end, altered_zlib);
        let font_mut_path = tmp.path().join("probe_font_mut.pdf");
        fs::write(&font_mut_path, &font_mut_bytes).expect("write font-mutated pdf");

        let mut metrics = ComparisonMetrics::default();
        let font_err = compare_pdf_files("xy_scientific", &base_pdf_path, &font_mut_path, &[], &[], false, &mut metrics)
            .expect_err("mutated /FontFile2 hash must fail");
        assert!(font_err.contains("/FontFile2 SHA-256"), "expected /FontFile2 SHA-256 error, got: {font_err}");

        // 4b. Mutate a glyph CID hex sequence `<0001...>` -> `<0002...>` in the uncompressed content stream.
        let mut cid_mut_bytes = pdf_bytes;
        let bt_pos = cid_mut_bytes.windows(2).position(|w| w == b"BT").expect("probe pdf must contain BT text block");
        let cid_needle = b"<0001";
        let cid_rel =
            cid_mut_bytes[bt_pos..].windows(cid_needle.len()).position(|w| w == cid_needle).expect("probe pdf must contain <0001 CID hex string");
        let cid_pos = bt_pos + cid_rel;
        cid_mut_bytes[cid_pos..cid_pos + cid_needle.len()].copy_from_slice(b"<0002");
        let cid_mut_path = tmp.path().join("probe_cid_mut.pdf");
        fs::write(&cid_mut_path, &cid_mut_bytes).expect("write cid-mutated pdf");

        let mut cid_metrics = ComparisonMetrics::default();
        let cid_err = compare_pdf_files("xy_scientific", &base_pdf_path, &cid_mut_path, &[], &[], false, &mut cid_metrics)
            .expect_err("mutated glyph CID must fail");
        assert!(cid_err.contains("glyph CID differs"), "expected glyph CID error, got: {cid_err}");

        // 5. OOXML LibreOffice QA raster/page-count/text validators catch blank pages, tiny outputs,
        //    wrong slide counts, and missing text while accepting real rendered figure PNGs.
        let real_png = fs::read(base_dir.join("xy_scientific/figure.png")).expect("read real figure png");
        let real_stats = analyze_rendered_png(1, &real_png).expect("real figure png must pass analysis");
        assert!(real_stats.non_white_pixels > 2_000, "real figure png should have substantial ink: {real_stats:?}");
        let pptx_entry =
            manifest.entries.iter().find(|e| e.fixture == "xy_scientific" && e.mode == "pptx_svg").expect("xy_scientific pptx_svg entry");
        let pptx_exp = expectation_for_entry(pptx_entry);
        validate_page_stats(std::slice::from_ref(&real_stats), &pptx_exp).expect("real figure stats satisfy 1-slide pptx expectation");

        // All-white PNG must be rejected as blank.
        let white_img = image::RgbaImage::from_pixel(640, 480, image::Rgba([255, 255, 255, 255]));
        let mut white_png = Vec::new();
        image::DynamicImage::ImageRgba8(white_img).write_to(&mut Cursor::new(&mut white_png), ImageFormat::Png).expect("encode white png");
        let white_stats = analyze_rendered_png(1, &white_png).expect("white png decodes");
        let blank_err = validate_page_stats(&[white_stats], &pptx_exp).expect_err("all-white page must fail validation");
        assert!(blank_err.contains("blank"), "expected blank error, got: {blank_err}");

        // Tiny PNG must be rejected as degenerate.
        let tiny_img = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 255]));
        let mut tiny_png = Vec::new();
        image::DynamicImage::ImageRgba8(tiny_img).write_to(&mut Cursor::new(&mut tiny_png), ImageFormat::Png).expect("encode tiny png");
        assert!(analyze_rendered_png(1, &tiny_png).is_err(), "tiny PNG must fail analysis");

        // Multi-slide expectation must reject wrong slide count.
        let multi_pptx =
            manifest.entries.iter().find(|e| e.fixture == "multipage_layout" && e.mode == "pptx_svg").expect("multipage_layout pptx_svg entry");
        let multi_exp = expectation_for_entry(multi_pptx);
        let count_err = validate_page_stats(&[real_stats], &multi_exp).expect_err("1 page for 3-slide deck must fail");
        assert!(count_err.contains("expected exact count 3"), "unexpected count error: {count_err}");

        // Text snippet validator and numeric page sorting.
        let multi_docx =
            manifest.entries.iter().find(|e| e.fixture == "multipage_layout" && e.mode == "docx_svg").expect("multipage_layout docx_svg entry");
        let docx_exp = expectation_for_entry(multi_docx);
        check_required_text("multipage_layout Figure 1 Figure 2 Statistical Methods Vmax 820 Km 120", &docx_exp.required_text_snippets)
            .expect("all required docx snippets present");
        let missing_txt =
            check_required_text("multipage_layout Figure 1", &docx_exp.required_text_snippets).expect_err("missing table/methods snippets must fail");
        assert!(missing_txt.contains("Figure 2"), "unexpected missing-text error: {missing_txt}");

        let mut page_paths =
            vec![std::path::PathBuf::from("page-10.png"), std::path::PathBuf::from("page-2.png"), std::path::PathBuf::from("page-1.png")];
        sort_pdftoppm_pages(&mut page_paths);
        assert_eq!(
            page_paths,
            vec![std::path::PathBuf::from("page-1.png"), std::path::PathBuf::from("page-2.png"), std::path::PathBuf::from("page-10.png")]
        );
    }
}

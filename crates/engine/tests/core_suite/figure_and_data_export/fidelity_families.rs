//! Exhaustive 24-family backend export matrix across SVG, PDF, PNG, TIFF, JPEG, EMF, and Office packaging.

#[allow(dead_code)]
#[path = "../../../../chart/examples/figure_gallery_parts/fixtures.rs"]
mod gallery_fixtures;

use std::collections::BTreeSet;

use crate::prelude::*;
use curvebook_engine::cmd::helpers::decode_base64;
use curvebook_format::ZipArchive;
use curvebook_svg::validate_svg_structure;

fn artifact(out: &CommandOutcome) -> Vec<u8> {
    decode_base64(out.payload["base64"].as_str().expect("inline export")).expect("valid base64")
}

fn svg_dimensions(svg: &str) -> (f64, f64) {
    let root = curvebook_format::parse_xml(svg).expect("valid SVG XML");
    let points = |name| root.attr(name).expect("SVG dimension").strip_suffix("pt").expect("point units").parse().expect("point value");
    (points("width"), points("height"))
}

fn pdf_dimensions(bytes: &[u8]) -> (f64, f64) {
    let pdf = String::from_utf8_lossy(bytes);
    let bounds = pdf.split_once("/MediaBox").expect("PDF page box").1;
    let bounds = bounds.trim_start().strip_prefix('[').expect("page box array").split_once(']').expect("end of page box").0;
    let points: Vec<f64> = bounds.split_whitespace().map(|s| s.parse().expect("point value")).collect();
    (points[2] - points[0], points[3] - points[1])
}

fn family_key(kind: &GraphKind) -> &'static str {
    match kind {
        GraphKind::Xy => "xy",
        GraphKind::Column => "column",
        GraphKind::Grouped => "grouped",
        GraphKind::Contingency => "contingency",
        GraphKind::PartsOfWhole => "parts_of_whole",
        GraphKind::Survival => "survival",
        GraphKind::Histogram => "histogram",
        GraphKind::MultipleVariables => "multiple_variables",
        GraphKind::Diagnostic(diag) => match diag {
            DiagnosticPlotKind::Heatmap => "diag_heatmap",
            DiagnosticPlotKind::Volcano => "diag_volcano",
            DiagnosticPlotKind::BlandAltman => "diag_bland_altman",
            DiagnosticPlotKind::RocCurve => "diag_roc_curve",
            DiagnosticPlotKind::ForestPlot => "diag_forest_plot",
            DiagnosticPlotKind::ResidualPlot => "diag_residual_plot",
            DiagnosticPlotKind::NormalQqPlot => "diag_normal_qq_plot",
            DiagnosticPlotKind::LognormalQqPlot => "diag_lognormal_qq_plot",
            DiagnosticPlotKind::HomoscedasticityPlot => "diag_homoscedasticity_plot",
            DiagnosticPlotKind::ActualVsPredictedPlot => "diag_actual_vs_predicted_plot",
            DiagnosticPlotKind::ResidualVsRowPlot => "diag_residual_vs_row_plot",
            DiagnosticPlotKind::GapStatisticPlot => "diag_gap_statistic_plot",
            DiagnosticPlotKind::ParameterCorrelationHeatmap => "diag_parameter_correlation_heatmap",
            DiagnosticPlotKind::Dendrogram => "diag_dendrogram",
            DiagnosticPlotKind::PcaBiplot => "diag_pca_biplot",
            DiagnosticPlotKind::EstimationPlot => "diag_estimation_plot",
        },
    }
}

fn has_non_white_ink(image: &image::DynamicImage) -> bool {
    let rgb = image.to_rgb8();
    rgb.pixels().any(|p| p[0] < 245 || p[1] < 245 || p[2] < 245)
}

#[test]
fn export_fidelity_all_24_graph_families_across_all_backends() {
    let cases = gallery_fixtures::build_all_canonical_cases().expect("build canonical 24-family gallery");
    assert_eq!(cases.len(), 25, "canonical gallery should contain 25 fixtures across 24 graph families");

    let mut seen_families = BTreeSet::new();
    let expected_w_pt = gallery_fixtures::SINGLE_COLUMN_SIZE_PT.width;
    let expected_h_pt = gallery_fixtures::SINGLE_COLUMN_SIZE_PT.height;
    let dpi = 144_u32;
    let expected_w_px = (expected_w_pt / 72.0 * f64::from(dpi)).round() as u32;
    let expected_h_px = (expected_h_pt / 72.0 * f64::from(dpi)).round() as u32;
    let expected_ppm = (f64::from(dpi) / 0.0254).round() as u32;

    for mut case in cases {
        let id = case.id;
        let kind_key = family_key(&case.graph.spec.kind);
        seen_families.insert(kind_key);

        let sheet_id = case.graph.id.clone();
        let expected_title = case.graph.spec.title.clone();
        case.graph.initialized = true;
        case.doc.add_graph_sheet(case.graph).expect("add gallery graph sheet");
        let mut session = Session::from_document(case.doc);

        // 1. SVG
        let svg_out = ok_cmd(&mut session, "graph.exportSvg", json!({ "sheet_id": sheet_id.as_str() }));
        let svg = svg_out.payload["svg"].as_str().expect("inline SVG");
        validate_svg_structure(svg).unwrap_or_else(|e| panic!("{id} ({kind_key}): invalid SVG: {e}"));
        assert!(!svg.contains("NaN") && !svg.contains("inf"), "{id}: SVG contains non-finite numbers");
        let (svg_w, svg_h) = svg_dimensions(svg);
        assert!(
            (svg_w - expected_w_pt).abs() <= 0.05 && (svg_h - expected_h_pt).abs() <= 0.05,
            "{id}: SVG dimensions ({svg_w}, {svg_h}) != ({expected_w_pt}, {expected_h_pt})"
        );
        if !expected_title.trim().is_empty() {
            assert!(svg.contains(&expected_title), "{id}: SVG missing graph spec title {expected_title:?}");
        }

        // 2. PDF
        let pdf_out = ok_cmd(&mut session, "graph.exportPdf", json!({ "sheet_id": sheet_id.as_str() }));
        let pdf_bytes = artifact(&pdf_out);
        assert!(pdf_bytes.starts_with(b"%PDF-"), "{id}: invalid PDF header");
        let pdf_lossy = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_lossy.contains("%%EOF"), "{id}: missing PDF %%EOF");
        let (pdf_w, pdf_h) = pdf_dimensions(&pdf_bytes);
        assert!(
            (pdf_w - expected_w_pt).abs() <= 0.05 && (pdf_h - expected_h_pt).abs() <= 0.05,
            "{id}: PDF dimensions ({pdf_w}, {pdf_h}) != ({expected_w_pt}, {expected_h_pt})"
        );

        // 3. PNG
        let png_out = ok_cmd(&mut session, "export.png", json!({ "sheet_id": sheet_id.as_str(), "dpi": dpi }));
        let png_bytes = artifact(&png_out);
        let png_img = image::load_from_memory(&png_bytes).unwrap_or_else(|e| panic!("{id}: decode PNG failed: {e}"));
        assert_eq!((png_img.width(), png_img.height()), (expected_w_px, expected_h_px), "{id}: PNG pixel dimensions");
        let (pw, ph, px, py, unit) = super::export_interop_suite::parse_png_phys(&png_bytes).expect("PNG pHYs");
        assert_eq!((pw, ph, px, py, unit), (expected_w_px, expected_h_px, expected_ppm, expected_ppm, 1), "{id}: PNG pHYs");
        assert!(has_non_white_ink(&png_img), "{id}: PNG rendered completely blank");

        // 4. TIFF
        let tiff_out = ok_cmd(&mut session, "export.tiff", json!({ "sheet_id": sheet_id.as_str(), "dpi": dpi }));
        let tiff_bytes = artifact(&tiff_out);
        let tiff_img = image::load_from_memory(&tiff_bytes).unwrap_or_else(|e| panic!("{id}: decode TIFF failed: {e}"));
        assert_eq!((tiff_img.width(), tiff_img.height()), (expected_w_px, expected_h_px), "{id}: TIFF pixel dimensions");
        super::export_interop_suite::verify_tiff_ifd_metadata(&tiff_bytes, dpi, 8).unwrap_or_else(|e| panic!("{id}: TIFF IFD metadata failed: {e}"));

        // 5. JPEG
        let jpg_out = ok_cmd(&mut session, "export.jpg", json!({ "sheet_id": sheet_id.as_str(), "dpi": dpi }));
        let jpg_bytes = artifact(&jpg_out);
        let jpg_img = image::load_from_memory(&jpg_bytes).unwrap_or_else(|e| panic!("{id}: decode JPEG failed: {e}"));
        assert_eq!((jpg_img.width(), jpg_img.height()), (expected_w_px, expected_h_px), "{id}: JPEG pixel dimensions");
        let density = (dpi as u16).to_be_bytes();
        assert_eq!(jpg_bytes.get(6..11), Some(b"JFIF\0".as_slice()), "{id}: missing JFIF header");
        assert_eq!(jpg_bytes[13..18], [1, density[0], density[1], density[0], density[1]], "{id}: JPEG density");

        // 6. EMF
        let emf_out = ok_cmd(&mut session, "graph.exportEmf", json!({ "sheet_id": sheet_id.as_str() }));
        let emf_bytes = artifact(&emf_out);
        super::export_interop_suite::verify_emf_interop_stream(&emf_bytes, false).unwrap_or_else(|e| panic!("{id}: EMF stream invalid: {e}"));

        // 7. Office packaging (DOCX and PPTX)
        let docx_out = ok_cmd(&mut session, "export.docx", json!({ "figure_sheet_ids": [sheet_id.as_str()] }));
        let docx_zip = ZipArchive::from_bytes(&artifact(&docx_out)).unwrap_or_else(|e| panic!("{id}: invalid DOCX ZIP: {e}"));
        let doc_xml = String::from_utf8(docx_zip.get("word/document.xml").expect("word/document.xml").to_vec()).expect("UTF-8 document.xml");
        assert!(doc_xml.contains("<w:drawing>") || doc_xml.contains("w:drawing"), "{id}: DOCX missing embedded figure drawing");
        assert!(docx_zip.iter().any(|(name, _)| name.starts_with("word/media/")), "{id}: DOCX missing embedded media entry");

        let pptx_out = ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": [sheet_id.as_str()] }));
        let pptx_zip = ZipArchive::from_bytes(&artifact(&pptx_out)).unwrap_or_else(|e| panic!("{id}: invalid PPTX ZIP: {e}"));
        assert!(pptx_zip.get("ppt/presentation.xml").is_some(), "{id}: PPTX missing presentation.xml");
        assert!(pptx_zip.get("ppt/slides/slide1.xml").is_some(), "{id}: PPTX missing slide1.xml");
        assert!(pptx_zip.iter().any(|(name, _)| name.starts_with("ppt/media/")), "{id}: PPTX missing embedded media entry");
    }

    assert_eq!(seen_families.len(), 24, "expected all 24 graph families (8 primary + 16 diagnostic), got {seen_families:?}");
}

use curvebook_doc::ErrorCode;
use curvebook_pdf::{PdfColorSpace, PdfVersion};
use curvebook_render::TiffCompression;
use curvebook_text::build_minimal_truetype_font;
use serde_json::json;

use super::{
    DEFAULT_PREVIEW_DPI, DocumentExportFormat, ExportOptionsSpec, MAX_RASTER_DPI, MIN_RASTER_DPI, parse_dpi, parse_dpi_str, parse_pdf_color_space,
    parse_pdf_version, parse_tiff_compression, pdf_version_str, validate_ttf_font_bytes,
};
use crate::{ExternalPathPolicy, services::load_validated_ttf_font};

#[test]
fn pdf_dpi_color_space_and_compression_parsers_are_consistent() {
    assert_eq!(parse_pdf_version("1.4").unwrap(), PdfVersion::Pdf14);
    assert_eq!(parse_pdf_version(" 1.7 ").unwrap(), PdfVersion::Pdf17);
    assert_eq!(pdf_version_str(PdfVersion::Pdf14), "1.4");
    assert_eq!(pdf_version_str(PdfVersion::Pdf17), "1.7");
    assert_eq!(parse_pdf_version("1.5").unwrap_err().code, ErrorCode::BadInput);

    assert_eq!(parse_pdf_color_space("RGB").unwrap(), PdfColorSpace::Srgb);
    assert_eq!(parse_pdf_color_space("cmyk").unwrap(), PdfColorSpace::Cmyk);
    assert_eq!(parse_pdf_color_space("gray").unwrap(), PdfColorSpace::Grayscale);
    assert_eq!(parse_pdf_color_space("lab").unwrap_err().code, ErrorCode::BadInput);

    assert_eq!(parse_tiff_compression("none").unwrap(), TiffCompression::None);
    assert_eq!(parse_tiff_compression("DEFLATE").unwrap(), TiffCompression::Deflate);
    assert_eq!(parse_tiff_compression("lzw").unwrap(), TiffCompression::Lzw);
    assert_eq!(parse_tiff_compression("zip").unwrap_err().code, ErrorCode::BadInput);

    assert_eq!(parse_dpi(None, DEFAULT_PREVIEW_DPI).unwrap(), DEFAULT_PREVIEW_DPI);
    assert_eq!(parse_dpi(Some(&json!(null)), DEFAULT_PREVIEW_DPI).unwrap(), DEFAULT_PREVIEW_DPI);
    assert_eq!(parse_dpi(Some(&json!(MIN_RASTER_DPI)), DEFAULT_PREVIEW_DPI).unwrap(), MIN_RASTER_DPI);
    assert_eq!(parse_dpi_str("2400").unwrap(), MAX_RASTER_DPI);
    assert_eq!(parse_dpi(Some(&json!(17)), DEFAULT_PREVIEW_DPI).unwrap_err().code, ErrorCode::BadInput);
    assert_eq!(parse_dpi(Some(&json!(2401)), DEFAULT_PREVIEW_DPI).unwrap_err().code, ErrorCode::BadInput);
    assert_eq!(parse_dpi(Some(&json!("300")), DEFAULT_PREVIEW_DPI).unwrap_err().code, ErrorCode::BadInput);
    assert_eq!(parse_dpi_str("17").unwrap_err().code, ErrorCode::BadInput);

    assert_eq!(DocumentExportFormat::parse("PDF").unwrap(), DocumentExportFormat::Pdf);
    assert_eq!(DocumentExportFormat::Pdf.as_str(), "pdf");
    assert!(ExportOptionsSpec::new(DocumentExportFormat::Svg).tidy);
}

#[test]
fn ttf_font_byte_validation_and_reject_external_policy_work() {
    let valid = build_minimal_truetype_font();
    assert!(validate_ttf_font_bytes(&valid, "minimal.ttf").is_ok());
    assert_eq!(validate_ttf_font_bytes(b"OTTO_fake_cff", "cff.otf").unwrap_err().code, ErrorCode::BadInput);
    assert_eq!(validate_ttf_font_bytes(b"bad", "bad.ttf").unwrap_err().code, ErrorCode::BadInput);

    let denied = load_validated_ttf_font(&ExternalPathPolicy::RejectExternal, "font.ttf").unwrap_err();
    assert_eq!(denied.code, ErrorCode::PathEscape);

    // Restricted License embedding (OS/2 fsType = 0x0002) must be rejected.
    let mut restricted = build_minimal_truetype_font();
    let num_tables = u16::from_be_bytes([restricted[4], restricted[5]]) as usize;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        if &restricted[rec..rec + 4] == b"OS/2" {
            let off = u32::from_be_bytes([restricted[rec + 8], restricted[rec + 9], restricted[rec + 10], restricted[rec + 11]]) as usize;
            restricted[off + 8] = 0x00;
            restricted[off + 9] = 0x02;
        }
    }
    let err = validate_ttf_font_bytes(&restricted, "restricted.ttf").unwrap_err();
    assert_eq!(err.code, ErrorCode::BadInput);
    assert!(err.message.contains("0x0002"));
}

#[test]
fn svg_embed_fonts_emits_warning_when_no_bundled_fonts_available() {
    use curvebook_doc::{Cell, DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    xy.data_sets[0].cells[0][0] = Cell::number(3.0);
    xy.data_sets[0].cells[1][0] = Cell::number(4.0);
    let ds = DataSheet::new(SheetId::new("ds-emb"), "Emb", TableArchetype::Xy(xy)).unwrap();
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-emb"), &ds).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let opts = curvebook_svg::SvgExportOptions { embed_fonts: true, outline_text: false, ..Default::default() };
    let req = super::ExportArtifactRequest {
        target: super::ExportTarget::Explicit(gs.id),
        format: super::ExportArtifactFormat::Svg { options: opts },
        strict: false,
    };
    let artifact = super::export_document_artifact(&doc, &req, None, "export.svg").unwrap();
    if !curvebook_svg::has_embeddable_bundled_fonts() {
        assert!(
            artifact.warnings.iter().any(|w| w.code == "svg_embed_fonts_unavailable"),
            "expected svg_embed_fonts_unavailable warning when bundled fonts are absent: {:?}",
            artifact.warnings
        );
    }
}

#[test]
fn strict_export_succeeds_when_clean_and_refuses_degraded_exports_without_writing_bytes() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphKind, GraphSheet, NonlinearFitSpec, ProjectDocument,
        RegressionOverlaySpec, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_text::ExportTypography;

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("d-strict"), "Dose", TableArchetype::Xy(xy)).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-strict"), &ds).unwrap();
    gs.spec.kind = GraphKind::Xy;
    gs.initialized = true;

    let mut clean_doc = ProjectDocument::new("Strict Clean").unwrap();
    clean_doc.add_data_sheet(ds).unwrap();
    clean_doc.add_graph_sheet(gs).unwrap();

    // Default ExportOptionsSpec::strict is false and propagates through into_artifact_request.
    let mut spec = ExportOptionsSpec::new(DocumentExportFormat::Svg);
    assert!(!spec.strict);
    spec.sheet_id = Some(SheetId::new("g-strict"));
    spec.strict = true;
    let strict_req = spec.into_artifact_request(&clean_doc, false).unwrap();
    assert!(strict_req.strict);

    // 1. Clean export with `strict: true` succeeds via service and via Session command.
    let clean_art = super::export_document_artifact(&clean_doc, &strict_req, None, "export.svg").expect("clean strict svg");
    assert!(clean_art.warnings.is_empty(), "expected zero warnings on clean graph: {:?}", clean_art.warnings);

    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!("cb-strict-export-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let clean_svg_path = tmp_dir.join("clean.svg");

    let mut clean_session = crate::Session::from_document(clean_doc.clone());
    let clean_out = clean_session
        .execute("export.svg", json!({ "sheet_id": "g-strict", "path": clean_svg_path.to_string_lossy(), "strict": true }))
        .expect("clean strict export.svg command");
    assert_eq!(clean_out.payload["warnings_count"], json!(0));
    assert!(clean_svg_path.exists() && std::fs::metadata(&clean_svg_path).unwrap().len() > 0);

    // 2. Font fallback (missing primary font on outlined SVG): non-strict succeeds with warning;
    //    strict refuses with ErrorCode::Conflict listing `missing_export_font`.
    let empty_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let outlined_non_strict = super::ExportArtifactRequest {
        target: super::ExportTarget::Explicit(SheetId::new("g-strict")),
        format: super::ExportArtifactFormat::Svg { options: curvebook_svg::SvgExportOptions { outline_text: true, ..Default::default() } },
        strict: false,
    };
    let non_strict_fb = super::export_document_artifact_with_typography(&clean_doc, &outlined_non_strict, &empty_typo, None, "export.svg")
        .expect("non-strict fallback svg succeeds");
    assert!(non_strict_fb.warnings.iter().any(|w| w.code == "missing_export_font"));

    let mut outlined_strict = outlined_non_strict.clone();
    outlined_strict.strict = true;
    let fb_err = super::export_document_artifact_with_typography(&clean_doc, &outlined_strict, &empty_typo, None, "export.svg")
        .expect_err("strict export must refuse font fallback");
    assert_eq!(fb_err.code, ErrorCode::Conflict);
    assert_eq!(fb_err.details.as_ref().and_then(|d| d.get("strict_export_refused")), Some(&json!(true)));
    assert!(fb_err.message().contains("missing_export_font"), "unexpected message: {}", fb_err.message());

    // 3. Omitted fitted curve (ResultStatus::Dirty overlay):
    //    - non-strict preserves existing behavior (succeeds with pending_regression_result warning);
    //    - strict refuses BEFORE writing any bytes to disk, preserves existing file, and keeps dirty unchanged.
    let mut degraded_doc = clean_doc;
    let fit_spec = AnalysisSpec::new("fit-dirty", "d-strict", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).unwrap();
    let mut res = ResultSheet::new(fit_spec).unwrap();
    res.status = ResultStatus::Dirty;
    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![pt(1.0, 2.0), pt(3.0, 6.0)],
    });
    degraded_doc.add_result_sheet(res).unwrap();
    degraded_doc.graph_sheet_mut(&SheetId::new("g-strict")).unwrap().spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-dirty"),
        sample_segments: 16,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });

    let mut degraded_session = crate::Session::from_document(degraded_doc);
    let dirty_before = degraded_session.is_dirty();
    let non_strict_out = degraded_session.execute("export.svg", json!({ "sheet_id": "g-strict" })).expect("non-strict svg with omitted curve");
    assert!(non_strict_out.warnings.iter().any(|w| w.starts_with("pending_regression_result:")));

    let refused_new_path = tmp_dir.join("refused-new.svg");
    let refused_err = degraded_session
        .execute("export.svg", json!({ "sheet_id": "g-strict", "path": refused_new_path.to_string_lossy(), "strict": true }))
        .expect_err("strict export.svg must refuse omitted fitted curve");
    assert_eq!(refused_err.code, ErrorCode::Conflict);
    assert_eq!(refused_err.details.as_ref().and_then(|d| d.get("strict_export_refused")), Some(&json!(true)));
    assert!(refused_err.message().contains("pending_regression_result"));
    assert!(!refused_new_path.exists(), "strict refusal must write zero bytes to disk");
    assert_eq!(degraded_session.is_dirty(), dirty_before, "strict refusal must not mutate session dirty flag");

    // Existing file must never be clobbered on strict refusal.
    let sentinel_path = tmp_dir.join("existing-sentinel.svg");
    std::fs::write(&sentinel_path, b"ORIGINAL-SENTINEL").unwrap();
    let clobber_err = degraded_session
        .execute("export.svg", json!({ "sheet_id": "g-strict", "path": sentinel_path.to_string_lossy(), "strict": true }))
        .expect_err("strict export.svg must refuse and preserve existing file");
    assert_eq!(clobber_err.code, ErrorCode::Conflict);
    assert_eq!(std::fs::read(&sentinel_path).unwrap(), b"ORIGINAL-SENTINEL");

    // 4. Preflight warning (hairline stroke < 0.25 pt) is also refused under `strict: true`.
    let mut hairline_doc = degraded_session.document().clone();
    hairline_doc.graph_sheet_mut(&SheetId::new("g-strict")).unwrap().spec.series[0].regression_overlay = None;
    hairline_doc.graph_sheet_mut(&SheetId::new("g-strict")).unwrap().spec.x_axis.stroke_width_pt = 0.1;
    let mut hairline_session = crate::Session::from_document(hairline_doc);
    let hairline_err = hairline_session
        .execute("export.svg", json!({ "sheet_id": "g-strict", "strict": true }))
        .expect_err("strict export.svg must refuse hairline_stroke preflight warning");
    assert_eq!(hairline_err.code, ErrorCode::Conflict);
    assert!(hairline_err.message().contains("hairline_stroke"), "expected hairline_stroke in error: {}", hairline_err.message());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn strict_export_ignores_notices_but_not_degradation() {
    use curvebook_chart::ChartWarning;

    let artifact = |warnings: Vec<ChartWarning>| super::ExportedArtifact {
        target_id: String::from("g"),
        bytes: Vec::new(),
        page_count: 1,
        width_pt: None,
        height_pt: None,
        warnings,
        raster: None,
    };
    let healthy = artifact(vec![
        ChartWarning::notice("nested_summary_level", "means of experimental units"),
        ChartWarning::advisory("many_colors", "many colors", "use fewer"),
    ]);
    assert!(super::enforce_strict_export(&healthy, "test").is_ok());

    // Only the real problem is listed.
    let mut degraded = healthy;
    degraded.warnings.push(ChartWarning::new("missing_export_font", "substituted"));
    let err = super::enforce_strict_export(&degraded, "test").unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("issue_count")), Some(&json!(1)));
}

#[test]
fn strict_export_accepts_imported_results_until_their_data_change() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, NonlinearFitSpec, ResultProvenance, ResultSheet, ResultStatus};

    let spec = AnalysisSpec::new("r", "d", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).unwrap();
    let mut sheet = ResultSheet::new(spec).unwrap();
    sheet.provenance = ResultProvenance::Imported {
        source_format: String::from("pzfx"),
        original_kind_label: String::from("Fit"),
        reason: String::from("snapshot"),
    };
    for (status, severity) in [
        (ResultStatus::Imported, curvebook_chart::ChartWarningSeverity::Notice),
        (ResultStatus::ImportedStale, curvebook_chart::ChartWarningSeverity::Error),
    ] {
        sheet.status = status;
        let warning = super::imported_result_warning(&sheet, String::from("imported"));
        assert_eq!((warning.code.as_str(), warning.severity), ("imported_result_provenance", severity));
    }
}

#[test]
fn export_option_applicability_refuses_mismatched_format_options() {
    use super::ExportOptionApplicability;

    let all_doc_formats = [
        DocumentExportFormat::Svg,
        DocumentExportFormat::Pdf,
        DocumentExportFormat::Emf,
        DocumentExportFormat::Png,
        DocumentExportFormat::Tiff,
        DocumentExportFormat::Jpg,
        DocumentExportFormat::Csv,
        DocumentExportFormat::Tsv,
        DocumentExportFormat::Json,
        DocumentExportFormat::Pptx,
        DocumentExportFormat::Docx,
    ];

    // Default (no options explicitly set) succeeds for every document and project format.
    for fmt in all_doc_formats {
        assert!(ExportOptionApplicability::default().validate(Some(fmt), fmt.as_str()).is_ok());
    }
    assert!(ExportOptionApplicability::default().validate(None, "pzfx").is_ok());

    let cases: [(&str, ExportOptionApplicability, &[DocumentExportFormat]); 19] = [
        (
            "transparent_bg",
            ExportOptionApplicability { transparent_bg: true, ..Default::default() },
            &[DocumentExportFormat::Svg, DocumentExportFormat::Png, DocumentExportFormat::Tiff],
        ),
        (
            "grayscale",
            ExportOptionApplicability { grayscale: true, ..Default::default() },
            &[DocumentExportFormat::Png, DocumentExportFormat::Tiff, DocumentExportFormat::Jpg],
        ),
        ("jpeg_quality", ExportOptionApplicability { jpeg_quality: true, ..Default::default() }, &[DocumentExportFormat::Jpg]),
        ("tiff_compression", ExportOptionApplicability { tiff_compression: true, ..Default::default() }, &[DocumentExportFormat::Tiff]),
        (
            "dpi",
            ExportOptionApplicability { dpi: true, ..Default::default() },
            &[
                DocumentExportFormat::Png,
                DocumentExportFormat::Tiff,
                DocumentExportFormat::Jpg,
                DocumentExportFormat::Pptx,
                DocumentExportFormat::Docx,
            ],
        ),
        (
            "width_px",
            ExportOptionApplicability { width_px: true, ..Default::default() },
            &[DocumentExportFormat::Png, DocumentExportFormat::Tiff, DocumentExportFormat::Jpg],
        ),
        (
            "height_px",
            ExportOptionApplicability { height_px: true, ..Default::default() },
            &[DocumentExportFormat::Png, DocumentExportFormat::Tiff, DocumentExportFormat::Jpg],
        ),
        ("svg_precision", ExportOptionApplicability { svg_precision: true, ..Default::default() }, &[DocumentExportFormat::Svg]),
        ("svg_outline_text", ExportOptionApplicability { svg_outline_text: true, ..Default::default() }, &[DocumentExportFormat::Svg]),
        ("pdf_color_space", ExportOptionApplicability { pdf_color_space: true, ..Default::default() }, &[DocumentExportFormat::Pdf]),
        ("pdf_version", ExportOptionApplicability { pdf_version: true, ..Default::default() }, &[DocumentExportFormat::Pdf]),
        ("pdf_outline_text", ExportOptionApplicability { pdf_outline_text: true, ..Default::default() }, &[DocumentExportFormat::Pdf]),
        ("ttf_font", ExportOptionApplicability { ttf_font: true, ..Default::default() }, &[DocumentExportFormat::Pdf]),
        ("all_graphs", ExportOptionApplicability { all_graphs: true, ..Default::default() }, &[DocumentExportFormat::Pdf]),
        (
            "csv_delimiter",
            ExportOptionApplicability { csv_delimiter: true, ..Default::default() },
            &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv],
        ),
        ("tidy", ExportOptionApplicability { tidy: true, ..Default::default() }, &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv]),
        ("tab_id", ExportOptionApplicability { tab_id: true, ..Default::default() }, &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv]),
        ("tab_index", ExportOptionApplicability { tab_index: true, ..Default::default() }, &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv]),
        ("pretty", ExportOptionApplicability { pretty: true, ..Default::default() }, &[DocumentExportFormat::Svg, DocumentExportFormat::Json]),
    ];

    for (option, applicability, allowed) in cases {
        for fmt in all_doc_formats {
            let res = applicability.validate(Some(fmt), fmt.as_str());
            if allowed.contains(&fmt) {
                assert!(res.is_ok(), "{option} should be allowed for {}", fmt.as_str());
            } else {
                let err = res.expect_err(&format!("{option} must be rejected for {}", fmt.as_str()));
                assert_eq!(err.code, ErrorCode::BadInput);
                assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")), Some(&json!(format!("/{option}"))));
            }
        }
        let proj_err = applicability.validate(None, "pzfx").expect_err(&format!("{option} must be rejected for pzfx"));
        assert_eq!(proj_err.code, ErrorCode::BadInput);
        assert_eq!(proj_err.details.as_ref().and_then(|d| d.get("pointer")), Some(&json!(format!("/{option}"))));
    }
}

#[test]
fn publication_export_89mm_crop_and_text_modes_preserve_source_sheets() {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, RectPt, SheetId, TableArchetype,
    };
    use curvebook_pdf::PdfExportOptions;
    use curvebook_svg::SvgExportOptions;
    use curvebook_text::ExportTypography;

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Drug");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64 + 10.0);
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 20.0);
    }
    let ds = DataSheet::new(SheetId::new("ds-89"), "Data89", TableArchetype::Column(col)).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("gs-89"), &ds).unwrap();
    gs.title = String::from("Single Column");
    gs.spec.title = String::from("Single Column");
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 240.0);
    let mut doc = curvebook_doc::ProjectDocument::new("Pub89").unwrap();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: SheetId::new("gs-89"),
        bounds_pt: RectPt::new(10.0, 10.0, 180.0, 120.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    let ls = LayoutSheet {
        id: SheetId::new("ls-89"),
        title: String::from("Layout89"),
        spec: lspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.add_layout_sheet(ls.clone()).unwrap();

    let width_89mm_pt = 89.0 * 72.0 / 25.4;
    let scaled_opts = super::ExportSceneOptions { crop_to_content: false, crop_margin_pt: None, target_width_pt: Some(width_89mm_pt) };
    let cropped_opts = super::ExportSceneOptions { crop_to_content: true, crop_margin_pt: Some(4.0), target_width_pt: Some(width_89mm_pt) };

    // 1. Editable SVG at 89 mm keeps `<text` and preserves 3:2 aspect ratio.
    let svg_edit_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(SheetId::new("gs-89")),
        super::ExportArtifactFormat::Svg { options: SvgExportOptions { outline_text: false, ..SvgExportOptions::default() } },
    );
    let svg_edit = super::export_document_artifact_with_scene_options(
        &doc,
        &svg_edit_req,
        &scaled_opts,
        ExportTypography::global_default(),
        None,
        "test.svg.edit",
    )
    .unwrap();
    assert!((svg_edit.width_pt.unwrap() - width_89mm_pt).abs() < 1e-3);
    assert!((svg_edit.height_pt.unwrap() - (width_89mm_pt * 240.0 / 360.0)).abs() < 1e-3);
    let svg_edit_str = String::from_utf8(svg_edit.bytes).unwrap();
    assert!(svg_edit_str.contains("<text"), "editable SVG must contain <text> elements");

    // 2. Outlined SVG at 89 mm emits path glyphs without `<text`.
    let svg_out_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(SheetId::new("gs-89")),
        super::ExportArtifactFormat::Svg { options: SvgExportOptions { outline_text: true, ..SvgExportOptions::default() } },
    );
    let svg_out = super::export_document_artifact_with_scene_options(
        &doc,
        &svg_out_req,
        &cropped_opts,
        ExportTypography::global_default(),
        None,
        "test.svg.out",
    )
    .unwrap();
    let svg_out_str = String::from_utf8(svg_out.bytes).unwrap();
    assert!(!svg_out_str.contains("<text"), "outlined SVG must not contain <text> elements");
    assert!((svg_out.width_pt.unwrap() - width_89mm_pt).abs() < 1e-3, "crop-first then uniform scale must hit exact target width");
    assert!(svg_out.height_pt.unwrap() > 0.0);

    // 3. Cropped PDF & PNG & Layout SVG match recompiled cropped dimensions.
    let pdf_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(SheetId::new("gs-89")),
        super::ExportArtifactFormat::Pdf { options: PdfExportOptions::default(), all_graphs: false, sheet_ids: None },
    );
    let pdf_art =
        super::export_document_artifact_with_scene_options(&doc, &pdf_req, &cropped_opts, ExportTypography::global_default(), None, "test.pdf")
            .unwrap();
    assert!((pdf_art.width_pt.unwrap() - svg_out.width_pt.unwrap()).abs() < 1e-3);
    assert!((pdf_art.height_pt.unwrap() - svg_out.height_pt.unwrap()).abs() < 1e-3);

    let layout_svg_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(SheetId::new("ls-89")),
        super::ExportArtifactFormat::Svg { options: SvgExportOptions::default() },
    );
    let layout_cropped = super::export_document_artifact_with_scene_options(
        &doc,
        &layout_svg_req,
        &super::ExportSceneOptions { crop_to_content: true, crop_margin_pt: Some(4.0), target_width_pt: Some(width_89mm_pt) },
        ExportTypography::global_default(),
        None,
        "test.layout.svg",
    )
    .unwrap();
    assert!((layout_cropped.width_pt.unwrap() - width_89mm_pt).abs() < 1e-3, "crop-first then uniform scale must hit exact target width on layouts");

    // 4. Invalid target_width_pt and crop_margin_pt are rejected cleanly.
    let bad_w = super::compile_visual_scene_for_export_with_options(
        &doc,
        &SheetId::new("gs-89"),
        ExportTypography::global_default(),
        &super::ExportSceneOptions { target_width_pt: Some(1.0), ..Default::default() },
    );
    assert_eq!(bad_w.unwrap_err().code, ErrorCode::BadInput);
    let bad_m = super::compile_visual_scene_for_export_with_options(
        &doc,
        &SheetId::new("gs-89"),
        ExportTypography::global_default(),
        &super::ExportSceneOptions { crop_to_content: true, crop_margin_pt: Some(-1.0), target_width_pt: None },
    );
    assert_eq!(bad_m.unwrap_err().code, ErrorCode::BadInput);

    // 5. Source GraphSheet and LayoutSheet remain completely untouched.
    assert_eq!(doc.graph_sheet(&SheetId::new("gs-89")).unwrap().spec.canvas_size_pt, gs.spec.canvas_size_pt);
    assert_eq!(doc.layout_sheet(&SheetId::new("ls-89")).unwrap().spec, ls.spec);
}

#[test]
fn preview_and_publication_89mm_parity_svg_pdf_png_companion_and_docx_reading_order() {
    use curvebook_chart::{FigureCompanion, compile_graph};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, CaptionBindingTarget, CaptionSpan, CaptionSpanKind, Cell, DataSheet,
        ErrorBarMetric, ErrorBarSpec, FigureCaptionSpec, GraphSheet, MultiplicitySpec, OneWayAnovaSpec, PairwiseBracketSpec,
        PairwiseComparisonRecord, ProjectDocument, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    // Build mixed-interval XY figure with a signed 4 nM gap at X = 2 h (14 - 10 = 4 nM).
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy");
    xy.data_sets[0].title = String::from("Treated");
    xy.data_sets[1].title = String::from("Control");
    for (r, (x, a, b)) in [(1.0, 12.0, 10.0), (2.0, 14.0, 10.0), (3.0, 16.0, 11.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(a);
        xy.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds = DataSheet::new(SheetId::new("ds-pub"), "Assay", TableArchetype::Xy(xy)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("gs-pub"), &ds).expect("gs");
    gs.title = String::from("Response Panel");
    gs.spec.x_axis.title = String::from("Time (h)");
    gs.spec.y_axis.title = String::from("Concentration (nM)");
    // Mixed intervals (R38.12): series 0 SD, series 1 95% CI.
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    gs.spec.series[1].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });

    // Linked comparison family of 10 with only 3 shown (R38.13).
    let an = AnalysisSpec::new(
        SheetId::new("res-pub"),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: MultiplicitySpec::default(), ..OneWayAnovaSpec::default() }),
    )
    .expect("an");
    let mut rs = ResultSheet::new(an).expect("rs");
    rs.status = ResultStatus::UpToDate;
    rs.pairwise_comparisons = (0..10)
        .map(|i| PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Treated"),
            label_b: String::from("Control"),
            estimate_diff: Some(4.0),
            raw_p_or_q: 0.01 + (i as f64) * 0.005,
            is_fdr_q: false,
            significant: i < 3,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        })
        .collect();
    gs.spec.comparisons = (0..3)
        .map(|_| PairwiseBracketSpec {
            result_sheet_id: rs.id.clone(),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: true,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        })
        .collect();

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(rs).expect("add rs");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    // 1. Preview scene stays invariant while companion builds cleanly.
    let preview_before = compile_graph(&gs, &doc).expect("preview compile");
    let companion = FigureCompanion::build(&gs, &preview_before, &doc, 7);
    let preview_after = compile_graph(&gs, &doc).expect("preview recompile");
    assert_eq!(preview_before.primitives, preview_after.primitives);
    assert!(!companion.standalone_labels_restored);
    assert!(companion.caption.contains("3 of 10 comparisons shown"), "caption missing subset rule: {}", companion.caption);
    let detached = companion.to_companion_text();
    assert!(detached.contains("Figure ID: gs-pub") && detached.contains("Revision: 7"));
    assert!(detached.contains("4 nM"), "detached companion missing signed 4 nM gap:\n{detached}");
    assert!(detached.contains("14") && detached.contains("10"), "detached companion missing exact values:\n{detached}");
    let json_text = serde_json::to_string_pretty(&companion).expect("json");
    assert!(json_text.contains("\"figure_id\": \"gs-pub\""));

    // CB-2126: an edited caption is the caption readers get, with linked facts at their current value.
    let mut edited_gs = gs.clone();
    let linked = |clause_key: &str, label: &str, group_index: usize| CaptionSpan {
        id: clause_key.to_owned(),
        kind: CaptionSpanKind::LinkedClause {
            clause_key: clause_key.to_owned(),
            binding: CaptionBindingTarget::Group { source_sheet_id: SheetId::new("ds-pub"), group_index, expected_label: Some(label.to_owned()) },
            last_value: Some(String::from("Treated (n = 99)")),
            required_qualification: false,
        },
    };
    let prose =
        CaptionSpan { id: String::from("prose:0"), kind: CaptionSpanKind::AuthorProse { text: String::from("Cells were starved overnight.") } };
    edited_gs.spec.caption = Some(FigureCaptionSpec {
        spans: vec![prose, linked("group_count:0", "Treated", 0), linked("group_count:1", "Placebo", 1)],
        auto_generated: false,
    });
    let edited = FigureCompanion::build(&edited_gs, &preview_before, &doc, 7).caption;
    assert!(edited.starts_with("Cells were starved overnight. Treated (n = 3) [source removed]"), "{edited}");
    assert!(edited.contains("3 of 10 comparisons shown"), "a required fact left out by the author is added back: {edited}");

    // 2. Broken R38.9 caption binding forces standalone_labels_restored == true.
    let mut broken_gs = gs.clone();
    broken_gs.spec.caption = Some(FigureCaptionSpec {
        spans: vec![CaptionSpan {
            id: String::from("c-broken"),
            kind: CaptionSpanKind::LinkedClause {
                clause_key: String::from("group_count:0"),
                binding: CaptionBindingTarget::Broken { reason: String::from("deleted"), former_sheet_id: None, former_group_index: None },
                last_value: Some(String::from("3")),
                required_qualification: true,
            },
        }],
        auto_generated: false,
    });
    let broken_comp = FigureCompanion::build(&broken_gs, &preview_before, &doc, 8);
    assert!(broken_comp.standalone_labels_restored, "poisoned caption must restore standalone labels");

    // 3. Scaled 89 mm export parity across SVG, PDF, PNG, and DOCX.
    use curvebook_pdf::PdfExportOptions;
    use curvebook_svg::SvgExportOptions;
    use curvebook_text::ExportTypography;

    let w_89_pt = 89.0 * (72.0 / 25.4);
    let scene_opts = super::ExportSceneOptions { crop_to_content: false, crop_margin_pt: None, target_width_pt: Some(w_89_pt) };
    let svg_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(gs.id.clone()),
        super::ExportArtifactFormat::Svg { options: SvgExportOptions::default() },
    );
    let svg_art =
        super::export_document_artifact_with_scene_options(&doc, &svg_req, &scene_opts, ExportTypography::global_default(), None, "test.pub.svg")
            .expect("svg");
    let svg_str = std::str::from_utf8(&svg_art.bytes).expect("svg utf8");
    assert!(svg_str.contains("<svg") && svg_str.contains("</svg>"));
    assert!((svg_art.width_pt.expect("svg w") - w_89_pt).abs() < 0.25);

    let pdf_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(gs.id.clone()),
        super::ExportArtifactFormat::Pdf { options: PdfExportOptions::default(), all_graphs: false, sheet_ids: None },
    );
    let pdf_art =
        super::export_document_artifact_with_scene_options(&doc, &pdf_req, &scene_opts, ExportTypography::global_default(), None, "test.pub.pdf")
            .expect("pdf");
    assert!(pdf_art.bytes.starts_with(b"%PDF-"));
    assert!((pdf_art.width_pt.expect("pdf w") - w_89_pt).abs() < 0.25);

    let png_req = super::ExportArtifactRequest::new(
        super::ExportTarget::Explicit(gs.id.clone()),
        super::ExportArtifactFormat::Png {
            width_px: None,
            height_px: None,
            dpi: Some(300),
            sizing: super::RasterSizingPolicy::StrictLimits,
            transparent_bg: false,
            grayscale: false,
        },
    );
    let png_art =
        super::export_document_artifact_with_scene_options(&doc, &png_req, &scene_opts, ExportTypography::global_default(), None, "test.pub.png")
            .expect("png");
    assert!(png_art.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!((png_art.width_pt.expect("png w") - w_89_pt).abs() < 0.25);

    let docx_art = super::ooxml::export_docx_artifact_with_typography(
        &doc,
        &super::DocxExportRequest {
            figure_sheet_ids: vec![gs.id.clone()],
            result_sheet_ids: vec![],
            include_methods: false,
            methods_scope: crate::methods_report::ReportScope::Methods,
            title: Some(String::from("Publication Parity")),
            vector_format: curvebook_format::OoxmlVectorFormat::PngWithSvg,
            outline_text: false,
            dpi: 300,
        },
        false,
        ExportTypography::global_default(),
        &scene_opts,
        None,
        "test",
    )
    .expect("docx");
    let zip = curvebook_format::ZipArchive::from_bytes(&docx_art.bytes).expect("open docx zip");
    let doc_xml = std::str::from_utf8(zip.get("word/document.xml").expect("word/document.xml")).expect("utf8");
    let pos_drawing = doc_xml.find("<w:drawing>").expect("drawing present");
    let pos_caption = doc_xml.find("Figure 1.").expect("caption present");
    let pos_desc = pos_caption
        + doc_xml
            .get(pos_caption..)
            .expect("slice after caption")
            .find("Signed gaps:")
            .expect("meaningful description paragraph present after caption");
    let pos_table = doc_xml.find("<w:tbl>").expect("exact-value table present");
    assert!(pos_drawing < pos_caption && pos_caption < pos_desc && pos_desc < pos_table, "DOCX reading order violated in:\n{doc_xml}");
    let drawing_slice = doc_xml.get(pos_drawing..pos_caption).expect("drawing slice");
    assert!(
        drawing_slice.contains("descr=\"Figure: Response Panel.") && drawing_slice.contains("4 nM"),
        "DOCX drawing descr must carry meaningful description with signed 4 nM gap:\n{drawing_slice}"
    );
    assert!(doc_xml.contains("3 of 10 comparisons shown"), "DOCX caption missing subset rule");
    assert!(doc_xml.contains("4 nM"), "DOCX description missing signed 4 nM gap");
    assert!(!doc_xml.contains("descr=\"Response Panel\""), "DOCX image descr must not fall back to bare display name");
    let tbl_slice = doc_xml.get(pos_table..).expect("table slice");
    assert!(tbl_slice.contains("Treated") && tbl_slice.contains("Control") && tbl_slice.contains("14"), "DOCX exact-value table missing source rows");
}

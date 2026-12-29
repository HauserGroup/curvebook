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
        (
            "tidy",
            ExportOptionApplicability { tidy: true, ..Default::default() },
            &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv],
        ),
        (
            "tab_id",
            ExportOptionApplicability { tab_id: true, ..Default::default() },
            &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv],
        ),
        (
            "tab_index",
            ExportOptionApplicability { tab_index: true, ..Default::default() },
            &[DocumentExportFormat::Csv, DocumentExportFormat::Tsv],
        ),
        (
            "pretty",
            ExportOptionApplicability { pretty: true, ..Default::default() },
            &[DocumentExportFormat::Svg, DocumentExportFormat::Json],
        ),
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

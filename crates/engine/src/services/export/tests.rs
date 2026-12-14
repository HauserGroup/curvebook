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
    let req =
        super::ExportArtifactRequest { target: super::ExportTarget::Explicit(gs.id), format: super::ExportArtifactFormat::Svg { options: opts } };
    let artifact = super::export_document_artifact(&doc, &req, None, "export.svg").unwrap();
    if !curvebook_svg::has_embeddable_bundled_fonts() {
        assert!(
            artifact.warnings.iter().any(|w| w.code == "svg_embed_fonts_unavailable"),
            "expected svg_embed_fonts_unavailable warning when bundled fonts are absent: {:?}",
            artifact.warnings
        );
    }
}

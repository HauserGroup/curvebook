//! Export option parsing, DPI/codec validation, and TrueType font validation.

use std::path::Path;

use curvebook_doc::{ErrorCode, ProjectDocument, ResultStatus, SheetId};
use curvebook_format::{CsvOptions, OoxmlVectorFormat, PptxSlideSize};
use curvebook_pdf::{PdfColorSpace, PdfExportOptions, PdfVersion};
use curvebook_render::{DEFAULT_JPEG_QUALITY, TiffCompression};
use curvebook_svg::SvgExportOptions;
use curvebook_text::{TrueTypeFontInfo, parse_truetype_font_info};
use serde_json::{Value, json};

use crate::methods_report::ReportScope;
use crate::{EngineError, ExternalPathPolicy};

use super::{
    DEFAULT_EXPORT_DPI, DEFAULT_PREVIEW_DPI, DocumentExportFormat, DocxExportRequest, EmfSheetKind, ExportArtifactFormat, ExportArtifactRequest,
    ExportTarget, MAX_FONT_FILE_BYTES, MAX_RASTER_DPI, MIN_RASTER_DPI, PptxExportRequest, RasterSizingPolicy,
    resolve_csv_export_target_with_tab_index,
};

/// Explicit format-specific export options supplied by a caller, used to refuse inapplicable
/// options for a target [`DocumentExportFormat`] (or non-document/project export format when
/// `format` is `None`) with [`ErrorCode::BadInput`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportOptionApplicability {
    /// Caller explicitly passed `transparent_bg: true`.
    pub transparent_bg: bool,
    /// Caller explicitly passed `grayscale: true`.
    pub grayscale: bool,
    /// Caller explicitly supplied `jpeg_quality`.
    pub jpeg_quality: bool,
    /// Caller explicitly supplied `tiff_compression`.
    pub tiff_compression: bool,
    /// Caller explicitly supplied `dpi`.
    pub dpi: bool,
    /// Caller explicitly supplied `width_px`.
    pub width_px: bool,
    /// Caller explicitly supplied `height_px`.
    pub height_px: bool,
    /// Caller explicitly supplied `svg_precision`.
    pub svg_precision: bool,
    /// Caller explicitly passed `svg_outline_text: true`.
    pub svg_outline_text: bool,
    /// Caller explicitly supplied `pdf_color_space` (or `color_space`).
    pub pdf_color_space: bool,
    /// Caller explicitly supplied `pdf_version`.
    pub pdf_version: bool,
    /// Caller explicitly passed `pdf_outline_text: true`.
    pub pdf_outline_text: bool,
    /// Caller explicitly supplied `ttf_font`.
    pub ttf_font: bool,
    /// Caller explicitly passed `all_graphs: true` (or `all: true`).
    pub all_graphs: bool,
    /// Caller explicitly supplied `csv_delimiter`.
    pub csv_delimiter: bool,
    /// Caller explicitly supplied `excluded_mode`.
    pub excluded_mode: bool,
    /// Caller explicitly supplied `include_column_titles`.
    pub include_column_titles: bool,
    /// Caller explicitly supplied `tidy`.
    pub tidy: bool,
    /// Caller explicitly supplied `tab_id`.
    pub tab_id: bool,
    /// Caller explicitly supplied `tab_index`.
    pub tab_index: bool,
    /// Caller explicitly supplied `pretty`.
    pub pretty: bool,
}

impl ExportOptionApplicability {
    /// Validate that every explicitly supplied format-specific option applies to `format`
    /// (`None` for whole-project/interchange formats such as `.curvebook`, `.pzfx`, or `.prism`).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::BadInput`] and `details.pointer` pointing to the
    /// first inapplicable option.
    pub fn validate(&self, format: Option<DocumentExportFormat>, format_label: &str) -> Result<(), EngineError> {
        let is_raster = matches!(format, Some(DocumentExportFormat::Png | DocumentExportFormat::Tiff | DocumentExportFormat::Jpg));
        let is_dpi_capable = matches!(
            format,
            Some(
                DocumentExportFormat::Png
                    | DocumentExportFormat::Tiff
                    | DocumentExportFormat::Jpg
                    | DocumentExportFormat::Pptx
                    | DocumentExportFormat::Docx
            )
        );
        let is_svg = format == Some(DocumentExportFormat::Svg);
        let is_pdf = format == Some(DocumentExportFormat::Pdf);
        let is_tiff = format == Some(DocumentExportFormat::Tiff);
        let is_jpg = format == Some(DocumentExportFormat::Jpg);
        let is_delimited = matches!(format, Some(DocumentExportFormat::Csv | DocumentExportFormat::Tsv));
        let is_pretty_capable = matches!(format, Some(DocumentExportFormat::Svg | DocumentExportFormat::Json));
        let is_transparent_capable = matches!(format, Some(DocumentExportFormat::Svg | DocumentExportFormat::Png | DocumentExportFormat::Tiff));

        let checks: [(&str, bool, bool, &str); 21] = [
            ("transparent_bg", self.transparent_bg, is_transparent_capable, "`svg`, `png`, and `tiff`"),
            ("grayscale", self.grayscale, is_raster, "`png`, `tiff`, and `jpg`"),
            ("jpeg_quality", self.jpeg_quality, is_jpg, "`jpg`"),
            ("tiff_compression", self.tiff_compression, is_tiff, "`tiff`"),
            ("dpi", self.dpi, is_dpi_capable, "`png`, `tiff`, `jpg`, `pptx`, and `docx`"),
            ("width_px", self.width_px, is_raster, "`png`, `tiff`, and `jpg`"),
            ("height_px", self.height_px, is_raster, "`png`, `tiff`, and `jpg`"),
            ("svg_precision", self.svg_precision, is_svg, "`svg`"),
            ("svg_outline_text", self.svg_outline_text, is_svg, "`svg`"),
            ("pdf_color_space", self.pdf_color_space, is_pdf, "`pdf`"),
            ("pdf_version", self.pdf_version, is_pdf, "`pdf`"),
            ("pdf_outline_text", self.pdf_outline_text, is_pdf, "`pdf`"),
            ("ttf_font", self.ttf_font, is_pdf, "`pdf`"),
            ("all_graphs", self.all_graphs, is_pdf, "`pdf`"),
            ("csv_delimiter", self.csv_delimiter, is_delimited, "`csv` and `tsv`"),
            ("excluded_mode", self.excluded_mode, is_delimited, "`csv` and `tsv`"),
            ("include_column_titles", self.include_column_titles, is_delimited, "`csv` and `tsv`"),
            ("tidy", self.tidy, is_delimited, "`csv` and `tsv`"),
            ("tab_id", self.tab_id, is_delimited, "`csv` and `tsv`"),
            ("tab_index", self.tab_index, is_delimited, "`csv` and `tsv`"),
            ("pretty", self.pretty, is_pretty_capable, "`svg` and `json`"),
        ];

        for (option, supplied, supported, allowed_formats) in checks {
            if supplied && !supported {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("`{option}` is not supported for `{format_label}` exports; only {allowed_formats} support `{option}`"),
                )
                .with_details(json!({
                    "pointer": format!("/{option}"),
                    "option": option,
                    "format": format_label,
                }))
                .with_remediation(format!("Omit `{option}` or export as {allowed_formats}.")));
            }
        }
        Ok(())
    }
}

/// Format-agnostic export configuration assembled before building an [`ExportArtifactRequest`].
#[derive(Debug, Clone)]
pub struct ExportOptionsSpec {
    /// Selected artifact format.
    pub format: DocumentExportFormat,
    /// Explicit sheet ID (or `None` for active/auto target selection).
    pub sheet_id: Option<SheetId>,
    /// Pretty-print SVG/JSON output.
    pub pretty: bool,
    /// Emit tidy long-form CSV for result sheets.
    pub tidy: bool,
    /// Optional result tab ID (requires `tidy == false`).
    pub tab_id: Option<String>,
    /// Optional zero-based result tab index (requires `tidy == false`).
    pub tab_index: Option<usize>,
    /// Explicit CSV/TSV delimiter override.
    pub csv_options: Option<CsvOptions>,
    /// Optional SVG coordinate precision (`1..=8`).
    pub svg_precision: Option<u8>,
    /// Convert SVG text spans into glyph outline paths.
    pub svg_outline_text: bool,
    /// PDF color space.
    pub pdf_color_space: PdfColorSpace,
    /// PDF specification version (`1.4` or `1.7`).
    pub pdf_version: PdfVersion,
    /// Convert PDF text spans into glyph outline paths.
    pub pdf_outline_text: bool,
    /// Optional PDF document title metadata.
    pub pdf_title: Option<String>,
    /// Optional validated SFNT TrueType font bytes for PDF embedding.
    pub embedded_ttf_font: Option<Vec<u8>>,
    /// Export every graph and layout sheet into a multi-page PDF.
    pub all_graphs: bool,
    /// Explicit ordered sheet IDs for multi-page PDF export.
    pub pdf_sheet_ids: Option<Vec<SheetId>>,
    /// Optional explicit raster width in pixels.
    pub width_px: Option<u32>,
    /// Optional explicit raster height in pixels.
    pub height_px: Option<u32>,
    /// Optional raster DPI.
    pub dpi: Option<u16>,
    /// TIFF compression codec.
    pub tiff_compression: TiffCompression,
    /// Raster sizing policy (`StrictLimits` vs `CapToLimits`).
    pub sizing: RasterSizingPolicy,
    /// Use a transparent (`alpha = 0`) sheet canvas background for SVG, PNG, and TIFF exports.
    pub transparent_bg: bool,
    /// Convert raster output (PNG/TIFF/JPG) to grayscale when `true`.
    pub grayscale: bool,
    /// Optional JPEG quality (`1..=100`, default `92`).
    pub jpeg_quality: Option<u8>,
    /// Optional EMF sheet-kind restriction.
    pub emf_require_kind: Option<EmfSheetKind>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted
    /// curves, missing images, or preflight issues) occur.
    pub strict: bool,
}

impl ExportOptionsSpec {
    /// Construct default export options for `format` (capped preview defaults).
    #[must_use]
    pub const fn new(format: DocumentExportFormat) -> Self {
        Self {
            format,
            sheet_id: None,
            pretty: true,
            tidy: true,
            tab_id: None,
            tab_index: None,
            csv_options: None,
            svg_precision: None,
            svg_outline_text: false,
            pdf_color_space: PdfColorSpace::Srgb,
            pdf_version: PdfVersion::Pdf17,
            pdf_outline_text: false,
            pdf_title: None,
            embedded_ttf_font: None,
            all_graphs: false,
            pdf_sheet_ids: None,
            width_px: None,
            height_px: None,
            dpi: None,
            tiff_compression: TiffCompression::Lzw,
            sizing: RasterSizingPolicy::CapToLimits { default_dpi: DEFAULT_PREVIEW_DPI },
            transparent_bg: false,
            grayscale: false,
            jpeg_quality: None,
            emf_require_kind: None,
            strict: false,
        }
    }

    /// Assemble an [`ExportArtifactRequest`] against `doc`, resolving CSV/TSV target sheets cleanly.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `tidy` conflicts with `tab_id`/`tab_index`,
    /// or [`ErrorCode::NotFound`] if a requested `tab_id` does not exist on any result sheet.
    pub fn into_artifact_request(
        self,
        doc: &ProjectDocument,
        prefer_result_when_active_non_tabular: bool,
    ) -> Result<ExportArtifactRequest, EngineError> {
        if self.tidy && (self.tab_id.is_some() || self.tab_index.is_some()) {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "export `tidy: true` cannot be combined with `tab_id` or `tab_index`; omit `tidy` or pass `tidy: false` to export a specific tab",
            ));
        }
        let default_target = ExportTarget::AutoOrExplicit(self.sheet_id.clone());
        let (target, artifact_format) = match self.format {
            DocumentExportFormat::Svg => {
                let mut options = SvgExportOptions {
                    pretty: self.pretty,
                    outline_text: self.svg_outline_text,
                    transparent_bg: self.transparent_bg,
                    ..SvgExportOptions::default()
                };
                if let Some(p) = self.svg_precision {
                    options.precision = p;
                }
                (default_target, ExportArtifactFormat::Svg { options })
            }
            DocumentExportFormat::Pdf => (
                default_target,
                ExportArtifactFormat::Pdf {
                    options: PdfExportOptions {
                        color_space: self.pdf_color_space,
                        version: self.pdf_version,
                        outline_text: self.pdf_outline_text,
                        title: self.pdf_title,
                        embedded_truetype_font: self.embedded_ttf_font,
                        ..PdfExportOptions::default()
                    },
                    all_graphs: self.all_graphs,
                    sheet_ids: self.pdf_sheet_ids,
                },
            ),
            DocumentExportFormat::Emf => (default_target, ExportArtifactFormat::Emf { require_kind: self.emf_require_kind }),
            DocumentExportFormat::Png => (
                default_target,
                ExportArtifactFormat::Png {
                    width_px: self.width_px,
                    height_px: self.height_px,
                    dpi: self.dpi,
                    sizing: self.sizing,
                    transparent_bg: self.transparent_bg,
                    grayscale: self.grayscale,
                },
            ),
            DocumentExportFormat::Tiff => (
                default_target,
                ExportArtifactFormat::Tiff {
                    width_px: self.width_px,
                    height_px: self.height_px,
                    dpi: self.dpi,
                    compression: self.tiff_compression,
                    sizing: self.sizing,
                    transparent_bg: self.transparent_bg,
                    grayscale: self.grayscale,
                },
            ),
            DocumentExportFormat::Jpg => (
                default_target,
                ExportArtifactFormat::Jpg {
                    width_px: self.width_px,
                    height_px: self.height_px,
                    dpi: self.dpi,
                    quality: self.jpeg_quality.unwrap_or(DEFAULT_JPEG_QUALITY),
                    sizing: self.sizing,
                    grayscale: self.grayscale,
                },
            ),
            DocumentExportFormat::Csv => (
                resolve_csv_export_target_with_tab_index(
                    doc,
                    self.sheet_id.as_ref(),
                    self.tab_id.as_deref(),
                    self.tab_index,
                    prefer_result_when_active_non_tabular,
                )?,
                ExportArtifactFormat::Csv {
                    options: self.csv_options.unwrap_or_else(CsvOptions::csv),
                    tab_id: self.tab_id,
                    tab_index: self.tab_index,
                    tidy: self.tidy,
                },
            ),
            DocumentExportFormat::Tsv => (
                resolve_csv_export_target_with_tab_index(
                    doc,
                    self.sheet_id.as_ref(),
                    self.tab_id.as_deref(),
                    self.tab_index,
                    prefer_result_when_active_non_tabular,
                )?,
                ExportArtifactFormat::Csv {
                    options: self.csv_options.unwrap_or_else(CsvOptions::tsv),
                    tab_id: self.tab_id,
                    tab_index: self.tab_index,
                    tidy: self.tidy,
                },
            ),
            DocumentExportFormat::Json => (default_target, ExportArtifactFormat::Json { pretty: self.pretty }),
            DocumentExportFormat::Pptx => {
                let sheet_ids = match self.sheet_id {
                    Some(id) => vec![id],
                    None => doc.graph_sheets.iter().map(|g| g.id.clone()).chain(doc.layout_sheets.iter().map(|l| l.id.clone())).collect(),
                };
                (
                    ExportTarget::AutoOrExplicit(None),
                    ExportArtifactFormat::Pptx(PptxExportRequest {
                        sheet_ids,
                        slide_size: PptxSlideSize::Widescreen16x9,
                        include_titles: true,
                        vector_format: OoxmlVectorFormat::PngWithSvg,
                        outline_text: true,
                        dpi: self.dpi.unwrap_or(DEFAULT_EXPORT_DPI),
                        title: self.pdf_title,
                    }),
                )
            }
            DocumentExportFormat::Docx => {
                let (figure_sheet_ids, result_sheet_ids, include_methods) = if let Some(id) = self.sheet_id {
                    if doc.graph_sheet(&id).is_some() || doc.layout_sheet(&id).is_some() {
                        (vec![id], Vec::new(), false)
                    } else if doc.result_sheet(&id).is_some() {
                        (Vec::new(), vec![id], true)
                    } else {
                        return Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{id}` is not a graph, layout, or result sheet"))
                            .with_details(json!({ "sheet_id": id.as_str() })));
                    }
                } else {
                    let figs: Vec<SheetId> =
                        doc.graph_sheets.iter().map(|g| g.id.clone()).chain(doc.layout_sheets.iter().map(|l| l.id.clone())).collect();
                    let results: Vec<SheetId> =
                        doc.result_sheets.iter().filter(|r| !matches!(r.status, ResultStatus::Failed { .. })).map(|r| r.id.clone()).collect();
                    let has_results = !results.is_empty();
                    (figs, results, has_results)
                };
                (
                    ExportTarget::AutoOrExplicit(None),
                    ExportArtifactFormat::Docx(DocxExportRequest {
                        figure_sheet_ids,
                        result_sheet_ids,
                        include_methods,
                        methods_scope: ReportScope::Methods,
                        title: self.pdf_title,
                        vector_format: OoxmlVectorFormat::PngWithSvg,
                        outline_text: true,
                        dpi: self.dpi.unwrap_or(DEFAULT_EXPORT_DPI),
                    }),
                )
            }
        };
        Ok(ExportArtifactRequest { target, format: artifact_format, strict: self.strict })
    }
}

/// Parse a PDF specification version string (`1.4` or `1.7`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported PDF version strings.
pub fn parse_pdf_version(raw: &str) -> Result<PdfVersion, EngineError> {
    match raw.trim() {
        "1.4" => Ok(PdfVersion::Pdf14),
        "1.7" => Ok(PdfVersion::Pdf17),
        other => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported pdf_version '{other}' (expected '1.4' or '1.7')"))
            .with_remediation("Use `1.4` or `1.7`.")
            .with_details(json!({ "pointer": "/pdf_version", "pdf_version": other }))),
    }
}

/// Canonical string representation of a [`PdfVersion`].
#[must_use]
pub const fn pdf_version_str(version: PdfVersion) -> &'static str {
    match version {
        PdfVersion::Pdf14 => "1.4",
        PdfVersion::Pdf17 => "1.7",
    }
}

/// Parse a PDF color space token (`srgb`, `rgb`, `cmyk`, `grayscale`, `gray`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported color spaces.
pub fn parse_pdf_color_space(raw: &str) -> Result<PdfColorSpace, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "srgb" | "rgb" => Ok(PdfColorSpace::Srgb),
        "cmyk" => Ok(PdfColorSpace::Cmyk),
        "grayscale" | "gray" => Ok(PdfColorSpace::Grayscale),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported pdf_color_space '{raw}'"))
            .with_remediation("Use `srgb`, `cmyk`, or `grayscale`.")
            .with_details(json!({ "pointer": "/pdf_color_space", "pdf_color_space": raw }))),
    }
}

/// Canonical lowercase string representation of a [`PdfColorSpace`].
#[must_use]
pub const fn pdf_color_space_str(color_space: PdfColorSpace) -> &'static str {
    match color_space {
        PdfColorSpace::Srgb => "srgb",
        PdfColorSpace::Cmyk => "cmyk",
        PdfColorSpace::Grayscale => "grayscale",
    }
}

/// Parse a TIFF compression codec token (`none`, `deflate`, `lzw`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported compression codecs.
pub fn parse_tiff_compression(raw: &str) -> Result<TiffCompression, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "none" => Ok(TiffCompression::None),
        "deflate" => Ok(TiffCompression::Deflate),
        "lzw" => Ok(TiffCompression::Lzw),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported tiff_compression '{raw}'"))
            .with_remediation("Use `none`, `deflate`, or `lzw`.")
            .with_details(json!({ "pointer": "/tiff_compression", "tiff_compression": raw }))),
    }
}

/// Parse an OOXML vector embedding format token (`svg`, `emf`, or `png`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported format strings.
pub fn parse_ooxml_vector_format(raw: Option<&str>) -> Result<OoxmlVectorFormat, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("svg" | "png_with_svg" | "svg_with_png") => Ok(OoxmlVectorFormat::PngWithSvg),
        Some("emf") => Ok(OoxmlVectorFormat::Emf),
        Some("png" | "png_only") => Ok(OoxmlVectorFormat::PngOnly),
        Some(other) => {
            Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported vector_format `{other}` (expected `svg`, `emf`, or `png`)"))
                .with_remediation("Use `svg` (default), `emf`, or `png`.")
                .with_details(json!({ "pointer": "/vector_format", "vector_format": other })))
        }
    }
}

/// Canonical lowercase string representation of an [`OoxmlVectorFormat`].
#[must_use]
pub const fn ooxml_vector_format_str(fmt: OoxmlVectorFormat) -> &'static str {
    match fmt {
        OoxmlVectorFormat::PngWithSvg => "svg",
        OoxmlVectorFormat::Emf => "emf",
        OoxmlVectorFormat::PngOnly => "png",
    }
}

/// Parse a PowerPoint slide aspect ratio token (`16:9` default or `4:3`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported slide sizes.
pub fn parse_pptx_slide_size(raw: Option<&str>) -> Result<PptxSlideSize, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("16:9" | "widescreen") => Ok(PptxSlideSize::Widescreen16x9),
        Some("4:3" | "standard") => Ok(PptxSlideSize::Standard4x3),
        Some(other) => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported slide_size `{other}` (expected `16:9` or `4:3`)"))
            .with_remediation("Use `16:9` (default) or `4:3`.")
            .with_details(json!({ "pointer": "/slide_size", "slide_size": other }))),
    }
}

/// Canonical string representation of a [`PptxSlideSize`].
#[must_use]
pub const fn pptx_slide_size_str(size: PptxSlideSize) -> &'static str {
    match size {
        PptxSlideSize::Widescreen16x9 => "16:9",
        PptxSlideSize::Standard4x3 => "4:3",
    }
}

/// Parse an optional methods report scope token (`methods` default or `full`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported scope strings.
pub fn parse_docx_methods_scope(raw: Option<&str>) -> Result<ReportScope, EngineError> {
    let Some(token) = raw else {
        return Ok(ReportScope::Methods);
    };
    ReportScope::from_name(token).ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, format!("unsupported methods_scope `{token}` (expected `methods` or `full`)"))
            .with_remediation("Use `methods` (default) or `full`.")
            .with_details(json!({ "pointer": "/methods_scope", "methods_scope": token }))
    })
}

/// Canonical lowercase string representation of a [`TiffCompression`] codec.
#[must_use]
pub const fn tiff_compression_str(compression: TiffCompression) -> &'static str {
    match compression {
        TiffCompression::None => "none",
        TiffCompression::Deflate => "deflate",
        TiffCompression::Lzw => "lzw",
    }
}

/// Parse an optional single-character CSV/TSV delimiter override into [`CsvOptions`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `delim` is empty or longer than one Unicode scalar.
pub fn parse_csv_delimiter_opt(delim: Option<&str>, field_name: &str) -> Result<Option<CsvOptions>, EngineError> {
    let Some(raw) = delim else {
        return Ok(None);
    };
    let mut chars = raw.chars();
    let Some(ch) = chars.next() else {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("{field_name} must not be empty")));
    };
    if chars.next().is_some() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("{field_name} must be a single character")));
    }
    let mut opts = CsvOptions::csv();
    opts.delimiter = ch;
    Ok(Some(opts))
}

/// Validate `explicit_tidy` and `tab_id` compatibility, returning the effective `tidy` boolean.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] when `explicit_tidy == Some(true)` and `tab_id.is_some()`.
pub fn resolve_tidy_flag(explicit_tidy: Option<bool>, tab_id: Option<&str>) -> Result<bool, EngineError> {
    if explicit_tidy == Some(true) && tab_id.is_some() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "export `tidy: true` cannot be combined with `tab_id`; omit `tidy` or pass `tidy: false` to export a specific tab",
        ));
    }
    Ok(explicit_tidy.unwrap_or(tab_id.is_none()))
}

/// Validate a bounded raster DPI value in `MIN_RASTER_DPI..=MAX_RASTER_DPI` (`18..=2400`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] when `dpi` falls outside `18..=2400`.
pub fn validate_dpi(dpi: u16) -> Result<u16, EngineError> {
    if !(MIN_RASTER_DPI..=MAX_RASTER_DPI).contains(&dpi) {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("dpi must be in {MIN_RASTER_DPI}..={MAX_RASTER_DPI} (got {dpi})"))
            .with_remediation(format!("Provide an integer DPI between {MIN_RASTER_DPI} and {MAX_RASTER_DPI}."))
            .with_details(json!({ "pointer": "/dpi", "dpi": dpi, "min": MIN_RASTER_DPI, "max": MAX_RASTER_DPI })));
    }
    Ok(dpi)
}

/// Parse and validate a bounded raster DPI string (`18..=2400`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if parsing fails or the value is out of range.
pub fn parse_dpi_str(raw: &str) -> Result<u16, EngineError> {
    let trimmed = raw.trim();
    let dpi: u16 = trimmed.parse().map_err(|_| {
        EngineError::with_code(ErrorCode::BadInput, format!("invalid --dpi `{raw}` (expected integer in {MIN_RASTER_DPI}..={MAX_RASTER_DPI})"))
            .with_details(json!({ "pointer": "/dpi" }))
    })?;
    validate_dpi(dpi)
}

/// Parse an optional JSON `dpi` value (`None` / `null` -> `Ok(None)`) in `18..=2400`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if non-null and not an integer in `18..=2400`.
pub fn parse_dpi_opt(val: Option<&Value>) -> Result<Option<u16>, EngineError> {
    let Some(v) = val else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    let Some(num) = v.as_u64() else {
        return Err(
            EngineError::with_code(ErrorCode::BadInput, "parameter \"dpi\" must be a positive integer").with_details(json!({ "pointer": "/dpi" }))
        );
    };
    let parsed = u16::try_from(num).map_err(|_| {
        EngineError::with_code(ErrorCode::BadInput, format!("parameter \"dpi\" must be in [{MIN_RASTER_DPI}, {MAX_RASTER_DPI}]"))
            .with_details(json!({ "pointer": "/dpi" }))
    })?;
    validate_dpi(parsed).map(Some)
}

/// Parse a JSON `dpi` value with `default_dpi` fallback when absent or `null`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if non-null and not an integer in `18..=2400`.
pub fn parse_dpi(val: Option<&Value>, default_dpi: u16) -> Result<u16, EngineError> {
    Ok(parse_dpi_opt(val)?.unwrap_or(default_dpi))
}

/// Validate raw TrueType SFNT bytes (`0x00010000` or `true` outlines, rejecting `OTTO`/CFF and malformed SFNT).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] when `bytes` is not a valid TrueType SFNT binary.
pub fn validate_ttf_font_bytes(bytes: &[u8], source_label: &str) -> Result<TrueTypeFontInfo, EngineError> {
    if bytes.get(0..4) == Some(b"OTTO") {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("unsupported SFNT font `{source_label}`: expected TrueType outlines (`0x00010000` or `true`), not CFF/OTTO"),
        ));
    }
    let info = parse_truetype_font_info(bytes)
        .map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("invalid TrueType font `{source_label}`: {err}")))?;
    if !matches!(bytes.get(0..4), Some([0x00, 0x01, 0x00, 0x00] | b"true")) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("unsupported SFNT font `{source_label}`: expected TrueType outlines (`0x00010000` or `true`), not CFF/OTTO"),
        ));
    }
    if !info.allows_document_embedding() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("TrueType font `{source_label}` ('{}') forbids document embedding (OS/2 fsType = 0x{:04X})", info.family_name, info.fs_type),
        ));
    }
    Ok(info)
}

/// Read and validate TrueType SFNT bytes from `path` (bounded by [`MAX_FONT_FILE_BYTES`]).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for invalid regular files or SFNT binaries,
/// [`ErrorCode::ResourceLimit`] if larger than [`MAX_FONT_FILE_BYTES`], or [`ErrorCode::IoError`]
/// on read failures.
pub fn load_validated_ttf_font_bytes(path: &Path) -> Result<Vec<u8>, EngineError> {
    let bytes = curvebook_platform::fs::read_regular_file_bytes(path, MAX_FONT_FILE_BYTES).map_err(|err| match err {
        curvebook_platform::PlatformError::InvalidPath { reason } => {
            EngineError::with_code(ErrorCode::BadInput, format!("invalid TrueType font `{}`: {reason}", path.display()))
        }
        other => EngineError::from(other),
    })?;
    let label = path.display().to_string();
    let _info = validate_ttf_font_bytes(&bytes, &label)?;
    Ok(bytes)
}

/// Read and validate TrueType SFNT bytes under an explicit [`ExternalPathPolicy`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy violations, [`ErrorCode::BadInput`]
/// for invalid SFNT binaries or non-regular files, or [`ErrorCode::ResourceLimit`] when oversized.
pub fn load_validated_ttf_font(policy: &ExternalPathPolicy, raw_path: &str) -> Result<Vec<u8>, EngineError> {
    let bytes = policy.read_binary_file(raw_path, "TrueType font", MAX_FONT_FILE_BYTES)?;
    let _info = validate_ttf_font_bytes(&bytes, raw_path)?;
    Ok(bytes)
}

//! Document artifact export services, raster/PDF/CSV option parsing, and SFNT font validation.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_chart::scene::{preflight_check_scene_for_raster, preflight_check_scene_with_typography};
use curvebook_chart::{ChartScene, ChartWarning, CompileOptions, ScenePrimitive, compile_graph_with_typography, compile_layout_with_typography};
use curvebook_doc::{CiBound, DataSheet, ErrorCode, PValueFormat, ProjectDocument, ResultCell, ResultSheet, ResultStatus, SheetId};
use curvebook_format::{
    CsvOptions, DocxDocumentInput, DocxExportOptions, DocxItem, DocxTable, DocxTextRun, ImportWarning, OoxmlFigure, OoxmlFigureImage,
    OoxmlVectorFormat, PptxExportOptions, PptxSlide, PptxSlideSize, PzfxExportWarning, ensure_result_sheet_csv_exportable, export_datasheet_to_csv,
    export_docx_bytes, export_pptx_bytes, export_result_sheet_json, result_sheet_export_warning, try_export_result_sheet_tidy_csv_with_warnings,
    try_export_result_tab_csv_with_warnings,
};
use curvebook_math::{format_exact_float, format_sig_figs_trimmed};
use curvebook_pdf::{
    MAX_PDF_PAGES, MAX_PDF_TOTAL_PRIMITIVES, PdfColorSpace, PdfExportOptions, PdfVersion, render_pdf_page_refs_with_typography,
    render_pdf_pages_with_typography, render_pdf_with_typography,
};
use curvebook_render::{
    DEFAULT_JPEG_QUALITY, MAX_RASTER_DIM_PX, MAX_RASTER_PIXELS, RenderOptions, RenderTargetSpec, TiffCompression, convert_raster_to_grayscale,
    encode_emf_with_typography, encode_jpeg, encode_png, encode_tiff, render_scene_with_options_and_typography,
};
use curvebook_svg::{SvgExportOptions, render_svg_with_typography};
use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, TrueTypeFontInfo, parse_truetype_font_info};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::methods_report::{ReportBlock, ReportScope, SoftwareAttribution, TextRun, build_methods_report_blocks};
use crate::{EngineError, ExternalPathPolicy};

/// Minimum supported raster DPI for bounded preview and CLI/MCP exports.
pub const MIN_RASTER_DPI: u16 = 18;

/// Maximum supported raster DPI for bounded preview and CLI/MCP exports.
pub const MAX_RASTER_DPI: u16 = 2400;

/// Default raster DPI used for interactive MCP and control-channel previews.
pub const DEFAULT_PREVIEW_DPI: u16 = 144;

/// Default raster DPI used for CLI publication exports.
pub const DEFAULT_EXPORT_DPI: u16 = 300;

/// Maximum TrueType SFNT font file read size (`64 MiB`).
pub const MAX_FONT_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of slides allowed in a single PowerPoint (`.pptx`) export (aligned with [`MAX_PDF_PAGES`]).
pub(crate) const MAX_PPTX_SLIDES: usize = MAX_PDF_PAGES;

/// Maximum number of embedded figures allowed in a single Word (`.docx`) export (aligned with [`MAX_PDF_PAGES`]).
pub(crate) const MAX_DOCX_FIGURES: usize = MAX_PDF_PAGES;

/// Maximum number of result tables allowed in a single Word (`.docx`) export (aligned with [`MAX_PDF_PAGES`]).
pub(crate) const MAX_DOCX_RESULT_TABLES: usize = MAX_PDF_PAGES;

/// Maximum cumulative compiled scene primitives across all figures in a single PowerPoint or Word export
/// (aligned with [`MAX_PDF_TOTAL_PRIMITIVES`]).
pub(crate) const MAX_OOXML_TOTAL_PRIMITIVES: usize = MAX_PDF_TOTAL_PRIMITIVES;

/// Honest data-only scope copy for `.pzfx` export dialogs, CLI, MCP, and docs (§4.2).
pub const PZFX_EXPORT_DATA_ONLY_NOTICE: &str =
    "`.pzfx` export saves your data tables and info sheets only. Analyses, graphs and layouts stay in your `.curvebook` project.";

/// Honest structural-conformance copy for `.pzfx` export dialogs, CLI, MCP, and docs (§6.3).
pub const PZFX_EXPORT_STRUCTURE_NOTICE: &str = "Written to match the `.pzfx` structure of real files; not tested in other applications.";

/// Honest data-only scope copy for `.prism` export dialogs, CLI, MCP, and docs (§6.3).
pub const ARCHIVE_EXPORT_DATA_ONLY_NOTICE: &str = "`.prism` export saves your data tables, info sheets, and data-sheet floating notes only. Analyses, graphs and layouts stay in your `.curvebook` project.";

/// Honest container scope copy for `.prism` export dialogs, CLI, MCP, and docs (§6.3).
pub const ARCHIVE_EXPORT_STRUCTURE_NOTICE: &str =
    "Written as open UTF-8 JSON and CSV without optional `.dt` digests or proprietary binary graph/layout blobs.";

/// Format one [`PzfxExportWarning`] into a concise single-line diagnostic string shared by engine, CLI, and MCP.
#[must_use]
pub fn format_pzfx_export_warning(warning: &PzfxExportWarning) -> String {
    if warning.source.trim().is_empty() {
        format!("[{:?}] {}", warning.kind, warning.message)
    } else {
        format!("[{:?}] {}: {}", warning.kind, warning.source, warning.message)
    }
}

/// Format one [`ImportWarning`] (including archive export warnings) into a concise single-line diagnostic string.
#[must_use]
pub fn format_import_or_archive_warning(warning: &ImportWarning) -> String {
    if warning.source.trim().is_empty() {
        format!("[{:?}] {}", warning.kind, warning.message)
    } else {
        format!("[{:?}] {}: {}", warning.kind, warning.source, warning.message)
    }
}

/// Target sheet selection strategy for [`export_document_artifact`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportTarget {
    /// Require the exact sheet identifier (returns [`ErrorCode::NotFound`] if absent or incompatible).
    Explicit(SheetId),
    /// Use the specified sheet if provided, otherwise fall back to the active sheet or first matching sheet.
    AutoOrExplicit(Option<SheetId>),
}

/// Optional sheet-kind restriction when exporting EMF vector graphics.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum EmfSheetKind {
    /// Target must be a graph sheet.
    Graph,
    /// Target must be a layout sheet.
    Layout,
}

/// Raster dimension enforcement policy for PNG and TIFF exports.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RasterSizingPolicy {
    /// Reject dimensions or DPI that exceed [`MAX_RASTER_DIM_PX`] or [`MAX_RASTER_PIXELS`] with
    /// [`ErrorCode::ResourceLimit`] (used by `export.png`, `export.tiff`, `graph.exportPng`).
    StrictLimits,
    /// Proportionally cap oversized dimensions to the bounded interactive preview budget via
    /// [`RenderTargetSpec::from_scene_capped`] (used by MCP and live-control preview/export endpoints).
    CapToLimits {
        /// Default DPI when the caller omits `dpi`.
        default_dpi: u16,
    },
}

/// Canonical export artifact format identifier shared across MCP, CLI, and live-control handlers.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DocumentExportFormat {
    /// Scalable Vector Graphics (SVG).
    Svg,
    /// Portable Document Format (PDF).
    Pdf,
    /// Windows Enhanced Metafile (EMF).
    Emf,
    /// Portable Network Graphics (PNG).
    Png,
    /// Tagged Image File Format (TIFF).
    Tiff,
    /// Joint Photographic Experts Group (JPEG).
    Jpg,
    /// Comma-separated values (CSV).
    Csv,
    /// Tab-separated values (TSV).
    Tsv,
    /// JavaScript Object Notation (JSON).
    Json,
    /// PowerPoint presentation (`.pptx`).
    Pptx,
    /// Word document (`.docx`).
    Docx,
}

impl DocumentExportFormat {
    /// Parse a case-insensitive export format token (`svg`, `pdf`, `emf`, `png`, `tiff`, `jpg`, `csv`, `tsv`, `json`, `pptx`, `docx`).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::BadInput`] for unsupported format strings.
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "svg" => Ok(Self::Svg),
            "pdf" => Ok(Self::Pdf),
            "emf" => Ok(Self::Emf),
            "png" => Ok(Self::Png),
            "tiff" => Ok(Self::Tiff),
            "jpg" | "jpeg" => Ok(Self::Jpg),
            "csv" => Ok(Self::Csv),
            "tsv" => Ok(Self::Tsv),
            "json" => Ok(Self::Json),
            "pptx" => Ok(Self::Pptx),
            "docx" => Ok(Self::Docx),
            other => Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported export format '{other}'"))
                .with_details(json!({ "pointer": "/format", "format": other }))),
        }
    }

    /// Canonical lowercase format name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Pdf => "pdf",
            Self::Emf => "emf",
            Self::Png => "png",
            Self::Tiff => "tiff",
            Self::Jpg => "jpg",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::Pptx => "pptx",
            Self::Docx => "docx",
        }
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
        Ok(ExportArtifactRequest { target, format: artifact_format })
    }
}

/// Output format and format-specific options for [`export_document_artifact`].
#[derive(Debug, Clone)]
pub enum ExportArtifactFormat {
    /// Scalable Vector Graphics (SVG) export of a graph or layout sheet.
    Svg {
        /// SVG renderer options.
        options: SvgExportOptions,
    },
    /// Single-page, explicit multi-page, or `all_graphs` PDF export.
    Pdf {
        /// PDF renderer options.
        options: PdfExportOptions,
        /// When `true` and neither an explicit target nor `sheet_ids` is set, export every graph
        /// and layout sheet in document order subject to [`MAX_PDF_PAGES`] and
        /// [`MAX_PDF_TOTAL_PRIMITIVES`].
        all_graphs: bool,
        /// Explicit ordered multi-page sheet list (overrides single-sheet target when `Some`).
        sheet_ids: Option<Vec<SheetId>>,
    },
    /// Raster PNG export of a graph or layout sheet.
    Png {
        /// Optional explicit width in pixels.
        width_px: Option<u32>,
        /// Optional explicit height in pixels.
        height_px: Option<u32>,
        /// Optional target resolution in DPI.
        dpi: Option<u16>,
        /// Dimension/pixel-budget handling policy.
        sizing: RasterSizingPolicy,
        /// Use a transparent (`alpha = 0`) sheet canvas background when `true`.
        transparent_bg: bool,
        /// Convert raster output to grayscale when `true`.
        grayscale: bool,
    },
    /// Raster TIFF export of a graph or layout sheet.
    Tiff {
        /// Optional explicit width in pixels.
        width_px: Option<u32>,
        /// Optional explicit height in pixels.
        height_px: Option<u32>,
        /// Optional target resolution in DPI.
        dpi: Option<u16>,
        /// TIFF compression codec.
        compression: TiffCompression,
        /// Dimension/pixel-budget handling policy.
        sizing: RasterSizingPolicy,
        /// Use a transparent (`alpha = 0`) sheet canvas background when `true`.
        transparent_bg: bool,
        /// Convert raster output to grayscale when `true`.
        grayscale: bool,
    },
    /// Raster JPEG export of a graph or layout sheet.
    Jpg {
        /// Optional explicit width in pixels.
        width_px: Option<u32>,
        /// Optional explicit height in pixels.
        height_px: Option<u32>,
        /// Optional target resolution in DPI.
        dpi: Option<u16>,
        /// JPEG quality (`1..=100`).
        quality: u8,
        /// Dimension/pixel-budget handling policy.
        sizing: RasterSizingPolicy,
        /// Convert raster output to grayscale when `true`.
        grayscale: bool,
    },
    /// Windows Enhanced Metafile (EMF) export of a graph or layout sheet.
    Emf {
        /// Optional strict sheet-kind requirement (`Graph` vs `Layout`).
        require_kind: Option<EmfSheetKind>,
    },
    /// Delimited CSV export of a data sheet or result sheet (guarded against failed result sheets).
    Csv {
        /// Delimiter and quoting options.
        options: CsvOptions,
        /// Optional result tab ID (requires a [`ResultSheet`] and `tidy == false`).
        tab_id: Option<String>,
        /// Optional zero-based result tab index (requires a [`ResultSheet`] and `tidy == false`).
        tab_index: Option<usize>,
        /// Emit tidy long-form CSV for result sheets when `true`.
        tidy: bool,
    },
    /// JSON export of a specific sheet or the entire [`ProjectDocument`].
    Json {
        /// Pretty-print JSON output when `true`.
        pretty: bool,
    },
    /// PowerPoint (`.pptx`) presentation export of ordered graph/layout sheets.
    Pptx(PptxExportRequest),
    /// Word (`.docx`) document export of figures, result tables, and optional methods report.
    Docx(DocxExportRequest),
}

/// Request options for PowerPoint (`.pptx`) export.
#[derive(Debug, Clone)]
pub struct PptxExportRequest {
    /// Ordered graph/layout sheet IDs (one slide per sheet).
    pub sheet_ids: Vec<SheetId>,
    /// Presentation slide dimensions (`16:9` or `4:3`).
    pub slide_size: PptxSlideSize,
    /// Include each sheet's title above the figure.
    pub include_titles: bool,
    /// Embedded vector/raster format (`svg`, `emf`, or `png`).
    pub vector_format: OoxmlVectorFormat,
    /// Outline SVG text glyphs into paths for font-independent rendering.
    pub outline_text: bool,
    /// Raster DPI for PNG fallback/bitmap rendering (`18..=2400`).
    pub dpi: u16,
    /// Optional deck title metadata.
    pub title: Option<String>,
}

/// Request options for Word (`.docx`) export.
#[derive(Debug, Clone)]
pub struct DocxExportRequest {
    /// Ordered graph/layout sheet IDs to embed as figures.
    pub figure_sheet_ids: Vec<SheetId>,
    /// Ordered result sheet IDs to export as native Word tables.
    pub result_sheet_ids: Vec<SheetId>,
    /// Include a statistical methods report section.
    pub include_methods: bool,
    /// Scope of the methods report (`Methods` or `FullReport`).
    pub methods_scope: ReportScope,
    /// Optional document title heading and metadata.
    pub title: Option<String>,
    /// Embedded vector/raster format for figures (`svg`, `emf`, or `png`).
    pub vector_format: OoxmlVectorFormat,
    /// Outline SVG text glyphs into paths for font-independent rendering.
    pub outline_text: bool,
    /// Raster DPI for PNG fallback/bitmap rendering (`18..=2400`).
    pub dpi: u16,
}

/// Request payload for [`export_document_artifact`].
#[derive(Debug, Clone)]
pub struct ExportArtifactRequest {
    /// Target sheet selection mode.
    pub target: ExportTarget,
    /// Output format and options.
    pub format: ExportArtifactFormat,
}

/// Pixel dimensions and DPI metadata for raster exports.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterMetadata {
    /// Rendered raster width in pixels.
    pub width_px: u32,
    /// Rendered raster height in pixels.
    pub height_px: u32,
    /// Target resolution in dots per inch.
    pub dpi: u16,
}

/// Rendered export artifact returned by [`export_document_artifact`].
#[derive(Debug, Clone, PartialEq)]
pub struct ExportedArtifact {
    /// Resolved sheet ID, `"all"`, `"multi-page"`, or `"project"`.
    pub target_id: String,
    /// Encoded output bytes (UTF-8 for SVG/CSV/JSON, binary for PDF/PNG/TIFF/EMF).
    pub bytes: Vec<u8>,
    /// Number of rendered pages (1 for single figures and tabular exports).
    pub page_count: usize,
    /// Scene width in typographic points for single/first visual page exports.
    pub width_pt: Option<f64>,
    /// Scene height in typographic points for single/first visual page exports.
    pub height_pt: Option<f64>,
    /// Non-fatal scene compilation warnings, such as a fitted curve omitted because its fit failed or is pending.
    pub warnings: Vec<ChartWarning>,
    /// Pixel metadata for raster exports (`Png` / `Tiff`).
    pub raster: Option<RasterMetadata>,
}

impl ExportedArtifact {
    /// Decode UTF-8 text bytes (used for SVG, CSV, and JSON exports).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::InternalError`] if `self.bytes` is not valid UTF-8.
    pub fn into_utf8_string(self) -> Result<String, EngineError> {
        String::from_utf8(self.bytes)
            .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("exported UTF-8 artifact was invalid: {err}")))
    }

    /// Atomically write `self.bytes` to `path` through `session`'s shared write guard when `path`
    /// is `Some`, refusing to overwrite the open project, native archives, or read-only files.
    ///
    /// # Errors
    /// Returns [`EngineError`] on blank paths, path-policy violations, cross-format overwrite
    /// refusal, read-only target refusal, or I/O failure.
    pub fn write_if_requested_for_session(&self, session: &crate::Session, path: Option<&str>, format_id: &'static str) -> Result<(), EngineError> {
        let Some(dest) = path else {
            return Ok(());
        };
        if dest.trim().is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "`path` must not be empty")
                .with_remediation("Provide a non-empty destination file path or omit `path` to return exported bytes inline.")
                .with_details(json!({ "pointer": "/path" })));
        }
        let _ = session.write_guarded_export(dest, &self.bytes, format_id)?;
        Ok(())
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

/// Find a sheet ID by exact ID, exact title, or case-insensitive title match.
pub fn find_sheet_id_by_name<T>(items: &[T], needle: &str, id_of: impl Fn(&T) -> &SheetId, title_of: impl Fn(&T) -> &str) -> Option<SheetId> {
    items
        .iter()
        .find(|item| id_of(item).as_str() == needle)
        .or_else(|| items.iter().find(|item| title_of(item) == needle))
        .or_else(|| items.iter().find(|item| title_of(item).eq_ignore_ascii_case(needle)))
        .map(id_of)
        .cloned()
}

/// Resolve a graph or layout sheet by ID or title, or fall back to the primary figure in `doc`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the target or any figure is missing.
pub fn resolve_visual_sheet_by_name_or_id(doc: &ProjectDocument, sheet: Option<&str>) -> Result<SheetId, EngineError> {
    if let Some(needle) = sheet {
        if let Some(id) = find_sheet_id_by_name(&doc.graph_sheets, needle, |g| &g.id, |g| &g.title) {
            return Ok(id);
        }
        if let Some(id) = find_sheet_id_by_name(&doc.layout_sheets, needle, |l| &l.id, |l| &l.title) {
            return Ok(id);
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("visual sheet `{needle}` was not found among graphs or layouts")));
    }

    if doc.graph_sheets.is_empty()
        && let [only_layout] = doc.layout_sheets.as_slice()
    {
        return Ok(only_layout.id.clone());
    }
    if let Some(g) = doc.graph_sheets.iter().find(|g| g.initialized).or_else(|| doc.graph_sheets.first()) {
        return Ok(g.id.clone());
    }
    if let Some(l) = doc.layout_sheets.first() {
        return Ok(l.id.clone());
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "project contains no graph or layout sheets to render"))
}

/// Resolve a data or result sheet by ID or title, or fall back to the first tabular sheet in `doc`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the target or any tabular sheet is missing.
pub fn resolve_tabular_sheet_by_name_or_id(doc: &ProjectDocument, sheet: Option<&str>) -> Result<SheetId, EngineError> {
    if let Some(needle) = sheet {
        if let Some(id) = find_sheet_id_by_name(&doc.data_sheets, needle, |d| &d.id, |d| &d.title) {
            return Ok(id);
        }
        if let Some(id) = find_sheet_id_by_name(&doc.result_sheets, needle, |r| &r.id, |r| r.title()) {
            return Ok(id);
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("tabular sheet `{needle}` was not found")));
    }
    if let Some(d) = doc.data_sheets.first() {
        return Ok(d.id.clone());
    }
    if let Some(r) = doc.result_sheets.first() {
        return Ok(r.id.clone());
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "project contains no data or result sheets to export"))
}

/// Resolve a JSON export target by ID or title, or fall back to a sole result sheet / whole project.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] when `sheet` is supplied but cannot be found.
pub fn resolve_json_target_by_name_or_id(doc: &ProjectDocument, sheet: Option<&str>) -> Result<(ExportTarget, Option<String>), EngineError> {
    if let Some(needle) = sheet {
        let found = find_sheet_id_by_name(&doc.result_sheets, needle, |r| &r.id, |r| r.title())
            .or_else(|| find_sheet_id_by_name(&doc.data_sheets, needle, |d| &d.id, |d| &d.title))
            .or_else(|| find_sheet_id_by_name(&doc.info_sheets, needle, |s| &s.id, |s| &s.title));
        let id = found.ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{needle}` not found for JSON export")))?;
        let label = id.as_str().to_owned();
        return Ok((ExportTarget::Explicit(id), Some(label)));
    }
    if doc.data_sheets.is_empty()
        && doc.graph_sheets.is_empty()
        && doc.layout_sheets.is_empty()
        && let [res] = doc.result_sheets.as_slice()
    {
        return Ok((ExportTarget::Explicit(res.id.clone()), Some(res.id.as_str().to_owned())));
    }
    Ok((ExportTarget::AutoOrExplicit(None), None))
}

/// Resolve a graph or layout sheet ID and `"graph"` / `"layout"` kind label for preview rendering.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `sheet_id` or any visual sheet is absent.
pub fn resolve_preview_sheet_id(doc: &ProjectDocument, sheet_id: Option<&str>) -> Result<(SheetId, &'static str), EngineError> {
    if let Some(id_str) = sheet_id {
        let id = SheetId::new(id_str);
        if doc.graph_sheet(&id).is_some() {
            return Ok((id, "graph"));
        }
        if doc.layout_sheet(&id).is_some() {
            return Ok((id, "layout"));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("graph or layout sheet '{id_str}' not found")));
    }
    if let Some(active) = &doc.active_sheet_id {
        if doc.graph_sheet(active).is_some() {
            return Ok((active.clone(), "graph"));
        }
        if doc.layout_sheet(active).is_some() {
            return Ok((active.clone(), "layout"));
        }
    }
    if let Some(gs) = doc.graph_sheets.first() {
        return Ok((gs.id.clone(), "graph"));
    }
    if let Some(ls) = doc.layout_sheets.first() {
        return Ok((ls.id.clone(), "layout"));
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet exists in the current document"))
}

/// Resolve the [`ExportTarget`] for CSV/TSV export given optional `sheet_id` and `tab_id`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `tab_id` is given and no result sheet owns it.
pub fn resolve_csv_export_target(
    doc: &ProjectDocument,
    sheet_id: Option<&SheetId>,
    tab_id: Option<&str>,
    prefer_result_when_active_non_tabular: bool,
) -> Result<ExportTarget, EngineError> {
    resolve_csv_export_target_with_tab_index(doc, sheet_id, tab_id, None, prefer_result_when_active_non_tabular)
}

/// Resolve the [`ExportTarget`] for CSV/TSV export given optional `sheet_id`, `tab_id`, and `tab_index`.
///
/// When `tab_index` is supplied without an explicit `sheet_id`, prefers a [`curvebook_doc::ResultSheet`]
/// over an active [`curvebook_doc::DataSheet`] because data sheets do not contain named result tabs.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `tab_id` is given and no result sheet owns it.
pub fn resolve_csv_export_target_with_tab_index(
    doc: &ProjectDocument,
    sheet_id: Option<&SheetId>,
    tab_id: Option<&str>,
    tab_index: Option<usize>,
    prefer_result_when_active_non_tabular: bool,
) -> Result<ExportTarget, EngineError> {
    if let Some(id) = sheet_id {
        return Ok(ExportTarget::Explicit(id.clone()));
    }
    if let Some(tid) = tab_id {
        if let Some(active) = &doc.active_sheet_id
            && let Some(rs) = doc.result_sheet(active)
            && rs.tabs.iter().any(|t| t.id == tid)
        {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        if let Some(rs) = doc.result_sheets.iter().find(|rs| rs.tabs.iter().any(|t| t.id == tid)) {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("tab '{tid}' not found on any result sheet")));
    }
    if tab_index.is_some() {
        if let Some(active) = &doc.active_sheet_id
            && doc.result_sheet(active).is_some()
        {
            return Ok(ExportTarget::Explicit(active.clone()));
        }
        if let Some(rs) = doc.result_sheets.first() {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        return Ok(ExportTarget::AutoOrExplicit(None));
    }
    if prefer_result_when_active_non_tabular {
        if let Some(active) = &doc.active_sheet_id
            && (doc.result_sheet(active).is_some() || doc.data_sheet(active).is_some())
        {
            return Ok(ExportTarget::Explicit(active.clone()));
        }
        if let Some(rs) = doc.result_sheets.first() {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        return Ok(ExportTarget::AutoOrExplicit(None));
    }
    if doc.active_sheet_id.is_none()
        && let Some(rs) = doc.result_sheets.first()
    {
        return Ok(ExportTarget::Explicit(rs.id.clone()));
    }
    Ok(ExportTarget::AutoOrExplicit(None))
}

fn check_cancelled(cancelled: Option<&AtomicBool>, context: &str) -> Result<(), EngineError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{context}` cancelled"))
            .with_retryable(true)
            .with_details(json!({ "command_id": context })));
    }
    Ok(())
}

fn format_fallback_samples(chars: &[char]) -> String {
    let mut out = String::new();
    for (idx, ch) in chars.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        let code = u32::from(*ch);
        if ch.is_control() {
            out.push_str(&format!("U+{code:04X}"));
        } else {
            out.push_str(&format!("'{ch}' (U+{code:04X})"));
        }
    }
    out
}

fn append_fallback_warnings(warnings: &mut Vec<ChartWarning>, fallbacks: &[ExportFallbackEvent]) {
    for event in fallbacks {
        let samples = format_fallback_samples(&event.sample_chars);
        let sample_clause = if samples.is_empty() { String::new() } else { format!(" (e.g. {samples})") };
        let (code, message) = match &event.source {
            FontFallbackSource::MissingExportFont => (
                "missing_export_font",
                format!(
                    "no bundled export font or custom --ttf-font was available; fell back to host/cleanroom metrics or outlines for {} character(s){sample_clause}",
                    event.char_count
                ),
            ),
            FontFallbackSource::RuntimeFontsDir { face_name } => (
                "font_fallback_runtime_dir",
                format!("export font did not cover {} character(s){sample_clause}; fell back to runtime font '{face_name}'", event.char_count),
            ),
            FontFallbackSource::HostSystemFont { face_name } => (
                "font_fallback_host_system",
                if face_name == "viewer-substituted" {
                    format!(
                        "embedded SVG font faces did not cover {} character(s){sample_clause}; viewers may substitute a system font (use outline_text for portable glyph shapes)",
                        event.char_count
                    )
                } else {
                    format!("export font did not cover {} character(s){sample_clause}; fell back to host system font '{face_name}'", event.char_count)
                },
            ),
            FontFallbackSource::CleanroomStrokeOutline => (
                "font_fallback_cleanroom_outline",
                format!(
                    "export font did not cover {} character(s){sample_clause}; fell back to built-in cleanroom stroke outlines",
                    event.char_count
                ),
            ),
            FontFallbackSource::RejectedEmbeddedFont => {
                ("rejected_embedded_font", String::from("the embedded TrueType font could not be read; the export used its normal fonts instead"))
            }
        };
        if !warnings.iter().any(|w| w.code == code && w.message == message) {
            warnings.push(ChartWarning::new(code, message));
        }
    }
}

/// Compile a specific graph or layout sheet into a [`ChartScene`] using the global default [`ExportTypography`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `id` is not a graph or layout sheet,
/// or propagates chart compilation errors.
pub fn compile_visual_scene_for_sheet(doc: &ProjectDocument, id: &SheetId) -> Result<ChartScene, EngineError> {
    compile_visual_scene_for_sheet_with_typography(doc, id, ExportTypography::global_default())
}

/// Compile a specific graph or layout sheet into a [`ChartScene`] using an explicit [`ExportTypography`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `id` is not a graph or layout sheet,
/// or propagates chart compilation errors.
pub fn compile_visual_scene_for_sheet_with_typography(
    doc: &ProjectDocument,
    id: &SheetId,
    typography: &ExportTypography,
) -> Result<ChartScene, EngineError> {
    if let Some(graph) = doc.graph_sheet(id) {
        return Ok(compile_graph_with_typography(graph, doc, &CompileOptions::default(), typography)?);
    }
    if let Some(layout) = doc.layout_sheet(id) {
        let mut scene = compile_layout_with_typography(layout, doc, typography)?;
        for issue in preflight_check_scene_with_typography(&scene, typography) {
            if !scene.warnings.iter().any(|w| w.code == issue.code) {
                scene.warnings.push(ChartWarning::new(issue.code, issue.message));
            }
        }
        return Ok(scene);
    }
    Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{id}` is not a graph or layout sheet"))
        .with_remediation("Supply an existing graph or layout `sheet_id`.")
        .with_details(json!({ "sheet_id": id.as_str() })))
}

fn resolve_visual_scene(doc: &ProjectDocument, target: &ExportTarget, typography: &ExportTypography) -> Result<(SheetId, ChartScene), EngineError> {
    match target {
        ExportTarget::Explicit(id) => Ok((id.clone(), compile_visual_scene_for_sheet_with_typography(doc, id, typography)?)),
        ExportTarget::AutoOrExplicit(Some(id)) => Ok((id.clone(), compile_visual_scene_for_sheet_with_typography(doc, id, typography)?)),
        ExportTarget::AutoOrExplicit(None) => {
            if let Some(active) = &doc.active_sheet_id
                && (doc.graph_sheet(active).is_some() || doc.layout_sheet(active).is_some())
            {
                return Ok((active.clone(), compile_visual_scene_for_sheet_with_typography(doc, active, typography)?));
            }
            if let Some(gs) = doc.graph_sheets.first() {
                return Ok((gs.id.clone(), compile_visual_scene_for_sheet_with_typography(doc, &gs.id, typography)?));
            }
            if let Some(ls) = doc.layout_sheets.first() {
                return Ok((ls.id.clone(), compile_visual_scene_for_sheet_with_typography(doc, &ls.id, typography)?));
            }
            Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet exists in the current document")
                .with_remediation("Create a graph or layout sheet before exporting a figure."))
        }
    }
}

fn check_raster_dim_bounds(w_f: f64, h_f: f64, dpi_val: u16, max_dim: u32) -> Result<(u32, u32), EngineError> {
    if !w_f.is_finite() || !h_f.is_finite() {
        return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("raster dimensions at {dpi_val} DPI overflow numeric bounds"))
            .with_remediation("Reduce `dpi`, `width_px`, or `height_px`.")
            .with_details(json!({ "dpi": dpi_val, "max_dim_px": max_dim })));
    }
    if w_f < 1.0 || h_f < 1.0 {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("scaled raster dimensions ({w_f}x{h_f}) at {dpi_val} DPI are smaller than 1 pixel"),
        )
        .with_remediation("Increase `dpi` or specify explicit `width_px` and `height_px`.")
        .with_details(json!({ "dpi": dpi_val, "width_px": w_f, "height_px": h_f })));
    }
    let max_dim_f = f64::from(max_dim);
    if w_f > max_dim_f || h_f > max_dim_f {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("raster dimensions {w_f}x{h_f} at {dpi_val} DPI exceed maximum {max_dim}x{max_dim}"),
        )
        .with_remediation("Reduce `width_px`, `height_px`, or `dpi`.")
        .with_details(json!({ "width_px": w_f, "height_px": h_f, "dpi": dpi_val, "max_dim_px": max_dim })));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok((w_f as u32, h_f as u32))
}

/// Resolve strict raster dimensions from scene point size, explicit pixel overrides, or DPI.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for non-positive dimensions/DPI, or
/// [`ErrorCode::ResourceLimit`] when [`MAX_RASTER_DIM_PX`] or [`MAX_RASTER_PIXELS`] is exceeded.
pub fn resolve_strict_raster_target(
    scene: &ChartScene,
    width_px: Option<u32>,
    height_px: Option<u32>,
    dpi: Option<u16>,
) -> Result<RenderTargetSpec, EngineError> {
    if !scene.width_pt.is_finite() || scene.width_pt <= 0.0 || !scene.height_pt.is_finite() || scene.height_pt <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "scene canvas dimensions must be positive and finite"));
    }
    let dpi_val = dpi.unwrap_or(DEFAULT_EXPORT_DPI);
    if dpi_val == 0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`dpi` must be greater than 0").with_details(json!({ "pointer": "/dpi" })));
    }
    let max_dim = MAX_RASTER_DIM_PX;
    let (w, h) = match (width_px, height_px) {
        (Some(w), Some(h)) => {
            if w == 0 || h == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": if w == 0 { "/width_px" } else { "/height_px" } })));
            }
            if w > max_dim || h > max_dim {
                return Err(EngineError::with_code(
                    ErrorCode::ResourceLimit,
                    format!("raster dimensions {w}x{h} exceed maximum {max_dim}x{max_dim}"),
                )
                .with_remediation("Reduce `width_px`, `height_px`, or `dpi`.")
                .with_details(json!({ "width_px": w, "height_px": h, "max_dim_px": max_dim })));
            }
            (w, h)
        }
        (Some(w), None) => {
            if w == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": "/width_px" })));
            }
            let w_f = f64::from(w);
            let h_f = (w_f * (scene.height_pt / scene.width_pt)).round();
            check_raster_dim_bounds(w_f, h_f, dpi_val, max_dim)?
        }
        (None, Some(h)) => {
            if h == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": "/height_px" })));
            }
            let h_f = f64::from(h);
            let w_f = (h_f * (scene.width_pt / scene.height_pt)).round();
            check_raster_dim_bounds(w_f, h_f, dpi_val, max_dim)?
        }
        (None, None) => {
            let scale = f64::from(dpi_val) / 72.0;
            let w_f = (scene.width_pt * scale).round();
            let h_f = (scene.height_pt * scale).round();
            check_raster_dim_bounds(w_f, h_f, dpi_val, max_dim)?
        }
    };
    let total_pixels = u64::from(w).saturating_mul(u64::from(h));
    if total_pixels > MAX_RASTER_PIXELS {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("raster pixel count {total_pixels} ({w}x{h}) exceeds budget {MAX_RASTER_PIXELS}"),
        )
        .with_remediation("Reduce `width_px`, `height_px`, or `dpi`.")
        .with_details(json!({ "total_pixels": total_pixels, "max_pixels": MAX_RASTER_PIXELS, "width_px": w, "height_px": h, "dpi": dpi_val })));
    }
    Ok(RenderTargetSpec { width_px: w, height_px: h, dpi: dpi_val })
}

struct PdfExportParams<'a> {
    options: &'a PdfExportOptions,
    all_graphs: bool,
    sheet_ids: Option<&'a [SheetId]>,
}

fn export_pdf_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    params: &PdfExportParams<'_>,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let PdfExportParams { options, all_graphs, sheet_ids } = *params;
    if let Some(ids) = sheet_ids {
        if ids.len() > MAX_PDF_PAGES {
            return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("PDF page count {} exceeds maximum {MAX_PDF_PAGES}", ids.len()))
                .with_remediation("Export fewer pages or split into multiple PDF files.")
                .with_details(json!({ "page_count": ids.len(), "max_pages": MAX_PDF_PAGES })));
        }
        let mut compiled_by_id: BTreeMap<SheetId, ChartScene> = BTreeMap::new();
        for sid in ids {
            check_cancelled(cancelled, context)?;
            if !compiled_by_id.contains_key(sid) {
                compiled_by_id.insert(sid.clone(), compile_visual_scene_for_sheet_with_typography(doc, sid, typography)?);
            }
        }
        let mut page_refs: Vec<&ChartScene> = Vec::with_capacity(ids.len());
        let mut total_primitives: usize = 0;
        for sid in ids {
            let scene = compiled_by_id
                .get(sid)
                .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
            total_primitives = total_primitives.saturating_add(scene.primitives.len());
            if total_primitives > MAX_PDF_TOTAL_PRIMITIVES {
                return Err(EngineError::with_code(
                    ErrorCode::ResourceLimit,
                    format!("PDF primitive count {total_primitives} exceeds maximum {MAX_PDF_TOTAL_PRIMITIVES}"),
                )
                .with_remediation("Reduce chart complexity or split the PDF export into fewer pages.")
                .with_details(json!({
                    "primitive_count": total_primitives,
                    "max_primitives": MAX_PDF_TOTAL_PRIMITIVES,
                    "page_count": ids.len(),
                })));
            }
            page_refs.push(scene);
        }
        let w = page_refs.first().map(|s| s.width_pt);
        let h = page_refs.first().map(|s| s.height_pt);
        let mut warnings: Vec<ChartWarning> = page_refs.iter().flat_map(|s| s.warnings.iter().cloned()).collect();
        let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
        let bytes = render_pdf_page_refs_with_typography(&page_refs, options, typography, Some(&mut fallbacks))?;
        append_fallback_warnings(&mut warnings, &fallbacks);
        return Ok(ExportedArtifact {
            target_id: String::from("multi-page"),
            bytes,
            page_count: page_refs.len(),
            width_pt: w,
            height_pt: h,
            warnings,
            raster: None,
        });
    }

    if all_graphs && matches!(target, ExportTarget::AutoOrExplicit(None)) {
        let total_sheets = doc.graph_sheets.len().saturating_add(doc.layout_sheets.len());
        if total_sheets == 0 {
            return Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet available to export")
                .with_remediation("Create at least one graph or layout sheet before exporting PDF."));
        }
        if total_sheets > MAX_PDF_PAGES {
            return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("PDF page count {total_sheets} exceeds maximum {MAX_PDF_PAGES}"))
                .with_remediation("Export fewer pages or split into multiple PDF files.")
                .with_details(json!({ "page_count": total_sheets, "max_pages": MAX_PDF_PAGES })));
        }
        let mut scenes = Vec::with_capacity(total_sheets);
        let mut total_primitives: usize = 0;
        let all_ids = doc.graph_sheets.iter().map(|gs| &gs.id).chain(doc.layout_sheets.iter().map(|ls| &ls.id));
        for sid in all_ids {
            check_cancelled(cancelled, context)?;
            let scene = compile_visual_scene_for_sheet_with_typography(doc, sid, typography)?;
            total_primitives = total_primitives.saturating_add(scene.primitives.len());
            if total_primitives > MAX_PDF_TOTAL_PRIMITIVES {
                return Err(EngineError::with_code(
                    ErrorCode::ResourceLimit,
                    format!("PDF primitive count {total_primitives} exceeds maximum {MAX_PDF_TOTAL_PRIMITIVES}"),
                )
                .with_remediation("Reduce chart complexity or split the PDF export into fewer pages.")
                .with_details(json!({
                    "primitive_count": total_primitives,
                    "max_primitives": MAX_PDF_TOTAL_PRIMITIVES,
                    "page_count": total_sheets,
                })));
            }
            scenes.push(scene);
        }
        let mut opts = options.clone();
        if opts.title.is_none() {
            opts.title = Some(doc.title.clone());
        }
        let w = scenes.first().map(|s| s.width_pt);
        let h = scenes.first().map(|s| s.height_pt);
        let mut warnings: Vec<ChartWarning> = scenes.iter().flat_map(|s| s.warnings.iter().cloned()).collect();
        let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
        let bytes = render_pdf_pages_with_typography(&scenes, &opts, typography, Some(&mut fallbacks))?;
        append_fallback_warnings(&mut warnings, &fallbacks);
        return Ok(ExportedArtifact {
            target_id: String::from("all"),
            bytes,
            page_count: scenes.len(),
            width_pt: w,
            height_pt: h,
            warnings,
            raster: None,
        });
    }

    let (id, scene) = resolve_visual_scene(doc, target, typography)?;
    check_cancelled(cancelled, context)?;
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let bytes = render_pdf_with_typography(&scene, options, typography, Some(&mut fallbacks))?;
    let mut warnings = scene.warnings.clone();
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact {
        target_id: id.as_str().to_owned(),
        bytes,
        page_count: 1,
        width_pt: Some(scene.width_pt),
        height_pt: Some(scene.height_pt),
        warnings,
        raster: None,
    })
}

enum TabularTarget<'a> {
    Data(&'a DataSheet),
    Result(&'a ResultSheet),
}

fn resolve_tabular_target<'a>(
    doc: &'a ProjectDocument,
    target: &ExportTarget,
    requires_result: bool,
    tab_desc: Option<&str>,
) -> Result<TabularTarget<'a>, EngineError> {
    let explicit_id = match target {
        ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => Some(id),
        ExportTarget::AutoOrExplicit(None) => None,
    };
    if let Some(id) = explicit_id {
        if let Some(rs) = doc.result_sheet(id) {
            return Ok(TabularTarget::Result(rs));
        }
        if let Some(ds) = doc.data_sheet(id) {
            if requires_result {
                let label = tab_desc.unwrap_or("tab");
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("{label} requires a ResultSheet, but `{}` is a DataSheet", id.as_str()),
                ));
            }
            return Ok(TabularTarget::Data(ds));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("data or result sheet `{}` not found", id.as_str()))
            .with_details(json!({ "sheet_id": id.as_str() })));
    }

    if requires_result {
        if let Some(active) = &doc.active_sheet_id
            && let Some(rs) = doc.result_sheet(active)
        {
            return Ok(TabularTarget::Result(rs));
        }
        if let Some(rs) = doc.result_sheets.first() {
            return Ok(TabularTarget::Result(rs));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, "no ResultSheet available for tab CSV export"));
    }

    if let Some(active) = &doc.active_sheet_id {
        if let Some(rs) = doc.result_sheet(active) {
            return Ok(TabularTarget::Result(rs));
        }
        if let Some(ds) = doc.data_sheet(active) {
            return Ok(TabularTarget::Data(ds));
        }
    }
    if let Some(ds) = doc.data_sheets.first() {
        return Ok(TabularTarget::Data(ds));
    }
    if let Some(rs) = doc.result_sheets.first() {
        return Ok(TabularTarget::Result(rs));
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "no tabular data or result sheet available to export"))
}

fn export_csv_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    options: &CsvOptions,
    tab_id: Option<&str>,
    tab_index: Option<usize>,
    tidy: bool,
) -> Result<ExportedArtifact, EngineError> {
    if tidy && (tab_id.is_some() || tab_index.is_some()) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "export `tidy: true` cannot be combined with `tab_id` or `tab_index`; omit `tidy` or pass `tidy: false` to export a specific tab",
        ));
    }
    let tab_desc = tab_id.map(|id| format!("tab `{id}`")).or_else(|| tab_index.map(|idx| format!("tab index {idx}")));
    let (target_id, csv_text, warnings) = match resolve_tabular_target(doc, target, tab_desc.is_some(), tab_desc.as_deref())? {
        TabularTarget::Data(ds) => (ds.id.as_str().to_owned(), export_datasheet_to_csv(ds, options)?, Vec::new()),
        TabularTarget::Result(rs) => {
            let (text, raw_warnings) = if tidy {
                try_export_result_sheet_tidy_csv_with_warnings(rs, options)?
            } else if let Some(tid) = tab_id {
                let tab = rs.tabs.iter().find(|t| t.id == tid).ok_or_else(|| {
                    EngineError::with_code(ErrorCode::NotFound, format!("tab `{tid}` not found on result sheet `{}`", rs.id.as_str()))
                })?;
                try_export_result_tab_csv_with_warnings(rs, tab, options)?
            } else if let Some(idx) = tab_index {
                let tab = rs.tabs.get(idx).ok_or_else(|| {
                    EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` has no tab at index {idx}", rs.id.as_str()))
                })?;
                try_export_result_tab_csv_with_warnings(rs, tab, options)?
            } else if let Some(first_tab) = rs.tabs.first() {
                try_export_result_tab_csv_with_warnings(rs, first_tab, options)?
            } else {
                try_export_result_sheet_tidy_csv_with_warnings(rs, options)?
            };
            let warnings = raw_warnings.into_iter().map(|msg| ChartWarning::new("imported_result_provenance", msg)).collect();
            (rs.id.as_str().to_owned(), text, warnings)
        }
    };
    Ok(ExportedArtifact { target_id, bytes: csv_text.into_bytes(), page_count: 1, width_pt: None, height_pt: None, warnings, raster: None })
}

fn serialize_json_bytes(value: &impl Serialize, pretty: bool) -> Result<Vec<u8>, EngineError> {
    let text = if pretty { serde_json::to_string_pretty(value) } else { serde_json::to_string(value) }
        .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("JSON serialization failed: {err}")))?;
    Ok(text.into_bytes())
}

fn export_json_artifact(doc: &ProjectDocument, target: &ExportTarget, pretty: bool) -> Result<ExportedArtifact, EngineError> {
    let explicit_id = match target {
        ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => Some(id),
        ExportTarget::AutoOrExplicit(None) => None,
    };
    let (target_id, bytes) = if let Some(id) = explicit_id {
        if let Some(rs) = doc.result_sheet(id) {
            (id.as_str().to_owned(), export_result_sheet_json(rs, pretty)?.into_bytes())
        } else if let Some(ds) = doc.data_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(ds, pretty)?)
        } else if let Some(info) = doc.info_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(info, pretty)?)
        } else if let Some(gs) = doc.graph_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(gs, pretty)?)
        } else if let Some(ls) = doc.layout_sheet(id) {
            (id.as_str().to_owned(), serialize_json_bytes(ls, pretty)?)
        } else {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str()))
                .with_details(json!({ "sheet_id": id.as_str() })));
        }
    } else {
        (String::from("project"), serialize_json_bytes(doc, pretty)?)
    };
    Ok(ExportedArtifact { target_id, bytes, page_count: 1, width_pt: None, height_pt: None, warnings: Vec::new(), raster: None })
}

enum RasterCodec {
    Png,
    Tiff(TiffCompression),
    Jpg { quality: u8 },
}

struct RasterExportParams {
    width_px: Option<u32>,
    height_px: Option<u32>,
    dpi: Option<u16>,
    sizing: RasterSizingPolicy,
    codec: RasterCodec,
    transparent_bg: bool,
    grayscale: bool,
}

fn export_raster_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    params: RasterExportParams,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let (id, scene) = resolve_visual_scene(doc, target, typography)?;
    check_cancelled(cancelled, context)?;
    let spec = match params.sizing {
        RasterSizingPolicy::StrictLimits => resolve_strict_raster_target(&scene, params.width_px, params.height_px, params.dpi)?,
        RasterSizingPolicy::CapToLimits { default_dpi } => {
            if params.width_px == Some(0) || params.height_px == Some(0) {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": if params.width_px == Some(0) { "/width_px" } else { "/height_px" } })));
            }
            let eff_dpi = params.dpi.unwrap_or(default_dpi);
            if eff_dpi == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "`dpi` must be greater than 0").with_details(json!({ "pointer": "/dpi" })));
            }
            RenderTargetSpec::from_scene_capped(&scene, params.width_px, params.height_px, eff_dpi)
        }
    };
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let mut raster = render_scene_with_options_and_typography(
        &scene,
        spec,
        RenderOptions { transparent_bg: params.transparent_bg },
        typography,
        Some(&mut fallbacks),
    )?;
    if params.grayscale && !matches!(params.codec, RasterCodec::Jpg { .. }) {
        convert_raster_to_grayscale(&mut raster);
    }
    let bytes = match params.codec {
        RasterCodec::Tiff(compression) => encode_tiff(&raster, compression)?,
        RasterCodec::Png => encode_png(&raster)?,
        RasterCodec::Jpg { quality } => encode_jpeg(&raster, quality, params.grayscale)?,
    };
    let mut warnings = scene.warnings.clone();
    for issue in preflight_check_scene_for_raster(&scene, typography, spec.width_px, spec.height_px, spec.dpi) {
        if !warnings.iter().any(|w| w.code == issue.code) {
            warnings.push(ChartWarning::new(issue.code, issue.message));
        }
    }
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact {
        target_id: id.as_str().to_owned(),
        bytes,
        page_count: 1,
        width_pt: Some(scene.width_pt),
        height_pt: Some(scene.height_pt),
        warnings,
        raster: Some(RasterMetadata { width_px: raster.width_px, height_px: raster.height_px, dpi: spec.dpi }),
    })
}

fn export_emf_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    require_kind: Option<EmfSheetKind>,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let (id, scene) = match require_kind {
        Some(EmfSheetKind::Graph) => {
            let (ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id))) = target else {
                return Err(EngineError::with_code(ErrorCode::BadInput, "EMF graph export requires `sheet_id`"));
            };
            let graph = doc.graph_sheet(id).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", id.as_str()))
                    .with_remediation("Inspect available graph sheet IDs before retrying.")
                    .with_details(json!({ "sheet_id": id.as_str() }))
            })?;
            (id.clone(), compile_graph_with_typography(graph, doc, &CompileOptions::default(), typography)?)
        }
        Some(EmfSheetKind::Layout) => {
            let (ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id))) = target else {
                return Err(EngineError::with_code(ErrorCode::BadInput, "EMF layout export requires `sheet_id`"));
            };
            let layout = doc.layout_sheet(id).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("layout sheet `{}` not found", id.as_str()))
                    .with_remediation("Inspect available layout sheet IDs before retrying.")
                    .with_details(json!({ "sheet_id": id.as_str() }))
            })?;
            let mut scene = compile_layout_with_typography(layout, doc, typography)?;
            for issue in preflight_check_scene_with_typography(&scene, typography) {
                if !scene.warnings.iter().any(|w| w.code == issue.code) {
                    scene.warnings.push(ChartWarning::new(issue.code, issue.message));
                }
            }
            (id.clone(), scene)
        }
        None => resolve_visual_scene(doc, target, typography)?,
    };
    check_cancelled(cancelled, context)?;
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let emf = encode_emf_with_typography(&scene, typography, Some(&mut fallbacks))?;
    let mut warnings = scene.warnings.clone();
    let has_translucent_fill =
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(fill), .. } if fill.color.a > 0 && fill.color.a < 255));
    if has_translucent_fill {
        warnings.push(ChartWarning::new(
            "emf_translucent_fill_flattened",
            "EMF vector export flattens translucent fills against underlying colors; export SVG, PDF, or PNG to preserve alpha transparency",
        ));
    }
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact {
        target_id: id.as_str().to_owned(),
        bytes: emf,
        page_count: 1,
        width_pt: Some(scene.width_pt),
        height_pt: Some(scene.height_pt),
        warnings,
        raster: None,
    })
}

fn sheet_exists_in_document(doc: &ProjectDocument, id: &SheetId) -> bool {
    doc.data_sheet(id).is_some()
        || doc.info_sheet(id).is_some()
        || doc.result_sheet(id).is_some()
        || doc.graph_sheet(id).is_some()
        || doc.layout_sheet(id).is_some()
}

fn compile_ooxml_visual_sheet(
    doc: &ProjectDocument,
    id: &SheetId,
    pointer: &str,
    typography: &ExportTypography,
) -> Result<(String, ChartScene), EngineError> {
    if let Some(graph) = doc.graph_sheet(id) {
        return Ok((graph.title.clone(), compile_visual_scene_for_sheet_with_typography(doc, id, typography)?));
    }
    if let Some(layout) = doc.layout_sheet(id) {
        return Ok((layout.title.clone(), compile_visual_scene_for_sheet_with_typography(doc, id, typography)?));
    }
    if sheet_exists_in_document(doc, id) {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet `{id}` is not a graph or layout sheet"))
            .with_remediation("Supply only graph or layout sheet IDs for figure export.")
            .with_details(json!({ "pointer": pointer, "sheet_id": id.as_str() })));
    }
    Err(EngineError::with_code(ErrorCode::NotFound, format!("graph or layout sheet `{id}` not found"))
        .with_remediation("Inspect available graph and layout sheet IDs before retrying.")
        .with_details(json!({ "pointer": pointer, "sheet_id": id.as_str() })))
}

fn render_ooxml_figure(
    name: String,
    scene: &ChartScene,
    vector_format: OoxmlVectorFormat,
    outline_text: bool,
    dpi: u16,
    typography: &ExportTypography,
) -> Result<(OoxmlFigure, Vec<ChartWarning>), EngineError> {
    let mut warnings = scene.warnings.clone();
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let image = match vector_format {
        OoxmlVectorFormat::PngWithSvg => {
            let spec = resolve_strict_raster_target(scene, None, None, Some(dpi))?;
            let raster =
                render_scene_with_options_and_typography(scene, spec, RenderOptions { transparent_bg: false }, typography, Some(&mut fallbacks))?;
            let png_bytes = encode_png(&raster)?;
            let svg_opts = SvgExportOptions { outline_text, ..SvgExportOptions::default() };
            let svg_bytes = render_svg_with_typography(scene, &svg_opts, typography, Some(&mut fallbacks))?.into_bytes();
            OoxmlFigureImage::PngWithSvg { png_bytes, svg_bytes }
        }
        OoxmlVectorFormat::Emf => {
            let emf_bytes = encode_emf_with_typography(scene, typography, Some(&mut fallbacks))?;
            let has_translucent_fill =
                scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(fill), .. } if fill.color.a > 0 && fill.color.a < 255));
            if has_translucent_fill {
                warnings.push(ChartWarning::new(
                    "emf_translucent_fill_flattened",
                    "EMF vector export flattens translucent fills against underlying colors; export SVG, PDF, or PNG to preserve alpha transparency",
                ));
            }
            OoxmlFigureImage::Emf { emf_bytes }
        }
        OoxmlVectorFormat::PngOnly => {
            let spec = resolve_strict_raster_target(scene, None, None, Some(dpi))?;
            let raster =
                render_scene_with_options_and_typography(scene, spec, RenderOptions { transparent_bg: false }, typography, Some(&mut fallbacks))?;
            let png_bytes = encode_png(&raster)?;
            OoxmlFigureImage::PngOnly { png_bytes }
        }
    };
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok((OoxmlFigure { name, width_pt: scene.width_pt, height_pt: scene.height_pt, image }, warnings))
}

fn map_report_runs_to_docx(runs: Vec<TextRun>) -> Vec<DocxTextRun> {
    runs.into_iter()
        .map(|run| match run {
            TextRun::Plain(s) => DocxTextRun::Plain(s),
            TextRun::Bold(s) => DocxTextRun::Bold(s),
            TextRun::Code(s) => DocxTextRun::Code(s),
            TextRun::Math { plain, .. } => DocxTextRun::Plain(plain),
        })
        .collect()
}

fn report_runs_to_plain_string(runs: &[TextRun]) -> String {
    let mut out = String::new();
    for run in runs {
        match run {
            TextRun::Plain(s) | TextRun::Bold(s) | TextRun::Code(s) => out.push_str(s),
            TextRun::Math { plain, .. } => out.push_str(plain),
        }
    }
    out
}

fn append_report_blocks_to_docx(blocks: Vec<ReportBlock>, items: &mut Vec<DocxItem>, skip_tables: bool) {
    let mut idx = 0;
    while idx < blocks.len() {
        let Some(block) = blocks.get(idx) else {
            break;
        };
        if skip_tables && matches!(block, ReportBlock::Table(_)) {
            idx += 1;
            continue;
        }
        // Avoid leaving an empty "Stored Results Summary" section heading when all its tables were skipped.
        if skip_tables
            && let ReportBlock::Section(runs) = block
            && report_runs_to_plain_string(runs) == "Stored Results Summary"
        {
            let has_non_table_body = blocks
                .iter()
                .skip(idx + 1)
                .take_while(|b| !matches!(b, ReportBlock::Section(_) | ReportBlock::Title(_)))
                .any(|b| !matches!(b, ReportBlock::Table(_)));
            if !has_non_table_body {
                idx += 1;
                continue;
            }
        }
        match block {
            ReportBlock::Title(runs) => {
                items.push(DocxItem::Heading { level: 1, text: report_runs_to_plain_string(runs) });
            }
            ReportBlock::Section(runs) => {
                items.push(DocxItem::Heading { level: 2, text: report_runs_to_plain_string(runs) });
            }
            ReportBlock::Paragraph(runs) => {
                items.push(DocxItem::Paragraph { runs: map_report_runs_to_docx(runs.clone()) });
            }
            ReportBlock::Bullets(bullets) => {
                items.push(DocxItem::BulletList { items: bullets.iter().cloned().map(map_report_runs_to_docx).collect() });
            }
            ReportBlock::Table(tbl) => {
                let headers: Vec<String> = tbl.headers.iter().map(|h| report_runs_to_plain_string(h)).collect();
                let rows: Vec<Vec<String>> = tbl.rows.iter().map(|row| row.iter().map(|cell| report_runs_to_plain_string(cell)).collect()).collect();
                items.push(DocxItem::ResultTable {
                    title: report_runs_to_plain_string(&tbl.caption),
                    tabs: vec![DocxTable { subtitle: None, headers, rows }],
                });
                for note in &tbl.footnotes {
                    let mut note_runs = vec![DocxTextRun::Italic(String::from("Note: "))];
                    note_runs.extend(map_report_runs_to_docx(note.clone()));
                    items.push(DocxItem::Paragraph { runs: note_runs });
                }
            }
        }
        idx += 1;
    }
}

fn format_docx_number(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    if clean.fract() == 0.0 && clean.abs() < 1e12 { format_exact_float(clean) } else { format_sig_figs_trimmed(clean, 4) }
}

fn format_docx_result_cell(cell: &ResultCell, p_format: PValueFormat) -> String {
    match cell {
        ResultCell::Empty => String::new(),
        ResultCell::Number { value, prefix, units } => {
            let pre = prefix.as_deref().unwrap_or("");
            let suf = units.as_deref().map_or_else(String::new, |u| format!(" {u}"));
            format!("{pre}{}{suf}", format_docx_number(*value))
        }
        ResultCell::Integer(n) => n.to_string(),
        ResultCell::ConfidenceInterval { lower, upper } => {
            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                String::from("Unavailable")
            } else {
                let fmt_bound = |bound: &CiBound, is_lower: bool| match bound {
                    CiBound::Finite(v) => format_docx_number(*v),
                    CiBound::Open => String::from(if is_lower { "-\u{221e}" } else { "+\u{221e}" }),
                    CiBound::Unavailable => String::from("Unavailable"),
                };
                format!("[{}, {}]", fmt_bound(lower, true), fmt_bound(upper, false))
            }
        }
        ResultCell::PValue { raw, formatted, stars } => {
            let base = if formatted.trim().is_empty() {
                if raw.is_finite() { p_format.format_p(*raw) } else { String::new() }
            } else {
                formatted.trim().to_owned()
            };
            let trimmed_stars = stars.trim();
            if trimmed_stars.is_empty() {
                base
            } else if base.is_empty() {
                trimmed_stars.to_owned()
            } else {
                format!("{base} ({trimmed_stars})")
            }
        }
        ResultCell::Text(s) => s.clone(),
        ResultCell::Boolean(b) => String::from(if *b { "Yes" } else { "No" }),
    }
}

fn result_sheet_to_docx_tabs(sheet: &ResultSheet) -> Vec<DocxTable> {
    let p_format = sheet.analysis.p_value_format;
    let multi_tab = sheet.tabs.len() > 1;
    let mut tables = Vec::with_capacity(sheet.tabs.len());
    for tab in &sheet.tabs {
        if tab.column_headers.is_empty() && tab.rows.is_empty() {
            continue;
        }
        let include_row_labels = !tab.row_labels.is_empty();
        let data_col_count = tab.column_headers.len().max(tab.rows.iter().map(Vec::len).max().unwrap_or(0));
        let mut headers = Vec::with_capacity(data_col_count + usize::from(include_row_labels));
        if include_row_labels {
            headers.push(String::new());
        }
        headers.extend(tab.column_headers.iter().cloned());

        let mut rows = Vec::with_capacity(tab.rows.len());
        for (r_idx, row) in tab.rows.iter().enumerate() {
            let mut out_row = Vec::with_capacity(data_col_count + usize::from(include_row_labels));
            if include_row_labels {
                out_row.push(tab.row_labels.get(r_idx).cloned().unwrap_or_default());
            }
            for c_idx in 0..data_col_count {
                let cell_text = row.get(c_idx).map_or_else(String::new, |c| format_docx_result_cell(c, p_format));
                out_row.push(cell_text);
            }
            rows.push(out_row);
        }

        let subtitle = if multi_tab && !tab.title.trim().is_empty() { Some(tab.title.clone()) } else { None };
        tables.push(DocxTable { subtitle, headers, rows });
    }
    tables
}

struct OoxmlFigureBatchOpts<'a> {
    vector_format: OoxmlVectorFormat,
    outline_text: bool,
    dpi: u16,
    pointer_prefix: &'a str,
    format_label: &'a str,
    context: &'a str,
}

struct RenderedOoxmlFigures {
    figures: Vec<(String, OoxmlFigure)>,
    warnings: Vec<ChartWarning>,
    first_dims: Option<(f64, f64)>,
}

fn compile_and_render_ooxml_figures(
    doc: &ProjectDocument,
    sheet_ids: &[SheetId],
    opts: &OoxmlFigureBatchOpts<'_>,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
) -> Result<RenderedOoxmlFigures, EngineError> {
    let mut compiled_by_id: BTreeMap<SheetId, (String, ChartScene)> = BTreeMap::new();
    for (idx, sid) in sheet_ids.iter().enumerate() {
        check_cancelled(cancelled, opts.context)?;
        if !compiled_by_id.contains_key(sid) {
            let ptr = format!("{}/{idx}", opts.pointer_prefix);
            compiled_by_id.insert(sid.clone(), compile_ooxml_visual_sheet(doc, sid, &ptr, typography)?);
        }
    }

    let mut total_primitives: usize = 0;
    for sid in sheet_ids {
        let (_, scene) =
            compiled_by_id.get(sid).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
        total_primitives = total_primitives.saturating_add(scene.primitives.len());
        if total_primitives > MAX_OOXML_TOTAL_PRIMITIVES {
            return Err(EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!("{} primitive count {total_primitives} exceeds maximum {MAX_OOXML_TOTAL_PRIMITIVES}", opts.format_label),
            )
            .with_remediation("Reduce chart complexity or split the export into fewer figures.")
            .with_details(json!({
                "pointer": opts.pointer_prefix,
                "primitive_count": total_primitives,
                "max_primitives": MAX_OOXML_TOTAL_PRIMITIVES,
                "figure_count": sheet_ids.len(),
            })));
        }
    }

    let mut rendered_by_id: BTreeMap<SheetId, (OoxmlFigure, Vec<ChartWarning>)> = BTreeMap::new();
    let mut figures: Vec<(String, OoxmlFigure)> = Vec::with_capacity(sheet_ids.len());
    let mut warnings: Vec<ChartWarning> = Vec::new();
    let mut first_dims: Option<(f64, f64)> = None;

    for sid in sheet_ids {
        check_cancelled(cancelled, opts.context)?;
        let (sheet_title, scene) =
            compiled_by_id.get(sid).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
        if first_dims.is_none() {
            first_dims = Some((scene.width_pt, scene.height_pt));
        }
        if !rendered_by_id.contains_key(sid) {
            let rendered = render_ooxml_figure(sheet_title.clone(), scene, opts.vector_format, opts.outline_text, opts.dpi, typography)?;
            rendered_by_id.insert(sid.clone(), rendered);
        }
        let (figure, fig_warnings) = rendered_by_id
            .get(sid)
            .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("rendered figure missing for `{sid}`")))?;
        warnings.extend(fig_warnings.iter().cloned());
        figures.push((sheet_title.clone(), figure.clone()));
    }

    Ok(RenderedOoxmlFigures { figures, warnings, first_dims })
}

/// Export ordered graph/layout sheets to a PowerPoint (`.pptx`) presentation.
///
/// # Errors
/// Returns [`EngineError`] on empty selection, missing or non-visual sheets, invalid DPI,
/// slide or primitive resource-limit violations, cancellation, or OOXML packaging failure.
pub fn export_pptx_artifact(
    doc: &ProjectDocument,
    req: &PptxExportRequest,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    export_pptx_artifact_with_typography(doc, req, ExportTypography::global_default(), cancelled, context)
}

fn export_pptx_artifact_with_typography(
    doc: &ProjectDocument,
    req: &PptxExportRequest,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    if req.sheet_ids.is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`sheet_ids` must contain at least one graph or layout sheet ID")
            .with_remediation("Pass one or more graph or layout sheet IDs in `sheet_ids`.")
            .with_details(json!({ "pointer": "/sheet_ids" })));
    }
    if req.sheet_ids.len() > MAX_PPTX_SLIDES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("PowerPoint slide count {} exceeds maximum {MAX_PPTX_SLIDES}", req.sheet_ids.len()),
        )
        .with_remediation("Export fewer slides or split into multiple `.pptx` presentations.")
        .with_details(json!({
            "pointer": "/sheet_ids",
            "slide_count": req.sheet_ids.len(),
            "max_slides": MAX_PPTX_SLIDES,
        })));
    }
    let dpi = validate_dpi(req.dpi)?;
    let batch = compile_and_render_ooxml_figures(
        doc,
        &req.sheet_ids,
        &OoxmlFigureBatchOpts {
            vector_format: req.vector_format,
            outline_text: req.outline_text,
            dpi,
            pointer_prefix: "/sheet_ids",
            format_label: "PowerPoint",
            context,
        },
        typography,
        cancelled,
    )?;
    let slides: Vec<PptxSlide> =
        batch.figures.into_iter().map(|(sheet_title, figure)| PptxSlide { title: req.include_titles.then_some(sheet_title), figure }).collect();

    let opts = PptxExportOptions {
        slide_size: req.slide_size,
        title: req.title.clone().or_else(|| Some(doc.title.clone())),
        ..PptxExportOptions::default()
    };
    let bytes = export_pptx_bytes(&slides, &opts)?;
    let target_id = if let [only] = req.sheet_ids.as_slice() { only.as_str().to_owned() } else { String::from("multi-slide") };
    Ok(ExportedArtifact {
        target_id,
        bytes,
        page_count: slides.len(),
        width_pt: batch.first_dims.map(|(w, _)| w),
        height_pt: batch.first_dims.map(|(_, h)| h),
        warnings: batch.warnings,
        raster: None,
    })
}

/// Export selected figures, result tables, and/or statistical methods report to a Word (`.docx`) document.
///
/// # Errors
/// Returns [`EngineError`] on empty selection, missing or wrong-kind sheets, failed result sheets,
/// invalid DPI, figure/table/primitive resource-limit violations, cancellation, or OOXML packaging failure.
pub fn export_docx_artifact(
    doc: &ProjectDocument,
    req: &DocxExportRequest,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    export_docx_artifact_with_typography(doc, req, ExportTypography::global_default(), cancelled, context)
}

fn export_docx_artifact_with_typography(
    doc: &ProjectDocument,
    req: &DocxExportRequest,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    if req.figure_sheet_ids.is_empty() && req.result_sheet_ids.is_empty() && !req.include_methods {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "Word export requires at least one figure, result sheet, or `include_methods: true`",
        )
        .with_remediation("Specify `figure_sheet_ids`, `result_sheet_ids`, or set `include_methods: true`.")
        .with_details(json!({ "pointer": "/figure_sheet_ids" })));
    }
    if req.figure_sheet_ids.len() > MAX_DOCX_FIGURES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("Word figure count {} exceeds maximum {MAX_DOCX_FIGURES}", req.figure_sheet_ids.len()),
        )
        .with_remediation("Export fewer figures or split into multiple `.docx` documents.")
        .with_details(json!({
            "pointer": "/figure_sheet_ids",
            "figure_count": req.figure_sheet_ids.len(),
            "max_figures": MAX_DOCX_FIGURES,
        })));
    }
    if req.result_sheet_ids.len() > MAX_DOCX_RESULT_TABLES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("Word result table count {} exceeds maximum {MAX_DOCX_RESULT_TABLES}", req.result_sheet_ids.len()),
        )
        .with_remediation("Export fewer result tables or split into multiple `.docx` documents.")
        .with_details(json!({
            "pointer": "/result_sheet_ids",
            "result_table_count": req.result_sheet_ids.len(),
            "max_result_tables": MAX_DOCX_RESULT_TABLES,
        })));
    }
    let dpi = validate_dpi(req.dpi)?;

    let methods_target_ids: Vec<SheetId> = if req.include_methods {
        if !req.result_sheet_ids.is_empty() { req.result_sheet_ids.clone() } else { doc.result_sheets.iter().map(|r| r.id.clone()).collect() }
    } else {
        Vec::new()
    };
    if methods_target_ids.len() > MAX_DOCX_RESULT_TABLES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("Word methods result sheet count {} exceeds maximum {MAX_DOCX_RESULT_TABLES}", methods_target_ids.len()),
        )
        .with_remediation("Select fewer result sheets in `result_sheet_ids` or split into multiple `.docx` documents.")
        .with_details(json!({
            "pointer": "/result_sheet_ids",
            "result_table_count": methods_target_ids.len(),
            "max_result_tables": MAX_DOCX_RESULT_TABLES,
        })));
    }
    if req.figure_sheet_ids.is_empty() && req.result_sheet_ids.is_empty() && methods_target_ids.is_empty() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "Word export selection is empty: no figures or result sheets available for methods report",
        )
        .with_remediation("Add a graph, layout, or result sheet before exporting to Word.")
        .with_details(json!({ "pointer": "/result_sheet_ids" })));
    }

    let fig_batch = compile_and_render_ooxml_figures(
        doc,
        &req.figure_sheet_ids,
        &OoxmlFigureBatchOpts {
            vector_format: req.vector_format,
            outline_text: req.outline_text,
            dpi,
            pointer_prefix: "/figure_sheet_ids",
            format_label: "Word",
            context,
        },
        typography,
        cancelled,
    )?;

    let mut items = Vec::with_capacity(fig_batch.figures.len().saturating_add(req.result_sheet_ids.len()));
    let mut warnings = fig_batch.warnings;
    let first_dims = fig_batch.first_dims;
    let mut warned_result_ids: Vec<SheetId> = Vec::new();
    let mut cached_result_tabs: BTreeMap<SheetId, (String, Vec<DocxTable>)> = BTreeMap::new();

    for (sheet_title, figure) in fig_batch.figures {
        items.push(DocxItem::Figure { caption: Some(sheet_title), figure });
    }

    for (idx, sid) in req.result_sheet_ids.iter().enumerate() {
        check_cancelled(cancelled, context)?;
        if let Some((title, tabs)) = cached_result_tabs.get(sid) {
            items.push(DocxItem::ResultTable { title: title.clone(), tabs: tabs.clone() });
            continue;
        }
        let ptr = format!("/result_sheet_ids/{idx}");
        let rs = match doc.result_sheet(sid) {
            Some(rs) => rs,
            None if sheet_exists_in_document(doc, sid) => {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet `{sid}` is not a result sheet"))
                    .with_remediation("Supply only result sheet IDs in `result_sheet_ids`.")
                    .with_details(json!({ "pointer": ptr, "sheet_id": sid.as_str() })));
            }
            None => {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{sid}` not found"))
                    .with_remediation("Inspect available result sheet IDs before retrying.")
                    .with_details(json!({ "pointer": ptr, "sheet_id": sid.as_str() })));
            }
        };
        ensure_result_sheet_csv_exportable(rs)?;
        if let Some(msg) = result_sheet_export_warning(rs) {
            warnings.push(ChartWarning::new("imported_result_provenance", msg));
            warned_result_ids.push(sid.clone());
        }
        if matches!(rs.status, ResultStatus::Dirty) {
            warnings.push(ChartWarning::new(
                "pending_result_sheet",
                format!("result sheet `{}` is pending recalculation; exported table may be stale", rs.id),
            ));
        }
        let title = rs.title().to_owned();
        let tabs = result_sheet_to_docx_tabs(rs);
        cached_result_tabs.insert(sid.clone(), (title.clone(), tabs.clone()));
        items.push(DocxItem::ResultTable { title, tabs });
    }

    if req.include_methods && !methods_target_ids.is_empty() {
        if req.methods_scope == ReportScope::Methods {
            items.push(DocxItem::Heading { level: 1, text: String::from("Statistical Methods") });
        }
        let multi_methods = methods_target_ids.len() > 1;
        for sid in &methods_target_ids {
            check_cancelled(cancelled, context)?;
            if let Some(rs) = doc.result_sheet(sid) {
                if !warned_result_ids.contains(sid)
                    && let Some(msg) = result_sheet_export_warning(rs)
                {
                    warnings.push(ChartWarning::new("imported_result_provenance", msg));
                    warned_result_ids.push(sid.clone());
                }
                if req.methods_scope == ReportScope::Methods && multi_methods {
                    items.push(DocxItem::Heading { level: 2, text: rs.title().to_owned() });
                }
            }
            let blocks = build_methods_report_blocks(doc, sid, req.methods_scope, SoftwareAttribution::running())?;
            let skip_duplicate_tables = req.methods_scope == ReportScope::FullReport && req.result_sheet_ids.contains(sid);
            append_report_blocks_to_docx(blocks, &mut items, skip_duplicate_tables);
        }
    }

    let doc_input = DocxDocumentInput { title: req.title.clone().or_else(|| Some(doc.title.clone())), items };
    let bytes = export_docx_bytes(&doc_input, &DocxExportOptions::default())?;
    let total_targets = req.figure_sheet_ids.len().saturating_add(req.result_sheet_ids.len());
    let target_id = if total_targets == 1 {
        req.figure_sheet_ids.first().or_else(|| req.result_sheet_ids.first()).map_or_else(|| String::from("document"), |id| id.as_str().to_owned())
    } else {
        String::from("document")
    };
    Ok(ExportedArtifact {
        target_id,
        bytes,
        page_count: 1,
        width_pt: first_dims.map(|(w, _)| w),
        height_pt: first_dims.map(|(_, h)| h),
        warnings,
        raster: None,
    })
}

/// Export a figure or tabular artifact from `doc` in SVG, PDF, PNG, TIFF, EMF, CSV, JSON, PPTX, or DOCX format.
///
/// Resolves [`ExportTypography`] once before scene compilation (using [`ExportTypography::with_custom_ttf`]
/// when `PdfExportOptions::embedded_truetype_font` is supplied, else [`ExportTypography::global_default`]),
/// enforces PDF page and primitive budgets, strict or capped raster limits, cooperative cancellation,
/// and the failed-result CSV export guard uniformly across engine commands, MCP, control I/O, and CLI.
///
/// # Errors
/// Returns [`EngineError`] with structured [`ErrorCode`] for missing targets, invalid options,
/// failed result sheets, resource-limit violations, cancellation, or rendering/encoding failures.
pub fn export_document_artifact(
    doc: &ProjectDocument,
    request: &ExportArtifactRequest,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    if let ExportArtifactFormat::Pdf { options, .. } = &request.format
        && let Some(bytes) = options.embedded_truetype_font.as_deref()
    {
        let custom = ExportTypography::with_custom_ttf(bytes)
            .map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("invalid embedded TrueType font: {err}")))?;
        return export_document_artifact_with_typography(doc, request, &custom, cancelled, context);
    }
    export_document_artifact_with_typography(doc, request, ExportTypography::global_default(), cancelled, context)
}

/// Export a figure or tabular artifact from `doc` using an explicit [`ExportTypography`] for both
/// scene compilation (layout/tick measurement) and backend rendering/outlining.
///
/// # Errors
/// Returns [`EngineError`] with structured [`ErrorCode`] for missing targets, invalid options,
/// failed result sheets, resource-limit violations, cancellation, or rendering/encoding failures.
pub fn export_document_artifact_with_typography(
    doc: &ProjectDocument,
    request: &ExportArtifactRequest,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    check_cancelled(cancelled, context)?;
    match &request.format {
        ExportArtifactFormat::Svg { options } => {
            let (id, scene) = resolve_visual_scene(doc, &request.target, typography)?;
            check_cancelled(cancelled, context)?;
            let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
            let svg = render_svg_with_typography(&scene, options, typography, Some(&mut fallbacks))?;
            let mut warnings = scene.warnings.clone();
            if options.embed_fonts && !options.outline_text && !typography.has_primary_face() && !curvebook_svg::has_embeddable_bundled_fonts() {
                warnings.push(ChartWarning::new(
                    "svg_embed_fonts_unavailable",
                    "embed_fonts was requested, but no embeddable TrueType fonts are available in this build; exported editable SVG relies on system font fallbacks (use outline_text for portable glyph shapes)",
                ));
            }
            append_fallback_warnings(&mut warnings, &fallbacks);
            Ok(ExportedArtifact {
                target_id: id.as_str().to_owned(),
                bytes: svg.into_bytes(),
                page_count: 1,
                width_pt: Some(scene.width_pt),
                height_pt: Some(scene.height_pt),
                warnings,
                raster: None,
            })
        }
        ExportArtifactFormat::Pdf { options, all_graphs, sheet_ids } => export_pdf_artifact(
            doc,
            &request.target,
            &PdfExportParams { options, all_graphs: *all_graphs, sheet_ids: sheet_ids.as_deref() },
            typography,
            cancelled,
            context,
        ),
        ExportArtifactFormat::Png { width_px, height_px, dpi, sizing, transparent_bg, grayscale } => export_raster_artifact(
            doc,
            &request.target,
            RasterExportParams {
                width_px: *width_px,
                height_px: *height_px,
                dpi: *dpi,
                sizing: *sizing,
                codec: RasterCodec::Png,
                transparent_bg: *transparent_bg,
                grayscale: *grayscale,
            },
            typography,
            cancelled,
            context,
        ),
        ExportArtifactFormat::Tiff { width_px, height_px, dpi, compression, sizing, transparent_bg, grayscale } => export_raster_artifact(
            doc,
            &request.target,
            RasterExportParams {
                width_px: *width_px,
                height_px: *height_px,
                dpi: *dpi,
                sizing: *sizing,
                codec: RasterCodec::Tiff(*compression),
                transparent_bg: *transparent_bg,
                grayscale: *grayscale,
            },
            typography,
            cancelled,
            context,
        ),
        ExportArtifactFormat::Jpg { width_px, height_px, dpi, quality, sizing, grayscale } => export_raster_artifact(
            doc,
            &request.target,
            RasterExportParams {
                width_px: *width_px,
                height_px: *height_px,
                dpi: *dpi,
                sizing: *sizing,
                codec: RasterCodec::Jpg { quality: *quality },
                transparent_bg: false,
                grayscale: *grayscale,
            },
            typography,
            cancelled,
            context,
        ),
        ExportArtifactFormat::Emf { require_kind } => export_emf_artifact(doc, &request.target, *require_kind, typography, cancelled, context),
        ExportArtifactFormat::Csv { options, tab_id, tab_index, tidy } => {
            export_csv_artifact(doc, &request.target, options, tab_id.as_deref(), *tab_index, *tidy)
        }
        ExportArtifactFormat::Json { pretty } => export_json_artifact(doc, &request.target, *pretty),
        ExportArtifactFormat::Pptx(pptx_req) => export_pptx_artifact_with_typography(doc, pptx_req, typography, cancelled, context),
        ExportArtifactFormat::Docx(docx_req) => export_docx_artifact_with_typography(doc, docx_req, typography, cancelled, context),
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::ErrorCode;
    use curvebook_pdf::{PdfColorSpace, PdfVersion};
    use curvebook_render::TiffCompression;
    use curvebook_text::build_minimal_truetype_font;
    use serde_json::json;

    use super::{
        DEFAULT_PREVIEW_DPI, DocumentExportFormat, ExportOptionsSpec, MAX_RASTER_DPI, MIN_RASTER_DPI, parse_dpi, parse_dpi_str,
        parse_pdf_color_space, parse_pdf_version, parse_tiff_compression, pdf_version_str, validate_ttf_font_bytes,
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
}

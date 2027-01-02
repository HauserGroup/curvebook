//! Document artifact export services, raster/PDF/CSV option parsing, and SFNT font validation.

use std::sync::atomic::AtomicBool;

use curvebook_chart::{ChartWarning, ChartWarningSeverity};
use curvebook_doc::{ErrorCode, ProjectDocument, ResultSheet, ResultStatus, SheetId};
use curvebook_format::{CsvOptions, ImportWarning, OoxmlVectorFormat, PptxSlideSize, PzfxExportWarning};
use curvebook_pdf::{MAX_PDF_PAGES, MAX_PDF_TOTAL_PRIMITIVES, PdfExportOptions};
use curvebook_render::TiffCompression;
use curvebook_svg::{SvgExportOptions, render_svg_with_typography};
use curvebook_text::{ExportFallbackEvent, ExportTypography};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::EngineError;
use crate::methods_report::ReportScope;

mod ooxml;
mod options;
mod pdf;
mod raster;
mod resolve;
mod tabular;
#[cfg(test)]
mod tests;

pub use ooxml::{export_docx_artifact, export_pptx_artifact};
use ooxml::{export_docx_artifact_with_typography, export_pptx_artifact_with_typography};
pub use options::{
    ExportOptionApplicability, ExportOptionsSpec, load_validated_ttf_font, load_validated_ttf_font_bytes, ooxml_vector_format_str,
    parse_csv_delimiter_opt, parse_docx_methods_scope, parse_dpi, parse_dpi_opt, parse_dpi_str, parse_ooxml_vector_format, parse_pdf_color_space,
    parse_pdf_version, parse_pptx_slide_size, parse_tiff_compression, pdf_color_space_str, pdf_version_str, pptx_slide_size_str, resolve_tidy_flag,
    tiff_compression_str, validate_dpi, validate_ttf_font_bytes,
};
use pdf::{PdfExportParams, export_pdf_artifact};
use raster::{EmfExportParams, RasterCodec, RasterExportParams, export_emf_artifact, export_raster_artifact};
pub(crate) use resolve::pending_result_sheet_warning;
pub use resolve::{
    ExportSceneOptions, MAX_EXPORT_TARGET_WIDTH_PT, MIN_EXPORT_TARGET_WIDTH_PT, compile_visual_scene_for_export_with_options,
    compile_visual_scene_for_sheet, compile_visual_scene_for_sheet_with_typography, find_sheet_id_by_name, resolve_csv_export_target,
    resolve_csv_export_target_with_tab_index, resolve_json_target_by_name_or_id, resolve_preview_sheet_id, resolve_strict_raster_target,
    resolve_tabular_sheet_by_name_or_id, resolve_visual_sheet_by_name_or_id,
};
use resolve::{
    append_emf_transparency_warning, append_fallback_warnings, append_preflight_warnings, append_strict_preflight_warnings, check_cancelled,
    resolve_visual_scene_with_options,
};
use tabular::{export_csv_artifact, export_json_artifact};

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
    /// Reject dimensions or DPI that exceed [`curvebook_render::MAX_RASTER_DIM_PX`] or [`curvebook_render::MAX_RASTER_PIXELS`] with
    /// [`ErrorCode::ResourceLimit`] (used by `export.png`, `export.tiff`, `graph.exportPng`).
    StrictLimits,
    /// Proportionally cap oversized dimensions to the bounded interactive preview budget via
    /// [`curvebook_render::RenderTargetSpec::from_scene_capped`] (used by MCP and live-control preview/export endpoints).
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
        /// Optional result tab ID (requires a [`curvebook_doc::ResultSheet`] and `tidy == false`).
        tab_id: Option<String>,
        /// Optional zero-based result tab index (requires a [`curvebook_doc::ResultSheet`] and `tidy == false`).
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
    /// When `true`, refuse the export with a structured [`EngineError`] (`ErrorCode::Conflict`)
    /// before returning or writing any bytes if any non-informational degradation warning occurred
    /// (font fallback, missing glyphs, rejected embedded font, omitted fitted curve, missing/invalid
    /// image, or publication preflight warning).
    pub strict: bool,
}

impl ExportArtifactRequest {
    /// Construct a non-strict export request for `target` and `format`.
    #[must_use]
    pub const fn new(target: ExportTarget, format: ExportArtifactFormat) -> Self {
        Self { target, format, strict: false }
    }
}

/// Notices and dismissible design suggestions do not mean that the output is degraded.
fn is_informational_export_warning(warning: &ChartWarning) -> bool {
    warning.severity != ChartWarningSeverity::Error || warning.code == "custom_bracket_labels"
}

/// Warning for exporting an imported result: a notice, unless its source data changed after the import.
fn imported_result_warning(sheet: &ResultSheet, message: String) -> ChartWarning {
    let build = if matches!(sheet.status, ResultStatus::ImportedStale) { ChartWarning::new } else { ChartWarning::notice };
    build("imported_result_provenance", message)
}

/// Enforce strict publication export mode on a compiled/rendered [`ExportedArtifact`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::Conflict`] and structured `details.issues` whenever
/// `artifact.warnings` contains any non-informational degradation warning.
pub fn enforce_strict_export(artifact: &ExportedArtifact, context: &str) -> Result<(), EngineError> {
    let issues: Vec<&ChartWarning> = artifact.warnings.iter().filter(|w| !is_informational_export_warning(w)).collect();
    if issues.is_empty() {
        return Ok(());
    }
    let summary = issues.iter().map(|w| format!("{}: {}", w.code, w.message)).collect::<Vec<_>>().join("; ");
    let issue_json: Vec<serde_json::Value> = issues.iter().map(|w| json!({ "code": w.code, "message": w.message })).collect();
    Err(EngineError::with_code(
        ErrorCode::Conflict,
        format!("strict export refused `{context}` ({} issue{}): {summary}", issues.len(), if issues.len() == 1 { "" } else { "s" }),
    )
    .with_remediation("Resolve the listed typography, fitted-curve, image, or preflight issues, or omit `strict` / `--strict` to permit warnings.")
    .with_details(json!({
        "strict_export_refused": true,
        "context": context,
        "target_id": artifact.target_id,
        "issue_count": issues.len(),
        "issues": issue_json,
    })))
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
    export_document_artifact_with_scene_options(doc, request, &ExportSceneOptions::default(), typography, cancelled, context)
}

/// Export a figure or tabular artifact from `doc` applying non-destructive scaling/crop
/// [`ExportSceneOptions`] before rendering (`FIG-A11`, `R38.42`).
///
/// # Errors
/// Returns [`EngineError`] with structured [`ErrorCode`] for invalid scene options, missing
/// targets, failed result sheets, resource-limit violations, cancellation, or rendering failures.
pub fn export_document_artifact_with_scene_options(
    doc: &ProjectDocument,
    request: &ExportArtifactRequest,
    scene_opts: &ExportSceneOptions,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    check_cancelled(cancelled, context)?;
    let artifact = match &request.format {
        ExportArtifactFormat::Svg { options } => {
            let (id, scene) = resolve_visual_scene_with_options(doc, &request.target, typography, scene_opts)?;
            check_cancelled(cancelled, context)?;
            let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
            let svg = render_svg_with_typography(&scene, options, typography, Some(&mut fallbacks))?;
            let mut warnings = scene.warnings.clone();
            if request.strict {
                append_strict_preflight_warnings(&mut warnings, &scene, typography);
            }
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
            &PdfExportParams { options, all_graphs: *all_graphs, sheet_ids: sheet_ids.as_deref(), strict: request.strict, scene_opts },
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
                scene_opts: *scene_opts,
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
                scene_opts: *scene_opts,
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
                scene_opts: *scene_opts,
            },
            typography,
            cancelled,
            context,
        ),
        ExportArtifactFormat::Emf { require_kind } => export_emf_artifact(
            doc,
            &request.target,
            EmfExportParams { require_kind: *require_kind, strict: request.strict, scene_opts },
            typography,
            cancelled,
            context,
        ),
        ExportArtifactFormat::Csv { options, tab_id, tab_index, tidy } => {
            export_csv_artifact(doc, &request.target, options, tab_id.as_deref(), *tab_index, *tidy)
        }
        ExportArtifactFormat::Json { pretty } => export_json_artifact(doc, &request.target, *pretty),
        ExportArtifactFormat::Pptx(pptx_req) => {
            export_pptx_artifact_with_typography(doc, pptx_req, request.strict, typography, scene_opts, cancelled, context)
        }
        ExportArtifactFormat::Docx(docx_req) => {
            export_docx_artifact_with_typography(doc, docx_req, request.strict, typography, scene_opts, cancelled, context)
        }
    }?;
    if request.strict {
        enforce_strict_export(&artifact, context)?;
    }
    Ok(artifact)
}

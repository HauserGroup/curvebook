//! Vector and raster figure export commands (`export.*`, `graph.export*`, `layout.export*`).

use std::fmt;

use curvebook_chart::{ChartScene, ChartWarning};
use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
use curvebook_pdf::{PdfColorSpace, PdfExportOptions};
use curvebook_render::TiffCompression;
use curvebook_svg::SvgExportOptions;
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as DeError, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::helpers::{bad_input, bad_input_ptr, check_mcp_inline_return_budget, encode_base64, parse_sheet_id};
use super::params::NonEmptyStrSchema;
use super::{CommandSpec, Ctx};
use crate::services::{
    DEFAULT_EXPORT_DPI, DocxExportRequest, EmfSheetKind, ExportArtifactFormat, ExportArtifactRequest, ExportTarget, PptxExportRequest,
    RasterSizingPolicy, compile_visual_scene_for_sheet, export_document_artifact, ooxml_vector_format_str, parse_docx_methods_scope,
    parse_ooxml_vector_format, parse_pptx_slide_size, pptx_slide_size_str,
};
use crate::{CommandOutcome, EngineError};

/// Return all registered figure export command specifications.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::EXPORT_SPECS
}

/// Build a figure export outcome that states every scene warning, so an omitted fitted curve (failed,
/// pending recalculation, or missing) is reported rather than leaving a figure that looks complete.
///
/// The warnings appear in the payload as `warnings: [{code, message}]` with `warnings_count`, and in
/// [`CommandOutcome::warnings`] as `code: message` lines that the CLI, batch runner, and desktop show.
fn figure_export_outcome(command_id: &str, message: &str, mut payload: Value, warnings: &[ChartWarning]) -> CommandOutcome {
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("warnings_count"), json!(warnings.len()));
        obj.insert(String::from("warnings"), Value::Array(warnings.iter().map(|w| json!({ "code": w.code, "message": w.message })).collect()));
    }
    let message = if warnings.is_empty() { message.to_owned() } else { format!("{message} with {} warning(s)", warnings.len()) };
    let mut outcome = CommandOutcome::read_only(command_id, message, payload);
    outcome.warnings = warnings.iter().map(|w| format!("{}: {}", w.code, w.message)).collect();
    outcome
}

// ---------------------------------------------------------------------------
// Shared Export & Serde Utilities (reused across sibling cmd modules)
// ---------------------------------------------------------------------------

/// Compile either a graph sheet or a layout sheet into a device-independent [`ChartScene`].
pub(super) fn compile_scene_for_sheet(doc: &ProjectDocument, id: &SheetId) -> Result<ChartScene, EngineError> {
    compile_visual_scene_for_sheet(doc, id)
}

struct WholeU64Visitor {
    max: u64,
}

impl<'de> Visitor<'de> for WholeU64Visitor {
    type Value = Option<u64>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a whole non-negative integer in 0..={} or null", self.max)
    }

    fn visit_none<E: DeError>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: DeError>(self) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_u64<E: DeError>(self, value: u64) -> Result<Self::Value, E> {
        if value > self.max {
            return Err(E::custom(format!("integer {value} exceeds maximum {}", self.max)));
        }
        Ok(Some(value))
    }

    fn visit_i64<E: DeError>(self, value: i64) -> Result<Self::Value, E> {
        let unsigned = u64::try_from(value).map_err(|_| E::custom(format!("expected non-negative integer, got {value}")))?;
        self.visit_u64(unsigned)
    }

    fn visit_f64<E: DeError>(self, value: f64) -> Result<Self::Value, E> {
        // Exact IEEE-754 whole-integer conversion up to 2^53 - 1 so `300.0` parses identically to `300`.
        let parsed = crate::cmd::analysis::whole_f64_to_u64(value)
            .ok_or_else(|| E::custom(format!("expected finite non-negative whole integer, got {value}")))?;
        self.visit_u64(parsed)
    }
}

/// Deserialize an optional `u8`, accepting exact whole-number JSON floats such as `2.0`.
pub(super) fn de_opt_u8<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u8>, D::Error> {
    let raw = deserializer.deserialize_option(WholeU64Visitor { max: u64::from(u8::MAX) })?;
    raw.map(|v| u8::try_from(v).map_err(|_| D::Error::custom(format!("value {v} exceeds u8::MAX")))).transpose()
}

/// Deserialize an optional `u16`, accepting exact whole-number JSON floats such as `300.0`.
pub(super) fn de_opt_u16<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u16>, D::Error> {
    let raw = deserializer.deserialize_option(WholeU64Visitor { max: u64::from(u16::MAX) })?;
    raw.map(|v| u16::try_from(v).map_err(|_| D::Error::custom(format!("value {v} exceeds u16::MAX")))).transpose()
}

/// Deserialize an optional `u32`, accepting exact whole-number JSON floats such as `1200.0`.
pub(super) fn de_opt_u32<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    let raw = deserializer.deserialize_option(WholeU64Visitor { max: u64::from(u32::MAX) })?;
    raw.map(|v| u32::try_from(v).map_err(|_| D::Error::custom(format!("value {v} exceeds u32::MAX")))).transpose()
}

/// Deserialize an optional `usize`, accepting exact whole-number JSON floats such as `0.0`.
pub(super) fn de_opt_usize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<usize>, D::Error> {
    let raw = deserializer.deserialize_option(WholeU64Visitor { max: usize::MAX as u64 })?;
    raw.map(|v| usize::try_from(v).map_err(|_| D::Error::custom(format!("value {v} exceeds usize::MAX")))).transpose()
}

fn insert_optional_inline_base64(payload: &mut Value, return_bytes: bool, bytes: &[u8]) {
    if return_bytes && let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("base64"), json!(encode_base64(bytes)));
    }
}

// ---------------------------------------------------------------------------
// Schemas & Typed Parameter Structs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportSvgParams {
    /// Graph or layout sheet ID to export.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional output file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include inline `svg` markup in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Format SVG XML with indentation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pretty: Option<bool>,
    /// Include leading XML declaration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_xml_declaration: Option<bool>,
    /// Include document metadata block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_metadata: Option<bool>,
    /// Embed bundled font faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embed_fonts: Option<bool>,
    /// Numeric coordinate decimal precision (0..=255).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u8")]
    pub precision: Option<u8>,
    /// Convert glyphs into vector outline paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_text: Option<bool>,
    /// Omit opaque sheet canvas background fill for transparent SVG export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparent_bg: Option<bool>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPdfParams {
    /// Graph or layout sheet ID for single-page PDF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// Ordered sheet IDs for multi-page PDF export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<NonEmptyStrSchema>>")]
    pub sheet_ids: Option<Vec<String>>,
    /// Optional output PDF file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded PDF bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// PDF output color space (`srgb`, `cmyk`, or `grayscale`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_space: Option<String>,
    /// Compress PDF content streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compress_streams: Option<bool>,
    /// Optional PDF document title metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Outline text glyphs into vector paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_text: Option<bool>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPngParams {
    /// Graph or layout sheet ID to rasterize.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional output PNG file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded PNG bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Explicit raster width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u32")]
    #[schemars(range(min = 1))]
    pub width_px: Option<u32>,
    /// Explicit raster height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u32")]
    #[schemars(range(min = 1))]
    pub height_px: Option<u32>,
    /// Target resolution in dots per inch (default 300).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u16")]
    #[schemars(range(min = 1))]
    pub dpi: Option<u16>,
    /// Use transparent alpha=0 sheet canvas background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparent_bg: Option<bool>,
    /// Convert raster output to grayscale (`sRGB` when `false` or omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grayscale: Option<bool>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportTiffParams {
    /// Graph or layout sheet ID to rasterize.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional output TIFF file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded TIFF bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Explicit raster width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u32")]
    #[schemars(range(min = 1))]
    pub width_px: Option<u32>,
    /// Explicit raster height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u32")]
    #[schemars(range(min = 1))]
    pub height_px: Option<u32>,
    /// Target resolution in dots per inch (default 300).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u16")]
    #[schemars(range(min = 1))]
    pub dpi: Option<u16>,
    /// TIFF compression codec (`none`, `lzw`, `deflate`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression: Option<String>,
    /// Use transparent alpha=0 sheet canvas background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparent_bg: Option<bool>,
    /// Convert raster output to grayscale (`sRGB` when `false` or omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grayscale: Option<bool>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportJpgParams {
    /// Graph or layout sheet ID to rasterize.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional output JPEG file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded JPEG bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Explicit raster width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u32")]
    #[schemars(range(min = 1))]
    pub width_px: Option<u32>,
    /// Explicit raster height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u32")]
    #[schemars(range(min = 1))]
    pub height_px: Option<u32>,
    /// Target resolution in dots per inch (default 300).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u16")]
    #[schemars(range(min = 1))]
    pub dpi: Option<u16>,
    /// JPEG quality (`1..=100`, default 92).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u8")]
    #[schemars(range(min = 1, max = 100))]
    pub quality: Option<u8>,
    /// Convert raster output to grayscale (`sRGB` when `false` or omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grayscale: Option<bool>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportEmfParams {
    /// Target sheet ID to export to EMF.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional output EMF file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded EMF bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPptxParams {
    /// Ordered graph or layout sheet IDs to export (one slide per sheet).
    #[schemars(with = "Vec<NonEmptyStrSchema>")]
    pub sheet_ids: Vec<String>,
    /// Optional output PowerPoint (`.pptx`) file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded `.pptx` bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Slide aspect ratio (`16:9` default or `4:3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_size: Option<String>,
    /// Include each sheet's title above its slide figure (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_titles: Option<bool>,
    /// Figure embedding format (`svg` default = PNG + SVG blip, `emf`, or `png`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector_format: Option<String>,
    /// Outline SVG text glyphs into vector paths for font-independent rendering (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_text: Option<bool>,
    /// Raster resolution in dots per inch for PNG fallback/bitmap embedding (`18..=2400`, default `300`).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u16")]
    #[schemars(range(min = 18, max = 2400))]
    pub dpi: Option<u16>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportDocxParams {
    /// Ordered graph or layout sheet IDs to embed as figures.
    #[serde(default)]
    #[schemars(with = "Vec<NonEmptyStrSchema>")]
    pub figure_sheet_ids: Vec<String>,
    /// Ordered result sheet IDs to export as native Word tables.
    #[serde(default)]
    #[schemars(with = "Vec<NonEmptyStrSchema>")]
    pub result_sheet_ids: Vec<String>,
    /// Include statistical methods report section (default `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_methods: Option<bool>,
    /// Methods report scope (`methods` default or `full`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub methods_scope: Option<String>,
    /// Optional document title heading and core metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional output Word (`.docx`) file path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Include base64-encoded `.docx` bytes in response (defaults to `true` when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
    /// Figure embedding format (`svg` default = PNG + SVG blip, `emf`, or `png`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector_format: Option<String>,
    /// Outline SVG text glyphs into vector paths for font-independent rendering (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_text: Option<bool>,
    /// Raster resolution in dots per inch for PNG fallback/bitmap embedding (`18..=2400`, default `300`).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "de_opt_u16")]
    #[schemars(range(min = 18, max = 2400))]
    pub dpi: Option<u16>,
    /// Refuse export before writing any bytes when degradation warnings (font fallback, omitted curves, or preflight issues) occur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

// ---------------------------------------------------------------------------
// Command Runners
// ---------------------------------------------------------------------------

pub(crate) fn exec_export_svg(ctx: &mut Ctx<'_>, params: ExportSvgParams) -> Result<CommandOutcome, EngineError> {
    exec_svg_with_id(ctx, "export.svg", params)
}

pub(crate) fn exec_graph_export_svg(ctx: &mut Ctx<'_>, params: ExportSvgParams) -> Result<CommandOutcome, EngineError> {
    exec_svg_with_id(ctx, "graph.exportSvg", params)
}

fn exec_svg_with_id(ctx: &mut Ctx<'_>, command_id: &str, params: ExportSvgParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());

    let mut opts = SvgExportOptions::default();
    if let Some(p) = params.pretty {
        opts.pretty = p;
    }
    if let Some(xml) = params.include_xml_declaration {
        opts.include_xml_declaration = xml;
    }
    if let Some(meta) = params.include_metadata {
        opts.include_metadata = meta;
    }
    if let Some(emb) = params.embed_fonts {
        opts.embed_fonts = emb;
    }
    if let Some(prec) = params.precision {
        opts.precision = prec;
    }
    if let Some(ot) = params.outline_text {
        opts.outline_text = ot;
    }
    if let Some(tb) = params.transparent_bg {
        opts.transparent_bg = tb;
    }
    if opts.outline_text && opts.embed_fonts {
        return Err(bad_input_ptr(
            "/embed_fonts",
            "`embed_fonts: true` cannot be combined with `outline_text: true` because outlined text emits vector paths without font references",
        ));
    }

    let req = ExportArtifactRequest {
        target: ExportTarget::Explicit(id.clone()),
        format: ExportArtifactFormat::Svg { options: opts },
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), command_id)?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, command_id, artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "svg")?;
    let byte_len = artifact.bytes.len();
    let width_pt = artifact.width_pt.unwrap_or(0.0);
    let height_pt = artifact.height_pt.unwrap_or(0.0);
    let warnings = artifact.warnings.clone();

    let mut payload = json!({
        "sheet_id": id.as_str(),
        "byte_len": byte_len,
        "width_pt": width_pt,
        "height_pt": height_pt,
        "path": params.path,
    });
    if return_bytes {
        let svg = artifact.into_utf8_string()?;
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(String::from("svg"), json!(svg));
        }
    }

    Ok(figure_export_outcome(command_id, "exported SVG figure", payload, &warnings))
}

pub(crate) fn exec_export_pdf(ctx: &mut Ctx<'_>, params: ExportPdfParams) -> Result<CommandOutcome, EngineError> {
    exec_pdf_with_id(ctx, "export.pdf", params)
}

pub(crate) fn exec_graph_export_pdf(ctx: &mut Ctx<'_>, params: ExportPdfParams) -> Result<CommandOutcome, EngineError> {
    exec_pdf_with_id(ctx, "graph.exportPdf", params)
}

fn parse_pdf_color_space(raw: Option<&str>) -> Result<PdfColorSpace, EngineError> {
    let Some(token) = raw else {
        return Ok(PdfColorSpace::Srgb);
    };
    crate::services::parse_pdf_color_space(token).map_err(|mut err| {
        err.details = Some(json!({ "pointer": "/color_space", "color_space": token }));
        err
    })
}

fn exec_pdf_with_id(ctx: &mut Ctx<'_>, command_id: &str, params: ExportPdfParams) -> Result<CommandOutcome, EngineError> {
    if params.sheet_id.is_some() && params.sheet_ids.is_some() {
        return Err(bad_input_ptr("/sheet_ids", "cannot specify both `sheet_id` and `sheet_ids`")
            .with_remediation("Pass `sheet_id` for a single page or `sheet_ids` for a multi-page PDF, not both."));
    }
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());

    let color_space = parse_pdf_color_space(params.color_space.as_deref())?;
    let mut opts = PdfExportOptions { color_space, ..PdfExportOptions::default() };
    if let Some(comp) = params.compress_streams {
        opts.compress_streams = comp;
    }
    if let Some(title) = params.title {
        opts.title = Some(title);
    }
    if let Some(outline) = params.outline_text {
        opts.outline_text = outline;
    }

    let (target, sheet_ids) = if let Some(ids) = params.sheet_ids {
        let mut parsed_ids = Vec::with_capacity(ids.len());
        for raw_id in ids {
            parsed_ids.push(parse_sheet_id(&raw_id)?);
        }
        (ExportTarget::AutoOrExplicit(None), Some(parsed_ids))
    } else {
        let raw_id = params.sheet_id.ok_or_else(|| {
            bad_input_ptr("/sheet_id", "missing required parameter `sheet_id` or `sheet_ids`")
                .with_remediation("Pass `sheet_id` for a single page or `sheet_ids` for a multi-page PDF.")
        })?;
        (ExportTarget::Explicit(parse_sheet_id(&raw_id)?), None)
    };

    let req = ExportArtifactRequest {
        target,
        format: ExportArtifactFormat::Pdf { options: opts, all_graphs: false, sheet_ids },
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), command_id)?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, command_id, artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "pdf")?;

    let mut payload = json!({
        "sheet_id": artifact.target_id,
        "byte_len": artifact.bytes.len(),
        "page_count": artifact.page_count,
        "width_pt": artifact.width_pt.unwrap_or(0.0),
        "height_pt": artifact.height_pt.unwrap_or(0.0),
        "color_space": color_space,
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome(command_id, "exported PDF figure", payload, &artifact.warnings))
}

pub(crate) fn exec_export_png(ctx: &mut Ctx<'_>, params: ExportPngParams) -> Result<CommandOutcome, EngineError> {
    exec_png_with_id(ctx, "export.png", params)
}

pub(crate) fn exec_graph_export_png(ctx: &mut Ctx<'_>, params: ExportPngParams) -> Result<CommandOutcome, EngineError> {
    exec_png_with_id(ctx, "graph.exportPng", params)
}

fn exec_png_with_id(ctx: &mut Ctx<'_>, command_id: &str, params: ExportPngParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let req = ExportArtifactRequest {
        target: ExportTarget::Explicit(id.clone()),
        format: ExportArtifactFormat::Png {
            width_px: params.width_px,
            height_px: params.height_px,
            dpi: params.dpi,
            sizing: RasterSizingPolicy::StrictLimits,
            transparent_bg: params.transparent_bg.unwrap_or(false),
            grayscale: params.grayscale.unwrap_or(false),
        },
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), command_id)?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, command_id, artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "png")?;
    let raster = artifact.raster.ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "PNG export missing raster metadata"))?;

    let mut payload = json!({
        "sheet_id": id.as_str(),
        "byte_len": artifact.bytes.len(),
        "width_px": raster.width_px,
        "height_px": raster.height_px,
        "dpi": raster.dpi,
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome(command_id, "exported PNG figure", payload, &artifact.warnings))
}

fn parse_tiff_compression(raw: Option<&str>) -> Result<(&'static str, TiffCompression), EngineError> {
    let compression = match raw {
        None => TiffCompression::Deflate,
        Some(token) => crate::services::parse_tiff_compression(token).map_err(|mut err| {
            err.details = Some(json!({ "pointer": "/compression", "compression": token }));
            err
        })?,
    };
    let label = match compression {
        TiffCompression::None => "none",
        TiffCompression::Deflate => "deflate",
        TiffCompression::Lzw => "lzw",
    };
    Ok((label, compression))
}

pub(crate) fn exec_export_tiff(ctx: &mut Ctx<'_>, params: ExportTiffParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let (compression_label, compression) = parse_tiff_compression(params.compression.as_deref())?;
    let req = ExportArtifactRequest {
        target: ExportTarget::Explicit(id.clone()),
        format: ExportArtifactFormat::Tiff {
            width_px: params.width_px,
            height_px: params.height_px,
            dpi: params.dpi,
            compression,
            sizing: RasterSizingPolicy::StrictLimits,
            transparent_bg: params.transparent_bg.unwrap_or(false),
            grayscale: params.grayscale.unwrap_or(false),
        },
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), "export.tiff")?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "export.tiff", artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "tiff")?;
    let raster = artifact.raster.ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "TIFF export missing raster metadata"))?;

    let mut payload = json!({
        "sheet_id": id.as_str(),
        "byte_len": artifact.bytes.len(),
        "width_px": raster.width_px,
        "height_px": raster.height_px,
        "dpi": raster.dpi,
        "compression": compression_label,
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome("export.tiff", "exported TIFF figure", payload, &artifact.warnings))
}

pub(crate) fn exec_export_jpg(ctx: &mut Ctx<'_>, params: ExportJpgParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let quality = params.quality.unwrap_or(curvebook_render::DEFAULT_JPEG_QUALITY);
    if !(1..=100).contains(&quality) {
        return Err(bad_input(format!("invalid JPEG quality `{quality}` (expected 1..=100)"))
            .with_details(json!({ "pointer": "/quality", "quality": quality })));
    }
    let req = ExportArtifactRequest {
        target: ExportTarget::Explicit(id.clone()),
        format: ExportArtifactFormat::Jpg {
            width_px: params.width_px,
            height_px: params.height_px,
            dpi: params.dpi,
            quality,
            sizing: RasterSizingPolicy::StrictLimits,
            grayscale: params.grayscale.unwrap_or(false),
        },
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), "export.jpg")?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "export.jpg", artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "jpg")?;
    let raster = artifact.raster.ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "JPEG export missing raster metadata"))?;

    let mut payload = json!({
        "sheet_id": id.as_str(),
        "byte_len": artifact.bytes.len(),
        "width_px": raster.width_px,
        "height_px": raster.height_px,
        "dpi": raster.dpi,
        "quality": quality,
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome("export.jpg", "exported JPEG figure", payload, &artifact.warnings))
}

pub(crate) fn exec_graph_export_emf(ctx: &mut Ctx<'_>, params: ExportEmfParams) -> Result<CommandOutcome, EngineError> {
    exec_emf_with_kind(ctx, "graph.exportEmf", EmfSheetKind::Graph, params)
}

pub(crate) fn exec_layout_export_emf(ctx: &mut Ctx<'_>, params: ExportEmfParams) -> Result<CommandOutcome, EngineError> {
    exec_emf_with_kind(ctx, "layout.exportEmf", EmfSheetKind::Layout, params)
}

fn exec_emf_with_kind(ctx: &mut Ctx<'_>, command_id: &str, kind: EmfSheetKind, params: ExportEmfParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let req = ExportArtifactRequest {
        target: ExportTarget::Explicit(id.clone()),
        format: ExportArtifactFormat::Emf { require_kind: Some(kind) },
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), command_id)?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, command_id, artifact.bytes.len())?;
    let bytes_written = if params.path.is_some() {
        artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "emf")?;
        artifact.bytes.len()
    } else {
        0
    };
    let magic = artifact
        .bytes
        .get(40..44)
        .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
        .map_or_else(String::new, |bytes| format!("0x{:08X}", u32::from_le_bytes(bytes)));

    let mut payload = json!({
        "sheet_id": id.as_str(),
        "byte_len": artifact.bytes.len(),
        "bytes_written": bytes_written,
        "header_magic": magic,
        "width_pt": artifact.width_pt.unwrap_or(0.0),
        "height_pt": artifact.height_pt.unwrap_or(0.0),
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome(command_id, "exported EMF figure", payload, &artifact.warnings))
}

fn validate_ooxml_figure_options(
    vector_format: curvebook_format::OoxmlVectorFormat,
    has_dpi: bool,
    has_outline_text: bool,
) -> Result<(), EngineError> {
    match vector_format {
        curvebook_format::OoxmlVectorFormat::Emf => {
            if has_dpi {
                return Err(bad_input_ptr("/dpi", "`dpi` is not applicable when `vector_format` is `emf`"));
            }
            if has_outline_text {
                return Err(bad_input_ptr("/outline_text", "`outline_text` is not applicable when `vector_format` is `emf`"));
            }
        }
        curvebook_format::OoxmlVectorFormat::PngOnly => {
            if has_outline_text {
                return Err(bad_input_ptr("/outline_text", "`outline_text` is not applicable when `vector_format` is `png`"));
            }
        }
        curvebook_format::OoxmlVectorFormat::PngWithSvg => {}
    }
    Ok(())
}

pub(crate) fn exec_export_pptx(ctx: &mut Ctx<'_>, params: ExportPptxParams) -> Result<CommandOutcome, EngineError> {
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let mut parsed_ids = Vec::with_capacity(params.sheet_ids.len());
    for raw_id in &params.sheet_ids {
        parsed_ids.push(parse_sheet_id(raw_id)?);
    }
    let slide_size = parse_pptx_slide_size(params.slide_size.as_deref())?;
    let vector_format = parse_ooxml_vector_format(params.vector_format.as_deref())?;
    if parsed_ids.len() <= curvebook_pdf::MAX_PDF_PAGES {
        validate_ooxml_figure_options(vector_format, params.dpi.is_some(), params.outline_text.is_some())?;
    }
    let include_titles = params.include_titles.unwrap_or(true);
    let outline_text = params.outline_text.unwrap_or(true);
    let dpi = params.dpi.unwrap_or(DEFAULT_EXPORT_DPI);

    let req = ExportArtifactRequest {
        target: ExportTarget::AutoOrExplicit(None),
        format: ExportArtifactFormat::Pptx(PptxExportRequest {
            sheet_ids: parsed_ids,
            slide_size,
            include_titles,
            vector_format,
            outline_text,
            dpi,
            title: None,
        }),
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), "export.pptx")?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "export.pptx", artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "pptx")?;

    let mut payload = json!({
        "sheet_ids": params.sheet_ids,
        "slide_count": artifact.page_count,
        "slide_size": pptx_slide_size_str(slide_size),
        "vector_format": ooxml_vector_format_str(vector_format),
        "dpi": dpi,
        "byte_len": artifact.bytes.len(),
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome("export.pptx", "exported PowerPoint presentation", payload, &artifact.warnings))
}

pub(crate) fn exec_export_docx(ctx: &mut Ctx<'_>, params: ExportDocxParams) -> Result<CommandOutcome, EngineError> {
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let mut figure_ids = Vec::with_capacity(params.figure_sheet_ids.len());
    for raw_id in &params.figure_sheet_ids {
        figure_ids.push(parse_sheet_id(raw_id)?);
    }
    let mut result_ids = Vec::with_capacity(params.result_sheet_ids.len());
    for raw_id in &params.result_sheet_ids {
        result_ids.push(parse_sheet_id(raw_id)?);
    }
    let include_methods = params.include_methods.unwrap_or(false);
    let methods_scope = parse_docx_methods_scope(params.methods_scope.as_deref())?;
    let vector_format = parse_ooxml_vector_format(params.vector_format.as_deref())?;
    if figure_ids.len() <= curvebook_pdf::MAX_PDF_PAGES && result_ids.len() <= curvebook_pdf::MAX_PDF_PAGES {
        if !include_methods && params.methods_scope.is_some() {
            return Err(bad_input_ptr("/methods_scope", "`methods_scope` requires `include_methods: true`"));
        }
        if figure_ids.is_empty() {
            if params.vector_format.is_some() {
                return Err(bad_input_ptr("/vector_format", "`vector_format` applies only when `figure_sheet_ids` is non-empty"));
            }
            if params.outline_text.is_some() {
                return Err(bad_input_ptr("/outline_text", "`outline_text` applies only when `figure_sheet_ids` is non-empty"));
            }
            if params.dpi.is_some() {
                return Err(bad_input_ptr("/dpi", "`dpi` applies only when `figure_sheet_ids` is non-empty"));
            }
        } else {
            validate_ooxml_figure_options(vector_format, params.dpi.is_some(), params.outline_text.is_some())?;
        }
    }
    let outline_text = params.outline_text.unwrap_or(true);
    let dpi = params.dpi.unwrap_or(DEFAULT_EXPORT_DPI);

    let req = ExportArtifactRequest {
        target: ExportTarget::AutoOrExplicit(None),
        format: ExportArtifactFormat::Docx(DocxExportRequest {
            figure_sheet_ids: figure_ids,
            result_sheet_ids: result_ids,
            include_methods,
            methods_scope,
            title: params.title.clone(),
            vector_format,
            outline_text,
            dpi,
        }),
        strict: params.strict.unwrap_or(false),
    };
    let artifact = export_document_artifact(ctx.session.document(), &req, Some(ctx.cancelled), "export.docx")?;
    check_mcp_inline_return_budget(ctx.caller, return_bytes, "export.docx", artifact.bytes.len())?;
    artifact.write_if_requested_for_session(ctx.session, params.path.as_deref(), "docx")?;

    let mut payload = json!({
        "figure_sheet_ids": params.figure_sheet_ids,
        "result_sheet_ids": params.result_sheet_ids,
        "include_methods": include_methods,
        "methods_scope": methods_scope.as_str(),
        "vector_format": ooxml_vector_format_str(vector_format),
        "dpi": dpi,
        "byte_len": artifact.bytes.len(),
        "path": params.path,
    });
    insert_optional_inline_base64(&mut payload, return_bytes, &artifact.bytes);
    Ok(figure_export_outcome("export.docx", "exported Word document", payload, &artifact.warnings))
}

#[cfg(test)]
mod tests {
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

        let graph_png =
            session.execute("graph.exportPng", json!({ "sheet_id": "g1", "dpi": 360 })).expect("graph.exportPng honors uniform DPI scaling");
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
        let err_tiff_dim = session
            .execute("export.tiff", json!({ "sheet_id": "l_wide", "dpi": 720 }))
            .expect_err("oversized TIFF DPI width must return ResourceLimit");
        assert_eq!(err_tiff_dim.code, ErrorCode::ResourceLimit);

        // 600 DPI on 1000x1000 pt asks for 8333x8333 = 69,438,889 px (> MAX_RASTER_PIXELS): must fail cleanly.
        let err_png_pixels = session
            .execute("export.png", json!({ "sheet_id": "l_sq", "dpi": 600 }))
            .expect_err("over-pixel-budget PNG DPI must return ResourceLimit");
        assert_eq!(err_png_pixels.code, ErrorCode::ResourceLimit);
        let err_tiff_pixels = session
            .execute("export.tiff", json!({ "sheet_id": "l_sq", "dpi": 600 }))
            .expect_err("over-pixel-budget TIFF DPI must return ResourceLimit");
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
        let tiff_opaque_bytes =
            crate::cmd::helpers::decode_base64(tiff_opaque.payload["base64"].as_str().expect("base64")).expect("decode opaque tiff");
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
}

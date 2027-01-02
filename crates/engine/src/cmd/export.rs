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
    DEFAULT_EXPORT_DPI, DocxExportRequest, EmfSheetKind, ExportArtifactFormat, ExportArtifactRequest, ExportSceneOptions, ExportTarget,
    PptxExportRequest, RasterSizingPolicy, compile_visual_scene_for_sheet, export_document_artifact_with_scene_options, ooxml_vector_format_str,
    parse_docx_methods_scope, parse_ooxml_vector_format, parse_pptx_slide_size, pptx_slide_size_str,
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
    /// Crop output to the compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
    /// Optional target physical exported width in points (aspect-preserving recompile without mutating the source sheet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_width_pt: Option<f64>,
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
    /// Crop output to the compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
    /// Optional target physical exported width in points (aspect-preserving recompile without mutating the source sheet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_width_pt: Option<f64>,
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
    /// Crop output to the compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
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
    /// Crop output to the compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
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
    /// Crop output to the compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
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
    /// Crop output to the compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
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
    /// Crop embedded figures to their compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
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
    /// Crop embedded figures to their compiled scene ink bounding box plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_to_content: Option<bool>,
    /// Minimal margin in PostScript points around ink bounds when `crop_to_content` is enabled (default `4.0 pt`, `0..=144`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_margin_pt: Option<f64>,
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
    let scene_opts = ExportSceneOptions {
        crop_to_content: params.crop_to_content.unwrap_or(false),
        crop_margin_pt: params.crop_margin_pt,
        target_width_pt: params.target_width_pt,
    };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        command_id,
    )?;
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
    let scene_opts = ExportSceneOptions {
        crop_to_content: params.crop_to_content.unwrap_or(false),
        crop_margin_pt: params.crop_margin_pt,
        target_width_pt: params.target_width_pt,
    };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        command_id,
    )?;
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

fn raster_target_width_pt(width_px: Option<u32>, height_px: Option<u32>, dpi: Option<u16>) -> Option<f64> {
    if height_px.is_some() {
        return None;
    }
    let w_px = f64::from(width_px?);
    // Only an explicit DPI makes a pixel width a request for a new physical figure size.
    let eff_dpi = f64::from(dpi?.max(1));
    let w_pt = (w_px / eff_dpi) * 72.0;
    (w_pt.is_finite() && (crate::services::MIN_EXPORT_TARGET_WIDTH_PT..=crate::services::MAX_EXPORT_TARGET_WIDTH_PT).contains(&w_pt)).then_some(w_pt)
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
    let target_width_pt = raster_target_width_pt(params.width_px, params.height_px, params.dpi);
    let scene_opts =
        ExportSceneOptions { crop_to_content: params.crop_to_content.unwrap_or(false), crop_margin_pt: params.crop_margin_pt, target_width_pt };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        command_id,
    )?;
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
    let target_width_pt = raster_target_width_pt(params.width_px, params.height_px, params.dpi);
    let scene_opts =
        ExportSceneOptions { crop_to_content: params.crop_to_content.unwrap_or(false), crop_margin_pt: params.crop_margin_pt, target_width_pt };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        "export.tiff",
    )?;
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
    let target_width_pt = raster_target_width_pt(params.width_px, params.height_px, params.dpi);
    let scene_opts =
        ExportSceneOptions { crop_to_content: params.crop_to_content.unwrap_or(false), crop_margin_pt: params.crop_margin_pt, target_width_pt };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        "export.jpg",
    )?;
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
    let scene_opts =
        ExportSceneOptions { crop_to_content: params.crop_to_content.unwrap_or(false), crop_margin_pt: params.crop_margin_pt, target_width_pt: None };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        command_id,
    )?;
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
    let scene_opts =
        ExportSceneOptions { crop_to_content: params.crop_to_content.unwrap_or(false), crop_margin_pt: params.crop_margin_pt, target_width_pt: None };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        "export.pptx",
    )?;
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
            if params.crop_to_content.is_some() {
                return Err(bad_input_ptr("/crop_to_content", "`crop_to_content` applies only when `figure_sheet_ids` is non-empty"));
            }
            if params.crop_margin_pt.is_some() {
                return Err(bad_input_ptr("/crop_margin_pt", "`crop_margin_pt` applies only when `figure_sheet_ids` is non-empty"));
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
    let scene_opts =
        ExportSceneOptions { crop_to_content: params.crop_to_content.unwrap_or(false), crop_margin_pt: params.crop_margin_pt, target_width_pt: None };
    let artifact = export_document_artifact_with_scene_options(
        ctx.session.document(),
        &req,
        &scene_opts,
        curvebook_text::ExportTypography::global_default(),
        Some(ctx.cancelled),
        "export.docx",
    )?;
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
#[path = "export_tests.rs"]
mod tests;

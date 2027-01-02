//! Publication PDF 1.4+ document writer emitting compressed vector geometry, Core-14
//! selectable scientific typography (WinAnsi + Adobe Symbol), optional glyph outlines,
//! alpha transparency states, sRGB/CMYK/Grayscale colour spaces, and multi-page layouts.

mod fonts;
mod forms;
mod images;
mod ocg;
mod stream;
mod stream_fmt;
#[cfg(test)]
mod tests;
mod text_shaping;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as FmtWrite;
use std::io::Write as IoWrite;

use curvebook_chart::{ChartScene, RectPt, ScenePrimitive};
use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, is_invisible_ignorable_char, sanitize_metadata_text};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};

pub use crate::{PdfColorSpace, PdfVersion};

use self::fonts::{
    EmbeddedFaceUsage, EmbeddedTrueTypeFace, PdfFontId, Type0FontObjIds, is_truetype_sfnt, prepare_doc_embedded_face, resolve_embedded_pdf_fonts,
    write_pdf_bytes_literal, write_type0_truetype_font_objects,
};
use self::forms::{PdfFormRegistry, write_pdf_form_objects};
use self::images::{PdfImageRegistry, write_pdf_image_objects};
use self::ocg::PdfOcgRegistry;
use self::stream::{PageStreamEncodeCtx, encode_page_stream};

const fn default_true() -> bool {
    true
}

/// Export options controlling PDF specification version, colour space, optional TrueType font
/// embedding, text outline mode, trim/bleed boxes, stream compression, and document metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfExportOptions {
    pub color_space: PdfColorSpace,
    pub compress_streams: bool,
    pub title: Option<String>,
    pub creator: String,
    pub outline_text: bool,
    pub trim_pt: Option<RectPt>,
    pub bleed_pt: Option<RectPt>,
    /// Optional per-page `/TrimBox` overrides (top-down points) for mixed-size multi-page PDFs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_trim_pts: Option<Vec<Option<RectPt>>>,
    /// Optional per-page `/BleedBox` overrides (top-down points) for mixed-size multi-page PDFs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_bleed_pts: Option<Vec<Option<RectPt>>>,
    #[serde(default)]
    pub version: PdfVersion,
    #[serde(default)]
    pub embedded_truetype_font: Option<Vec<u8>>,
    /// Enable selective rasterization of `ChartScene::raster_layers` via `curvebook-render` (default `true`).
    #[serde(default = "default_true")]
    pub rasterize_layers: bool,
    /// Optional DPI override for selectively rasterized layers (`None` uses each layer's DPI, default `300`).
    #[serde(default)]
    pub raster_layer_dpi: Option<u16>,
}

impl Default for PdfExportOptions {
    fn default() -> Self {
        Self {
            color_space: PdfColorSpace::Srgb,
            compress_streams: true,
            title: None,
            creator: String::from("CurveBook"),
            outline_text: false,
            trim_pt: None,
            bleed_pt: None,
            page_trim_pts: None,
            page_bleed_pts: None,
            version: PdfVersion::Pdf17,
            embedded_truetype_font: None,
            rasterize_layers: true,
            raster_layer_dpi: None,
        }
    }
}

/// Hard ceiling on pages encoded into a single multi-page PDF document.
pub const MAX_PDF_PAGES: usize = 64;

/// Hard ceiling on total scene primitives encoded across all pages of a PDF document.
pub const MAX_PDF_TOTAL_PRIMITIVES: usize = 500_000;

/// Hard ceiling on cumulative path commands encoded across all pages of a PDF document.
pub const MAX_PDF_TOTAL_PATH_COMMANDS: usize = 2_000_000;

/// Hard ceiling on cumulative uncompressed selective raster pixels across all pages of a PDF (`CB-1325`).
pub const MAX_PDF_SELECTIVE_RASTER_TOTAL_PIXELS: u64 = curvebook_render::MAX_SELECTIVE_RASTER_TOTAL_PIXELS.saturating_mul(4);

/// Hard ceiling on cumulative uncompressed PDF content-stream bytes before Flate compression (64 MiB).
pub const MAX_PDF_RAW_STREAM_BYTES: usize = 64 * 1024 * 1024;

/// Hard ceiling on emitted PDF byte length (32 MiB).
pub const MAX_PDF_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

/// Errors produced while encoding a [`ChartScene`] into PDF bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PdfError {
    EmptyDocument,
    InvalidScene { message: String },
    ResourceLimit { message: String },
    CompressionFailed { message: String },
}

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyDocument => f.write_str("cannot write an empty PDF document without pages"),
            Self::InvalidScene { message } => write!(f, "invalid scene for PDF export: {message}"),
            Self::ResourceLimit { message } => write!(f, "PDF export resource limit exceeded: {message}"),
            Self::CompressionFailed { message } => write!(f, "PDF stream compression failed: {message}"),
        }
    }
}

impl std::error::Error for PdfError {}

/// Render a single [`ChartScene`] to a standalone single-page PDF byte stream.
///
/// # Errors
/// Returns [`PdfError`] if scene dimensions or geometry are invalid, limits are exceeded, or stream compression fails.
pub fn render_pdf(scene: &ChartScene, options: &PdfExportOptions) -> Result<Vec<u8>, PdfError> {
    render_pdf_page_refs(&[scene], options)
}

/// Render a single [`ChartScene`] to a standalone single-page PDF byte stream using an explicit
/// [`ExportTypography`] and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`PdfError`] if scene dimensions or geometry are invalid, limits are exceeded, or stream compression fails.
pub fn render_pdf_with_typography(
    scene: &ChartScene,
    options: &PdfExportOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<Vec<u8>, PdfError> {
    render_pdf_page_refs_with_typography(&[scene], options, typography, fallbacks)
}

/// Render one or more [`ChartScene`] pages into a multi-page PDF byte stream.
///
/// # Errors
/// Returns [`PdfError::EmptyDocument`] when `pages` is empty, [`PdfError::ResourceLimit`] when page,
/// primitive, or output byte budgets are exceeded, [`PdfError::InvalidScene`] when any page or option
/// box has invalid geometry, or [`PdfError::CompressionFailed`] if zlib fails.
pub fn render_pdf_pages(pages: &[ChartScene], options: &PdfExportOptions) -> Result<Vec<u8>, PdfError> {
    let refs: Vec<&ChartScene> = pages.iter().collect();
    render_pdf_page_refs(&refs, options)
}

/// Render one or more [`ChartScene`] pages into a multi-page PDF byte stream using an explicit
/// [`ExportTypography`] and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`PdfError::EmptyDocument`] when `pages` is empty, [`PdfError::ResourceLimit`] when page,
/// primitive, or output byte budgets are exceeded, [`PdfError::InvalidScene`] when any page or option
/// box has invalid geometry, or [`PdfError::CompressionFailed`] if zlib fails.
pub fn render_pdf_pages_with_typography(
    pages: &[ChartScene],
    options: &PdfExportOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<Vec<u8>, PdfError> {
    let refs: Vec<&ChartScene> = pages.iter().collect();
    render_pdf_page_refs_with_typography(&refs, options, typography, fallbacks)
}

/// Render one or more referenced [`ChartScene`] pages into a multi-page PDF byte stream without
/// duplicating scene storage for repeated pages.
///
/// # Errors
/// Returns [`PdfError`] if `pages` is empty, exceeds [`MAX_PDF_PAGES`], [`MAX_PDF_TOTAL_PRIMITIVES`],
/// or [`MAX_PDF_OUTPUT_BYTES`], contains invalid geometry, or fails stream compression.
pub fn render_pdf_page_refs(pages: &[&ChartScene], options: &PdfExportOptions) -> Result<Vec<u8>, PdfError> {
    render_pdf_page_refs_with_limits(pages, options, MAX_PDF_RAW_STREAM_BYTES, MAX_PDF_OUTPUT_BYTES)
}

/// Render one or more referenced [`ChartScene`] pages into a multi-page PDF byte stream using an
/// explicit [`ExportTypography`] and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`PdfError`] if `pages` is empty, exceeds [`MAX_PDF_PAGES`], [`MAX_PDF_TOTAL_PRIMITIVES`],
/// or [`MAX_PDF_OUTPUT_BYTES`], contains invalid geometry, or fails stream compression.
pub fn render_pdf_page_refs_with_typography(
    pages: &[&ChartScene],
    options: &PdfExportOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<Vec<u8>, PdfError> {
    render_pdf_page_refs_with_limits_and_options_typography(
        pages,
        options,
        Some(typography),
        fallbacks,
        MAX_PDF_RAW_STREAM_BYTES,
        MAX_PDF_OUTPUT_BYTES,
    )
}

/// Resolve the per-export typography override requested by `options.embedded_truetype_font`
/// (`Ok(None)` when unset), shared by every `render_pdf*` entrypoint.
///
/// A parsable font becomes the primary face on top of `base` (keeping `base`'s fallback fonts).
/// An unparsable font yields Core-14 metrics for the default entrypoints (`caller_typography`
/// false), but keeps the caller's own typography otherwise, so labels laid out with it still fit
/// (CB-1135); the caller is told through a [`FontFallbackSource::RejectedEmbeddedFont`] event.
fn embedded_font_typography_override(
    options: &PdfExportOptions,
    base: &ExportTypography,
    caller_typography: bool,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    max_raw_stream_bytes: usize,
) -> Result<Option<ExportTypography>, PdfError> {
    let Some(bytes) = options.embedded_truetype_font.as_deref() else {
        return Ok(None);
    };
    if bytes.len() > max_raw_stream_bytes {
        return Err(PdfError::ResourceLimit {
            message: format!("embedded PDF TrueType font size {} bytes exceeds maximum {max_raw_stream_bytes} bytes", bytes.len()),
        });
    }
    if is_truetype_sfnt(bytes)
        && let Ok(custom) = base.with_custom_ttf_primary(bytes)
    {
        return Ok(Some(custom));
    }
    if !caller_typography {
        return Ok(Some(ExportTypography::from_export_faces(&[])));
    }
    if let Some(events) = fallbacks
        && !events.iter().any(|ev| ev.source == FontFallbackSource::RejectedEmbeddedFont)
    {
        events.push(ExportFallbackEvent { source: FontFallbackSource::RejectedEmbeddedFont, sample_chars: Vec::new(), char_count: 0 });
    }
    Ok(None)
}

fn render_pdf_page_refs_with_limits(
    pages: &[&ChartScene],
    options: &PdfExportOptions,
    max_raw_stream_bytes: usize,
    max_output_bytes: usize,
) -> Result<Vec<u8>, PdfError> {
    render_pdf_page_refs_with_limits_and_options_typography(pages, options, None, None, max_raw_stream_bytes, max_output_bytes)
}

/// Like [`render_pdf_page_refs_with_limits_and_typography`] but first applies any
/// `options.embedded_truetype_font` override so every public entrypoint honors it uniformly.
/// `typography` is `None` for the default-typography entrypoints.
fn render_pdf_page_refs_with_limits_and_options_typography(
    pages: &[&ChartScene],
    options: &PdfExportOptions,
    typography: Option<&ExportTypography>,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    max_raw_stream_bytes: usize,
    max_output_bytes: usize,
) -> Result<Vec<u8>, PdfError> {
    let base = typography.unwrap_or_else(|| ExportTypography::global_default());
    if let Some(custom) = embedded_font_typography_override(options, base, typography.is_some(), fallbacks.as_deref_mut(), max_raw_stream_bytes)? {
        return render_pdf_page_refs_with_limits_and_typography(pages, options, &custom, fallbacks, max_raw_stream_bytes, max_output_bytes);
    }
    render_pdf_page_refs_with_limits_and_typography(pages, options, base, fallbacks, max_raw_stream_bytes, max_output_bytes)
}

fn render_pdf_page_refs_with_limits_and_typography(
    pages: &[&ChartScene],
    options: &PdfExportOptions,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    max_raw_stream_bytes: usize,
    max_output_bytes: usize,
) -> Result<Vec<u8>, PdfError> {
    if pages.is_empty() {
        return Err(PdfError::EmptyDocument);
    }
    if pages.len() > MAX_PDF_PAGES {
        return Err(PdfError::ResourceLimit { message: format!("PDF page count {} exceeds maximum {MAX_PDF_PAGES}", pages.len()) });
    }
    if options.raster_layer_dpi == Some(0) {
        return Err(PdfError::InvalidScene { message: String::from("PDF raster_layer_dpi must be positive") });
    }

    validate_box_opt(options.trim_pt, "trim_pt")?;
    validate_box_opt(options.bleed_pt, "bleed_pt")?;

    let map_render_err = |err: curvebook_render::RenderError| match err {
        curvebook_render::RenderError::InvalidTarget { message } => PdfError::InvalidScene { message },
        curvebook_render::RenderError::BufferSizeMismatch { .. } | curvebook_render::RenderError::EncodingFailed { .. } => {
            PdfError::CompressionFailed { message: err.to_string() }
        }
    };

    // Validate bounds, layer counts, primitive counts, and command counts across ALL pages
    // before allocating or rasterizing any selective raster layers (`CB-1325`, `CB-1339`).
    let mut total_primitives = 0_usize;
    let mut total_path_commands = 0_usize;
    let mut page_raster_pixels: Vec<u64> = Vec::with_capacity(pages.len());
    let mut cumulative_raster_pixels = 0_u128;
    for scene in pages {
        validate_scene_bounds(scene)?;
        if let Some(trim) = options.trim_pt {
            let _ = rect_to_pdf_box(trim, scene.height_pt, "trim_pt")?;
        }
        if let Some(bleed) = options.bleed_pt {
            let _ = rect_to_pdf_box(bleed, scene.height_pt, "bleed_pt")?;
        }

        let ordered_layers = if options.rasterize_layers && !scene.raster_layers.is_empty() {
            let (ordered, page_pixels) =
                curvebook_render::validate_selective_raster_layers(scene, options.raster_layer_dpi).map_err(map_render_err)?;
            page_raster_pixels.push(page_pixels);
            cumulative_raster_pixels = cumulative_raster_pixels.saturating_add(u128::from(page_pixels));
            ordered
        } else {
            page_raster_pixels.push(0);
            Vec::new()
        };

        let non_empty_layer_count = ordered_layers.iter().filter(|l| l.primitive_start < l.primitive_end).count();
        let rasterized_prims: usize = ordered_layers.iter().map(|l| l.primitive_end.saturating_sub(l.primitive_start)).sum();
        let effective_prims = scene.primitives.len().saturating_sub(rasterized_prims).saturating_add(non_empty_layer_count);
        total_primitives = total_primitives
            .checked_add(effective_prims)
            .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF scene primitive count overflows budget {MAX_PDF_TOTAL_PRIMITIVES}") })?;
        if total_primitives > MAX_PDF_TOTAL_PRIMITIVES {
            return Err(PdfError::ResourceLimit {
                message: format!("PDF scene primitive count {total_primitives} exceeds maximum {MAX_PDF_TOTAL_PRIMITIVES}"),
            });
        }
        let mut idx = 0_usize;
        let mut layer_cursor = 0_usize;
        while let Some(prim) = scene.primitives.get(idx) {
            if let Some(layer) = ordered_layers.get(layer_cursor)
                && idx == layer.primitive_start
            {
                if layer.primitive_start < layer.primitive_end {
                    idx = layer.primitive_end;
                    layer_cursor += 1;
                    continue;
                }
                layer_cursor += 1;
            }
            if let ScenePrimitive::Path { path, .. } = prim {
                total_path_commands = total_path_commands.checked_add(path.commands.len()).ok_or_else(|| PdfError::ResourceLimit {
                    message: format!("PDF path command count overflows budget {MAX_PDF_TOTAL_PATH_COMMANDS}"),
                })?;
                if total_path_commands > MAX_PDF_TOTAL_PATH_COMMANDS {
                    return Err(PdfError::ResourceLimit {
                        message: format!("PDF cumulative path command count {total_path_commands} exceeds maximum {MAX_PDF_TOTAL_PATH_COMMANDS}"),
                    });
                }
            }
            idx += 1;
        }
    }

    let embedded_fonts = resolve_embedded_pdf_fonts(typography, max_raw_stream_bytes)?;
    let raw_stream_limit = if options.compress_streams { max_raw_stream_bytes } else { max_output_bytes };
    let mut cumulative_raw_stream_bytes = 0_usize;
    let mut cumulative_stream_bytes = 0_usize;
    let mut doc_face_used: Vec<bool> = vec![false; embedded_fonts.faces().len()];
    let mut doc_face_usage: Vec<EmbeddedFaceUsage> = (0..embedded_fonts.faces().len()).map(|_| EmbeddedFaceUsage::default()).collect();

    let mut encoded_pages = Vec::with_capacity(pages.len());
    let mut all_gs_both = BTreeSet::new();
    let mut all_gs_stroke = BTreeSet::new();
    let mut image_registry = PdfImageRegistry::default();
    let mut ocg_registry = PdfOcgRegistry::default();
    let mut form_registry = PdfFormRegistry::default();
    let mut layer_renderer = curvebook_render::SceneRenderer::new();
    let mut text_ctx = curvebook_text::TextLayoutContext::new();

    let doc_raster_budget = u128::from(MAX_PDF_SELECTIVE_RASTER_TOTAL_PIXELS);
    for (page_idx, scene) in pages.iter().enumerate() {
        let page_layers = if options.rasterize_layers && !scene.raster_layers.is_empty() {
            let page_px = page_raster_pixels.get(page_idx).copied().unwrap_or(0);
            let page_budget = if cumulative_raster_pixels > doc_raster_budget && page_px > 0 {
                let scaled = (u128::from(page_px).saturating_mul(doc_raster_budget)) / cumulative_raster_pixels;
                curvebook_math::SafeClamp::clamp_or_lo(
                    u64::try_from(scaled).unwrap_or(u64::MAX),
                    1,
                    curvebook_render::MAX_SELECTIVE_RASTER_TOTAL_PIXELS,
                )
            } else {
                curvebook_render::MAX_SELECTIVE_RASTER_TOTAL_PIXELS
            };
            curvebook_render::resolve_selective_raster_layers_with_renderer_and_budget(
                &mut layer_renderer,
                scene,
                options.raster_layer_dpi,
                page_budget,
                typography,
            )
            .map_err(map_render_err)?
        } else {
            Vec::new()
        };
        let mut budgets = PageEncodeBudgets {
            cumulative_raw_stream_bytes: &mut cumulative_raw_stream_bytes,
            raw_stream_limit,
            cumulative_stream_bytes: &mut cumulative_stream_bytes,
            max_output_bytes,
        };
        let (raw_stream, used) = encode_page_stream(
            scene,
            &page_layers,
            PageStreamEncodeCtx {
                options,
                embedded_fonts: &embedded_fonts,
                doc_face_usage: &mut doc_face_usage,
                typography,
                fallbacks: fallbacks.as_deref_mut(),
                text_ctx: &mut text_ctx,
                images: &mut image_registry,
                ocgs: &mut ocg_registry,
                forms: &mut form_registry,
                budgets: &mut budgets,
            },
        )?;
        cumulative_raw_stream_bytes = cumulative_raw_stream_bytes
            .checked_add(raw_stream.len())
            .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF uncompressed stream byte count overflows limit {raw_stream_limit}") })?;
        if cumulative_raw_stream_bytes > raw_stream_limit {
            return Err(PdfError::ResourceLimit { message: format!("PDF uncompressed content size exceeds maximum {raw_stream_limit} bytes") });
        }
        if !options.outline_text {
            for &face_idx in &used.embedded_faces {
                if let Some(flag) = doc_face_used.get_mut(face_idx) {
                    *flag = true;
                }
            }
        }
        all_gs_both.extend(used.gs_both.iter().copied());
        all_gs_stroke.extend(used.gs_stroke.iter().copied());
        let remaining_out = max_output_bytes.saturating_sub(cumulative_stream_bytes);
        let stream_bytes = if options.compress_streams {
            compress_slice_bounded(raw_stream.as_bytes(), remaining_out, "PDF encoded content")?
        } else {
            let raw_bytes = raw_stream.into_bytes();
            if raw_bytes.len() > remaining_out {
                return Err(PdfError::ResourceLimit { message: format!("PDF encoded content size exceeds maximum {max_output_bytes} bytes") });
            }
            raw_bytes
        };
        cumulative_stream_bytes = cumulative_stream_bytes
            .checked_add(stream_bytes.len())
            .ok_or_else(|| PdfError::ResourceLimit { message: format!("PDF stream byte count overflows limit {max_output_bytes}") })?;
        if cumulative_stream_bytes > max_output_bytes {
            return Err(PdfError::ResourceLimit { message: format!("PDF encoded content size exceeds maximum {max_output_bytes} bytes") });
        }
        encoded_pages.push(EncodedPage { stream_bytes, used });
    }

    let mut form_budgets = PageEncodeBudgets {
        cumulative_raw_stream_bytes: &mut cumulative_raw_stream_bytes,
        raw_stream_limit,
        cumulative_stream_bytes: &mut cumulative_stream_bytes,
        max_output_bytes,
    };
    form_registry.finalize_streams(options, &mut form_budgets)?;

    let mut doc_embedded_faces: Vec<DocEmbeddedFace<'_>> = Vec::new();
    for ((face, &was_used), usage) in embedded_fonts.faces().iter().zip(doc_face_used.iter()).zip(doc_face_usage.iter()) {
        if !was_used {
            continue;
        }
        doc_embedded_faces.push(prepare_doc_embedded_face(face, usage, max_output_bytes, &mut cumulative_stream_bytes)?);
    }
    let doc_resources = PdfDocResources {
        all_gs_both: &all_gs_both,
        all_gs_stroke: &all_gs_stroke,
        embedded_faces: &doc_embedded_faces,
        images: &image_registry,
        ocgs: &ocg_registry,
        forms: &form_registry,
    };
    assemble_pdf_document(pages, &encoded_pages, &doc_resources, options, max_output_bytes)
}

pub(super) struct PageEncodeBudgets<'a> {
    pub(super) cumulative_raw_stream_bytes: &'a mut usize,
    pub(super) raw_stream_limit: usize,
    pub(super) cumulative_stream_bytes: &'a mut usize,
    pub(super) max_output_bytes: usize,
}

struct ExtGStateIds {
    both: BTreeMap<u8, usize>,
    stroke: BTreeMap<u8, usize>,
}

#[derive(Default)]
struct PageResourcesUsed {
    fonts: BTreeSet<PdfFontId>,
    gs_both: BTreeSet<u8>,
    gs_stroke: BTreeSet<u8>,
    images: BTreeSet<usize>,
    forms: BTreeSet<usize>,
    embedded_faces: BTreeSet<usize>,
    ocgs: BTreeSet<usize>,
}

struct EncodedPage {
    stream_bytes: Vec<u8>,
    used: PageResourcesUsed,
}

struct DocEmbeddedFace<'a> {
    face: &'a EmbeddedTrueTypeFace<'a>,
    usage: &'a EmbeddedFaceUsage,
    pdf_font_name: String,
    uncompressed_font_len: usize,
    compressed_font: Vec<u8>,
    compressed_cid_to_gid: Vec<u8>,
    compressed_tounicode: Vec<u8>,
}

struct PdfDocResources<'a> {
    all_gs_both: &'a BTreeSet<u8>,
    all_gs_stroke: &'a BTreeSet<u8>,
    embedded_faces: &'a [DocEmbeddedFace<'a>],
    images: &'a PdfImageRegistry<'a>,
    ocgs: &'a PdfOcgRegistry,
    forms: &'a PdfFormRegistry,
}

fn validate_scene_bounds(scene: &ChartScene) -> Result<(), PdfError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(PdfError::InvalidScene { message: String::from("PDF page dimensions must be finite and positive") });
    }
    Ok(())
}

fn validate_box_opt(box_opt: Option<RectPt>, label: &str) -> Result<(), PdfError> {
    if let Some(r) = box_opt
        && (!r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite() || r.width <= 0.0 || r.height <= 0.0)
    {
        return Err(PdfError::InvalidScene { message: format!("PDF {label} box must have finite positive dimensions") });
    }
    Ok(())
}

pub(super) fn compress_slice_bounded(raw: &[u8], max_compressed_bytes: usize, label: &str) -> Result<Vec<u8>, PdfError> {
    const CHUNK_BYTES: usize = 65_536;
    let initial_cap = (raw.len() / 4).min(max_compressed_bytes).min(4 * 1024 * 1024);
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(initial_cap), Compression::default());
    for chunk in raw.chunks(CHUNK_BYTES) {
        encoder.write_all(chunk).map_err(|err| PdfError::CompressionFailed { message: err.to_string() })?;
        if encoder.get_ref().len() > max_compressed_bytes {
            return Err(PdfError::ResourceLimit { message: format!("{label} exceeds output byte budget {max_compressed_bytes} bytes") });
        }
    }
    let finished = encoder.finish().map_err(|err| PdfError::CompressionFailed { message: err.to_string() })?;
    if finished.len() > max_compressed_bytes {
        return Err(PdfError::ResourceLimit { message: format!("{label} exceeds output byte budget {max_compressed_bytes} bytes") });
    }
    Ok(finished)
}

fn std14_font_dict(font: PdfFontId) -> Option<&'static [u8]> {
    match font {
        PdfFontId::Helvetica => Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\n"),
        PdfFontId::HelveticaBold => Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>\n"),
        PdfFontId::HelveticaOblique => Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique /Encoding /WinAnsiEncoding >>\n"),
        PdfFontId::Symbol => Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>\n"),
        PdfFontId::HelveticaBoldOblique => Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique /Encoding /WinAnsiEncoding >>\n"),
        PdfFontId::EmbeddedRegular | PdfFontId::EmbeddedBold | PdfFontId::EmbeddedItalic | PdfFontId::EmbeddedBoldItalic => None,
    }
}

fn assemble_pdf_document(
    pages: &[&ChartScene],
    encoded_pages: &[EncodedPage],
    res: &PdfDocResources<'_>,
    options: &PdfExportOptions,
    max_output_bytes: usize,
) -> Result<Vec<u8>, PdfError> {
    // Font-free Core-14 mode preserves the exact historical fixed object layout (1: Catalog,
    // 2: Pages, 3..=7: Standard-14, 8: Info) bit-for-bit. When embedded Type0 TrueType faces are
    // active, emit Info as object 3 and allocate Standard-14 font objects only if actually used
    // (so builds with Liberation Sans emit zero Standard-14 /Helvetica or /Symbol objects).
    let legacy_core14_layout = res.embedded_faces.is_empty();
    let mut font_obj_ids: BTreeMap<PdfFontId, usize> = BTreeMap::new();
    let mut std14_entries: Vec<(PdfFontId, usize)> = Vec::new();
    let info_obj_id: usize;
    let mut next_id: usize;

    if legacy_core14_layout {
        for (font, id) in [
            (PdfFontId::Helvetica, 3usize),
            (PdfFontId::HelveticaBold, 4),
            (PdfFontId::HelveticaOblique, 5),
            (PdfFontId::Symbol, 6),
            (PdfFontId::HelveticaBoldOblique, 7),
        ] {
            font_obj_ids.insert(font, id);
            std14_entries.push((font, id));
        }
        info_obj_id = 8;
        next_id = 9;
    } else {
        info_obj_id = 3;
        next_id = 4;
        let mut used_std14 = BTreeSet::new();
        for page in encoded_pages {
            for &font in &page.used.fonts {
                if !font.is_embedded_truetype() {
                    used_std14.insert(font);
                }
            }
        }
        for font in used_std14 {
            font_obj_ids.insert(font, next_id);
            std14_entries.push((font, next_id));
            next_id += 1;
        }
    }

    let mut embedded_font_entries = Vec::with_capacity(res.embedded_faces.len());
    for entry in res.embedded_faces {
        let ids = Type0FontObjIds {
            type0_id: next_id,
            cid_id: next_id + 1,
            desc_id: next_id + 2,
            stream_id: next_id + 3,
            cid_to_gid_id: next_id + 4,
            tounicode_id: next_id + 5,
        };
        next_id += 6;
        font_obj_ids.insert(entry.face.canonical_font_id(), ids.type0_id);
        embedded_font_entries.push((entry, ids));
    }

    let mut gs_both_ids = BTreeMap::new();
    for &alpha in res.all_gs_both {
        gs_both_ids.insert(alpha, next_id);
        next_id += 1;
    }
    let mut gs_stroke_ids = BTreeMap::new();
    for &alpha in res.all_gs_stroke {
        gs_stroke_ids.insert(alpha, next_id);
        next_id += 1;
    }
    let gs_ids = ExtGStateIds { both: gs_both_ids, stroke: gs_stroke_ids };

    let mut image_obj_ids = Vec::with_capacity(res.images.entries.len());
    for entry in &res.images.entries {
        let im_id = next_id;
        next_id += 1;
        let smask_id = entry.smask_stream.as_ref().map(|_| {
            let sid = next_id;
            next_id += 1;
            sid
        });
        image_obj_ids.push((im_id, smask_id));
    }

    let mut ocg_obj_ids = Vec::new();
    if options.version == PdfVersion::Pdf17 && !res.ocgs.is_empty() {
        ocg_obj_ids.reserve(res.ocgs.entries.len());
        for _ in &res.ocgs.entries {
            ocg_obj_ids.push(next_id);
            next_id += 1;
        }
    }

    let mut form_obj_ids = Vec::with_capacity(res.forms.entries.len());
    for _ in &res.forms.entries {
        form_obj_ids.push(next_id);
        next_id += 1;
    }

    let pages_base_id = next_id;
    let total_objs = pages_base_id - 1 + pages.len() * 2;
    let mut offsets = vec![0usize; total_objs + 1];

    let pages_stream_len: usize = encoded_pages.iter().fold(0_usize, |acc, p| acc.saturating_add(p.stream_bytes.len()));
    let images_total_len: usize = res
        .images
        .entries
        .iter()
        .fold(0_usize, |acc, e| acc.saturating_add(e.color_stream.len()).saturating_add(e.smask_stream.as_ref().map_or(0, Vec::len)));
    let forms_total_len = res.forms.encoded_stream_bytes();
    let embedded_total_len: usize =
        res.embedded_faces.iter().map(|e| e.compressed_font.len() + e.compressed_cid_to_gid.len() + e.compressed_tounicode.len()).sum();
    let estimated_pdf_len = 8192_usize
        .saturating_add(pages_stream_len)
        .saturating_add(images_total_len)
        .saturating_add(forms_total_len)
        .saturating_add(embedded_total_len)
        .saturating_add(total_objs.saturating_mul(64))
        .min(max_output_bytes);
    let mut pdf = Vec::with_capacity(estimated_pdf_len);
    let header: &[u8] = match options.version {
        PdfVersion::Pdf14 => b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n",
        PdfVersion::Pdf17 => b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n",
    };
    pdf.extend_from_slice(header);

    let mut page_refs = String::new();
    for idx in 0..pages.len() {
        let page_obj_id = pages_base_id + idx * 2 + 1;
        let _ = write!(page_refs, "{page_obj_id} 0 R ");
    }

    if ocg_obj_ids.is_empty() {
        write_pdf_obj(&mut pdf, &mut offsets, 1, b"<< /Type /Catalog /Pages 2 0 R >>\n");
    } else {
        let oc_props = res.ocgs.format_oc_properties(&ocg_obj_ids);
        let catalog = format!("<< /Type /Catalog /Pages 2 0 R {oc_props} >>\n");
        write_pdf_obj(&mut pdf, &mut offsets, 1, catalog.as_bytes());
    }
    let pages_dict = format!("<< /Type /Pages /Count {} /Kids [ {}] >>\n", pages.len(), page_refs);
    write_pdf_obj(&mut pdf, &mut offsets, 2, pages_dict.as_bytes());

    if legacy_core14_layout {
        for (font, obj_id) in std14_entries {
            if let Some(dict) = std14_font_dict(font) {
                write_pdf_obj(&mut pdf, &mut offsets, obj_id, dict);
            }
        }
        let info_dict = build_info_dict(pages, options);
        write_pdf_obj(&mut pdf, &mut offsets, info_obj_id, info_dict.as_bytes());
    } else {
        let info_dict = build_info_dict(pages, options);
        write_pdf_obj(&mut pdf, &mut offsets, info_obj_id, info_dict.as_bytes());
        for (font, obj_id) in std14_entries {
            if let Some(dict) = std14_font_dict(font) {
                write_pdf_obj(&mut pdf, &mut offsets, obj_id, dict);
            }
        }
    }

    for (entry, ids) in embedded_font_entries {
        write_type0_truetype_font_objects(&mut pdf, &mut offsets, entry, ids);
    }

    for (&alpha, &obj_id) in &gs_ids.both {
        let a = norm_zero(f64::from(alpha) / 255.0);
        let gs = format!("<< /Type /ExtGState /ca {a:.3} /CA {a:.3} >>\n");
        write_pdf_obj(&mut pdf, &mut offsets, obj_id, gs.as_bytes());
    }
    for (&alpha, &obj_id) in &gs_ids.stroke {
        let a = norm_zero(f64::from(alpha) / 255.0);
        let gs = format!("<< /Type /ExtGState /CA {a:.3} >>\n");
        write_pdf_obj(&mut pdf, &mut offsets, obj_id, gs.as_bytes());
    }

    let filter_tag = if options.compress_streams { " /Filter /FlateDecode" } else { "" };
    for (entry, &(im_id, smask_id)) in res.images.entries.iter().zip(image_obj_ids.iter()) {
        write_pdf_image_objects(&mut pdf, &mut offsets, entry, im_id, smask_id, filter_tag);
    }
    if !ocg_obj_ids.is_empty() {
        res.ocgs.write_ocg_objects(&mut pdf, &mut offsets, &ocg_obj_ids);
    }
    if !form_obj_ids.is_empty() {
        write_pdf_form_objects(&mut pdf, &mut offsets, &res.forms.entries, &form_obj_ids, filter_tag);
    }

    if let Some(ref trims) = options.page_trim_pts
        && trims.len() != pages.len()
    {
        return Err(PdfError::InvalidScene { message: format!("page_trim_pts length {} does not match page count {}", trims.len(), pages.len()) });
    }
    if let Some(ref bleeds) = options.page_bleed_pts
        && bleeds.len() != pages.len()
    {
        return Err(PdfError::InvalidScene { message: format!("page_bleed_pts length {} does not match page count {}", bleeds.len(), pages.len()) });
    }

    let page_res_ids = PageResourceIds { fonts: &font_obj_ids, gs: &gs_ids, images: &image_obj_ids, ocgs: &ocg_obj_ids, forms: &form_obj_ids };

    for (idx, (&scene, encoded)) in pages.iter().zip(encoded_pages.iter()).enumerate() {
        let content_obj_id = pages_base_id + idx * 2;
        let page_obj_id = content_obj_id + 1;

        let header = format!("<< /Length {}{} >>\nstream\n", encoded.stream_bytes.len(), filter_tag);
        write_pdf_stream_obj(&mut pdf, &mut offsets, content_obj_id, &header, &encoded.stream_bytes);

        let page_dict = build_page_dict(scene, idx, options, encoded, content_obj_id, &page_res_ids)?;
        write_pdf_obj(&mut pdf, &mut offsets, page_obj_id, page_dict.as_bytes());
    }

    write_xref_and_trailer(&mut pdf, &offsets, total_objs, info_obj_id);
    if pdf.len() > max_output_bytes {
        return Err(PdfError::ResourceLimit { message: format!("PDF output length {} bytes exceeds maximum {max_output_bytes} bytes", pdf.len()) });
    }
    Ok(pdf)
}

fn build_info_dict(pages: &[&ChartScene], options: &PdfExportOptions) -> String {
    let title = options
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .or_else(|| (pages.len() == 1).then(|| pages.first().map(|p| p.title.as_str()).unwrap_or("")).filter(|t| !t.is_empty()));
    let creator = if options.creator.is_empty() { "CurveBook" } else { options.creator.as_str() };
    let mut dict = String::from("<< ");
    if let Some(t) = title {
        let clean = sanitize_metadata_text(t);
        if !clean.is_empty() {
            let _ = write!(dict, "/Title {} ", format_pdf_info_string(&clean));
        }
    }
    let _ = writeln!(dict, "/Creator {} /Producer (CurveBook) >>", format_pdf_info_string(creator));
    dict
}

struct PageResourceIds<'a> {
    fonts: &'a BTreeMap<PdfFontId, usize>,
    gs: &'a ExtGStateIds,
    images: &'a [(usize, Option<usize>)],
    ocgs: &'a [usize],
    forms: &'a [usize],
}

fn build_page_dict(
    scene: &ChartScene,
    page_idx: usize,
    options: &PdfExportOptions,
    encoded: &EncodedPage,
    content_obj_id: usize,
    res_ids: &PageResourceIds<'_>,
) -> Result<String, PdfError> {
    let font_obj_ids = res_ids.fonts;
    let gs_ids = res_ids.gs;
    let image_obj_ids = res_ids.images;
    let ocg_obj_ids = res_ids.ocgs;
    let form_obj_ids = res_ids.forms;
    let mut dict = String::with_capacity(280);
    let _ = write!(dict, "<< /Type /Page /Parent 2 0 R /MediaBox [0.000 0.000 {:.3} {:.3}]", norm_zero(scene.width_pt), norm_zero(scene.height_pt));
    let trim = options.page_trim_pts.as_ref().and_then(|v| v.get(page_idx).copied().flatten()).or(options.trim_pt);
    let bleed = options.page_bleed_pts.as_ref().and_then(|v| v.get(page_idx).copied().flatten()).or(options.bleed_pt);
    if let Some(trim) = trim {
        let [llx, lly, urx, ury] = rect_to_pdf_box(trim, scene.height_pt, "trim_pt")?;
        let _ = write!(dict, " /TrimBox [{llx:.3} {lly:.3} {urx:.3} {ury:.3}]");
    }
    if let Some(bleed) = bleed {
        let [llx, lly, urx, ury] = rect_to_pdf_box(bleed, scene.height_pt, "bleed_pt")?;
        let _ = write!(dict, " /BleedBox [{llx:.3} {lly:.3} {urx:.3} {ury:.3}]");
    }
    dict.push_str(" /Resources <<");
    if !encoded.used.fonts.is_empty() {
        dict.push_str(" /Font <<");
        for &font in &encoded.used.fonts {
            if let Some(&id) = font_obj_ids.get(&font) {
                let _ = write!(dict, " /{} {id} 0 R", font.tag());
            }
        }
        dict.push_str(" >>");
    }
    if !encoded.used.gs_both.is_empty() || !encoded.used.gs_stroke.is_empty() {
        dict.push_str(" /ExtGState <<");
        for &alpha in &encoded.used.gs_both {
            if let Some(&obj_id) = gs_ids.both.get(&alpha) {
                let _ = write!(dict, " /GSa{alpha:03} {obj_id} 0 R");
            }
        }
        for &alpha in &encoded.used.gs_stroke {
            if let Some(&obj_id) = gs_ids.stroke.get(&alpha) {
                let _ = write!(dict, " /GSs{alpha:03} {obj_id} 0 R");
            }
        }
        dict.push_str(" >>");
    }
    if !encoded.used.images.is_empty() || !encoded.used.forms.is_empty() {
        dict.push_str(" /XObject <<");
        for &im_idx in &encoded.used.images {
            if let Some(&(obj_id, _)) = image_obj_ids.get(im_idx) {
                let _ = write!(dict, " /Im{im_idx} {obj_id} 0 R");
            }
        }
        for &form_idx in &encoded.used.forms {
            if let Some(&obj_id) = form_obj_ids.get(form_idx) {
                let _ = write!(dict, " /M{form_idx} {obj_id} 0 R");
            }
        }
        dict.push_str(" >>");
    }
    if !encoded.used.ocgs.is_empty() && !ocg_obj_ids.is_empty() {
        dict.push_str(" /Properties <<");
        for &ocg_idx in &encoded.used.ocgs {
            if let Some(&obj_id) = ocg_obj_ids.get(ocg_idx) {
                let _ = write!(dict, " /OC{ocg_idx} {obj_id} 0 R");
            }
        }
        dict.push_str(" >>");
    }
    let _ = writeln!(dict, " >> /Contents {content_obj_id} 0 R >>");
    Ok(dict)
}

fn write_xref_and_trailer(pdf: &mut Vec<u8>, offsets: &[usize], total_objs: usize, info_obj_id: usize) {
    let xref_offset = pdf.len();
    let _ = writeln!(pdf_writer(pdf), "xref");
    let _ = writeln!(pdf_writer(pdf), "0 {}", total_objs + 1);
    let _ = writeln!(pdf_writer(pdf), "0000000000 65535 f ");
    for offset in offsets.iter().skip(1) {
        let _ = writeln!(pdf_writer(pdf), "{offset:010} 00000 n ");
    }
    let _ = writeln!(pdf_writer(pdf), "trailer");
    let _ = writeln!(pdf_writer(pdf), "<< /Size {} /Root 1 0 R /Info {} 0 R >>", total_objs + 1, info_obj_id);
    let _ = writeln!(pdf_writer(pdf), "startxref");
    let _ = writeln!(pdf_writer(pdf), "{xref_offset}");
    pdf.extend_from_slice(b"%%EOF\n");
}

pub(super) fn write_pdf_obj(pdf: &mut Vec<u8>, offsets: &mut [usize], obj_id: usize, body: &[u8]) {
    if let Some(slot) = offsets.get_mut(obj_id) {
        *slot = pdf.len();
    }
    let _ = writeln!(pdf_writer(pdf), "{obj_id} 0 obj");
    pdf.extend_from_slice(body);
    pdf.extend_from_slice(b"endobj\n");
}

pub(super) fn write_pdf_stream_obj(pdf: &mut Vec<u8>, offsets: &mut [usize], obj_id: usize, dict_header: &str, stream_bytes: &[u8]) {
    if let Some(slot) = offsets.get_mut(obj_id) {
        *slot = pdf.len();
    }
    let _ = writeln!(pdf_writer(pdf), "{obj_id} 0 obj");
    pdf.extend_from_slice(dict_header.as_bytes());
    pdf.extend_from_slice(stream_bytes);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
}

pub(super) fn format_pdf_info_string(raw: &str) -> String {
    let clean: String = raw.chars().filter(|&c| !c.is_control() && !is_invisible_ignorable_char(c)).collect();
    if clean.chars().all(|c| (' '..='~').contains(&c)) {
        let mut out = String::with_capacity(clean.len() + 2);
        write_pdf_bytes_literal(&mut out, clean.as_bytes());
        out
    } else {
        // UTF-16BE BOM hex string per PDF 1.4 §3.8.1 for Unicode metadata.
        let mut out = String::from("<FEFF");
        for unit in clean.encode_utf16() {
            let _ = write!(out, "{unit:04X}");
        }
        out.push('>');
        out
    }
}

pub(super) fn checked_pdf_scalar(v: f64, label: &str) -> Result<f64, PdfError> {
    if !v.is_finite() {
        return Err(PdfError::InvalidScene { message: format!("non-finite computed value in {label}") });
    }
    Ok(norm_zero(v))
}

pub(super) fn rect_to_pdf_box(rect: RectPt, page_h: f64, label: &str) -> Result<[f64; 4], PdfError> {
    let llx = checked_pdf_scalar(rect.x, label)?;
    let y_bottom = rect.y + rect.height;
    let lly = checked_pdf_scalar(page_h - y_bottom, label)?;
    let urx = checked_pdf_scalar(rect.x + rect.width, label)?;
    let ury = checked_pdf_scalar(page_h - rect.y, label)?;
    Ok([llx, lly, urx, ury])
}

pub(super) fn check_finite_rect(rect: RectPt, label: &str) -> Result<(), PdfError> {
    if !rect.x.is_finite() || !rect.y.is_finite() || !rect.width.is_finite() || !rect.height.is_finite() {
        return Err(PdfError::InvalidScene { message: format!("non-finite rectangle in {label}") });
    }
    Ok(())
}

pub(super) fn norm_zero(v: f64) -> f64 {
    if v.abs() < 0.0005 { 0.0 } else { v }
}

pub(super) fn norm_tiny(v: f64) -> f64 {
    if v.abs() < 5e-7 { 0.0 } else { v }
}

pub(super) struct VecAsciiWriter<'a>(&'a mut Vec<u8>);

pub(super) fn pdf_writer(vec: &mut Vec<u8>) -> VecAsciiWriter<'_> {
    VecAsciiWriter(vec)
}

impl std::fmt::Write for VecAsciiWriter<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

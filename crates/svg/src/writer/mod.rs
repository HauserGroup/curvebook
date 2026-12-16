//! Publication-quality SVG 1.1 serializer and structural validator.

mod format;
mod ids;
mod image;
mod path;
#[cfg(test)]
mod tests;
mod text;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use curvebook_chart::{ChartScene, FillRule, PathCmd, RectPt, ScenePrimitive, SceneRasterImage};
use curvebook_doc::{MAX_IMAGE_DIM_PX, MAX_IMAGE_PIXELS};
use curvebook_platform::base64::encode as encode_base64;
use curvebook_text::{EXPORT_FONTS, ExportFallbackEvent, ExportTypography, SpanSlope, SpanWeight, parse_truetype_font_info, sanitize_metadata_text};
use quick_xml::events::{BytesEnd, BytesRef, BytesStart, Event};
use quick_xml::{Reader as XmlReader, XmlVersion};
use serde::{Deserialize, Serialize};

use crate::SVG_XMLNS;

#[cfg(test)]
use self::format::build_editable_font_family;
pub use self::format::fmt_compact_f64;
use self::format::{escape_cdata_text, escape_css_string, escape_xml, format_scalar, is_valid_xml_char, write_scalar};
pub use self::ids::{sanitize_svg_id, unique_group_id};
use self::image::{encode_rgba_png, write_raster_image_element};
use self::path::write_path_element;
use self::text::write_text_element;

/// Hard ceiling on scene primitives serialized into a single SVG document.
pub const MAX_SVG_PRIMITIVES: usize = 500_000;

/// Hard ceiling on cumulative path commands serialized across all paths in a single SVG document.
pub const MAX_SVG_PATH_COMMANDS: usize = 2_000_000;

/// Hard ceiling on emitted SVG byte length (32 MiB).
pub const MAX_SVG_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

const MAX_PRECISION: u8 = 6;

const fn default_true() -> bool {
    true
}
pub(super) const DEFAULT_FONT_FAMILY: &str = "Helvetica, Arial, sans-serif";
pub(super) const EXPORT_FONT_FAMILY: &str = "Liberation Sans, Arial, Helvetica, sans-serif";
pub(super) const EXPORT_EMBEDDED_FAMILY_NAME: &str = "Liberation Sans";

/// Configuration controlling SVG figure serialization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SvgExportOptions {
    pub pretty: bool,
    pub include_xml_declaration: bool,
    pub include_metadata: bool,
    pub embed_fonts: bool,
    #[serde(default)]
    pub outline_text: bool,
    pub precision: u8,
    #[serde(default)]
    pub transparent_bg: bool,
    /// Enable selective rasterization of `ChartScene::raster_layers` via `curvebook-render` (default `true`).
    #[serde(default = "default_true")]
    pub rasterize_layers: bool,
    /// Optional DPI override for selectively rasterized layers (`None` uses each layer's DPI, default `300`).
    #[serde(default)]
    pub raster_layer_dpi: Option<u16>,
}

impl Default for SvgExportOptions {
    fn default() -> Self {
        Self {
            pretty: true,
            include_xml_declaration: false,
            include_metadata: true,
            embed_fonts: false,
            outline_text: false,
            precision: 3,
            transparent_bg: false,
            rasterize_layers: true,
            raster_layer_dpi: None,
        }
    }
}

/// Errors produced during SVG export or structural validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SvgError {
    InvalidScene { message: String },
    ResourceLimit { message: String },
    EncodingFailed { message: String },
    ValidationFailed { message: String },
}

impl std::fmt::Display for SvgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidScene { message } => write!(f, "invalid scene for SVG export: {message}"),
            Self::ResourceLimit { message } => write!(f, "SVG export resource limit exceeded: {message}"),
            Self::EncodingFailed { message } => write!(f, "SVG asset encoding failed: {message}"),
            Self::ValidationFailed { message } => write!(f, "SVG validation failed: {message}"),
        }
    }
}

impl std::error::Error for SvgError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ClipEntry {
    pub(super) id: String,
    pub(super) x: String,
    pub(super) y: String,
    pub(super) width: String,
    pub(super) height: String,
}

#[derive(Default)]
pub(super) struct ClipRegistry {
    id_prefix: String,
    entries: Vec<ClipEntry>,
    index: HashMap<String, usize>,
    scratch: String,
}

impl ClipRegistry {
    pub(super) fn with_prefix(id_prefix: String) -> Self {
        Self { id_prefix, entries: Vec::new(), index: HashMap::new(), scratch: String::with_capacity(64) }
    }

    pub(super) fn validate_rect(rect: RectPt) -> Result<(), SvgError> {
        if !rect.x.is_finite() || !rect.y.is_finite() || !rect.width.is_finite() || !rect.height.is_finite() {
            return Err(SvgError::InvalidScene { message: String::from("clip rectangle must have finite coordinates and extents") });
        }
        if rect.width < 0.0 || rect.height < 0.0 {
            return Err(SvgError::InvalidScene { message: String::from("clip rectangle dimensions must be non-negative") });
        }
        Ok(())
    }

    pub(super) fn id(&self, idx: usize) -> Result<&str, SvgError> {
        self.entries
            .get(idx)
            .map(|e| e.id.as_str())
            .ok_or_else(|| SvgError::InvalidScene { message: String::from("missing registered SVG clip path") })
    }

    pub(super) fn register(&mut self, rect: RectPt, prec: usize) -> Result<usize, SvgError> {
        Self::validate_rect(rect)?;
        self.scratch.clear();
        write_scalar(&mut self.scratch, rect.x, prec)?;
        let x_end = self.scratch.len();
        self.scratch.push('\0');
        let y_start = self.scratch.len();
        write_scalar(&mut self.scratch, rect.y, prec)?;
        let y_end = self.scratch.len();
        self.scratch.push('\0');
        let w_start = self.scratch.len();
        write_scalar(&mut self.scratch, rect.width, prec)?;
        let w_end = self.scratch.len();
        self.scratch.push('\0');
        let h_start = self.scratch.len();
        write_scalar(&mut self.scratch, rect.height, prec)?;

        if let Some(&existing_idx) = self.index.get(self.scratch.as_str()) {
            return Ok(existing_idx);
        }

        let idx = self.entries.len();
        let id = if self.id_prefix.is_empty() { format!("clip-{idx}") } else { format!("{}-clip-{idx}", self.id_prefix) };
        let x = self.scratch.get(..x_end).unwrap_or("").to_owned();
        let y = self.scratch.get(y_start..y_end).unwrap_or("").to_owned();
        let width = self.scratch.get(w_start..w_end).unwrap_or("").to_owned();
        let height = self.scratch.get(h_start..).unwrap_or("").to_owned();
        let key = self.scratch.clone();
        self.entries.push(ClipEntry { id, x, y, width, height });
        self.index.insert(key, idx);
        Ok(idx)
    }
}

pub(super) struct SvgImageAsset<'a> {
    pub(super) id: String,
    pub(super) asset_id: &'a str,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: &'a [u8],
    pub(super) data_uri: String,
}

pub(super) struct SvgRenderCtx<'a> {
    pub(super) options: &'a SvgExportOptions,
    pub(super) typography: &'a ExportTypography,
    pub(super) fallbacks: Option<&'a mut Vec<ExportFallbackEvent>>,
    pub(super) editable_font_family: String,
    pub(super) used_styles: [bool; 4],
    pub(super) embeddable_slots: [bool; 4],
    pub(super) prec: usize,
    pub(super) style_prec: usize,
    pub(super) opacity_prec: usize,
    pub(super) id_prefix: String,
    pub(super) clips: ClipRegistry,
    pub(super) image_assets: Vec<SvgImageAsset<'a>>,
    pub(super) image_buckets: BTreeMap<(u32, u32, u32), Vec<usize>>,
    pub(super) has_images: bool,
    pub(super) body: String,
    pub(super) clip_depth: usize,
    pub(super) group_depth: usize,
    pub(super) used_group_ids: HashSet<String>,
    pub(super) total_path_commands: usize,
    pub(super) defs_estimated_bytes: usize,
    pub(super) max_output_bytes: usize,
}

impl<'a> SvgRenderCtx<'a> {
    pub(super) fn new(
        options: &'a SvgExportOptions,
        typography: &'a ExportTypography,
        fallbacks: Option<&'a mut Vec<ExportFallbackEvent>>,
        editable_font_family: String,
        max_output_bytes: usize,
        id_prefix: String,
        estimated_body_bytes: usize,
    ) -> Self {
        let prec = usize::from(options.precision.min(MAX_PRECISION));
        let embeddable_slots = compute_embeddable_svg_slots(options, typography);
        Self {
            options,
            typography,
            fallbacks,
            editable_font_family,
            used_styles: [false; 4],
            embeddable_slots,
            prec,
            style_prec: prec.max(3),
            opacity_prec: prec.max(3),
            clips: ClipRegistry::with_prefix(id_prefix.clone()),
            id_prefix,
            image_assets: Vec::new(),
            image_buckets: BTreeMap::new(),
            has_images: false,
            body: String::with_capacity(estimated_body_bytes.max(2048).min(max_output_bytes).min(1024 * 1024)),
            clip_depth: 0,
            group_depth: 0,
            used_group_ids: HashSet::new(),
            total_path_commands: 0,
            defs_estimated_bytes: 0,
            max_output_bytes,
        }
    }

    pub(super) fn record_style(&mut self, weight: SpanWeight, slope: SpanSlope) {
        let idx = svg_style_slot_index(weight, slope);
        if let Some(slot) = self.used_styles.get_mut(idx) {
            *slot = true;
        }
    }

    pub(super) fn is_style_embeddable(&self, weight: SpanWeight, slope: SpanSlope) -> bool {
        self.embeddable_slots.get(svg_style_slot_index(weight, slope)).copied().unwrap_or(false)
    }

    pub(super) fn check_output_budget(&self, additional_bytes: usize) -> Result<(), SvgError> {
        let projected = self
            .body
            .len()
            .checked_add(self.defs_estimated_bytes)
            .and_then(|n| n.checked_add(additional_bytes))
            .ok_or_else(|| SvgError::ResourceLimit { message: String::from("SVG output byte length overflows usize") })?;
        if projected > self.max_output_bytes {
            return Err(SvgError::ResourceLimit {
                message: format!("SVG output size {projected} bytes exceeds maximum {} bytes", self.max_output_bytes),
            });
        }
        Ok(())
    }

    pub(super) fn validate_raster_buffer(raster: &SceneRasterImage) -> Result<(u32, u32), SvgError> {
        let (w, h) = raster.pixel_size;
        if w == 0 || h == 0 {
            return Err(SvgError::InvalidScene { message: String::from("invalid raster image pixel buffer in SVG scene") });
        }
        if w > MAX_IMAGE_DIM_PX || h > MAX_IMAGE_DIM_PX {
            return Err(SvgError::ResourceLimit { message: format!("SVG raster image dimension {w}x{h} exceeds maximum {MAX_IMAGE_DIM_PX}px") });
        }
        let px_count_u64 = u64::from(w) * u64::from(h);
        if px_count_u64 > MAX_IMAGE_PIXELS {
            return Err(SvgError::ResourceLimit {
                message: format!("SVG raster image pixel count {px_count_u64} exceeds maximum {MAX_IMAGE_PIXELS}"),
            });
        }
        let Some(expected_len) = (w as usize).checked_mul(h as usize).and_then(|p| p.checked_mul(4)) else {
            return Err(SvgError::InvalidScene { message: String::from("raster image dimensions overflow byte count") });
        };
        if raster.rgba.len() != expected_len {
            return Err(SvgError::InvalidScene { message: String::from("invalid raster image pixel buffer in SVG scene") });
        }
        Ok((w, h))
    }

    pub(super) fn register_image(&mut self, raster: &'a SceneRasterImage) -> Result<usize, SvgError> {
        let (w, h) = Self::validate_raster_buffer(raster)?;

        let bucket_key = (w, h, crc32fast::hash(&raster.rgba));
        if let Some(candidates) = self.image_buckets.get(&bucket_key) {
            for &idx in candidates {
                if let Some(existing) = self.image_assets.get(idx)
                    && existing.asset_id == raster.asset_id.as_str()
                    && existing.width == w
                    && existing.height == h
                    && existing.rgba == raster.rgba.as_slice()
                {
                    return Ok(idx);
                }
            }
        }

        let png_bytes = encode_rgba_png(w, h, &raster.rgba)?;
        let estimated_uri_len = png_bytes.len().div_ceil(3).saturating_mul(4).saturating_add(22);
        let estimated_def_bytes = estimated_uri_len.saturating_mul(2).saturating_add(160);
        self.check_output_budget(estimated_def_bytes)?;

        let data_uri = format!("data:image/png;base64,{}", encode_base64(&png_bytes));
        let def_bytes = data_uri.len().saturating_mul(2).saturating_add(160);
        self.check_output_budget(def_bytes)?;
        self.defs_estimated_bytes = self.defs_estimated_bytes.saturating_add(def_bytes);

        let idx = self.image_assets.len();
        let id = if self.id_prefix.is_empty() { format!("img-{idx}") } else { format!("{}-img-{idx}", self.id_prefix) };
        self.image_assets.push(SvgImageAsset { id, asset_id: raster.asset_id.as_str(), width: w, height: h, rgba: raster.rgba.as_slice(), data_uri });
        self.image_buckets.entry(bucket_key).or_default().push(idx);
        Ok(idx)
    }

    pub(super) fn push_indent(&mut self, extra: usize) {
        if self.options.pretty {
            let depth = 1 + self.clip_depth + self.group_depth + extra;
            for _ in 0..depth {
                self.body.push_str("  ");
            }
        }
    }

    pub(super) fn push_newline(&mut self) {
        if self.options.pretty {
            self.body.push('\n');
        }
    }
}

/// Render a compiled [`ChartScene`] to a deterministic standalone SVG 1.1 XML string.
///
/// # Errors
/// Returns [`SvgError::InvalidScene`] when scene dimensions, coordinates, or stroke widths are
/// non-finite or invalid.
pub fn render_svg(scene: &ChartScene, options: &SvgExportOptions) -> Result<String, SvgError> {
    render_svg_with_typography(scene, options, ExportTypography::global_default(), None)
}

/// Render a compiled [`ChartScene`] to a deterministic standalone SVG 1.1 XML string using an
/// explicit [`ExportTypography`] and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`SvgError::InvalidScene`] when scene dimensions, coordinates, or stroke widths are
/// non-finite or invalid.
pub fn render_svg_with_typography(
    scene: &ChartScene,
    options: &SvgExportOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<String, SvgError> {
    render_svg_with_limits_and_typography(scene, options, typography, fallbacks, MAX_SVG_OUTPUT_BYTES)
}

#[cfg(test)]
fn render_svg_with_bundled_fonts(scene: &ChartScene, options: &SvgExportOptions, bundled_fonts: &[(&str, &[u8])]) -> Result<String, SvgError> {
    render_svg_with_limits(scene, options, bundled_fonts, MAX_SVG_OUTPUT_BYTES)
}

fn scene_id_prefix(scene: &ChartScene) -> String {
    use curvebook_chart::scene::{FNV1A_64_OFFSET_BASIS, fnv1a_64_step};
    struct SceneHasher(u64, String);
    impl SceneHasher {
        fn feed(&mut self, bytes: &[u8]) {
            self.0 = fnv1a_64_step(self.0, bytes);
            self.0 = fnv1a_64_step(self.0, &[0xff]);
        }
        fn feed_f64(&mut self, v: f64) {
            // Quantize to 1e-3 pt (matching SVG coordinate precision) so 1-ULP
            // cross-OS libm differences do not change `<clipPath id="cb-...">`.
            let mut buf = std::mem::take(&mut self.1);
            buf.clear();
            if v.is_finite() {
                let clean = if v.abs() < 5e-4 { 0.0 } else { v };
                let _ = write!(buf, "{clean:.3}");
            } else {
                buf.push_str("nan");
            }
            self.feed(buf.as_bytes());
            self.1 = buf;
        }
    }
    let mut h = SceneHasher(FNV1A_64_OFFSET_BASIS, String::new());
    h.feed(scene.sheet_id.as_bytes());
    h.feed(scene.title.as_bytes());
    h.feed_f64(scene.width_pt);
    h.feed_f64(scene.height_pt);
    if let Some(bg) = scene.background {
        h.feed(&[1, bg.r, bg.g, bg.b, bg.a]);
    } else {
        h.feed(&[0]);
    }
    h.feed(&scene.primitives.len().to_le_bytes());
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                h.feed(&[1]);
                h.feed(&path.commands.len().to_le_bytes());
                if let Some(f) = fill {
                    h.feed(&[f.color.r, f.color.g, f.color.b, f.color.a]);
                    if f.fill_rule == FillRule::EvenOdd {
                        h.feed(&[1]);
                    }
                }
                if let Some(s) = stroke {
                    h.feed(&[s.color.r, s.color.g, s.color.b, s.color.a]);
                    h.feed_f64(s.width_pt);
                }
                if let Some(c) = clip {
                    h.feed_f64(c.x);
                    h.feed_f64(c.y);
                    h.feed_f64(c.width);
                    h.feed_f64(c.height);
                }
                for cmd in [path.commands.first(), path.commands.last()].into_iter().flatten() {
                    match cmd {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                            h.feed_f64(p.x);
                            h.feed_f64(p.y);
                        }
                        PathCmd::QuadTo { control, to } => {
                            h.feed_f64(control.x);
                            h.feed_f64(control.y);
                            h.feed_f64(to.x);
                            h.feed_f64(to.y);
                        }
                        PathCmd::CubicTo { c1, c2, to } => {
                            h.feed_f64(c1.x);
                            h.feed_f64(c1.y);
                            h.feed_f64(c2.x);
                            h.feed_f64(c2.y);
                            h.feed_f64(to.x);
                            h.feed_f64(to.y);
                        }
                        PathCmd::Close => h.feed(&[9]),
                    }
                }
            }
            ScenePrimitive::Text(t) => {
                h.feed(&[2]);
                h.feed(t.rich.plain_text().as_bytes());
                h.feed_f64(t.anchor_pt.x);
                h.feed_f64(t.anchor_pt.y);
                h.feed_f64(t.font_size_pt);
            }
            ScenePrimitive::RasterImage(r) => {
                h.feed(&[3]);
                h.feed(r.asset_id.as_bytes());
                h.feed(&r.pixel_size.0.to_le_bytes());
                h.feed(&r.pixel_size.1.to_le_bytes());
                h.feed(&crc32fast::hash(&r.rgba).to_le_bytes());
                h.feed_f64(r.bounds_pt.x);
                h.feed_f64(r.bounds_pt.y);
            }
            ScenePrimitive::PushClip { rect } => {
                h.feed(&[4]);
                h.feed_f64(rect.x);
                h.feed_f64(rect.y);
                h.feed_f64(rect.width);
                h.feed_f64(rect.height);
            }
            ScenePrimitive::PopClip => h.feed(&[5]),
            ScenePrimitive::PushGroup { id } => {
                h.feed(&[6]);
                h.feed(id.as_bytes());
            }
            ScenePrimitive::PopGroup => h.feed(&[7]),
        }
    }
    format!("cb-{:012x}", h.0 & 0x0000_ffff_ffff_ffff)
}

const fn svg_style_slot_index(weight: SpanWeight, slope: SpanSlope) -> usize {
    match (weight, slope) {
        (SpanWeight::Regular, SpanSlope::Upright) => 0,
        (SpanWeight::Bold, SpanSlope::Upright) => 1,
        (SpanWeight::Regular, SpanSlope::Italic) => 2,
        (SpanWeight::Bold, SpanSlope::Italic) => 3,
    }
}

const SVG_STYLE_SLOTS: [(SpanWeight, SpanSlope, &str, &str); 4] = [
    (SpanWeight::Regular, SpanSlope::Upright, "400", "normal"),
    (SpanWeight::Bold, SpanSlope::Upright, "700", "normal"),
    (SpanWeight::Regular, SpanSlope::Italic, "400", "italic"),
    (SpanWeight::Bold, SpanSlope::Italic, "700", "italic"),
];

struct EmbeddedSvgFontFace<'a> {
    family: String,
    weight_css: &'static str,
    style_css: &'static str,
    bytes: &'a [u8],
}

fn custom_ttf_family_name(typography: &ExportTypography) -> String {
    if let Some((bytes, 0)) = typography.primary_face_bytes(SpanWeight::Regular, SpanSlope::Upright)
        && let Ok(info) = parse_truetype_font_info(bytes)
        && !info.family_name.is_empty()
    {
        return info.family_name;
    }
    if let Some(name) = typography.primary_face_name(SpanWeight::Regular, SpanSlope::Upright)
        && !name.is_empty()
    {
        return name.to_owned();
    }
    String::from(EXPORT_EMBEDDED_FAMILY_NAME)
}

fn editable_font_family_for_typography(typography: &ExportTypography) -> String {
    if !typography.has_primary_face() {
        return String::from(DEFAULT_FONT_FAMILY);
    }
    if typography.is_custom_ttf() {
        let family = custom_ttf_family_name(typography);
        let quoted = format!("\"{}\"", escape_css_string(&family));
        return format!("{}, {EXPORT_FONT_FAMILY}", escape_xml(&quoted));
    }
    String::from(EXPORT_FONT_FAMILY)
}

fn embeddable_primary_face_bytes<'a>(typography: &'a ExportTypography, weight: SpanWeight, slope: SpanSlope, family: &str) -> Option<&'a [u8]> {
    let (bytes, sfnt_offset) = typography.primary_face_bytes(weight, slope)?;
    if sfnt_offset != 0 || !face_allows_svg_embedding(family, bytes) {
        return None;
    }
    Some(bytes)
}

fn compute_embeddable_svg_slots(options: &SvgExportOptions, typography: &ExportTypography) -> [bool; 4] {
    if !options.embed_fonts || options.outline_text || !typography.has_primary_face() {
        return [false; 4];
    }
    let family = if typography.is_custom_ttf() { custom_ttf_family_name(typography) } else { String::from(EXPORT_EMBEDDED_FAMILY_NAME) };
    let mut slots = [false; 4];
    for (idx, &(weight, slope, _, _)) in SVG_STYLE_SLOTS.iter().enumerate() {
        if let Some(slot) = slots.get_mut(idx) {
            *slot = embeddable_primary_face_bytes(typography, weight, slope, &family).is_some();
        }
    }
    slots
}

fn collect_used_embedded_svg_faces<'a>(typography: &'a ExportTypography, used_styles: [bool; 4]) -> Vec<EmbeddedSvgFontFace<'a>> {
    if !typography.has_primary_face() {
        return Vec::new();
    }
    let family = if typography.is_custom_ttf() { custom_ttf_family_name(typography) } else { String::from(EXPORT_EMBEDDED_FAMILY_NAME) };
    let mut out: Vec<EmbeddedSvgFontFace<'a>> = Vec::new();
    for (idx, &(weight, slope, weight_css, style_css)) in SVG_STYLE_SLOTS.iter().enumerate() {
        if !used_styles.get(idx).copied().unwrap_or(false) {
            continue;
        }
        let Some(bytes) = embeddable_primary_face_bytes(typography, weight, slope, &family) else {
            continue;
        };
        if out.iter().any(|existing| std::ptr::eq(existing.bytes, bytes) || existing.bytes == bytes) {
            continue;
        }
        out.push(EmbeddedSvgFontFace { family: family.clone(), weight_css, style_css, bytes });
    }
    out
}

fn render_svg_with_limits_and_typography(
    scene: &ChartScene,
    options: &SvgExportOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    max_output_bytes: usize,
) -> Result<String, SvgError> {
    let editable_font_family = if options.outline_text { String::new() } else { editable_font_family_for_typography(typography) };
    render_svg_core(scene, options, typography, fallbacks, editable_font_family, None, max_output_bytes)
}

#[cfg(test)]
fn render_svg_with_limits(
    scene: &ChartScene,
    options: &SvgExportOptions,
    bundled_fonts: &[(&str, &[u8])],
    max_output_bytes: usize,
) -> Result<String, SvgError> {
    let embed_faces = has_embeddable_faces(options, bundled_fonts);
    let editable_font_family = if options.outline_text { String::new() } else { build_editable_font_family(bundled_fonts, embed_faces) };
    render_svg_core(scene, options, ExportTypography::global_default(), None, editable_font_family, Some(bundled_fonts), max_output_bytes)
}

fn render_svg_core(
    scene: &ChartScene,
    options: &SvgExportOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    editable_font_family: String,
    legacy_bundled_fonts: Option<&[(&str, &[u8])]>,
    max_output_bytes: usize,
) -> Result<String, SvgError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("scene dimensions must be finite and positive") });
    }
    if options.raster_layer_dpi == Some(0) {
        return Err(SvgError::InvalidScene { message: String::from("SVG raster_layer_dpi must be positive") });
    }
    let resolved_layers = if options.rasterize_layers && !scene.raster_layers.is_empty() {
        curvebook_render::resolve_selective_raster_layers(scene, options.raster_layer_dpi, typography).map_err(|err| match err {
            curvebook_render::RenderError::InvalidTarget { message } => SvgError::InvalidScene { message },
            curvebook_render::RenderError::BufferSizeMismatch { .. } | curvebook_render::RenderError::EncodingFailed { .. } => {
                SvgError::EncodingFailed { message: err.to_string() }
            }
        })?
    } else {
        Vec::new()
    };
    let rasterized_prim_count: usize = resolved_layers.iter().map(|l| l.primitive_end.saturating_sub(l.primitive_start)).sum();
    let effective_prim_count = scene.primitives.len().saturating_sub(rasterized_prim_count).saturating_add(resolved_layers.len());
    if effective_prim_count > MAX_SVG_PRIMITIVES {
        return Err(SvgError::ResourceLimit {
            message: format!("SVG scene primitive count {effective_prim_count} exceeds maximum {MAX_SVG_PRIMITIVES}"),
        });
    }
    let prec = usize::from(options.precision.min(MAX_PRECISION));
    let w = format_scalar(scene.width_pt, prec)?;
    let h = format_scalar(scene.height_pt, prec)?;

    let estimated_body_bytes = effective_prim_count.saturating_mul(128);
    let mut ctx =
        SvgRenderCtx::new(options, typography, fallbacks, editable_font_family, max_output_bytes, scene_id_prefix(scene), estimated_body_bytes);
    let start_idx = if options.transparent_bg { scene.background.map_or(0, |bg| scene.leading_full_bg_primitive_count(bg)) } else { 0 };
    let mut idx = start_idx;
    let mut layer_cursor = 0_usize;
    while let Some(prim) = scene.primitives.get(idx) {
        if let Some(layer) = resolved_layers.get(layer_cursor)
            && idx == layer.primitive_start
        {
            write_raster_image_element(&mut ctx, &layer.image)?;
            idx = layer.primitive_end;
            layer_cursor += 1;
            ctx.check_output_budget(0)?;
            continue;
        }
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                if !path.is_empty() {
                    write_path_element(&mut ctx, path, *fill, stroke.as_ref(), *clip)?;
                }
            }
            ScenePrimitive::Text(text) => write_text_element(&mut ctx, text)?,
            ScenePrimitive::RasterImage(raster) => write_raster_image_element(&mut ctx, raster)?,
            ScenePrimitive::PushClip { rect } => {
                let clip_idx = ctx.clips.register(*rect, ctx.prec)?;
                ctx.push_indent(0);
                let clip_id = ctx.clips.id(clip_idx)?;
                let _ = write!(ctx.body, "<g clip-path=\"url(#{clip_id})\">");
                ctx.push_newline();
                ctx.clip_depth += 1;
            }
            ScenePrimitive::PopClip => {
                if ctx.clip_depth > 0 {
                    ctx.clip_depth -= 1;
                    ctx.push_indent(0);
                    ctx.body.push_str("</g>");
                    ctx.push_newline();
                }
            }
            ScenePrimitive::PushGroup { id } => {
                let unique_id = unique_group_id(&mut ctx.used_group_ids, id);
                ctx.push_indent(0);
                let _ = write!(ctx.body, "<g id=\"{unique_id}\">");
                ctx.push_newline();
                ctx.group_depth += 1;
            }
            ScenePrimitive::PopGroup => {
                if ctx.group_depth > 0 {
                    ctx.group_depth -= 1;
                    ctx.push_indent(0);
                    ctx.body.push_str("</g>");
                    ctx.push_newline();
                }
            }
        }
        ctx.check_output_budget(0)?;
        idx += 1;
    }
    while ctx.group_depth > 0 {
        ctx.group_depth -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    while ctx.clip_depth > 0 {
        ctx.clip_depth -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    ctx.check_output_budget(128)?;

    let embedded_faces: Vec<EmbeddedSvgFontFace<'_>> = if options.embed_fonts && !options.outline_text {
        if let Some(bundled_fonts) = legacy_bundled_fonts {
            bundled_fonts
                .iter()
                .filter(|(name, bytes)| face_allows_svg_embedding(name, bytes))
                .map(|&(name, bytes)| EmbeddedSvgFontFace { family: name.to_owned(), weight_css: "400", style_css: "normal", bytes })
                .collect()
        } else {
            collect_used_embedded_svg_faces(typography, ctx.used_styles)
        }
    } else {
        Vec::new()
    };

    let mut out = String::with_capacity(ctx.body.len().saturating_add(ctx.defs_estimated_bytes).min(max_output_bytes));
    if options.include_xml_declaration {
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    }
    if ctx.has_images {
        let _ = write!(
            out,
            "<svg xmlns=\"{SVG_XMLNS}\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" version=\"1.1\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\">"
        );
    } else {
        let _ = write!(out, "<svg xmlns=\"{SVG_XMLNS}\" version=\"1.1\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\">");
    }
    if options.pretty {
        out.push('\n');
    }

    if options.include_metadata && !scene.title.is_empty() {
        let plain_title = sanitize_metadata_text(&scene.title);
        if !plain_title.is_empty() {
            let escaped = escape_xml(&plain_title);
            if options.pretty {
                out.push_str("  ");
            }
            let _ = write!(out, "<title>{escaped}</title>");
            if options.pretty {
                out.push('\n');
            }
        }
    }

    write_defs(
        &mut out,
        &ctx.clips.entries,
        &ctx.image_assets,
        options,
        &embedded_faces,
        ctx.body.len().saturating_add("</svg>\n".len()),
        max_output_bytes,
    )?;
    let final_len = out.len().saturating_add(ctx.body.len()).saturating_add("</svg>\n".len());
    if final_len > max_output_bytes {
        return Err(SvgError::ResourceLimit { message: format!("SVG output size {final_len} bytes exceeds maximum {max_output_bytes} bytes") });
    }
    out.push_str(&ctx.body);
    out.push_str("</svg>\n");
    Ok(out)
}

pub(super) fn face_allows_svg_embedding(name: &str, bytes: &[u8]) -> bool {
    if name.is_empty() || bytes.is_empty() {
        return false;
    }
    parse_truetype_font_info(bytes).ok().is_none_or(|info| info.allows_document_embedding())
}

fn has_embeddable_faces(options: &SvgExportOptions, bundled_fonts: &[(&str, &[u8])]) -> bool {
    options.embed_fonts && !options.outline_text && bundled_fonts.iter().any(|(name, bytes)| face_allows_svg_embedding(name, bytes))
}

/// Returns `true` iff this build includes at least one licence-embeddable bundled export TrueType
/// face for `SvgExportOptions::embed_fonts`.
#[must_use]
pub fn has_embeddable_bundled_fonts() -> bool {
    EXPORT_FONTS.iter().any(|(name, bytes)| face_allows_svg_embedding(name, bytes))
}

/// Returns an explanatory warning message if `options.embed_fonts` was requested for editable SVG
/// output but none of the supplied `bundled_fonts` can be embedded.
#[must_use]
pub fn svg_embed_fonts_warning_for_faces(options: &SvgExportOptions, bundled_fonts: &[(&str, &[u8])]) -> Option<&'static str> {
    if options.embed_fonts && !options.outline_text && !has_embeddable_faces(options, bundled_fonts) {
        Some(
            "embed_fonts was requested, but no embeddable TrueType fonts are available in this build; exported editable SVG relies on system font fallbacks (use outline_text for portable glyph shapes)",
        )
    } else {
        None
    }
}

fn write_defs(
    out: &mut String,
    clips: &[ClipEntry],
    images: &[SvgImageAsset<'_>],
    options: &SvgExportOptions,
    embedded_faces: &[EmbeddedSvgFontFace<'_>],
    trailing_bytes: usize,
    max_output_bytes: usize,
) -> Result<(), SvgError> {
    if clips.is_empty() && images.is_empty() && embedded_faces.is_empty() {
        return Ok(());
    }

    let indent1 = if options.pretty { "  " } else { "" };
    let indent2 = if options.pretty { "    " } else { "" };
    let indent3 = if options.pretty { "      " } else { "" };
    let nl = if options.pretty { "\n" } else { "" };

    let _ = write!(out, "{indent1}<defs>{nl}");
    for clip in clips {
        let _ = write!(out, "{indent2}<clipPath id=\"{}\">{nl}", clip.id);
        let _ = write!(out, "{indent3}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>{nl}", clip.x, clip.y, clip.width, clip.height);
        let _ = write!(out, "{indent2}</clipPath>{nl}");
    }
    for asset in images {
        let _ = write!(out, "{indent2}<symbol id=\"{}\" viewBox=\"0 0 1 1\" preserveAspectRatio=\"none\">{nl}", asset.id);
        let _ = write!(
            out,
            "{indent3}<image width=\"1\" height=\"1\" preserveAspectRatio=\"none\" xlink:href=\"{}\" href=\"{}\"/>{nl}",
            asset.data_uri, asset.data_uri
        );
        let _ = write!(out, "{indent2}</symbol>{nl}");
    }
    if !embedded_faces.is_empty() {
        let mut css = String::from(nl);
        for face in embedded_faces {
            // Base64 expands 3 bytes to 4; reject before allocating the encoded copy.
            let estimated_b64_len = face.bytes.len().div_ceil(3).saturating_mul(4);
            let projected = out.len().saturating_add(css.len()).saturating_add(estimated_b64_len).saturating_add(trailing_bytes);
            if projected > max_output_bytes {
                return Err(SvgError::InvalidScene {
                    message: format!("SVG output size {projected} bytes exceeds maximum {max_output_bytes} bytes"),
                });
            }
            let b64 = encode_base64(face.bytes);
            let family = escape_css_string(&face.family);
            let _ = write!(
                css,
                "@font-face {{ font-family: \"{family}\"; font-weight: {}; font-style: {}; src: url(\"data:font/ttf;base64,{b64}\"); }}{nl}",
                face.weight_css, face.style_css
            );
        }
        let safe_cdata = escape_cdata_text(&css);
        let _ = write!(out, "{indent2}<style type=\"text/css\"><![CDATA[{safe_cdata}]]></style>{nl}");
    }
    let _ = write!(out, "{indent1}</defs>{nl}");
    Ok(())
}

#[derive(Default)]
struct TagValidationState {
    root_seen: bool,
    root_closed: bool,
    has_xmlns: bool,
    has_viewbox: bool,
    depth: usize,
}

/// Verify well-formed SVG XML structure: balanced tags, `<svg>` root with standard `xmlns` and
/// `viewBox`, valid XML entities, and finite numeric SVG attributes.
///
/// # Errors
/// Returns [`SvgError::ValidationFailed`] on structural, namespace, balance, or non-finite
/// attribute errors.
pub fn validate_svg_structure(svg: &str) -> Result<(), SvgError> {
    if svg.trim().is_empty() {
        return Err(SvgError::ValidationFailed { message: String::from("SVG content is empty") });
    }
    if let Some(bad_ch) = svg.chars().find(|&c| !is_valid_xml_char(c)) {
        return Err(SvgError::ValidationFailed { message: format!("forbidden XML 1.0 character U+{:04X} in SVG content", bad_ch as u32) });
    }

    let mut reader = XmlReader::from_str(svg);
    reader.config_mut().enable_all_checks(true);

    let mut state = TagValidationState::default();
    loop {
        let event = reader.read_event().map_err(|err| SvgError::ValidationFailed { message: format!("malformed SVG XML: {err}") })?;
        match event {
            Event::Start(start) => validate_start_tag(&start, false, &mut state)?,
            Event::Empty(empty) => validate_start_tag(&empty, true, &mut state)?,
            Event::End(end) => validate_end_tag(&end, &mut state)?,
            Event::Text(text) => {
                let decoded: &str = text.as_ref();
                if (!state.root_seen || state.root_closed) && !decoded.trim().is_empty() {
                    return Err(SvgError::ValidationFailed { message: String::from("unexpected character data outside <svg> root") });
                }
            }
            Event::GeneralRef(entity) => validate_general_ref(&entity, &state)?,
            Event::CData(_) => {
                if !state.root_seen || state.root_closed {
                    return Err(SvgError::ValidationFailed { message: String::from("CDATA outside <svg> root") });
                }
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
            Event::Eof => break,
        }
    }

    if !state.root_seen || !state.root_closed || state.depth != 0 {
        return Err(SvgError::ValidationFailed { message: String::from("unclosed or missing <svg> root element") });
    }
    if !state.has_xmlns {
        return Err(SvgError::ValidationFailed { message: String::from("missing standard SVG XML namespace") });
    }
    if !state.has_viewbox {
        return Err(SvgError::ValidationFailed { message: String::from("missing viewBox attribute") });
    }
    Ok(())
}

fn validate_start_tag(start: &BytesStart<'_>, self_closing: bool, state: &mut TagValidationState) -> Result<(), SvgError> {
    if state.root_closed {
        return Err(SvgError::ValidationFailed { message: String::from("unexpected element after closing </svg>") });
    }
    let qname = start.name();
    let tag_name: &str = qname.as_ref();
    if !is_valid_xml_name(tag_name) {
        return Err(SvgError::ValidationFailed { message: format!("invalid XML tag name `{tag_name}`") });
    }
    let is_root = if !state.root_seen {
        if tag_name != "svg" {
            return Err(SvgError::ValidationFailed { message: format!("missing <svg> root element (found <{tag_name}>)") });
        }
        state.root_seen = true;
        true
    } else {
        false
    };

    validate_tag_attributes(start, is_root, state)?;

    if !self_closing {
        state.depth = state.depth.saturating_add(1);
    } else if is_root {
        state.root_closed = true;
    }
    Ok(())
}

fn validate_end_tag(end: &BytesEnd<'_>, state: &mut TagValidationState) -> Result<(), SvgError> {
    let qname = end.name();
    let name: &str = qname.as_ref();
    if !is_valid_xml_name(name) {
        return Err(SvgError::ValidationFailed { message: format!("invalid closing tag name `{name}`") });
    }
    let Some(next_depth) = state.depth.checked_sub(1) else {
        return Err(SvgError::ValidationFailed { message: format!("mismatched closing tag </{name}>") });
    };
    state.depth = next_depth;
    if state.depth == 0 {
        state.root_closed = true;
    }
    Ok(())
}

fn validate_general_ref(entity: &BytesRef<'_>, state: &TagValidationState) -> Result<(), SvgError> {
    if !state.root_seen || state.root_closed {
        return Err(SvgError::ValidationFailed { message: String::from("unexpected character data outside <svg> root") });
    }
    match entity.resolve_char_ref() {
        Ok(Some(ch)) => {
            if !is_valid_xml_char(ch) {
                return Err(SvgError::ValidationFailed { message: format!("invalid XML numeric character reference U+{:04X}", ch as u32) });
            }
            Ok(())
        }
        Ok(None) => {
            let name: &str = entity.as_ref();
            if name.is_empty() || name.chars().any(|c| c.is_ascii_whitespace() || c == '&' || c == '<') {
                return Err(SvgError::ValidationFailed { message: String::from("malformed XML entity reference") });
            }
            Ok(())
        }
        Err(err) => Err(SvgError::ValidationFailed { message: format!("invalid XML numeric character reference: {err}") }),
    }
}

fn validate_tag_attributes(start: &BytesStart<'_>, is_root: bool, state: &mut TagValidationState) -> Result<(), SvgError> {
    for raw_attr in start.attributes().with_checks(true) {
        let attr = raw_attr.map_err(|err| SvgError::ValidationFailed { message: format!("malformed XML attribute: {err}") })?;
        let name: &str = attr.key.as_ref();
        if !is_valid_xml_name(name) {
            return Err(SvgError::ValidationFailed { message: format!("invalid XML attribute name `{name}`") });
        }
        if attr.value.contains('<') {
            return Err(SvgError::ValidationFailed { message: String::from("unescaped '<' inside attribute value") });
        }
        let val = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|err| SvgError::ValidationFailed { message: format!("invalid XML attribute `{name}`: {err}") })?;
        if let Some(bad_ch) = val.chars().find(|&c| !is_valid_xml_char(c)) {
            return Err(SvgError::ValidationFailed {
                message: format!("invalid XML numeric character reference U+{:04X} in attribute `{name}`", bad_ch as u32),
            });
        }
        if is_root {
            if name == "xmlns" {
                if val.as_ref() != SVG_XMLNS {
                    return Err(SvgError::ValidationFailed { message: String::from("missing standard SVG XML namespace") });
                }
                state.has_xmlns = true;
            } else if name == "viewBox" {
                state.has_viewbox = true;
            }
        }
        validate_attribute_value(name, val.as_ref())?;
    }
    Ok(())
}

fn validate_attribute_value(name: &str, val: &str) -> Result<(), SvgError> {
    match name {
        "viewBox" => validate_viewbox_attr(val),
        "width" | "height" | "font-size" | "stroke-width" | "r" | "rx" | "ry" => validate_length_list(val, false, name),
        "x" | "y" | "dx" | "dy" | "x1" | "y1" | "x2" | "y2" | "cx" | "cy" => validate_length_list(val, true, name),
        "fill-opacity" | "stroke-opacity" | "opacity" => validate_finite_number_list(val, false, name),
        "stroke-dasharray" => {
            if val.trim() == "none" {
                Ok(())
            } else {
                validate_finite_number_list(val, false, name)
            }
        }
        "d" => validate_path_data(val),
        "transform" => validate_transform_attr(val),
        _ => Ok(()),
    }
}

fn validate_viewbox_attr(val: &str) -> Result<(), SvgError> {
    let nums = parse_number_tokens(val, "viewBox")?;
    if nums.len() != 4 {
        return Err(SvgError::ValidationFailed { message: String::from("viewBox must contain 4 finite numbers") });
    }
    let w = nums.get(2).copied().unwrap_or(-1.0);
    let h = nums.get(3).copied().unwrap_or(-1.0);
    if w < 0.0 || h < 0.0 {
        return Err(SvgError::ValidationFailed { message: String::from("viewBox width and height must be non-negative") });
    }
    Ok(())
}

fn validate_length_list(val: &str, allow_negative: bool, attr: &str) -> Result<(), SvgError> {
    let mut found = false;
    for raw in val.split(|c: char| c.is_ascii_whitespace() || c == ',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        found = true;
        let num_part = strip_svg_unit(token);
        let parsed: f64 =
            num_part.parse().map_err(|_| SvgError::ValidationFailed { message: format!("invalid numeric `{attr}` attribute `{val}`") })?;
        if !parsed.is_finite() || (!allow_negative && parsed < 0.0) {
            return Err(SvgError::ValidationFailed { message: format!("non-finite or negative `{attr}` attribute `{val}`") });
        }
    }
    if !found {
        return Err(SvgError::ValidationFailed { message: format!("empty `{attr}` attribute") });
    }
    Ok(())
}

fn validate_finite_number_list(val: &str, allow_negative: bool, attr: &str) -> Result<(), SvgError> {
    let nums = parse_number_tokens(val, attr)?;
    if nums.is_empty() {
        return Err(SvgError::ValidationFailed { message: format!("empty numeric `{attr}` attribute") });
    }
    if !allow_negative && nums.iter().any(|&v| v < 0.0) {
        return Err(SvgError::ValidationFailed { message: format!("negative `{attr}` attribute `{val}`") });
    }
    Ok(())
}

fn parse_number_tokens(val: &str, attr: &str) -> Result<Vec<f64>, SvgError> {
    let mut nums = Vec::new();
    for raw in val.split(|c: char| c.is_ascii_whitespace() || c == ',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let parsed: f64 = token.parse().map_err(|_| SvgError::ValidationFailed { message: format!("invalid numeric `{attr}` value `{token}`") })?;
        if !parsed.is_finite() {
            return Err(SvgError::ValidationFailed { message: format!("non-finite `{attr}` value `{token}`") });
        }
        nums.push(parsed);
    }
    Ok(nums)
}

fn validate_path_data(d: &str) -> Result<(), SvgError> {
    let is_cmd =
        |c: char| matches!(c, 'M' | 'm' | 'L' | 'l' | 'H' | 'h' | 'V' | 'v' | 'C' | 'c' | 'S' | 's' | 'Q' | 'q' | 'T' | 't' | 'A' | 'a' | 'Z' | 'z');
    for raw in d.split(|c: char| c.is_ascii_whitespace() || c == ',' || is_cmd(c)) {
        if raw.is_empty() {
            continue;
        }
        validate_compact_number_run(raw, "d")?;
    }
    Ok(())
}

fn validate_compact_number_run(run: &str, attr: &str) -> Result<(), SvgError> {
    let bytes = run.as_bytes();
    let mut start = 0usize;
    for i in 1..bytes.len() {
        let b = bytes.get(i).copied().unwrap_or_default();
        let prev = bytes.get(i - 1).copied().unwrap_or_default();
        if (b == b'+' || b == b'-') && prev != b'e' && prev != b'E' {
            let part = run.get(start..i).ok_or_else(|| SvgError::ValidationFailed { message: format!("invalid `{attr}` slice") })?;
            parse_finite_f64(part, attr)?;
            start = i;
        }
    }
    let tail = run.get(start..).ok_or_else(|| SvgError::ValidationFailed { message: format!("invalid `{attr}` tail") })?;
    parse_finite_f64(tail, attr)?;
    Ok(())
}

fn parse_finite_f64(token: &str, attr: &str) -> Result<f64, SvgError> {
    let parsed: f64 = token.parse().map_err(|_| SvgError::ValidationFailed { message: format!("invalid `{attr}` token `{token}`") })?;
    if !parsed.is_finite() {
        return Err(SvgError::ValidationFailed { message: format!("non-finite `{attr}` value `{token}`") });
    }
    Ok(parsed)
}

fn validate_transform_attr(t: &str) -> Result<(), SvgError> {
    let mut rest = t.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or_else(|| SvgError::ValidationFailed { message: format!("malformed transform `{t}`") })?;
        let fname = rest.get(..open).map_or("", str::trim);
        if fname.is_empty() || !fname.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(SvgError::ValidationFailed { message: format!("invalid transform function `{fname}`") });
        }
        let after_open = rest.get(open + 1..).ok_or_else(|| SvgError::ValidationFailed { message: format!("malformed transform `{t}`") })?;
        let close = after_open.find(')').ok_or_else(|| SvgError::ValidationFailed { message: format!("unclosed transform `{t}`") })?;
        let args = after_open.get(..close).unwrap_or_default();
        let nums = parse_number_tokens(args, "transform")?;
        if nums.is_empty() {
            return Err(SvgError::ValidationFailed { message: format!("empty transform arguments in `{t}`") });
        }
        rest = after_open.get(close + 1..).unwrap_or_default().trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    Ok(())
}

fn strip_svg_unit(token: &str) -> &str {
    for unit in ["pt", "px", "mm", "cm", "in", "pc", "em", "ex", "%"] {
        if let Some(prefix) = token.strip_suffix(unit) {
            return prefix;
        }
    }
    token
}

fn is_valid_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == ':') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

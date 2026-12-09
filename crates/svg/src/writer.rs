//! Publication-quality SVG 1.1 serializer and structural validator.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use curvebook_chart::{
    ChartScene, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage,
    StrokePaint, TextAnchor,
};
use curvebook_doc::{MAX_IMAGE_DIM_PX, MAX_IMAGE_PIXELS};
use curvebook_palette::Rgba8;
use curvebook_platform::base64::encode as encode_base64;
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{
    BUNDLED_FONTS, GlyphOutlineCmd, RichText, SpanScript, SpanSlope, SpanWeight, outline_rich_text, parse_truetype_font_info, sanitize_metadata_text,
    strip_invisible_chars,
};
use png::{BitDepth, ColorType, Encoder as PngEncoder};
use quick_xml::events::{BytesEnd, BytesRef, BytesStart, Event};
use quick_xml::{Reader as XmlReader, XmlVersion};
use serde::{Deserialize, Serialize};

use crate::SVG_XMLNS;

/// Hard ceiling on scene primitives serialized into a single SVG document.
pub const MAX_SVG_PRIMITIVES: usize = 500_000;

/// Hard ceiling on cumulative path commands serialized across all paths in a single SVG document.
pub const MAX_SVG_PATH_COMMANDS: usize = 2_000_000;

/// Hard ceiling on emitted SVG byte length (32 MiB).
pub const MAX_SVG_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

const MAX_PRECISION: u8 = 6;
const DEFAULT_FONT_FAMILY: &str = "Helvetica, Arial, sans-serif";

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
        }
    }
}

/// Errors produced during SVG export or structural validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SvgError {
    InvalidScene { message: String },
    ValidationFailed { message: String },
}

impl std::fmt::Display for SvgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidScene { message } => write!(f, "invalid scene for SVG export: {message}"),
            Self::ValidationFailed { message } => write!(f, "SVG validation failed: {message}"),
        }
    }
}

impl std::error::Error for SvgError {}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ClipEntry {
    id: String,
    x: String,
    y: String,
    width: String,
    height: String,
}

#[derive(Default)]
struct ClipRegistry {
    id_prefix: String,
    entries: Vec<ClipEntry>,
    index: HashMap<String, usize>,
    scratch: String,
}

impl ClipRegistry {
    fn with_prefix(id_prefix: String) -> Self {
        Self { id_prefix, entries: Vec::new(), index: HashMap::new(), scratch: String::with_capacity(64) }
    }

    fn validate_rect(rect: RectPt) -> Result<(), SvgError> {
        if !rect.x.is_finite() || !rect.y.is_finite() || !rect.width.is_finite() || !rect.height.is_finite() {
            return Err(SvgError::InvalidScene { message: String::from("clip rectangle must have finite coordinates and extents") });
        }
        if rect.width < 0.0 || rect.height < 0.0 {
            return Err(SvgError::InvalidScene { message: String::from("clip rectangle dimensions must be non-negative") });
        }
        Ok(())
    }

    fn id(&self, idx: usize) -> Result<&str, SvgError> {
        self.entries
            .get(idx)
            .map(|e| e.id.as_str())
            .ok_or_else(|| SvgError::InvalidScene { message: String::from("missing registered SVG clip path") })
    }

    fn register(&mut self, rect: RectPt, prec: usize) -> Result<usize, SvgError> {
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

struct SvgImageAsset<'a> {
    id: String,
    asset_id: &'a str,
    width: u32,
    height: u32,
    rgba: &'a [u8],
    data_uri: String,
}

struct SvgRenderCtx<'a> {
    options: &'a SvgExportOptions,
    embed_faces: bool,
    editable_font_family: String,
    prec: usize,
    style_prec: usize,
    opacity_prec: usize,
    id_prefix: String,
    clips: ClipRegistry,
    image_assets: Vec<SvgImageAsset<'a>>,
    image_buckets: BTreeMap<(u32, u32, u32), Vec<usize>>,
    has_images: bool,
    body: String,
    clip_depth: usize,
    total_path_commands: usize,
    defs_estimated_bytes: usize,
    max_output_bytes: usize,
}

impl<'a> SvgRenderCtx<'a> {
    fn new(
        options: &'a SvgExportOptions,
        bundled_fonts: &'a [(&'a str, &'a [u8])],
        prec: usize,
        max_output_bytes: usize,
        id_prefix: String,
        estimated_body_bytes: usize,
    ) -> Self {
        let embed_faces = has_embeddable_faces(options, bundled_fonts);
        let editable_font_family = if options.outline_text { String::new() } else { build_editable_font_family(bundled_fonts, embed_faces) };
        Self {
            options,
            embed_faces,
            editable_font_family,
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
            total_path_commands: 0,
            defs_estimated_bytes: 0,
            max_output_bytes,
        }
    }

    fn check_output_budget(&self, additional_bytes: usize) -> Result<(), SvgError> {
        let projected = self
            .body
            .len()
            .checked_add(self.defs_estimated_bytes)
            .and_then(|n| n.checked_add(additional_bytes))
            .ok_or_else(|| SvgError::InvalidScene { message: String::from("SVG output byte length overflows usize") })?;
        if projected > self.max_output_bytes {
            return Err(SvgError::InvalidScene {
                message: format!("SVG output size {projected} bytes exceeds maximum {} bytes", self.max_output_bytes),
            });
        }
        Ok(())
    }

    fn validate_raster_buffer(raster: &SceneRasterImage) -> Result<(u32, u32), SvgError> {
        let (w, h) = raster.pixel_size;
        if w == 0 || h == 0 {
            return Err(SvgError::InvalidScene { message: String::from("invalid raster image pixel buffer in SVG scene") });
        }
        if w > MAX_IMAGE_DIM_PX || h > MAX_IMAGE_DIM_PX {
            return Err(SvgError::InvalidScene { message: format!("SVG raster image dimension {w}x{h} exceeds maximum {MAX_IMAGE_DIM_PX}px") });
        }
        let px_count_u64 = u64::from(w) * u64::from(h);
        if px_count_u64 > MAX_IMAGE_PIXELS {
            return Err(SvgError::InvalidScene {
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

    fn register_image(&mut self, raster: &'a SceneRasterImage) -> Result<usize, SvgError> {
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

    fn push_indent(&mut self, extra: usize) {
        if self.options.pretty {
            let depth = 1 + self.clip_depth + extra;
            for _ in 0..depth {
                self.body.push_str("  ");
            }
        }
    }

    fn push_newline(&mut self) {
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
    render_svg_with_bundled_fonts(scene, options, BUNDLED_FONTS)
}

fn is_matching_full_bg_rect(scene: &ChartScene, bg: Rgba8) -> bool {
    let expected_bg_path = Path2D::rect(RectPt::new(0.0, 0.0, scene.width_pt, scene.height_pt));
    matches!(
        scene.primitives.first(),
        Some(ScenePrimitive::Path { path, fill: Some(fill), stroke: None, clip: None })
            if fill.color == bg && *path == expected_bg_path
    )
}

fn render_svg_with_bundled_fonts(scene: &ChartScene, options: &SvgExportOptions, bundled_fonts: &[(&str, &[u8])]) -> Result<String, SvgError> {
    render_svg_with_limits(scene, options, bundled_fonts, MAX_SVG_OUTPUT_BYTES)
}

fn scene_id_prefix(scene: &ChartScene) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    feed(scene.sheet_id.as_bytes());
    feed(scene.title.as_bytes());
    feed(&scene.width_pt.to_bits().to_le_bytes());
    feed(&scene.height_pt.to_bits().to_le_bytes());
    if let Some(bg) = scene.background {
        feed(&[1, bg.r, bg.g, bg.b, bg.a]);
    } else {
        feed(&[0]);
    }
    feed(&scene.primitives.len().to_le_bytes());
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                feed(&[1]);
                feed(&path.commands.len().to_le_bytes());
                if let Some(f) = fill {
                    feed(&[f.color.r, f.color.g, f.color.b, f.color.a]);
                    if f.fill_rule == FillRule::EvenOdd {
                        feed(&[1]);
                    }
                }
                if let Some(s) = stroke {
                    feed(&[s.color.r, s.color.g, s.color.b, s.color.a]);
                    feed(&s.width_pt.to_bits().to_le_bytes());
                }
                if let Some(c) = clip {
                    feed(&c.x.to_bits().to_le_bytes());
                    feed(&c.y.to_bits().to_le_bytes());
                    feed(&c.width.to_bits().to_le_bytes());
                    feed(&c.height.to_bits().to_le_bytes());
                }
                for cmd in [path.commands.first(), path.commands.last()].into_iter().flatten() {
                    match cmd {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                            feed(&p.x.to_bits().to_le_bytes());
                            feed(&p.y.to_bits().to_le_bytes());
                        }
                        PathCmd::QuadTo { control, to } => {
                            feed(&control.x.to_bits().to_le_bytes());
                            feed(&control.y.to_bits().to_le_bytes());
                            feed(&to.x.to_bits().to_le_bytes());
                            feed(&to.y.to_bits().to_le_bytes());
                        }
                        PathCmd::CubicTo { c1, c2, to } => {
                            feed(&c1.x.to_bits().to_le_bytes());
                            feed(&c1.y.to_bits().to_le_bytes());
                            feed(&c2.x.to_bits().to_le_bytes());
                            feed(&c2.y.to_bits().to_le_bytes());
                            feed(&to.x.to_bits().to_le_bytes());
                            feed(&to.y.to_bits().to_le_bytes());
                        }
                        PathCmd::Close => feed(&[9]),
                    }
                }
            }
            ScenePrimitive::Text(t) => {
                feed(&[2]);
                feed(t.rich.plain_text().as_bytes());
                feed(&t.anchor_pt.x.to_bits().to_le_bytes());
                feed(&t.anchor_pt.y.to_bits().to_le_bytes());
                feed(&t.font_size_pt.to_bits().to_le_bytes());
            }
            ScenePrimitive::RasterImage(r) => {
                feed(&[3]);
                feed(r.asset_id.as_bytes());
                feed(&r.pixel_size.0.to_le_bytes());
                feed(&r.pixel_size.1.to_le_bytes());
                feed(&crc32fast::hash(&r.rgba).to_le_bytes());
                feed(&r.bounds_pt.x.to_bits().to_le_bytes());
                feed(&r.bounds_pt.y.to_bits().to_le_bytes());
            }
            ScenePrimitive::PushClip { rect } => {
                feed(&[4]);
                feed(&rect.x.to_bits().to_le_bytes());
                feed(&rect.y.to_bits().to_le_bytes());
                feed(&rect.width.to_bits().to_le_bytes());
                feed(&rect.height.to_bits().to_le_bytes());
            }
            ScenePrimitive::PopClip => feed(&[5]),
        }
    }
    format!("cb-{:012x}", hash & 0x0000_ffff_ffff_ffff)
}

fn render_svg_with_limits(
    scene: &ChartScene,
    options: &SvgExportOptions,
    bundled_fonts: &[(&str, &[u8])],
    max_output_bytes: usize,
) -> Result<String, SvgError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("scene dimensions must be finite and positive") });
    }
    if scene.primitives.len() > MAX_SVG_PRIMITIVES {
        return Err(SvgError::InvalidScene {
            message: format!("SVG scene primitive count {} exceeds maximum {MAX_SVG_PRIMITIVES}", scene.primitives.len()),
        });
    }
    let prec = usize::from(options.precision.min(MAX_PRECISION));
    let w = format_scalar(scene.width_pt, prec)?;
    let h = format_scalar(scene.height_pt, prec)?;

    let estimated_body_bytes = scene.primitives.len().saturating_mul(128);
    let mut ctx = SvgRenderCtx::new(options, bundled_fonts, prec, max_output_bytes, scene_id_prefix(scene), estimated_body_bytes);
    let skip_first_bg = options.transparent_bg && scene.background.is_some_and(|bg| is_matching_full_bg_rect(scene, bg));
    let start_idx = usize::from(skip_first_bg);
    for prim in scene.primitives.iter().skip(start_idx) {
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
        }
        ctx.check_output_budget(0)?;
    }
    while ctx.clip_depth > 0 {
        ctx.clip_depth -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    ctx.check_output_budget(128)?;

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

    write_defs(&mut out, &ctx.clips.entries, &ctx.image_assets, options, bundled_fonts, ctx.embed_faces);
    let final_len = out.len().saturating_add(ctx.body.len()).saturating_add("</svg>\n".len());
    if final_len > max_output_bytes {
        return Err(SvgError::InvalidScene { message: format!("SVG output size {final_len} bytes exceeds maximum {max_output_bytes} bytes") });
    }
    out.push_str(&ctx.body);
    out.push_str("</svg>\n");
    Ok(out)
}

fn face_allows_svg_embedding(name: &str, bytes: &[u8]) -> bool {
    if name.is_empty() || bytes.is_empty() {
        return false;
    }
    parse_truetype_font_info(bytes).ok().is_none_or(|info| info.allows_document_embedding())
}

fn has_embeddable_faces(options: &SvgExportOptions, bundled_fonts: &[(&str, &[u8])]) -> bool {
    options.embed_fonts && !options.outline_text && bundled_fonts.iter().any(|(name, bytes)| face_allows_svg_embedding(name, bytes))
}

/// Returns `true` iff this build includes at least one licence-embeddable bundled TrueType face
/// for `SvgExportOptions::embed_fonts`.
#[must_use]
pub fn has_embeddable_bundled_fonts() -> bool {
    BUNDLED_FONTS.iter().any(|(name, bytes)| face_allows_svg_embedding(name, bytes))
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
    bundled_fonts: &[(&str, &[u8])],
    embed_faces: bool,
) {
    if clips.is_empty() && images.is_empty() && !embed_faces {
        return;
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
    if embed_faces {
        let mut css = String::from(nl);
        for (name, bytes) in bundled_fonts {
            if !face_allows_svg_embedding(name, bytes) {
                continue;
            }
            let b64 = encode_base64(bytes);
            let family = escape_css_string(name);
            let _ = write!(css, "@font-face {{ font-family: \"{family}\"; src: url(\"data:font/ttf;base64,{b64}\"); }}{nl}");
        }
        let safe_cdata = escape_cdata_text(&css);
        let _ = write!(out, "{indent2}<style type=\"text/css\"><![CDATA[{safe_cdata}]]></style>{nl}");
    }
    let _ = write!(out, "{indent1}</defs>{nl}");
}

fn write_path_element(
    ctx: &mut SvgRenderCtx<'_>,
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<&StrokePaint>,
    clip: Option<RectPt>,
) -> Result<(), SvgError> {
    ctx.total_path_commands = ctx
        .total_path_commands
        .checked_add(path.commands.len())
        .ok_or_else(|| SvgError::InvalidScene { message: format!("SVG path command count overflows maximum {MAX_SVG_PATH_COMMANDS}") })?;
    if ctx.total_path_commands > MAX_SVG_PATH_COMMANDS {
        return Err(SvgError::InvalidScene {
            message: format!("SVG cumulative path command count {} exceeds maximum {MAX_SVG_PATH_COMMANDS}", ctx.total_path_commands),
        });
    }
    ctx.check_output_budget(path.commands.len().saturating_mul(2))?;
    if let Some(st) = stroke
        && (!st.width_pt.is_finite() || st.width_pt < 0.0)
    {
        return Err(SvgError::InvalidScene { message: String::from("stroke width must be finite and non-negative") });
    }
    let active_fill = fill.filter(|f| f.color.a > 0);
    let active_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt > 0.0);
    if active_fill.is_none() && active_stroke.is_none() {
        validate_path_finite(path)?;
        if let Some(rect) = clip {
            ClipRegistry::validate_rect(rect)?;
        }
        return Ok(());
    }
    let clip_idx = match clip {
        Some(rect) => Some(ctx.clips.register(rect, ctx.prec)?),
        None => None,
    };

    let remaining_budget = ctx.max_output_bytes.saturating_sub(ctx.body.len().saturating_add(ctx.defs_estimated_bytes));
    ctx.push_indent(0);
    ctx.body.push_str("<path d=\"");
    write_path_d_into(&mut ctx.body, path, ctx.prec, remaining_budget)?;
    ctx.body.push('"');
    ctx.check_output_budget(88)?;

    if let Some(f) = active_fill {
        let fill_hex = f.color.to_hex_rgb();
        let _ = write!(ctx.body, " fill=\"{fill_hex}\"");
        if f.color.a < u8::MAX {
            ctx.body.push_str(" fill-opacity=\"");
            write_opacity(&mut ctx.body, f.color.a, ctx.opacity_prec)?;
            ctx.body.push('"');
        }
        if f.fill_rule == FillRule::EvenOdd {
            ctx.body.push_str(" fill-rule=\"evenodd\"");
        }
    } else {
        ctx.body.push_str(" fill=\"none\"");
    }

    if let Some(st) = active_stroke {
        write_stroke_attrs(ctx, st)?;
    } else {
        ctx.body.push_str(" stroke=\"none\"");
    }

    if let Some(idx) = clip_idx {
        let id = ctx.clips.id(idx)?;
        let _ = write!(ctx.body, " clip-path=\"url(#{id})\"");
    }
    ctx.body.push_str("/>");
    ctx.push_newline();
    Ok(())
}

fn validate_path_finite(path: &Path2D) -> Result<(), SvgError> {
    let check_pt = |pt: PointPt| -> Result<(), SvgError> {
        if pt.x.is_finite() && pt.y.is_finite() {
            Ok(())
        } else {
            Err(SvgError::InvalidScene { message: String::from("non-finite floating-point value in scene") })
        }
    };
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => check_pt(pt)?,
            PathCmd::QuadTo { control, to } => {
                check_pt(control)?;
                check_pt(to)?;
            }
            PathCmd::CubicTo { c1, c2, to } => {
                check_pt(c1)?;
                check_pt(c2)?;
                check_pt(to)?;
            }
            PathCmd::Close => {}
        }
    }
    Ok(())
}

fn write_raster_image_element<'a>(ctx: &mut SvgRenderCtx<'a>, raster: &'a SceneRasterImage) -> Result<(), SvgError> {
    let _ = SvgRenderCtx::validate_raster_buffer(raster)?;
    let b = raster.bounds_pt;
    if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() || b.width <= 0.0 || b.height <= 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("raster image bounds_pt must be finite and positive") });
    }
    if !raster.rotation_deg.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("raster image rotation_deg must be finite") });
    }
    let Some(vis_doc) = raster.crop.visible_rect(curvebook_doc::RectPt::from(b)) else {
        return Ok(());
    };
    let vis = RectPt::from(vis_doc);

    let asset_idx = ctx.register_image(raster)?;
    let img_id = ctx
        .image_assets
        .get(asset_idx)
        .map(|a| a.id.clone())
        .ok_or_else(|| SvgError::InvalidScene { message: String::from("missing registered SVG image asset") })?;

    let outer_clip_idx = match raster.clip {
        Some(rect) => Some(ctx.clips.register(rect, ctx.prec)?),
        None => None,
    };
    if let Some(idx) = outer_clip_idx {
        ctx.push_indent(0);
        let clip_id = ctx.clips.id(idx)?;
        let _ = write!(ctx.body, "<g clip-path=\"url(#{clip_id})\">");
        ctx.push_newline();
        ctx.clip_depth += 1;
    }

    let rotated = raster.rotation_deg.abs() > 1e-9;
    if rotated {
        let deg_s = format_scalar(raster.rotation_deg, ctx.prec)?;
        let cx_s = format_scalar(b.x + 0.5 * b.width, ctx.prec)?;
        let cy_s = format_scalar(b.y + 0.5 * b.height, ctx.prec)?;
        ctx.push_indent(0);
        let _ = write!(ctx.body, "<g transform=\"rotate({deg_s} {cx_s} {cy_s})\">");
        ctx.push_newline();
        ctx.clip_depth += 1;
    }

    let is_cropped = raster.crop.left_pt > 0.0 || raster.crop.right_pt > 0.0 || raster.crop.top_pt > 0.0 || raster.crop.bottom_pt > 0.0;
    let crop_clip_idx = if is_cropped { Some(ctx.clips.register(vis, ctx.prec)?) } else { None };

    let x_s = format_scalar(b.x, ctx.prec)?;
    let y_s = format_scalar(b.y, ctx.prec)?;
    let w_s = format_scalar(b.width, ctx.prec)?;
    let h_s = format_scalar(b.height, ctx.prec)?;
    ctx.has_images = true;
    ctx.push_indent(0);
    let _ = write!(ctx.body, "<use x=\"{x_s}\" y=\"{y_s}\" width=\"{w_s}\" height=\"{h_s}\"");
    if let Some(idx) = crop_clip_idx {
        let cid = ctx.clips.id(idx)?;
        let _ = write!(ctx.body, " clip-path=\"url(#{cid})\"");
    }
    let _ = write!(ctx.body, " xlink:href=\"#{img_id}\" href=\"#{img_id}\"/>");
    ctx.push_newline();

    if rotated {
        ctx.clip_depth -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    if outer_clip_idx.is_some() {
        ctx.clip_depth -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    Ok(())
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, SvgError> {
    let mut out = Vec::new();
    {
        let mut encoder = PngEncoder::new(&mut out, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|err| SvgError::InvalidScene { message: format!("PNG header encoding failed: {err}") })?;
        writer.write_image_data(rgba).map_err(|err| SvgError::InvalidScene { message: format!("PNG scanline encoding failed: {err}") })?;
        writer.finish().map_err(|err| SvgError::InvalidScene { message: format!("PNG stream finish failed: {err}") })?;
    }
    Ok(out)
}

fn write_stroke_attrs(ctx: &mut SvgRenderCtx<'_>, st: &StrokePaint) -> Result<(), SvgError> {
    if !st.width_pt.is_finite() || st.width_pt < 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("stroke width must be finite and non-negative") });
    }
    let stroke_hex = st.color.to_hex_rgb();
    let _ = write!(ctx.body, " stroke=\"{stroke_hex}\"");
    if st.color.a < u8::MAX {
        ctx.body.push_str(" stroke-opacity=\"");
        write_opacity(&mut ctx.body, st.color.a, ctx.opacity_prec)?;
        ctx.body.push('"');
    }
    ctx.body.push_str(" stroke-width=\"");
    write_style_scalar(&mut ctx.body, st.width_pt, ctx.prec, ctx.style_prec)?;
    ctx.body.push('"');

    let dash_mults = st.dash.dash_multipliers();
    if !dash_mults.is_empty() {
        let mut tokens = Vec::with_capacity(dash_mults.len());
        for &mult in dash_mults {
            tokens.push(format_style_scalar(mult * st.width_pt, ctx.prec, ctx.style_prec)?);
        }
        if !tokens.iter().all(|tok| is_formatted_zero(tok)) {
            ctx.body.push_str(" stroke-dasharray=\"");
            for (idx, len_str) in tokens.iter().enumerate() {
                if idx > 0 {
                    ctx.body.push(',');
                }
                ctx.body.push_str(len_str);
            }
            ctx.body.push('"');
        }
    }

    let cap = match st.cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    };
    let join = match st.join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    };
    let _ = write!(ctx.body, " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"");
    Ok(())
}

fn write_path_d_into(dst: &mut String, path: &Path2D, prec: usize, max_bytes: usize) -> Result<(), SvgError> {
    let start_len = dst.len();
    for (idx, cmd) in path.commands.iter().enumerate() {
        if idx > 0 {
            dst.push(' ');
        }
        match *cmd {
            PathCmd::MoveTo(pt) => {
                dst.push('M');
                write_pt(dst, pt, prec)?;
            }
            PathCmd::LineTo(pt) => {
                dst.push('L');
                write_pt(dst, pt, prec)?;
            }
            PathCmd::QuadTo { control, to } => {
                dst.push('Q');
                write_pt(dst, control, prec)?;
                dst.push(' ');
                write_pt(dst, to, prec)?;
            }
            PathCmd::CubicTo { c1, c2, to } => {
                dst.push('C');
                write_pt(dst, c1, prec)?;
                dst.push(' ');
                write_pt(dst, c2, prec)?;
                dst.push(' ');
                write_pt(dst, to, prec)?;
            }
            PathCmd::Close => dst.push('Z'),
        }
        if dst.len().saturating_sub(start_len) > max_bytes {
            return Err(SvgError::InvalidScene { message: format!("SVG path data exceeds remaining byte budget {max_bytes}") });
        }
    }
    Ok(())
}

fn write_text_element(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    if !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() || !text.font_size_pt.is_finite() || !text.rotation_deg.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("text position, size, and rotation must be finite") });
    }
    if text.font_size_pt < 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("text font size must be non-negative") });
    }
    if text.rich.is_empty() || text.font_size_pt == 0.0 {
        return Ok(());
    }
    let has_visible = text.rich.spans.iter().any(|s| !s.text.is_empty() && s.color.unwrap_or(text.color).a > 0);
    if !has_visible {
        return Ok(());
    }

    if ctx.options.outline_text { write_outlined_text(ctx, text) } else { write_editable_text(ctx, text) }
}

fn write_editable_text(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    let (x, y) = format_pt(text.anchor_pt, ctx.prec)?;
    let font_size = format_style_scalar(text.font_size_pt, ctx.prec, ctx.style_prec)?;
    let anchor = match text.anchor {
        TextAnchor::Start => "start",
        TextAnchor::Middle => "middle",
        TextAnchor::End => "end",
    };
    let color = text.color.to_hex_rgb();
    let lines = split_rich_text_lines(&text.rich);
    let preserve_space = needs_xml_space_preserve_lines(&lines);

    ctx.push_indent(0);
    let _ = write!(
        ctx.body,
        "<text x=\"{x}\" y=\"{y}\" font-family=\"{}\" font-size=\"{font_size}\" text-anchor=\"{anchor}\" fill=\"{color}\"",
        ctx.editable_font_family
    );
    if text.color.a < u8::MAX {
        ctx.body.push_str(" fill-opacity=\"");
        write_opacity(&mut ctx.body, text.color.a, ctx.opacity_prec)?;
        ctx.body.push('"');
    }
    let deg_str = format_scalar(text.rotation_deg, ctx.prec)?;
    if !is_formatted_zero(&deg_str) {
        let _ = write!(ctx.body, " transform=\"rotate({deg_str}, {x}, {y})\"");
    }
    if preserve_space {
        ctx.body.push_str(" xml:space=\"preserve\"");
    }
    ctx.body.push('>');

    let line_step = text.font_size_pt * 1.20;
    let mut current_y_offset = 0.0_f64;
    for (line_idx, line) in lines.iter().enumerate() {
        let line_y = (line_idx as f64) * line_step;
        let mut need_line_x = line_idx > 0;
        for span in &line.spans {
            let clean_text = strip_invisible_chars(&span.text);
            if clean_text.is_empty() {
                continue;
            }
            let script_y_offset = match span.script {
                SpanScript::Baseline => 0.0,
                SpanScript::Superscript => -0.35 * text.font_size_pt,
                SpanScript::Subscript => 0.20 * text.font_size_pt,
            };
            let target_y_offset = line_y + script_y_offset;
            let dy = target_y_offset - current_y_offset;
            current_y_offset = target_y_offset;

            let effective_scale = resolve_span_scale(span.scale, span.script);
            ctx.body.push_str("<tspan");
            if need_line_x {
                let _ = write!(ctx.body, " x=\"{x}\"");
                need_line_x = false;
            }

            let dy_str = format_scalar(dy, ctx.prec)?;
            if !is_formatted_zero(&dy_str) {
                let _ = write!(ctx.body, " dy=\"{dy_str}\"");
            }
            if (effective_scale - 1.0).abs() > 1e-6 {
                let span_size = format_style_scalar(text.font_size_pt * effective_scale, ctx.prec, ctx.style_prec)?;
                let _ = write!(ctx.body, " font-size=\"{span_size}\"");
            }
            if span.weight == SpanWeight::Bold {
                ctx.body.push_str(" font-weight=\"bold\"");
            }
            if span.slope == SpanSlope::Italic {
                ctx.body.push_str(" font-style=\"italic\"");
            }
            if span.underline {
                ctx.body.push_str(" text-decoration=\"underline\"");
            }
            if let Some(fam) = &span.font_family
                && !fam.is_empty()
            {
                let escaped_fam = escape_xml(fam);
                let _ = write!(ctx.body, " font-family=\"{escaped_fam}\"");
            }
            if let Some(c) = span.color {
                let span_hex = c.to_hex_rgb();
                let _ = write!(ctx.body, " fill=\"{span_hex}\"");
                if c.a != text.color.a {
                    let span_op = format_opacity(c.a, ctx.opacity_prec)?;
                    let _ = write!(ctx.body, " fill-opacity=\"{span_op}\"");
                }
            }
            let escaped_text = escape_xml(&clean_text);
            let _ = write!(ctx.body, ">{escaped_text}</tspan>");
        }
    }

    ctx.body.push_str("</text>");
    ctx.push_newline();
    Ok(())
}

fn write_outlined_text(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    let lines = split_rich_text_lines(&text.rich);
    let line_step = text.font_size_pt * 1.20;
    let cos_sin = if text.rotation_deg != 0.0 {
        let rad = text.rotation_deg.to_radians();
        Some((rad.cos(), rad.sin()))
    } else {
        None
    };

    let mut line_glyphs = Vec::with_capacity(lines.len());
    let mut has_any_glyph = false;
    for (line_idx, line) in lines.iter().enumerate() {
        let y_line = (line_idx as f64) * line_step;
        let glyphs = outline_rich_text(line, 0.0, y_line, text.font_size_pt);
        let total_width: f64 = glyphs.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
        let dx_anchor = match text.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -0.5 * total_width,
            TextAnchor::End => -total_width,
        };
        if glyphs.iter().any(|g| !g.commands.is_empty()) {
            has_any_glyph = true;
        }
        line_glyphs.push((dx_anchor, glyphs));
    }
    if !has_any_glyph {
        return Ok(());
    }

    ctx.push_indent(0);
    ctx.body.push_str("<g>");
    ctx.push_newline();
    for (dx_anchor, glyphs) in &line_glyphs {
        for glyph in glyphs {
            if glyph.commands.is_empty() {
                continue;
            }
            ctx.push_indent(1);
            ctx.body.push_str("<path d=\"");
            write_glyph_path_d_into(&mut ctx.body, &glyph.commands, *dx_anchor, text.anchor_pt, cos_sin, ctx.prec)?;
            let color = glyph.color.unwrap_or(text.color);
            let fill_hex = color.to_hex_rgb();
            let _ = write!(ctx.body, "\" fill=\"{fill_hex}\"");
            if color.a < u8::MAX {
                ctx.body.push_str(" fill-opacity=\"");
                write_opacity(&mut ctx.body, color.a, ctx.opacity_prec)?;
                ctx.body.push('"');
            }
            ctx.body.push_str(" fill-rule=\"nonzero\" stroke=\"none\"/>");
            ctx.push_newline();
        }
    }
    ctx.push_indent(0);
    ctx.body.push_str("</g>");
    ctx.push_newline();
    Ok(())
}

fn write_glyph_path_d_into(
    dst: &mut String,
    commands: &[GlyphOutlineCmd],
    dx_anchor: f64,
    anchor: PointPt,
    cos_sin: Option<(f64, f64)>,
    prec: usize,
) -> Result<(), SvgError> {
    for (idx, cmd) in commands.iter().enumerate() {
        if idx > 0 {
            dst.push(' ');
        }
        match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                dst.push('M');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                dst.push('L');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                dst.push('Q');
                write_transformed_pt(dst, cx_pt, cy_pt, dx_anchor, anchor, cos_sin, prec)?;
                dst.push(' ');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                dst.push('C');
                write_transformed_pt(dst, c1x_pt, c1y_pt, dx_anchor, anchor, cos_sin, prec)?;
                dst.push(' ');
                write_transformed_pt(dst, c2x_pt, c2y_pt, dx_anchor, anchor, cos_sin, prec)?;
                dst.push(' ');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::Close => dst.push('Z'),
        }
    }
    Ok(())
}

fn write_transformed_pt(
    dst: &mut String,
    lx: f64,
    ly: f64,
    dx_anchor: f64,
    anchor: PointPt,
    cos_sin: Option<(f64, f64)>,
    prec: usize,
) -> Result<(), SvgError> {
    if !lx.is_finite() || !ly.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("glyph outline point must be finite") });
    }
    let sx = lx + dx_anchor;
    let sy = ly;
    let (rx, ry) = match cos_sin {
        Some((cos_a, sin_a)) => (sx * cos_a - sy * sin_a, sx * sin_a + sy * cos_a),
        None => (sx, sy),
    };
    write_scalar(dst, anchor.x + rx, prec)?;
    dst.push(' ');
    write_scalar(dst, anchor.y + ry, prec)
}

fn resolve_span_scale(scale: f64, script: SpanScript) -> f64 {
    if !scale.is_finite() || scale <= 0.0 {
        match script {
            SpanScript::Baseline => 1.0,
            SpanScript::Superscript | SpanScript::Subscript => 0.7,
        }
    } else if script != SpanScript::Baseline && (scale - 1.0).abs() < 1e-6 {
        0.7
    } else {
        scale
    }
}

fn needs_xml_space_preserve_lines(lines: &[RichText]) -> bool {
    for line in lines {
        let mut prev_space = false;
        for span in &line.spans {
            let clean = strip_invisible_chars(&span.text);
            if clean.is_empty() {
                continue;
            }
            // Inkscape strips leading/trailing spaces on inner <tspan> boundaries (e.g. after <sub>/<sup>)
            // unless xml:space="preserve" is set on the enclosing <text> element.
            if clean.starts_with(char::is_whitespace) || clean.ends_with(char::is_whitespace) {
                return true;
            }
            for ch in clean.chars() {
                if ch.is_whitespace() {
                    if prev_space || ch != ' ' {
                        return true;
                    }
                    prev_space = true;
                } else {
                    prev_space = false;
                }
            }
        }
        if prev_space {
            return true;
        }
    }
    false
}

fn write_pt(dst: &mut String, pt: PointPt, prec: usize) -> Result<(), SvgError> {
    write_scalar(dst, pt.x, prec)?;
    dst.push(' ');
    write_scalar(dst, pt.y, prec)
}

fn write_opacity(dst: &mut String, alpha: u8, prec: usize) -> Result<(), SvgError> {
    write_scalar(dst, f64::from(alpha) / 255.0, prec)
}

fn write_scalar(dst: &mut String, value: f64, prec: usize) -> Result<(), SvgError> {
    if !value.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("non-finite floating-point value in scene") });
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    let start = dst.len();
    let _ = write!(dst, "{clean:.prec$}");
    if let Some(slice) = dst.get(start..)
        && let Some(rest) = slice.strip_prefix('-')
        && rest.bytes().all(|b| b == b'0' || b == b'.')
    {
        dst.remove(start);
    }
    Ok(())
}

fn write_style_scalar(dst: &mut String, value: f64, prec: usize, style_prec: usize) -> Result<(), SvgError> {
    if prec >= style_prec {
        return write_scalar(dst, value, prec);
    }
    let start = dst.len();
    write_scalar(dst, value, style_prec)?;
    if let Some(rel_dot) = dst.get(start..).and_then(|s| s.find('.')) {
        let min_len = start + rel_dot + 1 + prec;
        while dst.len() > min_len && dst.ends_with('0') {
            dst.pop();
        }
        if dst.ends_with('.') {
            dst.pop();
        }
    }
    Ok(())
}

fn format_pt(pt: PointPt, prec: usize) -> Result<(String, String), SvgError> {
    Ok((format_scalar(pt.x, prec)?, format_scalar(pt.y, prec)?))
}

fn format_opacity(alpha: u8, prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(12);
    write_opacity(&mut s, alpha, prec)?;
    Ok(s)
}

fn format_scalar(value: f64, prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(16);
    write_scalar(&mut s, value, prec)?;
    Ok(s)
}

/// Format stroke widths, dash lengths, and font sizes with at least `style_prec` decimals so low
/// coordinate `prec` (e.g. `0`) never rounds hairlines (0.25 pt) or fractional font sizes to zero,
/// while trimming superfluous trailing zeros beyond `prec`.
fn format_style_scalar(value: f64, prec: usize, style_prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(16);
    write_style_scalar(&mut s, value, prec, style_prec)?;
    Ok(s)
}

fn is_formatted_zero(s: &str) -> bool {
    let rest = s.strip_prefix('-').unwrap_or(s);
    !rest.is_empty() && rest.bytes().all(|b| b == b'0' || b == b'.')
}

const fn is_valid_xml_char(ch: char) -> bool {
    matches!(ch as u32, 0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10_FFFF)
}

fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if !is_valid_xml_char(ch) {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn build_editable_font_family(bundled_fonts: &[(&str, &[u8])], embed_faces: bool) -> String {
    if !embed_faces {
        return String::from(DEFAULT_FONT_FAMILY);
    }
    let mut stack = String::new();
    for &(name, bytes) in bundled_fonts {
        if !face_allows_svg_embedding(name, bytes) {
            continue;
        }
        let quoted = format!("\"{}\"", escape_css_string(name));
        stack.push_str(&escape_xml(&quoted));
        stack.push_str(", ");
    }
    stack.push_str(DEFAULT_FONT_FAMILY);
    stack
}

fn escape_css_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if !is_valid_xml_char(ch) {
            continue;
        }
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '>' => out.push_str("\\3e "),
            '\n' => out.push_str("\\a "),
            '\r' => out.push_str("\\d "),
            '\u{000C}' => out.push_str("\\c "),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_cdata_text(raw: &str) -> String {
    raw.replace("]]>", "]]]]><![CDATA[>")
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

#[cfg(test)]
mod tests {
    use super::validate_svg_structure;
    use crate::SVG_XMLNS;

    #[test]
    fn validator_accepts_tolerated_xml_constructs_and_entities() {
        let fixtures = [
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!-- header comment -->\
                 <svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 120 80\">\
                 <style><![CDATA[.axis {{ stroke: #000; }}]]></style>\
                 <text x=\"10\" y=\"20\" data-label=\"A &amp; B &#x03B1;\">1 &lt; 2 &amp; &#160; &#x03B2;</text>\
                 </svg><!-- trailing comment -->"
            ),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
            format!("<?xml-stylesheet type=\"text/css\" href=\"fig.css\"?><svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"></svg>"),
        ];
        for fixture in fixtures {
            validate_svg_structure(&fixture).unwrap_or_else(|err| panic!("expected valid fixture `{fixture}`, got {err}"));
        }
    }

    #[test]
    fn validator_rejects_malformed_xml_comments_cdata_attrs_and_entities() {
        let invalid = [
            format!("<!-- unclosed comment <svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
            format!("<!-- bad -- comment --><svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
            format!("<![CDATA[outside]]><svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
            format!("stray text<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/><![CDATA[after]]>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>stray"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"a<b\"/>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"a\" id=\"b\"/>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"&#x0B;\"/>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"A & B\"/>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><text>&foo bar;</text></svg>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><g>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><1bad/></svg>"),
            format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" 1bad=\"x\"/>"),
        ];
        for bad in invalid {
            assert!(validate_svg_structure(&bad).is_err(), "expected validation failure for: {bad}");
        }
    }

    #[test]
    fn sec10_07_font_face_family_alignment_and_cdata_escaping() {
        use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
        use curvebook_palette::Rgba8;
        use curvebook_text::{RichSpan, RichText};

        use super::{escape_cdata_text, render_svg_with_bundled_fonts};
        use crate::SvgExportOptions;

        assert_eq!(escape_cdata_text("x]]>y"), "x]]]]><![CDATA[>y");

        let mut scene = ChartScene::new("svg-sec10-07", "Font Alignment", 320.0, 120.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::new(vec![
                RichSpan::plain("Default Family "),
                RichSpan { font_family: Some(String::from("ChartSerif")), ..RichSpan::plain("Explicit") },
            ]),
            anchor_pt: PointPt::new(20.0, 60.0),
            font_size_pt: 12.0,
            anchor: TextAnchor::Start,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));

        let synthetic_fonts: &[(&str, &[u8])] = &[("Plot]]>Sans", b"\x00\x01\x00\x00fontbytes")];
        let opts = SvgExportOptions { outline_text: false, embed_fonts: true, ..SvgExportOptions::default() };
        let svg = render_svg_with_bundled_fonts(&scene, &opts, synthetic_fonts).expect("render svg with bundled fonts");

        validate_svg_structure(&svg).expect("SVG with ]]> font name must pass XML validation");
        assert!(svg.contains("@font-face"), "expected @font-face rule: {svg}");
        assert!(svg.contains("Plot]]\\3e Sans"), "CSS font-family must escape '>' inside CDATA: {svg}");
        assert_eq!(svg.matches("]]></style>").count(), 1, "CDATA must terminate exactly once at </style>: {svg}");
        assert!(svg.contains("font-family=\"&quot;Plot]]\\3e Sans&quot;"), "text font-family must include aligned @font-face name: {svg}");
        assert!(svg.contains("ChartSerif"), "explicit span font-family should remain in fallback stack: {svg}");

        let no_embed = SvgExportOptions { outline_text: false, embed_fonts: false, ..SvgExportOptions::default() };
        let plain_svg = render_svg_with_bundled_fonts(&scene, &no_embed, synthetic_fonts).expect("render without font embed");
        assert!(!plain_svg.contains("@font-face"));
        assert!(!plain_svg.contains("Plot]]"));
    }

    #[test]
    fn transparent_bg_omits_sheet_background_and_preserves_foreground() {
        use curvebook_chart::{ChartScene, FillPaint, Path2D, RectPt, ScenePrimitive};
        use curvebook_palette::Rgba8;

        use crate::{SvgExportOptions, render_svg, validate_svg_structure};

        let mut scene = ChartScene::new("svg-trans", "Transparent SVG", 200.0, 120.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(20.0, 20.0, 60.0, 40.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(12, 90, 180))),
            stroke: None,
            clip: None,
        });

        let opaque = render_svg(&scene, &SvgExportOptions { transparent_bg: false, ..SvgExportOptions::default() }).expect("opaque svg");
        validate_svg_structure(&opaque).expect("opaque svg valid");
        assert!(opaque.contains("fill=\"#FFFFFF\""), "opaque SVG must include white sheet background: {opaque}");
        assert!(opaque.contains("fill=\"#0C5AB4\""), "opaque SVG must include foreground path: {opaque}");

        let transparent = render_svg(&scene, &SvgExportOptions { transparent_bg: true, ..SvgExportOptions::default() }).expect("transparent svg");
        validate_svg_structure(&transparent).expect("transparent svg valid");
        assert!(!transparent.contains("fill=\"#FFFFFF\""), "transparent SVG must omit opaque white background: {transparent}");
        assert!(transparent.contains("fill=\"#0C5AB4\""), "transparent SVG must preserve foreground path: {transparent}");
    }

    #[test]
    fn aud11_07_svg_output_byte_budget_enforced_incrementally() {
        use curvebook_chart::{ChartScene, Path2D, PointPt, ScenePrimitive, StrokePaint};
        use curvebook_palette::Rgba8;

        use super::{SvgError, SvgExportOptions, render_svg_with_limits};

        let mut scene = ChartScene::new("svg-budget", "Budget", 200.0, 100.0, Some(Rgba8::WHITE));
        for i in 0..50u32 {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(0.0, f64::from(i)), PointPt::new(100.0, f64::from(i))),
                fill: None,
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
                clip: None,
            });
        }
        let err = render_svg_with_limits(&scene, &SvgExportOptions::default(), &[], 1024).expect_err("must reject over-budget SVG");
        assert!(matches!(err, SvgError::InvalidScene { .. }));
    }
}

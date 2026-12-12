//! Deterministic software rasterizer converting [`curvebook_chart::ChartScene`] into RGBA pixels.

mod flatten;
mod image;
mod scanline;
mod stamps;
mod stroke;
#[cfg(test)]
mod tests;
mod text;

pub(crate) use self::image::{render_raster_image, render_raster_image_with_bounds};

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use curvebook_chart::{ChartScene, FillPaint, FillRule, Path2D, RectPt, ScenePrimitive, StrokePaint};
use curvebook_math::SafeClamp;
use curvebook_palette::{CanvasPreviewFilter, Rgba8, simulate_preview_filter};
use curvebook_text::{ExportFallbackEvent, ExportTypography};
use serde::{Deserialize, Serialize};

use crate::RenderTargetSpec;

use self::flatten::flatten_path_into;
use self::scanline::{PolyEdge, ScanTarget, fill_rect_fast, fill_subpaths_target, try_extract_axis_aligned_rect};
use self::stamps::{MarkerStampCache, try_extract_axis_aligned_ellipse, try_rasterize_ellipse_path, try_rasterize_small_poly_stamp};
#[cfg(test)]
use self::stroke::advance_dash_state;
use self::stroke::{StrokePiece, snap_ortho_center_px, snap_ortho_stroke_width_px, stroke_subpaths_target};
use self::text::render_text;

/// Maximum supported raster width or height in pixels (`16384 x 16384`).
pub const MAX_RASTER_DIM_PX: u32 = 16_384;

/// Maximum supported total raster pixel budget (`8192 x 8192` = 67,108,864 pixels).
pub const MAX_RASTER_PIXELS: u64 = 67_108_864;

/// Minimum auto-scaled raster dimension in pixels for capped preview/export outputs.
pub const MIN_CAPPED_RASTER_DIM_PX: u32 = 64;

/// Maximum auto-scaled raster dimension in pixels for capped preview/export outputs.
pub const MAX_CAPPED_RASTER_DIM_PX: u32 = 8_192;

/// Default fallback width in pixels when a scene's point width is non-finite or non-positive.
pub const DEFAULT_CAPPED_RASTER_WIDTH_PX: u32 = 960;

/// Default fallback height in pixels when a scene's point height is non-finite or non-positive.
pub const DEFAULT_CAPPED_RASTER_HEIGHT_PX: u32 = 640;

/// Alias for uncompressed RGBA pixel buffers compatible with canvas preview filters.
pub type RgbaPixmap = RasterImage;

const BEZIER_FLATNESS_TOL_PX: f64 = 0.15;
/// Maximum number of scene primitives [`render_scene_with_options_and_typography`] will rasterize.
pub const MAX_RASTER_PRIMITIVES: usize = 500_000;
/// Maximum nested `PushClip` depth accepted by the rasterizer.
pub const MAX_RASTER_CLIP_DEPTH: usize = 256;
const MAX_BEZIER_DEPTH: u8 = 12;
const MAX_FLATTENED_PATH_POINTS: usize = 524_288;
const MITER_LIMIT: f64 = 4.0;
const MAX_DASH_SEGMENTS: usize = 65_536;
const SUBPIXEL_OFFSETS: [f64; 4] = [0.125, 0.375, 0.625, 0.875];
const CIRCLE_KAPPA: f64 = 0.552_284_749_830_793_6;
const STAMP_PHASE_STEPS: f64 = 8.0;
const STAMP_DIM_STEPS: f64 = 64.0;
const MAX_STAMP_RADIUS_PX: f64 = 24.0;
const MAX_SMALL_POLY_EXTENT_PX: f64 = 32.0;
const MAX_CACHED_ELLIPSE_MASKS: usize = 256;
const MAX_CACHED_POLY_MASKS: usize = 512;
const MAX_CACHED_GLYPH_MASKS: usize = 1_024;
const MAX_CACHED_BAKED_STAMPS: usize = 1_024;

/// Uncompressed RGBA pixel buffer paired with resolution and physical DPI metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterImage {
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    pub rgba: Vec<u8>,
}

/// Validate target raster dimensions, DPI, [`MAX_RASTER_DIM_PX`], and [`MAX_RASTER_PIXELS`],
/// returning total pixel count.
pub(crate) fn validate_raster_target_dims(width_px: u32, height_px: u32, dpi: u16, label: &str) -> Result<u64, RenderError> {
    if width_px == 0 || height_px == 0 || dpi == 0 {
        return Err(RenderError::InvalidTarget { message: format!("{label} width, height, and dpi must be positive") });
    }
    if width_px > MAX_RASTER_DIM_PX || height_px > MAX_RASTER_DIM_PX {
        return Err(RenderError::InvalidTarget {
            message: format!("{label} dimensions {width_px}x{height_px} exceed maximum {MAX_RASTER_DIM_PX}x{MAX_RASTER_DIM_PX}"),
        });
    }
    let total_pixels = u64::from(width_px).saturating_mul(u64::from(height_px));
    if total_pixels > MAX_RASTER_PIXELS {
        return Err(RenderError::InvalidTarget {
            message: format!("{label} pixel count {total_pixels} ({width_px}x{height_px}) exceeds budget {MAX_RASTER_PIXELS}"),
        });
    }
    Ok(total_pixels)
}

fn cap_explicit_pixel_dims(w: u32, h: u32) -> (u32, u32) {
    let max_dim = f64::from(MAX_CAPPED_RASTER_DIM_PX);
    let wf = f64::from(w);
    let hf = f64::from(h);
    let dim_scale = (max_dim / wf).min(max_dim / hf).min(1.0);
    let area = wf * hf;
    #[allow(clippy::cast_precision_loss)]
    let max_pixels = MAX_RASTER_PIXELS as f64;
    let area_scale = if area > max_pixels { (max_pixels / area).sqrt() } else { 1.0 };
    let scale = dim_scale.min(area_scale);
    if scale >= 1.0 {
        return (w, h);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut cw = (wf * scale).round().clamp_or_lo(1.0, max_dim) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut ch = (hf * scale).round().clamp_or_lo(1.0, max_dim) as u32;
    while u64::from(cw).saturating_mul(u64::from(ch)) > MAX_RASTER_PIXELS {
        if cw >= ch && cw > 1 {
            cw -= 1;
        } else if ch > 1 {
            ch -= 1;
        } else {
            break;
        }
    }
    (cw, ch)
}

impl RenderTargetSpec {
    /// Resolve uniform pixel dimensions for `scene` at `dpi` without independently clamping axes.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when `dpi == 0`, scene bounds are non-positive or
    /// non-finite, any scaled dimension rounds below `1` pixel, or uniform dimensions exceed
    /// [`MAX_RASTER_DIM_PX`] or [`MAX_RASTER_PIXELS`].
    pub fn from_scene_dpi(scene: &ChartScene, dpi: u16) -> Result<Self, RenderError> {
        if dpi == 0 {
            return Err(RenderError::InvalidTarget { message: String::from("raster DPI must be positive") });
        }
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
        }
        let scale = f64::from(dpi) / 72.0;
        let w_round = (scene.width_pt * scale).round();
        let h_round = (scene.height_pt * scale).round();
        if !w_round.is_finite() || !h_round.is_finite() {
            return Err(RenderError::InvalidTarget { message: format!("scaled raster dimensions at {dpi} DPI overflow numeric bounds") });
        }
        if w_round < 1.0 || h_round < 1.0 {
            return Err(RenderError::InvalidTarget {
                message: format!("scaled raster dimensions ({w_round}x{h_round}) at {dpi} DPI are smaller than 1 pixel"),
            });
        }
        let max_dim_f = f64::from(MAX_RASTER_DIM_PX);
        if w_round > max_dim_f || h_round > max_dim_f {
            return Err(RenderError::InvalidTarget {
                message: format!("uniform raster dimensions {w_round}x{h_round} at {dpi} DPI exceed maximum {MAX_RASTER_DIM_PX}x{MAX_RASTER_DIM_PX}"),
            });
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let width_px = w_round as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let height_px = h_round as u32;
        let _ = validate_raster_target_dims(width_px, height_px, dpi, "raster")?;
        Ok(Self { width_px, height_px, dpi })
    }

    /// Resolve uniform aspect-preserving pixel dimensions and effective DPI for capped
    /// preview/export outputs (MCP and desktop control).
    ///
    /// Positive finite `scene` point dimensions are scaled uniformly at `dpi / 72.0` and fitted
    /// proportionally within [`MIN_CAPPED_RASTER_DIM_PX`]..=[`MAX_CAPPED_RASTER_DIM_PX`] (`64..=8192`),
    /// adjusting `dpi` to the resulting effective physical resolution when scaled. When only one of
    /// `requested_width_px` or `requested_height_px` is supplied on a valid scene, the unspecified
    /// axis and effective `dpi` are derived uniformly from the scene aspect ratio. Non-finite or
    /// non-positive scene dimensions fall back to [`DEFAULT_CAPPED_RASTER_WIDTH_PX`] x
    /// [`DEFAULT_CAPPED_RASTER_HEIGHT_PX`] (`960 x 640`).
    #[must_use]
    pub fn from_scene_capped(scene: &ChartScene, requested_width_px: Option<u32>, requested_height_px: Option<u32>, dpi: u16) -> Self {
        let valid_scene = scene.width_pt.is_finite() && scene.height_pt.is_finite() && scene.width_pt > 0.0 && scene.height_pt > 0.0;
        if !valid_scene {
            let raw_w = requested_width_px.unwrap_or(DEFAULT_CAPPED_RASTER_WIDTH_PX);
            let raw_h = requested_height_px.unwrap_or(DEFAULT_CAPPED_RASTER_HEIGHT_PX);
            if raw_w == 0 || raw_h == 0 || dpi == 0 {
                return Self { width_px: raw_w, height_px: raw_h, dpi };
            }
            let (width_px, height_px) = cap_explicit_pixel_dims(raw_w, raw_h);
            return Self { width_px, height_px, dpi };
        }

        let w_pt = scene.width_pt;
        let h_pt = scene.height_pt;
        let max_dim = f64::from(MAX_CAPPED_RASTER_DIM_PX);
        let min_dim = f64::from(MIN_CAPPED_RASTER_DIM_PX);
        #[allow(clippy::cast_precision_loss)]
        let max_area_scale = (MAX_RASTER_PIXELS as f64 / (w_pt * h_pt)).sqrt();
        let max_scale = (max_dim / w_pt).min(max_dim / h_pt).min(max_area_scale);
        let to_eff_dpi = |scale: f64| -> u16 {
            if dpi == 0 {
                0
            } else {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let rounded = (scale * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16;
                rounded
            }
        };

        match (requested_width_px, requested_height_px) {
            (Some(w), Some(h)) => {
                if w == 0 || h == 0 {
                    return Self { width_px: w, height_px: h, dpi };
                }
                let (width_px, height_px) = cap_explicit_pixel_dims(w, h);
                let eff_dpi = if dpi > 0 {
                    let sx = f64::from(width_px) / w_pt;
                    let sy = f64::from(height_px) / h_pt;
                    if (sx - sy).abs() <= 1e-3 * sx.max(sy) { to_eff_dpi(0.5 * (sx + sy)) } else { dpi }
                } else {
                    0
                };
                Self { width_px, height_px, dpi: eff_dpi }
            }
            (Some(w), None) => {
                if w == 0 {
                    return Self { width_px: 0, height_px: 0, dpi };
                }
                let raw_scale = f64::from(w) / w_pt;
                if raw_scale <= max_scale {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let height_px = (h_pt * raw_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                    let (width_px, height_px) = cap_explicit_pixel_dims(w, height_px);
                    Self { width_px, height_px, dpi: to_eff_dpi(raw_scale) }
                } else {
                    let eff_scale = max_scale;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let width_px = (w_pt * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let height_px = (h_pt * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                    let (width_px, height_px) = cap_explicit_pixel_dims(width_px, height_px);
                    Self { width_px, height_px, dpi: to_eff_dpi(eff_scale) }
                }
            }
            (None, Some(h)) => {
                if h == 0 {
                    return Self { width_px: 0, height_px: 0, dpi };
                }
                let raw_scale = f64::from(h) / h_pt;
                if raw_scale <= max_scale {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let width_px = (w_pt * raw_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                    let (width_px, height_px) = cap_explicit_pixel_dims(width_px, h);
                    Self { width_px, height_px, dpi: to_eff_dpi(raw_scale) }
                } else {
                    let eff_scale = max_scale;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let width_px = (w_pt * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let height_px = (h_pt * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                    let (width_px, height_px) = cap_explicit_pixel_dims(width_px, height_px);
                    Self { width_px, height_px, dpi: to_eff_dpi(eff_scale) }
                }
            }
            (None, None) => {
                if dpi == 0 {
                    return Self { width_px: 0, height_px: 0, dpi: 0 };
                }
                let raw_scale = f64::from(dpi) / 72.0;
                let min_scale = (min_dim / w_pt).max(min_dim / h_pt);
                let eff_scale = if min_scale <= max_scale {
                    raw_scale.clamp_or_lo(min_scale, max_scale)
                } else {
                    let floor_scale = (min_dim / w_pt.max(h_pt)).max(1.0 / w_pt.min(h_pt));
                    raw_scale.min(max_scale).max(floor_scale.min(max_scale))
                };
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let width_px = (w_pt * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let height_px = (h_pt * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
                let (width_px, height_px) = cap_explicit_pixel_dims(width_px, height_px);
                let eff_dpi = if (eff_scale - raw_scale).abs() <= 1e-12 { dpi } else { to_eff_dpi(eff_scale) };
                Self { width_px, height_px, dpi: eff_dpi }
            }
        }
    }
}

impl RasterImage {
    /// Allocate a pixel buffer validated against zero dimensions, max bounds, and size overflows.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] on zero/oversized dimensions, zero DPI, or overflow.
    pub fn new(width_px: u32, height_px: u32, dpi: u16, fill: Rgba8) -> Result<Self, RenderError> {
        let total_pixels = validate_raster_target_dims(width_px, height_px, dpi, "raster")?;
        let pixel_count = usize::try_from(total_pixels)
            .map_err(|_| RenderError::InvalidTarget { message: String::from("raster dimensions overflow addressable pixel count") })?;
        let byte_len =
            pixel_count.checked_mul(4).ok_or_else(|| RenderError::InvalidTarget { message: String::from("raster byte buffer size overflow") })?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(byte_len).map_err(|err| RenderError::InvalidTarget {
            message: format!("failed to reserve {byte_len} bytes for raster image ({width_px}x{height_px}): {err}"),
        })?;
        if fill.r == fill.g && fill.g == fill.b && fill.b == fill.a {
            rgba.resize(byte_len, fill.r);
        } else {
            rgba.resize(byte_len, 0);
            let fill_px = [fill.r, fill.g, fill.b, fill.a];
            for px in rgba.as_chunks_mut::<4>().0 {
                *px = fill_px;
            }
        }
        Ok(Self { width_px, height_px, dpi, rgba })
    }

    /// Expected RGBA byte buffer length (`width_px * height_px * 4`).
    #[must_use]
    pub fn expected_byte_len(&self) -> Option<usize> {
        (self.width_px as usize).checked_mul(self.height_px as usize).and_then(|p| p.checked_mul(4))
    }

    /// Validate target dimensions, DPI, and RGBA byte length for an encoder labeled `label`,
    /// returning the validated pixel slice without copying.
    pub(crate) fn validated_rgba(&self, label: &str) -> Result<&[u8], RenderError> {
        let _ = validate_raster_target_dims(self.width_px, self.height_px, self.dpi, label)?;
        let expected = self.expected_byte_len().ok_or_else(|| RenderError::InvalidTarget { message: String::from("image byte length overflow") })?;
        if self.rgba.len() != expected {
            return Err(RenderError::BufferSizeMismatch { expected, actual: self.rgba.len() });
        }
        Ok(&self.rgba)
    }

    /// Composite a pixel at `(x, y)` using straight-alpha Porter-Duff `source-over`.
    pub fn blend_pixel(&mut self, x: u32, y: u32, src: Rgba8) {
        self.blend_pixel_coverage(x, y, src, 1.0);
    }

    /// Composite a pixel at `(x, y)` with fractional geometric coverage in `[0.0, 1.0]`.
    pub(crate) fn blend_pixel_coverage(&mut self, x: u32, y: u32, src: Rgba8, coverage: f64) {
        if x >= self.width_px || y >= self.height_px || src.a == 0 || !coverage.is_finite() || coverage <= 0.0 {
            return;
        }
        let idx = ((y as usize) * (self.width_px as usize) + (x as usize)) * 4;
        let Some(px) = self.rgba.get_mut(idx..idx + 4) else {
            return;
        };
        blend_pixel_slice(px, src, coverage.clamp_or_lo(0.0, 1.0));
    }
}

#[inline]
fn blend_pixel_slice(px: &mut [u8], src: Rgba8, cov: f64) {
    let [dst_r, dst_g, dst_b, dst_a, ..] = px else {
        return;
    };
    if src.a == 0 || cov <= 0.0 {
        return;
    }
    if src.a == u8::MAX && cov >= 1.0 {
        *dst_r = src.r;
        *dst_g = src.g;
        *dst_b = src.b;
        *dst_a = u8::MAX;
        return;
    }

    let sa = (f64::from(src.a) / 255.0) * cov.min(1.0);
    if sa <= 0.0 {
        return;
    }
    if *dst_a == 0 {
        *dst_r = src.r;
        *dst_g = src.g;
        *dst_b = src.b;
        *dst_a = clamp_u8(sa * 255.0);
        return;
    }
    if *dst_a == u8::MAX {
        let inv = 1.0 - sa;
        *dst_r = clamp_u8(f64::from(src.r) * sa + f64::from(*dst_r) * inv);
        *dst_g = clamp_u8(f64::from(src.g) * sa + f64::from(*dst_g) * inv);
        *dst_b = clamp_u8(f64::from(src.b) * sa + f64::from(*dst_b) * inv);
        *dst_a = u8::MAX;
        return;
    }

    let da = f64::from(*dst_a) / 255.0;
    let da_inv = da * (1.0 - sa);
    let out_a = sa + da_inv;
    if out_a <= 1e-12 {
        *dst_r = 0;
        *dst_g = 0;
        *dst_b = 0;
        *dst_a = 0;
        return;
    }
    *dst_r = clamp_u8((f64::from(src.r) * sa + f64::from(*dst_r) * da_inv) / out_a);
    *dst_g = clamp_u8((f64::from(src.g) * sa + f64::from(*dst_g) * da_inv) / out_a);
    *dst_b = clamp_u8((f64::from(src.b) * sa + f64::from(*dst_b) * da_inv) / out_a);
    *dst_a = clamp_u8(out_a * 255.0);
}

/// Errors produced by CPU rasterization or PNG/TIFF encoding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderError {
    InvalidTarget { message: String },
    BufferSizeMismatch { expected: usize, actual: usize },
    EncodingFailed { message: String },
}

/// Apply a canvas CVD or grayscale print simulation filter across every pixel of `pixmap`.
pub fn apply_canvas_preview_filter(pixmap: &mut RgbaPixmap, filter: CanvasPreviewFilter) {
    for [r, g, b, a] in pixmap.rgba.as_chunks_mut::<4>().0 {
        let filtered = simulate_preview_filter(Rgba8 { r: *r, g: *g, b: *b, a: *a }, filter);
        *r = filtered.r;
        *g = filtered.g;
        *b = filtered.b;
        *a = filtered.a;
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidTarget { message } => write!(f, "invalid raster target: {message}"),
            Self::BufferSizeMismatch { expected, actual } => {
                write!(f, "RGBA buffer length {actual} does not match expected {expected}")
            }
            Self::EncodingFailed { message } => write!(f, "image encoding failed: {message}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Additional rasterization options for [`render_scene_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct RenderOptions {
    /// When `true`, omit the sheet canvas background fill and initialize the RGBA target with
    /// fully transparent (`alpha = 0`) pixels while preserving all foreground/plot primitives.
    #[serde(default)]
    pub transparent_bg: bool,
}

/// Rasterize a [`ChartScene`] onto a deterministic RGBA buffer matching `target`.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid.
pub fn render_scene(scene: &ChartScene, target: RenderTargetSpec) -> Result<RasterImage, RenderError> {
    render_scene_with_options(scene, target, RenderOptions::default())
}

/// Rasterize `scene` into an RGBA pixel buffer using explicit [`RenderOptions`].
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid.
pub fn render_scene_with_options(scene: &ChartScene, target: RenderTargetSpec, options: RenderOptions) -> Result<RasterImage, RenderError> {
    render_scene_with_options_and_typography(scene, target, options, ExportTypography::global_default(), None)
}

/// Rasterize `scene` into an RGBA pixel buffer using explicit [`RenderOptions`],
/// [`ExportTypography`], and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid.
pub fn render_scene_with_options_and_typography(
    scene: &ChartScene,
    target: RenderTargetSpec,
    options: RenderOptions,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<RasterImage, RenderError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
    }
    let sx = f64::from(target.width_px) / scene.width_pt;
    let sy = f64::from(target.height_px) / scene.height_pt;
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene scale factors must be finite and positive") });
    }
    let stroke_scale = (sx * sy).sqrt();
    if scene.primitives.len() > MAX_RASTER_PRIMITIVES {
        return Err(RenderError::InvalidTarget {
            message: format!("scene primitive count {} exceeds maximum {MAX_RASTER_PRIMITIVES}", scene.primitives.len()),
        });
    }

    let (initial_bg, skip_first_bg) = if options.transparent_bg {
        let skip = scene.background.is_some_and(|bg| scene.has_matching_full_bg_rect(bg));
        (Rgba8::TRANSPARENT, skip)
    } else {
        let bg = initial_background_fill(scene);
        let skip = bg.a == u8::MAX && scene.has_matching_full_bg_rect(bg);
        (bg, skip)
    };
    let canvas_opaque = initial_bg.a == u8::MAX;
    let mut img = RasterImage::new(target.width_px, target.height_px, target.dpi, initial_bg)?;
    let canvas_clip = ClipRectPx::from_canvas(target.width_px, target.height_px);
    let mut clip_stack = vec![canvas_clip];
    let mut scratch = RasterScratch::new(canvas_opaque);

    let start_idx = usize::from(skip_first_bg);
    for prim in scene.primitives.iter().skip(start_idx) {
        let active_clip = clip_stack.last().copied().unwrap_or(canvas_clip);
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let effective_clip = match clip.and_then(|r| ClipRectPx::from_rect_pt(r, sx, sy)) {
                    Some(local) => active_clip.intersect(local),
                    None if clip.is_some() => ClipRectPx::empty(),
                    None => active_clip,
                };
                if !effective_clip.is_empty() && !path.is_empty() {
                    let env = PathStyleEnv { sx, sy, stroke_scale, clip: effective_clip };
                    rasterize_path(&mut img, path, *fill, *stroke, env, &mut scratch);
                }
            }
            ScenePrimitive::Text(text) => {
                if !active_clip.is_empty() {
                    render_text(&mut img, text, (sx, sy), active_clip, typography, fallbacks.as_deref_mut(), &mut scratch);
                }
            }
            ScenePrimitive::RasterImage(raster) => {
                let effective_clip = match raster.clip.and_then(|r| ClipRectPx::from_rect_pt(r, sx, sy)) {
                    Some(local) => active_clip.intersect(local),
                    None if raster.clip.is_some() => ClipRectPx::empty(),
                    None => active_clip,
                };
                if !effective_clip.is_empty() {
                    render_raster_image(&mut img, raster, sx, sy, effective_clip);
                }
            }
            ScenePrimitive::PushClip { rect } => {
                let next = match ClipRectPx::from_rect_pt(*rect, sx, sy) {
                    Some(local) => active_clip.intersect(local),
                    None => ClipRectPx::empty(),
                };
                if clip_stack.len() > MAX_RASTER_CLIP_DEPTH {
                    return Err(RenderError::InvalidTarget { message: format!("clip stack depth exceeds maximum {MAX_RASTER_CLIP_DEPTH}") });
                }
                clip_stack.push(next);
            }
            ScenePrimitive::PopClip => {
                if clip_stack.len() > 1 {
                    let _ = clip_stack.pop();
                }
            }
        }
    }

    Ok(img)
}

fn initial_background_fill(scene: &ChartScene) -> Rgba8 {
    let Some(bg) = scene.background else {
        return Rgba8::TRANSPARENT;
    };
    if bg.a == u8::MAX {
        return bg;
    }
    // Avoid double-blending translucent backgrounds when `ChartScene::new` already pushed the
    // matching full-canvas background rect as its first primitive.
    if scene.has_matching_full_bg_rect(bg) {
        return Rgba8::TRANSPARENT;
    }
    bg
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn clamp_u8(val: f64) -> u8 {
    if !val.is_finite() {
        return 0;
    }
    val.round().clamp_or_lo(0.0, 255.0) as u8
}

#[derive(Debug, Clone, Copy)]
struct PointPx {
    x: f64,
    y: f64,
}

impl PointPx {
    fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    fn dist_sq(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ClipRectPx {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl ClipRectPx {
    fn empty() -> Self {
        Self { min_x: 0.0, min_y: 0.0, max_x: 0.0, max_y: 0.0 }
    }

    pub(crate) fn from_canvas(width_px: u32, height_px: u32) -> Self {
        Self { min_x: 0.0, min_y: 0.0, max_x: f64::from(width_px), max_y: f64::from(height_px) }
    }

    fn from_rect_pt(rect: RectPt, sx: f64, sy: f64) -> Option<Self> {
        if !rect.x.is_finite() || !rect.y.is_finite() || !rect.width.is_finite() || !rect.height.is_finite() {
            return None;
        }
        let min_x = rect.x * sx;
        let min_y = rect.y * sy;
        let max_x = (rect.x + rect.width.max(0.0)) * sx;
        let max_y = (rect.y + rect.height.max(0.0)) * sy;
        if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
            return None;
        }
        Some(Self { min_x, min_y, max_x, max_y })
    }

    fn intersect(self, other: Self) -> Self {
        let min_x = self.min_x.max(other.min_x);
        let min_y = self.min_y.max(other.min_y);
        let max_x = self.max_x.min(other.max_x);
        let max_y = self.max_y.min(other.max_y);
        if max_x <= min_x || max_y <= min_y { Self::empty() } else { Self { min_x, min_y, max_x, max_y } }
    }

    fn is_empty(self) -> bool {
        !self.min_x.is_finite()
            || !self.max_x.is_finite()
            || !self.min_y.is_finite()
            || !self.max_y.is_finite()
            || self.max_x <= self.min_x
            || self.max_y <= self.min_y
    }

    fn expand(self, margin: f64) -> Self {
        let m = if margin.is_finite() { margin.max(0.0) } else { 0.0 };
        Self { min_x: self.min_x - m, min_y: self.min_y - m, max_x: self.max_x + m, max_y: self.max_y + m }
    }
}

struct Subpath {
    points: Vec<PointPx>,
    closed: bool,
    has_segment: bool,
}

#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write_u64(u64::from(i.cast_unsigned()));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_i16(&mut self, i: i16) {
        self.write_u64(u64::from(i.cast_unsigned()));
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.write_u64(u64::from(i));
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

#[derive(Default)]
struct ScanScratch {
    edges: Vec<PolyEdge>,
    row_cov: Vec<u8>,
    crossings: Vec<(f64, i32)>,
    active: Vec<usize>,
    clean_points: Vec<PointPx>,
    dirs: Vec<PointPx>,
    pieces: Vec<StrokePiece>,
    row_masks: Vec<u16>,
    dash_pattern: Vec<f64>,
    dash_pts: Vec<PointPx>,
}

struct RasterScratch {
    canvas_opaque: bool,
    subpaths: Vec<Subpath>,
    vec_pool: Vec<Vec<PointPx>>,
    scan: ScanScratch,
    stamps: MarkerStampCache,
}

impl RasterScratch {
    fn new(canvas_opaque: bool) -> Self {
        Self {
            canvas_opaque,
            subpaths: Vec::with_capacity(8),
            vec_pool: Vec::with_capacity(8),
            scan: ScanScratch::default(),
            stamps: MarkerStampCache::default(),
        }
    }
}

#[inline]
fn take_point_vec(pool: &mut Vec<Vec<PointPx>>, first: PointPx) -> Vec<PointPx> {
    let mut v = pool.pop().unwrap_or_else(|| Vec::with_capacity(16));
    v.clear();
    v.push(first);
    v
}

#[inline]
fn reclaim_subpaths(subpaths: &mut Vec<Subpath>, pool: &mut Vec<Vec<PointPx>>) {
    for mut sub in subpaths.drain(..) {
        if pool.len() < 16 {
            sub.points.clear();
            pool.push(sub.points);
        }
    }
}

#[derive(Clone, Copy)]
struct PathStyleEnv {
    sx: f64,
    sy: f64,
    stroke_scale: f64,
    clip: ClipRectPx,
}

fn rasterize_path(
    img: &mut RasterImage,
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<StrokePaint>,
    env: PathStyleEnv,
    scratch: &mut RasterScratch,
) {
    let needs_fill = fill.is_some_and(|f| f.color.a > 0);
    let needs_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
    if !needs_fill && !needs_stroke {
        return;
    }

    let fill_color = fill.filter(|_| needs_fill).map(|f| f.color);
    let fill_rule = fill.map_or(FillRule::NonZero, |f| f.fill_rule);
    let stroke_paint = stroke.filter(|_| needs_stroke);

    if let Some(ellipse) = try_extract_axis_aligned_ellipse(path, env.sx, env.sy)
        && try_rasterize_ellipse_path(img, ellipse, fill_color, stroke_paint, env, scratch)
    {
        return;
    }

    if let Some(rect) = try_extract_axis_aligned_rect(path, env.sx, env.sy) {
        let aligned_rect = if let Some(sp) = stroke_paint {
            let w_px = snap_ortho_stroke_width_px(sp.width_pt * env.stroke_scale);
            let min_x = snap_ortho_center_px(rect.0, w_px);
            let min_y = snap_ortho_center_px(rect.1, w_px);
            let max_x = snap_ortho_center_px(rect.2, w_px);
            let max_y = snap_ortho_center_px(rect.3, w_px);
            if max_x > min_x && max_y > min_y { (min_x, min_y, max_x, max_y) } else { rect }
        } else {
            rect
        };
        if let Some(color) = fill_color {
            fill_rect_fast(img, aligned_rect, color, env.clip, scratch.canvas_opaque);
        }
        if let Some(sp) = stroke_paint {
            let sub = [Subpath {
                points: vec![
                    PointPx::new(aligned_rect.0, aligned_rect.1),
                    PointPx::new(aligned_rect.2, aligned_rect.1),
                    PointPx::new(aligned_rect.2, aligned_rect.3),
                    PointPx::new(aligned_rect.0, aligned_rect.3),
                ],
                closed: true,
                has_segment: true,
            }];
            stroke_subpaths_target(ScanTarget::Image { img, color: sp.color }, &sub, &sp, env.stroke_scale, env.clip, true, &mut scratch.scan);
        }
        return;
    }

    if fill_rule == FillRule::NonZero && try_rasterize_small_poly_stamp(img, path, fill_color, stroke_paint, env, scratch) {
        return;
    }

    let cull_bounds = {
        let pad = stroke_paint.map_or(2.0, |sp| {
            let sr = 0.5 * (sp.width_pt * env.stroke_scale).max(0.5);
            (MITER_LIMIT * sr).max(sr * 2.0) + 4.0
        });
        let expanded =
            ClipRectPx { min_x: env.clip.min_x - pad, min_y: env.clip.min_y - pad, max_x: env.clip.max_x + pad, max_y: env.clip.max_y + pad };
        (expanded.min_x.is_finite() && expanded.min_y.is_finite() && expanded.max_x.is_finite() && expanded.max_y.is_finite()).then_some(expanded)
    };

    flatten_path_into(path, env.sx, env.sy, cull_bounds, &mut scratch.subpaths, &mut scratch.vec_pool);
    if scratch.subpaths.is_empty() {
        return;
    }

    if let Some(color) = fill_color {
        fill_subpaths_target(ScanTarget::Image { img, color }, &scratch.subpaths, fill_rule, env.clip, &mut scratch.scan);
    }
    if let Some(sp) = stroke_paint {
        stroke_subpaths_target(
            ScanTarget::Image { img, color: sp.color },
            &scratch.subpaths,
            &sp,
            env.stroke_scale,
            env.clip,
            true,
            &mut scratch.scan,
        );
    }
    reclaim_subpaths(&mut scratch.subpaths, &mut scratch.vec_pool);
}

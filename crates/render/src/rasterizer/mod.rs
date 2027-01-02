//! Deterministic software rasterizer converting [`curvebook_chart::ChartScene`] into RGBA pixels.

mod image;
mod mipmap;
mod ortho_snap;
mod session;
mod supersample;
#[cfg(test)]
mod tests;
mod thin_stroke;
mod vello_backend;

pub(crate) use self::image::render_raster_image_with_bounds;
pub use self::session::{SceneRenderer, recommended_render_threads, render_scene_words, render_viewport_words};

use curvebook_chart::ChartScene;
use curvebook_math::SafeClamp;
use curvebook_palette::{CanvasPreviewFilter, Rgba8, apply_preview_filter_rgba};
use curvebook_text::{ExportFallbackEvent, ExportTypography};
use serde::{Deserialize, Serialize};

use crate::RenderTargetSpec;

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

/// Maximum number of scene primitives [`render_scene_with_options_and_typography`] will rasterize.
pub const MAX_RASTER_PRIMITIVES: usize = 500_000;
/// Maximum nested `PushClip` depth accepted by the rasterizer.
pub const MAX_RASTER_CLIP_DEPTH: usize = 256;

/// Uncompressed RGBA pixel buffer paired with resolution and physical DPI metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterImage {
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    pub rgba: Vec<u8>,
}

/// Premultiplied 4-byte-aligned RGBA8 pixel buffer stored as packed native-endian `u32` words
/// (`[r, g, b, a]`), enabling zero-copy handoff to 4-byte-aligned GPU/UI image types (such as
/// `egui::ColorImage`) via `bytemuck::allocation::try_cast_vec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterWords {
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    pub pixels: Vec<u32>,
}

impl RasterWords {
    /// Borrow the packed premultiplied RGBA pixel buffer as raw bytes (`[r, g, b, a]` per pixel).
    #[must_use]
    pub fn as_rgba_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.pixels)
    }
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
    /// Convert a uniform pixel-per-point scale to a whole-number physical DPI.
    /// Falls back to `fallback_dpi` when the scale is invalid.
    #[must_use]
    pub fn dpi_for_scale(scale: f64, fallback_dpi: u16) -> u16 {
        if fallback_dpi == 0 || !scale.is_finite() || scale <= 0.0 {
            fallback_dpi
        } else {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let rounded = (scale * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16;
            rounded
        }
    }

    /// Compute the effective physical DPI for a `(width_px x height_px)` raster of `scene`
    /// (falling back to `fallback_dpi` when aspect ratios diverge or scene bounds are invalid;
    /// shared by strict and capped target resolution, `CB-1788`).
    #[must_use]
    pub fn effective_dpi_for_pixels(scene: &ChartScene, width_px: u32, height_px: u32, fallback_dpi: u16) -> u16 {
        if fallback_dpi == 0
            || width_px == 0
            || height_px == 0
            || !scene.width_pt.is_finite()
            || !scene.height_pt.is_finite()
            || scene.width_pt <= 0.0
            || scene.height_pt <= 0.0
        {
            return fallback_dpi;
        }
        let sx = f64::from(width_px) / scene.width_pt;
        let sy = f64::from(height_px) / scene.height_pt;
        if (sx - sy).abs() <= 1e-3 * sx.max(sy) { Self::dpi_for_scale(0.5 * (sx + sy), fallback_dpi) } else { fallback_dpi }
    }

    /// Resolve strict raster dimensions from scene point size, optional pixel overrides, and
    /// optional DPI (`CB-1788`). When pixel size is supplied without an explicit `dpi`, derives
    /// the physical resolution via [`Self::effective_dpi_for_pixels`].
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when dimensions/DPI are invalid or exceed
    /// [`MAX_RASTER_DIM_PX`] / [`MAX_RASTER_PIXELS`].
    pub fn from_scene_strict(
        scene: &ChartScene,
        requested_width_px: Option<u32>,
        requested_height_px: Option<u32>,
        dpi: Option<u16>,
        default_dpi: u16,
    ) -> Result<Self, RenderError> {
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
        }
        let base_dpi = dpi.unwrap_or(default_dpi);
        if base_dpi == 0 {
            return Err(RenderError::InvalidTarget { message: String::from("raster DPI must be positive") });
        }
        let max_dim_f = f64::from(MAX_RASTER_DIM_PX);
        let check_pair = |w_f: f64, h_f: f64| -> Result<(u32, u32), RenderError> {
            if !w_f.is_finite() || !h_f.is_finite() {
                return Err(RenderError::InvalidTarget { message: format!("scaled raster dimensions at {base_dpi} DPI overflow numeric bounds") });
            }
            if w_f < 1.0 || h_f < 1.0 {
                return Err(RenderError::InvalidTarget {
                    message: format!("scaled raster dimensions ({w_f}x{h_f}) at {base_dpi} DPI are smaller than 1 pixel"),
                });
            }
            if w_f > max_dim_f || h_f > max_dim_f {
                return Err(RenderError::InvalidTarget {
                    message: format!(
                        "uniform raster dimensions {w_f}x{h_f} at {base_dpi} DPI exceed maximum {MAX_RASTER_DIM_PX}x{MAX_RASTER_DIM_PX}"
                    ),
                });
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Ok((w_f as u32, h_f as u32))
        };
        let (width_px, height_px, resolved_dpi) = match (requested_width_px, requested_height_px) {
            (Some(w), Some(h)) => {
                let eff_dpi = dpi.unwrap_or_else(|| Self::effective_dpi_for_pixels(scene, w, h, base_dpi));
                (w, h, eff_dpi)
            }
            (Some(w), None) => {
                if w == 0 {
                    return Err(RenderError::InvalidTarget { message: String::from("raster width, height, and dpi must be positive") });
                }
                let raw_scale = f64::from(w) / scene.width_pt;
                let (cw, ch) = check_pair(f64::from(w), (scene.height_pt * raw_scale).round())?;
                let eff_dpi = dpi.unwrap_or_else(|| Self::dpi_for_scale(raw_scale, base_dpi));
                (cw, ch, eff_dpi)
            }
            (None, Some(h)) => {
                if h == 0 {
                    return Err(RenderError::InvalidTarget { message: String::from("raster width, height, and dpi must be positive") });
                }
                let raw_scale = f64::from(h) / scene.height_pt;
                let (cw, ch) = check_pair((scene.width_pt * raw_scale).round(), f64::from(h))?;
                let eff_dpi = dpi.unwrap_or_else(|| Self::dpi_for_scale(raw_scale, base_dpi));
                (cw, ch, eff_dpi)
            }
            (None, None) => {
                let scale = f64::from(base_dpi) / 72.0;
                let (cw, ch) = check_pair((scene.width_pt * scale).round(), (scene.height_pt * scale).round())?;
                (cw, ch, base_dpi)
            }
        };
        let _ = validate_raster_target_dims(width_px, height_px, resolved_dpi, "raster")?;
        Ok(Self { width_px, height_px, dpi: resolved_dpi })
    }

    /// Resolve uniform pixel dimensions for `scene` at `dpi` without independently clamping axes.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when `dpi == 0`, scene bounds are non-positive or
    /// non-finite, any scaled dimension rounds below `1` pixel, or uniform dimensions exceed
    /// [`MAX_RASTER_DIM_PX`] or [`MAX_RASTER_PIXELS`].
    pub fn from_scene_dpi(scene: &ChartScene, dpi: u16) -> Result<Self, RenderError> {
        Self::from_scene_strict(scene, None, None, Some(dpi), dpi)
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
        let to_eff_dpi = |scale: f64| Self::dpi_for_scale(scale, dpi);

        match (requested_width_px, requested_height_px) {
            (Some(w), Some(h)) => {
                if w == 0 || h == 0 {
                    return Self { width_px: w, height_px: h, dpi };
                }
                let (width_px, height_px) = cap_explicit_pixel_dims(w, h);
                let eff_dpi = Self::effective_dpi_for_pixels(scene, width_px, height_px, dpi);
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
pub(super) fn blend_pixel_slice(px: &mut [u8], src: Rgba8, cov: f64) {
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
    apply_preview_filter_rgba(&mut pixmap.rgba, filter);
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

const fn default_true() -> bool {
    true
}

/// Additional rasterization options for [`render_scene_with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RenderOptions {
    /// When `true`, omit the sheet canvas background fill and initialize the RGBA target with
    /// fully transparent (`alpha = 0`) pixels while preserving all foreground/plot primitives.
    #[serde(default)]
    pub transparent_bg: bool,
    /// When `true` (default for both screen and export, `CB-1784`), downsample raster images using
    /// box-filtered premultiplied mipmaps when drawn at less than `0.5x` source pixel scale and
    /// reuse cached premultiplied level-0 pixmaps across draws.
    #[serde(default = "default_true")]
    pub image_mips: bool,
    /// When `true`, snap small horizontal text (`<= 24 px`) to whole device pixels for crisp
    /// on-screen rendering while preserving whole-pixel pan invariance.
    #[serde(default)]
    pub snap_small_text: bool,
    /// When `true`, composite using `vello_cpu`'s `f32_pipeline` (`RenderMode::OptimizeQuality`)
    /// so translucent overlays over opaque backgrounds produce exact opaque alpha (`255`).
    #[serde(default)]
    pub precise: bool,
    /// When `true`, render at 2× resolution with hard coverage edges and box-downsample in
    /// premultiplied space to eliminate hairline seams between adjacent filled shapes (stacked
    /// bars, histograms, heatmaps, pie wedges). Falls back cleanly to 1× if 2× exceeds budgets.
    #[serde(default)]
    pub supersample: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self { transparent_bg: false, image_mips: true, snap_small_text: false, precise: false, supersample: false }
    }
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
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<RasterImage, RenderError> {
    SceneRenderer::new().render_scene(scene, target, options, typography, fallbacks)
}

pub(super) fn initial_background_fill(scene: &ChartScene) -> Rgba8 {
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
pub(super) fn clamp_u8(val: f64) -> u8 {
    if !val.is_finite() {
        return 0;
    }
    val.round().clamp_or_lo(0.0, 255.0) as u8
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ClipRectPx {
    pub(super) min_x: f64,
    pub(super) min_y: f64,
    pub(super) max_x: f64,
    pub(super) max_y: f64,
}

impl ClipRectPx {
    pub(super) fn empty() -> Self {
        Self { min_x: 0.0, min_y: 0.0, max_x: 0.0, max_y: 0.0 }
    }

    pub(crate) fn from_canvas(width_px: u32, height_px: u32) -> Self {
        Self { min_x: 0.0, min_y: 0.0, max_x: f64::from(width_px), max_y: f64::from(height_px) }
    }

    pub(super) fn intersect(self, other: Self) -> Self {
        let min_x = self.min_x.max(other.min_x);
        let min_y = self.min_y.max(other.min_y);
        let max_x = self.max_x.min(other.max_x);
        let max_y = self.max_y.min(other.max_y);
        if max_x <= min_x || max_y <= min_y { Self::empty() } else { Self { min_x, min_y, max_x, max_y } }
    }

    pub(super) fn is_empty(self) -> bool {
        !self.min_x.is_finite()
            || !self.max_x.is_finite()
            || !self.min_y.is_finite()
            || !self.max_y.is_finite()
            || self.max_x <= self.min_x
            || self.max_y <= self.min_y
    }

    pub(super) fn expand(self, margin: f64) -> Self {
        let m = if margin.is_finite() { margin.max(0.0) } else { 0.0 };
        Self { min_x: self.min_x - m, min_y: self.min_y - m, max_x: self.max_x + m, max_y: self.max_y + m }
    }

    #[inline]
    pub(super) fn intersects(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
    }

    #[inline]
    pub(super) fn contains_rect(self, inner: Self) -> bool {
        inner.min_x >= self.min_x && inner.max_x <= self.max_x && inner.min_y >= self.min_y && inner.max_y <= self.max_y
    }
}

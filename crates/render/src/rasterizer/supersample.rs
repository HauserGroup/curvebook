//! 2× hard-edged supersampling and premultiplied box downsampling for publication raster exports.
//!
//! Shape-by-shape anti-aliasing leaves hairline background seams where two filled polygons share
//! an edge (stacked bars, histograms, heatmaps, pie wedges). Rendering at 2× resolution with a
//! hard coverage threshold (`aliasing_threshold = Some(127)`) and averaging each 2×2 block of
//! premultiplied pixels removes those seams while preserving smooth outer edges.

use vello_cpu::color::PremulRgba8;

use super::vello_backend::unpremultiply_pixel;
use super::{MAX_RASTER_DIM_PX, MAX_RASTER_PIXELS, RenderError};

/// Supersampling factor along each axis (2× width and 2× height = 4 samples per output pixel).
pub(super) const SUPERSAMPLE_FACTOR: u32 = 2;

/// Hard-edge coverage threshold (`>= 127/255`) used for filled areas during supersampled rasterization.
pub(super) const SUPERSAMPLE_ALIASING_THRESHOLD: u8 = 127;

/// Return `Some((ss_w, ss_h))` when `(width_px * 2, height_px * 2)` fits within the global raster
/// dimension and pixel-count budgets, or `None` to fall back cleanly to 1× smooth rendering.
#[must_use]
pub(super) fn supersampled_dims(width_px: u32, height_px: u32) -> Option<(u32, u32)> {
    let ss_w = width_px.checked_mul(SUPERSAMPLE_FACTOR)?;
    let ss_h = height_px.checked_mul(SUPERSAMPLE_FACTOR)?;
    if ss_w > MAX_RASTER_DIM_PX || ss_h > MAX_RASTER_DIM_PX {
        return None;
    }
    let total = u64::from(ss_w).checked_mul(u64::from(ss_h))?;
    (total <= MAX_RASTER_PIXELS).then_some((ss_w, ss_h))
}

/// Average each 2×2 block of premultiplied pixels from a `(2*out_w) × (2*out_h)` buffer into
/// straight-alpha RGBA8 bytes of length `out_w * out_h * 4`.
pub(super) fn downsample_2x_premul_to_rgba(src: &[PremulRgba8], out_w: u32, out_h: u32) -> Result<Vec<u8>, RenderError> {
    let ss_w = (out_w as usize).checked_mul(2).ok_or_else(|| RenderError::InvalidTarget { message: String::from("supersample width overflow") })?;
    let ss_h = (out_h as usize).checked_mul(2).ok_or_else(|| RenderError::InvalidTarget { message: String::from("supersample height overflow") })?;
    let expected_src =
        ss_w.checked_mul(ss_h).ok_or_else(|| RenderError::InvalidTarget { message: String::from("supersample pixel count overflow") })?;
    if src.len() != expected_src {
        return Err(RenderError::BufferSizeMismatch { expected: expected_src, actual: src.len() });
    }
    let out_bytes = (out_w as usize)
        .checked_mul(out_h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| RenderError::InvalidTarget { message: String::from("downsampled RGBA byte length overflow") })?;
    let mut rgba = vec![0u8; out_bytes];
    let dst_row_bytes = (out_w as usize).saturating_mul(4);

    for oy in 0..(out_h as usize) {
        let r0_start = (oy * 2) * ss_w;
        let r1_start = r0_start + ss_w;
        let Some(row0) = src.get(r0_start..r0_start + ss_w) else {
            return Err(RenderError::BufferSizeMismatch { expected: expected_src, actual: src.len() });
        };
        let Some(row1) = src.get(r1_start..r1_start + ss_w) else {
            return Err(RenderError::BufferSizeMismatch { expected: expected_src, actual: src.len() });
        };
        let dst_start = oy * dst_row_bytes;
        let Some(dst_row) = rgba.get_mut(dst_start..dst_start + dst_row_bytes) else {
            return Err(RenderError::BufferSizeMismatch { expected: out_bytes, actual: rgba.len() });
        };
        for ((dst_px, top_pair), bot_pair) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(row0.as_chunks::<2>().0).zip(row1.as_chunks::<2>().0) {
            let [p00, p01] = *top_pair;
            let [p10, p11] = *bot_pair;
            #[allow(clippy::cast_possible_truncation)]
            let avg = PremulRgba8 {
                r: ((u16::from(p00.r) + u16::from(p01.r) + u16::from(p10.r) + u16::from(p11.r) + 2) / 4) as u8,
                g: ((u16::from(p00.g) + u16::from(p01.g) + u16::from(p10.g) + u16::from(p11.g) + 2) / 4) as u8,
                b: ((u16::from(p00.b) + u16::from(p01.b) + u16::from(p10.b) + u16::from(p11.b) + 2) / 4) as u8,
                a: ((u16::from(p00.a) + u16::from(p01.a) + u16::from(p10.a) + u16::from(p11.a) + 2) / 4) as u8,
            };
            *dst_px = unpremultiply_pixel(avg);
        }
    }

    Ok(rgba)
}

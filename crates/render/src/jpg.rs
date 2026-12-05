//! Baseline JPEG encoder with JFIF DPI metadata and grayscale raster conversion (`R10.33`).

use curvebook_math::SafeClamp;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::rasterizer::{RasterImage, RenderError};

/// Default publication JPEG quality (`1..=100`).
pub const DEFAULT_JPEG_QUALITY: u8 = 92;

/// Convert a single sRGB `(r, g, b)` pixel to ITU-R BT.709 luminance (`0..=255`).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
#[must_use]
pub fn srgb_to_luma_u8(r: u8, g: u8, b: u8) -> u8 {
    let y = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
    y.round().clamp_or_lo(0.0, 255.0) as u8
}

/// Convert `image` pixels in-place to ITU-R BT.709 grayscale (`R = G = B = Y`), preserving alpha.
pub fn convert_raster_to_grayscale(image: &mut RasterImage) {
    let (pixels, _) = image.rgba.as_chunks_mut::<4>();
    for [r, g, b, _a] in pixels {
        let y = srgb_to_luma_u8(*r, *g, *b);
        *r = y;
        *g = y;
        *b = y;
    }
}

/// Encode a [`RasterImage`] into a baseline JPEG byte buffer (compositing alpha onto white)
/// with JFIF DPI metadata. When `grayscale` is `true`, emits single-channel 8-bit grayscale (`L8`).
///
/// # Errors
/// Returns [`RenderError`] on invalid target dimensions/DPI, pixel buffer mismatch, or JPEG
/// encoding failure.
pub fn encode_jpeg(image: &RasterImage, quality: u8, grayscale: bool) -> Result<Vec<u8>, RenderError> {
    let rgba = image.validated_rgba("JPEG")?;
    let q = quality.clamp_or_lo(1, 100);
    let mut out = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut out, q);
    let (pixels, _) = rgba.as_chunks::<4>();

    if grayscale {
        let mut luma = Vec::with_capacity((image.width_px as usize).saturating_mul(image.height_px as usize));
        for &[r, g, b, a] in pixels {
            let (cr, cg, cb) = composite_over_white(r, g, b, a);
            luma.push(srgb_to_luma_u8(cr, cg, cb));
        }
        encoder
            .write_image(&luma, image.width_px, image.height_px, ExtendedColorType::L8)
            .map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
    } else {
        let mut rgb = Vec::with_capacity((image.width_px as usize).saturating_mul(image.height_px as usize).saturating_mul(3));
        for &[r, g, b, a] in pixels {
            let (cr, cg, cb) = composite_over_white(r, g, b, a);
            rgb.push(cr);
            rgb.push(cg);
            rgb.push(cb);
        }
        encoder
            .write_image(&rgb, image.width_px, image.height_px, ExtendedColorType::Rgb8)
            .map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
    }

    patch_jfif_dpi(&mut out, image.dpi);
    Ok(out)
}

#[allow(clippy::cast_possible_truncation)]
fn composite_over_white(r: u8, g: u8, b: u8, a: u8) -> (u8, u8, u8) {
    if a == 255 {
        return (r, g, b);
    }
    let alpha = u16::from(a);
    let inv = 255_u16.saturating_sub(alpha);
    let blend = |c: u8| -> u8 { ((u16::from(c) * alpha + 255 * inv + 127) / 255) as u8 };
    (blend(r), blend(g), blend(b))
}

/// Patch the JFIF APP0 header (`FF E0 .. "JFIF\0"`) with DPI density (`units = 1`, dots per inch)
/// when present immediately after the SOI (`FF D8`) marker.
fn patch_jfif_dpi(jpeg: &mut [u8], dpi: u16) {
    if jpeg.len() >= 18 && jpeg.get(0..4) == Some(&[0xFF, 0xD8, 0xFF, 0xE0][..]) && jpeg.get(6..11) == Some(b"JFIF\0") {
        let dpi_be = dpi.max(1).to_be_bytes();
        if let Some(slot) = jpeg.get_mut(13..18) {
            slot.copy_from_slice(&[1, dpi_be[0], dpi_be[1], dpi_be[0], dpi_be[1]]);
        }
    }
}

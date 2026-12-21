//! Baseline RGB/RGBA PNG encoder with `sRGB` rendering intent, adaptive row filtering, and
//! physical DPI `pHYs` chunk metadata.

use std::io::Write;

use curvebook_math::SafeClamp;
use png::{BitDepth, ColorType, Encoder, Filter, PixelDimensions, SrgbRenderingIntent, Unit};

use crate::rasterizer::{RasterImage, RenderError};

/// Encode a [`RasterImage`] into an sRGB PNG byte buffer including `sRGB` (`Perceptual`) and DPI
/// (`pHYs`) metadata. Drops the alpha channel to 3-channel RGB when every pixel is opaque, and
/// preserves 4-channel RGBA when any pixel has transparency.
///
/// # Errors
/// Returns [`RenderError`] on invalid target dimensions/DPI, pixel buffer mismatch, or PNG
/// compression failure.
pub fn encode_png(image: &RasterImage) -> Result<Vec<u8>, RenderError> {
    let rgba = image.validated_rgba("PNG")?;
    let ppm = encode_pixels_per_meter(image.dpi);
    let all_opaque = rgba.as_chunks::<4>().0.iter().all(|&[_, _, _, a]| a == u8::MAX);
    let row_rgba_bytes = (image.width_px as usize) * 4;

    let mut out = Vec::new();
    {
        let mut encoder = Encoder::new(&mut out, image.width_px, image.height_px);
        encoder.set_color(if all_opaque { ColorType::Rgb } else { ColorType::Rgba });
        encoder.set_depth(BitDepth::Eight);
        encoder.set_source_srgb(SrgbRenderingIntent::Perceptual);
        encoder.set_filter(Filter::Adaptive);
        encoder.set_pixel_dims(Some(PixelDimensions { xppu: ppm, yppu: ppm, unit: Unit::Meter }));

        let mut writer = encoder.write_header().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
        {
            let mut stream = writer.stream_writer().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
            if all_opaque {
                let mut rgb_row = Vec::with_capacity((image.width_px as usize) * 3);
                for row in rgba.chunks_exact(row_rgba_bytes) {
                    rgb_row.clear();
                    for &[r, g, b, _] in row.as_chunks::<4>().0 {
                        rgb_row.extend_from_slice(&[r, g, b]);
                    }
                    stream.write_all(&rgb_row).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                }
            } else {
                for row in rgba.chunks_exact(row_rgba_bytes) {
                    stream.write_all(row).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                }
            }
            stream.finish().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
        }
        writer.finish().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
    }
    Ok(out)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn encode_pixels_per_meter(dpi: u16) -> u32 {
    (f64::from(dpi) / 0.0254).round().clamp_or_lo(1.0, f64::from(u32::MAX)) as u32
}

//! Baseline Grayscale/GrayscaleAlpha/RGB/RGBA PNG encoder with `sRGB` rendering intent, adaptive
//! row filtering, and physical DPI `pHYs` chunk metadata.

use std::io::Write;

use curvebook_math::SafeClamp;
use png::{BitDepth, ColorType, Encoder, Filter, PixelDimensions, SrgbRenderingIntent, Unit};

use crate::rasterizer::{RasterImage, RenderError};

#[derive(Clone, Copy)]
enum PngPixelLayout {
    Grayscale,
    GrayscaleAlpha,
    Rgb,
    Rgba,
}

impl PngPixelLayout {
    fn from_rgba(rgba: &[u8]) -> Self {
        let mut all_opaque = true;
        let mut all_gray = true;
        for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
            if a != u8::MAX {
                all_opaque = false;
            }
            if r != g || g != b {
                all_gray = false;
            }
            if !all_opaque && !all_gray {
                break;
            }
        }
        match (all_opaque, all_gray) {
            (true, true) => Self::Grayscale,
            (false, true) => Self::GrayscaleAlpha,
            (true, false) => Self::Rgb,
            (false, false) => Self::Rgba,
        }
    }

    const fn color_type(self) -> ColorType {
        match self {
            Self::Grayscale => ColorType::Grayscale,
            Self::GrayscaleAlpha => ColorType::GrayscaleAlpha,
            Self::Rgb => ColorType::Rgb,
            Self::Rgba => ColorType::Rgba,
        }
    }
}

/// Encode a [`RasterImage`] into an sRGB PNG byte buffer including `sRGB` (`Perceptual`) and DPI
/// (`pHYs`) metadata. Automatically selects the narrowest lossless PNG color type for the pixel
/// buffer: `Grayscale` (1 Bpp) for opaque monochrome, `GrayscaleAlpha` (2 Bpp) for translucent
/// monochrome, `Rgb` (3 Bpp) for opaque color, and `Rgba` (4 Bpp) for translucent color.
///
/// # Errors
/// Returns [`RenderError`] on invalid target dimensions/DPI, pixel buffer mismatch, or PNG
/// compression failure.
pub fn encode_png(image: &RasterImage) -> Result<Vec<u8>, RenderError> {
    let rgba = image.validated_rgba("PNG")?;
    let ppm = encode_pixels_per_meter(image.dpi);
    let layout = PngPixelLayout::from_rgba(rgba);
    let row_rgba_bytes = (image.width_px as usize) * 4;

    let mut out = Vec::new();
    {
        let mut encoder = Encoder::new(&mut out, image.width_px, image.height_px);
        encoder.set_color(layout.color_type());
        encoder.set_depth(BitDepth::Eight);
        encoder.set_source_srgb(SrgbRenderingIntent::Perceptual);
        encoder.set_filter(Filter::Adaptive);
        encoder.set_pixel_dims(Some(PixelDimensions { xppu: ppm, yppu: ppm, unit: Unit::Meter }));

        let mut writer = encoder.write_header().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
        {
            let mut stream = writer.stream_writer().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
            match layout {
                PngPixelLayout::Grayscale => {
                    let mut gray_row = Vec::with_capacity(image.width_px as usize);
                    for row in rgba.chunks_exact(row_rgba_bytes) {
                        gray_row.clear();
                        for &[r, _, _, _] in row.as_chunks::<4>().0 {
                            gray_row.push(r);
                        }
                        stream.write_all(&gray_row).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                    }
                }
                PngPixelLayout::GrayscaleAlpha => {
                    let mut ga_row = Vec::with_capacity((image.width_px as usize) * 2);
                    for row in rgba.chunks_exact(row_rgba_bytes) {
                        ga_row.clear();
                        for &[r, _, _, a] in row.as_chunks::<4>().0 {
                            ga_row.extend_from_slice(&[r, a]);
                        }
                        stream.write_all(&ga_row).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                    }
                }
                PngPixelLayout::Rgb => {
                    let mut rgb_row = Vec::with_capacity((image.width_px as usize) * 3);
                    for row in rgba.chunks_exact(row_rgba_bytes) {
                        rgb_row.clear();
                        for &[r, g, b, _] in row.as_chunks::<4>().0 {
                            rgb_row.extend_from_slice(&[r, g, b]);
                        }
                        stream.write_all(&rgb_row).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                    }
                }
                PngPixelLayout::Rgba => {
                    for row in rgba.chunks_exact(row_rgba_bytes) {
                        stream.write_all(row).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                    }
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

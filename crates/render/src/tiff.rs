//! Publication RGB/RGBA baseline TIFF 6.0 encoder supporting ~8 KiB multi-strip uncompressed,
//! Deflate, and LZW payloads.

use std::borrow::Cow;
use std::io::Write;

use curvebook_math::SafeClamp;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use weezl::BitOrder;
use weezl::encode::Encoder as LzwEncoder;

use crate::rasterizer::{RasterImage, RenderError};

/// Target uncompressed strip size recommended by the TIFF 6.0 specification (8 KiB).
const STRIP_TARGET_BYTES: usize = 8 * 1024;

/// Supported TIFF strip compression modes for journal artwork export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TiffCompression {
    None,
    #[default]
    Deflate,
    Lzw,
}

/// Encode a [`RasterImage`] into a little-endian baseline TIFF 6.0 buffer with ~8 KiB strips and
/// DPI resolution tags. Drops the alpha channel and `ExtraSamples` tag when every pixel is opaque,
/// and preserves 4-channel unassociated RGBA when any pixel has transparency.
///
/// # Errors
/// Returns [`RenderError`] on invalid target geometry, buffer length mismatch, or compression failure.
pub fn encode_tiff(image: &RasterImage, compression: TiffCompression) -> Result<Vec<u8>, RenderError> {
    let rgba = image.validated_rgba("TIFF")?;
    let all_opaque = rgba.as_chunks::<4>().0.iter().all(|&[_, _, _, a]| a == u8::MAX);
    let samples_per_pixel: u16 = if all_opaque { 3 } else { 4 };
    let pixels: Cow<'_, [u8]> = if all_opaque {
        let mut rgb = Vec::with_capacity(rgba.as_chunks::<4>().0.len().saturating_mul(3));
        for &[r, g, b, _] in rgba.as_chunks::<4>().0 {
            rgb.extend_from_slice(&[r, g, b]);
        }
        Cow::Owned(rgb)
    } else {
        Cow::Borrowed(rgba)
    };

    let row_bytes = (image.width_px as usize) * usize::from(samples_per_pixel);
    let height = image.height_px as usize;
    let rows_per_strip = (STRIP_TARGET_BYTES / row_bytes).clamp_or_lo(1, height);
    let strip_raw_bytes = rows_per_strip.saturating_mul(row_bytes);

    let compression_tag = match compression {
        TiffCompression::None => 1u16,
        TiffCompression::Deflate => 8u16,
        TiffCompression::Lzw => 5u16,
    };

    let mut strips_buf = Vec::with_capacity(pixels.len() / 2);
    let mut strip_rel_offsets = Vec::new();
    let mut strip_byte_counts = Vec::new();
    for strip in pixels.chunks(strip_raw_bytes) {
        let start = strips_buf.len();
        match compression {
            TiffCompression::None => strips_buf.extend_from_slice(strip),
            TiffCompression::Deflate => {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(strip).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                let bytes = encoder.finish().map_err(|err| RenderError::EncodingFailed { message: err.to_string() })?;
                strips_buf.extend_from_slice(&bytes);
            }
            TiffCompression::Lzw => strips_buf.extend_from_slice(&encode_tiff_lzw(strip)?),
        }
        let encoded_len = strips_buf.len().saturating_sub(start);
        let encoded_u32 = u32::try_from(encoded_len)
            .map_err(|_| RenderError::EncodingFailed { message: String::from("TIFF strip exceeds 4 GiB baseline container limit") })?;
        strip_rel_offsets.push(start);
        strip_byte_counts.push(encoded_u32);
        // Align each strip to a 16-bit word boundary per TIFF 6.0.
        if strips_buf.len() % 2 == 1 {
            strips_buf.push(0);
        }
    }

    let strip_count = u32::try_from(strip_rel_offsets.len())
        .map_err(|_| RenderError::EncodingFailed { message: String::from("TIFF strip count exceeds 4 GiB baseline container limit") })?;
    let multi_strip = strip_count > 1;

    // Layout: 8-byte header | IFD (12 tags RGB or 13 tags RGBA) | out-of-line tag values | strips
    let ifd_offset = 8usize;
    let tag_count: u16 = if all_opaque { 12 } else { 13 };
    let ifd_len = 2 + usize::from(tag_count) * 12 + 4;
    let extra_start = ifd_offset + ifd_len;

    let bps_len = usize::from(samples_per_pixel) * 2; // 6 bytes (RGB) or 8 bytes (RGBA)
    let bps_offset = extra_start;
    let mut cursor = bps_offset + bps_len;
    let strip_offsets_table_pos = cursor;
    if multi_strip {
        cursor = cursor
            .checked_add(strip_rel_offsets.len().saturating_mul(4))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("TIFF directory exceeds 4 GiB baseline container limit") })?;
    }
    let strip_counts_table_pos = cursor;
    if multi_strip {
        cursor = cursor
            .checked_add(strip_byte_counts.len().saturating_mul(4))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("TIFF directory exceeds 4 GiB baseline container limit") })?;
    }
    let xres_offset = cursor;
    let yres_offset = xres_offset + 8;
    let strips_start = yres_offset + 8;

    let total_len = strips_start
        .checked_add(strips_buf.len())
        .filter(|&n| u32::try_from(n).is_ok())
        .ok_or_else(|| RenderError::EncodingFailed { message: String::from("TIFF total file size exceeds 4 GiB baseline container limit") })?;

    let mut out = Vec::with_capacity(total_len);
    // Little-endian TIFF header + IFD offset
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&(ifd_offset as u32).to_le_bytes());

    // IFD sorted strictly ascending by tag number
    out.extend_from_slice(&tag_count.to_le_bytes());
    write_ifd_long(&mut out, 256, 4, 1, image.width_px); // ImageWidth
    write_ifd_long(&mut out, 257, 4, 1, image.height_px); // ImageLength
    write_ifd_long(&mut out, 258, 3, u32::from(samples_per_pixel), bps_offset as u32); // BitsPerSample
    write_ifd_short(&mut out, 259, compression_tag); // Compression
    write_ifd_short(&mut out, 262, 2); // PhotometricInterpretation = RGB
    let strip_offsets_field_val = if multi_strip { strip_offsets_table_pos as u32 } else { strips_start as u32 };
    write_ifd_long(&mut out, 273, 4, strip_count, strip_offsets_field_val); // StripOffsets
    write_ifd_short(&mut out, 277, samples_per_pixel); // SamplesPerPixel
    write_ifd_long(&mut out, 278, 4, 1, rows_per_strip as u32); // RowsPerStrip
    let strip_counts_field_val = if multi_strip { strip_counts_table_pos as u32 } else { strip_byte_counts.first().copied().unwrap_or(0) };
    write_ifd_long(&mut out, 279, 4, strip_count, strip_counts_field_val); // StripByteCounts
    write_ifd_long(&mut out, 282, 5, 1, xres_offset as u32); // XResolution
    write_ifd_long(&mut out, 283, 5, 1, yres_offset as u32); // YResolution
    write_ifd_short(&mut out, 296, 2); // ResolutionUnit = Inch
    if !all_opaque {
        write_ifd_short(&mut out, 338, 2); // ExtraSamples = Unassociated alpha
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // Next IFD offset

    // Out-of-line tag values in exact offset order
    for _ in 0..samples_per_pixel {
        out.extend_from_slice(&8u16.to_le_bytes());
    }
    if multi_strip {
        for rel in &strip_rel_offsets {
            out.extend_from_slice(&((strips_start + rel) as u32).to_le_bytes());
        }
        for &cnt in &strip_byte_counts {
            out.extend_from_slice(&cnt.to_le_bytes());
        }
    }
    // XResolution & YResolution rationals (dpi / 1)
    out.extend_from_slice(&u32::from(image.dpi).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&u32::from(image.dpi).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());

    out.extend_from_slice(&strips_buf);
    Ok(out)
}

fn write_ifd_short(out: &mut Vec<u8>, tag: u16, value: u16) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes()); // SHORT
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&value.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
}

fn write_ifd_long(out: &mut Vec<u8>, tag: u16, ty: u16, count: u32, value: u32) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&ty.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value.to_le_bytes());
}

/// TIFF 6.0 MSB-first variable-bit-width (9..=12 bit) LZW compressor with TIFF early-change
/// bit-width transitions.
fn encode_tiff_lzw(raw: &[u8]) -> Result<Vec<u8>, RenderError> {
    LzwEncoder::with_tiff_size_switch(BitOrder::Msb, 8).encode(raw).map_err(|err| RenderError::EncodingFailed { message: err.to_string() })
}

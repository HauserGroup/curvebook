//! Pure checked-index pre-decode header validation for embedded PNG, JPEG, and TIFF raster images.
//!
//! Runs before invoking downstream raster decoders (`image` / `png` / `zune-jpeg` / `tiff`) to
//! reject hostile headers that bypass or outrun decoder allocation limits:
//! - **TIFF**: Classic TIFF (version 42) and BigTIFF (version 43), little- and big-endian,
//!   rejecting JPEG strip compression (`6`/`7`), unknown compressions, and duplicate `Compression`
//!   (tag `259`) entries in IFD0.
//! - **JPEG**: Marker pre-scan detecting progressive frames (`SOF2`/`SOF6`/`SOF10`/`SOF14`) and
//!   4-component CMYK/YCCK frames, accounting for held `i16` DCT coefficient planes and CMYK
//!   conversion scratch before `zune-jpeg` allocates.
//! - **PNG**: `IHDR` + chunk header pre-scan validating dimensions/pixel budget and rejecting
//!   oversized compressed metadata chunks (`iCCP`, `zTXt`, `iTXt`) before `png::Decoder::read_info`
//!   inflates them.

use std::fmt;

use crate::image::{ImageMimeKind, MAX_IMAGE_DIM_PX, MAX_IMAGE_PIXELS};

/// Maximum compressed payload size (`4 MiB`) permitted for PNG `iCCP`, `zTXt`, or `iTXt` chunks
/// (both individually and cumulatively) before handing bytes to the PNG decoder.
pub const MAX_PNG_METADATA_CHUNK_BYTES: u32 = 4 * 1024 * 1024;

/// TIFF IFD0 `Compression` (tag `259`) values permitted for bounded decoding:
/// uncompressed (`1`), CCITT Group 4 (`4`), LZW (`5`), Deflate (`8` and legacy `32946`), and
/// PackBits (`32773`). JPEG-in-TIFF (`6`, `7`) and unknown codecs are rejected.
pub const TIFF_ALLOWED_COMPRESSIONS: [u16; 6] = [1, 4, 5, 8, 32_946, 32_773];

/// Maximum number of TIFF IFD0 directory entries scanned during header pre-validation.
const MAX_TIFF_IFD_ENTRIES: usize = 4096;

/// Band size (in pixels) used when estimating peak working memory during CMYK-to-RGBA8 conversion.
const CMYK_CONVERSION_BAND_PIXELS: u64 = 16_384;

/// Structured failure returned by [`validate_encoded_image_headers`] when an image header is
/// malformed, uses an unsupported codec, or exceeds dimension/memory budgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageProbeError {
    /// Container header or marker structure is truncated, corrupted, or syntactically invalid.
    MalformedHeader {
        /// Container media type being probed.
        media_type: ImageMimeKind,
        /// Concise static description of the structural violation.
        reason: &'static str,
    },
    /// TIFF IFD0 specifies a `Compression` tag outside [`TIFF_ALLOWED_COMPRESSIONS`] (e.g. JPEG `6`/`7`).
    UnsupportedTiffCompression {
        /// Raw TIFF `Compression` (tag `259`) code found in IFD0.
        compression: u16,
    },
    /// TIFF IFD0 contains more than one `Compression` (tag `259`) directory entry.
    DuplicateTiffCompressionTag,
    /// Image width or height is zero or exceeds `max_dim`.
    DimensionsOutOfRange {
        /// Container media type being probed.
        media_type: ImageMimeKind,
        /// Declared width in pixels.
        width: u32,
        /// Declared height in pixels.
        height: u32,
        /// Maximum allowed side length in pixels.
        max_dim: u32,
    },
    /// Total pixel count `width * height` exceeds `limit`.
    PixelCountExceeded {
        /// Container media type being probed.
        media_type: ImageMimeKind,
        /// Declared width in pixels.
        width: u32,
        /// Declared height in pixels.
        height: u32,
        /// Computed pixel count (`width * height`).
        pixels: u64,
        /// Maximum allowed pixel count.
        limit: u64,
    },
    /// Estimated peak decode/working-RAM footprint exceeds `limit_bytes`.
    DecodedBudgetExceeded {
        /// Container media type being probed.
        media_type: ImageMimeKind,
        /// Declared width in pixels.
        width: u32,
        /// Declared height in pixels.
        height: u32,
        /// Conservative working-memory estimate in bytes.
        estimated_bytes: u64,
        /// Caller's maximum decoded byte budget.
        limit_bytes: u64,
    },
    /// PNG `iCCP`, `zTXt`, or `iTXt` chunk exceeds [`MAX_PNG_METADATA_CHUNK_BYTES`].
    OversizedPngMetadataChunk {
        /// Four-byte ASCII chunk type (e.g. `*b"iCCP"`).
        chunk_type: [u8; 4],
        /// Declared (or cumulative) compressed byte length.
        declared_bytes: u64,
        /// Maximum permitted compressed byte length.
        limit_bytes: u32,
    },
}

impl fmt::Display for ImageProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedHeader { media_type, reason } => {
                write!(f, "malformed {} header: {reason}", media_type.mime_type())
            }
            Self::UnsupportedTiffCompression { compression } => {
                write!(f, "image/tiff uses unsupported or unbounded compression code {compression}")
            }
            Self::DuplicateTiffCompressionTag => f.write_str("image/tiff IFD0 contains duplicate Compression (tag 259) entries"),
            Self::DimensionsOutOfRange { media_type, width, height, max_dim } => {
                write!(f, "{} dimensions {width}x{height} out of supported range 1..={max_dim}", media_type.mime_type())
            }
            Self::PixelCountExceeded { media_type, width, height, pixels, limit } => {
                write!(f, "{} pixel count {pixels} ({width}x{height}) exceeds limit {limit}", media_type.mime_type())
            }
            Self::DecodedBudgetExceeded { media_type, width, height, estimated_bytes, limit_bytes } => {
                write!(
                    f,
                    "{} estimated decode size {estimated_bytes} bytes ({width}x{height}) exceeds limit {limit_bytes} bytes",
                    media_type.mime_type()
                )
            }
            Self::OversizedPngMetadataChunk { chunk_type, declared_bytes, limit_bytes } => {
                let tag = String::from_utf8_lossy(chunk_type);
                write!(f, "image/png `{tag}` metadata chunk size {declared_bytes} bytes exceeds limit {limit_bytes} bytes")
            }
        }
    }
}

impl std::error::Error for ImageProbeError {}

/// Validate encoded PNG, JPEG, or TIFF header structure, codec allowlist, dimensions, and peak
/// working-RAM budget strictly from checked byte slices without invoking a raster decoder.
pub fn validate_encoded_image_headers(bytes: &[u8], media_type: ImageMimeKind, max_decoded_bytes: u64) -> Result<(), ImageProbeError> {
    match media_type {
        ImageMimeKind::Png => probe_png(bytes, max_decoded_bytes),
        ImageMimeKind::Jpeg => probe_jpeg(bytes, max_decoded_bytes),
        ImageMimeKind::Tiff => probe_tiff(bytes, max_decoded_bytes),
    }
}

fn check_dimensions(media_type: ImageMimeKind, width: u32, height: u32) -> Result<u64, ImageProbeError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIM_PX || height > MAX_IMAGE_DIM_PX {
        return Err(ImageProbeError::DimensionsOutOfRange { media_type, width, height, max_dim: MAX_IMAGE_DIM_PX });
    }
    let pixels = u64::from(width).checked_mul(u64::from(height)).ok_or(ImageProbeError::PixelCountExceeded {
        media_type,
        width,
        height,
        pixels: u64::MAX,
        limit: MAX_IMAGE_PIXELS,
    })?;
    if pixels > MAX_IMAGE_PIXELS {
        return Err(ImageProbeError::PixelCountExceeded { media_type, width, height, pixels, limit: MAX_IMAGE_PIXELS });
    }
    Ok(pixels)
}

fn read_u16_endian(bytes: &[u8], offset: usize, little_endian: bool) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let arr: [u8; 2] = bytes.get(offset..end)?.try_into().ok()?;
    Some(if little_endian { u16::from_le_bytes(arr) } else { u16::from_be_bytes(arr) })
}

fn read_u32_endian(bytes: &[u8], offset: usize, little_endian: bool) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let arr: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(if little_endian { u32::from_le_bytes(arr) } else { u32::from_be_bytes(arr) })
}

fn read_u64_endian(bytes: &[u8], offset: usize, little_endian: bool) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let arr: [u8; 8] = bytes.get(offset..end)?.try_into().ok()?;
    Some(if little_endian { u64::from_le_bytes(arr) } else { u64::from_be_bytes(arr) })
}

fn read_tiff_inline_scalar(value_bytes: &[u8], field_type: u16, count: u64, little_endian: bool) -> Option<u64> {
    if count != 1 {
        return None;
    }
    match field_type {
        // SHORT (2 bytes, left-justified in the inline value field).
        3 => read_u16_endian(value_bytes, 0, little_endian).map(u64::from),
        // LONG (4 bytes, left-justified in the inline value field).
        4 => read_u32_endian(value_bytes, 0, little_endian).map(u64::from),
        // LONG8 (8 bytes, BigTIFF only).
        16 if value_bytes.len() >= 8 => read_u64_endian(value_bytes, 0, little_endian),
        _ => None,
    }
}

fn probe_tiff(bytes: &[u8], max_decoded_bytes: u64) -> Result<(), ImageProbeError> {
    let malformed = |reason: &'static str| ImageProbeError::MalformedHeader { media_type: ImageMimeKind::Tiff, reason };
    let byte_order = bytes.get(0..2).ok_or_else(|| malformed("truncated TIFF header"))?;
    let little_endian = match byte_order {
        b"II" => true,
        b"MM" => false,
        _ => return Err(malformed("invalid TIFF byte-order mark")),
    };
    let version = read_u16_endian(bytes, 2, little_endian).ok_or_else(|| malformed("truncated TIFF version"))?;
    let (ifd_offset, is_bigtiff) = match version {
        42 => {
            let off = read_u32_endian(bytes, 4, little_endian).ok_or_else(|| malformed("truncated Classic TIFF IFD0 offset"))?;
            (u64::from(off), false)
        }
        43 => {
            let offset_size = read_u16_endian(bytes, 4, little_endian).ok_or_else(|| malformed("truncated BigTIFF header"))?;
            let reserved = read_u16_endian(bytes, 6, little_endian).ok_or_else(|| malformed("truncated BigTIFF header"))?;
            if offset_size != 8 || reserved != 0 {
                return Err(malformed("invalid BigTIFF offset size or reserved field"));
            }
            let off = read_u64_endian(bytes, 8, little_endian).ok_or_else(|| malformed("truncated BigTIFF IFD0 offset"))?;
            (off, true)
        }
        _ => return Err(malformed("unsupported TIFF magic version")),
    };
    if ifd_offset == 0 {
        return Err(malformed("missing TIFF IFD0 offset"));
    }
    let ifd_start = usize::try_from(ifd_offset).map_err(|_| malformed("TIFF IFD0 offset out of range"))?;
    let (entry_count, entries_start, entry_size) = if is_bigtiff {
        let count_u64 = read_u64_endian(bytes, ifd_start, little_endian).ok_or_else(|| malformed("truncated BigTIFF IFD0 entry count"))?;
        let count = usize::try_from(count_u64).map_err(|_| malformed("BigTIFF IFD0 entry count exceeds bounds"))?;
        let start = ifd_start.checked_add(8).ok_or_else(|| malformed("BigTIFF IFD0 offset overflow"))?;
        (count, start, 20usize)
    } else {
        let count_u16 = read_u16_endian(bytes, ifd_start, little_endian).ok_or_else(|| malformed("truncated TIFF IFD0 entry count"))?;
        let start = ifd_start.checked_add(2).ok_or_else(|| malformed("TIFF IFD0 offset overflow"))?;
        (usize::from(count_u16), start, 12usize)
    };
    if entry_count > MAX_TIFF_IFD_ENTRIES {
        return Err(malformed("TIFF IFD0 entry count exceeds safety cap"));
    }
    let table_bytes = entry_count.checked_mul(entry_size).ok_or_else(|| malformed("TIFF IFD0 table length overflow"))?;
    let table_end = entries_start.checked_add(table_bytes).ok_or_else(|| malformed("TIFF IFD0 table end overflow"))?;
    if table_end > bytes.len() {
        return Err(malformed("truncated TIFF IFD0 directory table"));
    }

    let mut compression: Option<u16> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    for idx in 0..entry_count {
        let base = entries_start + idx * entry_size;
        let tag = read_u16_endian(bytes, base, little_endian).ok_or_else(|| malformed("truncated TIFF IFD0 tag"))?;
        let field_type = read_u16_endian(bytes, base + 2, little_endian).ok_or_else(|| malformed("truncated TIFF IFD0 field type"))?;
        let (count, val_slice) = if is_bigtiff {
            let c = read_u64_endian(bytes, base + 4, little_endian).ok_or_else(|| malformed("truncated BigTIFF IFD0 count"))?;
            let v = bytes.get(base + 12..base + 20).ok_or_else(|| malformed("truncated BigTIFF IFD0 value"))?;
            (c, v)
        } else {
            let c = u64::from(read_u32_endian(bytes, base + 4, little_endian).ok_or_else(|| malformed("truncated TIFF IFD0 count"))?);
            let v = bytes.get(base + 8..base + 12).ok_or_else(|| malformed("truncated TIFF IFD0 value"))?;
            (c, v)
        };
        match tag {
            // Tag 259: Compression
            259 => {
                if compression.is_some() {
                    return Err(ImageProbeError::DuplicateTiffCompressionTag);
                }
                let raw = read_tiff_inline_scalar(val_slice, field_type, count, little_endian)
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or_else(|| malformed("invalid TIFF Compression tag encoding"))?;
                compression = Some(raw);
            }
            // Tag 256: ImageWidth
            256 => {
                if let Some(w) = read_tiff_inline_scalar(val_slice, field_type, count, little_endian).and_then(|v| u32::try_from(v).ok()) {
                    width = Some(w);
                }
            }
            // Tag 257: ImageLength
            257 => {
                if let Some(h) = read_tiff_inline_scalar(val_slice, field_type, count, little_endian).and_then(|v| u32::try_from(v).ok()) {
                    height = Some(h);
                }
            }
            _ => {}
        }
    }

    let comp = compression.unwrap_or(1);
    if !TIFF_ALLOWED_COMPRESSIONS.contains(&comp) {
        return Err(ImageProbeError::UnsupportedTiffCompression { compression: comp });
    }
    if let (Some(w), Some(h)) = (width, height) {
        let pixels = check_dimensions(ImageMimeKind::Tiff, w, h)?;
        let rgba_bytes = pixels.saturating_mul(4);
        if rgba_bytes > max_decoded_bytes {
            return Err(ImageProbeError::DecodedBudgetExceeded {
                media_type: ImageMimeKind::Tiff,
                width: w,
                height: h,
                estimated_bytes: rgba_bytes,
                limit_bytes: max_decoded_bytes,
            });
        }
    }
    Ok(())
}

fn jpeg_progressive_dct_bytes(sof: &[u8], width: u32, height: u32, components: usize) -> Option<u64> {
    let comp_end = 6usize.checked_add(components.checked_mul(3)?)?;
    let comp_bytes = sof.get(6..comp_end)?;
    let mut h_max = 1u64;
    let mut v_max = 1u64;
    let mut factors = Vec::with_capacity(components);
    let (chunks, _) = comp_bytes.as_chunks::<3>();
    for &[_id, sampling, _qt] in chunks {
        let h = u64::from(sampling >> 4);
        let v = u64::from(sampling & 0x0F);
        if h == 0 || v == 0 || h > 4 || v > 4 {
            return None;
        }
        h_max = h_max.max(h);
        v_max = v_max.max(v);
        factors.push((h, v));
    }
    let mcu_w = u64::from(width).div_ceil(8 * h_max);
    let mcu_h = u64::from(height).div_ceil(8 * v_max);
    let mcus = mcu_w.checked_mul(mcu_h)?;
    // Each 8x8 block holds 64 `i16` coefficients (128 bytes) held across scans by zune-jpeg.
    let mut total = 0u64;
    for (h, v) in factors {
        let blocks = h.checked_mul(v)?.checked_mul(mcus)?;
        let bytes = blocks.checked_mul(128)?;
        total = total.checked_add(bytes)?;
    }
    Some(total)
}

fn probe_jpeg(bytes: &[u8], max_decoded_bytes: u64) -> Result<(), ImageProbeError> {
    let malformed = |reason: &'static str| ImageProbeError::MalformedHeader { media_type: ImageMimeKind::Jpeg, reason };
    if bytes.get(0..2) != Some(&[0xFF, 0xD8]) {
        return Err(malformed("missing JPEG SOI marker"));
    }

    let mut pos = 2usize;
    let mut saw_sof = false;
    while pos < bytes.len() {
        if bytes.get(pos) != Some(&0xFF) {
            return Err(malformed("expected JPEG 0xFF marker prefix"));
        }
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else {
            return Err(malformed("truncated JPEG marker byte"));
        };
        pos += 1;

        match marker {
            // Stuffed byte outside entropy-coded scan data is malformed.
            0x00 => return Err(malformed("unexpected 0xFF00 stuffed byte in JPEG header")),
            // Standalone markers without length field: SOI, TEM, RST0..RST7.
            0xD8 | 0x01 | 0xD0..=0xD7 => continue,
            // EOI / SOS: frame headers precede the first scan.
            0xD9 | 0xDA => break,
            _ => {}
        }

        let seg_len = usize::from(read_u16_endian(bytes, pos, false).ok_or_else(|| malformed("truncated JPEG segment length"))?);
        if seg_len < 2 {
            return Err(malformed("JPEG segment length smaller than 2 bytes"));
        }
        let seg_end = pos.checked_add(seg_len).ok_or_else(|| malformed("JPEG segment length overflow"))?;
        let payload = bytes.get(pos + 2..seg_end).ok_or_else(|| malformed("truncated JPEG segment payload"))?;

        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof {
            let height = u32::from(read_u16_endian(payload, 1, false).ok_or_else(|| malformed("truncated JPEG SOF height"))?);
            let width = u32::from(read_u16_endian(payload, 3, false).ok_or_else(|| malformed("truncated JPEG SOF width"))?);
            let num_components = usize::from(*payload.get(5).ok_or_else(|| malformed("truncated JPEG SOF component count"))?);
            if num_components == 0 || num_components > 4 {
                return Err(malformed("unsupported JPEG SOF component count"));
            }
            let expected_len = 6usize.checked_add(num_components * 3).ok_or_else(|| malformed("JPEG SOF length overflow"))?;
            if payload.len() < expected_len {
                return Err(malformed("truncated JPEG SOF component descriptors"));
            }
            let pixels = check_dimensions(ImageMimeKind::Jpeg, width, height)?;

            let is_progressive = matches!(marker, 0xC2 | 0xC6 | 0xCA | 0xCE);
            let dct_bytes = if is_progressive {
                jpeg_progressive_dct_bytes(payload, width, height, num_components)
                    .ok_or_else(|| malformed("invalid JPEG progressive sampling factors"))?
            } else {
                0
            };

            let base_bytes = if num_components == 4 {
                // CMYK/YCCK decode + RGBA8 conversion holds both 4 B/px buffers plus band scratch.
                let band = pixels.min(CMYK_CONVERSION_BAND_PIXELS);
                pixels.checked_mul(8).and_then(|b| b.checked_add(band.saturating_mul(36))).ok_or(ImageProbeError::DecodedBudgetExceeded {
                    media_type: ImageMimeKind::Jpeg,
                    width,
                    height,
                    estimated_bytes: u64::MAX,
                    limit_bytes: max_decoded_bytes,
                })?
            } else {
                pixels.checked_mul(4).ok_or(ImageProbeError::DecodedBudgetExceeded {
                    media_type: ImageMimeKind::Jpeg,
                    width,
                    height,
                    estimated_bytes: u64::MAX,
                    limit_bytes: max_decoded_bytes,
                })?
            };

            let estimated_bytes = base_bytes.checked_add(dct_bytes).ok_or(ImageProbeError::DecodedBudgetExceeded {
                media_type: ImageMimeKind::Jpeg,
                width,
                height,
                estimated_bytes: u64::MAX,
                limit_bytes: max_decoded_bytes,
            })?;
            if estimated_bytes > max_decoded_bytes {
                return Err(ImageProbeError::DecodedBudgetExceeded {
                    media_type: ImageMimeKind::Jpeg,
                    width,
                    height,
                    estimated_bytes,
                    limit_bytes: max_decoded_bytes,
                });
            }
            saw_sof = true;
        }

        pos = seg_end;
    }

    if !saw_sof {
        return Err(malformed("JPEG stream missing Start Of Frame (SOF) marker"));
    }
    Ok(())
}

fn probe_png(bytes: &[u8], max_decoded_bytes: u64) -> Result<(), ImageProbeError> {
    let malformed = |reason: &'static str| ImageProbeError::MalformedHeader { media_type: ImageMimeKind::Png, reason };
    if bytes.get(0..8) != Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Err(malformed("missing PNG signature"));
    }
    let ihdr_len = read_u32_endian(bytes, 8, false).ok_or_else(|| malformed("truncated PNG IHDR header"))?;
    if ihdr_len != 13 || bytes.get(12..16) != Some(b"IHDR".as_slice()) || bytes.len() < 33 {
        return Err(malformed("invalid or truncated PNG IHDR chunk"));
    }

    let width = read_u32_endian(bytes, 16, false).ok_or_else(|| malformed("truncated PNG width"))?;
    let height = read_u32_endian(bytes, 20, false).ok_or_else(|| malformed("truncated PNG height"))?;
    let bit_depth = *bytes.get(24).ok_or_else(|| malformed("truncated PNG bit depth"))?;
    let color_type = *bytes.get(25).ok_or_else(|| malformed("truncated PNG color type"))?;
    if !matches!(bit_depth, 1 | 2 | 4 | 8 | 16) || !matches!(color_type, 0 | 2 | 3 | 4 | 6) {
        return Err(malformed("invalid PNG bit depth or color type"));
    }
    let pixels = check_dimensions(ImageMimeKind::Png, width, height)?;

    let mut pos = 33usize;
    let mut has_trns = false;
    let mut metadata_bytes_total = 0u64;
    while pos < bytes.len() {
        let chunk_len = read_u32_endian(bytes, pos, false).ok_or_else(|| malformed("truncated PNG chunk length"))?;
        let chunk_type: [u8; 4] = bytes.get(pos + 4..pos + 8).and_then(|s| s.try_into().ok()).ok_or_else(|| malformed("truncated PNG chunk type"))?;
        if chunk_len > 0x7FFF_FFFF {
            return Err(malformed("PNG chunk length exceeds specification maximum"));
        }

        if matches!(&chunk_type, b"iCCP" | b"zTXt" | b"iTXt") {
            metadata_bytes_total = metadata_bytes_total.saturating_add(u64::from(chunk_len));
            if chunk_len > MAX_PNG_METADATA_CHUNK_BYTES || metadata_bytes_total > u64::from(MAX_PNG_METADATA_CHUNK_BYTES) {
                return Err(ImageProbeError::OversizedPngMetadataChunk {
                    chunk_type,
                    declared_bytes: metadata_bytes_total.max(u64::from(chunk_len)),
                    limit_bytes: MAX_PNG_METADATA_CHUNK_BYTES,
                });
            }
        }

        let chunk_len_usize = usize::try_from(chunk_len).map_err(|_| malformed("PNG chunk length exceeds addressable memory"))?;
        let chunk_end = pos.checked_add(12).and_then(|v| v.checked_add(chunk_len_usize)).ok_or_else(|| malformed("PNG chunk offset overflow"))?;
        if chunk_end > bytes.len() {
            return Err(malformed("truncated PNG chunk payload"));
        }

        match &chunk_type {
            b"tRNS" => has_trns = true,
            b"IEND" => break,
            _ => {}
        }
        pos = chunk_end;
    }

    let channels: u64 = match color_type {
        0 => 1 + u64::from(has_trns),
        2 | 3 => 3 + u64::from(has_trns),
        4 => 2,
        6 => 4,
        _ => return Err(malformed("invalid PNG color type")),
    };
    let bytes_per_sample: u64 = if bit_depth == 16 { 2 } else { 1 };
    let native_bytes = pixels.checked_mul(channels * bytes_per_sample).ok_or(ImageProbeError::DecodedBudgetExceeded {
        media_type: ImageMimeKind::Png,
        width,
        height,
        estimated_bytes: u64::MAX,
        limit_bytes: max_decoded_bytes,
    })?;
    let rgba_bytes = pixels.checked_mul(4).ok_or(ImageProbeError::DecodedBudgetExceeded {
        media_type: ImageMimeKind::Png,
        width,
        height,
        estimated_bytes: u64::MAX,
        limit_bytes: max_decoded_bytes,
    })?;
    let estimated_bytes = native_bytes.max(rgba_bytes);
    if estimated_bytes > max_decoded_bytes {
        return Err(ImageProbeError::DecodedBudgetExceeded {
            media_type: ImageMimeKind::Png,
            width,
            height,
            estimated_bytes,
            limit_bytes: max_decoded_bytes,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{ImageProbeError, MAX_PNG_METADATA_CHUNK_BYTES, TIFF_ALLOWED_COMPRESSIONS, validate_encoded_image_headers};
    use crate::image::{ImageMimeKind, MAX_IMAGE_DECODED_BYTES};

    fn make_classic_tiff(little_endian: bool, entries: &[(u16, u16, u32, u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(if little_endian { b"II" } else { b"MM" });
        let push_u16 = |buf: &mut Vec<u8>, v: u16| {
            buf.extend_from_slice(&if little_endian { v.to_le_bytes() } else { v.to_be_bytes() });
        };
        let push_u32 = |buf: &mut Vec<u8>, v: u32| {
            buf.extend_from_slice(&if little_endian { v.to_le_bytes() } else { v.to_be_bytes() });
        };
        push_u16(&mut out, 42);
        push_u32(&mut out, 8); // IFD0 offset
        push_u16(&mut out, entries.len() as u16);
        for &(tag, ty, count, val) in entries {
            push_u16(&mut out, tag);
            push_u16(&mut out, ty);
            push_u32(&mut out, count);
            if ty == 3 && count == 1 {
                push_u16(&mut out, val as u16);
                push_u16(&mut out, 0);
            } else {
                push_u32(&mut out, val);
            }
        }
        push_u32(&mut out, 0); // next IFD offset
        out
    }

    fn make_bigtiff(little_endian: bool, entries: &[(u16, u16, u64, u64)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(if little_endian { b"II" } else { b"MM" });
        let push_u16 = |buf: &mut Vec<u8>, v: u16| {
            buf.extend_from_slice(&if little_endian { v.to_le_bytes() } else { v.to_be_bytes() });
        };
        let push_u32 = |buf: &mut Vec<u8>, v: u32| {
            buf.extend_from_slice(&if little_endian { v.to_le_bytes() } else { v.to_be_bytes() });
        };
        let push_u64 = |buf: &mut Vec<u8>, v: u64| {
            buf.extend_from_slice(&if little_endian { v.to_le_bytes() } else { v.to_be_bytes() });
        };
        push_u16(&mut out, 43);
        push_u16(&mut out, 8); // byte size of offsets
        push_u16(&mut out, 0); // reserved
        push_u64(&mut out, 16); // IFD0 offset
        push_u64(&mut out, entries.len() as u64);
        for &(tag, ty, count, val) in entries {
            push_u16(&mut out, tag);
            push_u16(&mut out, ty);
            push_u64(&mut out, count);
            if ty == 3 && count == 1 {
                push_u16(&mut out, val as u16);
                out.extend_from_slice(&[0u8; 6]);
            } else if ty == 4 && count == 1 {
                push_u32(&mut out, val as u32);
                out.extend_from_slice(&[0u8; 4]);
            } else {
                push_u64(&mut out, val);
            }
        }
        push_u64(&mut out, 0);
        out
    }

    fn make_jpeg_header(sof_marker: u8, width: u16, height: u16, sampling: &[(u8, u8)]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, 0x01, 0xFF, 0xD0]; // SOI, TEM, RST0
        out.extend_from_slice(&[0xFF, sof_marker]);
        let seg_len = (8 + 3 * sampling.len()) as u16;
        out.extend_from_slice(&seg_len.to_be_bytes());
        out.push(8); // precision
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&width.to_be_bytes());
        out.push(sampling.len() as u8);
        for (idx, &(h, v)) in sampling.iter().enumerate() {
            out.push((idx + 1) as u8);
            out.push((h << 4) | (v & 0x0F));
            out.push(0);
        }
        out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        out
    }

    fn make_png_with_chunk(width: u32, height: u32, bit_depth: u8, color_type: u8, extra_chunk: Option<([u8; 4], u32, &[u8])>) -> Vec<u8> {
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        // IHDR
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[bit_depth, color_type, 0, 0, 0]);
        out.extend_from_slice(&[0u8; 4]); // CRC placeholder
        if let Some((tag, declared_len, body)) = extra_chunk {
            out.extend_from_slice(&declared_len.to_be_bytes());
            out.extend_from_slice(&tag);
            out.extend_from_slice(body);
            out.extend_from_slice(&[0u8; 4]);
        }
        // IEND
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(b"IEND");
        out.extend_from_slice(&[0u8; 4]);
        out
    }

    #[test]
    fn tiff_allows_whitelisted_compressions_and_rejects_jpeg_and_duplicates() {
        for little_endian in [true, false] {
            for &comp in &TIFF_ALLOWED_COMPRESSIONS {
                let classic = make_classic_tiff(little_endian, &[(256, 4, 1, 64), (257, 4, 1, 48), (259, 3, 1, u32::from(comp))]);
                validate_encoded_image_headers(&classic, ImageMimeKind::Tiff, MAX_IMAGE_DECODED_BYTES).expect("allowed classic TIFF");

                let big = make_bigtiff(little_endian, &[(256, 4, 1, 64), (257, 4, 1, 48), (259, 3, 1, u64::from(comp))]);
                validate_encoded_image_headers(&big, ImageMimeKind::Tiff, MAX_IMAGE_DECODED_BYTES).expect("allowed BigTIFF");
            }

            // Missing Compression tag defaults to 1 (uncompressed) and is allowed.
            let default_comp = make_classic_tiff(little_endian, &[(256, 3, 1, 32), (257, 3, 1, 32)]);
            validate_encoded_image_headers(&default_comp, ImageMimeKind::Tiff, MAX_IMAGE_DECODED_BYTES).expect("default uncompressed TIFF");

            // JPEG compression 6 and 7 must be rejected in both classic TIFF and BigTIFF.
            for bad in [6u32, 7u32, 99u32] {
                let bad_classic = make_classic_tiff(little_endian, &[(256, 4, 1, 64), (257, 4, 1, 64), (259, 3, 1, bad)]);
                assert_eq!(
                    validate_encoded_image_headers(&bad_classic, ImageMimeKind::Tiff, MAX_IMAGE_DECODED_BYTES),
                    Err(ImageProbeError::UnsupportedTiffCompression { compression: bad as u16 })
                );

                let bad_big = make_bigtiff(little_endian, &[(256, 4, 1, 64), (257, 4, 1, 64), (259, 3, 1, u64::from(bad))]);
                assert_eq!(
                    validate_encoded_image_headers(&bad_big, ImageMimeKind::Tiff, MAX_IMAGE_DECODED_BYTES),
                    Err(ImageProbeError::UnsupportedTiffCompression { compression: bad as u16 })
                );
            }

            // Duplicate Compression tag (benign 1 followed by JPEG 7) must be rejected.
            let dup = make_classic_tiff(little_endian, &[(259, 3, 1, 1), (256, 4, 1, 64), (257, 4, 1, 64), (259, 3, 1, 7)]);
            assert_eq!(
                validate_encoded_image_headers(&dup, ImageMimeKind::Tiff, MAX_IMAGE_DECODED_BYTES),
                Err(ImageProbeError::DuplicateTiffCompressionTag)
            );
        }
    }

    #[test]
    fn jpeg_rejects_oversized_progressive_and_cmyk_within_budget_while_allowing_valid() {
        // Ordinary 4096x4096 baseline RGB JPEG fits within 64 MiB (4096*4096*4 = 64 MiB).
        let baseline_4k = make_jpeg_header(0xC0, 4096, 4096, &[(2, 2), (1, 1), (1, 1)]);
        validate_encoded_image_headers(&baseline_4k, ImageMimeKind::Jpeg, MAX_IMAGE_DECODED_BYTES).expect("4K baseline RGB fits");

        // Progressive SOF2 at 4096x4096 requires ~112-160 MiB working RAM and must be rejected.
        let progressive_4k = make_jpeg_header(0xC2, 4096, 4096, &[(2, 2), (1, 1), (1, 1)]);
        assert!(matches!(
            validate_encoded_image_headers(&progressive_4k, ImageMimeKind::Jpeg, MAX_IMAGE_DECODED_BYTES),
            Err(ImageProbeError::DecodedBudgetExceeded { media_type: ImageMimeKind::Jpeg, width: 4096, height: 4096, .. })
        ));

        // Progressive SOF2 at 64x48 easily fits.
        let progressive_small = make_jpeg_header(0xC2, 64, 48, &[(1, 1), (1, 1), (1, 1)]);
        validate_encoded_image_headers(&progressive_small, ImageMimeKind::Jpeg, MAX_IMAGE_DECODED_BYTES).expect("small progressive fits");

        // 4-component CMYK baseline JPEG at 3000x3000 requires > 72 MiB (> 64 MiB) and must be rejected.
        let cmyk_large = make_jpeg_header(0xC0, 3000, 3000, &[(1, 1), (1, 1), (1, 1), (1, 1)]);
        assert!(matches!(
            validate_encoded_image_headers(&cmyk_large, ImageMimeKind::Jpeg, MAX_IMAGE_DECODED_BYTES),
            Err(ImageProbeError::DecodedBudgetExceeded { media_type: ImageMimeKind::Jpeg, width: 3000, height: 3000, .. })
        ));

        // 4-component CMYK baseline JPEG at 16x16 fits 64 MiB but fails a 4 B/px-only budget.
        let cmyk_small = make_jpeg_header(0xC0, 16, 16, &[(1, 1), (1, 1), (1, 1), (1, 1)]);
        validate_encoded_image_headers(&cmyk_small, ImageMimeKind::Jpeg, MAX_IMAGE_DECODED_BYTES).expect("small CMYK fits 64 MiB");
        assert!(matches!(
            validate_encoded_image_headers(&cmyk_small, ImageMimeKind::Jpeg, 16 * 16 * 4),
            Err(ImageProbeError::DecodedBudgetExceeded { media_type: ImageMimeKind::Jpeg, width: 16, height: 16, .. })
        ));
    }

    #[test]
    fn png_rejects_oversized_iccp_and_text_chunks_and_oversized_dimensions() {
        let valid = make_png_with_chunk(64, 48, 8, 6, Some((*b"iCCP", 4, b"sRGB")));
        validate_encoded_image_headers(&valid, ImageMimeKind::Png, MAX_IMAGE_DECODED_BYTES).expect("valid PNG with small iCCP");

        for tag in [*b"iCCP", *b"zTXt", *b"iTXt"] {
            let bomb = make_png_with_chunk(64, 48, 8, 6, Some((tag, MAX_PNG_METADATA_CHUNK_BYTES + 1, b"")));
            assert_eq!(
                validate_encoded_image_headers(&bomb, ImageMimeKind::Png, MAX_IMAGE_DECODED_BYTES),
                Err(ImageProbeError::OversizedPngMetadataChunk {
                    chunk_type: tag,
                    declared_bytes: u64::from(MAX_PNG_METADATA_CHUNK_BYTES + 1),
                    limit_bytes: MAX_PNG_METADATA_CHUNK_BYTES,
                })
            );
        }

        let bomb_8k = make_png_with_chunk(8192, 8192, 8, 6, None);
        assert!(matches!(
            validate_encoded_image_headers(&bomb_8k, ImageMimeKind::Png, MAX_IMAGE_DECODED_BYTES),
            Err(ImageProbeError::DecodedBudgetExceeded { media_type: ImageMimeKind::Png, width: 8192, height: 8192, .. })
        ));
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic_across_all_media_types(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            for kind in [ImageMimeKind::Png, ImageMimeKind::Jpeg, ImageMimeKind::Tiff] {
                let _ = validate_encoded_image_headers(&bytes, kind, MAX_IMAGE_DECODED_BYTES);
            }
        }
    }
}

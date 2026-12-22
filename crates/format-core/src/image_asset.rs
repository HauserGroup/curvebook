//! Permissive-policy raster image asset ingestion and validation (`PNG`, `JPEG`, `TIFF`).
//!
//! SVG image import is intentionally omitted under CurveBook's permissive-only dependency policy
//! (`docs/licences.md`).

use std::io::Cursor;

use curvebook_doc::{
    ImageMimeKind, MAX_IMAGE_ASSET_BYTES, MAX_IMAGE_DECODED_BYTES, MAX_IMAGE_DECODER_SCRATCH_BYTES, MAX_IMAGE_DIM_PX, MAX_IMAGE_PIXELS,
    MAX_STORED_IMAGE_WORKING_BYTES, ProjectImageAsset, content_addressed_asset_id, is_valid_asset_id, validate_encoded_image_headers,
};
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::error::FormatError;

const fn image_format_for_mime(kind: ImageMimeKind) -> ImageFormat {
    match kind {
        ImageMimeKind::Png => ImageFormat::Png,
        ImageMimeKind::Jpeg => ImageFormat::Jpeg,
        ImageMimeKind::Tiff => ImageFormat::Tiff,
    }
}

fn bounded_decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM_PX);
    limits.max_image_height = Some(MAX_IMAGE_DIM_PX);
    limits.max_alloc = Some(MAX_IMAGE_DECODED_BYTES.saturating_add(MAX_IMAGE_DECODER_SCRATCH_BYTES));
    limits
}

fn bounded_reader(bytes: &[u8], kind: ImageMimeKind) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format_for_mime(kind));
    reader.limits(bounded_decode_limits());
    reader
}

fn has_svg_or_xml_signature(bytes: &[u8]) -> bool {
    let mut tail = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    while let Some((&b, rest)) = tail.split_first() {
        if b.is_ascii_whitespace() {
            tail = rest;
        } else {
            break;
        }
    }
    let head = tail.get(..16).unwrap_or(tail);
    let lower: Vec<u8> = head.iter().map(u8::to_ascii_lowercase).collect();
    lower.starts_with(b"<svg") || lower.starts_with(b"<?xml") || lower.starts_with(b"<!doctype svg")
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), FormatError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIM_PX || height > MAX_IMAGE_DIM_PX {
        return Err(FormatError::UnsupportedFormat {
            reason: format!("image dimensions {width}x{height} out of supported range 1..={MAX_IMAGE_DIM_PX}"),
        });
    }
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > MAX_IMAGE_PIXELS {
        return Err(FormatError::UnsupportedFormat { reason: format!("image pixel count {pixels} exceeds limit {MAX_IMAGE_PIXELS}") });
    }
    Ok(())
}

fn validate_decoder_budget(width: u32, height: u32, native_decoded_bytes: u64, media_type: ImageMimeKind) -> Result<(), FormatError> {
    validate_dimensions(width, height)?;
    let rgba8_bytes = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(4);
    if native_decoded_bytes > MAX_IMAGE_DECODED_BYTES || rgba8_bytes > MAX_IMAGE_DECODED_BYTES {
        let required = native_decoded_bytes.max(rgba8_bytes);
        return Err(FormatError::UnsupportedFormat {
            reason: format!(
                "{} decoded raster size {required} bytes ({width}x{height}) exceeds limit {MAX_IMAGE_DECODED_BYTES} bytes",
                media_type.mime_type()
            ),
        });
    }
    Ok(())
}

/// Sniff, validate, bounded-decode, and content-address raw PNG/JPEG/TIFF image bytes.
///
/// Rejects empty inputs, inputs exceeding [`MAX_IMAGE_ASSET_BYTES`], SVG/XML documents (explicitly
/// omitted under CurveBook's permissive-only dependency policy), unrecognized magic headers,
/// out-of-bounds dimensions, and corrupt/truncated streams.
pub fn ingest_image_asset(bytes: &[u8]) -> Result<ProjectImageAsset, FormatError> {
    if bytes.is_empty() {
        return Err(FormatError::UnsupportedFormat { reason: String::from("image payload must not be empty") });
    }
    if bytes.len() > MAX_IMAGE_ASSET_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from("<image>"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_IMAGE_ASSET_BYTES,
        });
    }
    if has_svg_or_xml_signature(bytes) {
        return Err(FormatError::UnsupportedFormat {
            reason: String::from(
                "SVG image import is intentionally omitted under CurveBook's permissive-only dependency policy; supported formats are PNG, JPEG, and TIFF",
            ),
        });
    }
    let media_type = ImageMimeKind::sniff_header(bytes).ok_or_else(|| FormatError::UnsupportedFormat {
        reason: String::from("unrecognized image signature; supported formats are PNG, JPEG, and TIFF"),
    })?;
    validate_encoded_image_headers(bytes, media_type, MAX_IMAGE_DECODED_BYTES)
        .map_err(|err| FormatError::UnsupportedFormat { reason: err.to_string() })?;

    let decoder = bounded_reader(bytes, media_type)
        .into_decoder()
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("failed to read {} header dimensions: {err}", media_type.mime_type()) })?;
    let (width, height) = decoder.dimensions();
    let decoded_bytes = decoder.total_bytes();
    validate_decoder_budget(width, height, decoded_bytes, media_type)?;

    // Decode upfront to reject truncated or corrupt image bitstreams before storing them in a project.
    let decoded = image::DynamicImage::from_decoder(decoder)
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("corrupt {} image payload: {err}", media_type.mime_type()) })?;
    if (decoded.width(), decoded.height()) != (width, height) {
        return Err(FormatError::UnsupportedFormat {
            reason: format!(
                "{} header dimensions {width}x{height} disagree with decoded {}x{}",
                media_type.mime_type(),
                decoded.width(),
                decoded.height()
            ),
        });
    }
    drop(decoded);

    Ok(ProjectImageAsset { asset_id: content_addressed_asset_id(bytes), media_type, pixel_size: (width, height), bytes: bytes.to_vec() })
}

/// Verify an existing [`ProjectImageAsset`]'s ID syntax, size limit, SHA-256 content address,
/// container header signature, and intrinsic pixel dimensions.
pub fn validate_image_asset(asset: &ProjectImageAsset) -> Result<(), FormatError> {
    verify_asset_integrity(&asset.asset_id, asset.media_type, &asset.bytes)?;
    validate_encoded_image_headers(&asset.bytes, asset.media_type, MAX_IMAGE_DECODED_BYTES)
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("image asset `{}` failed header pre-check: {err}", asset.asset_id) })?;
    verify_asset_header(&asset.asset_id, asset.media_type, asset.pixel_size, &asset.bytes)
}

/// Check an image that is already part of a project, without deciding whether the project may open.
///
/// Damaged or mislabelled payloads are errors, as in [`validate_image_asset`]. An intact picture
/// that this release will not decode is kept, and the reason is returned: one such picture must not
/// lock the user out of the tables and analyses around it. Drawing applies the same pre-check
/// again before any decoder runs.
pub fn check_stored_image_asset(
    asset_id: &str,
    media_type: ImageMimeKind,
    pixel_size: (u32, u32),
    bytes: &[u8],
) -> Result<Option<String>, FormatError> {
    verify_asset_integrity(asset_id, media_type, bytes)?;
    if let Err(err) = validate_encoded_image_headers(bytes, media_type, MAX_STORED_IMAGE_WORKING_BYTES) {
        return Ok(Some(format!("image `{asset_id}` is kept in the project but cannot be drawn: {err}")));
    }
    verify_asset_header(asset_id, media_type, pixel_size, bytes)?;
    Ok(None)
}

fn verify_asset_integrity(asset_id: &str, media_type: ImageMimeKind, bytes: &[u8]) -> Result<(), FormatError> {
    if !is_valid_asset_id(asset_id) {
        return Err(FormatError::UnsupportedFormat { reason: format!("invalid image asset identifier `{asset_id}`") });
    }
    if bytes.is_empty() {
        return Err(FormatError::MissingArchiveEntry { path: format!("assets/{asset_id}.{}", media_type.extension()) });
    }
    if bytes.len() > MAX_IMAGE_ASSET_BYTES {
        return Err(FormatError::FileTooLarge {
            path: format!("assets/{asset_id}.{}", media_type.extension()),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_IMAGE_ASSET_BYTES,
        });
    }
    let actual_id = content_addressed_asset_id(bytes);
    if actual_id != asset_id {
        return Err(FormatError::UnsupportedFormat { reason: format!("image asset `{asset_id}` SHA-256 digest mismatch (computed `{actual_id}`)") });
    }
    let Some(sniffed) = ImageMimeKind::sniff_header(bytes) else {
        return Err(FormatError::UnsupportedFormat { reason: format!("image asset `{asset_id}` has unrecognized magic bytes") });
    };
    if sniffed != media_type {
        return Err(FormatError::UnsupportedFormat {
            reason: format!("image asset `{asset_id}` declares {media_type:?} but magic bytes are {sniffed:?}"),
        });
    }
    Ok(())
}

fn verify_asset_header(asset_id: &str, media_type: ImageMimeKind, pixel_size: (u32, u32), bytes: &[u8]) -> Result<(), FormatError> {
    let decoder = bounded_reader(bytes, media_type)
        .into_decoder()
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("image asset `{asset_id}` header could not be decoded: {err}") })?;
    let (width, height) = decoder.dimensions();
    validate_decoder_budget(width, height, decoder.total_bytes(), media_type)?;
    if (width, height) != pixel_size {
        return Err(FormatError::UnsupportedFormat {
            reason: format!(
                "image asset `{asset_id}` declares pixel_size {}x{} but image header reports {width}x{height}",
                pixel_size.0, pixel_size.1
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ImageMimeKind, MAX_PNG_METADATA_CHUNK_BYTES, ProjectImageAsset, content_addressed_asset_id};

    use super::{check_stored_image_asset, ingest_image_asset, validate_image_asset};
    use crate::error::FormatError;

    fn classic_tiff_le(entries: &[(u16, u16, u32, u32)]) -> Vec<u8> {
        let mut out = vec![b'I', b'I', 42, 0, 8, 0, 0, 0];
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(tag, ty, count, val) in entries {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&ty.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            if ty == 3 && count == 1 {
                out.extend_from_slice(&(val as u16).to_le_bytes());
                out.extend_from_slice(&[0, 0]);
            } else {
                out.extend_from_slice(&val.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    fn jpeg_sof(marker: u8, w: u16, h: u16, sampling: &[(u8, u8)]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, marker];
        let seg_len = (8 + 3 * sampling.len()) as u16;
        out.extend_from_slice(&seg_len.to_be_bytes());
        out.push(8);
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&w.to_be_bytes());
        out.push(sampling.len() as u8);
        for (i, &(hs, vs)) in sampling.iter().enumerate() {
            out.push((i + 1) as u8);
            out.push((hs << 4) | vs);
            out.push(0);
        }
        out.extend_from_slice(&[0xFF, 0xDA, 0x00, 6 + 2 * sampling.len() as u8, sampling.len() as u8]);
        for i in 0..sampling.len() {
            out.extend_from_slice(&[(i + 1) as u8, 0]);
        }
        out.extend_from_slice(&[0, 0, 0, 0xFF, 0xD9]);
        out
    }

    fn png_with_iccp_len(w: u32, h: u32, iccp_len: u32) -> Vec<u8> {
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&iccp_len.to_be_bytes());
        out.extend_from_slice(b"iCCP");
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    #[test]
    fn stored_images_that_cannot_be_decoded_are_kept_but_damaged_ones_are_errors() {
        let check = |bytes: &[u8], media_type, size| check_stored_image_asset(&content_addressed_asset_id(bytes), media_type, size, bytes);

        // Pictures 0.3.0 accepted: over the insert budget, within the stored one.
        let progressive = jpeg_sof(0xC2, 4000, 3000, &[(2, 2), (1, 1), (1, 1)]);
        let cmyk = jpeg_sof(0xC0, 3000, 3000, &[(1, 1), (1, 1), (1, 1), (1, 1)]);
        for bytes in [&progressive, &cmyk] {
            assert!(ingest_image_asset(bytes).is_err(), "inserting keeps the strict budget");
        }
        assert_eq!(check(&progressive, ImageMimeKind::Jpeg, (4000, 3000)).unwrap(), None);
        assert_eq!(check(&cmyk, ImageMimeKind::Jpeg, (3000, 3000)).unwrap(), None);

        // Never decoded, but not a reason to refuse the project either.
        let jpeg_tiff = classic_tiff_le(&[(256, 4, 1, 64), (257, 4, 1, 64), (259, 3, 1, 7)]);
        let note = check(&jpeg_tiff, ImageMimeKind::Tiff, (64, 64)).unwrap().expect("undrawable image is reported");
        assert!(note.contains("cannot be drawn") && note.contains("compression code 7"), "{note}");

        // Integrity stays a hard error.
        let err = check_stored_image_asset("img-0000000000000000", ImageMimeKind::Jpeg, (4000, 3000), &progressive).unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("digest mismatch")));
        let err = check(&progressive, ImageMimeKind::Jpeg, (4000, 3001)).unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("pixel_size")));
    }

    #[test]
    fn ingest_and_validate_reject_hostile_tiff_jpeg_and_png_headers_pre_decode() {
        let jpeg_tiff = classic_tiff_le(&[(256, 4, 1, 64), (257, 4, 1, 64), (259, 3, 1, 7)]);
        let err = ingest_image_asset(&jpeg_tiff).expect_err("TIFF compression=7 must be rejected");
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("compression code 7")));

        let dup_tiff = classic_tiff_le(&[(259, 3, 1, 1), (259, 3, 1, 7)]);
        let err = ingest_image_asset(&dup_tiff).expect_err("duplicate TIFF compression tag must be rejected");
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("duplicate Compression")));

        let prog_jpeg = jpeg_sof(0xC2, 4096, 4096, &[(2, 2), (1, 1), (1, 1)]);
        let err = ingest_image_asset(&prog_jpeg).expect_err("oversized progressive SOF2 JPEG must be rejected");
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("exceeds limit")));

        let cmyk_jpeg = jpeg_sof(0xC0, 3000, 3000, &[(1, 1), (1, 1), (1, 1), (1, 1)]);
        let err = ingest_image_asset(&cmyk_jpeg).expect_err("oversized CMYK JPEG must be rejected");
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("exceeds limit")));

        let iccp_png = png_with_iccp_len(64, 64, MAX_PNG_METADATA_CHUNK_BYTES + 1);
        let err = ingest_image_asset(&iccp_png).expect_err("oversized PNG iCCP chunk must be rejected");
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("iCCP")));

        let asset = ProjectImageAsset {
            asset_id: content_addressed_asset_id(&jpeg_tiff),
            media_type: ImageMimeKind::Tiff,
            pixel_size: (64, 64),
            bytes: jpeg_tiff,
        };
        let err = validate_image_asset(&asset).expect_err("validate_image_asset must also reject TIFF compression=7");
        assert!(matches!(err, FormatError::UnsupportedFormat { ref reason } if reason.contains("compression code 7")));
    }
}

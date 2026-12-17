//! Read-only, bounded extraction and downscaling of embedded PNG previews from
//! `.curvebook`, `.cbtemplate`, and `.prism` ZIP archives without loading the
//! full project document.

use std::io::Cursor;
use std::path::Path;

use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits};

use crate::archive::MAX_ARCHIVE_FILE_BYTES;
use crate::error::FormatError;
use crate::prism::import::external_archive_zip_limits;
use crate::zip::{ZipFileIndex, ZipIndex, ZipReadOptions};

/// Canonical ZIP entry path for an embedded thumbnail preview inside native
/// `.curvebook` / `.cbtemplate` archives.
pub const EMBEDDED_PREVIEW_PATH: &str = "preview.png";

/// Default thumbnail maximum edge length in pixels.
pub const DEFAULT_THUMBNAIL_SIZE: u32 = 256;

/// Minimum allowed thumbnail maximum edge length in pixels.
pub const MIN_THUMBNAIL_SIZE: u32 = 16;

/// Maximum allowed thumbnail output edge length in pixels.
pub const MAX_THUMBNAIL_SIZE: u32 = 1024;

/// Maximum permitted width or height (in pixels) for an embedded PNG preview.
pub const MAX_EMBEDDED_PREVIEW_SIDE: u32 = 4096;

/// Maximum permitted decoded RGBA allocation (`64 MiB`).
pub const MAX_THUMBNAIL_DECODED_RGBA_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum permitted compressed/uncompressed byte length of an embedded PNG preview (`16 MiB`).
pub const MAX_EMBEDDED_PREVIEW_BYTES: usize = 16 * 1024 * 1024;

/// Maximum archive file size accepted for thumbnail extraction (`128 MiB`).
pub const MAX_THUMBNAIL_ARCHIVE_BYTES: usize = MAX_ARCHIVE_FILE_BYTES;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Clamp a requested thumbnail edge length to [`MIN_THUMBNAIL_SIZE`]..=[`MAX_THUMBNAIL_SIZE`].
#[must_use]
pub const fn clamp_thumbnail_size(size: u32) -> u32 {
    if size < MIN_THUMBNAIL_SIZE {
        MIN_THUMBNAIL_SIZE
    } else if size > MAX_THUMBNAIL_SIZE {
        MAX_THUMBNAIL_SIZE
    } else {
        size
    }
}

/// Compute aspect-preserving `(width, height)` fitting within `max_side x max_side`
/// without upscaling images that already fit.
#[must_use]
pub fn scaled_thumbnail_dimensions(src_width: u32, src_height: u32, target_size: u32) -> (u32, u32) {
    let cap = clamp_thumbnail_size(target_size);
    let w = src_width.max(1);
    let h = src_height.max(1);
    if w <= cap && h <= cap {
        return (w, h);
    }
    if w >= h {
        let scaled_h = (u64::from(h).saturating_mul(u64::from(cap)) + u64::from(w) / 2) / u64::from(w);
        let dst_h = u32::try_from(scaled_h).unwrap_or(cap).max(1).min(cap);
        (cap, dst_h)
    } else {
        let scaled_w = (u64::from(w).saturating_mul(u64::from(cap)) + u64::from(h) / 2) / u64::from(h);
        let dst_w = u32::try_from(scaled_w).unwrap_or(cap).max(1).min(cap);
        (dst_w, cap)
    }
}

/// Validate that `path` refers to an existing, non-symlink regular file whose byte length
/// does not exceed `max_bytes`.
///
/// Uses `std::fs::symlink_metadata` before opening so symlinks, directories, FIFOs/pipes,
/// sockets, and device nodes are rejected immediately without blocking.
///
/// # Errors
/// Returns [`FormatError::UnsafePath`] for empty paths, symlinks, or non-regular files,
/// [`FormatError::FileTooLarge`] when the file exceeds `max_bytes`, or [`FormatError::Io`]
/// on OS metadata failure.
pub fn validate_regular_input_file(path: &Path, max_bytes: usize) -> Result<u64, FormatError> {
    if path.as_os_str().is_empty() {
        return Err(FormatError::UnsafePath { path: String::new() });
    }
    let meta = std::fs::symlink_metadata(path).map_err(|err| FormatError::io_context("inspect thumbnail input", path, &err))?;
    let file_type = meta.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        return Err(FormatError::UnsafePath { path: path.display().to_string() });
    }
    let len = meta.len();
    if len > max_bytes as u64 {
        return Err(FormatError::FileTooLarge { path: path.display().to_string(), actual_bytes: Some(len), limit_bytes: max_bytes });
    }
    Ok(len)
}

fn bounded_png_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EMBEDDED_PREVIEW_SIDE);
    limits.max_image_height = Some(MAX_EMBEDDED_PREVIEW_SIDE);
    limits.max_alloc = Some(MAX_THUMBNAIL_DECODED_RGBA_BYTES);
    limits
}

/// Validate that `png_bytes` is a bounded, header-valid PNG suitable for embedding or
/// thumbnail decoding.
///
/// Enforces [`MAX_EMBEDDED_PREVIEW_BYTES`], PNG magic bytes, [`MAX_EMBEDDED_PREVIEW_SIDE`],
/// and [`MAX_THUMBNAIL_DECODED_RGBA_BYTES`].
///
/// # Errors
/// Returns [`FormatError::FileTooLarge`] if `png_bytes` exceeds [`MAX_EMBEDDED_PREVIEW_BYTES`],
/// or [`FormatError::UnsupportedFormat`] if the payload is empty, not a PNG, corrupt, or
/// exceeds dimension/allocation limits.
pub fn validate_embedded_preview_png(png_bytes: &[u8]) -> Result<(u32, u32), FormatError> {
    if png_bytes.is_empty() {
        return Err(FormatError::UnsupportedFormat { reason: String::from("embedded preview PNG must not be empty") });
    }
    if png_bytes.len() > MAX_EMBEDDED_PREVIEW_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(EMBEDDED_PREVIEW_PATH),
            actual_bytes: Some(png_bytes.len() as u64),
            limit_bytes: MAX_EMBEDDED_PREVIEW_BYTES,
        });
    }
    if !png_bytes.starts_with(PNG_MAGIC) {
        return Err(FormatError::UnsupportedFormat { reason: String::from("embedded preview does not have a valid PNG signature") });
    }

    let mut reader = ImageReader::with_format(Cursor::new(png_bytes), ImageFormat::Png);
    reader.limits(bounded_png_limits());
    let decoder = reader
        .into_decoder()
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("failed to read embedded preview PNG header: {err}") })?;
    let (width, height) = decoder.dimensions();
    let total_bytes = decoder.total_bytes();
    validate_preview_dimensions(width, height, total_bytes)?;
    Ok((width, height))
}

fn validate_preview_dimensions(width: u32, height: u32, native_decoded_bytes: u64) -> Result<(), FormatError> {
    if width == 0 || height == 0 || width > MAX_EMBEDDED_PREVIEW_SIDE || height > MAX_EMBEDDED_PREVIEW_SIDE {
        return Err(FormatError::UnsupportedFormat {
            reason: format!("embedded preview dimensions {width}x{height} out of allowed range 1..={MAX_EMBEDDED_PREVIEW_SIDE}"),
        });
    }
    let rgba_bytes = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(4);
    if rgba_bytes > MAX_THUMBNAIL_DECODED_RGBA_BYTES || native_decoded_bytes > MAX_THUMBNAIL_DECODED_RGBA_BYTES {
        let required = rgba_bytes.max(native_decoded_bytes);
        return Err(FormatError::UnsupportedFormat {
            reason: format!(
                "embedded preview decoded raster size {required} bytes ({width}x{height}) exceeds limit {MAX_THUMBNAIL_DECODED_RGBA_BYTES} bytes"
            ),
        });
    }
    Ok(())
}

/// Bounded-decode `png_bytes`, downscale preserving aspect ratio to `target_size`
/// (clamped to `16..=1024`), and re-encode as a clean RGBA8 PNG.
///
/// # Errors
/// Returns [`FormatError::FileTooLarge`] or [`FormatError::UnsupportedFormat`] if the input
/// fails validation, decoding, or encoding.
pub fn resize_png_to_thumbnail(png_bytes: &[u8], target_size: u32) -> Result<Vec<u8>, FormatError> {
    let (header_w, header_h) = validate_embedded_preview_png(png_bytes)?;

    let mut reader = ImageReader::with_format(Cursor::new(png_bytes), ImageFormat::Png);
    reader.limits(bounded_png_limits());
    let decoder = reader
        .into_decoder()
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("failed to open embedded preview PNG decoder: {err}") })?;
    let decoded = DynamicImage::from_decoder(decoder)
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("corrupt embedded preview PNG payload: {err}") })?;
    if (decoded.width(), decoded.height()) != (header_w, header_h) {
        return Err(FormatError::UnsupportedFormat {
            reason: format!(
                "embedded preview PNG header dimensions {header_w}x{header_h} disagree with decoded {}x{}",
                decoded.width(),
                decoded.height()
            ),
        });
    }

    let (dst_w, dst_h) = scaled_thumbnail_dimensions(header_w, header_h, target_size);
    let resized = if (dst_w, dst_h) == (header_w, header_h) { decoded } else { decoded.resize_exact(dst_w, dst_h, FilterType::Triangle) };
    let rgba = resized.into_rgba8();

    let mut out = Vec::new();
    let encoder = PngEncoder::new(&mut out);
    encoder
        .write_image(rgba.as_raw(), rgba.width(), rgba.height(), ColorType::Rgba8.into())
        .map_err(|err| FormatError::UnsupportedFormat { reason: format!("failed to encode thumbnail PNG: {err}") })?;
    Ok(out)
}

fn select_preview_entry<'a, I>(entry_names: I) -> Option<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut first_graph_preview: Option<String> = None;
    let mut first_layout_preview: Option<String> = None;

    for name in entry_names {
        if name == EMBEDDED_PREVIEW_PATH {
            return Some(String::from(EMBEDDED_PREVIEW_PATH));
        }
        if first_graph_preview.is_none() && is_section_preview(name, "graphs") {
            first_graph_preview = Some(name.to_owned());
        } else if first_layout_preview.is_none() && is_section_preview(name, "layouts") {
            first_layout_preview = Some(name.to_owned());
        }
    }

    first_graph_preview.or(first_layout_preview)
}

fn is_section_preview(path: &str, section: &str) -> bool {
    let Some(rest) = path.strip_prefix(section).and_then(|s| s.strip_prefix('/')) else {
        return false;
    };
    let Some(uid) = rest.strip_suffix("/preview.png") else {
        return false;
    };
    !uid.is_empty() && !uid.contains('/')
}

/// Extract and downscale an embedded PNG preview from an in-memory `.curvebook`,
/// `.cbtemplate`, or `.prism` archive without loading the full project document.
///
/// Returns `Ok(None)` when the ZIP archive is valid but contains no embedded preview entry.
///
/// # Errors
/// Returns [`FormatError`] when the archive exceeds [`MAX_THUMBNAIL_ARCHIVE_BYTES`], is
/// corrupt, or contains an invalid/oversized preview entry.
pub fn extract_embedded_preview_png_bytes(archive_bytes: &[u8], target_size: u32) -> Result<Option<Vec<u8>>, FormatError> {
    extract_embedded_preview_png_bytes_with_limits(archive_bytes, target_size, MAX_THUMBNAIL_ARCHIVE_BYTES)
}

/// Extract and downscale an embedded PNG preview from in-memory archive bytes using an
/// explicit `max_archive_bytes` limit.
///
/// # Errors
/// Returns [`FormatError`] when `archive_bytes` exceeds `max_archive_bytes`, is not a valid
/// ZIP archive, or contains an invalid/oversized preview entry.
pub fn extract_embedded_preview_png_bytes_with_limits(
    archive_bytes: &[u8],
    target_size: u32,
    max_archive_bytes: usize,
) -> Result<Option<Vec<u8>>, FormatError> {
    if archive_bytes.len() > max_archive_bytes {
        return Err(FormatError::FileTooLarge {
            path: String::from("<archive>"),
            actual_bytes: Some(archive_bytes.len() as u64),
            limit_bytes: max_archive_bytes,
        });
    }
    let limits = external_archive_zip_limits();
    let mut index = ZipIndex::from_bytes_with_options(archive_bytes, limits, ZipReadOptions::external_interop())?;
    let Some(preview_path) = select_preview_entry(index.entry_names()) else {
        return Ok(None);
    };
    let Some(raw_png) = index.read_entry_bounded(&preview_path, MAX_EMBEDDED_PREVIEW_BYTES as u64)? else {
        return Ok(None);
    };
    resize_png_to_thumbnail(&raw_png, target_size).map(Some)
}

/// Extract and downscale an embedded PNG preview directly from a regular archive file on disk
/// without loading the full archive or project document into memory.
///
/// Rejects symlinks, directories, FIFOs/pipes, and oversized files before opening.
/// Returns `Ok(None)` when the ZIP archive is valid but contains no embedded preview entry.
///
/// # Errors
/// Returns [`FormatError`] on non-regular/oversized files, corrupt ZIP structure, or
/// invalid/oversized embedded PNG payloads.
pub fn extract_embedded_preview_png_file(path: &Path, target_size: u32) -> Result<Option<Vec<u8>>, FormatError> {
    extract_embedded_preview_png_file_with_limits(path, target_size, MAX_THUMBNAIL_ARCHIVE_BYTES)
}

/// Extract and downscale an embedded PNG preview from `path` using an explicit
/// `max_archive_bytes` limit.
///
/// # Errors
/// Returns [`FormatError`] on non-regular/oversized files, corrupt ZIP structure, or
/// invalid/oversized embedded PNG payloads.
pub fn extract_embedded_preview_png_file_with_limits(
    path: &Path,
    target_size: u32,
    max_archive_bytes: usize,
) -> Result<Option<Vec<u8>>, FormatError> {
    let limits = external_archive_zip_limits();
    let mut index = ZipFileIndex::open_path_no_follow_with_options(path, limits, max_archive_bytes, ZipReadOptions::external_interop(), false)?;
    let Some(preview_path) = select_preview_entry(index.entry_names()) else {
        return Ok(None);
    };
    let Some(raw_png) = index.read_entry_bounded(&preview_path, MAX_EMBEDDED_PREVIEW_BYTES as u64)? else {
        return Ok(None);
    };
    resize_png_to_thumbnail(&raw_png, target_size).map(Some)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::codecs::png::PngEncoder;
    use image::{ColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage};

    use super::{
        DEFAULT_THUMBNAIL_SIZE, EMBEDDED_PREVIEW_PATH, MAX_EMBEDDED_PREVIEW_SIDE, MAX_THUMBNAIL_SIZE, MIN_THUMBNAIL_SIZE, clamp_thumbnail_size,
        extract_embedded_preview_png_bytes, extract_embedded_preview_png_file, extract_embedded_preview_png_file_with_limits,
        resize_png_to_thumbnail, scaled_thumbnail_dimensions, validate_embedded_preview_png,
    };
    use crate::error::FormatError;
    use crate::zip::ZipWriter;

    fn make_solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(width, height, Rgba(rgba));
        let mut out = Vec::new();
        PngEncoder::new(&mut out).write_image(img.as_raw(), width, height, ColorType::Rgba8.into()).expect("encode png");
        out
    }

    fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
        let decoder = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png).into_decoder().expect("decode header");
        decoder.dimensions()
    }

    #[test]
    fn clamp_thumbnail_size_bounds_low_and_high() {
        assert_eq!(clamp_thumbnail_size(0), MIN_THUMBNAIL_SIZE);
        assert_eq!(clamp_thumbnail_size(8), MIN_THUMBNAIL_SIZE);
        assert_eq!(clamp_thumbnail_size(16), 16);
        assert_eq!(clamp_thumbnail_size(DEFAULT_THUMBNAIL_SIZE), 256);
        assert_eq!(clamp_thumbnail_size(1024), MAX_THUMBNAIL_SIZE);
        assert_eq!(clamp_thumbnail_size(4096), MAX_THUMBNAIL_SIZE);
    }

    #[test]
    fn scaled_dimensions_preserve_aspect_without_upscaling() {
        assert_eq!(scaled_thumbnail_dimensions(800, 400, 256), (256, 128));
        assert_eq!(scaled_thumbnail_dimensions(400, 800, 256), (128, 256));
        assert_eq!(scaled_thumbnail_dimensions(120, 80, 256), (120, 80));
        assert_eq!(scaled_thumbnail_dimensions(2000, 10, 100), (100, 1));
    }

    #[test]
    fn extract_embedded_preview_from_curvebook_and_section_archives() {
        let png = make_solid_png(512, 256, [10, 80, 200, 255]);
        let mut cbk_zip = ZipWriter::new();
        cbk_zip.add_file(EMBEDDED_PREVIEW_PATH, png).unwrap();
        cbk_zip.add_file("manifest.json", b"{}".to_vec()).unwrap();
        let cbk_bytes = cbk_zip.finish().unwrap();

        let thumb = extract_embedded_preview_png_bytes(&cbk_bytes, 128).unwrap().expect("preview extracted");
        assert_eq!(png_dimensions(&thumb), (128, 64));

        // `.prism` archive with graphs/<uid>/preview.png and layouts/<uid>/preview.png prefers graph preview.
        let graph_png = make_solid_png(400, 200, [200, 20, 20, 255]);
        let layout_png = make_solid_png(200, 400, [20, 200, 20, 255]);
        let mut section_zip = ZipWriter::new();
        section_zip.add_file("layouts/l1/preview.png", layout_png).unwrap();
        section_zip.add_file("graphs/g1/preview.png", graph_png).unwrap();
        let section_bytes = section_zip.finish().unwrap();

        let section_thumb = extract_embedded_preview_png_bytes(&section_bytes, 100).unwrap().expect("section preview extracted");
        assert_eq!(png_dimensions(&section_thumb), (100, 50));

        // Archive without any preview returns Ok(None).
        let mut empty_zip = ZipWriter::new();
        empty_zip.add_file("document.json", b"{}".to_vec()).unwrap();
        let empty_bytes = empty_zip.finish().unwrap();
        assert!(extract_embedded_preview_png_bytes(&empty_bytes, 256).unwrap().is_none());
    }

    #[test]
    fn rejects_corrupt_and_oversized_embedded_previews() {
        // Non-PNG bytes
        let err = validate_embedded_preview_png(b"not a png").unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedFormat { .. }), "got {err:?}");

        // Corrupt PNG payload (valid signature, truncated body)
        let corrupt = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDRbroken";
        let err = resize_png_to_thumbnail(corrupt, 128).unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedFormat { .. }), "got {err:?}");

        // Oversized PNG header (> 4096 side) synthesized in minimal IHDR chunk
        let mut big_ihdr = make_solid_png(16, 16, [0, 0, 0, 255]);
        let over_side = (MAX_EMBEDDED_PREVIEW_SIDE + 1).to_be_bytes();
        big_ihdr[16..20].copy_from_slice(&over_side);
        let crc = crc32fast::hash(&big_ihdr[12..29]).to_be_bytes();
        big_ihdr[29..33].copy_from_slice(&crc);
        let err = validate_embedded_preview_png(&big_ihdr).unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedFormat { .. }), "got {err:?}");
    }

    #[test]
    fn file_extractor_rejects_oversized_and_non_regular_files() {
        let dir = std::env::temp_dir().join(format!("cb_thumb_unit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Directory is non-regular -> UnsafePath.
        let dir_err = extract_embedded_preview_png_file(&dir, 128).unwrap_err();
        assert!(matches!(dir_err, FormatError::UnsafePath { .. }), "got {dir_err:?}");

        // Valid file on disk works, and fails when max_archive_bytes is smaller than file size.
        let png = make_solid_png(64, 64, [10, 20, 30, 255]);
        let mut zw = ZipWriter::new();
        zw.add_file(EMBEDDED_PREVIEW_PATH, png).unwrap();
        let zip_bytes = zw.finish().unwrap();
        let file_path = dir.join("sample.curvebook");
        std::fs::write(&file_path, &zip_bytes).unwrap();

        let ok = extract_embedded_preview_png_file(&file_path, 32).unwrap().expect("thumb");
        assert_eq!(png_dimensions(&ok), (32, 32));

        let too_large = extract_embedded_preview_png_file_with_limits(&file_path, 32, 16).unwrap_err();
        assert!(matches!(too_large, FormatError::FileTooLarge { .. }), "got {too_large:?}");

        // Symlink (live or dangling) and empty path are rejected without following.
        assert!(matches!(extract_embedded_preview_png_file(std::path::Path::new(""), 32), Err(FormatError::UnsafePath { .. })));
        #[cfg(unix)]
        {
            let link_path = dir.join("link.curvebook");
            std::os::unix::fs::symlink(&file_path, &link_path).unwrap();
            let sym_err = extract_embedded_preview_png_file(&link_path, 32).unwrap_err();
            assert!(matches!(sym_err, FormatError::UnsafePath { .. }), "got {sym_err:?}");

            let dangling_path = dir.join("dangling.curvebook");
            std::os::unix::fs::symlink(dir.join("missing.curvebook"), &dangling_path).unwrap();
            let dangling_err = extract_embedded_preview_png_file(&dangling_path, 32).unwrap_err();
            assert!(matches!(dangling_err, FormatError::UnsafePath { .. }), "got {dangling_err:?}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_project_bytes_with_preview_is_backward_compatible_and_extractable() {
        let doc = curvebook_doc::ProjectDocument::new("Embedded Preview Roundtrip").unwrap();
        let preview = make_solid_png(300, 150, [40, 120, 220, 255]);
        let bytes = crate::archive::save_project_bytes_with_preview(&doc, Some(&preview)).unwrap();

        // Standard project reader opens cleanly and ignores the optional preview entry.
        let reopened = crate::archive::open_project_bytes(&bytes).unwrap();
        assert_eq!(reopened.title, "Embedded Preview Roundtrip");

        // Fast-path extractor reads and downscales the embedded preview.
        let extracted = extract_embedded_preview_png_bytes(&bytes, 120).unwrap().expect("preview present");
        assert_eq!(png_dimensions(&extracted), (120, 60));

        // Invalid preview bytes are rejected before writing.
        let err = crate::archive::save_project_bytes_with_preview(&doc, Some(b"not-a-png")).unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedFormat { .. }), "got {err:?}");
    }
}

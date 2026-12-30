//! Bounded, deterministic pure-Rust ZIP reader and writer built over `rawzip`, `flate2`, and `crc32fast`.
//!
//! Supports:
//! - Standard ZIP and ZIP64 reading per PKWARE `APPNOTE.TXT` §4.3.14–4.3.16 (ZIP64 EOCD record
//!   and locator) and §4.5.3 (`0x0001` ZIP64 extended information extra field), validating every
//!   entry against [`ZipLimits`] before allocating.
//! - Strict default reading (`ZipReadOptions::strict()`) for native `.curvebook`/`.cbtemplate`
//!   archives alongside [`ZipReadOptions::external_interop()`] for external archives (`\` -> `/`
//!   normalization, `./` dropping, post-normalization & optional case-folded collision rejection,
//!   and CP437 filename decoding per `APPNOTE.TXT` Appendix D / Unicode `CP437.TXT`).
//! - Lazy [`ZipIndex`] that parses only the central directory up front, decompresses entries on
//!   demand with CRC-32 verification and a cumulative budget of decoded bytes actually read, and
//!   exposes unread entry names and coarse name classes without decompressing them.

mod cp437;
mod index;
mod parse;
mod writer;

pub use index::{ZipArchive, ZipFileIndex, ZipIndex};
pub(crate) use parse::has_zip64_eocd_sentinel;
pub(crate) use writer::BorrowedZipWriter;
pub use writer::ZipWriter;

use std::io::Write;

pub use cp437::decode_cp437;

use crate::error::FormatError;

/// Default maximum entry count allowed in a single ZIP archive.
pub const MAX_ZIP_ENTRIES: usize = 4_096;

/// Default maximum cumulative uncompressed bytes allowed across all ZIP entries (128 MiB).
pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 128 * 1024 * 1024;

/// Default maximum uncompressed bytes allowed for any single ZIP entry (64 MiB).
pub const MAX_ZIP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum lazy ZIP central-directory entries allowed for external `.prism` archive imports.
///
/// External ID-indexed `.prism` archives store each table, replicate set, analysis, graph, and
/// preview in its own ZIP entry, so valid multi-study archives can exceed 10,000 entries. Because
/// [`ZipIndex`] reads entries lazily and enforces strict cumulative *decompressed* byte caps
/// ([`MAX_ZIP_UNCOMPRESSED_BYTES`] / [`MAX_ZIP_ENTRY_BYTES`]) plus per-project cell/sheet/dataset
/// limits, raising only the lazy entry-count cap for `.prism` preserves ZIP-bomb protection while
/// keeping native `.curvebook`/`.cbtemplate` [`ZipLimits::default`] (`4_096` entries) unchanged.
pub const MAX_ARCHIVE_ZIP_ENTRIES: usize = 32_768;

/// Default [`ZipLimits`] used for lazy external `.prism` archive imports and preview extraction.
#[must_use]
pub const fn external_archive_zip_limits() -> ZipLimits {
    ZipLimits {
        max_entries: MAX_ARCHIVE_ZIP_ENTRIES,
        max_total_uncompressed_bytes: crate::archive::MAX_ARCHIVE_UNCOMPRESSED_BYTES,
        max_entry_uncompressed_bytes: MAX_ZIP_ENTRY_BYTES,
    }
}

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
const FLAG_ENCRYPTED: u16 = 0x0001;
const FLAG_DATA_DESCRIPTOR: u16 = 0x0008;
const STREAM_VERIFY_SCRATCH_BYTES: usize = 16 * 1024;

/// Security and memory-safety bounds enforced when reading or writing ZIP archives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipLimits {
    pub max_entries: usize,
    pub max_total_uncompressed_bytes: u64,
    pub max_entry_uncompressed_bytes: u64,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_entries: MAX_ZIP_ENTRIES,
            max_total_uncompressed_bytes: MAX_ZIP_UNCOMPRESSED_BYTES,
            max_entry_uncompressed_bytes: MAX_ZIP_ENTRY_BYTES,
        }
    }
}

/// Options governing ZIP entry path normalization, filename decoding, and duplicate checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipReadOptions {
    /// Normalize `\` separators to `/` and drop `./` segments while retaining strict rejection of
    /// `..`, absolute paths, drive prefixes, and NUL bytes.
    pub normalize_separators_and_dot_segments: bool,
    /// When general-purpose bit 11 (UTF-8 flag) is unset and an entry name is not valid UTF-8,
    /// decode it as IBM Code Page 437 per PKWARE `APPNOTE.TXT` Appendix D (`CP437.TXT`).
    pub decode_cp437_filenames: bool,
    /// Reject normalized entry paths that collide under Unicode case-folding as
    /// [`FormatError::DuplicateEntry`].
    pub reject_case_folded_duplicates: bool,
}

impl Default for ZipReadOptions {
    fn default() -> Self {
        Self::strict()
    }
}

impl ZipReadOptions {
    /// Strict native archive policy used by `.curvebook` and `.cbtemplate` archives:
    /// UTF-8 entry names only, no backslashes, no `./` segments, case-sensitive uniqueness.
    #[must_use]
    pub const fn strict() -> Self {
        Self { normalize_separators_and_dot_segments: false, decode_cp437_filenames: false, reject_case_folded_duplicates: false }
    }

    /// Interoperability policy for external third-party ZIP containers:
    /// normalizes `\` to `/`, drops `./` segments, rejects post-normalization collisions as
    /// [`FormatError::DuplicateEntry`], and decodes non-UTF-8 entry names as CP437 when bit 11
    /// is unset. Strict rejection of `..`, absolute paths, drive prefixes, and NUL is preserved.
    #[must_use]
    pub const fn external_interop() -> Self {
        Self { normalize_separators_and_dot_segments: true, decode_cp437_filenames: true, reject_case_folded_duplicates: false }
    }

    /// Enable or disable case-folded collision detection (for archives using case-insensitive
    /// entry lookups).
    #[must_use]
    pub const fn with_reject_case_folded_duplicates(mut self, reject: bool) -> Self {
        self.reject_case_folded_duplicates = reject;
        self
    }
}

/// Coarse name-based classification of a ZIP entry for reporting unread/opaque entries without
/// decompressing their payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ZipEntryClass {
    Preview,
    Cache,
    Database,
    Other,
}

/// Classify a normalized ZIP entry path by name class (`Preview`, `Cache`, `Database`, `Other`).
#[must_use]
pub fn classify_zip_entry_name(path: &str) -> ZipEntryClass {
    let lower = path.to_ascii_lowercase();
    let trimmed = lower.trim_end_matches('/');
    let mut segments = trimmed.split('/');
    let mut last_seg = "";
    let mut has_db_dir = false;
    let mut has_cache_dir = false;
    let mut has_preview_dir = false;

    for seg in &mut segments {
        last_seg = seg;
        if matches!(seg, "db" | "database" | "databases") {
            has_db_dir = true;
        } else if matches!(seg, "cache" | "caches" | "__pycache__") {
            has_cache_dir = true;
        } else if matches!(seg, "preview" | "previews" | "thumbnail" | "thumbnails" | "thumb" | "thumbs" | "quicklook") {
            has_preview_dir = true;
        }
    }

    let (stem, ext) = last_seg.rsplit_once('.').map_or((last_seg, ""), |(s, e)| (s, e));
    if has_db_dir || matches!(ext, "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "ldb" | "wal" | "shm") {
        ZipEntryClass::Database
    } else if has_cache_dir || matches!(ext, "cache" | "tmp" | "bak") || stem.contains("cache") {
        ZipEntryClass::Cache
    } else if has_preview_dir || stem.contains("preview") || stem.contains("thumbnail") || stem.starts_with("thumb") {
        ZipEntryClass::Preview
    } else {
        ZipEntryClass::Other
    }
}

/// Metadata for a single ZIP central-directory entry inspected without decompressing its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntryInfo {
    pub path: String,
    pub is_dir: bool,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
}

/// Sanitize an archive-internal relative path under strict native rules, rejecting traversal
/// (`..`), absolute paths, backslashes, `./` segments, drive prefixes, and NUL bytes.
pub fn sanitize_zip_path(raw: &str) -> Result<String, FormatError> {
    sanitize_zip_path_with_options(raw, ZipReadOptions::strict())
}

/// Sanitize (and optionally normalize under [`ZipReadOptions::external_interop`]) an archive
/// entry path.
pub fn sanitize_zip_path_with_options(raw: &str, options: ZipReadOptions) -> Result<String, FormatError> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    if !options.normalize_separators_and_dot_segments {
        return sanitize_zip_path_strict(raw);
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }

    let normalized: String = raw.chars().map(|ch| if ch == '\\' { '/' } else { ch }).collect();
    let is_dir = normalized.ends_with('/');
    let trimmed = normalized.trim_suffix('/');
    if trimmed.is_empty() {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }

    let parts: Vec<&str> = trimmed.split('/').collect();
    let last_idx = parts.len().saturating_sub(1);
    let mut clean_parts: Vec<&str> = Vec::with_capacity(parts.len());

    for (idx, &seg) in parts.iter().enumerate() {
        if seg.is_empty() || seg == ".." {
            return Err(FormatError::UnsafePath { path: raw.to_owned() });
        }
        if seg == "." {
            // Only drop `./` segments (interior or followed by trailing `/`); reject bare trailing `a/.`.
            if idx == last_idx && !is_dir {
                return Err(FormatError::UnsafePath { path: raw.to_owned() });
            }
            continue;
        }
        if clean_parts.is_empty() && seg.contains(':') {
            return Err(FormatError::UnsafePath { path: raw.to_owned() });
        }
        clean_parts.push(seg);
    }

    if clean_parts.is_empty() {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    let joined = clean_parts.join("/");
    Ok(if is_dir { format!("{joined}/") } else { joined })
}

fn sanitize_zip_path_strict(raw: &str) -> Result<String, FormatError> {
    if raw.contains('\\') || raw.starts_with('/') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    let is_dir = raw.ends_with('/');
    let trimmed = raw.trim_suffix('/');
    if trimmed.is_empty() {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    for (idx, seg) in trimmed.split('/').enumerate() {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(FormatError::UnsafePath { path: raw.to_owned() });
        }
        if idx == 0 && seg.contains(':') {
            return Err(FormatError::UnsafePath { path: raw.to_owned() });
        }
    }
    Ok(if is_dir { format!("{trimmed}/") } else { trimmed.to_owned() })
}

/// Sink [`Write`] adapter that counts bytes written without allocating and fails closed once
/// `max_bytes` (or `u64::MAX` overflow) would be exceeded.
pub struct BoundedByteCounter {
    written: u64,
    max_bytes: u64,
    exceeded: bool,
}

impl BoundedByteCounter {
    #[must_use]
    pub const fn new(max_bytes: u64) -> Self {
        Self { written: 0, max_bytes, exceeded: false }
    }

    #[must_use]
    pub const fn written(&self) -> u64 {
        self.written
    }

    #[must_use]
    pub const fn exceeded(&self) -> bool {
        self.exceeded
    }
}

impl Write for BoundedByteCounter {
    #[inline]
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let Some(next) = self.written.checked_add(data.len() as u64) else {
            self.exceeded = true;
            return Err(std::io::Error::other("bounded byte counter overflow"));
        };
        if next > self.max_bytes {
            self.exceeded = true;
            return Err(std::io::Error::other("bounded byte limit exceeded"));
        }
        self.written = next;
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::collections::BTreeMap;

    use rawzip::{CompressionMethod, ZipArchiveWriter};

    use super::*;

    #[test]
    fn precompressed_image_entries_use_method_stored() -> Result<(), FormatError> {
        let compressible = vec![b'A'; 4096];
        let mut writer = ZipWriter::new();
        for name in ["assets/a.png", "assets/b.JPG", "assets/c.jpeg", "assets/d.webp", "assets/e.GIF", "manifest.json", "dir.png/data.csv"] {
            writer.add_file(name, compressible.clone())?;
        }
        let archive_bytes = writer.finish()?;
        let index = ZipIndex::from_bytes(&archive_bytes)?;

        for stored_name in ["assets/a.png", "assets/b.JPG", "assets/c.jpeg", "assets/d.webp", "assets/e.GIF"] {
            let info = index.entry_info(stored_name).ok_or_else(|| FormatError::InvalidZip { reason: format!("missing {stored_name}") })?;
            assert_eq!(info.method, METHOD_STORED, "{stored_name} should use METHOD_STORED");
            assert_eq!(info.compressed_size, info.uncompressed_size);
        }
        for deflated_name in ["manifest.json", "dir.png/data.csv"] {
            let info = index.entry_info(deflated_name).ok_or_else(|| FormatError::InvalidZip { reason: format!("missing {deflated_name}") })?;
            assert_eq!(info.method, METHOD_DEFLATE, "{deflated_name} should use METHOD_DEFLATE");
            assert!(info.compressed_size < info.uncompressed_size);
        }

        let decoded = ZipArchive::from_bytes(&archive_bytes)?;
        for name in ["assets/a.png", "assets/b.JPG", "assets/c.jpeg", "assets/d.webp", "assets/e.GIF", "manifest.json", "dir.png/data.csv"] {
            assert_eq!(decoded.get(name), Some(compressible.as_slice()));
        }
        Ok(())
    }

    #[test]
    fn always_deflate_uses_method_deflate_for_png_and_incompressible_entries() -> Result<(), FormatError> {
        let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
        let tiny_bytes = b"hi".to_vec();
        let mut writer = ZipWriter::new().with_always_deflate();
        writer.add_file("ppt/media/image1.png", png_bytes.clone())?;
        writer.add_file("tiny.txt", tiny_bytes.clone())?;
        let archive_bytes = writer.finish()?;
        let index = ZipIndex::from_bytes(&archive_bytes)?;

        for name in ["ppt/media/image1.png", "tiny.txt"] {
            let info = index.entry_info(name).ok_or_else(|| FormatError::InvalidZip { reason: format!("missing {name}") })?;
            assert_eq!(info.method, METHOD_DEFLATE, "{name} must use METHOD_DEFLATE when always_deflate is enabled");
        }
        let decoded = ZipArchive::from_bytes(&archive_bytes)?;
        assert_eq!(decoded.get("ppt/media/image1.png"), Some(png_bytes.as_slice()));
        assert_eq!(decoded.get("tiny.txt"), Some(tiny_bytes.as_slice()));
        Ok(())
    }

    #[test]
    fn comment_fallback_reaches_eager_lazy_and_metadata_peek() -> Result<(), FormatError> {
        let mut writer = ZipWriter::new();
        writer.add_file("manifest.json", b"{\"schema_version\":1}".to_vec())?;
        let mut bytes = writer.finish()?;

        // Append a trailing archive comment containing a false EOCD signature (`PK\x05\x06`).
        let mut fake_eocd = Vec::with_capacity(32);
        fake_eocd.extend_from_slice(b"note:");
        fake_eocd.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
        for v in [1_u16, 0, 1, 1] {
            fake_eocd.extend_from_slice(&v.to_le_bytes());
        }
        fake_eocd.extend_from_slice(&[0_u8; 10]);

        let eocd_comment_len_offset = bytes.len() - 2;
        bytes[eocd_comment_len_offset..].copy_from_slice(&(fake_eocd.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&fake_eocd);

        let expected = b"{\"schema_version\":1}".as_slice();
        assert_eq!(ZipArchive::from_bytes(&bytes)?.get("manifest.json"), Some(expected));

        let mut index = ZipIndex::from_bytes(&bytes)?;
        assert_eq!(index.read_entry("manifest.json")?.as_deref(), Some(expected));

        let mut peeked = BTreeMap::new();
        ZipArchive::visit_named_entries_streaming(&bytes, &[("manifest.json", 4096)], 4096, |name, reader| {
            let mut buf = Vec::new();
            reader.read_to_end(&mut buf)?;
            peeked.insert(name.to_owned(), buf);
            Ok(())
        })?;
        assert_eq!(peeked.get("manifest.json").map(Vec::as_slice), Some(expected));

        let tmp_path = std::env::temp_dir().join(format!("curvebook-zip-comment-fallback-{}.zip", std::process::id()));
        std::fs::write(&tmp_path, &bytes)?;
        let mut file_index = ZipFileIndex::open_path(&tmp_path, ZipLimits::default(), bytes.len() + 1024)?;
        assert_eq!(file_index.read_entry("manifest.json")?.as_deref(), Some(expected));
        file_index.verify_unread_entries_streaming()?;
        let _ = std::fs::remove_file(&tmp_path);
        Ok(())
    }

    #[test]
    fn zip_archive_take_transfers_ownership_without_cloning() -> Result<(), FormatError> {
        let mut writer = ZipWriter::new();
        writer.add_file("assets/a.png", vec![1, 2, 3, 4])?;
        writer.add_file("manifest.json", b"{}".to_vec())?;
        let bytes = writer.finish()?;

        let mut archive = ZipArchive::from_bytes(&bytes)?;
        assert_eq!(archive.len(), 2);
        let taken = archive.take("assets/a.png");
        assert_eq!(taken.as_deref(), Some([1_u8, 2, 3, 4].as_slice()));
        assert!(archive.get("assets/a.png").is_none());
        assert!(archive.take("assets/a.png").is_none());
        assert_eq!(archive.len(), 1);
        Ok(())
    }

    #[test]
    fn zip_index_strict_budget_and_streaming_unread_verification() -> Result<(), FormatError> {
        let mut writer = ZipWriter::new();
        writer.add_file("a.txt", vec![b'a'; 2048])?;
        writer.add_file("b.txt", vec![b'b'; 2048])?;
        let bytes = writer.finish()?;

        // Declared cumulative size (4096) exceeds tight 3000-byte total budget -> rejected up front.
        let tight = ZipLimits { max_entries: 16, max_total_uncompressed_bytes: 3000, max_entry_uncompressed_bytes: 4096 };
        assert!(matches!(ZipIndex::from_bytes_strict_budget(&bytes, tight), Err(FormatError::ZipBomb { .. })));

        // Within budget: reading `a.txt` and stream-verifying unread `b.txt` succeeds and charges both.
        let ok_limits = ZipLimits { max_entries: 16, max_total_uncompressed_bytes: 4096, max_entry_uncompressed_bytes: 4096 };
        let mut index = ZipIndex::from_bytes_strict_budget(&bytes, ok_limits)?;
        assert_eq!(index.read_entry("a.txt")?.map(|v| v.len()), Some(2048));
        assert!(!index.is_read("b.txt"));
        index.verify_unread_entries_streaming()?;
        assert!(index.is_read("b.txt"));
        assert_eq!(index.bytes_read(), 4096);

        // File-backed index enforces max_file_bytes before indexing.
        let tmp_path = std::env::temp_dir().join(format!("curvebook-zip-file-limit-{}.zip", std::process::id()));
        std::fs::write(&tmp_path, &bytes)?;
        assert!(matches!(ZipFileIndex::open_path(&tmp_path, ok_limits, 16), Err(FormatError::FileTooLarge { .. })));
        assert!(matches!(ZipFileIndex::open_path(&tmp_path, tight, bytes.len() + 64), Err(FormatError::ZipBomb { .. })));
        let mut file_idx = ZipFileIndex::open_path(&tmp_path, ok_limits, bytes.len() + 64)?;
        assert_eq!(file_idx.read_entry("a.txt")?.map(|v| v.len()), Some(2048));
        file_idx.verify_unread_entries_streaming()?;
        let _ = std::fs::remove_file(&tmp_path);
        Ok(())
    }

    #[test]
    fn visit_named_entries_streaming_enforces_entry_count_and_cumulative_budget() -> Result<(), FormatError> {
        // 1. Archive with > MAX_ZIP_ENTRIES central-directory entries is rejected with ZipBomb.
        let mut many_bytes = Vec::new();
        let mut raw_writer = ZipArchiveWriter::new(&mut many_bytes);
        for idx in 0..=MAX_ZIP_ENTRIES {
            let name = format!("f{idx}.txt");
            let (mut entry, config) = raw_writer
                .new_file(name.as_str())
                .compression_method(CompressionMethod::STORE)
                .start()
                .map_err(|err| FormatError::InvalidZip { reason: err.to_string() })?;
            let mut w = config.wrap(&mut entry);
            w.write_all(b"x")?;
            let (_, desc) = w.finish().map_err(|err| FormatError::InvalidZip { reason: err.to_string() })?;
            entry.finish(desc).map_err(|err| FormatError::InvalidZip { reason: err.to_string() })?;
        }
        raw_writer.finish().map_err(|err| FormatError::InvalidZip { reason: err.to_string() })?;

        assert!(matches!(
            ZipArchive::visit_named_entries_streaming(&many_bytes, &[("f0.txt", 4096)], 4096, |_, _| Ok(())),
            Err(FormatError::ZipBomb { .. })
        ));

        // 2. Cumulative budget across multiple selected names caps total decoded bytes.
        let mut writer = ZipWriter::new();
        writer.add_file("a.json", vec![b' '; 1000])?;
        writer.add_file("b.json", vec![b' '; 1000])?;
        let multi_bytes = writer.finish()?;

        let mut visited = BTreeMap::new();
        ZipArchive::visit_named_entries_streaming(&multi_bytes, &[("a.json", 1500), ("b.json", 1500)], 1500, |name, reader| {
            let mut buf = Vec::new();
            reader.read_to_end(&mut buf)?;
            visited.insert(name.to_owned(), buf);
            Ok(())
        })?;
        let total_decoded: usize = visited.values().map(Vec::len).sum();
        assert_eq!(visited.len(), 1, "second entry must be skipped once cumulative budget is exhausted");
        assert!(total_decoded <= 1500, "cumulative decoded bytes {total_decoded} exceeded budget 1500");

        // 3. `read_entry_bounded` on ZipIndex and ZipFileIndex enforces tighter per-entry caps before decompressing.
        let mut index = ZipIndex::from_bytes(&multi_bytes)?;
        assert!(matches!(index.read_entry_bounded("a.json", 512), Err(FormatError::ZipBomb { .. })));
        assert_eq!(index.read_entry_bounded("a.json", 1000)?.map(|v| v.len()), Some(1000));

        let tmp_path = std::env::temp_dir().join(format!("curvebook-zip-bounded-entry-{}.zip", std::process::id()));
        std::fs::write(&tmp_path, &multi_bytes)?;
        let mut file_index = ZipFileIndex::open_path(&tmp_path, ZipLimits::default(), multi_bytes.len() + 64)?;
        assert!(matches!(file_index.read_entry_bounded("a.json", 512), Err(FormatError::ZipBomb { .. })));
        assert_eq!(file_index.read_entry_bounded("a.json", 1000)?.map(|v| v.len()), Some(1000));
        let _ = std::fs::remove_file(&tmp_path);
        Ok(())
    }

    #[test]
    fn borrowed_zip_writer_with_precomputed_crc_matches_zip_writer_byte_for_byte() -> Result<(), FormatError> {
        let png_payload: Vec<u8> = (0_u32..4096).map(|i| ((i.wrapping_mul(31) ^ (i >> 3)) & 0xFF) as u8).collect();
        let tiny_incompressible = b"xyz".to_vec();
        let doc_payload = "{\"schema_version\":10,\"title\":\"Parity\"}".repeat(64).into_bytes();
        let csv_payload = "X,Y\n1,2\n3,4\n".repeat(128).into_bytes();
        let manifest_payload = b"{\"format\":\"curvebook-archive\"}".to_vec();

        let mut owned_writer = ZipWriter::new();
        owned_writer.add_dir("empty")?;
        owned_writer.add_file("assets/photo.png", png_payload.clone())?;
        owned_writer.add_file("tiny.bin", tiny_incompressible.clone())?;
        owned_writer.add_file("document.json", doc_payload.clone())?;
        owned_writer.add_file("sheets/a.csv", csv_payload.clone())?;
        owned_writer.add_file("manifest.json", manifest_payload.clone())?;
        let owned_bytes = owned_writer.finish()?;

        let mut borrowed_writer = BorrowedZipWriter::with_limits(ZipLimits::default());
        borrowed_writer.add_dir("empty")?;
        borrowed_writer.add_entry("assets/photo.png", Cow::Borrowed(&png_payload), Some(crc32fast::hash(&png_payload)))?;
        borrowed_writer.add_entry("tiny.bin", Cow::Borrowed(&tiny_incompressible), Some(crc32fast::hash(&tiny_incompressible)))?;
        borrowed_writer.add_entry("document.json", Cow::Borrowed(&doc_payload), Some(crc32fast::hash(&doc_payload)))?;
        borrowed_writer.add_entry("sheets/a.csv", Cow::Borrowed(&csv_payload), Some(crc32fast::hash(&csv_payload)))?;
        borrowed_writer.add_entry("manifest.json", Cow::Borrowed(&manifest_payload), None)?;
        let borrowed_bytes = borrowed_writer.finish()?;

        assert_eq!(borrowed_bytes, owned_bytes, "precomputed-CRC borrowed ZIP must be byte-identical to standard ZipWriter");

        let index = ZipIndex::from_bytes(&borrowed_bytes)?;
        assert_eq!(index.entry_info("assets/photo.png").map(|i| (i.method, i.crc32)), Some((METHOD_STORED, crc32fast::hash(&png_payload))));
        assert_eq!(index.entry_info("tiny.bin").map(|i| (i.method, i.crc32)), Some((METHOD_STORED, crc32fast::hash(&tiny_incompressible))));
        assert_eq!(index.entry_info("document.json").map(|i| (i.method, i.crc32)), Some((METHOD_DEFLATE, crc32fast::hash(&doc_payload))));
        assert_eq!(index.entry_info("sheets/a.csv").map(|i| (i.method, i.crc32)), Some((METHOD_DEFLATE, crc32fast::hash(&csv_payload))));
        assert_eq!(index.entry_info("manifest.json").map(|i| i.crc32), Some(crc32fast::hash(&manifest_payload)));

        let decoded = ZipArchive::from_bytes(&borrowed_bytes)?;
        assert_eq!(decoded.get("assets/photo.png"), Some(png_payload.as_slice()));
        assert_eq!(decoded.get("document.json"), Some(doc_payload.as_slice()));
        assert_eq!(decoded.get("sheets/a.csv"), Some(csv_payload.as_slice()));
        assert_eq!(decoded.get("manifest.json"), Some(manifest_payload.as_slice()));
        Ok(())
    }
}

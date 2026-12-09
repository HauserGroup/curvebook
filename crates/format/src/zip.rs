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

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use rawzip::{
    CompressionMethod, Crc32Option, DataDescriptorOutput, FileReader, RECOMMENDED_BUFFER_SIZE, ReaderAt, ZipArchive as RawZipArchive,
    ZipArchiveEntryWayfinder, ZipArchiveWriter, ZipFileHeaderRecord, ZipLocator, ZipSliceArchive,
};

pub use cp437::decode_cp437;

use cp437::decode_zip_entry_name;

use crate::error::FormatError;

/// Default maximum entry count allowed in a single ZIP archive.
pub const MAX_ZIP_ENTRIES: usize = 4_096;

/// Default maximum cumulative uncompressed bytes allowed across all ZIP entries (128 MiB).
pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 128 * 1024 * 1024;

/// Default maximum uncompressed bytes allowed for any single ZIP entry (64 MiB).
pub const MAX_ZIP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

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
    let trimmed = normalized.strip_suffix('/').unwrap_or(&normalized);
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
    let trimmed = raw.strip_suffix('/').unwrap_or(raw);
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

#[derive(Debug)]
struct ZipEntryPayload<'a> {
    data: Cow<'a, [u8]>,
    precomputed_crc32: Option<u32>,
}

/// Internal zero-copy deterministic ZIP archive builder accepting borrowed payloads and optional
/// precomputed CRC-32 checksums, writing entries sorted lexicographically by path.
#[derive(Debug, Default)]
pub(crate) struct BorrowedZipWriter<'a> {
    entries: BTreeMap<String, ZipEntryPayload<'a>>,
    total_uncompressed: u64,
    limits: ZipLimits,
}

impl<'a> BorrowedZipWriter<'a> {
    #[must_use]
    pub(crate) fn with_limits(limits: ZipLimits) -> Self {
        Self { entries: BTreeMap::new(), total_uncompressed: 0, limits }
    }

    pub(crate) fn add_dir(&mut self, path: &str) -> Result<(), FormatError> {
        let with_slash = if path.ends_with('/') { path.to_owned() } else { format!("{path}/") };
        let clean = sanitize_zip_path(&with_slash)?;
        let file_key = clean.trim_end_matches('/');
        if self.entries.contains_key(file_key) {
            return Err(FormatError::DuplicateEntry { path: clean });
        }
        if self.entries.contains_key(&clean) {
            return Ok(());
        }
        if self.entries.len() >= self.limits.max_entries {
            return Err(FormatError::ZipBomb { reason: format!("entry count exceeds limit {}", self.limits.max_entries) });
        }
        self.entries.insert(clean, ZipEntryPayload { data: Cow::Borrowed(&[]), precomputed_crc32: None });
        Ok(())
    }

    pub(crate) fn add_entry(&mut self, path: &str, data: Cow<'a, [u8]>, precomputed_crc32: Option<u32>) -> Result<(), FormatError> {
        let clean = sanitize_zip_path(path)?;
        if clean.ends_with('/') {
            return Err(FormatError::UnsafePath { path: path.to_owned() });
        }
        let dir_key = format!("{clean}/");
        if self.entries.contains_key(&clean) || self.entries.contains_key(&dir_key) {
            return Err(FormatError::DuplicateEntry { path: clean });
        }
        if self.entries.len() >= self.limits.max_entries {
            return Err(FormatError::ZipBomb { reason: format!("entry count exceeds limit {}", self.limits.max_entries) });
        }
        let len = data.len() as u64;
        if len > self.limits.max_entry_uncompressed_bytes {
            return Err(FormatError::ZipBomb { reason: format!("entry `{clean}` size {len} exceeds limit") });
        }
        let next_total = self
            .total_uncompressed
            .checked_add(len)
            .ok_or_else(|| FormatError::ZipBomb { reason: String::from("total uncompressed size overflow") })?;
        if next_total > self.limits.max_total_uncompressed_bytes {
            return Err(FormatError::ZipBomb { reason: String::from("cumulative uncompressed bytes exceed limit") });
        }
        self.total_uncompressed = next_total;
        self.entries.insert(clean, ZipEntryPayload { data, precomputed_crc32 });
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, FormatError> {
        if self.entries.len() > usize::from(u16::MAX) {
            return Err(FormatError::ZipBomb { reason: String::from("entry count exceeds u16 ZIP limit") });
        }
        let mut out = Vec::new();
        let mut archive = ZipArchiveWriter::new(&mut out);

        for (name, payload) in &self.entries {
            if u16::try_from(name.len()).is_err() {
                return Err(FormatError::UnsafePath { path: name.clone() });
            }
            if name.ends_with('/') {
                archive
                    .new_dir(name.as_str())
                    .unix_permissions(0o040_755)
                    .create()
                    .map_err(|err| FormatError::InvalidZip { reason: format!("write directory `{name}`: {err}") })?;
                continue;
            }
            let raw = payload.data.as_ref();
            let deflated = prepare_entry_payload(name, raw)?;
            let method = if deflated.is_some() { CompressionMethod::DEFLATE } else { CompressionMethod::STORE };
            let crc_option = payload.precomputed_crc32.map_or(Crc32Option::Calculate, Crc32Option::Custom);
            let (mut entry, config) = archive
                .new_file(name.as_str())
                .compression_method(method)
                .crc32(crc_option)
                .start()
                .map_err(|err| FormatError::InvalidZip { reason: format!("start entry `{name}`: {err}") })?;
            if let Some(compressed) = deflated {
                let crc = payload.precomputed_crc32.unwrap_or_else(|| crc32fast::hash(raw));
                entry.write_all(&compressed)?;
                let desc = DataDescriptorOutput::new(crc, raw.len() as u64);
                entry.finish(desc).map_err(|err| FormatError::InvalidZip { reason: format!("close entry `{name}`: {err}") })?;
            } else {
                let mut writer = config.wrap(&mut entry);
                writer.write_all(raw)?;
                let (_, desc) = writer.finish().map_err(|err| FormatError::InvalidZip { reason: format!("finish entry `{name}`: {err}") })?;
                entry.finish(desc).map_err(|err| FormatError::InvalidZip { reason: format!("close entry `{name}`: {err}") })?;
            }
        }

        archive.finish().map_err(|err| FormatError::InvalidZip { reason: format!("finish ZIP archive: {err}") })?;
        Ok(out)
    }
}

/// Deterministic ZIP archive builder writing entries sorted lexicographically by path.
#[derive(Debug, Default)]
pub struct ZipWriter {
    inner: BorrowedZipWriter<'static>,
}

impl ZipWriter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_limits(limits: ZipLimits) -> Self {
        Self { inner: BorrowedZipWriter::with_limits(limits) }
    }

    /// Add an explicit empty directory entry (ending with `/`) to the archive.
    ///
    /// Adding an already-registered directory entry is a deterministic no-op.
    pub fn add_dir(&mut self, path: &str) -> Result<(), FormatError> {
        self.inner.add_dir(path)
    }

    /// Add a file entry to the archive, rejecting unsafe paths, duplicates, and limit violations.
    pub fn add_file(&mut self, path: &str, data: Vec<u8>) -> Result<(), FormatError> {
        self.inner.add_entry(path, Cow::Owned(data), None)
    }

    /// Serialize all queued entries into a deterministic ZIP byte buffer.
    pub fn finish(self) -> Result<Vec<u8>, FormatError> {
        self.inner.finish()
    }
}

fn is_precompressed_asset_name(name: &str) -> bool {
    let file_name = name.rsplit_once('/').map_or(name, |(_, file)| file);
    let Some((_, ext)) = file_name.rsplit_once('.') else {
        return false;
    };
    ext.eq_ignore_ascii_case("png")
        || ext.eq_ignore_ascii_case("jpg")
        || ext.eq_ignore_ascii_case("jpeg")
        || ext.eq_ignore_ascii_case("webp")
        || ext.eq_ignore_ascii_case("gif")
}

fn prepare_entry_payload(name: &str, raw: &[u8]) -> Result<Option<Vec<u8>>, FormatError> {
    if is_precompressed_asset_name(name) {
        return Ok(None);
    }
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(raw)?;
    let deflated = encoder.finish()?;
    Ok((deflated.len() < raw.len()).then_some(deflated))
}

/// Decoded in-memory ZIP archive with pre-verified CRC-32 and security bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipArchive {
    entries: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, Clone)]
struct ParsedCdEntry {
    path: String,
    is_dir: bool,
    flags: u16,
    method: u16,
    crc: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    wayfinder: ZipArchiveEntryWayfinder,
}

impl ParsedCdEntry {
    fn to_info(&self) -> ZipEntryInfo {
        ZipEntryInfo {
            path: self.path.clone(),
            is_dir: self.is_dir,
            method: self.method,
            crc32: self.crc,
            compressed_size: self.compressed_size,
            uncompressed_size: self.uncompressed_size,
        }
    }
}

impl ZipArchive {
    /// Parse and decompress a ZIP archive from raw bytes using [`ZipLimits::default`] and strict
    /// native path rules.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FormatError> {
        Self::from_bytes_with_options(bytes, ZipLimits::default(), ZipReadOptions::strict())
    }

    /// Parse and decompress a ZIP archive enforcing explicit [`ZipLimits`] and strict native path
    /// rules.
    pub fn from_bytes_with_limits(bytes: &[u8], limits: ZipLimits) -> Result<Self, FormatError> {
        Self::from_bytes_with_options(bytes, limits, ZipReadOptions::strict())
    }

    /// Parse and decompress a ZIP archive enforcing explicit [`ZipLimits`] and [`ZipReadOptions`].
    pub fn from_bytes_with_options(bytes: &[u8], limits: ZipLimits, options: ZipReadOptions) -> Result<Self, FormatError> {
        let raw_archive = open_raw_archive_with_comment_fallback(bytes, Some(limits.max_entries))?;
        let cd_entries = parse_central_directory(&raw_archive, limits, options, true)?;

        let mut remaining_budget = limits.max_total_uncompressed_bytes;
        let mut entries = BTreeMap::new();
        for cd in cd_entries {
            if cd.is_dir {
                continue;
            }
            let payload = read_and_verify_entry(&raw_archive, &cd, remaining_budget, limits.max_entry_uncompressed_bytes)?;
            remaining_budget = remaining_budget.saturating_sub(payload.len() as u64);
            entries.insert(cd.path, payload);
        }
        Ok(Self { entries })
    }

    /// Borrow decompressed bytes for `path`.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.entries.get(path).map(Vec::as_slice)
    }

    /// Remove and return owned decompressed bytes for `path` without cloning.
    #[must_use]
    pub fn take(&mut self, path: &str) -> Option<Vec<u8>> {
        self.entries.remove(path)
    }

    /// Borrow decompressed UTF-8 text for `path`, if valid UTF-8.
    pub fn get_utf8(&self, path: &str) -> Result<Option<&str>, FormatError> {
        let Some(bytes) = self.get(path) else {
            return Ok(None);
        };
        let text =
            std::str::from_utf8(bytes).map_err(|err| FormatError::InvalidZip { reason: format!("entry `{path}` is not valid UTF-8: {err}") })?;
        Ok(Some(text))
    }

    /// Iterate over `(path, bytes)` entries in deterministic sorted order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_slice()))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Best-effort bounded read of only `names` from `bytes`, enforcing [`MAX_ZIP_ENTRIES`] on
    /// central-directory iteration and a cumulative uncompressed budget (`max_entry_bytes`) across
    /// all decoded entries so selecting multiple names cannot multiply memory usage.
    pub fn peek_named_entries_bounded(bytes: &[u8], names: &[&str], max_entry_bytes: u64) -> Result<BTreeMap<String, Vec<u8>>, FormatError> {
        let raw_archive = open_raw_archive_with_comment_fallback(bytes, Some(MAX_ZIP_ENTRIES))?;
        let mut out = BTreeMap::new();
        let mut iter = raw_archive.entries();
        let mut unsupported_compression: Option<FormatError> = None;
        let mut entry_count = 0_usize;
        let mut remaining_total_bytes = max_entry_bytes;

        while let Some(header) = iter.next_entry().map_err(|err| FormatError::InvalidZip { reason: format!("central directory error: {err}") })? {
            entry_count += 1;
            if entry_count > MAX_ZIP_ENTRIES {
                return Err(FormatError::ZipBomb { reason: format!("archive entry count exceeds limit {MAX_ZIP_ENTRIES}") });
            }
            let flags = header.flags().bits();
            if (flags & FLAG_ENCRYPTED) != 0 {
                return Err(FormatError::UnsupportedFormat { reason: String::from("encrypted ZIP entries are not supported") });
            }
            let name_bytes = header.file_path().as_bytes();
            let method = header.compression_method().as_u16();
            if let Ok(raw_name) = std::str::from_utf8(name_bytes)
                && let Ok(clean) = sanitize_zip_path(raw_name)
            {
                let is_dir = raw_name.ends_with('/');
                if !is_dir && method != METHOD_STORED && method != METHOD_DEFLATE {
                    unsupported_compression.get_or_insert_with(|| FormatError::UnsupportedCompression { entry: clean.clone(), method });
                }
                if !is_dir && names.contains(&clean.as_str()) && header.uncompressed_size_hint() <= remaining_total_bytes {
                    let cd = ParsedCdEntry {
                        path: clean.clone(),
                        is_dir: false,
                        flags,
                        method,
                        crc: header.crc32(),
                        compressed_size: header.compressed_size_hint(),
                        uncompressed_size: header.uncompressed_size_hint(),
                        wayfinder: header.wayfinder(),
                    };
                    match read_and_verify_entry(&raw_archive, &cd, remaining_total_bytes, remaining_total_bytes) {
                        Ok(payload) => {
                            remaining_total_bytes = remaining_total_bytes.saturating_sub(payload.len() as u64);
                            out.insert(clean, payload);
                        }
                        Err(err @ FormatError::UnsupportedCompression { .. }) => {
                            unsupported_compression.get_or_insert(err);
                        }
                        Err(_) => {}
                    }
                }
            } else if !name_bytes.ends_with(b"/") && method != METHOD_STORED && method != METHOD_DEFLATE {
                unsupported_compression
                    .get_or_insert_with(|| FormatError::UnsupportedCompression { entry: String::from_utf8_lossy(name_bytes).into_owned(), method });
            }
        }
        if let Some(err) = unsupported_compression {
            return Err(err);
        }
        Ok(out)
    }

    /// Best-effort bounded streaming visitor over selected `targets` (`(path, max_entry_bytes)`)
    /// from `bytes` without materializing full entry payloads in memory.
    ///
    /// Enforces [`MAX_ZIP_ENTRIES`] on central-directory iteration, rejects encrypted entries,
    /// tracks [`FormatError::UnsupportedCompression`], and streams each matching `METHOD_STORED`
    /// or `METHOD_DEFLATE` entry directly into `visitor` through a bounded
    /// `Read::take(effective_cap)` while deducting actual bytes read from `max_total_bytes`.
    pub(crate) fn visit_named_entries_streaming<F>(
        bytes: &[u8],
        targets: &[(&str, u64)],
        max_total_bytes: u64,
        mut visitor: F,
    ) -> Result<(), FormatError>
    where
        F: FnMut(&str, &mut dyn Read) -> Result<(), FormatError>,
    {
        // Do not reject `entries_hint() > MAX_ZIP_ENTRIES` before scanning: a future-release
        // archive with more than `MAX_ZIP_ENTRIES` sheets still places `document.json` /
        // `manifest.json` early in the sorted central directory (`rv_07`), so visiting targets
        // while bounding the scan to `MAX_ZIP_ENTRIES` catches newer `schema_version` first.
        let raw_archive = open_raw_archive_with_comment_fallback(bytes, None)?;
        let mut iter = raw_archive.entries();
        let mut unsupported_compression: Option<FormatError> = None;
        let mut entry_count = 0_usize;
        let mut remaining_total_bytes = max_total_bytes;

        while let Some(header) = iter.next_entry().map_err(|err| FormatError::InvalidZip { reason: format!("central directory error: {err}") })? {
            entry_count += 1;
            if entry_count > MAX_ZIP_ENTRIES {
                return Err(FormatError::ZipBomb { reason: format!("archive entry count exceeds limit {MAX_ZIP_ENTRIES}") });
            }
            let flags = header.flags().bits();
            if (flags & FLAG_ENCRYPTED) != 0 {
                return Err(FormatError::UnsupportedFormat { reason: String::from("encrypted ZIP entries are not supported") });
            }
            let name_bytes = header.file_path().as_bytes();
            let method = header.compression_method().as_u16();
            if let Ok(raw_name) = std::str::from_utf8(name_bytes)
                && let Ok(clean) = sanitize_zip_path(raw_name)
            {
                let is_dir = raw_name.ends_with('/');
                if !is_dir && method != METHOD_STORED && method != METHOD_DEFLATE {
                    unsupported_compression.get_or_insert_with(|| FormatError::UnsupportedCompression { entry: clean.clone(), method });
                    continue;
                }
                let Some(&(_, per_entry_cap)) = targets.iter().find(|&&(name, _)| name == clean.as_str()) else {
                    continue;
                };
                if is_dir {
                    continue;
                }
                let effective_cap = per_entry_cap.min(remaining_total_bytes);
                if header.uncompressed_size_hint() > effective_cap {
                    continue;
                }
                let Ok(local) = raw_archive.get_entry(header.wayfinder()) else {
                    continue;
                };
                match method {
                    METHOD_STORED => {
                        if header.compressed_size_hint() != header.uncompressed_size_hint() && (flags & FLAG_DATA_DESCRIPTOR) == 0 {
                            continue;
                        }
                        let compressed = local.data();
                        if (compressed.len() as u64) > effective_cap {
                            continue;
                        }
                        let mut limited = compressed.take(effective_cap);
                        let res = visitor(&clean, &mut limited);
                        let consumed = effective_cap.saturating_sub(limited.limit());
                        remaining_total_bytes = remaining_total_bytes.saturating_sub(consumed);
                        res?;
                    }
                    METHOD_DEFLATE => {
                        let mut limited = DeflateDecoder::new(local.data()).take(effective_cap);
                        let res = visitor(&clean, &mut limited);
                        let consumed = effective_cap.saturating_sub(limited.limit());
                        remaining_total_bytes = remaining_total_bytes.saturating_sub(consumed);
                        res?;
                    }
                    other => {
                        unsupported_compression.get_or_insert(FormatError::UnsupportedCompression { entry: clean, method: other });
                    }
                }
            } else if !name_bytes.ends_with(b"/") && method != METHOD_STORED && method != METHOD_DEFLATE {
                unsupported_compression
                    .get_or_insert_with(|| FormatError::UnsupportedCompression { entry: String::from_utf8_lossy(name_bytes).into_owned(), method });
            }
        }
        if let Some(err) = unsupported_compression {
            return Err(err);
        }
        Ok(())
    }
}

struct IndexedEntry {
    cd: ParsedCdEntry,
    was_read: bool,
}

/// Lazy ZIP reader that indexes only the central directory up front and decompresses entries on
/// demand with CRC-32 verification and a cumulative budget of decoded bytes actually read.
///
/// Unread entries do not consume the cumulative read budget and can be inspected by name and
/// [`ZipEntryClass`] without decompressing their payloads.
pub struct ZipIndex<'a> {
    archive: ZipSliceArchive<Cow<'a, [u8]>>,
    limits: ZipLimits,
    entries: BTreeMap<String, IndexedEntry>,
    total_cd_entries: usize,
    bytes_read: u64,
}

impl<'a> ZipIndex<'a> {
    /// Index a ZIP archive central directory using [`ZipLimits::default`] and strict native rules.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, FormatError> {
        Self::from_bytes_with_options(bytes, ZipLimits::default(), ZipReadOptions::strict())
    }

    /// Index a ZIP archive central directory enforcing explicit [`ZipLimits`] and strict native rules.
    pub fn from_bytes_with_limits(bytes: &'a [u8], limits: ZipLimits) -> Result<Self, FormatError> {
        Self::from_bytes_with_options(bytes, limits, ZipReadOptions::strict())
    }

    /// Index a ZIP archive central directory enforcing explicit [`ZipLimits`] and [`ZipReadOptions`].
    ///
    /// Enforces `limits.max_entries` on the central-directory entry count before allocating,
    /// validates ZIP64 metadata, path safety, and uniqueness, and defers decompression and
    /// uncompressed byte budgets to [`Self::read_entry`] / [`Self::read_entry_utf8`].
    pub fn from_bytes_with_options(bytes: &'a [u8], limits: ZipLimits, options: ZipReadOptions) -> Result<Self, FormatError> {
        Self::from_bytes_inner(bytes, limits, options, false)
    }

    /// Index a ZIP archive central directory under strict native path rules while enforcing
    /// `limits.max_entry_uncompressed_bytes` and `limits.max_total_uncompressed_bytes` up front in
    /// the central directory before any entry decompression or secondary allocation.
    pub fn from_bytes_strict_budget(bytes: &'a [u8], limits: ZipLimits) -> Result<Self, FormatError> {
        Self::from_bytes_inner(bytes, limits, ZipReadOptions::strict(), true)
    }

    fn from_bytes_inner(bytes: &'a [u8], limits: ZipLimits, options: ZipReadOptions, enforce_total_budget: bool) -> Result<Self, FormatError> {
        let archive = open_raw_archive_with_comment_fallback(bytes, Some(limits.max_entries))?;
        let cd_entries = parse_central_directory(&archive, limits, options, enforce_total_budget)?;
        let total_cd_entries = cd_entries.len();

        let mut entries = BTreeMap::new();
        for cd in cd_entries {
            if cd.is_dir {
                continue;
            }
            entries.insert(cd.path.clone(), IndexedEntry { cd, was_read: false });
        }
        Ok(Self { archive, limits, entries, total_cd_entries, bytes_read: 0 })
    }

    /// Number of non-directory file entries indexed in this archive.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether this archive contains zero non-directory file entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total number of central-directory records parsed (including directory entries).
    #[must_use]
    pub const fn total_central_directory_entries(&self) -> usize {
        self.total_cd_entries
    }

    /// Whether a non-directory entry with normalized path `path` exists in the index.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    /// Inspect central-directory metadata for `path` without decompressing it.
    #[must_use]
    pub fn entry_info(&self, path: &str) -> Option<ZipEntryInfo> {
        self.entries.get(path).map(|entry| entry.cd.to_info())
    }

    /// Iterate over all indexed file entry paths in deterministic sorted order.
    pub fn entry_names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// Iterate over metadata for all indexed file entries in deterministic sorted order.
    pub fn entries(&self) -> impl Iterator<Item = ZipEntryInfo> + '_ {
        self.entries.values().map(|entry| entry.cd.to_info())
    }

    /// Cumulative decompressed bytes actually read through this index so far.
    #[must_use]
    pub const fn bytes_read(&self) -> u64 {
        self.bytes_read
    }

    /// Remaining cumulative decompressed byte budget available for future reads.
    #[must_use]
    pub const fn remaining_budget(&self) -> u64 {
        self.limits.max_total_uncompressed_bytes.saturating_sub(self.bytes_read)
    }

    /// Whether `path` has been decompressed via [`Self::read_entry`] or [`Self::read_entry_utf8`].
    #[must_use]
    pub fn is_read(&self, path: &str) -> bool {
        self.entries.get(path).is_some_and(|entry| entry.was_read)
    }

    /// Decompress and CRC-verify `path` on demand, charging decoded bytes against the cumulative
    /// budget (`limits.max_total_uncompressed_bytes`) and checking `limits.max_entry_uncompressed_bytes`
    /// before allocating.
    pub fn read_entry(&mut self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        self.read_entry_bounded(path, self.limits.max_entry_uncompressed_bytes)
    }

    /// Decompress and CRC-verify `path` on demand, capping the per-entry read at
    /// `self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes)` before decompressing or
    /// reserving output buffers, and charging decoded bytes against the cumulative budget.
    pub fn read_entry_bounded(&mut self, path: &str, max_entry_bytes: u64) -> Result<Option<Vec<u8>>, FormatError> {
        let Some(entry) = self.entries.get_mut(path) else {
            return Ok(None);
        };
        let effective_max_entry = self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes);
        let effective_limits = ZipLimits { max_entry_uncompressed_bytes: effective_max_entry, ..self.limits };
        let remaining = check_entry_budget(&entry.cd, effective_limits, self.bytes_read)?;
        let payload = read_and_verify_entry(&self.archive, &entry.cd, remaining, effective_max_entry)?;
        self.bytes_read = self.bytes_read.saturating_add(payload.len() as u64);
        entry.was_read = true;
        Ok(Some(payload))
    }

    /// Stream-verify CRC-32, compression support, uncompressed size, and cumulative byte budget
    /// for every indexed entry that has not yet been read, using a fixed 16 KiB scratch buffer
    /// without retaining decoded entry payloads in memory.
    pub fn verify_unread_entries_streaming(&mut self) -> Result<(), FormatError> {
        let mut scratch = [0_u8; STREAM_VERIFY_SCRATCH_BYTES];
        for entry in self.entries.values_mut() {
            if entry.was_read {
                continue;
            }
            let remaining = check_entry_budget(&entry.cd, self.limits, self.bytes_read)?;
            let local = self
                .archive
                .get_entry(entry.cd.wayfinder)
                .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", entry.cd.path) })?;
            let verified_len = verify_entry_stream(local.data(), &entry.cd, remaining, self.limits.max_entry_uncompressed_bytes, &mut scratch)?;
            self.bytes_read = self.bytes_read.saturating_add(verified_len);
            entry.was_read = true;
        }
        Ok(())
    }

    /// Decompress, CRC-verify, and UTF-8 decode `path` on demand.
    pub fn read_entry_utf8(&mut self, path: &str) -> Result<Option<String>, FormatError> {
        let Some(bytes) = self.read_entry(path)? else {
            return Ok(None);
        };
        let text = String::from_utf8(bytes).map_err(|err| FormatError::InvalidZip { reason: format!("entry `{path}` is not valid UTF-8: {err}") })?;
        Ok(Some(text))
    }

    /// Iterate over normalized paths of entries that have not been read, in deterministic sorted
    /// order, without decompressing them.
    pub fn unread_entry_names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter(|(_, entry)| !entry.was_read).map(|(path, _)| path.as_str())
    }

    /// Iterate over metadata for unread entries without decompressing them.
    pub fn unread_entries(&self) -> impl Iterator<Item = ZipEntryInfo> + '_ {
        self.entries.values().filter(|entry| !entry.was_read).map(|entry| entry.cd.to_info())
    }

    /// Group unread entries by [`ZipEntryClass`] (`Preview`, `Cache`, `Database`, `Other`) without
    /// decompressing them.
    #[must_use]
    pub fn unread_entry_counts_by_class(&self) -> BTreeMap<ZipEntryClass, usize> {
        let mut counts = BTreeMap::new();
        for path in self.unread_entry_names() {
            let class = classify_zip_entry_name(path);
            *counts.entry(class).or_insert(0) += 1;
        }
        counts
    }
}

/// File-backed lazy ZIP reader that indexes the central directory directly from a bounded regular
/// file descriptor without buffering the compressed archive in memory.
pub(crate) struct ZipFileIndex {
    archive: RawZipArchive<FileReader>,
    file_len: u64,
    limits: ZipLimits,
    entries: BTreeMap<String, IndexedEntry>,
    bytes_read: u64,
}

impl ZipFileIndex {
    /// Open `path` as a bounded regular file (enforcing `max_file_bytes`), index its central
    /// directory under strict native path rules with upfront cumulative budget enforcement, and
    /// defer entry decompression to [`Self::read_entry`].
    pub(crate) fn open_path(path: &Path, limits: ZipLimits, max_file_bytes: usize) -> Result<Self, FormatError> {
        let (file, file_len) = curvebook_platform::fs::open_regular_file_bounded(path, max_file_bytes)?;
        let mut buf = vec![0_u8; RECOMMENDED_BUFFER_SIZE];
        let archive = open_raw_file_archive_with_comment_fallback(file, file_len, &mut buf, Some(limits.max_entries))?;
        let cd_entries = parse_file_central_directory(&archive, &mut buf, limits, ZipReadOptions::strict(), true)?;

        let mut entries = BTreeMap::new();
        for cd in cd_entries {
            if cd.is_dir {
                continue;
            }
            entries.insert(cd.path.clone(), IndexedEntry { cd, was_read: false });
        }
        Ok(Self { archive, file_len, limits, entries, bytes_read: 0 })
    }

    /// Decompress and CRC-verify `path` on demand directly from the backing file descriptor.
    pub(crate) fn read_entry(&mut self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        self.read_entry_bounded(path, self.limits.max_entry_uncompressed_bytes)
    }

    /// Decompress and CRC-verify `path` on demand directly from the backing file descriptor,
    /// capping the per-entry read at `self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes)`
    /// before decompressing or reserving output buffers.
    pub(crate) fn read_entry_bounded(&mut self, path: &str, max_entry_bytes: u64) -> Result<Option<Vec<u8>>, FormatError> {
        let Some(entry) = self.entries.get_mut(path) else {
            return Ok(None);
        };
        let effective_max_entry = self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes);
        let effective_limits = ZipLimits { max_entry_uncompressed_bytes: effective_max_entry, ..self.limits };
        let remaining = check_entry_budget(&entry.cd, effective_limits, self.bytes_read)?;
        let local = self
            .archive
            .get_entry(entry.cd.wayfinder)
            .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", entry.cd.path) })?;
        let (body_start, body_end) = local.compressed_data_range();
        let available_compressed = body_end.min(self.file_len).saturating_sub(body_start);
        let compressed_len = body_end.saturating_sub(body_start);
        let payload =
            read_and_verify_entry_from_reader(local.reader(), compressed_len, available_compressed, &entry.cd, remaining, effective_max_entry)?;
        self.bytes_read = self.bytes_read.saturating_add(payload.len() as u64);
        entry.was_read = true;
        Ok(Some(payload))
    }

    /// Stream-verify CRC-32, compression support, uncompressed size, and cumulative byte budget
    /// for every unread indexed entry into a fixed 16 KiB scratch buffer.
    pub(crate) fn verify_unread_entries_streaming(&mut self) -> Result<(), FormatError> {
        let mut scratch = [0_u8; STREAM_VERIFY_SCRATCH_BYTES];
        for entry in self.entries.values_mut() {
            if entry.was_read {
                continue;
            }
            let remaining = check_entry_budget(&entry.cd, self.limits, self.bytes_read)?;
            let local = self
                .archive
                .get_entry(entry.cd.wayfinder)
                .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", entry.cd.path) })?;
            let verified_len = verify_entry_stream(local.reader(), &entry.cd, remaining, self.limits.max_entry_uncompressed_bytes, &mut scratch)?;
            self.bytes_read = self.bytes_read.saturating_add(verified_len);
            entry.was_read = true;
        }
        Ok(())
    }
}

fn check_entry_budget(cd: &ParsedCdEntry, limits: ZipLimits, bytes_read: u64) -> Result<u64, FormatError> {
    if (cd.flags & FLAG_ENCRYPTED) != 0 {
        return Err(FormatError::UnsupportedFormat { reason: String::from("encrypted ZIP entries are not supported") });
    }
    if cd.uncompressed_size > limits.max_entry_uncompressed_bytes {
        return Err(FormatError::ZipBomb { reason: format!("entry `{}` declared size {} exceeds limit", cd.path, cd.uncompressed_size) });
    }
    let remaining = limits.max_total_uncompressed_bytes.saturating_sub(bytes_read);
    if cd.uncompressed_size > remaining {
        return Err(FormatError::ZipBomb {
            reason: format!("entry `{}` declared size {} exceeds remaining cumulative budget {remaining}", cd.path, cd.uncompressed_size),
        });
    }
    Ok(remaining)
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let &[b0, b1] = bytes.get(offset..offset.checked_add(2)?)? else {
        return None;
    };
    Some(u16::from_le_bytes([b0, b1]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let &[b0, b1, b2, b3] = bytes.get(offset..offset.checked_add(4)?)? else {
        return None;
    };
    Some(u32::from_le_bytes([b0, b1, b2, b3]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Option<u64> {
    let &[b0, b1, b2, b3, b4, b5, b6, b7] = bytes.get(offset..offset.checked_add(8)?)? else {
        return None;
    };
    Some(u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7]))
}

fn has_zip64_eocd_sentinel(bytes: &[u8]) -> bool {
    let Some(eocd_pos) = bytes.len().checked_sub(22) else {
        return false;
    };
    if read_u32_le(bytes, eocd_pos) != Some(0x0605_4b50) {
        return false;
    }
    read_u16_le(bytes, eocd_pos + 8) == Some(u16::MAX)
        || read_u16_le(bytes, eocd_pos + 10) == Some(u16::MAX)
        || read_u32_le(bytes, eocd_pos + 12) == Some(u32::MAX)
        || read_u32_le(bytes, eocd_pos + 16) == Some(u32::MAX)
}

/// If a trailing archive comment contains a false `PK\x05\x06` signature, find the byte offset
/// within `tail` of the earlier valid EOCD whose declared comment length reaches the end of `tail`.
fn find_earlier_eocd_in_tail(tail: &[u8]) -> Option<usize> {
    if tail.len() < 22 {
        return None;
    }
    let min_pos = tail.len().saturating_sub(22 + usize::from(u16::MAX));
    let mut found_first = false;
    for pos in (min_pos..=tail.len() - 22).rev() {
        if read_u32_le(tail, pos) != Some(0x0605_4b50) {
            continue;
        }
        let comment_len = usize::from(read_u16_le(tail, pos + 20)?);
        if pos + 22 + comment_len != tail.len() {
            continue;
        }
        if !found_first {
            found_first = true;
            continue;
        }
        let (disk, cd_disk) = (read_u16_le(tail, pos + 4)?, read_u16_le(tail, pos + 6)?);
        if disk == 0 && cd_disk == 0 {
            return Some(pos);
        }
    }
    None
}

/// If a trailing archive comment contains a false `PK\x05\x06` signature, find the earlier valid
/// EOCD whose declared comment length reaches EOF and return a copy truncated at that EOCD with
/// `comment_len = 0` so `rawzip` locates the true central directory.
fn strip_comment_with_false_eocd(bytes: &[u8]) -> Option<Vec<u8>> {
    let pos = find_earlier_eocd_in_tail(bytes)?;
    let mut stripped = bytes.get(..pos + 22)?.to_vec();
    let tail = stripped.get_mut(pos + 20..pos + 22)?;
    tail.copy_from_slice(&0_u16.to_le_bytes());
    Some(stripped)
}

fn has_zip64_locator<T: AsRef<[u8]>>(archive: &ZipSliceArchive<T>) -> bool {
    let bytes = archive.get_ref().as_ref();
    usize::try_from(archive.eocd_offset()).ok().is_some_and(|pos| pos >= 20 && read_u32_le(bytes, pos - 20) == Some(0x0706_4b50))
}

fn has_zip64_locator_reader<R: ReaderAt>(archive: &RawZipArchive<R>) -> bool {
    let eocd_pos = archive.eocd_offset();
    if eocd_pos < 20 {
        return false;
    }
    let mut sig = [0_u8; 4];
    archive.get_ref().read_exact_at(&mut sig, eocd_pos - 20).is_ok() && u32::from_le_bytes(sig) == 0x0706_4b50
}

fn validate_eocd_strict<T: AsRef<[u8]>>(bytes: &[u8], archive: &ZipSliceArchive<T>) -> Result<(), FormatError> {
    let eocd_pos = archive.eocd_offset();
    validate_eocd_strict_reader(&bytes, bytes.len() as u64, eocd_pos)
}

fn validate_eocd_strict_reader<R: ReaderAt>(reader: &R, total_len: u64, eocd_pos: u64) -> Result<(), FormatError> {
    let mut eocd = [0_u8; 22];
    reader.read_exact_at(&mut eocd, eocd_pos).map_err(|_| FormatError::InvalidZip { reason: String::from("truncated EOCD record") })?;
    let (Some(disk), Some(cd_disk), Some(entries_disk), Some(total_entries), Some(cd_size), Some(cd_offset), Some(comment_len)) = (
        read_u16_le(&eocd, 4),
        read_u16_le(&eocd, 6),
        read_u16_le(&eocd, 8),
        read_u16_le(&eocd, 10),
        read_u32_le(&eocd, 12),
        read_u32_le(&eocd, 16),
        read_u16_le(&eocd, 20),
    ) else {
        return Err(FormatError::InvalidZip { reason: String::from("truncated EOCD record") });
    };
    if eocd_pos.saturating_add(22).saturating_add(u64::from(comment_len)) != total_len {
        return Err(FormatError::InvalidZip { reason: String::from("EOCD comment length mismatch") });
    }
    let mut loc = [0_u8; 20];
    let has_zip64_loc = eocd_pos >= 20 && reader.read_exact_at(&mut loc, eocd_pos - 20).is_ok() && read_u32_le(&loc, 0) == Some(0x0706_4b50);
    if has_zip64_loc {
        validate_zip64_eocd_reader(reader, &loc)
    } else {
        validate_zip32_eocd_fields(eocd_pos, disk, cd_disk, entries_disk, total_entries, cd_size, cd_offset)
    }
}

fn validate_zip64_eocd_reader<R: ReaderAt>(reader: &R, loc: &[u8; 20]) -> Result<(), FormatError> {
    let z64_disk = read_u32_le(loc, 4).unwrap_or(1);
    let z64_offset = read_u64_le(loc, 8).unwrap_or(u64::MAX);
    let total_disks = read_u32_le(loc, 16).unwrap_or(2);
    if z64_disk != 0 || total_disks > 1 {
        return Err(FormatError::InvalidZip { reason: String::from("multi-disk ZIP64 archives are not supported") });
    }
    let mut z64_eocd = [0_u8; 56];
    reader.read_exact_at(&mut z64_eocd, z64_offset).map_err(|_| FormatError::InvalidZip { reason: String::from("truncated ZIP64 EOCD record") })?;
    let (Some(z64_cd_size), Some(z64_cd_offset)) = (read_u64_le(&z64_eocd, 40), read_u64_le(&z64_eocd, 48)) else {
        return Err(FormatError::InvalidZip { reason: String::from("truncated ZIP64 EOCD record") });
    };
    if z64_cd_offset.checked_add(z64_cd_size).is_none_or(|end| end > z64_offset) {
        return Err(FormatError::InvalidZip { reason: String::from("ZIP64 central directory extends past ZIP64 EOCD") });
    }
    Ok(())
}

fn validate_zip32_eocd_fields(
    eocd_pos: u64,
    disk: u16,
    cd_disk: u16,
    entries_disk: u16,
    total_entries: u16,
    cd_size: u32,
    cd_offset: u32,
) -> Result<(), FormatError> {
    if disk == u16::MAX
        || cd_disk == u16::MAX
        || entries_disk == u16::MAX
        || total_entries == u16::MAX
        || cd_size == u32::MAX
        || cd_offset == u32::MAX
    {
        return Err(FormatError::InvalidZip { reason: String::from("ZIP64 sentinel present without ZIP64 EOCD locator") });
    }
    if disk != 0 || cd_disk != 0 {
        return Err(FormatError::InvalidZip { reason: String::from("multi-disk ZIP archives are not supported") });
    }
    if entries_disk != total_entries {
        return Err(FormatError::InvalidZip { reason: String::from("inconsistent EOCD disk entry count") });
    }
    if u64::from(cd_offset).checked_add(u64::from(cd_size)).is_none_or(|end| end > eocd_pos) {
        return Err(FormatError::InvalidZip { reason: String::from("central directory extends past EOCD") });
    }
    Ok(())
}

fn open_raw_archive<T: AsRef<[u8]>>(bytes: T, max_entries: Option<usize>) -> Result<ZipSliceArchive<T>, FormatError> {
    let archive = RawZipArchive::from_slice(bytes).map_err(|err| FormatError::InvalidZip { reason: format!("invalid ZIP archive: {err}") })?;
    let slice = archive.get_ref().as_ref();
    validate_eocd_strict(slice, &archive)?;
    if let Some(limit) = max_entries {
        let hint = archive.entries_hint();
        if hint > limit as u64 {
            return Err(FormatError::ZipBomb { reason: format!("archive entry count {hint} exceeds limit {limit}") });
        }
    }
    Ok(archive)
}

fn open_raw_archive_with_comment_fallback<'a>(bytes: &'a [u8], max_entries: Option<usize>) -> Result<ZipSliceArchive<Cow<'a, [u8]>>, FormatError> {
    match open_raw_archive(Cow::Borrowed(bytes), max_entries) {
        Ok(archive) => Ok(archive),
        Err(first_err) => {
            if let Some(stripped) = strip_comment_with_false_eocd(bytes) {
                return open_raw_archive(Cow::Owned(stripped), max_entries);
            }
            if has_zip64_eocd_sentinel(bytes)
                && let FormatError::InvalidZip { reason } = first_err
            {
                return Err(FormatError::InvalidZip { reason: reason.replace("invalid ZIP archive:", "invalid ZIP64 archive:") });
            }
            Err(first_err)
        }
    }
}

fn validate_raw_file_archive(archive: &RawZipArchive<FileReader>, file_len: u64, max_entries: Option<usize>) -> Result<(), FormatError> {
    validate_eocd_strict_reader(archive.get_ref(), file_len, archive.eocd_offset())?;
    if let Some(limit) = max_entries {
        let hint = archive.entries_hint();
        if hint > limit as u64 {
            return Err(FormatError::ZipBomb { reason: format!("archive entry count {hint} exceeds limit {limit}") });
        }
    }
    Ok(())
}

fn open_raw_file_archive_with_comment_fallback(
    file: File,
    file_len: u64,
    buf: &mut [u8],
    max_entries: Option<usize>,
) -> Result<RawZipArchive<FileReader>, FormatError> {
    let first_attempt = ZipLocator::new().locate_in_reader(FileReader::from(file), buf, file_len);
    let (reader, first_err) = match first_attempt {
        Ok(archive) => match validate_raw_file_archive(&archive, file_len, max_entries) {
            Ok(()) => return Ok(archive),
            Err(err) => (archive.into_inner(), err),
        },
        Err((reader, err)) => (reader, FormatError::InvalidZip { reason: format!("invalid ZIP archive: {err}") }),
    };

    let tail_len = usize::try_from(file_len.min(22 + u64::from(u16::MAX))).unwrap_or(0);
    let tail_start = file_len.saturating_sub(tail_len as u64);
    let mut tail = vec![0_u8; tail_len];
    if tail_len >= 22 && reader.read_exact_at(&mut tail, tail_start).is_ok() {
        if let Some(pos) = find_earlier_eocd_in_tail(&tail) {
            let earlier_end = tail_start.saturating_add(pos as u64).saturating_add(22);
            let retry = ZipLocator::new()
                .locate_in_reader(reader, buf, earlier_end)
                .map_err(|(_, err)| FormatError::InvalidZip { reason: format!("invalid ZIP archive: {err}") })?;
            validate_raw_file_archive(&retry, file_len, max_entries)?;
            return Ok(retry);
        }
        if has_zip64_eocd_sentinel(&tail)
            && let FormatError::InvalidZip { reason } = first_err
        {
            return Err(FormatError::InvalidZip { reason: reason.replace("invalid ZIP archive:", "invalid ZIP64 archive:") });
        }
    }
    Err(first_err)
}

struct CdParseState {
    limits: ZipLimits,
    options: ZipReadOptions,
    enforce_uncompressed_budgets: bool,
    has_zip64_loc: bool,
    out: Vec<ParsedCdEntry>,
    seen_paths: HashSet<String>,
    seen_folded: HashSet<String>,
    declared_total: u64,
}

impl CdParseState {
    fn new(entries_hint: u64, limits: ZipLimits, options: ZipReadOptions, enforce_uncompressed_budgets: bool, has_zip64_loc: bool) -> Self {
        let hint = usize::try_from(entries_hint).unwrap_or(0).min(limits.max_entries).min(256);
        Self {
            limits,
            options,
            enforce_uncompressed_budgets,
            has_zip64_loc,
            out: Vec::with_capacity(hint),
            seen_paths: HashSet::with_capacity(hint),
            seen_folded: if options.reject_case_folded_duplicates { HashSet::with_capacity(hint) } else { HashSet::new() },
            declared_total: 0,
        }
    }

    fn push_header(&mut self, header: &ZipFileHeaderRecord<'_>) -> Result<(), FormatError> {
        if self.out.len() >= self.limits.max_entries {
            return Err(FormatError::ZipBomb { reason: format!("archive entry count exceeds limit {}", self.limits.max_entries) });
        }
        let flags = header.flags().bits();
        let raw_name = decode_zip_entry_name(header.file_path().as_bytes(), flags, self.options.decode_cp437_filenames)?;
        let clean = sanitize_zip_path_with_options(&raw_name, self.options)?;

        if !self.seen_paths.insert(clean.clone()) {
            return Err(FormatError::DuplicateEntry { path: clean });
        }
        if self.options.reject_case_folded_duplicates && !self.seen_folded.insert(clean.to_lowercase()) {
            return Err(FormatError::DuplicateEntry { path: clean });
        }

        let uncompressed_size = header.uncompressed_size_hint();
        let compressed_size = header.compressed_size_hint();
        if self.has_zip64_loc && (uncompressed_size == u64::from(u32::MAX) || compressed_size == u64::from(u32::MAX)) {
            let needed = usize::from(uncompressed_size == u64::from(u32::MAX)) * 8 + usize::from(compressed_size == u64::from(u32::MAX)) * 8;
            let has_valid_z64_extra = header.extra_fields().any(|(id, data)| id.as_u16() == 0x0001 && data.len() >= needed);
            if !has_valid_z64_extra {
                return Err(FormatError::InvalidZip { reason: format!("entry `{clean}` has ZIP64 size sentinel without valid 0x0001 extra field") });
            }
        }
        if self.enforce_uncompressed_budgets {
            if (flags & FLAG_ENCRYPTED) != 0 {
                return Err(FormatError::UnsupportedFormat { reason: String::from("encrypted ZIP entries are not supported") });
            }
            if uncompressed_size > self.limits.max_entry_uncompressed_bytes {
                return Err(FormatError::ZipBomb { reason: format!("entry `{clean}` declared size {uncompressed_size} exceeds limit") });
            }
            self.declared_total = self
                .declared_total
                .checked_add(uncompressed_size)
                .ok_or_else(|| FormatError::ZipBomb { reason: String::from("declared total uncompressed size overflow") })?;
            if self.declared_total > self.limits.max_total_uncompressed_bytes {
                return Err(FormatError::ZipBomb { reason: String::from("declared total uncompressed size exceeds archive limit") });
            }
        }

        let is_dir = clean.ends_with('/');
        self.out.push(ParsedCdEntry {
            path: clean,
            is_dir,
            flags,
            method: header.compression_method().as_u16(),
            crc: header.crc32(),
            compressed_size,
            uncompressed_size,
            wayfinder: header.wayfinder(),
        });
        Ok(())
    }

    fn finish(self, entries_hint: u64) -> Result<Vec<ParsedCdEntry>, FormatError> {
        if (self.out.len() as u64) != entries_hint {
            return Err(FormatError::InvalidZip {
                reason: format!("central directory entry count mismatch (expected {entries_hint}, parsed {})", self.out.len()),
            });
        }
        Ok(self.out)
    }
}

fn parse_central_directory<T: AsRef<[u8]>>(
    archive: &ZipSliceArchive<T>,
    limits: ZipLimits,
    options: ZipReadOptions,
    enforce_uncompressed_budgets: bool,
) -> Result<Vec<ParsedCdEntry>, FormatError> {
    let mut state = CdParseState::new(archive.entries_hint(), limits, options, enforce_uncompressed_budgets, has_zip64_locator(archive));
    let mut iter = archive.entries();
    while let Some(header) = iter.next_entry().map_err(|err| FormatError::InvalidZip { reason: format!("central directory error: {err}") })? {
        state.push_header(&header)?;
    }
    state.finish(archive.entries_hint())
}

fn parse_file_central_directory(
    archive: &RawZipArchive<FileReader>,
    buf: &mut [u8],
    limits: ZipLimits,
    options: ZipReadOptions,
    enforce_uncompressed_budgets: bool,
) -> Result<Vec<ParsedCdEntry>, FormatError> {
    let mut state = CdParseState::new(archive.entries_hint(), limits, options, enforce_uncompressed_budgets, has_zip64_locator_reader(archive));
    let mut iter = archive.entries(buf);
    while let Some(header) = iter.next_entry().map_err(|err| FormatError::InvalidZip { reason: format!("central directory error: {err}") })? {
        state.push_header(&header)?;
    }
    state.finish(archive.entries_hint())
}

fn read_and_verify_entry<T: AsRef<[u8]>>(
    archive: &ZipSliceArchive<T>,
    cd: &ParsedCdEntry,
    remaining_budget: u64,
    max_entry_bytes: u64,
) -> Result<Vec<u8>, FormatError> {
    let local = archive
        .get_entry(cd.wayfinder)
        .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", cd.path) })?;
    let compressed = local.data();
    let compressed_len = compressed.len() as u64;
    read_and_verify_entry_from_reader(compressed, compressed_len, compressed_len, cd, remaining_budget, max_entry_bytes)
}

fn read_and_verify_entry_from_reader<R: Read>(
    compressed: R,
    compressed_len: u64,
    available_compressed: u64,
    cd: &ParsedCdEntry,
    remaining_budget: u64,
    max_entry_bytes: u64,
) -> Result<Vec<u8>, FormatError> {
    let entry_cap = max_entry_bytes.min(remaining_budget);

    let decompressed = match cd.method {
        METHOD_STORED => {
            if cd.compressed_size != cd.uncompressed_size && (cd.flags & FLAG_DATA_DESCRIPTOR) == 0 {
                return Err(FormatError::InvalidZip { reason: format!("stored entry `{}` size mismatch", cd.path) });
            }
            if compressed_len > entry_cap {
                return Err(FormatError::ZipBomb { reason: format!("stored entry `{}` exceeds byte limit", cd.path) });
            }
            let initial_cap = usize::try_from(available_compressed.min(entry_cap)).unwrap_or(0);
            let mut buf = Vec::with_capacity(initial_cap);
            compressed
                .take(entry_cap.saturating_add(1))
                .read_to_end(&mut buf)
                .map_err(|err| FormatError::InvalidZip { reason: format!("read stored entry `{}`: {err}", cd.path) })?;
            if (buf.len() as u64) > entry_cap {
                return Err(FormatError::ZipBomb { reason: format!("stored entry `{}` exceeds byte limit", cd.path) });
            }
            buf
        }
        METHOD_DEFLATE => {
            let cap_plus_one = entry_cap.saturating_add(1);
            let mut decoder = DeflateDecoder::new(compressed).take(cap_plus_one);
            let initial_cap = usize::try_from(cd.uncompressed_size.min(entry_cap).min(1_048_576)).unwrap_or(0);
            let mut buf = Vec::with_capacity(initial_cap);
            decoder.read_to_end(&mut buf).map_err(|err| FormatError::InvalidZip { reason: format!("deflate error in `{}`: {err}", cd.path) })?;
            if (buf.len() as u64) > entry_cap {
                return Err(FormatError::ZipBomb { reason: format!("entry `{}` decompressed payload exceeds security limit", cd.path) });
            }
            buf
        }
        other => return Err(FormatError::UnsupportedCompression { entry: cd.path.clone(), method: other }),
    };

    if (decompressed.len() as u64) != cd.uncompressed_size {
        return Err(FormatError::InvalidZip {
            reason: format!("entry `{}` uncompressed size mismatch (expected {}, got {})", cd.path, cd.uncompressed_size, decompressed.len()),
        });
    }
    let actual_crc = crc32fast::hash(&decompressed);
    if actual_crc != cd.crc {
        return Err(FormatError::CorruptCrc { entry: cd.path.clone(), expected: cd.crc, actual: actual_crc });
    }
    Ok(decompressed)
}

fn verify_entry_stream<R: Read>(
    compressed: R,
    cd: &ParsedCdEntry,
    remaining_budget: u64,
    max_entry_bytes: u64,
    scratch: &mut [u8],
) -> Result<u64, FormatError> {
    let entry_cap = max_entry_bytes.min(remaining_budget);
    let mut hasher = crc32fast::Hasher::new();
    let total_len = match cd.method {
        METHOD_STORED => {
            if cd.compressed_size != cd.uncompressed_size && (cd.flags & FLAG_DATA_DESCRIPTOR) == 0 {
                return Err(FormatError::InvalidZip { reason: format!("stored entry `{}` size mismatch", cd.path) });
            }
            if cd.compressed_size > entry_cap {
                return Err(FormatError::ZipBomb { reason: format!("stored entry `{}` exceeds byte limit", cd.path) });
            }
            stream_hash_bounded(compressed, entry_cap, scratch, &mut hasher, &cd.path, false)?
        }
        METHOD_DEFLATE => {
            let decoder = DeflateDecoder::new(compressed);
            stream_hash_bounded(decoder, entry_cap, scratch, &mut hasher, &cd.path, true)?
        }
        other => return Err(FormatError::UnsupportedCompression { entry: cd.path.clone(), method: other }),
    };

    if total_len != cd.uncompressed_size {
        return Err(FormatError::InvalidZip {
            reason: format!("entry `{}` uncompressed size mismatch (expected {}, got {total_len})", cd.path, cd.uncompressed_size),
        });
    }
    let actual_crc = hasher.finalize();
    if actual_crc != cd.crc {
        return Err(FormatError::CorruptCrc { entry: cd.path.clone(), expected: cd.crc, actual: actual_crc });
    }
    Ok(total_len)
}

fn stream_hash_bounded<R: Read>(
    reader: R,
    entry_cap: u64,
    scratch: &mut [u8],
    hasher: &mut crc32fast::Hasher,
    path: &str,
    is_deflate: bool,
) -> Result<u64, FormatError> {
    let mut limited = reader.take(entry_cap.saturating_add(1));
    let mut total_len = 0_u64;
    loop {
        let n = limited.read(scratch).map_err(|err| {
            let kind = if is_deflate { "deflate error in" } else { "read stored entry" };
            FormatError::InvalidZip { reason: format!("{kind} `{path}`: {err}") }
        })?;
        if n == 0 {
            break;
        }
        let Some(chunk) = scratch.get(..n) else {
            return Err(FormatError::InvalidZip { reason: format!("scratch buffer overflow reading `{path}`") });
        };
        total_len = total_len.saturating_add(chunk.len() as u64);
        if total_len > entry_cap {
            let reason = if is_deflate {
                format!("entry `{path}` decompressed payload exceeds security limit")
            } else {
                format!("stored entry `{path}` exceeds byte limit")
            };
            return Err(FormatError::ZipBomb { reason });
        }
        hasher.update(chunk);
    }
    Ok(total_len)
}
#[cfg(test)]
mod tests {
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

        let peeked = ZipArchive::peek_named_entries_bounded(&bytes, &["manifest.json"], 4096)?;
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
    fn peek_named_entries_bounded_enforces_entry_count_and_cumulative_budget() -> Result<(), FormatError> {
        // 1. Archive with > MAX_ZIP_ENTRIES central-directory entries is rejected immediately with ZipBomb.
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

        assert!(matches!(ZipArchive::peek_named_entries_bounded(&many_bytes, &["f0.txt"], 4096), Err(FormatError::ZipBomb { .. })));
        assert!(matches!(
            ZipArchive::visit_named_entries_streaming(&many_bytes, &[("f0.txt", 4096)], 4096, |_, _| Ok(())),
            Err(FormatError::ZipBomb { .. })
        ));

        // 2. Cumulative budget across multiple selected names caps total decoded bytes.
        let mut writer = ZipWriter::new();
        writer.add_file("a.json", vec![b' '; 1000])?;
        writer.add_file("b.json", vec![b' '; 1000])?;
        let multi_bytes = writer.finish()?;

        let peeked = ZipArchive::peek_named_entries_bounded(&multi_bytes, &["a.json", "b.json"], 1500)?;
        let total_decoded: usize = peeked.values().map(Vec::len).sum();
        assert_eq!(peeked.len(), 1, "second entry must be skipped once cumulative budget is exhausted");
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

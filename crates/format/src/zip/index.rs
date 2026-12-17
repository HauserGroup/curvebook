use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;
use rawzip::{FileReader, RECOMMENDED_BUFFER_SIZE, ZipArchive as RawZipArchive, ZipSliceArchive};

use crate::error::FormatError;

use super::parse::{
    ParsedCdEntry, check_entry_budget, open_raw_archive_with_comment_fallback, open_raw_file_archive_with_comment_fallback, parse_central_directory,
    parse_file_central_directory, read_and_verify_entry, read_and_verify_entry_from_reader, verify_entry_stream,
};
use super::{
    FLAG_DATA_DESCRIPTOR, FLAG_ENCRYPTED, MAX_ZIP_ENTRIES, METHOD_DEFLATE, METHOD_STORED, STREAM_VERIFY_SCRATCH_BYTES, ZipEntryClass, ZipEntryInfo,
    ZipLimits, ZipReadOptions, classify_zip_entry_name, sanitize_zip_path,
};

/// Decoded in-memory ZIP archive with pre-verified CRC-32 and security bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipArchive {
    entries: BTreeMap<String, Vec<u8>>,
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

trait ZipEntryBackend {
    fn read_entry_payload(&self, cd: &ParsedCdEntry, remaining_total: u64, max_entry_bytes: u64) -> Result<Vec<u8>, FormatError>;
    fn verify_entry_payload(&self, cd: &ParsedCdEntry, remaining_total: u64, max_entry_bytes: u64, scratch: &mut [u8]) -> Result<u64, FormatError>;
}

struct SliceBackend<'a> {
    archive: ZipSliceArchive<Cow<'a, [u8]>>,
}

impl ZipEntryBackend for SliceBackend<'_> {
    fn read_entry_payload(&self, cd: &ParsedCdEntry, remaining_total: u64, max_entry_bytes: u64) -> Result<Vec<u8>, FormatError> {
        read_and_verify_entry(&self.archive, cd, remaining_total, max_entry_bytes)
    }

    fn verify_entry_payload(&self, cd: &ParsedCdEntry, remaining_total: u64, max_entry_bytes: u64, scratch: &mut [u8]) -> Result<u64, FormatError> {
        let local = self
            .archive
            .get_entry(cd.wayfinder)
            .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", cd.path) })?;
        verify_entry_stream(local.data(), cd, remaining_total, max_entry_bytes, scratch)
    }
}

struct FileBackend {
    archive: RawZipArchive<FileReader>,
    file_len: u64,
}

impl ZipEntryBackend for FileBackend {
    fn read_entry_payload(&self, cd: &ParsedCdEntry, remaining_total: u64, max_entry_bytes: u64) -> Result<Vec<u8>, FormatError> {
        let local = self
            .archive
            .get_entry(cd.wayfinder)
            .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", cd.path) })?;
        let (body_start, body_end) = local.compressed_data_range();
        let available_compressed = body_end.min(self.file_len).saturating_sub(body_start);
        let compressed_len = body_end.saturating_sub(body_start);
        read_and_verify_entry_from_reader(local.reader(), compressed_len, available_compressed, cd, remaining_total, max_entry_bytes)
    }

    fn verify_entry_payload(&self, cd: &ParsedCdEntry, remaining_total: u64, max_entry_bytes: u64, scratch: &mut [u8]) -> Result<u64, FormatError> {
        let local = self
            .archive
            .get_entry(cd.wayfinder)
            .map_err(|err| FormatError::InvalidZip { reason: format!("invalid local header for `{}`: {err}", cd.path) })?;
        verify_entry_stream(local.reader(), cd, remaining_total, max_entry_bytes, scratch)
    }
}

struct ZipIndexCore<B> {
    backend: B,
    limits: ZipLimits,
    entries: BTreeMap<String, IndexedEntry>,
    total_cd_entries: usize,
    bytes_read: u64,
}

impl<B: ZipEntryBackend> ZipIndexCore<B> {
    fn from_cd_entries(backend: B, limits: ZipLimits, cd_entries: Vec<ParsedCdEntry>) -> Self {
        let total_cd_entries = cd_entries.len();
        let mut entries = BTreeMap::new();
        for cd in cd_entries {
            if cd.is_dir {
                continue;
            }
            entries.insert(cd.path.clone(), IndexedEntry { cd, was_read: false });
        }
        Self { backend, limits, entries, total_cd_entries, bytes_read: 0 }
    }

    fn read_entry_bounded(&mut self, path: &str, max_entry_bytes: u64) -> Result<Option<Vec<u8>>, FormatError> {
        let Some(entry) = self.entries.get_mut(path) else {
            return Ok(None);
        };
        let effective_max_entry = self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes);
        let effective_limits = ZipLimits { max_entry_uncompressed_bytes: effective_max_entry, ..self.limits };
        let remaining = check_entry_budget(&entry.cd, effective_limits, self.bytes_read)?;
        let payload = self.backend.read_entry_payload(&entry.cd, remaining, effective_max_entry)?;
        self.bytes_read = self.bytes_read.saturating_add(payload.len() as u64);
        entry.was_read = true;
        Ok(Some(payload))
    }

    fn verify_unread_entries_streaming(&mut self) -> Result<(), FormatError> {
        let mut scratch = [0_u8; STREAM_VERIFY_SCRATCH_BYTES];
        for entry in self.entries.values_mut() {
            if entry.was_read {
                continue;
            }
            let remaining = check_entry_budget(&entry.cd, self.limits, self.bytes_read)?;
            let verified_len = self.backend.verify_entry_payload(&entry.cd, remaining, self.limits.max_entry_uncompressed_bytes, &mut scratch)?;
            self.bytes_read = self.bytes_read.saturating_add(verified_len);
            entry.was_read = true;
        }
        Ok(())
    }
}

/// Lazy ZIP reader that indexes only the central directory up front and decompresses entries on
/// demand with CRC-32 verification and a cumulative budget of decoded bytes actually read.
///
/// Unread entries do not consume the cumulative read budget and can be inspected by name and
/// [`ZipEntryClass`] without decompressing their payloads.
pub struct ZipIndex<'a> {
    core: ZipIndexCore<SliceBackend<'a>>,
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
        Ok(Self { core: ZipIndexCore::from_cd_entries(SliceBackend { archive }, limits, cd_entries) })
    }

    /// Number of non-directory file entries indexed in this archive.
    #[must_use]
    pub fn len(&self) -> usize {
        self.core.entries.len()
    }

    /// Whether this archive contains zero non-directory file entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.core.entries.is_empty()
    }

    /// Total number of central-directory records parsed (including directory entries).
    #[must_use]
    pub const fn total_central_directory_entries(&self) -> usize {
        self.core.total_cd_entries
    }

    /// Whether a non-directory entry with normalized path `path` exists in the index.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.core.entries.contains_key(path)
    }

    /// Inspect central-directory metadata for `path` without decompressing it.
    #[must_use]
    pub fn entry_info(&self, path: &str) -> Option<ZipEntryInfo> {
        self.core.entries.get(path).map(|entry| entry.cd.to_info())
    }

    /// Iterate over all indexed file entry paths in deterministic sorted order.
    pub fn entry_names(&self) -> impl Iterator<Item = &str> {
        self.core.entries.keys().map(String::as_str)
    }

    /// Iterate over metadata for all indexed file entries in deterministic sorted order.
    pub fn entries(&self) -> impl Iterator<Item = ZipEntryInfo> + '_ {
        self.core.entries.values().map(|entry| entry.cd.to_info())
    }

    /// Cumulative decompressed bytes actually read through this index so far.
    #[must_use]
    pub const fn bytes_read(&self) -> u64 {
        self.core.bytes_read
    }

    /// Remaining cumulative decompressed byte budget available for future reads.
    #[must_use]
    pub const fn remaining_budget(&self) -> u64 {
        self.core.limits.max_total_uncompressed_bytes.saturating_sub(self.core.bytes_read)
    }

    /// Whether `path` has been decompressed via [`Self::read_entry`] or [`Self::read_entry_utf8`].
    #[must_use]
    pub fn is_read(&self, path: &str) -> bool {
        self.core.entries.get(path).is_some_and(|entry| entry.was_read)
    }

    /// Decompress and CRC-verify `path` on demand, charging decoded bytes against the cumulative
    /// budget (`limits.max_total_uncompressed_bytes`) and checking `limits.max_entry_uncompressed_bytes`
    /// before allocating.
    pub fn read_entry(&mut self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        self.core.read_entry_bounded(path, self.core.limits.max_entry_uncompressed_bytes)
    }

    /// Decompress and CRC-verify `path` on demand, capping the per-entry read at
    /// `self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes)` before decompressing or
    /// reserving output buffers, and charging decoded bytes against the cumulative budget.
    pub fn read_entry_bounded(&mut self, path: &str, max_entry_bytes: u64) -> Result<Option<Vec<u8>>, FormatError> {
        self.core.read_entry_bounded(path, max_entry_bytes)
    }

    /// Stream-verify CRC-32, compression support, uncompressed size, and cumulative byte budget
    /// for every indexed entry that has not yet been read, using a fixed 16 KiB scratch buffer
    /// without retaining decoded entry payloads in memory.
    pub fn verify_unread_entries_streaming(&mut self) -> Result<(), FormatError> {
        self.core.verify_unread_entries_streaming()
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
        self.core.entries.iter().filter(|(_, entry)| !entry.was_read).map(|(path, _)| path.as_str())
    }

    /// Iterate over metadata for unread entries without decompressing them.
    pub fn unread_entries(&self) -> impl Iterator<Item = ZipEntryInfo> + '_ {
        self.core.entries.values().filter(|entry| !entry.was_read).map(|entry| entry.cd.to_info())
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
    core: ZipIndexCore<FileBackend>,
}

impl ZipFileIndex {
    /// Open `path` as a bounded regular file (enforcing `max_file_bytes`), index its central
    /// directory under strict native path rules with upfront cumulative budget enforcement, and
    /// defer entry decompression to [`Self::read_entry`].
    pub(crate) fn open_path(path: &Path, limits: ZipLimits, max_file_bytes: usize) -> Result<Self, FormatError> {
        Self::open_path_with_options(path, limits, max_file_bytes, ZipReadOptions::strict(), true)
    }

    /// Open `path` as a bounded regular file (enforcing `max_file_bytes`), index its central
    /// directory under explicit [`ZipReadOptions`], and defer entry decompression to
    /// [`Self::read_entry`] / [`Self::read_entry_bounded`].
    pub(crate) fn open_path_with_options(
        path: &Path,
        limits: ZipLimits,
        max_file_bytes: usize,
        options: ZipReadOptions,
        enforce_total_budget: bool,
    ) -> Result<Self, FormatError> {
        let (file, file_len) = curvebook_platform::fs::open_regular_file_bounded(path, max_file_bytes)?;
        Self::from_bounded_file(file, file_len, limits, options, enforce_total_budget)
    }

    /// Open `path` as a bounded regular file without following symbolic links or reparse points
    /// (`CB-1269`), index its central directory under explicit [`ZipReadOptions`], and defer entry
    /// decompression to [`Self::read_entry`] / [`Self::read_entry_bounded`].
    pub(crate) fn open_path_no_follow_with_options(
        path: &Path,
        limits: ZipLimits,
        max_file_bytes: usize,
        options: ZipReadOptions,
        enforce_total_budget: bool,
    ) -> Result<Self, FormatError> {
        let (file, file_len) = curvebook_platform::fs::open_regular_file_bounded_no_follow(path, max_file_bytes).map_err(|err| match err {
            curvebook_platform::PlatformError::InvalidPath { .. } => FormatError::UnsafePath { path: path.display().to_string() },
            other => FormatError::from(other),
        })?;
        Self::from_bounded_file(file, file_len, limits, options, enforce_total_budget)
    }

    fn from_bounded_file(
        file: std::fs::File,
        file_len: u64,
        limits: ZipLimits,
        options: ZipReadOptions,
        enforce_total_budget: bool,
    ) -> Result<Self, FormatError> {
        let mut buf = vec![0_u8; RECOMMENDED_BUFFER_SIZE];
        let archive = open_raw_file_archive_with_comment_fallback(file, file_len, &mut buf, Some(limits.max_entries))?;
        let cd_entries = parse_file_central_directory(&archive, &mut buf, limits, options, enforce_total_budget)?;
        Ok(Self { core: ZipIndexCore::from_cd_entries(FileBackend { archive, file_len }, limits, cd_entries) })
    }

    /// Iterate over all indexed file entry paths in deterministic sorted order.
    pub(crate) fn entry_names(&self) -> impl Iterator<Item = &str> {
        self.core.entries.keys().map(String::as_str)
    }

    /// Inspect central-directory metadata for `path` without decompressing it.
    #[must_use]
    pub(crate) fn entry_info(&self, path: &str) -> Option<ZipEntryInfo> {
        self.core.entries.get(path).map(|entry| entry.cd.to_info())
    }

    /// Decompress and CRC-verify `path` on demand directly from the backing file descriptor.
    pub(crate) fn read_entry(&mut self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        self.core.read_entry_bounded(path, self.core.limits.max_entry_uncompressed_bytes)
    }

    /// Decompress and CRC-verify `path` on demand directly from the backing file descriptor,
    /// capping the per-entry read at `self.limits.max_entry_uncompressed_bytes.min(max_entry_bytes)`
    /// before decompressing or reserving output buffers.
    pub(crate) fn read_entry_bounded(&mut self, path: &str, max_entry_bytes: u64) -> Result<Option<Vec<u8>>, FormatError> {
        self.core.read_entry_bounded(path, max_entry_bytes)
    }

    /// Stream-verify CRC-32, compression support, uncompressed size, and cumulative byte budget
    /// for every unread indexed entry into a fixed 16 KiB scratch buffer.
    pub(crate) fn verify_unread_entries_streaming(&mut self) -> Result<(), FormatError> {
        self.core.verify_unread_entries_streaming()
    }
}

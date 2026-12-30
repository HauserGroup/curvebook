use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use rawzip::{CompressionMethod, Crc32Option, DataDescriptorOutput, ZipArchiveWriter};

use crate::error::FormatError;

use super::{ZipLimits, sanitize_zip_path};

#[derive(Debug)]
struct ZipEntryPayload<'a> {
    data: Cow<'a, [u8]>,
    precomputed_crc32: Option<u32>,
}

/// Internal zero-copy deterministic ZIP archive builder accepting borrowed payloads and optional
/// precomputed CRC-32 checksums, writing entries sorted lexicographically by path.
#[derive(Debug)]
pub(crate) struct BorrowedZipWriter<'a> {
    entries: BTreeMap<String, ZipEntryPayload<'a>>,
    total_uncompressed: u64,
    limits: ZipLimits,
    compression: Compression,
    always_deflate: bool,
}

impl Default for BorrowedZipWriter<'_> {
    fn default() -> Self {
        Self::with_limits(ZipLimits::default())
    }
}

impl<'a> BorrowedZipWriter<'a> {
    #[must_use]
    pub(crate) fn with_limits(limits: ZipLimits) -> Self {
        Self { entries: BTreeMap::new(), total_uncompressed: 0, limits, compression: Compression::default(), always_deflate: false }
    }

    #[must_use]
    pub(crate) fn with_compression(mut self, compression: Compression) -> Self {
        self.compression = compression;
        self
    }

    #[must_use]
    pub(crate) fn with_always_deflate(mut self) -> Self {
        self.always_deflate = true;
        self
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
        let est_out_cap = usize::try_from(self.total_uncompressed / 2).unwrap_or(0).min(16 * 1024 * 1024);
        let mut out = Vec::with_capacity(est_out_cap);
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
            let deflated = prepare_entry_payload(name, raw, self.compression, self.always_deflate)?;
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

    /// Force every file entry to use `DEFLATE` (falling back to RFC 1951 uncompressed deflate
    /// blocks via `Compression::none()` for pre-compressed or incompressible payloads).
    ///
    /// Required for strict streaming ZIP / OPC readers (such as LibreOffice's OOXML loader) that
    /// reject `METHOD_STORED` entries carrying ZIP general-purpose bit flag 3 (data descriptors).
    #[must_use]
    pub fn with_always_deflate(mut self) -> Self {
        self.inner = self.inner.with_always_deflate();
        self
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

pub(super) fn is_precompressed_asset_name(name: &str) -> bool {
    let file_name = name.rsplit_once('/').map_or(name, |(_, file)| file);
    let Some((_, ext)) = file_name.rsplit_once('.') else {
        return false;
    };
    ext.eq_ignore_ascii_case("png")
        || ext.eq_ignore_ascii_case("jpg")
        || ext.eq_ignore_ascii_case("jpeg")
        || ext.eq_ignore_ascii_case("webp")
        || ext.eq_ignore_ascii_case("gif")
        || ext.eq_ignore_ascii_case("tif")
        || ext.eq_ignore_ascii_case("tiff")
}

fn encode_deflate_stored_blocks(raw: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut encoder = DeflateEncoder::new(Vec::with_capacity(raw.len().saturating_add(32)), Compression::none());
    encoder.write_all(raw)?;
    Ok(encoder.finish()?)
}

fn prepare_entry_payload(name: &str, raw: &[u8], compression: Compression, always_deflate: bool) -> Result<Option<Vec<u8>>, FormatError> {
    if is_precompressed_asset_name(name) {
        return if always_deflate { encode_deflate_stored_blocks(raw).map(Some) } else { Ok(None) };
    }
    let est_cap = (raw.len() / 2).min(8 * 1024 * 1024);
    let mut encoder = DeflateEncoder::new(Vec::with_capacity(est_cap), compression);
    encoder.write_all(raw)?;
    let deflated = encoder.finish()?;
    if deflated.len() < raw.len() {
        Ok(Some(deflated))
    } else if always_deflate {
        encode_deflate_stored_blocks(raw).map(Some)
    } else {
        Ok(None)
    }
}

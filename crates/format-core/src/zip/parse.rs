use std::borrow::Cow;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;

use flate2::read::DeflateDecoder;
use rawzip::{FileReader, ReaderAt, ZipArchive as RawZipArchive, ZipArchiveEntryWayfinder, ZipFileHeaderRecord, ZipLocator, ZipSliceArchive};

use crate::error::FormatError;

use super::cp437::decode_zip_entry_name;
use super::{
    FLAG_DATA_DESCRIPTOR, FLAG_ENCRYPTED, METHOD_DEFLATE, METHOD_STORED, ZipEntryInfo, ZipLimits, ZipReadOptions, sanitize_zip_path_with_options,
};

#[derive(Debug, Clone)]
pub(super) struct ParsedCdEntry {
    pub(super) path: String,
    pub(super) is_dir: bool,
    pub(super) flags: u16,
    pub(super) method: u16,
    pub(super) crc: u32,
    pub(super) compressed_size: u64,
    pub(super) uncompressed_size: u64,
    pub(super) wayfinder: ZipArchiveEntryWayfinder,
}

impl ParsedCdEntry {
    pub(super) fn to_info(&self) -> ZipEntryInfo {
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

pub(super) fn check_entry_budget(cd: &ParsedCdEntry, limits: ZipLimits, bytes_read: u64) -> Result<u64, FormatError> {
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

/// Whether the standard EOCD at the end of `bytes` (honoring an optional ZIP archive comment)
/// carries a ZIP64 sentinel (`0xFFFF`/`0xFFFF_FFFF`) in a disk, count, size, or offset field.
pub(crate) fn has_zip64_eocd_sentinel(bytes: &[u8]) -> bool {
    if bytes.len() < 22 {
        return false;
    }
    let min_pos = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    for pos in (min_pos..=bytes.len() - 22).rev() {
        if read_u32_le(bytes, pos) != Some(0x0605_4b50) {
            continue;
        }
        let Some(comment_len) = read_u16_le(bytes, pos + 20).map(usize::from) else {
            continue;
        };
        if pos.saturating_add(22).saturating_add(comment_len) != bytes.len() {
            continue;
        }
        return read_u16_le(bytes, pos + 4) == Some(u16::MAX)
            || read_u16_le(bytes, pos + 6) == Some(u16::MAX)
            || read_u16_le(bytes, pos + 8) == Some(u16::MAX)
            || read_u16_le(bytes, pos + 10) == Some(u16::MAX)
            || read_u32_le(bytes, pos + 12) == Some(u32::MAX)
            || read_u32_le(bytes, pos + 16) == Some(u32::MAX);
    }
    false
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
        validate_zip64_eocd_reader(reader, eocd_pos, &loc)
    } else {
        validate_zip32_eocd_fields(eocd_pos, disk, cd_disk, entries_disk, total_entries, cd_size, cd_offset)
    }
}

fn validate_zip64_eocd_reader<R: ReaderAt>(reader: &R, eocd_pos: u64, loc: &[u8; 20]) -> Result<(), FormatError> {
    let z64_disk = read_u32_le(loc, 4).unwrap_or(1);
    let z64_offset = read_u64_le(loc, 8).unwrap_or(u64::MAX);
    let total_disks = read_u32_le(loc, 16).unwrap_or(2);
    if z64_disk != 0 || total_disks > 1 {
        return Err(FormatError::InvalidZip { reason: String::from("multi-disk ZIP64 archives are not supported") });
    }
    let loc_pos = eocd_pos.saturating_sub(20);
    if z64_offset.checked_add(56).is_none_or(|end| end > loc_pos) {
        return Err(FormatError::InvalidZip { reason: String::from("ZIP64 EOCD record extends past locator") });
    }
    let mut z64_eocd = [0_u8; 56];
    reader.read_exact_at(&mut z64_eocd, z64_offset).map_err(|_| FormatError::InvalidZip { reason: String::from("truncated ZIP64 EOCD record") })?;
    if read_u32_le(&z64_eocd, 0) != Some(0x0606_4b50) {
        return Err(FormatError::InvalidZip { reason: String::from("invalid ZIP64 EOCD signature") });
    }
    let (
        Some(z64_record_size),
        Some(z64_disk_num),
        Some(z64_cd_start_disk),
        Some(z64_entries_disk),
        Some(z64_total_entries),
        Some(z64_cd_size),
        Some(z64_cd_offset),
    ) = (
        read_u64_le(&z64_eocd, 4),
        read_u32_le(&z64_eocd, 16),
        read_u32_le(&z64_eocd, 20),
        read_u64_le(&z64_eocd, 24),
        read_u64_le(&z64_eocd, 32),
        read_u64_le(&z64_eocd, 40),
        read_u64_le(&z64_eocd, 48),
    )
    else {
        return Err(FormatError::InvalidZip { reason: String::from("truncated ZIP64 EOCD record") });
    };
    if z64_record_size < 44 || z64_offset.checked_add(12).and_then(|p| p.checked_add(z64_record_size)).is_none_or(|end| end > loc_pos) {
        return Err(FormatError::InvalidZip { reason: String::from("invalid ZIP64 EOCD record size") });
    }
    if z64_disk_num != 0 || z64_cd_start_disk != 0 {
        return Err(FormatError::InvalidZip { reason: String::from("multi-disk ZIP64 archives are not supported") });
    }
    if z64_entries_disk != z64_total_entries {
        return Err(FormatError::InvalidZip { reason: String::from("inconsistent ZIP64 EOCD disk entry count") });
    }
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

pub(super) fn open_raw_archive_with_comment_fallback<'a>(
    bytes: &'a [u8],
    max_entries: Option<usize>,
) -> Result<ZipSliceArchive<Cow<'a, [u8]>>, FormatError> {
    match open_raw_archive(Cow::Borrowed(bytes), max_entries) {
        Ok(archive) => Ok(archive),
        Err(first_err) => {
            if let Some(stripped) = strip_comment_with_false_eocd(bytes) {
                return open_raw_archive(Cow::Owned(stripped), max_entries);
            }
            // A damaged ZIP64 archive is corrupt data, not an unsupported feature: the reader supports
            // ZIP64. Only the overwrite guard treats a ZIP64-sentinel failure as "may be newer" (`CB-1121`).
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

pub(super) fn open_raw_file_archive_with_comment_fallback(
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
    if tail_len >= 22
        && reader.read_exact_at(&mut tail, tail_start).is_ok()
        && let Some(pos) = find_earlier_eocd_in_tail(&tail)
    {
        let earlier_end = tail_start.saturating_add(pos as u64).saturating_add(22);
        let retry = ZipLocator::new()
            .locate_in_reader(reader, buf, earlier_end)
            .map_err(|(_, err)| FormatError::InvalidZip { reason: format!("invalid ZIP archive: {err}") })?;
        validate_raw_file_archive(&retry, file_len, max_entries)?;
        return Ok(retry);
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

pub(super) fn parse_central_directory<T: AsRef<[u8]>>(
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

pub(super) fn parse_file_central_directory(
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

pub(super) fn read_and_verify_entry<T: AsRef<[u8]>>(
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

pub(super) fn read_and_verify_entry_from_reader<R: Read>(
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
            // Pre-size from validated `cd.uncompressed_size` while bounding against tiny-input
            // zip-bomb headers claiming a huge uncompressed size (`CB-1199`).
            let ratio_cap = compressed_len.saturating_mul(16).max(1_048_576);
            let initial_cap = usize::try_from(cd.uncompressed_size.min(entry_cap).min(ratio_cap)).unwrap_or(0);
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

pub(super) fn verify_entry_stream<R: Read>(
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
    use super::{has_zip64_eocd_sentinel, open_raw_archive};
    use crate::error::FormatError;
    use crate::test_support::{RawZipEntry, build_raw_zip};

    #[test]
    fn has_zip64_eocd_sentinel_detects_commented_zip64_archives() {
        let mut eocd = Vec::new();
        eocd.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
        eocd.extend_from_slice(&0_u16.to_le_bytes());
        eocd.extend_from_slice(&0_u16.to_le_bytes());
        eocd.extend_from_slice(&u16::MAX.to_le_bytes());
        eocd.extend_from_slice(&u16::MAX.to_le_bytes());
        eocd.extend_from_slice(&u32::MAX.to_le_bytes());
        eocd.extend_from_slice(&u32::MAX.to_le_bytes());
        let comment = b"archive-level comment";
        eocd.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        eocd.extend_from_slice(comment);
        assert!(has_zip64_eocd_sentinel(&eocd), "ZIP64 sentinel must be detected even with trailing EOCD comment");
    }

    #[test]
    fn strict_eocd_rejects_spoofed_zip64_locator_and_invalid_zip64_fields() {
        // 1. Craft a ZIP32 archive whose central directory ends with a fake 20-byte PK\x06\x07 locator
        //    pointing to non-ZIP64 bytes, plus an inconsistent disk entry count in standard EOCD.
        let mut spoofed = build_raw_zip(&[RawZipEntry::stored(b"a.txt", b"hello")], b"");
        let eocd_pos = spoofed.len() - 22;
        let mut fake_loc = Vec::with_capacity(20);
        fake_loc.extend_from_slice(&0x0706_4b50_u32.to_le_bytes());
        fake_loc.extend_from_slice(&0_u32.to_le_bytes());
        fake_loc.extend_from_slice(&0_u64.to_le_bytes());
        fake_loc.extend_from_slice(&1_u32.to_le_bytes());
        let mut crafted = Vec::new();
        crafted.extend_from_slice(spoofed.get(..eocd_pos).unwrap_or(&[]));
        crafted.extend_from_slice(&fake_loc);
        // Corrupt entries_disk != total_entries in standard EOCD to verify fake locator cannot bypass checks.
        if let Some(slot) = spoofed.get_mut(eocd_pos + 8..eocd_pos + 10) {
            slot.copy_from_slice(&9_u16.to_le_bytes());
        }
        crafted.extend_from_slice(spoofed.get(eocd_pos..).unwrap_or(&[]));
        let err = open_raw_archive(crafted, None).expect_err("spoofed PK\\x06\\x07 locator must be rejected");
        assert!(matches!(err, FormatError::InvalidZip { .. }), "expected InvalidZip, got {err:?}");

        // 2. Valid PK\x06\x06 signature with mismatched entries_disk != total_entries must be rejected.
        let mut bad_z64 = Vec::new();
        let entry_zip = build_raw_zip(&[RawZipEntry::stored(b"a.txt", b"hi")], b"");
        let eocd_off = entry_zip.len() - 22;
        let cd_size = u32::from_le_bytes(entry_zip.get(eocd_off + 12..eocd_off + 16).unwrap_or(&[0; 4]).try_into().unwrap_or([0; 4]));
        let cd_off = u32::from_le_bytes(entry_zip.get(eocd_off + 16..eocd_off + 20).unwrap_or(&[0; 4]).try_into().unwrap_or([0; 4]));
        bad_z64.extend_from_slice(entry_zip.get(..eocd_off).unwrap_or(&[]));
        let z64_off = bad_z64.len() as u64;
        bad_z64.extend_from_slice(&0x0606_4b50_u32.to_le_bytes());
        bad_z64.extend_from_slice(&44_u64.to_le_bytes());
        bad_z64.extend_from_slice(&45_u16.to_le_bytes());
        bad_z64.extend_from_slice(&45_u16.to_le_bytes());
        bad_z64.extend_from_slice(&0_u32.to_le_bytes());
        bad_z64.extend_from_slice(&0_u32.to_le_bytes());
        bad_z64.extend_from_slice(&2_u64.to_le_bytes()); // entries_disk = 2
        bad_z64.extend_from_slice(&1_u64.to_le_bytes()); // total_entries = 1 (mismatch!)
        bad_z64.extend_from_slice(&u64::from(cd_size).to_le_bytes());
        bad_z64.extend_from_slice(&u64::from(cd_off).to_le_bytes());
        bad_z64.extend_from_slice(&0x0706_4b50_u32.to_le_bytes());
        bad_z64.extend_from_slice(&0_u32.to_le_bytes());
        bad_z64.extend_from_slice(&z64_off.to_le_bytes());
        bad_z64.extend_from_slice(&1_u32.to_le_bytes());
        bad_z64.extend_from_slice(entry_zip.get(eocd_off..).unwrap_or(&[]));
        let err2 = open_raw_archive(bad_z64, None).expect_err("mismatched ZIP64 entry counts must fail");
        assert!(matches!(err2, FormatError::InvalidZip { .. }), "expected InvalidZip, got {err2:?}");
    }
}

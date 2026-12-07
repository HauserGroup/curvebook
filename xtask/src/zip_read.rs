//! Minimal bounded pure-Rust ZIP reader for `xtask` asset, cleanroom, brand, and release checks.

use std::collections::BTreeSet;
use std::io::Read;

use flate2::read::DeflateDecoder;

const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const ZIP64_EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x06];
const ZIP64_EOCD_LOCATOR_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const LFH_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];
const EOCD_MIN_LEN: usize = 22;
const ZIP64_EOCD_MIN_LEN: usize = 56;
const ZIP64_EOCD_LOCATOR_LEN: usize = 20;
const ZIP64_EXTRA_HEADER_ID: u16 = 0x0001;
const EOCD_MAX_COMMENT: usize = 65_535;
const CD_FIXED_LEN: usize = 46;
const LFH_FIXED_LEN: usize = 30;
const MAX_ZIP_PATH_LEN: usize = 512;

/// Resource limits enforced when unpacking a ZIP archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipLimits {
    pub max_entries: usize,
    pub max_total_uncompressed_bytes: usize,
    pub max_entry_uncompressed_bytes: usize,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self { max_entries: 4_096, max_total_uncompressed_bytes: 128 * 1024 * 1024, max_entry_uncompressed_bytes: 64 * 1024 * 1024 }
    }
}

/// Decoded in-memory ZIP archive validated against [`ZipLimits`].
#[derive(Debug, Clone)]
pub struct ZipArchive {
    entries: Vec<(String, Vec<u8>)>,
    archive_comment: Vec<u8>,
    entry_comments: Vec<(String, Vec<u8>)>,
}

/// Returns `true` when `bytes` contains a valid trailing ZIP End-Of-Central-Directory record.
pub(crate) fn has_zip_eocd(bytes: &[u8]) -> bool {
    find_eocd(bytes).is_ok()
}

impl ZipArchive {
    /// Parses and decompresses every file entry from `bytes`, enforcing `limits`, CRC-32, and safe paths.
    pub fn from_bytes_with_limits(bytes: &[u8], limits: ZipLimits) -> Result<Self, String> {
        let eocd = find_eocd(bytes)?;
        let (legacy_disk, legacy_cd_disk, legacy_disk_entries, legacy_total_entries) =
            (read_u16_le(bytes, eocd + 4)?, read_u16_le(bytes, eocd + 6)?, read_u16_le(bytes, eocd + 8)?, read_u16_le(bytes, eocd + 10)?);
        let (legacy_cd_size, legacy_cd_offset, comment_len) =
            (read_u32_le(bytes, eocd + 12)?, read_u32_le(bytes, eocd + 16)?, usize::from(read_u16_le(bytes, eocd + 20)?));
        let archive_comment = bytes.get(eocd + EOCD_MIN_LEN..eocd + EOCD_MIN_LEN + comment_len).unwrap_or_default().to_vec();

        let has_zip64_sentinel = legacy_disk == u16::MAX
            || legacy_cd_disk == u16::MAX
            || legacy_disk_entries == u16::MAX
            || legacy_total_entries == u16::MAX
            || legacy_cd_size == u32::MAX
            || legacy_cd_offset == u32::MAX;
        let has_zip64_locator =
            eocd.checked_sub(ZIP64_EOCD_LOCATOR_LEN).is_some_and(|loc| bytes.get(loc..loc + 4) == Some(ZIP64_EOCD_LOCATOR_SIG.as_slice()));

        let (disk, cd_disk, disk_entries, total_entries_u64, cd_size_u64, cd_offset_u64, cd_end_limit) = if has_zip64_locator {
            let locator = eocd - ZIP64_EOCD_LOCATOR_LEN;
            let locator_disk = read_u32_le(bytes, locator + 4)?;
            let z64_eocd_offset_u64 = read_u64_le(bytes, locator + 8)?;
            let total_disks = read_u32_le(bytes, locator + 16)?;
            if locator_disk != 0 || total_disks > 1 {
                return Err(String::from("multi-disk ZIP archives are unsupported"));
            }
            let z64_eocd = usize::try_from(z64_eocd_offset_u64).map_err(|_| String::from("ZIP64 EOCD offset overflow"))?;
            if z64_eocd.checked_add(ZIP64_EOCD_MIN_LEN).is_none_or(|end| end > locator) {
                return Err(String::from("ZIP64 end-of-central-directory record out of bounds"));
            }
            if bytes.get(z64_eocd..z64_eocd + 4) != Some(ZIP64_EOCD_SIG.as_slice()) {
                return Err(String::from("invalid ZIP64 end-of-central-directory signature"));
            }
            let z64_record_size = read_u64_le(bytes, z64_eocd + 4)?;
            if z64_record_size < 44 {
                return Err(String::from("truncated ZIP64 end-of-central-directory record"));
            }
            let z64_record_size_usize = usize::try_from(z64_record_size).map_err(|_| String::from("ZIP64 EOCD size overflow"))?;
            if z64_eocd.checked_add(12).and_then(|v| v.checked_add(z64_record_size_usize)).is_none_or(|end| end > locator) {
                return Err(String::from("ZIP64 end-of-central-directory record exceeds locator"));
            }
            let z64_disk = read_u32_le(bytes, z64_eocd + 16)?;
            let z64_cd_disk = read_u32_le(bytes, z64_eocd + 20)?;
            let z64_disk_entries = read_u64_le(bytes, z64_eocd + 24)?;
            let z64_total_entries = read_u64_le(bytes, z64_eocd + 32)?;
            let z64_cd_size = read_u64_le(bytes, z64_eocd + 40)?;
            let z64_cd_offset = read_u64_le(bytes, z64_eocd + 48)?;
            if z64_disk != 0 || z64_cd_disk != 0 || z64_disk_entries != z64_total_entries {
                return Err(String::from("multi-disk ZIP archives are unsupported"));
            }
            (
                if legacy_disk == u16::MAX { z64_disk } else { u32::from(legacy_disk) },
                if legacy_cd_disk == u16::MAX { z64_cd_disk } else { u32::from(legacy_cd_disk) },
                if legacy_disk_entries == u16::MAX { z64_disk_entries } else { u64::from(legacy_disk_entries) },
                if legacy_total_entries == u16::MAX { z64_total_entries } else { u64::from(legacy_total_entries) },
                if legacy_cd_size == u32::MAX { z64_cd_size } else { u64::from(legacy_cd_size) },
                if legacy_cd_offset == u32::MAX { z64_cd_offset } else { u64::from(legacy_cd_offset) },
                z64_eocd,
            )
        } else {
            if has_zip64_sentinel {
                return Err(String::from("missing ZIP64 end-of-central-directory locator"));
            }
            (
                u32::from(legacy_disk),
                u32::from(legacy_cd_disk),
                u64::from(legacy_disk_entries),
                u64::from(legacy_total_entries),
                u64::from(legacy_cd_size),
                u64::from(legacy_cd_offset),
                eocd,
            )
        };

        if disk != 0 || cd_disk != 0 || disk_entries != total_entries_u64 {
            return Err(String::from("multi-disk ZIP archives are unsupported"));
        }
        let total_entries = usize::try_from(total_entries_u64).map_err(|_| String::from("ZIP entry count overflow"))?;
        if total_entries > limits.max_entries {
            return Err(format!("ZIP entry count {total_entries} exceeds limit {}", limits.max_entries));
        }
        let cd_start_raw = usize::try_from(cd_offset_u64).map_err(|_| String::from("ZIP central directory offset overflow"))?;
        let cd_size_usize = usize::try_from(cd_size_u64).map_err(|_| String::from("ZIP central directory size overflow"))?;
        let cd_end_raw = cd_start_raw.checked_add(cd_size_usize).ok_or_else(|| String::from("ZIP central directory offset overflow"))?;
        if cd_end_raw > cd_end_limit {
            return Err(String::from("ZIP central directory extends past end-of-central-directory"));
        }
        let (cd_start, cd_end, preamble_delta) = if total_entries > 0 && cd_end_raw < cd_end_limit {
            let delta = cd_end_limit - cd_end_raw;
            let adj_start = cd_start_raw.checked_add(delta).ok_or_else(|| String::from("ZIP central directory offset overflow"))?;
            let adj_end = adj_start.checked_add(cd_size_usize).ok_or_else(|| String::from("ZIP central directory offset overflow"))?;
            let raw_ok = cd_start_raw.checked_add(4).and_then(|e| bytes.get(cd_start_raw..e)) == Some(CD_SIG.as_slice());
            let adj_ok = adj_start.checked_add(4).and_then(|e| bytes.get(adj_start..e)) == Some(CD_SIG.as_slice());
            if raw_ok && adj_ok {
                return Err(String::from("ambiguous dual ZIP central directory (polyglot decoy)"));
            }
            if !raw_ok && adj_ok { (adj_start, adj_end, delta) } else { (cd_start_raw, cd_end_raw, 0) }
        } else {
            (cd_start_raw, cd_end_raw, 0)
        };

        let (mut cursor, mut total_uncompressed, mut seen) = (cd_start, 0usize, BTreeSet::new());
        let (mut entries, mut entry_comments) = (Vec::with_capacity(total_entries.min(256)), Vec::new());

        for _ in 0..total_entries {
            if cursor.checked_add(CD_FIXED_LEN).is_none_or(|end| end > cd_end) {
                return Err(String::from("truncated ZIP central directory header"));
            }
            if bytes.get(cursor..cursor + 4) != Some(CD_SIG.as_slice()) {
                return Err(String::from("invalid ZIP central directory signature"));
            }
            let version_made_by = read_u16_le(bytes, cursor + 4)?;
            let flags = read_u16_le(bytes, cursor + 8)?;
            let method = read_u16_le(bytes, cursor + 10)?;
            let expected_crc = read_u32_le(bytes, cursor + 16)?;
            let comp_size_u32 = read_u32_le(bytes, cursor + 20)?;
            let uncomp_size_u32 = read_u32_le(bytes, cursor + 24)?;
            let name_len = usize::from(read_u16_le(bytes, cursor + 28)?);
            let extra_len = usize::from(read_u16_le(bytes, cursor + 30)?);
            let comment_len = usize::from(read_u16_le(bytes, cursor + 32)?);
            let disk_start_u16 = read_u16_le(bytes, cursor + 34)?;
            let ext_attr = read_u32_le(bytes, cursor + 38)?;
            let lfh_offset_u32 = read_u32_le(bytes, cursor + 42)?;

            if (flags & 0x0001) != 0 {
                return Err(String::from("encrypted ZIP entries are unsupported"));
            }
            if matches!(version_made_by >> 8, 3 | 19) && ((ext_attr >> 16) & 0o17_0000) == 0o12_0000 {
                return Err(String::from("ZIP archive contains symlink entry"));
            }

            let name_start = cursor + CD_FIXED_LEN;
            let name_end = name_start.checked_add(name_len).ok_or_else(|| String::from("ZIP entry name overflow"))?;
            let comment_start = name_end.checked_add(extra_len).ok_or_else(|| String::from("ZIP extra length overflow"))?;
            let next_cursor = comment_start.checked_add(comment_len).ok_or_else(|| String::from("ZIP record length overflow"))?;
            if next_cursor > cd_end {
                return Err(String::from("ZIP central directory entry exceeds bounds"));
            }
            let extra_bytes = bytes.get(name_end..comment_start).ok_or_else(|| String::from("ZIP extra field out of bounds"))?;
            let (comp_size, uncomp_size, lfh_offset_raw, entry_disk_start) =
                resolve_zip64_cd_fields(extra_bytes, comp_size_u32, uncomp_size_u32, lfh_offset_u32, disk_start_u16)?;
            if entry_disk_start != 0 {
                return Err(String::from("multi-disk ZIP archives are unsupported"));
            }
            let lfh_offset = lfh_offset_raw.checked_add(preamble_delta).ok_or_else(|| String::from("ZIP local file header offset overflow"))?;
            let raw_name = std::str::from_utf8(bytes.get(name_start..name_end).ok_or_else(|| String::from("ZIP entry name out of bounds"))?)
                .map_err(|_| String::from("ZIP entry path is not valid UTF-8"))?;
            let comment_bytes = bytes.get(comment_start..next_cursor).unwrap_or_default();
            cursor = next_cursor;

            let is_dir = raw_name.ends_with('/');
            let normalized = sanitize_zip_path(if is_dir { raw_name.trim_end_matches('/') } else { raw_name })?;
            if !comment_bytes.is_empty() {
                entry_comments.push((normalized.clone(), comment_bytes.to_vec()));
            }
            if is_dir {
                if uncomp_size != 0 {
                    return Err(format!("ZIP directory entry `{raw_name}` has non-zero payload"));
                }
                continue;
            }
            if !seen.insert(normalized.to_ascii_lowercase()) {
                return Err(format!("duplicate or case-colliding ZIP entry `{normalized}`"));
            }
            if uncomp_size > limits.max_entry_uncompressed_bytes {
                return Err(format!("ZIP entry `{normalized}` exceeds single-entry uncompressed limit"));
            }
            total_uncompressed =
                total_uncompressed.checked_add(uncomp_size).ok_or_else(|| String::from("ZIP aggregate uncompressed size overflow"))?;
            if total_uncompressed > limits.max_total_uncompressed_bytes {
                return Err(format!("ZIP aggregate uncompressed size exceeds limit {}", limits.max_total_uncompressed_bytes));
            }

            let payload =
                read_entry_payload(bytes, &CdEntry { name: &normalized, lfh_offset, method, comp_size, uncomp_size, expected_crc }, limits)?;
            entries.push((normalized, payload));
        }
        if cursor != cd_end {
            return Err(String::from("ZIP central directory size mismatch"));
        }
        Ok(Self { entries, archive_comment, entry_comments })
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.entries.iter().map(|(n, b)| (n.as_str(), b.as_slice()))
    }

    pub fn archive_comment(&self) -> &[u8] {
        &self.archive_comment
    }

    pub fn entry_comments(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.entry_comments.iter().map(|(n, b)| (n.as_str(), b.as_slice()))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

pub(crate) fn find_eocd(bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < EOCD_MIN_LEN {
        return Err(String::from("input too small to be a ZIP archive"));
    }
    let min_pos = bytes.len().saturating_sub(EOCD_MIN_LEN + EOCD_MAX_COMMENT);
    for pos in (min_pos..=bytes.len() - EOCD_MIN_LEN).rev() {
        if bytes.get(pos..pos + 4) == Some(EOCD_SIG.as_slice()) && pos + EOCD_MIN_LEN + usize::from(read_u16_le(bytes, pos + 20)?) == bytes.len() {
            return Ok(pos);
        }
    }
    Err(String::from("missing ZIP end-of-central-directory record"))
}

struct CdEntry<'a> {
    name: &'a str,
    lfh_offset: usize,
    method: u16,
    comp_size: usize,
    uncomp_size: usize,
    expected_crc: u32,
}

fn read_entry_payload(bytes: &[u8], entry: &CdEntry<'_>, limits: ZipLimits) -> Result<Vec<u8>, String> {
    let CdEntry { name, lfh_offset, method, comp_size, uncomp_size, expected_crc } = *entry;
    if lfh_offset.checked_add(LFH_FIXED_LEN).is_none_or(|end| end > bytes.len()) || bytes.get(lfh_offset..lfh_offset + 4) != Some(LFH_SIG.as_slice())
    {
        return Err(format!("ZIP entry `{name}` has invalid local file header"));
    }
    let data_start = lfh_offset
        .checked_add(LFH_FIXED_LEN)
        .and_then(|v| v.checked_add(usize::from(read_u16_le(bytes, lfh_offset + 26).ok()?)))
        .and_then(|v| v.checked_add(usize::from(read_u16_le(bytes, lfh_offset + 28).ok()?)))
        .ok_or_else(|| format!("ZIP entry `{name}` data offset overflow"))?;
    let data_end = data_start.checked_add(comp_size).ok_or_else(|| format!("ZIP entry `{name}` payload length overflow"))?;
    let compressed = bytes.get(data_start..data_end).ok_or_else(|| format!("ZIP entry `{name}` payload truncated"))?;
    let out = match method {
        0 => {
            if comp_size != uncomp_size {
                return Err(format!("ZIP stored entry `{name}` length mismatch"));
            }
            compressed.to_vec()
        }
        8 => {
            let cap = uncomp_size.min(limits.max_entry_uncompressed_bytes);
            let mut buf = Vec::with_capacity(cap.min(1024 * 1024));
            DeflateDecoder::new(compressed)
                .take(cap.saturating_add(1) as u64)
                .read_to_end(&mut buf)
                .map_err(|e| format!("ZIP `{name}` deflate: {e}"))?;
            if buf.len() != uncomp_size {
                return Err(format!("ZIP entry `{name}` uncompressed size mismatch"));
            }
            buf
        }
        other => return Err(format!("ZIP entry `{name}` uses unsupported compression method {other}")),
    };
    if crc32fast::hash(&out) != expected_crc {
        return Err(format!("ZIP entry `{name}` CRC-32 mismatch"));
    }
    Ok(out)
}

fn sanitize_zip_path(raw: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw.len() > MAX_ZIP_PATH_LEN
        || raw.contains(['\0', '\\'])
        || raw.starts_with('/')
        || raw.as_bytes().get(1) == Some(&b':')
        || raw.split('/').any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err(format!("unsafe ZIP entry path `{raw}`"));
    }
    Ok(raw.to_owned())
}

pub(crate) fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let s = offset.checked_add(2).and_then(|e| bytes.get(offset..e)).ok_or_else(|| String::from("unexpected EOF reading ZIP u16"))?;
    Ok(u16::from_le_bytes(s.try_into().map_err(|_| String::from("invalid ZIP u16"))?))
}

pub(crate) fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let s = offset.checked_add(4).and_then(|e| bytes.get(offset..e)).ok_or_else(|| String::from("unexpected EOF reading ZIP u32"))?;
    Ok(u32::from_le_bytes(s.try_into().map_err(|_| String::from("invalid ZIP u32"))?))
}

pub(crate) fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let s = offset.checked_add(8).and_then(|e| bytes.get(offset..e)).ok_or_else(|| String::from("unexpected EOF reading ZIP u64"))?;
    Ok(u64::from_le_bytes(s.try_into().map_err(|_| String::from("invalid ZIP u64"))?))
}

fn resolve_zip64_cd_fields(
    extra: &[u8],
    comp_size_u32: u32,
    uncomp_size_u32: u32,
    lfh_offset_u32: u32,
    disk_start_u16: u16,
) -> Result<(usize, usize, usize, u32), String> {
    let need_uncomp = uncomp_size_u32 == u32::MAX;
    let need_comp = comp_size_u32 == u32::MAX;
    let need_offset = lfh_offset_u32 == u32::MAX;
    let need_disk = disk_start_u16 == u16::MAX;
    if !(need_uncomp || need_comp || need_offset || need_disk) {
        return Ok((comp_size_u32 as usize, uncomp_size_u32 as usize, lfh_offset_u32 as usize, u32::from(disk_start_u16)));
    }
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let header_id = read_u16_le(extra, pos)?;
        let data_len = usize::from(read_u16_le(extra, pos + 2)?);
        let data_start = pos + 4;
        let data_end = data_start.checked_add(data_len).ok_or_else(|| String::from("ZIP extra field overflow"))?;
        if data_end > extra.len() {
            return Err(String::from("truncated ZIP extra field"));
        }
        if header_id == ZIP64_EXTRA_HEADER_ID {
            let block = &extra[data_start..data_end];
            let mut cur = 0usize;
            let uncomp_u64 = if need_uncomp {
                let v = read_u64_le(block, cur)?;
                cur += 8;
                v
            } else {
                u64::from(uncomp_size_u32)
            };
            let comp_u64 = if need_comp {
                let v = read_u64_le(block, cur)?;
                cur += 8;
                v
            } else {
                u64::from(comp_size_u32)
            };
            let offset_u64 = if need_offset {
                let v = read_u64_le(block, cur)?;
                cur += 8;
                v
            } else {
                u64::from(lfh_offset_u32)
            };
            let disk = if need_disk { read_u32_le(block, cur)? } else { u32::from(disk_start_u16) };
            let comp = usize::try_from(comp_u64).map_err(|_| String::from("ZIP64 compressed size overflow"))?;
            let uncomp = usize::try_from(uncomp_u64).map_err(|_| String::from("ZIP64 uncompressed size overflow"))?;
            let offset = usize::try_from(offset_u64).map_err(|_| String::from("ZIP64 local header offset overflow"))?;
            return Ok((comp, uncomp, offset, disk));
        }
        pos = data_end;
    }
    Err(String::from("missing ZIP64 extended information extra field"))
}

#[cfg(test)]
pub(crate) struct TestZipWriter {
    entries: Vec<(String, Vec<u8>)>,
}

#[cfg(test)]
impl TestZipWriter {
    pub(crate) fn new() -> Self {
        Self { entries: Vec::new() }
    }

    pub(crate) fn add_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.entries.push((name.to_owned(), bytes));
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, String> {
        let (mut out, mut cd) = (Vec::new(), Vec::new());
        for (name, data) in &self.entries {
            let offset = u32::try_from(out.len()).map_err(|_| String::from("test zip overflow"))?;
            let size = u32::try_from(data.len()).map_err(|_| String::from("test zip entry overflow"))?;
            let name_len = u16::try_from(name.len()).map_err(|_| String::from("test zip name overflow"))?;
            let crc = crc32fast::hash(data);
            for chunk in [
                &LFH_SIG[..],
                &20u16.to_le_bytes(),
                &[0; 8],
                &crc.to_le_bytes(),
                &size.to_le_bytes(),
                &size.to_le_bytes(),
                &name_len.to_le_bytes(),
                &[0; 2],
                name.as_bytes(),
                data,
            ] {
                out.extend_from_slice(chunk);
            }
            for chunk in [
                &CD_SIG[..],
                &20u16.to_le_bytes(),
                &20u16.to_le_bytes(),
                &[0; 8],
                &crc.to_le_bytes(),
                &size.to_le_bytes(),
                &size.to_le_bytes(),
                &name_len.to_le_bytes(),
                &[0; 12],
                &offset.to_le_bytes(),
                name.as_bytes(),
            ] {
                cd.extend_from_slice(chunk);
            }
        }
        let cd_offset = u32::try_from(out.len()).map_err(|_| String::from("test zip cd offset overflow"))?;
        let cd_size = u32::try_from(cd.len()).map_err(|_| String::from("test zip cd size overflow"))?;
        let count = u16::try_from(self.entries.len()).map_err(|_| String::from("test zip entry count overflow"))?;
        for chunk in
            [&cd[..], &EOCD_SIG, &[0; 4], &count.to_le_bytes(), &count.to_le_bytes(), &cd_size.to_le_bytes(), &cd_offset.to_le_bytes(), &[0; 2]]
        {
            out.extend_from_slice(chunk);
        }
        Ok(out)
    }

    pub(crate) fn finish_zip64(self, with_entry_extra: bool) -> Result<Vec<u8>, String> {
        let (mut out, mut cd) = (Vec::new(), Vec::new());
        for (name, data) in &self.entries {
            let offset = u64::try_from(out.len()).map_err(|_| String::from("test zip64 offset overflow"))?;
            let size = u64::try_from(data.len()).map_err(|_| String::from("test zip64 entry overflow"))?;
            let name_len = u16::try_from(name.len()).map_err(|_| String::from("test zip64 name overflow"))?;
            let crc = crc32fast::hash(data);
            let lfh_size = u32::try_from(size).map_err(|_| String::from("test zip64 lfh size overflow"))?;
            for chunk in [
                &LFH_SIG[..],
                &45u16.to_le_bytes(),
                &[0; 8],
                &crc.to_le_bytes(),
                &lfh_size.to_le_bytes(),
                &lfh_size.to_le_bytes(),
                &name_len.to_le_bytes(),
                &[0; 2],
                name.as_bytes(),
                data,
            ] {
                out.extend_from_slice(chunk);
            }
            let (cd_size_field, cd_offset_field, extra) = if with_entry_extra {
                let mut ex = Vec::with_capacity(28);
                ex.extend_from_slice(&ZIP64_EXTRA_HEADER_ID.to_le_bytes());
                ex.extend_from_slice(&24u16.to_le_bytes());
                ex.extend_from_slice(&size.to_le_bytes());
                ex.extend_from_slice(&size.to_le_bytes());
                ex.extend_from_slice(&offset.to_le_bytes());
                (u32::MAX, u32::MAX, ex)
            } else {
                let off32 = u32::try_from(offset).map_err(|_| String::from("test zip64 cd offset overflow"))?;
                (lfh_size, off32, Vec::new())
            };
            let extra_len = u16::try_from(extra.len()).map_err(|_| String::from("test zip64 extra overflow"))?;
            for chunk in [
                &CD_SIG[..],
                &45u16.to_le_bytes(),
                &45u16.to_le_bytes(),
                &[0; 8],
                &crc.to_le_bytes(),
                &cd_size_field.to_le_bytes(),
                &cd_size_field.to_le_bytes(),
                &name_len.to_le_bytes(),
                &extra_len.to_le_bytes(),
                &[0; 10],
                &cd_offset_field.to_le_bytes(),
                name.as_bytes(),
                &extra,
            ] {
                cd.extend_from_slice(chunk);
            }
        }
        let cd_offset = u64::try_from(out.len()).map_err(|_| String::from("test zip64 cd offset overflow"))?;
        let cd_size = u64::try_from(cd.len()).map_err(|_| String::from("test zip64 cd size overflow"))?;
        let count = u64::try_from(self.entries.len()).map_err(|_| String::from("test zip64 count overflow"))?;
        out.extend_from_slice(&cd);
        let z64_eocd_offset = u64::try_from(out.len()).map_err(|_| String::from("test zip64 eocd offset overflow"))?;
        // ZIP64 EOCD record (56 bytes, record_size = 44)
        for chunk in [
            &ZIP64_EOCD_SIG[..],
            &44u64.to_le_bytes(),
            &45u16.to_le_bytes(),
            &45u16.to_le_bytes(),
            &0u32.to_le_bytes(),
            &0u32.to_le_bytes(),
            &count.to_le_bytes(),
            &count.to_le_bytes(),
            &cd_size.to_le_bytes(),
            &cd_offset.to_le_bytes(),
        ] {
            out.extend_from_slice(chunk);
        }
        // ZIP64 EOCD locator (20 bytes, single disk)
        for chunk in [&ZIP64_EOCD_LOCATOR_SIG[..], &0u32.to_le_bytes(), &z64_eocd_offset.to_le_bytes(), &1u32.to_le_bytes()] {
            out.extend_from_slice(chunk);
        }
        // Legacy EOCD with all ZIP64 sentinel values (matching Windows MSIX packages)
        for chunk in [
            &EOCD_SIG[..],
            &u16::MAX.to_le_bytes(),
            &u16::MAX.to_le_bytes(),
            &u16::MAX.to_le_bytes(),
            &u16::MAX.to_le_bytes(),
            &u32::MAX.to_le_bytes(),
            &u32::MAX.to_le_bytes(),
            &0u16.to_le_bytes(),
        ] {
            out.extend_from_slice(chunk);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb211_zip64_single_disk_roundtrip_multidisk_rejection_and_brand_gate() {
        let mut zw = TestZipWriter::new();
        zw.add_file("AppxManifest.xml", b"<Package>CurveBook</Package>".to_vec()).unwrap();
        zw.add_file("assets/readme.txt", b"clean payload".to_vec()).unwrap();
        let bytes = zw.finish_zip64(true).unwrap();

        let arc = ZipArchive::from_bytes_with_limits(&bytes, ZipLimits::default()).unwrap();
        assert_eq!(
            arc.iter().collect::<Vec<_>>(),
            vec![("AppxManifest.xml", b"<Package>CurveBook</Package>".as_slice()), ("assets/readme.txt", b"clean payload".as_slice())]
        );

        // Multi-disk ZIP64 locator (total_disks = 2) must still be rejected.
        let mut multi = bytes.clone();
        let eocd = find_eocd(&multi).unwrap();
        let locator = eocd - ZIP64_EOCD_LOCATOR_LEN;
        multi[locator + 16..locator + 20].copy_from_slice(&2u32.to_le_bytes());
        assert!(ZipArchive::from_bytes_with_limits(&multi, ZipLimits::default()).unwrap_err().contains("multi-disk"));

        // Exercise a small ZIP64 .msix package through the brand gate dist scanner.
        let tmp = std::env::temp_dir().join(format!("cb211-zip64-brand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let pkg = tmp.join("curvebook.msix");
        std::fs::write(&pkg, &bytes).unwrap();
        let (stats, hits) = crate::brands::scan_dist_artefacts_with_stats(&tmp).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(stats.files, 1);
        assert_eq!(stats.archive_entries, 2);
        assert!(hits.is_empty(), "expected clean ZIP64 package, got hits: {hits:?}");
    }

    #[test]
    fn roundtrip_limits_traversal_crc_case_collision_and_symlinks() {
        let mut zw = TestZipWriter::new();
        zw.add_file("dir/hello.txt", b"hello world".to_vec()).unwrap();
        let bytes = zw.finish().unwrap();
        let arc = ZipArchive::from_bytes_with_limits(&bytes, ZipLimits::default()).unwrap();
        assert_eq!(arc.iter().collect::<Vec<_>>(), vec![("dir/hello.txt", b"hello world".as_slice())]);
        assert!(
            ZipArchive::from_bytes_with_limits(
                &bytes,
                ZipLimits { max_entries: 1, max_total_uncompressed_bytes: 5, max_entry_uncompressed_bytes: 5 }
            )
            .is_err()
        );

        let mut bad = TestZipWriter::new();
        bad.add_file("../escape.txt", b"bad".to_vec()).unwrap();
        assert!(ZipArchive::from_bytes_with_limits(&bad.finish().unwrap(), ZipLimits::default()).is_err());

        let mut corrupt = bytes.clone();
        let idx = corrupt.windows(11).position(|w| w == b"hello world").unwrap();
        corrupt[idx] ^= 0xff;
        assert!(ZipArchive::from_bytes_with_limits(&corrupt, ZipLimits::default()).is_err());

        let mut dup = TestZipWriter::new();
        dup.add_file("doc/README.txt", b"a".to_vec()).unwrap();
        dup.add_file("doc/readme.txt", b"b".to_vec()).unwrap();
        assert!(ZipArchive::from_bytes_with_limits(&dup.finish().unwrap(), ZipLimits::default()).unwrap_err().contains("case-colliding"));

        let mut sym = TestZipWriter::new();
        sym.add_file("link.txt", b"/etc/passwd".to_vec()).unwrap();
        let mut sbytes = sym.finish().unwrap();
        let cd = sbytes.windows(4).position(|w| w == CD_SIG).unwrap();
        sbytes[cd + 4..cd + 6].copy_from_slice(&((19u16 << 8) | 20u16).to_le_bytes());
        sbytes[cd + 38..cd + 42].copy_from_slice(&(0o12_0777u32 << 16).to_le_bytes());
        assert!(ZipArchive::from_bytes_with_limits(&sbytes, ZipLimits::default()).unwrap_err().contains("symlink"));
    }
}

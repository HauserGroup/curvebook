//! Bounded pure-Rust ZIP reader for `xtask` asset, cleanroom, brand, and release checks,
//! backed by `rawzip` (zero-dep, `#![forbid(unsafe_code)]`) and `flate2`, with CurveBook's
//! entry/byte limits, path safety, symlink, multi-disk, and case-collision checks.

use std::collections::BTreeSet;
use std::io::Read;

use flate2::read::DeflateDecoder;
use rawzip::{CompressionMethod, ZipArchive as RawZipArchive};

const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const ZIP64_EOCD_LOCATOR_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const EOCD_MIN_LEN: usize = 22;
const ZIP64_EOCD_LOCATOR_LEN: usize = 20;
const EOCD_MAX_COMMENT: usize = 65_535;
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
        reject_multi_disk(bytes)?;
        let archive = RawZipArchive::from_slice(bytes).map_err(|e| format!("invalid ZIP archive: {e}"))?;
        let hint = usize::try_from(archive.entries_hint()).map_err(|_| String::from("ZIP entry count overflow"))?;
        if hint > limits.max_entries {
            return Err(format!("ZIP archive has {hint} entries, exceeding limit {}", limits.max_entries));
        }
        let archive_comment = archive.comment().as_bytes().to_vec();
        let (mut entries, mut entry_comments) = (Vec::with_capacity(hint.min(256)), Vec::new());
        let (mut seen_ci, mut seen_entries, mut total_bytes) = (BTreeSet::new(), 0usize, 0usize);

        let mut iter = archive.entries();
        while let Some(header) = iter.next_entry().map_err(|e| format!("ZIP central directory error: {e}"))? {
            seen_entries += 1;
            if seen_entries > limits.max_entries {
                return Err(format!("ZIP archive exceeds entry limit {}", limits.max_entries));
            }
            let raw_name = std::str::from_utf8(header.file_path().as_bytes()).map_err(|_| String::from("ZIP entry name is not valid UTF-8"))?;
            if header.mode().is_symlink() {
                return Err(format!("ZIP entry `{raw_name}` is a symlink"));
            }
            let comment = header.comment().as_bytes().to_vec();
            if header.is_dir() || raw_name.ends_with('/') {
                let trimmed = raw_name.trim_end_matches('/');
                if !trimmed.is_empty() {
                    let normalized = sanitize_zip_path(trimmed)?;
                    if !comment.is_empty() {
                        entry_comments.push((normalized, comment));
                    }
                }
                continue;
            }
            let normalized = sanitize_zip_path(raw_name)?;
            if !seen_ci.insert(normalized.to_ascii_lowercase()) {
                return Err(format!("ZIP contains duplicate/case-colliding entry `{normalized}`"));
            }
            if !comment.is_empty() {
                entry_comments.push((normalized.clone(), comment));
            }
            let declared =
                usize::try_from(header.uncompressed_size_hint()).map_err(|_| format!("ZIP entry `{normalized}` uncompressed size overflow"))?;
            if declared > limits.max_entry_uncompressed_bytes {
                return Err(format!("ZIP entry `{normalized}` exceeds single-entry byte limit"));
            }
            total_bytes = total_bytes.checked_add(declared).ok_or_else(|| String::from("ZIP total uncompressed byte limit overflow"))?;
            if total_bytes > limits.max_total_uncompressed_bytes {
                return Err(String::from("ZIP archive exceeds total uncompressed byte limit"));
            }
            let local = archive.get_entry(header.wayfinder()).map_err(|e| format!("ZIP entry `{normalized}` local header: {e}"))?;
            let payload = read_verified_payload(&local, header.compression_method(), &normalized, declared, limits)?;
            entries.push((normalized, payload));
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

/// Central-directory metadata for a single ZIP entry parsed lazily without decompressing payloads.
#[derive(Debug, Clone)]
pub struct LazyZipEntry {
    pub normalized_name: String,
    pub method: u16,
    pub expected_crc: u32,
    pub uncomp_size: u64,
    pub wayfinder: rawzip::ZipArchiveEntryWayfinder,
    pub is_dir: bool,
}

/// Central-directory index parsed lazily via [`parse_lazy_zip_cd`] without inflating entry payloads.
#[derive(Debug, Clone)]
pub struct LazyZipMeta {
    pub entries: Vec<LazyZipEntry>,
    pub uses_zip64: bool,
    pub has_backslash_paths: bool,
    pub has_non_utf8_names: bool,
    pub compression_methods: BTreeSet<u16>,
}

/// Parse only the ZIP central directory up to `max_entries`, without decompressing any payload.
pub fn parse_lazy_zip_cd(bytes: &[u8], max_entries: usize) -> Result<LazyZipMeta, String> {
    let archive = RawZipArchive::from_slice(bytes).map_err(|_| String::from("zip_invalid_archive"))?;
    let hint = usize::try_from(archive.entries_hint()).map_err(|_| String::from("zip_entry_count_overflow"))?;
    if hint > max_entries {
        return Err(String::from("zip_entry_limit_exceeded"));
    }
    let mut entries = Vec::with_capacity(hint.min(1024));
    let mut uses_zip64 = archive.entries_hint() >= u64::from(u16::MAX);
    let mut has_backslash_paths = false;
    let mut has_non_utf8_names = false;
    let mut compression_methods = BTreeSet::new();

    let mut iter = archive.entries();
    while let Some(header) = iter.next_entry().map_err(|_| String::from("zip_cd_corrupt_header"))? {
        if entries.len() >= max_entries {
            return Err(String::from("zip_entry_limit_exceeded"));
        }
        let raw_name_bytes = header.file_path().as_bytes();
        let raw_name = match std::str::from_utf8(raw_name_bytes) {
            Ok(s) => s.to_owned(),
            Err(_) => {
                has_non_utf8_names = true;
                String::from_utf8_lossy(raw_name_bytes).into_owned()
            }
        };
        if raw_name.contains('\\') {
            has_backslash_paths = true;
        }
        let normalized_name = raw_name.replace('\\', "/");
        let is_dir = header.is_dir() || normalized_name.ends_with('/');
        let method = header.compression_method().as_u16();
        let comp_size = header.compressed_size_hint();
        let uncomp_size = header.uncompressed_size_hint();
        if comp_size >= u64::from(u32::MAX) || uncomp_size >= u64::from(u32::MAX) {
            uses_zip64 = true;
        }
        if !is_dir {
            compression_methods.insert(method);
        }
        entries.push(LazyZipEntry { normalized_name, method, expected_crc: header.crc32(), uncomp_size, wayfinder: header.wayfinder(), is_dir });
    }

    Ok(LazyZipMeta { entries, uses_zip64, has_backslash_paths, has_non_utf8_names, compression_methods })
}

/// Decompress and CRC-32-verify a single entry from [`LazyZipMeta`] within `max_entry` and `budget`.
pub fn read_lazy_entry(bytes: &[u8], entry: &LazyZipEntry, max_entry: usize, budget: &mut usize) -> Result<Vec<u8>, String> {
    let uncomp = usize::try_from(entry.uncomp_size).map_err(|_| String::from("entry_size_overflow"))?;
    if uncomp > max_entry || uncomp > *budget {
        return Err(String::from("entry_budget_exceeded"));
    }
    let archive = RawZipArchive::from_slice(bytes).map_err(|_| String::from("zip_invalid_archive"))?;
    let local = archive.get_entry(entry.wayfinder).map_err(|_| String::from("invalid_lfh"))?;
    let compressed = local.data();

    let out = match entry.method {
        0 => {
            if compressed.len() != uncomp {
                return Err(String::from("entry_size_mismatch_or_budget_exceeded"));
            }
            compressed.to_vec()
        }
        8 => {
            let cap = u64::try_from(uncomp.saturating_add(1)).unwrap_or(u64::MAX);
            let mut dec = DeflateDecoder::new(compressed).take(cap);
            let mut buf = Vec::with_capacity(uncomp.min(1024 * 1024));
            dec.read_to_end(&mut buf).map_err(|_| String::from("deflate_error"))?;
            buf
        }
        _ => return Err(String::from("unsupported_compression")),
    };
    if out.len() > max_entry || out.len() > *budget || out.len() != uncomp {
        return Err(String::from("entry_size_mismatch_or_budget_exceeded"));
    }
    if crc32fast::hash(&out) != entry.expected_crc {
        return Err(String::from("crc_mismatch"));
    }
    *budget = budget.saturating_sub(out.len());
    Ok(out)
}

fn read_verified_payload(
    local: &rawzip::ZipSliceEntry<'_>,
    method: CompressionMethod,
    name: &str,
    declared: usize,
    limits: ZipLimits,
) -> Result<Vec<u8>, String> {
    let cap = limits.max_entry_uncompressed_bytes;
    let mut payload = Vec::with_capacity(declared.min(1024 * 1024));
    match method {
        CompressionMethod::STORE => {
            local
                .verifying_reader(local.data())
                .take(cap.saturating_add(1) as u64)
                .read_to_end(&mut payload)
                .map_err(|e| format!("ZIP stored entry `{name}` read failed: {e}"))?;
        }
        CompressionMethod::DEFLATE => {
            local
                .verifying_reader(DeflateDecoder::new(local.data()))
                .take(cap.saturating_add(1) as u64)
                .read_to_end(&mut payload)
                .map_err(|e| format!("ZIP entry `{name}` deflate failed: {e}"))?;
        }
        other => return Err(format!("ZIP entry `{name}` uses unsupported compression method {other:?}")),
    }
    if payload.len() > cap {
        return Err(format!("ZIP entry `{name}` exceeds single-entry byte limit"));
    }
    if payload.len() != declared {
        return Err(format!("ZIP entry `{name}` uncompressed size mismatch"));
    }
    Ok(payload)
}

fn reject_multi_disk(bytes: &[u8]) -> Result<(), String> {
    let eocd = find_eocd(bytes)?;
    let (disk, cd_disk) = (read_u16_le(bytes, eocd + 4)?, read_u16_le(bytes, eocd + 6)?);
    let has_zip64_locator = eocd >= ZIP64_EOCD_LOCATOR_LEN
        && bytes.get(eocd - ZIP64_EOCD_LOCATOR_LEN..eocd - ZIP64_EOCD_LOCATOR_LEN + 4) == Some(ZIP64_EOCD_LOCATOR_SIG.as_slice());
    if has_zip64_locator {
        let loc = eocd - ZIP64_EOCD_LOCATOR_LEN;
        let cd_start_disk = read_u32_le(bytes, loc + 4)?;
        let total_disks = read_u32_le(bytes, loc + 16)?;
        if cd_start_disk != 0 || total_disks > 1 {
            return Err(String::from("multi-disk ZIP64 archives are not supported"));
        }
    } else if disk != 0 || cd_disk != 0 {
        return Err(String::from("multi-disk ZIP archives are not supported"));
    }
    Ok(())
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
        self.finish_zip64(false)
    }

    pub(crate) fn finish_zip64(self, force_zip64: bool) -> Result<Vec<u8>, String> {
        use std::io::Write;

        let mut out = Vec::new();
        let mut archive = rawzip::ZipArchiveWriter::new(&mut out);
        for (name, data) in self.entries {
            let (mut entry, config) =
                archive.new_file(&name).compression_method(CompressionMethod::STORE).start().map_err(|e| format!("test zip start_file: {e}"))?;
            let mut writer = config.wrap(&mut entry);
            writer.write_all(&data).map_err(|e| format!("test zip write: {e}"))?;
            let (_, desc) = writer.finish().map_err(|e| format!("test zip wrap finish: {e}"))?;
            entry.finish(desc).map_err(|e| format!("test zip entry finish: {e}"))?;
        }
        archive.finish().map_err(|e| format!("test zip finish: {e}"))?;
        if !force_zip64 {
            return Ok(out);
        }
        // Splice a valid single-disk ZIP64 EOCD record + locator right before the legacy EOCD.
        let eocd_pos = find_eocd(&out)?;
        let entries = u64::from(read_u16_le(&out, eocd_pos + 10)?);
        let cd_size = u64::from(read_u32_le(&out, eocd_pos + 12)?);
        let cd_offset = u64::from(read_u32_le(&out, eocd_pos + 16)?);
        let mut legacy_eocd = out.split_off(eocd_pos);
        let zip64_eocd_offset = out.len() as u64;
        for chunk in [
            &[0x50u8, 0x4b, 0x06, 0x06][..],
            &44u64.to_le_bytes(),
            &45u16.to_le_bytes(),
            &45u16.to_le_bytes(),
            &0u32.to_le_bytes(),
            &0u32.to_le_bytes(),
            &entries.to_le_bytes(),
            &entries.to_le_bytes(),
            &cd_size.to_le_bytes(),
            &cd_offset.to_le_bytes(),
            &ZIP64_EOCD_LOCATOR_SIG[..],
            &0u32.to_le_bytes(),
            &zip64_eocd_offset.to_le_bytes(),
            &1u32.to_le_bytes(),
        ] {
            out.extend_from_slice(chunk);
        }
        legacy_eocd[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
        legacy_eocd[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
        legacy_eocd[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        legacy_eocd[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        out.extend_from_slice(&legacy_eocd);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];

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
        bad.add_file("aa/escape.txt", b"bad".to_vec()).unwrap();
        let mut bad_bytes = bad.finish().unwrap();
        // `rawzip::ZipArchiveWriter` strips `../` on write, so patch the raw entry name in place.
        while let Some(pos) = bad_bytes.windows(13).position(|w| w == b"aa/escape.txt") {
            bad_bytes[pos..pos + 3].copy_from_slice(b"../");
        }
        assert!(ZipArchive::from_bytes_with_limits(&bad_bytes, ZipLimits::default()).is_err());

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

    #[test]
    fn eocd_comments_read_u16_le_and_lazy_entry_roundtrip_and_errors() {
        use std::io::Write;

        let mut zw = TestZipWriter::new();
        zw.add_file("dir/hello.txt", b"hello world".to_vec()).unwrap();
        let bytes = zw.finish().unwrap();

        assert!(has_zip_eocd(&bytes));
        assert!(!has_zip_eocd(b"not a zip"));
        assert!(!has_zip_eocd(b""));

        assert_eq!(read_u16_le(&[0x34, 0x12, 0x99], 0).unwrap(), 0x1234);
        assert_eq!(read_u16_le(&[0x34, 0x12, 0x99], 1).unwrap(), 0x9912);
        assert!(read_u16_le(&[0x34], 0).is_err());
        assert!(read_u16_le(&[0x34, 0x12], usize::MAX).is_err());

        // Patch an entry comment into the CD header and an archive comment into the EOCD.
        let mut with_comments = bytes.clone();
        let entry_note = b"entry-note";
        let archive_note = b"archive-note";
        let cd = with_comments.windows(4).position(|w| w == CD_SIG).unwrap();
        let name_len = usize::from(read_u16_le(&with_comments, cd + 28).unwrap());
        let extra_len = usize::from(read_u16_le(&with_comments, cd + 30).unwrap());
        with_comments[cd + 32..cd + 34].copy_from_slice(&(entry_note.len() as u16).to_le_bytes());
        let insert_at = cd + 46 + name_len + extra_len;
        with_comments.splice(insert_at..insert_at, entry_note.iter().copied());
        let eocd = with_comments.windows(4).rposition(|w| w == EOCD_SIG).unwrap();
        let old_cd_size = read_u32_le(&with_comments, eocd + 12).unwrap();
        with_comments[eocd + 12..eocd + 16].copy_from_slice(&(old_cd_size + entry_note.len() as u32).to_le_bytes());
        with_comments[eocd + 20..eocd + 22].copy_from_slice(&(archive_note.len() as u16).to_le_bytes());
        with_comments.extend_from_slice(archive_note);

        let arc = ZipArchive::from_bytes_with_limits(&with_comments, ZipLimits::default()).unwrap();
        assert_eq!(arc.archive_comment(), archive_note);
        assert_eq!(arc.entry_comments().collect::<Vec<_>>(), vec![("dir/hello.txt", entry_note.as_slice())]);
        let plain_arc = ZipArchive::from_bytes_with_limits(&bytes, ZipLimits::default()).unwrap();
        assert!(plain_arc.archive_comment().is_empty());
        assert_eq!(plain_arc.entry_comments().count(), 0);

        // Lazy entry read for STORE and error paths (budget, max_entry, CRC, unsupported method).
        let meta = parse_lazy_zip_cd(&bytes, 16).unwrap();
        let entry = &meta.entries[0];
        let mut budget = 100usize;
        assert_eq!(read_lazy_entry(&bytes, entry, 100, &mut budget).unwrap(), b"hello world");
        assert_eq!(budget, 100 - 11);

        let mut tiny_budget = 4usize;
        assert_eq!(read_lazy_entry(&bytes, entry, 100, &mut tiny_budget).unwrap_err(), "entry_budget_exceeded");
        let mut ok_budget = 100usize;
        assert_eq!(read_lazy_entry(&bytes, entry, 4, &mut ok_budget).unwrap_err(), "entry_budget_exceeded");

        let mut bad_crc = entry.clone();
        bad_crc.expected_crc ^= 1;
        assert_eq!(read_lazy_entry(&bytes, &bad_crc, 100, &mut ok_budget).unwrap_err(), "crc_mismatch");

        let mut bad_method = entry.clone();
        bad_method.method = 99;
        assert_eq!(read_lazy_entry(&bytes, &bad_method, 100, &mut ok_budget).unwrap_err(), "unsupported_compression");

        // Lazy entry read for DEFLATE.
        let mut deflate_zip = Vec::new();
        {
            let mut archive = rawzip::ZipArchiveWriter::new(&mut deflate_zip);
            let (mut zentry, config) = archive.new_file("deflated.txt").compression_method(CompressionMethod::DEFLATE).start().unwrap();
            let encoder = flate2::write::DeflateEncoder::new(&mut zentry, flate2::Compression::default());
            let mut writer = config.wrap(encoder);
            writer.write_all(b"deflated payload content").unwrap();
            let (encoder, desc) = writer.finish().unwrap();
            encoder.finish().unwrap();
            zentry.finish(desc).unwrap();
            archive.finish().unwrap();
        }
        let dmeta = parse_lazy_zip_cd(&deflate_zip, 16).unwrap();
        let mut dbudget = 100usize;
        assert_eq!(read_lazy_entry(&deflate_zip, &dmeta.entries[0], 100, &mut dbudget).unwrap(), b"deflated payload content");
        assert_eq!(dbudget, 100 - b"deflated payload content".len());
    }
}

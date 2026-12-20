//! ZIP archive read/write, platform I/O helpers, schema-version peek guards,
//! deterministic serialization, and compression/size limits.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufReader, BufWriter, Cursor, Read, Write};
use std::path::Path;

use curvebook_doc::{
    CURRENT_SCHEMA_VERSION, DataSheet, GraphSheet, ImageMimeKind, InfoSheet, LayoutSheet, LegacyLinkRef, NamedCheckpoint, ProjectDocument,
    ResultSheet, SheetId, SheetSection, ValidationMode,
};
use curvebook_platform::{ConfinedDir, FileFingerprint};
use flate2::Compression;
use flate2::write::DeflateEncoder;

use crate::csv::{CsvOptions, export_datasheet_to_csv, measure_datasheet_csv_bytes};
use crate::error::FormatError;
use crate::zip::{BorrowedZipWriter, BoundedByteCounter, ZipArchive, ZipEntryInfo, ZipFileIndex, ZipIndex, ZipLimits};

use super::streaming::{DocumentSchemaPeek, hydrate_archive_image_assets, parse_and_migrate_document_with_mode, peek_schema_version_prefix};
use super::unpacked::{
    combine_unpacked_entry_fingerprints, read_contained_file, read_contained_file_if_exists, read_contained_file_with_fingerprint,
    read_contained_file_with_fingerprint_if_exists,
};
use super::validation::{validate_post_parse_document, validate_project_document_with_flags};
use super::{
    ASSETS_DIR, ArchiveKind, ArchiveManifest, AssetManifestEntry, DOCUMENT_PATH, FORMAT_MAGIC, MANIFEST_PATH, MAX_ARCHIVE_ENTRY_BYTES,
    MAX_ARCHIVE_FILE_BYTES, MAX_ARCHIVE_UNCOMPRESSED_BYTES, MAX_MANIFEST_BYTES, SheetManifestEntry, native_archive_zip_limits,
    parse_and_validate_manifest, push_metadata_entries, unique_sheet_csv_path,
};

#[derive(Clone, Copy)]
pub(super) struct ArchiveOpenOptions {
    limits: ZipLimits,
    max_file_bytes: Option<usize>,
    expected_kind: Option<ArchiveKind>,
}

impl ArchiveOpenOptions {
    pub(super) const fn archive() -> Self {
        Self { limits: native_archive_zip_limits(), max_file_bytes: Some(MAX_ARCHIVE_FILE_BYTES), expected_kind: None }
    }

    pub(super) const fn with_limits(limits: ZipLimits) -> Self {
        Self { limits, max_file_bytes: None, expected_kind: None }
    }

    pub(super) const fn expecting(mut self, kind: ArchiveKind) -> Self {
        self.expected_kind = Some(kind);
        self
    }
}

pub enum ArchiveSource<'a> {
    ZipSlice(ZipIndex<'a>),
    ZipFile(ZipFileIndex),
    InMemory {
        files: &'a BTreeMap<String, Vec<u8>>,
        limits: ZipLimits,
        remaining_budget: u64,
    },
    UnpackedDir {
        snap_dir: &'a ConfinedDir,
        limits: ZipLimits,
        remaining_budget: u64,
        entry_fps: Option<BTreeMap<String, FileFingerprint>>,
    },
    UnpackedOverlay {
        overlay_dir: &'a ConfinedDir,
        fallback_dir: &'a ConfinedDir,
        limits: ZipLimits,
        remaining_budget: u64,
        entry_fps: Option<BTreeMap<String, FileFingerprint>>,
        overlay_paths: HashSet<String>,
    },
}

fn read_in_memory_entry_with_cap(
    files: &BTreeMap<String, Vec<u8>>,
    path: &str,
    cap: u64,
    remaining_budget: &mut u64,
) -> Result<Vec<u8>, FormatError> {
    let clean = crate::zip::sanitize_zip_path(path)?;
    let bytes = files.get(&clean).ok_or_else(|| FormatError::MissingArchiveEntry { path: clean.clone() })?;
    let entry_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if entry_len > cap {
        return Err(FormatError::ZipBomb {
            reason: format!("virtual workspace entry `{clean}` exceeds per-entry byte limit ({} > {cap})", bytes.len()),
        });
    }
    if entry_len > *remaining_budget {
        return Err(FormatError::ZipBomb {
            reason: format!("virtual workspace entry `{clean}` exceeds total byte budget ({} > {})", bytes.len(), *remaining_budget),
        });
    }
    *remaining_budget = remaining_budget.saturating_sub(entry_len);
    Ok(bytes.clone())
}

fn read_unpacked_entry_with_cap(
    dir: &ConfinedDir,
    path: &str,
    cap: u64,
    remaining_budget: &mut u64,
    entry_fps: &mut Option<BTreeMap<String, FileFingerprint>>,
) -> Result<Vec<u8>, FormatError> {
    if let Some(fps) = entry_fps.as_mut() {
        let (bytes, fp) = read_contained_file_with_fingerprint(dir, path, cap, remaining_budget)?;
        fps.insert(path.to_owned(), fp);
        Ok(bytes)
    } else {
        read_contained_file(dir, path, cap, remaining_budget)
    }
}

fn read_unpacked_overlay_entry_with_cap(
    overlay_dir: &ConfinedDir,
    fallback_dir: &ConfinedDir,
    path: &str,
    cap: u64,
    remaining_budget: &mut u64,
    entry_fps: &mut Option<BTreeMap<String, FileFingerprint>>,
    overlay_paths: &mut HashSet<String>,
) -> Result<Vec<u8>, FormatError> {
    if let Some(fps) = entry_fps.as_mut() {
        if let Some((bytes, fp)) = read_contained_file_with_fingerprint_if_exists(overlay_dir, path, cap, remaining_budget)? {
            fps.insert(path.to_owned(), fp);
            overlay_paths.insert(path.to_owned());
            return Ok(bytes);
        }
    } else if let Some(bytes) = read_contained_file_if_exists(overlay_dir, path, cap, remaining_budget)? {
        overlay_paths.insert(path.to_owned());
        return Ok(bytes);
    }
    if path == MANIFEST_PATH {
        return Err(FormatError::MissingArchiveEntry { path: path.to_owned() });
    }
    read_unpacked_entry_with_cap(fallback_dir, path, cap, remaining_budget, entry_fps)
}

impl ArchiveSource<'_> {
    fn read_entry(&mut self, path: &str) -> Result<Vec<u8>, FormatError> {
        match self {
            Self::ZipSlice(index) => index.read_entry(path)?.ok_or_else(|| FormatError::MissingArchiveEntry { path: path.to_owned() }),
            Self::ZipFile(index) => index.read_entry(path)?.ok_or_else(|| FormatError::MissingArchiveEntry { path: path.to_owned() }),
            Self::InMemory { files, limits, remaining_budget } => {
                read_in_memory_entry_with_cap(files, path, limits.max_entry_uncompressed_bytes, remaining_budget)
            }
            Self::UnpackedDir { snap_dir, limits, remaining_budget, entry_fps } => {
                read_unpacked_entry_with_cap(snap_dir, path, limits.max_entry_uncompressed_bytes, remaining_budget, entry_fps)
            }
            Self::UnpackedOverlay { overlay_dir, fallback_dir, limits, remaining_budget, entry_fps, overlay_paths } => {
                read_unpacked_overlay_entry_with_cap(
                    overlay_dir,
                    fallback_dir,
                    path,
                    limits.max_entry_uncompressed_bytes,
                    remaining_budget,
                    entry_fps,
                    overlay_paths,
                )
            }
        }
    }

    fn read_entry_bounded(&mut self, path: &str, max_bytes: u64) -> Result<Vec<u8>, FormatError> {
        match self {
            Self::ZipSlice(index) => {
                index.read_entry_bounded(path, max_bytes)?.ok_or_else(|| FormatError::MissingArchiveEntry { path: path.to_owned() })
            }
            Self::ZipFile(index) => {
                index.read_entry_bounded(path, max_bytes)?.ok_or_else(|| FormatError::MissingArchiveEntry { path: path.to_owned() })
            }
            Self::InMemory { files, limits, remaining_budget } => {
                let cap = limits.max_entry_uncompressed_bytes.min(max_bytes);
                read_in_memory_entry_with_cap(files, path, cap, remaining_budget)
            }
            Self::UnpackedDir { snap_dir, limits, remaining_budget, entry_fps } => {
                let cap = limits.max_entry_uncompressed_bytes.min(max_bytes);
                read_unpacked_entry_with_cap(snap_dir, path, cap, remaining_budget, entry_fps)
            }
            Self::UnpackedOverlay { overlay_dir, fallback_dir, limits, remaining_budget, entry_fps, overlay_paths } => {
                let cap = limits.max_entry_uncompressed_bytes.min(max_bytes);
                read_unpacked_overlay_entry_with_cap(overlay_dir, fallback_dir, path, cap, remaining_budget, entry_fps, overlay_paths)
            }
        }
    }

    fn should_collect_entry(&self, path: &str) -> bool {
        match self {
            Self::UnpackedOverlay { overlay_paths, .. } => overlay_paths.contains(path),
            _ => true,
        }
    }

    fn zip_entry_info(&self, path: &str) -> Option<Option<ZipEntryInfo>> {
        match self {
            Self::ZipSlice(index) => Some(index.entry_info(path)),
            Self::ZipFile(index) => Some(index.entry_info(path)),
            Self::InMemory { .. } | Self::UnpackedDir { .. } | Self::UnpackedOverlay { .. } => None,
        }
    }

    fn verify_unread_entries_streaming(&mut self) -> Result<(), FormatError> {
        match self {
            Self::ZipSlice(index) => index.verify_unread_entries_streaming(),
            Self::ZipFile(index) => index.verify_unread_entries_streaming(),
            Self::InMemory { .. } | Self::UnpackedDir { .. } | Self::UnpackedOverlay { .. } => Ok(()),
        }
    }

    fn unpacked_fingerprint(&self) -> Option<FileFingerprint> {
        match self {
            Self::UnpackedDir { entry_fps: Some(fps), .. } | Self::UnpackedOverlay { entry_fps: Some(fps), .. } => {
                combine_unpacked_entry_fingerprints(fps)
            }
            _ => None,
        }
    }
}

pub struct LoadedArchive {
    pub manifest: ArchiveManifest,
    pub entries: Vec<(String, Vec<u8>)>,
    pub doc: ProjectDocument,
    pub warnings: Vec<String>,
    pub bytes_read: usize,
    pub unpacked_fingerprint: Option<FileFingerprint>,
}

pub(super) fn verify_entry_crc(entry: &str, bytes: &[u8], expected: u32) -> Result<(), FormatError> {
    let actual = crc32fast::hash(bytes);
    if actual != expected {
        return Err(FormatError::CorruptCrc { entry: entry.to_owned(), expected, actual });
    }
    Ok(())
}

pub fn open_from_source(
    source: &mut ArchiveSource<'_>,
    expected_kind: Option<ArchiveKind>,
    unpacked_max_entries: Option<usize>,
    collect_entries: bool,
) -> Result<LoadedArchive, FormatError> {
    let mut bytes_read = 0_usize;
    let manifest_bytes = match source.read_entry_bounded(MANIFEST_PATH, MAX_MANIFEST_BYTES) {
        Ok(bytes) => bytes,
        Err(err @ FormatError::MissingArchiveEntry { .. }) => {
            source.verify_unread_entries_streaming()?;
            return Err(err);
        }
        Err(err) => return Err(err),
    };
    bytes_read = bytes_read.saturating_add(manifest_bytes.len());
    let manifest = {
        let manifest_text = std::str::from_utf8(&manifest_bytes)
            .map_err(|err| FormatError::InvalidZip { reason: format!("entry `{MANIFEST_PATH}` is not valid UTF-8: {err}") })?;
        parse_and_validate_manifest(manifest_text)?
    };
    if let Some(expected) = expected_kind
        && manifest.kind != expected
    {
        return Err(FormatError::InvalidArchiveKind { expected: expected.as_str(), found: manifest.kind.as_str() });
    }

    let mut entries = Vec::new();
    if collect_entries && source.should_collect_entry(MANIFEST_PATH) {
        entries.push((String::from(MANIFEST_PATH), manifest_bytes));
    } else {
        drop(manifest_bytes);
    }

    let doc_bytes = source.read_entry(DOCUMENT_PATH)?;
    bytes_read = bytes_read.saturating_add(doc_bytes.len());
    verify_entry_crc(DOCUMENT_PATH, &doc_bytes, manifest.document_crc32)?;
    if collect_entries && source.should_collect_entry(DOCUMENT_PATH) {
        entries.push((String::from(DOCUMENT_PATH), doc_bytes.clone()));
    }

    let mut seen_paths = HashSet::new();
    let mut entry_count = 2_usize;
    let mut check_unpacked_entry = |path: &str| -> Result<(), FormatError> {
        if let Some(max_entries) = unpacked_max_entries {
            if !seen_paths.insert(path.to_owned()) {
                return Err(FormatError::DuplicateEntry { path: path.to_owned() });
            }
            entry_count += 1;
            if entry_count > max_entries {
                return Err(FormatError::ZipBomb { reason: format!("unpacked entry count exceeds limit {max_entries}") });
            }
        }
        Ok(())
    };

    for entry in &manifest.sheets {
        let Some(csv_path) = &entry.csv_path else {
            continue;
        };
        if unpacked_max_entries.is_none() && !collect_entries {
            if let Some(info_opt) = source.zip_entry_info(csv_path) {
                if entry.crc32.is_none() {
                    continue;
                }
                let Some(info) = info_opt else {
                    return Err(FormatError::MissingArchiveEntry { path: csv_path.clone() });
                };
                if let Some(expected_crc) = entry.crc32
                    && info.crc32 != expected_crc
                {
                    return Err(FormatError::CorruptCrc { entry: csv_path.clone(), expected: expected_crc, actual: info.crc32 });
                }
                bytes_read = bytes_read.saturating_add(usize::try_from(info.uncompressed_size).unwrap_or(usize::MAX));
                // Defer actual inflate + CRC-32 verification to `verify_unread_entries_streaming`
                // below so CSV mirrors are checked in a 16 KiB scratch buffer without allocating
                // full `Vec<u8>`s (`CB-1199`).
                continue;
            }
            if entry.crc32.is_none() {
                continue;
            }
        }
        check_unpacked_entry(csv_path)?;
        let csv_bytes = source.read_entry(csv_path)?;
        bytes_read = bytes_read.saturating_add(csv_bytes.len());
        if let Some(expected_crc) = entry.crc32 {
            verify_entry_crc(csv_path, &csv_bytes, expected_crc)?;
        }
        if collect_entries && source.should_collect_entry(csv_path) {
            entries.push((csv_path.clone(), csv_bytes));
        }
    }

    let mut hydrated_assets = HashMap::with_capacity(manifest.assets.len());
    for entry in &manifest.assets {
        check_unpacked_entry(&entry.path)?;
        let asset_bytes = source.read_entry(&entry.path)?;
        bytes_read = bytes_read.saturating_add(asset_bytes.len());
        if asset_bytes.len() as u64 != entry.byte_len {
            return Err(FormatError::ZipBomb {
                reason: format!("asset `{}` byte length {} disagrees with manifest {}", entry.path, asset_bytes.len(), entry.byte_len),
            });
        }
        verify_entry_crc(&entry.path, &asset_bytes, entry.crc32)?;
        if collect_entries && source.should_collect_entry(&entry.path) {
            entries.push((entry.path.clone(), asset_bytes.clone()));
        }
        hydrated_assets.insert(entry.asset_id.clone(), (entry.media_type, asset_bytes));
    }

    source.verify_unread_entries_streaming()?;

    let (mut doc, mut warnings, sheets_already_validated) =
        parse_and_migrate_document_with_mode(&doc_bytes, manifest.schema_version, ValidationMode::Normalize)?;
    drop(doc_bytes);
    hydrate_archive_image_assets(&mut doc, &manifest.assets, hydrated_assets)?;
    validate_post_parse_document(&mut doc, true, sheets_already_validated, ValidationMode::Normalize, &mut warnings)?;
    let unpacked_fingerprint = source.unpacked_fingerprint();
    Ok(LoadedArchive { manifest, entries, doc, warnings, bytes_read, unpacked_fingerprint })
}

pub(super) fn open_archive_bytes_with_options(
    bytes: &[u8],
    opts: ArchiveOpenOptions,
) -> Result<(ArchiveKind, ProjectDocument, Vec<String>), FormatError> {
    if let Some(max_bytes) = opts.max_file_bytes
        && bytes.len() > max_bytes
    {
        return Err(FormatError::FileTooLarge { path: String::from(".curvebook"), actual_bytes: Some(bytes.len() as u64), limit_bytes: max_bytes });
    }
    let index = ZipIndex::from_bytes_strict_budget(bytes, opts.limits)?;
    let loaded = open_from_source(&mut ArchiveSource::ZipSlice(index), opts.expected_kind, None, false)?;
    Ok((loaded.manifest.kind, loaded.doc, loaded.warnings))
}

pub(super) fn open_archive_file_with_options(
    path: &Path,
    opts: ArchiveOpenOptions,
) -> Result<(ArchiveKind, ProjectDocument, Vec<String>), FormatError> {
    let max_file_bytes = opts.max_file_bytes.unwrap_or(MAX_ARCHIVE_FILE_BYTES);
    let index = ZipFileIndex::open_path(path, opts.limits, max_file_bytes)?;
    let loaded = open_from_source(&mut ArchiveSource::ZipFile(index), opts.expected_kind, None, false)?;
    Ok((loaded.manifest.kind, loaded.doc, loaded.warnings))
}

pub(super) fn open_archive_file_with_options_and_fingerprint(
    path: &Path,
    opts: ArchiveOpenOptions,
) -> Result<(ArchiveKind, ProjectDocument, Vec<String>, FileFingerprint), FormatError> {
    let max_file_bytes = opts.max_file_bytes.unwrap_or(MAX_ARCHIVE_FILE_BYTES);
    let (bytes, fingerprint) = curvebook_platform::fs::read_regular_file_bytes_with_fingerprint(path, max_file_bytes)?;
    let (kind, doc, warnings) = open_archive_bytes_with_options(&bytes, opts)?;
    Ok((kind, doc, warnings, fingerprint))
}

pub(super) fn save_archive_file(path: &Path, doc: &ProjectDocument, kind: ArchiveKind) -> Result<(), FormatError> {
    save_archive_file_with_preview(path, doc, kind, None)
}

pub(super) fn save_archive_file_with_preview(
    path: &Path,
    doc: &ProjectDocument,
    kind: ArchiveKind,
    preview_png: Option<&[u8]>,
) -> Result<(), FormatError> {
    let bytes = match kind {
        ArchiveKind::Project => save_archive_bytes_with_preview(doc, ArchiveKind::Project, preview_png)?,
        ArchiveKind::Template => {
            let templated = super::strip_project_data_for_template(doc)?;
            save_archive_bytes_with_options(
                &templated,
                ArchiveKind::Template,
                ArchiveBuildOptions::zip_archive().with_skip_validation(),
                preview_png,
            )?
        }
    };
    ensure_existing_archive_not_newer(path)?;
    // User-facing document save opts into OS metadata preservation (Finder tags/ACLs on macOS,
    // `CB-1184`); internal recovery/journal/unpacked writes keep the default `false`.
    let guard = curvebook_platform::AtomicWriteGuard::default().with_preserve_os_metadata(true);
    let _ = curvebook_platform::fs::write_atomic_guarded(path, &bytes, &guard)?;
    Ok(())
}

pub fn platform_read_regular_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>, FormatError> {
    Ok(curvebook_platform::fs::read_regular_file_bytes(path, max_bytes)?)
}

#[must_use]
pub fn clamp_peek_schema_version(raw: u64) -> u32 {
    u32::try_from(raw).unwrap_or(u32::MAX)
}

#[must_use]
pub fn peek_json_schema_version(bytes: &[u8]) -> Option<u32> {
    if let Some(version) = peek_schema_version_prefix(bytes) {
        return Some(version);
    }
    serde_json::from_slice::<DocumentSchemaPeek>(bytes).ok()?.schema_version.map(clamp_peek_schema_version)
}

pub fn ensure_schema_version_supported(version: u32) -> Result<(), FormatError> {
    if version > CURRENT_SCHEMA_VERSION {
        return Err(FormatError::UnsupportedSchemaVersion { version, max_supported: CURRENT_SCHEMA_VERSION });
    }
    Ok(())
}

fn classify_overwrite_preflight_zip_err(bytes: &[u8], zip_err: FormatError) -> Result<(), FormatError> {
    // Refuse future compression codecs, ZIP64 archives, and unsupported/encrypted formats
    // that could belong to a newer release (`rv_07`, `CB-933`), while allowing genuinely
    // damaged/truncated/non-ZIP files to be overwritten (`CB-186`).
    // A ZIP64-sentinel archive that fails to parse is refused here through its own predicate, so the
    // open path can keep reporting it as corrupt data (`CB-1121`).
    match zip_err {
        FormatError::UnsupportedSchemaVersion { .. }
        | FormatError::UnsupportedCompression { .. }
        | FormatError::UnsupportedZip64 { .. }
        | FormatError::UnsupportedFormat { .. } => Err(zip_err),
        FormatError::InvalidZip { reason } if crate::zip::has_zip64_eocd_sentinel(bytes) => Err(FormatError::UnsupportedZip64 { reason }),
        _ => Ok(()),
    }
}

fn read_prefix_up_to<const N: usize>(reader: &mut dyn Read) -> ([u8; N], usize) {
    let mut buf = [0_u8; N];
    let mut filled = 0_usize;
    while filled < N {
        let Some(dst) = buf.get_mut(filled..) else {
            break;
        };
        match reader.read(dst) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    (buf, filled)
}

/// Inspect raw bytes of an existing `.curvebook` or `.cbtemplate` archive and refuse if its
/// `schema_version` exceeds [`CURRENT_SCHEMA_VERSION`].
///
/// Only blocks on a proven newer schema version (`CB-186`): damaged, truncated, or non-ZIP files
/// are allowed to be overwritten rather than surfacing a misleading ZIP error.
pub fn ensure_existing_archive_not_newer_bytes(bytes: &[u8]) -> Result<(), FormatError> {
    if bytes.is_empty() {
        return Ok(());
    }
    // Inspect both `manifest.json` and `document.json` in a single central-directory scan so a
    // matching `manifest.json` cannot mask a newer `document.json` schema version or an
    // unsupported compression codec on `document.json`. For `document.json`, peek the leading
    // 512 bytes first (`CB-1195`) to avoid inflating large documents when `"schema_version"` is first.
    match ZipArchive::visit_named_entries_streaming(
        bytes,
        &[(MANIFEST_PATH, MAX_MANIFEST_BYTES), (DOCUMENT_PATH, MAX_ARCHIVE_ENTRY_BYTES)],
        MAX_ARCHIVE_UNCOMPRESSED_BYTES,
        |name, reader| {
            if name == DOCUMENT_PATH {
                let (prefix, len) = read_prefix_up_to::<512>(reader);
                let slice = prefix.get(..len).unwrap_or(&[]);
                if let Some(version) = peek_schema_version_prefix(slice) {
                    return ensure_schema_version_supported(version);
                }
                let combined = Cursor::new(slice).chain(reader);
                if let Ok(peek) = serde_json::from_reader::<_, DocumentSchemaPeek>(BufReader::new(combined))
                    && let Some(version) = peek.schema_version.map(clamp_peek_schema_version)
                {
                    ensure_schema_version_supported(version)?;
                }
            } else if let Ok(peek) = serde_json::from_reader::<_, DocumentSchemaPeek>(BufReader::new(reader))
                && let Some(version) = peek.schema_version.map(clamp_peek_schema_version)
            {
                ensure_schema_version_supported(version)?;
            }
            Ok(())
        },
    ) {
        Ok(()) => Ok(()),
        Err(zip_err) => classify_overwrite_preflight_zip_err(bytes, zip_err),
    }
}

/// Inspect any existing `.curvebook` or `.cbtemplate` archive at `path` and refuse if its
/// `schema_version` exceeds [`CURRENT_SCHEMA_VERSION`].
///
/// Only blocks on a proven newer schema version (`CB-186`): damaged, truncated, or non-ZIP files
/// at `path` are allowed to be overwritten rather than surfacing a misleading ZIP error.
pub fn ensure_existing_archive_not_newer(path: &Path) -> Result<(), FormatError> {
    let Some(bytes) = curvebook_platform::fs::read_regular_file_bytes_if_exists(path, MAX_ARCHIVE_FILE_BYTES)? else {
        return Ok(());
    };
    ensure_existing_archive_not_newer_bytes(&bytes)
}

fn slice_is_empty<T>(slice: &[T]) -> bool {
    slice.is_empty()
}

#[derive(serde::Serialize)]
struct ArchiveImageAssetRef<'a> {
    asset_id: &'a str,
    media_type: ImageMimeKind,
    pixel_size: (u32, u32),
}

/// Borrowed serialization view of a [`ProjectDocument`] for native `.curvebook` `document.json`
/// output, omitting binary image payloads stored as separate `assets/` ZIP entries.
#[derive(serde::Serialize)]
pub struct ArchiveDocumentRef<'a> {
    schema_version: u32,
    title: &'a str,
    data_sheets: &'a [DataSheet],
    info_sheets: &'a [InfoSheet],
    result_sheets: &'a [ResultSheet],
    graph_sheets: &'a [GraphSheet],
    layout_sheets: &'a [LayoutSheet],
    active_sheet_id: &'a Option<SheetId>,
    family_anchor_sheet_id: &'a Option<SheetId>,
    #[serde(skip_serializing_if = "slice_is_empty")]
    checkpoints: &'a [NamedCheckpoint],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    image_assets: Vec<ArchiveImageAssetRef<'a>>,
    #[serde(skip_serializing_if = "slice_is_empty")]
    legacy_unverified_links: &'a [LegacyLinkRef],
    #[serde(skip_serializing_if = "Option::is_none")]
    figure_style: &'a Option<curvebook_doc::FigureStyle>,
    #[serde(skip_serializing_if = "slice_is_empty")]
    axis_link_groups: &'a [curvebook_doc::AxisLinkGroup],
}

impl<'a> ArchiveDocumentRef<'a> {
    /// Construct a borrowed serialization view from `doc`.
    #[must_use]
    pub fn from_doc(doc: &'a ProjectDocument) -> Self {
        let ProjectDocument {
            schema_version: _,
            title,
            data_sheets,
            info_sheets,
            result_sheets,
            graph_sheets,
            layout_sheets,
            active_sheet_id,
            family_anchor_sheet_id,
            checkpoints,
            image_assets,
            legacy_unverified_links,
            figure_style,
            axis_link_groups,
        } = doc;
        let stripped_assets = image_assets
            .iter()
            .map(|asset| {
                let curvebook_doc::ProjectImageAsset { asset_id, media_type, pixel_size, bytes: _ } = asset;
                ArchiveImageAssetRef { asset_id: asset_id.as_str(), media_type: *media_type, pixel_size: *pixel_size }
            })
            .collect();
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            title: title.as_str(),
            data_sheets: data_sheets.as_slice(),
            info_sheets: info_sheets.as_slice(),
            result_sheets: result_sheets.as_slice(),
            graph_sheets: graph_sheets.as_slice(),
            layout_sheets: layout_sheets.as_slice(),
            active_sheet_id,
            family_anchor_sheet_id,
            checkpoints: checkpoints.as_slice(),
            image_assets: stripped_assets,
            legacy_unverified_links: legacy_unverified_links.as_slice(),
            figure_style,
            axis_link_groups: axis_link_groups.as_slice(),
        }
    }
}

struct BoundedVecWriter {
    buf: Vec<u8>,
    max_bytes: usize,
    exceeded: bool,
}

impl BoundedVecWriter {
    fn with_capacity(max_bytes: u64, initial_capacity: usize) -> Self {
        let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        Self { buf: Vec::with_capacity(initial_capacity.min(cap)), max_bytes: cap, exceeded: false }
    }
}

impl Write for BoundedVecWriter {
    #[inline]
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len().checked_add(data.len()).is_none_or(|next| next > self.max_bytes) {
            self.exceeded = true;
            return Err(std::io::Error::other("bounded buffer limit exceeded"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn archive_limit_exceeded_error(doc_cap: u64, limits: ZipLimits) -> FormatError {
    if doc_cap < limits.max_entry_uncompressed_bytes {
        FormatError::ZipBomb { reason: format!("archive total uncompressed size exceeds security limit {}", limits.max_total_uncompressed_bytes) }
    } else {
        FormatError::ZipBomb { reason: format!("entry `{DOCUMENT_PATH}` size exceeds security limit {}", limits.max_entry_uncompressed_bytes) }
    }
}

fn serialize_archive_document_json(
    doc: &ProjectDocument,
    pretty_budget: u64,
    compact_budget: u64,
    limits: ZipLimits,
) -> Result<Vec<u8>, FormatError> {
    let view = ArchiveDocumentRef::from_doc(doc);
    let cells = doc.total_allocated_cells().unwrap_or(usize::MAX);
    // Every serialized `Cell` in 2-space pretty JSON requires at least 40 bytes even without indentation;
    // skip the doomed pretty pass immediately on multi-million-cell projects.
    let min_pretty_bytes = (cells as u64).saturating_mul(40);
    if pretty_budget > 0 && min_pretty_bytes <= pretty_budget {
        let est_pretty = cells.saturating_mul(96).min(16 * 1024 * 1024);
        let mut pretty_writer = BoundedVecWriter::with_capacity(pretty_budget, est_pretty);
        match serde_json::to_writer_pretty(&mut pretty_writer, &view) {
            Ok(()) => return Ok(pretty_writer.buf),
            Err(_) if pretty_writer.exceeded => {}
            Err(err) => return Err(FormatError::from(err)),
        }
    }

    let est_compact = cells.saturating_mul(36).min(16 * 1024 * 1024);
    let mut compact_writer = BoundedVecWriter::with_capacity(compact_budget, est_compact);
    match serde_json::to_writer(&mut compact_writer, &view) {
        Ok(()) => Ok(compact_writer.buf),
        Err(_) if compact_writer.exceeded => Err(archive_limit_exceeded_error(compact_budget, limits)),
        Err(err) => Err(FormatError::from(err)),
    }
}

fn compressed_entry_payload_len_with_level(raw: &[u8], level: Compression) -> u64 {
    let raw_len = raw.len() as u64;
    let counter = BoundedByteCounter::new(raw_len.saturating_sub(1));
    let mut encoder = DeflateEncoder::new(counter, level);
    if encoder.write_all(raw).is_err() {
        return raw_len;
    }
    match encoder.finish() {
        Ok(done) if !done.exceeded() => done.written().min(raw_len),
        _ => raw_len,
    }
}

fn compressed_document_payload_len_with_level(doc: &ProjectDocument, raw_compact_len: u64, level: Compression) -> u64 {
    let view = ArchiveDocumentRef::from_doc(doc);
    let counter = BoundedByteCounter::new(raw_compact_len.saturating_sub(1));
    let encoder = DeflateEncoder::new(counter, level);
    let mut buffered = BufWriter::with_capacity(64 * 1024, encoder);
    if serde_json::to_writer(&mut buffered, &view).is_err() {
        return raw_compact_len;
    }
    let Ok(encoder) = buffered.into_inner() else {
        return raw_compact_len;
    };
    match encoder.finish() {
        Ok(done) if !done.exceeded() => done.written().min(raw_compact_len),
        _ => raw_compact_len,
    }
}

fn check_compressed_archive_limit(compressed_total: u64) -> Result<(), FormatError> {
    if compressed_total > MAX_ARCHIVE_FILE_BYTES as u64 {
        return Err(FormatError::FileTooLarge {
            path: String::from(".curvebook"),
            actual_bytes: Some(compressed_total),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    Ok(())
}

pub(super) fn measure_compressed_archive_bytes(
    doc: &ProjectDocument,
    doc_compact_bytes: u64,
    manifest_bytes: &[u8],
    csv_entries: &[ArchiveEntry<'_>],
    framing: u64,
    level: Compression,
) -> Result<u64, FormatError> {
    let mut compressed_total = framing.saturating_add(compressed_document_payload_len_with_level(doc, doc_compact_bytes, level));
    check_compressed_archive_limit(compressed_total)?;
    compressed_total = compressed_total.saturating_add(compressed_entry_payload_len_with_level(manifest_bytes, level));
    check_compressed_archive_limit(compressed_total)?;
    for csv_entry in csv_entries {
        compressed_total = compressed_total.saturating_add(compressed_entry_payload_len_with_level(csv_entry.bytes.as_ref(), level));
        check_compressed_archive_limit(compressed_total)?;
    }
    // `BorrowedZipWriter` stores image assets uncompressed (`METHOD_STORED`), so count raw byte length directly.
    for asset in &doc.image_assets {
        compressed_total = compressed_total.saturating_add(asset.bytes.len() as u64);
        check_compressed_archive_limit(compressed_total)?;
    }
    Ok(compressed_total)
}

fn manifest_entry_upper_bound(id: &SheetId, title: &str) -> u64 {
    // JSON string escaping (`\u00XX`) expands a string by at most 6x.
    (id.as_str().len() as u64).saturating_add(title.len() as u64).saturating_mul(6).saturating_add(512)
}

pub(super) fn conservative_archive_total_upper_bound(doc: &ProjectDocument, doc_compact_bytes: u64, assets_bytes: u64, entry_count: usize) -> u64 {
    // Exact zero-allocation CSV byte count (`CB-1198`) replaces the 330 B/cell worst-case bound
    // so multi-million-cell numeric imports stay on the fast path without exporting CSV strings
    // or test-deflating the archive.
    let csv_opts = CsvOptions::csv();
    let mut csv_exact = 0_u64;
    for ds in &doc.data_sheets {
        let Ok(sheet_csv_bytes) = measure_datasheet_csv_bytes(ds, &csv_opts) else {
            return u64::MAX;
        };
        csv_exact = csv_exact.saturating_add(sheet_csv_bytes);
    }

    let mut manifest_upper = (doc.title.len() as u64).saturating_mul(6).saturating_add(512);
    for s in &doc.data_sheets {
        manifest_upper = manifest_upper.saturating_add(manifest_entry_upper_bound(&s.id, &s.title));
    }
    for s in &doc.info_sheets {
        manifest_upper = manifest_upper.saturating_add(manifest_entry_upper_bound(&s.id, &s.title));
    }
    for s in &doc.result_sheets {
        manifest_upper = manifest_upper.saturating_add(manifest_entry_upper_bound(&s.id, s.title()));
    }
    for s in &doc.graph_sheets {
        manifest_upper = manifest_upper.saturating_add(manifest_entry_upper_bound(&s.id, &s.title));
    }
    for s in &doc.layout_sheets {
        manifest_upper = manifest_upper.saturating_add(manifest_entry_upper_bound(&s.id, &s.title));
    }
    for a in &doc.image_assets {
        manifest_upper = manifest_upper.saturating_add((a.asset_id.len() as u64).saturating_mul(6).saturating_add(512));
    }

    let framing_upper = 22_u64.saturating_add((entry_count as u64).saturating_mul(512));
    doc_compact_bytes.saturating_add(csv_exact).saturating_add(assets_bytes).saturating_add(manifest_upper).saturating_add(framing_upper)
}

fn zip_framing_overhead_bytes<'a, I>(paths: I) -> u64
where
    I: IntoIterator<Item = &'a str>,
{
    let mut overhead = 22_u64;
    for path in paths {
        let name_len = path.len() as u64;
        overhead = overhead.saturating_add(76).saturating_add(name_len.saturating_mul(2));
    }
    overhead
}

struct ArchiveByteBudget {
    limits: ZipLimits,
    total_bytes: u64,
}

impl ArchiveByteBudget {
    const fn new(limits: ZipLimits, initial_bytes: u64) -> Self {
        Self { limits, total_bytes: initial_bytes }
    }

    fn charge(&mut self, entry_path: &str, len: u64) -> Result<(), FormatError> {
        if len > self.limits.max_entry_uncompressed_bytes {
            return Err(FormatError::ZipBomb {
                reason: format!("entry `{entry_path}` size {len} exceeds security limit {}", self.limits.max_entry_uncompressed_bytes),
            });
        }
        self.total_bytes =
            self.total_bytes.checked_add(len).ok_or_else(|| FormatError::ZipBomb { reason: String::from("archive uncompressed size overflow") })?;
        if self.total_bytes > self.limits.max_total_uncompressed_bytes {
            return Err(FormatError::ZipBomb {
                reason: format!("archive total size {} exceeds security limit {}", self.total_bytes, self.limits.max_total_uncompressed_bytes),
            });
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ArchiveEntry<'a> {
    pub path: String,
    pub bytes: Cow<'a, [u8]>,
    pub crc32: Option<u32>,
}

struct NonDocArchiveParts<'a> {
    csv_entries: Vec<ArchiveEntry<'a>>,
    asset_entries: Vec<ArchiveEntry<'a>>,
    manifest: ArchiveManifest,
    manifest_placeholder_bytes: Vec<u8>,
    total_bytes: u64,
}

fn collect_non_doc_entries<'a>(
    doc: &'a ProjectDocument,
    kind: ArchiveKind,
    limits: ZipLimits,
    initial_bytes: u64,
    charge_assets: bool,
    collect_asset_entries: bool,
    include_csv_mirror: bool,
) -> Result<NonDocArchiveParts<'a>, FormatError> {
    let mut budget = ArchiveByteBudget::new(limits, initial_bytes);
    let mut asset_entries = Vec::with_capacity(if collect_asset_entries { doc.image_assets.len() } else { 0 });
    let mut manifest_assets = Vec::with_capacity(doc.image_assets.len());
    for asset in &doc.image_assets {
        let path = format!("{ASSETS_DIR}/{}.{}", asset.asset_id, asset.media_type.extension());
        let byte_len = asset.bytes.len() as u64;
        if charge_assets {
            budget.charge(&path, byte_len)?;
        }
        let crc32 = crc32fast::hash(&asset.bytes);
        if collect_asset_entries {
            asset_entries.push(ArchiveEntry { path: path.clone(), bytes: Cow::Borrowed(asset.bytes.as_slice()), crc32: Some(crc32) });
        }
        manifest_assets.push(AssetManifestEntry { asset_id: asset.asset_id.clone(), media_type: asset.media_type, path, byte_len, crc32 });
    }

    let mut csv_entries = Vec::with_capacity(if include_csv_mirror { doc.data_sheets.len() } else { 0 });
    let mut manifest_sheets = Vec::with_capacity(doc.total_sheet_count());
    if include_csv_mirror {
        let csv_opts = CsvOptions::csv();
        let mut used_paths = HashSet::new();
        for (idx, ds) in doc.data_sheets.iter().enumerate() {
            let csv_path = unique_sheet_csv_path(idx, &ds.id, &mut used_paths);
            let csv_bytes = export_datasheet_to_csv(ds, &csv_opts)?.into_bytes();
            budget.charge(&csv_path, csv_bytes.len() as u64)?;
            let crc = crc32fast::hash(&csv_bytes);
            csv_entries.push(ArchiveEntry { path: csv_path.clone(), bytes: Cow::Owned(csv_bytes), crc32: Some(crc) });
            manifest_sheets.push(SheetManifestEntry {
                id: ds.id.clone(),
                section: SheetSection::Data,
                title: ds.title.clone(),
                csv_path: Some(csv_path),
                crc32: Some(crc),
            });
        }
    } else {
        for ds in &doc.data_sheets {
            manifest_sheets.push(SheetManifestEntry {
                id: ds.id.clone(),
                section: SheetSection::Data,
                title: ds.title.clone(),
                csv_path: None,
                crc32: None,
            });
        }
    }
    push_metadata_entries(&mut manifest_sheets, doc);

    let manifest = ArchiveManifest {
        format: String::from(FORMAT_MAGIC),
        schema_version: CURRENT_SCHEMA_VERSION,
        kind,
        title: doc.title.clone(),
        document_crc32: u32::MAX,
        sheets: manifest_sheets,
        assets: manifest_assets,
    };
    let manifest_placeholder_bytes = serde_json::to_vec_pretty(&manifest)?;
    budget.charge(MANIFEST_PATH, manifest_placeholder_bytes.len() as u64)?;
    Ok(NonDocArchiveParts { csv_entries, asset_entries, manifest, manifest_placeholder_bytes, total_bytes: budget.total_bytes })
}

/// Verify that `doc` satisfies the native `.curvebook` / `.curvebook.d/` archive entry-count,
/// uncompressed-byte, and compressed-file-size limits (`native_archive_zip_limits()` and
/// [`MAX_ARCHIVE_FILE_BYTES`]).
///
/// External project importers (`.pzfx`, `.prism`, `.xlsx`) call this up front so every accepted
/// import is guaranteed to save and reopen cleanly, and over-budget inputs are refused at import
/// with the same actionable error as save/reopen.
pub fn validate_archive_save_limits(doc: &ProjectDocument) -> Result<(), FormatError> {
    let limits = native_archive_zip_limits();
    let entry_count = doc.data_sheets.len().saturating_add(doc.image_assets.len()).saturating_add(2);
    if entry_count > limits.max_entries {
        return Err(FormatError::ZipBomb { reason: format!("archive entry count {entry_count} exceeds limit {}", limits.max_entries) });
    }

    let mut asset_budget = ArchiveByteBudget::new(limits, 0);
    for asset in &doc.image_assets {
        let path = format!("{ASSETS_DIR}/{}.{}", asset.asset_id, asset.media_type.extension());
        asset_budget.charge(&path, asset.bytes.len() as u64)?;
    }
    let assets_bytes = asset_budget.total_bytes;

    let remaining_for_doc = limits.max_total_uncompressed_bytes.saturating_sub(assets_bytes);
    let doc_cap = limits.max_entry_uncompressed_bytes.min(remaining_for_doc);
    let view = ArchiveDocumentRef::from_doc(doc);
    let mut doc_counter = BoundedByteCounter::new(doc_cap);
    if let Err(err) = serde_json::to_writer(&mut doc_counter, &view) {
        if doc_counter.exceeded() {
            return Err(archive_limit_exceeded_error(doc_cap, limits));
        }
        return Err(FormatError::from(err));
    }
    let doc_compact_bytes = doc_counter.written();

    // Sound fast path: if a strict worst-case upper bound on `document.json` + all exported CSVs
    // (including multi-subcolumn header repetition, `GeneratedSequence` rows, ragged rows, and
    // extreme `f64` formatting) + assets + full `manifest.json` + ZIP framing fits in
    // `MAX_ARCHIVE_FILE_BYTES` (128 MiB <= 256 MiB), uncompressed and compressed limits both hold.
    if conservative_archive_total_upper_bound(doc, doc_compact_bytes, assets_bytes, entry_count) <= MAX_ARCHIVE_FILE_BYTES as u64 {
        return Ok(());
    }

    validate_large_archive_save_limits(doc, doc_compact_bytes, assets_bytes, limits)
}

fn validate_large_archive_save_limits(
    doc: &ProjectDocument,
    doc_compact_bytes: u64,
    assets_bytes: u64,
    limits: ZipLimits,
) -> Result<(), FormatError> {
    let parts = collect_non_doc_entries(doc, ArchiveKind::Project, limits, doc_compact_bytes.saturating_add(assets_bytes), false, false, true)?;
    let framing = zip_framing_overhead_bytes(
        [DOCUMENT_PATH, MANIFEST_PATH]
            .into_iter()
            .chain(parts.csv_entries.iter().map(|entry| entry.path.as_str()))
            .chain(parts.manifest.assets.iter().map(|a| a.path.as_str())),
    );
    if parts.total_bytes.saturating_add(framing) <= MAX_ARCHIVE_FILE_BYTES as u64 {
        return Ok(());
    }

    // Check compressed size with fast level 1 first; only fall back to exact default level 6 when
    // fast compression lands within 1 MiB of (or above) MAX_ARCHIVE_FILE_BYTES.
    const FAST_COMPRESS_SAFETY_MARGIN: u64 = 1024 * 1024;
    if let Ok(fast_len) =
        measure_compressed_archive_bytes(doc, doc_compact_bytes, &parts.manifest_placeholder_bytes, &parts.csv_entries, framing, Compression::fast())
        && fast_len <= (MAX_ARCHIVE_FILE_BYTES as u64).saturating_sub(FAST_COMPRESS_SAFETY_MARGIN)
    {
        return Ok(());
    }
    let _ = measure_compressed_archive_bytes(
        doc,
        doc_compact_bytes,
        &parts.manifest_placeholder_bytes,
        &parts.csv_entries,
        framing,
        Compression::default(),
    )?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct ArchiveBuildOptions {
    pretty_doc_json: bool,
    include_csv_mirror: bool,
    compression: Compression,
    skip_validation: bool,
}

impl ArchiveBuildOptions {
    pub(crate) fn zip_archive() -> Self {
        // Zipped `.curvebook`/`.cbtemplate` archives use compact `document.json` (`CB-1193`).
        Self { pretty_doc_json: false, include_csv_mirror: true, compression: Compression::default(), skip_validation: false }
    }

    pub(crate) fn unpacked() -> Self {
        // Unpacked `.curvebook.d/` workspaces keep pretty `document.json` for clean Git diffs.
        Self { pretty_doc_json: true, include_csv_mirror: true, compression: Compression::default(), skip_validation: false }
    }

    pub(crate) fn recovery_snapshot() -> Self {
        // Recovery journal snapshots omit the unread `sheets/*.csv` mirror and use fast deflate
        // with compact JSON (`CB-1193`, `CB-1199`).
        Self { pretty_doc_json: false, include_csv_mirror: false, compression: Compression::fast(), skip_validation: false }
    }

    pub(crate) const fn with_skip_validation(mut self) -> Self {
        self.skip_validation = true;
        self
    }
}

pub(super) fn save_archive_bytes(doc: &ProjectDocument, kind: ArchiveKind) -> Result<Vec<u8>, FormatError> {
    save_archive_bytes_with_options(doc, kind, ArchiveBuildOptions::zip_archive(), None)
}

pub(super) fn save_archive_bytes_with_preview(doc: &ProjectDocument, kind: ArchiveKind, preview_png: Option<&[u8]>) -> Result<Vec<u8>, FormatError> {
    save_archive_bytes_with_options(doc, kind, ArchiveBuildOptions::zip_archive(), preview_png)
}

pub(super) fn save_recovery_snapshot_bytes_inner(doc: &ProjectDocument) -> Result<Vec<u8>, FormatError> {
    save_archive_bytes_with_options(doc, ArchiveKind::Project, ArchiveBuildOptions::recovery_snapshot(), None)
}

pub(super) fn save_archive_bytes_with_options(
    doc: &ProjectDocument,
    kind: ArchiveKind,
    opts: ArchiveBuildOptions,
    preview_png: Option<&[u8]>,
) -> Result<Vec<u8>, FormatError> {
    let limits = native_archive_zip_limits();
    let entries = build_archive_entries_with_options(doc, kind, opts, preview_png)?;
    let mut writer = BorrowedZipWriter::with_limits(limits).with_compression(opts.compression);
    for entry in entries {
        writer.add_entry(&entry.path, entry.bytes, entry.crc32)?;
    }
    let out = writer.finish()?;
    if out.len() > MAX_ARCHIVE_FILE_BYTES {
        let label = match kind {
            ArchiveKind::Project => ".curvebook",
            ArchiveKind::Template => ".cbtemplate",
        };
        return Err(FormatError::FileTooLarge {
            path: String::from(label),
            actual_bytes: Some(out.len() as u64),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    Ok(out)
}

fn validate_archive_entry_limits(entries: &[ArchiveEntry<'_>], limits: ZipLimits) -> Result<(), FormatError> {
    if entries.len() > limits.max_entries {
        return Err(FormatError::ZipBomb { reason: format!("archive entry count {} exceeds limit {}", entries.len(), limits.max_entries) });
    }
    let mut budget = ArchiveByteBudget::new(limits, 0);
    for entry in entries {
        budget.charge(&entry.path, entry.bytes.len() as u64)?;
    }
    Ok(())
}

pub fn build_archive_entries(doc: &ProjectDocument, kind: ArchiveKind) -> Result<Vec<ArchiveEntry<'_>>, FormatError> {
    build_archive_entries_with_options(doc, kind, ArchiveBuildOptions::zip_archive(), None)
}

pub fn build_unpacked_archive_entries(doc: &ProjectDocument, kind: ArchiveKind) -> Result<Vec<ArchiveEntry<'_>>, FormatError> {
    build_archive_entries_with_options(doc, kind, ArchiveBuildOptions::unpacked(), None)
}

fn build_archive_entries_with_options<'a>(
    doc: &'a ProjectDocument,
    kind: ArchiveKind,
    opts: ArchiveBuildOptions,
    preview_png: Option<&'a [u8]>,
) -> Result<Vec<ArchiveEntry<'a>>, FormatError> {
    if !opts.skip_validation {
        ensure_schema_version_supported(doc.schema_version)?;
        // Skip re-parsing immutable checkpoint `snapshot_json` payloads (`CB-1191`) and re-hashing
        // content-addressed image assets (`CB-1196`); cheap structural checkpoint checks still run.
        validate_project_document_with_flags(doc, false, false)?;
    }

    let preview_entry = match preview_png {
        Some(png) => {
            let _ = crate::thumbnail::validate_embedded_preview_png(png)?;
            Some(ArchiveEntry {
                path: String::from(crate::thumbnail::EMBEDDED_PREVIEW_PATH),
                bytes: Cow::Borrowed(png),
                crc32: Some(crc32fast::hash(png)),
            })
        }
        None => None,
    };

    let limits = native_archive_zip_limits();
    let csv_count = if opts.include_csv_mirror { doc.data_sheets.len() } else { 0 };
    let preview_count = usize::from(preview_entry.is_some());
    let entry_count = csv_count.saturating_add(doc.image_assets.len()).saturating_add(preview_count).saturating_add(2);
    if entry_count > limits.max_entries {
        return Err(FormatError::ZipBomb { reason: format!("archive entry count {entry_count} exceeds limit {}", limits.max_entries) });
    }

    let preview_bytes = preview_entry.as_ref().map_or(0_u64, |entry| entry.bytes.len() as u64);
    let mut parts = collect_non_doc_entries(doc, kind, limits, preview_bytes, true, true, opts.include_csv_mirror)?;

    let pretty_budget = if opts.pretty_doc_json {
        let framing = zip_framing_overhead_bytes(
            [DOCUMENT_PATH, MANIFEST_PATH]
                .into_iter()
                .chain(preview_entry.iter().map(|entry| entry.path.as_str()))
                .chain(parts.csv_entries.iter().map(|entry| entry.path.as_str()))
                .chain(parts.asset_entries.iter().map(|entry| entry.path.as_str())),
        );
        crate::zip::MAX_ZIP_ENTRY_BYTES.min(crate::zip::MAX_ZIP_UNCOMPRESSED_BYTES.saturating_sub(parts.total_bytes).saturating_sub(framing))
    } else {
        0
    };
    let compact_budget = limits.max_entry_uncompressed_bytes.min(limits.max_total_uncompressed_bytes.saturating_sub(parts.total_bytes));
    let doc_json = serialize_archive_document_json(doc, pretty_budget, compact_budget, limits)?;
    let doc_crc = crc32fast::hash(&doc_json);
    parts.manifest.document_crc32 = doc_crc;
    let manifest_json = serde_json::to_vec_pretty(&parts.manifest)?;

    let mut entries = Vec::with_capacity(entry_count);
    entries.push(ArchiveEntry { path: String::from(DOCUMENT_PATH), bytes: Cow::Owned(doc_json), crc32: Some(doc_crc) });
    entries.extend(parts.csv_entries);
    entries.extend(parts.asset_entries);
    if let Some(preview) = preview_entry {
        entries.push(preview);
    }
    entries.push(ArchiveEntry { path: String::from(MANIFEST_PATH), bytes: Cow::Owned(manifest_json), crc32: None });
    validate_archive_entry_limits(&entries, limits)?;
    Ok(entries)
}

#[cfg(test)]
mod guard_tests {
    use std::borrow::Cow;

    use super::{ArchiveEntry, validate_archive_entry_limits};
    use crate::FormatError;
    use crate::zip::ZipLimits;

    #[test]
    fn validate_archive_entry_limits_enforces_entry_count_and_byte_budgets() {
        let limits = ZipLimits { max_entries: 2, max_entry_uncompressed_bytes: 8, max_total_uncompressed_bytes: 12 };
        let ok_entries = [
            ArchiveEntry { path: String::from("a.json"), bytes: Cow::Borrowed(b"123456"), crc32: None },
            ArchiveEntry { path: String::from("b.json"), bytes: Cow::Borrowed(b"123456"), crc32: None },
        ];
        validate_archive_entry_limits(&ok_entries, limits).expect("entries within limits must pass");

        let too_many = [
            ArchiveEntry { path: String::from("a.json"), bytes: Cow::Borrowed(b"1"), crc32: None },
            ArchiveEntry { path: String::from("b.json"), bytes: Cow::Borrowed(b"2"), crc32: None },
            ArchiveEntry { path: String::from("c.json"), bytes: Cow::Borrowed(b"3"), crc32: None },
        ];
        assert!(matches!(validate_archive_entry_limits(&too_many, limits), Err(FormatError::ZipBomb { .. })));

        let entry_too_large = [ArchiveEntry { path: String::from("big.json"), bytes: Cow::Borrowed(b"123456789"), crc32: None }];
        assert!(matches!(validate_archive_entry_limits(&entry_too_large, limits), Err(FormatError::ZipBomb { .. })));

        let total_too_large = [
            ArchiveEntry { path: String::from("a.json"), bytes: Cow::Borrowed(b"1234567"), crc32: None },
            ArchiveEntry { path: String::from("b.json"), bytes: Cow::Borrowed(b"1234567"), crc32: None },
        ];
        assert!(matches!(validate_archive_entry_limits(&total_too_large, limits), Err(FormatError::ZipBomb { .. })));
    }
}

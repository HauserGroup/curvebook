//! Native `.curvebook` and `.cbtemplate` ZIP archive serialization, deserialization,
//! schema migration, dimension/float validation, and circular dependency guards.

pub mod io;
mod migration;
mod migration_v20;
mod streaming;
mod unpacked;
mod validation;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::Path;

use curvebook_doc::{
    AnalysisKind, CURRENT_SCHEMA_VERSION, CloneDataSheetOptions, GraphAnnotation, ImageMimeKind, LayoutItem, MAX_IMAGE_ASSET_BYTES,
    MAX_PROJECT_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS, ProjectDocument, ResultStatus, SheetId, SheetSection, ValidationMode, is_valid_asset_id,
    validate_title,
};

use crate::error::FormatError;
use crate::zip::{ZipLimits, sanitize_zip_path};

pub use io::{
    ArchiveDocumentRef, clamp_peek_schema_version, ensure_existing_archive_not_newer, ensure_existing_archive_not_newer_bytes,
    platform_read_regular_file, validate_archive_save_limits,
};
pub use migration::{VersionStep, migrate_document_json, upgrade};
pub use streaming::{
    BoundedJsonOutcome, StreamedDocumentOutcome, count_legacy_waffle_layouts_in_json, finalize_and_migrate_streamed_document,
    parse_bounded_json_outcome, parse_streamed_document_outcome,
};
pub use unpacked::{
    UnpackedSaveOutcome, capture_unpacked_project_fingerprint, capture_unpacked_project_fingerprint_in, ensure_existing_unpacked_dir_not_newer,
    ensure_existing_unpacked_dir_not_newer_in, is_unpacked_project_dir, is_unpacked_project_dir_in, open_project_unpacked_dir,
    open_project_unpacked_dir_in, open_project_unpacked_dir_in_with_warnings, open_project_unpacked_dir_in_with_warnings_and_bytes,
    open_project_unpacked_dir_in_with_warnings_and_fingerprint, open_project_unpacked_dir_with_warnings,
    open_project_unpacked_dir_with_warnings_and_bytes, open_project_unpacked_dir_with_warnings_and_fingerprint, save_project_unpacked_dir,
    save_project_unpacked_dir_guarded, save_project_unpacked_dir_in, save_project_unpacked_dir_in_guarded, save_project_unpacked_dir_in_with_hook,
};
pub use validation::{
    detect_dependency_cycles, sanitize_circular_hooks, validate_data_sheet_floats, validate_project_document,
    validate_project_document_skip_checkpoints, validate_project_document_skip_checkpoints_and_image_assets, validate_project_document_with_flags,
    validate_project_document_with_mode, validate_template_metadata, validate_template_metadata_with_mode,
};

use io::{
    ArchiveBuildOptions, ArchiveOpenOptions, ensure_schema_version_supported, open_archive_bytes_loaded, open_archive_file_loaded,
    open_archive_file_with_options_and_fingerprint, save_archive_bytes, save_archive_bytes_with_options, save_archive_bytes_with_preview,
    save_archive_file_with_metadata, save_recovery_snapshot_bytes_inner,
};

pub const MANIFEST_PATH: &str = "manifest.json";
pub const DOCUMENT_PATH: &str = "document.json";
pub(super) const SHEETS_DIR: &str = "sheets";
pub(super) const ASSETS_DIR: &str = "assets";
pub const FORMAT_MAGIC: &str = "curvebook-archive";
pub const LEGACY_FORMAT_MAGIC: &str = "lumencraft-archive";
const MAX_SHEET_CSV_STEM_LEN: usize = 64;
const MAX_MANIFEST_CSV_STEM_LEN: usize = 128;

/// Maximum byte length permitted when reading or writing a compressed `.curvebook`,
/// `.cbtemplate`, or `.xlsx` archive file (`128 MiB`).
pub const MAX_ARCHIVE_FILE_BYTES: usize = 128 * 1024 * 1024;

/// Maximum byte length permitted when importing an external `.prism` archive (`256 MiB`).
///
/// External `.prism` archives often embed large skipped binary graph/layout blobs or media;
/// the imported project is still validated against native save limits (`128 MiB` compressed,
/// `256 MiB` uncompressed) before returning.
pub const MAX_EXTERNAL_ARCHIVE_FILE_BYTES: usize = 256 * 1024 * 1024;

/// Maximum uncompressed byte length permitted for a single entry inside a native `.curvebook`,
/// `.cbtemplate`, or `.curvebook.d/` archive (`256 MiB`).
///
/// Schema-v9 `document.json` serializes each cell with explicit `value` and `excluded` fields
/// (~35–48 bytes per cell even in compact JSON), so valid multi-million-cell imported projects
/// exceed generic [`crate::zip::MAX_ZIP_ENTRY_BYTES`] (`64 MiB`) while compressing well within
/// [`MAX_ARCHIVE_FILE_BYTES`] (`128 MiB`).
pub const MAX_ARCHIVE_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum cumulative uncompressed bytes permitted across all entries inside a native `.curvebook`,
/// `.cbtemplate`, or `.curvebook.d/` archive (`256 MiB`).
pub const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum uncompressed byte length permitted for `manifest.json` inside a native `.curvebook`,
/// `.cbtemplate`, or `.curvebook.d/` archive (`4 MiB`).
///
/// Generously accommodates the maximum valid manifest (`4,096` sheets + `256` image assets) while
/// bounding metadata decompression and deserialization memory before semantic limits run.
pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum UTF-8 byte length permitted for [`TemplateMetadata::category`].
pub const MAX_TEMPLATE_CATEGORY_BYTES: usize = 256;

/// Maximum UTF-8 byte length permitted for [`TemplateMetadata::description`].
pub const MAX_TEMPLATE_DESCRIPTION_BYTES: usize = 4_096;

/// Maximum UTF-8 byte length permitted for [`TemplateMetadata::instructions`] (`64 KiB`).
pub const MAX_TEMPLATE_INSTRUCTIONS_BYTES: usize = 65_536;

/// Maximum UTF-8 byte length permitted for [`TemplateMetadata::help_topic`].
pub const MAX_TEMPLATE_HELP_TOPIC_BYTES: usize = 256;

/// Canonical [`ZipLimits`] shared across native `.curvebook`, `.cbtemplate`, and `.curvebook.d/`
/// save, reopen, and post-import validation paths.
#[must_use]
pub const fn native_archive_zip_limits() -> ZipLimits {
    ZipLimits {
        max_entries: crate::zip::MAX_ZIP_ENTRIES,
        max_total_uncompressed_bytes: MAX_ARCHIVE_UNCOMPRESSED_BYTES,
        max_entry_uncompressed_bytes: MAX_ARCHIVE_ENTRY_BYTES,
    }
}

/// Kind of native CurveBook ZIP archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ArchiveKind {
    Project,
    Template,
}

impl ArchiveKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Template => "template",
        }
    }
}

/// Index entry inside [`ArchiveManifest`] pointing to per-sheet human-inspectable payloads.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SheetManifestEntry {
    pub id: SheetId,
    pub section: SheetSection,
    pub title: String,
    pub csv_path: Option<String>,
    pub crc32: Option<u32>,
}

/// Index entry inside [`ArchiveManifest`] pointing to content-addressed raster image assets under `assets/`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AssetManifestEntry {
    pub asset_id: String,
    pub media_type: ImageMimeKind,
    pub path: String,
    pub byte_len: u64,
    pub crc32: u32,
}

/// Descriptive catalog metadata stored on `ArchiveKind::Template` (`.cbtemplate`) manifests (`R40.61` / `CE-B01`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TemplateMetadata {
    /// Human-readable template title (bounded by `MAX_TITLE_BYTES`).
    #[serde(default)]
    pub title: String,
    /// Plain-language grouping (for example `"Dose–Response"`, `"Assay QC"`, or `"Teaching Lab"`).
    #[serde(default)]
    pub category: String,
    /// Plain-language summary displayed before creating or applying the template.
    #[serde(default)]
    pub description: String,
    /// Optional usage notes displayed in a non-blocking preview card (max `64 KiB` UTF-8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Optional internal manual anchor or plain-language reference citation (never triggers network requests).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help_topic: Option<String>,
}

/// Top-level `manifest.json` stored inside `.curvebook` and `.cbtemplate` archives.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ArchiveManifest {
    pub format: String,
    pub schema_version: u32,
    pub kind: ArchiveKind,
    pub title: String,
    pub document_crc32: u32,
    pub sheets: Vec<SheetManifestEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<AssetManifestEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_metadata: Option<TemplateMetadata>,
}

/// Ensure every parent directory component of `path` exists on disk.
pub fn ensure_parent_dir_exists(path: &Path) -> Result<(), FormatError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| FormatError::io_context("failed to create directory", parent, &err))?;
    }
    Ok(())
}

/// Ensure parent directories exist and atomically write `bytes` to `path` via `curvebook-platform`.
pub fn write_atomic_creating_parents(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    ensure_parent_dir_exists(path)?;
    curvebook_platform::fs::write_atomic(path, bytes)?;
    Ok(())
}

/// Serialize a [`ProjectDocument`] into deterministic `.curvebook` archive bytes.
pub fn save_project_bytes(doc: &ProjectDocument) -> Result<Vec<u8>, FormatError> {
    save_archive_bytes(doc, ArchiveKind::Project)
}

/// Serialize a [`ProjectDocument`] into deterministic `.curvebook` archive bytes, optionally
/// embedding a bounded `preview.png` entry alongside the project payload for fast OS file-manager
/// thumbnails.
pub fn save_project_bytes_with_preview(doc: &ProjectDocument, preview_png: Option<&[u8]>) -> Result<Vec<u8>, FormatError> {
    save_archive_bytes_with_preview(doc, ArchiveKind::Project, preview_png)
}

/// Serialize a [`ProjectDocument`] into fast recovery-journal snapshot archive bytes, omitting the
/// unread `sheets/*.csv` mirror and using compact JSON with fast deflate (`CB-1193`, `CB-1199`).
pub fn save_recovery_snapshot_bytes(doc: &ProjectDocument) -> Result<Vec<u8>, FormatError> {
    save_recovery_snapshot_bytes_inner(doc)
}

/// Serialize a [`ProjectDocument`] into deterministic `.cbtemplate` archive bytes, stripping
/// project-specific raw data cell values and cached results while preserving schemas, specs,
/// graphs, layouts, and info constants.
pub fn save_template_bytes(doc: &ProjectDocument) -> Result<Vec<u8>, FormatError> {
    save_template_bytes_with_preview(doc, None)
}

/// Serialize a [`ProjectDocument`] into deterministic `.cbtemplate` archive bytes with an
/// optional bounded `preview.png` entry.
pub fn save_template_bytes_with_preview(doc: &ProjectDocument, preview_png: Option<&[u8]>) -> Result<Vec<u8>, FormatError> {
    save_template_bytes_with_metadata(doc, None, preview_png)
}

/// Serialize a [`ProjectDocument`] into deterministic `.cbtemplate` archive bytes with optional
/// [`TemplateMetadata`] (validated strictly) and an optional bounded `preview.png` entry.
pub fn save_template_bytes_with_metadata(
    doc: &ProjectDocument,
    metadata: Option<&TemplateMetadata>,
    preview_png: Option<&[u8]>,
) -> Result<Vec<u8>, FormatError> {
    if let Some(meta) = metadata {
        validate_template_metadata(meta)?;
    }
    let templated = strip_project_data_for_template(doc)?;
    save_archive_bytes_with_options(
        &templated,
        ArchiveKind::Template,
        ArchiveBuildOptions::zip_archive().with_skip_validation(),
        preview_png,
        metadata,
    )
}

/// Load and validate a `.curvebook` project archive from raw bytes.
pub fn open_project_bytes(bytes: &[u8]) -> Result<ProjectDocument, FormatError> {
    open_project_bytes_with_warnings(bytes).map(|(doc, _)| doc)
}

/// Load and validate a `.curvebook` project archive from raw bytes, returning non-fatal load warnings.
pub fn open_project_bytes_with_warnings(bytes: &[u8]) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    open_archive_bytes_loaded(bytes, ArchiveOpenOptions::archive().expecting(ArchiveKind::Project)).map(|l| (l.doc, l.warnings))
}

/// Parse, migrate, and validate a standalone JSON [`ProjectDocument`] using the same bounded
/// streaming parser and memory budget as native `.curvebook` archives (`CB-185`).
pub fn open_project_json_bytes_with_warnings(bytes: &[u8]) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    let limit = usize::try_from(MAX_ARCHIVE_ENTRY_BYTES).unwrap_or(usize::MAX);
    if bytes.len() > limit {
        return Err(FormatError::FileTooLarge { path: String::from(DOCUMENT_PATH), actual_bytes: Some(bytes.len() as u64), limit_bytes: limit });
    }
    streaming::decode_and_validate_document_inner(bytes, 0, true, curvebook_doc::ValidationMode::Normalize)
}

/// Load and validate a `.cbtemplate` archive from raw bytes.
pub fn open_template_bytes(bytes: &[u8]) -> Result<ProjectDocument, FormatError> {
    open_template_bytes_with_warnings(bytes).map(|(doc, _)| doc)
}

/// Load and validate a `.cbtemplate` archive from raw bytes, returning non-fatal load warnings.
pub fn open_template_bytes_with_warnings(bytes: &[u8]) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    open_archive_bytes_loaded(bytes, ArchiveOpenOptions::archive().expecting(ArchiveKind::Template)).map(|l| (l.doc, l.warnings))
}

/// Load and validate a `.cbtemplate` archive from raw bytes, returning its document, normalized
/// [`TemplateMetadata`], and any non-fatal load warnings.
pub fn open_template_bytes_with_metadata(bytes: &[u8]) -> Result<(ProjectDocument, Option<TemplateMetadata>, Vec<String>), FormatError> {
    let loaded = open_archive_bytes_loaded(bytes, ArchiveOpenOptions::archive().expecting(ArchiveKind::Template))?;
    Ok((loaded.doc, loaded.manifest.template_metadata, loaded.warnings))
}

/// Inspect only `manifest.json` from raw `.cbtemplate` bytes and return its normalized
/// [`TemplateMetadata`] alongside any non-fatal manifest warnings without parsing `document.json`.
pub fn peek_template_metadata_bytes(bytes: &[u8]) -> Result<(Option<TemplateMetadata>, Vec<String>), FormatError> {
    if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(".cbtemplate"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    let mut index = crate::zip::ZipIndex::from_bytes_strict_budget(bytes, native_archive_zip_limits())?;
    let manifest_bytes = index
        .read_entry_bounded(MANIFEST_PATH, MAX_MANIFEST_BYTES)?
        .ok_or_else(|| FormatError::MissingArchiveEntry { path: String::from(MANIFEST_PATH) })?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|err| FormatError::InvalidZip { reason: format!("entry `{MANIFEST_PATH}` is not valid UTF-8: {err}") })?;
    let mut warnings = Vec::new();
    let manifest = parse_and_validate_manifest_with_mode(manifest_text, ValidationMode::Normalize, &mut warnings)?;
    if manifest.kind != ArchiveKind::Template {
        return Err(FormatError::InvalidArchiveKind { expected: ArchiveKind::Template.as_str(), found: manifest.kind.as_str() });
    }
    Ok((manifest.template_metadata, warnings))
}

/// Load a `.cbtemplate` (or `.curvebook`) archive and instantiate a clean [`ProjectDocument`]
/// ready for new experimental data, optionally assigning a new project title.
pub fn instantiate_template_bytes(bytes: &[u8], new_title: Option<&str>) -> Result<ProjectDocument, FormatError> {
    instantiate_template_bytes_with_warnings(bytes, new_title).map(|(doc, _)| doc)
}

/// Load a `.cbtemplate` (or `.curvebook`) archive and instantiate a clean [`ProjectDocument`]
/// ready for new experimental data, returning non-fatal migration/load warnings alongside the document.
pub fn instantiate_template_bytes_with_warnings(bytes: &[u8], new_title: Option<&str>) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    let loaded = open_archive_bytes_loaded(bytes, ArchiveOpenOptions::archive())?;
    let mut doc = strip_project_data_for_template(&loaded.doc)?;
    if let Some(t) = new_title {
        validate_title(t)?;
        doc.title = t.to_owned();
    }
    Ok((doc, loaded.warnings))
}

/// Load any native CurveBook archive (`.curvebook` or `.cbtemplate`), returning its [`ArchiveKind`]
/// and validated, schema-migrated [`ProjectDocument`].
pub fn open_archive_bytes(bytes: &[u8]) -> Result<(ArchiveKind, ProjectDocument), FormatError> {
    open_archive_bytes_loaded(bytes, ArchiveOpenOptions::archive()).map(|l| (l.manifest.kind, l.doc))
}

/// Load any native CurveBook archive (`.curvebook` or `.cbtemplate`), returning its [`ArchiveKind`],
/// validated [`ProjectDocument`], and any non-fatal load warnings (such as cleared dangling selection IDs).
pub fn open_archive_bytes_with_warnings(bytes: &[u8]) -> Result<(ArchiveKind, ProjectDocument, Vec<String>), FormatError> {
    open_archive_bytes_loaded(bytes, ArchiveOpenOptions::archive()).map(|l| (l.manifest.kind, l.doc, l.warnings))
}

/// Load a native archive with explicit [`ZipLimits`] for security testing.
pub fn open_archive_bytes_with_limits(bytes: &[u8], limits: ZipLimits) -> Result<(ArchiveKind, ProjectDocument), FormatError> {
    open_archive_bytes_loaded(bytes, ArchiveOpenOptions::with_limits(limits)).map(|l| (l.manifest.kind, l.doc))
}

/// Load a native archive with explicit [`ZipLimits`], returning non-fatal load warnings alongside
/// the validated [`ProjectDocument`].
pub fn open_archive_bytes_with_limits_and_warnings(
    bytes: &[u8],
    limits: ZipLimits,
) -> Result<(ArchiveKind, ProjectDocument, Vec<String>), FormatError> {
    open_archive_bytes_loaded(bytes, ArchiveOpenOptions::with_limits(limits)).map(|l| (l.manifest.kind, l.doc, l.warnings))
}

/// Write a `.curvebook` archive to disk.
pub fn save_project_file(path: &Path, doc: &ProjectDocument) -> Result<(), FormatError> {
    save_archive_file_with_metadata(path, doc, ArchiveKind::Project, None, None)
}

/// Write a `.curvebook` archive to disk, optionally embedding a bounded `preview.png` entry.
pub fn save_project_file_with_preview(path: &Path, doc: &ProjectDocument, preview_png: Option<&[u8]>) -> Result<(), FormatError> {
    save_archive_file_with_metadata(path, doc, ArchiveKind::Project, preview_png, None)
}

/// Read a `.curvebook` archive from disk.
pub fn open_project_file(path: &Path) -> Result<ProjectDocument, FormatError> {
    open_project_file_with_warnings(path).map(|(doc, _)| doc)
}

/// Read a `.curvebook` archive from disk, returning non-fatal load and migration warnings.
pub fn open_project_file_with_warnings(path: &Path) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    open_archive_file_loaded(path, ArchiveOpenOptions::archive().expecting(ArchiveKind::Project)).map(|l| (l.doc, l.warnings))
}

/// Read a `.curvebook` archive from disk, returning the validated [`ProjectDocument`], non-fatal
/// load/migration warnings, and the exact [`curvebook_platform::FileFingerprint`] derived from
/// the opened file descriptor and bytes in a single pass (`R30.13`, `AUD-05`).
pub fn open_project_file_with_warnings_and_fingerprint(
    path: &Path,
) -> Result<(ProjectDocument, Vec<String>, curvebook_platform::FileFingerprint), FormatError> {
    open_archive_file_with_options_and_fingerprint(path, ArchiveOpenOptions::archive().expecting(ArchiveKind::Project))
        .map(|(_, doc, warnings, fp)| (doc, warnings, fp))
}

/// Write a `.cbtemplate` archive to disk.
pub fn save_template_file(path: &Path, doc: &ProjectDocument) -> Result<(), FormatError> {
    save_archive_file_with_metadata(path, doc, ArchiveKind::Template, None, None)
}

/// Write a `.cbtemplate` archive to disk with optional [`TemplateMetadata`] (validated strictly)
/// and an optional bounded `preview.png` entry.
pub fn save_template_file_with_metadata(
    path: &Path,
    doc: &ProjectDocument,
    metadata: Option<&TemplateMetadata>,
    preview_png: Option<&[u8]>,
) -> Result<(), FormatError> {
    save_archive_file_with_metadata(path, doc, ArchiveKind::Template, preview_png, metadata)
}

/// Read a `.cbtemplate` archive from disk.
pub fn open_template_file(path: &Path) -> Result<ProjectDocument, FormatError> {
    open_template_file_with_warnings(path).map(|(doc, _)| doc)
}

/// Read a `.cbtemplate` archive from disk, returning non-fatal load and migration warnings.
pub fn open_template_file_with_warnings(path: &Path) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    open_archive_file_loaded(path, ArchiveOpenOptions::archive().expecting(ArchiveKind::Template)).map(|l| (l.doc, l.warnings))
}

/// Read a `.cbtemplate` archive from disk, returning its document, normalized [`TemplateMetadata`],
/// and any non-fatal load and migration warnings.
pub fn open_template_file_with_metadata(path: &Path) -> Result<(ProjectDocument, Option<TemplateMetadata>, Vec<String>), FormatError> {
    let loaded = open_archive_file_loaded(path, ArchiveOpenOptions::archive().expecting(ArchiveKind::Template))?;
    Ok((loaded.doc, loaded.manifest.template_metadata, loaded.warnings))
}

pub(super) fn validate_sheet_csv_path(raw: &str) -> Result<(), FormatError> {
    let clean = sanitize_zip_path(raw)?;
    let Some(file_name) = clean.strip_prefix("sheets/") else {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    };
    let Some(stem) = file_name.strip_suffix(".csv") else {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    };
    if file_name.contains('/')
        || stem.is_empty()
        || stem.len() > MAX_MANIFEST_CSV_STEM_LEN
        || !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    Ok(())
}

pub(super) fn validate_asset_path(raw: &str, asset_id: &str, media_type: ImageMimeKind) -> Result<(), FormatError> {
    if !is_valid_asset_id(asset_id) {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    let clean = sanitize_zip_path(raw)?;
    let expected = format!("{ASSETS_DIR}/{asset_id}.{}", media_type.extension());
    if clean != expected {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    Ok(())
}

pub(super) fn validate_asset_rel_path(raw: &str) -> Result<(), FormatError> {
    let clean = sanitize_zip_path(raw)?;
    let Some(file_name) = clean.strip_prefix("assets/") else {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    };
    if file_name.contains('/') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    let Some((stem, ext)) = file_name.rsplit_once('.') else {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    };
    if !is_valid_asset_id(stem) || ImageMimeKind::from_extension(ext).is_none() {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    Ok(())
}

pub(super) fn validate_tracked_subpath(raw: &str) -> bool {
    validate_sheet_csv_path(raw).is_ok() || validate_asset_rel_path(raw).is_ok()
}

#[derive(serde::Deserialize)]
struct ManifestHeaderPeek {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    schema_version: Option<u64>,
}

fn reject_legacy_archive_magic(format: &str) -> Result<(), FormatError> {
    if format == LEGACY_FORMAT_MAGIC {
        return Err(FormatError::UnsupportedFormat {
            reason: format!("unsupported legacy archive format `{LEGACY_FORMAT_MAGIC}`; CurveBook does not open or convert LumenCraft files"),
        });
    }
    Ok(())
}

pub(super) fn parse_and_validate_manifest(manifest_text: &str) -> Result<ArchiveManifest, FormatError> {
    let mut warnings = Vec::new();
    parse_and_validate_manifest_with_mode(manifest_text, ValidationMode::Strict, &mut warnings)
}

pub(super) fn parse_and_validate_manifest_with_mode(
    manifest_text: &str,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<ArchiveManifest, FormatError> {
    let manifest_limit = usize::try_from(MAX_MANIFEST_BYTES).unwrap_or(usize::MAX);
    if (manifest_text.len() as u64) > MAX_MANIFEST_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(MANIFEST_PATH),
            actual_bytes: Some(manifest_text.len() as u64),
            limit_bytes: manifest_limit,
        });
    }
    if let Ok(peek) = serde_json::from_str::<ManifestHeaderPeek>(manifest_text) {
        if let Some(format) = peek.format.as_deref() {
            reject_legacy_archive_magic(format)?;
        }
        if let Some(version) = peek.schema_version {
            ensure_schema_version_supported(clamp_peek_schema_version(version))?;
        }
    }
    let mut manifest: ArchiveManifest = serde_json::from_str(manifest_text).map_err(|err| FormatError::json_context(MANIFEST_PATH, &err))?;
    reject_legacy_archive_magic(&manifest.format)?;
    if manifest.format != FORMAT_MAGIC {
        return Err(FormatError::UnsupportedFormat { reason: format!("unexpected archive format `{}`", manifest.format) });
    }
    ensure_schema_version_supported(manifest.schema_version)?;
    validate_title(&manifest.title)?;
    if manifest.sheets.len() > crate::zip::MAX_ZIP_ENTRIES {
        return Err(FormatError::ZipBomb {
            reason: format!("manifest sheet count {} exceeds limit {}", manifest.sheets.len(), crate::zip::MAX_ZIP_ENTRIES),
        });
    }
    for entry in &manifest.sheets {
        validate_title(&entry.title)?;
        if let Some(csv_path) = &entry.csv_path {
            validate_sheet_csv_path(csv_path)?;
        }
    }
    if manifest.assets.len() > MAX_PROJECT_IMAGE_ASSETS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyImageAssets { count: manifest.assets.len(), max: MAX_PROJECT_IMAGE_ASSETS }));
    }
    let mut seen_asset_ids = HashSet::with_capacity(manifest.assets.len());
    let mut seen_asset_paths = HashSet::with_capacity(manifest.assets.len());
    let mut total_asset_bytes = 0_usize;
    for entry in &manifest.assets {
        validate_asset_path(&entry.path, &entry.asset_id, entry.media_type)?;
        if entry.byte_len > MAX_IMAGE_ASSET_BYTES as u64 {
            return Err(FormatError::FileTooLarge {
                path: entry.path.clone(),
                actual_bytes: Some(entry.byte_len),
                limit_bytes: MAX_IMAGE_ASSET_BYTES,
            });
        }
        if !seen_asset_ids.insert(entry.asset_id.as_str()) {
            return Err(FormatError::DuplicateEntry { path: entry.asset_id.clone() });
        }
        if !seen_asset_paths.insert(entry.path.as_str()) {
            return Err(FormatError::DuplicateEntry { path: entry.path.clone() });
        }
        let entry_len = usize::try_from(entry.byte_len).unwrap_or(usize::MAX);
        total_asset_bytes = total_asset_bytes.saturating_add(entry_len);
        if total_asset_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
            return Err(FormatError::Doc(curvebook_doc::DocError::ImageAssetsTooLarge {
                total_bytes: total_asset_bytes,
                max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES,
            }));
        }
    }
    validation::validate_manifest_template_metadata_with_mode(manifest.kind, &mut manifest.template_metadata, mode, warnings)?;
    Ok(manifest)
}

pub(super) fn push_metadata_entries(entries: &mut Vec<SheetManifestEntry>, doc: &ProjectDocument) {
    for info in &doc.info_sheets {
        entries.push(SheetManifestEntry { id: info.id.clone(), section: SheetSection::Info, title: info.title.clone(), csv_path: None, crc32: None });
    }
    for res in &doc.result_sheets {
        entries.push(SheetManifestEntry {
            id: res.id.clone(),
            section: SheetSection::Analyses,
            title: res.title().to_owned(),
            csv_path: None,
            crc32: None,
        });
    }
    for graph in &doc.graph_sheets {
        entries.push(SheetManifestEntry {
            id: graph.id.clone(),
            section: SheetSection::Graphs,
            title: graph.spec.title.clone(),
            csv_path: None,
            crc32: None,
        });
    }
    for layout in &doc.layout_sheets {
        entries.push(SheetManifestEntry {
            id: layout.id.clone(),
            section: SheetSection::Layouts,
            title: layout.title.clone(),
            csv_path: None,
            crc32: None,
        });
    }
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(super) fn unique_sheet_csv_path(idx: usize, id: &SheetId, used_lower: &mut HashSet<String>) -> String {
    let sanitized: String = id.as_str().chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' }).collect();
    let mut stem = if sanitized.is_empty() { format!("sheet_{idx}") } else { sanitized };
    if is_windows_reserved_stem(&stem) {
        stem = format!("sheet_{stem}");
    }
    stem.truncate(MAX_SHEET_CSV_STEM_LEN);
    let mut candidate = format!("{SHEETS_DIR}/{stem}.csv");
    let mut suffix = 1_usize;
    while !used_lower.insert(candidate.to_ascii_lowercase()) {
        candidate = format!("{SHEETS_DIR}/{stem}_{suffix}.csv");
        suffix += 1;
    }
    candidate
}

/// Strip raw cell values, imported snapshots, origin metadata, and cached result tables to produce a clean reusable `.cbtemplate`.
pub fn strip_project_data_for_template(doc: &ProjectDocument) -> Result<ProjectDocument, FormatError> {
    ensure_schema_version_supported(doc.schema_version)?;
    validate_project_document_skip_checkpoints_and_image_assets(doc)?;
    let mut out = doc.clone();
    out.schema_version = CURRENT_SCHEMA_VERSION;
    out.checkpoints.clear();
    out.legacy_unverified_links.clear();

    // Drop imported result snapshots (they cannot be recomputed from template data) and transitively
    // drop any computed ResultSheet downstream of a dropped snapshot.
    let mut dropped_result_ids: HashSet<SheetId> = HashSet::new();
    out.result_sheets.retain(|res| {
        if res.is_imported() || matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
            dropped_result_ids.insert(res.id.clone());
            false
        } else {
            true
        }
    });
    loop {
        let mut newly_dropped = Vec::new();
        out.result_sheets.retain(|res| {
            let dead_src = res.analysis.source_sheet_id.as_ref().is_some_and(|id| dropped_result_ids.contains(id));
            let dead_hook = res.analysis.kind.upstream_sheet_ids().iter().any(|id| dropped_result_ids.contains(id));
            if dead_src || dead_hook {
                newly_dropped.push(res.id.clone());
                false
            } else {
                true
            }
        });
        if newly_dropped.is_empty() {
            break;
        }
        dropped_result_ids.extend(newly_dropped);
    }

    for ds in &mut out.data_sheets {
        let notes = ds.floating_notes.clone();
        let mut linked = ds.linked_regions.clone();
        // Strip external file links so shared `.cbtemplate` archives never leak host paths.
        linked.retain(|r| !r.spec.source.is_external());
        if !dropped_result_ids.is_empty() {
            linked.retain(|r| r.spec.source.upstream_sheet_id().is_none_or(|id| !dropped_result_ids.contains(id)));
        }
        let opts = CloneDataSheetOptions {
            title: ds.title.clone(),
            keep_x_values: false,
            clear_y_values: true,
            clear_column_titles: false,
            clear_row_titles: false,
            override_replicates: None,
            override_subcolumn_mode: None,
        };
        let mut clean = ds.clone_structure(ds.id.clone(), &opts)?;
        // Never leak a donor's frozen lock into empty template data tables.
        clean.frozen = false;
        clean.floating_notes = notes;
        clean.linked_regions = linked;
        clean.exclusion_notes.clear();
        clean.plate_well_origins.clear();
        clean.origin = None;
        *ds = clean;
    }
    for info in &mut out.info_sheets {
        info.origin = None;
    }
    for res in &mut out.result_sheets {
        res.frozen = false;
        res.status = ResultStatus::Dirty;
        res.clear_computed_outputs();
        // Level names are data; the numbers alone say which control or pairs were chosen.
        res.analysis.level_numbering.clear();
        res.origin = None;
    }
    let mut dropped_graph_ids: HashSet<SheetId> = HashSet::new();
    out.graph_sheets.retain_mut(|graph| {
        graph.origin = None;
        graph.spec.point_overrides.clear();
        if !dropped_result_ids.is_empty() {
            graph.spec.series.retain(|s| !dropped_result_ids.contains(&s.source_sheet_id));
            for series in &mut graph.spec.series {
                if series.regression_overlay.as_ref().is_some_and(|ov| dropped_result_ids.contains(&ov.result_sheet_id)) {
                    series.regression_overlay = None;
                }
            }
            graph.spec.comparisons.retain(|cmp| !dropped_result_ids.contains(&cmp.result_sheet_id));
            if graph.spec.compact_letter_display.as_ref().is_some_and(|cld| dropped_result_ids.contains(&cld.result_sheet_id)) {
                graph.spec.compact_letter_display = None;
            }
            graph.spec.annotations.retain(|ann| match ann {
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                    !dropped_result_ids.contains(result_sheet_id)
                }
                _ => true,
            });
            if dropped_result_ids.contains(&graph.spec.primary_source_sheet_id) {
                if let Some(surviving_src) = graph.spec.series.first().map(|s| s.source_sheet_id.clone()) {
                    graph.spec.primary_source_sheet_id = surviving_src;
                } else {
                    dropped_graph_ids.insert(graph.id.clone());
                    return false;
                }
            }
        }
        true
    });
    if !dropped_result_ids.is_empty() || !dropped_graph_ids.is_empty() {
        let surviving_sheets: std::collections::BTreeSet<SheetId> = out
            .data_sheets
            .iter()
            .map(|s| s.id.clone())
            .chain(out.info_sheets.iter().map(|s| s.id.clone()))
            .chain(out.result_sheets.iter().map(|s| s.id.clone()))
            .chain(out.graph_sheets.iter().map(|s| s.id.clone()))
            .chain(out.layout_sheets.iter().map(|s| s.id.clone()))
            .collect();
        for graph in &mut out.graph_sheets {
            if let Some(ref mut caption) = graph.spec.caption {
                caption.poison_missing_sheets(&surviving_sheets);
            }
        }
    }
    for layout in &mut out.layout_sheets {
        layout.origin = None;
        if !dropped_result_ids.is_empty() || !dropped_graph_ids.is_empty() {
            let mut removed_item_ids: HashSet<String> = HashSet::new();
            layout.spec.items.retain(|item| {
                let keep = match item {
                    LayoutItem::LiveTable { source_sheet_id, .. } => !dropped_result_ids.contains(source_sheet_id),
                    LayoutItem::LiveGraph { graph_sheet_id, .. } => !dropped_graph_ids.contains(graph_sheet_id),
                    _ => true,
                };
                if !keep {
                    removed_item_ids.insert(item.id().to_owned());
                }
                keep
            });
            if !removed_item_ids.is_empty() {
                layout.spec.protrusion_grid.placements.retain(|p| !removed_item_ids.contains(&p.item_id));
                layout.spec.keep_own_axis_label_panel_ids.retain(|id| !removed_item_ids.contains(id));
            }
        }
    }
    let _ = out.clear_dangling_selection_ids();
    out.prune_dangling_axis_link_members();

    let mut referenced_assets: HashSet<String> = HashSet::new();
    for graph in &out.graph_sheets {
        for ann in &graph.spec.annotations {
            if let GraphAnnotation::EmbeddedImage { asset_id, .. } = ann {
                referenced_assets.insert(asset_id.clone());
            }
        }
    }
    for layout in &out.layout_sheets {
        for item in &layout.spec.items {
            if let LayoutItem::EmbeddedImage { asset_id, .. } = item {
                referenced_assets.insert(asset_id.clone());
            }
        }
    }
    out.image_assets.retain(|asset| referenced_assets.contains(&asset.asset_id));
    validate_project_document(&out)?;
    Ok(out)
}

#[cfg(test)]
mod guard_tests {
    use curvebook_doc::ImageMimeKind;

    use super::{
        FORMAT_MAGIC, LEGACY_FORMAT_MAGIC, reject_legacy_archive_magic, validate_asset_path, validate_asset_rel_path, validate_tracked_subpath,
    };
    use crate::FormatError;

    const VALID_ASSET_ID: &str = "img-0123456789abcdef";

    #[test]
    fn asset_and_tracked_subpath_validators_reject_invalid_paths() {
        let valid_png = format!("assets/{VALID_ASSET_ID}.png");
        validate_asset_path(&valid_png, VALID_ASSET_ID, ImageMimeKind::Png).expect("valid asset path");
        assert!(matches!(validate_asset_path(&valid_png, "not-sha256", ImageMimeKind::Png), Err(FormatError::UnsafePath { .. })));
        assert!(matches!(validate_asset_path(&valid_png, VALID_ASSET_ID, ImageMimeKind::Jpeg), Err(FormatError::UnsafePath { .. })));
        assert!(matches!(
            validate_asset_path(&format!("../assets/{VALID_ASSET_ID}.png"), VALID_ASSET_ID, ImageMimeKind::Png),
            Err(FormatError::UnsafePath { .. })
        ));

        validate_asset_rel_path(&valid_png).expect("valid relative asset path");
        for bad in [
            "sheets/data.csv",
            &format!("assets/sub/{VALID_ASSET_ID}.png"),
            &format!("assets/{VALID_ASSET_ID}"),
            "assets/not-sha256.png",
            &format!("assets/{VALID_ASSET_ID}.exe"),
            "../assets/bad.png",
        ] {
            assert!(matches!(validate_asset_rel_path(bad), Err(FormatError::UnsafePath { .. })), "expected UnsafePath for `{bad}`");
        }

        assert!(validate_tracked_subpath("sheets/data_1.csv"));
        assert!(validate_tracked_subpath(&valid_png));
        assert!(!validate_tracked_subpath("document.json"));
        assert!(!validate_tracked_subpath("assets/not-sha256.png"));
        assert!(!validate_tracked_subpath("../sheets/data_1.csv"));
    }

    #[test]
    fn reject_legacy_archive_magic_blocks_legacy_and_allows_current() {
        reject_legacy_archive_magic(FORMAT_MAGIC).expect("current magic accepted");
        let err = reject_legacy_archive_magic(LEGACY_FORMAT_MAGIC).expect_err("legacy magic must be rejected");
        assert!(matches!(err, FormatError::UnsupportedFormat { .. }), "expected UnsupportedFormat, got {err:?}");
    }

    #[test]
    fn manifest_header_peek_clamps_u64_future_schema_version_to_unsupported_error() {
        let manifest =
            r#"{"format":"curvebook-archive","schema_version":5000000000,"kind":"Project","title":"Future","document_crc32":0,"sheets":[]}"#;
        let err = super::parse_and_validate_manifest(manifest).expect_err("schema_version > u32::MAX must fail");
        assert!(
            matches!(err, FormatError::UnsupportedSchemaVersion { version: u32::MAX, max_supported } if max_supported == curvebook_doc::CURRENT_SCHEMA_VERSION),
            "expected UnsupportedSchemaVersion, got {err:?}"
        );
    }

    #[test]
    fn template_save_skips_discarded_checkpoints_and_prunes_unreferenced_assets() {
        let mut doc = curvebook_doc::ProjectDocument::new("Template Perf").expect("new doc");
        doc.checkpoints.push(curvebook_doc::NamedCheckpoint {
            id: String::from("cp-discarded"),
            name: String::from("Discarded"),
            note: String::new(),
            created_utc: String::from("2026-01-01T00:00:00Z"),
            snapshot_json: String::from("{not-valid-json-because-checkpoint-is-discarded}"),
        });
        doc.image_assets.push(curvebook_doc::ProjectImageAsset {
            asset_id: String::from(VALID_ASSET_ID),
            media_type: ImageMimeKind::Png,
            pixel_size: (1, 1),
            bytes: vec![0_u8; 4],
        });
        let bytes = super::save_template_bytes(&doc).expect("template save must ignore discarded checkpoint JSON and unreferenced corrupt assets");
        let reopened = super::open_template_bytes(&bytes).expect("reopen template");
        assert!(reopened.checkpoints.is_empty());
        assert!(reopened.image_assets.is_empty());
    }

    #[test]
    fn template_strip_clears_graph_point_overrides_on_emptied_tables() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, PointStyleOverride, TableArchetype};

        let mut doc = curvebook_doc::ProjectDocument::new("Template Overrides").expect("new doc");
        let ds = DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).expect("col")))
            .expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data("g1", &ds).expect("graph");
        gs.initialized = true;
        gs.spec.point_overrides.push(PointStyleOverride {
            series_index: 0,
            point_index: 0,
            subcol: None,
            color: Some(curvebook_palette::Rgba8::rgb(255, 0, 0)),
            symbol: None,
            size_pt: None,
            border_width_pt: None,
            fill_color: None,
            fill_mode: None,
            hidden: false,
        });
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_graph_sheet(gs).expect("add gs");

        let bytes = super::save_template_bytes(&doc).expect("save template");
        let instantiated = super::instantiate_template_bytes(&bytes, Some("Fresh")).expect("instantiate");
        assert!(instantiated.graph_sheets[0].spec.point_overrides.is_empty(), "template must clear point_overrides on emptied tables");
    }

    #[test]
    fn strict_manifest_validation_rejects_template_metadata_on_project_archive() {
        let manifest = format!(
            r#"{{"format":"curvebook-archive","schema_version":{},"kind":"Project","title":"Proj","document_crc32":0,"sheets":[],"template_metadata":{{"title":"T","category":"C","description":"D"}}}}"#,
            curvebook_doc::CURRENT_SCHEMA_VERSION
        );
        let err = super::parse_and_validate_manifest(&manifest).expect_err("strict validation must reject template_metadata on Project");
        assert!(
            matches!(err, FormatError::Json(ref msg) if msg.contains("template_metadata") && msg.contains("Template")),
            "expected FormatError::Json mentioning template_metadata on Template, got {err:?}"
        );
    }
}

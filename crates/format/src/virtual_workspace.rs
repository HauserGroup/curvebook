//! In-memory virtual workspace directory abstraction for sandboxed/headless hosts (`QOL-10`).

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{ProjectDocument, SheetSection};
use serde::{Deserialize, Serialize};

use crate::archive::io::{ArchiveSource, build_archive_entries, ensure_schema_version_supported, open_from_source, peek_json_schema_version};
use crate::archive::{DOCUMENT_PATH, MANIFEST_PATH};
use crate::{ArchiveKind, ArchiveManifest, FormatError, native_archive_zip_limits, open_project_bytes, save_project_bytes};

/// In-memory virtual workspace directory abstraction for sandboxed/headless hosts (`QOL-10`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VirtualWorkspaceFolder {
    pub root_name: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl VirtualWorkspaceFolder {
    /// Create an empty virtual workspace folder named `root_name`.
    #[must_use]
    pub fn new(root_name: impl Into<String>) -> Self {
        let raw = root_name.into();
        let root_name = if raw.trim().is_empty() { String::from("workspace.curvebook.d") } else { raw };
        Self { root_name, files: BTreeMap::new() }
    }

    /// Normalize and validate a clean relative virtual path via [`crate::zip::sanitize_zip_path`].
    ///
    /// # Errors
    /// Returns [`FormatError::UnsafePath`] if the relative path is empty, absolute, contains
    /// backslashes, Windows drive prefixes, NUL bytes, or `.` / `..` segments.
    pub fn normalize_rel_path(rel_path: &str) -> Result<String, FormatError> {
        let trimmed = rel_path.trim();
        crate::zip::sanitize_zip_path(trimmed)
    }

    /// Write raw bytes at `rel_path` inside the virtual folder while enforcing
    /// [`native_archive_zip_limits()`] caps.
    ///
    /// # Errors
    /// Returns [`FormatError`] if `rel_path` fails validation or storage caps are exceeded.
    pub fn write_file(&mut self, rel_path: &str, bytes: Vec<u8>) -> Result<(), FormatError> {
        let clean = Self::normalize_rel_path(rel_path)?;
        let limits = native_archive_zip_limits();
        let bytes_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if bytes_len > limits.max_entry_uncompressed_bytes {
            return Err(FormatError::ZipBomb {
                reason: format!(
                    "virtual workspace entry `{clean}` exceeds per-entry byte limit ({} > {})",
                    bytes.len(),
                    limits.max_entry_uncompressed_bytes
                ),
            });
        }
        if !self.files.contains_key(&clean) && self.files.len() >= limits.max_entries {
            return Err(FormatError::ZipBomb { reason: format!("virtual workspace exceeds maximum entry count ({})", limits.max_entries) });
        }
        let current_total: u64 = self.files.values().fold(0u64, |acc, data| acc.saturating_add(u64::try_from(data.len()).unwrap_or(u64::MAX)));
        let existing_len = u64::try_from(self.files.get(&clean).map_or(0usize, Vec::len)).unwrap_or(u64::MAX);
        let _next_total =
            current_total.saturating_sub(existing_len).checked_add(bytes_len).filter(|&sum| sum <= limits.max_total_uncompressed_bytes).ok_or_else(
                || FormatError::ZipBomb {
                    reason: format!("virtual workspace exceeds total byte budget ({} bytes max)", limits.max_total_uncompressed_bytes),
                },
            )?;
        self.files.insert(clean, bytes);
        Ok(())
    }

    /// Write UTF-8 text at `rel_path` inside the virtual folder.
    ///
    /// # Errors
    /// Returns [`FormatError`] if `rel_path` fails validation or storage caps are exceeded.
    pub fn write_text(&mut self, rel_path: &str, text: &str) -> Result<(), FormatError> {
        self.write_file(rel_path, text.as_bytes().to_vec())
    }

    /// Read raw bytes from `rel_path`, if present.
    #[must_use]
    pub fn read_file(&self, rel_path: &str) -> Option<&[u8]> {
        let clean = Self::normalize_rel_path(rel_path).ok()?;
        self.files.get(&clean).map(Vec::as_slice)
    }

    /// Read UTF-8 text from `rel_path`, if present.
    ///
    /// # Errors
    /// Returns [`FormatError::InvalidZip`] if the stored bytes are not valid UTF-8.
    pub fn read_text(&self, rel_path: &str) -> Result<Option<String>, FormatError> {
        let Some(bytes) = self.read_file(rel_path) else {
            return Ok(None);
        };
        let text = std::str::from_utf8(bytes)
            .map_err(|err| FormatError::InvalidZip { reason: format!("virtual file `{rel_path}` is not valid UTF-8: {err}") })?;
        Ok(Some(text.to_owned()))
    }

    /// Remove `rel_path`, returning `true` when an entry existed.
    pub fn remove_file(&mut self, rel_path: &str) -> bool {
        Self::normalize_rel_path(rel_path).ok().and_then(|clean| self.files.remove(&clean)).is_some()
    }

    /// Check whether `rel_path` exists in the virtual workspace.
    #[must_use]
    pub fn contains(&self, rel_path: &str) -> bool {
        Self::normalize_rel_path(rel_path).ok().is_some_and(|clean| self.files.contains_key(&clean))
    }

    /// Sorted list of relative file paths in the virtual workspace.
    #[must_use]
    pub fn list_files(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    /// Total stored byte footprint across all virtual files.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.files.values().map(Vec::len).sum()
    }

    /// Remove all entries from the virtual workspace.
    pub fn clear(&mut self) {
        self.files.clear();
    }

    /// Serialize `doc` as a `.curvebook` archive at `file_name` inside this virtual workspace.
    ///
    /// # Errors
    /// Returns [`FormatError`] if archive serialization, overwrite guard, or path validation fails.
    pub fn save_project_archive(&mut self, file_name: &str, doc: &ProjectDocument) -> Result<usize, FormatError> {
        let clean = Self::normalize_rel_path(file_name)?;
        if let Some(existing) = self.files.get(&clean) {
            crate::ensure_existing_archive_not_newer_bytes(existing)?;
        }
        let bytes = save_project_bytes(doc)?;
        let len = bytes.len();
        self.write_file(&clean, bytes)?;
        Ok(len)
    }

    /// Deserialize a `.curvebook` archive stored at `file_name` inside this virtual workspace.
    ///
    /// # Errors
    /// Returns [`FormatError`] if `file_name` is missing or archive decoding fails.
    pub fn open_project_archive(&self, file_name: &str) -> Result<ProjectDocument, FormatError> {
        let clean = Self::normalize_rel_path(file_name)?;
        let bytes = self.files.get(&clean).ok_or(FormatError::MissingArchiveEntry { path: clean })?;
        open_project_bytes(bytes)
    }

    /// Validate entry-count, per-entry, and total byte caps against [`native_archive_zip_limits()`].
    ///
    /// # Errors
    /// Returns [`FormatError`] if any path is invalid or any storage limit is exceeded.
    pub fn validate_limits(&self) -> Result<(), FormatError> {
        let limits = native_archive_zip_limits();
        if self.files.len() > limits.max_entries {
            return Err(FormatError::ZipBomb {
                reason: format!("virtual workspace exceeds maximum entry count ({} > {})", self.files.len(), limits.max_entries),
            });
        }
        let mut total_bytes = 0u64;
        for (path, bytes) in &self.files {
            let _ = Self::normalize_rel_path(path)?;
            let entry_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            if entry_len > limits.max_entry_uncompressed_bytes {
                return Err(FormatError::ZipBomb {
                    reason: format!(
                        "virtual workspace entry `{path}` exceeds per-entry byte limit ({} > {})",
                        bytes.len(),
                        limits.max_entry_uncompressed_bytes
                    ),
                });
            }
            total_bytes =
                total_bytes.checked_add(entry_len).filter(|&sum| sum <= limits.max_total_uncompressed_bytes).ok_or_else(|| FormatError::ZipBomb {
                    reason: format!("virtual workspace exceeds total byte budget ({} bytes max)", limits.max_total_uncompressed_bytes),
                })?;
        }
        let _ = total_bytes;
        Ok(())
    }

    fn ensure_existing_snapshot_not_newer(&self) -> Result<(), FormatError> {
        for path in [MANIFEST_PATH, DOCUMENT_PATH] {
            if let Some(bytes) = self.read_file(path)
                && let Some(version) = peek_json_schema_version(bytes)
            {
                ensure_schema_version_supported(version)?;
            }
        }
        Ok(())
    }

    /// Write an unpacked `.curvebook.d`-compatible virtual snapshot (`manifest.json`, `document.json`,
    /// `sheets/<id>.csv`, and externalized `assets/<id>.<ext>`) directly into memory with zero
    /// filesystem access (`QOL-10`, `CB-932`).
    ///
    /// Refuses to overwrite an existing virtual snapshot whose `schema_version` exceeds
    /// [`curvebook_doc::CURRENT_SCHEMA_VERSION`].
    ///
    /// # Errors
    /// Returns [`FormatError`] if overwrite protection, validation, serialization, or storage caps fail.
    pub fn save_unpacked_snapshot(&mut self, doc: &ProjectDocument) -> Result<usize, FormatError> {
        self.ensure_existing_snapshot_not_newer()?;
        let entries = build_archive_entries(doc, ArchiveKind::Project)?;
        let mut staged = self.clone();
        staged.files.retain(|k, _| !k.starts_with("sheets/") && !k.starts_with("assets/"));
        for entry in entries {
            staged.write_file(&entry.path, entry.bytes.into_owned())?;
        }
        staged.validate_limits()?;
        *self = staged;
        Ok(self.total_bytes())
    }

    /// Load and validate a [`ProjectDocument`] from `manifest.json` + `document.json` in this
    /// virtual workspace (`QOL-10`, `CB-932`), using the canonical bounded archive reader.
    ///
    /// # Errors
    /// Returns [`FormatError`] if limits are exceeded or `manifest.json`, `document.json`, assets,
    /// or declared sheets are missing, tampered, or invalid.
    pub fn open_unpacked_snapshot(&self) -> Result<ProjectDocument, FormatError> {
        self.validate_limits()?;
        let limits = native_archive_zip_limits();
        let mut source = ArchiveSource::InMemory { files: &self.files, limits, remaining_budget: limits.max_total_uncompressed_bytes };
        let loaded = open_from_source(&mut source, Some(ArchiveKind::Project), Some(limits.max_entries), false)?;
        if loaded.manifest.title != loaded.doc.title {
            return Err(FormatError::InvalidPipeline { reason: String::from("virtual `manifest.json` title does not match `document.json`") });
        }
        if let Some(entry) =
            loaded.manifest.sheets.iter().find(|e| e.section == SheetSection::Data && e.csv_path.as_deref().is_none_or(str::is_empty))
        {
            return Err(FormatError::InvalidPipeline {
                reason: format!("archive virtual `manifest.json` data sheet `{}` missing `csv_path`", entry.id.as_str()),
            });
        }
        validate_archive_manifest_sections(&loaded.doc, &loaded.manifest)?;
        Ok(loaded.doc)
    }
}

fn validate_archive_manifest_sections(doc: &ProjectDocument, manifest: &ArchiveManifest) -> Result<(), FormatError> {
    let mut expected = HashSet::with_capacity(doc.total_sheet_count());
    for ds in &doc.data_sheets {
        expected.insert((SheetSection::Data, ds.id.as_str().to_owned()));
    }
    for info in &doc.info_sheets {
        expected.insert((SheetSection::Info, info.id.as_str().to_owned()));
    }
    for res in &doc.result_sheets {
        expected.insert((SheetSection::Analyses, res.id.as_str().to_owned()));
    }
    for graph in &doc.graph_sheets {
        expected.insert((SheetSection::Graphs, graph.id.as_str().to_owned()));
    }
    for layout in &doc.layout_sheets {
        expected.insert((SheetSection::Layouts, layout.id.as_str().to_owned()));
    }
    let actual: HashSet<(SheetSection, String)> = manifest.sheets.iter().map(|s| (s.section, s.id.as_str().to_owned())).collect();
    if actual != expected {
        return Err(FormatError::InvalidPipeline {
            reason: String::from("archive virtual `manifest.json` sheet entries do not match `document.json`"),
        });
    }
    Ok(())
}

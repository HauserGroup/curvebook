//! Shared engine-level external filesystem path policy and safe file I/O helpers.
//!
//! Enforces `--workdir` containment, rejects symlinks/traversal outside allowed roots, refuses
//! non-regular files (directories, FIFOs, sockets, device nodes) via non-blocking metadata checks
//! before reading, and guards stored `ExternalDelimitedFile` links during recalculation.

mod roots;

pub use roots::{SplitRootGuards, is_read_param_key, is_write_param_key};
use roots::{sanitize_param_value, sanitize_path_field};

use std::cell::OnceCell;
use std::fs;
use std::path::{Path, PathBuf};

use curvebook_doc::{ErrorCode, LinkSource, ProjectDocument};
use curvebook_format::archive::{
    open_project_file_with_warnings_and_fingerprint, open_project_unpacked_dir_in_with_warnings_and_bytes,
    open_project_unpacked_dir_in_with_warnings_and_fingerprint, open_project_unpacked_dir_with_warnings_and_bytes,
    open_project_unpacked_dir_with_warnings_and_fingerprint,
};
use curvebook_format::{
    ArchiveKind, ArchiveManifest, FormatError, MAX_ARCHIVE_FILE_BYTES, ZipArchive, ensure_existing_archive_not_newer,
    ensure_existing_archive_not_newer_bytes, ensure_existing_unpacked_dir_not_newer, ensure_existing_unpacked_dir_not_newer_in,
    is_unpacked_project_dir, is_unpacked_project_dir_in, native_archive_zip_limits, open_archive_bytes_with_warnings,
    open_project_bytes_with_warnings, open_project_unpacked_dir_in_with_warnings, open_project_unpacked_dir_with_warnings, save_project_bytes,
    save_project_unpacked_dir, save_project_unpacked_dir_in, strip_project_data_for_template,
};
use curvebook_platform::{
    AtomicWriteGuard, ConfinedDir, FileFingerprint, PlatformError, WorkdirGuard, ensure_regular_file, paths_refer_to_same_file,
};
use serde_json::{Value, json};

use crate::EngineError;
use crate::services::has_unpacked_dir_suffix;

/// Semantic category of an output file written through the shared engine write guard (`R30.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteTargetKind {
    /// Native CurveBook project archive (`.curvebook`).
    ProjectArchive,
    /// Native CurveBook unpacked project directory (`.curvebook.d`).
    ProjectUnpacked,
    /// Native CurveBook template archive (`.cbtemplate`).
    TemplateArchive,
    /// Non-project export (`.pzfx`, `.prism`, `.csv`, `.svg`, `.pdf`, `.png`, `.emf`, report, etc.).
    Export(&'static str),
}

impl WriteTargetKind {
    /// Canonical short label used in structured conflict details and diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ProjectArchive => "curvebook",
            Self::ProjectUnpacked => "curvebook.d",
            Self::TemplateArchive => "cbtemplate",
            Self::Export(fmt) => fmt,
        }
    }
}

/// Structured outcome of [`ExternalPathPolicy::save_project_via_policy`].
pub(crate) struct SavedProjectViaPolicy {
    pub(crate) used_unpacked: bool,
    pub(crate) archive_bytes: Vec<u8>,
    pub(crate) bytes_len: usize,
    pub(crate) saved_path: PathBuf,
    pub(crate) saved_fingerprint: Option<FileFingerprint>,
}

/// Guard inputs passed to the shared engine write choke point (`R30.1`, `CB-179`..`CB-181`).
#[derive(Debug, Clone, Default)]
pub struct WriteGuardContext<'a> {
    /// Open project's active path on disk, if any.
    pub active_project_path: Option<&'a Path>,
    /// Fingerprint recorded when `active_project_path` was opened or last saved.
    pub expected_fingerprint: Option<&'a FileFingerprint>,
    /// Whether the caller explicitly confirmed overwriting an externally modified file.
    pub allow_overwrite_conflict: bool,
}

/// Structured outcome of [`ExternalPathPolicy::open_project_via_policy`].
pub(crate) struct OpenedProjectViaPolicy {
    pub(crate) doc: ProjectDocument,
    pub(crate) warnings: Vec<String>,
    pub(crate) used_unpacked: bool,
    pub(crate) resolved_path: PathBuf,
    pub(crate) fingerprint: Option<FileFingerprint>,
}

/// Capture the on-disk [`FileFingerprint`] for a project archive or unpacked `.curvebook.d`
/// directory (tracking `manifest.json`, `document.json`, and all manifest-tracked sheet/asset
/// entries for unpacked projects, `CB-239`).
#[must_use]
pub fn capture_project_fingerprint(path: &Path, is_unpacked: bool) -> Option<FileFingerprint> {
    if is_unpacked { capture_unpacked_project_fingerprint(path).ok().flatten() } else { FileFingerprint::capture(path).ok().flatten() }
}

fn is_safe_unpacked_rel_path(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

fn capture_unpacked_project_fingerprint(dir: &Path) -> Result<Option<FileFingerprint>, PlatformError> {
    let Ok(confined) = ConfinedDir::open_ambient(dir) else {
        return Ok(None);
    };
    capture_unpacked_project_fingerprint_in(&confined)
}

pub(crate) fn capture_unpacked_project_fingerprint_in(dir: &ConfinedDir) -> Result<Option<FileFingerprint>, PlatformError> {
    let manifest_rel = Path::new("manifest.json");
    let Some(manifest_fp) = dir.capture_file_fingerprint(manifest_rel)? else {
        return Ok(None);
    };
    let mut tracked_paths: Vec<String> = vec![String::from("manifest.json"), String::from("document.json")];
    if let Ok(Some(manifest_bytes)) = dir.read_regular_file_bytes_if_exists(manifest_rel, MAX_ARCHIVE_FILE_BYTES)
        && let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(&manifest_bytes)
    {
        for sheet in &manifest.sheets {
            if let Some(ref csv_path) = sheet.csv_path
                && is_safe_unpacked_rel_path(csv_path)
            {
                tracked_paths.push(csv_path.clone());
            }
        }
        for asset in &manifest.assets {
            if is_safe_unpacked_rel_path(&asset.path) {
                tracked_paths.push(asset.path.clone());
            }
        }
    }
    tracked_paths.sort();
    tracked_paths.dedup();

    let mut hasher = curvebook_platform::sha256::Sha256::new();
    let mut total_len = 0_u64;
    for rel in &tracked_paths {
        hasher.update(rel.as_bytes());
        hasher.update(&[0u8]);
        match dir.capture_file_fingerprint(Path::new(rel))? {
            Some(fp) => {
                hasher.update(b"F");
                hasher.update(&fp.len.to_le_bytes());
                hasher.update(&fp.sha256);
                total_len = total_len.saturating_add(fp.len);
            }
            None => {
                hasher.update(b"M");
            }
        }
    }
    Ok(Some(FileFingerprint { len: total_len, modified: manifest_fp.modified, identity: manifest_fp.identity, sha256: hasher.finalize() }))
}

/// Canonical JSON parameter keys interpreted as host filesystem paths across engine commands (`AUD-13-23`).
/// Re-exported from `curvebook-platform` so the engine, CLI sandbox, and control-plane routing share one
/// list instead of drifting copies (`CB-1119`).
pub use curvebook_platform::path_guard::PATH_PARAM_KEYS;

/// Policy governing external filesystem reads, writes, and stored `ExternalDelimitedFile` links
/// on an engine [`crate::Session`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ExternalPathPolicy {
    /// No directory confinement; non-regular file checks still protect reads.
    #[default]
    Unconstrained,
    /// Confine all filesystem reads, writes, and stored external links strictly inside `WorkdirGuard`.
    Workdir(WorkdirGuard),
    /// Confine filesystem reads and writes to separate lists of canonical root directories.
    SplitRoots(SplitRootGuards),
    /// Reject every external filesystem access (reads, writes, and stored external link refreshes).
    RejectExternal,
}

impl ExternalPathPolicy {
    /// Policy imposing no directory confinement.
    #[must_use]
    pub const fn unconstrained() -> Self {
        Self::Unconstrained
    }

    /// Policy denying all external filesystem reads, writes, and external link refreshes.
    #[must_use]
    pub const fn reject_external() -> Self {
        Self::RejectExternal
    }

    /// Construct a policy confining all engine filesystem operations inside `workdir`.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::BadInput`] if `workdir` is not an accessible
    /// directory, or [`ErrorCode::IoError`] if canonicalization fails.
    pub fn workdir(workdir: &Path) -> Result<Self, EngineError> {
        Ok(Self::Workdir(WorkdirGuard::new(workdir)?))
    }

    /// Construct a policy from an already validated [`WorkdirGuard`].
    #[must_use]
    pub const fn from_guard(guard: WorkdirGuard) -> Self {
        Self::Workdir(guard)
    }

    /// Construct a policy confining reads to `read_roots` and writes to `write_roots`.
    ///
    /// # Errors
    /// Returns [`EngineError`] if any root directory is missing, inaccessible, or not a directory.
    pub fn split_roots(read_roots: &[PathBuf], write_roots: &[PathBuf]) -> Result<Self, EngineError> {
        Ok(Self::SplitRoots(SplitRootGuards::new(read_roots, write_roots)?))
    }

    /// Construct a policy from already validated [`SplitRootGuards`].
    #[must_use]
    pub const fn from_split_guards(guards: SplitRootGuards) -> Self {
        Self::SplitRoots(guards)
    }

    /// Active [`WorkdirGuard`], when this policy confines paths to a single workspace directory.
    #[must_use]
    pub const fn workdir_guard(&self) -> Option<&WorkdirGuard> {
        match self {
            Self::Workdir(guard) => Some(guard),
            Self::Unconstrained | Self::SplitRoots(_) | Self::RejectExternal => None,
        }
    }

    /// Active [`SplitRootGuards`], when this policy confines reads and writes to separate roots.
    #[must_use]
    pub const fn split_root_guards(&self) -> Option<&SplitRootGuards> {
        match self {
            Self::SplitRoots(guards) => Some(guards),
            Self::Unconstrained | Self::Workdir(_) | Self::RejectExternal => None,
        }
    }

    /// Select the [`WorkdirGuard`] governing a read of `raw_path`, or `Ok(None)` when unconstrained.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] when external reads are rejected or
    /// `raw_path` escapes all configured read roots.
    pub fn guard_for_read(&self, raw_path: &str) -> Result<Option<&WorkdirGuard>, EngineError> {
        match self {
            Self::Unconstrained => Ok(None),
            Self::RejectExternal => Err(reject_external_err(raw_path)),
            Self::Workdir(guard) => Ok(Some(guard)),
            Self::SplitRoots(roots) => roots.guard_for_read(raw_path).map(Some),
        }
    }

    /// Select the [`WorkdirGuard`] governing a write to `raw_path`, or `Ok(None)` when unconstrained.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] when external writes are rejected or
    /// `raw_path` escapes all configured write roots.
    pub fn guard_for_write(&self, raw_path: &str) -> Result<Option<&WorkdirGuard>, EngineError> {
        match self {
            Self::Unconstrained => Ok(None),
            Self::RejectExternal => Err(reject_external_err(raw_path)),
            Self::Workdir(guard) => Ok(Some(guard)),
            Self::SplitRoots(roots) => roots.guard_for_write(raw_path).map(Some),
        }
    }

    /// Resolve a read path under this policy, enforcing read-root confinement when active.
    pub fn resolve_read_path(&self, raw_path: &str, label: &str) -> Result<PathBuf, EngineError> {
        validate_raw_path(raw_path, label)?;
        match self.guard_for_read(raw_path)? {
            Some(guard) => guard.resolve(raw_path).map_err(EngineError::from),
            None => Ok(PathBuf::from(raw_path)),
        }
    }

    /// Resolve a write path under this policy, enforcing write-root confinement when active.
    pub fn resolve_write_path(&self, raw_path: &str, label: &str) -> Result<PathBuf, EngineError> {
        validate_raw_path(raw_path, label)?;
        match self.guard_for_write(raw_path)? {
            Some(guard) => guard.resolve(raw_path).map_err(EngineError::from),
            None => Ok(PathBuf::from(raw_path)),
        }
    }

    /// Return `true` when path confinement or external-access denial is enabled.
    #[must_use]
    pub const fn is_constrained(&self) -> bool {
        !matches!(self, Self::Unconstrained)
    }

    /// Resolve and sanitize a single typed filesystem path field in place.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if the path escapes confinement or
    /// external access is disabled, or [`ErrorCode::BadInput`] for invalid path values.
    pub(crate) fn enforce_path_string(&self, key: &str, raw: &mut String) -> Result<(), EngineError> {
        if !self.is_constrained() {
            return Ok(());
        }
        validate_raw_path(raw, key)?;
        match self {
            Self::Unconstrained => Ok(()),
            Self::RejectExternal => Err(reject_external_err(raw)),
            Self::Workdir(guard) => {
                let resolved = guard.resolve(raw)?;
                *raw = resolved.to_string_lossy().into_owned();
                Ok(())
            }
            Self::SplitRoots(roots) => {
                let resolved = roots.resolve_param_key(key, raw)?;
                *raw = resolved.to_string_lossy().into_owned();
                Ok(())
            }
        }
    }

    /// Resolve and sanitize any path-valued keys inside an open parameter map or nested JSON value
    /// (such as `RunAnalysisParams::extra`, `AnalysisUpdateParams::params`, or `PasteLinkParams::link_spec`).
    pub(crate) fn enforce_open_map_paths(&self, map: &mut serde_json::Map<String, Value>) -> Result<(), EngineError> {
        if !self.is_constrained() {
            return Ok(());
        }
        for (key, child) in map.iter_mut() {
            if PATH_PARAM_KEYS.contains(&key.as_str()) {
                sanitize_path_field(self, key, child)?;
            } else {
                sanitize_param_value(self, child)?;
            }
        }
        Ok(())
    }

    /// Resolve and sanitize any nested path fields inside an optional structured JSON value
    /// (e.g. `PasteLinkParams::link_spec` carrying `source.ExternalDelimitedFile.path`).
    pub(crate) fn enforce_opt_value_paths(&self, val: &mut Option<Value>) -> Result<(), EngineError> {
        if !self.is_constrained() {
            return Ok(());
        }
        if let Some(v) = val.as_mut() {
            sanitize_param_value(self, v)?;
        }
        Ok(())
    }

    /// Resolve and normalize a stored external link path string under this policy.
    ///
    /// # Errors
    /// Returns [`EngineError`] if the link path escapes confinement, is invalid, or external
    /// filesystem access is disabled.
    pub(crate) fn normalize_stored_link_source(&self, source: &mut LinkSource) -> Result<(), EngineError> {
        if let Some(path) = source.external_path_mut() {
            validate_raw_path(path, "external link")?;
            match self {
                Self::Unconstrained => {
                    let p = Path::new(path.as_str());
                    if !p.is_absolute() {
                        let abs = absolutize_unconstrained_path(path)?;
                        *path = abs.to_string_lossy().into_owned();
                    }
                }
                Self::RejectExternal => return Err(reject_external_err(path)),
                Self::Workdir(guard) => {
                    let resolved = guard.resolve(path)?;
                    *path = resolved.to_string_lossy().into_owned();
                }
                Self::SplitRoots(roots) => {
                    let resolved = roots.resolve_read(path)?;
                    *path = resolved.to_string_lossy().into_owned();
                }
            }
        }
        Ok(())
    }

    /// Read delimited text from a regular file subject to this policy, decoding UTF-8 (with or
    /// without BOM) and UTF-16 LE/BE BOMs cleanly.
    pub(crate) fn read_delimited_text_file(&self, raw_path: &str, label: &str, max_bytes: usize) -> Result<String, EngineError> {
        let bytes = self.read_binary_file(raw_path, label, max_bytes)?;
        curvebook_format::decode_delimited_text_bytes(&bytes, label).map_err(EngineError::from)
    }

    /// Read raw bytes from a regular file subject to this policy, regular-file validation, and `max_bytes` cap.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy/escape violation,
    /// [`ErrorCode::BadInput`] for empty paths, NUL bytes, or non-regular files,
    /// [`ErrorCode::ResourceLimit`] if size exceeds `max_bytes`, or [`ErrorCode::IoError`] if reading fails.
    pub fn read_binary_file(&self, raw_path: &str, label: &str, max_bytes: usize) -> Result<Vec<u8>, EngineError> {
        validate_raw_path(raw_path, label)?;
        match self.guard_for_read(raw_path)? {
            None => curvebook_platform::fs::read_regular_file_bytes(Path::new(raw_path), max_bytes)
                .map_err(|err| map_read_platform_err(err, raw_path, label)),
            Some(guard) => guard.read_regular_file_bytes(raw_path, max_bytes).map_err(|err| map_read_platform_err(err, raw_path, label)),
        }
    }

    /// Read raw bytes from a regular file if it exists, returning `Ok(None)` when the path
    /// is missing after full path-policy validation, regular-file validation, and `max_bytes` cap.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy/escape violation,
    /// [`ErrorCode::BadInput`] for empty paths, NUL bytes, or non-regular files,
    /// [`ErrorCode::ResourceLimit`] if size exceeds `max_bytes`, or [`ErrorCode::IoError`] if reading fails.
    pub fn read_binary_file_if_exists(&self, raw_path: &str, label: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, EngineError> {
        validate_raw_path(raw_path, label)?;
        match self.guard_for_read(raw_path)? {
            None => curvebook_platform::fs::read_regular_file_bytes_if_exists(Path::new(raw_path), max_bytes)
                .map_err(|err| map_read_platform_err(err, raw_path, label)),
            Some(guard) => guard.read_regular_file_bytes_if_exists(raw_path, max_bytes).map_err(|err| map_read_platform_err(err, raw_path, label)),
        }
    }

    /// Return `Ok(true)` when `raw_path` resolves to an existing directory subject to this policy.
    ///
    /// Under [`Self::Workdir`], probing runs through the anchored `cap-std` directory handle without
    /// ambient `std::fs` path lookups.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes confinement or
    /// external access is disabled, or [`ErrorCode::BadInput`] for empty or NUL-containing paths.
    pub fn is_dir(&self, raw_path: &str) -> Result<bool, EngineError> {
        validate_raw_path(raw_path, "path")?;
        Self::probe_is_dir_via_guard(self.guard_for_read(raw_path)?, raw_path)
    }

    /// Return `Ok(true)` when `raw_path` names an existing unpacked `.curvebook.d` directory
    /// (containing a `manifest.json` marker) subject to this policy.
    ///
    /// Under [`Self::Workdir`], probing runs through the anchored `cap-std` directory handle so
    /// escaping symlinks fail closed with [`ErrorCode::PathEscape`].
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes confinement or
    /// external access is disabled, or [`ErrorCode::BadInput`] for empty or NUL-containing paths.
    pub fn is_unpacked_project_dir(&self, raw_path: &str) -> Result<bool, EngineError> {
        validate_raw_path(raw_path, "path")?;
        Self::probe_unpacked_dir_via_guard(self.guard_for_read(raw_path)?, raw_path)
    }

    /// Return `Ok(true)` when `raw_path` refers to an unpacked `.curvebook.d` project (either as an
    /// existing unpacked directory or via a `.curvebook.d` suffix) while enforcing this policy.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes confinement or
    /// external access is disabled, or [`ErrorCode::BadInput`] for empty or NUL-containing paths.
    pub fn is_unpacked_project_path(&self, raw_path: &str) -> Result<bool, EngineError> {
        if self.is_unpacked_project_dir(raw_path)? {
            return Ok(true);
        }
        Ok(has_unpacked_dir_suffix(Path::new(raw_path)))
    }

    /// Refuse to overwrite an existing native `.curvebook`/`.cbtemplate` archive saved by a newer
    /// schema release (`AGENTS.md` §3.5), inspecting the target strictly through this policy.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy violations,
    /// [`ErrorCode::UnsupportedVersion`] if the existing archive has a newer schema version,
    /// [`ErrorCode::BadInput`] for invalid paths, or [`ErrorCode::IoError`] on I/O failure.
    pub fn ensure_existing_archive_not_newer(&self, raw_path: &str) -> Result<(), EngineError> {
        validate_raw_path(raw_path, "output path")?;
        match self.guard_for_write(raw_path)? {
            Some(guard) => ensure_existing_archive_not_newer_confined(guard, raw_path, &OnceCell::new()),
            None => ensure_existing_archive_not_newer(Path::new(raw_path)).map_err(EngineError::from),
        }
    }

    /// Refuse to overwrite an existing native archive or unpacked `.curvebook.d` project saved by a
    /// newer schema release (`AGENTS.md` §3.5), inspecting the target strictly through this policy.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy violations,
    /// [`ErrorCode::UnsupportedVersion`] if the existing target has a newer schema version,
    /// [`ErrorCode::BadInput`] for invalid paths, or [`ErrorCode::IoError`] on I/O failure.
    pub fn ensure_existing_native_target_not_newer(&self, raw_path: &str, is_unpacked_dir: bool) -> Result<(), EngineError> {
        if !is_unpacked_dir {
            return self.ensure_existing_archive_not_newer(raw_path);
        }
        validate_raw_path(raw_path, "output path")?;
        match self.guard_for_write(raw_path)? {
            Some(guard) => match guard.open_dir(raw_path) {
                Ok(dir) => ensure_existing_unpacked_dir_not_newer_in(&dir).map_err(EngineError::from),
                Err(err @ PlatformError::PathEscape { .. }) => Err(EngineError::from(err)),
                Err(_) => Ok(()),
            },
            None => ensure_existing_unpacked_dir_not_newer(Path::new(raw_path)).map_err(EngineError::from),
        }
    }

    /// Enforce cross-format native archive and active-project overwrite refusal (`CB-180`, `CB-308`)
    /// strictly through this path policy without ambient `std::fs` lookups under [`Self::Workdir`].
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy violations,
    /// [`ErrorCode::UnsupportedVersion`] if an existing native archive is from a newer release, or
    /// [`ErrorCode::BadInput`] if writing `kind` to `raw_path` would overwrite an active project,
    /// unpacked project directory, or mismatched native archive.
    pub fn guard_non_project_write_target(
        &self,
        raw_path: &str,
        kind: WriteTargetKind,
        active_project_path: Option<&Path>,
    ) -> Result<(), EngineError> {
        validate_raw_path(raw_path, "output path")?;
        match self.guard_for_write(raw_path)? {
            Some(guard) => {
                let rel = guard.relative_path(raw_path)?;
                let display_resolved = guard.canonical_root().join(&rel);
                guard_non_project_write_target_confined(guard, raw_path, &display_resolved, kind, active_project_path, &OnceCell::new())
            }
            None => guard_non_project_write_target(Path::new(raw_path), raw_path, kind, active_project_path, &OnceCell::new()),
        }
    }

    /// Open an unpacked `.curvebook.d` project directory strictly through this policy, returning
    /// `(document, warnings, total_bytes_read)`.
    pub(crate) fn open_unpacked_project_via_policy(&self, raw_path: &str) -> Result<(ProjectDocument, Vec<String>, usize), EngineError> {
        validate_raw_path(raw_path, "project directory")?;
        match self.guard_for_read(raw_path)? {
            Some(guard) => {
                let rel = guard.relative_path(raw_path)?;
                if let Some(meta) =
                    guard.root_dir().symlink_metadata_if_exists(&rel).map_err(|err| map_read_platform_err(err, raw_path, "project directory"))?
                    && !meta.is_dir
                    && !meta.is_symlink
                {
                    return Err(EngineError::with_code(ErrorCode::BadInput, format!("unpacked project path `{raw_path}` must be a directory"))
                        .with_details(json!({ "path": raw_path })));
                }
                let dir = guard.open_dir(raw_path).map_err(|err| map_read_platform_err(err, raw_path, "project directory"))?;
                open_project_unpacked_dir_in_with_warnings_and_bytes(&dir).map_err(EngineError::from)
            }
            None => open_project_unpacked_dir_with_warnings_and_bytes(Path::new(raw_path)).map_err(EngineError::from),
        }
    }

    /// Atomically write `bytes` to `raw_path`, creating parent directories when needed and enforcing
    /// this policy and non-project overwrite guards before touching the filesystem.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy/escape violation,
    /// [`ErrorCode::BadInput`] if `raw_path` is empty, invalid, or targets a native archive,
    /// [`ErrorCode::Conflict`] if the target is read-only, or [`ErrorCode::IoError`] on
    /// filesystem write failure.
    pub(crate) fn write_atomic_bytes(&self, raw_path: &str, bytes: &[u8]) -> Result<(), EngineError> {
        let _ = self.write_guarded_bytes(raw_path, bytes, WriteTargetKind::Export("file"), &WriteGuardContext::default())?;
        Ok(())
    }

    /// Single shared write choke point enforcing path confinement, cross-format overwrite refusal
    /// (`CB-180`), newer-schema refusal, read-only target refusal (`CB-181`), and external-modification
    /// fingerprint verification (`CB-179`).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`], [`ErrorCode::BadInput`],
    /// [`ErrorCode::UnsupportedVersion`], [`ErrorCode::Conflict`], or [`ErrorCode::IoError`].
    pub fn write_guarded_bytes(
        &self,
        raw_path: &str,
        bytes: &[u8],
        kind: WriteTargetKind,
        guard: &WriteGuardContext<'_>,
    ) -> Result<FileFingerprint, EngineError> {
        validate_raw_path(raw_path, "output path")?;
        match self.guard_for_write(raw_path)? {
            Some(workdir_guard) => {
                let rel = workdir_guard.relative_path(raw_path)?;
                let display_resolved = workdir_guard.canonical_root().join(&rel);
                let existing = ExistingArchiveBytes::new();
                if matches!(kind, WriteTargetKind::ProjectArchive | WriteTargetKind::TemplateArchive | WriteTargetKind::Export(_)) {
                    guard_non_project_write_target_confined(workdir_guard, raw_path, &display_resolved, kind, guard.active_project_path, &existing)?;
                }
                if matches!(kind, WriteTargetKind::ProjectArchive | WriteTargetKind::TemplateArchive) {
                    ensure_existing_archive_not_newer_confined(workdir_guard, raw_path, &existing)?;
                }
                let expected_fingerprint = if kind == WriteTargetKind::ProjectArchive
                    && !guard.allow_overwrite_conflict
                    && guard.active_project_path.is_some_and(|active| paths_refer_to_same_file(&display_resolved, active))
                {
                    guard.expected_fingerprint.cloned()
                } else {
                    None
                };
                let atomic_guard = AtomicWriteGuard::default().with_expected_fingerprint(expected_fingerprint).with_preserve_os_metadata(true);
                workdir_guard.write_atomic_guarded(raw_path, bytes, &atomic_guard).map_err(|err| map_write_platform_err(err, raw_path))
            }
            None => {
                let resolved = PathBuf::from(raw_path);
                let existing = ExistingArchiveBytes::new();
                if matches!(kind, WriteTargetKind::ProjectArchive | WriteTargetKind::TemplateArchive | WriteTargetKind::Export(_)) {
                    guard_non_project_write_target(&resolved, raw_path, kind, guard.active_project_path, &existing)?;
                }
                if matches!(kind, WriteTargetKind::ProjectArchive | WriteTargetKind::TemplateArchive) {
                    ensure_existing_archive_not_newer_unconstrained(&resolved, &existing)?;
                }
                let expected_fingerprint = if kind == WriteTargetKind::ProjectArchive
                    && !guard.allow_overwrite_conflict
                    && guard.active_project_path.is_some_and(|active| paths_refer_to_same_file(&resolved, active))
                {
                    guard.expected_fingerprint.cloned()
                } else {
                    None
                };
                let atomic_guard = AtomicWriteGuard::default().with_expected_fingerprint(expected_fingerprint).with_preserve_os_metadata(true);
                write_resolved_atomic_guarded(&resolved, raw_path, bytes, &atomic_guard)
            }
        }
    }

    /// Pre-flight write guard for an already-open anchored unpacked `.curvebook.d` [`ConfinedDir`].
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::UnsupportedVersion`], [`ErrorCode::Conflict`], or
    /// [`ErrorCode::IoError`].
    pub fn guard_unpacked_project_write_in(&self, dir: &ConfinedDir, display_path: &str, guard: &WriteGuardContext<'_>) -> Result<(), EngineError> {
        ensure_existing_unpacked_dir_not_newer_in(dir)?;
        for name in ["manifest.json", "document.json"] {
            if dir.is_readonly_if_exists(Path::new(name)).map_err(|err| map_write_platform_err(err, display_path))? == Some(true) {
                return Err(read_only_target_err(display_path));
            }
        }
        if !guard.allow_overwrite_conflict
            && guard.active_project_path.is_some_and(|active| paths_refer_to_same_file(dir.display_root(), active))
            && let Some(expected) = guard.expected_fingerprint
            && let Some(actual) = capture_unpacked_project_fingerprint_in(dir).map_err(|err| map_write_platform_err(err, display_path))?
            && !expected.matches_on_disk(&actual)
        {
            return Err(external_modification_err(display_path));
        }
        Ok(())
    }

    /// Pre-flight write guard for unpacked `.curvebook.d` project directories enforcing newer-schema,
    /// read-only target (`CB-181`), and external-modification fingerprint (`CB-179`) checks.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::UnsupportedVersion`], [`ErrorCode::Conflict`], or
    /// [`ErrorCode::IoError`].
    pub fn guard_unpacked_project_write(&self, resolved: &Path, display_path: &str, guard: &WriteGuardContext<'_>) -> Result<(), EngineError> {
        ensure_existing_unpacked_dir_not_newer(resolved)?;
        if let Ok(confined) = ConfinedDir::open_ambient(resolved) {
            return self.guard_unpacked_project_write_in(&confined, display_path, guard);
        }
        Ok(())
    }

    /// Open a project (`.curvebook` archive or `.curvebook.d/` unpacked directory) strictly through
    /// this path policy, returning the opened document, warnings, unpacked flag, display path, and
    /// baseline [`FileFingerprint`] derived directly from the opened snapshot (`R30.13`, `AUD-05`).
    pub(crate) fn open_project_via_policy(&self, raw_path: &str, explicit_unpacked: bool) -> Result<OpenedProjectViaPolicy, EngineError> {
        validate_raw_path(raw_path, "project")?;
        match self.guard_for_read(raw_path)? {
            Some(guard) => {
                let rel = guard.relative_path(raw_path)?;
                let display_path = guard.canonical_root().join(&rel);
                let use_unpacked = explicit_unpacked
                    || has_unpacked_dir_suffix(&display_path)
                    || guard.open_dir(raw_path).ok().is_some_and(|d| is_unpacked_project_dir_in(&d));
                if use_unpacked {
                    ensure_unpacked_target_is_dir_confined(guard, &rel, raw_path)?;
                    let dir = guard.open_dir(raw_path).map_err(|err| map_read_platform_err(err, raw_path, "project directory"))?;
                    let (doc, warnings, fingerprint) = open_project_unpacked_dir_in_with_warnings_and_fingerprint(&dir)?;
                    Ok(OpenedProjectViaPolicy { doc, warnings, used_unpacked: true, resolved_path: dir.display_root().to_path_buf(), fingerprint })
                } else {
                    let (bytes, fp) = guard
                        .read_regular_file_bytes_with_fingerprint(raw_path, MAX_ARCHIVE_FILE_BYTES)
                        .map_err(|err| map_read_platform_err(err, raw_path, "project file"))?;
                    let (doc, warnings) = open_project_bytes_with_warnings(&bytes)?;
                    Ok(OpenedProjectViaPolicy { doc, warnings, used_unpacked: false, resolved_path: display_path, fingerprint: Some(fp) })
                }
            }
            None => {
                let (resolved_path, used_unpacked) = self.resolve_project_open_target(raw_path, explicit_unpacked)?;
                let (doc, warnings, fingerprint) = if used_unpacked {
                    open_project_unpacked_dir_with_warnings_and_fingerprint(&resolved_path)?
                } else {
                    let (doc, warnings, fp) = open_project_file_with_warnings_and_fingerprint(&resolved_path)?;
                    (doc, warnings, Some(fp))
                };
                Ok(OpenedProjectViaPolicy { doc, warnings, used_unpacked, resolved_path, fingerprint })
            }
        }
    }

    /// Open a read-only donor project or template (`.curvebook`, `.cbtemplate`, or `.curvebook.d/`)
    /// strictly through this path policy with bounded archive reads (`R34.3`).
    ///
    /// Never mutates the donor file on disk.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes confinement or
    /// external reads are disabled, [`ErrorCode::NotFound`] / [`ErrorCode::IoError`] if the file is
    /// missing or unreadable, or [`ErrorCode::BadInput`] / [`ErrorCode::UnsupportedVersion`] if the
    /// archive is invalid or from a newer release.
    pub fn open_donor_document_via_policy(&self, raw_path: &str) -> Result<(ProjectDocument, Vec<String>), EngineError> {
        let (doc, _format, _fallback, _unpacked, warnings) = self.open_merge_via_policy(raw_path, false)?;
        Ok((doc, warnings))
    }

    /// Open a merge source (`.curvebook`, `.cbtemplate`, or `.curvebook.d/`) strictly through this
    /// path policy, returning `(document, source_format, fallback_label, used_unpacked, warnings)`.
    pub(crate) fn open_merge_via_policy(
        &self,
        raw_path: &str,
        explicit_unpacked: bool,
    ) -> Result<(ProjectDocument, &'static str, &'static str, bool, Vec<String>), EngineError> {
        validate_raw_path(raw_path, "project")?;
        match self.guard_for_read(raw_path)? {
            Some(guard) => {
                let rel = guard.relative_path(raw_path)?;
                let display_path = guard.canonical_root().join(&rel);
                let use_unpacked = explicit_unpacked
                    || has_unpacked_dir_suffix(&display_path)
                    || guard.open_dir(raw_path).ok().is_some_and(|d| is_unpacked_project_dir_in(&d));
                if use_unpacked {
                    ensure_unpacked_target_is_dir_confined(guard, &rel, raw_path)?;
                    let dir = guard.open_dir(raw_path).map_err(|err| map_read_platform_err(err, raw_path, "project directory"))?;
                    let (doc, warnings) = open_project_unpacked_dir_in_with_warnings(&dir)?;
                    Ok((doc, "curvebook.d", "inline.curvebook.d", true, warnings))
                } else {
                    let bytes = guard
                        .read_regular_file_bytes(raw_path, MAX_ARCHIVE_FILE_BYTES)
                        .map_err(|err| map_read_platform_err(err, raw_path, "project file"))?;
                    let (kind, raw_doc, warnings) = open_archive_bytes_with_warnings(&bytes)?;
                    match kind {
                        ArchiveKind::Project => Ok((raw_doc, "curvebook", "inline.curvebook", false, warnings)),
                        ArchiveKind::Template => {
                            let templated = strip_project_data_for_template(&raw_doc)?;
                            Ok((templated, "cbtemplate", "inline.cbtemplate", false, warnings))
                        }
                    }
                }
            }
            None => {
                let (resolved, use_unpacked) = self.resolve_project_open_target(raw_path, explicit_unpacked)?;
                if use_unpacked {
                    let (doc, warnings) = open_project_unpacked_dir_with_warnings(&resolved)?;
                    Ok((doc, "curvebook.d", "inline.curvebook.d", true, warnings))
                } else {
                    let bytes = self.read_binary_file(raw_path, "project file", MAX_ARCHIVE_FILE_BYTES)?;
                    let (kind, raw_doc, warnings) = open_archive_bytes_with_warnings(&bytes)?;
                    match kind {
                        ArchiveKind::Project => Ok((raw_doc, "curvebook", "inline.curvebook", false, warnings)),
                        ArchiveKind::Template => {
                            let templated = strip_project_data_for_template(&raw_doc)?;
                            Ok((templated, "cbtemplate", "inline.cbtemplate", false, warnings))
                        }
                    }
                }
            }
        }
    }

    /// Save `doc` (`.curvebook` archive or `.curvebook.d/` unpacked directory) strictly through
    /// this path policy, returning a typed [`SavedProjectViaPolicy`] outcome.
    ///
    /// When `pre_serialized` is `Some(bytes)`, packed saves reuse those serialized archive bytes
    /// without re-serializing and unpacked saves return them verbatim; when `None`, unpacked saves
    /// skip archive serialization and return an empty `Vec` while reporting the actual written
    /// unpacked byte total in `bytes_len`.
    pub(crate) fn save_project_via_policy(
        &self,
        doc: &ProjectDocument,
        raw_path: &str,
        explicit_unpacked: bool,
        pre_serialized: Option<Vec<u8>>,
        guard: &WriteGuardContext<'_>,
    ) -> Result<SavedProjectViaPolicy, EngineError> {
        validate_raw_path(raw_path, "output path")?;
        match self.guard_for_write(raw_path)? {
            Some(wg) => {
                let rel = wg.relative_path(raw_path)?;
                let display_path = wg.canonical_root().join(&rel);
                let use_unpacked = explicit_unpacked
                    || has_unpacked_dir_suffix(&display_path)
                    || wg.open_dir(raw_path).ok().is_some_and(|d| is_unpacked_project_dir_in(&d));
                if use_unpacked {
                    if let Some(meta) = wg.root_dir().symlink_metadata_if_exists(&rel).map_err(|err| map_write_platform_err(err, raw_path))?
                        && !meta.is_dir
                        && !meta.is_symlink
                    {
                        return Err(EngineError::with_code(ErrorCode::BadInput, format!("unpacked project path `{raw_path}` must be a directory"))
                            .with_details(json!({ "path": raw_path })));
                    }
                    let dir = wg.create_dir_all_and_open(raw_path).map_err(|err| map_write_platform_err(err, raw_path))?;
                    self.guard_unpacked_project_write_in(&dir, raw_path, guard)?;
                    let bytes_len = save_project_unpacked_dir_in(doc, &dir)?;
                    let saved_fingerprint = capture_unpacked_project_fingerprint_in(&dir).ok().flatten();
                    let archive_bytes = pre_serialized.unwrap_or_default();
                    Ok(SavedProjectViaPolicy {
                        used_unpacked: true,
                        archive_bytes,
                        bytes_len,
                        saved_path: dir.display_root().to_path_buf(),
                        saved_fingerprint,
                    })
                } else {
                    if wg.is_dir(raw_path).map_err(|err| map_write_platform_err(err, raw_path))? {
                        if let Ok(existing_dir) = wg.open_dir(raw_path)
                            && let Err(err @ FormatError::UnsupportedSchemaVersion { .. }) = ensure_existing_unpacked_dir_not_newer_in(&existing_dir)
                        {
                            return Err(EngineError::from(err));
                        }
                        return Err(EngineError::with_code(
                            ErrorCode::BadInput,
                            format!(
                                "output path `{raw_path}` is an existing directory; specify a `.curvebook` archive file, a `.curvebook.d` directory, or set `unpacked: true`"
                            ),
                        )
                        .with_details(json!({ "path": raw_path })));
                    }
                    let archive_bytes = match pre_serialized {
                        Some(bytes) => bytes,
                        None => save_project_bytes(doc)?,
                    };
                    let bytes_len = archive_bytes.len();
                    let fp = self.write_guarded_bytes(raw_path, &archive_bytes, WriteTargetKind::ProjectArchive, guard)?;
                    Ok(SavedProjectViaPolicy {
                        used_unpacked: false,
                        archive_bytes,
                        bytes_len,
                        saved_path: display_path,
                        saved_fingerprint: Some(fp),
                    })
                }
            }
            None => {
                let (resolved, use_unpacked) = self.resolve_project_save_target(raw_path, explicit_unpacked)?;
                if use_unpacked {
                    self.guard_unpacked_project_write(&resolved, raw_path, guard)?;
                    let bytes_len = save_project_unpacked_dir(doc, &resolved)?;
                    let saved_fingerprint = capture_project_fingerprint(&resolved, true);
                    let archive_bytes = pre_serialized.unwrap_or_default();
                    Ok(SavedProjectViaPolicy { used_unpacked: true, archive_bytes, bytes_len, saved_path: resolved, saved_fingerprint })
                } else {
                    let archive_bytes = match pre_serialized {
                        Some(bytes) => bytes,
                        None => save_project_bytes(doc)?,
                    };
                    let bytes_len = archive_bytes.len();
                    let fp = self.write_guarded_bytes(raw_path, &archive_bytes, WriteTargetKind::ProjectArchive, guard)?;
                    Ok(SavedProjectViaPolicy { used_unpacked: false, archive_bytes, bytes_len, saved_path: resolved, saved_fingerprint: Some(fp) })
                }
            }
        }
    }

    /// Resolve a `project.open` target path and determine whether it targets an unpacked directory.
    ///
    /// Rejects escapes, broken symlinks, and non-regular archive files before opening.
    pub(crate) fn resolve_project_open_target(&self, raw_path: &str, explicit_unpacked: bool) -> Result<(PathBuf, bool), EngineError> {
        let resolved = self.resolve_target_path(raw_path, "project")?;
        let use_unpacked = explicit_unpacked || has_unpacked_dir_suffix(&resolved) || curvebook_format::is_unpacked_project_dir(&resolved);
        if use_unpacked {
            ensure_unpacked_dir_if_present(&resolved, raw_path)?;
        } else {
            ensure_regular_file(&resolved).map_err(|err| map_read_platform_err(err, raw_path, "project file"))?;
        }
        Ok((resolved, use_unpacked))
    }

    /// Resolve a `project.save` target path and determine whether it targets an unpacked directory.
    pub(crate) fn resolve_project_save_target(&self, raw_path: &str, explicit_unpacked: bool) -> Result<(PathBuf, bool), EngineError> {
        let resolved = self.resolve_write_path(raw_path, "output path")?;
        let use_unpacked = explicit_unpacked || has_unpacked_dir_suffix(&resolved) || curvebook_format::is_unpacked_project_dir(&resolved);
        if use_unpacked {
            ensure_unpacked_dir_if_present(&resolved, raw_path)?;
        } else if resolved.is_dir() {
            if let Err(err @ curvebook_format::FormatError::UnsupportedSchemaVersion { .. }) =
                curvebook_format::ensure_existing_unpacked_dir_not_newer(&resolved)
            {
                return Err(EngineError::from(err));
            }
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!(
                    "output path `{raw_path}` is an existing directory; specify a `.curvebook` archive file, a `.curvebook.d` directory, or set `unpacked: true`"
                ),
            )
            .with_details(json!({ "path": raw_path })));
        }
        Ok((resolved, use_unpacked))
    }

    pub(crate) fn resolve_target_path(&self, raw_path: &str, label: &str) -> Result<PathBuf, EngineError> {
        self.resolve_read_path(raw_path, label)
    }
}

fn absolutize_unconstrained_path(raw_path: &str) -> Result<PathBuf, EngineError> {
    let p = Path::new(raw_path);
    if p.is_absolute() {
        return Ok(p.to_path_buf());
    }
    let cwd = std::env::current_dir()
        .map_err(|err| EngineError::with_code(ErrorCode::IoError, format!("failed resolving current working directory for `{raw_path}`: {err}")))?;
    let joined = cwd.join(p);
    if let Ok(canon) = fs::canonicalize(&joined) {
        return Ok(canon);
    }
    std::path::absolute(&joined)
        .map_err(|err| EngineError::with_code(ErrorCode::IoError, format!("failed normalizing external link path `{raw_path}`: {err}")))
}

pub(super) fn validate_raw_path(raw_path: &str, label: &str) -> Result<(), EngineError> {
    if raw_path.trim().is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("{label} path must not be empty")));
    }
    if raw_path.contains('\0') {
        return Err(
            EngineError::with_code(ErrorCode::BadInput, format!("{label} path must not contain NUL bytes")).with_details(json!({ "path": raw_path }))
        );
    }
    Ok(())
}

pub(super) fn reject_external_err(raw_path: &str) -> EngineError {
    EngineError::with_code(ErrorCode::PathEscape, format!("external filesystem path `{raw_path}` is disabled by engine path policy"))
        .with_remediation("Supply inline data/bytes or run with an unconstrained or workdir-confined filesystem session.")
        .with_details(json!({ "path": raw_path }))
}

fn ensure_unpacked_dir_if_present(resolved: &Path, raw_path: &str) -> Result<(), EngineError> {
    if let Ok(meta) = fs::metadata(resolved)
        && !meta.is_dir()
    {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("unpacked project path `{raw_path}` must be a directory"))
            .with_details(json!({ "path": raw_path })));
    }
    Ok(())
}

fn read_io_err(raw_path: &str, label: &str, detail: &str) -> EngineError {
    EngineError::with_code(ErrorCode::IoError, format!("failed reading {label} `{raw_path}`: {detail}"))
        .with_remediation("Verify the path exists and is readable.")
        .with_retryable(true)
        .with_details(json!({ "path": raw_path }))
}

fn map_read_platform_err(err: PlatformError, raw_path: &str, label: &str) -> EngineError {
    match err {
        PlatformError::Io { message, .. } => read_io_err(raw_path, label, &message),
        PlatformError::InvalidPath { reason } => {
            EngineError::with_code(ErrorCode::BadInput, format!("invalid {label} `{raw_path}`: {reason}")).with_details(json!({ "path": raw_path }))
        }
        other => EngineError::from(other),
    }
}

fn write_resolved_atomic_guarded(
    resolved: &Path,
    display_path: &str,
    bytes: &[u8],
    guard: &AtomicWriteGuard,
) -> Result<FileFingerprint, EngineError> {
    if let Some(parent) = resolved.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|err| {
            EngineError::with_code(ErrorCode::IoError, format!("failed to create output directory `{}`: {err}", parent.display()))
                .with_remediation("Check parent directory permissions and path validity.")
                .with_retryable(true)
                .with_details(json!({ "path": display_path }))
        })?;
    }
    curvebook_platform::fs::write_atomic_guarded(resolved, bytes, guard).map_err(|err| map_write_platform_err(err, display_path))
}

fn map_write_platform_err(err: PlatformError, display_path: &str) -> EngineError {
    match err {
        PlatformError::PathEscape { .. } => EngineError::from(err),
        PlatformError::ReadOnlyTarget { .. } => read_only_target_err(display_path),
        PlatformError::ModifiedExternally { .. } => external_modification_err(display_path),
        PlatformError::InvalidPath { reason } => {
            EngineError::with_code(ErrorCode::BadInput, format!("invalid output path `{display_path}`: {reason}"))
                .with_details(json!({ "path": display_path }))
        }
        other => EngineError::with_code(ErrorCode::IoError, format!("failed writing file `{display_path}`: {other}"))
            .with_remediation("Ensure the target directory is writable and has sufficient disk space.")
            .with_retryable(true)
            .with_details(json!({ "path": display_path })),
    }
}

fn read_only_target_err(display_path: &str) -> EngineError {
    EngineError::with_code(ErrorCode::Conflict, format!("target file `{display_path}` is read-only and cannot be overwritten"))
        .with_remediation("Use Save As to write to a new file, or clear the read-only attribute on the target file.")
        .with_details(json!({
            "conflict_kind": "read_only_target",
            "path": display_path,
        }))
}

fn external_modification_err(display_path: &str) -> EngineError {
    EngineError::with_code(ErrorCode::Conflict, format!("file `{display_path}` was modified externally since it was last opened or saved"))
        .with_remediation("Use Save As to save a separate copy, or retry with overwrite confirmation to replace the external changes.")
        .with_details(json!({
            "conflict_kind": "external_modification",
            "path": display_path,
        }))
}

fn cross_format_overwrite_err(display_path: &str, message: String, kind: WriteTargetKind, active: Option<&Path>) -> EngineError {
    let mut details = json!({
        "conflict_kind": "cross_format_overwrite",
        "path": display_path,
        "target_kind": kind.label(),
    });
    if let (Some(active_path), Some(obj)) = (active, details.as_object_mut()) {
        obj.insert(String::from("active_project_path"), json!(active_path.display().to_string()));
    }
    EngineError::with_code(ErrorCode::BadInput, message)
        .with_remediation("Choose a separate destination path with the matching format extension.")
        .with_details(details)
}

/// Existing archive target bytes (or the read error), loaded at most once per guarded save.
type ExistingArchiveBytes = OnceCell<Result<Option<Vec<u8>>, PlatformError>>;

fn ensure_existing_archive_not_newer_confined(guard: &WorkdirGuard, raw_path: &str, cell: &ExistingArchiveBytes) -> Result<(), EngineError> {
    let bytes = match cell.get_or_init(|| guard.read_regular_file_bytes_if_exists(raw_path, MAX_ARCHIVE_FILE_BYTES)) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(()),
        Err(err @ PlatformError::PathEscape { .. }) => return Err(EngineError::from(err.clone())),
        Err(err) => return Err(map_write_platform_err(err.clone(), raw_path)),
    };
    ensure_existing_archive_not_newer_bytes(bytes).map_err(EngineError::from)
}

fn ensure_existing_archive_not_newer_unconstrained(path: &Path, cell: &ExistingArchiveBytes) -> Result<(), FormatError> {
    match cell.get_or_init(|| curvebook_platform::fs::read_regular_file_bytes_if_exists(path, MAX_ARCHIVE_FILE_BYTES)) {
        Ok(Some(bytes)) => ensure_existing_archive_not_newer_bytes(bytes),
        Ok(None) => Ok(()),
        Err(err) => Err(FormatError::from(err.clone())),
    }
}

fn ensure_unpacked_target_is_dir_confined(guard: &WorkdirGuard, rel: &Path, raw_path: &str) -> Result<(), EngineError> {
    if let Some(meta) = guard.root_dir().symlink_metadata_if_exists(rel).map_err(|err| map_read_platform_err(err, raw_path, "project directory"))?
        && !meta.is_dir
        && !meta.is_symlink
    {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("unpacked project path `{raw_path}` must be a directory"))
            .with_details(json!({ "path": raw_path })));
    }
    Ok(())
}

fn guard_non_project_write_target_impl(
    confined: Option<(&WorkdirGuard, &str)>,
    resolved: &Path,
    display_path: &str,
    kind: WriteTargetKind,
    active_project_path: Option<&Path>,
    existing: &ExistingArchiveBytes,
) -> Result<(), EngineError> {
    let label = kind.label();
    if matches!(kind, WriteTargetKind::TemplateArchive | WriteTargetKind::Export(_)) {
        if let Some(active) = active_project_path
            && paths_refer_to_same_file(resolved, active)
        {
            return Err(cross_format_overwrite_err(
                display_path,
                format!("cannot overwrite active project file '{}' with '{label}' output", active.display()),
                kind,
                Some(active),
            ));
        }
        let is_unpacked_existing = match confined {
            Some((guard, raw_path)) => match guard.open_dir(raw_path) {
                Ok(dir) => is_unpacked_project_dir_in(&dir),
                Err(err @ PlatformError::PathEscape { .. }) => return Err(EngineError::from(err)),
                Err(_) => false,
            },
            None => is_unpacked_project_dir(resolved),
        };
        if has_unpacked_dir_suffix(resolved) || is_unpacked_existing {
            return Err(cross_format_overwrite_err(
                display_path,
                format!("cannot overwrite native project directory '{}' with '{label}' output", resolved.display()),
                kind,
                active_project_path,
            ));
        }
    }
    let ext = resolved.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let protected_ext = match kind {
        WriteTargetKind::ProjectArchive => ext.as_deref() == Some("cbtemplate"),
        WriteTargetKind::TemplateArchive => ext.as_deref() == Some("curvebook"),
        WriteTargetKind::Export(_) => matches!(ext.as_deref(), Some("curvebook" | "cbtemplate")),
        WriteTargetKind::ProjectUnpacked => false,
    };
    if protected_ext {
        return Err(cross_format_overwrite_err(
            display_path,
            format!("cannot overwrite native archive path '{}' with '{label}' output", resolved.display()),
            kind,
            active_project_path,
        ));
    }
    let existing_kind = match confined {
        Some((guard, raw_path)) => inspect_existing_native_archive_kind_confined(guard, raw_path, existing)?,
        None => inspect_existing_native_archive_kind(resolved, existing)?,
    };
    if let Some(existing_kind) = existing_kind {
        let forbidden = match kind {
            WriteTargetKind::ProjectArchive => existing_kind == ArchiveKind::Template,
            WriteTargetKind::TemplateArchive => existing_kind == ArchiveKind::Project,
            WriteTargetKind::Export(_) => true,
            WriteTargetKind::ProjectUnpacked => false,
        };
        if forbidden {
            return Err(cross_format_overwrite_err(
                display_path,
                format!("refused to overwrite existing CurveBook archive '{}' with '{label}' output", resolved.display()),
                kind,
                active_project_path,
            ));
        }
    }
    Ok(())
}

fn guard_non_project_write_target_confined(
    guard: &WorkdirGuard,
    raw_path: &str,
    display_resolved: &Path,
    kind: WriteTargetKind,
    active_project_path: Option<&Path>,
    existing: &ExistingArchiveBytes,
) -> Result<(), EngineError> {
    guard_non_project_write_target_impl(Some((guard, raw_path)), display_resolved, raw_path, kind, active_project_path, existing)
}

fn inspect_existing_native_archive_kind_confined(
    guard: &WorkdirGuard,
    raw_path: &str,
    cell: &ExistingArchiveBytes,
) -> Result<Option<ArchiveKind>, EngineError> {
    let bytes = match cell.get_or_init(|| guard.read_regular_file_bytes_if_exists(raw_path, MAX_ARCHIVE_FILE_BYTES)) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err @ PlatformError::PathEscape { .. }) => return Err(EngineError::from(err.clone())),
        Err(_) => return Ok(None),
    };
    match ensure_existing_archive_not_newer_bytes(bytes) {
        Ok(()) => {}
        Err(err @ FormatError::UnsupportedSchemaVersion { .. }) => return Err(EngineError::from(err)),
        Err(_) => return Ok(None),
    }
    let Ok(archive) = ZipArchive::from_bytes_with_limits(bytes, native_archive_zip_limits()) else {
        return Ok(None);
    };
    let Some(manifest_bytes) = archive.get("manifest.json") else {
        return Ok(None);
    };
    Ok(serde_json::from_slice::<ArchiveManifest>(manifest_bytes).ok().map(|manifest| manifest.kind))
}

fn guard_non_project_write_target(
    resolved: &Path,
    display_path: &str,
    kind: WriteTargetKind,
    active_project_path: Option<&Path>,
    existing: &ExistingArchiveBytes,
) -> Result<(), EngineError> {
    guard_non_project_write_target_impl(None, resolved, display_path, kind, active_project_path, existing)
}

fn inspect_existing_native_archive_kind(path: &Path, cell: &ExistingArchiveBytes) -> Result<Option<ArchiveKind>, EngineError> {
    match ensure_existing_archive_not_newer_unconstrained(path, cell) {
        Ok(()) => {}
        Err(err @ FormatError::UnsupportedSchemaVersion { .. }) => return Err(EngineError::from(err)),
        Err(_) => return Ok(None),
    }
    let Some(Ok(Some(bytes))) = cell.get() else {
        return Ok(None);
    };
    let Ok(archive) = ZipArchive::from_bytes_with_limits(bytes, native_archive_zip_limits()) else {
        return Ok(None);
    };
    let Some(manifest_bytes) = archive.get("manifest.json") else {
        return Ok(None);
    };
    Ok(serde_json::from_slice::<ArchiveManifest>(manifest_bytes).ok().map(|manifest| manifest.kind))
}

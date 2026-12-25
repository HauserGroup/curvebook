//! `--workdir` canonical path containment and recursive JSON command parameter sanitization.

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::PlatformError;
use crate::confined_fs::{ConfinedDir, validate_relative_subpath};
use crate::fs::{AtomicWriteGuard, FileFingerprint};

/// JSON parameter keys interpreted as filesystem paths inside engine commands.
///
/// Bare `csv` and `template` are deliberately absent: `table.importCsv` and the paste command
/// read `csv` as inline CSV text, and `table.importPlateMap` reads `template` as an inline
/// `PlateMapTemplate` JSON object or inline `.cbtemplate` JSON string. File-path parameters for
/// templates use `path`, `template_path`, or `templatePath`, while batch manifest `inputs[].csv`
/// and root `template` paths are resolved separately by batch manifest loaders.
pub const PATH_PARAM_KEYS: &[&str] = &[
    "path",
    "dir",
    "directory",
    "file",
    "file_path",
    "filePath",
    "out",
    "output",
    "output_path",
    "outputPath",
    "destination_path",
    "destinationPath",
    "unpacked_dir",
    "unpackedDir",
    "in",
    "input",
    "input_path",
    "inputPath",
    "source_path",
    "sourcePath",
    "donor_path",
    "donorPath",
    "target_path",
    "targetPath",
    "template_path",
    "templatePath",
    "project",
    "project_path",
    "projectPath",
    "csv_path",
    "csvPath",
    "ttf_font",
    "ttfFont",
    "font_path",
    "fontPath",
];

/// Canonicalized `--workdir` guard retaining an open OS directory capability handle
/// ([`ConfinedDir`]) and rejecting parent traversal (`..`), outside paths, and symlink escapes
/// (including concurrent ancestor symlink replacement races).
#[derive(Debug, Clone)]
pub struct WorkdirGuard {
    canonical_root: PathBuf,
    root_dir: Arc<ConfinedDir>,
}

impl PartialEq for WorkdirGuard {
    fn eq(&self, other: &Self) -> bool {
        self.canonical_root == other.canonical_root
    }
}

impl Eq for WorkdirGuard {}

impl WorkdirGuard {
    /// Validate, canonicalize, and open an anchored directory handle to `workdir`.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] if `workdir` is inaccessible or not a directory, or
    /// [`PlatformError::Io`] if canonicalization or opening the directory handle fails.
    pub fn new(workdir: &Path) -> Result<Self, PlatformError> {
        let root_dir = ConfinedDir::open_ambient(workdir).map_err(|err| match err {
            PlatformError::InvalidPath { reason } => {
                PlatformError::InvalidPath { reason: reason.replacen("directory `", "workdir `", 1).replacen("path `", "workdir `", 1) }
            }
            other => other,
        })?;
        let canonical_root = root_dir.display_root().to_path_buf();
        Ok(Self { canonical_root, root_dir: Arc::new(root_dir) })
    }

    /// Borrow the canonical root directory guarded by this instance.
    #[must_use]
    pub fn canonical_root(&self) -> &Path {
        &self.canonical_root
    }

    /// Borrow the anchored OS directory capability handle for [`Self::canonical_root`].
    #[must_use]
    pub fn root_dir(&self) -> &ConfinedDir {
        &self.root_dir
    }

    /// Convert `raw_path` into a normalized path relative to [`Self::canonical_root`] without
    /// relying on ambient pathname resolution for relative or canonical-prefix inputs.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] for blank or NUL-containing paths, or
    /// [`PlatformError::PathEscape`] if `raw_path` contains `..` or lies outside [`Self::canonical_root`].
    pub fn relative_path(&self, raw_path: &str) -> Result<PathBuf, PlatformError> {
        self.relative_path_inner(raw_path, false)
    }

    fn relative_path_inner(&self, raw_path: &str, allow_root: bool) -> Result<PathBuf, PlatformError> {
        validate_raw_path(raw_path)?;
        reject_unc_before_resolve(raw_path, &self.canonical_root)?;
        let candidate = Path::new(raw_path);
        reject_parent_components(candidate, raw_path, &self.canonical_root)?;
        reject_ads_before_resolve(candidate, raw_path, &self.canonical_root)?;

        if candidate.is_relative() {
            return validate_relative_subpath(candidate, &self.canonical_root, allow_root);
        }

        if let Ok(stripped) = candidate.strip_prefix(&self.canonical_root) {
            return validate_relative_subpath(stripped, &self.canonical_root, allow_root);
        }

        let resolved = resolve_preserving_nonexistent_tail(candidate, raw_path, &self.canonical_root)?;
        let Ok(stripped) = resolved.strip_prefix(&self.canonical_root) else {
            return Err(PlatformError::PathEscape { path: raw_path.to_owned(), workdir: self.canonical_root.display().to_string() });
        };
        validate_relative_subpath(stripped, &self.canonical_root, allow_root)
    }

    /// Resolve and verify that `raw_path` stays strictly inside [`Self::canonical_root`].
    ///
    /// Note: callers performing filesystem I/O should prefer the anchored methods on [`WorkdirGuard`]
    /// ([`Self::read_regular_file_bytes`], [`Self::write_atomic_guarded`], [`Self::open_dir`], etc.)
    /// rather than passing the returned [`PathBuf`] to ambient `std::fs` APIs.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] if `raw_path` is empty or contains NUL bytes, or
    /// [`PlatformError::PathEscape`] if `raw_path` traverses `..` or resolves outside the workdir.
    pub fn resolve(&self, raw_path: &str) -> Result<PathBuf, PlatformError> {
        validate_raw_path(raw_path)?;
        reject_unc_before_resolve(raw_path, &self.canonical_root)?;
        let candidate = Path::new(raw_path);
        reject_parent_components(candidate, raw_path, &self.canonical_root)?;
        reject_ads_before_resolve(candidate, raw_path, &self.canonical_root)?;

        let joined = if candidate.is_absolute() { candidate.to_path_buf() } else { self.canonical_root.join(candidate) };
        let resolved = resolve_preserving_nonexistent_tail(&joined, raw_path, &self.canonical_root)?;
        let Ok(stripped) = resolved.strip_prefix(&self.canonical_root) else {
            return Err(PlatformError::PathEscape { path: raw_path.to_owned(), workdir: self.canonical_root.display().to_string() });
        };
        reject_ads_components(stripped, raw_path)?;
        Ok(resolved)
    }

    /// Resolve `raw_path` inside [`Self::canonical_root`] and verify via the anchored root handle
    /// that it names an existing regular file.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] for blank paths, NUL bytes, or non-regular files,
    /// [`PlatformError::PathEscape`] if `raw_path` traverses or symlinks outside the workdir, or
    /// [`PlatformError::Io`] if metadata inspection fails.
    pub fn resolve_existing_file(&self, raw_path: &str) -> Result<PathBuf, PlatformError> {
        self.ensure_regular_file(raw_path)?;
        self.resolve(raw_path)
    }

    /// Verify via the anchored root handle that `raw_path` names an existing regular file strictly
    /// beneath [`Self::canonical_root`].
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn ensure_regular_file(&self, raw_path: &str) -> Result<(), PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.ensure_regular_file(&rel)
    }

    /// Return `Ok(true)` if `raw_path` resolves to an existing directory strictly beneath the
    /// anchored workdir handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] or [`PlatformError::PathEscape`].
    pub fn is_dir(&self, raw_path: &str) -> Result<bool, PlatformError> {
        let rel = self.relative_path_inner(raw_path, true)?;
        self.root_dir.is_dir(&rel)
    }

    /// Open an existing directory strictly beneath the anchored workdir handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`], [`PlatformError::PathEscape`], or [`PlatformError::Io`].
    pub fn open_dir(&self, raw_path: &str) -> Result<ConfinedDir, PlatformError> {
        let rel = self.relative_path_inner(raw_path, true)?;
        self.root_dir.open_dir(&rel)
    }

    /// Create missing directory components if needed and open `raw_path` strictly beneath the
    /// anchored workdir handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`], [`PlatformError::PathEscape`], or [`PlatformError::Io`].
    pub fn create_dir_all_and_open(&self, raw_path: &str) -> Result<ConfinedDir, PlatformError> {
        let rel = self.relative_path_inner(raw_path, true)?;
        self.root_dir.create_dir_all_and_open(&rel)
    }

    /// Read all bytes from an existing regular file strictly beneath the anchored workdir handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes(&self, raw_path: &str, max_bytes: usize) -> Result<Vec<u8>, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.read_regular_file_bytes(&rel, max_bytes)
    }

    /// Read all bytes from an existing regular file strictly beneath the anchored workdir handle
    /// and derive a [`FileFingerprint`] from the exact opened descriptor metadata and bytes read
    /// in a single pass (`R30.13`, `AUD-05`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes_with_fingerprint(&self, raw_path: &str, max_bytes: usize) -> Result<(Vec<u8>, FileFingerprint), PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.read_regular_file_bytes_with_fingerprint(&rel, max_bytes)
    }

    /// Read all bytes from a regular file strictly beneath the anchored workdir handle if it exists.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes_if_exists(&self, raw_path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.read_regular_file_bytes_if_exists(&rel, max_bytes)
    }

    /// Read all bytes from a regular file strictly beneath the anchored workdir handle if it
    /// exists, deriving a [`FileFingerprint`] from the exact opened descriptor metadata and bytes
    /// read in a single pass (`R30.13`, `AUD-05`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes_with_fingerprint_if_exists(
        &self,
        raw_path: &str,
        max_bytes: usize,
    ) -> Result<Option<(Vec<u8>, FileFingerprint)>, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.read_regular_file_bytes_with_fingerprint_if_exists(&rel, max_bytes)
    }

    /// Read valid UTF-8 text from an existing regular file strictly beneath the anchored workdir handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_utf8(&self, raw_path: &str, max_bytes: usize) -> Result<String, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.read_regular_file_utf8(&rel, max_bytes)
    }

    /// Capture a [`FileFingerprint`] strictly beneath the anchored workdir handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn capture_file_fingerprint(&self, raw_path: &str) -> Result<Option<FileFingerprint>, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.capture_file_fingerprint(&rel)
    }

    /// Atomically write `bytes` to `raw_path` strictly beneath the anchored workdir handle,
    /// creating missing parent directories relative to the root handle and enforcing `guard`.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded(&self, raw_path: &str, bytes: &[u8], guard: &AtomicWriteGuard) -> Result<FileFingerprint, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.write_atomic_guarded(&rel, bytes, guard)
    }

    /// Atomically write `bytes` to `raw_path` strictly beneath the anchored workdir handle,
    /// returning both the post-write [`FileFingerprint`] and any post-rename durability warning
    /// (`CB-1661`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded_outcome(
        &self,
        raw_path: &str,
        bytes: &[u8],
        guard: &AtomicWriteGuard,
    ) -> Result<crate::fs::AtomicWriteOutcome, PlatformError> {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.write_atomic_guarded_outcome(&rel, bytes, guard)
    }

    /// Atomically write `bytes` to `raw_path` strictly beneath the anchored workdir handle,
    /// invoking `before_rename` after staging and before the anchored rename.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded_with_hook<F>(
        &self,
        raw_path: &str,
        bytes: &[u8],
        guard: &AtomicWriteGuard,
        before_rename: F,
    ) -> Result<FileFingerprint, PlatformError>
    where
        F: FnOnce(&Path) -> Result<(), std::io::Error>,
    {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.write_atomic_guarded_with_hook(&rel, bytes, guard, before_rename)
    }

    /// Atomically write `bytes` to `raw_path` strictly beneath the anchored workdir handle,
    /// invoking `before_rename` and returning [`crate::fs::AtomicWriteOutcome`] (`CB-1661`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded_with_hook_outcome<F>(
        &self,
        raw_path: &str,
        bytes: &[u8],
        guard: &AtomicWriteGuard,
        before_rename: F,
    ) -> Result<crate::fs::AtomicWriteOutcome, PlatformError>
    where
        F: FnOnce(&Path) -> Result<(), std::io::Error>,
    {
        let rel = self.relative_path(raw_path)?;
        self.root_dir.write_atomic_guarded_with_hook_outcome(&rel, bytes, guard, before_rename)
    }
}

/// Verify via non-blocking metadata inspection that `path` points to an existing regular file.
///
/// Follows symlinks at OS metadata level without opening FIFOs or special device files.
///
/// # Errors
/// Returns [`PlatformError::Io`] if `path` cannot be inspected, or [`PlatformError::InvalidPath`]
/// if `path` refers to a directory, FIFO, socket, or device node rather than a regular file.
pub fn ensure_regular_file(path: &Path) -> Result<(), PlatformError> {
    let meta =
        fs::metadata(path).map_err(|err| PlatformError::Io { context: format!("inspect file `{}`", path.display()), message: err.to_string() })?;
    if !meta.is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", path.display()) });
    }
    Ok(())
}

/// Strategy for resolving file paths in headless scripts, manifests, and guarded host adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathResolver {
    /// Strict containment inside `--workdir`.
    Sandboxed(WorkdirGuard),
    /// Unsandboxed resolution relative to `base_dir` (when `--workdir` is omitted).
    Unconstrained { base_dir: PathBuf },
}

impl PathResolver {
    /// Resolve a filesystem path string according to the active containment policy.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] or [`PlatformError::PathEscape`] on invalid or
    /// escaping paths.
    pub fn resolve(&self, raw_path: &str) -> Result<PathBuf, PlatformError> {
        match self {
            Self::Sandboxed(guard) => guard.resolve(raw_path),
            Self::Unconstrained { base_dir } => {
                validate_raw_path(raw_path)?;
                let path = Path::new(raw_path);
                let joined = if path.is_absolute() { path.to_path_buf() } else { base_dir.join(path) };
                Ok(joined.components().collect())
            }
        }
    }

    /// Read all bytes from a regular file according to the active containment policy.
    ///
    /// When [`Self::Sandboxed`], reads strictly through the anchored [`WorkdirGuard`] directory
    /// handle without ambient pathname re-resolution.
    ///
    /// # Errors
    /// Returns [`PlatformError`] on path-policy violations, non-regular files, size caps, or I/O errors.
    pub fn read_regular_file_bytes(&self, raw_path: &str, max_bytes: usize) -> Result<Vec<u8>, PlatformError> {
        match self {
            Self::Sandboxed(guard) => guard.read_regular_file_bytes(raw_path, max_bytes),
            Self::Unconstrained { .. } => {
                let resolved = self.resolve(raw_path)?;
                crate::fs::read_regular_file_bytes(&resolved, max_bytes)
            }
        }
    }

    /// Recursively inspect and rewrite any filesystem-path fields in a JSON command parameter tree.
    ///
    /// # Errors
    /// Returns [`PlatformError`] if a path field has a non-string non-null value or violates
    /// containment rules.
    pub fn sanitize_params(&self, params: &mut Value) -> Result<(), PlatformError> {
        match params {
            Value::Object(map) => {
                for (key, val) in map.iter_mut() {
                    if is_path_key(key) {
                        sanitize_path_value(self, key, val)?;
                    } else {
                        self.sanitize_params(val)?;
                    }
                }
                Ok(())
            }
            Value::Array(items) => {
                for item in items {
                    self.sanitize_params(item)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Recursively inspect a JSON command parameter tree and reject any non-null filesystem-path field
/// matching [`PATH_PARAM_KEYS`] for `RejectExternal` policy enforcement.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] for blank, NUL-containing, or non-string non-null path
/// parameter values, or [`PlatformError::PathEscape`] if any path parameter is supplied.
pub fn reject_external_path_params(params: &Value) -> Result<(), PlatformError> {
    match params {
        Value::Object(map) => {
            for (key, val) in map {
                if is_path_key(key) {
                    match val {
                        Value::Null => {}
                        Value::String(raw) => {
                            validate_raw_path(raw)?;
                            return Err(PlatformError::PathEscape { path: raw.clone(), workdir: String::from("<reject-external>") });
                        }
                        _ => {
                            return Err(PlatformError::InvalidPath { reason: format!("parameter `{key}` must be a string path") });
                        }
                    }
                } else {
                    reject_external_path_params(val)?;
                }
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                reject_external_path_params(item)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_raw_path(raw_path: &str) -> Result<(), PlatformError> {
    if raw_path.trim().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("empty path is not permitted") });
    }
    if raw_path.contains('\0') {
        return Err(PlatformError::InvalidPath { reason: String::from("path must not contain NUL bytes") });
    }
    Ok(())
}

fn is_path_key(key: &str) -> bool {
    PATH_PARAM_KEYS.contains(&key)
}

fn sanitize_path_value(resolver: &PathResolver, key: &str, val: &mut Value) -> Result<(), PlatformError> {
    match val {
        Value::String(raw) => {
            let resolved = resolver.resolve(raw)?;
            *raw = resolved.to_string_lossy().into_owned();
            Ok(())
        }
        Value::Null => Ok(()),
        _ => Err(PlatformError::InvalidPath { reason: format!("parameter `{key}` must be a string path") }),
    }
}

/// Returns `true` when `path` is syntactically a Windows UNC / network-share path
/// (`\\server\share`, `//server/share`, `\\?\UNC\...`, `\\.\UNC\...`, or mixed slashes).
///
/// Evaluated purely by syntax so it can be unit-tested on every platform without OS I/O.
fn is_windows_unc_path(path: &str) -> bool {
    let normalized = path.replace('/', "\\");
    let upper = normalized.to_ascii_uppercase();
    upper.starts_with(r"\\?\UNC\")
        || upper.starts_with(r"\\.\UNC\")
        || (normalized.starts_with(r"\\") && !normalized.starts_with(r"\\?\") && !normalized.starts_with(r"\\.\"))
}

/// Reject Windows UNC / network-share paths syntactically before `fs::symlink_metadata` or
/// `fs::canonicalize` can trigger outbound SMB/WebDAV egress (unless `canonical_root` itself is a
/// UNC path).
fn reject_unc_before_resolve(raw: &str, canonical_root: &Path) -> Result<(), PlatformError> {
    if is_windows_unc_path(raw) && !is_windows_unc_path(&canonical_root.to_string_lossy()) {
        return Err(PlatformError::PathEscape { path: raw.to_owned(), workdir: canonical_root.display().to_string() });
    }
    Ok(())
}

fn reject_parent_components(path: &Path, raw: &str, canonical_root: &Path) -> Result<(), PlatformError> {
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(PlatformError::PathEscape { path: raw.to_owned(), workdir: canonical_root.display().to_string() });
        }
    }
    Ok(())
}

fn reject_ads_before_resolve(candidate: &Path, raw: &str, canonical_root: &Path) -> Result<(), PlatformError> {
    if cfg!(windows) || candidate.is_relative() {
        return reject_ads_components(candidate, raw);
    }
    if let Ok(stripped) = candidate.strip_prefix(canonical_root) {
        return reject_ads_components(stripped, raw);
    }
    Ok(())
}

/// Reject `:` in any non-prefix path component (`Component::Normal`) to block Windows NTFS
/// alternate data stream (ADS) paths such as `file.csv:hidden` or `dir:ads/out.svg` while keeping
/// valid Windows drive prefixes (`Component::Prefix`, e.g. `C:\`) intact.
fn reject_ads_components(path: &Path, raw: &str) -> Result<(), PlatformError> {
    for comp in path.components() {
        if let Component::Normal(seg) = comp
            && seg.to_string_lossy().contains(':')
        {
            return Err(PlatformError::InvalidPath {
                reason: format!("path `{raw}` must not contain `:` (NTFS alternate data streams are not permitted)"),
            });
        }
    }
    Ok(())
}

/// Canonicalize the deepest existing ancestor of `joined` (rejecting broken symlink escapes too),
/// then append the normalized non-existing suffix.
fn resolve_preserving_nonexistent_tail(joined: &Path, raw: &str, canonical_root: &Path) -> Result<PathBuf, PlatformError> {
    let mut existing: PathBuf = joined.components().collect();
    let mut tail_parts: Vec<OsString> = Vec::new();
    let workdir_str = || canonical_root.display().to_string();

    loop {
        match fs::symlink_metadata(&existing) {
            Ok(meta) => {
                if meta.file_type().is_symlink() && fs::canonicalize(&existing).is_err() {
                    return Err(PlatformError::PathEscape { path: raw.to_owned(), workdir: workdir_str() });
                }
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = existing.file_name().map(std::ffi::OsStr::to_os_string) else {
                    break;
                };
                let Some(parent) = existing.parent().map(Path::to_path_buf) else {
                    break;
                };
                tail_parts.push(name);
                existing = parent;
            }
            Err(_) => {
                return Err(PlatformError::PathEscape { path: raw.to_owned(), workdir: workdir_str() });
            }
        }
    }

    let mut base = fs::canonicalize(&existing).map_err(|_| PlatformError::PathEscape { path: raw.to_owned(), workdir: workdir_str() })?;
    for part in tail_parts.into_iter().rev() {
        base.push(part);
    }
    Ok(base)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use serde_json::json;

    use super::{PATH_PARAM_KEYS, PathResolver, WorkdirGuard, ensure_regular_file};
    use crate::PlatformError;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("curvebook-platform-guard-{label}-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sandbox_rewrites_path_keys_and_preserves_inline_csv_text() {
        let dir = temp_dir("csv");
        let guard = WorkdirGuard::new(&dir).unwrap();
        let resolver = PathResolver::Sandboxed(guard);

        let inline = "x,y\n1,2\n../3,4\n";
        let mut params = json!({ "csv": inline, "path": "nested/out.csv", "template": null });
        resolver.sanitize_params(&mut params).unwrap();

        assert_eq!(params["csv"], json!(inline));
        let canonical = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(params["path"], json!(canonical.join("nested").join("out.csv").to_string_lossy()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_inline_plate_template_payloads_while_guarding_template_paths() {
        let dir = temp_dir("template-param");
        let guard = WorkdirGuard::new(&dir).unwrap();
        let canonical = std::fs::canonicalize(&dir).unwrap();

        let tpl_obj = json!({ "name": "96-well ../layout", "geometry": "96", "wells": [] });
        let tpl_str = r#"{"format":"curvebook-archive","kind":"template","path":"../ignored"}"#;

        for resolver in [PathResolver::Unconstrained { base_dir: dir.clone() }, PathResolver::Sandboxed(guard)] {
            let mut obj_params = json!({
                "template": tpl_obj.clone(),
                "template_path": "templates/plate.cbtemplate",
            });
            resolver.sanitize_params(&mut obj_params).unwrap();
            assert_eq!(obj_params["template"], tpl_obj);
            match &resolver {
                PathResolver::Unconstrained { .. } => {
                    assert_eq!(obj_params["template_path"], json!(dir.join("templates").join("plate.cbtemplate").to_string_lossy()));
                }
                PathResolver::Sandboxed(_) => {
                    assert_eq!(obj_params["template_path"], json!(canonical.join("templates").join("plate.cbtemplate").to_string_lossy()));
                }
            }

            let mut str_params = json!({ "template": tpl_str });
            resolver.sanitize_params(&mut str_params).unwrap();
            assert_eq!(str_params["template"], json!(tpl_str));
        }

        let escape_guard = WorkdirGuard::new(&dir).unwrap();
        let escape_resolver = PathResolver::Sandboxed(escape_guard);
        let mut escape_params = json!({ "template": tpl_obj, "templatePath": "../outside.cbtemplate" });
        assert!(matches!(escape_resolver.sanitize_params(&mut escape_params), Err(PlatformError::PathEscape { .. })));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_empty_parent_traversal_and_outside_paths() {
        let dir = temp_dir("escape");
        let outside = temp_dir("outside");
        let guard = WorkdirGuard::new(&dir).unwrap();

        assert!(matches!(guard.resolve(""), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(guard.resolve("   "), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(guard.resolve("../secret.txt"), Err(PlatformError::PathEscape { .. })));
        assert!(matches!(guard.resolve("sub/../../secret.txt"), Err(PlatformError::PathEscape { .. })));

        let outside_file = outside.join("escape.txt").to_string_lossy().into_owned();
        assert!(matches!(guard.resolve(&outside_file), Err(PlatformError::PathEscape { .. })));

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_and_dangling_symlink_escapes_even_with_nonexistent_tails() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("symlink-wd");
        let outside = temp_dir("symlink-outside");
        let guard = WorkdirGuard::new(&dir).unwrap();

        let dir_link = dir.join("out_link");
        symlink(&outside, &dir_link).unwrap();
        assert!(matches!(guard.resolve("out_link"), Err(PlatformError::PathEscape { .. })));
        assert!(matches!(guard.resolve("out_link/nested/new_file.txt"), Err(PlatformError::PathEscape { .. })));

        let dangling_link = dir.join("dangling_link");
        symlink(outside.join("does_not_exist"), &dangling_link).unwrap();
        assert!(matches!(guard.resolve("dangling_link"), Err(PlatformError::PathEscape { .. })));
        assert!(matches!(guard.resolve("dangling_link/child.txt"), Err(PlatformError::PathEscape { .. })));

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn resolve_existing_file_allows_regular_files_and_rejects_directories_and_non_regular_targets() {
        let dir = temp_dir("regular-file");
        let outside = temp_dir("regular-outside");
        let guard = WorkdirGuard::new(&dir).unwrap();

        let good_file = dir.join("inside.csv");
        std::fs::write(&good_file, "a,b\n1,2\n").unwrap();
        let resolved = guard.resolve_existing_file("inside.csv").unwrap();
        assert_eq!(resolved, std::fs::canonicalize(&good_file).unwrap());

        let subdir = dir.join("subdir");
        std::fs::create_dir_all(&subdir).unwrap();
        assert!(matches!(guard.resolve_existing_file("subdir"), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(guard.resolve_existing_file("missing.csv"), Err(PlatformError::Io { .. })));

        let outside_file = outside.join("secret.csv");
        std::fs::write(&outside_file, "secret").unwrap();
        assert!(matches!(guard.resolve_existing_file(&outside_file.to_string_lossy()), Err(PlatformError::PathEscape { .. })));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_to_outside = dir.join("escape.csv");
            symlink(&outside_file, &link_to_outside).unwrap();
            assert!(matches!(guard.resolve_existing_file("escape.csv"), Err(PlatformError::PathEscape { .. })));

            let dev_null = std::path::Path::new("/dev/null");
            if dev_null.exists() {
                assert!(matches!(ensure_regular_file(dev_null), Err(PlatformError::InvalidPath { .. })));
                let link_to_dev_null = dir.join("devnull_link");
                symlink(dev_null, &link_to_dev_null).unwrap();
                assert!(matches!(guard.resolve_existing_file("devnull_link"), Err(PlatformError::PathEscape { .. })));
            }

            let fifo = dir.join("pipe.csv");
            if let Ok(status) = std::process::Command::new("mkfifo").arg(&fifo).status()
                && status.success()
            {
                assert!(matches!(guard.resolve_existing_file("pipe.csv"), Err(PlatformError::InvalidPath { .. })));
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn aud_13_23_canonical_path_keys_cover_and_enforce_all_directory_and_output_aliases() {
        let required_keys = ["dir", "directory", "destination_path", "destinationPath", "unpacked_dir", "unpackedDir", "output_path", "outputPath"];
        for key in required_keys {
            assert!(PATH_PARAM_KEYS.contains(&key), "missing canonical path key `{key}` in PATH_PARAM_KEYS");
        }

        let dir = temp_dir("aud13-23-keys");
        let outside = temp_dir("aud13-23-outside");
        let canonical = std::fs::canonicalize(&dir).unwrap();
        let guard = WorkdirGuard::new(&dir).unwrap();
        let sandbox = PathResolver::Sandboxed(guard);
        let unconstrained = PathResolver::Unconstrained { base_dir: dir.clone() };

        for key in required_keys {
            // Sandboxed resolver rewrites in-workdir relative paths (including nested objects/arrays).
            let mut ok_params = json!({
                key: "nested/target",
                "nested": [{ key: "sub/item" }],
                "csv": "x,y\n../1,2\n",
            });
            sandbox.sanitize_params(&mut ok_params).unwrap();
            assert_eq!(ok_params[key], json!(canonical.join("nested").join("target").to_string_lossy()));
            assert_eq!(ok_params["nested"][0][key], json!(canonical.join("sub").join("item").to_string_lossy()));
            assert_eq!(ok_params["csv"], json!("x,y\n../1,2\n"));

            // Sandboxed resolver rejects traversal and outside absolute paths.
            let mut traversal = json!({ key: "../escape" });
            assert!(
                matches!(sandbox.sanitize_params(&mut traversal), Err(PlatformError::PathEscape { .. })),
                "key `{key}` failed to block parent traversal"
            );
            let mut abs_outside = json!({ "nested": { key: outside.join("leak").to_string_lossy() } });
            assert!(
                matches!(sandbox.sanitize_params(&mut abs_outside), Err(PlatformError::PathEscape { .. })),
                "nested key `{key}` failed to block outside absolute path"
            );

            // Non-string non-null values are rejected cleanly.
            let mut bad_type = json!({ key: 42 });
            assert!(
                matches!(sandbox.sanitize_params(&mut bad_type), Err(PlatformError::InvalidPath { .. })),
                "key `{key}` failed to reject non-string path value"
            );

            // Null optional values pass through cleanly.
            let mut null_val = json!({ key: null });
            sandbox.sanitize_params(&mut null_val).unwrap();
            assert_eq!(null_val[key], json!(null));

            // Unconstrained resolver resolves relative paths against base_dir.
            let mut rel_unconstrained = json!({ key: "exports/out" });
            unconstrained.sanitize_params(&mut rel_unconstrained).unwrap();
            assert_eq!(rel_unconstrained[key], json!(dir.join("exports").join("out").to_string_lossy()));
        }

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn reject_external_path_params_covers_all_path_keys_and_malformed_values() {
        for key in ["dir", "directory", "destination_path", "destinationPath", "unpacked_dir", "unpackedDir", "output_path", "outputPath"] {
            assert!(PATH_PARAM_KEYS.contains(&key), "missing key `{key}` in PATH_PARAM_KEYS");

            let valid = json!({ "nested": [{ key: "sub/out.csv" }] });
            assert!(matches!(super::reject_external_path_params(&valid), Err(PlatformError::PathEscape { .. })), "RejectExternal must block `{key}`");

            let empty = json!({ key: "   " });
            assert!(
                matches!(super::reject_external_path_params(&empty), Err(PlatformError::InvalidPath { .. })),
                "RejectExternal must reject empty `{key}`"
            );

            let non_str = json!({ key: 123 });
            assert!(
                matches!(super::reject_external_path_params(&non_str), Err(PlatformError::InvalidPath { .. })),
                "RejectExternal must reject non-string `{key}`"
            );

            let null_val = json!({ key: null });
            assert!(super::reject_external_path_params(&null_val).is_ok(), "null `{key}` must pass");
        }
    }

    #[test]
    fn confined_paths_reject_ntfs_alternate_data_stream_colons() {
        let dir = temp_dir("ntfs-ads");
        let guard = WorkdirGuard::new(&dir).unwrap();
        let canonical = guard.canonical_root().to_path_buf();

        for bad in ["data.csv:hidden", "sub:ads/out.svg", "project.curvebook:Zone.Identifier"] {
            assert!(
                matches!(guard.resolve(bad), Err(PlatformError::InvalidPath { ref reason }) if reason.contains("alternate data stream")),
                "WorkdirGuard::resolve must reject ADS `{bad}`"
            );
            assert!(
                matches!(guard.relative_path(bad), Err(PlatformError::InvalidPath { ref reason }) if reason.contains("alternate data stream")),
                "WorkdirGuard::relative_path must reject ADS `{bad}`"
            );
            let abs_ads = canonical.join(bad);
            let abs_str = abs_ads.to_string_lossy();
            assert!(
                matches!(guard.resolve(&abs_str), Err(PlatformError::InvalidPath { ref reason }) if reason.contains("alternate data stream")),
                "WorkdirGuard::resolve must reject absolute ADS `{abs_str}`"
            );
            assert!(
                matches!(
                    guard.root_dir().write_atomic_guarded(std::path::Path::new(bad), b"x", &crate::AtomicWriteGuard::default()),
                    Err(PlatformError::InvalidPath { ref reason }) if reason.contains("alternate data stream")
                ),
                "ConfinedDir::write_atomic_guarded must reject ADS `{bad}`"
            );
        }

        // Normal relative path without `:` remains permitted.
        assert!(guard.resolve("nested/normal_file.csv").is_ok());
        assert!(guard.relative_path("nested/normal_file.csv").is_ok());

        // On Unix, a colon in an ancestor above canonical_root must not trigger false ADS rejection.
        #[cfg(unix)]
        {
            let colon_parent = temp_dir("colon:parent");
            let nested_workdir = colon_parent.join("workdir");
            assert!(std::fs::create_dir_all(&nested_workdir).is_ok());
            let nested_guard = WorkdirGuard::new(&nested_workdir).unwrap();
            let abs_ok = nested_guard.canonical_root().join("nested/normal_file.csv");
            let abs_ok_str = abs_ok.to_string_lossy();
            assert!(nested_guard.resolve(&abs_ok_str).is_ok());
            assert!(nested_guard.relative_path(&abs_ok_str).is_ok());
            assert!(matches!(
                nested_guard.resolve(&nested_guard.canonical_root().join("sub:ads/file.csv").to_string_lossy()),
                Err(PlatformError::InvalidPath { ref reason }) if reason.contains("alternate data stream")
            ));
            let _ = std::fs::remove_dir_all(&colon_parent);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_windows_unc_network_paths_before_metadata_unless_root_is_unc() {
        let dir = temp_dir("unc-guard");
        let guard = WorkdirGuard::new(&dir).unwrap();

        let unc_samples = [
            r"\\evil.example\share\data.csv",
            "//evil.example/share/data.csv",
            r"\/evil.example/share\data.csv",
            r"\\?\UNC\evil.example\share\data.csv",
            r"\\?\unc\evil.example\share\data.csv",
            "//?/UNC/evil.example/share/data.csv",
            r"\\.\UNC\evil.example\share\data.csv",
            r"\\.\unc\evil.example\share\data.csv",
        ];

        for unc in unc_samples {
            assert!(super::is_windows_unc_path(unc), "expected `{unc}` to be classified as UNC");
            assert!(
                matches!(guard.resolve(unc), Err(PlatformError::PathEscape { .. })),
                "WorkdirGuard::resolve must reject UNC path `{unc}` before metadata lookup"
            );
            assert!(
                matches!(guard.relative_path(unc), Err(PlatformError::PathEscape { .. })),
                "WorkdirGuard::relative_path must reject UNC path `{unc}` before metadata lookup"
            );
        }

        // Non-UNC extended-length local paths and ordinary paths must not be misclassified as UNC.
        for non_unc in [r"\\?\C:\lab\data.csv", r"\\.\C:\lab\data.csv", "/tmp/lab/data.csv", "nested/data.csv"] {
            assert!(!super::is_windows_unc_path(non_unc), "must not classify `{non_unc}` as UNC");
        }

        // When canonical_root itself is a UNC root, UNC candidates are allowed past the syntactic pre-check.
        let unc_root = std::path::Path::new(r"\\fileserver\lab\workdir");
        let verbatim_unc_root = std::path::Path::new(r"\\?\UNC\fileserver\lab\workdir");
        assert!(super::reject_unc_before_resolve(r"\\fileserver\lab\workdir\data.csv", unc_root).is_ok());
        assert!(super::reject_unc_before_resolve(r"\\?\UNC\fileserver\lab\workdir\data.csv", verbatim_unc_root).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

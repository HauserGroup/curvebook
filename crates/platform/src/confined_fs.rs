//! Capability-anchored directory handle (`ConfinedDir`) enforcing OS-level beneath checks
//! (`openat2` with `RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS` on Linux, `openat` + `O_NOFOLLOW`
//! traversal on macOS/BSD, and handle-relative no-reparse APIs on Windows) for all reads,
//! directory creation, sibling staging, atomic renames, and directory syncs.

use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io::{ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use cap_std::ambient_authority;
use cap_std::fs::{Dir as CapDir, Metadata as CapMetadata, OpenOptions as CapOpenOptions, Permissions as CapPermissions};
#[cfg(unix)]
use cap_std::fs::{MetadataExt as CapMetadataExt, OpenOptionsExt as CapOpenOptionsExt};

use crate::PlatformError;
use crate::fs::{
    AtomicWriteGuard, DEFAULT_STALE_TEMP_MAX_AGE, FileFingerprint, FileIdentity, MAX_AUTO_SWEEP_DIR_ENTRIES, acquire_path_write_lock,
    check_dir_sync_result, create_unique_sibling_temp_with, fingerprint_open_file, is_pid_alive, keep_permissions_result, read_bounded_to_end,
    retry_windows_sharing, sanitize_sibling_stem, sanitize_temp_tag, should_remove_stale_temp, should_run_auto_sweep, stale_temp_candidate_pid,
    sync_file_best_effort, validate_regular_file_meta,
};
#[cfg(unix)]
use crate::fs::{unix_o_nofollow, unix_o_nonblock};
use crate::sha256::sha256_bytes;

/// Opaque file permissions captured from a [`ConfinedDir`] entry so callers outside
/// `curvebook-platform` can preserve permissions across staged writes without depending on `cap-std`.
#[derive(Debug, Clone)]
pub struct ConfinedPermissions(CapPermissions);

impl ConfinedPermissions {
    /// Return `true` if the permissions mark the file as read-only.
    #[must_use]
    pub fn readonly(&self) -> bool {
        self.0.readonly()
    }
}

/// Summary of `symlink_metadata` for an entry inspected strictly beneath a [`ConfinedDir`].
#[derive(Debug, Clone)]
pub struct ConfinedEntryMeta {
    /// Whether the entry itself is a regular file (false for symlinks and directories).
    pub is_file: bool,
    /// Whether the entry itself is a directory (false for symlinks and regular files).
    pub is_dir: bool,
    /// Whether the entry itself is a symbolic link / reparse point.
    pub is_symlink: bool,
    /// File length in bytes.
    pub len: u64,
    /// Permissions snapshot for preservation across staged writes.
    pub permissions: ConfinedPermissions,
    /// Platform file identity (`dev`/`ino` on Unix) when reported.
    pub identity: Option<FileIdentity>,
}

/// An open, OS-anchored directory capability handle.
///
/// Every path operation on [`ConfinedDir`] executes relative to the retained OS directory handle
/// (`dirfd` on Unix, directory `HANDLE` on Windows) with beneath/no-reparse enforcement, preventing
/// concurrent ancestor symlink replacement races (TOCTOU).
#[derive(Debug)]
pub struct ConfinedDir {
    dir: CapDir,
    display_root: PathBuf,
}

impl ConfinedDir {
    /// Open an existing directory at `path` as an anchored [`ConfinedDir`].
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] if `path` is inaccessible or not a directory, or
    /// [`PlatformError::Io`] if opening or canonicalization fails.
    pub fn open_ambient(path: &Path) -> Result<Self, PlatformError> {
        let meta = std::fs::metadata(path)
            .map_err(|err| PlatformError::InvalidPath { reason: format!("directory `{}` is inaccessible: {err}", path.display()) })?;
        if !meta.is_dir() {
            return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a directory", path.display()) });
        }
        let canonical_root = std::fs::canonicalize(path)
            .map_err(|err| PlatformError::Io { context: format!("canonicalize directory `{}`", path.display()), message: err.to_string() })?;
        let dir = CapDir::open_ambient_dir(&canonical_root, ambient_authority())
            .map_err(|err| PlatformError::Io { context: format!("open directory `{}`", canonical_root.display()), message: err.to_string() })?;
        Ok(Self { dir, display_root: canonical_root })
    }

    /// Create `path` (and any missing parents) if absent, then open it as an anchored [`ConfinedDir`].
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] if `path` exists and is not a directory, or
    /// [`PlatformError::Io`] on creation/open failure.
    pub fn create_ambient_dir_all_and_open(path: &Path) -> Result<Self, PlatformError> {
        match std::fs::symlink_metadata(path) {
            Ok(_) => Self::open_ambient(path),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                std::fs::create_dir_all(path).map_err(|create_err| PlatformError::Io {
                    context: format!("create directory `{}`", path.display()),
                    message: create_err.to_string(),
                })?;
                Self::open_ambient(path)
            }
            Err(err) => Err(PlatformError::Io { context: format!("inspect directory `{}`", path.display()), message: err.to_string() }),
        }
    }

    /// Duplicate the underlying OS directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] if duplicating the handle fails.
    pub fn try_clone(&self) -> Result<Self, PlatformError> {
        let cloned = self.dir.try_clone().map_err(|err| PlatformError::Io {
            context: format!("clone directory handle `{}`", self.display_root.display()),
            message: err.to_string(),
        })?;
        Ok(Self { dir: cloned, display_root: self.display_root.clone() })
    }

    /// Canonical display root path associated with this handle (for diagnostics and UI display only).
    #[must_use]
    pub fn display_root(&self) -> &Path {
        &self.display_root
    }

    /// Open a subdirectory strictly beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if `rel` escapes this directory, or
    /// [`PlatformError::Io`] on OS open failure.
    pub fn open_dir(&self, rel: &Path) -> Result<Self, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, true)?;
        if is_cur_dir_only(&clean) {
            return self.try_clone();
        }
        let child = self.dir.open_dir(&clean).map_err(|err| self.map_err(&err, "open directory", &clean))?;
        Ok(Self { dir: child, display_root: self.display_root.join(&clean) })
    }

    /// Create a single subdirectory strictly beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] or [`PlatformError::Io`].
    pub fn create_dir(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        self.dir.create_dir(&clean).map_err(|err| self.map_err(&err, "create directory", &clean))
    }

    /// Create a directory and all missing parent components strictly beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] or [`PlatformError::Io`].
    pub fn create_dir_all(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, true)?;
        if is_cur_dir_only(&clean) {
            return Ok(());
        }
        self.dir.create_dir_all(&clean).map_err(|err| self.map_err(&err, "create directory", &clean))
    }

    /// Ensure `rel` exists as a directory strictly beneath this handle and return an open
    /// [`ConfinedDir`] anchored to it.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn create_dir_all_and_open(&self, rel: &Path) -> Result<Self, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, true)?;
        if is_cur_dir_only(&clean) {
            return self.try_clone();
        }
        match self.dir.open_dir(&clean) {
            Ok(child) => Ok(Self { dir: child, display_root: self.display_root.join(&clean) }),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                self.dir.create_dir_all(&clean).map_err(|e| self.map_err(&e, "create directory", &clean))?;
                let child = self.dir.open_dir(&clean).map_err(|e| self.map_err(&e, "open directory", &clean))?;
                Ok(Self { dir: child, display_root: self.display_root.join(&clean) })
            }
            Err(err) if is_escape_io_error(&err) => Err(self.escape_err(&clean)),
            Err(err) => Err(self.map_err(&err, "open directory", &clean)),
        }
    }

    /// Return `Ok(true)` if `rel` exists and resolves to a directory strictly beneath this handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if `rel` attempts to escape this handle.
    pub fn is_dir(&self, rel: &Path) -> Result<bool, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, true)?;
        if is_cur_dir_only(&clean) {
            return Ok(true);
        }
        match self.dir.metadata(&clean) {
            Ok(meta) => Ok(meta.is_dir()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
            Err(err) if is_escape_io_error(&err) => Err(self.escape_err(&clean)),
            Err(_) => Ok(false),
        }
    }

    /// Inspect `symlink_metadata` of `rel` strictly beneath this handle without following a final symlink.
    ///
    /// Returns `Ok(None)` when `rel` does not exist.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if an ancestor escapes this handle, or [`PlatformError::Io`].
    pub fn symlink_metadata_if_exists(&self, rel: &Path) -> Result<Option<ConfinedEntryMeta>, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        match self.dir.symlink_metadata(&clean) {
            Ok(meta) => Ok(Some(ConfinedEntryMeta {
                is_file: meta.file_type().is_file(),
                is_dir: meta.file_type().is_dir(),
                is_symlink: meta.file_type().is_symlink(),
                len: meta.len(),
                permissions: ConfinedPermissions(meta.permissions()),
                identity: cap_file_identity_from_meta(&meta),
            })),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(self.map_err(&err, "inspect entry", &clean)),
        }
    }

    /// Return `Ok(Some(readonly))` for `rel` if it exists strictly beneath this handle, or `Ok(None)` if absent.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if `rel` escapes this handle, or [`PlatformError::Io`].
    pub fn is_readonly_if_exists(&self, rel: &Path) -> Result<Option<bool>, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        match self.dir.metadata(&clean) {
            Ok(meta) => Ok(Some(meta.permissions().readonly())),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(self.map_err(&err, "inspect file", &clean)),
        }
    }

    /// Verify via anchored metadata inspection that `rel` names an existing regular file strictly
    /// beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn ensure_regular_file(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let meta = self.dir.metadata(&clean).map_err(|err| self.map_err(&err, "inspect file", &clean))?;
        if !meta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", self.display_root.join(&clean).display()) });
        }
        Ok(())
    }

    /// Read all bytes from an existing regular file at `rel` strictly beneath this handle,
    /// enforcing a hard `max_bytes` cap and non-blocking open on Unix.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes(&self, rel: &Path, max_bytes: usize) -> Result<Vec<u8>, PlatformError> {
        let Some((bytes, _)) = self.read_regular_file_inner(rel, max_bytes, false)? else {
            return Err(PlatformError::Io {
                context: format!("inspect file `{}`", self.display_root.join(rel).display()),
                message: String::from("file not found"),
            });
        };
        Ok(bytes)
    }

    /// Read all bytes from an existing regular file at `rel` strictly beneath this handle and
    /// derive a [`FileFingerprint`] from the exact opened descriptor metadata and bytes read in a
    /// single pass (`R30.13`, `AUD-05`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes_with_fingerprint(&self, rel: &Path, max_bytes: usize) -> Result<(Vec<u8>, FileFingerprint), PlatformError> {
        let Some((bytes, fd_meta)) = self.read_regular_file_inner(rel, max_bytes, false)? else {
            return Err(PlatformError::Io {
                context: format!("inspect file `{}`", self.display_root.join(rel).display()),
                message: String::from("file not found"),
            });
        };
        let fingerprint = FileFingerprint::from_metadata_and_bytes(&fd_meta, &bytes);
        Ok((bytes, fingerprint))
    }

    /// Read all bytes from `rel` strictly beneath this handle if it exists, returning `Ok(None)`
    /// when missing.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes_if_exists(&self, rel: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
        Ok(self.read_regular_file_inner(rel, max_bytes, true)?.map(|(bytes, _)| bytes))
    }

    /// Read all bytes from `rel` strictly beneath this handle if it exists, deriving a
    /// [`FileFingerprint`] from the exact opened descriptor metadata and bytes read in a single
    /// pass (`R30.13`, `AUD-05`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::FileTooLarge`], or [`PlatformError::Io`].
    pub fn read_regular_file_bytes_with_fingerprint_if_exists(
        &self,
        rel: &Path,
        max_bytes: usize,
    ) -> Result<Option<(Vec<u8>, FileFingerprint)>, PlatformError> {
        Ok(self.read_regular_file_inner(rel, max_bytes, true)?.map(|(bytes, fd_meta)| {
            let fingerprint = FileFingerprint::from_metadata_and_bytes(&fd_meta, &bytes);
            (bytes, fingerprint)
        }))
    }

    /// Read valid UTF-8 text from an existing regular file at `rel` strictly beneath this handle.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::read_regular_file_bytes`] or [`PlatformError::Io`] on
    /// invalid UTF-8.
    pub fn read_regular_file_utf8(&self, rel: &Path, max_bytes: usize) -> Result<String, PlatformError> {
        let bytes = self.read_regular_file_bytes(rel, max_bytes)?;
        String::from_utf8(bytes).map_err(|err| PlatformError::Io {
            context: format!("decode UTF-8 file `{}`", self.display_root.join(rel).display()),
            message: err.to_string(),
        })
    }

    fn matches_file_fingerprint_if_exists(&self, rel: &Path, expected: &FileFingerprint) -> Result<bool, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let display_path = self.display_root.join(&clean);
        let pre_meta = match self.dir.metadata(&clean) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(true),
            Err(err) => return Err(self.map_err(&err, "inspect file", &clean)),
        };
        if !pre_meta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", display_path.display()) });
        }
        let Some((file, fd_meta)) = self.open_nonblocking_regular_file(&clean, usize::MAX, true)? else {
            return Ok(true);
        };
        if fd_meta.len() != expected.len {
            return Ok(false);
        }
        let actual = fingerprint_open_file(file, &fd_meta, &display_path)?;
        Ok(expected.matches_on_disk(&actual))
    }

    /// Capture a [`FileFingerprint`] for `rel` strictly beneath this handle, returning `Ok(None)`
    /// if `rel` does not exist.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn capture_file_fingerprint(&self, rel: &Path) -> Result<Option<FileFingerprint>, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let display_path = self.display_root.join(&clean);
        let pre_meta = match self.dir.metadata(&clean) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(self.map_err(&err, "inspect file", &clean)),
        };
        if !pre_meta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", display_path.display()) });
        }
        let Some((file, fd_meta)) = self.open_nonblocking_regular_file(&clean, usize::MAX, true)? else {
            return Ok(None);
        };
        Ok(Some(fingerprint_open_file(file, &fd_meta, &display_path)?))
    }

    /// Verify the open Unix directory file descriptor matches `expected_uid`, `forbidden_mode_bits`,
    /// and an optional pre-inspected `(dev, ino)` identity (`CB-304`, `CB-305`).
    #[cfg(unix)]
    pub(crate) fn verify_unix_dir_handle(
        &self,
        expected_uid: u32,
        forbidden_mode_bits: u32,
        expected_dev_ino: Option<(u64, u64)>,
        label: &str,
    ) -> Result<(), PlatformError> {
        let cloned = self.dir.try_clone().map_err(|err| PlatformError::Io {
            context: format!("inspect open {label} `{}`", self.display_root.display()),
            message: err.to_string(),
        })?;
        let std_file = cloned.into_std_file();
        let meta = std_file.metadata().map_err(|err| PlatformError::Io {
            context: format!("inspect open {label} `{}`", self.display_root.display()),
            message: err.to_string(),
        })?;
        if !meta.is_dir() {
            return Err(PlatformError::InvalidPath { reason: format!("refusing unsafe non-directory {label} `{}`", self.display_root.display()) });
        }
        if meta.uid() != expected_uid {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing {label} `{}` owned by uid {} (expected uid {expected_uid})", self.display_root.display(), meta.uid()),
            });
        }
        if (meta.mode() & forbidden_mode_bits) != 0 {
            let requirement = if forbidden_mode_bits == 0o077 { "must be private 0700" } else { "must not be group/world-writable" };
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing {label} `{}` with permissions {:04o} ({requirement})", self.display_root.display(), meta.mode() & 0o777),
            });
        }
        if let Some((dev, ino)) = expected_dev_ino
            && (meta.dev() != dev || meta.ino() != ino)
        {
            return Err(PlatformError::InvalidPath {
                reason: format!("{label} `{}` changed identity while opening handle", self.display_root.display()),
            });
        }
        Ok(())
    }

    /// Create an empty private (`0o600` on Unix) exclusive sibling staging file inside this
    /// directory handle, returning both the open writable [`File`] and armed cleanup/rename guard
    /// (`CB-305`).
    pub(crate) fn stage_private_sibling_empty(&self, target_name: &OsStr) -> Result<(File, StagedConfinedSibling), PlatformError> {
        let stem = sanitize_sibling_stem(Path::new(target_name));
        let (cap_file, staged_name) = self.create_unique_sibling_temp(&stem, "tmp", true)?;
        let parent_clone = self.try_clone()?;
        let staged = StagedConfinedSibling { parent: parent_clone, file_name: staged_name, armed: true };
        Ok((cap_file.into_std(), staged))
    }

    /// Open or create a private regular advisory lockfile strictly beneath this directory handle,
    /// refusing pre-existing or raced symlinks, non-regular entries, wrong UID, or permissive modes
    /// (`CB-304`).
    pub(crate) fn open_lock_file(&self, file_name: &str) -> Result<File, PlatformError> {
        let clean = validate_relative_subpath(Path::new(file_name), &self.display_root, false)?;
        let display_path = self.display_root.join(&clean);
        if let Some(meta) = self.symlink_metadata_if_exists(&clean)?
            && (meta.is_symlink || !meta.is_file)
        {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing unsafe symlink or non-regular write lock file `{}`", display_path.display()),
            });
        }
        let mut opts = CapOpenOptions::new();
        opts.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            opts.mode(0o600);
            if let Some(flag) = unix_o_nofollow() {
                opts.custom_flags(flag);
            }
        }
        let cap_file = self.dir.open_with(&clean, &opts).map_err(|err| {
            if is_escape_io_error(&err) || crate::fs::is_unix_eloop(&err) {
                PlatformError::InvalidPath { reason: format!("refusing unsafe symlink or escaping write lock file `{}`", display_path.display()) }
            } else {
                PlatformError::Io { context: format!("open write lock file `{}`", display_path.display()), message: err.to_string() }
            }
        })?;
        let std_file = cap_file.into_std();
        let fmeta = std_file.metadata().map_err(|err| PlatformError::Io {
            context: format!("inspect write lock file `{}`", display_path.display()),
            message: err.to_string(),
        })?;
        if !fmeta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("refusing non-regular write lock file `{}`", display_path.display()) });
        }
        #[cfg(unix)]
        {
            let expected_uid = crate::private_fs::current_unix_uid()?;
            if fmeta.uid() != expected_uid || (fmeta.mode() & 0o077) != 0 {
                return Err(PlatformError::InvalidPath {
                    reason: format!(
                        "refusing write lock file `{}` (uid {}, mode {:04o}; expected uid {expected_uid}, mode 0600)",
                        display_path.display(),
                        fmeta.uid(),
                        fmeta.mode() & 0o777
                    ),
                });
            }
        }
        #[cfg(windows)]
        if crate::private_fs::is_unsafe_symlink_or_reparse(&fmeta) {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing symlink or reparse-point write lock file `{}`", display_path.display()),
            });
        }
        Ok(std_file)
    }

    /// Open or create a regular file at `rel` strictly beneath this directory handle for appending
    /// (mode `0o600` on Unix), refusing pre-existing or raced symlinks, directories, FIFOs, and
    /// other non-regular entries (`CB-311`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if `rel` escapes this directory handle,
    /// [`PlatformError::InvalidPath`] if `rel` is empty or names a symlink/non-regular target, or
    /// [`PlatformError::Io`] on OS open/stat failure.
    pub fn open_regular_file_append(&self, rel: &Path) -> Result<File, PlatformError> {
        let mut opts = CapOpenOptions::new();
        opts.create(true).append(true);
        self.open_regular_file_with_options(rel, opts, "append")
    }

    /// Open (or create with `0o600` on Unix) a regular file inside this directory with read+write
    /// access suitable for advisory OS locking (`std::fs::File::try_lock`), refusing symlinks and
    /// non-regular files.
    ///
    /// On Windows, `LockFileEx` (`File::try_lock`) requires `GENERIC_READ` or `GENERIC_WRITE` and
    /// fails with `ERROR_ACCESS_DENIED` on `FILE_APPEND_DATA`-only handles opened via
    /// [`Self::open_regular_file_append`].
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if `rel` escapes this directory handle,
    /// [`PlatformError::InvalidPath`] if `rel` is empty or names a symlink/non-regular target, or
    /// [`PlatformError::Io`] on OS open/stat failure.
    pub fn open_regular_file_lock(&self, rel: &Path) -> Result<File, PlatformError> {
        let mut opts = CapOpenOptions::new();
        opts.create(true).read(true).write(true);
        self.open_regular_file_with_options(rel, opts, "lock")
    }

    fn open_regular_file_with_options(&self, rel: &Path, mut opts: CapOpenOptions, label: &str) -> Result<File, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let display_path = self.display_root.join(&clean);
        if let Some(meta) = self.symlink_metadata_if_exists(&clean)?
            && (meta.is_symlink || !meta.is_file)
        {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing unsafe symlink or non-regular {label} target `{}`", display_path.display()),
            });
        }
        #[cfg(unix)]
        {
            opts.mode(0o600);
            let flags = unix_o_nofollow().unwrap_or(0) | unix_o_nonblock().unwrap_or(0);
            if flags != 0 {
                opts.custom_flags(flags);
            }
        }
        let cap_file = self.dir.open_with(&clean, &opts).map_err(|err| {
            if is_escape_io_error(&err) || crate::fs::is_unix_eloop(&err) {
                PlatformError::InvalidPath { reason: format!("refusing unsafe symlink or escaping {label} target `{}`", display_path.display()) }
            } else {
                PlatformError::Io { context: format!("open {label} target `{}`", display_path.display()), message: err.to_string() }
            }
        })?;
        let std_file = cap_file.into_std();
        let fmeta = std_file.metadata().map_err(|err| PlatformError::Io {
            context: format!("inspect open {label} target `{}`", display_path.display()),
            message: err.to_string(),
        })?;
        if !fmeta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("refusing non-regular {label} target `{}`", display_path.display()) });
        }
        #[cfg(unix)]
        {
            let post_lmeta = self.dir.symlink_metadata(&clean).map_err(|err| self.map_err(&err, "verify target", &clean))?;
            if post_lmeta.file_type().is_symlink()
                || !post_lmeta.file_type().is_file()
                || post_lmeta.dev() != fmeta.dev()
                || post_lmeta.ino() != fmeta.ino()
            {
                return Err(PlatformError::InvalidPath {
                    reason: format!("{label} target `{}` changed or resolved through a symlink while opening", display_path.display()),
                });
            }
        }
        #[cfg(windows)]
        if crate::private_fs::is_unsafe_symlink_or_reparse(&fmeta) {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing symlink or reparse-point {label} target `{}`", display_path.display()),
            });
        }
        Ok(std_file)
    }

    /// Create, write, permission-restore, and `sync_all` an exclusive sibling staging file directly
    /// inside this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`].
    pub fn write_staged_sibling(
        &self,
        target_name: &OsStr,
        tag: &str,
        bytes: &[u8],
        existing_perms: Option<ConfinedPermissions>,
    ) -> Result<StagedConfinedSibling, PlatformError> {
        let stem = sanitize_sibling_stem(Path::new(target_name));
        let safe_tag = sanitize_temp_tag(tag);
        let (cap_file, staged_name) = self.create_unique_sibling_temp(&stem, &safe_tag, existing_perms.is_some())?;
        let parent_clone = self.try_clone()?;
        let staged = StagedConfinedSibling { parent: parent_clone, file_name: staged_name, armed: true };
        let display_staged = staged.display_path();

        let std_file = {
            if let Some(perms) = existing_perms {
                // Keep cap_file open to apply permissions via the handle before converting to std::fs::File.
                let mut f = cap_file;
                f.write_all(bytes).map_err(|err| PlatformError::Io {
                    context: format!("write temp file `{}`", display_staged.display()),
                    message: err.to_string(),
                })?;
                preserve_confined_permissions_best_effort(&f, perms.0).map_err(|err| PlatformError::Io {
                    context: format!("set permissions on temp file `{}`", display_staged.display()),
                    message: err.to_string(),
                })?;
                f.into_std()
            } else {
                let mut f = cap_file.into_std();
                f.write_all(bytes).map_err(|err| PlatformError::Io {
                    context: format!("write temp file `{}`", display_staged.display()),
                    message: err.to_string(),
                })?;
                f
            }
        };
        sync_file_best_effort(&std_file)
            .map_err(|err| PlatformError::Io { context: format!("sync temp file `{}`", display_staged.display()), message: err.to_string() })?;
        drop(std_file);
        Ok(staged)
    }

    /// Atomically write `bytes` to `rel` strictly beneath this handle while enforcing `guard`
    /// (read-only target refusal and optional expected [`FileFingerprint`] verification).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded(&self, rel: &Path, bytes: &[u8], guard: &AtomicWriteGuard) -> Result<FileFingerprint, PlatformError> {
        self.write_atomic_guarded_outcome(rel, bytes, guard).map(|outcome| outcome.fingerprint)
    }

    /// Atomically write `bytes` to `rel` strictly beneath this handle while enforcing `guard`,
    /// returning both the post-write [`FileFingerprint`] and any post-rename durability warning
    /// (`CB-1661`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded_outcome(
        &self,
        rel: &Path,
        bytes: &[u8],
        guard: &AtomicWriteGuard,
    ) -> Result<crate::fs::AtomicWriteOutcome, PlatformError> {
        self.write_atomic_guarded_with_hook_outcome(rel, bytes, guard, |_| Ok(()))
    }

    /// Atomically write `bytes` to `rel` strictly beneath this handle, invoking `before_rename`
    /// after staging/`sync_all` and before the anchored `renameat` / handle-relative rename.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded_with_hook<F>(
        &self,
        rel: &Path,
        bytes: &[u8],
        guard: &AtomicWriteGuard,
        before_rename: F,
    ) -> Result<FileFingerprint, PlatformError>
    where
        F: FnOnce(&Path) -> Result<(), std::io::Error>,
    {
        self.write_atomic_guarded_with_hook_outcome(rel, bytes, guard, before_rename).map(|outcome| outcome.fingerprint)
    }

    /// Atomically write `bytes` to `rel` strictly beneath this handle, invoking `before_rename`
    /// after staging/`sync_all` and before the anchored rename, returning [`crate::fs::AtomicWriteOutcome`]
    /// with any post-rename durability warning (`CB-1661`) and preserving macOS OS metadata when
    /// requested (`CB-1668`).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`],
    /// [`PlatformError::ReadOnlyTarget`], [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
    pub fn write_atomic_guarded_with_hook_outcome<F>(
        &self,
        rel: &Path,
        bytes: &[u8],
        guard: &AtomicWriteGuard,
        before_rename: F,
    ) -> Result<crate::fs::AtomicWriteOutcome, PlatformError>
    where
        F: FnOnce(&Path) -> Result<(), std::io::Error>,
    {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let (parent_dir, target_name, existing_perms, existing_len) = self.resolve_anchored_write_parent(&clean, guard.refuse_readonly)?;
        let target_name_path = Path::new(&target_name);
        let display_target = parent_dir.display_root.join(target_name_path);
        let had_existing = existing_perms.is_some();

        // Fast-fail on length mismatch before staging a sibling temp file; the single authoritative
        // content digest check runs under `_write_lock` immediately before rename.
        if let Some(expected) = guard.expected_fingerprint.as_ref()
            && let Some(actual_len) = existing_len
            && actual_len != expected.len
        {
            return Err(PlatformError::ModifiedExternally { path: display_target.display().to_string() });
        }

        let staged = parent_dir.write_staged_sibling(&target_name, "tmp", bytes, existing_perms)?;
        let staged_display = staged.display_path();
        if had_existing && guard.preserve_os_metadata {
            crate::fs::preserve_macos_metadata_best_effort(&display_target, &staged_display);
        }

        before_rename(&staged_display)
            .map_err(|err| PlatformError::Io { context: format!("pre-rename hook for `{}`", display_target.display()), message: err.to_string() })?;

        let _write_lock = acquire_path_write_lock(&display_target)?;
        if let Some(lmeta) = parent_dir.symlink_metadata_if_exists(target_name_path)? {
            if lmeta.is_symlink {
                return Err(PlatformError::PathEscape {
                    path: display_target.display().to_string(),
                    workdir: self.display_root.display().to_string(),
                });
            }
            if !lmeta.is_file {
                return Err(PlatformError::InvalidPath {
                    reason: format!("target path `{}` exists and is not a regular file", display_target.display()),
                });
            }
            if guard.refuse_readonly && lmeta.permissions.readonly() {
                return Err(PlatformError::ReadOnlyTarget { path: display_target.display().to_string() });
            }
        }
        if let Some(expected) = guard.expected_fingerprint.as_ref()
            && !parent_dir.matches_file_fingerprint_if_exists(target_name_path, expected)?
        {
            return Err(PlatformError::ModifiedExternally { path: display_target.display().to_string() });
        }

        staged.persist_to(&target_name)?;
        let dir_sync_result = parent_dir.sync_all();
        let post_meta_result =
            parent_dir.dir.symlink_metadata(target_name_path).map_err(|err| parent_dir.map_err(&err, "inspect saved file", target_name_path));
        drop(_write_lock);

        if should_run_auto_sweep(&parent_dir.display_root) {
            let stem = sanitize_sibling_stem(target_name_path);
            let _ = parent_dir.sweep_stale_temp_files_inner(Some(&stem), DEFAULT_STALE_TEMP_MAX_AGE, MAX_AUTO_SWEEP_DIR_ENTRIES);
        }
        Ok(crate::fs::finalize_after_rename_outcome(&display_target, bytes, dir_sync_result, post_meta_result, fingerprint_from_cap_meta_and_bytes))
    }

    /// Create a hard link at `dst` pointing to `src` strictly within this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] or [`PlatformError::Io`].
    pub fn hard_link(&self, src: &Path, dst: &Path) -> Result<(), PlatformError> {
        let clean_src = validate_relative_subpath(src, &self.display_root, false)?;
        let clean_dst = validate_relative_subpath(dst, &self.display_root, false)?;
        self.dir
            .hard_link(&clean_src, &self.dir, &clean_dst)
            .map_err(|err| self.map_err(&err, &format!("hard-link `{}` to `{}`", clean_src.display(), clean_dst.display()), &clean_dst))
    }

    /// Rename `from` to `to` strictly within this directory handle (`renameat` / handle-relative rename).
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] or [`PlatformError::Io`].
    pub fn rename_entry(&self, from: &Path, to: &Path) -> Result<(), PlatformError> {
        let clean_from = validate_relative_subpath(from, &self.display_root, false)?;
        let clean_to = validate_relative_subpath(to, &self.display_root, false)?;
        retry_windows_sharing(|| self.dir.rename(&clean_from, &self.dir, &clean_to))
            .map_err(|err| self.map_err(&err, &format!("rename `{}` to `{}`", clean_from.display(), clean_to.display()), &clean_to))
    }

    /// Remove a regular file or symlink at `rel` strictly beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] or [`PlatformError::Io`].
    pub fn remove_file(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        self.dir.remove_file(&clean).map_err(|err| self.map_err(&err, "remove file", &clean))
    }

    /// Remove an empty directory at `rel` strictly beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] or [`PlatformError::Io`].
    pub fn remove_dir(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        self.dir.remove_dir(&clean).map_err(|err| self.map_err(&err, "remove directory", &clean))
    }

    /// Recursively remove a non-symlink directory at `rel` strictly beneath this directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn remove_dir_all(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let Some(meta) = self.symlink_metadata_if_exists(&clean)? else {
            return Ok(());
        };
        if meta.is_symlink || !meta.is_dir {
            return Err(PlatformError::InvalidPath {
                reason: format!("path `{}` must be a regular non-symlink directory", self.display_root.join(&clean).display()),
            });
        }
        self.dir.remove_dir_all(&clean).map_err(|err| self.map_err(&err, "remove directory", &clean))
    }

    /// Synchronize directory metadata (`fsync`) on this already-open directory handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] on non-ignorable storage sync failures.
    pub fn sync_all(&self) -> Result<(), PlatformError> {
        let cloned = match self.dir.try_clone() {
            Ok(d) => d,
            Err(err) => return check_dir_sync_result(&self.display_root, Err(err)),
        };
        let std_file = cloned.into_std_file();
        check_dir_sync_result(&self.display_root, std_file.sync_all())
    }

    /// List entry file names directly inside this directory handle without following symlinks.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] if reading the directory fails.
    pub fn list_entry_names(&self) -> Result<Vec<std::ffi::OsString>, PlatformError> {
        let entries = self
            .dir
            .entries()
            .map_err(|err| PlatformError::Io { context: format!("read directory `{}`", self.display_root.display()), message: err.to_string() })?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| PlatformError::Io {
                context: format!("inspect directory entry in `{}`", self.display_root.display()),
                message: err.to_string(),
            })?;
            names.push(entry.file_name());
        }
        Ok(names)
    }

    /// Create a brand-new regular file at `rel` strictly beneath this handle (`create_new(true)`),
    /// write `bytes`, and `sync_all`.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`], [`PlatformError::InvalidPath`], or [`PlatformError::Io`].
    pub fn write_new_file(&self, rel: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let display_path = self.display_root.join(&clean);
        let mut opts = CapOpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o644);
        let mut file = self.dir.open_with(&clean, &opts).map_err(|err| self.map_err(&err, "create file", &clean))?.into_std();
        file.write_all(bytes)
            .map_err(|err| PlatformError::Io { context: format!("write file `{}`", display_path.display()), message: err.to_string() })?;
        sync_file_best_effort(&file)
            .map_err(|err| PlatformError::Io { context: format!("sync file `{}`", display_path.display()), message: err.to_string() })?;
        Ok(())
    }

    /// Verify that a relative path (which may be a symlink) resolves strictly beneath this handle.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] if resolution escapes this handle or is a broken
    /// symlink, or [`PlatformError::InvalidPath`] if `rel` is invalid.
    pub fn verify_contained(&self, rel: &Path) -> Result<(), PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        self.dir.canonicalize(&clean).map_err(|_| self.escape_err(&clean))?;
        Ok(())
    }

    fn resolve_anchored_write_parent(
        &self,
        clean: &Path,
        refuse_readonly: bool,
    ) -> Result<(Self, std::ffi::OsString, Option<ConfinedPermissions>, Option<u64>), PlatformError> {
        let Some(target_name) = clean.file_name().map(OsStr::to_os_string) else {
            return Err(PlatformError::InvalidPath { reason: format!("target path `{}` has no file name", self.display_root.join(clean).display()) });
        };
        let parent_dir = match clean.parent() {
            Some(p) if !p.as_os_str().is_empty() => self.create_dir_all_and_open(p)?,
            _ => self.try_clone()?,
        };
        let target_path = Path::new(&target_name);
        let display_target = parent_dir.display_root.join(target_path);

        match parent_dir.symlink_metadata_if_exists(target_path)? {
            None => Ok((parent_dir, target_name, None, None)),
            Some(lmeta) if !lmeta.is_symlink => {
                if !lmeta.is_file {
                    return Err(PlatformError::InvalidPath {
                        reason: format!("target path `{}` exists and is not a regular file", display_target.display()),
                    });
                }
                if refuse_readonly && lmeta.permissions.readonly() {
                    return Err(PlatformError::ReadOnlyTarget { path: display_target.display().to_string() });
                }
                Ok((parent_dir, target_name, Some(lmeta.permissions), Some(lmeta.len)))
            }
            Some(_) => {
                // Target leaf is a symlink: resolve strictly inside `self` via `cap_std::fs::Dir::canonicalize`.
                // Any symlink pointing outside `self` or dangling outside is rejected with `PathEscape`.
                let canon_rel = self.dir.canonicalize(clean).map_err(|_| self.escape_err(clean))?;
                let canon_clean = validate_relative_subpath(&canon_rel, &self.display_root, false)?;
                let Some(resolved_name) = canon_clean.file_name().map(OsStr::to_os_string) else {
                    return Err(self.escape_err(clean));
                };
                let resolved_parent = match canon_clean.parent() {
                    Some(p) if !p.as_os_str().is_empty() => self.open_dir(p)?,
                    _ => self.try_clone()?,
                };
                let resolved_target_path = Path::new(&resolved_name);
                let resolved_display = resolved_parent.display_root.join(resolved_target_path);
                let Some(meta) = resolved_parent.symlink_metadata_if_exists(resolved_target_path)? else {
                    return Err(self.escape_err(clean));
                };
                if meta.is_symlink || !meta.is_file {
                    return Err(PlatformError::InvalidPath {
                        reason: format!("target path `{}` resolves to a non-regular file", resolved_display.display()),
                    });
                }
                if refuse_readonly && meta.permissions.readonly() {
                    return Err(PlatformError::ReadOnlyTarget { path: resolved_display.display().to_string() });
                }
                Ok((resolved_parent, resolved_name, Some(meta.permissions), Some(meta.len)))
            }
        }
    }

    fn read_regular_file_inner(&self, rel: &Path, max_bytes: usize, allow_missing: bool) -> Result<Option<(Vec<u8>, Metadata)>, PlatformError> {
        let clean = validate_relative_subpath(rel, &self.display_root, false)?;
        let display_path = self.display_root.join(&clean);
        let pre_meta = match self.dir.metadata(&clean) {
            Ok(meta) => meta,
            Err(err) if allow_missing && err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(self.map_err(&err, "inspect file", &clean)),
        };
        validate_cap_regular_file_meta(&display_path, &pre_meta, max_bytes)?;

        let Some((file, fd_meta)) = self.open_nonblocking_regular_file(&clean, max_bytes, allow_missing)? else {
            return Ok(None);
        };

        let bytes = read_bounded_to_end(file, &display_path, Some(fd_meta.len()), max_bytes, "file")?;
        Ok(Some((bytes, fd_meta)))
    }

    fn open_nonblocking_regular_file(&self, clean: &Path, max_bytes: usize, allow_missing: bool) -> Result<Option<(File, Metadata)>, PlatformError> {
        let display_path = self.display_root.join(clean);
        let mut opts = CapOpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        if let Some(flag) = unix_o_nonblock() {
            opts.custom_flags(flag);
        }
        let cap_file = match self.dir.open_with(clean, &opts) {
            Ok(file) => file,
            Err(err) if allow_missing && err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(self.map_err(&err, "open file", clean)),
        };
        let std_file = cap_file.into_std();
        let fd_meta = std_file
            .metadata()
            .map_err(|err| PlatformError::Io { context: format!("inspect open file `{}`", display_path.display()), message: err.to_string() })?;
        validate_regular_file_meta(&display_path, &fd_meta, max_bytes)?;
        Ok(Some((std_file, fd_meta)))
    }

    fn create_unique_sibling_temp(&self, stem: &str, tag: &str, restrict_mode: bool) -> Result<(cap_std::fs::File, String), PlatformError> {
        create_unique_sibling_temp_with(&self.display_root, stem, tag, |tmp_name| {
            let mut opts = CapOpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            if restrict_mode {
                opts.mode(0o600);
            }
            #[cfg(not(unix))]
            let _ = restrict_mode;
            match self.dir.open_with(tmp_name, &opts) {
                Ok(file) => Ok(Some(file)),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(None),
                Err(err) => Err(self.map_err(&err, "create temp file", Path::new(tmp_name))),
            }
        })
    }

    fn sweep_stale_temp_files_inner(&self, stem_filter: Option<&str>, max_age: Duration, max_entries: usize) -> Result<usize, PlatformError> {
        let entries = self
            .dir
            .entries()
            .map_err(|err| PlatformError::Io { context: format!("read directory `{}`", self.display_root.display()), message: err.to_string() })?;
        let now = SystemTime::now();
        let current_pid = std::process::id();
        let mut removed = 0usize;

        for (scanned, entry_res) in entries.enumerate() {
            if scanned >= max_entries {
                break;
            }
            let Ok(entry) = entry_res else {
                continue;
            };
            let os_name = entry.file_name();
            let Some(name) = os_name.to_str() else {
                continue;
            };
            let Some(pid) = stale_temp_candidate_pid(name, stem_filter, current_pid) else {
                continue;
            };
            let Ok(meta) = self.dir.symlink_metadata(&os_name) else {
                continue;
            };
            if !meta.file_type().is_file() {
                continue;
            }
            let Some(modified) = meta.modified().ok().and_then(cap_system_time_to_std) else {
                continue;
            };
            if !should_remove_stale_temp(now, modified, max_age, pid, &is_pid_alive) {
                continue;
            }
            if self.dir.remove_file(&os_name).is_ok() {
                removed = removed.saturating_add(1);
            }
        }
        Ok(removed)
    }

    fn escape_err(&self, rel: &Path) -> PlatformError {
        PlatformError::PathEscape { path: rel.display().to_string(), workdir: self.display_root.display().to_string() }
    }

    fn map_err(&self, err: &std::io::Error, op: &str, rel: &Path) -> PlatformError {
        if is_escape_io_error(err) {
            return self.escape_err(rel);
        }
        PlatformError::Io { context: format!("{op} `{}`", self.display_root.join(rel).display()), message: err.to_string() }
    }
}

/// Guard owning a freshly written, `sync_all`-ed sibling staging file anchored to a [`ConfinedDir`].
///
/// Dropping a [`StagedConfinedSibling`] removes the staged file via the retained directory handle
/// unless committed with [`Self::persist_to`] or handed off via [`Self::into_file_name`].
#[derive(Debug)]
pub struct StagedConfinedSibling {
    parent: ConfinedDir,
    file_name: String,
    armed: bool,
}

impl StagedConfinedSibling {
    /// Borrow the staged file's single-component name within its parent [`ConfinedDir`].
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// Display path of the staged file (for diagnostics and pre-rename test hooks).
    #[must_use]
    pub fn display_path(&self) -> PathBuf {
        self.parent.display_root.join(&self.file_name)
    }

    /// Disarm automatic cleanup and hand off ownership of the staged file name to the caller.
    #[must_use]
    pub fn into_file_name(mut self) -> String {
        self.armed = false;
        std::mem::take(&mut self.file_name)
    }

    /// Atomically rename the staged sibling onto `target_name` within the retained parent directory
    /// handle, disarming cleanup on success.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] or [`PlatformError::PathEscape`] if renaming fails.
    pub fn persist_to(mut self, target_name: &OsStr) -> Result<(), PlatformError> {
        let target_path = Path::new(target_name);
        self.parent.rename_entry(Path::new(&self.file_name), target_path)?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for StagedConfinedSibling {
    fn drop(&mut self) {
        if self.armed && !self.file_name.is_empty() {
            let _ = self.parent.dir.remove_file(&self.file_name);
        }
    }
}

pub(crate) fn is_escape_io_error(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::CrossesDevices {
        return true;
    }
    if err.kind() == ErrorKind::PermissionDenied && err.to_string().contains("outside of the filesystem") {
        return true;
    }
    false
}

fn is_cur_dir_only(path: &Path) -> bool {
    path.as_os_str().is_empty() || path == Path::new(".")
}

pub(crate) fn validate_relative_subpath(rel: &Path, display_root: &Path, allow_empty_cur_dir: bool) -> Result<PathBuf, PlatformError> {
    let mut normalized = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                if seg.to_string_lossy().contains(':') {
                    return Err(PlatformError::InvalidPath {
                        reason: format!("path `{}` must not contain `:` (NTFS alternate data streams are not permitted)", rel.display()),
                    });
                }
                normalized.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(PlatformError::PathEscape { path: rel.display().to_string(), workdir: display_root.display().to_string() });
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        if allow_empty_cur_dir {
            return Ok(PathBuf::from("."));
        }
        return Err(PlatformError::InvalidPath { reason: String::from("relative path must not be empty") });
    }
    Ok(normalized)
}

fn validate_cap_regular_file_meta(display_path: &Path, meta: &CapMetadata, max_bytes: usize) -> Result<(), PlatformError> {
    if !meta.file_type().is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", display_path.display()) });
    }
    let max_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if meta.len() > max_u64 {
        return Err(PlatformError::FileTooLarge { path: display_path.display().to_string(), actual_bytes: Some(meta.len()), limit_bytes: max_bytes });
    }
    Ok(())
}

fn cap_system_time_to_std(ts: cap_std::time::SystemTime) -> Option<SystemTime> {
    let epoch = cap_std::time::SystemTime::from_std(SystemTime::UNIX_EPOCH);
    if let Ok(dur) = ts.duration_since(epoch) {
        SystemTime::UNIX_EPOCH.checked_add(dur)
    } else if let Ok(dur) = epoch.duration_since(ts) {
        SystemTime::UNIX_EPOCH.checked_sub(dur)
    } else {
        None
    }
}

#[cfg(unix)]
fn cap_file_identity_from_meta(meta: &CapMetadata) -> Option<FileIdentity> {
    Some(FileIdentity { dev: meta.dev(), ino: meta.ino() })
}

#[cfg(not(unix))]
const fn cap_file_identity_from_meta(_meta: &CapMetadata) -> Option<FileIdentity> {
    None
}

fn preserve_confined_permissions_best_effort(file: &cap_std::fs::File, perms: CapPermissions) -> std::io::Result<()> {
    let target_is_readonly = perms.readonly();
    #[cfg(unix)]
    {
        use cap_std::fs::PermissionsExt as _;
        if file.metadata().is_ok_and(|meta| (meta.permissions().mode() & 0o7777) == (perms.mode() & 0o7777)) {
            return Ok(());
        }
    }
    keep_permissions_result(cfg!(windows), target_is_readonly, file.set_permissions(perms))
}

fn fingerprint_from_cap_meta_and_bytes(meta: &CapMetadata, bytes: &[u8]) -> FileFingerprint {
    FileFingerprint {
        len: u64::try_from(bytes.len()).unwrap_or(meta.len()),
        modified: meta.modified().ok().and_then(cap_system_time_to_std),
        identity: cap_file_identity_from_meta(meta),
        sha256: sha256_bytes(bytes),
    }
}

//! Filesystem safety primitives: crash-safe atomic writes and bounded regular-file reads.

mod atomic;
mod hardening;
mod locks;
mod read;
mod sweep;
#[cfg(test)]
mod tests;

pub(crate) use self::hardening::sync_file_best_effort;
#[cfg(feature = "confined-fs")]
pub(crate) use self::hardening::{keep_permissions_result, remove_file_resilient, retry_windows_sharing};

#[cfg(test)]
use self::atomic::resolve_parent_dir;
#[cfg(any(test, feature = "confined-fs"))]
pub(crate) use self::atomic::sanitize_temp_tag;
pub use self::atomic::{
    AtomicWriteGuard, AtomicWriteOutcome, StagedSibling, write_atomic, write_atomic_guarded, write_atomic_guarded_outcome,
    write_atomic_guarded_with_hook, write_atomic_guarded_with_hook_outcome, write_atomic_with_hook, write_staged_sibling,
};
pub(crate) use self::atomic::{create_unique_sibling_temp_with, sanitize_sibling_stem};
#[cfg(feature = "confined-fs")]
pub(crate) use self::atomic::{finalize_after_rename_outcome, preserve_macos_metadata_best_effort};
pub use self::locks::{DEFAULT_STALE_WRITE_LOCK_MAX_AGE, PathWriteLockGuard, acquire_path_write_lock, sweep_stale_write_locks};
#[cfg(all(test, unix))]
use self::locks::{
    acquire_os_flock_with_timeout, open_verified_lock_file_in, resolve_existing_unix_write_lock_dir_with_env, resolve_unix_write_lock_dir_with_env,
    sweep_stale_write_locks_in, sweep_stale_write_locks_in_at, target_write_lock_key,
};
#[cfg(test)]
use self::locks::{parse_write_lock_key_from_name, should_retry_lock_open};
pub use self::read::is_unix_eloop;
use self::read::open_nonblocking_regular_file;
pub(crate) use self::read::read_bounded_to_end;
#[cfg(feature = "confined-fs")]
pub(crate) use self::read::validate_regular_file_meta;
pub use self::read::{
    open_regular_file_bounded, open_regular_file_bounded_no_follow, open_regular_file_readonly, read_regular_file_bytes,
    read_regular_file_bytes_if_exists, read_regular_file_bytes_no_symlink_if_exists, read_regular_file_bytes_with_fingerprint,
    read_regular_file_bytes_with_fingerprint_if_exists, read_regular_file_utf8,
};
#[cfg(unix)]
pub use self::read::{unix_o_nofollow, unix_o_nonblock};
pub(crate) use self::sweep::should_run_auto_sweep;
#[cfg(any(test, not(feature = "confined-fs")))]
pub(crate) use self::sweep::sweep_stale_temp_files_inner;
pub use self::sweep::{is_pid_alive, sweep_stale_temp_files};
#[cfg(test)]
use self::sweep::{parse_sibling_temp_name, should_run_auto_sweep_at, sweep_stale_temp_files_with};
#[cfg(feature = "confined-fs")]
pub(crate) use self::sweep::{should_remove_stale_temp, stale_temp_candidate_pid};

use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::time::{Duration, SystemTime};

use crate::PlatformError;
use crate::sha256::{Sha256, sha256_bytes};

pub(crate) static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) const MAX_TEMP_CREATE_ATTEMPTS: usize = 32;

pub(super) const MAX_SYMLINK_HOPS: usize = 40;

/// Default minimum age (5 minutes) before an orphaned `.{stem}.tmp.{pid}.{seq}` sibling file
/// from a dead/other process is removed by automatic atomic-save cleanup.
pub const DEFAULT_STALE_TEMP_MAX_AGE: Duration = Duration::from_secs(300);

/// Hard age limit for orphaned staging files: past this age a `.tmp.` sibling is removed even when
/// its recorded PID looks alive, because after a reboot the PID is often reused by an unrelated
/// long-lived process (so a liveness probe would keep the orphan forever).
pub const STALE_TEMP_HARD_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(crate) const MAX_AUTO_SWEEP_DIR_ENTRIES: usize = 1024;

pub(super) const AUTO_SWEEP_COOLDOWN: Duration = Duration::from_secs(60);

pub(super) const AUTO_SWEEP_MAX_TRACKED_DIRS: usize = 256;

pub(crate) const FINGERPRINT_CHUNK_BYTES: usize = 64 * 1024;

/// Platform file identity (device + inode on Unix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    /// Filesystem device identifier.
    pub dev: u64,
    /// Inode number within `dev`.
    pub ino: u64,
}

/// Immutable snapshot of a regular file's identity, size, modification timestamp, and SHA-256
/// content digest used to detect external modifications before atomic overwrite (`R30.1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFingerprint {
    /// File length in bytes.
    pub len: u64,
    /// Last modification timestamp when reported by the filesystem.
    pub modified: Option<SystemTime>,
    /// OS file identity (device + inode on Unix; `None` on platforms without stable inode IDs).
    pub identity: Option<FileIdentity>,
    /// SHA-256 digest of the file's byte contents.
    pub sha256: [u8; 32],
}

impl FileFingerprint {
    /// Construct a [`FileFingerprint`] from already-known `meta` and in-memory `bytes`.
    #[must_use]
    pub fn from_metadata_and_bytes(meta: &Metadata, bytes: &[u8]) -> Self {
        Self {
            len: u64::try_from(bytes.len()).unwrap_or(meta.len()),
            modified: meta.modified().ok(),
            identity: file_identity_from_meta(meta),
            sha256: sha256_bytes(bytes),
        }
    }

    /// Construct a content-based [`FileFingerprint`] from in-memory `bytes` when post-rename
    /// metadata inspection fails (`CB-1661`). Still matches on-disk content via [`Self::matches_on_disk`].
    #[must_use]
    pub fn from_bytes_without_metadata(bytes: &[u8]) -> Self {
        Self { len: u64::try_from(bytes.len()).unwrap_or(u64::MAX), modified: None, identity: None, sha256: sha256_bytes(bytes) }
    }

    /// Sentinel [`FileFingerprint`] representing an expected-absent target file (`CB-1701`).
    ///
    /// Passes when the target still does not exist at write time and triggers
    /// [`PlatformError::ModifiedExternally`] if a concurrent writer created the file in the meantime.
    #[must_use]
    pub const fn absent_sentinel() -> Self {
        Self { len: u64::MAX, modified: None, identity: None, sha256: [0_u8; 32] }
    }

    /// Capture a [`FileFingerprint`] for `path`, returning `Ok(None)` if `path` does not exist.
    ///
    /// Streams SHA-256 over a non-blocking regular-file descriptor so FIFOs/devices cannot hang
    /// and large files do not require full in-memory buffering.
    ///
    /// # Errors
    /// Returns [`PlatformError::InvalidPath`] when `path` is empty or non-regular, or
    /// [`PlatformError::Io`] on non-`NotFound` OS failures.
    pub fn capture(path: &Path) -> Result<Option<Self>, PlatformError> {
        if path.as_os_str().is_empty() {
            return Err(PlatformError::InvalidPath { reason: String::from("file path must not be empty") });
        }
        let pre_meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io_err(&format!("inspect file `{}`", path.display()), &err)),
        };
        if !pre_meta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", path.display()) });
        }
        let Some((file, fd_meta)) = open_nonblocking_regular_file(path, usize::MAX, true)? else {
            return Ok(None);
        };
        Ok(Some(fingerprint_open_file(file, &fd_meta, path)?))
    }

    /// Return `true` when `actual` on disk still matches this expected fingerprint without
    /// external content modification.
    #[must_use]
    pub fn matches_on_disk(&self, actual: &Self) -> bool {
        self.len == actual.len && self.sha256 == actual.sha256
    }

    /// Check whether `path` (if it exists) still matches this expected fingerprint, short-circuiting
    /// on file length mismatch before streaming SHA-256 over the file contents.
    ///
    /// Returns `Ok(true)` if `path` does not exist or matches on disk, and `Ok(false)` if `path`
    /// exists with a different length or content digest.
    pub(crate) fn matches_path_if_exists(&self, path: &Path) -> Result<bool, PlatformError> {
        if path.as_os_str().is_empty() {
            return Err(PlatformError::InvalidPath { reason: String::from("file path must not be empty") });
        }
        let pre_meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(true),
            Err(err) => return Err(io_err(&format!("inspect file `{}`", path.display()), &err)),
        };
        if !pre_meta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", path.display()) });
        }
        let Some((file, fd_meta)) = open_nonblocking_regular_file(path, usize::MAX, true)? else {
            return Ok(true);
        };
        if fd_meta.len() != self.len {
            return Ok(false);
        }
        let actual = fingerprint_open_file(file, &fd_meta, path)?;
        Ok(self.matches_on_disk(&actual))
    }
}

pub(crate) fn fingerprint_open_file(mut file: File, fd_meta: &Metadata, display_path: &Path) -> Result<FileFingerprint, PlatformError> {
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; FINGERPRINT_CHUNK_BYTES];
    let mut total_len = 0_u64;
    loop {
        let n = file.read(&mut buf).map_err(|err| io_err(&format!("read file `{}` for fingerprint", display_path.display()), &err))?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
            total_len = total_len.saturating_add(u64::try_from(chunk.len()).unwrap_or(0));
        }
    }
    Ok(FileFingerprint { len: total_len, modified: fd_meta.modified().ok(), identity: file_identity_from_meta(fd_meta), sha256: hasher.finalize() })
}

#[cfg(unix)]
pub(crate) fn file_identity_from_meta(meta: &Metadata) -> Option<FileIdentity> {
    Some(FileIdentity { dev: meta.dev(), ino: meta.ino() })
}

#[cfg(not(unix))]
pub(crate) const fn file_identity_from_meta(_meta: &Metadata) -> Option<FileIdentity> {
    None
}

fn normalized_path_for_compare(path: &Path) -> Option<PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }
    if let Some(name) = path.file_name() {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        if let Ok(canon_parent) = std::fs::canonicalize(parent) {
            return Some(canon_parent.join(name));
        }
    }
    std::path::absolute(path).ok()
}

/// Canonical path a missing file at `path` would have: its canonicalized parent directory joined
/// with its file name. Lets callers match a deleted file against canonical paths recorded while it
/// existed, even when an ancestor is a symlink (for example macOS `/var` -> `/private/var`).
///
/// Returns `None` when the leaf exists in any form, including as a dangling symlink (also when
/// spelled with a trailing `/` or `/.`), so a substituted leaf never inherits a canonical name;
/// when `path` has no file name; or when the parent cannot be canonicalized.
#[must_use]
pub fn canonical_path_of_missing_leaf(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let leaf = parent.join(name);
    for candidate in [path, leaf.as_path()] {
        match std::fs::symlink_metadata(candidate) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    std::fs::canonicalize(parent).ok().map(|canon_parent| canon_parent.join(name))
}

/// Return `true` when two paths refer to the same filesystem entry (resolving symlinks, relative
/// segments, non-existent leaves under canonicalizable parents, and OS file identity where
/// available).
#[must_use]
pub fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b))
        && let (Some(ia), Some(ib)) = (file_identity_from_meta(&ma), file_identity_from_meta(&mb))
        && ia == ib
    {
        return true;
    }
    match (normalized_path_for_compare(a), normalized_path_for_compare(b)) {
        (Some(pa), Some(pb)) => pa == pb,
        _ => false,
    }
}

/// Synchronize directory metadata (`fsync`) on `dir` so preceding file renames, creations, or
/// unlinks in `dir` are durable across power loss.
///
/// Platforms or filesystems that reject opening or `fsync`-ing directories (`EINVAL`, `ENOTSUP`,
/// `EACCES`, `EISDIR`, or read-only directory descriptors returning `EBADF` /
/// `ERROR_INVALID_HANDLE`) are treated as non-fatal no-ops, whereas genuine storage failures
/// (`EIO`, `ENOSPC`, etc.) propagate as [`PlatformError::Io`].
///
/// # Errors
/// Returns [`PlatformError::Io`] if opening or syncing `dir` fails with a non-ignorable OS error.
pub fn sync_dir(dir: &Path) -> Result<(), PlatformError> {
    let handle = match File::open(dir) {
        Ok(file) => file,
        Err(err) if is_ignorable_dir_sync_error(&err) => return Ok(()),
        Err(err) => return Err(io_err(&format!("open directory `{}` for sync", dir.display()), &err)),
    };
    check_dir_sync_result(dir, handle.sync_all())
}

pub(crate) fn check_dir_sync_result(dir: &Path, result: std::io::Result<()>) -> Result<(), PlatformError> {
    #[cfg(any(test, feature = "test-support"))]
    let result = if let Some(injected) = take_injected_dir_sync_error(dir) { Err(injected) } else { result };
    match result {
        Ok(()) => Ok(()),
        Err(err) if is_ignorable_dir_sync_error(&err) => Ok(()),
        Err(err) => Err(io_err(&format!("sync directory `{}`", dir.display()), &err)),
    }
}

#[cfg(any(test, feature = "test-support"))]
mod dir_sync_fault {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    use super::paths_refer_to_same_file;

    thread_local! {
        static DIR_SYNC_FAULT: RefCell<Option<(PathBuf, std::io::ErrorKind)>> = const { RefCell::new(None) };
    }

    pub(super) fn take_injected_dir_sync_error(dir: &Path) -> Option<std::io::Error> {
        DIR_SYNC_FAULT.with(|slot| {
            let guard = slot.borrow();
            let (target, kind) = guard.as_ref()?;
            paths_refer_to_same_file(dir, target).then(|| std::io::Error::new(*kind, "injected directory sync failure"))
        })
    }

    /// Run `f` while injecting `kind` whenever directory `fsync` runs on `target_dir` on this thread.
    pub fn with_dir_sync_error_for_test<T>(target_dir: &Path, kind: std::io::ErrorKind, f: impl FnOnce() -> T) -> T {
        let prev = DIR_SYNC_FAULT.with(|slot| slot.borrow_mut().replace((target_dir.to_path_buf(), kind)));
        let _reset = std::mem::DropGuard::new(prev, |prev| {
            DIR_SYNC_FAULT.with(|slot| {
                *slot.borrow_mut() = prev;
            });
        });
        f()
    }
}

#[cfg(any(test, feature = "test-support"))]
use dir_sync_fault::take_injected_dir_sync_error;
#[cfg(any(test, feature = "test-support"))]
pub use dir_sync_fault::with_dir_sync_error_for_test;

fn is_ignorable_dir_sync_error(err: &std::io::Error) -> bool {
    if matches!(err.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported | ErrorKind::PermissionDenied | ErrorKind::IsADirectory) {
        return true;
    }
    #[cfg(unix)]
    if err.raw_os_error() == Some(9) {
        return true;
    }
    #[cfg(windows)]
    if matches!(err.raw_os_error(), Some(1 | 5 | 6 | 50 | 87)) {
        return true;
    }
    false
}

pub(super) fn io_err(context: &str, err: &std::io::Error) -> PlatformError {
    PlatformError::Io { context: context.to_owned(), message: err.to_string() }
}

/// Recursively remove `path` after verifying via `symlink_metadata` that it is a regular,
/// non-symlink directory.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty, a symlink, or not a directory, or
/// [`PlatformError::Io`] if metadata inspection or recursive removal fails.
pub fn remove_dir_all_if_not_symlink(path: &Path) -> Result<(), PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("directory path must not be empty") });
    }
    let meta = std::fs::symlink_metadata(path).map_err(|err| io_err(&format!("inspect directory `{}`", path.display()), &err))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular non-symlink directory", path.display()) });
    }
    std::fs::remove_dir_all(path).map_err(|err| io_err(&format!("remove directory `{}`", path.display()), &err))
}

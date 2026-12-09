//! Filesystem safety primitives: crash-safe atomic writes and bounded regular-file reads.

use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::PlatformError;
use crate::sha256::{Sha256, sha256_bytes};
use crate::sync::{KeyedLockGuard, KeyedLockTable};

pub(crate) static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) const MAX_TEMP_CREATE_ATTEMPTS: usize = 32;

const MAX_SYMLINK_HOPS: usize = 40;

/// Default minimum age (5 minutes) before an orphaned `.{stem}.tmp.{pid}.{seq}` sibling file
/// from a dead/other process is removed by automatic atomic-save cleanup.
pub const DEFAULT_STALE_TEMP_MAX_AGE: Duration = Duration::from_secs(300);

/// Hard age limit for orphaned staging files: past this age a `.tmp.` sibling is removed even when
/// its recorded PID looks alive, because after a reboot the PID is often reused by an unrelated
/// long-lived process (so a liveness probe would keep the orphan forever).
pub const STALE_TEMP_HARD_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(crate) const MAX_AUTO_SWEEP_DIR_ENTRIES: usize = 1024;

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
        let Some((mut file, fd_meta)) = open_nonblocking_regular_file(path, usize::MAX, true)? else {
            return Ok(None);
        };
        let mut hasher = Sha256::new();
        let mut buf = [0_u8; FINGERPRINT_CHUNK_BYTES];
        let mut total_len = 0_u64;
        loop {
            let n = file.read(&mut buf).map_err(|err| io_err(&format!("read file `{}` for fingerprint", path.display()), &err))?;
            if n == 0 {
                break;
            }
            if let Some(chunk) = buf.get(..n) {
                hasher.update(chunk);
                total_len = total_len.saturating_add(u64::try_from(chunk.len()).unwrap_or(0));
            }
        }
        Ok(Some(Self { len: total_len, modified: fd_meta.modified().ok(), identity: file_identity_from_meta(&fd_meta), sha256: hasher.finalize() }))
    }

    /// Return `true` when `actual` on disk still matches this expected fingerprint without
    /// external content modification.
    #[must_use]
    pub fn matches_on_disk(&self, actual: &Self) -> bool {
        self.len == actual.len && self.sha256 == actual.sha256
    }
}

/// Pre-write safety checks enforced by [`write_atomic_guarded`] before staging and renaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtomicWriteGuard {
    /// When `Some`, verify that an existing regular file at the target still matches this
    /// fingerprint before staging and again immediately before rename.
    pub expected_fingerprint: Option<FileFingerprint>,
    /// Refuse overwriting an existing target file whose OS permissions mark it read-only.
    pub refuse_readonly: bool,
}

impl Default for AtomicWriteGuard {
    fn default() -> Self {
        Self { expected_fingerprint: None, refuse_readonly: true }
    }
}

impl AtomicWriteGuard {
    /// Require an existing target file to match `fingerprint` before overwriting.
    #[must_use]
    pub fn with_expected_fingerprint(mut self, fingerprint: Option<FileFingerprint>) -> Self {
        self.expected_fingerprint = fingerprint;
        self
    }

    /// Configure whether existing read-only target files are refused (defaults to `true`).
    #[must_use]
    pub const fn with_refuse_readonly(mut self, refuse_readonly: bool) -> Self {
        self.refuse_readonly = refuse_readonly;
        self
    }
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

/// Guard owning a freshly written, `sync_all`-ed sibling staging file.
///
/// Dropping a [`StagedSibling`] removes the staged file unless the caller either commits it via
/// [`Self::persist_to`] or explicitly takes ownership of its path via [`Self::into_path`].
#[derive(Debug)]
pub struct StagedSibling {
    path: PathBuf,
    armed: bool,
}

impl StagedSibling {
    /// Borrow the filesystem path of the staged sibling file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Disarm automatic cleanup and hand off ownership of the staged file path to the caller.
    ///
    /// Multi-file transactional writers (such as unpacked project saves) use this handoff after
    /// recording the staged path in their own commit/recovery manifest.
    #[must_use]
    pub fn into_path(mut self) -> PathBuf {
        self.armed = false;
        std::mem::take(&mut self.path)
    }

    /// Atomically rename the staged sibling onto `target`, disarming cleanup on success.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] if renaming fails (leaving the staged sibling armed for
    /// cleanup on drop).
    pub fn persist_to(mut self, target: &Path) -> Result<(), PlatformError> {
        std::fs::rename(&self.path, target).map_err(|err| io_err(&format!("rename `{}` to `{}`", self.path.display(), target.display()), &err))?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for StagedSibling {
    fn drop(&mut self) {
        if self.armed && !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Create, write, permission-restore, and `sync_all` an exclusive sibling staging file in `parent`.
///
/// The staged file is named `.{sanitized_stem}.{tag}.{pid}.{seq}`, where `sanitized_stem` keeps
/// up to 48 ASCII alphanumeric / `.` / `-` / `_` characters from `target`'s file name (defaulting
/// to `"file"`). When `existing_perms` is `Some`, Unix creation starts with mode `0o600` before
/// restoring `existing_perms` so replacement writes never expose restricted files under a
/// permissive umask.
///
/// If writing, restoring permissions, or `sync_all` fails, the staged file is removed before
/// returning. On success, the returned [`StagedSibling`] remains armed for cleanup until committed
/// with [`StagedSibling::persist_to`] or explicitly handed off with [`StagedSibling::into_path`].
///
/// # Errors
/// Returns [`PlatformError::Io`] if unique sibling creation is exhausted or if writing, restoring
/// permissions, or syncing fails.
pub fn write_staged_sibling(
    parent: &Path,
    target: &Path,
    tag: &str,
    bytes: &[u8],
    existing_perms: Option<Permissions>,
) -> Result<StagedSibling, PlatformError> {
    let stem = sanitize_sibling_stem(target);
    let safe_tag: String = tag.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_').take(16).collect();
    let effective_tag = if safe_tag.is_empty() { "tmp" } else { safe_tag.as_str() };
    let (mut file, staged_path) = create_unique_sibling_temp(parent, &stem, effective_tag, existing_perms.is_some())?;
    let staged = StagedSibling { path: staged_path, armed: true };

    file.write_all(bytes).map_err(|err| io_err(&format!("write temp file `{}`", staged.path.display()), &err))?;
    if let Some(perms) = existing_perms {
        file.set_permissions(perms).map_err(|err| io_err(&format!("set permissions on temp file `{}`", staged.path.display()), &err))?;
    }
    file.sync_all().map_err(|err| io_err(&format!("sync temp file `{}`", staged.path.display()), &err))?;
    drop(file);
    Ok(staged)
}

/// Atomically write `bytes` to `path` using a unique sibling temp file, `sync_all`, and `rename`.
///
/// Refuses overwriting existing read-only files (`CB-181`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `path` has no target file name or is non-regular,
/// [`PlatformError::ReadOnlyTarget`] if an existing target file is read-only, or
/// [`PlatformError::Io`] if creating, writing, syncing, or renaming the temp file fails.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    let _ = write_atomic_guarded(path, bytes, &AtomicWriteGuard::default())?;
    Ok(())
}

/// Atomically write `bytes` to `path` while enforcing `guard` (read-only target refusal and
/// optional expected [`FileFingerprint`] check), returning the new post-write [`FileFingerprint`].
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `path` has no target file name or is non-regular,
/// [`PlatformError::ReadOnlyTarget`] if `guard.refuse_readonly` is `true` and the existing target
/// is read-only, [`PlatformError::ModifiedExternally`] if `guard.expected_fingerprint` does not
/// match the existing file on disk, or [`PlatformError::Io`] on I/O failure.
pub fn write_atomic_guarded(path: &Path, bytes: &[u8], guard: &AtomicWriteGuard) -> Result<FileFingerprint, PlatformError> {
    write_atomic_guarded_with_hook(path, bytes, guard, |_| Ok(()))
}

/// Atomically write `bytes` to `path`, invoking `before_rename(&temp_path)` after `sync_all()`
/// and before `rename`.
///
/// If any step (including `before_rename`) returns an error, the sibling temp file is removed so
/// zero partial or temporary files remain and any existing file at `path` is left untouched.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `path` has no target file name,
/// [`PlatformError::ReadOnlyTarget`] if an existing target file is read-only, or
/// [`PlatformError::Io`] if any I/O operation or `before_rename` fails.
pub fn write_atomic_with_hook<F>(path: &Path, bytes: &[u8], before_rename: F) -> Result<(), PlatformError>
where
    F: FnOnce(&Path) -> Result<(), std::io::Error>,
{
    let _ = write_atomic_guarded_with_hook(path, bytes, &AtomicWriteGuard::default(), before_rename)?;
    Ok(())
}

/// Atomically write `bytes` to `path` while enforcing `guard` and invoking `before_rename` after
/// `sync_all()` and before `rename`, returning the post-write [`FileFingerprint`].
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`], [`PlatformError::ReadOnlyTarget`],
/// [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`].
pub fn write_atomic_guarded_with_hook<F>(
    path: &Path,
    bytes: &[u8],
    guard: &AtomicWriteGuard,
    before_rename: F,
) -> Result<FileFingerprint, PlatformError>
where
    F: FnOnce(&Path) -> Result<(), std::io::Error>,
{
    let _ = validate_target_path(path)?;
    let (resolved_target, existing_perms) = resolve_atomic_target(path, guard.refuse_readonly)?;
    if let Some(expected) = guard.expected_fingerprint.as_ref()
        && let Some(actual) = FileFingerprint::capture(&resolved_target)?
        && !expected.matches_on_disk(&actual)
    {
        return Err(PlatformError::ModifiedExternally { path: resolved_target.display().to_string() });
    }
    let parent = validate_target_path(&resolved_target)?;
    let had_existing = existing_perms.is_some();
    let staged = write_staged_sibling(parent, &resolved_target, "tmp", bytes, existing_perms)?;
    if had_existing {
        preserve_macos_metadata_best_effort(&resolved_target, staged.path());
    }

    before_rename(staged.path()).map_err(|err| io_err(&format!("pre-rename hook for `{}`", resolved_target.display()), &err))?;

    let _write_lock = acquire_path_write_lock(&resolved_target)?;
    if guard.refuse_readonly
        && let Ok(meta) = std::fs::metadata(&resolved_target)
        && meta.permissions().readonly()
    {
        return Err(PlatformError::ReadOnlyTarget { path: resolved_target.display().to_string() });
    }
    if let Some(expected) = guard.expected_fingerprint.as_ref()
        && let Some(actual) = FileFingerprint::capture(&resolved_target)?
        && !expected.matches_on_disk(&actual)
    {
        return Err(PlatformError::ModifiedExternally { path: resolved_target.display().to_string() });
    }
    staged.persist_to(&resolved_target)?;

    sync_dir(parent)?;
    let post_meta =
        std::fs::metadata(&resolved_target).map_err(|err| io_err(&format!("inspect saved file `{}`", resolved_target.display()), &err))?;
    drop(_write_lock);

    // Best-effort cleanup of stale orphaned `.{stem}.tmp.{pid}.{seq}` siblings left behind by
    // prior hard crashes (SIGKILL/power loss) for the same target stem.
    let stem = sanitize_sibling_stem(&resolved_target);
    let _ = sweep_stale_temp_files_inner(parent, Some(&stem), DEFAULT_STALE_TEMP_MAX_AGE, MAX_AUTO_SWEEP_DIR_ENTRIES);
    Ok(FileFingerprint::from_metadata_and_bytes(&post_meta, bytes))
}

const DEFAULT_WRITE_LOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// RAII guard holding both the in-process keyed write lock and the cross-process OS advisory
/// file lock for a canonicalized filesystem path (`CB-268`, `CB-269`, `CB-304`, `CB-307`).
#[derive(Debug)]
pub struct PathWriteLockGuard {
    // Field order is load-bearing: release the OS advisory lock before dropping `_in_process` so
    // waiting threads in this process wake only after the OS flock has been unlocked.
    os_lock: Option<File>,
    _in_process: KeyedLockGuard<'static>,
}

impl Drop for PathWriteLockGuard {
    fn drop(&mut self) {
        if let Some(file) = self.os_lock.take() {
            let _ = file.unlock();
            drop(file);
        }
    }
}

fn canonicalize_for_lock_key(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(canon) = std::fs::canonicalize(&abs) {
        return canon;
    }
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur: &Path = &abs;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent.as_os_str().is_empty() {
            break;
        }
        if let Ok(mut canon_parent) = std::fs::canonicalize(parent) {
            for part in tail.into_iter().rev() {
                canon_parent.push(part);
            }
            return canon_parent;
        }
        cur = parent;
    }
    abs
}

pub(crate) fn target_write_lock_key(resolved_target: &Path) -> [u8; 32] {
    let path_for_key = canonicalize_for_lock_key(resolved_target);
    sha256_bytes(path_for_key.as_os_str().as_encoded_bytes())
}

fn hex_digest_lower(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in digest {
        out.push(char::from(HEX.get(usize::from(b >> 4)).copied().unwrap_or(b'0')));
        out.push(char::from(HEX.get(usize::from(b & 0x0f)).copied().unwrap_or(b'0')));
    }
    out
}

#[cfg(unix)]
fn resolve_unix_write_lock_dir_with_env(env_get: &impl Fn(&str) -> Option<std::ffi::OsString>, temp_dir: &Path) -> Result<PathBuf, PlatformError> {
    let uid = crate::private_fs::current_unix_uid()?;
    let base_root = if let Some(raw_xdg_rt) = env_get("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_dir = PathBuf::from(raw_xdg_rt);
        if crate::private_fs::verify_unix_dir(&rt_dir, uid, "XDG_RUNTIME_DIR", true, 0o077).is_ok() {
            rt_dir.join("curvebook")
        } else {
            temp_dir.join(format!("curvebook-uid-{uid}"))
        }
    } else {
        temp_dir.join(format!("curvebook-uid-{uid}"))
    };
    crate::private_fs::ensure_unix_strict_private_dir(&base_root, uid, "per-user write-lock root")?;
    let lock_dir = base_root.join("write-locks");
    crate::private_fs::ensure_unix_strict_private_dir(&lock_dir, uid, "per-user write-lock directory")?;
    Ok(lock_dir)
}

fn resolve_write_lock_dir() -> Result<PathBuf, PlatformError> {
    #[cfg(unix)]
    {
        resolve_unix_write_lock_dir_with_env(&|key| std::env::var_os(key), &std::env::temp_dir())
    }

    #[cfg(windows)]
    {
        let lock_dir = std::env::temp_dir().join("curvebook-write-locks");
        match std::fs::symlink_metadata(&lock_dir) {
            Ok(meta) => {
                if crate::private_fs::is_unsafe_symlink_or_reparse(&meta) || !meta.is_dir() {
                    return Err(PlatformError::InvalidPath {
                        reason: format!("refusing unsafe symlink, reparse-point, or non-directory write-lock directory `{}`", lock_dir.display()),
                    });
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                match std::fs::create_dir(&lock_dir) {
                    Ok(()) => {}
                    Err(create_err) if create_err.kind() == ErrorKind::AlreadyExists => {}
                    Err(create_err) => {
                        return Err(io_err(&format!("create write-lock directory `{}`", lock_dir.display()), &create_err));
                    }
                }
                let meta = std::fs::symlink_metadata(&lock_dir)
                    .map_err(|e| io_err(&format!("inspect write-lock directory `{}`", lock_dir.display()), &e))?;
                if crate::private_fs::is_unsafe_symlink_or_reparse(&meta) || !meta.is_dir() {
                    return Err(PlatformError::InvalidPath {
                        reason: format!("refusing unsafe symlink, reparse-point, or non-directory write-lock directory `{}`", lock_dir.display()),
                    });
                }
            }
            Err(err) => return Err(io_err(&format!("inspect write-lock directory `{}`", lock_dir.display()), &err)),
        }
        Ok(lock_dir)
    }

    #[cfg(not(any(unix, windows)))]
    {
        let lock_dir = std::env::temp_dir().join("curvebook-write-locks");
        std::fs::create_dir_all(&lock_dir).map_err(|err| io_err(&format!("create write-lock directory `{}`", lock_dir.display()), &err))?;
        Ok(lock_dir)
    }
}

pub(crate) fn open_verified_lock_file_in(lock_dir: &Path, file_name: &str) -> Result<File, PlatformError> {
    #[cfg(feature = "confined-fs")]
    {
        #[cfg(unix)]
        let confined = {
            let uid = crate::private_fs::current_unix_uid()?;
            let lmeta =
                std::fs::symlink_metadata(lock_dir).map_err(|err| io_err(&format!("inspect write-lock directory `{}`", lock_dir.display()), &err))?;
            if lmeta.file_type().is_symlink() || !lmeta.is_dir() {
                return Err(PlatformError::InvalidPath {
                    reason: format!("refusing unsafe symlink or non-directory write-lock directory `{}`", lock_dir.display()),
                });
            }
            let dir = crate::confined_fs::ConfinedDir::open_ambient(lock_dir)?;
            dir.verify_unix_dir_handle(uid, 0o077, Some((lmeta.dev(), lmeta.ino())), "per-user write-lock directory")?;
            dir
        };
        #[cfg(not(unix))]
        let confined = crate::confined_fs::ConfinedDir::open_ambient(lock_dir)?;
        confined.open_lock_file(file_name)
    }

    #[cfg(not(feature = "confined-fs"))]
    {
        #[cfg(unix)]
        {
            let expected_uid = crate::private_fs::current_unix_uid()?;
            crate::private_fs::verify_unix_dir(lock_dir, expected_uid, "per-user write-lock directory", true, 0o077)?;
        }
        let lock_path = lock_dir.join(file_name);
        match std::fs::symlink_metadata(&lock_path) {
            Ok(meta) if crate::private_fs::is_unsafe_symlink_or_reparse(&meta) || !meta.file_type().is_file() => {
                return Err(PlatformError::InvalidPath {
                    reason: format!("refusing unsafe symlink or non-regular write lock file `{}`", lock_path.display()),
                });
            }
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(io_err(&format!("inspect write lock file `{}`", lock_path.display()), &err)),
        }
        let mut opts = OpenOptions::new();
        opts.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            opts.mode(0o600);
            if let Some(flag) = unix_o_nofollow() {
                opts.custom_flags(flag);
            }
        }
        let file = opts.open(&lock_path).map_err(|err| {
            if is_unix_eloop(&err) {
                PlatformError::InvalidPath { reason: format!("refusing unsafe symlink write lock file `{}`", lock_path.display()) }
            } else {
                io_err(&format!("open write lock file `{}`", lock_path.display()), &err)
            }
        })?;
        let fmeta = file.metadata().map_err(|err| io_err(&format!("inspect write lock file `{}`", lock_path.display()), &err))?;
        if !fmeta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("refusing non-regular write lock file `{}`", lock_path.display()) });
        }
        #[cfg(unix)]
        {
            let expected_uid = crate::private_fs::current_unix_uid()?;
            if fmeta.uid() != expected_uid || (fmeta.mode() & 0o077) != 0 {
                return Err(PlatformError::InvalidPath {
                    reason: format!(
                        "refusing write lock file `{}` (uid {}, mode {:04o}; expected uid {expected_uid}, mode 0600)",
                        lock_path.display(),
                        fmeta.uid(),
                        fmeta.mode() & 0o777
                    ),
                });
            }
        }
        #[cfg(windows)]
        if crate::private_fs::is_unsafe_symlink_or_reparse(&fmeta) {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing symlink or reparse-point write lock file `{}`", lock_path.display()),
            });
        }
        Ok(file)
    }
}

pub(crate) fn acquire_os_flock_with_timeout(file: &File, display_path: &Path, timeout: Duration) -> Result<bool, PlatformError> {
    let started = Instant::now();
    let deadline = started.checked_add(timeout);
    let mut backoff = Duration::from_millis(2);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(true),
            Err(std::fs::TryLockError::WouldBlock) => {
                let remaining = match deadline {
                    Some(end) => end.saturating_duration_since(Instant::now()),
                    None => timeout,
                };
                if remaining.is_zero() {
                    return Err(PlatformError::Io {
                        context: format!("acquire OS write lock `{}`", display_path.display()),
                        message: format!("timed out waiting {}ms for exclusive file lock", started.elapsed().as_millis()),
                    });
                }
                std::thread::sleep(backoff.min(remaining));
                backoff = backoff.saturating_mul(2).min(Duration::from_millis(25));
            }
            Err(std::fs::TryLockError::Error(err)) if err.kind() == ErrorKind::Unsupported => return Ok(false),
            Err(std::fs::TryLockError::Error(err)) => {
                return Err(io_err(&format!("acquire OS write lock `{}`", display_path.display()), &err));
            }
        }
    }
}

/// Acquire an exclusive in-process and cross-process advisory write lock for `path`.
///
/// The lock key canonicalizes the deepest existing ancestor and rejoins non-existent tail
/// components so pre-creation and post-creation writes across symlinked ancestors serialize on
/// the same key (`CB-269`). OS advisory lockfiles live inside a UID-verified `0o700` per-user
/// directory (not shared `/tmp/curvebook-write-locks`) and use bounded `File::try_lock()` polling
/// (`CB-304`) with a leak-free, unstriped in-process [`KeyedLockTable`] (`CB-307`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `path` is empty or the per-user lock directory/file
/// fails ownership/symlink/mode checks, or [`PlatformError::Io`] on deadlock, timeout, or OS I/O
/// failure.
pub fn acquire_path_write_lock(path: &Path) -> Result<PathWriteLockGuard, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("write lock target path must not be empty") });
    }
    static LOCK_TABLE: OnceLock<KeyedLockTable> = OnceLock::new();
    let key = target_write_lock_key(path);
    let table = LOCK_TABLE.get_or_init(|| KeyedLockTable::new("platform.path_write_lock"));
    let in_process = table
        .lock_with_timeout(key, DEFAULT_WRITE_LOCK_TIMEOUT)
        .map_err(|err| PlatformError::Io { context: format!("acquire write lock for `{}`", path.display()), message: err.to_string() })?;

    let lock_dir = resolve_write_lock_dir()?;
    let lock_file_name = format!("{}.lock", hex_digest_lower(&key));
    let lock_path = lock_dir.join(&lock_file_name);
    let file = open_verified_lock_file_in(&lock_dir, &lock_file_name)?;
    let os_lock = if acquire_os_flock_with_timeout(&file, &lock_path, DEFAULT_WRITE_LOCK_TIMEOUT)? { Some(file) } else { None };

    Ok(PathWriteLockGuard { os_lock, _in_process: in_process })
}

#[cfg(target_os = "macos")]
fn preserve_macos_metadata_best_effort(src: &Path, dst: &Path) {
    let Some(src_str) = src.to_str() else {
        return;
    };
    let Some(dst_str) = dst.to_str() else {
        return;
    };
    let xattr_bin = "/usr/bin/xattr";
    if Path::new(xattr_bin).exists()
        && let Ok(list_out) = crate::process::ProcessCommand::new(xattr_bin)
            .args([src_str])
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .wall_timeout(Duration::from_secs(5))
            .idle_timeout(Duration::from_secs(5))
            .run()
        && list_out.success
    {
        let stdout = String::from_utf8_lossy(&list_out.stdout);
        for attr in stdout.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if matches!(attr, "com.apple.quarantine" | "com.apple.provenance") {
                continue;
            }
            let Ok(read_out) = crate::process::ProcessCommand::new(xattr_bin)
                .args(["-px", attr, src_str])
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .wall_timeout(Duration::from_secs(5))
                .idle_timeout(Duration::from_secs(5))
                .run()
            else {
                continue;
            };
            if !read_out.success {
                continue;
            }
            let hex: String = String::from_utf8_lossy(&read_out.stdout).chars().filter(char::is_ascii_hexdigit).collect();
            let _ = crate::process::ProcessCommand::new(xattr_bin)
                .args(["-wx", attr, &hex, dst_str])
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .wall_timeout(Duration::from_secs(5))
                .idle_timeout(Duration::from_secs(5))
                .run();
        }
    }

    // Best-effort ACL preservation via `ls -led` + `chmod +a`.
    let ls_bin = "/bin/ls";
    let chmod_bin = "/bin/chmod";
    if Path::new(ls_bin).exists()
        && Path::new(chmod_bin).exists()
        && let Ok(ls_out) = crate::process::ProcessCommand::new(ls_bin)
            .args(["-led", "--", src_str])
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .wall_timeout(Duration::from_secs(5))
            .idle_timeout(Duration::from_secs(5))
            .run()
        && ls_out.success
    {
        let stdout = String::from_utf8_lossy(&ls_out.stdout);
        for line in stdout.lines().skip(1) {
            let trimmed = line.trim();
            let Some((idx_part, rest)) = trimmed.split_once(':') else {
                continue;
            };
            if idx_part.is_empty() || !idx_part.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let entry = rest.trim();
            if entry.is_empty() {
                continue;
            }
            // Convert `group:everyone deny delete` / `user:alice allow ...` to `chmod +a` syntax.
            let chmod_entry = if let Some(after) = entry.strip_prefix("group:") {
                format!("group:{after}")
            } else if let Some(after) = entry.strip_prefix("user:") {
                format!("user:{after}")
            } else {
                entry.to_owned()
            };
            let _ = crate::process::ProcessCommand::new(chmod_bin)
                .args(["+a", &chmod_entry, dst_str])
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .wall_timeout(Duration::from_secs(5))
                .idle_timeout(Duration::from_secs(5))
                .run();
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn preserve_macos_metadata_best_effort(_src: &Path, _dst: &Path) {}

fn resolve_atomic_target(path: &Path, refuse_readonly: bool) -> Result<(PathBuf, Option<Permissions>), PlatformError> {
    let lmeta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok((path.to_path_buf(), None)),
        Err(err) => return Err(io_err(&format!("inspect target `{}`", path.display()), &err)),
    };
    if !lmeta.file_type().is_symlink() {
        if !lmeta.file_type().is_file() {
            return Err(PlatformError::InvalidPath { reason: format!("target path `{}` exists and is not a regular file", path.display()) });
        }
        let perms = lmeta.permissions();
        if refuse_readonly && perms.readonly() {
            return Err(PlatformError::ReadOnlyTarget { path: path.display().to_string() });
        }
        return Ok((path.to_path_buf(), Some(perms)));
    }
    resolve_symlink_target(path, refuse_readonly)
}

fn resolve_symlink_target(path: &Path, refuse_readonly: bool) -> Result<(PathBuf, Option<Permissions>), PlatformError> {
    match std::fs::metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(PlatformError::InvalidPath { reason: format!("target path `{}` resolves to a non-regular file", path.display()) });
            }
            let perms = meta.permissions();
            if refuse_readonly && perms.readonly() {
                return Err(PlatformError::ReadOnlyTarget { path: path.display().to_string() });
            }
            let canonical = std::fs::canonicalize(path).map_err(|err| io_err(&format!("canonicalize symlink `{}`", path.display()), &err))?;
            Ok((canonical, Some(perms)))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let mut current = path.to_path_buf();
            for _ in 0..MAX_SYMLINK_HOPS {
                match std::fs::symlink_metadata(&current) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        let target =
                            std::fs::read_link(&current).map_err(|read_err| io_err(&format!("read symlink `{}`", current.display()), &read_err))?;
                        current = if target.is_relative() { resolve_parent_dir(&current).join(target) } else { target };
                    }
                    Ok(meta) if !meta.file_type().is_file() => {
                        return Err(PlatformError::InvalidPath {
                            reason: format!("target path `{}` resolves to a non-regular file", current.display()),
                        });
                    }
                    Ok(meta) => {
                        let perms = meta.permissions();
                        if refuse_readonly && perms.readonly() {
                            return Err(PlatformError::ReadOnlyTarget { path: current.display().to_string() });
                        }
                        return Ok((current, Some(perms)));
                    }
                    Err(not_found) if not_found.kind() == ErrorKind::NotFound => return Ok((current, None)),
                    Err(other) => return Err(io_err(&format!("inspect symlink target `{}`", current.display()), &other)),
                }
            }
            Err(PlatformError::Io {
                context: format!("resolve symlink `{}`", path.display()),
                message: String::from("too many levels of symbolic links"),
            })
        }
        Err(err) => Err(io_err(&format!("inspect symlink target `{}`", path.display()), &err)),
    }
}

fn validate_target_path(path: &Path) -> Result<&Path, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("target path must not be empty") });
    }
    if path.file_name().is_none() {
        return Err(PlatformError::InvalidPath { reason: format!("target path `{}` has no file name", path.display()) });
    }
    Ok(resolve_parent_dir(path))
}

pub(crate) fn sanitize_sibling_stem(target: &Path) -> String {
    let sanitized: String = target
        .file_name()
        .map(|name| {
            name.to_string_lossy().chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '-' || *ch == '_').take(48).collect()
        })
        .unwrap_or_default();
    if sanitized.is_empty() { String::from("file") } else { sanitized }
}

fn resolve_parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

fn create_unique_sibling_temp(parent: &Path, stem: &str, tag: &str, restrict_mode: bool) -> Result<(File, PathBuf), PlatformError> {
    let pid = std::process::id();
    for _ in 0..MAX_TEMP_CREATE_ATTEMPTS {
        let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = parent.join(format!(".{stem}.{tag}.{pid}.{seq}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if restrict_mode {
            // Avoid briefly exposing restricted file contents under a permissive umask before chmod.
            opts.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = restrict_mode;
        match opts.open(&tmp_path) {
            Ok(file) => return Ok((file, tmp_path)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(io_err(&format!("create temp file `{}`", tmp_path.display()), &err)),
        }
    }
    Err(PlatformError::Io {
        context: format!("create temp file in `{}`", parent.display()),
        message: String::from("exhausted unique sibling temp-file attempts"),
    })
}

/// Remove orphaned `.{stem}.tmp.{pid}.{seq}` staging files in `dir` that were left behind by a
/// hard crash (`SIGKILL` / power loss) between temp creation and atomic rename.
///
/// Safety guarantees against racing active writers:
/// - Only regular files (never symlinks or directories, verified via `symlink_metadata`) matching
///   the exact `.{stem}.tmp.{pid}.{seq}` naming pattern are considered.
/// - Files owned by the current process (`pid == std::process::id()`) are never removed.
/// - A candidate is removed only when its PID is *proven* absent. If liveness cannot be determined
///   (non-Unix targets, no `kill` binary, probe spawn failure/timeout) or the PID is alive (or
///   `EPERM`), the file is skipped.
/// - Exception: files older than [`STALE_TEMP_HARD_MAX_AGE`] (7 days) are removed regardless of
///   PID liveness, since a PID recorded before a reboot is typically reused by an unrelated process.
/// - Every candidate must have a modification timestamp at least `max_age` in the past.
///
/// Returns the number of stale temp files removed.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `dir` is empty or not a directory, or
/// [`PlatformError::Io`] if reading `dir` fails.
pub fn sweep_stale_temp_files(dir: &Path, max_age: Duration) -> Result<usize, PlatformError> {
    if dir.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("directory path must not be empty") });
    }
    let meta = std::fs::metadata(dir).map_err(|err| io_err(&format!("inspect directory `{}`", dir.display()), &err))?;
    if !meta.is_dir() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a directory", dir.display()) });
    }
    sweep_stale_temp_files_inner(dir, None, max_age, usize::MAX)
}

pub(crate) fn parse_sibling_temp_name(file_name: &str) -> Option<(&str, &str, u32, u64)> {
    let rest = file_name.strip_prefix('.')?;
    let (before_seq, seq_str) = rest.rsplit_once('.')?;
    let (before_pid, pid_str) = before_seq.rsplit_once('.')?;
    let (stem, tag) = before_pid.rsplit_once('.')?;
    if stem.is_empty() || tag.is_empty() {
        return None;
    }
    let pid: u32 = pid_str.parse().ok()?;
    let seq: u64 = seq_str.parse().ok()?;
    if pid == 0 || seq == 0 {
        return None;
    }
    Some((stem, tag, pid, seq))
}

#[cfg(unix)]
pub(crate) fn is_pid_alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() {
        return Some(true);
    }
    if Path::new("/proc/self").is_dir() {
        return Some(Path::new(&format!("/proc/{pid}")).exists());
    }
    let pid_str = pid.to_string();
    for bin in ["/bin/kill", "/usr/bin/kill", "/run/current-system/sw/bin/kill", "/run/current-system/profile/bin/kill"] {
        if !Path::new(bin).exists() {
            continue;
        }
        // Bounded, cleaned-environment probe via the crate's process helper.
        let result = crate::process::ProcessCommand::new(bin)
            .args(["-0", "--", &pid_str])
            .env("LC_ALL", "C")
            .env("LANG", "C")
            // Generous bound: a heavily loaded host can take seconds to spawn `kill`, and a timeout
            // only makes the sweep keep the file (fail safe), never delete it.
            .wall_timeout(Duration::from_secs(10))
            .idle_timeout(Duration::from_secs(10))
            .run();
        match result {
            Ok(out) => {
                if out.success {
                    return Some(true);
                }
                let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
                // Distinguish definite ESRCH ("no such process") from EPERM (another user's live PID).
                if stderr.contains("no such process") {
                    return Some(false);
                }
                return Some(true);
            }
            Err(PlatformError::ProgramNotFound { .. }) => continue,
            Err(_) => return None,
        }
    }
    None
}

#[cfg(not(unix))]
pub(crate) fn is_pid_alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() { Some(true) } else { None }
}

fn sweep_stale_temp_files_inner(dir: &Path, stem_filter: Option<&str>, max_age: Duration, max_entries: usize) -> Result<usize, PlatformError> {
    sweep_stale_temp_files_with(dir, stem_filter, max_age, max_entries, &is_pid_alive)
}

/// Sweep implementation with an injectable PID-liveness probe (test seam).
fn sweep_stale_temp_files_with(
    dir: &Path,
    stem_filter: Option<&str>,
    max_age: Duration,
    max_entries: usize,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> Result<usize, PlatformError> {
    let entries = std::fs::read_dir(dir).map_err(|err| io_err(&format!("read directory `{}`", dir.display()), &err))?;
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
        let Some((stem, tag, pid, _seq)) = parse_sibling_temp_name(name) else {
            continue;
        };
        if tag != "tmp" || pid == current_pid {
            continue;
        }
        if let Some(expected_stem) = stem_filter
            && stem != expected_stem
        {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(elapsed) = now.duration_since(modified) else {
            continue;
        };
        if elapsed < max_age {
            continue;
        }
        // Delete only when the owner is proven dead, unless the file is past the hard age limit.
        if elapsed < STALE_TEMP_HARD_MAX_AGE && pid_alive(pid) != Some(false) {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}

/// Read all bytes from an existing regular file at `path`, enforcing a hard `max_bytes` cap.
///
/// Inspects file metadata before opening, opens with `O_NONBLOCK` on Unix so a concurrent TOCTOU
/// swap to a FIFO cannot block `open(2)`, re-validates the open descriptor's metadata (`fstat`),
/// and reads through [`Read::take`] capped at `max_bytes + 1`.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or does not refer to a regular
/// file, [`PlatformError::FileTooLarge`] when the file size exceeds `max_bytes`, or
/// [`PlatformError::Io`] on OS inspection, open, or read failure.
pub fn read_regular_file_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>, PlatformError> {
    let Some((bytes, _)) = read_regular_file_inner(path, max_bytes, false)? else {
        return Err(PlatformError::Io { context: format!("inspect file `{}`", path.display()), message: String::from("file not found") });
    };
    Ok(bytes)
}

/// Read all bytes from an existing regular file at `path`, enforcing a hard `max_bytes` cap, and
/// derive a [`FileFingerprint`] from the exact opened descriptor metadata and bytes read in a
/// single pass (`R30.13`, `AUD-05`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or does not refer to a regular
/// file, [`PlatformError::FileTooLarge`] when the file size exceeds `max_bytes`, or
/// [`PlatformError::Io`] on OS inspection, open, or read failure.
pub fn read_regular_file_bytes_with_fingerprint(path: &Path, max_bytes: usize) -> Result<(Vec<u8>, FileFingerprint), PlatformError> {
    let Some((bytes, fd_meta)) = read_regular_file_inner(path, max_bytes, false)? else {
        return Err(PlatformError::Io { context: format!("inspect file `{}`", path.display()), message: String::from("file not found") });
    };
    let fingerprint = FileFingerprint::from_metadata_and_bytes(&fd_meta, &bytes);
    Ok((bytes, fingerprint))
}

/// Read all bytes from `path` if it exists, deriving a [`FileFingerprint`] from the exact opened
/// descriptor metadata and bytes read in a single pass.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or non-regular,
/// [`PlatformError::FileTooLarge`] when size exceeds `max_bytes`, or [`PlatformError::Io`] on
/// non-`NotFound` OS failures.
pub fn read_regular_file_bytes_with_fingerprint_if_exists(
    path: &Path,
    max_bytes: usize,
) -> Result<Option<(Vec<u8>, FileFingerprint)>, PlatformError> {
    Ok(read_regular_file_inner(path, max_bytes, true)?.map(|(bytes, fd_meta)| {
        let fingerprint = FileFingerprint::from_metadata_and_bytes(&fd_meta, &bytes);
        (bytes, fingerprint)
    }))
}

/// Open an existing regular file for reading (e.g. to pass a read-only descriptor to an OS portal).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or does not refer to a regular file,
/// or [`PlatformError::Io`] on OS open/metadata failure.
pub fn open_regular_file_readonly(path: &Path) -> Result<File, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("target path must not be empty") });
    }
    let file = File::open(path).map_err(|err| io_err(&format!("open file `{}`", path.display()), &err))?;
    let meta = file.metadata().map_err(|err| io_err(&format!("inspect file `{}`", path.display()), &err))?;
    if !meta.file_type().is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("target path `{}` is not a regular file", path.display()) });
    }
    Ok(file)
}

/// Open an existing regular file for reading while enforcing a hard `max_bytes` cap without
/// buffering the file contents into memory.
///
/// Inspects file metadata before opening, opens with `O_NONBLOCK` on Unix so a concurrent TOCTOU
/// swap to a FIFO cannot block `open(2)`, re-validates the open descriptor's metadata (`fstat`),
/// and returns `(file, byte_len)`.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or does not refer to a regular
/// file, [`PlatformError::FileTooLarge`] when the file size exceeds `max_bytes`, or
/// [`PlatformError::Io`] on OS inspection or open failure.
pub fn open_regular_file_bounded(path: &Path, max_bytes: usize) -> Result<(File, u64), PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("file path must not be empty") });
    }
    let pre_meta = std::fs::metadata(path).map_err(|err| io_err(&format!("inspect file `{}`", path.display()), &err))?;
    validate_regular_file_meta(path, &pre_meta, max_bytes)?;
    let Some((file, fd_meta)) = open_nonblocking_regular_file(path, max_bytes, false)? else {
        return Err(PlatformError::Io { context: format!("inspect file `{}`", path.display()), message: String::from("file not found") });
    };
    Ok((file, fd_meta.len()))
}

/// Read all bytes from `path` if it exists, enforcing regular-file and `max_bytes` checks.
///
/// Returns `Ok(None)` when `path` does not exist. Non-regular files (directories, FIFOs,
/// character/block devices, sockets) and oversized files return explicit errors without blocking
/// or unbounded allocation. On Unix, `open(2)` uses `O_NONBLOCK` prior to `fstat` validation so
/// TOCTOU swaps to a FIFO return an error immediately instead of hanging.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or non-regular,
/// [`PlatformError::FileTooLarge`] when size exceeds `max_bytes`, or [`PlatformError::Io`] on
/// non-`NotFound` OS failures.
pub fn read_regular_file_bytes_if_exists(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
    Ok(read_regular_file_inner(path, max_bytes, true)?.map(|(bytes, _)| bytes))
}

/// Read valid UTF-8 text from an existing regular file at `path`, bounded by `max_bytes`.
///
/// # Errors
/// Returns the same errors as [`read_regular_file_bytes`], or [`PlatformError::Io`] if the file
/// content is not valid UTF-8.
pub fn read_regular_file_utf8(path: &Path, max_bytes: usize) -> Result<String, PlatformError> {
    let bytes = read_regular_file_bytes(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|err| PlatformError::Io { context: format!("decode UTF-8 file `{}`", path.display()), message: err.to_string() })
}

/// Target-exact `O_NONBLOCK` flag for safe `OpenOptionsExt::custom_flags` without `unsafe` or
/// extra crate dependencies.
#[cfg(unix)]
pub(crate) const fn unix_o_nonblock() -> Option<i32> {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        Some(0x0004)
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "arm",
            target_arch = "aarch64",
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "powerpc",
            target_arch = "powerpc64",
            target_arch = "s390x",
            target_arch = "loongarch64"
        )
    ))]
    {
        Some(0x0800)
    }
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "mips", target_arch = "mips64")))]
    {
        Some(0x0080)
    }
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "sparc", target_arch = "sparc64")))]
    {
        Some(0x4000)
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        all(
            any(target_os = "linux", target_os = "android"),
            any(
                target_arch = "x86",
                target_arch = "x86_64",
                target_arch = "arm",
                target_arch = "aarch64",
                target_arch = "riscv32",
                target_arch = "riscv64",
                target_arch = "powerpc",
                target_arch = "powerpc64",
                target_arch = "s390x",
                target_arch = "loongarch64",
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "sparc",
                target_arch = "sparc64"
            )
        )
    )))]
    {
        None
    }
}

/// Target-exact `O_NOFOLLOW` flag for safe `OpenOptionsExt::custom_flags` without `unsafe` or
/// extra crate dependencies (`CB-304`, `CB-305`).
#[cfg(unix)]
pub(crate) const fn unix_o_nofollow() -> Option<i32> {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        Some(0x0100)
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(target_arch = "arm", target_arch = "aarch64", target_arch = "powerpc", target_arch = "powerpc64")
    ))]
    {
        Some(0x0001_0000)
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "s390x",
            target_arch = "loongarch64",
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        )
    ))]
    {
        Some(0x0002_0000)
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        all(
            any(target_os = "linux", target_os = "android"),
            any(
                target_arch = "x86",
                target_arch = "x86_64",
                target_arch = "arm",
                target_arch = "aarch64",
                target_arch = "riscv32",
                target_arch = "riscv64",
                target_arch = "powerpc",
                target_arch = "powerpc64",
                target_arch = "s390x",
                target_arch = "loongarch64",
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "sparc",
                target_arch = "sparc64"
            )
        )
    )))]
    {
        None
    }
}

/// Return `true` if `err` is Unix `ELOOP` (for example from `O_NOFOLLOW` hitting a symlink).
pub(crate) fn is_unix_eloop(err: &std::io::Error) -> bool {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        err.raw_os_error() == Some(62)
    }
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "mips", target_arch = "mips64")))]
    {
        err.raw_os_error() == Some(90)
    }
    #[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "sparc", target_arch = "sparc64")))]
    {
        err.raw_os_error() == Some(62)
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        not(any(target_arch = "mips", target_arch = "mips64", target_arch = "sparc", target_arch = "sparc64"))
    ))]
    {
        err.raw_os_error() == Some(40)
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        let _ = err;
        false
    }
}

fn open_nonblocking_regular_file(path: &Path, max_bytes: usize, allow_missing: bool) -> Result<Option<(File, Metadata)>, PlatformError> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    if let Some(flag) = unix_o_nonblock() {
        opts.custom_flags(flag);
    }
    let file = match opts.open(path) {
        Ok(file) => file,
        Err(err) if allow_missing && err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("open file `{}`", path.display()), &err)),
    };
    let fd_meta = file.metadata().map_err(|err| io_err(&format!("inspect open file `{}`", path.display()), &err))?;
    validate_regular_file_meta(path, &fd_meta, max_bytes)?;
    Ok(Some((file, fd_meta)))
}

fn read_regular_file_inner(path: &Path, max_bytes: usize, allow_missing: bool) -> Result<Option<(Vec<u8>, Metadata)>, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("file path must not be empty") });
    }
    let pre_meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if allow_missing && err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("inspect file `{}`", path.display()), &err)),
    };
    validate_regular_file_meta(path, &pre_meta, max_bytes)?;

    let Some((file, fd_meta)) = open_nonblocking_regular_file(path, max_bytes, allow_missing)? else {
        return Ok(None);
    };

    let reserve = usize::try_from(fd_meta.len()).unwrap_or(0).min(max_bytes);
    let mut bytes = Vec::with_capacity(reserve);
    let read_cap = u64::try_from(max_bytes).unwrap_or(u64::MAX).saturating_add(1);
    file.take(read_cap).read_to_end(&mut bytes).map_err(|err| io_err(&format!("read file `{}`", path.display()), &err))?;
    if bytes.len() > max_bytes {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: None, limit_bytes: max_bytes });
    }
    Ok(Some((bytes, fd_meta)))
}

pub(crate) fn validate_regular_file_meta(path: &Path, meta: &Metadata, max_bytes: usize) -> Result<(), PlatformError> {
    if !meta.file_type().is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", path.display()) });
    }
    let max_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if meta.len() > max_u64 {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: Some(meta.len()), limit_bytes: max_bytes });
    }
    Ok(())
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
    match result {
        Ok(()) => Ok(()),
        Err(err) if is_ignorable_dir_sync_error(&err) => Ok(()),
        Err(err) => Err(io_err(&format!("sync directory `{}`", dir.display()), &err)),
    }
}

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

fn io_err(context: &str, err: &std::io::Error) -> PlatformError {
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

#[cfg(test)]
mod tests {
    use std::io::Error;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{
        check_dir_sync_result, read_regular_file_bytes, read_regular_file_bytes_if_exists, read_regular_file_utf8, resolve_parent_dir, sync_dir,
        write_atomic, write_atomic_with_hook,
    };
    use crate::PlatformError;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("curvebook-platform-fs-{label}-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn list_dir_entries(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn write_atomic_happy_path_creates_and_replaces_without_leftover_temps() {
        let dir = temp_dir("happy");
        let target = dir.join("project.curvebook");

        write_atomic(&target, b"first payload").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"first payload");
        assert_eq!(list_dir_entries(&dir), vec![String::from("project.curvebook")]);

        write_atomic(&target, b"second longer payload").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"second longer payload");
        assert_eq!(list_dir_entries(&dir), vec![String::from("project.curvebook")]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_with_hook_failure_cleans_temp_and_preserves_target() {
        let dir = temp_dir("hook-fail");
        let target = dir.join("missing.txt");

        let err = write_atomic_with_hook(&target, b"partial", |tmp| {
            assert!(tmp.exists());
            Err(Error::other("simulated crash before rename"))
        })
        .unwrap_err();
        assert!(matches!(err, PlatformError::Io { .. }));
        assert!(!target.exists());
        assert!(list_dir_entries(&dir).is_empty(), "temp files leaked: {:?}", list_dir_entries(&dir));

        write_atomic(&target, b"original intact").unwrap();
        let err2 = write_atomic_with_hook(&target, b"replacement", |_| Err(Error::other("abort"))).unwrap_err();
        assert!(matches!(err2, PlatformError::Io { .. }));
        assert_eq!(std::fs::read(&target).unwrap(), b"original intact");
        assert_eq!(list_dir_entries(&dir), vec![String::from("missing.txt")]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_parent_normalizes_to_dot_and_invalid_paths_reject() {
        assert_eq!(resolve_parent_dir(Path::new("relative.txt")), Path::new("."));
        assert!(matches!(write_atomic(Path::new(""), b"x"), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(write_atomic(Path::new("/"), b"x"), Err(PlatformError::InvalidPath { .. })));
    }

    #[test]
    fn read_regular_file_enforces_bounds_type_and_non_blocking_checks() {
        let dir = temp_dir("bounded-read");
        let file_path = dir.join("small.txt");
        std::fs::write(&file_path, b"hello").unwrap();

        assert_eq!(read_regular_file_bytes(&file_path, 5).unwrap(), b"hello");
        assert_eq!(read_regular_file_utf8(&file_path, 5).unwrap(), "hello");
        assert!(matches!(read_regular_file_bytes(&file_path, 4), Err(PlatformError::FileTooLarge { actual_bytes: Some(5), limit_bytes: 4, .. })));

        let sparse_path = dir.join("sparse.bin");
        let sparse = std::fs::File::create(&sparse_path).unwrap();
        sparse.set_len(64 * 1024 * 1024 + 1).unwrap();
        assert!(matches!(
            read_regular_file_bytes(&sparse_path, 1024),
            Err(PlatformError::FileTooLarge { actual_bytes: Some(67_108_865), limit_bytes: 1024, .. })
        ));

        let missing_path = dir.join("missing.txt");
        assert_eq!(read_regular_file_bytes_if_exists(&missing_path, 128).unwrap(), None);
        assert!(matches!(read_regular_file_bytes(&missing_path, 128), Err(PlatformError::Io { .. })));
        assert!(matches!(read_regular_file_bytes(Path::new(""), 128), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(read_regular_file_bytes(&dir, 128), Err(PlatformError::InvalidPath { .. })));

        let invalid_utf8 = dir.join("invalid.bin");
        std::fs::write(&invalid_utf8, [0xff, 0xfe, 0x00]).unwrap();
        assert!(matches!(read_regular_file_utf8(&invalid_utf8, 16), Err(PlatformError::Io { .. })));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_regular_file_rejects_fifo_symlink_to_fifo_and_char_device_without_blocking() {
        use std::time::{Duration, Instant};

        let dir = temp_dir("unix-special");
        let fifo = dir.join("input.pipe");
        let mkfifo_status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(mkfifo_status.success());

        let start = Instant::now();
        assert!(matches!(read_regular_file_bytes(&fifo, 1024), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(read_regular_file_bytes_if_exists(&fifo, 1024), Err(PlatformError::InvalidPath { .. })));

        // GAP-04-04: directly exercise the O_NONBLOCK open + fstat path on the raw FIFO without
        // pre-open `metadata()`, proving a TOCTOU swap to a FIFO returns `InvalidPath` immediately
        // instead of hanging in blocking `open(2)`.
        assert!(super::unix_o_nonblock().is_some());
        assert!(matches!(super::open_nonblocking_regular_file(&fifo, 1024, false), Err(PlatformError::InvalidPath { .. })));
        assert!(start.elapsed() < Duration::from_secs(2), "FIFO check blocked unexpectedly: {:?}", start.elapsed());

        let fifo_link = dir.join("link_to_fifo.csv");
        std::os::unix::fs::symlink(&fifo, &fifo_link).unwrap();
        assert!(matches!(read_regular_file_bytes(&fifo_link, 1024), Err(PlatformError::InvalidPath { .. })));
        assert!(matches!(super::open_nonblocking_regular_file(&fifo_link, 1024, false), Err(PlatformError::InvalidPath { .. })));

        let dev_zero = Path::new("/dev/zero");
        if dev_zero.exists() {
            assert!(matches!(read_regular_file_bytes(dev_zero, 1024), Err(PlatformError::InvalidPath { .. })));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_preserves_restrictive_permissions_and_follows_symlinks() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = temp_dir("perms-symlink");
        let secret = dir.join("secret.curvebook");
        std::fs::write(&secret, b"v1").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();

        write_atomic(&secret, b"v2").unwrap();
        let mode_after = std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode_after, 0o600, "restrictive mode must be preserved across atomic overwrite");
        assert_eq!(std::fs::read(&secret).unwrap(), b"v2");

        // Update through a multi-hop symlink chain: link_outer -> link_inner -> target_dir/prefs.json
        let target_dir = dir.join("real");
        std::fs::create_dir_all(&target_dir).unwrap();
        let real_prefs = target_dir.join("prefs.json");
        std::fs::write(&real_prefs, b"{\"theme\":\"light\"}").unwrap();
        std::fs::set_permissions(&real_prefs, std::fs::Permissions::from_mode(0o640)).unwrap();

        let link_inner = dir.join("inner_prefs.json");
        symlink("real/prefs.json", &link_inner).unwrap();
        let link_outer = dir.join("outer_prefs.json");
        symlink(&link_inner, &link_outer).unwrap();

        write_atomic(&link_outer, b"{\"theme\":\"dark\"}").unwrap();
        assert!(std::fs::symlink_metadata(&link_outer).unwrap().file_type().is_symlink(), "outer symlink should remain a symlink");
        assert!(std::fs::symlink_metadata(&link_inner).unwrap().file_type().is_symlink(), "inner symlink should remain a symlink");
        assert_eq!(std::fs::read(&real_prefs).unwrap(), b"{\"theme\":\"dark\"}");
        assert_eq!(std::fs::metadata(&real_prefs).unwrap().permissions().mode() & 0o777, 0o640);
        assert!(list_dir_entries(&target_dir).iter().all(|name| !name.starts_with('.')));

        // Dangling symlink populates target without clobbering the symlink itself.
        let dangling_target = target_dir.join("future.json");
        let dangling_link = dir.join("dangling.json");
        symlink(&dangling_target, &dangling_link).unwrap();
        write_atomic(&dangling_link, b"created-via-symlink").unwrap();
        assert!(std::fs::symlink_metadata(&dangling_link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&dangling_target).unwrap(), b"created-via-symlink");
        assert_eq!(std::fs::read(&dangling_link).unwrap(), b"created-via-symlink");

        // Writing over an existing directory is rejected explicitly.
        assert!(matches!(write_atomic(&target_dir, b"nope"), Err(PlatformError::InvalidPath { .. })));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_dir_ignores_unsupported_dir_fsync_but_propagates_storage_failures() {
        use std::io::ErrorKind;

        let dir = temp_dir("sync-dir");
        sync_dir(&dir).expect("sync_dir on valid directory");

        for kind in [ErrorKind::InvalidInput, ErrorKind::Unsupported, ErrorKind::PermissionDenied, ErrorKind::IsADirectory] {
            check_dir_sync_result(&dir, Err(Error::new(kind, "dir sync rejected by filesystem"))).expect("non-fatal dir sync rejection");
        }
        #[cfg(unix)]
        check_dir_sync_result(&dir, Err(Error::from_raw_os_error(9))).expect("EBADF on read-only dir fd is ignored");

        let storage_full = check_dir_sync_result(&dir, Err(Error::new(ErrorKind::StorageFull, "no space left"))).unwrap_err();
        assert!(matches!(storage_full, PlatformError::Io { .. }));

        #[cfg(unix)]
        {
            let eio = check_dir_sync_result(&dir, Err(Error::from_raw_os_error(5))).unwrap_err();
            assert!(matches!(eio, PlatformError::Io { .. }));
        }

        let missing = sync_dir(&dir.join("does-not-exist")).unwrap_err();
        assert!(matches!(missing, PlatformError::Io { .. }));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_staged_sibling_cleans_up_on_drop_and_supports_explicit_handoff() {
        use super::write_staged_sibling;

        let dir = temp_dir("staged-sibling");
        let target = dir.join("weird name!?.json");

        // Dropping without handoff removes the staged file.
        let dropped_path = {
            let staged = write_staged_sibling(&dir, &target, "stage", b"ephemeral", None).unwrap();
            let p = staged.path().to_path_buf();
            assert!(p.is_file());
            assert_eq!(std::fs::read(&p).unwrap(), b"ephemeral");
            let fname = p.file_name().unwrap().to_string_lossy();
            assert!(fname.starts_with(".weirdname.json.stage."), "unexpected staged name: {fname}");
            p
        };
        assert!(!dropped_path.exists(), "dropped StagedSibling must remove file");

        // Explicit handoff via `into_path` preserves the file for caller-managed commit/cleanup.
        let staged = write_staged_sibling(&dir, &target, "stage", b"handed-off", None).unwrap();
        let handed_off = staged.into_path();
        assert!(handed_off.is_file());
        assert_eq!(std::fs::read(&handed_off).unwrap(), b"handed-off");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_dir_all_if_not_symlink_removes_regular_dirs_and_rejects_symlinks_and_files() {
        use super::remove_dir_all_if_not_symlink;

        let dir = temp_dir("remove-dir");
        let regular_sub = dir.join("nested/child");
        std::fs::create_dir_all(&regular_sub).unwrap();
        std::fs::write(regular_sub.join("data.txt"), b"ok").unwrap();

        let regular_file = dir.join("file.txt");
        std::fs::write(&regular_file, b"not a dir").unwrap();
        assert!(matches!(remove_dir_all_if_not_symlink(&regular_file), Err(PlatformError::InvalidPath { .. })));

        #[cfg(unix)]
        {
            let target_dir = dir.join("kept-target");
            std::fs::create_dir_all(&target_dir).unwrap();
            std::fs::write(target_dir.join("keep.txt"), b"stay").unwrap();
            let symlink_dir = dir.join("link-dir");
            std::os::unix::fs::symlink(&target_dir, &symlink_dir).unwrap();
            assert!(matches!(remove_dir_all_if_not_symlink(&symlink_dir), Err(PlatformError::InvalidPath { .. })));
            assert!(target_dir.join("keep.txt").is_file(), "symlink target must not be deleted");
        }

        remove_dir_all_if_not_symlink(&dir.join("nested")).unwrap();
        assert!(!dir.join("nested").exists());
        remove_dir_all_if_not_symlink(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn gap_04_07_sweep_stale_temp_files_cleans_dead_orphans_without_touching_live_writers() {
        use std::time::Duration;

        use super::{parse_sibling_temp_name, sweep_stale_temp_files, sweep_stale_temp_files_inner};

        assert_eq!(parse_sibling_temp_name(".my.proj.curvebook.tmp.4242.7"), Some(("my.proj.curvebook", "tmp", 4242, 7)));
        assert_eq!(parse_sibling_temp_name(".gitignore"), None);
        assert_eq!(parse_sibling_temp_name("not_hidden.tmp.4242.7"), None);
        assert_eq!(parse_sibling_temp_name(".file.tmp.0.1"), None);

        let dir = temp_dir("stale-sweep");
        let cur_pid = std::process::id();

        // Obtain a guaranteed-dead PID by spawning and reaping a trivial child.
        #[cfg(unix)]
        let dead_pid = {
            let mut child = std::process::Command::new("sh")
                .args(["-c", "exit 0"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let pid = child.id();
            let _ = child.wait();
            pid
        };
        #[cfg(not(unix))]
        let dead_pid = cur_pid.wrapping_add(50_000).max(2);

        let stale_orphan = dir.join(format!(".project.curvebook.tmp.{dead_pid}.1"));
        let other_stem_orphan = dir.join(format!(".other.curvebook.tmp.{dead_pid}.2"));
        let live_self = dir.join(format!(".project.curvebook.tmp.{cur_pid}.99"));
        let unrelated_hidden = dir.join(".gitignore");
        let non_tmp_tag = dir.join(format!(".project.curvebook.stage.{dead_pid}.3"));
        std::fs::write(&stale_orphan, b"orphaned").unwrap();
        std::fs::write(&other_stem_orphan, b"other-orphaned").unwrap();
        std::fs::write(&live_self, b"active-writer").unwrap();
        std::fs::write(&unrelated_hidden, b"*.tmp\n").unwrap();
        std::fs::write(&non_tmp_tag, b"staged").unwrap();

        #[cfg(unix)]
        let symlink_orphan = {
            let real_keep = dir.join("keep.txt");
            std::fs::write(&real_keep, b"do not delete").unwrap();
            let link = dir.join(format!(".project.curvebook.tmp.{dead_pid}.4"));
            std::os::unix::fs::symlink(&real_keep, &link).unwrap();
            link
        };

        // High max_age must preserve newly created files even for dead PIDs.
        assert_eq!(sweep_stale_temp_files(&dir, Duration::from_secs(3600)).unwrap(), 0);
        assert!(stale_orphan.exists());

        // Stem-filtered sweep removes only the matching stem's stale dead-PID `.tmp.` file on Unix
        // where foreign PID liveness can be determined; on non-Unix unknown foreign PIDs are
        // conservatively preserved until `STALE_TEMP_HARD_MAX_AGE` (CB-255).
        #[cfg(unix)]
        {
            assert_eq!(sweep_stale_temp_files_inner(&dir, Some("project.curvebook"), Duration::ZERO, 1024).unwrap(), 1);
            assert!(!stale_orphan.exists(), "matching dead-PID orphan must be removed");
            assert!(other_stem_orphan.exists(), "non-matching stem must be preserved by stem-filtered sweep");
            assert!(live_self.exists(), "active current-PID temp file must never be removed");
            assert!(unrelated_hidden.exists());
            assert!(non_tmp_tag.exists());
            assert!(std::fs::symlink_metadata(&symlink_orphan).unwrap().file_type().is_symlink());

            // Full directory sweep cleans the remaining dead-PID `.tmp.` orphan and leaves everything else.
            assert_eq!(sweep_stale_temp_files(&dir, Duration::ZERO).unwrap(), 1);
            assert!(!other_stem_orphan.exists());
            assert!(live_self.exists());
            assert!(unrelated_hidden.exists());
            assert!(non_tmp_tag.exists());
        }
        #[cfg(not(unix))]
        {
            assert_eq!(sweep_stale_temp_files_inner(&dir, Some("project.curvebook"), Duration::ZERO, 1024).unwrap(), 0);
            assert_eq!(sweep_stale_temp_files(&dir, Duration::ZERO).unwrap(), 0);
            assert!(stale_orphan.exists(), "unknown-PID orphan must be preserved on non-Unix");
            assert!(other_stem_orphan.exists(), "unknown-PID orphan must be preserved on non-Unix");

            // Confirmed-dead cleanup still works across platforms via the injected liveness seam.
            assert_eq!(
                super::sweep_stale_temp_files_with(&dir, Some("project.curvebook"), Duration::ZERO, 1024, &|pid| Some(pid != dead_pid)).unwrap(),
                1
            );
            assert!(!stale_orphan.exists(), "matching confirmed-dead orphan must be removed");
            assert!(other_stem_orphan.exists(), "non-matching stem must be preserved by stem-filtered sweep");
            assert_eq!(super::sweep_stale_temp_files_with(&dir, None, Duration::ZERO, 1024, &|pid| Some(pid != dead_pid)).unwrap(), 1);
            assert!(!other_stem_orphan.exists());
            assert!(live_self.exists());
            assert!(unrelated_hidden.exists());
            assert!(non_tmp_tag.exists());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn simultaneous_guarded_writes_serialize_and_reject_losing_writer() {
        use std::sync::{Arc, Barrier};

        use super::{AtomicWriteGuard, FileFingerprint, write_atomic_guarded_with_hook};

        let dir = temp_dir("simultaneous-guarded");
        let target = dir.join("shared.curvebook");
        write_atomic(&target, b"initial-state").unwrap();
        let expected = FileFingerprint::capture(&target).unwrap().expect("initial fingerprint");

        let barrier = Arc::new(Barrier::new(2));
        let t1_path = target.clone();
        let t1_fp = expected.clone();
        let t1_barrier = Arc::clone(&barrier);
        let h1 = std::thread::spawn(move || {
            let guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(t1_fp));
            write_atomic_guarded_with_hook(&t1_path, b"writer-one-payload", &guard, |_| {
                t1_barrier.wait();
                Ok(())
            })
        });

        let t2_path = target.clone();
        let t2_fp = expected;
        let t2_barrier = Arc::clone(&barrier);
        let h2 = std::thread::spawn(move || {
            let guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(t2_fp));
            write_atomic_guarded_with_hook(&t2_path, b"writer-two-payload", &guard, |_| {
                t2_barrier.wait();
                Ok(())
            })
        });

        let r1 = h1.join().unwrap();
        let r2 = h2.join().unwrap();
        let (ok_bytes, err) = match (r1, r2) {
            (Ok(_), Err(e)) => (b"writer-one-payload".as_slice(), e),
            (Err(e), Ok(_)) => (b"writer-two-payload".as_slice(), e),
            (other1, other2) => panic!("expected exactly one winner and one conflict, got ({other1:?}, {other2:?})"),
        };
        assert!(matches!(err, PlatformError::ModifiedExternally { .. }), "losing writer must receive ModifiedExternally, got {err:?}");
        assert_eq!(std::fs::read(&target).unwrap(), ok_bytes);
        assert_eq!(list_dir_entries(&dir), vec![String::from("shared.curvebook")]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn write_atomic_preserves_macos_xattrs_and_finder_tags() {
        let dir = temp_dir("macos-xattr");
        let target = dir.join("tagged.curvebook");
        std::fs::write(&target, b"v1").unwrap();

        let status1 =
            std::process::Command::new("/usr/bin/xattr").args(["-w", "user.note", "important-run", target.to_str().unwrap()]).status().unwrap();
        assert!(status1.success());
        let tag_hex = "62706c6973743030a10153526564080a000000000000010100000000000000020000000000000000000000000000000e";
        let status2 = std::process::Command::new("/usr/bin/xattr")
            .args(["-wx", "com.apple.metadata:_kMDItemUserTags", tag_hex, target.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(status2.success());
        let status3 = std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine", "0081;00000000;Test;", target.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(status3.success());

        write_atomic(&target, b"v2").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"v2");

        let note_out = std::process::Command::new("/usr/bin/xattr").args(["-p", "user.note", target.to_str().unwrap()]).output().unwrap();
        assert!(note_out.status.success());
        assert_eq!(String::from_utf8_lossy(&note_out.stdout).trim(), "important-run");

        let tag_out = std::process::Command::new("/usr/bin/xattr")
            .args(["-px", "com.apple.metadata:_kMDItemUserTags", target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(tag_out.status.success());
        let got_hex: String = String::from_utf8_lossy(&tag_out.stdout).chars().filter(char::is_ascii_hexdigit).collect();
        assert_eq!(got_hex.to_ascii_lowercase(), tag_hex);

        let quar_out = std::process::Command::new("/usr/bin/xattr").args(["-p", "com.apple.quarantine", target.to_str().unwrap()]).output().unwrap();
        assert!(!quar_out.status.success(), "quarantine xattr must not be copied");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_sweep_deletes_only_when_pid_proven_dead_and_hard_age_overrides() {
        use std::time::Duration;

        use super::{STALE_TEMP_HARD_MAX_AGE, sweep_stale_temp_files_with};

        let dir = temp_dir("stale-sweep-seam");
        let other_pid = std::process::id().wrapping_add(7).max(2);
        for (verdict, expect_removed) in [(None, 0usize), (Some(true), 0), (Some(false), 1)] {
            let f = dir.join(format!(".p.curvebook.tmp.{other_pid}.1"));
            std::fs::write(&f, b"x").unwrap();
            let n = sweep_stale_temp_files_with(&dir, None, Duration::ZERO, 1024, &|_| verdict).unwrap();
            assert_eq!(n, expect_removed, "verdict {verdict:?}");
            assert_eq!(f.exists(), expect_removed == 0, "verdict {verdict:?}");
            let _ = std::fs::remove_file(&f);
        }

        // Hard age limit removes even a "live" (reused) PID, but not a merely old-by-max_age file.
        let f = dir.join(format!(".p.curvebook.tmp.{other_pid}.2"));
        std::fs::write(&f, b"x").unwrap();
        let ancient = std::time::SystemTime::now() - STALE_TEMP_HARD_MAX_AGE - Duration::from_secs(60);
        std::fs::OpenOptions::new().write(true).open(&f).unwrap().set_modified(ancient).unwrap();
        assert_eq!(sweep_stale_temp_files_with(&dir, None, Duration::ZERO, 1024, &|_| Some(true)).unwrap(), 1);
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn target_write_lock_key_matches_before_and_after_creation_across_symlinked_ancestor() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("lock-key-symlink");
        let real_sub = dir.join("real");
        std::fs::create_dir_all(&real_sub).unwrap();
        let alias_sub = dir.join("alias");
        symlink(&real_sub, &alias_sub).unwrap();

        let alias_target = alias_sub.join("brand_new.curvebook");
        let real_target = real_sub.join("brand_new.curvebook");
        let key_alias_pre = super::target_write_lock_key(&alias_target);
        let key_real_pre = super::target_write_lock_key(&real_target);
        assert_eq!(key_alias_pre, key_real_pre, "pre-creation lock keys must match across symlinked ancestor");

        let alias_deep = alias_sub.join("missing_a").join("missing_b").join("deep.curvebook");
        let real_deep = real_sub.join("missing_a").join("missing_b").join("deep.curvebook");
        assert_eq!(super::target_write_lock_key(&alias_deep), super::target_write_lock_key(&real_deep));

        write_atomic(&alias_target, b"created").unwrap();
        let key_alias_post = super::target_write_lock_key(&alias_target);
        let key_real_post = super::target_write_lock_key(&real_target);
        assert_eq!(key_alias_pre, key_alias_post, "pre- and post-creation keys must match");
        assert_eq!(key_alias_post, key_real_post);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_lock_dir_and_file_refuse_symlinks_permissive_modes_and_honor_timeout() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
        use std::time::{Duration, Instant};

        assert!(super::unix_o_nofollow().is_some());

        let root = temp_dir("lock-hardening");
        let xdg_ok = root.join("xdg_ok");
        std::fs::create_dir(&xdg_ok).unwrap();
        std::fs::set_permissions(&xdg_ok, std::fs::Permissions::from_mode(0o700)).unwrap();
        let tmp_fallback = root.join("tmp_fallback");
        std::fs::create_dir(&tmp_fallback).unwrap();

        // 1. Verified XDG_RUNTIME_DIR -> `<xdg>/curvebook/write-locks` (0o700).
        let xdg_lock_dir =
            super::resolve_unix_write_lock_dir_with_env(&|k| (k == "XDG_RUNTIME_DIR").then(|| xdg_ok.as_os_str().to_os_string()), &tmp_fallback)
                .unwrap();
        assert_eq!(xdg_lock_dir, xdg_ok.join("curvebook").join("write-locks"));
        assert_eq!(std::fs::symlink_metadata(&xdg_lock_dir).unwrap().mode() & 0o777, 0o700);

        // 2. Permissive or symlink XDG_RUNTIME_DIR falls back to `<tmp>/curvebook-uid-<uid>/write-locks` (0o700).
        let xdg_open = root.join("xdg_open");
        std::fs::create_dir(&xdg_open).unwrap();
        std::fs::set_permissions(&xdg_open, std::fs::Permissions::from_mode(0o755)).unwrap();
        let uid = crate::private_fs::current_unix_uid().unwrap();
        let fallback_lock_dir =
            super::resolve_unix_write_lock_dir_with_env(&|k| (k == "XDG_RUNTIME_DIR").then(|| xdg_open.as_os_str().to_os_string()), &tmp_fallback)
                .unwrap();
        assert_eq!(fallback_lock_dir, tmp_fallback.join(format!("curvebook-uid-{uid}")).join("write-locks"));
        assert_eq!(std::fs::symlink_metadata(&fallback_lock_dir).unwrap().mode() & 0o777, 0o700);

        // 3. Compromised fallback root (symlink or permissive) fails closed.
        let poisoned_tmp = root.join("poisoned_tmp");
        std::fs::create_dir(&poisoned_tmp).unwrap();
        let victim = root.join("victim");
        std::fs::create_dir(&victim).unwrap();
        symlink(&victim, poisoned_tmp.join(format!("curvebook-uid-{uid}"))).unwrap();
        assert!(matches!(super::resolve_unix_write_lock_dir_with_env(&|_| None, &poisoned_tmp), Err(PlatformError::InvalidPath { .. })));

        // 4. Lockfile open enforces 0o600 and refuses symlink, directory, and permissive lockfiles/dirs.
        let lock_file = super::open_verified_lock_file_in(&xdg_lock_dir, "valid.lock").unwrap();
        assert_eq!(lock_file.metadata().unwrap().mode() & 0o777, 0o600);

        let outside_victim = root.join("outside.txt");
        std::fs::write(&outside_victim, b"untouched").unwrap();
        symlink(&outside_victim, xdg_lock_dir.join("sym.lock")).unwrap();
        assert!(matches!(super::open_verified_lock_file_in(&xdg_lock_dir, "sym.lock"), Err(PlatformError::InvalidPath { .. })));

        std::fs::create_dir(xdg_lock_dir.join("dir.lock")).unwrap();
        assert!(matches!(super::open_verified_lock_file_in(&xdg_lock_dir, "dir.lock"), Err(PlatformError::InvalidPath { .. })));

        let perm_lock = xdg_lock_dir.join("perm.lock");
        std::fs::write(&perm_lock, b"").unwrap();
        std::fs::set_permissions(&perm_lock, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(super::open_verified_lock_file_in(&xdg_lock_dir, "perm.lock"), Err(PlatformError::InvalidPath { .. })));

        let open_dir = root.join("open_lock_dir");
        std::fs::create_dir(&open_dir).unwrap();
        std::fs::set_permissions(&open_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(super::open_verified_lock_file_in(&open_dir, "x.lock"), Err(PlatformError::InvalidPath { .. })));

        // 5. Bounded OS flock polling times out promptly while another descriptor holds the lock.
        let lock_path = xdg_lock_dir.join("valid.lock");
        let second_fd = super::open_verified_lock_file_in(&xdg_lock_dir, "valid.lock").unwrap();
        assert!(super::acquire_os_flock_with_timeout(&lock_file, &lock_path, Duration::from_secs(1)).unwrap());
        let start = Instant::now();
        let timeout_err = super::acquire_os_flock_with_timeout(&second_fd, &lock_path, Duration::from_millis(40)).unwrap_err();
        assert!(matches!(timeout_err, PlatformError::Io { .. }));
        assert!(start.elapsed() < Duration::from_secs(2), "OS lock timeout must be bounded");
        lock_file.unlock().unwrap();
        drop(lock_file);
        assert!(super::acquire_os_flock_with_timeout(&second_fd, &lock_path, Duration::from_secs(1)).unwrap());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn read_regular_file_bytes_with_fingerprint_matches_capture_and_handles_missing() {
        let dir = temp_dir("read-with-fp");
        let file = dir.join("payload.bin");
        let missing = dir.join("missing.bin");
        let payload = b"single-pass-fingerprint-payload";
        write_atomic(&file, payload).unwrap();

        let (bytes, fp) = super::read_regular_file_bytes_with_fingerprint(&file, 1024).unwrap();
        assert_eq!(bytes, payload);
        assert_eq!(Some(fp.clone()), super::FileFingerprint::capture(&file).unwrap());
        assert_eq!(super::read_regular_file_bytes_with_fingerprint_if_exists(&file, 1024).unwrap(), Some((payload.to_vec(), fp)));
        assert_eq!(super::read_regular_file_bytes_with_fingerprint_if_exists(&missing, 1024).unwrap(), None);
        assert!(matches!(super::read_regular_file_bytes_with_fingerprint(&file, payload.len() - 1), Err(PlatformError::FileTooLarge { .. })));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn paths_refer_to_same_file_canonicalizes_parent_for_nonexistent_leaves() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("same-file-parent-canon");
        let real_sub = dir.join("real");
        std::fs::create_dir(&real_sub).unwrap();
        let link_sub = dir.join("alias");
        symlink(&real_sub, &link_sub).unwrap();

        let missing_via_real = real_sub.join("future.csv");
        let missing_via_link = link_sub.join("future.csv");
        let other_via_link = link_sub.join("other.csv");

        assert!(super::paths_refer_to_same_file(&missing_via_real, &missing_via_link));
        assert!(!super::paths_refer_to_same_file(&missing_via_real, &other_via_link));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

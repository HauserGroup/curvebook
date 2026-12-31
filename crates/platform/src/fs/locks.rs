use std::fs::File;
#[cfg(not(feature = "confined-fs"))]
use std::fs::OpenOptions;
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
#[cfg(all(unix, not(feature = "confined-fs")))]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use crate::PlatformError;
use crate::sha256::sha256_bytes;
use crate::sync::{KeyedLockGuard, KeyedLockTable};

use super::hardening::{remove_file_resilient, set_readonly_best_effort};
use super::io_err;
#[cfg(not(feature = "confined-fs"))]
use super::is_unix_eloop;
#[cfg(all(unix, not(feature = "confined-fs")))]
use super::unix_o_nofollow;

const DEFAULT_WRITE_LOCK_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LOCK_REACQUIRE_ATTEMPTS: usize = 8;
const WINDOWS_LOCK_OPEN_RETRY_DELAY: Duration = Duration::from_millis(10);

/// Default minimum age (24 hours) before an unlocked `<sha256>.lock` file in the per-user
/// `write-locks/` directory is pruned by [`sweep_stale_write_locks`].
pub const DEFAULT_STALE_WRITE_LOCK_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

fn path_write_lock_table() -> &'static KeyedLockTable {
    static LOCK_TABLE: OnceLock<KeyedLockTable> = OnceLock::new();
    LOCK_TABLE.get_or_init(|| KeyedLockTable::new("platform.path_write_lock"))
}

fn decode_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

pub(super) fn parse_write_lock_key_from_name(file_name: &str) -> Option<[u8; 32]> {
    let hex = file_name.strip_suffix(".lock")?;
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let mut key = [0_u8; 32];
    for (dst, &[hi_byte, lo_byte]) in key.iter_mut().zip(pairs) {
        let hi = decode_hex_nibble(hi_byte)?;
        let lo = decode_hex_nibble(lo_byte)?;
        *dst = (hi << 4) | lo;
    }
    Some(key)
}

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

pub(super) fn target_write_lock_key(resolved_target: &Path) -> [u8; 32] {
    let path_for_key = canonicalize_for_lock_key(resolved_target);
    sha256_bytes(path_for_key.as_os_str().as_encoded_bytes())
}

#[cfg(unix)]
pub(super) fn resolve_unix_write_lock_dir_with_env(
    env_get: &impl Fn(&str) -> Option<std::ffi::OsString>,
    temp_dir: &Path,
) -> Result<PathBuf, PlatformError> {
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

#[cfg(any(windows, test))]
pub(super) fn windows_write_lock_dir_for_sid(temp_dir: &Path, sid: &str) -> PathBuf {
    temp_dir.join(format!("curvebook-sid-{sid}")).join("write-locks")
}

fn resolve_write_lock_dir() -> Result<PathBuf, PlatformError> {
    #[cfg(unix)]
    {
        resolve_unix_write_lock_dir_with_env(&|key| std::env::var_os(key), &std::env::temp_dir())
    }

    #[cfg(windows)]
    {
        let sid = crate::private_fs::current_windows_user_sid()?;
        let lock_dir = windows_write_lock_dir_for_sid(&std::env::temp_dir(), &sid);
        crate::private_fs::ensure_private_secret_dir(&lock_dir)?;
        Ok(lock_dir)
    }

    #[cfg(not(any(unix, windows)))]
    {
        let lock_dir = std::env::temp_dir().join("curvebook-write-locks");
        std::fs::create_dir_all(&lock_dir).map_err(|err| io_err(&format!("create write-lock directory `{}`", lock_dir.display()), &err))?;
        Ok(lock_dir)
    }
}

pub(super) fn open_verified_lock_file_in(lock_dir: &Path, file_name: &str) -> Result<File, PlatformError> {
    open_verified_lock_file_in_mode(lock_dir, file_name, true)?.ok_or_else(|| PlatformError::Io {
        context: format!("open write lock file `{}`", lock_dir.join(file_name).display()),
        message: String::from("lock file unexpectedly missing after create"),
    })
}

fn open_verified_lock_file_in_mode(lock_dir: &Path, file_name: &str, create: bool) -> Result<Option<File>, PlatformError> {
    #[cfg(feature = "confined-fs")]
    {
        #[cfg(unix)]
        let confined = crate::private_fs::open_verified_unix_confined_dir(lock_dir, 0o077, "per-user write-lock directory")?;
        #[cfg(windows)]
        let confined = {
            crate::private_fs::verify_private_secret_dir(lock_dir, "per-user write-lock directory", true)?;
            crate::confined_fs::ConfinedDir::open_ambient(lock_dir)?
        };
        #[cfg(not(any(unix, windows)))]
        let confined = crate::confined_fs::ConfinedDir::open_ambient(lock_dir)?;
        let Some(file) = confined.open_lock_file(file_name, create)? else {
            return Ok(None);
        };
        #[cfg(windows)]
        {
            let sid = crate::private_fs::current_windows_user_sid()?;
            crate::private_fs::verify_windows_sddl(
                &lock_dir.join(file_name),
                &sid,
                crate::private_fs::WindowsPrivateObjectKind::TokenFileRead,
                "write lock file",
            )?;
        }
        Ok(Some(file))
    }

    #[cfg(not(feature = "confined-fs"))]
    {
        #[cfg(unix)]
        {
            let expected_uid = crate::private_fs::current_unix_uid()?;
            crate::private_fs::verify_unix_dir(lock_dir, expected_uid, "per-user write-lock directory", true, 0o077)?;
        }
        #[cfg(windows)]
        {
            crate::private_fs::verify_private_secret_dir(lock_dir, "per-user write-lock directory", true)?;
        }
        let lock_path = lock_dir.join(file_name);
        match std::fs::symlink_metadata(&lock_path) {
            Ok(meta) if crate::private_fs::is_unsafe_symlink_or_reparse(&meta) || !meta.file_type().is_file() => {
                return Err(PlatformError::InvalidPath {
                    reason: format!("refusing unsafe symlink or non-regular write lock file `{}`", lock_path.display()),
                });
            }
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {
                if !create {
                    return Ok(None);
                }
            }
            Err(err) => return Err(io_err(&format!("inspect write lock file `{}`", lock_path.display()), &err)),
        }
        let mut opts = OpenOptions::new();
        opts.create(create).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            opts.mode(0o600);
            if let Some(flag) = unix_o_nofollow() {
                opts.custom_flags(flag);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = match opts.open(&lock_path) {
            Ok(file) => file,
            Err(err) if !create && err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) if is_unix_eloop(&err) => {
                return Err(PlatformError::InvalidPath { reason: format!("refusing unsafe symlink write lock file `{}`", lock_path.display()) });
            }
            Err(err) => return Err(io_err(&format!("open write lock file `{}`", lock_path.display()), &err)),
        };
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
        {
            if crate::private_fs::is_unsafe_symlink_or_reparse(&fmeta) {
                return Err(PlatformError::InvalidPath {
                    reason: format!("refusing symlink or reparse-point write lock file `{}`", lock_path.display()),
                });
            }
            let sid = crate::private_fs::current_windows_user_sid()?;
            crate::private_fs::verify_windows_sddl(&lock_path, &sid, crate::private_fs::WindowsPrivateObjectKind::TokenFileRead, "write lock file")?;
        }
        Ok(Some(file))
    }
}

pub(super) fn acquire_os_flock_with_timeout(file: &File, display_path: &Path, timeout: Duration) -> Result<bool, PlatformError> {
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

#[cfg(unix)]
fn lock_file_matches_path_identity(file: &File, lock_path: &Path) -> bool {
    let (Ok(fmeta), Ok(pmeta)) = (file.metadata(), std::fs::symlink_metadata(lock_path)) else {
        return false;
    };
    !pmeta.file_type().is_symlink() && pmeta.file_type().is_file() && fmeta.dev() == pmeta.dev() && fmeta.ino() == pmeta.ino()
}

#[cfg(not(unix))]
fn lock_file_matches_path_identity(_file: &File, lock_path: &Path) -> bool {
    std::fs::symlink_metadata(lock_path).is_ok_and(|pmeta| !crate::private_fs::is_unsafe_symlink_or_reparse(&pmeta) && pmeta.file_type().is_file())
}

pub(super) const fn should_retry_lock_open(windows: bool, err: &PlatformError, attempt: usize, max_attempts: usize) -> bool {
    windows && attempt + 1 < max_attempts && matches!(err, PlatformError::Io { .. })
}

/// Acquire an exclusive in-process and cross-process advisory write lock for `path`.
///
/// The lock key canonicalizes the deepest existing ancestor and rejoins non-existent tail
/// components so pre-creation and post-creation writes across symlinked ancestors serialize on
/// the same key (`CB-269`). OS advisory lockfiles live inside a UID-verified `0o700` per-user
/// directory (not shared `/tmp/curvebook-write-locks`) and use bounded `File::try_lock()` polling
/// (`CB-304`) with a leak-free, unstriped in-process `KeyedLockTable` (`CB-307`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `path` is empty or the per-user lock directory/file
/// fails ownership/symlink/mode checks, or [`PlatformError::Io`] on deadlock, timeout, or OS I/O
/// failure.
pub fn acquire_path_write_lock(path: &Path) -> Result<PathWriteLockGuard, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("write lock target path must not be empty") });
    }
    let key = target_write_lock_key(path);
    let in_process = path_write_lock_table()
        .lock_with_timeout(key, DEFAULT_WRITE_LOCK_TIMEOUT)
        .map_err(|err| PlatformError::Io { context: format!("acquire write lock for `{}`", path.display()), message: err.to_string() })?;

    let lock_dir = resolve_write_lock_dir()?;
    let lock_file_name = format!("{}.lock", crate::sha256::digest_to_hex(&key));
    let lock_path = lock_dir.join(&lock_file_name);
    for attempt in 0..MAX_LOCK_REACQUIRE_ATTEMPTS {
        let file = match open_verified_lock_file_in(&lock_dir, &lock_file_name) {
            Ok(file) => file,
            Err(err) if should_retry_lock_open(cfg!(windows), &err, attempt, MAX_LOCK_REACQUIRE_ATTEMPTS) => {
                // On Windows, a concurrent `sweep_stale_write_locks` unlink leaves the path in
                // `STATUS_DELETE_PENDING` until the sweeper drops its handle; back off briefly
                // and retry while still failing immediately on `PlatformError::InvalidPath`.
                std::thread::sleep(WINDOWS_LOCK_OPEN_RETRY_DELAY);
                continue;
            }
            Err(err) => return Err(err),
        };
        if !acquire_os_flock_with_timeout(&file, &lock_path, DEFAULT_WRITE_LOCK_TIMEOUT)? {
            return Ok(PathWriteLockGuard { os_lock: None, _in_process: in_process });
        }
        // Re-verify path identity after locking so an unlink race with `sweep_stale_write_locks`
        // retries on the live path instead of locking an unlinked inode.
        if lock_file_matches_path_identity(&file, &lock_path) {
            let _ = file.set_modified(SystemTime::now());
            return Ok(PathWriteLockGuard { os_lock: Some(file), _in_process: in_process });
        }
        let _ = file.unlock();
        drop(file);
    }

    Err(PlatformError::Io {
        context: format!("acquire OS write lock `{}`", lock_path.display()),
        message: String::from("lock file was repeatedly unlinked during acquisition"),
    })
}

#[cfg(unix)]
pub(super) fn resolve_existing_unix_write_lock_dir_with_env(
    env_get: &impl Fn(&str) -> Option<std::ffi::OsString>,
    temp_dir: &Path,
) -> Result<Option<PathBuf>, PlatformError> {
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
    match std::fs::symlink_metadata(&base_root) {
        Ok(_) => crate::private_fs::verify_unix_dir(&base_root, uid, "per-user write-lock root", true, 0o077)?,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("inspect per-user write-lock root `{}`", base_root.display()), &err)),
    }
    let candidate = base_root.join("write-locks");
    match std::fs::symlink_metadata(&candidate) {
        Ok(_) => {
            crate::private_fs::verify_unix_dir(&candidate, uid, "per-user write-lock directory", true, 0o077)?;
            Ok(Some(candidate))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io_err(&format!("inspect write-lock directory `{}`", candidate.display()), &err)),
    }
}

fn resolve_existing_write_lock_dir() -> Result<Option<PathBuf>, PlatformError> {
    #[cfg(unix)]
    {
        resolve_existing_unix_write_lock_dir_with_env(&|key| std::env::var_os(key), &std::env::temp_dir())
    }

    #[cfg(windows)]
    {
        let sid = crate::private_fs::current_windows_user_sid()?;
        let candidate = windows_write_lock_dir_for_sid(&std::env::temp_dir(), &sid);
        if let Some(base_root) = candidate.parent() {
            match std::fs::symlink_metadata(base_root) {
                Ok(_) => crate::private_fs::verify_private_secret_dir(base_root, "per-user write-lock root", true)?,
                Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
                Err(err) => return Err(io_err(&format!("inspect per-user write-lock root `{}`", base_root.display()), &err)),
            }
        }
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => {
                crate::private_fs::verify_private_secret_dir(&candidate, "per-user write-lock directory", true)?;
                Ok(Some(candidate))
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(io_err(&format!("inspect write-lock directory `{}`", candidate.display()), &err)),
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let candidate = std::env::temp_dir().join("curvebook-write-locks");
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => Ok(Some(candidate)),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => Err(io_err(&format!("inspect write-lock directory `{}`", candidate.display()), &err)),
        }
    }
}

/// Prune unlocked `<sha256>.lock` files older than `max_age` in the verified per-user
/// `write-locks/` directory.
///
/// Safety guarantees:
/// - Returns `Ok(0)` without creating directories if `write-locks/` does not exist yet.
/// - Verifies per-user directory ownership/permissions (`0o700` on Unix, private SDDL on Windows)
///   and never follows symlinks or deletes non-`<64-hex>.lock` entries.
/// - Acquires both the non-blocking in-process keyed lock and non-blocking OS `try_lock()`,
///   re-verifies metadata/age/identity while locked, and unlinks safely before releasing the lock.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if the per-user lock directory fails ownership/symlink/
/// mode checks, or [`PlatformError::Io`] if directory reading fails.
pub fn sweep_stale_write_locks(max_age: Duration) -> Result<usize, PlatformError> {
    let Some(lock_dir) = resolve_existing_write_lock_dir()? else {
        return Ok(0);
    };
    sweep_stale_write_locks_in(&lock_dir, max_age)
}

pub(super) fn sweep_stale_write_locks_in(lock_dir: &Path, max_age: Duration) -> Result<usize, PlatformError> {
    sweep_stale_write_locks_in_at(lock_dir, max_age, SystemTime::now())
}

pub(super) fn sweep_stale_write_locks_in_at(lock_dir: &Path, max_age: Duration, now: SystemTime) -> Result<usize, PlatformError> {
    #[cfg(unix)]
    {
        let expected_uid = crate::private_fs::current_unix_uid()?;
        crate::private_fs::verify_unix_dir(lock_dir, expected_uid, "per-user write-lock directory", true, 0o077)?;
    }
    #[cfg(windows)]
    {
        crate::private_fs::verify_private_secret_dir(lock_dir, "per-user write-lock directory", true)?;
    }

    let entries = std::fs::read_dir(lock_dir).map_err(|err| io_err(&format!("read write-lock directory `{}`", lock_dir.display()), &err))?;
    let mut removed = 0usize;

    for entry_res in entries {
        let Ok(entry) = entry_res else {
            continue;
        };
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            continue;
        };
        let Some(key) = parse_write_lock_key_from_name(name) else {
            continue;
        };
        // Skip immediately if any thread in this process currently holds the write lock for `key`.
        let Ok(_in_process) = path_write_lock_table().lock_with_timeout(key, Duration::ZERO) else {
            continue;
        };

        let lock_path = lock_dir.join(name);
        let Ok(pre_meta) = std::fs::symlink_metadata(&lock_path) else {
            continue;
        };
        if crate::private_fs::is_unsafe_symlink_or_reparse(&pre_meta) || !pre_meta.file_type().is_file() {
            continue;
        }
        let Ok(pre_modified) = pre_meta.modified() else {
            continue;
        };
        if now.duration_since(pre_modified).ok().is_none_or(|age| age < max_age) {
            continue;
        }

        let Ok(Some(file)) = open_verified_lock_file_in_mode(lock_dir, name, false) else {
            continue;
        };
        // Only remove lockfiles when an exclusive OS lock is definitively acquired.
        if file.try_lock().is_err() {
            continue;
        }

        let still_stale_and_same = file.metadata().is_ok_and(|fmeta| {
            fmeta.file_type().is_file()
                && fmeta.modified().ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age >= max_age)
                && lock_file_matches_path_identity(&file, &lock_path)
        });
        if still_stale_and_same && remove_file_resilient(|| std::fs::remove_file(&lock_path), || set_readonly_best_effort(&lock_path, false)).is_ok()
        {
            removed = removed.saturating_add(1);
        }
        let _ = file.unlock();
        drop(file);
    }

    Ok(removed)
}

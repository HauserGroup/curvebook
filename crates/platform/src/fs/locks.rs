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
use std::time::{Duration, Instant};

use crate::PlatformError;
use crate::sha256::sha256_bytes;
use crate::sync::{KeyedLockGuard, KeyedLockTable};

use super::io_err;
#[cfg(not(feature = "confined-fs"))]
use super::is_unix_eloop;
#[cfg(all(unix, not(feature = "confined-fs")))]
use super::unix_o_nofollow;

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

pub(super) fn target_write_lock_key(resolved_target: &Path) -> [u8; 32] {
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

pub(super) fn open_verified_lock_file_in(lock_dir: &Path, file_name: &str) -> Result<File, PlatformError> {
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

use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use crate::PlatformError;

use super::{FileFingerprint, io_err};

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
/// Pre-stats the path and opens with `O_NONBLOCK` on Unix before validating the open descriptor
/// (`fstat`), so Unix FIFOs and other non-regular files return [`PlatformError::InvalidPath`]
/// immediately instead of blocking in `open(2)`.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] when `path` is empty or does not refer to a regular file,
/// or [`PlatformError::Io`] on OS open/metadata failure.
pub fn open_regular_file_readonly(path: &Path) -> Result<File, PlatformError> {
    open_regular_file_bounded(path, usize::MAX).map(|(file, _)| file)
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

/// Open an existing regular file for reading while enforcing a hard `max_bytes` cap and rejecting
/// symbolic links / reparse points (`CB-1269`).
///
/// Inspects `symlink_metadata` before opening, opens with `O_NONBLOCK | O_NOFOLLOW` on Unix
/// (`ELOOP` maps to [`PlatformError::PathEscape`]) and `FILE_FLAG_OPEN_REPARSE_POINT` on Windows,
/// re-validates the open descriptor's metadata (`fstat`), and returns `(file, byte_len)`.
///
/// # Errors
/// Returns [`PlatformError::PathEscape`] when `path` is a symbolic link or reparse point,
/// [`PlatformError::InvalidPath`] when `path` is empty or does not refer to a regular file,
/// [`PlatformError::FileTooLarge`] when the file size exceeds `max_bytes`, or
/// [`PlatformError::Io`] on OS inspection or open failure.
pub fn open_regular_file_bounded_no_follow(path: &Path, max_bytes: usize) -> Result<(File, u64), PlatformError> {
    let Some((file, fd_meta)) = open_no_follow_regular_file(path, max_bytes, false)? else {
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

/// Read all bytes from `path` if it exists without following a symlink at the final path
/// component, enforcing regular-file and `max_bytes` checks (`CB-967`).
///
/// Rejects symlinks via `symlink_metadata` pre-check and `O_NOFOLLOW` on Unix (`ELOOP` maps to
/// [`PlatformError::PathEscape`]), opens with `O_NONBLOCK` on Unix so a FIFO cannot block,
/// re-validates `fstat`, and reads through [`Read::take`] capped at `max_bytes + 1`.
///
/// # Errors
/// Returns [`PlatformError::PathEscape`] when `path` is a symbolic link,
/// [`PlatformError::InvalidPath`] when `path` is empty or non-regular,
/// [`PlatformError::FileTooLarge`] when size exceeds `max_bytes`, or [`PlatformError::Io`] on
/// non-`NotFound` OS failures.
pub fn read_regular_file_bytes_no_symlink_if_exists(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
    let Some((file, fd_meta)) = open_no_follow_regular_file(path, max_bytes, true)? else {
        return Ok(None);
    };
    let bytes = read_bounded_to_end(file, path, Some(fd_meta.len()), max_bytes, "file")?;
    Ok(Some(bytes))
}

#[cfg(test)]
pub(super) const fn should_open_windows_reparse_point_raw(file_attributes: u32, is_symlink: bool) -> bool {
    !crate::private_fs::is_windows_non_surrogate_reparse_attrs(file_attributes, is_symlink)
}

fn open_no_follow_regular_file(path: &Path, max_bytes: usize, allow_missing: bool) -> Result<Option<(File, Metadata)>, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("file path must not be empty") });
    }
    let symlink_err = || PlatformError::PathEscape {
        path: path.display().to_string(),
        workdir: path.parent().map_or_else(String::new, |p| p.display().to_string()),
    };
    let pre_meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if allow_missing && err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("inspect file `{}`", path.display()), &err)),
    };
    if crate::private_fs::is_unsafe_symlink_or_reparse(&pre_meta) {
        return Err(symlink_err());
    }
    validate_regular_file_meta(path, &pre_meta, max_bytes)?;

    #[cfg(windows)]
    let open_reparse_raw = !crate::private_fs::is_non_surrogate_reparse_point(&pre_meta);

    let open_once = |#[cfg(windows)] raw_reparse: bool| -> Result<Option<File>, PlatformError> {
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        {
            let flags = unix_o_nonblock().unwrap_or(0) | unix_o_nofollow().unwrap_or(0);
            if flags != 0 {
                opts.custom_flags(flags);
            }
        }
        #[cfg(windows)]
        if raw_reparse {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        match opts.open(path) {
            Ok(file) => Ok(Some(file)),
            Err(err) if allow_missing && err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) if is_unix_eloop(&err) => Err(symlink_err()),
            Err(err) => Err(io_err(&format!("open file `{}`", path.display()), &err)),
        }
    };

    #[cfg(windows)]
    let mut file = match open_once(open_reparse_raw)? {
        Some(file) => file,
        None => return Ok(None),
    };
    #[cfg(not(windows))]
    let file = match open_once()? {
        Some(file) => file,
        None => return Ok(None),
    };

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut fd_meta = file.metadata().map_err(|err| io_err(&format!("inspect open file `{}`", path.display()), &err))?;
    if crate::private_fs::is_unsafe_symlink_or_reparse(&fd_meta) {
        return Err(symlink_err());
    }
    #[cfg(windows)]
    {
        // If a normal file turned into a non-surrogate reparse point (e.g. cloud placeholder)
        // between `symlink_metadata` and `open`, reopen once without `FILE_FLAG_OPEN_REPARSE_POINT`
        // so the cloud/dedup filter driver serves hydrated contents instead of raw reparse metadata.
        // Residual window note: because `curvebook-platform` enforces `#![forbid(unsafe_code)]`,
        // stable safe Rust cannot call `GetFileInformationByHandle` to verify
        // `(VolumeSerialNumber, FileIndex)` identity across the reopen; the pre-open and post-open
        // `symlink_metadata` + `fd_meta` checks below are the tightest defense possible without
        // breaking cloud-placeholder hydration or introducing `unsafe`.
        if open_reparse_raw && crate::private_fs::is_non_surrogate_reparse_point(&fd_meta) {
            drop(file);
            let Some(hydrated) = open_once(false)? else {
                return Ok(None);
            };
            file = hydrated;
            fd_meta = file.metadata().map_err(|err| io_err(&format!("inspect open file `{}`", path.display()), &err))?;
            if crate::private_fs::is_unsafe_symlink_or_reparse(&fd_meta) {
                return Err(symlink_err());
            }
            if let Ok(post_lmeta) = std::fs::symlink_metadata(path)
                && crate::private_fs::is_unsafe_symlink_or_reparse(&post_lmeta)
            {
                return Err(symlink_err());
            }
        } else if !open_reparse_raw
            && let Ok(post_lmeta) = std::fs::symlink_metadata(path)
            && crate::private_fs::is_unsafe_symlink_or_reparse(&post_lmeta)
        {
            return Err(symlink_err());
        }
    }
    validate_regular_file_meta(path, &fd_meta, max_bytes)?;
    Ok(Some((file, fd_meta)))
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
#[must_use]
pub const fn unix_o_nonblock() -> Option<i32> {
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
/// extra crate dependencies (`CB-304`, `CB-305`, `CB-606`).
#[cfg(unix)]
#[must_use]
pub const fn unix_o_nofollow() -> Option<i32> {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        Some(0x0100)
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(target_arch = "arm", target_arch = "aarch64", target_arch = "powerpc", target_arch = "powerpc64")
    ))]
    {
        Some(0x8000)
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
#[must_use]
pub fn is_unix_eloop(err: &std::io::Error) -> bool {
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

pub(super) fn open_nonblocking_regular_file(path: &Path, max_bytes: usize, allow_missing: bool) -> Result<Option<(File, Metadata)>, PlatformError> {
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

    let bytes = read_bounded_to_end(file, path, Some(fd_meta.len()), max_bytes, "file")?;
    Ok(Some((bytes, fd_meta)))
}

pub(crate) fn read_bounded_to_end(
    file: File,
    path: &Path,
    len_hint: Option<u64>,
    max_bytes: usize,
    read_label: &str,
) -> Result<Vec<u8>, PlatformError> {
    let reserve = len_hint.and_then(|n| usize::try_from(n).ok()).unwrap_or(0).min(max_bytes);
    let mut bytes = Vec::with_capacity(reserve);
    let read_cap = u64::try_from(max_bytes).unwrap_or(u64::MAX).saturating_add(1);
    file.take(read_cap).read_to_end(&mut bytes).map_err(|err| io_err(&format!("read {read_label} `{}`", path.display()), &err))?;
    if bytes.len() > max_bytes {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: None, limit_bytes: max_bytes });
    }
    Ok(bytes)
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

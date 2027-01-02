//! Cross-platform private secret directory/file resolution, creation, ACL verification, and
//! bounded reading for CurveBook control authentication tokens.
//!
//! Control tokens are resolved independently of `--portable-dir` / `portable.txt` so portable or
//! shared workspace roots never expose local loopback control credentials. On Unix, directories
//! and files are verified for ownership and restrictive mode bits (`0o700` / `0o600`, no symlinks).
//! On Windows, symlinks/reparse points are rejected and NTFS Owner + DACL SDDL strings are
//! validated with a pure-Rust parser before trusting directories or writing/reading secret bytes.

mod sddl;
#[cfg(test)]
mod tests;
#[cfg(any(unix, test))]
mod unix;
#[cfg(windows)]
mod windows;

use std::ffi::OsString;
#[cfg(not(feature = "confined-fs"))]
use std::fs::OpenOptions;
#[cfg(any(unix, windows, not(feature = "confined-fs"), not(any(unix, windows))))]
use std::io::ErrorKind;
use std::io::Write;
#[cfg(all(unix, feature = "confined-fs"))]
use std::os::unix::fs::MetadataExt as _;
#[cfg(all(unix, not(feature = "confined-fs")))]
use std::os::unix::fs::OpenOptionsExt as _;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
#[cfg(any(unix, windows, test))]
use std::sync::OnceLock;

use crate::PlatformError;

pub use sddl::{WindowsAclError, parse_whoami_user_sid_csv, validate_windows_private_sddl};
#[cfg(unix)]
pub use unix::{
    allows_group_writable_ancestor, current_unix_uid, ensure_unix_strict_private_dir, resolve_unix_private_fallback_root, verify_unix_dir,
};
#[cfg(windows)]
pub(crate) use windows::{apply_windows_private_acl, current_windows_user_sid, verify_windows_sddl};

#[cfg(any(windows, test))]
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

/// Resolved directory for storing per-port CurveBook control authentication tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlTokenDir {
    /// Directory path where `control-<port>.token` files live.
    pub path: PathBuf,
    /// `true` when `path` was derived implicitly from `$HOME` rather than an explicit override
    /// (`CURVEBOOK_CONFIG_DIR`, `XDG_CONFIG_HOME`, or a fallback directory).
    pub is_implicit_home: bool,
}

/// Kind of Windows NTFS filesystem object whose SDDL security descriptor is being validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsPrivateObjectKind {
    /// Private directory holding control token files (may contain inherit-only `CO` ACEs).
    Directory,
    /// Existing control token file opened for reading.
    TokenFileRead,
    /// Freshly created control token staging file prior to writing secret bytes (requires
    /// protected DACL `P` and zero inherited `ID` Allow ACEs).
    TokenFileCreated,
}

/// Return the canonical control token file path (`control-<port>.token`) inside `dir`.
#[must_use]
pub fn control_token_file_path(dir: &Path, port: u16) -> PathBuf {
    dir.join(format!("control-{port}.token"))
}

/// Resolve the cross-platform control token directory from an environment lookup closure.
///
/// This resolution is deliberately independent of `--portable-dir` and `portable.txt` so control
/// tokens always live in a per-user private location rather than a shared portable directory.
///
/// Precedence:
/// 1. Non-empty `CURVEBOOK_CONFIG_DIR` (`is_implicit_home: false`).
/// 2. Platform standard per-user config directory:
///    - **macOS:** `$HOME/Library/Application Support/CurveBook` (`is_implicit_home: true`), else
///      Unix private fallback (`$XDG_RUNTIME_DIR/curvebook` or `$TMPDIR/curvebook-uid-<uid>`).
///    - **Windows:** `%APPDATA%\CurveBook`, else `%USERPROFILE%\AppData\Roaming\CurveBook`
///      (`is_implicit_home: false`).
///    - **Linux / other Unix:** `$XDG_CONFIG_HOME/curvebook` (validating `$XDG_CONFIG_HOME` is
///      not a symlink, owned by current UID, and not group/world-writable `0o022`), else
///      `$HOME/.config/curvebook` (`is_implicit_home: true`), else Unix private fallback
///      `<root>/config` (`is_implicit_home: false`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if no valid per-user directory
/// can be determined or an existing candidate directory fails safety checks.
pub fn resolve_control_token_dir_with_env(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<ControlTokenDir, PlatformError> {
    let nonempty_path = |key: &str| env_get(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(raw_cfg) = env_get("CURVEBOOK_CONFIG_DIR").filter(|v| !v.to_string_lossy().trim().is_empty()) {
        return Ok(ControlTokenDir { path: PathBuf::from(raw_cfg), is_implicit_home: false });
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = nonempty_path("HOME") {
            Ok(ControlTokenDir { path: home.join("Library").join("Application Support").join("CurveBook"), is_implicit_home: true })
        } else {
            let root = unix::resolve_unix_private_fallback_root(env_get)?;
            Ok(ControlTokenDir { path: root, is_implicit_home: false })
        }
    }

    #[cfg(target_os = "windows")]
    {
        let fallback_base = nonempty_path("USERPROFILE").map(|h| h.join("AppData").join("Roaming").join("CurveBook"));
        let path = nonempty_path("APPDATA").map(|p| p.join("CurveBook")).or(fallback_base).ok_or_else(|| PlatformError::InvalidPath {
            reason: String::from("cannot determine CurveBook control token directory: APPDATA and USERPROFILE are unset (set CURVEBOOK_CONFIG_DIR)"),
        })?;
        Ok(ControlTokenDir { path, is_implicit_home: false })
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = nonempty_path("XDG_CONFIG_HOME") {
            let uid = current_unix_uid()?;
            verify_unix_dir(&xdg, uid, "XDG_CONFIG_HOME directory", false, 0o022)?;
            Ok(ControlTokenDir { path: xdg.join("curvebook"), is_implicit_home: false })
        } else if let Some(home) = nonempty_path("HOME") {
            Ok(ControlTokenDir { path: home.join(".config").join("curvebook"), is_implicit_home: true })
        } else {
            let uid = current_unix_uid()?;
            let root = unix::resolve_unix_private_fallback_root(env_get)?;
            let cfg_dir = root.join("config");
            verify_unix_dir(&cfg_dir, uid, "per-user config fallback directory", false, 0o077)?;
            Ok(ControlTokenDir { path: cfg_dir, is_implicit_home: false })
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = nonempty_path;
        Err(PlatformError::InvalidPath {
            reason: String::from("cannot determine CurveBook control token directory on this platform (set CURVEBOOK_CONFIG_DIR)"),
        })
    }
}

/// Verify that `dir` is a safe private secret directory, returning whether an inspection failure
/// was caused by OS `PermissionDenied`.
///
/// When `must_exist` is `false`, a missing directory (`NotFound`) returns `Ok(())`.
///
/// # Errors
/// Returns `(is_permission_denied, PlatformError)` when `dir` is empty, missing (when
/// `must_exist` is `true`), a symlink/reparse point/non-directory, owned by another user, or
/// has permissive permissions/ACLs.
pub fn verify_private_secret_dir_checked(dir: &Path, label: &str, must_exist: bool) -> Result<(), (bool, PlatformError)> {
    if dir.as_os_str().is_empty() {
        return Err((false, PlatformError::InvalidPath { reason: format!("{label} path must not be empty") }));
    }

    #[cfg(unix)]
    {
        let uid = current_unix_uid().map_err(|err| (false, err))?;
        unix::verify_unix_dir_checked(dir, uid, label, must_exist, 0o022)
    }

    #[cfg(windows)]
    {
        windows::verify_windows_dir_checked(dir, label, must_exist)
    }

    #[cfg(not(any(unix, windows)))]
    {
        match std::fs::symlink_metadata(dir) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => Ok(()),
            Ok(_) => {
                Err((false, PlatformError::InvalidPath { reason: format!("refusing unsafe non-directory or symlink {label} `{}`", dir.display()) }))
            }
            Err(err) if !must_exist && err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err((err.kind() == ErrorKind::PermissionDenied, io_err(&format!("inspect {label} `{}`", dir.display()), &err))),
        }
    }
}

/// Verify that `dir` is a safe private secret directory.
///
/// When `must_exist` is `false`, a missing directory (`NotFound`) returns `Ok(())`.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if `dir` fails ownership,
/// symlink/reparse-point, or permission/ACL checks.
pub fn verify_private_secret_dir(dir: &Path, label: &str, must_exist: bool) -> Result<(), PlatformError> {
    verify_private_secret_dir_checked(dir, label, must_exist).map_err(|(_, err)| err)
}

/// Ensure that `dir` exists as a safe private secret directory.
///
/// - On Unix, missing ancestor directories are created with mode `0o700`, and the resulting
///   directory is verified to be a non-symlink directory owned by the current UID and not
///   group/world-writable (`0o022`).
/// - On Windows, if `dir` already exists it is verified (non-symlink, non-reparse-point,
///   directory, valid private SDDL) without modifying its ACLs so shared/permissive roots are
///   rejected cleanly. If missing directories must be created, each newly created directory is
///   locked down in-process via `SetNamedSecurityInfoW` with a protected DACL
///   (`D:P(A;OICI;FA;;;{sid})`) and verified against its SDDL (cleaning up newly created
///   directories on failure).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if creation or security
/// verification fails.
pub fn ensure_private_secret_dir(dir: &Path) -> Result<(), PlatformError> {
    if dir.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("control token directory path must not be empty") });
    }

    #[cfg(unix)]
    {
        unix::ensure_private_secret_dir_unix(dir)
    }

    #[cfg(windows)]
    {
        windows::ensure_private_secret_dir_windows(dir)
    }

    #[cfg(not(any(unix, windows)))]
    {
        std::fs::create_dir_all(dir).map_err(|err| io_err(&format!("create control token directory `{}`", dir.display()), &err))?;
        verify_private_secret_dir(dir, "control token directory", true)
    }
}

/// Atomically write `secret` to a private control token file at `path`.
///
/// Ensures the parent directory is private, refuses pre-existing symlinks/reparse points or
/// non-regular targets, creates a unique empty sibling staging file with private permissions/ACLs
/// **before** writing any secret bytes, `sync_all`s the staging file, re-checks `path`, renames
/// atomically into place, and syncs the parent directory.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if directory/file safety
/// checks, ACL enforcement, or atomic I/O fail.
pub fn write_private_secret_file(path: &Path, secret: &[u8]) -> Result<(), PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("control token file path must not be empty") });
    }
    let Some(raw_name) = path.file_name() else {
        return Err(PlatformError::InvalidPath { reason: format!("control token file path `{}` has no file name", path.display()) });
    };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    ensure_private_secret_dir(parent)?;

    #[cfg(feature = "confined-fs")]
    {
        write_private_secret_file_confined(parent, raw_name, path, secret)
    }

    #[cfg(not(feature = "confined-fs"))]
    {
        write_private_secret_file_unconfined(parent, raw_name, path, secret)
    }
}

#[cfg(feature = "confined-fs")]
fn reject_unsafe_confined_target(
    parent_dir: &crate::confined_fs::ConfinedDir,
    raw_name: &std::ffi::OsStr,
    display_path: &Path,
) -> Result<(), PlatformError> {
    if let Some(meta) = parent_dir.symlink_metadata_if_exists(Path::new(raw_name))?
        && (meta.is_symlink || !meta.is_file)
    {
        return Err(PlatformError::InvalidPath {
            reason: format!("refusing to overwrite symlink, reparse-point, or non-regular control token path `{}`", display_path.display()),
        });
    }
    Ok(())
}

#[cfg(all(unix, feature = "confined-fs"))]
pub(crate) fn open_verified_unix_confined_dir(
    dir: &Path,
    forbidden_mode_bits: u32,
    label: &str,
) -> Result<crate::confined_fs::ConfinedDir, PlatformError> {
    let uid = current_unix_uid()?;
    let lmeta = std::fs::symlink_metadata(dir).map_err(|err| io_err(&format!("inspect {label} `{}`", dir.display()), &err))?;
    if lmeta.file_type().is_symlink() || !lmeta.is_dir() {
        return Err(PlatformError::InvalidPath { reason: format!("refusing unsafe symlink or non-directory {label} `{}`", dir.display()) });
    }
    let confined = crate::confined_fs::ConfinedDir::open_ambient(dir)?;
    confined.verify_unix_dir_handle(uid, forbidden_mode_bits, Some((lmeta.dev(), lmeta.ino())), label)?;
    Ok(confined)
}

#[cfg(feature = "confined-fs")]
fn write_private_secret_file_confined(parent: &Path, raw_name: &std::ffi::OsStr, path: &Path, secret: &[u8]) -> Result<(), PlatformError> {
    #[cfg(unix)]
    let parent_dir = open_verified_unix_confined_dir(parent, 0o022, "control token directory")?;
    #[cfg(not(unix))]
    let parent_dir = crate::confined_fs::ConfinedDir::open_ambient(parent)?;

    reject_unsafe_confined_target(&parent_dir, raw_name, path)?;
    // Bind `staged` outside the file-writing block so `file` closes BEFORE `staged` drops on error/panic.
    let staged;
    {
        let (mut file, s) = parent_dir.stage_private_sibling_empty(raw_name)?;
        staged = s;

        #[cfg(windows)]
        {
            let sid = current_windows_user_sid()?;
            let tmp_path = staged.display_path();
            apply_windows_private_acl(&tmp_path, &sid, false)?;
            verify_windows_sddl(&tmp_path, &sid, WindowsPrivateObjectKind::TokenFileCreated, "staging control token file")?;
        }

        file.write_all(secret).map_err(|err| io_err(&format!("write control token file `{}`", path.display()), &err))?;
        crate::fs::sync_file_best_effort(&file).map_err(|err| io_err(&format!("sync control token file `{}`", path.display()), &err))?;
    }

    reject_unsafe_confined_target(&parent_dir, raw_name, path)?;
    staged.persist_to(raw_name)?;
    let _ = parent_dir.sync_all();
    if crate::fs::should_run_auto_sweep(parent_dir.display_root()) {
        let _ = parent_dir.sweep_stale_temp_files_inner(None, crate::fs::DEFAULT_STALE_TEMP_MAX_AGE, crate::fs::MAX_AUTO_SWEEP_DIR_ENTRIES);
    }
    Ok(())
}

#[cfg(not(feature = "confined-fs"))]
fn write_private_secret_file_unconfined(parent: &Path, _raw_name: &std::ffi::OsStr, path: &Path, secret: &[u8]) -> Result<(), PlatformError> {
    reject_unsafe_target_file(path, "inspect control token file")?;

    let stem = crate::fs::sanitize_sibling_stem(path);
    // Bind `staged` outside the file-writing block so `file` closes BEFORE `staged` drops on error/panic.
    let staged;
    {
        let (mut file, tmp_name) = crate::fs::create_unique_sibling_temp_with(parent, &stem, "tmp", |tmp_name| {
            let candidate = parent.join(tmp_name);
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                // Create the staging file with `0600` atomically BEFORE writing any secret byte.
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(f) => Ok(Some(f)),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(None),
                Err(err) => Err(io_err(&format!("create staging control token file `{}`", candidate.display()), &err)),
            }
        })?;
        staged = crate::fs::StagedSibling::new(parent.join(tmp_name));

        #[cfg(windows)]
        {
            let sid = current_windows_user_sid()?;
            let tmp_path = staged.path();
            apply_windows_private_acl(tmp_path, &sid, false)?;
            verify_windows_sddl(tmp_path, &sid, WindowsPrivateObjectKind::TokenFileCreated, "staging control token file")?;
        }

        file.write_all(secret).map_err(|err| io_err(&format!("write control token file `{}`", path.display()), &err))?;
        crate::fs::sync_file_best_effort(&file).map_err(|err| io_err(&format!("sync control token file `{}`", path.display()), &err))?;
    }

    reject_unsafe_target_file(path, "re-inspect control token file")?;

    staged.persist_to(path)?;
    let _ = crate::fs::sync_dir(parent);
    if crate::fs::should_run_auto_sweep(parent) {
        let _ = crate::fs::sweep_stale_temp_files_inner(parent, None, crate::fs::DEFAULT_STALE_TEMP_MAX_AGE, crate::fs::MAX_AUTO_SWEEP_DIR_ENTRIES);
    }
    Ok(())
}

/// Inspect and read a private control token file at `path`, enforcing ownership/ACL/symlink
/// checks and a hard `max_bytes` cap.
///
/// Returns `Ok(None)` when `path` does not exist. Callers are responsible for verifying the parent
/// directory via [`verify_private_secret_dir`] or [`verify_private_secret_dir_checked`].
///
/// # Errors
/// Returns [`PlatformError::FileTooLarge`] when the file exceeds `max_bytes`,
/// [`PlatformError::InvalidPath`] when `path` is empty, a symlink/reparse point, non-regular, or
/// fails ownership/mode/SDDL verification, or [`PlatformError::Io`] on OS I/O failures.
pub fn read_private_secret_file(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("control token file path must not be empty") });
    }

    #[cfg(unix)]
    {
        unix::read_private_secret_file_unix(path, max_bytes)
    }

    #[cfg(windows)]
    {
        windows::read_private_secret_file_windows(path, max_bytes)
    }

    #[cfg(not(any(unix, windows)))]
    {
        crate::fs::read_regular_file_bytes_if_exists(path, max_bytes)
    }
}

/// Maximum byte length permitted when reading an explicit `--control-token-file` or
/// `control-<port>.token` file (`4 KiB`).
pub const MAX_CONTROL_TOKEN_FILE_BYTES: usize = 4 * 1024;

/// Structured error returned by [`read_control_token_file`].
#[cfg(feature = "control-auth")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlTokenFileError {
    /// Parent directory failed private-secret ownership or permission verification.
    UnsafeDirectory { path: PathBuf, source: PlatformError },
    /// Reading the token file failed due to an I/O, permission, or size-cap error.
    ReadFailed { path: PathBuf, source: PlatformError },
    /// Token file does not exist.
    NotFound { path: PathBuf },
    /// Token file contents are not valid UTF-8.
    InvalidUtf8 { path: PathBuf },
    /// Token file contents failed control-token syntax validation.
    InvalidToken { path: PathBuf, source: crate::ControlAuthError },
}

#[cfg(feature = "control-auth")]
impl std::fmt::Display for ControlTokenFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsafeDirectory { path, source } => write!(f, "unsafe --control-token-file `{}`: {source}", path.display()),
            Self::ReadFailed { path, source } => write!(f, "failed to read --control-token-file `{}`: {source}", path.display()),
            Self::NotFound { path } => write!(f, "--control-token-file `{}` does not exist", path.display()),
            Self::InvalidUtf8 { path } => write!(f, "--control-token-file `{}` is not valid UTF-8", path.display()),
            Self::InvalidToken { path, source } => write!(f, "invalid --control-token-file `{}`: {source}", path.display()),
        }
    }
}

#[cfg(feature = "control-auth")]
impl std::error::Error for ControlTokenFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::UnsafeDirectory { source, .. } | Self::ReadFailed { source, .. } => Some(source),
            Self::InvalidToken { source, .. } => Some(source),
            Self::NotFound { .. } | Self::InvalidUtf8 { .. } => None,
        }
    }
}

#[cfg(any(feature = "control-auth", test))]
fn control_token_parent_dir(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."))
}

/// Verify parent directory safety, read a bounded private control token file at `path`,
/// validate UTF-8 and control-token syntax, and return a [`crate::ControlAuth`].
///
/// # Errors
/// Returns [`ControlTokenFileError`] when the parent directory or file fails private-secret
/// verification, the file does not exist or exceeds [`MAX_CONTROL_TOKEN_FILE_BYTES`], or the
/// contents are invalid UTF-8 / invalid control-token syntax.
#[cfg(feature = "control-auth")]
pub fn read_control_token_file(path: &Path) -> Result<crate::ControlAuth, ControlTokenFileError> {
    let parent = control_token_parent_dir(path);
    verify_private_secret_dir(parent, "--control-token-file directory", true)
        .map_err(|source| ControlTokenFileError::UnsafeDirectory { path: path.to_path_buf(), source })?;
    let Some(buf) = read_private_secret_file(path, MAX_CONTROL_TOKEN_FILE_BYTES)
        .map_err(|source| ControlTokenFileError::ReadFailed { path: path.to_path_buf(), source })?
    else {
        return Err(ControlTokenFileError::NotFound { path: path.to_path_buf() });
    };
    let text = std::str::from_utf8(&buf).map_err(|_| ControlTokenFileError::InvalidUtf8 { path: path.to_path_buf() })?;
    crate::ControlAuth::from_token(text.trim()).map_err(|source| ControlTokenFileError::InvalidToken { path: path.to_path_buf(), source })
}

pub(super) fn io_err(context: &str, err: &std::io::Error) -> PlatformError {
    PlatformError::Io { context: context.to_owned(), message: err.to_string() }
}

/// Return `true` if `meta` is a symlink or (on Windows) a name-surrogate reparse point
/// (symbolic link, directory junction, or volume mount point).
///
/// Rust's `std::fs::FileType::is_symlink()` on Windows queries `FileAttributeTagInfo` and tests
/// `FILE_ATTRIBUTE_REPARSE_POINT && (reparse_tag & 0x2000_0000 != 0)` (`IsReparseTagNameSurrogate`),
/// so symlinks and mount points are rejected while non-surrogate reparse points such as cloud-file
/// placeholders and deduplicated files remain readable (`CB-1361`).
pub(crate) fn is_unsafe_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Return `true` when Windows file attributes carry `FILE_ATTRIBUTE_REPARSE_POINT` without a
/// name-surrogate tag (for example cloud-file placeholders or deduplicated files; `CB-1361`).
#[cfg(any(windows, test))]
pub(crate) const fn is_windows_non_surrogate_reparse_attrs(file_attributes: u32, is_symlink: bool) -> bool {
    (file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 && !is_symlink
}

#[cfg(windows)]
pub(crate) fn is_non_surrogate_reparse_point(meta: &std::fs::Metadata) -> bool {
    is_windows_non_surrogate_reparse_attrs(meta.file_attributes(), meta.file_type().is_symlink())
}

#[cfg(not(feature = "confined-fs"))]
fn reject_unsafe_target_file(path: &Path, context: &str) -> Result<(), PlatformError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if is_unsafe_symlink_or_reparse(&meta) || !meta.file_type().is_file() => Err(PlatformError::InvalidPath {
            reason: format!("refusing to overwrite symlink, reparse-point, or non-regular control token path `{}`", path.display()),
        }),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_err(&format!("{context} `{}`", path.display()), &err)),
    }
}

#[cfg(any(unix, windows, test))]
pub(super) fn cache_ok_only<T: Clone, E>(cell: &OnceLock<T>, resolve: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    if let Some(cached) = cell.get() {
        return Ok(cached.clone());
    }
    let value = resolve()?;
    let _ = cell.set(value.clone());
    Ok(value)
}

#[cfg(any(unix, windows, test))]
pub(super) fn map_secret_file_open_error(path: &Path, err: &std::io::Error) -> Result<Option<Vec<u8>>, PlatformError> {
    if err.kind() == ErrorKind::NotFound {
        return Ok(None);
    }
    #[cfg(unix)]
    if crate::fs::is_unix_eloop(err) {
        return Err(PlatformError::InvalidPath { reason: format!("refusing unsafe symlink control token file `{}`", path.display()) });
    }
    Err(io_err(&format!("open control token file `{}`", path.display()), err))
}

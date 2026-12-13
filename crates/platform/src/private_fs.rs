//! Cross-platform private secret directory/file resolution, creation, ACL verification, and
//! bounded reading for CurveBook control authentication tokens.
//!
//! Control tokens are resolved independently of `--portable-dir` / `portable.txt` so portable or
//! shared workspace roots never expose local loopback control credentials. On Unix, directories
//! and files are verified for ownership and restrictive mode bits (`0o700` / `0o600`, no symlinks).
//! On Windows, symlinks/reparse points are rejected and NTFS Owner + DACL SDDL strings are
//! validated with a pure-Rust parser before trusting directories or writing/reading secret bytes.

use std::ffi::OsString;
#[cfg(any(windows, not(feature = "confined-fs")))]
use std::fs::Metadata;
#[cfg(any(unix, not(feature = "confined-fs")))]
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
#[cfg(windows)]
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
#[cfg(any(unix, windows))]
use std::sync::OnceLock;
#[cfg(any(test, not(feature = "confined-fs")))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::time::Duration;

use crate::PlatformError;
#[cfg(any(unix, windows))]
use crate::process::ProcessCommand;
#[cfg(windows)]
use crate::process::windows_system32_program;

#[cfg(not(feature = "confined-fs"))]
const MAX_TEMP_CREATE_ATTEMPTS: usize = 64;

#[cfg(not(feature = "confined-fs"))]
static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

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
            let root = resolve_unix_private_fallback_root(env_get)?;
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
            let root = resolve_unix_private_fallback_root(env_get)?;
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
        verify_unix_dir_checked(dir, uid, label, must_exist, 0o022)
    }

    #[cfg(windows)]
    {
        verify_windows_dir_checked(dir, label, must_exist)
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
///   locked down with `icacls /inheritance:r /grant:r "*<sid>:(OI)(CI)(F)"` and verified against
///   its SDDL (cleaning up newly created directories on failure).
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
        ensure_private_secret_dir_unix(dir)
    }

    #[cfg(windows)]
    {
        ensure_private_secret_dir_windows(dir)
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

#[cfg(feature = "confined-fs")]
fn write_private_secret_file_confined(parent: &Path, raw_name: &std::ffi::OsStr, path: &Path, secret: &[u8]) -> Result<(), PlatformError> {
    #[cfg(unix)]
    let parent_dir = {
        let uid = current_unix_uid()?;
        let lmeta =
            std::fs::symlink_metadata(parent).map_err(|err| io_err(&format!("inspect control token directory `{}`", parent.display()), &err))?;
        if lmeta.file_type().is_symlink() || !lmeta.is_dir() {
            return Err(PlatformError::InvalidPath {
                reason: format!("refusing unsafe non-directory or symlink control token directory `{}`", parent.display()),
            });
        }
        let dir = crate::confined_fs::ConfinedDir::open_ambient(parent)?;
        dir.verify_unix_dir_handle(uid, 0o022, Some((lmeta.dev(), lmeta.ino())), "control token directory")?;
        dir
    };
    #[cfg(not(unix))]
    let parent_dir = crate::confined_fs::ConfinedDir::open_ambient(parent)?;

    reject_unsafe_confined_target(&parent_dir, raw_name, path)?;
    let (mut file, staged) = parent_dir.stage_private_sibling_empty(raw_name)?;

    #[cfg(windows)]
    {
        let sid = current_windows_user_sid()?;
        let tmp_path = staged.display_path();
        apply_windows_private_file_acl(&tmp_path, &sid)?;
        verify_windows_sddl(&tmp_path, &sid, WindowsPrivateObjectKind::TokenFileCreated, "staging control token file")?;
    }

    file.write_all(secret).map_err(|err| io_err(&format!("write control token file `{}`", path.display()), &err))?;
    file.sync_all().map_err(|err| io_err(&format!("sync control token file `{}`", path.display()), &err))?;
    drop(file);

    reject_unsafe_confined_target(&parent_dir, raw_name, path)?;
    staged.persist_to(raw_name)?;
    let _ = parent_dir.sync_all();
    Ok(())
}

#[cfg(not(feature = "confined-fs"))]
fn write_private_secret_file_unconfined(parent: &Path, raw_name: &std::ffi::OsStr, path: &Path, secret: &[u8]) -> Result<(), PlatformError> {
    reject_unsafe_target_file(path, "inspect control token file")?;

    let file_name = raw_name.to_str().unwrap_or("control.token");
    let pid = std::process::id();
    let (mut file, tmp_path) = {
        let mut created = None;
        for _ in 0..MAX_TEMP_CREATE_ATTEMPTS {
            let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                // Create the staging file with `0600` atomically BEFORE writing any secret byte.
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(f) => {
                    created = Some((f, candidate));
                    break;
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(io_err(&format!("create staging control token file `{}`", candidate.display()), &err)),
            }
        }
        created.ok_or_else(|| PlatformError::Io {
            context: format!("allocate staging control token file beside `{}`", path.display()),
            message: String::from("exhausted unique sibling temp-file attempts"),
        })?
    };

    let mut cleanup = TempSecretCleanupGuard { path: tmp_path.clone(), armed: true };

    #[cfg(windows)]
    {
        let sid = current_windows_user_sid()?;
        apply_windows_private_file_acl(&tmp_path, &sid)?;
        verify_windows_sddl(&tmp_path, &sid, WindowsPrivateObjectKind::TokenFileCreated, "staging control token file")?;
    }

    file.write_all(secret).map_err(|err| io_err(&format!("write control token file `{}`", path.display()), &err))?;
    file.sync_all().map_err(|err| io_err(&format!("sync control token file `{}`", path.display()), &err))?;
    drop(file);

    reject_unsafe_target_file(path, "re-inspect control token file")?;

    std::fs::rename(&tmp_path, path).map_err(|err| io_err(&format!("atomically install control token file `{}`", path.display()), &err))?;
    cleanup.armed = false;
    let _ = crate::fs::sync_dir(parent);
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
        read_private_secret_file_unix(path, max_bytes)
    }

    #[cfg(windows)]
    {
        read_private_secret_file_windows(path, max_bytes)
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

/// Structured error returned by [`parse_whoami_user_sid_csv`] and [`validate_windows_private_sddl`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsAclError {
    /// Input string (`whoami` CSV or SDDL) was empty or syntactically malformed.
    InvalidSyntax { detail: String },
    /// User SID did not match the expected `S-1-...` format.
    InvalidSid { detail: String },
    /// SDDL security descriptor grants access to an untrusted owner or trustee or lacks protection.
    UntrustedAcl { detail: String },
}

impl std::fmt::Display for WindowsAclError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSyntax { detail } | Self::InvalidSid { detail } | Self::UntrustedAcl { detail } => f.write_str(detail),
        }
    }
}

impl std::error::Error for WindowsAclError {}

/// Verify parent directory safety, read a bounded private control token file at `path`,
/// validate UTF-8 and control-token syntax, and return a [`crate::ControlAuth`].
///
/// # Errors
/// Returns [`ControlTokenFileError`] when the parent directory or file fails private-secret
/// verification, the file does not exist or exceeds [`MAX_CONTROL_TOKEN_FILE_BYTES`], or the
/// contents are invalid UTF-8 / invalid control-token syntax.
#[cfg(any(feature = "control-auth", test))]
fn control_token_parent_dir(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."))
}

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

/// Parse the current user's Windows SID from `whoami /user /fo csv /nh` stdout.
///
/// Compiled on all platforms so it can be unit-tested on non-Windows hosts.
///
/// # Errors
/// Returns [`WindowsAclError`] when `stdout` is empty, malformed CSV, or does not contain
/// a valid Windows SID (`S-1-...`).
pub fn parse_whoami_user_sid_csv(stdout: &str) -> Result<String, WindowsAclError> {
    let trimmed_bom = stdout.strip_prefix('\u{feff}').unwrap_or(stdout);
    let Some(first_line) = trimmed_bom.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("whoami output was empty") });
    };
    let fields = parse_csv_row(first_line).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    let Some(raw_sid) = fields.get(1) else {
        return Err(WindowsAclError::InvalidSyntax { detail: format!("whoami CSV row expected 2 columns, found {}", fields.len()) });
    };
    let sid = raw_sid.trim();
    if !is_valid_windows_sid(sid) {
        return Err(WindowsAclError::InvalidSid { detail: format!("invalid Windows SID `{sid}` in whoami output") });
    }
    Ok(sid.to_ascii_uppercase())
}

/// Validate a Windows SDDL security descriptor string for a private directory or token file.
///
/// Enforces:
/// - Trusted owner (`O:`) in `{current_user_sid, BA, LA, S-1-5-32-544, SY, S-1-5-18}` (case-insensitive).
/// - Explicit DACL (`D:`) section present and not `D:NO_ACCESS_CONTROL`.
/// - Every Allow ACE (`A`, `OA`, `XA`, `ZA`) grants access only to trustees in
///   `{current_user_sid, SY, S-1-5-18, BA, LA, S-1-5-32-544, OW, S-1-3-4}` (plus `CO` / `S-1-3-0` on
///   [`WindowsPrivateObjectKind::Directory`] only when the `IO` inherit-only flag is present).
/// - For [`WindowsPrivateObjectKind::TokenFileCreated`], additionally requires a protected DACL
///   (`P` flag), zero inherited (`ID`) Allow ACEs, and at least one Allow ACE.
///
/// Compiled on all platforms so it can be unit-tested on non-Windows hosts.
///
/// # Errors
/// Returns [`WindowsAclError`] if the SDDL is malformed or grants access to an untrusted
/// owner or trustee.
pub fn validate_windows_private_sddl(sddl: &str, current_user_sid: &str, kind: WindowsPrivateObjectKind) -> Result<(), WindowsAclError> {
    let sid = current_user_sid.trim();
    if !is_valid_windows_sid(sid) {
        return Err(WindowsAclError::InvalidSid { detail: format!("invalid current user SID `{current_user_sid}`") });
    }
    let trimmed = sddl.trim();
    if trimmed.is_empty() {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("SDDL string is empty") });
    }

    let sections = parse_sddl_sections(trimmed).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    let owner =
        sections.owner.ok_or_else(|| WindowsAclError::InvalidSyntax { detail: String::from("SDDL is missing required owner `O:` section") })?.trim();
    if owner.is_empty() {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("SDDL owner `O:` section is empty") });
    }
    if !is_allowed_sddl_owner(owner, sid) {
        return Err(WindowsAclError::UntrustedAcl { detail: format!("SDDL owner `{owner}` is not trusted for current user `{sid}`") });
    }

    let dacl =
        sections.dacl.ok_or_else(|| WindowsAclError::InvalidSyntax { detail: String::from("SDDL is missing required DACL `D:` section") })?.trim();
    if dacl.is_empty() {
        return Err(WindowsAclError::InvalidSyntax { detail: String::from("SDDL DACL `D:` section is empty") });
    }
    if dacl.eq_ignore_ascii_case("NO_ACCESS_CONTROL") {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("SDDL DACL is `D:NO_ACCESS_CONTROL` (unrestricted access)") });
    }

    let (flags_str, aces_str) = match dacl.find('(') {
        Some(idx) => {
            let flags = dacl.get(..idx).unwrap_or("");
            let aces = dacl.get(idx..).unwrap_or("");
            (flags.trim(), aces.trim())
        }
        None => (dacl, ""),
    };

    if flags_str.eq_ignore_ascii_case("NO_ACCESS_CONTROL") {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("SDDL DACL is `D:NO_ACCESS_CONTROL` (unrestricted access)") });
    }
    let has_protected = parse_dacl_flags_is_protected(flags_str).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    if kind == WindowsPrivateObjectKind::TokenFileCreated && !has_protected {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("created token file DACL must be protected (missing `P` flag)") });
    }

    let aces = parse_sddl_aces(aces_str).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
    let mut allow_ace_count = 0usize;
    for ace in aces {
        if !is_allow_ace_type(ace.ace_type) {
            continue;
        }
        allow_ace_count = allow_ace_count.saturating_add(1);
        let (has_io, has_id) = parse_ace_flags(ace.ace_flags).map_err(|detail| WindowsAclError::InvalidSyntax { detail })?;
        if kind == WindowsPrivateObjectKind::TokenFileCreated && has_id {
            return Err(WindowsAclError::UntrustedAcl {
                detail: format!("created token file has inherited (`ID`) Allow ACE for trustee `{}`", ace.trustee),
            });
        }
        let allowed = is_allowed_sddl_trustee(ace.trustee, sid)
            || (kind == WindowsPrivateObjectKind::Directory && has_io && is_creator_owner_trustee(ace.trustee));
        if !allowed {
            return Err(WindowsAclError::UntrustedAcl { detail: format!("SDDL Allow ACE grants access to untrusted trustee `{}`", ace.trustee) });
        }
    }

    if kind == WindowsPrivateObjectKind::TokenFileCreated && allow_ace_count == 0 {
        return Err(WindowsAclError::UntrustedAcl { detail: String::from("created token file DACL contains no Allow ACEs") });
    }
    Ok(())
}

#[cfg(not(feature = "confined-fs"))]
struct TempSecretCleanupGuard {
    path: PathBuf,
    armed: bool,
}

#[cfg(not(feature = "confined-fs"))]
impl Drop for TempSecretCleanupGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn io_err(context: &str, err: &std::io::Error) -> PlatformError {
    PlatformError::Io { context: context.to_owned(), message: err.to_string() }
}

#[cfg(any(windows, not(feature = "confined-fs")))]
pub(crate) fn is_unsafe_symlink_or_reparse(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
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

// ---------------------------------------------------------------------------
// Unix implementation
// ---------------------------------------------------------------------------

fn cache_ok_only<T: Clone, E>(cell: &OnceLock<T>, resolve: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    if let Some(cached) = cell.get() {
        return Ok(cached.clone());
    }
    let value = resolve()?;
    let _ = cell.set(value.clone());
    Ok(value)
}

#[cfg(unix)]
fn resolve_current_unix_uid() -> Result<u32, PlatformError> {
    if let Ok(meta) = std::fs::metadata("/proc/self") {
        return Ok(meta.uid());
    }
    for bin in ["/usr/bin/id", "/bin/id", "id"] {
        if let Ok(output) = ProcessCommand::new(bin).arg("-u").run()
            && output.success
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Ok(uid) = text.trim().parse::<u32>() {
                return Ok(uid);
            }
        }
    }
    Err(PlatformError::Io {
        context: String::from("resolve current OS UID"),
        message: String::from("unable to resolve current OS UID for private user directory fallback"),
    })
}

#[cfg(unix)]
pub(crate) fn current_unix_uid() -> Result<u32, PlatformError> {
    static CACHED_UID: OnceLock<u32> = OnceLock::new();
    cache_ok_only(&CACHED_UID, resolve_current_unix_uid)
}

#[cfg(unix)]
fn verify_unix_dir_checked(
    path: &Path,
    expected_uid: u32,
    label: &str,
    must_exist: bool,
    forbidden_mode_bits: u32,
) -> Result<(), (bool, PlatformError)> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if !must_exist && err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            let is_perm_denied = err.kind() == ErrorKind::PermissionDenied;
            return Err((is_perm_denied, io_err(&format!("inspect {label} `{}`", path.display()), &err)));
        }
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err((false, PlatformError::InvalidPath { reason: format!("refusing unsafe non-directory or symlink {label} `{}`", path.display()) }));
    }
    if meta.uid() != expected_uid {
        return Err((
            false,
            PlatformError::InvalidPath {
                reason: format!("refusing {label} `{}` owned by uid {} (expected uid {expected_uid})", path.display(), meta.uid()),
            },
        ));
    }
    if (meta.mode() & forbidden_mode_bits) != 0 {
        let requirement = match forbidden_mode_bits {
            0o077 => "must be private 0700",
            0o002 => "must not be world-writable",
            _ => "must not be group/world-writable",
        };
        return Err((
            false,
            PlatformError::InvalidPath {
                reason: format!("refusing {label} `{}` with permissions {:04o} ({requirement})", path.display(), meta.mode() & 0o777),
            },
        ));
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn verify_unix_dir(path: &Path, expected_uid: u32, label: &str, must_exist: bool, forbidden_mode_bits: u32) -> Result<(), PlatformError> {
    verify_unix_dir_checked(path, expected_uid, label, must_exist, forbidden_mode_bits).map_err(|(_, err)| err)
}

#[cfg(unix)]
pub(crate) fn ensure_unix_strict_private_dir(dir: &Path, uid: u32, label: &str) -> Result<(), PlatformError> {
    match std::fs::symlink_metadata(dir) {
        Ok(_) => return verify_unix_dir(dir, uid, label, true, 0o077),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(io_err(&format!("inspect {label} `{}`", dir.display()), &err)),
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    match builder.create(dir) {
        Ok(()) => {
            if let Err(err) = verify_unix_dir(dir, uid, label, true, 0o077) {
                let _ = std::fs::remove_dir(dir);
                return Err(err);
            }
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => verify_unix_dir(dir, uid, label, true, 0o077),
        Err(err) => Err(io_err(&format!("create {label} `{}`", dir.display()), &err)),
    }
}

/// Pure table checker verifying whether `gid` is a single-user private group (UPG) belonging
/// exclusively to `uid` based on `/etc/passwd` and `/etc/group` contents (`CB-632`).
#[cfg(any(unix, test))]
fn is_single_user_private_group_in_tables(uid: u32, gid: u32, passwd: &str, group: &str) -> bool {
    let mut owner_name: Option<&str> = None;
    let mut owner_primary_gid: Option<u32> = None;
    for line in passwd.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let Some(name) = fields.next() else { continue };
        let _passwd = fields.next();
        let Some(entry_uid) = fields.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Some(entry_gid) = fields.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if entry_uid == uid {
            if owner_name.is_some() {
                // Ambiguous duplicate UID entry; fail closed.
                return false;
            }
            owner_name = Some(name);
            owner_primary_gid = Some(entry_gid);
        } else if entry_gid == gid {
            // Another user has this GID as their primary group.
            return false;
        }
    }
    let Some(username) = owner_name else {
        return false;
    };
    if owner_primary_gid != Some(gid) {
        return false;
    }

    let mut matched_group = false;
    for line in group.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let _gname = fields.next();
        let _gpasswd = fields.next();
        let Some(entry_gid) = fields.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if entry_gid != gid {
            continue;
        }
        matched_group = true;
        let members = fields.next().unwrap_or("");
        for member in members.split(',').map(str::trim).filter(|m| !m.is_empty()) {
            if member != username {
                return false;
            }
        }
    }
    matched_group
}

#[cfg(unix)]
fn is_unix_single_user_private_group(uid: u32, gid: u32) -> bool {
    const MAX_SYSTEM_TABLE_BYTES: usize = 4 * 1024 * 1024;
    let Ok(passwd) = crate::fs::read_regular_file_utf8(Path::new("/etc/passwd"), MAX_SYSTEM_TABLE_BYTES) else {
        return false;
    };
    let Ok(group) = crate::fs::read_regular_file_utf8(Path::new("/etc/group"), MAX_SYSTEM_TABLE_BYTES) else {
        return false;
    };
    is_single_user_private_group_in_tables(uid, gid, &passwd, &group)
}

#[cfg(unix)]
fn is_unix_system_ancestor(path: &Path) -> bool {
    if matches!(
        path.to_str(),
        Some(
            "/" | "/tmp"
                | "/private"
                | "/private/tmp"
                | "/var"
                | "/private/var"
                | "/var/tmp"
                | "/private/var/tmp"
                | "/run"
                | "/run/user"
                | "/home"
                | "/Users"
        )
    ) {
        return true;
    }
    let tmp = std::env::temp_dir();
    if path == tmp {
        return true;
    }
    if let Ok(canon_tmp) = std::fs::canonicalize(&tmp)
        && path == canon_tmp
    {
        return true;
    }
    false
}

#[cfg(unix)]
fn resolve_unix_private_fallback_root(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, PlatformError> {
    let uid = current_unix_uid()?;
    if let Some(raw_xdg_rt) = env_get("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_dir = PathBuf::from(raw_xdg_rt);
        verify_unix_dir(&rt_dir, uid, "XDG_RUNTIME_DIR", true, 0o077)?;
        let app_root = rt_dir.join("curvebook");
        verify_unix_dir(&app_root, uid, "runtime directory", false, 0o077)?;
        return Ok(app_root);
    }
    let tmp_base = env_get("TMPDIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let uid_root = tmp_base.join(format!("curvebook-uid-{uid}"));
    verify_unix_dir(&uid_root, uid, "per-user fallback directory", false, 0o077)?;
    Ok(uid_root)
}

#[cfg(unix)]
fn ensure_private_secret_dir_unix(parent: &Path) -> Result<(), PlatformError> {
    ensure_private_secret_dir_unix_with_hook(parent, &mut |_| {})
}

#[cfg(unix)]
fn ensure_private_secret_dir_unix_with_hook(parent: &Path, before_create: &mut dyn FnMut(&Path)) -> Result<(), PlatformError> {
    let uid = current_unix_uid()?;
    match std::fs::symlink_metadata(parent) {
        Ok(_) => return verify_unix_dir(parent, uid, "control token directory", true, 0o022),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(io_err(&format!("inspect control token directory `{}`", parent.display()), &err)),
    }

    let mut missing_dirs: Vec<PathBuf> = Vec::new();
    let mut existing_ancestor: Option<PathBuf> = None;
    let mut cur = parent;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(_) => {
                existing_ancestor = Some(cur.to_path_buf());
                break;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                missing_dirs.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) if !p.as_os_str().is_empty() => cur = p,
                    _ => break,
                }
            }
            Err(err) => return Err(io_err(&format!("inspect control token directory `{}`", cur.display()), &err)),
        }
    }

    if let Some(ancestor) = existing_ancestor.as_deref()
        && !is_unix_system_ancestor(ancestor)
    {
        let ancestor_meta = std::fs::symlink_metadata(ancestor)
            .map_err(|err| io_err(&format!("inspect control token parent directory `{}`", ancestor.display()), &err))?;
        let allow_group_write = (ancestor_meta.mode() & 0o1000) != 0 || is_unix_single_user_private_group(uid, ancestor_meta.gid());
        let forbidden_bits = if allow_group_write { 0o002 } else { 0o022 };
        verify_unix_dir(ancestor, uid, "control token parent directory", true, forbidden_bits)?;
    }

    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let cleanup_created = |dirs: &[PathBuf]| {
        for d in dirs.iter().rev() {
            if !is_unix_system_ancestor(d) {
                let _ = std::fs::remove_dir(d);
            }
        }
    };

    for dir in missing_dirs.into_iter().rev() {
        before_create(&dir);
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(&dir) {
            Ok(()) => {
                created_dirs.push(dir.clone());
                // `DirBuilder::mode(0o700)` already creates the directory with no group/other
                // bits; verify via `symlink_metadata` instead of calling symlink-following
                // `std::fs::set_permissions` (`CB-632`).
                if let Err(err) = verify_unix_dir(&dir, uid, "control token directory", true, 0o077) {
                    cleanup_created(&created_dirs);
                    return Err(err);
                }
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                if let Err(verify_err) = verify_unix_dir(&dir, uid, "control token directory", true, 0o022) {
                    cleanup_created(&created_dirs);
                    return Err(verify_err);
                }
            }
            Err(err) => {
                cleanup_created(&created_dirs);
                return Err(io_err(&format!("create control token directory `{}`", dir.display()), &err));
            }
        }
    }

    if let Err(err) = verify_unix_dir(parent, uid, "control token directory", true, 0o022) {
        cleanup_created(&created_dirs);
        return Err(err);
    }
    Ok(())
}

fn map_secret_file_open_error(path: &Path, err: &std::io::Error) -> Result<Option<Vec<u8>>, PlatformError> {
    if err.kind() == ErrorKind::NotFound {
        return Ok(None);
    }
    #[cfg(unix)]
    if crate::fs::is_unix_eloop(err) {
        return Err(PlatformError::InvalidPath { reason: format!("refusing unsafe symlink control token file `{}`", path.display()) });
    }
    Err(io_err(&format!("open control token file `{}`", path.display()), err))
}

#[cfg(unix)]
fn read_private_secret_file_unix(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
    let expected_uid = current_unix_uid()?;
    let lmeta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("inspect control token file `{}`", path.display()), &err)),
    };
    if lmeta.file_type().is_symlink() || !lmeta.file_type().is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("refusing unsafe symlink or non-regular control token file `{}`", path.display()) });
    }
    if lmeta.uid() != expected_uid {
        return Err(PlatformError::InvalidPath {
            reason: format!("refusing control token file `{}` owned by uid {} (expected uid {expected_uid})", path.display(), lmeta.uid()),
        });
    }
    if (lmeta.mode() & 0o077) != 0 {
        return Err(PlatformError::InvalidPath {
            reason: format!(
                "refusing control token file `{}` with group/world permissions {:04o} (must be private 0600)",
                path.display(),
                lmeta.mode() & 0o777
            ),
        });
    }
    let max_bytes_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if lmeta.len() > max_bytes_u64 {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: Some(lmeta.len()), limit_bytes: max_bytes });
    }

    let mut opts = OpenOptions::new();
    opts.read(true);
    let mut custom_flags = 0_i32;
    if let Some(nonblock) = crate::fs::unix_o_nonblock() {
        custom_flags |= nonblock;
    }
    if let Some(nofollow) = crate::fs::unix_o_nofollow() {
        custom_flags |= nofollow;
    }
    if custom_flags != 0 {
        opts.custom_flags(custom_flags);
    }
    let file = match opts.open(path) {
        Ok(file) => file,
        Err(err) => return map_secret_file_open_error(path, &err),
    };
    let fmeta = file.metadata().map_err(|err| io_err(&format!("inspect opened control token file `{}`", path.display()), &err))?;
    if !fmeta.file_type().is_file()
        || fmeta.uid() != expected_uid
        || (fmeta.mode() & 0o077) != 0
        || fmeta.dev() != lmeta.dev()
        || fmeta.ino() != lmeta.ino()
    {
        return Err(PlatformError::InvalidPath { reason: format!("control token file `{}` failed safety checks after open", path.display()) });
    }

    let mut buf = Vec::new();
    let cap = max_bytes_u64.saturating_add(1);
    file.take(cap).read_to_end(&mut buf).map_err(|err| io_err(&format!("read control token file `{}`", path.display()), &err))?;
    if buf.len() > max_bytes {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: None, limit_bytes: max_bytes });
    }
    Ok(Some(buf))
}

// ---------------------------------------------------------------------------
// Windows implementation
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn path_to_utf8<'a>(path: &'a Path, label: &str) -> Result<&'a str, PlatformError> {
    path.to_str().ok_or_else(|| PlatformError::InvalidPath { reason: format!("{label} path `{}` is not valid UTF-8", path.display()) })
}

#[cfg(windows)]
fn resolve_current_windows_user_sid() -> Result<String, PlatformError> {
    let output = ProcessCommand::new(windows_system32_program("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .wall_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(10))
        .max_output_bytes(16 * 1024)
        .run()
        .map_err(|err| PlatformError::Io {
            context: String::from("resolve current Windows user SID"),
            message: format!("failed to run `whoami /user`: {err}"),
        })?;
    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PlatformError::Io {
            context: String::from("resolve current Windows user SID"),
            message: format!("`whoami /user` exited with status {:?}: {}", output.status_code, stderr.trim()),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_whoami_user_sid_csv(&stdout)
        .map_err(|err| PlatformError::Io { context: String::from("resolve current Windows user SID"), message: err.to_string() })
}

#[cfg(windows)]
pub(crate) fn current_windows_user_sid() -> Result<String, PlatformError> {
    static CACHED_SID: OnceLock<String> = OnceLock::new();
    cache_ok_only(&CACHED_SID, resolve_current_windows_user_sid)
}

/// Read the owner, group, and DACL of `path` as an SDDL string through the Win32 security API
/// (`GetNamedSecurityInfoW` + `ConvertSecurityDescriptorToStringSecurityDescriptorW`).
///
/// This runs in-process: shipped code never starts a script host (PowerShell `Get-Acl`) to inspect
/// ACLs, because antivirus behaviour rules flag hidden script-host launches.
#[cfg(windows)]
fn query_windows_sddl(path: &Path, label: &str) -> Result<String, PlatformError> {
    use windows_permissions::constants::{SeObjectType, SecurityInformation};
    use windows_permissions::wrappers::{ConvertSecurityDescriptorToStringSecurityDescriptor, GetNamedSecurityInfo};

    let context = || format!("inspect ACL for {label} `{}`", path.display());
    let info = SecurityInformation::Owner | SecurityInformation::Group | SecurityInformation::Dacl;
    let descriptor = GetNamedSecurityInfo(path.as_os_str(), SeObjectType::SE_FILE_OBJECT, info).map_err(|err| io_err(&context(), &err))?;
    let sddl = ConvertSecurityDescriptorToStringSecurityDescriptor(&descriptor, info).map_err(|err| io_err(&context(), &err))?;
    let sddl = sddl
        .into_string()
        .map_err(|_| PlatformError::Io { context: context(), message: String::from("security descriptor SDDL is not valid Unicode") })?;
    let sddl = sddl.trim().to_owned();
    if sddl.is_empty() {
        return Err(PlatformError::Io { context: context(), message: String::from("security descriptor SDDL is empty") });
    }
    Ok(sddl)
}

#[cfg(windows)]
pub(crate) fn verify_windows_sddl(path: &Path, sid: &str, kind: WindowsPrivateObjectKind, label: &str) -> Result<(), PlatformError> {
    let sddl = query_windows_sddl(path, label)?;
    validate_windows_private_sddl(&sddl, sid, kind)
        .map_err(|reason| PlatformError::InvalidPath { reason: format!("refusing unsafe {label} `{}`: {reason}", path.display()) })
}

#[cfg(windows)]
fn apply_windows_private_dir_acl(dir: &Path, sid: &str) -> Result<(), PlatformError> {
    let dir_str = path_to_utf8(dir, "control token directory")?;
    let grant_arg = format!("*{sid}:(OI)(CI)(F)");
    let output = ProcessCommand::new(windows_system32_program("icacls.exe"))
        .args([dir_str, "/inheritance:r", "/grant:r", &grant_arg])
        .wall_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(10))
        .max_output_bytes(16 * 1024)
        .run()
        .map_err(|err| PlatformError::Io {
            context: format!("set private ACL on control token directory `{}`", dir.display()),
            message: err.to_string(),
        })?;
    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PlatformError::Io {
            context: format!("set private ACL on control token directory `{}`", dir.display()),
            message: format!("icacls failed (status {:?}): {}", output.status_code, stderr.trim()),
        });
    }
    Ok(())
}

#[cfg(windows)]
fn apply_windows_private_file_acl(path: &Path, sid: &str) -> Result<(), PlatformError> {
    let path_str = path_to_utf8(path, "control token file")?;
    let grant_arg = format!("*{sid}:(F)");
    let output = ProcessCommand::new(windows_system32_program("icacls.exe"))
        .args([path_str, "/inheritance:r", "/grant:r", &grant_arg])
        .wall_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(10))
        .max_output_bytes(16 * 1024)
        .run()
        .map_err(|err| PlatformError::Io {
            context: format!("set private ACL on control token file `{}`", path.display()),
            message: err.to_string(),
        })?;
    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PlatformError::Io {
            context: format!("set private ACL on control token file `{}`", path.display()),
            message: format!("icacls failed (status {:?}): {}", output.status_code, stderr.trim()),
        });
    }
    Ok(())
}

#[cfg(windows)]
fn verify_windows_dir_checked(dir: &Path, label: &str, must_exist: bool) -> Result<(), (bool, PlatformError)> {
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(err) if !must_exist && err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            let is_perm_denied = err.kind() == ErrorKind::PermissionDenied;
            return Err((is_perm_denied, io_err(&format!("inspect {label} `{}`", dir.display()), &err)));
        }
    };
    if is_unsafe_symlink_or_reparse(&meta) || !meta.is_dir() {
        return Err((
            false,
            PlatformError::InvalidPath { reason: format!("refusing unsafe non-directory, symlink, or reparse-point {label} `{}`", dir.display()) },
        ));
    }
    let sid = current_windows_user_sid().map_err(|err| (false, err))?;
    verify_windows_sddl(dir, &sid, WindowsPrivateObjectKind::Directory, label).map_err(|err| (false, err))
}

#[cfg(windows)]
fn ensure_private_secret_dir_windows(dir: &Path) -> Result<(), PlatformError> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if is_unsafe_symlink_or_reparse(&meta) || !meta.is_dir() {
                return Err(PlatformError::InvalidPath {
                    reason: format!("refusing unsafe non-directory, symlink, or reparse-point control token directory `{}`", dir.display()),
                });
            }
            let sid = current_windows_user_sid()?;
            return verify_windows_sddl(dir, &sid, WindowsPrivateObjectKind::Directory, "control token directory");
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(io_err(&format!("inspect control token directory `{}`", dir.display()), &err)),
    }

    let sid = current_windows_user_sid()?;
    let mut missing_dirs: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(_) => break,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                missing_dirs.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) if !p.as_os_str().is_empty() => cur = p,
                    _ => break,
                }
            }
            Err(err) => return Err(io_err(&format!("inspect control token directory `{}`", cur.display()), &err)),
        }
    }

    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let cleanup_created = |dirs: &[PathBuf]| {
        for d in dirs.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
    };

    for missing in missing_dirs.into_iter().rev() {
        match std::fs::create_dir(&missing) {
            Ok(()) => {
                created_dirs.push(missing.clone());
                if let Err(err) = apply_windows_private_dir_acl(&missing, &sid)
                    .and_then(|()| verify_windows_sddl(&missing, &sid, WindowsPrivateObjectKind::Directory, "control token directory"))
                {
                    cleanup_created(&created_dirs);
                    return Err(err);
                }
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                let verify_res = std::fs::symlink_metadata(&missing)
                    .map_err(|meta_err| io_err(&format!("inspect control token directory `{}`", missing.display()), &meta_err))
                    .and_then(|meta| {
                        if is_unsafe_symlink_or_reparse(&meta) || !meta.is_dir() {
                            Err(PlatformError::InvalidPath {
                                reason: format!(
                                    "refusing unsafe non-directory, symlink, or reparse-point control token directory `{}`",
                                    missing.display()
                                ),
                            })
                        } else {
                            verify_windows_sddl(&missing, &sid, WindowsPrivateObjectKind::Directory, "control token directory")
                        }
                    });
                if let Err(verify_err) = verify_res {
                    cleanup_created(&created_dirs);
                    return Err(verify_err);
                }
            }
            Err(err) => {
                cleanup_created(&created_dirs);
                return Err(io_err(&format!("create control token directory `{}`", missing.display()), &err));
            }
        }
    }

    if let Err(err) = verify_windows_dir_checked(dir, "control token directory", true).map_err(|(_, e)| e) {
        cleanup_created(&created_dirs);
        return Err(err);
    }
    Ok(())
}

#[cfg(windows)]
fn read_private_secret_file_windows(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
    let lmeta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(io_err(&format!("inspect control token file `{}`", path.display()), &err)),
    };
    if is_unsafe_symlink_or_reparse(&lmeta) || !lmeta.file_type().is_file() {
        return Err(PlatformError::InvalidPath {
            reason: format!("refusing unsafe symlink, reparse-point, or non-regular control token file `{}`", path.display()),
        });
    }
    let max_bytes_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if lmeta.len() > max_bytes_u64 {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: Some(lmeta.len()), limit_bytes: max_bytes });
    }

    let sid = current_windows_user_sid()?;
    verify_windows_sddl(path, &sid, WindowsPrivateObjectKind::TokenFileRead, "control token file")?;

    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) => return map_secret_file_open_error(path, &err),
    };
    let fmeta = file.metadata().map_err(|err| io_err(&format!("inspect opened control token file `{}`", path.display()), &err))?;
    if is_unsafe_symlink_or_reparse(&fmeta) || !fmeta.file_type().is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("control token file `{}` failed safety checks after open", path.display()) });
    }
    if fmeta.len() > max_bytes_u64 {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: Some(fmeta.len()), limit_bytes: max_bytes });
    }

    let mut buf = Vec::new();
    let cap = max_bytes_u64.saturating_add(1);
    file.take(cap).read_to_end(&mut buf).map_err(|err| io_err(&format!("read control token file `{}`", path.display()), &err))?;
    if buf.len() > max_bytes {
        return Err(PlatformError::FileTooLarge { path: path.display().to_string(), actual_bytes: None, limit_bytes: max_bytes });
    }
    Ok(Some(buf))
}

// ---------------------------------------------------------------------------
// Pure-Rust Windows SID / SDDL parser helpers (compiled on all targets)
// ---------------------------------------------------------------------------

fn parse_csv_row(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' && !field_started {
            in_quotes = true;
            field_started = true;
        } else if ch == ',' {
            fields.push(std::mem::take(&mut current));
            field_started = false;
        } else {
            current.push(ch);
            field_started = true;
        }
    }

    if in_quotes {
        return Err(String::from("unterminated quoted field in CSV row"));
    }
    fields.push(current);
    Ok(fields)
}

fn is_valid_windows_sid(sid: &str) -> bool {
    let mut parts = sid.split('-');
    let Some(prefix) = parts.next() else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case("S") {
        return false;
    }
    let Some(revision) = parts.next() else {
        return false;
    };
    if revision != "1" {
        return false;
    }
    let Some(authority) = parts.next() else {
        return false;
    };
    if authority.is_empty() || !authority.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sub_count = 0usize;
    for sub in parts {
        if sub.is_empty() || !sub.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        sub_count = sub_count.saturating_add(1);
    }
    sub_count >= 1
}

struct SddlSections<'a> {
    owner: Option<&'a str>,
    dacl: Option<&'a str>,
}

fn parse_sddl_sections(sddl: &str) -> Result<SddlSections<'_>, String> {
    let bytes = sddl.as_bytes();
    let mut markers: Vec<(u8, usize, usize)> = Vec::new();
    let mut paren_depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else {
            break;
        };
        if b == b'(' {
            paren_depth = paren_depth.saturating_add(1);
            i = i.saturating_add(1);
            continue;
        }
        if b == b')' {
            if paren_depth == 0 {
                return Err(String::from("unmatched closing `)` in SDDL"));
            }
            paren_depth -= 1;
            i = i.saturating_add(1);
            continue;
        }
        if paren_depth == 0 && matches!(b.to_ascii_uppercase(), b'O' | b'G' | b'D' | b'S') && bytes.get(i.saturating_add(1)) == Some(&b':') {
            markers.push((b.to_ascii_uppercase(), i, i.saturating_add(2)));
            i = i.saturating_add(2);
            continue;
        }
        i = i.saturating_add(1);
    }

    if paren_depth != 0 {
        return Err(String::from("unclosed `(` in SDDL"));
    }
    let Some(&(_, first_start, _)) = markers.first() else {
        return Err(String::from("SDDL contains no recognized sections"));
    };
    if let Some(leading) = sddl.get(..first_start)
        && !leading.trim().is_empty()
    {
        return Err(format!("unexpected leading text `{}` before first SDDL section", leading.trim()));
    }

    let mut owner: Option<&str> = None;
    let mut dacl: Option<&str> = None;

    for (idx, &(tag, _sec_start, val_start)) in markers.iter().enumerate() {
        let val_end = markers.get(idx.saturating_add(1)).map_or(sddl.len(), |&(_, next_start, _)| next_start);
        let value = sddl.get(val_start..val_end).unwrap_or("");
        match tag {
            b'O' => {
                if owner.is_some() {
                    return Err(String::from("duplicate `O:` section in SDDL"));
                }
                owner = Some(value);
            }
            b'D' => {
                if dacl.is_some() {
                    return Err(String::from("duplicate `D:` section in SDDL"));
                }
                dacl = Some(value);
            }
            _ => {}
        }
    }

    Ok(SddlSections { owner, dacl })
}

fn parse_dacl_flags_is_protected(flags: &str) -> Result<bool, String> {
    let mut rest = flags.trim();
    let mut has_protected = false;
    while !rest.is_empty() {
        if let Some(next) = strip_ascii_prefix_ignore_case(rest, "AR") {
            rest = next;
        } else if let Some(next) = strip_ascii_prefix_ignore_case(rest, "AI") {
            rest = next;
        } else if let Some(next) = strip_ascii_prefix_ignore_case(rest, "P") {
            has_protected = true;
            rest = next;
        } else {
            return Err(format!("unrecognized SDDL DACL flags `{flags}`"));
        }
    }
    Ok(has_protected)
}

fn strip_ascii_prefix_ignore_case<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) { input.get(prefix.len()..) } else { None }
}

struct SddlAce<'a> {
    ace_type: &'a str,
    ace_flags: &'a str,
    trustee: &'a str,
}

fn parse_sddl_aces(aces_str: &str) -> Result<Vec<SddlAce<'_>>, String> {
    let bytes = aces_str.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        while let Some(&b) = bytes.get(i) {
            if b.is_ascii_whitespace() {
                i = i.saturating_add(1);
            } else {
                break;
            }
        }
        if i >= bytes.len() {
            break;
        }
        if bytes.get(i) != Some(&b'(') {
            return Err(format!("unexpected character outside ACE in SDDL DACL `{aces_str}`"));
        }
        let start = i.saturating_add(1);
        let mut depth = 1usize;
        i = start;
        while i < bytes.len() && depth > 0 {
            match bytes.get(i) {
                Some(b'(') => depth = depth.saturating_add(1),
                Some(b')') => depth -= 1,
                _ => {}
            }
            if depth > 0 {
                i = i.saturating_add(1);
            }
        }
        if depth != 0 {
            return Err(String::from("unclosed ACE parenthesis in SDDL DACL"));
        }
        let body = aces_str.get(start..i).unwrap_or("");
        i = i.saturating_add(1);

        let mut parts = body.splitn(7, ';');
        let ace_type = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing type"))?.trim();
        let ace_flags = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing flags"))?.trim();
        let _rights = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing rights"))?;
        let _obj_guid = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing object GUID"))?;
        let _inherit_guid = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing inherit GUID"))?;
        let trustee = parts.next().ok_or_else(|| String::from("malformed SDDL ACE: missing trustee"))?.trim();
        if ace_type.is_empty() || trustee.is_empty() {
            return Err(format!("malformed SDDL ACE `({body})`: empty type or trustee"));
        }
        out.push(SddlAce { ace_type, ace_flags, trustee });
    }

    Ok(out)
}

fn parse_ace_flags(ace_flags: &str) -> Result<(bool, bool), String> {
    if ace_flags.is_empty() {
        return Ok((false, false));
    }
    if !ace_flags.is_ascii() || !ace_flags.len().is_multiple_of(2) {
        return Err(format!("malformed SDDL ACE flags `{ace_flags}`"));
    }
    let mut has_io = false;
    let mut has_id = false;
    let mut offset = 0usize;
    while offset < ace_flags.len() {
        let Some(code) = ace_flags.get(offset..offset.saturating_add(2)) else {
            return Err(format!("malformed SDDL ACE flags `{ace_flags}`"));
        };
        if code.eq_ignore_ascii_case("IO") {
            has_io = true;
        } else if code.eq_ignore_ascii_case("ID") {
            has_id = true;
        }
        offset = offset.saturating_add(2);
    }
    Ok((has_io, has_id))
}

fn is_allow_ace_type(ace_type: &str) -> bool {
    ace_type.eq_ignore_ascii_case("A")
        || ace_type.eq_ignore_ascii_case("OA")
        || ace_type.eq_ignore_ascii_case("XA")
        || ace_type.eq_ignore_ascii_case("ZA")
}

fn is_allowed_sddl_owner(owner: &str, current_user_sid: &str) -> bool {
    owner.eq_ignore_ascii_case(current_user_sid)
        || owner.eq_ignore_ascii_case("BA")
        || owner.eq_ignore_ascii_case("LA")
        || owner.eq_ignore_ascii_case("S-1-5-32-544")
        || owner.eq_ignore_ascii_case("SY")
        || owner.eq_ignore_ascii_case("S-1-5-18")
}

fn is_allowed_sddl_trustee(trustee: &str, current_user_sid: &str) -> bool {
    trustee.eq_ignore_ascii_case(current_user_sid)
        || trustee.eq_ignore_ascii_case("SY")
        || trustee.eq_ignore_ascii_case("S-1-5-18")
        || trustee.eq_ignore_ascii_case("BA")
        || trustee.eq_ignore_ascii_case("LA")
        || trustee.eq_ignore_ascii_case("S-1-5-32-544")
        || trustee.eq_ignore_ascii_case("OW")
        || trustee.eq_ignore_ascii_case("S-1-3-4")
}

fn is_creator_owner_trustee(trustee: &str) -> bool {
    trustee.eq_ignore_ascii_case("CO") || trustee.eq_ignore_ascii_case("S-1-3-0")
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER_SID: &str = "S-1-5-21-3623811015-3361044348-30300820-1013";
    const OTHER_USER_SID: &str = "S-1-5-21-3623811015-3361044348-30300820-1014";

    #[test]
    fn parse_whoami_csv_accepts_standard_and_bom_output() {
        let standard = format!("\"DESKTOP-LAB\\alice\",\"{USER_SID}\"\r\n");
        assert_eq!(parse_whoami_user_sid_csv(&standard), Ok(USER_SID.to_owned()));

        let with_bom = format!("\u{feff}\"DOMAIN\\bob \"\"quoted\"\"\",\"{USER_SID}\"\n");
        assert_eq!(parse_whoami_user_sid_csv(&with_bom), Ok(USER_SID.to_owned()));
    }

    #[test]
    fn parse_whoami_csv_rejects_empty_and_malformed_rows() {
        assert!(parse_whoami_user_sid_csv("").is_err());
        assert!(parse_whoami_user_sid_csv("   \r\n").is_err());
        assert!(parse_whoami_user_sid_csv("\"only-one-col\"").is_err());
        assert!(parse_whoami_user_sid_csv("\"DESKTOP\\alice\",\"NOT-A-SID\"").is_err());
        assert!(parse_whoami_user_sid_csv("\"DESKTOP\\alice\",\"S-2-5-18\"").is_err());
        assert!(parse_whoami_user_sid_csv("\"DESKTOP\\alice\",\"S-1-5\"").is_err());
        assert!(parse_whoami_user_sid_csv("\"unterminated").is_err());
    }

    #[test]
    fn validate_sddl_accepts_standard_appdata_dir_and_elevated_owner() {
        let appdata = format!("O:{USER_SID}G:S-1-5-21-1-2-3-513D:AI(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)(A;OICIID;FA;;;{USER_SID})");
        assert_eq!(validate_windows_private_sddl(&appdata, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
        assert_eq!(validate_windows_private_sddl(&appdata, USER_SID, WindowsPrivateObjectKind::TokenFileRead), Ok(()));

        let elevated = format!("O:BAG:S-1-5-21-1-2-3-513D:PAI(A;OICI;FA;;;{USER_SID})(A;OICI;FA;;;S-1-5-18)(A;OICI;FA;;;S-1-5-32-544)(A;;FR;;;OW)");
        assert_eq!(validate_windows_private_sddl(&elevated, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));

        // Built-in local Administrator (RID -500, e.g. GitHub Actions runneradmin) is abbreviated
        // as `LA` by ConvertSecurityDescriptorToStringSecurityDescriptorW.
        let local_admin_sid = "S-1-5-21-305700462-3032579219-2959144209-500";
        let local_admin_dir = "O:LAG:S-1-5-21-305700462-3032579219-2959144209-513D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;LA)";
        assert_eq!(validate_windows_private_sddl(local_admin_dir, local_admin_sid, WindowsPrivateObjectKind::Directory), Ok(()));
        let local_admin_token = "O:LAG:S-1-5-21-305700462-3032579219-2959144209-513D:P(A;;FA;;;LA)";
        assert_eq!(validate_windows_private_sddl(local_admin_token, local_admin_sid, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
        assert_eq!(validate_windows_private_sddl(local_admin_token, local_admin_sid, WindowsPrivateObjectKind::TokenFileRead), Ok(()));
    }

    #[test]
    fn validate_sddl_accepts_icacls_protected_token_file() {
        let protected = format!("O:{USER_SID}G:S-1-5-21-1-2-3-513D:P(A;;FA;;;{USER_SID})");
        assert_eq!(validate_windows_private_sddl(&protected, USER_SID, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
        assert_eq!(validate_windows_private_sddl(&protected, USER_SID, WindowsPrivateObjectKind::TokenFileRead), Ok(()));
    }

    #[test]
    fn validate_sddl_rejects_untrusted_trustees() {
        for trustee in ["BU", "S-1-5-32-545", "WD", "S-1-1-0", "AU", "IU", "AN", "BG", "AC", OTHER_USER_SID, "DU"] {
            let sddl = format!("O:{USER_SID}D:PAI(A;OICI;FA;;;{USER_SID})(A;OICI;FR;;;{trustee})");
            let err = validate_windows_private_sddl(&sddl, USER_SID, WindowsPrivateObjectKind::Directory).unwrap_err();
            assert!(err.to_string().contains(trustee), "expected error mentioning `{trustee}`, got `{err}`");
        }
    }

    #[test]
    fn validate_sddl_rejects_untrusted_owner_missing_dacl_and_no_access_control() {
        let bad_owner = format!("O:{OTHER_USER_SID}D:P(A;;FA;;;{USER_SID})");
        assert!(validate_windows_private_sddl(&bad_owner, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

        let missing_dacl = format!("O:{USER_SID}G:BA");
        assert!(validate_windows_private_sddl(&missing_dacl, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

        let null_dacl = format!("O:{USER_SID}D:NO_ACCESS_CONTROL");
        assert!(validate_windows_private_sddl(&null_dacl, USER_SID, WindowsPrivateObjectKind::Directory).is_err());
    }

    #[test]
    fn validate_sddl_handles_creator_owner_io_rules() {
        let dir_with_io = format!("O:{USER_SID}D:AI(A;OICI;FA;;;{USER_SID})(A;OICIIO;GA;;;CO)");
        assert_eq!(validate_windows_private_sddl(&dir_with_io, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
        assert!(validate_windows_private_sddl(&dir_with_io, USER_SID, WindowsPrivateObjectKind::TokenFileRead).is_err());
        assert!(validate_windows_private_sddl(&dir_with_io, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());

        let dir_without_io = format!("O:{USER_SID}D:AI(A;OICI;FA;;;{USER_SID})(A;OICI;GA;;;CO)");
        assert!(validate_windows_private_sddl(&dir_without_io, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

        let dir_sid_with_io = format!("O:{USER_SID}D:AI(A;OICI;FA;;;{USER_SID})(A;OICIIO;GA;;;S-1-3-0)");
        assert_eq!(validate_windows_private_sddl(&dir_sid_with_io, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
    }

    #[test]
    fn validate_sddl_enforces_token_file_created_protection_and_no_inherited_aces() {
        let unprotected = format!("O:{USER_SID}D:AI(A;;FA;;;{USER_SID})");
        assert!(validate_windows_private_sddl(&unprotected, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());

        let inherited_ace = format!("O:{USER_SID}D:P(A;ID;FA;;;{USER_SID})");
        assert!(validate_windows_private_sddl(&inherited_ace, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());

        let deny_only = format!("O:{USER_SID}D:P(D;;FA;;;WD)");
        assert!(validate_windows_private_sddl(&deny_only, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());
    }

    #[test]
    fn validate_sddl_inspects_conditional_and_object_allow_aces() {
        let cond_bad = format!("O:{USER_SID}D:P(A;;FA;;;{USER_SID})(XA;;FR;;;WD;(WIN://SYSAPPID Contains \"x\"))");
        assert!(validate_windows_private_sddl(&cond_bad, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

        let obj_bad = format!("O:{USER_SID}D:P(A;;FA;;;{USER_SID})(OA;;FR;;;BU)");
        assert!(validate_windows_private_sddl(&obj_bad, USER_SID, WindowsPrivateObjectKind::Directory).is_err());
    }

    #[test]
    fn control_token_file_path_formats_expected_name() {
        assert_eq!(control_token_file_path(Path::new("/tmp/cb"), 8080), PathBuf::from("/tmp/cb/control-8080.token"));
    }

    #[test]
    fn single_user_private_group_table_checks() {
        let passwd_upg = "root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000:Alice:/home/alice:/bin/bash\nbob:x:1001:1001:Bob:/home/bob:/bin/bash\n";
        let group_upg = "root:x:0:\nalice:x:1000:\nbob:x:1001:\n";
        assert!(is_single_user_private_group_in_tables(1000, 1000, passwd_upg, group_upg));

        // Explicit self-membership in /etc/group is still single-user.
        let group_self = "alice:x:1000:alice\n";
        assert!(is_single_user_private_group_in_tables(1000, 1000, passwd_upg, group_self));

        // Shared group with another member in /etc/group must be rejected.
        let group_shared_member = "alice:x:1000:alice,bob\n";
        assert!(!is_single_user_private_group_in_tables(1000, 1000, passwd_upg, group_shared_member));

        // Shared primary group (e.g. `users` or `staff`) in /etc/passwd must be rejected.
        let passwd_shared = "alice:x:1000:100:Alice:/home/alice:/bin/bash\nbob:x:1001:100:Bob:/home/bob:/bin/bash\n";
        let group_users = "users:x:100:\n";
        assert!(!is_single_user_private_group_in_tables(1000, 100, passwd_shared, group_users));

        // Missing group entry fails closed.
        assert!(!is_single_user_private_group_in_tables(1000, 1000, passwd_upg, "root:x:0:\n"));
    }

    #[cfg(unix)]
    mod unix_tests {
        use super::*;
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        fn unique_test_dir(tag: &str) -> PathBuf {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let dir = std::env::temp_dir().join(format!("cb-private-fs-{tag}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            dir
        }

        #[test]
        fn write_and_read_round_trip_sets_0700_and_0600() {
            let root = unique_test_dir("roundtrip");
            let token_dir = root.join("nested").join("cfg");
            let token_path = control_token_file_path(&token_dir, 9123);

            write_private_secret_file(&token_path, b"secret-token-value").unwrap();

            let dir_mode = std::fs::symlink_metadata(&token_dir).unwrap().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            let file_mode = std::fs::symlink_metadata(&token_path).unwrap().mode() & 0o777;
            assert_eq!(file_mode, 0o600);

            assert_eq!(read_private_secret_file(&token_path, 128).unwrap(), Some(b"secret-token-value".to_vec()));
            assert_eq!(read_private_secret_file(&control_token_file_path(&token_dir, 9999), 128).unwrap(), None);

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn rejects_symlink_dir_and_symlink_token_file() {
            let root = unique_test_dir("symlink");
            let real_dir = root.join("real");
            std::fs::create_dir(&real_dir).unwrap();
            std::fs::set_permissions(&real_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            let link_dir = root.join("link-dir");
            symlink(&real_dir, &link_dir).unwrap();

            assert!(verify_private_secret_dir(&link_dir, "config dir", true).is_err());
            assert!(ensure_private_secret_dir(&link_dir).is_err());

            let real_file = real_dir.join("real.token");
            std::fs::write(&real_file, b"abc").unwrap();
            std::fs::set_permissions(&real_file, std::fs::Permissions::from_mode(0o600)).unwrap();
            let link_file = real_dir.join("control-8080.token");
            symlink(&real_file, &link_file).unwrap();

            assert!(write_private_secret_file(&link_file, b"new-secret").is_err());
            assert!(read_private_secret_file(&link_file, 128).is_err());

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn rejects_permissive_dir_and_file_modes() {
            let root = unique_test_dir("permissive");
            let open_dir = root.join("open-dir");
            std::fs::create_dir(&open_dir).unwrap();
            std::fs::set_permissions(&open_dir, std::fs::Permissions::from_mode(0o775)).unwrap();

            assert!(verify_private_secret_dir(&open_dir, "config dir", true).is_err());
            assert!(ensure_private_secret_dir(&open_dir).is_err());

            let private_dir = root.join("private-dir");
            ensure_private_secret_dir(&private_dir).unwrap();
            let token_path = control_token_file_path(&private_dir, 4040);
            write_private_secret_file(&token_path, b"tok").unwrap();
            std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o644)).unwrap();

            assert!(read_private_secret_file(&token_path, 128).is_err());

            std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert!(matches!(read_private_secret_file(&token_path, 2), Err(PlatformError::FileTooLarge { .. })));

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn resolve_control_token_dir_respects_precedence() {
            let root = unique_test_dir("resolve");
            let explicit = root.join("explicit");
            let xdg = root.join("xdg");
            std::fs::create_dir(&xdg).unwrap();
            std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
            let home = root.join("home");

            let resolved_explicit = resolve_control_token_dir_with_env(&|k| match k {
                "CURVEBOOK_CONFIG_DIR" => Some(explicit.as_os_str().to_os_string()),
                "XDG_CONFIG_HOME" => Some(xdg.as_os_str().to_os_string()),
                "HOME" => Some(home.as_os_str().to_os_string()),
                _ => None,
            })
            .unwrap();
            assert_eq!(resolved_explicit, ControlTokenDir { path: explicit, is_implicit_home: false });

            let resolved_home = resolve_control_token_dir_with_env(&|k| match k {
                "HOME" => Some(home.as_os_str().to_os_string()),
                _ => None,
            })
            .unwrap();
            assert!(resolved_home.is_implicit_home);

            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn ensure_private_secret_dir_unix_verifies_already_exists_races_and_rolls_back() {
            let root = unique_test_dir("unix-race-verify");

            // 1. Existing intermediate symlink or permissive ancestor is rejected before creating child.
            let real_other = root.join("real_other");
            std::fs::create_dir(&real_other).unwrap();
            std::fs::set_permissions(&real_other, std::fs::Permissions::from_mode(0o700)).unwrap();
            let link_mid = root.join("link_mid");
            symlink(&real_other, &link_mid).unwrap();
            assert!(matches!(ensure_private_secret_dir(&link_mid.join("leaf")), Err(PlatformError::InvalidPath { .. })));
            assert!(!real_other.join("leaf").exists());

            let open_mid = root.join("open_mid");
            std::fs::create_dir(&open_mid).unwrap();
            std::fs::set_permissions(&open_mid, std::fs::Permissions::from_mode(0o777)).unwrap();
            assert!(matches!(ensure_private_secret_dir(&open_mid.join("leaf")), Err(PlatformError::InvalidPath { .. })));
            assert!(!open_mid.join("leaf").exists());

            // 1b. User-owned 0o775 existing parent (standard Linux UPG umask 0002) is allowed,
            // and the newly created missing child is still strictly 0o700.
            let upg_mid = root.join("upg_mid");
            std::fs::create_dir(&upg_mid).unwrap();
            std::fs::set_permissions(&upg_mid, std::fs::Permissions::from_mode(0o775)).unwrap();
            let upg_leaf = upg_mid.join("nested").join("leaf");
            ensure_private_secret_dir(&upg_leaf).unwrap();
            assert_eq!(std::fs::symlink_metadata(upg_mid.join("nested")).unwrap().mode() & 0o777, 0o700);
            assert_eq!(std::fs::symlink_metadata(&upg_leaf).unwrap().mode() & 0o777, 0o700);

            // 2. Deterministic AlreadyExists race loser: symlink planted at intermediate component is rejected.
            let target_sym = root.join("race_sym").join("mid").join("leaf");
            let mid_sym = root.join("race_sym").join("mid");
            let err_sym = ensure_private_secret_dir_unix_with_hook(&target_sym, &mut |dir| {
                if dir == mid_sym {
                    let _ = symlink(&real_other, dir);
                }
            })
            .unwrap_err();
            assert!(matches!(err_sym, PlatformError::InvalidPath { .. }));
            assert!(!real_other.join("leaf").exists());

            // 3. Deterministic AlreadyExists race loser: permissive 0o777 dir at intermediate component is rejected.
            let target_perm = root.join("race_perm").join("mid").join("leaf");
            let mid_perm = root.join("race_perm").join("mid");
            let err_perm = ensure_private_secret_dir_unix_with_hook(&target_perm, &mut |dir| {
                if dir == mid_perm {
                    let _ = std::fs::create_dir(dir);
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777));
                }
            })
            .unwrap_err();
            assert!(matches!(err_perm, PlatformError::InvalidPath { .. }));
            assert!(!target_perm.exists());

            // 4. Deterministic AlreadyExists race loser: valid 0o700 dir passes and continues cleanly.
            let target_ok = root.join("race_ok").join("mid").join("leaf");
            let mid_ok = root.join("race_ok").join("mid");
            ensure_private_secret_dir_unix_with_hook(&target_ok, &mut |dir| {
                if dir == mid_ok {
                    let _ = std::fs::create_dir(dir);
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
                }
            })
            .unwrap();
            assert_eq!(std::fs::symlink_metadata(&target_ok).unwrap().mode() & 0o777, 0o700);

            // 5. Mid-creation failure rolls back newly created empty parent directories without touching `root`.
            let target_rb = root.join("rb_parent").join("rb_child");
            let rb_parent = root.join("rb_parent");
            let rb_child = root.join("rb_parent").join("rb_child");
            let err_rb = ensure_private_secret_dir_unix_with_hook(&target_rb, &mut |dir| {
                if dir == rb_child {
                    let _ = std::fs::set_permissions(&rb_parent, std::fs::Permissions::from_mode(0o500));
                }
            })
            .unwrap_err();
            assert!(matches!(err_rb, PlatformError::Io { .. }));
            // Restore write permission if rollback couldn't remove read-only parent (Unix allows removing an empty 0o500 dir from writable `root`!).
            assert!(!rb_parent.exists(), "rollback must remove newly created empty parent directory");
            assert!(root.exists(), "existing ancestor root must be preserved");

            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(windows)]
    mod windows_tests {
        use super::*;

        fn unique_test_dir(tag: &str) -> PathBuf {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let dir = std::env::temp_dir().join(format!("cb-private-fs-{tag}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            dir
        }

        #[test]
        fn windows_private_dir_and_token_file_enforce_acl() {
            let root = unique_test_dir("win-acl");
            let private_dir = root.join("private");
            let token_path = control_token_file_path(&private_dir, 9124);

            write_private_secret_file(&token_path, b"windows-secret-token").unwrap();

            let sid = current_windows_user_sid().unwrap();
            let sddl = query_windows_sddl(&token_path, "token").unwrap();
            assert_eq!(validate_windows_private_sddl(&sddl, &sid, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
            assert_eq!(verify_private_secret_dir(&private_dir, "config dir", true), Ok(()));
            assert_eq!(read_private_secret_file(&token_path, 128).unwrap(), Some(b"windows-secret-token".to_vec()));

            // Shared directory granting Builtin Users (S-1-5-32-545) RX must be rejected without modifying its ACL.
            let shared_dir = root.join("shared");
            std::fs::create_dir_all(&shared_dir).unwrap();
            let shared_str = shared_dir.to_str().unwrap();
            let grant_out = ProcessCommand::new("icacls").args([shared_str, "/grant", "*S-1-5-32-545:(OI)(CI)(RX)"]).run().unwrap();
            assert!(grant_out.success, "icacls grant failed: {}", String::from_utf8_lossy(&grant_out.stderr));

            assert!(verify_private_secret_dir(&shared_dir, "shared dir", true).is_err());
            assert!(ensure_private_secret_dir(&shared_dir).is_err());
            assert!(write_private_secret_file(&control_token_file_path(&shared_dir, 9125), b"nope").is_err());

            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn control_token_parent_dir_normalizes_bare_relative_filename_to_dot() {
        assert_eq!(control_token_parent_dir(Path::new("control.token")), Path::new("."));
        assert_eq!(control_token_parent_dir(Path::new("./control.token")), Path::new("."));
        assert_eq!(control_token_parent_dir(Path::new("subdir/control.token")), Path::new("subdir"));
    }

    #[test]
    fn cache_ok_only_retries_after_transient_error_and_caches_success() {
        let cell: OnceLock<u32> = OnceLock::new();
        let mut calls = 0u32;

        let first: Result<u32, &'static str> = cache_ok_only(&cell, || {
            calls += 1;
            Err("transient failure")
        });
        assert_eq!(first, Err("transient failure"));
        assert_eq!(calls, 1);
        assert!(cell.get().is_none(), "transient errors must not be latched in OnceLock");

        let second: Result<u32, &'static str> = cache_ok_only(&cell, || {
            calls += 1;
            Ok(42)
        });
        assert_eq!(second, Ok(42));
        assert_eq!(calls, 2);

        let third: Result<u32, &'static str> = cache_ok_only(&cell, || {
            calls += 1;
            Ok(99)
        });
        assert_eq!(third, Ok(42));
        assert_eq!(calls, 2, "cached Ok value must be reused without re-running resolver");
    }

    #[test]
    fn map_secret_file_open_error_maps_not_found_and_unix_eloop() {
        let path = Path::new("/tmp/control-token");
        let not_found = std::io::Error::from(ErrorKind::NotFound);
        assert_eq!(map_secret_file_open_error(path, &not_found).expect("NotFound maps to Ok(None)"), None);

        let perm_denied = std::io::Error::from(ErrorKind::PermissionDenied);
        assert!(matches!(map_secret_file_open_error(path, &perm_denied), Err(PlatformError::Io { .. })));

        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt as _, symlink};
            let dir = std::env::temp_dir().join(format!("cb-private-fs-eloop-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let target = dir.join("target");
            let link = dir.join("link");
            std::fs::write(&target, b"x").unwrap();
            symlink(&target, &link).unwrap();
            let nofollow = crate::fs::unix_o_nofollow().expect("O_NOFOLLOW defined on Unix");
            let err = OpenOptions::new().read(true).custom_flags(nofollow).open(&link).unwrap_err();
            assert!(
                matches!(map_secret_file_open_error(&link, &err), Err(PlatformError::InvalidPath { .. })),
                "Unix ELOOP from O_NOFOLLOW must map to InvalidPath, got {:?}",
                map_secret_file_open_error(&link, &err)
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

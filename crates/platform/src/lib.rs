//! Host platform safety primitives for CurveBook: atomic filesystem writes, bounded
//! subprocess execution, canonicalized `--workdir` path containment, and checked shared-state locks.
//!
//! Layer L0 crate: depends only on `std`, `getrandom`, and `sha2` (with optional `cap-std`,
//! `serde_json`, and `subtle`, plus platform-gated OS wrappers).
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod a11y;
pub mod base64;
#[cfg(feature = "confined-fs")]
pub mod confined_fs;
#[cfg(feature = "control-auth")]
pub mod control_auth;
pub mod fs;
#[cfg(feature = "confined-fs")]
pub mod path_guard;
pub mod private_fs;
pub mod process;
pub mod random;
pub mod sha256;
pub mod sync;

use std::fmt;

pub use a11y::{MacosTitlebarDoubleClickAction, REDUCED_MOTION_ENV, macos_titlebar_double_click_action, os_reduced_motion};
pub use base64::Base64Error;
#[cfg(feature = "confined-fs")]
pub use confined_fs::{ConfinedDir, ConfinedEntryMeta, ConfinedPermissions, StagedConfinedSibling};
#[cfg(feature = "control-auth")]
pub use control_auth::{
    CONTROL_AUTH_CLIENT_DOMAIN, CONTROL_AUTH_NONCE_BYTES, CONTROL_AUTH_SERVER_DOMAIN, CONTROL_AUTH_TOKEN_BYTES, ControlAuth, ControlAuthError,
    MAX_CONTROL_TOKEN_BYTES, MIN_CONTROL_TOKEN_BYTES, PendingControlChallenge, decode_hex_32, encode_hex_32, hmac_sha256,
};
pub use fs::{
    AtomicWriteGuard, AtomicWriteOutcome, DEFAULT_STALE_TEMP_MAX_AGE, DEFAULT_STALE_WRITE_LOCK_MAX_AGE, FileFingerprint, FileIdentity,
    PathWriteLockGuard, acquire_path_write_lock, open_regular_file_readonly, paths_refer_to_same_file, read_regular_file_bytes,
    read_regular_file_bytes_if_exists, read_regular_file_utf8, sweep_stale_temp_files, sweep_stale_write_locks, sync_dir, write_atomic,
    write_atomic_guarded, write_atomic_guarded_outcome, write_atomic_guarded_with_hook, write_atomic_guarded_with_hook_outcome,
    write_atomic_with_hook,
};
#[cfg(feature = "confined-fs")]
pub use path_guard::PATH_PARAM_KEYS;
#[cfg(feature = "confined-fs")]
pub use path_guard::{PathResolver, WorkdirGuard, ensure_regular_file};
#[cfg(feature = "control-auth")]
pub use private_fs::ControlTokenFileError;
pub use private_fs::{
    ControlTokenDir, WindowsAclError, WindowsPrivateObjectKind, control_token_file_path, ensure_private_secret_dir, parse_whoami_user_sid_csv,
    read_private_secret_file, resolve_control_token_dir_with_env, validate_windows_private_sddl, verify_private_secret_dir,
    verify_private_secret_dir_checked, write_private_secret_file,
};
pub use process::{DEFAULT_IDLE_TIMEOUT, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_WALL_TIMEOUT, ProcessCommand, ProcessOutput};
pub use process::{local_host_fingerprint, reveal_in_file_manager};
pub use random::{MAX_JS_SAFE_SEED, random_js_safe_seed};
pub use sha256::{Sha256, sha256_bytes, sha256_hex};

/// Kind of timeout deadline exceeded while executing a child process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeoutKind {
    /// Total elapsed wall-clock limit since process spawn was exceeded.
    Wall,
    /// No bytes were received from `stdout` or `stderr` within the idle window.
    Idle,
}

impl fmt::Display for TimeoutKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wall => f.write_str("wall"),
            Self::Idle => f.write_str("idle"),
        }
    }
}

/// Structured error returned by `curvebook-platform` filesystem, subprocess, and path-guard helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    /// Target executable could not be found on `PATH` or at the specified location.
    ProgramNotFound { program: String },
    /// Child process exceeded its wall-clock or idle timeout and was terminated.
    TimedOut { program: String, kind: TimeoutKind, limit_ms: u64 },
    /// Child process wrote more than `limit_bytes` to `stdout` or `stderr` and was terminated.
    OutputLimitExceeded { program: String, stream: &'static str, limit_bytes: usize },
    /// Target regular file exceeded `limit_bytes` before or during bounded reading.
    FileTooLarge { path: String, actual_bytes: Option<u64>, limit_bytes: usize },
    /// Input path or workdir configuration was empty, non-directory, or syntactically invalid.
    InvalidPath { reason: String },
    /// Path escaped or attempted to traverse outside the confined `workdir`.
    PathEscape { path: String, workdir: String },
    /// Target file already exists and is marked read-only.
    ReadOnlyTarget { path: String },
    /// Target file changed on disk since the caller's expected fingerprint was recorded.
    ModifiedExternally { path: String },
    /// Underlying operating-system I/O failure with operation context.
    Io { context: String, message: String },
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProgramNotFound { program } => write!(f, "program `{program}` was not found"),
            Self::TimedOut { program, kind, limit_ms } => {
                write!(f, "program `{program}` exceeded {kind} timeout of {limit_ms}ms")
            }
            Self::OutputLimitExceeded { program, stream, limit_bytes } => {
                write!(f, "program `{program}` exceeded {stream} output cap of {limit_bytes} bytes")
            }
            Self::FileTooLarge { path, actual_bytes, limit_bytes } => match actual_bytes {
                Some(actual) => write!(f, "file `{path}` size {actual} bytes exceeds limit of {limit_bytes} bytes"),
                None => write!(f, "file `{path}` exceeds limit of {limit_bytes} bytes"),
            },
            Self::InvalidPath { reason } => write!(f, "invalid path: {reason}"),
            Self::PathEscape { path, workdir } => {
                write!(f, "path `{path}` escapes workdir `{workdir}`")
            }
            Self::ReadOnlyTarget { path } => {
                write!(f, "target file `{path}` is read-only and cannot be overwritten")
            }
            Self::ModifiedExternally { path } => {
                write!(f, "target file `{path}` was modified externally since it was last read or saved")
            }
            Self::Io { context, message } => write!(f, "{context}: {message}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Replace the current Unix process image with `current_exe` and the same CLI arguments plus
/// `extra_env` overrides (100% safe alternative to `unsafe std::env::set_var` under Rust 2024).
///
/// # Errors
/// Returns [`PlatformError::Io`] if resolving `current_exe` or calling `exec` fails.
#[cfg(unix)]
pub fn reexec_current_exe_with_env(extra_env: &[(&str, &str)]) -> Result<!, PlatformError> {
    use std::os::unix::process::CommandExt as _;
    let exe = std::env::current_exe().map_err(|err| PlatformError::Io { context: String::from("resolve current_exe"), message: err.to_string() })?;
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(&args);
    for &(key, val) in extra_env {
        cmd.env(key, val);
    }
    let err = cmd.exec();
    Err(PlatformError::Io { context: format!("re-exec `{}`", exe.display()), message: err.to_string() })
}

#[cfg(test)]
mod tests {
    use super::{PlatformError, TimeoutKind};

    #[test]
    fn error_variants_format_cleanly() {
        let missing = PlatformError::ProgramNotFound { program: String::from("missing-bin") };
        assert!(missing.to_string().contains("missing-bin"));

        let timeout = PlatformError::TimedOut { program: String::from("sleep"), kind: TimeoutKind::Wall, limit_ms: 100 };
        assert!(timeout.to_string().contains("wall timeout of 100ms"));

        let idle = PlatformError::TimedOut { program: String::from("sleep"), kind: TimeoutKind::Idle, limit_ms: 50 };
        assert!(idle.to_string().contains("idle timeout of 50ms"));

        let cap = PlatformError::OutputLimitExceeded { program: String::from("yes"), stream: "stdout", limit_bytes: 1024 };
        assert!(cap.to_string().contains("stdout output cap of 1024 bytes"));

        let large_known = PlatformError::FileTooLarge { path: String::from("huge.csv"), actual_bytes: Some(2048), limit_bytes: 1024 };
        assert!(large_known.to_string().contains("size 2048 bytes exceeds limit of 1024 bytes"));

        let large_stream = PlatformError::FileTooLarge { path: String::from("growing.csv"), actual_bytes: None, limit_bytes: 1024 };
        assert!(large_stream.to_string().contains("exceeds limit of 1024 bytes"));

        let invalid = PlatformError::InvalidPath { reason: String::from("empty") };
        assert!(invalid.to_string().contains("empty"));

        let escape = PlatformError::PathEscape { path: String::from("../x"), workdir: String::from("/wd") };
        assert!(escape.to_string().contains("escapes workdir"));

        let ro = PlatformError::ReadOnlyTarget { path: String::from("locked.curvebook") };
        assert!(ro.to_string().contains("read-only"));

        let ext = PlatformError::ModifiedExternally { path: String::from("shared.curvebook") };
        assert!(ext.to_string().contains("modified externally"));

        let io = PlatformError::Io { context: String::from("write"), message: String::from("disk full") };
        assert!(io.to_string().contains("disk full"));
    }
}

use std::fs::{File, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
#[cfg(target_os = "macos")]
use std::time::Duration;

use crate::PlatformError;

use super::hardening::{
    macos_tcc_cannot_create_guidance, macos_tcc_existing_file_guidance, macos_tcc_guarded_create_guidance, preserve_permissions_best_effort,
    retry_windows_sharing, sync_file_best_effort,
};
use super::locks::acquire_path_write_lock;
use super::sweep::{should_run_auto_sweep, sweep_stale_temp_files_inner};
use super::{
    DEFAULT_STALE_TEMP_MAX_AGE, FileFingerprint, MAX_AUTO_SWEEP_DIR_ENTRIES, MAX_SYMLINK_HOPS, MAX_TEMP_CREATE_ATTEMPTS, TMP_FILE_SEQ, io_err,
    sync_dir,
};

/// Pre-write safety checks enforced by [`write_atomic_guarded`] before staging and renaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtomicWriteGuard {
    /// When `Some`, verify that an existing regular file at the target still matches this
    /// fingerprint (metadata length fast-fail before staging, authoritative digest under the
    /// path write lock immediately before rename).
    pub expected_fingerprint: Option<FileFingerprint>,
    /// Refuse overwriting an existing target file whose OS permissions mark it read-only.
    pub refuse_readonly: bool,
    /// Best-effort preservation of macOS extended attributes and ACLs when replacing an existing
    /// file. Defaults to `false` so app-private lock, journal, and snapshot writes never spawn
    /// metadata helper subprocesses; user-visible document saves/exports may opt in.
    pub preserve_os_metadata: bool,
}

impl Default for AtomicWriteGuard {
    fn default() -> Self {
        Self { expected_fingerprint: None, refuse_readonly: true, preserve_os_metadata: false }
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

    /// Configure whether macOS extended attributes and ACLs are preserved on overwrite
    /// (defaults to `false`).
    #[must_use]
    pub const fn with_preserve_os_metadata(mut self, preserve_os_metadata: bool) -> Self {
        self.preserve_os_metadata = preserve_os_metadata;
        self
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
    pub(crate) const fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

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
        retry_windows_sharing(|| std::fs::rename(&self.path, target))
            .map_err(|err| io_err(&format!("rename `{}` to `{}`", self.path.display(), target.display()), &err))?;
        self.armed = false;
        Ok(())
    }
}

fn set_readonly_best_effort(path: &Path, readonly: bool) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() != readonly {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = perms.mode();
                let next_mode = if readonly { mode & !0o222 } else { mode | 0o200 };
                perms.set_mode(next_mode);
            }
            #[cfg(not(unix))]
            {
                perms.set_readonly(readonly);
            }
            let _ = std::fs::set_permissions(path, perms);
        }
    }
}

impl Drop for StagedSibling {
    fn drop(&mut self) {
        if self.armed
            && !self.path.as_os_str().is_empty()
            && let Err(err) = std::fs::remove_file(&self.path)
            && err.kind() == ErrorKind::PermissionDenied
        {
            // On Windows, a read-only staged sibling cannot be unlinked until its read-only
            // attribute is cleared.
            set_readonly_best_effort(&self.path, false);
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

enum StageError {
    TempCreatePermissionDenied { staged_path: PathBuf, source: std::io::Error },
    Other(PlatformError),
}

impl StageError {
    fn into_platform_error(self) -> PlatformError {
        match self {
            Self::TempCreatePermissionDenied { staged_path, source } => io_err(&format!("create temp file `{}`", staged_path.display()), &source),
            Self::Other(err) => err,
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
    write_staged_sibling_inner(parent, target, tag, bytes, existing_perms).map_err(StageError::into_platform_error)
}

fn write_staged_sibling_inner(
    parent: &Path,
    target: &Path,
    tag: &str,
    bytes: &[u8],
    existing_perms: Option<Permissions>,
) -> Result<StagedSibling, StageError> {
    let stem = sanitize_sibling_stem(target);
    let safe_tag = sanitize_temp_tag(tag);
    let (mut file, staged_path) = create_unique_sibling_temp(parent, &stem, &safe_tag, existing_perms.is_some())?;
    let staged = StagedSibling::new(staged_path);

    file.write_all(bytes).map_err(|err| StageError::Other(io_err(&format!("write temp file `{}`", staged.path.display()), &err)))?;
    if let Some(perms) = existing_perms {
        preserve_permissions_best_effort(&file, perms)
            .map_err(|err| StageError::Other(io_err(&format!("set permissions on temp file `{}`", staged.path.display()), &err)))?;
    }
    sync_file_best_effort(&file).map_err(|err| StageError::Other(io_err(&format!("sync temp file `{}`", staged.path.display()), &err)))?;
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

/// Outcome of a committed atomic write (`CB-1661`).
///
/// Once the atomic rename succeeds, post-rename directory sync or metadata inspection failures are
/// downgraded into `durability_warning` rather than reporting a completed save as a retryable error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtomicWriteOutcome {
    /// Post-write file fingerprint (falls back to content-only digest if post-rename metadata failed).
    pub fingerprint: FileFingerprint,
    /// Optional non-fatal durability/metadata warning recorded after the rename committed.
    pub durability_warning: Option<String>,
}

pub(crate) fn finalize_after_rename_outcome<M, F>(
    display_target: &Path,
    bytes: &[u8],
    dir_sync_result: Result<(), PlatformError>,
    post_meta_result: Result<M, PlatformError>,
    build_fingerprint: F,
) -> AtomicWriteOutcome
where
    F: FnOnce(&M, &[u8]) -> FileFingerprint,
{
    let mut warnings = Vec::new();
    if let Err(err) = dir_sync_result {
        warnings.push(format!("saved `{}` to disk, but syncing its parent directory failed: {err}", display_target.display()));
    }
    let fingerprint = match post_meta_result {
        Ok(meta) => build_fingerprint(&meta, bytes),
        Err(err) => {
            warnings.push(format!("saved `{}` to disk, but reading post-save file metadata failed: {err}", display_target.display()));
            FileFingerprint::from_bytes_without_metadata(bytes)
        }
    };
    let durability_warning = if warnings.is_empty() { None } else { Some(warnings.join("; ")) };
    AtomicWriteOutcome { fingerprint, durability_warning }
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
    write_atomic_guarded_outcome(path, bytes, guard).map(|outcome| outcome.fingerprint)
}

/// Atomically write `bytes` to `path` while enforcing `guard`, returning both the post-write
/// [`FileFingerprint`] and any post-rename durability warning (`CB-1661`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`], [`PlatformError::ReadOnlyTarget`],
/// [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`] for pre-commit failures.
pub fn write_atomic_guarded_outcome(path: &Path, bytes: &[u8], guard: &AtomicWriteGuard) -> Result<AtomicWriteOutcome, PlatformError> {
    write_atomic_guarded_with_hook_outcome(path, bytes, guard, |_| Ok(()))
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
    let _ = write_atomic_guarded_with_hook_outcome(path, bytes, &AtomicWriteGuard::default(), before_rename)?;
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
    write_atomic_guarded_with_hook_outcome(path, bytes, guard, before_rename).map(|outcome| outcome.fingerprint)
}

/// Atomically write `bytes` to `path` while enforcing `guard` and invoking `before_rename` after
/// `sync_all()` and before `rename`, returning [`AtomicWriteOutcome`] with any post-rename
/// durability warning (`CB-1661`).
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`], [`PlatformError::ReadOnlyTarget`],
/// [`PlatformError::ModifiedExternally`], or [`PlatformError::Io`] for pre-commit failures.
pub fn write_atomic_guarded_with_hook_outcome<F>(
    path: &Path,
    bytes: &[u8],
    guard: &AtomicWriteGuard,
    before_rename: F,
) -> Result<AtomicWriteOutcome, PlatformError>
where
    F: FnOnce(&Path) -> Result<(), std::io::Error>,
{
    let _ = validate_target_path(path)?;
    let (resolved_target, existing_perms, existing_len) = resolve_atomic_target(path, guard.refuse_readonly)?;
    // Fast-fail on length mismatch before staging a sibling temp file; the single authoritative
    // content digest check runs under `_write_lock` immediately before rename.
    if let Some(expected) = guard.expected_fingerprint.as_ref()
        && let Some(actual_len) = existing_len
        && actual_len != expected.len
    {
        return Err(PlatformError::ModifiedExternally { path: resolved_target.display().to_string() });
    }
    let parent = validate_target_path(&resolved_target)?;
    let had_existing = existing_perms.is_some();
    #[cfg(windows)]
    let (stage_perms, restore_readonly_after_rename) = if !guard.refuse_readonly && existing_perms.as_ref().is_some_and(Permissions::readonly) {
        (
            existing_perms.map(|mut perms| {
                perms.set_readonly(false);
                perms
            }),
            true,
        )
    } else {
        (existing_perms, false)
    };
    #[cfg(not(windows))]
    let stage_perms = existing_perms;
    let staged = match write_staged_sibling_inner(parent, &resolved_target, "tmp", bytes, stage_perms) {
        Ok(staged) => staged,
        Err(StageError::TempCreatePermissionDenied { staged_path, source }) => {
            return handle_temp_create_permission_denied(
                &TccFallbackContext {
                    is_macos: cfg!(target_os = "macos"),
                    parent,
                    resolved_target: &resolved_target,
                    staged_path: &staged_path,
                    bytes,
                    had_existing,
                    guard,
                    source: &source,
                },
                write_and_sync_file,
            )
            .map(|fingerprint| AtomicWriteOutcome { fingerprint, durability_warning: None });
        }
        Err(StageError::Other(err)) => return Err(err),
    };
    if had_existing && guard.preserve_os_metadata {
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
        && !expected.matches_path_if_exists(&resolved_target)?
    {
        return Err(PlatformError::ModifiedExternally { path: resolved_target.display().to_string() });
    }
    #[cfg(windows)]
    {
        let cleared_target_readonly = if !guard.refuse_readonly
            && let Ok(meta) = std::fs::metadata(&resolved_target)
            && meta.permissions().readonly()
        {
            let mut writable = meta.permissions();
            writable.set_readonly(false);
            std::fs::set_permissions(&resolved_target, writable)
                .map_err(|err| io_err(&format!("clear read-only attribute on `{}`", resolved_target.display()), &err))?;
            true
        } else {
            false
        };
        if let Err(err) = staged.persist_to(&resolved_target) {
            if cleared_target_readonly {
                set_readonly_best_effort(&resolved_target, true);
            }
            return Err(err);
        }
        if restore_readonly_after_rename || cleared_target_readonly {
            set_readonly_best_effort(&resolved_target, true);
        }
    }
    #[cfg(not(windows))]
    staged.persist_to(&resolved_target)?;

    let dir_sync_result = sync_dir(parent);
    let post_meta_result =
        std::fs::metadata(&resolved_target).map_err(|err| io_err(&format!("inspect saved file `{}`", resolved_target.display()), &err));
    drop(_write_lock);

    // Best-effort rate-limited cleanup of stale orphaned `.{stem}.tmp.{pid}.{seq}` siblings left
    // behind by prior hard crashes (SIGKILL/power loss) for the same target stem (`CB-473`).
    if should_run_auto_sweep(parent) {
        let stem = sanitize_sibling_stem(&resolved_target);
        let _ = sweep_stale_temp_files_inner(parent, Some(&stem), DEFAULT_STALE_TEMP_MAX_AGE, MAX_AUTO_SWEEP_DIR_ENTRIES);
    }
    Ok(finalize_after_rename_outcome(&resolved_target, bytes, dir_sync_result, post_meta_result, FileFingerprint::from_metadata_and_bytes))
}

#[cfg(any(target_os = "macos", test))]
fn safe_cli_path_arg(path: &str) -> std::borrow::Cow<'_, str> {
    if path.starts_with('-') { std::borrow::Cow::Owned(format!("./{path}")) } else { std::borrow::Cow::Borrowed(path) }
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_ls_le_at_d(stdout: &str) -> (Vec<&str>, Vec<&str>) {
    let mut xattrs = Vec::new();
    let mut acls = Vec::new();
    for line in stdout.lines().skip(1) {
        if let Some(after_tab) = line.strip_prefix('\t') {
            let attr = after_tab.rsplit_once('\t').map_or(after_tab, |(name, _size)| name).trim();
            if !attr.is_empty() && !matches!(attr, "com.apple.quarantine" | "com.apple.provenance") {
                xattrs.push(attr);
            }
            continue;
        }
        let trimmed = line.trim();
        let Some((idx_part, rest)) = trimmed.split_once(':') else {
            continue;
        };
        if idx_part.is_empty() || !idx_part.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let entry = rest.trim();
        if !entry.is_empty() {
            acls.push(entry);
        }
    }
    (xattrs, acls)
}

#[cfg(target_os = "macos")]
pub(crate) fn preserve_macos_metadata_best_effort(src: &Path, dst: &Path) {
    let Some(src_raw) = src.to_str() else {
        return;
    };
    let Some(dst_raw) = dst.to_str() else {
        return;
    };
    let ls_bin = "/bin/ls";
    if !Path::new(ls_bin).exists() {
        return;
    }
    let src_str = safe_cli_path_arg(src_raw);
    let Ok(ls_out) = crate::process::ProcessCommand::new(ls_bin)
        .args(["-le@d", "--", src_str.as_ref()])
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .wall_timeout(Duration::from_secs(5))
        .idle_timeout(Duration::from_secs(5))
        .run()
    else {
        return;
    };
    if !ls_out.success {
        return;
    }

    let stdout = String::from_utf8_lossy(&ls_out.stdout);
    let (xattrs, acls) = parse_macos_ls_le_at_d(&stdout);
    if xattrs.is_empty() && acls.is_empty() {
        return;
    }

    let dst_str = safe_cli_path_arg(dst_raw);
    let xattr_bin = "/usr/bin/xattr";
    if !xattrs.is_empty() && Path::new(xattr_bin).exists() {
        for attr in xattrs {
            let Ok(read_out) = crate::process::ProcessCommand::new(xattr_bin)
                .args(["-px", "--", attr, src_str.as_ref()])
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
                .args(["-wx", "--", attr, &hex, dst_str.as_ref()])
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .wall_timeout(Duration::from_secs(5))
                .idle_timeout(Duration::from_secs(5))
                .run();
        }
    }

    let chmod_bin = "/bin/chmod";
    if !acls.is_empty() && Path::new(chmod_bin).exists() {
        for entry in acls {
            let _ = crate::process::ProcessCommand::new(chmod_bin)
                .args(["+a", entry, dst_str.as_ref()])
                .env("LC_ALL", "C")
                .env("LANG", "C")
                .wall_timeout(Duration::from_secs(5))
                .idle_timeout(Duration::from_secs(5))
                .run();
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn preserve_macos_metadata_best_effort(_src: &Path, _dst: &Path) {}

fn resolve_atomic_target(path: &Path, refuse_readonly: bool) -> Result<(PathBuf, Option<Permissions>, Option<u64>), PlatformError> {
    let lmeta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok((path.to_path_buf(), None, None)),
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
        return Ok((path.to_path_buf(), Some(perms), Some(lmeta.len())));
    }
    resolve_symlink_target(path, refuse_readonly)
}

fn resolve_symlink_target(path: &Path, refuse_readonly: bool) -> Result<(PathBuf, Option<Permissions>, Option<u64>), PlatformError> {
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
            Ok((canonical, Some(perms), Some(meta.len())))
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
                        return Ok((current, Some(perms), Some(meta.len())));
                    }
                    Err(not_found) if not_found.kind() == ErrorKind::NotFound => return Ok((current, None, None)),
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

pub(crate) fn sanitize_temp_tag(tag: &str) -> String {
    let safe: String = tag.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_').take(16).collect();
    if safe.is_empty() { String::from("tmp") } else { safe }
}

pub(crate) fn create_unique_sibling_temp_with<F, T>(
    dir_display: &Path,
    stem: &str,
    tag: &str,
    mut try_create: F,
) -> Result<(T, String), PlatformError>
where
    F: FnMut(&str) -> Result<Option<T>, PlatformError>,
{
    let pid = std::process::id();
    for _ in 0..MAX_TEMP_CREATE_ATTEMPTS {
        let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{stem}.{tag}.{pid}.{seq}");
        if let Some(created) = try_create(&tmp_name)? {
            return Ok((created, tmp_name));
        }
    }
    Err(PlatformError::Io {
        context: format!("create temp file in `{}`", dir_display.display()),
        message: String::from("exhausted unique sibling temp-file attempts"),
    })
}

pub(super) fn resolve_parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

fn write_and_sync_file(file: &mut File, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    sync_file_best_effort(file)
}

struct TccFallbackContext<'a> {
    is_macos: bool,
    parent: &'a Path,
    resolved_target: &'a Path,
    staged_path: &'a Path,
    bytes: &'a [u8],
    had_existing: bool,
    guard: &'a AtomicWriteGuard,
    source: &'a std::io::Error,
}

/// Guarded macOS TCC fallback when creating a sibling temporary file returns `PermissionDenied`.
///
/// Strictly when `!had_existing && guard.expected_fingerprint.is_none()`, creates `resolved_target`
/// directly via `OpenOptions::new().write(true).create_new(true)` (removing any partial file on
/// write or sync failure). Whenever an existing file is present (`had_existing` or `AlreadyExists`)
/// or a fingerprint guard was requested, refuses in-place overwrite and returns actionable macOS
/// Folder Privacy guidance.
fn handle_temp_create_permission_denied<W>(ctx: &TccFallbackContext<'_>, write_fn: W) -> Result<FileFingerprint, PlatformError>
where
    W: FnOnce(&mut File, &[u8]) -> std::io::Result<()>,
{
    if !ctx.is_macos {
        return Err(io_err(&format!("create temp file `{}`", ctx.staged_path.display()), ctx.source));
    }
    if ctx.had_existing {
        return Err(PlatformError::Io {
            context: format!("create temp file `{}`", ctx.staged_path.display()),
            message: macos_tcc_existing_file_guidance(ctx.source),
        });
    }
    if ctx.guard.expected_fingerprint.is_some() {
        return Err(PlatformError::Io {
            context: format!("create temp file `{}`", ctx.staged_path.display()),
            message: macos_tcc_guarded_create_guidance(ctx.source),
        });
    }

    let _write_lock = acquire_path_write_lock(ctx.resolved_target)?;
    let mut file = match OpenOptions::new().write(true).create_new(true).open(ctx.resolved_target) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            return Err(PlatformError::Io {
                context: format!("create file `{}`", ctx.resolved_target.display()),
                message: macos_tcc_existing_file_guidance(ctx.source),
            });
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            return Err(PlatformError::Io {
                context: format!("create file `{}`", ctx.resolved_target.display()),
                message: macos_tcc_cannot_create_guidance(&err),
            });
        }
        Err(err) => return Err(io_err(&format!("create file `{}`", ctx.resolved_target.display()), &err)),
    };

    if let Err(failed) = write_fn(&mut file, ctx.bytes) {
        drop(file);
        return match std::fs::remove_file(ctx.resolved_target) {
            Ok(()) => Err(io_err(&format!("write file `{}`", ctx.resolved_target.display()), &failed)),
            Err(rm_err) => Err(PlatformError::Io {
                context: format!("write file `{}`", ctx.resolved_target.display()),
                message: format!("{failed}; removing the incomplete new file also failed ({rm_err})"),
            }),
        };
    }
    drop(file);
    sync_dir(ctx.parent)?;
    let post_meta =
        std::fs::metadata(ctx.resolved_target).map_err(|err| io_err(&format!("inspect saved file `{}`", ctx.resolved_target.display()), &err))?;
    drop(_write_lock);
    Ok(FileFingerprint::from_metadata_and_bytes(&post_meta, ctx.bytes))
}

fn create_unique_sibling_temp(parent: &Path, stem: &str, tag: &str, restrict_mode: bool) -> Result<(File, PathBuf), StageError> {
    let pid = std::process::id();
    for _ in 0..MAX_TEMP_CREATE_ATTEMPTS {
        let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{stem}.{tag}.{pid}.{seq}");
        let tmp_path = parent.join(&tmp_name);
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
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                return Err(StageError::TempCreatePermissionDenied { staged_path: tmp_path, source: err });
            }
            Err(err) => return Err(StageError::Other(io_err(&format!("create temp file `{}`", tmp_path.display()), &err))),
        }
    }
    Err(StageError::Other(PlatformError::Io {
        context: format!("create temp file in `{}`", parent.display()),
        message: String::from("exhausted unique sibling temp-file attempts"),
    }))
}

#[cfg(test)]
mod tests {
    use super::{AtomicWriteGuard, parse_macos_ls_le_at_d, safe_cli_path_arg};

    #[test]
    fn safe_cli_path_arg_guards_leading_dash_paths() {
        assert_eq!(safe_cli_path_arg("-data.curvebook"), "./-data.curvebook");
        assert_eq!(safe_cli_path_arg("data.curvebook"), "data.curvebook");
        assert_eq!(safe_cli_path_arg("/tmp/-data.curvebook"), "/tmp/-data.curvebook");
    }

    #[test]
    fn atomic_write_guard_defaults_preserve_os_metadata_off_with_builder() {
        let default_guard = AtomicWriteGuard::default();
        assert!(!default_guard.preserve_os_metadata);
        assert!(default_guard.refuse_readonly);
        assert!(default_guard.expected_fingerprint.is_none());

        let opted_in = default_guard.with_preserve_os_metadata(true);
        assert!(opted_in.preserve_os_metadata);
    }

    #[test]
    fn parse_macos_ls_le_at_d_extracts_xattrs_and_acls_and_skips_quarantine() {
        let plain = "-rw-r--r--  1 user  staff  1234 Jan  1 12:00 /path/to/file\n";
        assert_eq!(parse_macos_ls_le_at_d(plain), (Vec::<&str>::new(), Vec::<&str>::new()));

        let combined = concat!(
            "-rw-r--r--@ 1 user  staff  1234 Jan  1 12:00 /path/to/file\n",
            "\tcom.apple.FinderInfo\t  32 \n",
            "\tcom.apple.metadata:_kMDItemUserTags\t  42 \n",
            "\tcom.apple.quarantine\t  57 \n",
            "\tcom.apple.provenance\t  11 \n",
            " 0: group:everyone deny delete\n",
            " 1: user:alice allow read,write\n",
        );
        let (xattrs, acls) = parse_macos_ls_le_at_d(combined);
        assert_eq!(xattrs, vec!["com.apple.FinderInfo", "com.apple.metadata:_kMDItemUserTags"]);
        assert_eq!(acls, vec!["group:everyone deny delete", "user:alice allow read,write"]);
    }

    #[test]
    fn write_atomic_guarded_refuse_readonly_false_replaces_and_cleans_up_staged_on_hook_error() {
        let dir = std::env::temp_dir().join(format!(
            "cb-atomic-readonly-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let target = dir.join("readonly.dat");
        std::fs::write(&target, b"original").expect("write original");
        let mut perms = std::fs::metadata(&target).expect("metadata").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&target, perms).expect("set readonly");

        let force_guard = AtomicWriteGuard::default().with_refuse_readonly(false);

        // Failing pre-rename hook must clean up the staged sibling (even if read-only) and preserve original.
        let hook_err =
            super::write_atomic_guarded_with_hook(&target, b"aborted", &force_guard, |_| Err(std::io::Error::other("simulated pre-rename failure")));
        assert!(hook_err.is_err());
        let entries_after_abort: Vec<_> = std::fs::read_dir(&dir).expect("read_dir").flatten().map(|e| e.file_name()).collect();
        assert_eq!(entries_after_abort.len(), 1, "staged temp file must not leak: {entries_after_abort:?}");
        assert_eq!(std::fs::read(&target).expect("read original"), b"original");

        // Succeeding write replaces target cleanly and leaves zero temp siblings.
        let _fp = super::write_atomic_guarded(&target, b"updated", &force_guard).expect("overwrite readonly target");
        assert_eq!(std::fs::read(&target).expect("read updated"), b"updated");
        assert!(std::fs::metadata(&target).expect("post meta").permissions().readonly(), "readonly permission should be preserved");
        let entries_after_ok: Vec<_> = std::fs::read_dir(&dir).expect("read_dir").flatten().map(|e| e.file_name()).collect();
        assert_eq!(entries_after_ok.len(), 1);

        super::set_readonly_best_effort(&target, false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn macos_tcc_fallback_creates_new_file_and_cleans_up_on_write_failure() {
        let dir = std::env::temp_dir().join(format!(
            "cb-tcc-create-new-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let target = dir.join("fresh.curvebook");
        let staged_path = dir.join(".fresh.curvebook.tmp.1.1");
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let guard = AtomicWriteGuard::default();

        // Non-macOS never invokes direct create_new fallback.
        let non_mac_err = super::handle_temp_create_permission_denied(
            &super::TccFallbackContext {
                is_macos: false,
                parent: &dir,
                resolved_target: &target,
                staged_path: &staged_path,
                bytes: b"hello",
                had_existing: false,
                guard: &guard,
                source: &denied,
            },
            super::write_and_sync_file,
        )
        .unwrap_err();
        assert!(matches!(non_mac_err, crate::PlatformError::Io { .. }));
        assert!(!target.exists(), "non-macOS must not create target directly");

        // Write/sync failure on macOS TCC direct create_new removes the partial file.
        let write_fail_err = super::handle_temp_create_permission_denied(
            &super::TccFallbackContext {
                is_macos: true,
                parent: &dir,
                resolved_target: &target,
                staged_path: &staged_path,
                bytes: b"partial-bytes",
                had_existing: false,
                guard: &guard,
                source: &denied,
            },
            |file, bytes| {
                use std::io::Write as _;
                file.write_all(bytes.get(..4).unwrap_or(bytes))?;
                Err(std::io::Error::new(std::io::ErrorKind::StorageFull, "simulated disk full"))
            },
        )
        .unwrap_err();
        assert!(matches!(write_fail_err, crate::PlatformError::Io { .. }));
        assert!(!target.exists(), "partial direct-created file must be removed on write/sync failure");

        // Successful macOS TCC direct create_new writes file and returns matching FileFingerprint.
        let fp = super::handle_temp_create_permission_denied(
            &super::TccFallbackContext {
                is_macos: true,
                parent: &dir,
                resolved_target: &target,
                staged_path: &staged_path,
                bytes: b"fresh-payload",
                had_existing: false,
                guard: &guard,
                source: &denied,
            },
            super::write_and_sync_file,
        )
        .expect("direct create_new succeeds when target absent and no fingerprint guard");
        assert_eq!(std::fs::read(&target).expect("read fresh"), b"fresh-payload");
        assert_eq!(fp.len, 13);
        assert_eq!(fp.sha256, crate::sha256::sha256_bytes(b"fresh-payload"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn macos_tcc_fallback_rejects_existing_file_and_fingerprint_guarded_writes() {
        let dir = std::env::temp_dir().join(format!(
            "cb-tcc-reject-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let existing = dir.join("existing.curvebook");
        std::fs::write(&existing, b"original-data").expect("write existing");
        let fp = crate::fs::FileFingerprint::capture(&existing).expect("capture").expect("some fp");
        let staged_path = dir.join(".existing.curvebook.tmp.1.1");
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);

        // 1. had_existing == true: refuses in-place overwrite and returns macOS Folder Privacy guidance.
        let default_guard = AtomicWriteGuard::default();
        let err_existing = super::handle_temp_create_permission_denied(
            &super::TccFallbackContext {
                is_macos: true,
                parent: &dir,
                resolved_target: &existing,
                staged_path: &staged_path,
                bytes: b"overwrite-attempt",
                had_existing: true,
                guard: &default_guard,
                source: &denied,
            },
            super::write_and_sync_file,
        )
        .unwrap_err();
        assert!(
            matches!(
                err_existing,
                crate::PlatformError::Io { ref message, .. }
                    if message.contains("System Settings > Privacy & Security > Files and Folders")
                        && message.contains("existing file was left unchanged")
            ),
            "expected actionable macOS Folder Privacy guidance, got {err_existing:?}"
        );
        assert_eq!(std::fs::read(&existing).expect("read existing"), b"original-data");

        // 2. Concurrent race: !had_existing but target exists at create_new time (AlreadyExists).
        let err_race = super::handle_temp_create_permission_denied(
            &super::TccFallbackContext {
                is_macos: true,
                parent: &dir,
                resolved_target: &existing,
                staged_path: &staged_path,
                bytes: b"race-overwrite",
                had_existing: false,
                guard: &default_guard,
                source: &denied,
            },
            super::write_and_sync_file,
        )
        .unwrap_err();
        assert!(
            matches!(
                err_race,
                crate::PlatformError::Io { ref message, .. }
                    if message.contains("System Settings > Privacy & Security > Files and Folders")
                        && message.contains("existing file was left unchanged")
            ),
            "expected actionable macOS Folder Privacy guidance on AlreadyExists race, got {err_race:?}"
        );
        assert_eq!(std::fs::read(&existing).expect("read existing after race"), b"original-data");

        // 3. !had_existing but expected_fingerprint is Some: must refuse direct create_new.
        let absent = dir.join("guarded-new.curvebook");
        let guarded = AtomicWriteGuard::default().with_expected_fingerprint(Some(fp));
        let err_guarded = super::handle_temp_create_permission_denied(
            &super::TccFallbackContext {
                is_macos: true,
                parent: &dir,
                resolved_target: &absent,
                staged_path: &staged_path,
                bytes: b"should-not-write",
                had_existing: false,
                guard: &guarded,
                source: &denied,
            },
            super::write_and_sync_file,
        )
        .unwrap_err();
        assert!(
            matches!(
                err_guarded,
                crate::PlatformError::Io { ref message, .. }
                    if message.contains("System Settings > Privacy & Security > Files and Folders")
            ),
            "expected actionable macOS Folder Privacy guidance for guarded write, got {err_guarded:?}"
        );
        assert!(!absent.exists(), "fingerprint-guarded write must never fall back to direct create_new");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finalize_after_rename_downgrades_post_rename_sync_and_meta_errors_to_warnings() {
        use std::path::Path;

        use crate::{FileFingerprint, PlatformError};

        // CB-1661: once the rename has committed, post-rename dir sync and metadata failures must
        // succeed with a durability warning and a usable content fingerprint rather than failing.
        let target = Path::new("saved.curvebook");
        let bytes = b"committed-payload";
        let sync_err = Err(PlatformError::Io { context: String::from("sync"), message: String::from("EIO") });
        let meta_err: Result<(), PlatformError> = Err(PlatformError::Io { context: String::from("stat"), message: String::from("ENOENT") });

        let outcome = super::finalize_after_rename_outcome(target, bytes, sync_err, meta_err, |_, b| FileFingerprint::from_bytes_without_metadata(b));
        assert_eq!(outcome.fingerprint, FileFingerprint::from_bytes_without_metadata(bytes));
        let warn = outcome.durability_warning.expect("durability warning must be populated");
        assert!(warn.contains("syncing its parent directory failed"), "expected sync warning, got {warn}");
        assert!(warn.contains("reading post-save file metadata failed"), "expected metadata warning, got {warn}");
        assert!(outcome.fingerprint.matches_on_disk(&FileFingerprint::from_bytes_without_metadata(bytes)));
    }
}

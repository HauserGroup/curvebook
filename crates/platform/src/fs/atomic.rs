use std::fs::{File, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
#[cfg(target_os = "macos")]
use std::time::Duration;

use crate::PlatformError;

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
    let safe_tag = sanitize_temp_tag(tag);
    let (mut file, staged_path) = create_unique_sibling_temp(parent, &stem, &safe_tag, existing_perms.is_some())?;
    let staged = StagedSibling::new(staged_path);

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

    // Best-effort rate-limited cleanup of stale orphaned `.{stem}.tmp.{pid}.{seq}` siblings left
    // behind by prior hard crashes (SIGKILL/power loss) for the same target stem (`CB-473`).
    if should_run_auto_sweep(parent) {
        let stem = sanitize_sibling_stem(&resolved_target);
        let _ = sweep_stale_temp_files_inner(parent, Some(&stem), DEFAULT_STALE_TEMP_MAX_AGE, MAX_AUTO_SWEEP_DIR_ENTRIES);
    }
    Ok(FileFingerprint::from_metadata_and_bytes(&post_meta, bytes))
}

#[cfg(any(target_os = "macos", test))]
fn safe_cli_path_arg(path: &str) -> std::borrow::Cow<'_, str> {
    if path.starts_with('-') { std::borrow::Cow::Owned(format!("./{path}")) } else { std::borrow::Cow::Borrowed(path) }
}

#[cfg(target_os = "macos")]
fn preserve_macos_metadata_best_effort(src: &Path, dst: &Path) {
    let Some(src_raw) = src.to_str() else {
        return;
    };
    let Some(dst_raw) = dst.to_str() else {
        return;
    };
    let src_str = safe_cli_path_arg(src_raw);
    let dst_str = safe_cli_path_arg(dst_raw);
    let xattr_bin = "/usr/bin/xattr";
    if Path::new(xattr_bin).exists()
        && let Ok(list_out) = crate::process::ProcessCommand::new(xattr_bin)
            .args(["--", src_str.as_ref()])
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

    // Best-effort ACL preservation via `ls -led` + `chmod +a`.
    let ls_bin = "/bin/ls";
    let chmod_bin = "/bin/chmod";
    if Path::new(ls_bin).exists()
        && Path::new(chmod_bin).exists()
        && let Ok(ls_out) = crate::process::ProcessCommand::new(ls_bin)
            .args(["-led", "--", src_str.as_ref()])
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
                .args(["+a", &chmod_entry, dst_str.as_ref()])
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

fn create_unique_sibling_temp(parent: &Path, stem: &str, tag: &str, restrict_mode: bool) -> Result<(File, PathBuf), PlatformError> {
    let (file, tmp_name) = create_unique_sibling_temp_with(parent, stem, tag, |tmp_name| {
        let tmp_path = parent.join(tmp_name);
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
            Ok(file) => Ok(Some(file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(None),
            Err(err) => Err(io_err(&format!("create temp file `{}`", tmp_path.display()), &err)),
        }
    })?;
    Ok((file, parent.join(tmp_name)))
}

#[cfg(test)]
mod tests {
    use super::safe_cli_path_arg;

    #[test]
    fn safe_cli_path_arg_guards_leading_dash_paths() {
        assert_eq!(safe_cli_path_arg("-data.curvebook"), "./-data.curvebook");
        assert_eq!(safe_cli_path_arg("data.curvebook"), "data.curvebook");
        assert_eq!(safe_cli_path_arg("/tmp/-data.curvebook"), "/tmp/-data.curvebook");
    }
}

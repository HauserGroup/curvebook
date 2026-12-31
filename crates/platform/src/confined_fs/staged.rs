use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

#[cfg(unix)]
use cap_std::fs::MetadataExt as CapMetadataExt;
use cap_std::fs::{Metadata as CapMetadata, Permissions as CapPermissions};

use crate::PlatformError;
use crate::fs::{FileFingerprint, FileIdentity, keep_permissions_result};
use crate::sha256::sha256_bytes;

use super::ConfinedDir;

/// Guard owning a freshly written, `sync_all`-ed sibling staging file anchored to a [`ConfinedDir`].
///
/// Dropping a [`StagedConfinedSibling`] removes the staged file via the retained directory handle
/// unless committed with [`Self::persist_to`] or handed off via [`Self::into_file_name`].
#[derive(Debug)]
pub struct StagedConfinedSibling {
    parent: ConfinedDir,
    file_name: String,
    armed: bool,
}

impl StagedConfinedSibling {
    pub(super) const fn new(parent: ConfinedDir, file_name: String) -> Self {
        Self { parent, file_name, armed: true }
    }

    /// Borrow the staged file's single-component name within its parent [`ConfinedDir`].
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// Display path of the staged file (for diagnostics and pre-rename test hooks).
    #[must_use]
    pub fn display_path(&self) -> PathBuf {
        self.parent.display_root().join(&self.file_name)
    }

    /// Disarm automatic cleanup and hand off ownership of the staged file name to the caller.
    #[must_use]
    pub fn into_file_name(mut self) -> String {
        self.armed = false;
        std::mem::take(&mut self.file_name)
    }

    /// Atomically rename the staged sibling onto `target_name` within the retained parent directory
    /// handle, disarming cleanup on success.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] or [`PlatformError::PathEscape`] if renaming fails.
    pub fn persist_to(mut self, target_name: &OsStr) -> Result<(), PlatformError> {
        let target_path = Path::new(target_name);
        self.parent.rename_entry(Path::new(&self.file_name), target_path)?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for StagedConfinedSibling {
    fn drop(&mut self) {
        if self.armed && !self.file_name.is_empty() {
            let _ = self.parent.remove_entry_resilient(Path::new(&self.file_name));
        }
    }
}

pub(crate) fn is_escape_io_error(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::CrossesDevices {
        return true;
    }
    if err.kind() == ErrorKind::PermissionDenied && err.to_string().contains("outside of the filesystem") {
        return true;
    }
    false
}

pub(super) fn is_cur_dir_only(path: &Path) -> bool {
    path.as_os_str().is_empty() || path == Path::new(".")
}

pub(crate) fn validate_relative_subpath(rel: &Path, display_root: &Path, allow_empty_cur_dir: bool) -> Result<PathBuf, PlatformError> {
    let mut normalized = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                if seg.to_string_lossy().contains(':') {
                    return Err(PlatformError::InvalidPath {
                        reason: format!("path `{}` must not contain `:` (NTFS alternate data streams are not permitted)", rel.display()),
                    });
                }
                normalized.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(PlatformError::PathEscape { path: rel.display().to_string(), workdir: display_root.display().to_string() });
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        if allow_empty_cur_dir {
            return Ok(PathBuf::from("."));
        }
        return Err(PlatformError::InvalidPath { reason: String::from("relative path must not be empty") });
    }
    Ok(normalized)
}

pub(super) fn validate_cap_regular_file_meta(display_path: &Path, meta: &CapMetadata, max_bytes: usize) -> Result<(), PlatformError> {
    if !meta.file_type().is_file() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a regular file", display_path.display()) });
    }
    let max_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if meta.len() > max_u64 {
        return Err(PlatformError::FileTooLarge { path: display_path.display().to_string(), actual_bytes: Some(meta.len()), limit_bytes: max_bytes });
    }
    Ok(())
}

pub(super) fn cap_system_time_to_std(ts: cap_std::time::SystemTime) -> Option<SystemTime> {
    let epoch = cap_std::time::SystemTime::from_std(SystemTime::UNIX_EPOCH);
    if let Ok(dur) = ts.duration_since(epoch) {
        SystemTime::UNIX_EPOCH.checked_add(dur)
    } else if let Ok(dur) = epoch.duration_since(ts) {
        SystemTime::UNIX_EPOCH.checked_sub(dur)
    } else {
        None
    }
}

#[cfg(unix)]
pub(super) fn cap_file_identity_from_meta(meta: &CapMetadata) -> Option<FileIdentity> {
    Some(FileIdentity { dev: meta.dev(), ino: meta.ino() })
}

#[cfg(not(unix))]
pub(super) const fn cap_file_identity_from_meta(_meta: &CapMetadata) -> Option<FileIdentity> {
    None
}

pub(super) fn preserve_confined_permissions_best_effort(file: &cap_std::fs::File, perms: CapPermissions) -> std::io::Result<()> {
    let target_is_readonly = perms.readonly();
    #[cfg(unix)]
    {
        use cap_std::fs::PermissionsExt as _;
        if file.metadata().is_ok_and(|meta| (meta.permissions().mode() & 0o7777) == (perms.mode() & 0o7777)) {
            return Ok(());
        }
    }
    keep_permissions_result(cfg!(windows), target_is_readonly, file.set_permissions(perms))
}

pub(super) fn fingerprint_from_cap_meta_and_bytes(meta: &CapMetadata, bytes: &[u8]) -> FileFingerprint {
    FileFingerprint {
        len: u64::try_from(bytes.len()).unwrap_or(meta.len()),
        modified: meta.modified().ok().and_then(cap_system_time_to_std),
        identity: cap_file_identity_from_meta(meta),
        sha256: sha256_bytes(bytes),
    }
}

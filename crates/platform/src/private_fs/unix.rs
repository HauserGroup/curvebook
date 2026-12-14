//! Unix private secret directory/file verification, UID/UPG checks, and bounded reads.

#[cfg(unix)]
use std::ffi::OsString;
#[cfg(unix)]
use std::fs::OpenOptions;
#[cfg(unix)]
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::OnceLock;

#[cfg(unix)]
use super::{cache_ok_only, io_err, map_secret_file_open_error};
#[cfg(unix)]
use crate::PlatformError;
#[cfg(unix)]
use crate::process::ProcessCommand;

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

/// Return the current Unix effective/real UID (cached once resolved).
///
/// # Errors
/// Returns [`PlatformError::Io`] if neither `/proc/self` nor `id -u` yields a valid UID.
#[cfg(unix)]
pub fn current_unix_uid() -> Result<u32, PlatformError> {
    static CACHED_UID: OnceLock<u32> = OnceLock::new();
    cache_ok_only(&CACHED_UID, resolve_current_unix_uid)
}

#[cfg(unix)]
pub(super) fn verify_unix_dir_checked(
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

/// Verify that `path` is a non-symlink Unix directory owned by `expected_uid` with none of
/// `forbidden_mode_bits` set.
///
/// When `must_exist` is `false`, a missing directory (`NotFound`) returns `Ok(())`.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if `path` fails inspection,
/// ownership, symlink, or mode checks.
#[cfg(unix)]
pub fn verify_unix_dir(path: &Path, expected_uid: u32, label: &str, must_exist: bool, forbidden_mode_bits: u32) -> Result<(), PlatformError> {
    verify_unix_dir_checked(path, expected_uid, label, must_exist, forbidden_mode_bits).map_err(|(_, err)| err)
}

/// Ensure that `dir` exists as a strict `0o700` non-symlink Unix directory owned by `uid`.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if creation or verification fails.
#[cfg(unix)]
pub fn ensure_unix_strict_private_dir(dir: &Path, uid: u32, label: &str) -> Result<(), PlatformError> {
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
pub(super) fn is_single_user_private_group_in_tables(uid: u32, gid: u32, passwd: &str, group: &str) -> bool {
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

/// Test hook: the exact single-user-private-group predicate `ensure_private_secret_dir` uses to allow a
/// group-writable ancestor, so integration tests branch on it rather than on the target OS (`CB-1124`).
#[cfg(unix)]
#[doc(hidden)]
#[must_use]
pub fn allows_group_writable_ancestor(uid: u32, gid: u32) -> bool {
    is_unix_single_user_private_group(uid, gid)
}

#[cfg(unix)]
pub(super) fn is_unix_single_user_private_group(uid: u32, gid: u32) -> bool {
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

/// Resolve a per-user private fallback root directory on Unix (`$XDG_RUNTIME_DIR/curvebook` or
/// `$TMPDIR/curvebook-uid-<uid>`), verifying ownership and `0o700` permissions.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] or [`PlatformError::Io`] if the UID cannot be resolved
/// or an existing candidate directory fails safety checks.
#[cfg(unix)]
pub fn resolve_unix_private_fallback_root(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, PlatformError> {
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
pub(super) fn ensure_private_secret_dir_unix(parent: &Path) -> Result<(), PlatformError> {
    ensure_private_secret_dir_unix_with_hook(parent, &mut |_| {})
}

#[cfg(unix)]
pub(super) fn ensure_private_secret_dir_unix_with_hook(parent: &Path, before_create: &mut dyn FnMut(&Path)) -> Result<(), PlatformError> {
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

#[cfg(unix)]
pub(super) fn read_private_secret_file_unix(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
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

    let buf = crate::fs::read_bounded_to_end(file, path, Some(fmeta.len()), max_bytes, "control token file")?;
    Ok(Some(buf))
}

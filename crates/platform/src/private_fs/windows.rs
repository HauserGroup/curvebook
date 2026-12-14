//! Windows private secret directory/file verification, SID/SDDL/`icacls` handling, and bounded reads.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use super::sddl::{parse_whoami_user_sid_csv, validate_windows_private_sddl};
use super::{WindowsPrivateObjectKind, cache_ok_only, io_err, is_unsafe_symlink_or_reparse, map_secret_file_open_error};
use crate::PlatformError;
use crate::process::{ProcessCommand, windows_system32_program};

fn path_to_utf8<'a>(path: &'a Path, label: &str) -> Result<&'a str, PlatformError> {
    path.to_str().ok_or_else(|| PlatformError::InvalidPath { reason: format!("{label} path `{}` is not valid UTF-8", path.display()) })
}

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
    parse_whoami_user_sid_csv(&stdout).map_err(|message| PlatformError::Io { context: String::from("resolve current Windows user SID"), message })
}

pub(crate) fn current_windows_user_sid() -> Result<String, PlatformError> {
    static CACHED_SID: OnceLock<String> = OnceLock::new();
    cache_ok_only(&CACHED_SID, resolve_current_windows_user_sid)
}

/// Read the owner, group, and DACL of `path` as an SDDL string through the Win32 security API
/// (`GetNamedSecurityInfoW` + `ConvertSecurityDescriptorToStringSecurityDescriptorW`).
///
/// This runs in-process: shipped code never starts a script host (PowerShell `Get-Acl`) to inspect
/// ACLs, because antivirus behaviour rules flag hidden script-host launches.
pub(super) fn query_windows_sddl(path: &Path, label: &str) -> Result<String, PlatformError> {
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

pub(crate) fn verify_windows_sddl(path: &Path, sid: &str, kind: WindowsPrivateObjectKind, label: &str) -> Result<(), PlatformError> {
    let sddl = query_windows_sddl(path, label)?;
    validate_windows_private_sddl(&sddl, sid, kind)
        .map_err(|reason| PlatformError::InvalidPath { reason: format!("refusing unsafe {label} `{}`: {reason}", path.display()) })
}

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

pub(super) fn apply_windows_private_file_acl(path: &Path, sid: &str) -> Result<(), PlatformError> {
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

pub(super) fn verify_windows_dir_checked(dir: &Path, label: &str, must_exist: bool) -> Result<(), (bool, PlatformError)> {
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

pub(super) fn ensure_private_secret_dir_windows(dir: &Path) -> Result<(), PlatformError> {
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

pub(super) fn read_private_secret_file_windows(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, PlatformError> {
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

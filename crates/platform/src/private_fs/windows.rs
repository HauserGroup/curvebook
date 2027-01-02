//! Windows private secret directory/file verification, in-process Win32 SID/ACL/SDDL handling,
//! and bounded reads.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::sddl::{build_windows_private_dacl_sddl, is_valid_user_sid, validate_windows_private_sddl};
use super::{WindowsPrivateObjectKind, cache_ok_only, io_err, is_unsafe_symlink_or_reparse, map_secret_file_open_error};
use crate::PlatformError;

/// Resolve the current process user's Windows SID in-process via Win32 token APIs
/// (`OpenProcessToken` + `GetTokenInformation(TokenUser)` + `ConvertSidToStringSidW`).
fn resolve_current_windows_user_sid() -> Result<String, PlatformError> {
    use winsafe::{ConvertSidToStringSid, HPROCESS, TokenInfo, co};

    let context = || String::from("resolve current Windows user SID");
    let token = HPROCESS::GetCurrentProcess()
        .OpenProcessToken(co::TOKEN::QUERY)
        .map_err(|err| PlatformError::Io { context: context(), message: format!("OpenProcessToken failed: {err}") })?;
    let token_info = token
        .GetTokenInformation(co::TOKEN_INFORMATION_CLASS::User)
        .map_err(|err| PlatformError::Io { context: context(), message: format!("GetTokenInformation(TokenUser) failed: {err}") })?;
    let TokenInfo::User(token_user) = token_info else {
        return Err(PlatformError::Io {
            context: context(),
            message: String::from("GetTokenInformation(TokenUser) returned unexpected token information variant"),
        });
    };
    let Some(sid_ref) = token_user.User.Sid() else {
        return Err(PlatformError::Io { context: context(), message: String::from("process token user SID pointer was null") });
    };
    let sid = ConvertSidToStringSid(sid_ref)
        .map_err(|err| PlatformError::Io { context: context(), message: format!("ConvertSidToStringSid failed: {err}") })?;
    let sid = sid.trim().to_ascii_uppercase();
    if !is_valid_user_sid(&sid) {
        return Err(PlatformError::Io { context: context(), message: format!("invalid Windows SID `{sid}` from process token") });
    }
    Ok(sid)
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

/// Apply a protected private DACL granting full control exclusively to `sid` in-process via Win32
/// security APIs (`ConvertStringSecurityDescriptorToSecurityDescriptorW` + `GetSecurityDescriptorDacl`
/// + `SetNamedSecurityInfoW`).
pub(crate) fn apply_windows_private_acl(path: &Path, sid: &str, is_dir: bool) -> Result<(), PlatformError> {
    use windows_permissions::constants::{SeObjectType, SecurityInformation};
    use windows_permissions::wrappers::{ConvertStringSecurityDescriptorToSecurityDescriptor, GetSecurityDescriptorDacl, SetNamedSecurityInfo};

    let label = if is_dir { "control token directory" } else { "control token file" };
    let context = || format!("set private ACL on {label} `{}`", path.display());
    let sddl = build_windows_private_dacl_sddl(sid, is_dir).map_err(|err| PlatformError::InvalidPath { reason: format!("{}: {err}", context()) })?;
    let sd = ConvertStringSecurityDescriptorToSecurityDescriptor(sddl.as_str()).map_err(|err| io_err(&context(), &err))?;
    let dacl = GetSecurityDescriptorDacl(&sd).map_err(|err| io_err(&context(), &err))?.ok_or_else(|| PlatformError::Io {
        context: context(),
        message: String::from("converted private SDDL security descriptor did not contain a DACL"),
    })?;
    SetNamedSecurityInfo(
        path.as_os_str(),
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
        None,
        None,
        Some(dacl),
        None,
    )
    .map_err(|err| io_err(&context(), &err))?;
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
                if let Err(err) = apply_windows_private_acl(&missing, &sid, true)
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

    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let file = match opts.open(path) {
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

    let buf = crate::fs::read_bounded_to_end(file, path, Some(fmeta.len()), max_bytes, "control token file")?;
    Ok(Some(buf))
}

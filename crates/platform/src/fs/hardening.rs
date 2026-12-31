//! Cross-platform atomic-save hardening helpers shared by [`super::atomic`] and
//! [`crate::confined_fs`]: SMB/NAS & FUSE/portal permission tolerance, macOS `F_FULLFSYNC`
//! fallback to plain `fsync`, Windows AV/indexing sharing-violation rename retries, and macOS
//! Folder Privacy (TCC) error guidance.

use std::fs::{File, Permissions};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Duration;

/// Bounded retry delays (in milliseconds) for transient Windows AV/indexer sharing-violation
/// rename errors (`ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`, transient `PermissionDenied`).
pub(crate) const WINDOWS_SHARING_RETRY_DELAYS_MS: &[u64] = &[15, 30, 60];

/// Returns `true` when `err` indicates that the filesystem does not support POSIX mode changes
/// (`ErrorKind::Unsupported`, `ENOTSUP`, `EOPNOTSUPP`, or `ENOTTY` as returned by GVFS/kio-fuse
/// and SMB/WebDAV mounts).
pub(crate) fn is_chmod_not_supported(err: &io::Error) -> bool {
    const CODES: &[i32] = if cfg!(any(target_os = "linux", target_os = "android")) {
        // Linux/Android: EOPNOTSUPP == ENOTSUP == 95, ENOTTY == 25.
        &[95, 25]
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        // Apple: ENOTSUP == 45, EOPNOTSUPP == 102, ENOTTY == 25.
        &[45, 102, 25]
    } else if cfg!(target_os = "openbsd") {
        // OpenBSD: EOPNOTSUPP == 45, ENOTSUP == 91, ENOTTY == 25.
        &[45, 91, 25]
    } else if cfg!(target_os = "netbsd") {
        // NetBSD: EOPNOTSUPP == 45, ENOTSUP == 86, ENOTTY == 25.
        &[45, 86, 25]
    } else if cfg!(any(target_os = "freebsd", target_os = "dragonfly")) {
        // FreeBSD/DragonFly: EOPNOTSUPP == ENOTSUP == 45, ENOTTY == 25.
        &[45, 25]
    } else {
        &[]
    };
    is_chmod_not_supported_for(err, CODES)
}

pub(crate) fn is_chmod_not_supported_for(err: &io::Error, codes: &[i32]) -> bool {
    err.kind() == ErrorKind::Unsupported || err.raw_os_error().is_some_and(|code| codes.contains(&code))
}

/// Filter the result of `set_permissions` on a fresh staging file:
/// - Always tolerate `ENOTSUP` / `EOPNOTSUPP` / `ENOTTY` / `ErrorKind::Unsupported` (SMB/NAS,
///   GVFS, KDE kio-fuse / Flatpak document portals).
/// - On Windows, tolerate `PermissionDenied` on a fresh temp file ONLY when the target was
///   verified not read-only (`!target_is_readonly`), as some SMB/NAS servers reject
///   `SetFileInformationByHandle` on newly created files even when the share is writable.
/// - Propagate all other errors unchanged.
pub(crate) fn keep_permissions_result(windows: bool, target_is_readonly: bool, result: io::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(err) if is_chmod_not_supported(&err) => Ok(()),
        Err(err) if windows && !target_is_readonly && err.kind() == ErrorKind::PermissionDenied => Ok(()),
        Err(err) => Err(err),
    }
}

/// Preserve `permissions` onto a freshly created staging `file` best-effort:
/// - On Unix, skip no-op `chmod` when the file's permission bits (`0o7777`) already match (macOS
///   SMB shares can reject even a no-op `fchmod` when ACL changes are barred).
/// - Tolerate unsupported-mode errors (`ENOTSUP` / `EOPNOTSUPP` / `ENOTTY`) and non-readonly
///   Windows SMB `PermissionDenied` via [`keep_permissions_result`].
pub(crate) fn preserve_permissions_best_effort(file: &File, permissions: Permissions) -> io::Result<()> {
    let target_is_readonly = permissions.readonly();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if file.metadata().is_ok_and(|meta| (meta.permissions().mode() & 0o7777) == (permissions.mode() & 0o7777)) {
            return Ok(());
        }
    }
    keep_permissions_result(cfg!(windows), target_is_readonly, file.set_permissions(permissions))
}

/// Returns `true` when `err` on macOS indicates the underlying filesystem refused `F_FULLFSYNC`
/// (`ENOTSUP` = 45, `EINVAL` = 22, or `ENOTTY` = 25), e.g. SMB shares or virtual filesystems.
pub(crate) fn is_macos_full_flush_unsupported(macos: bool, err: &io::Error) -> bool {
    const EINVAL: i32 = 22;
    const ENOTTY: i32 = 25;
    const ENOTSUP: i32 = 45;
    macos && matches!(err.raw_os_error(), Some(ENOTSUP | EINVAL | ENOTTY))
}

/// Run `fallback_fsync` when `full` failed on macOS strictly because `F_FULLFSYNC` is unsupported.
pub(crate) fn sync_file_with_fallback(macos: bool, full: io::Result<()>, fallback_fsync: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    match full {
        Err(err) if is_macos_full_flush_unsupported(macos, &err) => fallback_fsync(),
        other => other,
    }
}

/// Synchronize `file` to stable storage (`file.sync_all()`). On macOS, where `sync_all()` invokes
/// `F_FULLFSYNC` and SMB/virtual filesystems can reject it with `ENOTSUP`/`EINVAL`/`ENOTTY`, fall
/// back to a plain `fsync(2)` via `rustix::fs::fsync`.
pub(crate) fn sync_file_best_effort(file: &File) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let fallback = || rustix::fs::fsync(file).map_err(io::Error::from);
    #[cfg(not(target_os = "macos"))]
    let fallback = || Ok(());
    sync_file_with_fallback(cfg!(target_os = "macos"), file.sync_all(), fallback)
}

/// Returns `true` when `err` is Windows `ERROR_SHARING_VIOLATION` (32) or `ERROR_LOCK_VIOLATION`
/// (33).
pub(crate) fn is_windows_sharing_violation(windows: bool, err: &io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    windows && matches!(err.raw_os_error(), Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION))
}

/// Returns `true` when a Windows rename error is plausibly a transient AV/indexer lock:
/// `ERROR_SHARING_VIOLATION` (32), `ERROR_LOCK_VIOLATION` (33), or transient `PermissionDenied`
/// (excluding `cap-std` confinement escape messages).
pub(crate) fn is_transient_windows_rename_error(windows: bool, err: &io::Error) -> bool {
    windows
        && (is_windows_sharing_violation(windows, err)
            || (err.kind() == ErrorKind::PermissionDenied && !err.to_string().contains("outside of the filesystem")))
}

/// Execute `op`, retrying with `delays_ms` backoff whenever `should_retry(&err)` returns `true`.
pub(crate) fn retry_io_with_backoff<F, P, S>(delays_ms: &[u64], should_retry: P, mut op: F, mut sleep_ms: S) -> io::Result<()>
where
    F: FnMut() -> io::Result<()>,
    P: Fn(&io::Error) -> bool,
    S: FnMut(u64),
{
    let mut delays = delays_ms.iter().copied();
    loop {
        match op() {
            Ok(()) => return Ok(()),
            Err(err) if should_retry(&err) => match delays.next() {
                Some(ms) => sleep_ms(ms),
                None => return Err(err),
            },
            Err(err) => return Err(err),
        }
    }
}

/// Retry a rename operation on Windows transient sharing/lock/permission errors with bounded
/// `[15, 30, 60]` ms backoff; executes once without retrying on non-Windows platforms.
pub(crate) fn retry_windows_sharing<F>(op: F) -> io::Result<()>
where
    F: FnMut() -> io::Result<()>,
{
    let delays: &[u64] = if cfg!(windows) { WINDOWS_SHARING_RETRY_DELAYS_MS } else { &[] };
    retry_io_with_backoff(delays, |err| is_transient_windows_rename_error(cfg!(windows), err), op, |ms| std::thread::sleep(Duration::from_millis(ms)))
}

/// Toggle the read-only attribute on `path` best-effort (preserving owner write bit on Unix).
pub(crate) fn set_readonly_best_effort(path: &Path, readonly: bool) {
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

/// Remove a file with transient Windows sharing retries (`ERROR_SHARING_VIOLATION` /
/// `ERROR_LOCK_VIOLATION`), clearing a read-only attribute and retrying once when removal fails
/// with `PermissionDenied` (testable across all platforms via injected clock/platform parameters).
pub(crate) fn remove_file_resilient_with<Rm, ClearRo, S>(
    windows: bool,
    delays_ms: &[u64],
    mut remove_once: Rm,
    mut clear_readonly: ClearRo,
    mut sleep_ms: S,
) -> io::Result<()>
where
    Rm: FnMut() -> io::Result<()>,
    ClearRo: FnMut(),
    S: FnMut(u64),
{
    let first = retry_io_with_backoff(delays_ms, |err| is_windows_sharing_violation(windows, err), &mut remove_once, &mut sleep_ms);
    match first {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            clear_readonly();
            retry_io_with_backoff(delays_ms, |e| is_transient_windows_rename_error(windows, e), &mut remove_once, &mut sleep_ms)
        }
        Err(err) => Err(err),
    }
}

/// Remove a file resiliently: retries transient Windows sharing violations and clears read-only
/// attributes on `PermissionDenied` before retrying removal.
pub(crate) fn remove_file_resilient<Rm, ClearRo>(remove_once: Rm, clear_readonly: ClearRo) -> io::Result<()>
where
    Rm: FnMut() -> io::Result<()>,
    ClearRo: FnMut(),
{
    let delays: &[u64] = if cfg!(windows) { WINDOWS_SHARING_RETRY_DELAYS_MS } else { &[] };
    remove_file_resilient_with(cfg!(windows), delays, remove_once, clear_readonly, |ms| std::thread::sleep(Duration::from_millis(ms)))
}

/// Actionable macOS Folder Privacy guidance when sibling temp creation is denied and an existing
/// target file must not be overwritten in place.
pub(crate) fn macos_tcc_existing_file_guidance(source: &io::Error) -> String {
    format!(
        "{source}. This folder does not allow CurveBook to create the temporary file required for an atomic save, so the existing file was left unchanged. Use Save As to save in another folder, or allow CurveBook to access this folder in System Settings > Privacy & Security > Files and Folders, then save again."
    )
}

/// Actionable macOS Folder Privacy guidance when sibling temp creation is denied on a
/// fingerprint-guarded write.
pub(crate) fn macos_tcc_guarded_create_guidance(source: &io::Error) -> String {
    format!(
        "{source}. This folder does not allow CurveBook to create the temporary file required for a guarded atomic save. Use Save As to save in another folder, or allow CurveBook to access this folder in System Settings > Privacy & Security > Files and Folders, then save again."
    )
}

/// Actionable macOS Folder Privacy guidance when direct `create_new` also fails with
/// `PermissionDenied`.
pub(crate) fn macos_tcc_cannot_create_guidance(source: &io::Error) -> String {
    format!(
        "{source}. CurveBook cannot create files in this folder. Use Save As to save in another folder, or allow CurveBook to access this folder in System Settings > Privacy & Security > Files and Folders, then save again."
    )
}

#[cfg(test)]
mod tests {
    use std::io::{self, ErrorKind};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{
        WINDOWS_SHARING_RETRY_DELAYS_MS, is_chmod_not_supported_for, is_macos_full_flush_unsupported, is_transient_windows_rename_error,
        is_windows_sharing_violation, keep_permissions_result, retry_io_with_backoff, sync_file_with_fallback,
    };

    #[test]
    fn chmod_not_supported_classifies_unsupported_and_os_codes_only() {
        assert!(is_chmod_not_supported_for(&io::Error::from(ErrorKind::Unsupported), &[]));
        assert!(is_chmod_not_supported_for(&io::Error::from_raw_os_error(95), &[95, 25]));
        assert!(is_chmod_not_supported_for(&io::Error::from_raw_os_error(25), &[95, 25]));
        assert!(is_chmod_not_supported_for(&io::Error::from_raw_os_error(45), &[45, 102, 25]));
        assert!(is_chmod_not_supported_for(&io::Error::from_raw_os_error(102), &[45, 102, 25]));
        assert!(!is_chmod_not_supported_for(&io::Error::from_raw_os_error(5), &[95, 25]));
        assert!(!is_chmod_not_supported_for(&io::Error::from(ErrorKind::PermissionDenied), &[95, 25]));
    }

    #[test]
    fn keep_permissions_result_tolerates_unsupported_and_writable_windows_permission_denied() {
        assert!(keep_permissions_result(false, false, Ok(())).is_ok());
        assert!(keep_permissions_result(false, false, Err(io::Error::from(ErrorKind::Unsupported))).is_ok());
        assert!(keep_permissions_result(false, true, Err(io::Error::from(ErrorKind::Unsupported))).is_ok());

        // Windows SMB/NAS: tolerate PermissionDenied ONLY when target is verified not read-only.
        assert!(keep_permissions_result(true, false, Err(io::Error::from(ErrorKind::PermissionDenied))).is_ok());
        assert_eq!(
            keep_permissions_result(true, true, Err(io::Error::from(ErrorKind::PermissionDenied))).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        // Non-Windows: never swallow PermissionDenied.
        assert_eq!(
            keep_permissions_result(false, false, Err(io::Error::from(ErrorKind::PermissionDenied))).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        // Genuine I/O errors always propagate.
        assert_eq!(keep_permissions_result(true, false, Err(io::Error::from(ErrorKind::StorageFull))).unwrap_err().kind(), ErrorKind::StorageFull);
    }

    #[test]
    fn sync_file_fallback_triggers_only_on_macos_full_flush_unsupported_codes() {
        for code in [22, 25, 45] {
            let err = io::Error::from_raw_os_error(code);
            assert!(is_macos_full_flush_unsupported(true, &err));
            assert!(!is_macos_full_flush_unsupported(false, &err));

            let fallback_calls = AtomicUsize::new(0);
            let res = sync_file_with_fallback(true, Err(io::Error::from_raw_os_error(code)), || {
                fallback_calls.fetch_add(1, Ordering::Relaxed);
                Ok(())
            });
            assert!(res.is_ok());
            assert_eq!(fallback_calls.load(Ordering::Relaxed), 1);

            // Non-macOS must not invoke fallback.
            let non_mac_calls = AtomicUsize::new(0);
            let err_out = sync_file_with_fallback(false, Err(io::Error::from_raw_os_error(code)), || {
                non_mac_calls.fetch_add(1, Ordering::Relaxed);
                Ok(())
            })
            .unwrap_err();
            assert_eq!(err_out.raw_os_error(), Some(code));
            assert_eq!(non_mac_calls.load(Ordering::Relaxed), 0);
        }

        // Genuine storage error (EIO = 5) must propagate without falling back even on macOS.
        let eio_calls = AtomicUsize::new(0);
        let err_out = sync_file_with_fallback(true, Err(io::Error::from_raw_os_error(5)), || {
            eio_calls.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err_out.raw_os_error(), Some(5));
        assert_eq!(eio_calls.load(Ordering::Relaxed), 0);

        // Fallback error itself propagates.
        let fb_err =
            sync_file_with_fallback(true, Err(io::Error::from_raw_os_error(45)), || Err(io::Error::from(ErrorKind::StorageFull))).unwrap_err();
        assert_eq!(fb_err.kind(), ErrorKind::StorageFull);
    }

    #[test]
    fn windows_sharing_error_classification_and_retry_backoff() {
        let sharing = io::Error::from_raw_os_error(32);
        let lock = io::Error::from_raw_os_error(33);
        let perm = io::Error::from(ErrorKind::PermissionDenied);
        let escape = io::Error::new(ErrorKind::PermissionDenied, "path is outside of the filesystem");
        let not_found = io::Error::from(ErrorKind::NotFound);

        assert!(is_windows_sharing_violation(true, &sharing));
        assert!(is_windows_sharing_violation(true, &lock));
        assert!(!is_windows_sharing_violation(false, &sharing));
        assert!(!is_windows_sharing_violation(true, &perm));

        assert!(is_transient_windows_rename_error(true, &sharing));
        assert!(is_transient_windows_rename_error(true, &lock));
        assert!(is_transient_windows_rename_error(true, &perm));
        assert!(!is_transient_windows_rename_error(true, &escape));
        assert!(!is_transient_windows_rename_error(true, &not_found));
        assert!(!is_transient_windows_rename_error(false, &sharing));

        // Succeeds on 3rd attempt (after 15ms and 30ms backoff).
        let mut attempts = 0usize;
        let mut sleeps = Vec::new();
        retry_io_with_backoff(
            WINDOWS_SHARING_RETRY_DELAYS_MS,
            |err| is_transient_windows_rename_error(true, err),
            || {
                attempts += 1;
                match attempts {
                    1 => Err(io::Error::from_raw_os_error(32)),
                    2 => Err(io::Error::from_raw_os_error(33)),
                    _ => Ok(()),
                }
            },
            |ms| sleeps.push(ms),
        )
        .expect("should succeed on 3rd attempt");
        assert_eq!(attempts, 3);
        assert_eq!(sleeps, vec![15, 30]);

        // Exhausts all 3 backoff retries ([15, 30, 60]) across 4 total attempts.
        let mut exhaust_attempts = 0usize;
        let mut exhaust_sleeps = Vec::new();
        let err = retry_io_with_backoff(
            WINDOWS_SHARING_RETRY_DELAYS_MS,
            |err| is_transient_windows_rename_error(true, err),
            || {
                exhaust_attempts += 1;
                Err(io::Error::from(ErrorKind::PermissionDenied))
            },
            |ms| exhaust_sleeps.push(ms),
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);
        assert_eq!(exhaust_attempts, 4);
        assert_eq!(exhaust_sleeps, vec![15, 30, 60]);

        // Non-transient error stops immediately with zero retries.
        let mut non_transient_attempts = 0usize;
        let mut non_transient_sleeps = Vec::new();
        let err = retry_io_with_backoff(
            WINDOWS_SHARING_RETRY_DELAYS_MS,
            |err| is_transient_windows_rename_error(true, err),
            || {
                non_transient_attempts += 1;
                Err(io::Error::from(ErrorKind::NotFound))
            },
            |ms| non_transient_sleeps.push(ms),
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotFound);
        assert_eq!(non_transient_attempts, 1);
        assert!(non_transient_sleeps.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn preserve_permissions_skips_noop_chmod_and_updates_differing_mode() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!(
            "cb-hardening-perms-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("sample.dat");
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).expect("create sample");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod 0600");

        // Same mode: no-op succeeds cleanly.
        super::preserve_permissions_best_effort(&file, std::fs::Permissions::from_mode(0o600)).expect("same mode");
        assert_eq!(file.metadata().expect("meta").permissions().mode() & 0o777, 0o600);

        // Different mode: applies new permissions.
        super::preserve_permissions_best_effort(&file, std::fs::Permissions::from_mode(0o640)).expect("update mode");
        assert_eq!(file.metadata().expect("meta").permissions().mode() & 0o777, 0o640);

        drop(file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_file_resilient_retries_windows_sharing_and_clears_readonly_on_permission_denied() {
        // 1. Windows sharing violation retries with backoff without touching readonly attribute.
        let mut attempts = 0usize;
        let mut cleared = 0usize;
        let mut sleeps = Vec::new();
        super::remove_file_resilient_with(
            true,
            WINDOWS_SHARING_RETRY_DELAYS_MS,
            || {
                attempts += 1;
                if attempts < 3 { Err(io::Error::from_raw_os_error(32)) } else { Ok(()) }
            },
            || cleared += 1,
            |ms| sleeps.push(ms),
        )
        .expect("should succeed after transient sharing retries");
        assert_eq!(attempts, 3);
        assert_eq!(cleared, 0);
        assert_eq!(sleeps, vec![15, 30]);

        // 2. PermissionDenied clears read-only immediately (zero sharing sleeps beforehand) and succeeds on retry.
        let mut ro_attempts = 0usize;
        let ro_cleared = AtomicUsize::new(0);
        let mut ro_sleeps = Vec::new();
        super::remove_file_resilient_with(
            true,
            WINDOWS_SHARING_RETRY_DELAYS_MS,
            || {
                ro_attempts += 1;
                if ro_cleared.load(Ordering::Relaxed) == 0 { Err(io::Error::from(ErrorKind::PermissionDenied)) } else { Ok(()) }
            },
            || {
                ro_cleared.fetch_add(1, Ordering::Relaxed);
            },
            |ms| ro_sleeps.push(ms),
        )
        .expect("should clear readonly and succeed");
        assert_eq!(ro_attempts, 2);
        assert_eq!(ro_cleared.load(Ordering::Relaxed), 1);
        assert!(ro_sleeps.is_empty(), "must clear readonly before burning sharing backoff");

        // 3. Non-transient NotFound stops immediately without clearing readonly or sleeping.
        let mut nf_cleared = 0usize;
        let mut nf_sleeps = Vec::new();
        let err = super::remove_file_resilient_with(
            true,
            WINDOWS_SHARING_RETRY_DELAYS_MS,
            || Err(io::Error::from(ErrorKind::NotFound)),
            || nf_cleared += 1,
            |ms| nf_sleeps.push(ms),
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotFound);
        assert_eq!(nf_cleared, 0);
        assert!(nf_sleeps.is_empty());
    }
}

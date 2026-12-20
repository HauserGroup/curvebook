//! Advisory file-locked build slot allocator for concurrent `cargo xtask ci quick` runs.
//!
//! When `CARGO_TARGET_DIR` is not already set by the caller, acquires an advisory lock on
//! `<lock_root>/cb-slot-1.lock` .. `<lock_root>/cb-slot-<N>.lock` using safe
//! `std::fs::File::try_lock()` inside a per-user private `0o700` directory on Unix
//! (keeping lock files in `$XDG_RUNTIME_DIR/curvebook-slots` when available, while placing
//! multi-GB Cargo target directories under a disk-backed per-user `0o700` root:
//! `$XDG_CACHE_HOME/curvebook-slots` or `/tmp/cb-slots-<uid>`) and yields the corresponding
//! `cb-slot-<k>` target directory until the guard is dropped.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Default number of shared build slots (`cb-slot-1` .. `cb-slot-3`).
pub const DEFAULT_SLOT_COUNT: usize = 3;

const SLOT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// RAII guard holding an advisory file lock on a build slot, or a no-op when
/// `CARGO_TARGET_DIR` was already provided by the caller.
#[derive(Debug)]
pub struct BuildSlotGuard {
    target_dir: Option<PathBuf>,
    lock_file: Option<File>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SlotRoots {
    lock_dir: PathBuf,
    target_root: PathBuf,
}

impl BuildSlotGuard {
    /// Acquire a free build slot from `1..=slot_count`, or return a no-op guard if
    /// `CARGO_TARGET_DIR` is already set in the environment.
    pub fn acquire(slot_count: usize) -> Result<Self, String> {
        let env_override = std::env::var_os("CARGO_TARGET_DIR");
        Self::acquire_with_env_override_and_roots(env_override.as_deref(), slot_count, default_slot_roots)
    }

    #[cfg(test)]
    fn acquire_with_env_override(existing_target_dir: Option<&OsStr>, base_dir: &Path, slot_count: usize) -> Result<Self, String> {
        Self::acquire_with_env_override_and_roots(existing_target_dir, slot_count, || {
            Ok(SlotRoots { lock_dir: base_dir.to_path_buf(), target_root: base_dir.to_path_buf() })
        })
    }

    fn acquire_with_env_override_and_roots(
        existing_target_dir: Option<&OsStr>,
        slot_count: usize,
        resolve_roots: impl FnOnce() -> Result<SlotRoots, String>,
    ) -> Result<Self, String> {
        if existing_target_dir.is_some_and(|v| !v.is_empty()) {
            return Ok(Self { target_dir: None, lock_file: None });
        }
        let roots = resolve_roots()?;
        Self::acquire_in_roots(&roots.lock_dir, &roots.target_root, slot_count)
    }

    /// Acquire a free build slot inside `base_dir` (`cb-slot-1.lock` .. `cb-slot-<slot_count>.lock`).
    /// If all slots are busy, polls across `1..=slot_count` until any slot becomes free.
    #[cfg(test)]
    pub fn acquire_in(base_dir: &Path, slot_count: usize) -> Result<Self, String> {
        Self::acquire_in_roots(base_dir, base_dir, slot_count)
    }

    fn acquire_in_roots(lock_dir: &Path, target_root: &Path, slot_count: usize) -> Result<Self, String> {
        if slot_count == 0 {
            return Err(String::from("build slot count must be at least 1"));
        }
        ensure_slot_base_dir(lock_dir)?;
        if target_root != lock_dir {
            ensure_slot_base_dir(target_root)?;
        }

        let mut busy: Vec<(usize, PathBuf, File)> = Vec::with_capacity(slot_count);
        for slot in 1..=slot_count {
            let lock_path = slot_lock_path(lock_dir, slot);
            let file = open_lock_file(&lock_path)?;
            match file.try_lock() {
                Ok(()) => return finish_slot_guard(target_root, slot, file),
                Err(TryLockError::WouldBlock) => busy.push((slot, lock_path, file)),
                Err(TryLockError::Error(e)) => {
                    return Err(format!("failed to try-lock `{}`: {e}", lock_path.display()));
                }
            }
        }

        eprintln!("xtask: all {slot_count} build slots ({}/cb-slot-1..{slot_count}) are busy; waiting for a free slot...", target_root.display());
        loop {
            std::thread::sleep(SLOT_POLL_INTERVAL);
            for idx in 0..busy.len() {
                let Some((_slot, lock_path, file)) = busy.get(idx) else { continue };
                match file.try_lock() {
                    Ok(()) => {
                        let (slot, _, file) = busy.swap_remove(idx);
                        return finish_slot_guard(target_root, slot, file);
                    }
                    Err(TryLockError::WouldBlock) => continue,
                    Err(TryLockError::Error(e)) => {
                        return Err(format!("failed to try-lock `{}`: {e}", lock_path.display()));
                    }
                }
            }
        }
    }

    /// Target directory assigned to this guard, or `None` if `CARGO_TARGET_DIR` was already set.
    #[must_use]
    pub fn target_dir(&self) -> Option<&Path> {
        self.target_dir.as_deref()
    }
}

impl Drop for BuildSlotGuard {
    fn drop(&mut self) {
        if let Some(file) = self.lock_file.take() {
            let _ = file.unlock();
        }
    }
}

fn finish_slot_guard(base_dir: &Path, slot: usize, file: File) -> Result<BuildSlotGuard, String> {
    let target_dir = slot_target_dir(base_dir, slot);
    if let Err(err) = ensure_slot_target_dir(&target_dir) {
        let _ = file.unlock();
        return Err(err);
    }
    Ok(BuildSlotGuard { target_dir: Some(target_dir), lock_file: Some(file) })
}

fn ensure_slot_base_dir(base_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let uid = curvebook_platform::private_fs::current_unix_uid().map_err(|e| format!("failed to resolve current UID for build slots: {e}"))?;
        match std::fs::symlink_metadata(base_dir) {
            Ok(_) => curvebook_platform::private_fs::verify_unix_dir(base_dir, uid, "build slot directory", true, 0o002)
                .map_err(|e| format!("unsafe build slot directory `{}`: {e}", base_dir.display())),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                if let Some(parent) = base_dir.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create build slot parent directory `{}`: {e}", parent.display()))?;
                }
                let mut builder = std::fs::DirBuilder::new();
                builder.mode(0o700);
                match builder.create(base_dir) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(format!("failed to create build slot directory `{}`: {e}", base_dir.display())),
                }
                curvebook_platform::private_fs::verify_unix_dir(base_dir, uid, "build slot directory", true, 0o077)
                    .map_err(|e| format!("unsafe build slot directory `{}`: {e}", base_dir.display()))
            }
            Err(err) => Err(format!("failed to inspect build slot directory `{}`: {err}", base_dir.display())),
        }
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(base_dir).map_err(|e| format!("failed to create build slot directory `{}`: {e}", base_dir.display()))
    }
}

fn ensure_slot_target_dir(target_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let uid = curvebook_platform::private_fs::current_unix_uid().map_err(|e| format!("failed to resolve current UID for build slots: {e}"))?;
        curvebook_platform::private_fs::ensure_unix_strict_private_dir(target_dir, uid, "build slot target directory")
            .map_err(|e| format!("unsafe build slot target directory `{}`: {e}", target_dir.display()))
    }
    #[cfg(not(unix))]
    {
        match std::fs::symlink_metadata(target_dir) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                Err(format!("refusing unsafe symlink or non-directory build slot target `{}`", target_dir.display()))
            }
            Ok(_) => Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                std::fs::create_dir_all(target_dir).map_err(|e| format!("failed to create build slot target `{}`: {e}", target_dir.display()))
            }
            Err(err) => Err(format!("failed to inspect build slot target `{}`: {err}", target_dir.display())),
        }
    }
}

#[cfg(unix)]
fn resolve_unix_slot_roots_with_env(env_get: &impl Fn(&str) -> Option<std::ffi::OsString>, temp_dir: &Path) -> Result<SlotRoots, String> {
    let uid = curvebook_platform::private_fs::current_unix_uid().map_err(|e| format!("failed to resolve current UID for build slots: {e}"))?;
    // Place multi-GB Cargo target directories on a disk-backed per-user root (never $XDG_RUNTIME_DIR tmpfs; CB-1370).
    let target_root = if let Some(raw_xdg_cache) = env_get("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        let cache_dir = PathBuf::from(raw_xdg_cache);
        if curvebook_platform::private_fs::verify_unix_dir(&cache_dir, uid, "XDG_CACHE_HOME", true, 0o002).is_ok() {
            let dir = cache_dir.join("curvebook-slots");
            curvebook_platform::private_fs::ensure_unix_strict_private_dir(&dir, uid, "per-user build slot target directory")
                .map_err(|e| format!("unsafe build slot directory `{}`: {e}", dir.display()))?;
            dir
        } else {
            let dir = temp_dir.join(format!("cb-slots-{uid}"));
            curvebook_platform::private_fs::ensure_unix_strict_private_dir(&dir, uid, "per-user build slot target directory")
                .map_err(|e| format!("unsafe build slot directory `{}`: {e}", dir.display()))?;
            dir
        }
    } else {
        let dir = temp_dir.join(format!("cb-slots-{uid}"));
        curvebook_platform::private_fs::ensure_unix_strict_private_dir(&dir, uid, "per-user build slot target directory")
            .map_err(|e| format!("unsafe build slot directory `{}`: {e}", dir.display()))?;
        dir
    };

    // Keep advisory lock files in $XDG_RUNTIME_DIR when private and valid, else colocate with target_root.
    let lock_dir = if let Some(raw_xdg_rt) = env_get("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_dir = PathBuf::from(raw_xdg_rt);
        if curvebook_platform::private_fs::verify_unix_dir(&rt_dir, uid, "XDG_RUNTIME_DIR", true, 0o077).is_ok() {
            let dir = rt_dir.join("curvebook-slots");
            curvebook_platform::private_fs::ensure_unix_strict_private_dir(&dir, uid, "per-user build slot lock directory")
                .map_err(|e| format!("unsafe build slot lock directory `{}`: {e}", dir.display()))?;
            dir
        } else {
            target_root.clone()
        }
    } else {
        target_root.clone()
    };

    Ok(SlotRoots { lock_dir, target_root })
}

fn default_slot_roots() -> Result<SlotRoots, String> {
    #[cfg(unix)]
    {
        resolve_unix_slot_roots_with_env(&|key| std::env::var_os(key), Path::new("/tmp"))
    }
    #[cfg(not(unix))]
    {
        let root = std::env::temp_dir();
        Ok(SlotRoots { lock_dir: root.clone(), target_root: root })
    }
}

fn slot_lock_path(base_dir: &Path, slot: usize) -> PathBuf {
    base_dir.join(format!("cb-slot-{slot}.lock"))
}

fn slot_target_dir(base_dir: &Path, slot: usize) -> PathBuf {
    base_dir.join(format!("cb-slot-{slot}"))
}

fn open_lock_file(path: &Path) -> Result<File, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
            return Err(format!("refusing unsafe symlink or non-regular build slot lock `{}`", path.display()));
        }
        Ok(meta) => {
            #[cfg(unix)]
            {
                let uid =
                    curvebook_platform::private_fs::current_unix_uid().map_err(|e| format!("failed to resolve current UID for build slots: {e}"))?;
                if meta.uid() != uid {
                    return Err(format!("refusing build slot lock `{}` owned by uid {} (expected uid {uid})", path.display(), meta.uid()));
                }
            }
            let _ = meta;
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(format!("failed to inspect build slot lock `{}`: {err}", path.display())),
    }

    let mut opts = OpenOptions::new();
    opts.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        opts.mode(0o600);
        if let Some(flag) = curvebook_platform::fs::unix_o_nofollow() {
            opts.custom_flags(flag);
        }
    }
    let file = opts.open(path).map_err(|e| {
        if curvebook_platform::fs::is_unix_eloop(&e) {
            format!("refusing unsafe symlink build slot lock `{}`", path.display())
        } else {
            format!("failed to open build slot lock `{}`: {e}", path.display())
        }
    })?;

    let fmeta = file.metadata().map_err(|e| format!("failed to inspect build slot lock `{}`: {e}", path.display()))?;
    if !fmeta.file_type().is_file() {
        return Err(format!("refusing non-regular build slot lock `{}`", path.display()));
    }
    #[cfg(unix)]
    {
        let uid = curvebook_platform::private_fs::current_unix_uid().map_err(|e| format!("failed to resolve current UID for build slots: {e}"))?;
        if fmeta.uid() != uid {
            return Err(format!("refusing build slot lock `{}` owned by uid {} (expected uid {uid})", path.display(), fmeta.uid()));
        }
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::BuildSlotGuard;
    use crate::scan_util::test_support::TestDir;

    #[test]
    fn concurrent_acquisition_picks_distinct_slots_and_releases_on_drop() {
        let dir = TestDir::new("slot-lock-distinct");
        let base = dir.path();

        let g1 = BuildSlotGuard::acquire_in(base, 3).expect("slot 1 should be acquired");
        let g2 = BuildSlotGuard::acquire_in(base, 3).expect("slot 2 should be acquired");
        let g3 = BuildSlotGuard::acquire_in(base, 3).expect("slot 3 should be acquired");

        assert_eq!(g1.target_dir(), Some(base.join("cb-slot-1").as_path()));
        assert_eq!(g2.target_dir(), Some(base.join("cb-slot-2").as_path()));
        assert_eq!(g3.target_dir(), Some(base.join("cb-slot-3").as_path()));

        // Releasing slot 2 makes slot 2 immediately reusable on the next acquisition.
        drop(g2);
        let g2_reacquired = BuildSlotGuard::acquire_in(base, 3).expect("slot 2 should be reacquired after drop");
        assert_eq!(g2_reacquired.target_dir(), Some(base.join("cb-slot-2").as_path()));

        drop(g1);
        drop(g2_reacquired);
        drop(g3);

        // After all guards drop, slot 1 is free again.
        let g_after = BuildSlotGuard::acquire_in(base, 3).expect("slot 1 should be free after all drops");
        assert_eq!(g_after.target_dir(), Some(base.join("cb-slot-1").as_path()));
    }

    #[test]
    fn blocking_fallback_waits_for_slot_one_release() {
        let dir = TestDir::new("slot-lock-blocking");
        let base = dir.path().to_path_buf();

        let g1 = BuildSlotGuard::acquire_in(&base, 2).expect("slot 1");
        let g2 = BuildSlotGuard::acquire_in(&base, 2).expect("slot 2");

        let base_for_thread = base.clone();
        let waiter = std::thread::spawn(move || {
            let acquired = BuildSlotGuard::acquire_in(&base_for_thread, 2).expect("waiter should acquire slot 1");
            acquired.target_dir().map(std::path::Path::to_path_buf)
        });

        // Give the waiter a moment to hit the blocking lock on slot 1, then release slot 1.
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(g1);

        let acquired_dir = waiter.join().expect("waiter thread should not panic");
        assert_eq!(acquired_dir, Some(base.join("cb-slot-1")));
        drop(g2);
    }

    #[test]
    fn zero_slot_count_is_rejected() {
        let dir = TestDir::new("slot-lock-zero");
        assert!(BuildSlotGuard::acquire_in(dir.path(), 0).is_err());
    }

    #[test]
    fn existing_cargo_target_dir_returns_noop_guard() {
        let dir = TestDir::new("slot-lock-env-override");
        let noop =
            BuildSlotGuard::acquire_with_env_override(Some(std::ffi::OsStr::new("/custom/target")), dir.path(), 3).expect("override should succeed");
        assert!(noop.target_dir().is_none());
        assert!(!dir.path().join("cb-slot-1.lock").exists(), "no-op guard must not create lock files");

        let empty_env = BuildSlotGuard::acquire_with_env_override(Some(std::ffi::OsStr::new("")), dir.path(), 3)
            .expect("empty CARGO_TARGET_DIR should acquire a slot");
        assert_eq!(empty_env.target_dir(), Some(dir.path().join("cb-slot-1").as_path()));
    }

    #[test]
    fn cb1292_polling_acquires_slot_two_while_slot_one_stays_busy() {
        let dir = TestDir::new("slot-lock-cb1292");
        let base = dir.path().to_path_buf();

        let g1 = BuildSlotGuard::acquire_in(&base, 2).expect("slot 1");
        let g2 = BuildSlotGuard::acquire_in(&base, 2).expect("slot 2");

        let (tx, rx) = std::sync::mpsc::channel();
        let base_for_thread = base.clone();
        let waiter = std::thread::spawn(move || {
            let acquired = BuildSlotGuard::acquire_in(&base_for_thread, 2).expect("waiter should acquire freed slot 2");
            let td = acquired.target_dir().map(std::path::Path::to_path_buf);
            let _ = tx.send(td);
        });

        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(g2);

        let acquired_dir =
            rx.recv_timeout(std::time::Duration::from_secs(2)).expect("waiter must claim slot 2 without head-of-line blocking on slot 1");
        assert_eq!(acquired_dir, Some(base.join("cb-slot-2")));
        waiter.join().expect("waiter thread should not panic");
        drop(g1);
    }

    #[cfg(unix)]
    #[test]
    fn cb1280_symlinked_lock_file_and_target_dir_are_rejected() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = TestDir::new("slot-lock-cb1280");
        let base = dir.join("slots-lock");
        std::fs::create_dir_all(&base).unwrap();
        let decoy = dir.join("decoy");
        std::fs::write(&decoy, b"").unwrap();
        std::os::unix::fs::symlink(&decoy, base.join("cb-slot-1.lock")).unwrap();
        let err = BuildSlotGuard::acquire_in(&base, 1).expect_err("symlinked lock file must be refused");
        assert!(err.contains("symlink"), "unexpected error: {err}");

        let base2 = dir.join("slots-target");
        std::fs::create_dir_all(&base2).unwrap();
        let target_decoy = dir.join("target-decoy");
        std::fs::create_dir_all(&target_decoy).unwrap();
        std::os::unix::fs::symlink(&target_decoy, base2.join("cb-slot-1")).unwrap();
        let err2 = BuildSlotGuard::acquire_in(&base2, 1).expect_err("symlinked target dir must be refused");
        assert!(err2.contains("symlink"), "unexpected error: {err2}");

        let xdg = dir.join("xdg-runtime");
        std::fs::create_dir_all(&xdg).unwrap();
        std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
        let xdg_cache = dir.join("xdg-cache");
        std::fs::create_dir_all(&xdg_cache).unwrap();
        std::fs::set_permissions(&xdg_cache, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tmp_fallback = dir.join("tmp-fallback");
        std::fs::create_dir_all(&tmp_fallback).unwrap();
        let uid = curvebook_platform::private_fs::current_unix_uid().unwrap();

        // CB-1370: XDG_RUNTIME_DIR holds lock files only; target directories never land on XDG_RUNTIME_DIR tmpfs.
        let resolved_xdg =
            super::resolve_unix_slot_roots_with_env(&|k| (k == "XDG_RUNTIME_DIR").then(|| xdg.as_os_str().to_os_string()), &tmp_fallback)
                .expect("valid XDG_RUNTIME_DIR slot roots");
        assert_eq!(resolved_xdg.lock_dir, xdg.join("curvebook-slots"));
        assert_eq!(resolved_xdg.target_root, tmp_fallback.join(format!("cb-slots-{uid}")));
        assert_eq!(std::fs::symlink_metadata(&resolved_xdg.lock_dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::symlink_metadata(&resolved_xdg.target_root).unwrap().permissions().mode() & 0o777, 0o700);

        // When XDG_CACHE_HOME is set, target directories live under $XDG_CACHE_HOME/curvebook-slots (0700).
        let resolved_cache = super::resolve_unix_slot_roots_with_env(
            &|k| match k {
                "XDG_RUNTIME_DIR" => Some(xdg.as_os_str().to_os_string()),
                "XDG_CACHE_HOME" => Some(xdg_cache.as_os_str().to_os_string()),
                _ => None,
            },
            &tmp_fallback,
        )
        .expect("XDG_CACHE_HOME target root");
        assert_eq!(resolved_cache.lock_dir, xdg.join("curvebook-slots"));
        assert_eq!(resolved_cache.target_root, xdg_cache.join("curvebook-slots"));
        assert_eq!(std::fs::symlink_metadata(&resolved_cache.target_root).unwrap().permissions().mode() & 0o777, 0o700);
        let guard = BuildSlotGuard::acquire_in_roots(&resolved_cache.lock_dir, &resolved_cache.target_root, 1).expect("split-root acquire");
        assert_eq!(guard.target_dir(), Some(resolved_cache.target_root.join("cb-slot-1").as_path()));
        assert!(resolved_cache.lock_dir.join("cb-slot-1.lock").is_file());
        assert!(!resolved_cache.lock_dir.join("cb-slot-1").exists());
        drop(guard);

        // Permissive XDG_RUNTIME_DIR falls back to per-UID private directory under temp_dir for both lock and target.
        std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o755)).unwrap();
        let resolved_tmp =
            super::resolve_unix_slot_roots_with_env(&|k| (k == "XDG_RUNTIME_DIR").then(|| xdg.as_os_str().to_os_string()), &tmp_fallback)
                .expect("fallback slot root");
        assert_eq!(resolved_tmp.lock_dir, tmp_fallback.join(format!("cb-slots-{uid}")));
        assert_eq!(resolved_tmp.target_root, tmp_fallback.join(format!("cb-slots-{uid}")));
        assert_eq!(std::fs::symlink_metadata(&resolved_tmp.target_root).unwrap().permissions().mode() & 0o777, 0o700);

        // Pre-existing permissive cb-slots-<uid> must be rejected rather than used.
        std::fs::set_permissions(&resolved_tmp.target_root, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err3 = super::resolve_unix_slot_roots_with_env(&|_| None, &tmp_fallback).expect_err("0755 slot root must be rejected");
        assert!(err3.contains("0700"), "unexpected error: {err3}");
    }
}

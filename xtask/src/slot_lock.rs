//! Advisory file-locked build slot allocator for concurrent `cargo xtask ci quick` runs.
//!
//! When `CARGO_TARGET_DIR` is not already set by the caller, acquires an advisory lock on
//! `/tmp/cb-slot-1.lock` .. `/tmp/cb-slot-<N>.lock` using safe `std::fs::File::try_lock()`
//! and yields the corresponding `/tmp/cb-slot-<k>` target directory until the guard is dropped.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// Default number of shared build slots (`/tmp/cb-slot-1` .. `/tmp/cb-slot-3`).
pub const DEFAULT_SLOT_COUNT: usize = 3;

/// RAII guard holding an advisory file lock on a build slot, or a no-op when
/// `CARGO_TARGET_DIR` was already provided by the caller.
#[derive(Debug)]
pub struct BuildSlotGuard {
    target_dir: Option<PathBuf>,
    lock_file: Option<File>,
}

impl BuildSlotGuard {
    /// Acquire a free build slot from `1..=slot_count`, or return a no-op guard if
    /// `CARGO_TARGET_DIR` is already set in the environment.
    pub fn acquire(slot_count: usize) -> Result<Self, String> {
        let env_override = std::env::var_os("CARGO_TARGET_DIR");
        Self::acquire_with_env_override(env_override.as_deref(), &default_slot_root(), slot_count)
    }

    fn acquire_with_env_override(existing_target_dir: Option<&OsStr>, base_dir: &Path, slot_count: usize) -> Result<Self, String> {
        if existing_target_dir.is_some_and(|v| !v.is_empty()) {
            return Ok(Self { target_dir: None, lock_file: None });
        }
        Self::acquire_in(base_dir, slot_count)
    }

    /// Acquire a free build slot inside `base_dir` (`cb-slot-1.lock` .. `cb-slot-<slot_count>.lock`).
    /// If all slots are busy, blocks on slot 1 after emitting a message on stderr.
    pub fn acquire_in(base_dir: &Path, slot_count: usize) -> Result<Self, String> {
        if slot_count == 0 {
            return Err(String::from("build slot count must be at least 1"));
        }
        std::fs::create_dir_all(base_dir).map_err(|e| format!("failed to create build slot directory `{}`: {e}", base_dir.display()))?;

        for slot in 1..=slot_count {
            let lock_path = slot_lock_path(base_dir, slot);
            let file = open_lock_file(&lock_path)?;
            match file.try_lock() {
                Ok(()) => {
                    return Ok(Self { target_dir: Some(slot_target_dir(base_dir, slot)), lock_file: Some(file) });
                }
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => {
                    return Err(format!("failed to try-lock `{}`: {e}", lock_path.display()));
                }
            }
        }

        let slot1_lock = slot_lock_path(base_dir, 1);
        eprintln!("xtask: all {slot_count} build slots ({}/cb-slot-1..{slot_count}) are busy; waiting for slot 1...", base_dir.display());
        let file = open_lock_file(&slot1_lock)?;
        file.lock().map_err(|e| format!("failed to lock `{}`: {e}", slot1_lock.display()))?;
        Ok(Self { target_dir: Some(slot_target_dir(base_dir, 1)), lock_file: Some(file) })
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

fn default_slot_root() -> PathBuf {
    #[cfg(unix)]
    {
        PathBuf::from("/tmp")
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir()
    }
}

fn slot_lock_path(base_dir: &Path, slot: usize) -> PathBuf {
    base_dir.join(format!("cb-slot-{slot}.lock"))
}

fn slot_target_dir(base_dir: &Path, slot: usize) -> PathBuf {
    base_dir.join(format!("cb-slot-{slot}"))
}

fn open_lock_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(|e| format!("failed to open build slot lock `{}`: {e}", path.display()))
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
}

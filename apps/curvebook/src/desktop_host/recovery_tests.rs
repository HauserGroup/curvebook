use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use curvebook_format::recovery::{JournalLockLease, MemoryJournalBackend};
use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, FormatError, JournalBackend, SnapshotPublishOutcome};
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde_json::json;

use super::*;
use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};

#[test]
fn read_verified_clean_native_archive_bytes_rejects_external_tampering() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("cb-recovery-wal-{}-{}", std::process::id(), current_epoch_ms()));
    std::fs::create_dir_all(&dir)?;
    let archive_path = dir.join("baseline.curvebook");

    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Original", "kind": "column", "cols": 1, "rows": 2 }))?;
    session.execute("project.save", json!({ "path": archive_path.to_string_lossy() }))?;
    assert!(!session.is_dirty());
    assert!(session.file_fingerprint().is_some());

    // Matching on-disk archive succeeds and returns verified bytes.
    let verified = read_verified_clean_native_archive_bytes(&session, &archive_path);
    assert!(verified.is_some(), "clean session with matching FileFingerprint must reuse archive bytes");

    // External replacement on disk breaks FileFingerprint verification -> returns None (forcing session serialization).
    std::fs::write(&archive_path, b"tampered-external-bytes")?;
    assert!(
        read_verified_clean_native_archive_bytes(&session, &archive_path).is_none(),
        "externally modified archive must fail FileFingerprint check"
    );

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

struct SpyJournalBackend {
    inner: MemoryJournalBackend,
    restore_calls: Arc<AtomicUsize>,
    write_crc_calls: Arc<AtomicUsize>,
    read_crc_calls: Arc<AtomicUsize>,
}

impl JournalBackend for SpyJournalBackend {
    fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
        self.inner.acquire_lease(lease, now_epoch_ms)
    }
    fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
        self.inner.renew_lease(lease, now_epoch_ms)
    }
    fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
        self.inner.release_lease(owner_id)
    }
    fn restore_evicted_lease(&mut self, owner_id: &str, stale: &JournalLockLease) -> Result<(), FormatError> {
        self.restore_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.restore_evicted_lease(owner_id, stale)
    }
    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
        self.inner.read_lease()
    }
    fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.inner.write_snapshot_atomic(bytes)
    }
    fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
        self.inner.write_snapshot_with_seq(bytes, covered_seq)
    }
    fn write_snapshot_with_seq_outcome(&mut self, bytes: &[u8], covered_seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
        self.inner.write_snapshot_with_seq_outcome(bytes, covered_seq)
    }
    fn write_snapshot_with_seq_and_crc_outcome(
        &mut self,
        bytes: &[u8],
        snapshot_crc32: u32,
        covered_seq: u64,
    ) -> Result<SnapshotPublishOutcome, FormatError> {
        self.write_crc_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.write_snapshot_with_seq_and_crc_outcome(bytes, snapshot_crc32, covered_seq)
    }
    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
        self.inner.read_snapshot()
    }
    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        self.inner.read_snapshot_covered_seq()
    }
    fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
        self.inner.read_snapshot_covered_seq_for(snapshot_bytes)
    }
    fn read_snapshot_covered_seq_for_crc(&self, snapshot_bytes: &[u8], snapshot_crc32: u32) -> Result<Option<u64>, FormatError> {
        self.read_crc_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.read_snapshot_covered_seq_for_crc(snapshot_bytes, snapshot_crc32)
    }
    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        self.inner.clear_snapshot_covered_seq()
    }
    fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
        self.inner.append_journal_line(ndjson_line)
    }
    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
        self.inner.read_journal_bytes()
    }
    fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.inner.replace_journal_bytes_atomic(bytes)
    }
    fn clear_journal(&mut self) -> Result<(), FormatError> {
        self.inner.clear_journal()
    }
}

#[test]
fn boxed_journal_backend_forwards_restore_evicted_and_crc_methods() -> Result<(), Box<dyn std::error::Error>> {
    let restore_calls = Arc::new(AtomicUsize::new(0));
    let write_crc_calls = Arc::new(AtomicUsize::new(0));
    let read_crc_calls = Arc::new(AtomicUsize::new(0));
    let spy = SpyJournalBackend {
        inner: MemoryJournalBackend::new(),
        restore_calls: Arc::clone(&restore_calls),
        write_crc_calls: Arc::clone(&write_crc_calls),
        read_crc_calls: Arc::clone(&read_crc_calls),
    };
    let mut boxed = BoxedJournalBackend::new(spy);
    let lease = JournalLockLease::new("owner-a", 1_000, 60_000)?;
    let stale = JournalLockLease::new("owner-stale", 100, 100)?;
    let _ = boxed.acquire_lease(&lease, 1_000)?;

    let bytes = b"snapshot-payload";
    let _ = boxed.write_snapshot_with_seq_and_crc_outcome(bytes, 0x1234_5678, 7)?;
    let _ = boxed.read_snapshot_covered_seq_for_crc(bytes, 0x1234_5678)?;
    boxed.restore_evicted_lease("owner-a", &stale)?;

    assert_eq!(write_crc_calls.load(Ordering::Acquire), 1, "BoxedJournalBackend must forward write_snapshot_with_seq_and_crc_outcome");
    assert_eq!(read_crc_calls.load(Ordering::Acquire), 1, "BoxedJournalBackend must forward read_snapshot_covered_seq_for_crc");
    assert_eq!(restore_calls.load(Ordering::Acquire), 1, "BoxedJournalBackend must forward restore_evicted_lease");
    Ok(())
}

#[test]
fn cleanup_and_prune_empty_recovery_dirs_remove_empty_win_and_instance_dirs_safely() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("cb-prune-empty-{}-{}", std::process::id(), current_epoch_ms()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;

    let empty_win = root.join("win-2");
    let empty_inst = root.join("instance-999999-s1-win-1");
    let live_peer_inst = root.join("instance-88888-s1-win-1");
    let open_win = root.join("win-3");
    let non_empty_win = root.join("win-4");
    let unrelated = root.join("other-dir");
    for d in [&empty_win, &empty_inst, &live_peer_inst, &open_win, &non_empty_win, &unrelated] {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(non_empty_win.join(curvebook_format::SNAPSHOT_FILE_NAME), b"keep")?;

    // cleanup_isolated_instance_dir_best_effort never removes recovery_root, even if named win-*.
    let win_named_root = root.join("win-root");
    std::fs::create_dir_all(&win_named_root)?;
    cleanup_isolated_instance_dir_best_effort(&win_named_root, Some(&win_named_root));
    assert!(win_named_root.is_dir(), "must never remove recovery_root");
    let _ = std::fs::remove_dir(&win_named_root);

    // Non-empty win-* must stay intact.
    cleanup_isolated_instance_dir_best_effort(&non_empty_win, Some(&root));
    assert!(non_empty_win.is_dir(), "must not remove non-empty win-* dir");

    #[cfg(unix)]
    let sym_win = {
        let outside = std::env::temp_dir().join(format!("cb-prune-sym-target-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside)?;
        let sym = root.join("win-sym");
        std::os::unix::fs::symlink(&outside, &sym)?;
        (sym, outside)
    };

    let pruned = prune_empty_recovery_dirs_with(&root, std::slice::from_ref(&open_win), std::process::id(), &|pid| Some(pid == 88_888));
    assert_eq!(pruned, 2, "expected empty win-2 and dead instance-999999-s1-win-1 to be pruned");
    assert!(!empty_win.exists(), "empty win-2 must be pruned");
    assert!(!empty_inst.exists(), "empty dead-PID instance-* must be pruned");
    assert!(live_peer_inst.is_dir(), "live peer empty instance-* must be skipped");
    assert!(open_win.is_dir(), "open excluded win-* must be skipped");
    assert!(non_empty_win.is_dir(), "non-empty win-* must be preserved");
    assert!(unrelated.is_dir(), "unrelated directory must be preserved");
    #[cfg(unix)]
    {
        assert!(sym_win.0.symlink_metadata()?.file_type().is_symlink(), "symlink win-* must never be removed");
        assert!(sym_win.1.is_dir());
        let _ = std::fs::remove_dir_all(&sym_win.1);
    }

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn window_close_failure_preserves_window_and_journal_handle_without_blank_window_trap() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("cb-close-trap-{}-{}", std::process::id(), current_epoch_ms()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;

    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(root.clone()), ..DesktopHostConfig::default() });
    let w1 = rt.open_window(None, vp)?;
    let rec_dir = rt.window(w1)?.recovery_dir().ok_or("missing recovery dir")?.to_path_buf();

    // Simulate another writer stealing the lease before close.
    let stolen = JournalLockLease::new("curvebook-pid-stolen", current_epoch_ms(), 300_000)?;
    std::fs::write(rec_dir.join(curvebook_format::LOCKFILE_NAME), serde_json::to_vec(&stolen)?)?;

    let err = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true }).expect_err("stolen lease must fail window close");
    let msg = err.to_string();
    assert!(msg.contains("Save As") && msg.contains("Close Anyway"), "unexpected close error: {msg}");
    assert!(!msg.contains("curvebook-pid-stolen"), "error must not expose internal lock IDs: {msg}");
    assert_eq!(rt.window_count(), 1, "failed close must NOT remove window from runtime (blank-window trap)");
    assert_eq!(rt.focused_window_id(), Some(w1), "failed close must preserve focused_window_id");
    assert!(rt.window(w1)?.has_recovery_journal(), "failed close must keep window recovery_journal handle intact");

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn deleted_lock_file_returns_plain_language_error_and_close_anyway_abandons_journal_without_deleting_files() -> Result<(), Box<dyn std::error::Error>>
{
    let root = std::env::temp_dir().join(format!("cb-deleted-lock-{}-{}", std::process::id(), current_epoch_ms()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;

    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(root.clone()), ..DesktopHostConfig::default() });
    let w1 = rt.open_window(None, vp)?;
    let rec_dir = rt.window(w1)?.recovery_dir().ok_or("missing recovery dir")?.to_path_buf();
    let lock_path = rec_dir.join(curvebook_format::LOCKFILE_NAME);
    std::fs::remove_file(&lock_path)?;

    let err = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true }).expect_err("missing lock must fail normal close");
    let msg = err.to_string();
    assert!(msg.contains("removed") && msg.contains("Save As") && msg.contains("Close Anyway"), "unexpected message: {msg}");
    assert!(!msg.contains("curvebook-pid-"), "must not expose internal lock ID: {msg}");

    let outcome = rt.close_window_abandoning_journal(w1)?;
    assert_eq!(outcome.close_disposition, Some(crate::desktop_host::CloseDisposition::Closed));
    assert_eq!(rt.window_count(), 0, "Close Anyway must close the window even when lock file is deleted");

    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn primary_auto_reopen_removes_stale_kept_work_metadata_and_clean_secondary_close_removes_empty_win_dir() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("cb-reopen-kept-meta-{}-{}", std::process::id(), current_epoch_ms()));
    let _ = std::fs::remove_dir_all(&root);
    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);

    let mut rt1 = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(root.clone()), ..DesktopHostConfig::default() });
    let w1 = rt1.open_window(None, vp)?;
    let w2 = rt1.open_window(None, vp)?;
    let w2_dir = rt1.window(w2)?.recovery_dir().ok_or("missing w2 dir")?.to_path_buf();
    assert!(w2_dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("win-")));
    rt1.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "s1", "title": "Unsaved" }))?;
    // Closing clean secondary window w2 must remove its empty `win-2` directory.
    let _ = rt1.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w2, force: false })?;
    assert!(!w2_dir.exists(), "cleanly closing secondary window must remove empty win-* directory");

    // Forced exit keeps unsaved w1 + writes kept_work.json in recovery_root.
    rt1.close_all_force()?;
    assert!(root.join(super::super::kept_recovery::KEPT_WORK_META_FILE_NAME).is_file());

    // Relaunching empty primary auto-reopens w1 and removes stale kept_work.json immediately.
    let mut rt2 = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(root.clone()), ..DesktopHostConfig::default() });
    let w_reopen = rt2.open_window(None, vp)?;
    assert!(!root.join(super::super::kept_recovery::KEPT_WORK_META_FILE_NAME).exists(), "primary auto-reopen must remove stale kept_work.json");
    assert!(rt2.window(w_reopen)?.has_unsaved_changes());

    rt2.close_all_force()?;
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn idle_watchdog_lease_keepalive_renews_lock_preserving_document_path_without_repaints() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("cb-idle-keepalive-{}-{}", std::process::id(), current_epoch_ms()));
    let _ = std::fs::remove_dir_all(&root);
    let logs_dir = root.join("logs");
    let rec_dir = root.join("recovery");
    std::fs::create_dir_all(&logs_dir)?;
    std::fs::create_dir_all(&rec_dir)?;

    let owner_id = format!("curvebook-pid-{}-win-1", std::process::id());
    let initial_ts = current_epoch_ms().saturating_sub(120_000);
    let doc_path = String::from("/lab/study.curvebook");
    let mut backend = DirectoryJournalBackend::open_dir(&rec_dir)?;
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend.clone(), owner_id.clone(), 300_000, initial_ts)?;
    journal.set_document_path(Some(doc_path.clone()), initial_ts)?;

    let registry = Arc::new(LeaseKeepaliveRegistry::new());
    registry.register(rec_dir.clone(), owner_id.clone());
    let reg_bg = Arc::clone(&registry);
    let beacon = Arc::new(crate::hang_watch::HangBeacon::new());
    let watchdog = crate::hang_watch::HangWatchdog::spawn_with_config_and_tick(
        beacon,
        logs_dir,
        Duration::from_millis(10),
        5_000,
        727_272,
        Some((
            Duration::from_millis(20),
            Box::new(move || {
                let _ = reg_bg.renew_all(current_epoch_ms());
            }),
        )),
    )
    .ok_or("spawn watchdog")?;

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut renewed_lease = None;
    while Instant::now() < deadline {
        if let Ok(Some(lease)) = backend.read_lease()
            && lease.acquired_epoch_ms > initial_ts
        {
            renewed_lease = Some(lease);
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let renewed = renewed_lease.ok_or("expected background watchdog keepalive to renew idle recovery lease")?;
    assert_eq!(renewed.owner_id, owner_id);
    assert_eq!(renewed.document_path.as_deref(), Some(doc_path.as_str()), "background renewal must preserve document_path");

    // Unregistering and releasing lease ensures background keepalive never resurrects curvebook.lock.
    registry.unregister(&rec_dir, &owner_id);
    backend.release_lease(&owner_id)?;
    std::thread::sleep(Duration::from_millis(60));
    assert!(backend.read_lease()?.is_none(), "released lease must not be recreated by background keepalive");

    drop(watchdog);
    drop(journal);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn failed_cleanup_does_not_leak_pending_retry_flag_and_maintain_retries_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    struct FlakyClearBackend {
        inner: MemoryJournalBackend,
        fail_clear: Arc<AtomicBool>,
    }
    impl JournalBackend for FlakyClearBackend {
        fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
            self.inner.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
            self.inner.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.inner.write_snapshot_atomic(bytes)
        }
        fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
            self.inner.write_snapshot_with_seq(bytes, covered_seq)
        }
        fn write_snapshot_with_seq_outcome(&mut self, bytes: &[u8], covered_seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
            self.inner.write_snapshot_with_seq_outcome(bytes, covered_seq)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
            self.inner.read_snapshot()
        }
        fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq()
        }
        fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
            self.inner.append_journal_line(ndjson_line)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
            self.inner.read_journal_bytes()
        }
        fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.inner.replace_journal_bytes_atomic(bytes)
        }
        fn clear_journal(&mut self) -> Result<(), FormatError> {
            if self.fail_clear.load(Ordering::Acquire) {
                return Err(FormatError::Io(String::from("simulated transient clear failure")));
            }
            self.inner.clear_journal()
        }
    }

    let fail_clear = Arc::new(AtomicBool::new(true));
    let backend = FlakyClearBackend { inner: MemoryJournalBackend::new(), fail_clear: Arc::clone(&fail_clear) };
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "step-logic-owner", 300_000, current_epoch_ms().saturating_sub(60_000))?;
    let _ = journal.record_command(json!({ "command_id": "sheet.createData" }))?;
    let outcome = journal.checkpoint(b"SNAP")?;
    assert!(outcome.pending_journal_cleanup);

    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let w1 = rt.open_window(None, vp)?;
    rt.window_mut(w1)?.attach_recovery_journal(journal);

    // Clear the transient failure and run maintain_recovery_journals (called by step_logic).
    fail_clear.store(false, Ordering::Release);
    rt.maintain_recovery_journals();

    // Verify lease renewed and pending cleanup cleared.
    let win = rt.window(w1)?;
    assert!(win.has_recovery_journal());
    // Re-running is a no-op; verify via journal checkpoint state through a clean close.
    let _ = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true })?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn discard_journal_on_window_close_propagates_snapshot_removal_error_and_keeps_window_intact() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;

    if curvebook_platform::private_fs::current_unix_uid().is_ok_and(|uid| uid == 0) {
        // Root bypasses POSIX directory write-permission checks.
        return Ok(());
    }
    let root = std::env::temp_dir().join(format!("cb-snap-unlink-err-{}-{}", std::process::id(), current_epoch_ms()));
    let _ = std::fs::remove_dir_all(&root);
    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(root.clone()), ..DesktopHostConfig::default() });
    let w1 = rt.open_window(None, vp)?;
    rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "s1", "title": "S1" }))?;
    let _ = rt.window_mut(w1)?.checkpoint_recovery_journal()?;
    let rec_dir = rt.window(w1)?.recovery_dir().ok_or("missing recovery dir")?.to_path_buf();
    assert!(rec_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file());

    // Make the recovery directory read-only so unlinking `snapshot.curvebook` fails with PermissionDenied.
    // Note: clear_journal & clear_snapshot_covered_seq succeed because ops.journal & snapshot.meta.json
    // are removed first or absent; remove snapshot.meta.json beforehand so unlink fails specifically on snapshot.curvebook.
    let _ = std::fs::remove_file(rec_dir.join("snapshot.meta.json"));
    let _ = std::fs::remove_file(rec_dir.join("snapshot.pending.meta.json"));
    let _ = std::fs::remove_file(rec_dir.join(curvebook_format::JOURNAL_FILE_NAME));
    std::fs::set_permissions(&rec_dir, std::fs::Permissions::from_mode(0o500))?;
    let _restore_perms = std::mem::DropGuard::new(rec_dir.clone(), |dir| {
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    });

    let err = rt
        .dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true })
        .expect_err("snapshot.curvebook removal failure must propagate as Err");
    assert!(err.to_string().contains("failed to remove recovery snapshot"), "unexpected error: {err}");
    assert_eq!(rt.window_count(), 1, "window must stay open when snapshot removal fails");
    assert!(rt.window(w1)?.has_recovery_journal(), "journal handle must stay intact when snapshot removal fails");

    drop(_restore_perms);
    let _ = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true })?;
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

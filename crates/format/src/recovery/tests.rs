use super::{
    CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend, JournalLockLease, LazySnapshotDigest, MemoryJournalBackend,
    build_snapshot_marker_record, extract_matching_snapshot_marker,
};
use crate::error::FormatError;

#[test]
fn lazy_snapshot_digest_caches_length_and_crc_across_markers() {
    let snap = b"SNAPSHOT-BYTES-FOR-LAZY-DIGEST";
    let m1 = build_snapshot_marker_record(2, 1, snap).unwrap();
    let m2 = build_snapshot_marker_record(4, 3, snap).unwrap();
    let mut digest = Some(LazySnapshotDigest::new(snap));
    assert!(digest.as_ref().unwrap().digest.is_none());

    let p1 = extract_matching_snapshot_marker(&m1.command_json, &mut digest).unwrap();
    assert_eq!(p1.covered_seq, 1);
    let cached = digest.as_ref().unwrap().digest.unwrap();
    assert_eq!(cached, (snap.len() as u64, crc32fast::hash(snap)));

    let p2 = extract_matching_snapshot_marker(&m2.command_json, &mut digest).unwrap();
    assert_eq!(p2.covered_seq, 3);
    assert_eq!(digest.as_ref().unwrap().digest, Some(cached));
}

#[test]
fn directory_backend_read_snapshot_covered_seq_for_uses_caller_bytes_without_rereading_snapshot() {
    let dir = std::env::temp_dir().join(format!("cb-recovery-snap-for-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut backend = DirectoryJournalBackend::open_dir(&dir).unwrap();
    let snap = b"SNAPSHOT-PAYLOAD-V1";
    backend.write_snapshot_with_seq(snap, 7).unwrap();

    // Remove snapshot file on disk: `read_snapshot_covered_seq_for` must still match metadata
    // against caller-supplied bytes without trying to re-read `snapshot.curvebook`.
    std::fs::remove_file(backend.snapshot_path()).unwrap();
    assert_eq!(backend.read_snapshot_covered_seq_for(snap).unwrap(), Some(7));
    assert_eq!(backend.read_snapshot_covered_seq_for(b"DIFFERENT-PAYLOAD").unwrap(), None);
    assert_eq!(backend.read_snapshot_covered_seq().unwrap(), None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clean_close_and_checkpoint_share_legacy_marker_publication_order() {
    struct LegacyTraceBackend {
        inner: MemoryJournalBackend,
        events: Vec<&'static str>,
        fail_clear: bool,
    }

    impl JournalBackend for LegacyTraceBackend {
        fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
            self.inner.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
            self.events.push("release_lease");
            self.inner.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.events.push("write_snapshot_atomic");
            self.inner.write_snapshot_atomic(bytes)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
            self.inner.read_snapshot()
        }
        fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
            self.events.push("append_journal_line");
            self.inner.append_journal_line(ndjson_line)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
            self.inner.read_journal_bytes()
        }
        fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.inner.replace_journal_bytes_atomic(bytes)
        }
        fn clear_journal(&mut self) -> Result<(), FormatError> {
            self.events.push("clear_journal");
            if self.fail_clear {
                return Err(FormatError::Io(String::from("simulated clear failure")));
            }
            self.inner.clear_journal()
        }
    }

    let backend = LegacyTraceBackend { inner: MemoryJournalBackend::new(), events: Vec::new(), fail_clear: true };
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "w1", 5_000, 1_000).unwrap();
    assert_eq!(journal.record_command(serde_json::json!({"op": "a"})).unwrap(), 1);
    journal.backend_mut().events.clear();

    // Post-publication clear_journal failure on legacy backend appends marker and returns
    // committed outcome with retryable pending cleanup instead of Err.
    let outcome = journal.checkpoint(b"SNAP-1").unwrap();
    assert!(outcome.pending_journal_cleanup && outcome.covered_seq == 1 && !outcome.is_clean());
    assert!(journal.has_pending_journal_cleanup());
    assert_eq!(journal.backend().events, vec!["write_snapshot_atomic", "append_journal_line", "clear_journal"]);
    assert_eq!(journal.next_seq(), 3);

    // Once clear_journal recovers, retry_pending_cleanup clears the covered journal entries.
    journal.backend_mut().fail_clear = false;
    journal.backend_mut().events.clear();
    assert!(journal.retry_pending_cleanup().unwrap());
    assert!(!journal.has_pending_journal_cleanup());
    assert_eq!(journal.backend().events, vec!["clear_journal"]);

    // Clean close on legacy backend publishes snapshot -> marker -> clear_journal -> release_lease.
    journal.backend_mut().events.clear();
    let closed = journal.close_cleanly(b"SNAP-2").unwrap();
    assert_eq!(closed.events, vec!["write_snapshot_atomic", "append_journal_line", "clear_journal", "release_lease"]);
}

#[test]
fn directory_backend_post_publication_metadata_finalize_failure_commits_with_warning() {
    let dir = std::env::temp_dir().join(format!("cb-recovery-post-pub-meta-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut backend = DirectoryJournalBackend::open_dir(&dir).unwrap();
    let snap = b"POST-PUB-SNAPSHOT-BYTES";

    let outcome =
        backend.write_snapshot_with_seq_impl(snap, 11, |_, _, _| Err(FormatError::Io(String::from("simulated rename/sync failure")))).unwrap();
    assert_eq!(outcome.warnings.len(), 1);
    assert_eq!(outcome.warnings[0].kind, "snapshot_metadata_finalize_warning");
    assert_eq!(backend.read_snapshot().unwrap().as_deref(), Some(snap.as_slice()));
    assert_eq!(backend.read_snapshot_covered_seq_for(snap).unwrap(), Some(11));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encode_journal_op_ndjson_line_matches_record_serialization() -> Result<(), FormatError> {
    let cmd = serde_json::json!({
        "command_id": "cell.set",
        "params": { "sheet_id": "s1", "row": 3, "col": 1, "value": "hello \"world\"\nline2" }
    });
    let fast = super::encode_journal_op_ndjson_line(42, &cmd)?;
    let canonical = super::JournalOpRecord::new(42, cmd)?.to_ndjson_line()?;
    assert_eq!(fast, canonical);
    let parsed = super::JournalOpRecord::from_json_str(fast.trim_end())?;
    parsed.verify_crc()?;
    assert_eq!(parsed.seq, 42);
    Ok(())
}

#[cfg(unix)]
#[test]
fn recovery_rejects_symlinks_and_fifos_without_blocking() {
    use std::time::{Duration, Instant};

    let root = std::env::temp_dir().join(format!("cb-recovery-symlink-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    // 1. DirectoryJournalBackend::open_dir rejects symlinked journal dir and symlinked parent.
    let real_dir = root.join("real");
    std::fs::create_dir_all(&real_dir).unwrap();
    let link_dir = root.join("link_dir");
    std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();
    assert!(DirectoryJournalBackend::open_dir(&link_dir).is_err());
    assert!(DirectoryJournalBackend::open_dir(link_dir.join("child")).is_err());

    // 2. read_bounded_lock_bytes and append_journal_line reject FIFOs and symlinks immediately.
    let journal_dir = root.join("journal");
    let mut backend = DirectoryJournalBackend::open_dir(&journal_dir).unwrap();
    let fifo = journal_dir.join("fifo.lock");
    let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success());

    let start = Instant::now();
    assert!(super::read_bounded_lock_bytes(&fifo, 4096).is_err());

    let target = root.join("outside.txt");
    std::fs::write(&target, b"outside").unwrap();
    let link_lock = journal_dir.join("link.lock");
    std::os::unix::fs::symlink(&target, &link_lock).unwrap();
    assert!(super::read_bounded_lock_bytes(&link_lock, 4096).is_err());

    let journal_path = backend.journal_path();
    std::os::unix::fs::symlink(&target, &journal_path).unwrap();
    assert!(backend.append_journal_line("{\"seq\":1}").is_err());
    let _ = std::fs::remove_file(&journal_path);
    let status2 = std::process::Command::new("mkfifo").arg(&journal_path).status().unwrap();
    assert!(status2.success());
    assert!(backend.append_journal_line("{\"seq\":1}").is_err());
    assert!(start.elapsed() < Duration::from_secs(2), "recovery FIFO checks blocked: {:?}", start.elapsed());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn failed_snapshot_write_unlinks_orphan_pending_meta() {
    let dir = std::env::temp_dir().join(format!("cb-recovery-pending-meta-unlink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut backend = DirectoryJournalBackend::open_dir(&dir).unwrap();
    // Plant a directory at `snapshot.curvebook` so writing the snapshot fails before commit.
    std::fs::create_dir(backend.snapshot_path()).unwrap();

    let err = backend.write_snapshot_with_seq(b"SNAPSHOT-FAIL", 5).unwrap_err();
    assert!(matches!(err, FormatError::Io(_)));
    assert!(
        !dir.join(super::SNAPSHOT_PENDING_META_FILE_NAME).exists(),
        "snapshot.pending.meta.json must be unlinked when snapshot write fails before commit"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replay_clears_journal_file_instead_of_leaving_zero_byte_file_when_all_records_covered() {
    let dir = std::env::temp_dir().join(format!("cb-recovery-replay-clear-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let backend = DirectoryJournalBackend::open_dir(&dir).unwrap();
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "w1", 5_000, 1_000).unwrap();
    journal.record_command(serde_json::json!({"op": "a"})).unwrap();
    journal.record_command(serde_json::json!({"op": "b"})).unwrap();
    journal.backend_mut().write_snapshot_with_seq(b"SNAP-SEQ-2", 2).unwrap();
    let journal_path = journal.backend().journal_path();
    assert!(journal_path.exists());
    drop(journal.abandon());

    let reopen_backend = DirectoryJournalBackend::open_dir(&dir).unwrap();
    let (_reopened, report) = CrashRecoveryJournal::open_or_recover(reopen_backend, "w2", 5_000, 10_000).unwrap();
    assert_eq!(report.snapshot.as_deref(), Some(b"SNAP-SEQ-2".as_slice()));
    assert_eq!(report.snapshot_covered_seq, Some(2));
    assert!(report.recovered_commands.is_empty());
    assert!(!journal_path.exists(), "ops.journal must be removed via clear_journal() rather than replaced with a 0-byte file");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn retry_pending_cleanup_compacts_covered_prefix_after_new_commands_appended() {
    struct ToggleFailClearDirBackend {
        inner: DirectoryJournalBackend,
        fail_clear: bool,
    }

    impl JournalBackend for ToggleFailClearDirBackend {
        fn acquire_lease(&mut self, l: &JournalLockLease, t: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.acquire_lease(l, t)
        }
        fn renew_lease(&mut self, l: &JournalLockLease, t: u64) -> Result<(), FormatError> {
            self.inner.renew_lease(l, t)
        }
        fn release_lease(&mut self, o: &str) -> Result<(), FormatError> {
            self.inner.release_lease(o)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, b: &[u8]) -> Result<(), FormatError> {
            self.inner.write_snapshot_atomic(b)
        }
        fn write_snapshot_with_seq(&mut self, b: &[u8], seq: u64) -> Result<(), FormatError> {
            self.inner.write_snapshot_with_seq(b, seq)
        }
        fn write_snapshot_with_seq_outcome(&mut self, b: &[u8], seq: u64) -> Result<super::SnapshotPublishOutcome, FormatError> {
            self.inner.write_snapshot_with_seq_outcome(b, seq)
        }
        fn write_snapshot_with_seq_and_crc_outcome(&mut self, b: &[u8], crc: u32, seq: u64) -> Result<super::SnapshotPublishOutcome, FormatError> {
            self.inner.write_snapshot_with_seq_and_crc_outcome(b, crc, seq)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
            self.inner.read_snapshot()
        }
        fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq()
        }
        fn read_snapshot_covered_seq_for(&self, b: &[u8]) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq_for(b)
        }
        fn read_snapshot_covered_seq_for_crc(&self, b: &[u8], crc: u32) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq_for_crc(b, crc)
        }
        fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
            self.inner.clear_snapshot_covered_seq()
        }
        fn append_journal_line(&mut self, s: &str) -> Result<(), FormatError> {
            self.inner.append_journal_line(s)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
            self.inner.read_journal_bytes()
        }
        fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
            self.inner.open_journal_stream(max_bytes)
        }
        fn replace_journal_bytes_atomic(&mut self, b: &[u8]) -> Result<(), FormatError> {
            self.inner.replace_journal_bytes_atomic(b)
        }
        fn clear_journal(&mut self) -> Result<(), FormatError> {
            if self.fail_clear {
                return Err(FormatError::Io(String::from("simulated clear failure")));
            }
            self.inner.clear_journal()
        }
    }

    let dir = std::env::temp_dir().join(format!("cb-recovery-retry-after-append-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let backend = ToggleFailClearDirBackend { inner: DirectoryJournalBackend::open_dir(&dir).unwrap(), fail_clear: true };
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "w1", 5_000, 1_000).unwrap();
    assert_eq!(journal.record_command(serde_json::json!({"op": "c1"})).unwrap(), 1);
    assert_eq!(journal.record_command(serde_json::json!({"op": "c2"})).unwrap(), 2);

    let outcome = journal.checkpoint(b"SNAP-2").unwrap();
    assert!(outcome.pending_journal_cleanup && journal.has_pending_journal_cleanup());

    // Append a new command while cleanup is still pending.
    assert_eq!(journal.record_command(serde_json::json!({"op": "c3"})).unwrap(), 3);
    assert!(journal.has_pending_journal_cleanup());

    // Now retry_pending_cleanup must compact away c1/c2, keep c3, and clear pending_journal_cleanup!
    journal.backend_mut().fail_clear = false;
    assert!(journal.retry_pending_cleanup().unwrap());
    assert!(!journal.has_pending_journal_cleanup(), "pending_journal_cleanup must not remain stuck after new commands");

    let on_disk = String::from_utf8(journal.backend().read_journal_bytes().unwrap()).unwrap();
    assert!(!on_disk.contains("\"c1\"") && !on_disk.contains("\"c2\""), "covered records must be compacted out: {on_disk}");
    assert!(on_disk.contains("\"c3\""), "uncovered new command must be preserved: {on_disk}");

    // Crash and reopen verifies snapshot + only c3 replay cleanly.
    drop(journal.abandon());
    let (_reopened, rep) = CrashRecoveryJournal::open_or_recover(DirectoryJournalBackend::open_dir(&dir).unwrap(), "w2", 5_000, 10_000).unwrap();
    assert_eq!(rep.snapshot.as_deref(), Some(b"SNAP-2".as_slice()));
    assert_eq!(rep.recovered_seqs, vec![3]);
    assert_eq!(rep.recovered_commands, vec![serde_json::json!({"op": "c3"})]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renew_directory_lease_if_owned_preserves_metadata_and_never_creates_or_resurrects() {
    let dir = std::env::temp_dir().join(format!("cb-recovery-renew-if-owned-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    // 1. Missing directory returns Ok(false) without creating it.
    assert!(!super::renew_directory_lease_if_owned(&dir, "owner-1", 50_000).unwrap());
    assert!(!dir.exists(), "renew_directory_lease_if_owned must not create missing dir");

    // 2. Active lease with document_path is refreshed monotonically while preserving metadata.
    let backend = DirectoryJournalBackend::open_dir(&dir).unwrap();
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "owner-1", 300_000, 10_000).unwrap();
    journal.set_document_path(Some(String::from("/work/project.curvebook")), 10_000).unwrap();
    let before = journal.backend().read_lease().unwrap().unwrap();

    assert!(super::renew_directory_lease_if_owned(&dir, "owner-1", 80_000).unwrap());
    let after = journal.backend().read_lease().unwrap().unwrap();
    assert_eq!(after.acquired_epoch_ms, 80_000);
    assert_eq!(after.document_path, before.document_path);
    assert_eq!(after.host_id, before.host_id);
    assert_eq!(after.ttl_ms, before.ttl_ms);

    // Earlier timestamp never moves acquired_epoch_ms backwards.
    assert!(super::renew_directory_lease_if_owned(&dir, "owner-1", 50_000).unwrap());
    assert_eq!(journal.backend().read_lease().unwrap().unwrap().acquired_epoch_ms, 80_000);

    // 3. Different owner returns Ok(false) without modifying the active lease.
    assert!(!super::renew_directory_lease_if_owned(&dir, "other-owner", 99_000).unwrap());
    assert_eq!(journal.backend().read_lease().unwrap().unwrap().owner_id, "owner-1");
    assert_eq!(journal.backend().read_lease().unwrap().unwrap().acquired_epoch_ms, 80_000);

    // 4. After lease release, returns Ok(false) without resurrecting curvebook.lock.
    journal.release_lease().unwrap();
    assert!(!super::renew_directory_lease_if_owned(&dir, "owner-1", 120_000).unwrap());
    assert!(journal.backend().read_lease().unwrap().is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

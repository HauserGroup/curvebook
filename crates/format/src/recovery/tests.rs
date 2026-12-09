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

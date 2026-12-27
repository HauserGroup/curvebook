//! Crash-recovery journal locking/durability/replay limits, unpacked `.curvebook.d/` directory
//! safety, regular-file/FIFO/symlink guards, and per-format byte caps.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use crate::common::run_with_fifo_watchdog;
use crate::common::{
    TempDirGuard, assert_no_lock_temp_or_evict_leftovers, create_sparse_file, open_dir_journal, sample_audit_project, sample_column_project,
    write_stale_lock,
};
use curvebook_doc::{
    Cell, ColumnDesignHint, ColumnTable, DataSheet, InfoConstant, InfoSheet, ProjectDocument, SheetId, SheetSection, TableArchetype,
};
use curvebook_format::recovery::{
    CURRENT_JOURNAL_VERSION, CrashRecoveryJournal, DirectoryJournalBackend, JOURNAL_FILE_NAME, JournalBackend, JournalLimits, JournalLockLease,
    JournalOpRecord, LOCKFILE_NAME, MAX_JOURNAL_BYTES, MAX_WEB_STORAGE_JSON_BYTES, MemoryJournalBackend, RecoveryReport, SNAPSHOT_FILE_NAME,
    is_dead_same_host_owner, is_lease_reclaimable,
};
use curvebook_format::{
    ArchiveManifest, FormatError, FormatKind, FormatRegistry, ImportOptions, MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES,
    MAX_PREFERENCES_FILE_BYTES, MAX_XML_OPAQUE_BYTES, SheetManifestEntry, load_preferences_file, native_archive_zip_limits, open_project_file,
    open_project_unpacked_dir, open_template_file, save_project_bytes, save_project_unpacked_dir,
};
use curvebook_platform::local_host_fingerprint;
use serde_json::json;

type TestResult = Result<(), Box<dyn Error>>;
const EVICTION_LOCK_FILE_NAME: &str = ".curvebook.lock.evict";
const SNAPSHOT_META_FILE_NAME: &str = "snapshot.meta.json";
const LOCKFILE_CAP_BYTES: u64 = 64 * 1024;

fn run_lock_race<T, F>(dir: &Path, prefix: &'static str, now_ms: u64, on_win: F) -> Result<Vec<(String, T)>, Box<dyn Error>>
where
    T: Send + 'static,
    F: Fn(&CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport, &str) -> Result<T, String> + Send + Sync + 'static,
{
    let thread_count = 8usize;
    let barrier = Arc::new(Barrier::new(thread_count));
    let on_win = Arc::new(on_win);
    let mut handles = Vec::with_capacity(thread_count);
    for idx in 0..thread_count {
        let dir_path = dir.to_path_buf();
        let gate = Arc::clone(&barrier);
        let check = Arc::clone(&on_win);
        handles.push(std::thread::spawn(move || -> Result<Option<(String, T)>, String> {
            let backend = DirectoryJournalBackend::open_dir(dir_path).map_err(|e| e.to_string())?;
            let owner = format!("{prefix}-{idx}");
            gate.wait();
            match CrashRecoveryJournal::open_or_recover(backend, owner.clone(), 60_000, now_ms) {
                Ok((journal, report)) => {
                    let val = check(&journal, report, &owner)?;
                    drop(journal);
                    Ok(Some((owner, val)))
                }
                Err(_) => Ok(None),
            }
        }));
    }
    let mut winners = Vec::new();
    for handle in handles {
        if let Some(winner) = handle.join().map_err(|_| "worker thread panicked during lock race")?? {
            winners.push(winner);
        }
    }
    Ok(winners)
}

struct OrderTrackingBackend {
    inner: DirectoryJournalBackend,
    events: Vec<&'static str>,
    fail_snapshot_sync: bool,
}

impl JournalBackend for OrderTrackingBackend {
    fn acquire_lease(&mut self, l: &JournalLockLease, t: u64) -> Result<Option<JournalLockLease>, FormatError> {
        self.inner.acquire_lease(l, t)
    }
    fn renew_lease(&mut self, l: &JournalLockLease, t: u64) -> Result<(), FormatError> {
        self.inner.renew_lease(l, t)
    }
    fn release_lease(&mut self, o: &str) -> Result<(), FormatError> {
        self.events.push("release_lease");
        self.inner.release_lease(o)
    }
    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
        self.inner.read_lease()
    }
    fn write_snapshot_atomic(&mut self, b: &[u8]) -> Result<(), FormatError> {
        self.events.push("write_snapshot_atomic");
        self.inner.write_snapshot_atomic(b)
    }
    fn write_snapshot_with_seq(&mut self, b: &[u8], seq: u64) -> Result<(), FormatError> {
        self.events.push("write_snapshot_and_sync_dir");
        if self.fail_snapshot_sync {
            return Err(FormatError::Io(String::from("simulated EIO syncing parent directory")));
        }
        self.inner.write_snapshot_with_seq(b, seq)
    }
    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
        self.inner.read_snapshot()
    }
    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        self.inner.read_snapshot_covered_seq()
    }
    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        self.events.push("clear_snapshot_covered_seq");
        self.inner.clear_snapshot_covered_seq()
    }
    fn append_journal_line(&mut self, s: &str) -> Result<(), FormatError> {
        self.events.push("append_journal_line");
        self.inner.append_journal_line(s)
    }
    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
        self.inner.read_journal_bytes()
    }
    fn replace_journal_bytes_atomic(&mut self, b: &[u8]) -> Result<(), FormatError> {
        self.inner.replace_journal_bytes_atomic(b)
    }
    fn clear_journal(&mut self) -> Result<(), FormatError> {
        self.events.push("clear_journal");
        self.inner.clear_journal()
    }
}

#[test]
fn r1_s06_07_concurrent_stale_lock_eviction_has_single_winner() -> TestResult {
    let dir = TempDirGuard::new("stale_race")?;
    write_stale_lock(dir.path(), "crashed-worker", 1_000, 500);

    let winners = run_lock_race(dir.path(), "racer", 2_000, |journal, report, owner| {
        let on_disk = journal.backend().read_lease().map_err(|e| e.to_string())?.ok_or_else(|| String::from("missing lease on disk"))?;
        if on_disk.owner_id != owner {
            return Err(format!("winner `{owner}` saw `{}` on disk immediately after acquire", on_disk.owner_id));
        }
        Ok(report.recovered_from_stale_lock.map(|lease| lease.owner_id))
    })?;

    assert_eq!(winners.len(), 1, "expected exactly 1 winner, got {winners:?}");
    assert_eq!(winners[0].1.as_deref(), Some("crashed-worker"));
    let on_disk = DirectoryJournalBackend::open_dir(dir.path())?.read_lease()?.ok_or("winning lease missing on disk")?;
    assert_eq!(on_disk.owner_id, winners[0].0);
    assert_no_lock_temp_or_evict_leftovers(dir.path());
    Ok(())
}

#[test]
fn r1_s06_07_concurrent_corrupt_lock_reclamation_has_single_winner() -> TestResult {
    let dir = TempDirGuard::new("corrupt_race")?;
    fs::write(dir.child(LOCKFILE_NAME), b"{corrupt_lock\x00\xff")?;

    let winners = run_lock_race(dir.path(), "reclaimer", 5_000, |_journal, report, _owner| {
        if report.recovered_from_stale_lock.is_some() {
            return Err(String::from("corrupt unparsable lockfile should yield recovered_from_stale_lock == None"));
        }
        Ok(report.warnings.iter().filter(|w| w.kind == "corrupt_lockfile").count())
    })?;

    assert_eq!(winners.len(), 1, "expected exactly 1 winner, got {winners:?}");
    assert_eq!(winners[0].1, 1, "expected exactly 1 corrupt_lockfile warning on the winner");
    let on_disk = DirectoryJournalBackend::open_dir(dir.path())?.read_lease()?.ok_or("winning lease missing on disk")?;
    assert_eq!(on_disk.owner_id, winners[0].0);
    assert_no_lock_temp_or_evict_leftovers(dir.path());
    Ok(())
}

#[test]
fn r1_s06_07_renew_and_release_respect_lease_ownership() -> TestResult {
    let dir = TempDirGuard::new("lease_ops")?;
    let (mut journal, _) = open_dir_journal(dir.path(), "owner-a", 1_000, 10_000)?;
    journal.renew_lease(10_800)?;

    assert!(open_dir_journal(dir.path(), "owner-b", 1_000, 11_200).is_err(), "renewed lease should block intruder until renewed expiry");

    let mut releaser = DirectoryJournalBackend::open_dir(dir.path())?;
    assert!(releaser.release_lease("owner-b").is_err(), "wrong owner release must be rejected");
    let bogus_lease = JournalLockLease::new("owner-b", 11_500, 1_000)?;
    assert!(releaser.renew_lease(&bogus_lease, 11_500).is_err(), "wrong owner renew must be rejected");
    let still_held = releaser.read_lease()?.ok_or("wrong owner release removed active lease")?;
    assert_eq!((still_held.owner_id.as_str(), still_held.acquired_epoch_ms), ("owner-a", 10_800));

    let _ = journal.close_cleanly(b"done")?;
    assert!(!dir.child(LOCKFILE_NAME).exists());
    assert_no_lock_temp_or_evict_leftovers(dir.path());
    Ok(())
}

#[test]
fn r1_s06_08_corrupt_and_oversized_lockfiles_are_reclaimed_while_valid_and_future_locks_are_preserved() -> TestResult {
    let corrupt_cases: [(&str, Vec<u8>); 5] = [
        ("invalid_json", b"{not valid json".to_vec()),
        ("empty_file", Vec::new()),
        ("invalid_utf8", vec![0xFF, 0xFE, 0x00, 0x80]),
        ("empty_owner", br#"{"format_version":1,"owner_id":"   ","acquired_epoch_ms":1,"ttl_ms":5000}"#.to_vec()),
        ("oversized_garbage", vec![b' '; 128 * 1024]),
    ];
    for (label, payload) in corrupt_cases {
        let dir = TempDirGuard::new(label)?;
        let prior_rec = JournalOpRecord::new(1, json!({"op": "keep-me"}))?;
        fs::write(dir.child(JOURNAL_FILE_NAME), format!("{}\n", prior_rec.to_ndjson_line()?))?;
        fs::write(dir.child(LOCKFILE_NAME), &payload)?;

        let (journal, report) = open_dir_journal(dir.path(), "rescuer", 60_000, 50_000)?;
        assert!(report.recovered_from_stale_lock.is_none(), "{label}: expected None prior lease");
        assert!(report.warnings.iter().any(|w| w.line == 0 && w.kind == "corrupt_lockfile"), "{label}: missing warning");
        assert_eq!(report.recovered_seqs, vec![1], "{label}: should still replay WAL records");
        assert_eq!(journal.backend().read_lease()?.ok_or("missing lock")?.owner_id, "rescuer");
        let _ = journal.close_cleanly(b"snap")?;
        assert_no_lock_temp_or_evict_leftovers(dir.path());
    }

    // Active valid lock must NOT be reclaimed.
    let active_dir = TempDirGuard::new("active_valid")?;
    write_stale_lock(active_dir.path(), "active-writer", 1_000, 60_000);
    assert!(matches!(open_dir_journal(active_dir.path(), "challenger", 60_000, 2_000), Err(FormatError::LeaseContention { .. })));
    assert_eq!(DirectoryJournalBackend::open_dir(active_dir.path())?.read_lease()?.ok_or("active lock vanished")?.owner_id, "active-writer");

    // Future schema version lockfile fails with UnsupportedSchemaVersion and is preserved.
    let fut_dir = TempDirGuard::new("future_lock")?;
    let future_ver = CURRENT_JOURNAL_VERSION + 7;
    fs::write(fut_dir.child(LOCKFILE_NAME), format!(r#"{{"format_version":{future_ver},"future_only":true}}"#))?;
    assert!(matches!(
        open_dir_journal(fut_dir.path(), "older-client", 60_000, 2_000),
        Err(FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver
    ));
    assert!(fut_dir.child(LOCKFILE_NAME).exists(), "future lockfile must not be deleted");

    // MemoryJournalBackend empty-owner parity.
    let bad_lease_json = r#"{"format_version":1,"lease":{"format_version":1,"owner_id":" ","acquired_epoch_ms":1,"ttl_ms":1000},"snapshot":null,"snapshot_covered_seq":null,"journal_bytes":""}"#;
    assert!(matches!(MemoryJournalBackend::from_web_storage_json(bad_lease_json), Err(FormatError::Json(_))));
    let mut mem = MemoryJournalBackend::new();
    assert!(mem.acquire_lease(&JournalLockLease::new("seed-owner", 1, 1000)?, 1)?.is_none());
    assert!(mem.acquire_lease(&JournalLockLease::new("new-owner", 5_000, 1000)?, 5_000)?.is_some());
    Ok(())
}

#[test]
fn r1_s06_09_web_storage_json_enforces_real_serialized_size_and_supports_20mb_snapshot() -> TestResult {
    let twenty_mb = vec![0xA5u8; 20 * 1024 * 1024];
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(MemoryJournalBackend::new(), "web-tab-1", 60_000, 1_000)?;
    let _ = journal.record_command(json!({"cmd": "draw", "stroke": 42}))?;
    journal.checkpoint(&twenty_mb)?;
    let _ = journal.record_command(json!({"cmd": "draw", "stroke": 43}))?;

    let serialized = journal.abandon().to_web_storage_json()?;
    assert!(serialized.len() <= MAX_WEB_STORAGE_JSON_BYTES);

    let restored = MemoryJournalBackend::from_web_storage_json(&serialized)?;
    assert_eq!(restored.read_snapshot()?.as_deref(), Some(twenty_mb.as_slice()));
    let (_reopened, report) = CrashRecoveryJournal::open_or_recover(restored, "web-tab-2", 60_000, 120_000)?;
    assert_eq!(report.snapshot.as_deref(), Some(twenty_mb.as_slice()));
    assert_eq!(report.recovered_commands, vec![json!({"cmd": "draw", "stroke": 43})]);

    // Real serialized JSON exceeding 64 MiB rejected on export & import.
    let mut oversized_backend = MemoryJournalBackend::new();
    oversized_backend.write_snapshot_atomic(&vec![0x5Au8; 49 * 1024 * 1024])?;
    assert!(matches!(oversized_backend.to_web_storage_json(), Err(FormatError::Io(_))));

    let raw_oversized_json = format!(
        r#"{{"format_version":1,"lease":null,"snapshot":[0],"snapshot_covered_seq":null,"journal_bytes":"{}"}}"#,
        "A".repeat(MAX_WEB_STORAGE_JSON_BYTES)
    );
    assert!(raw_oversized_json.len() > MAX_WEB_STORAGE_JSON_BYTES);
    assert!(matches!(MemoryJournalBackend::from_web_storage_json(&raw_oversized_json), Err(FormatError::Io(_))));

    // Legacy integer-array byte encoding remains readable.
    let legacy_json = r#"{"format_version":1,"lease":null,"snapshot":[1,2,3,4],"snapshot_covered_seq":null,"journal_bytes":[]}"#;
    assert_eq!(MemoryJournalBackend::from_web_storage_json(legacy_json)?.read_snapshot()?.as_deref(), Some(&[1u8, 2, 3, 4][..]));
    Ok(())
}

#[test]
fn r1_s06_14_bounded_replay_and_append_enforce_bytes_line_and_record_limits() -> TestResult {
    // 1. Default 32 MiB limit rejects sparse >32 MiB ops.journal and cleans up acquired lock.
    let sparse_dir = TempDirGuard::new("sparse_huge_wal")?;
    create_sparse_file(&sparse_dir.child(JOURNAL_FILE_NAME), (MAX_JOURNAL_BYTES as u64).saturating_add(1))?;
    assert!(matches!(open_dir_journal(sparse_dir.path(), "reader", 60_000, 1_000), Err(FormatError::JournalLimitExceeded { .. })));
    assert!(!sparse_dir.child(LOCKFILE_NAME).exists(), "failed replay must clean up newly acquired lock");

    // 2-5. Bounded replay rejections across line size, valid count, corrupt flood, and blank-line flood.
    let oversized_line = format!("{}\n", JournalOpRecord::new(1, json!({"payload": "X".repeat(600)}))?.to_ndjson_line()?);
    let mut six_valid = String::new();
    for seq in 1..=6u64 {
        six_valid.push_str(&JournalOpRecord::new(seq, json!({"i": seq}))?.to_ndjson_line()?);
        six_valid.push('\n');
    }
    let replay_cases = [
        ("oversized_line", oversized_line, JournalLimits { max_bytes: 1024 * 1024, max_line_bytes: 256, max_records: 100 }),
        ("too_many_records", six_valid, JournalLimits { max_bytes: 1024 * 1024, max_line_bytes: 4096, max_records: 5 }),
        ("corrupt_line_flood", "not-json\n".repeat(6), JournalLimits { max_bytes: 1024 * 1024, max_line_bytes: 4096, max_records: 5 }),
        ("blank_line_flood", "\n".repeat(2 * 4 + 1025), JournalLimits { max_bytes: 1024 * 1024, max_line_bytes: 4096, max_records: 2 }),
    ];
    for (label, content, limits) in replay_cases {
        let dir = TempDirGuard::new(label)?;
        let mut f = OpenOptions::new().create(true).write(true).truncate(true).open(dir.child(JOURNAL_FILE_NAME))?;
        f.write_all(content.as_bytes())?;
        drop(f);
        let backend = DirectoryJournalBackend::open_dir(dir.path())?;
        assert!(
            matches!(
                CrashRecoveryJournal::open_or_recover_with_limits(backend, "reader", 60_000, 1_000, limits),
                Err(FormatError::JournalLimitExceeded { .. })
            ),
            "{label}: expected FormatError::JournalLimitExceeded"
        );
        assert!(!dir.child(LOCKFILE_NAME).exists(), "{label}: lock should be released on failure");
    }

    // 6. Live session record_command enforces limits and resets cleanly after checkpoint().
    let live_dir = TempDirGuard::new("live_limits")?;
    let limits = JournalLimits { max_bytes: 4096, max_line_bytes: 256, max_records: 3 };
    let (mut journal, _) =
        CrashRecoveryJournal::open_or_recover_with_limits(DirectoryJournalBackend::open_dir(live_dir.path())?, "writer", 60_000, 1_000, limits)?;
    assert_eq!(journal.limits(), limits);
    assert!(journal.record_command(json!({"big": "Z".repeat(300)})).is_err());
    for seq in 1..=3u64 {
        assert_eq!(journal.record_command(json!({"n": seq}))?, seq);
    }
    assert!(journal.record_command(json!({"n": 4})).is_err(), "4th command must hit max_records=3");
    journal.checkpoint(b"checkpoint-bytes")?;
    assert_eq!(journal.record_command(json!({"n": 4}))?, 4);
    let _ = journal.close_cleanly(b"final-snap")?;

    // 7. MemoryJournalBackend enforces bounded replay identically.
    let mut mem = MemoryJournalBackend::new();
    let lines =
        format!("{}\n{}\n", JournalOpRecord::new(1, json!({"k": 1}))?.to_ndjson_line()?, JournalOpRecord::new(2, json!({"k": 2}))?.to_ndjson_line()?);
    mem.replace_journal_bytes_atomic(lines.as_bytes())?;
    let tight = JournalLimits { max_bytes: 1024 * 1024, max_line_bytes: 4096, max_records: 1 };
    assert!(matches!(
        CrashRecoveryJournal::open_or_recover_with_limits(mem, "mem-reader", 60_000, 1_000, tight),
        Err(FormatError::JournalLimitExceeded { .. })
    ));
    let mut mem_bytes = MemoryJournalBackend::new();
    mem_bytes.replace_journal_bytes_atomic(lines.as_bytes())?;
    let tight_bytes = JournalLimits { max_bytes: 8, max_line_bytes: 4096, max_records: 10 };
    assert!(matches!(
        CrashRecoveryJournal::open_or_recover_with_limits(mem_bytes, "mem-reader", 60_000, 1_000, tight_bytes),
        Err(FormatError::JournalLimitExceeded { .. })
    ));
    Ok(())
}

#[test]
fn fa_sec04_02_oversized_and_corrupt_evict_locks_are_reclaimed_without_self_restore() -> TestResult {
    enum Payload {
        Bytes(Vec<u8>),
        Sparse(u64),
    }
    for (label, stale_owner, rescuer, payload) in [
        ("evict-70k", "crashed-owner", "rescuer-70k", Payload::Bytes(vec![b'X'; 70_000])),
        ("evict-4g", "crashed-sparse", "rescuer-4g", Payload::Sparse(4_u64 * 1024 * 1024 * 1024)),
        ("evict-corrupt", "crashed-corrupt-evict", "rescuer-corrupt", Payload::Bytes(b"{malformed-evict-guard".to_vec())),
    ] {
        let dir = TempDirGuard::new(label)?;
        write_stale_lock(dir.path(), stale_owner, 1_000, 500);
        match payload {
            Payload::Bytes(b) => fs::write(dir.child(EVICTION_LOCK_FILE_NAME), b)?,
            Payload::Sparse(sz) => create_sparse_file(&dir.child(EVICTION_LOCK_FILE_NAME), sz)?,
        }
        let (journal, report) = open_dir_journal(dir.path(), rescuer, 60_000, 10_000)?;
        assert_eq!(
            (report.recovered_from_stale_lock.as_ref().map(|l| l.owner_id.as_str()), journal.lease().owner_id.as_str()),
            (Some(stale_owner), rescuer),
            "{label}"
        );
        assert!(!dir.child(EVICTION_LOCK_FILE_NAME).exists(), "{label}");
        let _ = journal.close_cleanly(b"ok")?;
        assert_no_lock_temp_or_evict_leftovers(dir.path());
    }

    let dir = TempDirGuard::new("evict-live")?;
    write_stale_lock(dir.path(), "crashed-wait", 1_000, 500);
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let live_guard = json!({ "owner_id": "remote-active-evictor", "acquired_wall_ms": now_ms.saturating_add(5_000), "ttl_ms": 60_000_u64, "nonce": 42_u64, "host_id": "remote-host-fingerprint-xyz" });
    fs::write(dir.child(EVICTION_LOCK_FILE_NAME), serde_json::to_vec(&live_guard)?)?;
    assert!(matches!(open_dir_journal(dir.path(), "challenger", 60_000, 10_000), Err(FormatError::LeaseContention { .. })));
    assert!(dir.child(EVICTION_LOCK_FILE_NAME).exists());
    Ok(())
}

#[test]
fn fa_sec04_03_directory_backend_rejects_oversized_snapshot_and_snapshot_meta() -> TestResult {
    let dir_snap = TempDirGuard::new("oversized-snap")?;
    create_sparse_file(&dir_snap.child(SNAPSHOT_FILE_NAME), (MAX_ARCHIVE_FILE_BYTES as u64).saturating_add(1))?;
    let backend = DirectoryJournalBackend::open_dir(dir_snap.path())?;
    assert!(matches!(backend.read_snapshot(), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_ARCHIVE_FILE_BYTES));
    assert!(
        matches!(CrashRecoveryJournal::open_or_recover(backend, "reader", 60_000, 1_000), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_ARCHIVE_FILE_BYTES)
    );
    assert!(!dir_snap.child(LOCKFILE_NAME).exists());

    let dir_meta = TempDirGuard::new("oversized-snap-meta")?;
    create_sparse_file(&dir_meta.child(SNAPSHOT_META_FILE_NAME), LOCKFILE_CAP_BYTES.saturating_add(1))?;
    assert!(
        matches!(DirectoryJournalBackend::open_dir(dir_meta.path())?.read_snapshot_covered_seq_for(b"snap-bytes"), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == LOCKFILE_CAP_BYTES as usize)
    );

    let dir_wal = TempDirGuard::new("oversized-journal-direct")?;
    create_sparse_file(&dir_wal.child(JOURNAL_FILE_NAME), (MAX_JOURNAL_BYTES as u64).saturating_add(1))?;
    assert!(
        matches!(DirectoryJournalBackend::open_dir(dir_wal.path())?.read_journal_bytes(), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_JOURNAL_BYTES)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn fa_sec04_03_directory_backend_rejects_symlinks_and_directories() -> TestResult {
    use std::os::unix::fs::symlink;

    let root = TempDirGuard::new("symlinks-dirs")?;
    let outside = root.child("outside_secret.txt");
    fs::write(&outside, b"SECRET_OUTSIDE_CONTENT")?;

    let mk = |sub: &str, name: &str, target: &Path| -> std::io::Result<std::path::PathBuf> {
        let d = root.child(sub);
        fs::create_dir_all(&d)?;
        symlink(target, d.join(name))?;
        Ok(d)
    };

    let jdir_snap = mk("sym_snap", SNAPSHOT_FILE_NAME, &outside)?;
    let mut b_snap = DirectoryJournalBackend::open_dir(&jdir_snap)?;
    assert!(matches!(b_snap.read_snapshot(), Err(FormatError::Io(_))) && matches!(b_snap.write_snapshot_atomic(b"NEW"), Err(FormatError::Io(_))));
    assert!(
        matches!(CrashRecoveryJournal::open_or_recover(b_snap, "w1", 60_000, 1_000), Err(FormatError::Io(_)))
            && !jdir_snap.join(LOCKFILE_NAME).exists()
    );

    for (sub, target) in [("sym_snap_dangling", root.child("does_not_exist.dat")), ("sym_snap_zero", Path::new("/dev/zero").to_path_buf())] {
        if sub == "sym_snap_zero" && !target.exists() {
            continue;
        }
        assert!(
            matches!(DirectoryJournalBackend::open_dir(&mk(sub, SNAPSHOT_FILE_NAME, &target)?)?.read_snapshot(), Err(FormatError::Io(_))),
            "{sub}"
        );
    }

    let jdir_wal = mk("sym_wal", JOURNAL_FILE_NAME, &outside)?;
    let mut b_wal = DirectoryJournalBackend::open_dir(&jdir_wal)?;
    assert!(matches!(b_wal.read_journal_bytes(), Err(FormatError::Io(_))) && matches!(b_wal.append_journal_line("{}"), Err(FormatError::Io(_))));
    assert!(matches!(CrashRecoveryJournal::open_or_recover(b_wal, "w2", 60_000, 1_000), Err(FormatError::Io(_))));

    let jdir_lock = mk("sym_lock", LOCKFILE_NAME, &outside)?;
    let b_lock = DirectoryJournalBackend::open_dir(&jdir_lock)?;
    assert!(
        matches!(b_lock.read_lease(), Err(FormatError::Io(_)))
            && matches!(CrashRecoveryJournal::open_or_recover(b_lock, "w3", 60_000, 1_000), Err(FormatError::Io(_)))
    );

    let jdir_evict = mk("sym_evict", EVICTION_LOCK_FILE_NAME, &outside)?;
    write_stale_lock(&jdir_evict, "stale", 1_000, 500);
    assert!(matches!(open_dir_journal(&jdir_evict, "w4", 60_000, 10_000), Err(FormatError::Io(_))));
    assert_eq!(fs::read(&outside)?, b"SECRET_OUTSIDE_CONTENT");

    let jdir_meta = mk("sym_meta", SNAPSHOT_META_FILE_NAME, &outside)?;
    assert!(matches!(DirectoryJournalBackend::open_dir(&jdir_meta)?.read_snapshot_covered_seq_for(b"snap"), Err(FormatError::Io(_))));

    for name in [SNAPSHOT_FILE_NAME, JOURNAL_FILE_NAME, LOCKFILE_NAME] {
        let jdir = root.child(&format!("dir_{name}"));
        fs::create_dir_all(jdir.join(name))?;
        assert!(matches!(open_dir_journal(&jdir, "w5", 60_000, 1_000), Err(FormatError::Io(_))), "{name}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn fa_sec04_03_directory_backend_rejects_fifos_without_blocking() -> TestResult {
    type FifoCheck = fn(&Path) -> Result<(), String>;
    let cases: [(&str, &str, bool, FifoCheck); 5] = [
        ("fifo-lock", LOCKFILE_NAME, false, |d| {
            let b = DirectoryJournalBackend::open_dir(d).map_err(|e| e.to_string())?;
            if !matches!(b.read_lease(), Err(FormatError::Io(_)))
                || !matches!(CrashRecoveryJournal::open_or_recover(b, "w", 60_000, 1_000), Err(FormatError::Io(_)))
            {
                return Err(String::from("lock FIFO accepted"));
            }
            Ok(())
        }),
        ("fifo-evict", EVICTION_LOCK_FILE_NAME, true, |d| {
            if !matches!(open_dir_journal(d, "w", 60_000, 10_000), Err(FormatError::Io(_))) {
                return Err(String::from("evict FIFO accepted"));
            }
            Ok(())
        }),
        ("fifo-wal", JOURNAL_FILE_NAME, false, |d| {
            let mut b = DirectoryJournalBackend::open_dir(d).map_err(|e| e.to_string())?;
            if !matches!(b.read_journal_bytes(), Err(FormatError::Io(_)))
                || !matches!(b.append_journal_line("{}"), Err(FormatError::Io(_)))
                || !matches!(CrashRecoveryJournal::open_or_recover(b, "w", 60_000, 1_000), Err(FormatError::Io(_)))
            {
                return Err(String::from("WAL FIFO accepted"));
            }
            Ok(())
        }),
        ("fifo-snap", SNAPSHOT_FILE_NAME, false, |d| {
            let b = DirectoryJournalBackend::open_dir(d).map_err(|e| e.to_string())?;
            if !matches!(b.read_snapshot(), Err(FormatError::Io(_)))
                || !matches!(CrashRecoveryJournal::open_or_recover(b, "w", 60_000, 1_000), Err(FormatError::Io(_)))
            {
                return Err(String::from("snapshot FIFO accepted"));
            }
            Ok(())
        }),
        ("fifo-snap-meta", SNAPSHOT_META_FILE_NAME, false, |d| {
            let b = DirectoryJournalBackend::open_dir(d).map_err(|e| e.to_string())?;
            if !matches!(b.read_snapshot_covered_seq_for(b"snap"), Err(FormatError::Io(_))) {
                return Err(String::from("meta FIFO accepted"));
            }
            Ok(())
        }),
    ];
    for (label, fname, seed_stale, check) in cases {
        let dir = TempDirGuard::new(label)?;
        if seed_stale {
            write_stale_lock(dir.path(), "stale", 1_000, 500);
        }
        let fifo = dir.child(fname);
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status()?.success());
        let dir_path = dir.path().to_path_buf();
        run_with_fifo_watchdog(&fifo, fname, move || check(&dir_path))?;
    }
    Ok(())
}

#[test]
fn fa_sec04_14_recovery_journal_rewrite_has_no_duplicate_trailing_newline() {
    let dir = TempDirGuard::new("journal_nl").unwrap();
    {
        let (mut journal, _) = open_dir_journal(dir.path(), "w1", 60_000, 1_000).unwrap();
        journal.record_command(json!({"op": "noop", "v": 1})).unwrap();
    }
    let journal_path = dir.child(JOURNAL_FILE_NAME);
    {
        OpenOptions::new().append(true).open(&journal_path).unwrap().write_all(b"{\"format_version\":1,\"seq\":2,\"torn").unwrap();
    }

    let (mut reopened, report) = open_dir_journal(dir.path(), "w2", 60_000, 65_000).unwrap();
    assert_eq!(report.discarded_corrupt_tail_lines, 1);
    let after = fs::read_to_string(&journal_path).unwrap();
    assert!(!after.contains("\n\n") && after.ends_with('\n') && after.lines().count() == 1, "{after:?}");

    reopened.record_command(json!({"op": "noop", "v": 2})).unwrap();
    drop(reopened);
    let (_, report2) = open_dir_journal(dir.path(), "w3", 60_000, 130_000).unwrap();
    assert!(report2.discarded_corrupt_tail_lines == 0 && report2.warnings.is_empty());
}

#[test]
fn rv_08_checkpoint_syncs_parent_dir_before_clear_journal_and_aborts_on_sync_failure() -> TestResult {
    let dir = TempDirGuard::new("rv08")?;
    let snap_bytes = save_project_bytes(&sample_column_project("Checkpoint Durability"))?;

    let backend = OrderTrackingBackend { inner: DirectoryJournalBackend::open_dir(dir.path())?, events: Vec::new(), fail_snapshot_sync: true };
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "rv08-writer", 30_000, 1_000)?;
    journal.record_command(json!({ "command_id": "project.new", "params": { "title": "After" } }))?;
    journal.backend_mut().events.clear();

    assert!(journal.checkpoint(&snap_bytes).unwrap_err().to_string().contains("simulated EIO"));
    assert_eq!(journal.backend().events, vec!["write_snapshot_and_sync_dir"]);
    assert!(dir.child(JOURNAL_FILE_NAME).exists());

    journal.backend_mut().fail_snapshot_sync = false;
    journal.backend_mut().events.clear();
    journal.checkpoint(&snap_bytes)?;
    assert_eq!(journal.backend().events, vec!["write_snapshot_and_sync_dir", "clear_journal"]);
    assert!(!dir.child(JOURNAL_FILE_NAME).exists());

    let _ = journal.close_cleanly(&snap_bytes)?;
    assert!(!dir.child(LOCKFILE_NAME).exists());
    Ok(())
}

#[test]
fn rv_09_lease_pid_reclaim_requires_matching_host_fingerprint() -> TestResult {
    let local_fp = local_host_fingerprint().ok_or("expected native host fingerprint")?;
    let dead_pid_owner = "curvebook-pid-999999999";

    let remote_lease = JournalLockLease::new(dead_pid_owner, 10_000, 60_000)?.with_host_id(Some(String::from("linux:x86_64:other-shared-nfs-host")));
    let legacy_lease = JournalLockLease::new(dead_pid_owner, 10_000, 60_000)?.with_host_id(None);
    for (label, lease) in [("remote", &remote_lease), ("legacy", &legacy_lease)] {
        assert!(!is_dead_same_host_owner(&lease.owner_id, lease.host_id.as_deref()), "{label}");
        assert!(!is_lease_reclaimable(lease, 20_000), "{label} must not reclaim before TTL");
        assert!(is_lease_reclaimable(lease, 70_000), "{label} must reclaim after TTL");
    }

    let dir = TempDirGuard::new("rv09")?;
    let _ = DirectoryJournalBackend::open_dir(dir.path())?;
    fs::write(dir.child(LOCKFILE_NAME), serde_json::to_vec(&remote_lease)?)?;
    assert!(open_dir_journal(dir.path(), "local-writer", 30_000, 20_000).unwrap_err().to_string().contains("actively held"));

    let (reclaimed, ttl_report) = open_dir_journal(dir.path(), "local-writer", 30_000, 70_001)?;
    assert_eq!((ttl_report.recovered_from_stale_lock, reclaimed.lease().host_id.as_deref()), (Some(remote_lease), Some(local_fp.as_str())));
    let _ = reclaimed.close_cleanly(b"SNAP")?;

    #[cfg(unix)]
    {
        let same_host_dead = JournalLockLease::new(dead_pid_owner, 10_000, 60_000)?;
        assert_eq!(same_host_dead.host_id.as_deref(), Some(local_fp.as_str()));
        assert!(is_dead_same_host_owner(&same_host_dead.owner_id, same_host_dead.host_id.as_deref()));
        assert!(is_lease_reclaimable(&same_host_dead, 20_000));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn r1_x1_03_format_readers_reject_fifo_symlink_and_devices_without_blocking() -> TestResult {
    let dir = TempDirGuard::new("fifo")?;
    let fifo = dir.child("pipe.dat");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status()?.success());
    let link = dir.child("pipe_link.dat");
    std::os::unix::fs::symlink(&fifo, &link)?;

    for (label, target) in [("fifo", &fifo), ("symlink_to_fifo", &link)] {
        let owned = target.clone();
        run_with_fifo_watchdog(&fifo, label, move || {
            let mut results = vec![open_project_file(&owned).is_err(), open_template_file(&owned).is_err(), load_preferences_file(&owned).is_err()];
            let reg = FormatRegistry::default_registry();
            for fmt_id in ["curvebook", "cbtemplate", "prism", "pzfx", "csv", "tsv"] {
                if let Some(imp) = reg.importer_by_format(fmt_id) {
                    results.push(imp.import_path(&owned, &ImportOptions::default()).is_err());
                }
            }
            if results.iter().all(|ok| *ok) { Ok(()) } else { Err(format!("{label}: at least one format reader accepted non-regular file")) }
        })?;
    }

    let subdir = dir.child("folder");
    fs::create_dir_all(&subdir)?;
    for target in [&subdir, Path::new("/dev/zero")] {
        if !target.exists() {
            continue;
        }
        assert!(matches!(open_project_file(target), Err(FormatError::Io(_))), "open_project_file accepted {}", target.display());
        assert!(matches!(load_preferences_file(target), Err(FormatError::Io(_))), "load_preferences_file accepted {}", target.display());
    }
    assert!(matches!(open_template_file(&subdir), Err(FormatError::Io(_))));
    Ok(())
}

#[test]
fn r1_x1_03_format_readers_enforce_per_format_caps_before_allocation() -> TestResult {
    let dir = TempDirGuard::new("oversized")?;
    let reg = FormatRegistry::default_registry();

    type PathCheck = fn(&Path) -> bool;
    let direct_cases: [(&str, usize, PathCheck); 3] = [
        (
            "big.curvebook",
            MAX_ARCHIVE_FILE_BYTES,
            |p| matches!(open_project_file(p), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_ARCHIVE_FILE_BYTES),
        ),
        (
            "big.cbtemplate",
            MAX_ARCHIVE_FILE_BYTES,
            |p| matches!(open_template_file(p), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_ARCHIVE_FILE_BYTES),
        ),
        (
            "prefs.json",
            MAX_PREFERENCES_FILE_BYTES,
            |p| matches!(load_preferences_file(p), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_PREFERENCES_FILE_BYTES),
        ),
    ];
    for (name, cap, check) in direct_cases {
        let p = dir.child(name);
        create_sparse_file(&p, (cap as u64).saturating_add(1))?;
        assert!(check(&p), "direct reader for {name} did not enforce FileTooLarge({cap})");
    }

    let importer_cases: [(&str, &str, usize); 6] = [
        ("curvebook", "a.curvebook", MAX_ARCHIVE_FILE_BYTES),
        ("cbtemplate", "b.cbtemplate", MAX_ARCHIVE_FILE_BYTES),
        ("prism", "c.prism", curvebook_format::MAX_EXTERNAL_ARCHIVE_FILE_BYTES),
        ("pzfx", "d.pzfx", MAX_XML_OPAQUE_BYTES),
        ("csv", "e.csv", MAX_CSV_FILE_BYTES),
        ("tsv", "f.tsv", MAX_CSV_FILE_BYTES),
    ];
    for (fmt_id, name, expected_cap) in importer_cases {
        let p = dir.child(name);
        create_sparse_file(&p, (expected_cap as u64).saturating_add(1))?;
        let importer = reg.importer_by_format(fmt_id).ok_or_else(|| format!("missing importer {fmt_id}"))?;
        let res = importer.import_path(&p, &ImportOptions::default());
        assert!(
            matches!(res, Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == expected_cap),
            "importer {fmt_id} did not enforce FileTooLarge({expected_cap}): {res:?}"
        );
    }
    Ok(())
}

#[test]
fn r2_s06_01_unpacked_dir_preserves_untracked_files_and_rejects_untrusted_csv_paths() -> TestResult {
    let dir = TempDirGuard::new("prune")?;
    let proj_dir = dir.child("study.curvebook.d");
    let mut doc = sample_audit_project();
    save_project_unpacked_dir(&doc, &proj_dir)?;

    fs::create_dir_all(proj_dir.join(".git"))?;
    fs::write(proj_dir.join(".git/HEAD"), b"ref: refs/heads/main\n")?;
    fs::write(proj_dir.join("README.md"), b"keep readme\n")?;
    fs::write(proj_dir.join("sheets/notes.txt"), b"keep researcher notes\n")?;

    let mut manifest: ArchiveManifest = serde_json::from_slice(&fs::read(proj_dir.join("manifest.json"))?)?;
    for (id, path) in [("poison-git", ".git/HEAD"), ("poison-readme", "README.md")] {
        manifest.sheets.push(SheetManifestEntry {
            id: SheetId::new(id),
            section: SheetSection::Data,
            title: String::from(id),
            csv_path: Some(String::from(path)),
            crc32: Some(0),
        });
    }
    fs::write(proj_dir.join("manifest.json"), serde_json::to_vec_pretty(&manifest)?)?;
    assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::UnsafePath { .. })));

    doc.result_sheets.clear();
    doc.data_sheets.clear();
    doc.checkpoints.clear();
    doc.active_sheet_id = None;
    doc.family_anchor_sheet_id = None;
    save_project_unpacked_dir(&doc, &proj_dir)?;
    assert_eq!(
        (
            fs::read(proj_dir.join(".git/HEAD"))?.as_slice(),
            fs::read(proj_dir.join("README.md"))?.as_slice(),
            fs::read(proj_dir.join("sheets/notes.txt"))?.as_slice()
        ),
        (b"ref: refs/heads/main\n".as_slice(), b"keep readme\n".as_slice(), b"keep researcher notes\n".as_slice())
    );
    assert!(!proj_dir.join("sheets/sheet-a.csv").exists());
    Ok(())
}

#[test]
fn r2_s06_02_registry_distinguishes_unpacked_project_dirs_from_arbitrary_dirs() -> TestResult {
    let dir = TempDirGuard::new("registry-dir")?;
    let reg = FormatRegistry::default_registry();
    for name in ["workspace", "not_a_project.curvebook", "export.json"] {
        let p = dir.child(name);
        fs::create_dir_all(&p)?;
        assert!(reg.importer_for_path(&p).is_none() && reg.exporter_for_path(&p).is_none(), "{name}");
    }
    let empty_d = dir.child("fresh.curvebook.d");
    fs::create_dir_all(&empty_d)?;
    assert_eq!(reg.exporter_for_path(&empty_d).unwrap().descriptor().kind, FormatKind::ProjectDir);

    let valid_dot_dir = dir.child("study.curvebook");
    save_project_unpacked_dir(&sample_audit_project(), &valid_dot_dir)?;
    assert_eq!(
        (reg.importer_for_path(&valid_dot_dir).unwrap().descriptor().kind, reg.exporter_for_path(&valid_dot_dir).unwrap().descriptor().kind),
        (FormatKind::ProjectDir, FormatKind::ProjectDir)
    );
    let imported = reg.importer_for_path(&valid_dot_dir).unwrap().import_path(&valid_dot_dir, &Default::default())?.into_document();
    assert_eq!(imported.as_ref().map(|d| d.title.as_str()), Some("R2 Audit Study"));
    Ok(())
}

#[test]
fn r2_s06_04_unpacked_save_rejects_dir_conflicts_and_preserves_crc_consistency() -> TestResult {
    let mut dir = TempDirGuard::new("unpacked-tx")?;
    let proj_dir = dir.child("tx.curvebook.d");
    let doc_v1 = sample_audit_project();
    save_project_unpacked_dir(&doc_v1, &proj_dir)?;

    let mut doc_v2 = doc_v1.clone();
    doc_v2.title = String::from("V2 Should Abort Cleanly");
    let mut col2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1)?;
    col2.data_sets[0].cells[0] = vec![Cell::number(42.0)];
    doc_v2.add_data_sheet(DataSheet::new("sheet-b", "Cohort B", TableArchetype::Column(col2))?)?;
    fs::create_dir_all(proj_dir.join("sheets/sheet-b.csv"))?;
    assert!(save_project_unpacked_dir(&doc_v2, &proj_dir).is_err() && open_project_unpacked_dir(&proj_dir)? == doc_v1);
    fs::remove_dir_all(proj_dir.join("sheets/sheet-b.csv"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let sheets_dir = proj_dir.join("sheets");
        dir.track_chmod_restore(sheets_dir.clone());
        fs::set_permissions(&sheets_dir, fs::Permissions::from_mode(0o555))?;
        let res = save_project_unpacked_dir(&doc_v2, &proj_dir);
        let _ = fs::set_permissions(&sheets_dir, fs::Permissions::from_mode(0o755));
        if res.is_err() {
            assert_eq!(open_project_unpacked_dir(&proj_dir)?, doc_v1);
        } else {
            // Running with privileges that bypass 0o555 (e.g. root): save succeeded, so the
            // reopened project must reflect the new doc_v2 rather than silently keeping doc_v1 (`CB-1959`).
            assert_eq!(open_project_unpacked_dir(&proj_dir)?, doc_v2);
        }
    }
    Ok(())
}

#[test]
fn r2_s06_05_unpacked_save_enforces_zip_limits_matching_reopen() -> TestResult {
    let dir = TempDirGuard::new("ziplimits")?;
    let proj_dir = dir.child("limits.curvebook.d");
    let base_doc = sample_audit_project();
    save_project_unpacked_dir(&base_doc, &proj_dir)?;

    let mut big_doc = ProjectDocument::new("Oversized")?;
    let huge_val = "x".repeat(curvebook_doc::info::MAX_INFO_CONSTANT_TEXT_BYTES);
    let per_sheet =
        (usize::try_from(MAX_ARCHIVE_ENTRY_BYTES / (curvebook_doc::info::MAX_INFO_CONSTANT_TEXT_BYTES as u64)).unwrap_or(usize::MAX) / 2) + 64;
    for s in 0..2 {
        let mut info = InfoSheet::new_preseeded(format!("info-big-{s}"), format!("Big Constants {s}"))?;
        info.constants.extend((0..per_sheet).map(|i| InfoConstant {
            name: format!("k{i:04}"),
            value: curvebook_doc::ConstantValue::Text(huge_val.clone()),
            units: None,
        }));
        big_doc.add_info_sheet(info)?;
    }

    assert!(matches!(save_project_unpacked_dir(&big_doc, &proj_dir), Err(FormatError::ZipBomb { .. })));
    assert!(matches!(save_project_bytes(&big_doc), Err(FormatError::ZipBomb { .. })));
    assert!(serde_json::to_vec(&big_doc)?.len() as u64 > MAX_ARCHIVE_ENTRY_BYTES);
    assert_eq!(
        (open_project_unpacked_dir(&proj_dir)?, native_archive_zip_limits().max_entry_uncompressed_bytes),
        (base_doc, MAX_ARCHIVE_ENTRY_BYTES)
    );
    Ok(())
}

#[test]
fn r2_s06_06_unique_sheet_csv_path_handles_case_collisions_long_ids_and_reserved_names() -> TestResult {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
        "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let dir = TempDirGuard::new("csv-names")?;
    let proj_dir = dir.child("portable.curvebook.d");
    let mut doc = ProjectDocument::new("Portable Names")?;

    let long_id = "L".repeat(300);
    for (idx, raw_id) in ["WT", "wt", "Wt", "CON", "con", "prn", "Aux", "nul", "COM1", "lpt9", long_id.as_str()].iter().enumerate() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1)?;
        col.data_sets[0].cells[0] = vec![Cell::number((idx + 1) as f64)];
        doc.add_data_sheet(DataSheet::new(*raw_id, format!("Sheet {idx}"), TableArchetype::Column(col))?)?;
    }

    save_project_unpacked_dir(&doc, &proj_dir)?;
    let manifest: ArchiveManifest = serde_json::from_slice(&fs::read(proj_dir.join("manifest.json"))?)?;
    let mut lower_paths = BTreeSet::new();
    for csv_path in manifest.sheets.iter().filter_map(|e| e.csv_path.as_deref()) {
        assert!(lower_paths.insert(csv_path.to_ascii_lowercase()), "case collision in {csv_path}");
        let fname = Path::new(csv_path).file_name().and_then(|s| s.to_str()).unwrap();
        let stem = fname.strip_suffix(".csv").unwrap();
        assert!(fname.len() <= 96 && !RESERVED.contains(&stem.to_ascii_uppercase().as_str()), "bad name: {fname}");
    }
    assert_eq!(open_project_unpacked_dir(&proj_dir)?, doc);
    Ok(())
}

#[test]
fn r2_s06_07_journal_lock_waits_for_fresh_empty_in_flight_lockfile() -> TestResult {
    let dir = TempDirGuard::new("lock-race")?;
    let lease_a_bytes = serde_json::to_vec(&JournalLockLease::new("owner-a", 10_000, 60_000)?)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(dir.child(LOCKFILE_NAME))?;
    let barrier = Arc::new(Barrier::new(2));
    let gate = Arc::clone(&barrier);
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        gate.wait();
        std::thread::sleep(Duration::from_millis(25));
        file.write_all(&lease_a_bytes)?;
        file.sync_all()
    });
    barrier.wait();
    let mut backend_b = DirectoryJournalBackend::open_dir(dir.path())?;
    let err = backend_b.acquire_lease(&JournalLockLease::new("owner-b", 10_000, 60_000)?, 10_030).unwrap_err();
    writer.join().map_err(|_| "writer panicked")??;
    assert!(err.to_string().contains("actively held by `owner-a`"));
    assert_eq!(backend_b.read_lease()?.map(|l| l.owner_id), Some(String::from("owner-a")));
    Ok(())
}

#[test]
fn isolated_fallback_multi_journal_scan_and_concurrent_document_leases() -> TestResult {
    use curvebook_format::{canonicalize_document_path_string, find_concurrent_document_leases, open_or_fallback_isolated_dir, scan_recovery_root};

    let dir = TempDirGuard::new("r30-7-multi-journal")?;
    let root = dir.child("recovery-root");
    let shared_project = dir.child("shared.curvebook");
    let other_project = dir.child("other.curvebook");
    fs::write(&shared_project, b"placeholder-shared")?;
    fs::write(&other_project, b"placeholder-other")?;

    // 1. Primary instance acquires root lease and records commands + open document path.
    let mut primary = open_or_fallback_isolated_dir(&root, &root, "primary", "owner-primary", 60_000, 10_000)?;
    assert!(!primary.fell_back_to_isolated);
    assert_eq!(primary.dir, root);
    let _ = primary.journal.record_command(json!({ "command_id": "sheet.createData", "params": { "sheet_id": "primary-only" } }))?;
    primary.journal.set_document_path(Some(canonicalize_document_path_string(&shared_project)), 10_050)?;

    // 2. Second launch targeting the same primary root falls back to an isolated `instance-*` dir
    //    without evicting or replaying primary commands.
    let mut second = open_or_fallback_isolated_dir(&root, &root, "second", "owner-second", 60_000, 10_100)?;
    assert!(second.fell_back_to_isolated);
    assert_ne!(second.dir, root);
    assert!(second.report.recovered_commands.is_empty(), "isolated fallback must never cross-replay primary WAL");
    let _ = second.journal.record_command(json!({ "command_id": "sheet.createData", "params": { "sheet_id": "second-only" } }))?;
    second.journal.set_document_path(Some(canonicalize_document_path_string(&shared_project)), 10_150)?;

    // 3. Concurrent-document discovery finds the other active lease for `shared.curvebook`,
    //    excludes the caller's own dir, and returns empty for unrelated files.
    let seen_by_second = find_concurrent_document_leases(&root, &shared_project, Some(&second.dir), 10_200);
    assert_eq!(seen_by_second.len(), 1);
    assert_eq!(seen_by_second[0].lease.owner_id, "owner-primary");
    assert!(find_concurrent_document_leases(&root, &other_project, Some(&second.dir), 10_200).is_empty());

    // 4. Third isolated launch closes cleanly and must NOT appear as a stale crash dir.
    let third = open_or_fallback_isolated_dir(&root, &root, "third", "owner-third", 60_000, 10_250)?;
    assert!(third.fell_back_to_isolated && third.dir != second.dir);
    let _ = third.journal.close_cleanly(b"clean-snapshot")?;

    // 5. While primary is still alive (now = 10_300), scan reports both primary & second as active
    //    and zero stale crash dirs.
    let live_scan = scan_recovery_root(&root, 10_300);
    assert_eq!(live_scan.active_leases.len(), 2);
    assert!(live_scan.stale_crash_dirs.is_empty());

    // 6. Simulate crash of BOTH primary and second (abandon without clean close), then advance
    //    past TTL: scan finds BOTH crashed dirs (excluding the cleanly closed third dir), and
    //    reopening each replays ONLY its own commands with zero cross-replay.
    let second_dir = second.dir.clone();
    drop(primary.journal.abandon());
    drop(second.journal.abandon());

    let crash_scan = scan_recovery_root(&root, 100_000);
    assert!(crash_scan.active_leases.is_empty());
    assert_eq!(crash_scan.stale_crash_dirs, vec![root.clone(), second_dir.clone()]);
    assert!(find_concurrent_document_leases(&root, &shared_project, None, 100_000).is_empty(), "stale leases must not trigger concurrent notice");

    let (rec_primary, rep_primary) =
        CrashRecoveryJournal::open_or_recover(DirectoryJournalBackend::open_dir(&root)?, "recover-primary", 60_000, 100_000)?;
    let (rec_second, rep_second) =
        CrashRecoveryJournal::open_or_recover(DirectoryJournalBackend::open_dir(&second_dir)?, "recover-second", 60_000, 100_000)?;
    assert_eq!(rep_primary.recovered_commands.len(), 1);
    assert_eq!(rep_primary.recovered_commands[0]["params"]["sheet_id"], json!("primary-only"));
    assert_eq!(rep_second.recovered_commands.len(), 1);
    assert_eq!(rep_second.recovered_commands[0]["params"]["sheet_id"], json!("second-only"));

    let _ = rec_primary.close_cleanly(b"done-primary")?;
    let _ = rec_second.close_cleanly(b"done-second")?;
    Ok(())
}

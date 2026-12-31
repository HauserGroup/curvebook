#![forbid(unsafe_code)]

//! Crash-recovery journal lease management, stale-directory discovery, and isolated journal allocation.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_doc::ErrorCode;
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::recovery::{
    ActiveJournalLease, JournalLockLease, canonicalize_document_path_string, is_isolated_journal_dir_name, is_lease_reclaimable,
    renew_directory_lease_if_owned, scan_recovery_root,
};
use curvebook_format::{
    CrashRecoveryJournal, DirectoryJournalBackend, FormatError, JournalBackend, JournalRecoveryWarning, RecoveryReport, SnapshotPublishOutcome,
};
use curvebook_math::SafeClamp;
use curvebook_platform::sync::Mutex;

use super::{DesktopHostError, DesktopWindowId};

/// Type-erased [`JournalBackend`] owned by [`super::DesktopWindowSession`] so production windows
/// use [`DirectoryJournalBackend`] while tests can inject custom or failing backends (`R17.11`).
pub struct BoxedJournalBackend(Box<dyn JournalBackend + Send>);

impl BoxedJournalBackend {
    /// Wrap any `Send + 'static` [`JournalBackend`] implementation.
    #[must_use]
    pub fn new<B: JournalBackend + Send + 'static>(backend: B) -> Self {
        Self(Box::new(backend))
    }
}

impl fmt::Debug for BoxedJournalBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BoxedJournalBackend(..)")
    }
}

impl JournalBackend for BoxedJournalBackend {
    fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
        self.0.acquire_lease(lease, now_epoch_ms)
    }

    fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
        self.0.renew_lease(lease, now_epoch_ms)
    }

    fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
        self.0.release_lease(owner_id)
    }

    fn restore_evicted_lease(&mut self, owner_id: &str, stale: &JournalLockLease) -> Result<(), FormatError> {
        self.0.restore_evicted_lease(owner_id, stale)
    }

    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
        self.0.read_lease()
    }

    fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.0.write_snapshot_atomic(bytes)
    }

    fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
        self.0.write_snapshot_with_seq(bytes, covered_seq)
    }

    fn write_snapshot_with_seq_outcome(&mut self, bytes: &[u8], covered_seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
        self.0.write_snapshot_with_seq_outcome(bytes, covered_seq)
    }

    fn write_snapshot_with_seq_and_crc_outcome(
        &mut self,
        bytes: &[u8],
        snapshot_crc32: u32,
        covered_seq: u64,
    ) -> Result<SnapshotPublishOutcome, FormatError> {
        self.0.write_snapshot_with_seq_and_crc_outcome(bytes, snapshot_crc32, covered_seq)
    }

    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
        self.0.read_snapshot()
    }

    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        self.0.read_snapshot_covered_seq()
    }

    fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
        self.0.read_snapshot_covered_seq_for(snapshot_bytes)
    }

    fn read_snapshot_covered_seq_for_crc(&self, snapshot_bytes: &[u8], snapshot_crc32: u32) -> Result<Option<u64>, FormatError> {
        self.0.read_snapshot_covered_seq_for_crc(snapshot_bytes, snapshot_crc32)
    }

    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        self.0.clear_snapshot_covered_seq()
    }

    fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
        self.0.append_journal_line(ndjson_line)
    }

    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
        self.0.read_journal_bytes()
    }

    fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
        self.0.open_journal_stream(max_bytes)
    }

    fn take_recovery_warnings(&mut self) -> Vec<JournalRecoveryWarning> {
        self.0.take_recovery_warnings()
    }

    fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.0.replace_journal_bytes_atomic(bytes)
    }

    fn clear_journal(&mut self) -> Result<(), FormatError> {
        self.0.clear_journal()
    }
}

/// Shared registry of active recovery journal `(dir, owner_id)` pairs held by live desktop
/// windows so the background watchdog can renew leases periodically while the GUI is completely
/// idle (zero repaints / zero `step_logic` frames).
#[derive(Debug)]
pub struct LeaseKeepaliveRegistry {
    entries: Mutex<Vec<(PathBuf, String)>>,
}

impl Default for LeaseKeepaliveRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl LeaseKeepaliveRegistry {
    /// Construct an empty lease-keepalive registry.
    #[must_use]
    pub fn new() -> Self {
        Self { entries: Mutex::named("desktop_host.lease_keepalive", Vec::new()) }
    }

    /// Register or update the active `(dir, owner_id)` lease for an open window.
    pub fn register(&self, dir: PathBuf, owner_id: String) {
        if let Ok(mut guard) = self.entries.lock() {
            if let Some(existing) = guard.iter_mut().find(|(d, _)| d == &dir) {
                existing.1 = owner_id;
            } else {
                guard.push((dir, owner_id));
            }
        }
    }

    /// Remove a previously registered `(dir, owner_id)` entry before closing or releasing the lease.
    pub fn unregister(&self, dir: &Path, owner_id: &str) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.retain(|(d, o)| !(d == dir && o == owner_id));
        }
    }

    /// Remove all registered leases (for example on clean process teardown).
    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.clear();
        }
    }

    /// Snapshot currently registered `(dir, owner_id)` leases without holding the lock during I/O.
    #[must_use]
    pub fn snapshot(&self) -> Vec<(PathBuf, String)> {
        self.entries.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Renew every currently registered live recovery lease on disk using
    /// [`renew_directory_lease_if_owned`] (preserving `document_path` and returning `Ok(false)` if
    /// already released).
    pub fn renew_all(&self, now_epoch_ms: u64) -> usize {
        self.renew_all_with(now_epoch_ms, renew_directory_lease_if_owned)
    }

    /// Invoke `renew(dir, owner_id, now_epoch_ms)` for every currently registered live lease,
    /// returning how many leases reported `Ok(true)` (renewed).
    pub fn renew_all_with<F>(&self, now_epoch_ms: u64, mut renew: F) -> usize
    where
        F: FnMut(&Path, &str, u64) -> Result<bool, FormatError>,
    {
        let entries = self.snapshot();
        let mut renewed = 0usize;
        for (dir, owner_id) in entries {
            if matches!(renew(&dir, &owner_id, now_epoch_ms), Ok(true)) {
                renewed = renewed.saturating_add(1);
            }
        }
        renewed
    }
}

/// Periodic interval used by the background watchdog to renew leases for completely idle windows.
pub const DEFAULT_IDLE_LEASE_RENEW_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// Prefix used for concurrent-instance open notices so the GUI renders them as amber warnings (`R30.7`).
pub const CONCURRENT_OPEN_NOTICE_PREFIX: &str = "Concurrent instance notice: ";

pub(super) const DEFAULT_RECOVERY_LOCK_TTL_MS: u64 = 5 * 60 * 1000;

static NEXT_INSTANCE_SEQ: AtomicU64 = AtomicU64::new(1);

fn allocate_instance_seq() -> u64 {
    NEXT_INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Default TTL (5 minutes) used for crash-recovery directory lock leases.
#[must_use]
pub const fn default_recovery_ttl_ms() -> u64 {
    DEFAULT_RECOVERY_LOCK_TTL_MS
}

/// Current UNIX timestamp in milliseconds.
#[must_use]
pub fn current_epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(super) fn recovery_owner_for_window(window_id: DesktopWindowId) -> String {
    format!("curvebook-pid-{}-win-{}", std::process::id(), window_id.0)
}

const RECOVERY_LEASE_MAX_RENEW_INTERVAL_MS: u64 = 30_000;
const WALL_CLOCK_EPOCH_MIN_MS: u64 = 1_000_000_000_000;

fn lease_renewal_timestamp<B: JournalBackend>(journal: &CrashRecoveryJournal<B>) -> u64 {
    if journal.lease().acquired_epoch_ms >= WALL_CLOCK_EPOCH_MIN_MS { current_epoch_ms() } else { journal.lease().acquired_epoch_ms }
}

pub(super) fn maybe_renew_journal_lease_checked<B: JournalBackend>(journal: &mut CrashRecoveryJournal<B>) -> Result<(), DesktopHostError> {
    if journal.lease().acquired_epoch_ms < WALL_CLOCK_EPOCH_MIN_MS {
        return Ok(());
    }
    let now_ms = current_epoch_ms();
    let interval_ms = (journal.lease().ttl_ms / 4).clamp_or_lo(1, RECOVERY_LEASE_MAX_RENEW_INTERVAL_MS);
    if now_ms.saturating_sub(journal.lease().acquired_epoch_ms) >= interval_ms {
        journal.renew_lease(now_ms).map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to renew recovery lease: {err}")))?;
    }
    Ok(())
}

pub(super) fn is_recovery_lease_contention_message(msg: &str) -> bool {
    msg.contains("is actively held by")
        || msg.contains("claimed concurrently by another writer")
        || msg.contains("concurrent journal lock contention")
}

/// Format a user-facing recovery failure warning in plain language while preserving technical details.
#[must_use]
pub fn format_recovery_failure_warning(raw_error: &str) -> String {
    if raw_error.contains("unsupported schema version") {
        format!(
            "Previous recovery data was created by a newer version of CurveBook and was left untouched. Started a fresh workspace instead. ({raw_error})"
        )
    } else {
        format!("Previous recovery data could not be opened and was left untouched. Started a fresh workspace instead. ({raw_error})")
    }
}

pub(super) fn sync_journal_document_path<B: JournalBackend>(journal: &mut CrashRecoveryJournal<B>, file_path: Option<&Path>) {
    let desired = file_path.map(canonicalize_document_path_string);
    if journal.lease().document_path == desired {
        return;
    }
    let ts = lease_renewal_timestamp(journal);
    if let Err(err) = journal.set_document_path(desired, ts) {
        eprintln!("curvebook recovery lease document-path sync warning: {err}");
    }
}

pub(super) fn format_concurrent_open_notice(path: &Path, active_leases: &[ActiveJournalLease]) -> (String, String) {
    let file_name = path.file_name().and_then(|n| n.to_str()).map_or_else(|| path.to_string_lossy().into_owned(), str::to_owned);
    let mut owners: Vec<&str> = active_leases.iter().map(|entry| entry.lease.owner_id.as_str()).collect();
    owners.sort_unstable();
    owners.dedup();
    let owner_summary = if owners.is_empty() { String::from("another active session") } else { owners.join(", ") };
    let message = format!(
        "{CONCURRENT_OPEN_NOTICE_PREFIX}\"{file_name}\" is already open in another CurveBook instance ({owner_summary}). Saving will check file fingerprints to block silent overwrites."
    );
    let remediation = String::from("Use File › Save As to save a separate copy, or close the other instance before saving.");
    (message, remediation)
}

pub(super) fn maybe_renew_journal_lease_periodically<B: JournalBackend>(journal: &mut CrashRecoveryJournal<B>) {
    if let Err(err) = maybe_renew_journal_lease_checked(journal) {
        eprintln!("curvebook recovery lease renewal warning: {err}");
    }
}

pub(super) fn abort_journal_lease_best_effort<B: JournalBackend>(journal: CrashRecoveryJournal<B>) {
    let owner_id = journal.lease().owner_id.clone();
    let mut backend = journal.abandon();
    let _ = backend.release_lease(&owner_id);
}

pub(super) fn restore_evicted_stale_lease_best_effort(dir: &Path, stale_lease: &JournalLockLease) {
    let lock_path = dir.join("curvebook.lock");
    if let Ok(meta) = std::fs::symlink_metadata(&lock_path)
        && (meta.file_type().is_symlink() || !meta.is_file())
    {
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(stale_lease) {
        let _ = curvebook_platform::fs::write_atomic(&lock_path, &bytes);
    }
}

/// Open a crash-recovery journal directory and replay pending WAL commands under `path_policy`,
/// refusing any WAL command with filesystem or process-launch effects (`AUD-13-01`).
///
/// # Errors
/// Returns an error if the directory holds an active non-reclaimable lock, the snapshot fails to
/// parse, or any WAL command has forbidden filesystem/process effects or fails replay.
pub fn open_dir_with_policy_safe_recovery(
    dir: &Path,
    owner_id: impl Into<String>,
    ttl_ms: u64,
    now_epoch_ms: u64,
    path_policy: &ExternalPathPolicy,
) -> Result<(Session, CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), DesktopHostError> {
    Session::open_dir_with_recovery_and_policy(dir, owner_id, ttl_ms, now_epoch_ms, path_policy.clone(), false)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to open recovery journal in `{}`: {err}", dir.display())))
}

/// Outcome of opening a primary recovery directory or isolating into a fresh journal directory.
pub struct OpenedRecoverySession {
    /// Directory owning the active recovery journal.
    pub dir: PathBuf,
    /// Recovered (or fresh isolated) session.
    pub session: Session,
    /// Active crash-recovery journal handle.
    pub journal: CrashRecoveryJournal<DirectoryJournalBackend>,
    /// Recovery replay report for `dir`.
    pub report: RecoveryReport,
    /// Error message when opening `candidate_dir` failed for a non-contention reason (corrupt or
    /// newer-schema journal) and recovery isolated into a fresh directory.
    pub failed_primary_error: Option<String>,
}

/// Open `candidate_dir` with policy-safe WAL recovery, automatically isolating into a fresh
/// directory under `root` if `candidate_dir` is actively held by another writer or unreadable.
///
/// # Errors
/// Returns [`DesktopHostError`] if allocating or opening the isolated fallback directory fails.
pub fn open_or_isolate_recovery_dir(
    root: &Path,
    candidate_dir: &Path,
    window_id: DesktopWindowId,
    owner_id: &str,
    ttl_ms: u64,
    now_epoch_ms: u64,
    path_policy: &ExternalPathPolicy,
) -> Result<OpenedRecoverySession, DesktopHostError> {
    let open_isolated = || -> Result<(PathBuf, Session, CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), DesktopHostError> {
        let isolated_dir = allocate_fresh_isolated_journal_dir(root, window_id, now_epoch_ms)?;
        match open_dir_with_policy_safe_recovery(&isolated_dir, owner_id, ttl_ms, now_epoch_ms, path_policy) {
            Ok((session, journal, report)) => Ok((isolated_dir, session, journal, report)),
            Err(err) => {
                cleanup_isolated_instance_dir_best_effort(&isolated_dir, Some(root));
                Err(err)
            }
        }
    };
    if dir_has_active_lease(candidate_dir, now_epoch_ms) {
        let (isolated_dir, session, journal, report) = open_isolated()?;
        return Ok(OpenedRecoverySession { dir: isolated_dir, session, journal, report, failed_primary_error: None });
    }
    match open_dir_with_policy_safe_recovery(candidate_dir, owner_id, ttl_ms, now_epoch_ms, path_policy) {
        Ok((session, journal, report)) => {
            Ok(OpenedRecoverySession { dir: candidate_dir.to_path_buf(), session, journal, report, failed_primary_error: None })
        }
        Err(err) if is_recovery_lease_contention_message(&err.to_string()) => {
            let (isolated_dir, session, journal, report) = open_isolated()?;
            Ok(OpenedRecoverySession { dir: isolated_dir, session, journal, report, failed_primary_error: None })
        }
        Err(err) => {
            eprintln!("curvebook recovery warning: {err}");
            let (isolated_dir, session, journal, report) = open_isolated()?;
            Ok(OpenedRecoverySession { dir: isolated_dir, session, journal, report, failed_primary_error: Some(err.to_string()) })
        }
    }
}

/// Return the backing `.curvebook` archive path when `session` is clean and loaded directly from a
/// regular native archive file on disk (`CB-1210`).
pub(super) fn clean_native_archive_path(session: &Session) -> Option<&Path> {
    if session.is_dirty() {
        return None;
    }
    let path = session.file_path()?;
    if path.is_file() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("curvebook")) { Some(path) } else { None }
}

/// Read on-disk `.curvebook` bytes for WAL snapshot seeding only when `session` is clean, the path
/// matches `session.file_path()`, the read stays within [`curvebook_format::MAX_ARCHIVE_FILE_BYTES`],
/// and the read bytes match the captured [`curvebook_platform::FileFingerprint`] length and SHA-256
/// digest.
pub(super) fn read_verified_clean_native_archive_bytes(session: &Session, archive_path: &Path) -> Option<Vec<u8>> {
    if session.is_dirty() || session.file_path() != Some(archive_path) {
        return None;
    }
    if !archive_path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("curvebook")) {
        return None;
    }
    let expected_fp = session.file_fingerprint()?;
    let max_bytes = curvebook_format::MAX_ARCHIVE_FILE_BYTES;
    let max_bytes_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if expected_fp.len > max_bytes_u64 {
        return None;
    }
    let raw_bytes = curvebook_platform::fs::read_regular_file_bytes(archive_path, max_bytes).ok()?;
    if u64::try_from(raw_bytes.len()).ok() != Some(expected_fp.len) {
        return None;
    }
    if curvebook_platform::sha256::sha256_bytes(&raw_bytes) != expected_fp.sha256 {
        return None;
    }
    Some(raw_bytes)
}

/// Remove an empty isolated `instance-*` or `win-*` recovery directory (never `recovery_root`
/// and never a symlink) after its lease has been cleanly released (`CB-1212`).
pub(super) fn cleanup_isolated_instance_dir_best_effort(dir: &Path, recovery_root: Option<&Path>) {
    if recovery_root.is_some_and(|root| paths_equal(dir, root)) {
        return;
    }
    let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    if !is_isolated_journal_dir_name(name) {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return;
    }
    // Remove only when empty so unexpected files or preserved crash snapshots are never deleted.
    let _ = std::fs::remove_dir(dir);
}

/// Remove leftover empty non-symlink `win-*` / `instance-*` directories under `recovery_root`
/// on startup, skipping `exclude_dirs` and any `instance-<pid>-*` belonging to a live peer PID.
#[must_use]
pub fn prune_empty_recovery_dirs(recovery_root: &Path, exclude_dirs: &[PathBuf]) -> usize {
    prune_empty_recovery_dirs_with(recovery_root, exclude_dirs, std::process::id(), &curvebook_platform::fs::is_pid_alive)
}

/// Like [`prune_empty_recovery_dirs`], with explicit `current_pid` and `pid_alive` probe for tests.
#[must_use]
pub fn prune_empty_recovery_dirs_with(
    recovery_root: &Path,
    exclude_dirs: &[PathBuf],
    current_pid: u32,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> usize {
    let Ok(root_meta) = std::fs::symlink_metadata(recovery_root) else {
        return 0;
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(recovery_root) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            continue;
        };
        if !is_isolated_journal_dir_name(name) {
            continue;
        }
        let path = entry.path();
        if paths_contain_equivalent(exclude_dirs, &path) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if super::kept_recovery::parse_instance_dir_pid(name).is_some_and(|pid| pid != current_pid && pid_alive(pid) == Some(true)) {
            continue;
        }
        // `remove_dir` atomically fails with `DirectoryNotEmpty` if any file exists inside.
        if std::fs::remove_dir(&path).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    removed
}

fn verify_journal_lease_owner(journal: &CrashRecoveryJournal<BoxedJournalBackend>, action: &str) -> Result<(), DesktopHostError> {
    let owner_id = journal.lease().owner_id.as_str();
    match journal
        .backend()
        .read_lease()
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to verify recovery lock before {action}: {err}")))?
    {
        Some(current) if current.owner_id == owner_id => Ok(()),
        Some(_) => Err(DesktopHostError::RecoveryJournal(format!(
            "Cannot {action} because this window's recovery lock was replaced by another CurveBook window. Use Save As\u{2026} to keep a copy of your work, or choose Close Anyway to close this window."
        ))),
        None => Err(DesktopHostError::RecoveryJournal(format!(
            "Cannot {action} because this window's recovery lock was removed. Use Save As\u{2026} to keep a copy of your work, or choose Close Anyway to close this window."
        ))),
    }
}

/// Close a recovery journal cleanly while keeping its final snapshot + `kept_work.json` on disk.
///
/// Pre-verifies lease ownership before consuming `recovery_journal` so a failed ownership check
/// leaves the window's journal handle intact.
pub(super) fn close_window_journal_cleanly(
    session: &mut Session,
    recovery_journal: &mut Option<CrashRecoveryJournal<BoxedJournalBackend>>,
    recovery_dir: Option<&Path>,
) -> Result<(), DesktopHostError> {
    let Some(journal) = recovery_journal.as_mut() else {
        return Ok(());
    };
    verify_journal_lease_owner(journal, "close journal cleanly")?;
    let final_snapshot_bytes = curvebook_format::save_recovery_snapshot_bytes(session.document())
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to serialize final recovery snapshot: {err}")))?;
    let _ = journal
        .checkpoint(&final_snapshot_bytes)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to checkpoint recovery journal cleanly: {err}")))?;
    let owner_id = journal.lease().owner_id.clone();
    if let Some(dir) = recovery_dir {
        super::kept_recovery::write_kept_recovery_metadata_best_effort(dir, &owner_id, session);
    }
    journal
        .backend_mut()
        .clear_journal()
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to clear recovery journal cleanly: {err}")))?;
    journal
        .backend_mut()
        .clear_snapshot_covered_seq()
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to clear recovery snapshot metadata cleanly: {err}")))?;
    journal.release_lease().map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to release recovery lease cleanly: {err}")))?;
    let _ = recovery_journal.take();
    Ok(())
}

/// Discard recovery WAL, metadata, and snapshot on an intentional user window close or a shutdown
/// with nothing unsaved, propagating `snapshot.curvebook` removal errors and keeping
/// `recovery_journal` intact if lease verification or file removal fails.
pub(super) fn discard_window_journal_on_close(
    recovery_journal: &mut Option<CrashRecoveryJournal<BoxedJournalBackend>>,
    recovery_dir: Option<&Path>,
    recovery_root: Option<&Path>,
) -> Result<(), DesktopHostError> {
    let Some(journal) = recovery_journal.as_mut() else {
        return Ok(());
    };
    verify_journal_lease_owner(journal, "close journal cleanly")?;
    let owner_id = journal.lease().owner_id.clone();
    journal
        .backend_mut()
        .clear_journal()
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to clear recovery journal cleanly: {err}")))?;
    journal
        .backend_mut()
        .clear_snapshot_covered_seq()
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to clear recovery snapshot metadata cleanly: {err}")))?;
    if let Some(dir) = recovery_dir {
        // Re-verify lease ownership immediately before unlinking `snapshot.curvebook`.
        verify_journal_lease_owner(journal, "remove recovery snapshot")?;
        let snap_path = dir.join(curvebook_format::SNAPSHOT_FILE_NAME);
        match std::fs::symlink_metadata(&snap_path) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.is_file() => {
                if let Err(err) = std::fs::remove_file(&snap_path)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(DesktopHostError::RecoveryJournal(format!(
                        "failed to remove recovery snapshot `{}` cleanly: {err}",
                        snap_path.display()
                    )));
                }
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(DesktopHostError::RecoveryJournal(format!(
                    "failed to inspect recovery snapshot `{}` before close: {err}",
                    snap_path.display()
                )));
            }
        }
        super::kept_recovery::remove_kept_recovery_metadata_best_effort(dir);
    }
    journal
        .backend_mut()
        .release_lease(&owner_id)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to release recovery lease cleanly: {err}")))?;
    let _ = recovery_journal.take();
    if let Some(dir) = recovery_dir {
        cleanup_isolated_instance_dir_best_effort(dir, recovery_root);
    }
    Ok(())
}

/// Attach a crash-recovery journal to an already-loaded `session` without replaying any untrusted
/// prior WAL commands (`AUD-06-12`, `AUD-13-01`).
///
/// If `candidate_dir` turns out to hold a raced stale crash journal or a snapshot of unsaved work
/// kept by a forced exit, the new lease is released and
/// any evicted stale lock lease is restored so `recover_stale_journals` can still reclaim it, and a
/// fresh isolated directory is allocated under `root` instead.
///
/// When `candidate_dir` cannot be opened due to a corrupt primary lock (rather than active lease
/// contention), the failure is logged to `stderr` and this seeded session silently isolates into a
/// fresh directory without surfacing a UI warning banner: the explicitly opened file loaded cleanly
/// and has an active recovery journal in the isolated directory, whereas unseeded launches without
/// explicit files surface primary recovery failures via `StartupImportWarnings` (`R30.8`).
///
/// # Errors
/// Returns an error if locking or seeding the recovery snapshot fails.
pub(super) struct SeededJournalOpenSpec<'a> {
    pub(super) root: &'a Path,
    pub(super) candidate_dir: &'a Path,
    pub(super) window_id: DesktopWindowId,
    pub(super) owner_id: &'a str,
    pub(super) ttl_ms: u64,
    pub(super) now_epoch_ms: u64,
    pub(super) defer_clean_native_snapshot: bool,
    pub(super) allow_archive_byte_reuse: bool,
}

pub fn open_fresh_journal_for_seeded_session(
    root: &Path,
    candidate_dir: &Path,
    window_id: DesktopWindowId,
    owner_id: &str,
    ttl_ms: u64,
    now_epoch_ms: u64,
    session: &Session,
) -> Result<(PathBuf, CrashRecoveryJournal<DirectoryJournalBackend>), DesktopHostError> {
    open_fresh_journal_for_seeded_session_with_options(
        &SeededJournalOpenSpec {
            root,
            candidate_dir,
            window_id,
            owner_id,
            ttl_ms,
            now_epoch_ms,
            defer_clean_native_snapshot: false,
            allow_archive_byte_reuse: false,
        },
        session,
    )
    .map(|(dir, journal, _deferred)| (dir, journal))
}

pub(super) fn open_fresh_journal_for_seeded_session_with_options(
    spec: &SeededJournalOpenSpec<'_>,
    session: &Session,
) -> Result<(PathBuf, CrashRecoveryJournal<DirectoryJournalBackend>, bool), DesktopHostError> {
    let SeededJournalOpenSpec {
        root,
        candidate_dir,
        window_id,
        owner_id,
        ttl_ms,
        now_epoch_ms,
        defer_clean_native_snapshot,
        allow_archive_byte_reuse,
    } = *spec;
    let (candidate_dir_owned, journal, report) = match Session::open_dir_journal_lease_only(candidate_dir, owner_id, ttl_ms, now_epoch_ms) {
        Ok((journal, report)) => (candidate_dir.to_path_buf(), journal, report),
        Err(err) => {
            if !is_recovery_lease_contention_message(&err.to_string()) {
                eprintln!("curvebook recovery warning: failed to open recovery journal in `{}`: {err}", candidate_dir.display());
            }
            let fresh_dir = allocate_fresh_isolated_journal_dir(root, window_id, now_epoch_ms)?;
            let (fresh_journal, fresh_report) = match Session::open_dir_journal_lease_only(&fresh_dir, owner_id, ttl_ms, now_epoch_ms) {
                Ok(opened) => opened,
                Err(iso_err) => {
                    cleanup_isolated_instance_dir_best_effort(&fresh_dir, Some(root));
                    return Err(DesktopHostError::RecoveryJournal(format!(
                        "failed to open isolated recovery journal in `{}`: {iso_err}",
                        fresh_dir.display()
                    )));
                }
            };
            (fresh_dir, fresh_journal, fresh_report)
        }
    };

    // Work left behind by a crash or by an exit that did not ask is never overwritten. The snapshot is
    // checked while holding the lease, so no other instance can add one in between.
    let holds_prior_work = report.recovered_from_stale_lock.is_some()
        || !report.recovered_commands.is_empty()
        || super::kept_recovery::dir_snapshot_holds_work(&candidate_dir_owned);
    let (final_dir, mut final_journal) = if holds_prior_work {
        let evicted_stale = report.recovered_from_stale_lock.clone();
        abort_journal_lease_best_effort(journal);
        if let Some(ref stale_lease) = evicted_stale {
            restore_evicted_stale_lease_best_effort(&candidate_dir_owned, stale_lease);
        }
        let fresh_dir = allocate_fresh_isolated_journal_dir(root, window_id, now_epoch_ms)?;
        let (fresh_journal, _) = match Session::open_dir_journal_lease_only(&fresh_dir, owner_id, ttl_ms, now_epoch_ms) {
            Ok(opened) => opened,
            Err(err) => {
                cleanup_isolated_instance_dir_best_effort(&fresh_dir, Some(root));
                return Err(DesktopHostError::RecoveryJournal(format!("failed to open fresh recovery journal in `{}`: {err}", fresh_dir.display())));
            }
        };
        (fresh_dir, fresh_journal)
    } else {
        (candidate_dir_owned, journal)
    };

    let clean_archive = allow_archive_byte_reuse.then(|| clean_native_archive_path(session)).flatten();
    // Only defer snapshot seeding on a snapshot-free directory when on-disk archive reuse is
    // permitted; a snapshot still here holds no work (checked above), so overwrite it now.
    let did_defer = defer_clean_native_snapshot && clean_archive.is_some() && !final_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).exists();
    if !did_defer {
        // For clean native `.curvebook` opens with no load-time normalization, reuse the verified,
        // size-bounded on-disk archive bytes only when the captured FileFingerprint still matches
        // (`CB-1210`).
        let seed_res = if let Some(raw_bytes) = clean_archive.and_then(|p| read_verified_clean_native_archive_bytes(session, p)) {
            final_journal.checkpoint(&raw_bytes).map(|_| ()).map_err(|err| err.to_string())
        } else {
            session.checkpoint_journal(&mut final_journal).map_err(|err| err.to_string())
        };
        if let Err(err) = seed_res {
            abort_journal_lease_best_effort(final_journal);
            cleanup_isolated_instance_dir_best_effort(&final_dir, Some(root));
            return Err(DesktopHostError::RecoveryJournal(format!("failed to seed recovery snapshot in `{}`: {err}", final_dir.display())));
        }
    }
    if let Some(file_path) = session.file_path() {
        let _ = final_journal.set_document_path(Some(canonicalize_document_path_string(file_path)), now_epoch_ms);
    }
    Ok((final_dir, final_journal, did_defer))
}

pub(super) fn validate_path_with_policy(policy: &ExternalPathPolicy, path: &Path) -> Result<PathBuf, DesktopHostError> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err(DesktopHostError::PathPolicy(format!("{}: path must not be empty", ErrorCode::BadInput.as_str())));
    }
    if raw.contains('\0') {
        return Err(DesktopHostError::PathPolicy(format!("{}: path must not contain NUL bytes", ErrorCode::BadInput.as_str())));
    }
    match policy {
        ExternalPathPolicy::Unconstrained => Ok(path.to_path_buf()),
        ExternalPathPolicy::Workdir(guard) => guard.resolve(raw.as_ref()).map_err(|err| DesktopHostError::PathPolicy(err.to_string())),
        ExternalPathPolicy::SplitRoots(roots) => roots
            .resolve_write(raw.as_ref())
            .or_else(|_| roots.resolve_read(raw.as_ref()))
            .map_err(|err| DesktopHostError::PathPolicy(err.to_string())),
        ExternalPathPolicy::RejectExternal => Err(DesktopHostError::PathPolicy(format!(
            "{}: external filesystem access to `{}` is disabled by policy",
            ErrorCode::PathEscape.as_str(),
            path.display()
        ))),
    }
}

pub(super) fn paths_equal(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

pub(super) fn paths_contain_equivalent(paths: &[PathBuf], target: &Path) -> bool {
    paths.iter().any(|candidate| paths_equal(candidate, target))
}

pub(super) fn session_has_document(session: &Session) -> bool {
    let doc = session.document();
    !doc.data_sheets.is_empty()
        || !doc.graph_sheets.is_empty()
        || !doc.layout_sheets.is_empty()
        || !doc.result_sheets.is_empty()
        || !doc.info_sheets.is_empty()
        || session.file_path().is_some()
}

/// Check whether `candidate` currently holds a live, non-reclaimable recovery lock lease.
#[must_use]
pub fn dir_has_active_lease(candidate: &Path, now_epoch_ms: u64) -> bool {
    if !candidate.exists() {
        return false;
    }
    let Ok(backend) = DirectoryJournalBackend::open_dir(candidate) else {
        return false;
    };
    matches!(backend.read_lease(), Ok(Some(lease)) if !is_lease_reclaimable(&lease, now_epoch_ms))
}

/// Check whether `candidate` contains an unrecovered crash journal (a stale reclaimable lock
/// lease or non-empty pending WAL entries in `ops.journal`).
#[must_use]
pub fn dir_has_unrecovered_crash(candidate: &Path, now_epoch_ms: u64) -> bool {
    if !candidate.is_dir() {
        return false;
    }
    let Ok(backend) = DirectoryJournalBackend::open_dir(candidate) else {
        return false;
    };
    match backend.read_lease() {
        Ok(Some(lease)) => is_lease_reclaimable(&lease, now_epoch_ms),
        Ok(None) => backend.read_journal_bytes().is_ok_and(|bytes| bytes.iter().any(|byte| !byte.is_ascii_whitespace())),
        Err(_) => false,
    }
}

/// Scan `recovery_root` for stale crashed child journal directories (`instance-*` or `win-*`)
/// whose recovery lock leases are reclaimable or which contain uncheckpointed WAL entries.
#[must_use]
pub fn find_stale_recovery_dirs(recovery_root: &Path, now_epoch_ms: u64) -> Vec<PathBuf> {
    scan_recovery_root(recovery_root, now_epoch_ms).stale_crash_dirs.into_iter().filter(|path| path != recovery_root).collect()
}

/// Check whether `candidate` contains a left-behind recovery snapshot kept by a forced exit.
#[must_use]
pub fn dir_has_kept_recovery_snapshot(candidate: &Path) -> bool {
    if !candidate.is_dir() {
        return false;
    }
    let snap_path = candidate.join(curvebook_format::SNAPSHOT_FILE_NAME);
    std::fs::symlink_metadata(&snap_path).is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_file())
}

/// Create the recovery root so that other accounts cannot read the unsaved work inside it.
///
/// A new folder is private to the user. An existing one loses read access for the group or for
/// others wherever they cannot write: that access came from the default file mode, whereas a folder
/// that the group can write to is shared on purpose (a portable folder, for example). Tightening is
/// best effort, because the folder may belong to another account or lie on a drive without modes.
///
/// # Errors
/// Returns the I/O error if the folder cannot be created.
pub fn ensure_private_recovery_root(root: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        if let Some(parent) = root.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::DirBuilder::new().mode(0o700).create(root) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && root.is_dir() => {}
            Err(err) => return Err(err),
        }
        let mode = std::fs::metadata(root)?.permissions().mode() & 0o7777;
        let mut wanted = mode;
        for class in [0o070, 0o007] {
            if mode & class & 0o022 == 0 {
                wanted &= !class;
            }
        }
        if wanted != mode {
            let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(wanted));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(root)
    }
}

/// Allocate a fresh, collision-free isolated recovery directory under `root` without
/// touching any active lease, unrecovered crash journal, or left-behind forced-exit snapshot.
///
/// # Errors
/// Returns an error if creating the chosen directory fails.
pub fn allocate_fresh_isolated_journal_dir(root: &Path, window_id: DesktopWindowId, now_epoch_ms: u64) -> Result<PathBuf, DesktopHostError> {
    let chosen = loop {
        let seq = allocate_instance_seq();
        let candidate = root.join(format!("instance-{}-s{}-win-{}", std::process::id(), seq, window_id.0));
        if !dir_occupies_journal(&candidate, now_epoch_ms) {
            break candidate;
        }
    };
    ensure_private_recovery_root(root).map_err(|err| DesktopHostError::io(format!("failed to create recovery dir `{}`", root.display()), err))?;
    std::fs::create_dir_all(&chosen).map_err(|err| DesktopHostError::io(format!("failed to create recovery dir `{}`", chosen.display()), err))?;
    Ok(chosen)
}

fn dir_occupies_journal(candidate: &Path, now_epoch_ms: u64) -> bool {
    dir_has_active_lease(candidate, now_epoch_ms) || dir_has_unrecovered_crash(candidate, now_epoch_ms) || dir_has_kept_recovery_snapshot(candidate)
}

/// Claim a crash-recovery directory under `root`, isolating `--new-instance` processes and
/// secondary windows away from active writers.
///
/// # Errors
/// Returns an error if creating the directory fails.
pub fn claim_isolated_journal_dir(
    root: &Path,
    new_instance: bool,
    window_id: DesktopWindowId,
    now_epoch_ms: u64,
) -> Result<PathBuf, DesktopHostError> {
    let base_candidate = if new_instance {
        root.join(format!("instance-{}-win-{}", std::process::id(), window_id.0))
    } else if window_id.0 == 1 {
        root.to_path_buf()
    } else {
        root.join(format!("win-{}", window_id.0))
    };

    if !new_instance || !dir_occupies_journal(&base_candidate, now_epoch_ms) {
        ensure_private_recovery_root(root)
            .and_then(|()| std::fs::create_dir_all(&base_candidate))
            .map_err(|err| DesktopHostError::io(format!("failed to create recovery dir `{}`", base_candidate.display()), err))?;
        return Ok(base_candidate);
    }
    allocate_fresh_isolated_journal_dir(root, window_id, now_epoch_ms)
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;

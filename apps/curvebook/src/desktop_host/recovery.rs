#![forbid(unsafe_code)]

//! Crash-recovery journal lease management, stale-directory discovery, and isolated journal allocation.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_doc::ErrorCode;
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_math::SafeClamp;
use curvebook_format::recovery::{JournalLockLease, is_lease_reclaimable};
use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend, RecoveryReport};

use super::DesktopWindowId;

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

/// Stable identifier of an open desktop window hosted by [`DesktopHostRuntime`].

pub(super) fn recovery_owner_for_window(window_id: DesktopWindowId) -> String {
    format!("curvebook-pid-{}-win-{}", std::process::id(), window_id.0)
}

const RECOVERY_LEASE_MAX_RENEW_INTERVAL_MS: u64 = 30_000;
const WALL_CLOCK_EPOCH_MIN_MS: u64 = 1_000_000_000_000;

fn lease_renewal_timestamp(journal: &CrashRecoveryJournal<DirectoryJournalBackend>) -> u64 {
    if journal.lease().acquired_epoch_ms >= WALL_CLOCK_EPOCH_MIN_MS { current_epoch_ms() } else { journal.lease().acquired_epoch_ms }
}

pub(super) fn renew_journal_lease_on_command(journal: &mut CrashRecoveryJournal<DirectoryJournalBackend>) -> Result<(), String> {
    let ts = lease_renewal_timestamp(journal);
    journal.renew_lease(ts).map_err(|err| format!("failed to renew recovery lease: {err}"))
}

pub(super) fn maybe_renew_journal_lease_periodically(journal: &mut CrashRecoveryJournal<DirectoryJournalBackend>) {
    if journal.lease().acquired_epoch_ms < WALL_CLOCK_EPOCH_MIN_MS {
        return;
    }
    let now_ms = current_epoch_ms();
    let interval_ms = (journal.lease().ttl_ms / 4).clamp_or_lo(1, RECOVERY_LEASE_MAX_RENEW_INTERVAL_MS);
    if now_ms.saturating_sub(journal.lease().acquired_epoch_ms) >= interval_ms
        && let Err(err) = journal.renew_lease(now_ms)
    {
        eprintln!("curvebook recovery lease renewal warning: {err}");
    }
}

pub(super) fn abort_journal_lease_best_effort(journal: CrashRecoveryJournal<DirectoryJournalBackend>) {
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
) -> Result<(Session, CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), String> {
    Session::open_dir_with_recovery_and_policy(dir, owner_id, ttl_ms, now_epoch_ms, path_policy.clone(), false)
        .map_err(|err| format!("failed to open recovery journal in `{}`: {err}", dir.display()))
}

/// Attach a crash-recovery journal to an already-loaded `session` without replaying any untrusted
/// prior WAL commands (`AUD-06-12`, `AUD-13-01`).
///
/// If `candidate_dir` turns out to hold a raced stale crash journal, the new lease is released and
/// any evicted stale lock lease is restored so `recover_stale_journals` can still reclaim it, and a
/// fresh isolated directory is allocated under `root` instead.
///
/// # Errors
/// Returns an error if locking or seeding the recovery snapshot fails.
pub fn open_fresh_journal_for_seeded_session(
    root: &Path,
    candidate_dir: &Path,
    window_id: DesktopWindowId,
    owner_id: &str,
    ttl_ms: u64,
    now_epoch_ms: u64,
    session: &Session,
) -> Result<(PathBuf, CrashRecoveryJournal<DirectoryJournalBackend>), String> {
    let (journal, report) = Session::open_dir_journal_lease_only(candidate_dir, owner_id, ttl_ms, now_epoch_ms)
        .map_err(|err| format!("failed to open recovery journal in `{}`: {err}", candidate_dir.display()))?;

    let had_prior_crash = report.recovered_from_stale_lock.is_some() || !report.recovered_commands.is_empty();
    let (final_dir, mut final_journal) = if had_prior_crash {
        let evicted_stale = report.recovered_from_stale_lock.clone();
        abort_journal_lease_best_effort(journal);
        if let Some(ref stale_lease) = evicted_stale {
            restore_evicted_stale_lease_best_effort(candidate_dir, stale_lease);
        }
        let fresh_dir = allocate_fresh_isolated_journal_dir(root, window_id, now_epoch_ms)?;
        let (fresh_journal, _) = Session::open_dir_journal_lease_only(&fresh_dir, owner_id, ttl_ms, now_epoch_ms)
            .map_err(|err| format!("failed to open fresh recovery journal in `{}`: {err}", fresh_dir.display()))?;
        (fresh_dir, fresh_journal)
    } else {
        (candidate_dir.to_path_buf(), journal)
    };

    if let Err(err) = session.checkpoint_journal(&mut final_journal) {
        abort_journal_lease_best_effort(final_journal);
        return Err(format!("failed to seed recovery snapshot in `{}`: {err}", final_dir.display()));
    }
    Ok((final_dir, final_journal))
}

pub(super) fn validate_path_with_policy(policy: &ExternalPathPolicy, path: &Path) -> Result<PathBuf, String> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err(format!("{}: path must not be empty", ErrorCode::BadInput.as_str()));
    }
    if raw.contains('\0') {
        return Err(format!("{}: path must not contain NUL bytes", ErrorCode::BadInput.as_str()));
    }
    match policy {
        ExternalPathPolicy::Unconstrained => Ok(path.to_path_buf()),
        #[cfg(not(target_arch = "wasm32"))]
        ExternalPathPolicy::Workdir(guard) => guard.resolve(raw.as_ref()).map_err(|err| err.to_string()),
        ExternalPathPolicy::RejectExternal => {
            Err(format!("{}: external filesystem access to `{}` is disabled by policy", ErrorCode::PathEscape.as_str(), path.display()))
        }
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
    let Ok(entries) = std::fs::read_dir(recovery_root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path.file_name().and_then(|n| n.to_str()).is_some_and(|name| name.starts_with("instance-") || name.starts_with("win-"))
                && dir_has_unrecovered_crash(path, now_epoch_ms)
        })
        .collect();
    dirs.sort();
    dirs
}

/// Allocate a fresh, collision-free isolated recovery directory under `root` without
/// touching any active lease or unrecovered crash journal.
///
/// # Errors
/// Returns an error if creating the chosen directory fails.
pub fn allocate_fresh_isolated_journal_dir(root: &Path, window_id: DesktopWindowId, now_epoch_ms: u64) -> Result<PathBuf, String> {
    let chosen = loop {
        let seq = allocate_instance_seq();
        let candidate = root.join(format!("instance-{}-s{}-win-{}", std::process::id(), seq, window_id.0));
        if !dir_has_active_lease(&candidate, now_epoch_ms) && !dir_has_unrecovered_crash(&candidate, now_epoch_ms) {
            break candidate;
        }
    };
    std::fs::create_dir_all(&chosen).map_err(|err| format!("failed to create recovery dir `{}`: {err}", chosen.display()))?;
    Ok(chosen)
}

fn dir_occupies_journal(candidate: &Path, now_epoch_ms: u64) -> bool {
    dir_has_active_lease(candidate, now_epoch_ms) || dir_has_unrecovered_crash(candidate, now_epoch_ms)
}

/// Claim a crash-recovery directory under `root`, isolating `--new-instance` processes and
/// secondary windows away from active writers.
///
/// # Errors
/// Returns an error if creating the directory fails.
pub fn claim_isolated_journal_dir(root: &Path, new_instance: bool, window_id: DesktopWindowId, now_epoch_ms: u64) -> Result<PathBuf, String> {
    let base_candidate = if new_instance {
        root.join(format!("instance-{}-win-{}", std::process::id(), window_id.0))
    } else if window_id.0 == 1 {
        root.to_path_buf()
    } else {
        root.join(format!("win-{}", window_id.0))
    };

    if !new_instance || !dir_occupies_journal(&base_candidate, now_epoch_ms) {
        std::fs::create_dir_all(&base_candidate).map_err(|err| format!("failed to create recovery dir `{}`: {err}", base_candidate.display()))?;
        return Ok(base_candidate);
    }
    allocate_fresh_isolated_journal_dir(root, window_id, now_epoch_ms)
}


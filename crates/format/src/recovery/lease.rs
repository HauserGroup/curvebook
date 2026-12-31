use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::FormatError;

use super::{CURRENT_LOCK_VERSION, CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend, RecoveryReport, default_v1};

/// Check whether `lease` may be reclaimed because its TTL expired or its same-host local PID died.
#[must_use]
pub fn is_lease_reclaimable(lease: &JournalLockLease, now_epoch_ms: u64) -> bool {
    lease.is_stale(now_epoch_ms) || is_dead_same_host_owner(&lease.owner_id, lease.host_id.as_deref())
}

/// Return `true` only when `lease_host_id` is present, matches the current machine's
/// [`curvebook_platform::local_host_fingerprint`], and `owner_id` encodes a dead local
/// `curvebook-pid-<N>` process.
///
/// Whenever `lease_host_id` is `None` (unknown/legacy lockfile) or differs from the current host
/// (such as a shared network directory), returns `false` so callers rely strictly on TTL expiry.
#[must_use]
pub fn is_dead_same_host_owner(owner_id: &str, lease_host_id: Option<&str>) -> bool {
    let Some(lease_host) = lease_host_id.map(str::trim).filter(|h| !h.is_empty()) else {
        return false;
    };
    let Some(current_host) = curvebook_platform::local_host_fingerprint() else {
        return false;
    };
    if lease_host != current_host {
        return false;
    }
    is_dead_local_owner(owner_id)
}

/// Return `true` only when `owner_id` encodes a local `curvebook-pid-<N>` owner whose OS
/// process is verified absent (`ESRCH` / missing `/proc/<pid>`), falling back to `false` (TTL)
/// whenever uncertain or on unsupported platforms.
#[must_use]
pub fn is_dead_local_owner(owner_id: &str) -> bool {
    let Some(pid) = parse_local_curvebook_pid(owner_id) else {
        return false;
    };
    if pid == std::process::id() {
        return false;
    }
    curvebook_platform::fs::is_pid_alive(pid) == Some(false)
}

fn parse_local_curvebook_pid(owner_id: &str) -> Option<u32> {
    let rest = owner_id.strip_prefix("curvebook-pid-")?;
    let pid_part = rest.split('-').next()?;
    let pid: u32 = pid_part.parse().ok()?;
    if pid == 0 || i32::try_from(pid).is_err() {
        return None;
    }
    Some(pid)
}

/// Refresh the on-disk `curvebook.lock` lease in `dir` if and only if `dir` exists as a regular
/// non-symlink directory and its current lease is owned by `owner_id`.
///
/// Serializes on `.curvebook.lock.evict`, preserves the current on-disk `document_path`, `host_id`,
/// and `ttl_ms`, monotonically advances `acquired_epoch_ms`, and never creates `dir` or resurrects
/// an already-released lockfile (returning `Ok(false)` when absent or owned by another writer).
pub fn renew_directory_lease_if_owned(dir: &Path, owner_id: &str, now_epoch_ms: u64) -> Result<bool, FormatError> {
    if owner_id.trim().is_empty() {
        return Err(FormatError::Io(String::from("journal lock owner_id must not be empty")));
    }
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => {}
        Ok(_) => return Err(FormatError::Io(format!("journal directory `{}` must be a regular non-symlink directory", dir.display()))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(FormatError::from(err)),
    }
    let mut backend = DirectoryJournalBackend::open_dir(dir)?;
    backend.renew_lease_if_owned(owner_id, now_epoch_ms)
}

/// Exclusive writer lease stored in `curvebook.lock` or serialized web-storage state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalLockLease {
    /// Persisted schema version of this lock lease (`1`).
    #[serde(default = "default_v1")]
    pub format_version: u32,
    /// Identifier of the session/process/tab holding the lock lease.
    pub owner_id: String,
    /// Epoch timestamp (milliseconds) when the lease was acquired or last renewed.
    pub acquired_epoch_ms: u64,
    /// Lease validity duration in milliseconds after `acquired_epoch_ms`.
    pub ttl_ms: u64,
    /// Optional host/machine fingerprint recorded when the lease was created, restricting local
    /// PID dead-owner reclamation to leases created on the same host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// Optional canonicalized path of the native project archive (`.curvebook` / `.cbk`) currently
    /// open in the session holding this lease (`R30.7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_path: Option<String>,
}

impl JournalLockLease {
    /// Construct a validated lease for `owner_id`, tagging `host_id` with the local host fingerprint when available.
    pub fn new(owner_id: impl Into<String>, acquired_epoch_ms: u64, ttl_ms: u64) -> Result<Self, FormatError> {
        let owner_id = owner_id.into();
        if owner_id.trim().is_empty() {
            return Err(FormatError::Io(String::from("journal lock owner_id must not be empty")));
        }
        Ok(Self {
            format_version: CURRENT_LOCK_VERSION,
            owner_id,
            acquired_epoch_ms,
            ttl_ms,
            host_id: curvebook_platform::local_host_fingerprint(),
            document_path: None,
        })
    }

    /// Override or clear the optional `host_id` machine fingerprint on this lease.
    #[must_use]
    pub fn with_host_id(mut self, host_id: Option<String>) -> Self {
        self.host_id = host_id.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        self
    }

    /// Override or clear the optional `document_path` open-project marker on this lease (`R30.7`).
    #[must_use]
    pub fn with_document_path(mut self, document_path: Option<String>) -> Self {
        self.document_path = document_path.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        self
    }

    /// Reject leases with unsupported `format_version` (`0` or `> CURRENT_LOCK_VERSION`).
    pub fn validate_version(&self) -> Result<(), FormatError> {
        if self.format_version == 0 || self.format_version > CURRENT_LOCK_VERSION {
            return Err(FormatError::UnsupportedSchemaVersion { version: self.format_version, max_supported: CURRENT_LOCK_VERSION });
        }
        Ok(())
    }

    /// Deserialize a lock lease from JSON bytes and validate its `format_version`.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, FormatError> {
        match serde_json::from_slice::<Self>(bytes) {
            Ok(mut lease) => {
                lease.validate_version()?;
                if lease.owner_id.trim().is_empty() {
                    return Err(FormatError::Json(String::from("journal lock owner_id must not be empty")));
                }
                if lease.host_id.as_deref().is_some_and(|h| h.trim().is_empty()) {
                    lease.host_id = None;
                }
                if lease.document_path.as_deref().is_some_and(|p| p.trim().is_empty()) {
                    lease.document_path = None;
                }
                Ok(lease)
            }
            Err(err) => {
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes)
                    && let Some(raw_ver) = value.get("format_version").and_then(serde_json::Value::as_u64)
                {
                    let version = u32::try_from(raw_ver).unwrap_or(u32::MAX);
                    if version == 0 || version > CURRENT_LOCK_VERSION {
                        return Err(FormatError::UnsupportedSchemaVersion { version, max_supported: CURRENT_LOCK_VERSION });
                    }
                }
                Err(FormatError::from(err))
            }
        }
    }

    /// Epoch timestamp (milliseconds, saturating) at which this lease becomes stale.
    pub fn expires_epoch_ms(&self) -> u64 {
        self.acquired_epoch_ms.saturating_add(self.ttl_ms)
    }

    /// Return `true` when `now_epoch_ms` has reached or exceeded the lease expiry timestamp.
    pub fn is_stale(&self, now_epoch_ms: u64) -> bool {
        now_epoch_ms >= self.expires_epoch_ms()
    }

    /// Alias indicating whether a new writer is permitted to evict and recover this lease.
    pub fn can_recover(&self, now_epoch_ms: u64) -> bool {
        self.is_stale(now_epoch_ms)
    }
}

static ISOLATED_FALLBACK_SEQ: AtomicU64 = AtomicU64::new(1);

/// Return `true` when `dir_name` matches CurveBook's isolated per-instance or secondary-window
/// recovery child directory naming convention (`instance-*` or `win-*`).
#[must_use]
pub fn is_isolated_journal_dir_name(dir_name: &str) -> bool {
    dir_name.starts_with("instance-") || dir_name.starts_with("win-")
}

/// Return `true` when `err` indicates that a recovery journal directory could not be acquired
/// because another live writer holds or concurrently claimed its lease (`R30.7`).
#[must_use]
pub fn is_lease_contention_error(err: &FormatError) -> bool {
    matches!(err, FormatError::LeaseContention { .. })
}

/// Canonicalize `path` when it exists on disk, falling back to the raw string representation.
/// Used to record and compare [`JournalLockLease::document_path`] across concurrent instances.
#[must_use]
pub fn canonicalize_document_path_string(path: &Path) -> String {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}

fn recovery_paths_equivalent(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

/// Active, non-reclaimable recovery lease discovered under a shared `recovery_root` (`R30.7`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveJournalLease {
    /// Journal directory (`recovery_root` or an isolated `instance-*` / `win-*` child).
    pub dir: PathBuf,
    /// Active lease metadata read from `dir/curvebook.lock`.
    pub lease: JournalLockLease,
}

/// Classification of every recovery journal directory under a shared `recovery_root` (`R30.7`).
///
/// Multi-journal crash-recovery rules:
/// 1. Directories with an active (non-reclaimable) lease belong to a live instance and are NEVER
///    evicted, modified, or replayed by another instance.
/// 2. Directories with a reclaimable (expired or dead-same-host) lease, or with no lease and
///    non-empty `ops.journal`, are returned in `stale_crash_dirs` sorted deterministically so each
///    crashed session is recovered into its own isolated window without cross-replay.
/// 3. Cleanly closed directories (no lease and empty/absent `ops.journal`) are ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryRootScan {
    /// Live journals currently held by active CurveBook instances/windows.
    pub active_leases: Vec<ActiveJournalLease>,
    /// Unrecovered crash journals safe to reclaim independently (never overlapping `active_leases`).
    pub stale_crash_dirs: Vec<PathBuf>,
}

fn classify_journal_dir(dir: &Path, now_epoch_ms: u64, scan: &mut RecoveryRootScan) {
    if !dir.is_dir() {
        return;
    }
    let Ok(backend) = DirectoryJournalBackend::open_dir(dir) else {
        return;
    };
    match backend.read_lease() {
        Ok(Some(lease)) => {
            if is_lease_reclaimable(&lease, now_epoch_ms) {
                scan.stale_crash_dirs.push(dir.to_path_buf());
            } else {
                scan.active_leases.push(ActiveJournalLease { dir: dir.to_path_buf(), lease });
            }
        }
        Ok(None) => {
            if backend.read_journal_bytes().is_ok_and(|bytes| bytes.iter().any(|b| !b.is_ascii_whitespace())) {
                scan.stale_crash_dirs.push(dir.to_path_buf());
            }
        }
        Err(_) => {}
    }
}

/// Scan `root` (the primary journal directory) and every immediate isolated child directory
/// (`instance-*` / `win-*`), partitioning live active leases from unrecovered crash directories
/// according to the `R30.7` multi-journal crash-recovery rules.
#[must_use]
pub fn scan_recovery_root(root: &Path, now_epoch_ms: u64) -> RecoveryRootScan {
    let mut scan = RecoveryRootScan::default();
    classify_journal_dir(root, now_epoch_ms, &mut scan);
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() && path.file_name().and_then(|n| n.to_str()).is_some_and(is_isolated_journal_dir_name) {
                classify_journal_dir(&path, now_epoch_ms, &mut scan);
            }
        }
    }
    scan.active_leases.sort_by(|a, b| a.dir.cmp(&b.dir));
    scan.stale_crash_dirs.sort();
    scan
}

/// Find every active (non-reclaimable) recovery lease under `root` whose recorded `document_path`
/// refers to the same project file as `document_path`, excluding `exclude_dir` (the caller's own
/// journal directory) when provided (`R30.7`).
#[must_use]
pub fn find_concurrent_document_leases(root: &Path, document_path: &Path, exclude_dir: Option<&Path>, now_epoch_ms: u64) -> Vec<ActiveJournalLease> {
    let scan = scan_recovery_root(root, now_epoch_ms);
    scan.active_leases
        .into_iter()
        .filter(|active| {
            if let Some(excluded) = exclude_dir
                && recovery_paths_equivalent(&active.dir, excluded)
            {
                return false;
            }
            active.lease.document_path.as_deref().is_some_and(|recorded| recovery_paths_equivalent(Path::new(recorded), document_path))
        })
        .collect()
}

/// Outcome returned by [`open_or_fallback_isolated_dir`] (`R30.7`).
#[derive(Debug)]
pub struct IsolatedJournalOpen {
    /// Final directory owning the opened recovery journal (`preferred_dir` or an isolated fallback).
    pub dir: PathBuf,
    /// Live recovery journal holding the exclusive lease for `dir`.
    pub journal: CrashRecoveryJournal<DirectoryJournalBackend>,
    /// Recovery report for `dir` (empty when `fell_back_to_isolated` is `true`).
    pub report: RecoveryReport,
    /// `true` when `preferred_dir` was actively leased by another instance and a fresh isolated
    /// journal directory under `root` was allocated instead.
    pub fell_back_to_isolated: bool,
}

fn dir_is_occupied_by_lease_or_crash(candidate: &Path) -> bool {
    if !candidate.is_dir() {
        return false;
    }
    let Ok(backend) = DirectoryJournalBackend::open_dir(candidate) else {
        return false;
    };
    match backend.read_lease() {
        Ok(Some(_)) => true,
        Ok(None) => backend.read_journal_bytes().is_ok_and(|bytes| bytes.iter().any(|b| !b.is_ascii_whitespace())),
        Err(_) => false,
    }
}

fn sanitize_fallback_prefix(prefix: &str) -> String {
    let cleaned: String = prefix.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(48).collect();
    if cleaned.is_empty() { format!("{}", std::process::id()) } else { cleaned }
}

/// Open `preferred_dir` for crash recovery, falling back to a fresh isolated `instance-*` directory
/// under `root` whenever `preferred_dir` is actively leased by another live instance (`R30.7`).
///
/// Guarantees:
/// - Never evicts or replays an active primary lease.
/// - Never allocates an isolated directory that already has an active lease or unrecovered crash.
/// - Non-contention errors (e.g., unsupported future schema version or corrupt snapshot) are
///   returned directly rather than masked by fallback.
pub fn open_or_fallback_isolated_dir(
    root: &Path,
    preferred_dir: &Path,
    fallback_prefix: &str,
    owner_id: impl Into<String>,
    ttl_ms: u64,
    now_epoch_ms: u64,
) -> Result<IsolatedJournalOpen, FormatError> {
    let owner_id = owner_id.into();
    std::fs::create_dir_all(root)?;
    let preferred_backend = DirectoryJournalBackend::open_dir(preferred_dir)?;
    match CrashRecoveryJournal::open_or_recover(preferred_backend, owner_id.clone(), ttl_ms, now_epoch_ms) {
        Ok((journal, report)) => Ok(IsolatedJournalOpen { dir: preferred_dir.to_path_buf(), journal, report, fell_back_to_isolated: false }),
        Err(err) if is_lease_contention_error(&err) => {
            let safe_prefix = sanitize_fallback_prefix(fallback_prefix);
            for _ in 0..64 {
                let seq = ISOLATED_FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
                let candidate = root.join(format!("instance-{safe_prefix}-s{seq}"));
                if dir_is_occupied_by_lease_or_crash(&candidate) {
                    continue;
                }
                let iso_backend = DirectoryJournalBackend::open_dir(&candidate)?;
                match CrashRecoveryJournal::open_or_recover(iso_backend, owner_id.clone(), ttl_ms, now_epoch_ms) {
                    Ok((journal, report)) => {
                        return Ok(IsolatedJournalOpen { dir: candidate, journal, report, fell_back_to_isolated: true });
                    }
                    Err(iso_err) if is_lease_contention_error(&iso_err) => continue,
                    Err(iso_err) => return Err(iso_err),
                }
            }
            Err(FormatError::Io(String::from("failed to allocate an uncontended isolated recovery journal directory")))
        }
        Err(err) => Err(err),
    }
}

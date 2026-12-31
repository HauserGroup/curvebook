#![forbid(unsafe_code)]

//! Discovery, liveness verification, and per-item restore/discard for unsaved work kept on disk
//! when CurveBook exits without asking (Dock > Quit, logging out, a forced `app.quit`).
//!
//! Every recovery folder can hold such work: the recovery root (window 1), `win-N`, and
//! `instance-*`.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use curvebook_doc::ProjectDocument;
use curvebook_engine::Session;
use curvebook_format::recovery::{is_dead_same_host_owner, is_isolated_journal_dir_name};
use curvebook_format::{DirectoryJournalBackend, FormatError, JournalBackend, SNAPSHOT_FILE_NAME};
use curvebook_ui_egui::egui_shell::app_modals::LeftBehindRecoveryItem;
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde::{Deserialize, Serialize};

use super::DesktopHostError;
use super::recovery::{current_epoch_ms, paths_contain_equivalent};
use super::runtime::DesktopHostRuntime;
use super::types::DesktopWindowId;

/// Metadata filename written atomically alongside `snapshot.curvebook` when CurveBook
/// exits with unsaved work kept on disk.
pub(super) const KEPT_WORK_META_FILE_NAME: &str = "kept_work.json";
const CURRENT_KEPT_WORK_META_VERSION: u32 = 1;
const MAX_KEPT_WORK_META_BYTES: usize = 64 * 1024;
const EVICTION_LOCK_FILE_NAME: &str = ".curvebook.lock.evict";
/// Fallback TTL for corrupt/unparseable `.curvebook.lock.evict` files (matches `EVICTION_LOCK_TTL_MS`
/// in `curvebook-format`: 5 seconds), so fresh partial writes fail closed while abandoned corrupt
/// guards expire instead of trapping a recovery folder forever.
const EVICTION_LOCK_FALLBACK_TTL_MS: u64 = 5_000;
/// Item identifier of work kept in the recovery root itself (window 1 of the normal app).
const PRIMARY_ITEM_ID: &str = "primary";
const SNAPSHOT_META_FILE_NAME: &str = "snapshot.meta.json";
const SNAPSHOT_PENDING_META_FILE_NAME: &str = "snapshot.pending.meta.json";

/// Maximum number of kept-recovery child workspaces retained automatically across launches.
pub const MAX_KEPT_RECOVERY_ENTRIES: usize = 32;
/// Maximum age (30 days) before an abandoned kept-recovery child workspace expires automatically.
pub const MAX_KEPT_RECOVERY_AGE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptRecoveryMetadata {
    format_version: u32,
    owner_id: String,
    pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host_id: Option<String>,
    saved_epoch_ms: u64,
    #[serde(default)]
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_file_path: Option<String>,
    #[serde(default)]
    sheet_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct EvictionLockProbe {
    owner_id: String,
    acquired_wall_ms: u64,
    ttl_ms: u64,
    #[serde(default)]
    host_id: Option<String>,
}

/// Discovered left-behind unsaved workspace whose owner has closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRecoveryWorkEntry {
    /// Stable identifier: `primary` for the recovery root, else the folder's name (e.g. `win-2`).
    pub id: String,
    /// Full path to the recovery directory.
    pub dir: PathBuf,
    /// Human-readable project title (empty when untitled).
    pub title: String,
    /// Original file basename if the session had an associated file path.
    pub source_file_name: Option<String>,
    /// Original file path if recorded in metadata.
    pub source_file_path: Option<PathBuf>,
    /// Total sheet count in the snapshot when readable.
    pub sheet_count: Option<usize>,
    /// `true` when `snapshot.curvebook` exists on disk but could not be parsed.
    pub unreadable: bool,
    /// `true` when `unreadable` only because a newer CurveBook version wrote the snapshot.
    pub newer_version: bool,
    /// Approximate age in whole days since this workspace was saved, when known.
    pub age_days: Option<u64>,
}

impl KeptRecoveryWorkEntry {
    /// Convert this host entry into the UI modal row model (omitting raw internal directory paths).
    #[must_use]
    pub fn to_ui_item(&self) -> LeftBehindRecoveryItem {
        LeftBehindRecoveryItem {
            id: self.id.clone(),
            title: self.title.clone(),
            source_file_name: self.source_file_name.clone(),
            sheet_count: self.sheet_count,
            unreadable: self.unreadable,
            newer_version: self.newer_version,
            age_days: self.age_days,
        }
    }
}

/// Parse the OS PID embedded in an `instance-<pid>-...` isolated recovery directory name.
#[must_use]
pub(super) fn parse_instance_dir_pid(dir_name: &str) -> Option<u32> {
    let rest = dir_name.strip_prefix("instance-")?;
    let pid_part = rest.split('-').next()?;
    let pid: u32 = pid_part.parse().ok()?;
    if pid == 0 || i32::try_from(pid).is_err() {
        return None;
    }
    Some(pid)
}

fn is_regular_non_symlink_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_file())
}

fn is_regular_non_symlink_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
}

/// Atomically persist lightweight metadata for an unsaved snapshot kept on forced exit.
pub(super) fn write_kept_recovery_metadata_best_effort(dir: &Path, owner_id: &str, session: &Session) {
    let meta_path = dir.join(KEPT_WORK_META_FILE_NAME);
    if let Ok(meta) = std::fs::symlink_metadata(&meta_path)
        && (meta.file_type().is_symlink() || !meta.is_file())
    {
        return;
    }
    let doc = session.document();
    let record = KeptRecoveryMetadata {
        format_version: CURRENT_KEPT_WORK_META_VERSION,
        owner_id: owner_id.to_owned(),
        pid: std::process::id(),
        host_id: curvebook_platform::local_host_fingerprint(),
        saved_epoch_ms: current_epoch_ms(),
        title: doc.title.clone(),
        source_file_path: session.file_path().map(|p| p.to_string_lossy().into_owned()),
        sheet_count: doc.total_sheet_count(),
    };
    if let Ok(bytes) = serde_json::to_vec(&record) {
        let _ = curvebook_platform::fs::write_atomic(&meta_path, &bytes);
    }
}

/// Remove `kept_work.json` if present as a regular non-symlink file.
pub(super) fn remove_kept_recovery_metadata_best_effort(dir: &Path) {
    let meta_path = dir.join(KEPT_WORK_META_FILE_NAME);
    if is_regular_non_symlink_file(&meta_path) {
        let _ = std::fs::remove_file(&meta_path);
    }
}

fn read_kept_recovery_metadata(dir: &Path) -> Option<KeptRecoveryMetadata> {
    let meta_path = dir.join(KEPT_WORK_META_FILE_NAME);
    if !is_regular_non_symlink_file(&meta_path) {
        return None;
    }
    let bytes = curvebook_platform::fs::read_regular_file_bytes_if_exists(&meta_path, MAX_KEPT_WORK_META_BYTES).ok()??;
    let parsed: KeptRecoveryMetadata = serde_json::from_slice(&bytes).ok()?;
    if parsed.format_version == CURRENT_KEPT_WORK_META_VERSION { Some(parsed) } else { None }
}

fn file_mtime_epoch_ms(meta: &std::fs::Metadata) -> Option<u64> {
    let dur = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(u64::try_from(dur.as_millis()).unwrap_or(u64::MAX))
}

fn has_live_eviction_lock(dir: &Path, now_epoch_ms: u64) -> bool {
    let evict_path = dir.join(EVICTION_LOCK_FILE_NAME);
    let meta = match std::fs::symlink_metadata(&evict_path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return true;
    }
    let fallback_live_by_mtime =
        || file_mtime_epoch_ms(&meta).is_none_or(|mtime_ms| now_epoch_ms < mtime_ms.saturating_add(EVICTION_LOCK_FALLBACK_TTL_MS));
    let bytes = match curvebook_platform::fs::read_regular_file_bytes_if_exists(&evict_path, MAX_KEPT_WORK_META_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return false,
        Err(_) => return fallback_live_by_mtime(),
    };
    match serde_json::from_slice::<EvictionLockProbe>(&bytes) {
        Ok(existing) => {
            !existing.owner_id.trim().is_empty()
                && !is_dead_same_host_owner(&existing.owner_id, existing.host_id.as_deref())
                && now_epoch_ms < existing.acquired_wall_ms.saturating_add(existing.ttl_ms)
        }
        Err(_) => fallback_live_by_mtime(),
    }
}

/// Whether a lockless snapshot must be left alone because its owner may still be running.
///
/// The kept-work record is written while the owner still holds the folder's lock, so a record in a
/// folder without a lock proves the owner let go of it. The process number is then ignored, because
/// the system may since have given it to another program. Only an `instance-<pid>-*` folder without
/// a record falls back to asking whether that process still runs.
fn unrecorded_owner_appears_alive(dir: &Path, dir_name: &str, current_pid: u32, pid_alive: &dyn Fn(u32) -> Option<bool>) -> bool {
    if is_regular_non_symlink_file(&dir.join(KEPT_WORK_META_FILE_NAME)) {
        return false;
    }
    parse_instance_dir_pid(dir_name).is_some_and(|pid| pid != current_pid && pid_alive(pid) == Some(true))
}

/// Verify that `dir` (already known to be a recovery folder) holds a left-behind forced-exit
/// snapshot whose owning instance is genuinely closed (no active lock, no pending WAL crash,
/// not open in this runtime, and no sign of a running owner).
fn is_kept_recovery_dir_closed(
    dir: &Path,
    open_dirs: &[PathBuf],
    now_epoch_ms: u64,
    current_pid: u32,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> bool {
    if !is_regular_non_symlink_dir(dir) {
        return false;
    }
    let Some(dir_name) = dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if paths_contain_equivalent(open_dirs, dir) {
        return false;
    }
    if has_live_eviction_lock(dir, now_epoch_ms) {
        return false;
    }
    let Ok(backend) = DirectoryJournalBackend::open_dir(dir) else {
        return false;
    };
    // Any lockfile (active lease, stale crash lease, or corrupt/future lockfile) is NOT a
    // cleanly released forced-exit snapshot: live leases belong to active peers, stale leases
    // belong to crash recovery, and corrupt lockfiles must never be touched automatically.
    match backend.read_lease() {
        Ok(None) => {}
        Ok(Some(_)) | Err(_) => return false,
    }
    match backend.read_journal_bytes() {
        Ok(bytes) if !bytes.iter().any(|b| !b.is_ascii_whitespace()) => {}
        Ok(_) | Err(_) => return false,
    }
    if !is_regular_non_symlink_file(&dir.join(SNAPSHOT_FILE_NAME)) {
        return false;
    }
    !unrecorded_owner_appears_alive(dir, dir_name, current_pid, pid_alive)
}

/// Whether the snapshot in `dir` holds work that must not be overwritten: it has at least one
/// sheet, or it cannot be read and so might have.
pub(super) fn dir_snapshot_holds_work(dir: &Path) -> bool {
    is_regular_non_symlink_file(&dir.join(SNAPSHOT_FILE_NAME)) && read_snapshot(dir).map_or(true, |doc| doc.total_sheet_count() > 0)
}

fn read_snapshot(dir: &Path) -> Result<ProjectDocument, SnapshotUnreadable> {
    let bytes = curvebook_platform::fs::read_regular_file_bytes(&dir.join(SNAPSHOT_FILE_NAME), curvebook_format::MAX_ARCHIVE_FILE_BYTES)
        .map_err(|_| SnapshotUnreadable { newer_version: false })?;
    curvebook_format::open_project_bytes(&bytes).map_err(|err| SnapshotUnreadable {
        newer_version: matches!(err, FormatError::UnsupportedSchemaVersion { version, max_supported } if version > max_supported),
    })
}

struct SnapshotUnreadable {
    newer_version: bool,
}

/// Describe the kept work in `dir`, or `None` when its snapshot has no sheets to restore.
fn inspect_kept_recovery_dir(id: String, dir: &Path, now_epoch_ms: u64) -> Option<KeptRecoveryWorkEntry> {
    let kept_meta = read_kept_recovery_metadata(dir);
    let source_file_path = kept_meta.as_ref().and_then(|m| m.source_file_path.as_deref()).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from);
    let source_file_name = source_file_path.as_ref().and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned));

    let recorded_title = kept_meta.as_ref().map(|m| m.title.trim().to_owned()).unwrap_or_default();
    let (title, sheet_count, newer_version) = match read_snapshot(dir) {
        Ok(doc) if doc.total_sheet_count() == 0 => return None,
        Ok(doc) => {
            let title = if doc.title.trim().is_empty() { recorded_title } else { doc.title.trim().to_owned() };
            (title, Some(doc.total_sheet_count()), false)
        }
        Err(err) => (recorded_title, None, err.newer_version),
    };
    let ts_ms = kept_entry_timestamp_ms(dir);
    let age_days = (ts_ms > 0).then(|| now_epoch_ms.saturating_sub(ts_ms) / (24 * 60 * 60 * 1000));
    Some(KeptRecoveryWorkEntry {
        id,
        dir: dir.to_path_buf(),
        title,
        source_file_name,
        source_file_path,
        sheet_count,
        unreadable: sheet_count.is_none(),
        newer_version,
        age_days,
    })
}

/// Scan `recovery_root` and its window folders for left-behind unsaved workspaces.
///
/// Never deletes or modifies any files on disk and skips any directory whose lock or PID
/// indicates a still-running peer instance.
#[must_use]
pub fn scan_kept_recovery_work(recovery_root: &Path, open_dirs: &[PathBuf], now_epoch_ms: u64) -> Vec<KeptRecoveryWorkEntry> {
    scan_kept_recovery_work_with(recovery_root, open_dirs, now_epoch_ms, std::process::id(), &curvebook_platform::fs::is_pid_alive)
}

/// Like [`scan_kept_recovery_work`], with an explicit `current_pid` and `pid_alive` probe for
/// deterministic cross-platform testing of live vs. dead peer instances.
#[must_use]
pub fn scan_kept_recovery_work_with(
    recovery_root: &Path,
    open_dirs: &[PathBuf],
    now_epoch_ms: u64,
    current_pid: u32,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> Vec<KeptRecoveryWorkEntry> {
    if !is_regular_non_symlink_dir(recovery_root) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(recovery_root) else {
        return Vec::new();
    };
    let mut candidates: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter_map(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).filter(|name| is_isolated_journal_dir_name(name))?.to_owned();
            Some((name, path))
        })
        .collect();
    candidates.sort();
    candidates.insert(0, (String::from(PRIMARY_ITEM_ID), recovery_root.to_path_buf()));
    candidates
        .into_iter()
        .filter(|(_, dir)| is_kept_recovery_dir_closed(dir, open_dirs, now_epoch_ms, current_pid, pid_alive))
        .filter_map(|(id, dir)| inspect_kept_recovery_dir(id, &dir, now_epoch_ms))
        .collect()
}

fn is_orphaned_recovery_temp_name(name: &str) -> bool {
    const PREFIXES: [&str; 4] = [".curvebook.", ".snapshot.", ".kept_work.", ".ops.journal."];
    PREFIXES.iter().any(|p| name.starts_with(p)) && (name.contains(".tmp.") || name.ends_with(".tmp"))
}

fn kept_entry_timestamp_ms(dir: &Path) -> u64 {
    if let Some(meta) = read_kept_recovery_metadata(dir)
        && meta.saved_epoch_ms > 0
    {
        return meta.saved_epoch_ms;
    }
    std::fs::symlink_metadata(dir.join(SNAPSHOT_FILE_NAME)).ok().and_then(|meta| file_mtime_epoch_ms(&meta)).unwrap_or(0)
}

/// Prune expired (`age >= MAX_KEPT_RECOVERY_AGE_MS`) or excess (oldest beyond
/// `MAX_KEPT_RECOVERY_ENTRIES`) closed kept-recovery child directories under `recovery_root`.
///
/// Never touches `recovery_root` itself (`primary`), open directories, live peers, active leases,
/// unrecovered crashes, or snapshots created by newer CurveBook schema versions.
#[must_use]
pub fn prune_kept_recovery_work(recovery_root: &Path, open_dirs: &[PathBuf], now_epoch_ms: u64) -> usize {
    prune_kept_recovery_work_with(
        recovery_root,
        open_dirs,
        now_epoch_ms,
        std::process::id(),
        &curvebook_platform::fs::is_pid_alive,
        MAX_KEPT_RECOVERY_ENTRIES,
        MAX_KEPT_RECOVERY_AGE_MS,
    )
}

/// Like [`prune_kept_recovery_work`], with explicit `current_pid`, `pid_alive` probe, count cap,
/// and age ceiling for deterministic unit testing.
#[must_use]
pub fn prune_kept_recovery_work_with(
    recovery_root: &Path,
    open_dirs: &[PathBuf],
    now_epoch_ms: u64,
    current_pid: u32,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
    max_entries: usize,
    max_age_ms: u64,
) -> usize {
    let entries = scan_kept_recovery_work_with(recovery_root, open_dirs, now_epoch_ms, current_pid, pid_alive);
    let mut eligible: Vec<(u64, String, PathBuf)> = entries
        .into_iter()
        .filter(|entry| entry.id != PRIMARY_ITEM_ID && !entry.newer_version && !entry.unreadable && entry.dir != recovery_root)
        .map(|entry| (kept_entry_timestamp_ms(&entry.dir), entry.id, entry.dir))
        .collect();
    // Sort newest-first so the newest `max_entries` items are retained.
    eligible.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut kept = 0usize;
    let mut removed = 0usize;
    for (ts_ms, _id, dir) in eligible {
        let expired = max_age_ms > 0 && ts_ms > 0 && now_epoch_ms.saturating_sub(ts_ms) >= max_age_ms;
        if expired || kept >= max_entries {
            if remove_known_kept_recovery_dir_safely(recovery_root, &dir).is_ok() {
                removed = removed.saturating_add(1);
            }
        } else {
            kept = kept.saturating_add(1);
        }
    }
    removed
}

struct EvictionGuard(PathBuf);

impl Drop for EvictionGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn try_acquire_eviction_lock(dir: &Path, now_epoch_ms: u64) -> Result<EvictionGuard, DesktopHostError> {
    let evict_path = dir.join(EVICTION_LOCK_FILE_NAME);
    if has_live_eviction_lock(dir, now_epoch_ms) {
        return Err(DesktopHostError::RecoveryJournal(format!("recovery directory `{}` is locked for eviction", dir.display())));
    }
    // Remove only an already-verified expired regular lockfile before exclusive `create_new`.
    if is_regular_non_symlink_file(&evict_path) && !has_live_eviction_lock(dir, now_epoch_ms) {
        let _ = std::fs::remove_file(&evict_path);
    }
    let payload = serde_json::json!({
        "owner_id": format!("kept-prune-{}-{now_epoch_ms}", std::process::id()),
        "acquired_wall_ms": now_epoch_ms,
        "ttl_ms": EVICTION_LOCK_FALLBACK_TTL_MS,
        "host_id": curvebook_platform::local_host_fingerprint(),
    });
    let bytes = serde_json::to_vec(&payload)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to serialize eviction lock for `{}`: {err}", dir.display())))?;
    let confined = curvebook_platform::ConfinedDir::open_ambient(dir)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to open recovery dir `{}`: {err}", dir.display())))?;
    confined
        .write_new_file(Path::new(EVICTION_LOCK_FILE_NAME), &bytes)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to acquire eviction lock on `{}`: {err}", dir.display())))?;
    Ok(EvictionGuard(evict_path))
}

fn remove_known_kept_recovery_dir_safely(root: &Path, dir: &Path) -> Result<(), DesktopHostError> {
    let is_root = dir == root;
    let is_window_dir = dir.parent() == Some(root) && dir.file_name().and_then(|n| n.to_str()).is_some_and(is_isolated_journal_dir_name);
    if !is_root && !is_window_dir {
        return Err(DesktopHostError::RecoveryJournal(format!(
            "refusing to discard recovery directory `{}` outside `{}`",
            dir.display(),
            root.display()
        )));
    }
    if !is_regular_non_symlink_dir(dir) {
        return Err(DesktopHostError::RecoveryJournal(format!("refusing to discard non-directory or symlink recovery path `{}`", dir.display())));
    }
    let _evict_guard = try_acquire_eviction_lock(dir, current_epoch_ms())?;
    // Re-verify under the exclusive eviction lock that no peer acquired a lease or wrote a WAL.
    let backend = DirectoryJournalBackend::open_dir(dir)
        .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to re-check recovery directory `{}`: {err}", dir.display())))?;
    match backend.read_lease() {
        Ok(None) => {}
        Ok(Some(_)) | Err(_) => {
            return Err(DesktopHostError::RecoveryJournal(format!("refusing to discard `{}` because a lease is now present", dir.display())));
        }
    }
    match backend.read_journal_bytes() {
        Ok(bytes) if !bytes.iter().any(|b| !b.is_ascii_whitespace()) => {}
        Ok(_) | Err(_) => {
            return Err(DesktopHostError::RecoveryJournal(format!(
                "refusing to discard `{}` because uncheckpointed journal records exist",
                dir.display()
            )));
        }
    }
    for file_name in
        [SNAPSHOT_FILE_NAME, KEPT_WORK_META_FILE_NAME, SNAPSHOT_META_FILE_NAME, SNAPSHOT_PENDING_META_FILE_NAME, curvebook_format::JOURNAL_FILE_NAME]
    {
        let candidate = dir.join(file_name);
        if is_regular_non_symlink_file(&candidate) {
            std::fs::remove_file(&candidate).map_err(|err| DesktopHostError::io(format!("failed to remove `{}`", candidate.display()), err))?;
        }
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let os_name = entry.file_name();
            if let Some(name) = os_name.to_str()
                && is_orphaned_recovery_temp_name(name)
            {
                let candidate = entry.path();
                if is_regular_non_symlink_file(&candidate) {
                    let _ = std::fs::remove_file(&candidate);
                }
            }
        }
    }
    drop(_evict_guard);
    // Best-effort remove the now-empty window directory; leave intact if unexpected files remain.
    if is_window_dir {
        let _ = std::fs::remove_dir(dir);
    }
    Ok(())
}

impl DesktopHostRuntime {
    /// Currently discovered left-behind unsaved workspaces awaiting user Restore or Discard.
    #[must_use]
    pub fn kept_recovery_work(&self) -> &[KeptRecoveryWorkEntry] {
        &self.kept_recovery_work
    }

    /// Scan `config.recovery_root` for left-behind unsaved workspaces and, if any exist, open the recovery prompt modal on `target_window_id`.
    ///
    /// Never deletes anything automatically and skips every directory belonging to an active
    /// or still-running instance.
    #[must_use]
    pub fn scan_and_offer_kept_recovery_work(&mut self, target_window_id: DesktopWindowId, now_epoch_ms: u64) -> Vec<KeptRecoveryWorkEntry> {
        self.scan_and_offer_kept_recovery_work_with(target_window_id, now_epoch_ms, std::process::id(), &curvebook_platform::fs::is_pid_alive)
    }

    /// Like [`Self::scan_and_offer_kept_recovery_work`], with an explicit `current_pid` and
    /// `pid_alive` probe for testing live vs. closed separate instances.
    #[must_use]
    pub fn scan_and_offer_kept_recovery_work_with(
        &mut self,
        target_window_id: DesktopWindowId,
        now_epoch_ms: u64,
        current_pid: u32,
        pid_alive: &dyn Fn(u32) -> Option<bool>,
    ) -> Vec<KeptRecoveryWorkEntry> {
        let Some(root) = self.config.recovery_root.clone() else {
            self.kept_recovery_work.clear();
            return Vec::new();
        };
        let open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        // Never auto-delete left-behind user work on startup; keep items on disk until the user chooses.
        let found = scan_kept_recovery_work_with(&root, &open_dirs, now_epoch_ms, current_pid, pid_alive);
        self.kept_recovery_work = found.clone();
        if !found.is_empty()
            && let Ok(win) = self.window_mut(target_window_id)
        {
            let ui_items = found.iter().map(KeptRecoveryWorkEntry::to_ui_item).collect();
            win.app_mut().egui_views.app_modals.open_recovery_prompt(ui_items);
        }
        found
    }

    /// Restore a single left-behind unsaved workspace (`item_id`) into a new desktop window,
    /// leaving all other left-behind items untouched on disk and in the recovery prompt list.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if `item_id` is unknown, unreadable, currently in use by a
    /// live instance, or fails snapshot replay.
    pub fn restore_kept_recovery_work(
        &mut self,
        prompt_window_id: DesktopWindowId,
        item_id: &str,
        viewport: ViewportMetrics,
        now_epoch_ms: u64,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        let entry = self
            .kept_recovery_work
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
            .ok_or_else(|| DesktopHostError::RecoveryJournal(format!("unknown left-behind recovery item `{item_id}`")))?;
        if entry.unreadable {
            return Err(DesktopHostError::RecoveryJournal(format!(
                "recovery snapshot `{}` is unreadable and cannot be restored",
                entry.dir.display()
            )));
        }
        let open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        if !is_kept_recovery_dir_closed(&entry.dir, &open_dirs, now_epoch_ms, std::process::id(), &curvebook_platform::fs::is_pid_alive) {
            return Err(DesktopHostError::RecoveryJournal(format!(
                "recovery directory `{}` is no longer available or is held by a running instance",
                entry.dir.display()
            )));
        }

        let new_win_id = self.recover_window_from_dir(entry.dir.clone(), viewport, now_epoch_ms)?;
        remove_kept_recovery_metadata_best_effort(&entry.dir);
        self.kept_recovery_work.retain(|item| item.id != item_id);
        if let Ok(prompt_win) = self.window_mut(prompt_window_id) {
            prompt_win.app_mut().egui_views.app_modals.remove_recovery_prompt_item(item_id);
        }
        Ok(new_win_id)
    }

    /// Permanently discard a single left-behind unsaved workspace (`item_id`) after explicit user
    /// confirmation, leaving all other left-behind items untouched on disk.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if `item_id` is unknown, held by a live instance, or cannot
    /// be removed safely.
    pub fn discard_kept_recovery_work(
        &mut self,
        prompt_window_id: DesktopWindowId,
        item_id: &str,
        now_epoch_ms: u64,
    ) -> Result<(), DesktopHostError> {
        let root =
            self.config.recovery_root.clone().ok_or_else(|| DesktopHostError::RecoveryJournal(String::from("recovery root is not configured")))?;
        let entry = self
            .kept_recovery_work
            .iter()
            .find(|item| item.id == item_id)
            .cloned()
            .ok_or_else(|| DesktopHostError::RecoveryJournal(format!("unknown left-behind recovery item `{item_id}`")))?;
        let open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        if !is_kept_recovery_dir_closed(&entry.dir, &open_dirs, now_epoch_ms, std::process::id(), &curvebook_platform::fs::is_pid_alive) {
            return Err(DesktopHostError::RecoveryJournal(format!(
                "refusing to discard `{}` because its owning instance may still be running",
                entry.dir.display()
            )));
        }
        remove_known_kept_recovery_dir_safely(&root, &entry.dir)?;
        self.kept_recovery_work.retain(|item| item.id != item_id);
        if let Ok(prompt_win) = self.window_mut(prompt_window_id) {
            prompt_win.app_mut().egui_views.app_modals.remove_recovery_prompt_item(item_id);
        }
        Ok(())
    }

    /// User-triggered cleanup: remove eligible closed child items at least `min_age_ms` old and
    /// refresh the open recovery prompt list.
    #[must_use]
    pub fn discard_kept_recovery_work_older_than(&mut self, prompt_window_id: DesktopWindowId, min_age_ms: u64, now_epoch_ms: u64) -> usize {
        let Some(root) = self.config.recovery_root.clone() else {
            return 0;
        };
        let open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        let removed = prune_kept_recovery_work_with(
            &root,
            &open_dirs,
            now_epoch_ms,
            std::process::id(),
            &curvebook_platform::fs::is_pid_alive,
            usize::MAX,
            min_age_ms,
        );
        let found = scan_kept_recovery_work_with(&root, &open_dirs, now_epoch_ms, std::process::id(), &curvebook_platform::fs::is_pid_alive);
        self.kept_recovery_work = found.clone();
        if let Ok(prompt_win) = self.window_mut(prompt_window_id) {
            if found.is_empty() {
                prompt_win.app_mut().egui_views.app_modals.recovery_prompt = None;
                prompt_win.app_mut().egui_views.app_modals.pending_recovery_prompt_action = None;
            } else {
                let ui_items = found.iter().map(KeptRecoveryWorkEntry::to_ui_item).collect();
                prompt_win.app_mut().egui_views.app_modals.open_recovery_prompt(ui_items);
            }
        }
        removed
    }

    /// Dismiss the recovery prompt modal on `prompt_window_id` while leaving all remaining
    /// left-behind items completely untouched on disk for the next launch.
    pub fn dismiss_kept_recovery_prompt(&mut self, prompt_window_id: DesktopWindowId) {
        if let Ok(prompt_win) = self.window_mut(prompt_window_id) {
            prompt_win.app_mut().egui_views.app_modals.recovery_prompt = None;
            prompt_win.app_mut().egui_views.app_modals.pending_recovery_prompt_action = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_647_parse_instance_dir_pid_handles_valid_and_invalid_names() {
        assert_eq!(parse_instance_dir_pid("instance-1234-win-1"), Some(1234));
        assert_eq!(parse_instance_dir_pid("instance-5678-s2-win-3"), Some(5678));
        assert_eq!(parse_instance_dir_pid("instance-0-win-1"), None);
        assert_eq!(parse_instance_dir_pid("instance-abc-win-1"), None);
        assert_eq!(parse_instance_dir_pid("win-2"), None);
    }

    #[test]
    fn issue_647_real_os_live_pid_blocks_offering_left_behind_snapshot() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb-issue-647-real-pid-{}-{}", std::process::id(), current_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        let live_pid = std::process::id();
        let inst_dir = dir.join(format!("instance-{live_pid}-win-1"));
        std::fs::create_dir_all(&inst_dir)?;
        std::fs::write(inst_dir.join(SNAPSHOT_FILE_NAME), b"placeholder-snapshot")?;

        // Simulate a DIFFERENT process scanning while `live_pid` (this live test process) is alive.
        let other_scanner_pid = live_pid.wrapping_add(1).max(1);
        let found = scan_kept_recovery_work_with(&dir, &[], current_epoch_ms(), other_scanner_pid, &curvebook_platform::fs::is_pid_alive);
        assert!(found.is_empty(), "scanner with real OS PID probe must NEVER offer a directory whose owning PID is still alive: {found:?}");
        assert!(inst_dir.join(SNAPSHOT_FILE_NAME).is_file(), "must never auto-delete live peer snapshot");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn issue_647_fail_closed_on_unreadable_wal_and_unparseable_eviction_lock() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb-issue-647-fail-closed-{}-{}", std::process::id(), current_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        let now_ms = current_epoch_ms();

        // 1. Directory with a non-regular `ops.journal` (e.g., directory / unreadable WAL) must fail closed.
        let bad_wal_dir = dir.join("instance-91001-win-1");
        std::fs::create_dir_all(&bad_wal_dir)?;
        std::fs::write(bad_wal_dir.join(SNAPSHOT_FILE_NAME), b"placeholder-snapshot")?;
        std::fs::create_dir_all(bad_wal_dir.join(curvebook_format::JOURNAL_FILE_NAME))?;

        // 2. Directory with a partial / unparseable `.curvebook.lock.evict` must fail closed.
        let bad_evict_dir = dir.join("instance-91002-win-1");
        std::fs::create_dir_all(&bad_evict_dir)?;
        std::fs::write(bad_evict_dir.join(SNAPSHOT_FILE_NAME), b"placeholder-snapshot")?;
        std::fs::write(bad_evict_dir.join(EVICTION_LOCK_FILE_NAME), b"{partial-json")?;

        let found = scan_kept_recovery_work_with(&dir, &[], now_ms, std::process::id(), &|_| Some(false));
        assert!(!found.iter().any(|e| e.dir == bad_wal_dir), "unreadable/non-regular ops.journal must fail closed and never be offered: {found:?}");
        assert!(!found.iter().any(|e| e.dir == bad_evict_dir), "unparseable .curvebook.lock.evict must fail closed and never be offered: {found:?}");
        assert!(bad_wal_dir.join(SNAPSHOT_FILE_NAME).is_file() && bad_evict_dir.join(SNAPSHOT_FILE_NAME).is_file());

        // Once EVICTION_LOCK_FALLBACK_TTL_MS has elapsed, the stale corrupt eviction lock no longer
        // permanently traps `bad_evict_dir`.
        let after_ttl = now_ms.saturating_add(EVICTION_LOCK_FALLBACK_TTL_MS + 1_000);
        let found_after_ttl = scan_kept_recovery_work_with(&dir, &[], after_ttl, std::process::id(), &|_| Some(false));
        assert!(
            found_after_ttl.iter().any(|e| e.dir == bad_evict_dir),
            "expired corrupt .curvebook.lock.evict must become reclaimable after TTL fallback: {found_after_ttl:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn remove_known_kept_recovery_dir_cleans_stale_evict_and_orphaned_tmp_files() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb-kept-clean-tmp-{}-{}", std::process::id(), current_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        let child = dir.join("win-9");
        std::fs::create_dir_all(&child)?;
        std::fs::write(child.join(SNAPSHOT_FILE_NAME), b"snap")?;
        std::fs::write(child.join(EVICTION_LOCK_FILE_NAME), b"{stale")?;
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(child.join(EVICTION_LOCK_FILE_NAME)) {
            let _ = f.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1));
        }
        std::fs::write(child.join(".snapshot.curvebook.tmp.99999.1"), b"orphan-tmp")?;
        std::fs::write(child.join(".kept_work.json.tmp.99999.2"), b"orphan-meta-tmp")?;

        remove_known_kept_recovery_dir_safely(&dir, &child)?;
        assert!(!child.exists(), "discarding kept recovery dir must remove stale evict lock, orphaned .tmp.* files, and empty dir");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn prune_kept_recovery_work_enforces_count_cap_age_expiry_and_preserves_newer_version_and_primary() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb-kept-retention-{}-{}", std::process::id(), current_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;

        let mut session = Session::new();
        session.execute("sheet.createData", serde_json::json!({ "sheet_id": "s1", "title": "S1" }))?;
        let valid_snap = curvebook_format::save_recovery_snapshot_bytes(session.document())?;

        let now_ms = current_epoch_ms();
        let write_entry = |folder: &Path, saved_epoch_ms: u64, snap_bytes: &[u8]| -> Result<(), Box<dyn std::error::Error>> {
            std::fs::create_dir_all(folder)?;
            std::fs::write(folder.join(SNAPSHOT_FILE_NAME), snap_bytes)?;
            let meta = KeptRecoveryMetadata {
                format_version: CURRENT_KEPT_WORK_META_VERSION,
                owner_id: String::from("curvebook-pid-999999-win-1"),
                pid: 999_999,
                host_id: None,
                saved_epoch_ms,
                title: String::from("Work"),
                source_file_path: None,
                sheet_count: 1,
            };
            std::fs::write(folder.join(KEPT_WORK_META_FILE_NAME), serde_json::to_vec(&meta)?)?;
            Ok(())
        };

        // Primary kept work (even old) is preserved.
        write_entry(&dir, now_ms.saturating_sub(MAX_KEPT_RECOVERY_AGE_MS + 10_000), &valid_snap)?;

        // Newer-version child snapshot (even old) is preserved.
        let newer = curvebook_doc::CURRENT_SCHEMA_VERSION + 1;
        let mut archive = curvebook_format::ZipWriter::new();
        archive.add_file("manifest.json", format!(r#"{{"schema_version":{newer}}}"#).into_bytes())?;
        archive.add_file("document.json", format!(r#"{{"schema_version":{newer},"title":"Future"}}"#).into_bytes())?;
        let newer_bytes = archive.finish()?;
        let newer_dir = dir.join("win-future");
        write_entry(&newer_dir, now_ms.saturating_sub(MAX_KEPT_RECOVERY_AGE_MS + 10_000), &newer_bytes)?;

        // Unreadable child snapshot (even old) must never be auto-pruned (P1-01).
        let unreadable_dir = dir.join("win-unreadable");
        write_entry(&unreadable_dir, now_ms.saturating_sub(MAX_KEPT_RECOVERY_AGE_MS + 10_000), b"not-a-valid-zip")?;

        // 1 expired old child + 4 recent children with max_entries = 2 -> keeps only 2 newest recent children.
        let expired_dir = dir.join("instance-999999-s1-win-1");
        write_entry(&expired_dir, now_ms.saturating_sub(MAX_KEPT_RECOVERY_AGE_MS + 5_000), &valid_snap)?;
        let recent_dirs: Vec<PathBuf> = (1_u64..=4_u64)
            .map(|i| {
                let p = dir.join(format!("instance-999999-s{}-win-1", i + 10));
                write_entry(&p, now_ms.saturating_sub((5 - i) * 1_000), &valid_snap).expect("write recent");
                p
            })
            .collect();

        let pruned = prune_kept_recovery_work_with(&dir, &[], now_ms, std::process::id(), &|_| Some(false), 2, MAX_KEPT_RECOVERY_AGE_MS);
        assert_eq!(pruned, 3, "expected 1 expired + 2 oldest excess children pruned");
        assert!(dir.join(SNAPSHOT_FILE_NAME).is_file(), "primary kept work must not be auto-pruned");
        assert!(newer_dir.join(SNAPSHOT_FILE_NAME).is_file(), "newer-version kept work must never be auto-pruned");
        assert!(unreadable_dir.join(SNAPSHOT_FILE_NAME).is_file(), "unreadable kept work must never be auto-pruned (P1-01)");
        assert!(!expired_dir.exists(), "expired abandoned child must be pruned");
        assert!(!recent_dirs[0].exists() && !recent_dirs[1].exists(), "oldest excess children beyond max_entries must be pruned");
        assert!(recent_dirs[2].is_dir() && recent_dirs[3].is_dir(), "newest 2 children must be retained");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn scan_and_offer_keeps_31_day_old_item_and_reports_age() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb_kept_31d_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;

        let mut doc = curvebook_doc::ProjectDocument::default();
        let sheet = curvebook_doc::DataSheet::new(
            curvebook_doc::SheetId::new("s1"),
            "Old Sheet",
            curvebook_doc::TableArchetype::Column(curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 1, 1)?),
        )?;
        doc.add_data_sheet(sheet)?;
        let valid_snap = curvebook_format::save_recovery_snapshot_bytes(&doc)?;

        let day_ms = 24_u64 * 60 * 60 * 1000;
        let now_ms = 1_700_000_000_000_u64;
        let old_dir = dir.join("instance-999999-s1-win-1");
        std::fs::create_dir_all(&old_dir)?;
        std::fs::write(old_dir.join(SNAPSHOT_FILE_NAME), &valid_snap)?;
        let meta = KeptRecoveryMetadata {
            format_version: CURRENT_KEPT_WORK_META_VERSION,
            owner_id: String::from("old-owner"),
            pid: 999_999,
            host_id: None,
            saved_epoch_ms: now_ms.saturating_sub(31 * day_ms),
            title: String::from("Old Unsaved"),
            source_file_path: None,
            sheet_count: 1,
        };
        std::fs::write(old_dir.join(KEPT_WORK_META_FILE_NAME), serde_json::to_vec(&meta)?)?;

        let cfg = super::super::DesktopHostConfig { recovery_root: Some(dir.clone()), ..Default::default() };
        let mut rt = DesktopHostRuntime::new(cfg);
        let w1 = rt.open_window(None, ViewportMetrics::new(1280.0, 800.0, 1.0))?;
        let offered = rt.scan_and_offer_kept_recovery_work_with(w1, now_ms, std::process::id(), &|_| Some(false));
        assert_eq!(offered.len(), 1, "31-day-old kept item must still be offered, never auto-deleted");
        assert_eq!(offered[0].age_days, Some(31));
        assert!(old_dir.join(SNAPSHOT_FILE_NAME).is_file(), "31-day-old snapshot must stay on disk until user chooses");

        let removed = rt.discard_kept_recovery_work_older_than(w1, MAX_KEPT_RECOVERY_AGE_MS, now_ms);
        assert_eq!(removed, 1, "user-triggered cleanup must discard eligible 31-day-old item");
        assert!(!old_dir.exists());

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

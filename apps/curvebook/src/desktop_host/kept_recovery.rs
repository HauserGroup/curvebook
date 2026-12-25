#![forbid(unsafe_code)]

//! Discovery, liveness verification, and per-item restore/discard for unsaved work kept on disk
//! when a separate CurveBook instance exits via forced exit (`issue #647`).

use std::path::{Path, PathBuf};

use curvebook_engine::Session;
use curvebook_format::recovery::is_dead_same_host_owner;
use curvebook_format::{DirectoryJournalBackend, JournalBackend, SNAPSHOT_FILE_NAME};
use curvebook_ui_egui::egui_shell::app_modals::LeftBehindRecoveryItem;
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde::{Deserialize, Serialize};

use super::DesktopHostError;
use super::recovery::{current_epoch_ms, paths_contain_equivalent, session_has_document};
use super::runtime::DesktopHostRuntime;
use super::types::DesktopWindowId;

/// Metadata filename written atomically alongside `snapshot.curvebook` when a separate instance
/// exits with unsaved work kept on disk.
pub(super) const KEPT_WORK_META_FILE_NAME: &str = "kept_work.json";
const CURRENT_KEPT_WORK_META_VERSION: u32 = 1;
const MAX_KEPT_WORK_META_BYTES: usize = 64 * 1024;
const EVICTION_LOCK_FILE_NAME: &str = ".curvebook.lock.evict";
const SNAPSHOT_META_FILE_NAME: &str = "snapshot.meta.json";
const SNAPSHOT_PENDING_META_FILE_NAME: &str = "snapshot.pending.meta.json";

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

/// Discovered left-behind unsaved workspace kept by a genuinely closed separate instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRecoveryWorkEntry {
    /// Stable identifier (the isolated directory's basename, e.g. `instance-12345-win-1`).
    pub id: String,
    /// Full path to the isolated recovery directory.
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
        }
    }
}

fn is_isolated_instance_dir_name(name: &str) -> bool {
    name.starts_with("instance-")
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

/// Atomically persist lightweight metadata for an unsaved `instance-*` snapshot kept on forced exit.
pub(super) fn write_kept_recovery_metadata_best_effort(dir: &Path, owner_id: &str, session: &Session) {
    if !dir.file_name().and_then(|n| n.to_str()).is_some_and(is_isolated_instance_dir_name) {
        return;
    }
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
    let Ok(Some(bytes)) = curvebook_platform::fs::read_regular_file_bytes_if_exists(&evict_path, MAX_KEPT_WORK_META_BYTES) else {
        return true;
    };
    match serde_json::from_slice::<EvictionLockProbe>(&bytes) {
        Ok(existing) => {
            !existing.owner_id.trim().is_empty()
                && !is_dead_same_host_owner(&existing.owner_id, existing.host_id.as_deref())
                && now_epoch_ms < existing.acquired_wall_ms.saturating_add(existing.ttl_ms)
        }
        Err(_) => true,
    }
}

fn owner_instance_appears_alive(
    dir_name: &str,
    kept_meta: Option<&KeptRecoveryMetadata>,
    current_pid: u32,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> bool {
    let (owner_pid, owner_host_id) = match kept_meta {
        Some(meta) if meta.pid > 0 => (Some(meta.pid), meta.host_id.as_deref()),
        _ => (parse_instance_dir_pid(dir_name), None),
    };
    let Some(pid) = owner_pid else {
        return false;
    };
    if pid == current_pid {
        return false;
    }
    let same_host = match (owner_host_id.map(str::trim).filter(|h| !h.is_empty()), curvebook_platform::local_host_fingerprint()) {
        (Some(recorded), Some(local)) => recorded == local,
        (Some(_), None) => false,
        (None, _) => true,
    };
    if !same_host {
        return false;
    }
    pid_alive(pid) == Some(true)
}

/// Verify that `dir` is an isolated `instance-*` directory holding a left-behind forced-exit
/// snapshot whose owning instance is genuinely closed (no active lock, no pending WAL crash,
/// not open in this runtime, and owning PID not alive).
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
    if !is_isolated_instance_dir_name(dir_name) {
        return false;
    }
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
    let kept_meta = read_kept_recovery_metadata(dir);
    !owner_instance_appears_alive(dir_name, kept_meta.as_ref(), current_pid, pid_alive)
}

fn inspect_kept_recovery_dir(dir: &Path) -> Option<KeptRecoveryWorkEntry> {
    let id = dir.file_name().and_then(|n| n.to_str())?.to_owned();
    let kept_meta = read_kept_recovery_metadata(dir);
    let source_file_path = kept_meta.as_ref().and_then(|m| m.source_file_path.as_deref()).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from);
    let source_file_name = source_file_path.as_ref().and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned));

    let snap_path = dir.join(SNAPSHOT_FILE_NAME);
    let parsed_doc = curvebook_platform::fs::read_regular_file_bytes(&snap_path, curvebook_format::MAX_ARCHIVE_FILE_BYTES)
        .ok()
        .and_then(|bytes| curvebook_format::open_project_bytes(&bytes).ok());

    match parsed_doc {
        Some(doc) => {
            let title = if !doc.title.trim().is_empty() {
                doc.title.trim().to_owned()
            } else {
                kept_meta.as_ref().map(|m| m.title.trim().to_owned()).unwrap_or_default()
            };
            Some(KeptRecoveryWorkEntry {
                id,
                dir: dir.to_path_buf(),
                title,
                source_file_name,
                source_file_path,
                sheet_count: Some(doc.total_sheet_count()),
                unreadable: false,
            })
        }
        None => Some(KeptRecoveryWorkEntry {
            id,
            dir: dir.to_path_buf(),
            title: kept_meta.as_ref().map(|m| m.title.trim().to_owned()).unwrap_or_default(),
            source_file_name,
            source_file_path,
            sheet_count: None,
            unreadable: true,
        }),
    }
}

/// Scan `recovery_root` for left-behind unsaved workspaces kept by closed separate instances.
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
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_kept_recovery_dir_closed(path, open_dirs, now_epoch_ms, current_pid, pid_alive))
        .collect();
    dirs.sort();
    dirs.into_iter().filter_map(|dir| inspect_kept_recovery_dir(&dir)).collect()
}

fn remove_known_kept_recovery_dir_safely(root: &Path, dir: &Path) -> Result<(), DesktopHostError> {
    if dir.parent() != Some(root) || !dir.file_name().and_then(|n| n.to_str()).is_some_and(is_isolated_instance_dir_name) {
        return Err(DesktopHostError::RecoveryJournal(format!(
            "refusing to discard recovery directory `{}` outside `{}`",
            dir.display(),
            root.display()
        )));
    }
    if !is_regular_non_symlink_dir(dir) {
        return Err(DesktopHostError::RecoveryJournal(format!("refusing to discard non-directory or symlink recovery path `{}`", dir.display())));
    }
    for file_name in
        [SNAPSHOT_FILE_NAME, KEPT_WORK_META_FILE_NAME, SNAPSHOT_META_FILE_NAME, SNAPSHOT_PENDING_META_FILE_NAME, curvebook_format::JOURNAL_FILE_NAME]
    {
        let candidate = dir.join(file_name);
        if is_regular_non_symlink_file(&candidate) {
            std::fs::remove_file(&candidate).map_err(|err| DesktopHostError::io(format!("failed to remove `{}`", candidate.display()), err))?;
        }
    }
    // Best-effort remove the now-empty isolated directory; leave intact if unexpected files remain.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

impl DesktopHostRuntime {
    /// Currently discovered left-behind unsaved workspaces awaiting user Restore or Discard.
    #[must_use]
    pub fn kept_recovery_work(&self) -> &[KeptRecoveryWorkEntry] {
        &self.kept_recovery_work
    }

    /// Scan `config.recovery_root` for left-behind unsaved workspaces kept by closed separate
    /// instances and, if any exist, open the recovery prompt modal on `target_window_id`.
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
        if let Ok(new_win) = self.window_mut(new_win_id)
            && session_has_document(new_win.app().session())
        {
            new_win.recovered_unsaved_checkpoint = true;
        }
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

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

#![forbid(unsafe_code)]

//! Desktop host window creation, crash recovery, event dispatch, file drop/open routing,
//! menu action execution, and clipboard integration.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use curvebook_engine::{CommandOutcome, Session};
use curvebook_format::recovery::{ActiveJournalLease, is_lease_reclaimable};
use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, RecoveryReport, scan_recovery_root};
use curvebook_platform::FileIdentity;
use curvebook_ui_egui::control_io::host_routing::{
    HostCommandRoute as DesktopCommandRoute, HostDialogOpener, open_host_dialog as open_desktop_dialog,
    resolve_host_command_route as resolve_desktop_command_route,
};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{FIGURE_CLIPBOARD_DPI, UiApp, dispatch_ui_command};
use serde_json::{Value, json};

use super::DesktopHostError;

use super::file_ops::{
    IMPORT_BLOCKED_BY_DIALOG_MESSAGE, ImportModePrompt, LoadedPathPayload, NATIVE_IMAGE_FILE_EXTENSIONS, OPEN_BLOCKED_BY_DIALOG_MESSAGE,
    classify_and_load_path, drop_import_mode_command_for_path, interchange_import_command_for_extension, is_unpacked_project_target,
    open_import_mode_prompt_if_needed, session_from_loaded_project,
};
use super::kept_recovery::{dir_snapshot_holds_work, remove_kept_recovery_metadata_best_effort};
use super::recovery::{
    BoxedJournalBackend, DEFAULT_RECOVERY_LOCK_TTL_MS, SeededJournalOpenSpec, abort_journal_lease_best_effort, allocate_fresh_isolated_journal_dir,
    claim_isolated_journal_dir, clean_native_archive_path, cleanup_isolated_instance_dir_best_effort, current_epoch_ms, dir_has_active_lease,
    dir_has_unrecovered_crash, format_concurrent_open_notice, format_recovery_failure_warning, is_recovery_lease_contention_message,
    maybe_renew_journal_lease_periodically, open_dir_with_policy_safe_recovery, open_fresh_journal_for_seeded_session_with_options,
    open_or_isolate_recovery_dir, paths_contain_equivalent, paths_equal, prune_empty_recovery_dirs, recovery_owner_for_window, session_has_document,
};
use super::runtime::{CachedActiveLease, CachedConcurrentLeaseScan, DesktopHostRuntime, DirStamp, LockFileStamp};
use super::session::{DesktopWindowSession, configure_app_overrides, is_pure_ui_command, resolve_path_identity};
use super::types::{CloseDisposition, DesktopEventOutcome, DesktopHostEvent, DesktopWindowId, capture_desktop_pref_fingerprint};

const CONCURRENT_LEASE_SCAN_TTL: Duration = Duration::from_secs(2);

fn dir_stamp(path: &Path) -> Option<DirStamp> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(DirStamp { modified: meta.modified().ok(), nlink: meta.nlink() })
    }
    #[cfg(not(unix))]
    {
        Some(DirStamp { modified: meta.modified().ok() })
    }
}

fn lock_file_stamp(lock_path: &Path) -> Option<LockFileStamp> {
    let meta = std::fs::metadata(lock_path).ok()?;
    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        Some(FileIdentity { dev: meta.dev(), ino: meta.ino() })
    };
    #[cfg(not(unix))]
    let identity = None;
    Some(LockFileStamp { identity, len: meta.len(), modified: meta.modified().ok() })
}

pub(super) fn canonicalize_or_abs(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).or_else(|_| std::path::absolute(path)).ok()
}

fn cached_dir_matches(a: &Path, a_canon: Option<&Path>, b: &Path, b_canon: Option<&Path>) -> bool {
    a == b || (a_canon.is_some() && a_canon == b_canon)
}

fn cached_doc_matches(
    a: &Path,
    a_id: Option<FileIdentity>,
    a_canon: Option<&Path>,
    b: &Path,
    b_id: Option<FileIdentity>,
    b_canon: Option<&Path>,
) -> bool {
    a == b || (a_id.is_some() && a_id == b_id) || (a_canon.is_some() && a_canon == b_canon)
}

fn build_cached_active_lease(active: ActiveJournalLease) -> CachedActiveLease {
    let lock_stamp = lock_file_stamp(&active.dir.join("curvebook.lock"));
    let dir_canonical = canonicalize_or_abs(&active.dir);
    let (doc_identity, doc_canonical) = active.lease.document_path.as_deref().map_or((None, None), |p| resolve_path_identity(Path::new(p)));
    CachedActiveLease { lease: active, lock_stamp, dir_canonical, doc_identity, doc_canonical }
}

impl DesktopHostRuntime {
    /// Open a new desktop window wrapping a pre-constructed [`Session`].
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if theme/locale configuration or crash-recovery attachment fails.
    pub fn open_window_with_session(
        &mut self,
        session: Session,
        viewport: ViewportMetrics,
        attach_recovery: bool,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        self.open_window_with_session_and_reuse(session, viewport, attach_recovery, true)
    }

    pub(super) fn open_window_with_session_and_reuse(
        &mut self,
        session: Session,
        viewport: ViewportMetrics,
        attach_recovery: bool,
        allow_archive_byte_reuse: bool,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        self.open_window_internal(session, None, viewport, attach_recovery, current_epoch_ms(), allow_archive_byte_reuse)
    }

    /// Open a new desktop window wrapping a pre-constructed [`Session`] and an already-opened
    /// [`CrashRecoveryJournal`] (for example single-instance startup recovery).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if theme/locale configuration fails.
    pub fn open_window_with_recovery(
        &mut self,
        session: Session,
        viewport: ViewportMetrics,
        recovery_dir: PathBuf,
        journal: CrashRecoveryJournal<DirectoryJournalBackend>,
        report: Option<RecoveryReport>,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        let id = DesktopWindowId(self.next_window_id);
        self.install_window_session(id, session, viewport, Some((recovery_dir, journal, report)))
    }

    /// Re-open and crash-recover a window directly from an abandoned journal directory `recovery_dir`.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if lease recovery or WAL replay fails.
    pub fn recover_window_from_dir(
        &mut self,
        recovery_dir: PathBuf,
        viewport: ViewportMetrics,
        now_epoch_ms: u64,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        let id = DesktopWindowId(self.next_window_id);
        let owner_id = recovery_owner_for_window(id);
        std::fs::create_dir_all(&recovery_dir)
            .map_err(|err| DesktopHostError::io(format!("failed to access recovery dir `{}`", recovery_dir.display()), err))?;
        let (session, journal, report) =
            open_dir_with_policy_safe_recovery(&recovery_dir, owner_id, DEFAULT_RECOVERY_LOCK_TTL_MS, now_epoch_ms, &self.config.path_policy)
                .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to recover journal in `{}`: {err}", recovery_dir.display())))?;
        self.install_window_session(id, session, viewport, Some((recovery_dir, journal, Some(report))))
    }

    /// Scan `config.recovery_root` for stale crashed journals (`win-*`, `instance-*`, or an
    /// unopened root) and reopen each one into its own recovered desktop window.
    ///
    /// Active leases owned by live concurrent instances are never evicted or cross-replayed, and
    /// stale directories concurrently claimed by another launching instance are skipped cleanly (`R30.7`).
    /// Damaged recovery directories are preserved untouched and reported in the returned failure list
    /// so they never abort startup or hide other windows' recovered work (`CB-257`).
    #[must_use]
    pub fn recover_stale_journals_with_failures(&mut self, viewport: ViewportMetrics, now_epoch_ms: u64) -> (Vec<DesktopWindowId>, Vec<String>) {
        self.recover_stale_journals_with_failures_excluding(viewport, now_epoch_ms, &[])
    }

    /// Like [`Self::recover_stale_journals_with_failures`], skipping any recovery directory in
    /// `skip_dirs` that was already attempted and reported during startup (`CB-292`).
    #[must_use]
    pub fn recover_stale_journals_with_failures_excluding(
        &mut self,
        viewport: ViewportMetrics,
        now_epoch_ms: u64,
        skip_dirs: &[PathBuf],
    ) -> (Vec<DesktopWindowId>, Vec<String>) {
        let Some(root) = self.config.recovery_root.clone() else {
            return (Vec::new(), Vec::new());
        };
        let mut open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        let candidates = scan_recovery_root(&root, now_epoch_ms).stale_crash_dirs;

        let mut recovered_ids = Vec::new();
        let mut failures = Vec::new();
        for dir in candidates {
            if paths_contain_equivalent(&open_dirs, &dir) || paths_contain_equivalent(skip_dirs, &dir) {
                continue;
            }
            match self.recover_window_from_dir(dir.clone(), viewport, now_epoch_ms) {
                Ok(win_id) => {
                    open_dirs.push(dir);
                    recovered_ids.push(win_id);
                }
                Err(err) if is_recovery_lease_contention_message(&err.to_string()) => {
                    // Another concurrent instance claimed this stale journal between scan and open.
                    continue;
                }
                Err(err) => {
                    // Preserve the failing recovery directory and continue scanning remaining
                    // journals so one damaged snapshot never blocks startup or hides other
                    // windows' recovered work (CB-257).
                    failures.push(err.to_string());
                }
            }
        }
        (recovered_ids, failures)
    }

    /// Scan `config.recovery_root` for stale crashed journals (`win-*`, `instance-*`, or an
    /// unopened root) and reopen each one into its own recovered desktop window.
    ///
    /// Any damaged recovery directories are preserved and surfaced as warnings on the focused (or
    /// first) window rather than aborting startup (`CB-257`).
    ///
    /// # Errors
    /// Retained as `Result` for API compatibility; damaged recovery directories are reported as
    /// non-fatal warnings rather than returning `Err`.
    pub fn recover_stale_journals(&mut self, viewport: ViewportMetrics, now_epoch_ms: u64) -> Result<Vec<DesktopWindowId>, DesktopHostError> {
        let (recovered_ids, failures) = self.recover_stale_journals_with_failures(viewport, now_epoch_ms);
        if !failures.is_empty()
            && let Some(target_id) = self.focused_window_id().or_else(|| self.window_ids().first().copied())
        {
            let root_path = self.config.recovery_root.clone().unwrap_or_else(|| PathBuf::from("recovery"));
            if let Ok(win) = self.window_mut(target_id) {
                let import_warnings: Vec<curvebook_format::ImportWarning> = failures
                    .into_iter()
                    .map(|msg| {
                        curvebook_format::ImportWarning::new(
                            curvebook_format::ImportWarningKind::MissingMetadata,
                            "recovery",
                            format_recovery_failure_warning(&msg),
                        )
                    })
                    .collect();
                Self::record_loaded_project_import_warnings(win.app_mut(), &root_path, Some("recovery.scan"), &import_warnings);
            }
        }
        Ok(recovered_ids)
    }

    pub(super) fn open_window_internal(
        &mut self,
        session: Session,
        explicit_recovery_dir: Option<PathBuf>,
        viewport: ViewportMetrics,
        attach_recovery: bool,
        now_epoch_ms: u64,
        allow_archive_byte_reuse: bool,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        let id = DesktopWindowId(self.next_window_id);
        let recovery = if attach_recovery {
            if let Some(dir) = explicit_recovery_dir.or_else(|| self.config.recovery_root.clone()) {
                let has_doc = session_has_document(&session);
                let journal_dir = self.choose_window_journal_dir(&dir, id, has_doc, now_epoch_ms)?;
                let owner_id = recovery_owner_for_window(id);
                if !has_doc {
                    let opened = match open_or_isolate_recovery_dir(
                        &dir,
                        &journal_dir,
                        id,
                        &owner_id,
                        DEFAULT_RECOVERY_LOCK_TTL_MS,
                        now_epoch_ms,
                        &self.config.path_policy,
                    ) {
                        Ok(opened) => opened,
                        Err(err) => {
                            cleanup_isolated_instance_dir_best_effort(&journal_dir, Some(&dir));
                            return Err(err);
                        }
                    };
                    if !paths_equal(&opened.dir, &journal_dir) {
                        cleanup_isolated_instance_dir_best_effort(&journal_dir, Some(&dir));
                    }
                    let win_id =
                        self.install_window_session(id, opened.session, viewport, Some((opened.dir, opened.journal, Some(opened.report))))?;
                    if let Some(err) = opened.failed_primary_error
                        && let Ok(win) = self.window_mut(win_id)
                    {
                        let warning = curvebook_format::ImportWarning::new(
                            curvebook_format::ImportWarningKind::MissingMetadata,
                            "recovery",
                            format_recovery_failure_warning(&err),
                        );
                        Self::record_loaded_project_import_warnings(win.app_mut(), &journal_dir, Some("recovery.scan"), &[warning]);
                    }
                    return Ok(win_id);
                }
                let deferred_seed = allow_archive_byte_reuse && clean_native_archive_path(&session).is_some();
                let (final_dir, final_journal, seeded_deferred) = match open_fresh_journal_for_seeded_session_with_options(
                    &SeededJournalOpenSpec {
                        root: &dir,
                        candidate_dir: &journal_dir,
                        window_id: id,
                        owner_id: &owner_id,
                        ttl_ms: DEFAULT_RECOVERY_LOCK_TTL_MS,
                        now_epoch_ms,
                        defer_clean_native_snapshot: deferred_seed,
                        allow_archive_byte_reuse,
                    },
                    &session,
                ) {
                    Ok(opened) => opened,
                    Err(err) => {
                        cleanup_isolated_instance_dir_best_effort(&journal_dir, Some(&dir));
                        return Err(err);
                    }
                };
                if !paths_equal(&final_dir, &journal_dir) {
                    cleanup_isolated_instance_dir_best_effort(&journal_dir, Some(&dir));
                }
                let win_id = self.install_window_session(id, session, viewport, Some((final_dir, final_journal, None)))?;
                if seeded_deferred && let Ok(win) = self.window_mut(win_id) {
                    win.deferred_journal_seed = true;
                    win.allow_archive_byte_reuse = true;
                    win.last_checkpoint_mutation_seq = None;
                }
                return Ok(win_id);
            }
            None
        } else {
            None
        };
        self.install_window_session(id, session, viewport, recovery)
    }

    pub(super) fn choose_window_journal_dir(
        &self,
        root: &Path,
        id: DesktopWindowId,
        has_doc: bool,
        now_epoch_ms: u64,
    ) -> Result<PathBuf, DesktopHostError> {
        let candidate = claim_isolated_journal_dir(root, self.config.new_instance, id, now_epoch_ms)?;
        let already_open = self.windows.values().any(|win| win.recovery_dir.as_deref().is_some_and(|p| paths_equal(p, &candidate)));
        let preserve_existing_crash = has_doc && dir_has_unrecovered_crash(&candidate, now_epoch_ms);
        let active_lease = dir_has_active_lease(&candidate, now_epoch_ms);
        // Only an empty first window shows the work kept in its folder (the recovery root). Any
        // other window leaves kept work alone for the recovery prompt.
        let takes_over_kept_work = (has_doc || candidate != root) && dir_snapshot_holds_work(&candidate);
        if already_open || preserve_existing_crash || active_lease || takes_over_kept_work {
            return allocate_fresh_isolated_journal_dir(root, id, now_epoch_ms);
        }
        Ok(candidate)
    }

    pub(super) fn record_local_lease_update(&mut self, window_id: DesktopWindowId, created_isolated_dir: bool) {
        let Some(root) = self.config.recovery_root.clone() else {
            self.concurrent_lease_scan_cache = None;
            return;
        };
        let Some(cache) = self.concurrent_lease_scan_cache.as_mut() else {
            return;
        };
        if cache.root != root || cache.scanned_at.elapsed() >= CONCURRENT_LEASE_SCAN_TTL {
            self.concurrent_lease_scan_cache = None;
            return;
        }
        let Some(cur_root_stamp) = dir_stamp(&root) else {
            self.concurrent_lease_scan_cache = None;
            return;
        };
        #[cfg(unix)]
        {
            let expected_nlink = match cache.root_stamp {
                Some(prev) if created_isolated_dir => prev.nlink.saturating_add(1),
                Some(prev) => prev.nlink,
                None => {
                    self.concurrent_lease_scan_cache = None;
                    return;
                }
            };
            if cur_root_stamp.nlink != expected_nlink {
                self.concurrent_lease_scan_cache = None;
                return;
            }
        }
        #[cfg(not(unix))]
        if created_isolated_dir {
            self.concurrent_lease_scan_cache = None;
            return;
        }

        let Some(win) = self.windows.get(&window_id) else {
            self.concurrent_lease_scan_cache = None;
            return;
        };
        let (Some(dir), Some(journal)) = (win.recovery_dir.as_ref(), win.recovery_journal.as_ref()) else {
            return;
        };
        let dir_canon = canonicalize_or_abs(dir);
        let root_canon = canonicalize_or_abs(&root);
        let lock_stamp = lock_file_stamp(&dir.join("curvebook.lock"));
        let is_primary = cached_dir_matches(dir, dir_canon.as_deref(), &root, root_canon.as_deref());
        #[cfg(not(unix))]
        if !is_primary && Some(cur_root_stamp) != cache.root_stamp {
            self.concurrent_lease_scan_cache = None;
            return;
        }

        cache.root_stamp = Some(cur_root_stamp);
        if is_primary {
            cache.primary_lock_stamp = lock_stamp;
        }
        let (doc_identity, doc_canonical) = if let Some(fp) = win.app.session().file_path() {
            if win.cached_file_path.as_deref() == Some(fp) {
                (win.cached_file_identity, win.cached_file_canonical.clone())
            } else {
                resolve_path_identity(fp)
            }
        } else {
            (None, None)
        };
        let updated = CachedActiveLease {
            lease: ActiveJournalLease { dir: dir.clone(), lease: journal.lease().clone() },
            lock_stamp,
            dir_canonical: dir_canon.clone(),
            doc_identity,
            doc_canonical,
        };
        if let Some(existing) =
            cache.active_leases.iter_mut().find(|e| cached_dir_matches(&e.lease.dir, e.dir_canonical.as_deref(), dir, dir_canon.as_deref()))
        {
            *existing = updated;
        } else {
            cache.active_leases.push(updated);
        }
    }

    fn active_leases_for_root_cached(&mut self, root: &Path, now_epoch_ms: u64) -> &[CachedActiveLease] {
        let root_stamp_now = dir_stamp(root);
        let primary_lock_now = lock_file_stamp(&root.join("curvebook.lock"));
        let cache_valid = self.concurrent_lease_scan_cache.as_ref().is_some_and(|cache| {
            cache.root == root
                && cache.scanned_at.elapsed() < CONCURRENT_LEASE_SCAN_TTL
                && cache.root_stamp == root_stamp_now
                && cache.primary_lock_stamp == primary_lock_now
                && cache.active_leases.iter().all(|entry| {
                    !is_lease_reclaimable(&entry.lease.lease, now_epoch_ms)
                        && lock_file_stamp(&entry.lease.dir.join("curvebook.lock")) == entry.lock_stamp
                })
        });
        if !cache_valid {
            self.concurrent_lease_scan_count = self.concurrent_lease_scan_count.saturating_add(1);
            let scan = scan_recovery_root(root, now_epoch_ms);
            let active_leases = scan.active_leases.into_iter().map(build_cached_active_lease).collect();
            self.concurrent_lease_scan_cache = Some(CachedConcurrentLeaseScan {
                root: root.to_path_buf(),
                root_stamp: root_stamp_now,
                primary_lock_stamp: primary_lock_now,
                scanned_at: Instant::now(),
                active_leases,
            });
        }
        self.concurrent_lease_scan_cache.as_ref().map_or(&[][..], |c| c.active_leases.as_slice())
    }

    pub(super) fn refresh_concurrent_open_notice(&mut self, window_id: DesktopWindowId) {
        let Some(root) = self.config.recovery_root.clone() else {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.concurrent_open_notice = None;
                win.concurrent_open_remediation = None;
            }
            return;
        };
        let (doc_path, exclude_dir, doc_identity, doc_canonical) = match self.windows.get(&window_id) {
            Some(win) => {
                let fp = win.app.session().file_path().map(Path::to_path_buf);
                let (id, canon) = match fp.as_deref() {
                    Some(p) if win.cached_file_path.as_deref() == Some(p) => (win.cached_file_identity, win.cached_file_canonical.clone()),
                    Some(p) => resolve_path_identity(p),
                    None => (None, None),
                };
                (fp, win.recovery_dir.clone(), id, canon)
            }
            None => return,
        };
        let Some(doc_path) = doc_path else {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.concurrent_open_notice = None;
                win.concurrent_open_remediation = None;
            }
            return;
        };
        let exclude_canon = exclude_dir.as_deref().and_then(canonicalize_or_abs);
        let active_others: Vec<ActiveJournalLease> = self
            .active_leases_for_root_cached(&root, current_epoch_ms())
            .iter()
            .filter(|entry| {
                if let Some(excluded) = exclude_dir.as_deref()
                    && cached_dir_matches(&entry.lease.dir, entry.dir_canonical.as_deref(), excluded, exclude_canon.as_deref())
                {
                    return false;
                }
                entry.lease.lease.document_path.as_deref().is_some_and(|recorded| {
                    cached_doc_matches(
                        Path::new(recorded),
                        entry.doc_identity,
                        entry.doc_canonical.as_deref(),
                        &doc_path,
                        doc_identity,
                        doc_canonical.as_deref(),
                    )
                })
            })
            .map(|entry| entry.lease.clone())
            .collect();
        if let Some(win) = self.windows.get_mut(&window_id) {
            if active_others.is_empty() {
                win.concurrent_open_notice = None;
                win.concurrent_open_remediation = None;
            } else {
                let (message, remediation) = format_concurrent_open_notice(&doc_path, &active_others);
                win.concurrent_open_notice = Some(message.clone());
                win.concurrent_open_remediation = Some(remediation.clone());
                win.app.canvas_dialogs.publish_notice(curvebook_ui_egui::NoticeSeverity::Warning, message, Some(remediation), None);
            }
        }
    }

    pub(super) fn install_window_session(
        &mut self,
        id: DesktopWindowId,
        mut session: Session,
        viewport: ViewportMetrics,
        recovery: Option<(PathBuf, CrashRecoveryJournal<DirectoryJournalBackend>, Option<RecoveryReport>)>,
    ) -> Result<DesktopWindowId, DesktopHostError> {
        let effective_viewport = if viewport.logical_width > 0.0 && viewport.logical_height > 0.0 { viewport } else { self.config.initial_viewport };

        static NEXT_PREF_BASELINE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let pref_baseline_id = NEXT_PREF_BASELINE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        // A session replayed from a recovery folder (it carries a report) starts empty, so any content
        // came from a snapshot or log left behind by a crash or an exit that did not ask: it is unsaved.
        let recovered_unsaved_checkpoint =
            matches!(&recovery, Some((_, _, Some(_)))) && session_has_document(&session) && session.file_path().is_none();
        if recovered_unsaved_checkpoint {
            session.mark_unsaved();
        }

        let mut app = UiApp::from_session(session);
        if let Some(opener) = self.url_opener.as_ref() {
            app.set_url_opener(Arc::clone(opener));
        }
        app.set_live_os_print_dialog(self.allow_live_os_print_dialog);
        // Hydrate persisted user preferences on every new window, then inherit any live
        // in-session tweaks from the active sibling window so closing a secondary window never
        // overwrites preferences.json with factory defaults (`AUD-06-04`).
        if let Some(hook) = self.window_preferences_init_hook.as_mut() {
            (hook.0)(pref_baseline_id, &mut app);
        } else if let Some(hook) = self.preferences_init_hook.as_mut() {
            (hook.0)(&mut app);
        }
        if let Some(donor) = self.focused_window.and_then(|fid| self.windows.get(&fid)).or_else(|| self.windows.values().next()) {
            Self::copy_window_preferences(&mut app, &donor.app);
        }
        if let Err(err) = configure_app_overrides(&mut app, &self.config) {
            if let Some(cleanup) = self.window_preferences_drop_hook.as_ref() {
                (cleanup.0)(pref_baseline_id);
            }
            if let Some((dir, journal, _)) = recovery {
                abort_journal_lease_best_effort(journal);
                cleanup_isolated_instance_dir_best_effort(&dir, self.config.recovery_root.as_deref());
            }
            return Err(err);
        }
        self.next_window_id = self.next_window_id.saturating_add(1);

        let (recovery_dir, recovery_journal, recovered_from_crash, recovery_warnings, recovered_cmds) = match recovery {
            Some((dir, journal, report_opt)) => {
                if report_opt.is_some() {
                    // Remove stale `kept_work.json` once this window has claimed and reopened the
                    // recovery folder (both primary auto-reopen and explicit Restore).
                    remove_kept_recovery_metadata_best_effort(&dir);
                }
                self.lease_keepalive.register(dir.clone(), journal.lease().owner_id.clone());
                let recovered = report_opt.as_ref().is_some_and(|r| {
                    r.recovered_from_stale_lock.is_some()
                        || !r.recovered_commands.is_empty()
                        || r.total_discarded_corrupt_lines() > 0
                        || !r.warnings.is_empty()
                });
                let warnings = report_opt.as_ref().map(|r| r.warnings.clone()).unwrap_or_default();
                let cmds: Vec<String> = report_opt
                    .as_ref()
                    .map(|r| r.recovered_commands.iter().filter_map(|v| v.get("command_id").and_then(Value::as_str).map(ToOwned::to_owned)).collect())
                    .unwrap_or_default();
                (Some(dir), Some(journal.map_backend(BoxedJournalBackend::new)), recovered, warnings, cmds)
            }
            None => (None, None, false, Vec::new(), Vec::new()),
        };

        for win in self.windows.values_mut() {
            win.focused = false;
        }
        self.focused_window = Some(id);

        let initial_checkpoint_seq = if recovery_journal.is_some() && !recovered_from_crash { Some(app.mutation_seq()) } else { None };

        let mut win = DesktopWindowSession {
            id,
            pref_baseline_id,
            pref_baseline_cleanup: self.window_preferences_drop_hook.clone(),
            app,
            viewport: effective_viewport,
            focused: true,
            in_window_menus: self.config.in_window_menus,
            active_menu_key: None,
            chrome_dispatched_actions: VecDeque::new(),
            dirty_commands: recovered_cmds,
            recovery_dir,
            recovery_journal,
            last_checkpoint_mutation_seq: initial_checkpoint_seq,
            deferred_journal_seed: false,
            allow_archive_byte_reuse: false,
            recovered_from_crash,
            recovered_unsaved_checkpoint,
            recovery_warnings,
            concurrent_open_notice: None,
            concurrent_open_remediation: None,
            hovered_files: Vec::new(),
            last_frame: None,
            cached_file_path: None,
            cached_file_identity: None,
            cached_file_canonical: None,
            pending_all_tables_export: None,
        };
        win.refresh_cached_file_identity();
        win.sync_journal_document_path();
        let created_isolated_dir = win.recovery_dir.as_deref().zip(self.config.recovery_root.as_deref()).is_some_and(|(dir, root)| dir != root);
        self.windows.insert(id, win);
        self.record_local_lease_update(id, created_isolated_dir);
        self.refresh_concurrent_open_notice(id);
        Ok(id)
    }

    /// Perform throttled recovery journal lease renewal and retry pending WAL cleanup across all
    /// open windows (zero disk I/O unless near the renewal threshold or cleanup is pending).
    pub fn maintain_recovery_journals(&mut self) {
        for win in self.windows.values_mut() {
            win.maintain_recovery_journal();
        }
    }

    /// Prune leftover empty non-symlink `win-*`/`instance-*` directories under `recovery_root`,
    /// excluding all currently open window recovery directories.
    #[must_use]
    pub fn prune_empty_recovery_dirs(&self) -> usize {
        let Some(root) = self.config.recovery_root.as_deref() else {
            return 0;
        };
        let open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        prune_empty_recovery_dirs(root, &open_dirs)
    }

    /// Force-close all open windows and finalize any attached crash-recovery journals cleanly.
    ///
    /// # Errors
    /// Returns an error if closing any window's recovery journal fails.
    pub fn close_all_force(&mut self) -> Result<(), DesktopHostError> {
        let ids: Vec<DesktopWindowId> = self.windows.keys().copied().collect();
        let mut errors = Vec::new();
        for id in ids {
            self.persist_window_preferences(id);
            if let Err(err) = self.close_window_with_journal_policy(id, true, false) {
                errors.push(format!("window {id}: {err}"));
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(DesktopHostError::RecoveryJournal(errors.join("; "))) }
    }

    /// Force-close open windows that have no unsaved dirty changes, releasing their recovery
    /// leases without discarding unsaved WAL entries belonging to dirty sessions (`CB-821`).
    ///
    /// # Errors
    /// Returns an error if closing any clean window's recovery journal fails.
    pub fn close_clean_windows_force(&mut self) -> Result<(), DesktopHostError> {
        let clean_ids: Vec<DesktopWindowId> = self.windows.iter().filter_map(|(&id, win)| (!win.has_unsaved_changes()).then_some(id)).collect();
        let mut errors = Vec::new();
        for id in clean_ids {
            self.persist_window_preferences(id);
            if let Err(err) = self.close_window_with_journal_policy(id, true, false) {
                errors.push(format!("window {id}: {err}"));
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(DesktopHostError::RecoveryJournal(errors.join("; "))) }
    }

    /// Dispatch a single [`DesktopHostEvent`] into the multi-window desktop host state machine.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if the target window is unknown or a triggered engine/UI operation fails.
    pub fn dispatch(&mut self, event: DesktopHostEvent) -> Result<DesktopEventOutcome, DesktopHostError> {
        match event {
            DesktopHostEvent::WindowOpened { initial_file, viewport } => self.handle_window_opened(initial_file, viewport),
            DesktopHostEvent::WindowCloseRequested { window_id, force } => {
                self.persist_window_preferences(window_id);
                self.handle_window_close_requested(window_id, force)
            }
            DesktopHostEvent::WindowFocused { window_id } => self.handle_window_focused(window_id),
            DesktopHostEvent::Resized { window_id, width_px, height_px } => self.handle_resized(window_id, width_px, height_px),
            DesktopHostEvent::ScaleFactorChanged { window_id, scale_factor } => self.handle_scale_factor_changed(window_id, scale_factor),
            DesktopHostEvent::FileHovered { window_id, paths } => self.handle_file_hovered(window_id, paths),
            DesktopHostEvent::FileHoverCancelled { window_id } => self.handle_file_hover_cancelled(window_id),
            DesktopHostEvent::FileDropped { window_id, path } => self.handle_file_dropped(window_id, path),
            DesktopHostEvent::MenuAction { window_id, command_id } => self.handle_menu_action(window_id, command_id),
            DesktopHostEvent::ClipboardCopy { window_id } => self.handle_clipboard_copy(window_id),
            DesktopHostEvent::ClipboardPaste { window_id, text_override } => self.handle_clipboard_paste(window_id, text_override),
            DesktopHostEvent::AnimationTick { dt_sec } => self.handle_animation_tick(dt_sec),
            DesktopHostEvent::RedrawRequested { window_id } => self.handle_redraw_requested(window_id),
        }
    }

    /// Deterministically replay a newline-delimited JSONL script of [`DesktopHostEvent`] lines.
    ///
    /// Blank lines and `#` / `//` comment lines are skipped cleanly.
    ///
    /// # Errors
    /// Returns [`DesktopHostError::EventScript`] naming the 1-based line number if parsing or dispatching any event fails.
    pub fn run_event_script_jsonl(&mut self, jsonl: &str) -> Result<Vec<DesktopEventOutcome>, DesktopHostError> {
        let mut outcomes = Vec::new();
        for (idx, raw_line) in jsonl.lines().enumerate() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            let line = idx.saturating_add(1);
            let event: DesktopHostEvent =
                serde_json::from_str(trimmed).map_err(|err| DesktopHostError::EventScript { line, message: format!("JSON parse failed: {err}") })?;
            let outcome = self.dispatch(event).map_err(|err| DesktopHostError::EventScript { line, message: err.to_string() })?;
            outcomes.push(outcome);
        }
        Ok(outcomes)
    }

    fn handle_window_opened(&mut self, initial_file: Option<PathBuf>, viewport: ViewportMetrics) -> Result<DesktopEventOutcome, DesktopHostError> {
        let id = self.open_window(initial_file, viewport)?;
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.opened"),
            window_id: Some(id),
            opened_window_id: Some(id),
            ..Default::default()
        })
    }

    pub(super) fn handle_window_close_requested(&mut self, window_id: DesktopWindowId, force: bool) -> Result<DesktopEventOutcome, DesktopHostError> {
        self.close_window_with_journal_policy(window_id, force, true)
    }

    fn close_window_with_journal_policy(
        &mut self,
        window_id: DesktopWindowId,
        force: bool,
        discard_snapshot: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let prompt = {
            let win = self.window(window_id)?;
            if !force && win.has_unsaved_changes() {
                let dirty_commands = if win.dirty_commands.is_empty() { vec![String::from("unsaved.edits")] } else { win.dirty_commands.clone() };
                Some(CloseDisposition::PromptUnsaved { window_id, dirty_commands })
            } else {
                None
            }
        };

        if let Some(disp) = prompt {
            return Ok(DesktopEventOutcome {
                handled: true,
                action: String::from("window.close_prompt_unsaved"),
                window_id: Some(window_id),
                close_disposition: Some(disp),
                ..Default::default()
            });
        }

        let recovery_root = self.config.recovery_root.clone();
        let lease_entry = self.windows.get(&window_id).and_then(|win| {
            let dir = win.recovery_dir.clone()?;
            let owner = win.recovery_journal.as_ref()?.lease().owner_id.clone();
            Some((dir, owner))
        });
        if let Some((ref dir, ref owner)) = lease_entry {
            self.lease_keepalive.unregister(dir, owner);
        }
        if let Some(win) = self.windows.get_mut(&window_id) {
            let close_res = if discard_snapshot {
                win.discard_journal_on_window_close(recovery_root.as_deref())
            } else {
                win.close_journal_cleanly(recovery_root.as_deref())
            };
            if let Err(err) = close_res {
                if let Some((dir, owner)) = lease_entry
                    && win.recovery_journal.is_some()
                {
                    self.lease_keepalive.register(dir, owner);
                }
                return Err(err);
            }
        }
        // Only remove the window after journal finalization succeeded so a failed lease check or
        // snapshot removal never leaves the user staring at a blank window with lost state.
        let _ = self.windows.remove(&window_id);
        self.concurrent_lease_scan_cache = None;
        if self.focused_window == Some(window_id) {
            self.focused_window = self.windows.keys().next_back().copied();
            if let Some(next_id) = self.focused_window
                && let Some(next_win) = self.windows.get_mut(&next_id)
            {
                next_win.focused = true;
            }
        }
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.closed"),
            window_id: Some(window_id),
            close_disposition: Some(CloseDisposition::Closed),
            ..Default::default()
        })
    }

    /// Close `window_id` after the user explicitly chooses **Close Anyway** when the window's
    /// recovery lock was removed or replaced, dropping the in-memory journal handle without
    /// modifying or deleting any recovery files on disk.
    ///
    /// # Errors
    /// Returns [`DesktopHostError::UnknownWindow`] if `window_id` does not exist.
    pub fn close_window_abandoning_journal(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        if !self.windows.contains_key(&window_id) {
            return Err(DesktopHostError::UnknownWindow(window_id));
        }
        self.persist_window_preferences(window_id);
        let lease_entry = self.windows.get(&window_id).and_then(|win| {
            let dir = win.recovery_dir.clone()?;
            let owner = win.recovery_journal.as_ref()?.lease().owner_id.clone();
            Some((dir, owner))
        });
        if let Some((ref dir, ref owner)) = lease_entry {
            self.lease_keepalive.unregister(dir, owner);
        }
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.recovery_journal = None;
        }
        let _ = self.windows.remove(&window_id);
        self.concurrent_lease_scan_cache = None;
        if self.focused_window == Some(window_id) {
            self.focused_window = self.windows.keys().next_back().copied();
            if let Some(next_id) = self.focused_window
                && let Some(next_win) = self.windows.get_mut(&next_id)
            {
                next_win.focused = true;
            }
        }
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.closed"),
            window_id: Some(window_id),
            close_disposition: Some(CloseDisposition::Closed),
            ..Default::default()
        })
    }

    pub(super) fn handle_window_focused(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        if !self.windows.contains_key(&window_id) {
            return Err(DesktopHostError::UnknownWindow(window_id));
        }
        for (id, win) in &mut self.windows {
            win.focused = *id == window_id;
            if win.focused {
                let _ = win.app.probe_authorized_external_links_on_focus();
            }
        }
        self.focused_window = Some(window_id);
        Ok(DesktopEventOutcome::window_action(true, window_id, "window.focused"))
    }

    fn handle_resized(&mut self, window_id: DesktopWindowId, width_px: u32, height_px: u32) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        if width_px == 0 || height_px == 0 {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "window.resize_ignored_zero"));
        }
        let scale = win.viewport.clamped_scale_factor();
        win.viewport = ViewportMetrics::from_physical(width_px, height_px, scale);
        Ok(DesktopEventOutcome::window_action(true, window_id, "window.resized"))
    }

    fn handle_scale_factor_changed(&mut self, window_id: DesktopWindowId, scale_factor: f32) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        let scale = f64::from(scale_factor);
        if !scale.is_finite() || scale <= 0.0 {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "window.scale_factor_ignored"));
        }
        win.viewport = ViewportMetrics::new(win.viewport.logical_width, win.viewport.logical_height, scale);
        Ok(DesktopEventOutcome::window_action(true, window_id, "window.scale_factor_changed"))
    }

    fn handle_file_hovered(&mut self, window_id: DesktopWindowId, paths: Vec<PathBuf>) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        win.hovered_files = paths;
        Ok(DesktopEventOutcome::window_action(true, window_id, "file.hovered"))
    }

    fn handle_file_hover_cancelled(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        win.hovered_files.clear();
        Ok(DesktopEventOutcome::window_action(true, window_id, "file.hover_cancelled"))
    }

    /// Handle an OS file drop onto `window_id`.
    ///
    /// Rejects drops while any modal dialog is active (`GAP-07-04`). When `--new-instance` is
    /// requested, opens interchange files directly in a new window (`GAP-07-03`); otherwise
    /// `.prism`, `.pzfx`, and `.xlsx` drops onto a window whose document has sheets or unsaved
    /// changes open the same replace-or-merge-or-new-window prompt as File › Import (see
    /// [`open_import_mode_prompt_if_needed`]); every other drop goes through [`Self::open_path_in_window`].
    fn handle_file_dropped(&mut self, window_id: DesktopWindowId, path: PathBuf) -> Result<DesktopEventOutcome, DesktopHostError> {
        {
            let win = self.window_mut(window_id)?;
            win.hovered_files.clear();
            if win.app().has_open_modal() {
                return Err(DesktopHostError::DialogBlocked("cannot drop files while a dialog is open; close or finish the current dialog first"));
            }
        }
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        if let Some(existing_id) = self.find_open_window_for_path(&resolved_path) {
            return self.focus_or_refresh_open_file(window_id, existing_id, &resolved_path, "file.focused_existing_window");
        }
        if !is_unpacked_project_target(&resolved_path)
            && resolved_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| NATIVE_IMAGE_FILE_EXTENSIONS.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
        {
            return self.handle_image_file_dropped(window_id, &resolved_path);
        }
        if !is_unpacked_project_target(&resolved_path) && curvebook_ui_egui::SpreadsheetFileKind::from_path(&resolved_path).is_some() {
            return self.handle_spreadsheet_import_request(
                window_id,
                curvebook_ui_egui::SpreadsheetImportRequest::for_path(
                    resolved_path.to_string_lossy().into_owned(),
                    curvebook_ui_egui::SpreadsheetImportTrigger::FileDrop,
                ),
            );
        }
        if !self.config.new_instance
            && let Some(command_id) = drop_import_mode_command_for_path(&resolved_path)
        {
            let win = self.window_mut(window_id)?;
            match open_import_mode_prompt_if_needed(win, command_id, &resolved_path) {
                ImportModePrompt::Opened => {
                    return Ok(DesktopEventOutcome::command(
                        window_id,
                        format!("file.dropped_confirm_import_mode:{command_id}"),
                        command_id,
                        Some(json!({ "path": resolved_path.to_string_lossy(), "prompted": true })),
                    ));
                }
                ImportModePrompt::Blocked => return Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE)),
                ImportModePrompt::NotNeeded => {}
            }
        }
        self.open_path_in_window(window_id, resolved_path)
    }

    fn handle_image_file_dropped(&mut self, window_id: DesktopWindowId, resolved_path: &Path) -> Result<DesktopEventOutcome, DesktopHostError> {
        let command_id = {
            let win = self.window(window_id)?;
            if win.stage_is_blocked_by_modal_or_overlay() {
                return Err(DesktopHostError::InvalidInput(String::from("Switch to a Graph or Page Layout to drop an image.")));
            }
            let doc = win.app().document();
            match win.focused_visible_sheet_id() {
                Some(id) if doc.graph_sheet(&id).is_some() => "graph.insertImage",
                Some(id) if doc.layout_sheet(&id).is_some() => "layout.insertImage",
                _ => return Err(DesktopHostError::InvalidInput(String::from("Switch to a Graph or Page Layout to drop an image."))),
            }
        };
        let target_sheet_id = self.window(window_id)?.resolve_insert_image_target(command_id, None)?;
        let outcome = self.window_mut(window_id)?.execute_insert_image_at_path(command_id, &target_sheet_id, resolved_path)?;
        Ok(DesktopEventOutcome::command(window_id, format!("file.dropped_inserted_image:{command_id}"), command_id, Some(outcome.payload)))
    }

    /// Open `path` into `window_id`, opening directly in a new window when `--new-instance` is set
    /// (`GAP-07-03`) or prompting replace/merge/new-window first when `path` is a `.prism`, `.pzfx`,
    /// or `.xlsx` interchange file and the window already has sheets or unsaved changes (`R10.29`).
    pub(super) fn open_or_prompt_interchange_in_window(
        &mut self,
        window_id: DesktopWindowId,
        path: PathBuf,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        if self.window(window_id)?.app().has_open_modal() {
            let msg = if interchange_import_command_for_extension(&path).is_some() && !is_unpacked_project_target(&path) {
                IMPORT_BLOCKED_BY_DIALOG_MESSAGE
            } else {
                OPEN_BLOCKED_BY_DIALOG_MESSAGE
            };
            return Err(DesktopHostError::DialogBlocked(msg));
        }
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        if let Some(existing_id) = self.find_open_window_for_path(&resolved_path) {
            return self.focus_or_refresh_open_file(window_id, existing_id, &resolved_path, "file.focused_existing_window");
        }
        if !self.config.new_instance
            && !is_unpacked_project_target(&resolved_path)
            && curvebook_ui_egui::SpreadsheetFileKind::from_path(&resolved_path).is_some()
        {
            return self.handle_spreadsheet_import_request(
                window_id,
                curvebook_ui_egui::SpreadsheetImportRequest::for_path(
                    resolved_path.to_string_lossy().into_owned(),
                    curvebook_ui_egui::SpreadsheetImportTrigger::MenuOrCommand,
                ),
            );
        }
        if !self.config.new_instance
            && let Some(command_id) = interchange_import_command_for_extension(&resolved_path)
            && !is_unpacked_project_target(&resolved_path)
        {
            let win = self.window_mut(window_id)?;
            win.hovered_files.clear();
            match open_import_mode_prompt_if_needed(win, command_id, &resolved_path) {
                ImportModePrompt::Opened => {
                    return Ok(DesktopEventOutcome::command(
                        window_id,
                        format!("native_file_dialog.confirm_import_mode:{command_id}"),
                        command_id,
                        Some(json!({ "path": resolved_path.to_string_lossy(), "prompted": true })),
                    ));
                }
                ImportModePrompt::Blocked => return Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE)),
                ImportModePrompt::NotNeeded => {}
            }
        }
        self.open_path_in_window(window_id, resolved_path)
    }

    pub(super) fn record_loaded_project_import_warnings(
        app: &mut UiApp,
        path: &Path,
        import_command_id: Option<&'static str>,
        import_warnings: &[curvebook_format::ImportWarning],
    ) {
        let effective_cmd_id = import_command_id.or_else(|| (!import_warnings.is_empty()).then_some("project.open"));
        if let Some(cmd_id) = effective_cmd_id {
            let source_label = path.file_name().and_then(|n| n.to_str()).map_or_else(|| path.to_string_lossy().into_owned(), str::to_owned);
            let mut synthetic = CommandOutcome::mutated(cmd_id, "imported file", json!({ "warnings": import_warnings }));
            synthetic.warnings = import_warnings
                .iter()
                .map(|w| {
                    if w.source.trim().is_empty() {
                        format!("[{:?}] {}", w.kind, w.message)
                    } else {
                        format!("[{:?}] {}: {}", w.kind, w.source, w.message)
                    }
                })
                .collect();
            app.record_import_warnings(cmd_id, &source_label, &synthetic);
        }
    }

    /// Open a `.prism`, `.pzfx`, or `.xlsx` interchange file in a brand-new desktop window from the
    /// `ImportProjectMode` modal without altering the originating window's document or dirty state (`GAP-07-03`).
    pub(super) fn open_interchange_in_new_window(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        path: PathBuf,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        let answering_import_mode = self.window(window_id).ok().is_some_and(|w| {
            matches!(
                &w.app().canvas_dialogs.active_dialog,
                curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { path: dialog_path, .. }
                    if paths_equal(Path::new(dialog_path), &resolved_path)
            )
        });
        if !answering_import_mode && let Some(existing_id) = self.find_open_window_for_path(&resolved_path) {
            let existing_diverged = self.window(existing_id).ok().is_some_and(|win| {
                win.has_unsaved_changes()
                    && win.app().session().file_fingerprint().is_some_and(|known| {
                        curvebook_engine::capture_project_fingerprint(&resolved_path, is_unpacked_project_target(&resolved_path))
                            .is_some_and(|now| !known.matches_on_disk(&now))
                    })
            });
            if !existing_diverged {
                let _ = self.focus_window(existing_id)?;
                if let Ok(orig_win) = self.window_mut(window_id)
                    && matches!(
                        orig_win.app().canvas_dialogs.active_dialog,
                        curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. }
                    )
                {
                    orig_win.app_mut().canvas_dialogs.close_dialog();
                }
                return Ok(DesktopEventOutcome {
                    opened_window_id: Some(existing_id),
                    ..DesktopEventOutcome::window_action(true, existing_id, "file.focused_existing_window")
                });
            }
        }
        let viewport = self.window(window_id)?.viewport;
        let LoadedPathPayload::Project {
            doc,
            archive_path,
            file_fingerprint,
            clean_archive,
            archive_bytes_match_doc,
            import_warnings,
            import_command_id,
        } = classify_and_load_path(&resolved_path)?
        else {
            return Err(DesktopHostError::UnsupportedFile {
                path: resolved_path.clone(),
                reason: format!("file `{}` did not yield a project document", resolved_path.display()),
            });
        };
        let session = session_from_loaded_project(*doc, archive_path, file_fingerprint, clean_archive);
        let new_id =
            self.open_window_internal(session, None, viewport, self.config.recovery_root.is_some(), current_epoch_ms(), archive_bytes_match_doc)?;
        if let Ok(new_win) = self.window_mut(new_id) {
            Self::record_loaded_project_import_warnings(new_win.app_mut(), &resolved_path, import_command_id, &import_warnings);
            new_win.app_mut().record_recent_file(&resolved_path.to_string_lossy());
        }
        self.notify_preferences_changed(new_id);
        if let Ok(orig_win) = self.window_mut(window_id)
            && matches!(orig_win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. })
        {
            orig_win.app_mut().canvas_dialogs.close_dialog();
        }
        Ok(DesktopEventOutcome {
            opened_window_id: Some(new_id),
            ..DesktopEventOutcome::command(
                window_id,
                format!("native_file_dialog.opened_new_window:{command_id}"),
                command_id,
                Some(json!({ "path": resolved_path.to_string_lossy(), "new_window": true })),
            )
        })
    }

    /// Route an OS open-file request (macOS Finder double-click / Open With / Dock drop) for
    /// `path` against `window_id` (`R30.4` / `CB-183`).
    ///
    /// - If another open window already has `path` open, focuses that window without duplicating it.
    /// - If `window_id` is clean and has no blocking modal (and `!force_new_window`), routes through
    ///   the canonical drop/open pipeline (loading `.curvebook`/`.cbtemplate` in place, or prompting
    ///   on `.pzfx`/`.prism`/`.xlsx`/`.csv`/`.tsv` when sheets already exist).
    /// - If `window_id` has unsaved changes, an open blocking modal, or `force_new_window` is set,
    ///   opens project/interchange files in a new window without discarding dirty edits or
    ///   disturbing the open modal, and prompts (`CB-018`) for tabular imports when applicable.
    ///
    /// # Errors
    /// Returns an error if `path` fails policy validation, cannot be loaded, or is a tabular file
    /// opened while a modal dialog is blocking `window_id`.
    pub fn handle_os_open_file(
        &mut self,
        window_id: DesktopWindowId,
        path: PathBuf,
        force_new_window: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        if let Some(existing_id) = self.find_open_window_for_path(&resolved_path) {
            return self.focus_or_refresh_open_file(window_id, existing_id, &resolved_path, "os_open_file.focused_existing");
        }
        let is_native_project_or_template = is_unpacked_project_target(&resolved_path)
            || resolved_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("curvebook") || ext.eq_ignore_ascii_case("cbtemplate"));
        if is_native_project_or_template {
            return self.open_path_in_window_with_policy(window_id, resolved_path, force_new_window);
        }
        let modal_open = self.window(window_id)?.app().has_open_modal();
        if force_new_window || modal_open {
            let is_delimited = matches!(
                curvebook_ui_egui::SpreadsheetFileKind::from_path(&resolved_path),
                Some(curvebook_ui_egui::SpreadsheetFileKind::Csv | curvebook_ui_egui::SpreadsheetFileKind::Tsv)
            );
            if is_delimited && modal_open {
                return Err(DesktopHostError::DialogBlocked(
                    "cannot open tabular file while a dialog is open; close or finish the current dialog first",
                ));
            }
            if !is_delimited {
                return self.open_path_in_window_with_policy(window_id, resolved_path, true);
            }
        }
        self.handle_file_dropped(window_id, resolved_path)
    }

    pub(super) fn open_path_in_window(&mut self, window_id: DesktopWindowId, path: PathBuf) -> Result<DesktopEventOutcome, DesktopHostError> {
        self.open_path_in_window_with_policy(window_id, path, false)
    }

    pub(super) fn open_path_in_window_with_policy(
        &mut self,
        window_id: DesktopWindowId,
        path: PathBuf,
        force_new_window: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let path = self.validate_host_path_for_window(Some(window_id), &path)?;
        {
            let win = self.window_mut(window_id)?;
            win.hovered_files.clear();
        }
        if let Some(existing_id) = self.find_open_window_for_path(&path) {
            return self.focus_or_refresh_open_file(window_id, existing_id, &path, "file.focused_existing_window");
        }
        let win = self.window(window_id)?;
        let open_new = force_new_window || self.config.new_instance || win.has_unsaved_changes() || win.app().has_open_modal();
        self.load_path_into_window(window_id, path, open_new)
    }

    /// Focus `existing_id`, which already has `path` open. When the file changed on disk since that
    /// window read or saved it, also reload it, or raise the open prompt if the window has unsaved
    /// changes. `focus_action` names the outcome when there is nothing to refresh.
    fn focus_or_refresh_open_file(
        &mut self,
        window_id: DesktopWindowId,
        existing_id: DesktopWindowId,
        path: &Path,
        focus_action: &'static str,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let _ = self.focus_window(existing_id)?;
        let opened_window_id = (existing_id != window_id).then_some(existing_id);
        let win = self.window_mut(existing_id)?;
        let changed_on_disk = win.app().session().file_fingerprint().is_some_and(|known| {
            curvebook_engine::capture_project_fingerprint(path, is_unpacked_project_target(path)).is_some_and(|now| !known.matches_on_disk(&now))
        });
        if !changed_on_disk {
            return Ok(DesktopEventOutcome { opened_window_id, ..DesktopEventOutcome::window_action(true, existing_id, focus_action) });
        }
        if win.app().has_open_modal() {
            return Err(DesktopHostError::DialogBlocked(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
        }
        if !win.has_unsaved_changes() {
            let outcome = self.load_path_into_window(existing_id, path.to_path_buf(), false)?;
            return Ok(DesktopEventOutcome { opened_window_id, ..outcome });
        }
        let command_id = drop_import_mode_command_for_path(path).unwrap_or("project.open");
        match open_import_mode_prompt_if_needed(win, command_id, path) {
            ImportModePrompt::Opened => Ok(DesktopEventOutcome {
                opened_window_id,
                ..DesktopEventOutcome::command(
                    existing_id,
                    format!("file.changed_confirm_import_mode:{command_id}"),
                    command_id,
                    Some(json!({ "path": path.to_string_lossy(), "prompted": true })),
                )
            }),
            ImportModePrompt::Blocked | ImportModePrompt::NotNeeded => Err(DesktopHostError::DialogBlocked(OPEN_BLOCKED_BY_DIALOG_MESSAGE)),
        }
    }

    /// Load `path` into `window_id`, replacing its project, or into a new window when `open_new`.
    fn load_path_into_window(&mut self, window_id: DesktopWindowId, path: PathBuf, open_new: bool) -> Result<DesktopEventOutcome, DesktopHostError> {
        match classify_and_load_path(&path)? {
            LoadedPathPayload::DelimitedTable { title, is_tsv, .. } => {
                let mut params = json!({
                    "path": path.to_string_lossy(),
                    "title": title,
                    "archetype": "column",
                });
                if is_tsv && let Some(obj) = params.as_object_mut() {
                    obj.insert(String::from("delimiter"), json!("\t"));
                }
                let win = self.window_mut(window_id)?;
                let outcome = win.execute_and_journal("table.importCsv", params)?;
                if let Some(sheet_id) = outcome.payload.get("sheet_id").and_then(Value::as_str) {
                    let _ = win.app.execute_command("sheet.select", json!({ "sheet_id": sheet_id }));
                    win.app.sync_views();
                }
                Ok(DesktopEventOutcome::command(window_id, "file.dropped_imported_table", "table.importCsv", Some(outcome.payload)))
            }
            LoadedPathPayload::Project {
                doc,
                archive_path,
                file_fingerprint,
                clean_archive,
                archive_bytes_match_doc,
                import_warnings,
                import_command_id,
            } => {
                let viewport = self.window(window_id)?.viewport;
                let session = session_from_loaded_project(*doc, archive_path, file_fingerprint, clean_archive);
                if open_new {
                    let new_id = self.open_window_internal(
                        session,
                        None,
                        viewport,
                        self.config.recovery_root.is_some(),
                        current_epoch_ms(),
                        archive_bytes_match_doc,
                    )?;
                    if let Ok(new_win) = self.window_mut(new_id) {
                        Self::record_loaded_project_import_warnings(new_win.app_mut(), &path, import_command_id, &import_warnings);
                        new_win.app_mut().record_recent_file(&path.to_string_lossy());
                    }
                    self.notify_preferences_changed(new_id);
                    return Ok(DesktopEventOutcome {
                        opened_window_id: Some(new_id),
                        ..DesktopEventOutcome::window_action(true, window_id, "file.dropped_opened_new_window")
                    });
                }

                let inherited_url_opener = self.url_opener.clone();
                let inherited_live_print = self.allow_live_os_print_dialog;
                let cfg_path_policy = self.config.path_policy.clone();
                let cfg_human_path_only = self.config.human_path_only;
                let cfg_clipboard_adapter = self.config.clipboard_adapter.clone();
                let win = self.window_mut(window_id)?;
                win.app.replace_session_preserving_policies(session);
                if let Some(opener) = inherited_url_opener {
                    win.app.set_url_opener(opener);
                }
                win.app.set_live_os_print_dialog(inherited_live_print);
                if cfg_path_policy != curvebook_engine::ExternalPathPolicy::default() {
                    win.app.session_mut().set_path_policy(cfg_path_policy);
                }
                if cfg_human_path_only {
                    win.app.set_human_path_only(true);
                }
                if let Some(adapter) = cfg_clipboard_adapter
                    && !win.app.has_custom_clipboard_adapter()
                {
                    win.app.set_clipboard_adapter(adapter);
                }
                Self::record_loaded_project_import_warnings(win.app_mut(), &path, import_command_id, &import_warnings);
                win.app_mut().record_recent_file(&path.to_string_lossy());
                win.dirty_commands.clear();
                win.recovered_unsaved_checkpoint = false;
                win.allow_archive_byte_reuse = archive_bytes_match_doc;
                win.refresh_cached_file_identity();
                win.sync_journal_document_path();
                let checkpoint_err =
                    if archive_bytes_match_doc && let Some(archive_path) = clean_native_archive_path(win.app.session()).map(Path::to_path_buf) {
                        if win.recovery_journal.is_some() {
                            // Overwrite any prior-project `snapshot.cbj` / `ops.journal` in this active
                            // recovery dir so a crash or clean-close restart never resurrects it.
                            win.checkpoint_recovery_journal_from_saved_file(&archive_path).err()
                        } else {
                            win.deferred_journal_seed = true;
                            win.last_checkpoint_mutation_seq = None;
                            None
                        }
                    } else {
                        win.checkpoint_recovery_journal().err()
                    };
                if let Some(err) = checkpoint_err {
                    let warn = curvebook_format::ImportWarning::new(
                        curvebook_format::ImportWarningKind::MissingMetadata,
                        "recovery",
                        format_recovery_failure_warning(&err.to_string()),
                    );
                    Self::record_loaded_project_import_warnings(win.app_mut(), &path, Some("recovery.checkpoint"), &[warn]);
                }
                self.record_local_lease_update(window_id, false);
                self.refresh_concurrent_open_notice(window_id);
                self.notify_preferences_changed(window_id);
                Ok(DesktopEventOutcome::window_action(true, window_id, "file.dropped_loaded_in_window"))
            }
        }
    }

    fn handle_menu_action(&mut self, window_id: DesktopWindowId, command_id: String) -> Result<DesktopEventOutcome, DesktopHostError> {
        let trimmed = command_id.trim();
        if trimmed.is_empty() {
            return Err(DesktopHostError::InvalidInput(String::from("MenuAction command_id must not be empty")));
        }
        {
            let win = self.window_mut(window_id)?;
            win.push_chrome_dispatched_action(trimmed.to_owned());
        }

        if matches!(trimmed, "ui.import.data.open" | "table.importCsv" | "table.importXlsx") {
            return self.handle_spreadsheet_import_request(
                window_id,
                curvebook_ui_egui::SpreadsheetImportRequest::choose_file(curvebook_ui_egui::SpreadsheetImportTrigger::MenuOrCommand),
            );
        }

        let route = {
            let win = self.window(window_id)?;
            resolve_desktop_command_route(&win.app, win.app.session().file_path(), trimmed).map_err(DesktopHostError::InvalidInput)?
        };

        match route {
            DesktopCommandRoute::HostAction { action } => match action {
                "window.new" => {
                    let viewport = self.window(window_id)?.viewport;
                    let new_id = self.open_window(None, viewport)?;
                    Ok(DesktopEventOutcome {
                        opened_window_id: Some(new_id),
                        ..DesktopEventOutcome::command(window_id, "menu.new_window", trimmed, None)
                    })
                }
                "window.close" => {
                    self.persist_window_preferences(window_id);
                    self.handle_window_close_requested(window_id, false)
                }
                "app.quit" => self.request_app_quit(Some(window_id), false),
                "edit.cut" => self.cut_selection(window_id),
                "edit.copy" => self.handle_clipboard_copy(window_id),
                "ui.clipboard.copyForSlides" => self.handle_clipboard_copy_for_slides(window_id, FIGURE_CLIPBOARD_DPI),
                "edit.paste" => self.handle_menu_paste(window_id),
                "table.pasteTranspose" => self.handle_clipboard_paste_with_transpose(window_id, None, true),
                other => Err(DesktopHostError::InvalidInput(format!("unhandled host action `{other}`"))),
            },
            DesktopCommandRoute::UiCommand { ui_command_id, params } => {
                let win = self.window_mut(window_id)?;
                let prev_prefs = capture_desktop_pref_fingerprint(&win.app);
                let ui_res = if is_pure_ui_command(&ui_command_id) {
                    let ui_res = dispatch_ui_command(&mut win.app, &ui_command_id, &params)
                        .map_err(DesktopHostError::InvalidInput)?
                        .ok_or_else(|| DesktopHostError::InvalidInput(format!("UI command `{ui_command_id}` is not registered in dispatcher")))?;
                    win.app.sync_views();
                    ui_res
                } else {
                    win.with_rollback_checkpoint(
                        |app| {
                            let ui_res =
                                dispatch_ui_command(app, &ui_command_id, &params).map_err(DesktopHostError::InvalidInput)?.ok_or_else(|| {
                                    DesktopHostError::InvalidInput(format!("UI command `{ui_command_id}` is not registered in dispatcher"))
                                })?;
                            app.sync_views();
                            Ok((ui_res, Some(trimmed.to_owned())))
                        },
                        |err| err,
                    )?
                };
                if prev_prefs != capture_desktop_pref_fingerprint(&win.app) {
                    self.notify_preferences_changed(window_id);
                }
                Ok(DesktopEventOutcome::command(window_id, "menu.ui_command", trimmed, Some(ui_res)))
            }
            DesktopCommandRoute::UiDialogOpener { kind, target_sheet_id, query } => {
                let win = self.window_mut(window_id)?;
                let payload = if kind != HostDialogOpener::DeleteSheetConfirm {
                    let payload = open_desktop_dialog(&mut win.app, kind, target_sheet_id.as_deref(), query.as_deref())
                        .map_err(DesktopHostError::InvalidInput)?;
                    win.app.sync_views();
                    payload
                } else {
                    win.with_rollback_checkpoint(
                        |app| {
                            let payload = open_desktop_dialog(app, kind, target_sheet_id.as_deref(), query.as_deref())
                                .map_err(DesktopHostError::InvalidInput)?;
                            app.sync_views();
                            Ok((payload, Some(trimmed.to_owned())))
                        },
                        |err| err,
                    )?
                };
                Ok(DesktopEventOutcome::command(window_id, "menu.dialog_opened", trimmed, Some(payload)))
            }
            DesktopCommandRoute::EngineCommand { engine_command_id, params } => {
                let win = self.window_mut(window_id)?;
                let prev_prefs = capture_desktop_pref_fingerprint(&win.app);
                let outcome = win.execute_and_journal(&engine_command_id, params)?;
                if prev_prefs != capture_desktop_pref_fingerprint(&win.app) {
                    self.notify_preferences_changed(window_id);
                }
                Ok(DesktopEventOutcome::command(window_id, "menu.engine_command", trimmed, Some(outcome.payload)))
            }
        }
    }

    fn handle_animation_tick(&mut self, dt_sec: f64) -> Result<DesktopEventOutcome, DesktopHostError> {
        for win in self.windows.values_mut() {
            if let Some(journal) = &mut win.recovery_journal {
                maybe_renew_journal_lease_periodically(journal);
            }
        }
        let _ = dt_sec;
        Ok(DesktopEventOutcome { handled: false, action: String::from("animation.idle"), ..Default::default() })
    }

    fn handle_redraw_requested(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        let frame = win.render_frame()?;
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.redrawn"),
            window_id: Some(window_id),
            frame: Some(frame),
            ..Default::default()
        })
    }
}

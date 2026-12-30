#![forbid(unsafe_code)]

//! Per-window desktop session state, control-frame dispatch, recovery checkpointing, and frame rendering.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use curvebook_engine::{CommandOutcome, Session};
use curvebook_format::{CrashRecoveryJournal, JournalBackend, JournalRecoveryWarning};
use curvebook_platform::FileIdentity;
use curvebook_ui_egui::control_io::host_routing::{is_read_only_control_method, is_read_only_ui_command};
use curvebook_ui_egui::egui_shell::{PendingUiIntents, UiIntent, UiIntentBatchResult};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{ControlAuth, ControlPostRequestContext, UiApp, normalize_beta_gui_locale, serve_control_stream_with_quit_and_hook};
use serde_json::Value;

use super::DesktopHostError;
use super::recovery::{
    BoxedJournalBackend, abort_journal_lease_best_effort, clean_native_archive_path, cleanup_isolated_instance_dir_best_effort,
    maybe_renew_journal_lease_checked, maybe_renew_journal_lease_periodically, read_verified_clean_native_archive_bytes, sync_journal_document_path,
};
use super::types::{
    BASE_LOGICAL_DPI, ControlFrameKind, DesktopFrameOutput, DesktopHostConfig, DesktopMenuChromeState, DesktopWindowId, IN_WINDOW_MENU_BAR_HEIGHT_PT,
    LiveControlFrameOutput, MenuChromeMode, PendingAllTablesExport, build_control_reauth_line, build_menu_sections, classify_control_frame,
    parse_theme_mode,
};

#[cfg(unix)]
pub(super) fn file_identity_for_path(path: &Path) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some(FileIdentity { dev: meta.dev(), ino: meta.ino() })
}

#[cfg(not(unix))]
pub(super) fn file_identity_for_path(_path: &Path) -> Option<FileIdentity> {
    None
}

pub(super) fn resolve_path_identity(path: &Path) -> (Option<FileIdentity>, Option<PathBuf>) {
    let identity = file_identity_for_path(path);
    let canonical = std::fs::canonicalize(path).or_else(|_| std::path::absolute(path)).ok();
    (identity, canonical)
}

pub(super) fn is_readonly_control_method(method: &str) -> bool {
    is_read_only_control_method(method) || method == "app.quit"
}

fn command_may_journal(command_id: &str) -> bool {
    matches!(command_id, "edit.undo" | "edit.redo" | "project.save")
        || curvebook_engine::cmd::registry()
            .get(command_id)
            .is_some_and(|spec| spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT))
}

fn record_pending_cleanup_warning(journal: &CrashRecoveryJournal<BoxedJournalBackend>, recovery_warnings: &mut Vec<JournalRecoveryWarning>) {
    if journal.has_pending_journal_cleanup() && !recovery_warnings.iter().any(|w| w.kind == "checkpoint_journal_cleanup_pending") {
        recovery_warnings.push(JournalRecoveryWarning {
            line: 0,
            kind: String::from("checkpoint_journal_cleanup_pending"),
            message: String::from("recovery snapshot committed, but truncating `ops.journal` is still pending retry"),
        });
    }
}

const MAX_CHROME_DISPATCHED_ACTIONS: usize = 64;
const MAX_DIRTY_COMMANDS: usize = 128;

fn push_bounded_dirty_command(dirty_commands: &mut Vec<String>, label: String) {
    if dirty_commands.len() >= MAX_DIRTY_COMMANDS {
        let excess = dirty_commands.len() - MAX_DIRTY_COMMANDS + 1;
        dirty_commands.drain(..excess);
    }
    dirty_commands.push(label);
}

/// Return `true` when `ui_command_id` is guaranteed to touch only UI shell state and never mutate
/// `Session` (`CB-1208`).
pub(crate) fn is_pure_ui_command(ui_command_id: &str) -> bool {
    (is_read_only_ui_command(ui_command_id) && ui_command_id != "ui.result.applyRemediation")
        || matches!(ui_command_id, "ui.print.open" | "file.print" | "ui.screenshot")
}

pub(crate) fn command_may_mutate_for_background_guard(command_id: &str) -> bool {
    let base = command_id.split(':').next().unwrap_or(command_id);
    if is_pure_ui_command(base) || matches!(base, "ui.clipboard.copyForSlides" | "ui.applyPipeline.open" | "ui.export.allTablesCsv") {
        return false;
    }
    command_may_journal(base)
        || matches!(
            base,
            "project.open"
                | "project.save"
                | "project.saveAs"
                | "file.new"
                | "file.open"
                | "file.save"
                | "file.save_as"
                | "edit.cut"
                | "edit.paste"
                | "edit.clear"
                | "edit.pasteGraphStyle"
                | "table.pasteTranspose"
        )
        || base.starts_with("table.import")
        || base.starts_with("ui.")
}

pub(crate) fn intent_may_mutate_session_for_host(intent: &UiIntent) -> bool {
    if !intent.may_mutate_session() {
        return false;
    }
    match intent {
        UiIntent::HistoryBack | UiIntent::HistoryForward | UiIntent::JumpToDataColumn { .. } => false,
        UiIntent::UiCommand { command_id, .. } => !is_pure_ui_command(command_id),
        UiIntent::Exec(cmd) => command_may_journal(cmd.command_id()),
        UiIntent::EngineCommand { command_id, .. } => command_may_journal(command_id),
        _ => true,
    }
}

fn checkpoint_bytes_into_journal(
    snapshot_bytes: &[u8],
    journal: &mut CrashRecoveryJournal<BoxedJournalBackend>,
    recovery_warnings: &mut Vec<JournalRecoveryWarning>,
    context: &str,
) -> Result<(), DesktopHostError> {
    let outcome = journal.checkpoint(snapshot_bytes).map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to {context}: {err}")))?;
    if !outcome.warnings.is_empty() {
        for warning in &outcome.warnings {
            eprintln!("curvebook recovery checkpoint warning: {}", warning.message);
        }
        recovery_warnings.extend(outcome.warnings);
    }
    Ok(())
}

fn checkpoint_session_into_journal(
    session: &Session,
    journal: &mut CrashRecoveryJournal<BoxedJournalBackend>,
    recovery_warnings: &mut Vec<JournalRecoveryWarning>,
    context: &str,
) -> Result<(), DesktopHostError> {
    session.checkpoint_journal(journal).map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to {context}: {err}")))?;
    record_pending_cleanup_warning(journal, recovery_warnings);
    Ok(())
}

fn apply_control_journal_steps(
    app: &UiApp,
    recovery_journal: &mut Option<CrashRecoveryJournal<BoxedJournalBackend>>,
    dirty_commands: &mut Vec<String>,
    recovery_warnings: &mut Vec<JournalRecoveryWarning>,
    last_checkpoint_mutation_seq: &mut Option<u64>,
    deferred_journal_seed: &mut bool,
    ctx: &ControlPostRequestContext<'_>,
) -> Result<(), DesktopHostError> {
    let mut added_dirty_commands: Vec<String> = Vec::new();
    let mut clear_dirty_commands = false;
    let mut recorded_any_step = false;
    let mut requires_final_checkpoint = false;
    let mut mutating_step_count = 0usize;
    if !ctx.rolled_back {
        for step in ctx.steps {
            if step.mutated {
                recorded_any_step = true;
                mutating_step_count += 1;
                added_dirty_commands.push(step.command_id.clone());
                if Session::command_requires_wal_checkpoint(&step.command_id) || step.command_id.starts_with("ui.") {
                    requires_final_checkpoint = true;
                }
            } else if step.command_id == "project.save" && extract_project_save_path(&step.params).is_some() {
                recorded_any_step = true;
                if !app.session().is_dirty() {
                    clear_dirty_commands = true;
                    added_dirty_commands.clear();
                }
                requires_final_checkpoint = true;
            }
        }
        if mutating_step_count > 1 {
            // Persist multi-step control batches atomically via one snapshot checkpoint so a
            // failure mid-batch can never leave partial WAL lines behind after rollback (`R17.11`).
            requires_final_checkpoint = true;
        }

        if !is_readonly_control_method(ctx.method) {
            let recorded_mutating_steps = u64::try_from(mutating_step_count).unwrap_or(u64::MAX);
            let seq_delta = app.mutation_seq().wrapping_sub(ctx.prev_mutation_seq);
            let now_dirty = app.session().is_dirty();
            let stack_changed = app.session().undo_depth() != ctx.prev_undo_depth || app.session().redo_depth() != ctx.prev_redo_depth;
            let became_dirty = !ctx.prev_dirty && now_dirty;
            let unrecorded_mutation = seq_delta > recorded_mutating_steps || (!recorded_any_step && (seq_delta > 0 || stack_changed || became_dirty));
            if unrecorded_mutation {
                recorded_any_step = true;
                requires_final_checkpoint = true;
                if now_dirty {
                    added_dirty_commands.push(ctx.method.to_owned());
                }
            }
        }

        if !app.session().is_dirty() {
            clear_dirty_commands = true;
            added_dirty_commands.clear();
        }
    }

    if recorded_any_step && let Some(journal) = recovery_journal.as_mut() {
        maybe_renew_journal_lease_checked(journal)?;
        if requires_final_checkpoint {
            // A batch containing any checkpoint-requiring step (`edit.undo`, `edit.redo`,
            // `READS_FILESYSTEM`, `project.save`, a UI command, multi-step batch, or an unrecorded
            // mutation) must snapshot the final post-batch state ONCE without also appending
            // subsequent steps that would double-replay or partially persist on crash recovery.
            checkpoint_session_into_journal(app.session(), journal, recovery_warnings, &format!("checkpoint control WAL batch `{}`", ctx.method))?;
            *last_checkpoint_mutation_seq = Some(app.mutation_seq());
            *deferred_journal_seed = false;
        } else {
            if *deferred_journal_seed {
                checkpoint_session_into_journal(app.session(), journal, recovery_warnings, "seed deferred recovery snapshot")?;
                *last_checkpoint_mutation_seq = Some(app.mutation_seq());
                *deferred_journal_seed = false;
            } else {
                for step in ctx.steps {
                    if step.mutated {
                        app.session().record_outcome_to_journal(journal, &step.command_id, &step.params, true).map_err(|err| {
                            DesktopHostError::RecoveryJournal(format!("failed to record control WAL entry `{}`: {err}", step.command_id))
                        })?;
                    }
                }
                *last_checkpoint_mutation_seq = None;
            }
            record_pending_cleanup_warning(journal, recovery_warnings);
        }
    }
    if clear_dirty_commands {
        dirty_commands.clear();
    }
    for cmd in added_dirty_commands {
        push_bounded_dirty_command(dirty_commands, cmd);
    }
    Ok(())
}

pub(super) fn is_auth_handshake_line(trimmed: &str) -> bool {
    serde_json::from_str::<Value>(trimmed)
        .ok()
        .and_then(|val| {
            val.as_object().and_then(|obj| obj.get("method").or_else(|| obj.get("op"))).and_then(Value::as_str).map(|m| m.trim() == "auth")
        })
        .unwrap_or(false)
}

fn strip_first_control_response_line(bytes: &[u8]) -> Result<Vec<u8>, DesktopHostError> {
    let Some(nl_pos) = bytes.iter().position(|&b| b == b'\n') else {
        return Err(DesktopHostError::InvalidInput(String::from("missing reauth response delimiter")));
    };
    Ok(bytes.get(nl_pos + 1..).unwrap_or_default().to_vec())
}

fn parse_auth_response_ok(response_bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(response_bytes).ok().and_then(|val| val.get("ok").and_then(Value::as_bool)).unwrap_or(false)
}

pub(super) fn extract_project_save_path(params: &Value) -> Option<PathBuf> {
    const PATH_KEYS: &[&str] = &[
        "path",
        "file_path",
        "filePath",
        "output_path",
        "outputPath",
        "destination_path",
        "destinationPath",
        "unpacked_dir",
        "unpackedDir",
        "dir",
        "directory",
    ];
    PATH_KEYS.iter().find_map(|k| params.get(*k)).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn frame_has_valid_per_request_token(raw_bytes: &[u8], auth: &ControlAuth) -> bool {
    let Ok(text) = std::str::from_utf8(raw_bytes) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(text.trim()) else {
        return false;
    };
    val.as_object().and_then(|obj| obj.get("token")).and_then(Value::as_str).is_some_and(|tok| auth.verify(tok))
}

fn dispatch_live_control_frame_with_hook<F>(
    win: &mut DesktopWindowSession,
    raw_bytes: &[u8],
    auth: &ControlAuth,
    conn_authenticated: bool,
    on_post_request: &mut F,
) -> Result<LiveControlFrameOutput, DesktopHostError>
where
    F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
{
    let kind = classify_control_frame(raw_bytes);
    if kind == ControlFrameKind::Empty {
        return Ok(LiveControlFrameOutput { response_bytes: Vec::new(), quit: false, close_connection: false, auth_succeeded: None });
    }

    let valid_inline_token = !conn_authenticated && kind == ControlFrameKind::Command && frame_has_valid_per_request_token(raw_bytes, auth);
    let prepended_reauth = kind == ControlFrameKind::Command && (conn_authenticated || valid_inline_token);
    let reauth_line = if prepended_reauth { Some(build_control_reauth_line(auth).map_err(DesktopHostError::InvalidInput)?) } else { None };
    let mut out_bytes = Vec::new();
    let mut last_saved_path: Option<PathBuf> = None;
    let mut clean_after_save = false;
    let mut journal_hook_ok = true;
    let quit = win
        .with_control_journal_hook(|app, journal_hook| {
            let mut combined_hook = |app_ref: &UiApp, ctx: &ControlPostRequestContext<'_>| -> Result<(), String> {
                if let Err(err) = journal_hook(app_ref, ctx) {
                    journal_hook_ok = false;
                    return Err(err);
                }
                if !ctx.rolled_back {
                    for step in ctx.steps {
                        if step.command_id == "project.save" {
                            // Only record a saved path / clean transition when `project.save`
                            // actually wrote to a file destination (recorded from `outcome.payload["path"]`).
                            // Pathless `return_bytes: true` saves must leave dirty file-backed state intact.
                            if let Some(path) = extract_project_save_path(&step.params) {
                                last_saved_path = Some(path);
                                clean_after_save = true;
                            }
                        } else if step.mutated {
                            clean_after_save = false;
                        }
                    }
                    let recorded_mutating_steps = u64::try_from(ctx.steps.iter().filter(|s| s.mutated).count()).unwrap_or(u64::MAX);
                    if app_ref.mutation_seq().wrapping_sub(ctx.prev_mutation_seq) > recorded_mutating_steps {
                        clean_after_save = false;
                    }
                }
                on_post_request(app_ref, ctx)
            };
            if let Some(ref prefix) = reauth_line {
                let mut reader = BufReader::new(Cursor::new(prefix.as_bytes()).chain(Cursor::new(raw_bytes)));
                serve_control_stream_with_quit_and_hook(app, &mut reader, &mut out_bytes, auth, &mut combined_hook)
            } else {
                let mut reader = BufReader::new(Cursor::new(raw_bytes));
                serve_control_stream_with_quit_and_hook(app, &mut reader, &mut out_bytes, auth, &mut combined_hook)
            }
        })
        .map_err(|err| DesktopHostError::io("control dispatch I/O error", err))?;
    if journal_hook_ok && let Some(saved_path) = last_saved_path {
        let final_path = win.app().session().file_path().map(Path::to_path_buf).unwrap_or(saved_path);
        let already_clean_at_path =
            clean_after_save && win.app().session().file_path() == Some(final_path.as_path()) && !win.app().session().is_dirty();
        if !already_clean_at_path {
            win.app_mut().session_mut().set_file_path(Some(final_path.clone()), clean_after_save);
        }
        win.refresh_cached_file_identity();
        if clean_after_save {
            win.dirty_commands.clear();
            win.recovered_unsaved_checkpoint = false;
            if !win.is_journal_checkpoint_current()
                && let Err(err) = win.checkpoint_recovery_journal_from_saved_file(&final_path)
            {
                let _ = win.record_post_save_recovery_warning(&final_path, &err);
            }
        }
    }
    win.app_mut().sync_views();

    let response_bytes = if prepended_reauth { strip_first_control_response_line(&out_bytes)? } else { out_bytes };
    let auth_succeeded = if kind == ControlFrameKind::Auth {
        Some(parse_auth_response_ok(&response_bytes))
    } else if kind == ControlFrameKind::Command && !conn_authenticated && frame_has_valid_per_request_token(raw_bytes, auth) {
        Some(true)
    } else {
        None
    };
    let close_connection = quit || kind == ControlFrameKind::Http;
    Ok(LiveControlFrameOutput { response_bytes, quit, close_connection, auth_succeeded })
}

pub(super) fn configure_app_overrides(app: &mut UiApp, cfg: &DesktopHostConfig) -> Result<(), DesktopHostError> {
    if let Some(locale) = cfg.locale_override.as_deref() {
        let _ = app.set_locale(normalize_beta_gui_locale(locale));
    }
    if let Some(theme_raw) = cfg.theme_override.as_deref() {
        let mode = parse_theme_mode(theme_raw).map_err(DesktopHostError::InvalidInput)?;
        app.set_theme_mode(mode);
    }
    app.session_mut().set_path_policy(cfg.path_policy.clone());
    app.set_human_path_only(cfg.human_path_only);
    if let Some(adapter) = cfg.clipboard_adapter.as_ref() {
        app.set_clipboard_adapter(Arc::clone(adapter));
    }
    app.sync_views();
    Ok(())
}

#[derive(Clone)]
pub(super) struct PreferenceBaselineDropHook(pub(super) Arc<dyn Fn(u64) + Send + Sync>);

impl std::fmt::Debug for PreferenceBaselineDropHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PreferenceBaselineDropHook(..)")
    }
}

/// Per-window desktop UI + engine + HiDPI viewport + WAL recovery state.
#[derive(Debug)]
pub struct DesktopWindowSession {
    pub(super) id: DesktopWindowId,
    pub(super) pref_baseline_id: u64,
    pub(super) pref_baseline_cleanup: Option<PreferenceBaselineDropHook>,
    pub(super) app: UiApp,
    pub(super) viewport: ViewportMetrics,
    pub(super) focused: bool,
    pub(super) in_window_menus: bool,
    pub(super) active_menu_key: Option<String>,
    pub(super) chrome_dispatched_actions: VecDeque<String>,
    pub(super) dirty_commands: Vec<String>,
    pub(super) recovery_dir: Option<PathBuf>,
    pub(super) recovery_journal: Option<CrashRecoveryJournal<BoxedJournalBackend>>,
    pub(super) last_checkpoint_mutation_seq: Option<u64>,
    pub(super) deferred_journal_seed: bool,
    pub(super) allow_archive_byte_reuse: bool,
    pub(super) recovered_from_crash: bool,
    pub(super) recovered_unsaved_checkpoint: bool,
    pub(super) recovery_warnings: Vec<JournalRecoveryWarning>,
    pub(super) concurrent_open_notice: Option<String>,
    pub(super) concurrent_open_remediation: Option<String>,
    pub(super) hovered_files: Vec<PathBuf>,
    pub(super) last_frame: Option<DesktopFrameOutput>,
    /// Cached `Session::file_path()` paired with its resolved `(FileIdentity, canonical_path)` so
    /// [`super::DesktopHostRuntime::find_open_window_for_path`] runs in O(1) syscalls (`CB-347`).
    pub(super) cached_file_path: Option<PathBuf>,
    pub(super) cached_file_identity: Option<FileIdentity>,
    pub(super) cached_file_canonical: Option<PathBuf>,
    /// Export All Data Tables batch waiting for the user to decide what to do about files that
    /// already exist in the chosen folder. The folder is held here, never taken from UI params.
    pub(super) pending_all_tables_export: Option<PendingAllTablesExport>,
}

impl Drop for DesktopWindowSession {
    fn drop(&mut self) {
        if let Some(cleanup) = self.pref_baseline_cleanup.take() {
            (cleanup.0)(self.pref_baseline_id);
        }
    }
}

impl DesktopWindowSession {
    /// Window identifier.
    #[must_use]
    pub const fn id(&self) -> DesktopWindowId {
        self.id
    }

    /// Stable process-unique preference baseline identifier for this window session (`CB-734`).
    #[must_use]
    pub const fn preference_baseline_id(&self) -> u64 {
        self.pref_baseline_id
    }

    /// Borrow the underlying UI application state for this window.
    #[must_use]
    pub const fn app(&self) -> &UiApp {
        &self.app
    }

    /// Mutably borrow the underlying UI application state for this window.
    pub fn app_mut(&mut self) -> &mut UiApp {
        &mut self.app
    }

    /// Whether a full-stage overlay (`Welcome Hub`, `Launcher`, or `Portfolio Gallery`) currently
    /// covers the workspace sheet stage so sheet/table commands must not act on a hidden table.
    #[must_use]
    pub(crate) fn app_has_stage_hiding_overlay(app: &UiApp) -> bool {
        app.nav.welcome.open || app.egui_views.launcher_open || app.nav.gallery.open
    }

    /// Whether this window's workspace sheet stage is currently covered by a full-stage overlay.
    #[must_use]
    pub(crate) fn has_stage_hiding_overlay(&self) -> bool {
        Self::app_has_stage_hiding_overlay(&self.app)
    }

    /// Whether a blocking modal dialog or full-stage overlay currently obscures the active sheet.
    #[must_use]
    pub(crate) fn stage_is_blocked_by_modal_or_overlay(&self) -> bool {
        self.app.has_open_modal() || self.has_stage_hiding_overlay()
    }

    /// Resolve the sheet currently displayed in the focused pane (honoring split-view pane focus).
    #[must_use]
    pub(crate) fn focused_visible_sheet_id(&self) -> Option<curvebook_doc::SheetId> {
        let focused_secondary =
            self.app.egui_views.center_stage.focused_split_pane == curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot::Secondary;
        self.app.split.focused_pane_sheet(self.app.document(), focused_secondary)
    }

    /// Resolve the active unfrozen Graph/Layout sheet for native `graph.insertImage` / `layout.insertImage` (`F35b`).
    pub(super) fn resolve_insert_image_target(&self, command_id: &str, sheet_hint: Option<&str>) -> Result<curvebook_doc::SheetId, DesktopHostError> {
        let is_graph = command_id == "graph.insertImage";
        let kind = if is_graph { super::file_ops::NativeExportTargetKind::Graph } else { super::file_ops::NativeExportTargetKind::Layout };
        let doc = self.app.document();
        let id = match sheet_hint.map(str::trim) {
            Some("") => return Err(DesktopHostError::InvalidInput(format!("sheet_id must not be empty for `{command_id}`"))),
            Some(hint) => super::file_ops::resolve_native_export_sheet_id_with_hint(doc, kind, Some(hint), command_id)?,
            None if self.stage_is_blocked_by_modal_or_overlay() => {
                return Err(DesktopHostError::InvalidInput(format!("cannot run `{command_id}` while an overlay or modal is open")));
            }
            None => self
                .focused_visible_sheet_id()
                .filter(|id| if is_graph { doc.graph_sheet(id).is_some() } else { doc.layout_sheet(id).is_some() })
                .ok_or_else(|| DesktopHostError::InvalidInput(format!("no active matching sheet available for `{command_id}`")))?,
        };
        if doc.is_sheet_frozen(&id) {
            return Err(DesktopHostError::InvalidInput(format!("target sheet `{}` is frozen for `{command_id}`", id.as_str())));
        }
        Ok(id)
    }

    /// Whether any grid inline cell/title editor is currently open (legacy or primary/secondary egui).
    #[must_use]
    pub(crate) fn has_open_grid_inline_edit(&self) -> bool {
        self.app.inline_editor.active
            || self.app.egui_views.column_grid.inline_edit.is_some()
            || self.app.egui_views.center_stage.secondary_column_grid.inline_edit.is_some()
    }

    /// Current HiDPI logical + physical viewport metrics for this window.
    #[must_use]
    pub const fn viewport(&self) -> ViewportMetrics {
        self.viewport
    }

    /// Whether this window currently holds focus in [`super::DesktopHostRuntime`].
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether this window has unsaved edits that should trigger [`super::CloseDisposition::PromptUnsaved`].
    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        self.app.session().is_dirty() || !self.dirty_commands.is_empty() || self.recovered_unsaved_checkpoint
    }

    /// Recorded mutating command IDs since the window was created or last saved/loaded cleanly.
    #[must_use]
    pub fn dirty_commands(&self) -> &[String] {
        &self.dirty_commands
    }

    /// Isolated crash-recovery journal directory bound to this window, if active.
    #[must_use]
    pub fn recovery_dir(&self) -> Option<&Path> {
        self.recovery_dir.as_deref()
    }

    /// Whether opening this window recovered a stale lock, WAL commands, or damaged entries from a previous crash.
    #[must_use]
    pub const fn recovered_from_crash(&self) -> bool {
        self.recovered_from_crash
    }

    /// Whether an active crash-recovery journal is attached to this window.
    #[must_use]
    pub const fn has_recovery_journal(&self) -> bool {
        self.recovery_journal.is_some()
    }

    /// Replace this window's attached crash-recovery journal with a custom [`JournalBackend`]
    /// (for example an injectable failing backend in integration tests; `R17.11`).
    pub fn attach_recovery_journal<B: JournalBackend + Send + 'static>(&mut self, journal: CrashRecoveryJournal<B>) {
        if let Some(prev) = self.recovery_journal.take() {
            abort_journal_lease_best_effort(prev);
        }
        self.recovery_journal = Some(journal.map_backend(BoxedJournalBackend::new));
        self.last_checkpoint_mutation_seq = None;
        self.deferred_journal_seed = false;
    }

    pub(super) fn push_chrome_dispatched_action(&mut self, action: String) {
        if self.chrome_dispatched_actions.len() >= MAX_CHROME_DISPATCHED_ACTIONS {
            let _ = self.chrome_dispatched_actions.pop_front();
        }
        self.chrome_dispatched_actions.push_back(action);
    }

    pub(super) fn push_dirty_command(&mut self, label: String) {
        push_bounded_dirty_command(&mut self.dirty_commands, label);
    }

    pub(crate) fn is_journal_checkpoint_current(&self) -> bool {
        self.recovery_journal.is_some() && !self.deferred_journal_seed && self.last_checkpoint_mutation_seq == Some(self.app.mutation_seq())
    }

    pub(super) fn ensure_journal_seeded(&mut self) -> Result<(), DesktopHostError> {
        if !self.deferred_journal_seed {
            return Ok(());
        }
        let file_path = self.app.session().file_path().map(Path::to_path_buf);
        if let Some(journal) = &mut self.recovery_journal {
            maybe_renew_journal_lease_checked(journal)?;
            let raw_archive_bytes = if self.allow_archive_byte_reuse {
                clean_native_archive_path(self.app.session()).and_then(|p| read_verified_clean_native_archive_bytes(self.app.session(), p))
            } else {
                None
            };
            if let Some(bytes) = raw_archive_bytes {
                checkpoint_bytes_into_journal(&bytes, journal, &mut self.recovery_warnings, "seed deferred recovery snapshot")?;
            } else {
                checkpoint_session_into_journal(self.app.session(), journal, &mut self.recovery_warnings, "seed deferred recovery snapshot")?;
            }
            sync_journal_document_path(journal, file_path.as_deref());
            self.last_checkpoint_mutation_seq = Some(self.app.mutation_seq());
        }
        self.deferred_journal_seed = false;
        Ok(())
    }

    /// Structured WAL recovery warnings recorded when opening this window, if any.
    #[must_use]
    pub fn recovery_warnings(&self) -> &[JournalRecoveryWarning] {
        &self.recovery_warnings
    }

    /// Concurrent-instance notice shown when this window opened a project already open in another
    /// active CurveBook instance (`R30.7`), if any.
    #[must_use]
    pub fn concurrent_open_notice(&self) -> Option<&str> {
        self.concurrent_open_notice.as_deref()
    }

    /// Actionable remediation paired with [`Self::concurrent_open_notice`], if any (`R30.7`).
    #[must_use]
    pub fn concurrent_open_remediation(&self) -> Option<&str> {
        self.concurrent_open_remediation.as_deref()
    }

    /// Synchronize cached `(FileIdentity, canonical_path)` when `Session::file_path()` changed (`CB-347`).
    pub(super) fn sync_cached_file_identity(&mut self) {
        if self.cached_file_path.as_deref() == self.app.session().file_path() {
            return;
        }
        self.refresh_cached_file_identity();
    }

    /// Unconditionally refresh cached `(FileIdentity, canonical_path)` for `Session::file_path()`,
    /// e.g. after atomic save replaces the on-disk inode (`CB-347`).
    pub(super) fn refresh_cached_file_identity(&mut self) {
        match self.app.session().file_path().map(Path::to_path_buf) {
            Some(path) => {
                let (identity, canonical) = resolve_path_identity(&path);
                self.cached_file_path = Some(path);
                self.cached_file_identity = identity;
                self.cached_file_canonical = canonical;
            }
            None => {
                self.cached_file_path = None;
                self.cached_file_identity = None;
                self.cached_file_canonical = None;
            }
        }
    }

    pub(super) fn sync_journal_document_path(&mut self) {
        self.sync_cached_file_identity();
        let file_path = self.app.session().file_path().map(Path::to_path_buf);
        if let Some(journal) = &mut self.recovery_journal {
            sync_journal_document_path(journal, file_path.as_deref());
        }
    }

    /// Paths currently hovering over this window between `FileHovered` and `FileDropped`/`FileHoverCancelled`.
    #[must_use]
    pub fn hovered_files(&self) -> &[PathBuf] {
        &self.hovered_files
    }

    /// Last rendered software `egui` frame, if [`super::DesktopHostEvent::RedrawRequested`] has run.
    #[must_use]
    pub fn last_frame(&self) -> Option<&DesktopFrameOutput> {
        self.last_frame.as_ref()
    }

    /// Native window title combining document filename/untitled status, dirty marker, and `CurveBook` brand.
    #[must_use]
    pub fn window_title(&self) -> String {
        let base = self
            .app
            .session()
            .file_path()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled");
        let dirty_marker = if self.has_unsaved_changes() { " *" } else { "" };
        format!("{base}{dirty_marker} — CurveBook")
    }

    /// Whether menu bars are drawn inside the window chrome rather than in a global native bar.
    #[must_use]
    pub const fn in_window_menus(&self) -> bool {
        self.in_window_menus
    }

    /// Current menu chrome configuration (`InWindowMenuBar` vs `NativeMenuBar`) and localized sections.
    #[must_use]
    pub fn chrome_state(&self) -> DesktopMenuChromeState {
        let mode = if self.in_window_menus { MenuChromeMode::InWindowMenuBar } else { MenuChromeMode::NativeMenuBar };
        DesktopMenuChromeState {
            mode,
            in_window_menus: self.in_window_menus,
            menu_bar_visible: mode.is_in_window(),
            menu_bar_height_pt: if mode.is_in_window() { IN_WINDOW_MENU_BAR_HEIGHT_PT } else { 0.0 },
            active_menu_key: self.active_menu_key.clone(),
            locale: self.app.locale.clone(),
            sections: build_menu_sections(&self.app),
            dispatched_actions: self.chrome_dispatched_actions.iter().cloned().collect(),
        }
    }

    /// Execute an engine command against this window, persisting to the crash-recovery WAL journal
    /// atomically via [`UiApp::execute_command_with_journal`] so failed journal writes roll back
    /// the document, undo/redo history, `mutation_seq`, recent files, and `dirty_commands` (`R17.11`).
    ///
    /// # Errors
    /// Returns an error if lease renewal, command execution, or WAL journaling fails.
    pub fn execute_and_journal(&mut self, command_id: &str, params: Value) -> Result<CommandOutcome, DesktopHostError> {
        Ok(self.execute_and_journal_engine(command_id, params)?)
    }

    fn execute_journaled_with(
        &mut self,
        command_id: &str,
        exec: impl FnOnce(&mut UiApp, Option<&mut CrashRecoveryJournal<BoxedJournalBackend>>) -> Result<CommandOutcome, curvebook_engine::EngineError>,
    ) -> Result<CommandOutcome, curvebook_engine::EngineError> {
        if command_may_journal(command_id) && command_id != "project.save" {
            self.ensure_journal_seeded()
                .map_err(|err| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, err.to_string()))?;
            if let Some(journal) = &mut self.recovery_journal {
                maybe_renew_journal_lease_checked(journal)
                    .map_err(|err| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, err.to_string()))?;
            }
        }
        let outcome = exec(&mut self.app, self.recovery_journal.as_mut())?;
        if outcome.mutated {
            self.last_checkpoint_mutation_seq =
                if Session::command_requires_wal_checkpoint(command_id) { Some(self.app.mutation_seq()) } else { None };
        }
        self.finish_desktop_command_bookkeeping(command_id, outcome)
            .map_err(|err| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, err.to_string()))
    }

    pub(crate) fn execute_and_journal_engine(&mut self, command_id: &str, params: Value) -> Result<CommandOutcome, curvebook_engine::EngineError> {
        self.execute_journaled_with(command_id, |app, journal| app.execute_command_with_journal(journal, command_id, params))
    }

    /// Commit a completed background worker [`Session`] and [`CommandOutcome`] through the same
    /// WAL lease-renewal, journal-recording, and desktop bookkeeping path as synchronous commands.
    pub(crate) fn commit_background_command_outcome(
        &mut self,
        commit: curvebook_ui_egui::BackgroundCommandCommit<'_>,
    ) -> Result<CommandOutcome, curvebook_engine::EngineError> {
        let command_id = commit.command_id;
        self.execute_journaled_with(command_id, |app, journal| app.commit_background_command_outcome(journal, commit))
    }

    /// Execute a typed [`curvebook_engine::EngineCommand`] through
    /// [`UiApp::execute_typed_with_journal`] so failed journal writes roll back the document,
    /// undo/redo history, `mutation_seq`, recent files, and `dirty_commands` (`R17.11`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if lease renewal, command serialization, execution, or WAL journaling fails.
    pub fn execute_typed_and_journal(&mut self, cmd: curvebook_engine::EngineCommand) -> Result<CommandOutcome, DesktopHostError> {
        Ok(self.execute_typed_and_journal_engine(cmd)?)
    }

    pub(crate) fn execute_typed_and_journal_engine(
        &mut self,
        cmd: curvebook_engine::EngineCommand,
    ) -> Result<CommandOutcome, curvebook_engine::EngineError> {
        let command_id = cmd.command_id();
        self.execute_journaled_with(command_id, |app, journal| app.execute_typed_with_journal(journal, cmd))
    }

    fn record_pending_cleanup_warning_if_needed(&mut self) {
        if let Some(journal) = self.recovery_journal.as_ref() {
            record_pending_cleanup_warning(journal, &mut self.recovery_warnings);
        }
    }

    fn finish_desktop_command_bookkeeping(&mut self, command_id: &str, mut outcome: CommandOutcome) -> Result<CommandOutcome, DesktopHostError> {
        if outcome.mutated {
            if self.app.session().is_dirty() {
                self.push_dirty_command(command_id.to_owned());
            } else {
                self.dirty_commands.clear();
                self.recovered_unsaved_checkpoint = false;
            }
        } else if command_id == "project.save"
            && let Some(saved_path) = outcome.payload.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
        {
            if self.app.session().file_path().is_none() {
                self.app.session_mut().set_file_path(Some(saved_path.clone()), true);
            }
            self.refresh_cached_file_identity();
            if !self.app.session().is_dirty() {
                self.dirty_commands.clear();
                self.recovered_unsaved_checkpoint = false;
                if !self.is_journal_checkpoint_current() {
                    let effective_path = self.app.session().file_path().map(Path::to_path_buf).unwrap_or(saved_path);
                    if let Err(err) = self.checkpoint_recovery_journal_from_saved_file(&effective_path) {
                        outcome.warnings.push(self.record_post_save_recovery_warning(&effective_path, &err));
                    }
                }
            }
        }
        self.record_pending_cleanup_warning_if_needed();
        self.sync_journal_document_path();
        self.app.sync_views();
        Ok(outcome)
    }

    /// Record a non-fatal warning when post-save recovery checkpointing fails after the project
    /// file itself has already been saved to disk (`CB-1970`, pitfall #26).
    pub(super) fn record_post_save_recovery_warning(&mut self, saved_path: &Path, err: &DesktopHostError) -> String {
        let message = format!("Saved `{}` successfully, but updating crash-recovery state failed: {err}", saved_path.display());
        eprintln!("curvebook post-save recovery warning: {message}");
        self.recovery_warnings.push(JournalRecoveryWarning {
            line: 0,
            kind: String::from("post_save_recovery_checkpoint_failed"),
            message: message.clone(),
        });
        self.app.canvas_dialogs.publish_notice(
            curvebook_ui_egui::NoticeSeverity::Warning,
            message.clone(),
            Some(String::from("Your project file was saved. Check disk space or permissions for the recovery folder.")),
            Some(curvebook_ui_egui::NoticeKey::RecoveryJournal),
        );
        message
    }

    /// Run a transport-supplied control server closure against this window's [`UiApp`] while
    /// recording every mutating engine/UI step into this window's crash-recovery journal before
    /// responding.
    pub fn with_control_journal_hook<T>(
        &mut self,
        runner: impl FnOnce(&mut UiApp, &mut dyn FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>) -> T,
    ) -> T {
        let app = &mut self.app;
        let recovery_journal = &mut self.recovery_journal;
        let dirty_commands = &mut self.dirty_commands;
        let recovery_warnings = &mut self.recovery_warnings;
        let last_checkpoint_mutation_seq = &mut self.last_checkpoint_mutation_seq;
        let deferred_journal_seed = &mut self.deferred_journal_seed;
        let mut on_post_request = |app_ref: &UiApp, hook_ctx: &ControlPostRequestContext<'_>| {
            apply_control_journal_steps(
                app_ref,
                recovery_journal,
                dirty_commands,
                recovery_warnings,
                last_checkpoint_mutation_seq,
                deferred_journal_seed,
                hook_ctx,
            )
            .map_err(String::from)
        };
        runner(app, &mut on_post_request)
    }

    /// Serve authenticated stream control requests (`BufRead`/`Write`) while recording every
    /// mutating engine/UI step into this window's crash-recovery journal before responding.
    ///
    /// # Errors
    /// Propagates underlying stream I/O errors or oversized control-line rejections.
    pub fn serve_control_stream_with_quit<R: BufRead, W: Write>(
        &mut self,
        reader: &mut R,
        writer: &mut W,
        auth: &ControlAuth,
    ) -> std::io::Result<bool> {
        self.with_control_journal_hook(|app, on_post_request| serve_control_stream_with_quit_and_hook(app, reader, writer, auth, on_post_request))
    }

    /// Dispatch one raw JSON-lines control frame against this window while invoking both WAL
    /// journaling and `on_post_request`, preserving `conn_authenticated` session state cleanly.
    ///
    /// # Errors
    /// Returns an error if serializing auth framing fails, running the control handler hits an
    /// unrecoverable stream I/O failure, or extracting the response line fails.
    pub fn dispatch_live_control_frame_with_hook<F>(
        &mut self,
        raw_bytes: &[u8],
        auth: &ControlAuth,
        conn_authenticated: bool,
        mut on_post_request: F,
    ) -> Result<LiveControlFrameOutput, DesktopHostError>
    where
        F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
    {
        dispatch_live_control_frame_with_hook(self, raw_bytes, auth, conn_authenticated, &mut on_post_request)
    }

    /// Persist a full `.curvebook` recovery snapshot and truncate replayed WAL entries.
    ///
    /// Returns `Ok(true)` if a recovery journal was attached and checkpointed, or `Ok(false)` when
    /// no recovery journal is attached (`CB-1256`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if writing or publishing the snapshot fails before recovery recognizes it.
    pub fn checkpoint_recovery_journal(&mut self) -> Result<bool, DesktopHostError> {
        let file_path = self.app.session().file_path().map(Path::to_path_buf);
        let session = self.app.session();
        if let Some(journal) = &mut self.recovery_journal {
            maybe_renew_journal_lease_checked(journal)?;
            checkpoint_session_into_journal(session, journal, &mut self.recovery_warnings, "checkpoint recovery journal")?;
            sync_journal_document_path(journal, file_path.as_deref());
            self.last_checkpoint_mutation_seq = Some(self.app.mutation_seq());
            self.deferred_journal_seed = false;
            return Ok(true);
        }
        Ok(false)
    }

    /// Checkpoint the recovery journal after a clean `project.save`, reusing the just-written
    /// `.curvebook` archive bytes only when size-bounded and verified against `FileFingerprint`
    /// (`CB-1210`).
    pub(super) fn checkpoint_recovery_journal_from_saved_file(&mut self, saved_path: &Path) -> Result<(), DesktopHostError> {
        if self.recovery_journal.is_none() {
            return Ok(());
        }
        if let Some(raw_bytes) = read_verified_clean_native_archive_bytes(self.app.session(), saved_path) {
            let file_path = self.app.session().file_path().map(Path::to_path_buf);
            if let Some(journal) = &mut self.recovery_journal {
                maybe_renew_journal_lease_checked(journal)?;
                checkpoint_bytes_into_journal(&raw_bytes, journal, &mut self.recovery_warnings, "checkpoint saved archive")?;
                sync_journal_document_path(journal, file_path.as_deref());
                self.last_checkpoint_mutation_seq = Some(self.app.mutation_seq());
                self.deferred_journal_seed = false;
                self.allow_archive_byte_reuse = true;
            }
            return Ok(());
        }
        let _ = self.checkpoint_recovery_journal()?;
        Ok(())
    }

    pub(super) fn with_rollback_checkpoint<T, E>(
        &mut self,
        run: impl FnOnce(&mut UiApp) -> Result<(T, Option<String>), E>,
        map_journal_err: impl FnOnce(DesktopHostError) -> E,
    ) -> Result<T, E> {
        let app_snap = self.recovery_journal.is_some().then(|| self.app.snapshot_for_rollback());
        let prev_undo = self.app.session().undo_depth();
        let prev_redo = self.app.session().redo_depth();
        let prev_dirty = self.app.session().is_dirty();
        let prev_mutation_seq = self.app.mutation_seq();
        let (out, command_hint) = run(&mut self.app)?;
        if let Err(err) = self.record_ui_mutation_checkpoint(command_hint.as_deref(), prev_undo, prev_redo, prev_dirty, prev_mutation_seq) {
            if let Some(snap) = app_snap {
                self.app.restore_rollback_snapshot(snap);
            }
            return Err(map_journal_err(err));
        }
        Ok(out)
    }

    pub(crate) fn commit_ui_intent_batch(&mut self, intents: &mut PendingUiIntents) -> Result<UiIntentBatchResult, DesktopHostError> {
        if !intents.intents().iter().any(intent_may_mutate_session_for_host) {
            return Ok(intents.commit_all_if_settled(&mut self.app, false));
        }
        if self.recovery_journal.is_some() && intents.is_single_replayable_engine_batch() {
            self.ensure_journal_seeded()?;
            if let Some(journal) = &mut self.recovery_journal {
                maybe_renew_journal_lease_periodically(journal);
                if journal.has_pending_journal_cleanup() {
                    let _ = journal.retry_pending_cleanup();
                }
            }
            let committed = intents
                .commit_single_replayable_with_journal(&mut self.app, &mut self.recovery_journal)
                .map_err(DesktopHostError::RecoveryJournal)?;
            if let Some(command_id) = committed.mutated_command_id {
                self.last_checkpoint_mutation_seq = None;
                if self.app.session().is_dirty() {
                    self.push_dirty_command(command_id);
                } else {
                    self.dirty_commands.clear();
                    self.recovered_unsaved_checkpoint = false;
                }
            }
            self.record_pending_cleanup_warning_if_needed();
            self.sync_journal_document_path();
            return Ok(committed.batch);
        }
        let fallback_command_hint = intents.intents().iter().find_map(|intent| match intent {
            UiIntent::Exec(cmd) => Some(cmd.command_id().to_owned()),
            UiIntent::EngineCommand { command_id, .. } | UiIntent::UiCommand { command_id, .. } => Some(command_id.clone()),
            _ => None,
        });
        let batch = self.with_rollback_checkpoint(
            |app| {
                let batch = intents.commit_all_if_settled(app, false);
                let command_hint = batch.first_succeeded_command_id().map(str::to_owned).or(fallback_command_hint);
                Ok((batch, command_hint))
            },
            |err| err,
        )?;
        self.sync_journal_document_path();
        Ok(batch)
    }

    pub(crate) fn run_direct_live_mutation<T>(
        &mut self,
        method: &str,
        f: impl FnOnce(&mut UiApp) -> Result<T, curvebook_engine::EngineError>,
    ) -> Result<T, curvebook_engine::EngineError> {
        self.with_rollback_checkpoint(
            |app| {
                let out = f(app)?;
                app.sync_views();
                Ok((out, Some(method.to_owned())))
            },
            |err| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, err.to_string()),
        )
    }

    /// Run a pure-UI shell action directly against [`UiApp`] without capturing a full
    /// session rollback snapshot (`CB-344`). Callers must ensure `f` never mutates `Session`.
    pub(crate) fn run_direct_live_ui_action<T>(
        &mut self,
        f: impl FnOnce(&mut UiApp) -> Result<T, curvebook_engine::EngineError>,
    ) -> Result<T, curvebook_engine::EngineError> {
        let out = f(&mut self.app)?;
        self.app.sync_views();
        Ok(out)
    }

    pub(crate) fn record_ui_mutation_checkpoint(
        &mut self,
        command_id: Option<&str>,
        prev_undo: usize,
        prev_redo: usize,
        prev_dirty: bool,
        prev_mutation_seq: u64,
    ) -> Result<(), DesktopHostError> {
        if let Some(journal) = &mut self.recovery_journal {
            maybe_renew_journal_lease_periodically(journal);
            if journal.has_pending_journal_cleanup() {
                let _ = journal.retry_pending_cleanup();
            }
        }
        let now_dirty = self.app.session().is_dirty();
        let mutated = self.app.mutation_seq() != prev_mutation_seq;
        let stack_changed = self.app.session().undo_depth() != prev_undo || self.app.session().redo_depth() != prev_redo;
        let became_dirty = !prev_dirty && now_dirty;
        if mutated || stack_changed || became_dirty {
            let _ = self.checkpoint_recovery_journal()?;
            if now_dirty {
                let label = command_id.unwrap_or("ui.edit").to_owned();
                self.push_dirty_command(label);
            } else {
                self.dirty_commands.clear();
                self.recovered_unsaved_checkpoint = false;
            }
        } else if !now_dirty && (prev_dirty || !self.dirty_commands.is_empty()) {
            if (prev_dirty || command_id == Some("project.save")) && !self.is_journal_checkpoint_current() {
                let _ = self.checkpoint_recovery_journal()?;
            }
            self.dirty_commands.clear();
            self.recovered_unsaved_checkpoint = false;
        }
        Ok(())
    }

    /// Render a single RGBA frame matching `self.viewport` (`physical_width = logical * scale_factor`).
    ///
    /// # Errors
    /// Returns an error if the software `egui` rasterizer fails.
    pub fn render_frame(&mut self) -> Result<DesktopFrameOutput, DesktopHostError> {
        if let Some(journal) = &mut self.recovery_journal {
            maybe_renew_journal_lease_periodically(journal);
            if journal.has_pending_journal_cleanup() {
                let _ = journal.retry_pending_cleanup();
            }
        }
        let started = Instant::now();
        let target = self.viewport.to_render_target_spec(BASE_LOGICAL_DPI);
        let raster = self
            .app
            .render_egui_shell_rgba(target, curvebook_ui_egui::ScreenshotRegionTarget::FullWindow)
            .map_err(|err| DesktopHostError::InvalidInput(format!("egui rasterize failed: {err}")))?;
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        #[allow(clippy::cast_possible_truncation)]
        let scale_factor = self.viewport.clamped_scale_factor() as f32;

        let output = DesktopFrameOutput {
            window_id: self.id,
            width_px: raster.width_px,
            height_px: raster.height_px,
            scale_factor,
            rgba_bytes: Arc::from(raster.rgba),
            frame_ms: elapsed_ms,
            window_title: self.window_title(),
        };
        self.last_frame = Some(output.clone());
        Ok(output)
    }

    /// Finish the recovery journal on process-level shutdown paths that do not ask the user
    /// (such as `finish_exit` and `--headless-once` WAL healing).
    ///
    /// Unsaved work is kept as a snapshot plus a record that marks it unsaved for the next launch.
    /// A window with nothing unsaved leaves no snapshot, so whatever is found later is unsaved work.
    pub(super) fn close_journal_cleanly(&mut self) -> Result<(), DesktopHostError> {
        if !self.has_unsaved_changes() || self.app.document().total_sheet_count() == 0 {
            return self.discard_journal_on_window_close();
        }
        if let Some(journal) = self.recovery_journal.take() {
            let owner_id = journal.lease().owner_id.clone();
            if let Some(dir) = self.recovery_dir.as_deref() {
                super::kept_recovery::write_kept_recovery_metadata_best_effort(dir, &owner_id, self.app.session());
            }
            let _backend = self
                .app
                .session_mut()
                .close_journal_cleanly(journal)
                .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to close recovery journal cleanly: {err}")))?;
        }
        self.last_checkpoint_mutation_seq = None;
        self.deferred_journal_seed = false;
        self.recovered_unsaved_checkpoint = false;
        Ok(())
    }

    /// Discard recovery WAL and snapshot on an intentional user window close (both clean window
    /// closes and forced "Don't Save" discards) or a shutdown with nothing unsaved, so discarded edits or closed windows never
    /// resurrect into a later empty window (`CB-1964`). Unclean exits (crashes) bypass this method
    /// and keep the snapshot + WAL intact for recovery.
    pub(super) fn discard_journal_on_window_close(&mut self) -> Result<(), DesktopHostError> {
        if let Some(journal) = self.recovery_journal.take() {
            let owner_id = journal.lease().owner_id.clone();
            let mut backend = journal.abandon();
            match backend
                .read_lease()
                .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to verify recovery lease before close: {err}")))?
            {
                Some(current) if current.owner_id == owner_id => {}
                Some(other) => {
                    return Err(DesktopHostError::RecoveryJournal(format!(
                        "cannot close journal cleanly: recovery lock is now owned by `{}` (expected `{owner_id}`)",
                        other.owner_id
                    )));
                }
                None => {
                    return Err(DesktopHostError::RecoveryJournal(format!(
                        "cannot close journal cleanly: recovery lock for `{owner_id}` was already removed"
                    )));
                }
            }
            backend.clear_journal().map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to clear recovery journal cleanly: {err}")))?;
            backend
                .clear_snapshot_covered_seq()
                .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to clear recovery snapshot metadata cleanly: {err}")))?;
            if let Some(dir) = self.recovery_dir.as_deref() {
                let snap_path = dir.join(curvebook_format::SNAPSHOT_FILE_NAME);
                if let Ok(meta) = std::fs::symlink_metadata(&snap_path)
                    && !meta.file_type().is_symlink()
                    && meta.is_file()
                {
                    let _ = std::fs::remove_file(&snap_path);
                }
                super::kept_recovery::remove_kept_recovery_metadata_best_effort(dir);
            }
            backend
                .release_lease(&owner_id)
                .map_err(|err| DesktopHostError::RecoveryJournal(format!("failed to release recovery lease cleanly: {err}")))?;
            if let Some(dir) = self.recovery_dir.as_deref() {
                cleanup_isolated_instance_dir_best_effort(dir);
            }
        }
        self.last_checkpoint_mutation_seq = None;
        self.deferred_journal_seed = false;
        self.recovered_unsaved_checkpoint = false;
        Ok(())
    }
}

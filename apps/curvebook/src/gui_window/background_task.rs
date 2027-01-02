#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Background desktop worker thread, cooperative `AtomicBool` cancellation, and Flexoki
//! `Ribbon Trace` busy-card orchestration for long-running interactive commands (`I8.2`, `V9.4`).
//!
//! Only commands that are safe to execute on a cloned [`Session`] are offloaded here. Per
//! `docs/pitfalls.md` #26, commands with `Effects::WRITES_FILESYSTEM` or `Effects::LAUNCHES_PROCESS`
//! are never admitted to rollback-only cancellation; rollback-safe compute/analysis/recalc/import
//! commands expose the **Cancel** button wired into `Session::execute_with_caller(..., &cancelled)`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::cmd::{Caller, Effects, registry};
use curvebook_engine::{CommandOutcome, EngineError, Session};
use curvebook_ui_egui::egui_shell::ui_kit::{self, BusyCardSpec};
use curvebook_ui_egui::egui_shell::{PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, notice_key_for_command};
use eframe::egui;

use super::CurveBookNativeApp;
use crate::desktop_host::DesktopWindowId;

/// Delay before showing the busy card so fast `< 200 ms` operations never flash UI chrome.
pub const BUSY_CARD_DELAY_MS: u64 = 200;

/// Classification for whether a UI command should be offloaded to the desktop background worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackgroundOffloadPolicy {
    /// Run synchronously on the UI thread (fast edits, navigation, file pickers, etc.).
    Synchronous,
    /// Offload to the background worker with cooperative `AtomicBool` cancellation and rollback.
    CancellableCompute,
}

/// Decide whether `command_id` with `params` is eligible for background offload on a cloned [`Session`].
///
/// Enforces `docs/pitfalls.md` #26: commands with `WRITES_FILESYSTEM` or `LAUNCHES_PROCESS`
/// effects are never admitted to rollback-only async execution.
#[must_use]
pub(crate) fn background_offload_policy_for(command_id: &str, params: &serde_json::Value) -> BackgroundOffloadPolicy {
    let has_external_donor = params.get("donor_path").and_then(serde_json::Value::as_str).is_some_and(|p| !p.trim().is_empty());
    let is_heavy_family = matches!(
        command_id,
        "analysis.run"
            | "project.recalculate"
            | "sheet.clonePipeline"
            | "sheet.duplicateFamily"
            | "table.randomizeGroups"
            | "table.randomSampleRows"
            | "table.importCsv"
            | "table.importXlsx"
            | "table.importTidyLong"
            | "table.importPlateMap"
            | "table.importPrism"
            | "table.importPzfx"
    ) || (matches!(command_id, "sheet.applyPipeline" | "graph.applyStyleFrom") && has_external_donor)
        || command_id.starts_with("stats.")
        || command_id.starts_with("fit.")
        || command_id.starts_with("transform.")
        || command_id.starts_with("table.simulate");

    if !is_heavy_family {
        return BackgroundOffloadPolicy::Synchronous;
    }

    let forbidden = Effects::WRITES_FILESYSTEM.with(Effects::LAUNCHES_PROCESS);
    let allowed = registry().get(command_id).is_some_and(|spec| !spec.effects.intersects(forbidden));
    if allowed { BackgroundOffloadPolicy::CancellableCompute } else { BackgroundOffloadPolicy::Synchronous }
}

/// Decide whether `command_id` (with empty params) is eligible for background offload on a cloned [`Session`].
#[cfg(test)]
#[must_use]
pub(crate) fn background_offload_policy(command_id: &str) -> BackgroundOffloadPolicy {
    background_offload_policy_for(command_id, &serde_json::Value::Null)
}

/// Plain-English busy-card title for a background command (never exposes raw command IDs).
#[must_use]
pub(crate) fn busy_title_for_command(command_id: &str, params: &serde_json::Value) -> &'static str {
    if command_id.starts_with("fit.") {
        return "Fitting curves…";
    }
    if command_id == "analysis.run" {
        let kind = params.get("kind").and_then(serde_json::Value::as_str).unwrap_or_default();
        if kind.contains("nonlinear") || kind.contains("linear_regression") || kind.contains("fit") || kind.contains("curve") {
            return "Fitting curves…";
        }
        return "Running analysis…";
    }
    if command_id.starts_with("stats.") {
        return "Running analysis…";
    }
    if command_id.starts_with("transform.") {
        return "Applying transform…";
    }
    if command_id == "project.recalculate" {
        return "Recalculating workbook…";
    }
    if command_id.starts_with("table.simulate") || matches!(command_id, "table.randomizeGroups" | "table.randomSampleRows") {
        return "Simulating data…";
    }
    if command_id.starts_with("table.import") {
        return "Importing data…";
    }
    if matches!(command_id, "sheet.clonePipeline" | "sheet.duplicateFamily") {
        return "Cloning pipeline…";
    }
    if command_id == "sheet.applyPipeline" {
        return "Applying pipeline…";
    }
    if command_id == "graph.applyStyleFrom" {
        return "Applying graph style…";
    }
    "Working…"
}

enum BackgroundTaskResult {
    Completed { updated_session: Box<Session>, outcome: CommandOutcome },
    Cancelled,
    Failed(EngineError),
}

pub(crate) struct ActiveBackgroundTask {
    pub(crate) window_id: DesktopWindowId,
    pub(crate) spawn_mutation_seq: u64,
    pub(crate) spawn_session_id: u64,
    pub(crate) command_id: String,
    pub(crate) params: serde_json::Value,
    pub(crate) title: String,
    pub(crate) detail: Option<String>,
    pub(crate) started_at: Instant,
    pub(crate) prev_active_id: Option<SheetId>,
    pub(crate) cancel_flag: Arc<AtomicBool>,
    pub(crate) cancelling: bool,
    pub(crate) can_cancel: bool,
    rx: Receiver<BackgroundTaskResult>,
    join_handle: Option<std::thread::JoinHandle<()>>,
    pub(crate) post_intents: PendingUiIntents,
}

impl ActiveBackgroundTask {
    pub(crate) fn request_cancel(&mut self) {
        if self.can_cancel && !self.cancelling {
            self.cancelling = true;
            self.cancel_flag.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn elapsed_secs(&self) -> f64 {
        self.started_at.elapsed().as_secs_f64()
    }
}

impl Drop for ActiveBackgroundTask {
    fn drop(&mut self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
        let _ = self.join_handle.take();
    }
}

pub(super) enum DonorLoadResult {
    ApplyPipeline(Result<Vec<curvebook_ui_egui::dialogs_canvas::ApplyPipelineDonorCandidate>, String>),
    ApplyStyle(Result<Vec<(SheetId, String, curvebook_doc::GraphSpec)>, String>),
    ClonePipeline(Result<Vec<curvebook_ui_egui::egui_shell::welcome_hub::CloneExternalDonorInfo>, String>),
}

pub(crate) struct PendingDonorLoad {
    pub(super) window_id: DesktopWindowId,
    pub(super) target: curvebook_ui_egui::egui_shell::DonorPickerTarget,
    pub(super) path: String,
    pub(super) cancel_flag: Arc<AtomicBool>,
    pub(super) rx: Receiver<DonorLoadResult>,
    pub(super) join_handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for PendingDonorLoad {
    fn drop(&mut self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
        let _ = self.join_handle.take();
    }
}

/// Snapshot of open inline grid editors captured before a frame rendered while a background
/// analysis is active so a blocked commit restores the editor instead of dropping the user's draft (`CB-1881`).
#[derive(Debug, Clone)]
pub(crate) struct BackgroundInlineEditSnapshot {
    pub(crate) primary: Option<curvebook_ui_egui::egui_shell::data_grid::GridInlineEditBuffer>,
    pub(crate) secondary: Option<curvebook_ui_egui::egui_shell::data_grid::GridInlineEditBuffer>,
    pub(crate) app_inline: Option<curvebook_ui_egui::interaction::InlineEditorState>,
}

pub(crate) fn capture_inline_edit_snapshot(app: &curvebook_ui_egui::UiApp) -> Option<BackgroundInlineEditSnapshot> {
    let primary = app.egui_views.column_grid.inline_edit.clone();
    let secondary = app.egui_views.center_stage.secondary_column_grid.inline_edit.clone();
    let app_inline = app.inline_editor.active.then(|| app.inline_editor.clone());
    (primary.is_some() || secondary.is_some() || app_inline.is_some()).then_some(BackgroundInlineEditSnapshot { primary, secondary, app_inline })
}

/// Background worker state owned by [`CurveBookNativeApp`].
pub(crate) struct NativeBackgroundTaskState {
    pub(crate) enabled: bool,
    pub(crate) delay_ms: u64,
    pub(crate) active: Option<ActiveBackgroundTask>,
    pub(crate) pending_donor_load: Option<PendingDonorLoad>,
}

impl Default for NativeBackgroundTaskState {
    fn default() -> Self {
        Self { enabled: false, delay_ms: BUSY_CARD_DELAY_MS, active: None, pending_donor_load: None }
    }
}

/// Extract a single offloadable command from `intents` when all other entries are trailing
/// non-mutating UI cleanup intents (such as `UiIntent::CloseAllModals`).
pub(crate) fn extract_offloadable_intent(
    intents: &PendingUiIntents,
    active_sheet_id: Option<&SheetId>,
) -> Option<(String, serde_json::Value, PendingUiIntents)> {
    let slice = intents.intents();
    if slice.is_empty() {
        return None;
    }
    let mut found: Option<(usize, String, serde_json::Value)> = None;
    for (idx, intent) in slice.iter().enumerate() {
        match intent {
            UiIntent::Exec(cmd) => {
                let mut cloned = (**cmd).clone();
                curvebook_ui_egui::egui_shell::intents::fill_default_sheet_id_for_exec(&mut cloned, active_sheet_id);
                let cmd_id = cloned.command_id().to_owned();
                let params = cloned.to_wire_json().ok()?;
                if background_offload_policy_for(&cmd_id, &params) != BackgroundOffloadPolicy::CancellableCompute {
                    return None;
                }
                if found.is_some() {
                    return None;
                }
                found = Some((idx, cmd_id, params));
            }
            UiIntent::EngineCommand { command_id, params } => {
                let mut resolved_params = params.clone();
                curvebook_ui_egui::egui_shell::intents::fill_default_sheet_id_for_wire(command_id, &mut resolved_params, active_sheet_id);
                if background_offload_policy_for(command_id, &resolved_params) != BackgroundOffloadPolicy::CancellableCompute {
                    return None;
                }
                if found.is_some() {
                    return None;
                }
                found = Some((idx, command_id.clone(), resolved_params));
            }
            UiIntent::CloseAllModals => {}
            _ => return None,
        }
    }
    let (target_idx, cmd_id, params) = found?;
    let mut post_intents = PendingUiIntents::default();
    for (idx, intent) in slice.iter().enumerate() {
        if idx != target_idx {
            post_intents.push(intent.clone());
        }
    }
    Some((cmd_id, params, post_intents))
}

impl CurveBookNativeApp {
    /// Enable or disable asynchronous background worker offload for heavy desktop commands.
    #[must_use]
    pub fn with_async_background_tasks(mut self, enabled: bool) -> Self {
        self.background.enabled = enabled;
        self
    }

    /// Override the busy-card visibility delay (primarily for tests).
    #[must_use]
    pub fn with_busy_card_delay_ms(mut self, delay_ms: u64) -> Self {
        self.background.delay_ms = delay_ms;
        self
    }

    /// Returns `true` when a background desktop task is currently running.
    #[must_use]
    pub fn has_active_background_task(&self) -> bool {
        self.background.active.is_some()
    }

    /// Returns `true` when a background desktop task is currently running for `window_id`.
    #[must_use]
    pub(crate) fn has_active_background_task_on(&self, window_id: DesktopWindowId) -> bool {
        self.background.active.as_ref().is_some_and(|task| task.window_id == window_id)
    }

    pub(super) fn notify_background_task_busy(&mut self, window_id: DesktopWindowId) {
        self.notify_background_task_busy_with_edit(window_id, false);
    }

    pub(super) fn notify_background_task_busy_with_edit(&mut self, window_id: DesktopWindowId, kept_inline_edit: bool) {
        let (msg, remediation) = if kept_inline_edit {
            (
                "A background operation is still running — your cell entry was kept open and not yet applied.",
                "Wait for it to finish or cancel it, then press Enter to commit.",
            )
        } else {
            (
                "A background operation is still running — your change was not applied.",
                "Cancel it or wait for it to finish before modifying or saving this project.",
            )
        };
        self.set_window_notice(
            window_id,
            NoticeSeverity::Warning,
            msg,
            Some(String::from(remediation)),
            Some(NoticeKey::Operation(String::from("background.busy"))),
        );
    }

    pub(super) fn restore_blocked_inline_edit_if_needed(&mut self, window_id: DesktopWindowId, remaining_intents: &mut PendingUiIntents) -> bool {
        let Some(snap) = self.frame.bg_inline_edit_snapshot.take() else {
            return false;
        };
        let Ok(win) = self.runtime.window_mut(window_id) else {
            return false;
        };
        let views = &mut win.app_mut().egui_views;
        let mut restored = views.column_grid.restore_blocked_edit(snap.primary);
        restored |= views.center_stage.secondary_column_grid.restore_blocked_edit(snap.secondary);
        if let Some(app_edit) = snap.app_inline
            && !win.app().inline_editor.active
        {
            win.app_mut().inline_editor = app_edit;
            restored = true;
        }
        if restored {
            let mut filtered = PendingUiIntents::default();
            for intent in remaining_intents.intents().iter().cloned() {
                if !matches!(intent, UiIntent::SelectGridCell { .. } | UiIntent::SelectXCell { .. }) {
                    filtered.push(intent);
                }
            }
            *remaining_intents = filtered;
        }
        restored
    }

    /// Request cooperative cancellation of the currently running background task, if any.
    pub fn cancel_active_background_task(&mut self) -> bool {
        if let Some(task) = self.background.active.as_mut() {
            task.request_cancel();
            true
        } else {
            false
        }
    }

    /// Cancel and drop any active background task or pending donor load owned by `window_id` so
    /// closing a window never blocks remaining windows from spawning background tasks.
    pub(crate) fn cancel_background_tasks_for_window(&mut self, window_id: DesktopWindowId) {
        if self.background.active.as_ref().is_some_and(|task| task.window_id == window_id) {
            self.background.active = None;
        }
        if self.background.pending_donor_load.as_ref().is_some_and(|job| job.window_id == window_id) {
            self.background.pending_donor_load = None;
        }
    }

    /// Cancel and drop any active background task or pending donor load whose owning window no
    /// longer exists in `self.runtime`.
    pub(crate) fn cancel_orphaned_background_tasks(&mut self) {
        if let Some(wid) = self.background.active.as_ref().map(|task| task.window_id)
            && self.runtime.window(wid).is_err()
        {
            self.background.active = None;
        }
        if let Some(wid) = self.background.pending_donor_load.as_ref().map(|job| job.window_id)
            && self.runtime.window(wid).is_err()
        {
            self.background.pending_donor_load = None;
        }
    }

    /// Cancel and drop both `ActiveBackgroundTask` and `PendingDonorLoad` (for example on exit).
    pub(crate) fn clear_background_tasks(&mut self) {
        self.background.active = None;
        self.background.pending_donor_load = None;
    }

    /// Spawn a background worker thread for `command_id` on a cloned [`Session`] from `window_id`.
    pub(super) fn spawn_background_command(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        command_id: String,
        params: serde_json::Value,
        post_intents: PendingUiIntents,
    ) -> bool {
        self.cancel_orphaned_background_tasks();
        if self.background.active.is_some() {
            return false;
        }
        let Ok(win) = self.runtime.window(window_id) else {
            return false;
        };
        let spawn_mutation_seq = win.app().mutation_seq();
        let spawn_session_id = win.app().session().session_id();
        let mut worker_session = win.app().session().clone_without_history();
        let prev_active_id = win.app().document().active_sheet_id.clone();
        let title = busy_title_for_command(&command_id, &params).to_owned();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel_flag);
        let worker_cmd = command_id.clone();
        let worker_params = params.clone();
        let repaint_ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();

        let spawned = std::thread::Builder::new().name(String::from("curvebook-worker")).spawn(move || {
            let outcome = worker_session.execute_with_caller(&worker_cmd, worker_params, Caller::Ui, &worker_cancel);
            let msg = match outcome {
                Ok(out) => {
                    if worker_cancel.load(Ordering::Relaxed) {
                        BackgroundTaskResult::Cancelled
                    } else {
                        BackgroundTaskResult::Completed { updated_session: Box::new(worker_session), outcome: out }
                    }
                }
                Err(err) if err.code == ErrorCode::Cancelled => BackgroundTaskResult::Cancelled,
                Err(err) => BackgroundTaskResult::Failed(err),
            };
            let _ = tx.send(msg);
            repaint_ctx.request_repaint();
        });

        match spawned {
            Ok(join_handle) => {
                self.background.active = Some(ActiveBackgroundTask {
                    window_id,
                    spawn_mutation_seq,
                    spawn_session_id,
                    command_id,
                    params,
                    title,
                    detail: None,
                    started_at: Instant::now(),
                    prev_active_id,
                    cancel_flag,
                    cancelling: false,
                    can_cancel: true,
                    rx,
                    join_handle: Some(join_handle),
                    post_intents,
                });
                ctx.request_repaint_after(Duration::from_millis(self.background.delay_ms.max(16)));
                true
            }
            Err(err) => {
                eprintln!("curvebook background worker spawn failed ({err}); falling back to synchronous execution");
                false
            }
        }
    }

    /// Spawn a background worker to load external donor project metadata off the UI thread (`CB-1524`).
    pub(super) fn spawn_background_donor_load(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        target: curvebook_ui_egui::egui_shell::DonorPickerTarget,
        raw_path: String,
    ) -> bool {
        use curvebook_ui_egui::egui_shell::DonorPickerTarget;
        use curvebook_ui_egui::egui_shell::welcome_hub::CloneExternalDonorInfo;

        let trimmed = raw_path.trim().to_owned();
        if trimmed.is_empty() {
            return false;
        }
        let Ok(win) = self.runtime.window(window_id) else {
            return false;
        };
        let path_policy = win.app().session().path_policy().clone();
        let repaint_ctx = ctx.clone();
        let worker_path = trimmed.clone();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel_flag);
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name(String::from("cb-donor-load")).spawn(move || {
            if worker_cancel.load(Ordering::Relaxed) {
                return;
            }
            let res = match path_policy.open_donor_document_via_policy(&worker_path) {
                Ok((donor_doc, _warnings)) => {
                    if worker_cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    match target {
                        DonorPickerTarget::ApplyPipeline => {
                            DonorLoadResult::ApplyPipeline(Ok(curvebook_ui_egui::dialogs_canvas::discover_pipeline_donor_candidates(&donor_doc)))
                        }
                        DonorPickerTarget::ApplyStyle => {
                            let graphs = donor_doc.graph_sheets.into_iter().map(|g| (g.id, g.title, g.spec)).collect();
                            DonorLoadResult::ApplyStyle(Ok(graphs))
                        }
                        DonorPickerTarget::ClonePipeline => {
                            let donors = donor_doc.data_sheets.iter().map(CloneExternalDonorInfo::from_data_sheet).collect();
                            DonorLoadResult::ClonePipeline(Ok(donors))
                        }
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    match target {
                        DonorPickerTarget::ApplyPipeline => DonorLoadResult::ApplyPipeline(Err(msg)),
                        DonorPickerTarget::ApplyStyle => DonorLoadResult::ApplyStyle(Err(msg)),
                        DonorPickerTarget::ClonePipeline => DonorLoadResult::ClonePipeline(Err(msg)),
                    }
                }
            };
            if worker_cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = tx.send(res);
            repaint_ctx.request_repaint();
        });
        match spawned {
            Ok(join_handle) => {
                self.background.pending_donor_load =
                    Some(PendingDonorLoad { window_id, target, path: trimmed, cancel_flag, rx, join_handle: Some(join_handle) });
                ctx.request_repaint_after(Duration::from_millis(16));
                true
            }
            Err(_) => false,
        }
    }

    fn poll_background_donor_load(&mut self, ctx: &egui::Context) {
        self.cancel_orphaned_background_tasks();
        let Some(poll_result) = self.background.pending_donor_load.as_ref().map(|job| job.rx.try_recv()) else {
            return;
        };
        match poll_result {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            Err(TryRecvError::Disconnected) => {
                if let Some(job) = self.background.pending_donor_load.take()
                    && let Ok(win) = self.runtime.window_mut(job.window_id)
                {
                    let msg = String::from("Failed to load external donor project.");
                    let path = job.path.clone();
                    match job.target {
                        curvebook_ui_egui::egui_shell::DonorPickerTarget::ApplyPipeline => {
                            win.app_mut().canvas_dialogs.apply_pipeline.set_external_error(path, msg);
                        }
                        curvebook_ui_egui::egui_shell::DonorPickerTarget::ApplyStyle => {
                            win.app_mut().canvas_dialogs.apply_style.set_external_error(path, msg);
                        }
                        curvebook_ui_egui::egui_shell::DonorPickerTarget::ClonePipeline => {
                            win.app_mut().egui_views.welcome_hub.set_external_clone_error(path, msg);
                        }
                    }
                    ctx.request_repaint();
                }
            }
            Ok(result) => {
                let Some(mut job) = self.background.pending_donor_load.take() else {
                    return;
                };
                if let Some(handle) = job.join_handle.take() {
                    let _ = handle.join();
                }
                if let Ok(win) = self.runtime.window_mut(job.window_id) {
                    let path = job.path.clone();
                    match result {
                        DonorLoadResult::ApplyPipeline(Ok(donors)) => {
                            win.app_mut().canvas_dialogs.apply_pipeline.set_external_donors(path, donors);
                        }
                        DonorLoadResult::ApplyPipeline(Err(msg)) => {
                            win.app_mut().canvas_dialogs.apply_pipeline.set_external_error(path, msg);
                        }
                        DonorLoadResult::ApplyStyle(Ok(graphs)) => {
                            win.app_mut().canvas_dialogs.apply_style.set_external_donors(path, graphs);
                        }
                        DonorLoadResult::ApplyStyle(Err(msg)) => {
                            win.app_mut().canvas_dialogs.apply_style.set_external_error(path, msg);
                        }
                        DonorLoadResult::ClonePipeline(Ok(donors)) => {
                            win.app_mut().egui_views.welcome_hub.set_external_clone_donors(path, donors);
                        }
                        DonorLoadResult::ClonePipeline(Err(msg)) => {
                            win.app_mut().egui_views.welcome_hub.set_external_clone_error(path, msg);
                        }
                    }
                    ctx.request_repaint();
                }
            }
        }
    }

    /// Poll the active background worker (non-blocking) and commit/rollback its outcome on the UI thread.
    pub(super) fn poll_background_task(&mut self, ctx: &egui::Context) {
        self.poll_background_donor_load(ctx);
        let Some(poll_result) = self.background.active.as_ref().map(|task| task.rx.try_recv()) else {
            return;
        };
        match poll_result {
            Err(TryRecvError::Empty) => {
                if let Some(task) = self.background.active.as_ref() {
                    let delay = Duration::from_millis(self.background.delay_ms);
                    if task.started_at.elapsed() >= delay {
                        ctx.request_repaint();
                    } else {
                        let remaining = delay.saturating_sub(task.started_at.elapsed()).max(Duration::from_millis(16));
                        ctx.request_repaint_after(remaining);
                    }
                }
            }
            Err(TryRecvError::Disconnected) => {
                if let Some(task) = self.background.active.take() {
                    self.clear_window_notice_if_key(task.window_id, &NoticeKey::Operation(String::from("background.busy")));
                    let key = notice_key_for_command(&task.command_id);
                    self.set_window_notice(
                        task.window_id,
                        NoticeSeverity::Error,
                        "Background operation ended unexpectedly before returning a result.",
                        Some(format!(
                            "Your document was left unchanged. Please try again, or {}",
                            curvebook_engine::INTERNAL_BUG_REPORT_REMEDIATION
                                .strip_prefix("Please ")
                                .unwrap_or(curvebook_engine::INTERNAL_BUG_REPORT_REMEDIATION)
                        )),
                        Some(key),
                    );
                    ctx.request_repaint();
                }
            }
            Ok(result) => {
                let Some(mut task) = self.background.active.take() else {
                    return;
                };
                if let Some(handle) = task.join_handle.take() {
                    let _ = handle.join();
                }
                self.clear_window_notice_if_key(task.window_id, &NoticeKey::Operation(String::from("background.busy")));
                match result {
                    BackgroundTaskResult::Completed { updated_session, outcome } => {
                        let cmd_id = task.command_id.clone();
                        if task.cancelling {
                            self.set_window_notice(
                                task.window_id,
                                NoticeSeverity::Info,
                                "Operation cancelled.",
                                None,
                                Some(notice_key_for_command(&cmd_id)),
                            );
                        } else {
                            let diverged = self.runtime.window(task.window_id).ok().is_some_and(|win| {
                                win.app().mutation_seq() != task.spawn_mutation_seq || win.app().session().session_id() != task.spawn_session_id
                            });
                            if diverged {
                                self.set_window_notice(
                                    task.window_id,
                                    NoticeSeverity::Warning,
                                    "Discarded stale background operation result because the document changed while it was running.",
                                    Some(String::from("Re-run the operation against the updated document if needed.")),
                                    Some(notice_key_for_command(&cmd_id)),
                                );
                            } else {
                                let commit_res = self.runtime.window_mut(task.window_id).ok().map(|win| {
                                    let res = win.commit_background_command_outcome(curvebook_ui_egui::BackgroundCommandCommit {
                                        updated_session: *updated_session,
                                        expected_mutation_seq: task.spawn_mutation_seq,
                                        expected_session_id: task.spawn_session_id,
                                        command_id: &cmd_id,
                                        params: &task.params,
                                        outcome,
                                        prev_active: task.prev_active_id.clone(),
                                    });
                                    if let Ok(ref committed_outcome) = res {
                                        if cmd_id.starts_with("table.import") {
                                            let source_label = task
                                                .params
                                                .get("path")
                                                .and_then(|v| v.as_str())
                                                .map(|p| std::path::Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p))
                                                .or_else(|| task.params.get("source_label").and_then(|v| v.as_str()))
                                                .or_else(|| task.params.get("title").and_then(|v| v.as_str()))
                                                .unwrap_or(&cmd_id);
                                            win.app_mut().record_import_warnings(&cmd_id, source_label, committed_outcome);
                                        }
                                        if !task.post_intents.is_empty() {
                                            let _ = task.post_intents.commit_all_if_settled(win.app_mut(), false);
                                        }
                                    }
                                    res
                                });
                                match commit_res {
                                    Some(Ok(_)) => {
                                        self.clear_window_notice_if_key(task.window_id, &NoticeKey::RecoveryJournal);
                                        self.clear_window_notice_if_key(task.window_id, &notice_key_for_command(&cmd_id));
                                    }
                                    Some(Err(err)) => {
                                        let msg = err.to_string();
                                        self.set_window_notice(
                                            task.window_id,
                                            NoticeSeverity::Error,
                                            msg,
                                            err.into_inner().remediation,
                                            Some(notice_key_for_command(&cmd_id)),
                                        );
                                    }
                                    None => {}
                                }
                            }
                        }
                    }
                    BackgroundTaskResult::Cancelled => {
                        self.set_window_notice(
                            task.window_id,
                            NoticeSeverity::Info,
                            "Operation cancelled.",
                            None,
                            Some(notice_key_for_command(&task.command_id)),
                        );
                    }
                    BackgroundTaskResult::Failed(err) => {
                        let msg = err.to_string();
                        self.set_window_notice(
                            task.window_id,
                            NoticeSeverity::Error,
                            msg,
                            err.into_inner().remediation,
                            Some(notice_key_for_command(&task.command_id)),
                        );
                    }
                }
                ctx.request_repaint();
            }
        }
    }

    /// Render the bottom-center Flexoki `Ribbon Trace` busy card when a background task has been
    /// running for at least `self.background.delay_ms`.
    pub(super) fn render_busy_card(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let Some((title, detail, elapsed_secs, can_cancel, cancelling, visible)) = self.background.active.as_ref().map(|task| {
            let elapsed = task.elapsed_secs();
            let visible = task.started_at.elapsed() >= Duration::from_millis(self.background.delay_ms);
            let title = if task.cancelling { String::from("Cancelling…") } else { task.title.clone() };
            (title, task.detail.clone(), elapsed, task.can_cancel, task.cancelling, visible)
        }) else {
            return;
        };
        if !visible {
            return;
        }
        let tokens = self.runtime.window(window_id).ok().map_or_else(Tokens::default, |w| Tokens::from_theme_spec(&w.app().theme, &w.app().locale));
        let has_toast = self.graphics.graphics_device_notice.is_some()
            || self.runtime.window(window_id).ok().and_then(|w| w.app().canvas_dialogs.active_notice()).is_some();
        let bottom_offset_pt = if has_toast { 64.0 } else { 0.0 };

        let resp = ui_kit::show_busy_card(
            ctx,
            &tokens,
            BusyCardSpec { title: &title, detail: detail.as_deref(), elapsed_secs, can_cancel, cancelling, cancel_label: "Cancel", bottom_offset_pt },
        );
        let esc_cancel = can_cancel
            && !cancelling
            && !self.window_has_blocking_modal(window_id)
            && !ctx.egui_wants_keyboard_input()
            && ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape);
        if (resp.cancel_clicked || esc_cancel)
            && let Some(task) = self.background.active.as_mut()
        {
            task.request_cancel();
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
pub(super) fn test_dummy_active_task(window_id: DesktopWindowId) -> (ActiveBackgroundTask, Box<dyn std::any::Any>) {
    let (tx, rx) = mpsc::channel::<BackgroundTaskResult>();
    (
        ActiveBackgroundTask {
            window_id,
            spawn_mutation_seq: 0,
            spawn_session_id: 0,
            command_id: String::from("stats.run"),
            params: serde_json::json!({}),
            title: String::from("Running analysis…"),
            detail: None,
            started_at: Instant::now(),
            prev_active_id: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            cancelling: false,
            can_cancel: true,
            rx,
            join_handle: None,
            post_intents: PendingUiIntents::default(),
        },
        Box::new(tx),
    )
}

#[cfg(test)]
#[path = "background_task_tests.rs"]
mod tests;

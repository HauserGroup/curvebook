#![forbid(unsafe_code)]

//! UI intent commitment, menu command dispatch, clipboard routing, and keyboard event handling.

use curvebook_ui_egui::egui_shell::{PendingUiIntents, UiIntent};
use curvebook_ui_egui::interaction::KeyModifiers;
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, is_desktop_host_routed_command, notice_key_for_command};
use eframe::egui;

use super::CurveBookNativeApp;
use super::file_dialog_adapter::should_bypass_native_file_picker;
use super::scale_and_app::UiScaleAdjust;
use crate::desktop_host::{DesktopEventOutcome, DesktopHostEvent, DesktopWindowId, match_routed_desktop_shortcut};

struct RemainingUiIntentOutcome {
    committed: bool,
    unsaved_action: Option<curvebook_ui_egui::egui_shell::app_modals::UnsavedCloseAction>,
    unsaved_context: Option<curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext>,
    write_conflict_action:
        Option<(curvebook_ui_egui::egui_shell::app_modals::WriteConflictAction, curvebook_ui_egui::egui_shell::app_modals::WriteConflictPrompt)>,
}

#[derive(Default)]
struct PartitionedPendingIntents {
    remaining_intents: PendingUiIntents,
    host_commands: Vec<(String, serde_json::Value)>,
    spreadsheet_import_requests: Vec<curvebook_ui_egui::SpreadsheetImportRequest>,
    donor_browse_requests: Vec<curvebook_ui_egui::egui_shell::DonorPickerTarget>,
    donor_load_requests: Vec<(curvebook_ui_egui::egui_shell::DonorPickerTarget, String)>,
    after_host_intents: PendingUiIntents,
    host_copy: bool,
    host_cut: bool,
    host_paste: bool,
    blocked_by_background: bool,
}

fn intent_is_blocked_while_background_active(intent: &UiIntent) -> bool {
    match intent {
        UiIntent::RequestSpreadsheetImport(_)
        | UiIntent::OpenProjectFile { .. }
        | UiIntent::GridCutSelection
        | UiIntent::GridPasteFromClipboard { .. } => true,
        UiIntent::Exec(cmd) => crate::desktop_host::command_may_mutate_for_background_guard(cmd.command_id()),
        UiIntent::UiCommand { command_id, .. } | UiIntent::EngineCommand { command_id, .. } => {
            crate::desktop_host::command_may_mutate_for_background_guard(command_id)
                || crate::desktop_host::intent_may_mutate_session_for_host(intent)
        }
        _ => crate::desktop_host::intent_may_mutate_session_for_host(intent),
    }
}

fn partition_pending_intents(
    raw_intents: PendingUiIntents,
    active_is_result: bool,
    bg_active_on_window: bool,
    offload_donor_loads: bool,
) -> PartitionedPendingIntents {
    let mut out = PartitionedPendingIntents::default();
    for intent in raw_intents.intents().iter().cloned() {
        if bg_active_on_window && intent_is_blocked_while_background_active(&intent) {
            out.blocked_by_background = true;
            continue;
        }
        match &intent {
            UiIntent::RequestSpreadsheetImport(req) => {
                out.spreadsheet_import_requests.push(req.clone());
            }
            UiIntent::BrowseDonorProjectFile { target } => {
                out.donor_browse_requests.push(*target);
            }
            UiIntent::LoadDonorProjectFile { target, path } if offload_donor_loads && !path.trim().is_empty() => {
                out.donor_load_requests.push((*target, path.clone()));
            }
            UiIntent::Exec(cmd)
                if is_desktop_host_routed_command(cmd.command_id())
                    && cmd.to_wire_json().ok().is_some_and(|p| !should_bypass_native_file_picker(cmd.command_id(), &p)) =>
            {
                if let Ok(params) = cmd.to_wire_json() {
                    out.host_commands.push((cmd.command_id().to_owned(), params));
                }
            }
            UiIntent::Exec(cmd)
                if matches!(
                    cmd.as_ref(),
                    curvebook_engine::EngineCommand::GraphInsertImage(p)
                        if p.path.is_none() && p.bytes_base64.is_none() && p.asset_id.is_none()
                ) || matches!(
                    cmd.as_ref(),
                    curvebook_engine::EngineCommand::LayoutInsertImage(p)
                        if p.path.is_none() && p.bytes_base64.is_none() && p.asset_id.is_none()
                ) =>
            {
                if let Ok(params) = cmd.to_wire_json() {
                    out.host_commands.push((cmd.command_id().to_owned(), params));
                }
            }
            UiIntent::UiCommand { command_id, params } | UiIntent::EngineCommand { command_id, params }
                if is_desktop_host_routed_command(command_id) && !should_bypass_native_file_picker(command_id, params) =>
            {
                out.host_commands.push((command_id.clone(), params.clone()));
            }
            UiIntent::EngineCommand { command_id, params }
                if (command_id == "graph.insertImage" || command_id == "layout.insertImage")
                    && params.get("path").is_none()
                    && params.get("bytes_base64").is_none()
                    && params.get("asset_id").is_none() =>
            {
                out.host_commands.push((command_id.clone(), params.clone()));
            }
            UiIntent::SaveExportFigureDefault | UiIntent::CloseAllModals if !out.host_commands.is_empty() => {
                // Keep the draft and persisted defaults intact if a native picker is cancelled or the export fails.
                out.after_host_intents.push(intent);
            }
            UiIntent::OpenProjectFile { initial_directory } => {
                let params = match initial_directory {
                    Some(dir) if !dir.trim().is_empty() => serde_json::json!({ "directory": dir }),
                    _ => serde_json::json!({}),
                };
                out.host_commands.push((String::from("project.open"), params));
            }
            UiIntent::WorkspaceCopy { .. } if !active_is_result => {
                out.host_copy = true;
            }
            UiIntent::GridCopySelection => {
                out.host_copy = true;
            }
            UiIntent::GridCutSelection => {
                out.host_cut = true;
            }
            UiIntent::GridPasteFromClipboard { .. } => {
                out.host_paste = true;
            }
            _ => out.remaining_intents.push(intent),
        }
    }
    out
}

impl CurveBookNativeApp {
    fn dispatch_spreadsheet_import_requests(&mut self, window_id: DesktopWindowId, requests: Vec<curvebook_ui_egui::SpreadsheetImportRequest>) {
        for req in requests {
            if let Err(err) = self.runtime.handle_spreadsheet_import_request(window_id, req) {
                self.set_window_status_banner(window_id, err);
            }
        }
    }

    fn dispatch_donor_browse_requests(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        requests: Vec<curvebook_ui_egui::egui_shell::DonorPickerTarget>,
    ) {
        for target in requests {
            match self.runtime.pick_donor_file_path(window_id) {
                Ok(Some(path)) => {
                    if self.background.enabled && self.live.pending_live_action.is_none() {
                        if !self.spawn_background_donor_load(ctx, window_id, target, path.clone())
                            && let Ok(win) = self.runtime.window_mut(window_id)
                        {
                            let mut batch = PendingUiIntents::default();
                            batch.push(UiIntent::LoadDonorProjectFile { target, path });
                            let _ = win.commit_ui_intent_batch(&mut batch);
                        }
                    } else if let Ok(win) = self.runtime.window_mut(window_id) {
                        let mut batch = PendingUiIntents::default();
                        batch.push(UiIntent::LoadDonorProjectFile { target, path });
                        let _ = win.commit_ui_intent_batch(&mut batch);
                    }
                }
                Ok(None) => {}
                Err(err) => self.set_window_status_banner(window_id, err),
            }
        }
    }

    fn dispatch_donor_load_requests(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        requests: Vec<(curvebook_ui_egui::egui_shell::DonorPickerTarget, String)>,
    ) {
        for (target, path) in requests {
            if !self.spawn_background_donor_load(ctx, window_id, target, path.clone())
                && let Ok(win) = self.runtime.window_mut(window_id)
            {
                let mut batch = PendingUiIntents::default();
                batch.push(UiIntent::LoadDonorProjectFile { target, path });
                let _ = win.commit_ui_intent_batch(&mut batch);
            }
        }
    }

    fn dispatch_host_clipboard_intents(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        host_copy: bool,
        host_cut: bool,
        host_paste: bool,
    ) {
        if host_copy {
            self.dispatch_clipboard_copy(ctx, window_id);
        }
        if host_cut {
            self.dispatch_clipboard_cut(ctx, window_id);
        }
        if host_paste {
            match self.runtime.dispatch(DesktopHostEvent::ClipboardPaste { window_id, text_override: None }) {
                Ok(_) => self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("clipboard"))),
                Err(err) => {
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("clipboard"))))
                }
            }
        }
    }

    pub(super) fn flush_pending_grid_inline_edit(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) -> Result<(), String> {
        let Ok(win) = self.runtime.window_mut(window_id) else {
            return Ok(());
        };
        let mut intents = curvebook_ui_egui::egui_shell::data_grid::take_active_grid_inline_edit_intents(win.app_mut(), ctx);
        if intents.is_empty() {
            return Ok(());
        }
        win.commit_ui_intent_batch(&mut intents).map(|_| ()).map_err(|err| {
            let msg = err.to_string();
            self.set_window_notice(window_id, NoticeSeverity::Error, msg.clone(), None, Some(NoticeKey::RecoveryJournal));
            msg
        })
    }

    pub(super) fn flush_pending_studio_edit(&mut self, window_id: DesktopWindowId) -> Result<(), String> {
        self.flush_studio_edits_at(window_id, None, false)
    }

    pub(super) fn flush_studio_edits_at(&mut self, window_id: DesktopWindowId, now_secs: Option<f64>, queued_only: bool) -> Result<(), String> {
        let mut flushed_any = false;
        let flush_res: Result<(), (String, Option<String>)> = {
            let Ok(win) = self.runtime.window_mut(window_id) else {
                return Ok(());
            };
            let mut result = Ok(());
            for _ in 0..64 {
                let has_pending = if queued_only {
                    win.app().egui_views.trailing_studio.has_queued_pending_edits(win.app().document())
                } else {
                    win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document())
                };
                if !has_pending {
                    break;
                }
                let pending = win.app_mut().take_buffered_studio_command(queued_only);
                let Some((cmd_id, params)) = pending else {
                    break;
                };
                match win.execute_and_journal_engine(cmd_id, params) {
                    Ok(_) => {
                        flushed_any = true;
                        win.app_mut().egui_views.trailing_studio.acknowledge_flushed_edits();
                    }
                    Err(err) => {
                        win.app_mut().egui_views.trailing_studio.restore_failed_flush(now_secs);
                        result = Err((err.to_string(), err.remediation));
                        break;
                    }
                }
            }
            if result.is_ok() {
                for (cmd_id, params) in win.app_mut().take_pending_nudge_commands() {
                    if let Err(err) = win.execute_and_journal_engine(&cmd_id, params) {
                        result = Err((err.to_string(), err.remediation));
                        break;
                    }
                    flushed_any = true;
                }
            }
            result
        };
        if let Err((message, remediation)) = flush_res {
            let key = if message.contains("recovery journal") || message.contains("recovery lease") {
                NoticeKey::RecoveryJournal
            } else {
                NoticeKey::Operation(String::from("studio.flush"))
            };
            self.set_window_notice(window_id, NoticeSeverity::Error, message.clone(), remediation, Some(key));
            return Err(message);
        }
        if flushed_any {
            self.clear_window_notice_if_key(window_id, &NoticeKey::RecoveryJournal);
            self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("studio.flush")));
        }
        Ok(())
    }

    fn commit_remaining_ui_intents(
        &mut self,
        window_id: DesktopWindowId,
        mut remaining_intents: PendingUiIntents,
        now_secs: f64,
    ) -> RemainingUiIntentOutcome {
        if remaining_intents.is_empty() {
            return RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None };
        }
        let Ok(win) = self.runtime.window_mut(window_id) else {
            return RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None };
        };
        match win.commit_ui_intent_batch(&mut remaining_intents) {
            Ok(batch) => {
                win.app_mut().egui_views.trailing_studio.acknowledge_flushed_edits();
                if self.live.pending_live_action.is_some() {
                    self.live.pending_live_outcomes.extend(batch.outcomes().iter().cloned());
                    if self.live.pending_live_error.is_none()
                        && let Some(err) = batch.first_error()
                    {
                        self.live.pending_live_error = Some(err.clone());
                    }
                }
                let batch_had_error = batch.first_error().is_some();
                let unsaved_action = win.app_mut().egui_views.app_modals.pending_unsaved_action.take();
                let unsaved_context = win.app_mut().egui_views.app_modals.pending_unsaved_context.take();
                let write_conflict_action = win.app_mut().egui_views.app_modals.pending_write_conflict_action.take();
                if !batch_had_error {
                    // `commit_ui_intent_batch` already published any new notice (errors, export summaries,
                    // warnings, analysis failures) directly onto this window's `UiApp`. Only clear a prior
                    // recovery-journal failure once a journaled commit succeeds; never re-publish unchanged
                    // notices so Copied state and AccessKit event IDs remain stable (`R10.58`).
                    self.clear_window_notice_if_key(window_id, &NoticeKey::RecoveryJournal);
                }
                RemainingUiIntentOutcome { committed: true, unsaved_action, unsaved_context, write_conflict_action }
            }
            Err(journal_err) => {
                win.app_mut().egui_views.trailing_studio.restore_failed_flush(Some(now_secs));
                if self.live.pending_live_action.is_some() && self.live.pending_live_error.is_none() {
                    self.live.pending_live_error =
                        Some(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, journal_err.to_string()));
                }
                self.set_window_notice(window_id, NoticeSeverity::Error, journal_err, None, Some(NoticeKey::RecoveryJournal));
                RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None }
            }
        }
    }

    pub(super) fn commit_pending_intents(&mut self, ctx: &egui::Context, window_id: DesktopWindowId, will_discard: bool) -> bool {
        if self.live.pending_intents.is_empty() || will_discard {
            // Preserve pass-0 intents across discarded layout passes (`R15-GUI-05`) until settled.
            return false;
        }
        let now_secs = ctx.input(|i| i.time);
        let bg_active_on_window = self.has_active_background_task_on(window_id);
        if !bg_active_on_window {
            let staged_this_frame =
                self.runtime.window_mut(window_id).ok().is_some_and(|win| win.app_mut().egui_views.trailing_studio.take_staged_this_frame());
            if self.flush_studio_edits_at(window_id, Some(now_secs), staged_this_frame).is_err() {
                if let Ok(win) = self.runtime.window_mut(window_id) {
                    win.app_mut().egui_views.trailing_studio.restore_failed_flush(Some(now_secs));
                }
                self.live.pending_intents = PendingUiIntents::default();
                return true;
            }
        }
        let raw_intents = std::mem::take(&mut self.live.pending_intents);
        let active_is_result = self.runtime.window(window_id).ok().is_some_and(|w| {
            let doc = w.app().document();
            doc.active_sheet_id.as_ref().is_some_and(|id| doc.result_sheet(id).is_some())
        });
        let offload_donor_loads = self.background.enabled && self.live.pending_live_action.is_none();
        let PartitionedPendingIntents {
            remaining_intents,
            host_commands,
            spreadsheet_import_requests,
            donor_browse_requests,
            donor_load_requests,
            mut after_host_intents,
            host_copy,
            host_cut,
            host_paste,
            blocked_by_background,
        } = partition_pending_intents(raw_intents, active_is_result, bg_active_on_window, offload_donor_loads);
        if blocked_by_background {
            self.notify_background_task_busy(window_id);
        }

        let prev_prefs = self.runtime.window(window_id).ok().map(|w| {
            (
                crate::desktop_host::capture_desktop_pref_fingerprint(w.app()),
                w.app().saved_descriptive_default().cloned(),
                w.app().saved_export_figure_default().cloned(),
            )
        });
        let offloaded_to_background = if self.background.enabled && self.live.pending_live_action.is_none() && host_commands.is_empty() {
            if self.background.active.is_some() {
                false
            } else {
                let active_sheet_id = self.runtime.window(window_id).ok().and_then(|w| w.app().document().active_sheet_id.clone());
                if let Some((cmd_id, params, post_intents)) =
                    super::background_task::extract_offloadable_intent(&remaining_intents, active_sheet_id.as_ref())
                {
                    self.spawn_background_command(ctx, window_id, cmd_id, params, post_intents)
                } else {
                    false
                }
            }
        } else {
            false
        };
        let RemainingUiIntentOutcome { committed: intent_committed, unsaved_action, unsaved_context, write_conflict_action } =
            if offloaded_to_background {
                RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None }
            } else {
                self.commit_remaining_ui_intents(window_id, remaining_intents, now_secs)
            };
        self.flush_changed_window_preferences(ctx, window_id, prev_prefs, intent_committed);
        if let Some(action) = unsaved_action {
            self.apply_egui_unsaved_close_action(ctx, window_id, action, unsaved_context);
        }
        if let Some((action, prompt)) = write_conflict_action {
            self.apply_egui_write_conflict_action(Some(ctx), window_id, action, prompt);
        }
        self.dispatch_spreadsheet_import_requests(window_id, spreadsheet_import_requests);
        self.dispatch_donor_browse_requests(ctx, window_id, donor_browse_requests);
        self.dispatch_donor_load_requests(ctx, window_id, donor_load_requests);
        self.dispatch_host_clipboard_intents(ctx, window_id, host_copy, host_cut, host_paste);
        let dialog_before_host = if !after_host_intents.is_empty() {
            self.runtime.window(window_id).ok().map(|w| w.app().canvas_dialogs.active_dialog.clone())
        } else {
            None
        };
        let mut all_host_cmds_completed = true;
        for (cmd_id, params) in host_commands {
            if !self.execute_menu_command_with_params(Some(ctx), window_id, &cmd_id, &params) {
                all_host_cmds_completed = false;
            }
        }
        if !after_host_intents.is_empty()
            && all_host_cmds_completed
            && let Ok(win) = self.runtime.window_mut(window_id)
            && dialog_before_host.as_ref().is_none_or(|before| win.app().canvas_dialogs.active_dialog == *before)
        {
            let prev_export = win.app().saved_export_figure_default().cloned();
            let _ = after_host_intents.commit_all_if_settled(win.app_mut(), false);
            if win.app().saved_export_figure_default() != prev_export.as_ref() {
                self.runtime.notify_preferences_changed(window_id);
            }
        }
        true
    }

    fn flush_changed_window_preferences(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        prev_prefs: Option<(
            crate::desktop_host::DesktopPrefFingerprint,
            Option<curvebook_doc::DescriptiveSpec>,
            Option<curvebook_ui_egui::dialogs_canvas::ExportFigureState>,
        )>,
        intent_committed: bool,
    ) {
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let mut notify_now = false;
        if intent_committed && let (Some((prev_fp, prev_desc, prev_export)), Ok(win)) = (prev_prefs, self.runtime.window(window_id)) {
            let cur_fp = crate::desktop_host::capture_desktop_pref_fingerprint(win.app());
            let other_changed = cur_fp.host.locale != prev_fp.host.locale
                || cur_fp.host.theme_mode != prev_fp.host.theme_mode
                || cur_fp.host.ui_scale_bits != prev_fp.host.ui_scale_bits
                || cur_fp.host.shortcuts_json != prev_fp.host.shortcuts_json
                || cur_fp.host.recent_items != prev_fp.host.recent_items
                || cur_fp.bool_prefs != prev_fp.bool_prefs
                || win.app().saved_descriptive_default() != prev_desc.as_ref()
                || win.app().saved_export_figure_default() != prev_export.as_ref();
            let workspace_changed = cur_fp.host.workspace_layout != prev_fp.host.workspace_layout;
            if workspace_changed && pointer_down && !other_changed {
                self.frame.pending_workspace_layout_persist = true;
            } else if other_changed || workspace_changed {
                self.frame.pending_workspace_layout_persist = false;
                notify_now = true;
            }
        }
        if self.frame.pending_workspace_layout_persist && !pointer_down {
            self.frame.pending_workspace_layout_persist = false;
            notify_now = true;
        }
        if notify_now {
            self.runtime.notify_preferences_changed(window_id);
        }
    }

    /// Dispatch a desktop host or UI menu command for the currently active window inside a live frame.
    pub fn trigger_menu_action(&mut self, ctx: &egui::Context, command_id: &str) {
        let win_id = self.active_window_id();
        self.execute_menu_command(Some(ctx), win_id, command_id);
    }

    pub(super) fn execute_menu_command(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId, command_id: &str) {
        let _ = self.execute_menu_command_with_params(ctx, window_id, command_id, &serde_json::json!({}));
    }

    fn route_focused_text_edit_command(&mut self, ctx: &egui::Context, command_id: &str) -> bool {
        let key_event =
            |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
        match command_id {
            "edit.cut" => {
                self.live.pending_synthetic_egui_batches.push_back(vec![egui::Event::Cut]);
                ctx.request_repaint();
                true
            }
            "edit.copy" => {
                self.live.pending_synthetic_egui_batches.push_back(vec![egui::Event::Copy]);
                ctx.request_repaint();
                true
            }
            "edit.paste" => {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ctx.request_repaint();
                true
            }
            "edit.undo" => {
                self.live.pending_synthetic_egui_batches.push_back(vec![key_event(egui::Key::Z, egui::Modifiers::COMMAND)]);
                ctx.request_repaint();
                true
            }
            "edit.redo" => {
                self.live.pending_synthetic_egui_batches.push_back(vec![key_event(egui::Key::Z, egui::Modifiers::COMMAND | egui::Modifiers::SHIFT)]);
                ctx.request_repaint();
                true
            }
            "edit.select_all" => {
                self.live.pending_synthetic_egui_batches.push_back(vec![key_event(egui::Key::A, egui::Modifiers::COMMAND)]);
                ctx.request_repaint();
                true
            }
            _ => false,
        }
    }

    pub(super) fn execute_menu_command_with_params(
        &mut self,
        ctx: Option<&egui::Context>,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &serde_json::Value,
    ) -> bool {
        crate::hang_watch::global_hang_beacon().record_command_id(command_id);
        if command_id == "help.copy_troubleshooting_info" {
            let info = crate::hang_watch::global_hang_beacon().format_troubleshooting_info();
            let key = Some(NoticeKey::Operation(String::from("help.troubleshooting_info")));
            match self.runtime.copy_plain_text(window_id, &info) {
                Ok(outcome) => {
                    if let Some(ctx_ref) = ctx {
                        self.maybe_sync_plain_text_fallback(ctx_ref, &outcome);
                    }
                    self.set_window_notice(window_id, NoticeSeverity::Info, "Troubleshooting info copied to clipboard.", None, key);
                }
                Err(err) => {
                    self.set_window_notice(window_id, NoticeSeverity::Error, format!("OS clipboard error: {err}"), None, key);
                }
            }
            return true;
        }
        if let Some(ctx_ref) = ctx {
            if command_id == "edit.copy" && (ctx_ref.text_edit_focused() || curvebook_ui_egui::egui_shell::has_label_text_selection(ctx_ref)) {
                self.live.pending_synthetic_egui_batches.push_back(vec![egui::Event::Copy]);
                ctx_ref.request_repaint();
                return true;
            }
            if ctx_ref.text_edit_focused() && self.route_focused_text_edit_command(ctx_ref, command_id) {
                return true;
            }
        }
        if self.has_active_background_task_on(window_id)
            && !matches!(
                command_id,
                "app.quit" | "file.quit" | "window.close" | "file.close" | "help.copy_troubleshooting_info" | "edit.copy" | "app.preferences"
            )
            && !crate::desktop_host::is_pure_ui_command(command_id)
            && crate::desktop_host::command_may_mutate_for_background_guard(command_id)
        {
            self.notify_background_task_busy(window_id);
            return false;
        }
        if self.flush_pending_grid_inline_edit(ctx, window_id).is_err() || self.flush_pending_studio_edit(window_id).is_err() {
            return false;
        }
        if command_id == "app.preferences" {
            let prefs_already_open = self.runtime.window(window_id).is_ok_and(|w| w.app().egui_views.app_modals.preferences_open);
            if !prefs_already_open && self.window_has_blocking_modal(window_id) {
                return false;
            }
            if let Ok(win) = self.runtime.window_mut(window_id) {
                let shortcuts = win.app().shortcuts.clone();
                win.app_mut().egui_views.app_modals.open_preferences(&shortcuts, None);
            }
            return true;
        }
        if let Some(native_result) = self.try_handle_native_file_command_with_params(window_id, command_id, params) {
            match native_result {
                Ok(completed) => {
                    return completed;
                }
                Err(err) => {
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(notice_key_for_command(command_id)));
                    return false;
                }
            }
        }
        if matches!(command_id, "app.quit" | "file.quit") {
            for win_id in self.runtime.window_ids() {
                if self.flush_pending_grid_inline_edit(ctx, win_id).is_err() || self.flush_pending_studio_edit(win_id).is_err() {
                    return false;
                }
            }
            self.lifecycle.quit_in_progress = true;
        } else if matches!(command_id, "window.close" | "file.close") {
            self.lifecycle.quit_in_progress = false;
        }
        match self.runtime.dispatch(DesktopHostEvent::MenuAction { window_id, command_id: command_id.to_string() }) {
            Ok(outcome) => {
                if outcome.close_disposition.is_some() {
                    self.apply_close_outcome(ctx, &outcome);
                } else if outcome.opened_window_id.is_some() {
                    self.lifecycle.quit_in_progress = false;
                    self.on_active_window_switched();
                }
                if outcome.command_id.as_deref().is_some_and(|c| matches!(c, "edit.copy" | "edit.cut")) {
                    self.apply_clipboard_outcome_status(window_id, &outcome);
                    if let Some(ctx_ref) = ctx {
                        self.maybe_sync_plain_text_fallback(ctx_ref, &outcome);
                    }
                } else if outcome.handled {
                    self.clear_window_notice_if_key(window_id, &notice_key_for_command(command_id));
                }
                true
            }
            Err(err) => {
                self.lifecycle.quit_in_progress = false;
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(notice_key_for_command(command_id)));
                false
            }
        }
    }

    fn dispatch_filtered_key(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        popup_open: bool,
        key: egui::Key,
        pressed: bool,
        modifiers: egui::Modifiers,
    ) -> bool {
        let is_menu_nav_key = matches!(
            key,
            egui::Key::ArrowLeft
                | egui::Key::ArrowRight
                | egui::Key::ArrowUp
                | egui::Key::ArrowDown
                | egui::Key::Enter
                | egui::Key::Space
                | egui::Key::Escape
                | egui::Key::Tab
        );
        if popup_open && is_menu_nav_key {
            return false;
        }
        self.dispatch_key_event(ctx, window_id, key, pressed, modifiers)
    }

    pub(super) fn dispatch_key_events(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        key_events: &[(egui::Key, bool, egui::Modifiers)],
    ) -> bool {
        let popup_open = self.frame.menu_popup_was_open || egui::Popup::is_any_open(ctx);
        let mut acted = false;
        for &(key, pressed, modifiers) in key_events {
            acted |= self.dispatch_filtered_key(ctx, window_id, popup_open, key, pressed, modifiers);
        }
        acted
    }

    #[cfg(test)]
    pub(super) fn dispatch_egui_events(&mut self, ctx: &egui::Context, window_id: DesktopWindowId, events: &[egui::Event]) -> bool {
        let popup_open = self.frame.menu_popup_was_open || egui::Popup::is_any_open(ctx);
        let mut acted = false;

        for event in events {
            if let egui::Event::Key { key, pressed, modifiers, .. } = *event {
                acted |= self.dispatch_filtered_key(ctx, window_id, popup_open, key, pressed, modifiers);
            }
        }
        acted
    }

    fn apply_clipboard_outcome_status(&mut self, window_id: DesktopWindowId, outcome: &DesktopEventOutcome) {
        let os_status = outcome.command_result.as_ref().and_then(|v| v.get("os_clipboard"));
        let key = NoticeKey::Operation(String::from("clipboard"));
        if let Some(err) = os_status.and_then(|s| s.get("error")).and_then(serde_json::Value::as_str) {
            self.set_window_notice(window_id, NoticeSeverity::Error, format!("OS clipboard error: {err}"), None, Some(key));
        } else if os_status.and_then(|s| s.get("available")).and_then(serde_json::Value::as_bool) == Some(false)
            && let Some(detail) = os_status.and_then(|s| s.get("detail")).and_then(serde_json::Value::as_str)
        {
            self.set_window_notice(window_id, NoticeSeverity::Warning, format!("OS clipboard unavailable: {detail}"), None, Some(key));
        } else {
            self.clear_window_notice_if_key(window_id, &key);
        }
    }

    pub(super) fn maybe_sync_plain_text_fallback(&self, ctx: &egui::Context, outcome: &DesktopEventOutcome) {
        let win_id = outcome.window_id.unwrap_or_else(|| self.active_window_id());
        if self.runtime.config().human_path_only || self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only()) {
            return;
        }
        let os_available =
            outcome.command_result.as_ref().and_then(|v| v.get("os_clipboard")).and_then(|s| s.get("available")).and_then(serde_json::Value::as_bool)
                == Some(true);
        // Never overwrite multi-flavor ClipboardBundle flavors on the OS pasteboard with `ctx.copy_text`,
        // and avoid redundant `ctx.copy_text` clobbering whenever OS write succeeded cleanly.
        if !os_available
            && self.runtime.clipboard_bundle().is_none()
            && let Some(copied) = self.runtime.clipboard_text()
        {
            ctx.copy_text(copied.to_owned());
        }
    }

    fn dispatch_clipboard_copy(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        match self.runtime.dispatch(DesktopHostEvent::ClipboardCopy { window_id }) {
            Ok(outcome) => {
                self.apply_clipboard_outcome_status(window_id, &outcome);
                self.maybe_sync_plain_text_fallback(ctx, &outcome);
            }
            Err(err) => {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("clipboard"))));
            }
        }
    }

    fn dispatch_clipboard_cut(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        match self.runtime.cut_selection(window_id) {
            Ok(outcome) => {
                self.apply_clipboard_outcome_status(window_id, &outcome);
                self.maybe_sync_plain_text_fallback(ctx, &outcome);
            }
            Err(err) => {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("clipboard"))));
            }
        }
    }

    fn dispatch_key_event(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        key: egui::Key,
        pressed: bool,
        modifiers: egui::Modifiers,
    ) -> bool {
        if !pressed || ctx.text_edit_focused() {
            return false;
        }
        let Some(key_name) = egui_key_to_name(key) else {
            return false;
        };
        let (dialog_inactive, inline_active, shortcut_cmd, should_fit_sheet_on_cmd_zero) =
            self.runtime.window(window_id).ok().map_or((false, false, None, false), |w| {
                let app = w.app();
                let dialog_ok = !self.lifecycle.close_dialog_open && !app.has_open_modal() && !app.nav.welcome.open;
                if !dialog_ok {
                    return (false, app.inline_editor.active, None, false);
                }
                let cmd = match_routed_desktop_shortcut(app, &key_name, to_key_modifiers(modifiers));
                let fit_sheet = if cmd.as_deref() == Some("ui.zoom.fitSheet")
                    && (modifiers.command || modifiers.mac_cmd || modifiers.ctrl)
                    && !modifiers.shift
                    && !modifiers.alt
                    && key == egui::Key::Num0
                {
                    let doc = app.document();
                    let canvas_moved = (app.canvas_dialogs.canvas.zoom - 1.0).abs() > 0.001
                        || app.canvas_dialogs.canvas.pan_pt.x.abs() > 0.001
                        || app.canvas_dialogs.canvas.pan_pt.y.abs() > 0.001;
                    let ui_zoomed = (app.ui_scale() - 1.0).abs() > 0.001;
                    doc.total_sheet_count() > 0 && (canvas_moved || !ui_zoomed)
                } else {
                    true
                };
                (true, app.inline_editor.active, cmd, fit_sheet)
            });
        if !dialog_inactive || inline_active {
            return false;
        }

        let primary_cmd = modifiers.command || modifiers.mac_cmd || modifiers.ctrl;
        let is_cmd_zero_reset = primary_cmd && !modifiers.alt && !modifiers.shift && key == egui::Key::Num0;

        // 1. Consult customizable `app.shortcuts` BEFORE hardcoded fallbacks (supporting F-keys and Alt bindings too).
        if let Some(cmd) = shortcut_cmd {
            if cmd == "edit.copy" && curvebook_ui_egui::egui_shell::has_label_text_selection(ctx) {
                return false;
            }
            if cmd == "ui.zoom.fitSheet" && is_cmd_zero_reset && !should_fit_sheet_on_cmd_zero {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::Reset);
                return true;
            }
            let already_queued_edit_params = cmd == "ui.editParams.open"
                && self.live.pending_intents.intents().iter().any(|intent| {
                    matches!(intent, curvebook_ui_egui::egui_shell::UiIntent::UiCommand { command_id, .. } if command_id == "ui.editParams.open")
                });
            if !already_queued_edit_params {
                self.execute_menu_command(Some(ctx), window_id, &cmd);
                return true;
            }
        }

        // 2. Hardcoded fallbacks when `app.shortcuts` did not claim this combination.
        if primary_cmd && !modifiers.alt {
            if key == egui::Key::Plus || key == egui::Key::Equals {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::In);
                return true;
            }
            if key == egui::Key::Minus {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::Out);
                return true;
            }
            if key == egui::Key::Num0 && !modifiers.shift {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::Reset);
                return true;
            }
            if key == egui::Key::O && !modifiers.shift {
                self.execute_menu_command(Some(ctx), window_id, "project.open");
                return true;
            }
            if key == egui::Key::S {
                let cmd = if modifiers.shift { "project.saveAs" } else { "project.save" };
                self.execute_menu_command(Some(ctx), window_id, cmd);
                return true;
            }
        }
        false
    }
}

fn to_key_modifiers(modifiers: egui::Modifiers) -> KeyModifiers {
    KeyModifiers {
        shift: modifiers.shift,
        ctrl: modifiers.ctrl,
        alt: modifiers.alt,
        meta: modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl),
    }
}

fn egui_key_to_name(key: egui::Key) -> Option<String> {
    let literal = match key {
        egui::Key::Enter => "Enter",
        egui::Key::Escape => "Escape",
        egui::Key::Backspace => "Backspace",
        egui::Key::Delete => "Delete",
        egui::Key::Tab => "Tab",
        egui::Key::ArrowLeft => "ArrowLeft",
        egui::Key::ArrowRight => "ArrowRight",
        egui::Key::ArrowUp => "ArrowUp",
        egui::Key::ArrowDown => "ArrowDown",
        egui::Key::Home => "Home",
        egui::Key::End => "End",
        egui::Key::PageUp => "PageUp",
        egui::Key::PageDown => "PageDown",
        egui::Key::Space => " ",
        egui::Key::F1 => "F1",
        egui::Key::F2 => "F2",
        egui::Key::F3 => "F3",
        egui::Key::F4 => "F4",
        egui::Key::F5 => "F5",
        egui::Key::F6 => "F6",
        egui::Key::F7 => "F7",
        egui::Key::F8 => "F8",
        egui::Key::F9 => "F9",
        egui::Key::F10 => "F10",
        egui::Key::F11 => "F11",
        egui::Key::F12 => "F12",
        egui::Key::Plus => "+",
        egui::Key::Minus => "-",
        egui::Key::Period => ".",
        egui::Key::Comma => ",",
        egui::Key::Slash => "/",
        egui::Key::Backslash => "\\",
        egui::Key::Equals => "=",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        _ => return Some(key.symbol_or_name().to_owned()),
    };
    Some(String::from(literal))
}

#[cfg(test)]
mod hv_tests {
    use super::super::{CurveBookNativeApp, MacMenuFingerprint};
    use crate::desktop_host::{DesktopHostConfig, DesktopHostRuntime};
    use curvebook_engine::Session;
    use curvebook_ui_egui::ViewportMetrics;
    use eframe::egui;
    use serde_json::json;

    fn native_app_with_session(session: Session) -> Result<(CurveBookNativeApp, crate::desktop_host::DesktopWindowId), String> {
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            in_window_menus: true,
            new_instance: true,
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let win_id = rt.open_window_with_session(session, vp, false).map_err(|e| e.to_string())?;
        Ok((CurveBookNativeApp::new(rt, win_id, None), win_id))
    }

    #[test]
    fn device_lost_close_checks_all_windows_before_confirming() -> Result<(), String> {
        let (mut app, win1) = native_app_with_session(Session::new())?;
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut dirty_session = Session::new();
        dirty_session
            .execute("sheet.createData", json!({ "sheet_id": "ds-dirty", "title": "Unsaved", "kind": "column", "cols": 1, "rows": 2 }))
            .map_err(|e| e.to_string())?;
        let win2 = app.runtime.open_window_with_session(dirty_session, vp, false).map_err(|e| e.to_string())?;
        let _ = app.runtime.focus_window(win1);
        assert!(app.runtime.window(win2).map_err(|e| e.to_string())?.has_unsaved_changes());

        app.graphics.device_lost_recovered = true;
        let ctx = egui::Context::default();
        let mut raw =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0))), ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        let mut out = ctx.run_ui(raw, |ui| app.handle_close_request(ui.ctx(), win1));
        out.textures_delta.clear();

        assert!(!app.graphics.device_lost_recovered, "unrecovered second window must clear device_lost_recovered");
        assert!(!app.lifecycle.close_confirmed, "must not confirm close when second window has unrecovered dirty edits");
        Ok(())
    }

    #[test]
    fn preferences_command_blocked_when_blocking_modal_active() -> Result<(), String> {
        let (mut app, win_id) = native_app_with_session(Session::new())?;
        app.lifecycle.close_dialog_open = true;
        let ctx = egui::Context::default();
        assert!(!app.execute_menu_command_with_params(Some(&ctx), win_id, "app.preferences", &json!({})));
        assert!(!app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);

        app.lifecycle.close_dialog_open = false;
        assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "app.preferences", &json!({})));
        assert!(app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);
        Ok(())
    }

    #[test]
    fn queued_mac_menu_commands_re_fetch_active_window_id() -> Result<(), String> {
        let (mut app, win1) = native_app_with_session(Session::new())?;
        let ctx = egui::Context::default();
        assert!(app.dispatch_queued_mac_menu_command(Some(&ctx), "window.new"));
        let win2 = app.active_window_id();
        assert_ne!(win1, win2, "window.new must switch active window");
        // Second queued command must target the newly active window (`win2`), not stale `win1`.
        assert!(app.dispatch_queued_mac_menu_command(Some(&ctx), "app.preferences"));
        assert!(!app.runtime.window(win1).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);
        assert!(app.runtime.window(win2).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);
        Ok(())
    }

    #[test]
    fn mac_menu_fingerprint_tracks_layout_panel_reorder_state() -> Result<(), String> {
        let mut session = Session::new();
        session
            .execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 1, "rows": 2 }))
            .map_err(|e| e.to_string())?;
        session.execute("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "title": "Graph" })).map_err(|e| e.to_string())?;
        session.execute("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout" })).map_err(|e| e.to_string())?;
        session.execute("layout.addPanel", json!({ "sheet_id": "lay-1", "graph_sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        session.execute("layout.addPanel", json!({ "sheet_id": "lay-1", "graph_sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        session.execute("sheet.select", json!({ "sheet_id": "lay-1" })).map_err(|e| e.to_string())?;

        let (mut app, win_id) = native_app_with_session(session)?;
        let default_gating = crate::mac_menu::MacMenuGating::default();
        let fp_before = MacMenuFingerprint::capture(app.runtime.window(win_id).map_err(|e| e.to_string())?, default_gating);
        assert!(!fp_before.layout_panel_reorder_enabled);
        let seq_before = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().mutation_seq();

        // Select a layout panel without mutating the document (`mutation_seq` unchanged).
        app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().egui_views.canvas_view.selected_panel_index = Some(0);
        let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
        assert_eq!(win.app().mutation_seq(), seq_before);
        assert!(!fp_before.matches_window(win, default_gating), "MacMenuFingerprint must invalidate when layout panel selection enables reorder");
        Ok(())
    }

    #[test]
    fn mac_menu_fingerprint_matches_by_borrow_and_detects_shortcut_locale_and_gating_changes() -> Result<(), Box<dyn std::error::Error>> {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1024.0, 720.0, 1.0))?;
        let base_gating = crate::mac_menu::MacMenuGating::default();
        let fp = MacMenuFingerprint::capture(rt.window(wid)?, base_gating);
        assert!(fp.matches_window(rt.window(wid)?, base_gating));

        // Modal / TextEdit focus gating transitions must invalidate the fingerprint.
        let modal_gating = crate::mac_menu::MacMenuGating { text_edit_focused: false, has_blocking_modal: true };
        assert!(!fp.matches_window(rt.window(wid)?, modal_gating));
        let text_in_modal = crate::mac_menu::MacMenuGating { text_edit_focused: true, has_blocking_modal: true };
        let fp_modal = MacMenuFingerprint::capture(rt.window(wid)?, modal_gating);
        assert!(!fp_modal.matches_window(rt.window(wid)?, text_in_modal));

        // Shortcut mutation advances ShortcutRegistry::revision without cloning the registry.
        rt.window_mut(wid)?.app_mut().shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+G")?;
        assert!(!fp.matches_window(rt.window(wid)?, base_gating));
        let fp2 = MacMenuFingerprint::capture(rt.window(wid)?, base_gating);
        assert!(fp2.matches_window(rt.window(wid)?, base_gating));

        // Locale mutation invalidates the fingerprint by borrowed comparison.
        let _ = rt.window_mut(wid)?.app_mut().set_locale("de");
        assert!(!fp2.matches_window(rt.window(wid)?, base_gating));
        Ok(())
    }

    #[test]
    fn occluded_viewport_marks_window_hidden_and_pauses_hang_beacon() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window(None, ViewportMetrics::new(1024.0, 720.0, 1.0))?;
        let hidden_flag = Arc::new(AtomicBool::new(false));
        let app = CurveBookNativeApp::new(rt, wid, None).with_first_frame_trackers(Arc::new(AtomicU64::new(0)), Arc::clone(&hidden_flag));

        let ctx = egui::Context::default();
        let mut raw_occluded = egui::RawInput::default();
        let vp = raw_occluded.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp.minimized = Some(false);
        vp.occluded = Some(true);
        ctx.run_ui(raw_occluded, |ui| {
            assert!(app.sync_window_hidden_state(ui.ctx()));
        })
        .drop_without_applying_deltas();
        assert!(hidden_flag.load(Ordering::Acquire));
        assert!(crate::hang_watch::global_hang_beacon().is_paused());

        let mut raw_visible = egui::RawInput::default();
        let vp2 = raw_visible.viewports.entry(egui::ViewportId::ROOT).or_default();
        vp2.minimized = Some(false);
        vp2.occluded = Some(false);
        ctx.run_ui(raw_visible, |ui| {
            assert!(!app.sync_window_hidden_state(ui.ctx()));
        })
        .drop_without_applying_deltas();
        assert!(!hidden_flag.load(Ordering::Acquire));
        assert!(!crate::hang_watch::global_hang_beacon().is_paused());
        Ok(())
    }

    #[test]
    fn modal_text_edit_routes_native_edit_commands_without_touching_datasheet() -> Result<(), String> {
        use curvebook_ui_egui::egui_shell::app_modals::ShellActionModal;

        let mut session = Session::new();
        session
            .execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Assay", "kind": "column", "cols": 1, "rows": 2 }))
            .map_err(|e| e.to_string())?;
        session.execute("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "subcol": 0, "value": 42.0 })).map_err(|e| e.to_string())?;
        session.execute("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;

        let (mut app, win_id) = native_app_with_session(session)?;
        {
            let win = app.runtime.window_mut(win_id).map_err(|e| e.to_string())?;
            let sheet_id = curvebook_doc::SheetId::from("ds-1");
            win.app_mut().grid.select_single_for_sheet(&sheet_id, curvebook_ui_egui::GridCellCoord::new(0, 0, 0));
        }
        assert!(app.execute_menu_command_with_params(None, win_id, "ui.sheet.rename.open", &json!({})));
        let undo_depth_before = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().session().undo_depth();
        let redo_depth_before = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().session().redo_depth();
        assert!(undo_depth_before > 0, "DataSheet must have non-empty undo history before modal edit routing test");

        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0));
        let mut time_secs = 1.0_f64;
        let step_frame = |app: &mut CurveBookNativeApp, ctx: &egui::Context, t: &mut f64, events: Vec<egui::Event>| -> egui::FullOutput {
            *t += 2.0;
            let mut raw = egui::RawInput { screen_rect: Some(screen_rect), time: Some(*t), events, ..Default::default() };
            app.drain_synthetic_events_into(&mut raw);
            let mut out = ctx.run_ui(raw, |ui| app.step_ui(ui));
            out.textures_delta.clear();
            out
        };
        let rename_draft = |app: &CurveBookNativeApp| -> Result<String, String> {
            match app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.app_modals.shell_action.as_ref() {
                Some(ShellActionModal::RenameSheet { title, .. }) => Ok(title.clone()),
                other => Err(format!("expected RenameSheet modal, got {other:?}")),
            }
        };

        // Render modal until settled, then click the Rename Sheet TextEdit across frames so it acquires focus.
        let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        let input_center = app
            .inspect_meta()
            .entries
            .iter()
            .find(|e| e.widget_id == "dialog.sheet.rename.input")
            .map(|e| e.clipped_rect.center())
            .ok_or("missing dialog.sheet.rename.input in inspect_meta")?;
        let _ = step_frame(&mut app, &ctx, &mut time_secs, vec![egui::Event::PointerMoved(input_center)]);
        let _ = step_frame(
            &mut app,
            &ctx,
            &mut time_secs,
            vec![egui::Event::PointerButton {
                pos: input_center,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = step_frame(
            &mut app,
            &ctx,
            &mut time_secs,
            vec![egui::Event::PointerButton {
                pos: input_center,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        assert!(ctx.text_edit_focused(), "Rename Sheet modal TextEdit must hold egui focus");
        let gating = app.mac_menu_gating(&ctx, win_id);
        assert!(gating.has_blocking_modal && gating.text_edit_focused);

        // Type into the modal TextEdit so egui TextEdit undoer records a snapshot.
        let _ = step_frame(&mut app, &ctx, &mut time_secs, vec![egui::Event::Text(String::from("_v2"))]);
        assert_eq!(rename_draft(&app)?, "Assay_v2");

        // Select All + Cut via native menu command dispatch must act on the TextEdit, not the DataSheet.
        assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.select_all", &json!({})));
        let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.cut", &json!({})));
        let cut_out = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        let cut_copied = cut_out.platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(txt) if txt == "Assay_v2"));
        assert!(cut_copied, "edit.cut must copy the focused TextEdit selection");
        assert_eq!(rename_draft(&app)?, "");

        // Undo via native menu command must restore the TextEdit draft without touching project undo stack.
        assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.undo", &json!({})));
        let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        assert_eq!(rename_draft(&app)?, "Assay_v2");

        // Redo via native menu command must re-apply the cut inside the TextEdit.
        assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.redo", &json!({})));
        let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        assert_eq!(rename_draft(&app)?, "");

        // Paste via native menu command must emit ViewportCommand::RequestPaste and not paste into DataSheet.
        assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.paste", &json!({})));
        let paste_out = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
        let requested_paste =
            paste_out.viewport_output.values().any(|vp| vp.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::RequestPaste)));
        assert!(requested_paste, "edit.paste while TextEdit focused must emit ViewportCommand::RequestPaste");

        // Underlying DataSheet cell and project undo/redo stacks must remain untouched.
        let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
        assert_eq!(win.app().session().undo_depth(), undo_depth_before);
        assert_eq!(win.app().session().redo_depth(), redo_depth_before);
        let ds = win.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-1")).ok_or("missing ds-1")?;
        assert_eq!(ds.cell(curvebook_doc::CellCoord { row: 0, col: 0, subcol: 0 }).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(42.0)));
        Ok(())
    }

    #[test]
    fn sync_canvas_viewport_preserves_fractional_pixels_per_point() -> Result<(), String> {
        let (mut app, win_id) = native_app_with_session(Session::new())?;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        app.sync_canvas_viewport(win_id, rect, 0.75);
        let vp = app.runtime.window(win_id).map_err(|e| e.to_string())?.viewport();
        assert!((vp.scale_factor - 0.75).abs() < 0.001, "scale_factor must retain 0.75, got {}", vp.scale_factor);
        assert_eq!(vp.physical_width_px(), 600);
        assert_eq!(vp.physical_height_px(), 450);
        Ok(())
    }
}

#![forbid(unsafe_code)]

//! Native OS file dialog adapter, file-command routing, save/conflict resolution, and file drag-and-drop.

use std::path::PathBuf;

use curvebook_ui_egui::egui_shell::{PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, i18n, notice_key_for_command};
use eframe::egui;

use super::{CurveBookNativeApp, PendingPostSaveAction};
use crate::desktop_host::{
    DesktopHostEvent, DesktopWindowId, NativeFileDialogAdapter, NativeFileDialogKind, NativeFileDialogRequest,
    menu_action_triggers_native_file_dialog,
};

/// Production OS file-dialog backend powered by [`rfd::FileDialog`].
#[derive(Debug, Default)]
pub struct RfdNativeFileDialogAdapter;

impl NativeFileDialogAdapter for RfdNativeFileDialogAdapter {
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
        let _hang_pause = crate::hang_watch::global_hang_beacon().pause_guard();
        let mut dialog = rfd::FileDialog::new();
        if !request.extensions.is_empty() && request.kind != NativeFileDialogKind::PickFolder {
            let ext_refs: Vec<&str> = request.extensions.iter().map(String::as_str).collect();
            dialog = dialog.add_filter(&request.filter_label, &ext_refs);
        }
        if let Some(ref dir) = request.initial_directory {
            dialog = dialog.set_directory(dir);
        }
        if let Some(ref name) = request.default_file_name
            && request.kind == NativeFileDialogKind::SaveFile
        {
            dialog = dialog.set_file_name(name);
        }
        Ok(match request.kind {
            NativeFileDialogKind::OpenFile => dialog.pick_file(),
            NativeFileDialogKind::PickFolder => dialog.pick_folder(),
            NativeFileDialogKind::SaveFile => dialog.save_file(),
        })
    }
}

fn has_non_null_field(params: &serde_json::Value, key: &str) -> bool {
    params.get(key).is_some_and(|v| !v.is_null())
}

pub(crate) fn should_bypass_native_file_picker(command_id: &str, params: &serde_json::Value) -> bool {
    match command_id {
        "project.merge" => has_non_null_field(params, "bytes_base64"),
        "project.exportPzfx" | "project.exportPrism" => {
            has_non_null_field(params, "path") || params.get("return_bytes").and_then(serde_json::Value::as_bool) == Some(true)
        }
        "project.instantiateTemplate" => {
            has_non_null_field(params, "bytes_base64") || (has_non_null_field(params, "path") && !has_non_null_field(params, "new_window"))
        }
        "graph.insertImage" | "layout.insertImage" => {
            has_non_null_field(params, "path") || has_non_null_field(params, "bytes_base64") || has_non_null_field(params, "asset_id")
        }
        "table.importCsv" => has_non_null_field(params, "path") || has_non_null_field(params, "csv"),
        "table.importXlsx" => {
            (has_non_null_field(params, "path") && !has_non_null_field(params, "merge") && !has_non_null_field(params, "new_window"))
                || has_non_null_field(params, "bytes_base64")
                || has_non_null_field(params, "bytes")
        }
        "table.importPrism" | "table.importPzfx" => {
            (has_non_null_field(params, "path") && !has_non_null_field(params, "merge") && !has_non_null_field(params, "new_window"))
                || has_non_null_field(params, "bytes_base64")
                || has_non_null_field(params, "xml")
        }
        "project.saveTemplate" => has_non_null_field(params, "path"),
        _ if crate::desktop_host::DesktopHostRuntime::is_native_export_command(command_id) => has_non_null_field(params, "path"),
        _ => false,
    }
}

impl CurveBookNativeApp {
    pub(super) fn apply_egui_unsaved_close_action(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        action: curvebook_ui_egui::egui_shell::app_modals::UnsavedCloseAction,
        prompt_context: Option<curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext>,
    ) {
        use curvebook_ui_egui::egui_shell::app_modals::{UnsavedChangesPromptContext, UnsavedCloseAction};
        if matches!(
            prompt_context,
            Some(
                UnsavedChangesPromptContext::ImportDataOpenAsNewProject
                    | UnsavedChangesPromptContext::NewProject
                    | UnsavedChangesPromptContext::OpenExample { .. }
                    | UnsavedChangesPromptContext::InstantiateTemplate
            )
        ) {
            if action == UnsavedCloseAction::Save {
                match self.handle_native_save(window_id, false) {
                    Ok(()) => {
                        self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("project.save")));
                        let still_dirty = self.runtime.window(window_id).map(|w| w.has_unsaved_changes()).unwrap_or(false);
                        let conflict_open =
                            self.runtime.window(window_id).is_ok_and(|w| w.app().egui_views.app_modals.write_conflict_prompt.is_some());
                        if conflict_open {
                            if let Some(prompt_ctx) = prompt_context {
                                self.lifecycle.pending_post_save_action = Some((window_id, PendingPostSaveAction::UnsavedPrompt(prompt_ctx)));
                            }
                        } else if !still_dirty {
                            self.resume_unsaved_prompt_context(window_id, prompt_context);
                        } else if matches!(prompt_context, Some(UnsavedChangesPromptContext::InstantiateTemplate))
                            && let Ok(win) = self.runtime.window_mut(window_id)
                        {
                            // User cancelled the native Save As dialog; drop queued template instantiation (`CB-1864`).
                            win.app_mut().egui_views.app_modals.pending_template_params = None;
                        }
                    }
                    Err(err) => {
                        self.set_window_host_error(window_id, &err, Some(NoticeKey::Operation(String::from("project.save"))));
                    }
                }
            }
            return;
        }
        if matches!(prompt_context, Some(UnsavedChangesPromptContext::RecoveryLockLost)) {
            match action {
                UnsavedCloseAction::Save => match self.handle_native_save(window_id, true) {
                    Ok(()) => self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("project.save"))),
                    Err(err) => {
                        self.lifecycle.quit_in_progress = false;
                        self.set_window_host_error(window_id, &err, Some(NoticeKey::Operation(String::from("project.save"))));
                    }
                },
                UnsavedCloseAction::DontSave => match self.runtime.close_window_abandoning_journal(window_id) {
                    Ok(outcome) => self.apply_close_outcome(Some(ctx), &outcome),
                    Err(err) => {
                        self.lifecycle.quit_in_progress = false;
                        self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))));
                    }
                },
                UnsavedCloseAction::Cancel => {
                    self.lifecycle.close_dialog_open = false;
                    self.lifecycle.quit_in_progress = false;
                }
            }
            return;
        }
        match action {
            UnsavedCloseAction::Save => match self.handle_native_save(window_id, false) {
                Ok(()) => {
                    self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("project.save")));
                    let still_dirty = self.runtime.window(window_id).map(|w| w.has_unsaved_changes()).unwrap_or(false);
                    let conflict_open = self.runtime.window(window_id).is_ok_and(|w| w.app().egui_views.app_modals.write_conflict_prompt.is_some());
                    if conflict_open {
                        let quit = self.lifecycle.quit_in_progress;
                        self.lifecycle.pending_post_save_action = Some((window_id, PendingPostSaveAction::CloseWindow { quit_in_progress: quit }));
                    } else if still_dirty {
                        self.lifecycle.quit_in_progress = false;
                    } else {
                        self.resume_window_close_after_save(Some(ctx), window_id);
                    }
                }
                Err(err) => {
                    self.lifecycle.quit_in_progress = false;
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("project.save"))));
                }
            },
            UnsavedCloseAction::DontSave => match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id, force: true }) {
                Ok(outcome) => self.apply_close_outcome(Some(ctx), &outcome),
                Err(err) => self.report_close_failure(window_id, &err),
            },
            UnsavedCloseAction::Cancel => {
                self.lifecycle.close_dialog_open = false;
                self.lifecycle.quit_in_progress = false;
            }
        }
    }

    pub(crate) fn set_window_host_error(&mut self, window_id: DesktopWindowId, err: &crate::desktop_host::DesktopHostError, key: Option<NoticeKey>) {
        self.set_window_notice(window_id, NoticeSeverity::Error, err.to_string(), err.remediation(), key);
    }

    pub(super) fn try_handle_native_file_command_with_params(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &serde_json::Value,
    ) -> Option<Result<bool, crate::desktop_host::DesktopHostError>> {
        if !menu_action_triggers_native_file_dialog(command_id) {
            return None;
        }
        let outcome = match self.runtime.dispatch_native_file_command_with_params(window_id, command_id, params) {
            Ok(Some(outcome)) => outcome,
            Ok(None) => return None,
            Err(err) => return Some(Err(err)),
        };
        if outcome.opened_window_id.is_some() || self.active_window_id() != window_id {
            self.on_active_window_switched();
        }
        let completed = !outcome.action.starts_with("native_file_dialog.cancelled:");
        let target_window = outcome.opened_window_id.or(outcome.window_id).unwrap_or(window_id);
        if completed {
            let cmd_key = notice_key_for_command(command_id);
            if let Some(summary) = outcome.command_result.as_ref().and_then(|res| res.get("status_summary")).and_then(serde_json::Value::as_str) {
                let has_warnings = outcome
                    .command_result
                    .as_ref()
                    .and_then(|res| res.get("warnings_count"))
                    .and_then(serde_json::Value::as_u64)
                    .is_some_and(|n| n > 0)
                    || outcome
                        .command_result
                        .as_ref()
                        .and_then(|res| res.get("warnings"))
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|w| !w.is_empty());
                let severity = if has_warnings { NoticeSeverity::Warning } else { NoticeSeverity::Info };
                let already_published = self
                    .window_notice(target_window)
                    .is_some_and(|n| n.severity == severity && n.message == summary && n.key.as_ref() == Some(&cmd_key));
                if !already_published {
                    self.set_window_notice(target_window, severity, summary.to_owned(), None, Some(cmd_key));
                }
            } else if let Some(warnings) = outcome.command_result.as_ref().and_then(|res| res.get("warnings")).and_then(serde_json::Value::as_array) {
                let warning_lines: Vec<String> = warnings.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
                let banner = if curvebook_ui_egui::is_figure_export_command(command_id) {
                    curvebook_ui_egui::format_figure_export_warnings_banner(&warning_lines)
                } else {
                    format_table_export_warnings_banner(&warning_lines)
                };
                if let Some(warn_banner) = banner {
                    let key = if curvebook_ui_egui::is_figure_export_command(command_id) { NoticeKey::FigureExport } else { cmd_key.clone() };
                    let already_published = self
                        .window_notice(target_window)
                        .is_some_and(|n| n.severity == NoticeSeverity::Warning && n.message == warn_banner && n.key.as_ref() == Some(&key));
                    if !already_published {
                        self.set_window_notice(target_window, NoticeSeverity::Warning, warn_banner, None, Some(key));
                    }
                } else {
                    self.clear_window_notice_if_key(target_window, &cmd_key);
                }
            } else {
                self.clear_window_notice_if_key(target_window, &cmd_key);
            }
        }
        Some(Ok(completed))
    }

    pub(super) fn resume_unsaved_prompt_context(
        &mut self,
        window_id: DesktopWindowId,
        prompt_context: Option<curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext>,
    ) {
        use curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext;

        if let Ok(win) = self.runtime.window_mut(window_id) {
            let mut commit = PendingUiIntents::default();
            match prompt_context {
                Some(UnsavedChangesPromptContext::NewProject) => {
                    commit.push_engine("project.new", serde_json::json!({}));
                }
                Some(UnsavedChangesPromptContext::OpenExample { id: example_id, mode }) => {
                    commit.push(UiIntent::UiCommand {
                        command_id: String::from("ui.project.openExample"),
                        params: serde_json::json!({
                            "example_id": example_id.slug(),
                            "mode": mode.as_wire(),
                            "force": true,
                        }),
                    });
                }
                Some(UnsavedChangesPromptContext::InstantiateTemplate) => {
                    if let Some(params) = win.app_mut().egui_views.app_modals.pending_template_params.take() {
                        commit.push_engine("project.instantiateTemplate", params);
                    }
                }
                _ => {
                    commit.push(UiIntent::CommitImportDataPreview);
                }
            }
            if let Err(err) = win.commit_ui_intent_batch(&mut commit) {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::RecoveryJournal));
            }
        }
    }

    pub(super) fn resume_window_close_after_save(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) {
        match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id, force: false }) {
            Ok(outcome) => self.apply_close_outcome(ctx, &outcome),
            Err(err) => self.report_close_failure(window_id, &err),
        }
    }

    /// Report a close that failed. A lost recovery lock opens the dialog with its *Close Anyway*
    /// button, which the error text names; anything else is a notice.
    pub(super) fn report_close_failure(&mut self, window_id: DesktopWindowId, err: &crate::desktop_host::DesktopHostError) {
        self.lifecycle.quit_in_progress = false;
        if matches!(err, crate::desktop_host::DesktopHostError::RecoveryJournal(_)) {
            if let Ok(win) = self.runtime.window_mut(window_id) {
                let modals = &mut win.app_mut().egui_views.app_modals;
                modals.recovery_lock_lost_detail = Some(err.to_string());
                modals.unsaved_changes_context = curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext::RecoveryLockLost;
                modals.unsaved_changes_open = true;
            }
            self.lifecycle.close_dialog_open = true;
        } else {
            self.set_window_notice(window_id, NoticeSeverity::Error, err.to_string(), None, Some(NoticeKey::Operation(String::from("window.close"))));
        }
    }

    pub(super) fn clear_pending_post_save_action_for(&mut self, window_id: DesktopWindowId) {
        if self.lifecycle.pending_post_save_action.as_ref().is_some_and(|(wid, _)| *wid == window_id) {
            self.lifecycle.pending_post_save_action = None;
        }
    }

    pub(super) fn apply_egui_write_conflict_action(
        &mut self,
        ctx: Option<&egui::Context>,
        window_id: DesktopWindowId,
        action: curvebook_ui_egui::egui_shell::app_modals::WriteConflictAction,
        prompt: curvebook_ui_egui::egui_shell::app_modals::WriteConflictPrompt,
    ) {
        use curvebook_ui_egui::egui_shell::app_modals::WriteConflictAction;

        match action {
            WriteConflictAction::Cancel => {
                self.clear_pending_post_save_action_for(window_id);
                self.lifecycle.quit_in_progress = false;
            }
            WriteConflictAction::SaveAs => match self.handle_native_save(window_id, true) {
                Ok(()) => self.maybe_resume_pending_post_save_action(ctx, window_id),
                Err(err) => {
                    self.clear_pending_post_save_action_for(window_id);
                    self.lifecycle.quit_in_progress = false;
                    self.set_window_host_error(window_id, &err, Some(NoticeKey::Operation(String::from("project.save"))));
                }
            },
            WriteConflictAction::Overwrite => match self.runtime.dispatch_native_save_overwrite(window_id, PathBuf::from(&prompt.path)) {
                Ok(_) => self.maybe_resume_pending_post_save_action(ctx, window_id),
                Err(err) => {
                    self.clear_pending_post_save_action_for(window_id);
                    self.lifecycle.quit_in_progress = false;
                    self.set_window_host_error(window_id, &err, Some(NoticeKey::Operation(String::from("project.save"))));
                }
            },
        }
    }

    pub(super) fn apply_egui_recovery_prompt_action(
        &mut self,
        window_id: DesktopWindowId,
        action: curvebook_ui_egui::egui_shell::app_modals::RecoveryPromptAction,
    ) {
        use curvebook_ui_egui::egui_shell::app_modals::RecoveryPromptAction;

        let now_ms = crate::desktop_host::current_epoch_ms();
        match action {
            RecoveryPromptAction::Restore { id } => {
                let viewport = self
                    .runtime
                    .window(window_id)
                    .map(|w| w.viewport())
                    .unwrap_or_else(|_| curvebook_ui_egui::interaction::ViewportMetrics::new(1280.0, 800.0, 1.0));
                match self.runtime.restore_kept_recovery_work(window_id, &id, viewport, now_ms) {
                    Ok(new_id) => {
                        self.on_active_window_switched();
                        self.clear_window_notice_if_key(new_id, &NoticeKey::RecoveryJournal);
                    }
                    Err(err) => {
                        self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::RecoveryJournal));
                    }
                }
            }
            RecoveryPromptAction::Discard { id } => match self.runtime.discard_kept_recovery_work(window_id, &id, now_ms) {
                Ok(()) => self.clear_window_notice_if_key(window_id, &NoticeKey::RecoveryJournal),
                Err(err) => {
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::RecoveryJournal));
                }
            },
            RecoveryPromptAction::DiscardOlderThan30Days => {
                let _ = self.runtime.discard_kept_recovery_work_older_than(window_id, crate::desktop_host::MAX_KEPT_RECOVERY_AGE_MS, now_ms);
                self.clear_window_notice_if_key(window_id, &NoticeKey::RecoveryJournal);
            }
            // Answered inside the prompt; never handed to the host.
            RecoveryPromptAction::AskDiscard { .. } | RecoveryPromptAction::CancelDiscard => {}
            RecoveryPromptAction::Close => {
                self.runtime.dismiss_kept_recovery_prompt(window_id);
            }
        }
    }

    pub(super) fn maybe_resume_pending_post_save_action(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) {
        let conflict_open = self.runtime.window(window_id).is_ok_and(|w| w.app().egui_views.app_modals.write_conflict_prompt.is_some());
        if conflict_open {
            // Save As hit another write conflict; keep the pending action until resolved or cancelled.
            return;
        }
        let still_dirty = self.runtime.window(window_id).map(|w| w.has_unsaved_changes()).unwrap_or(true);
        let pending = if self.lifecycle.pending_post_save_action.as_ref().is_some_and(|(wid, _)| *wid == window_id) {
            self.lifecycle.pending_post_save_action.take().map(|(_, action)| action)
        } else {
            None
        };
        if still_dirty {
            self.lifecycle.quit_in_progress = false;
            return;
        }
        match pending {
            Some(PendingPostSaveAction::CloseWindow { quit_in_progress }) => {
                self.lifecycle.quit_in_progress = self.lifecycle.quit_in_progress || quit_in_progress;
                self.resume_window_close_after_save(ctx, window_id);
            }
            Some(PendingPostSaveAction::UnsavedPrompt(prompt_ctx)) => {
                self.resume_unsaved_prompt_context(window_id, Some(prompt_ctx));
            }
            None => {}
        }
    }

    pub(super) fn handle_native_save(&mut self, window_id: DesktopWindowId, force_dialog: bool) -> Result<(), crate::desktop_host::DesktopHostError> {
        let cmd = if force_dialog { "file.save_as" } else { "project.save" };
        let _ = self.runtime.dispatch_native_file_command(window_id, cmd)?;
        Ok(())
    }

    pub(super) fn dispatch_file_dnd(
        &mut self,
        window_id: DesktopWindowId,
        hovered: &[egui::HoveredFile],
        dropped: &[egui::DroppedFileHandle],
    ) -> bool {
        let mut acted = false;
        let modal_open_before = self.window_has_blocking_modal(window_id);
        let hovered_paths: Vec<PathBuf> = hovered.iter().filter_map(|f| f.path.clone()).collect();
        if !hovered.is_empty() && !modal_open_before {
            self.frame.hovered_paths_active = true;
            let _ = self.runtime.dispatch(DesktopHostEvent::FileHovered { window_id, paths: hovered_paths });
            acted = true;
        } else if self.frame.hovered_paths_active {
            self.frame.hovered_paths_active = false;
            let _ = self.runtime.dispatch(DesktopHostEvent::FileHoverCancelled { window_id });
            acted = true;
        }

        if dropped.is_empty() {
            return acted;
        }
        self.frame.hovered_paths_active = false;
        let _ = self.runtime.dispatch(DesktopHostEvent::FileHoverCancelled { window_id });
        if modal_open_before {
            let msg = {
                let locale = self.runtime.window(window_id).ok().map_or("en", |w| w.app().locale.as_str());
                format_dnd_blocked_notice(locale)
            };
            self.set_window_notice(window_id, NoticeSeverity::Error, msg, None, Some(NoticeKey::Operation(String::from("file.drop"))));
            return true;
        }

        acted = true;
        // Track the active drop target across a multi-file batch so dropping a project + CSV
        // routes follow-up files into the newly opened project window, join all errors rather than
        // overwriting earlier failures (`AUD-06-13`), and stop immediately if an earlier drop opens
        // a modal prompt so subsequent files are never imported behind an active modal (`GAP-07-04`).
        let mut target_window_id = window_id;
        let mut drop_errors: Vec<String> = Vec::new();
        let mut first_remediation: Option<String> = None;
        for (idx, file) in dropped.iter().enumerate() {
            if idx > 0 && self.window_has_blocking_modal(target_window_id) {
                let skipped: Vec<String> = dropped
                    .get(idx..)
                    .unwrap_or_default()
                    .iter()
                    .map(|f| f.path().file_name().and_then(|n| n.to_str()).map_or_else(|| f.path().display().to_string(), str::to_owned))
                    .collect();
                let locale = self.runtime.window(target_window_id).ok().map_or("en", |w| w.app().locale.as_str());
                drop_errors.push(format_dnd_skipped_notice(locale, &skipped));
                break;
            }
            if let Err(err) = self.flush_open_edits(None, target_window_id) {
                if !drop_errors.is_empty() {
                    drop_errors.push(err);
                }
                break;
            }
            match self.runtime.dispatch(DesktopHostEvent::FileDropped { window_id: target_window_id, path: file.path().to_path_buf() }) {
                Ok(outcome) => {
                    if let Some(opened_id) = outcome.opened_window_id {
                        target_window_id = opened_id;
                        self.on_active_window_switched();
                    }
                }
                Err(err) => {
                    if first_remediation.is_none() {
                        first_remediation = err.remediation();
                    }
                    drop_errors.push(err.to_string());
                }
            }
        }
        if !drop_errors.is_empty() {
            self.set_window_notice(
                target_window_id,
                NoticeSeverity::Error,
                drop_errors.join("; "),
                first_remediation,
                Some(NoticeKey::Operation(String::from("file.drop"))),
            );
        } else {
            self.clear_window_notice_if_key(target_window_id, &NoticeKey::Operation(String::from("file.drop")));
        }
        acted
    }

    pub(super) fn render_dnd_hover_overlay(&self, ui: &egui::Ui) {
        if !self.frame.hovered_paths_active || self.window_has_blocking_modal(self.active_window_id()) {
            return;
        }
        let ctx = ui.ctx();
        let rect = ctx.content_rect();
        let active_window = self.runtime.window(self.active_window_id()).ok();
        let hovered_names: Vec<String> = active_window
            .map(|w| w.hovered_files().iter().filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned)).collect())
            .unwrap_or_default();
        let locale = active_window.map_or("en", |w| w.app().locale.as_str());
        let detail = format_dnd_hover_overlay_detail(locale, &hovered_names);
        let tokens = active_window.map_or_else(Tokens::default, |w| Tokens::from_theme_spec(&w.app().theme, &w.app().locale));
        egui::Area::new(egui::Id::unique("desktop.dnd_hover_overlay")).order(egui::Order::Foreground).interactable(false).fixed_pos(rect.min).show(
            ctx,
            |area_ui| {
                area_ui.set_min_size(rect.size());
                let painter = area_ui.painter();
                painter.rect_filled(rect, 0.0, tokens.scrim);
                let card_rect = rect.shrink2(egui::vec2((rect.width() * 0.15).min(80.0), (rect.height() * 0.25).min(100.0)));
                painter.rect_filled(card_rect, 12.0, tokens.surface_card);
                painter.rect_stroke(card_rect, 12.0, egui::Stroke::new(2.0, tokens.accent), egui::StrokeKind::Inside);
                painter.text(card_rect.center(), egui::Align2::CENTER_CENTER, detail, egui::FontId::proportional(15.0), tokens.text_primary);
            },
        );
    }
}

pub(super) fn format_dnd_blocked_notice(locale: &str) -> String {
    i18n::tr(locale, "dnd.blocked_by_dialog").to_owned()
}

pub(super) fn format_dnd_skipped_notice(locale: &str, skipped: &[String]) -> String {
    i18n::tr(locale, "dnd.skipped_while_import_open").replace("{files}", &skipped.join(", "))
}

pub(super) fn format_dnd_hover_overlay_detail(locale: &str, hovered_names: &[String]) -> String {
    if hovered_names.is_empty() {
        i18n::tr(locale, "dnd.hover_default").to_owned()
    } else {
        i18n::tr(locale, "dnd.hover_named").replace("{files}", &hovered_names.join(", "))
    }
}

pub(super) fn format_table_export_warnings_banner(warnings: &[String]) -> Option<String> {
    let cleaned: Vec<String> = warnings
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.replace("excluded_flags_dropped: ", "")
                .replace("with excluded_mode `blank`", "as blank fields")
                .replace("with excluded_mode `plain_value`", "as plain values")
                .replace("with excluded_mode `marked`", "with exclusion markers")
        })
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    Some(format!("Table exported with {} warning(s): {}", cleaned.len(), cleaned.join("; ")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        format_dnd_blocked_notice, format_dnd_hover_overlay_detail, format_dnd_skipped_notice, format_table_export_warnings_banner,
        should_bypass_native_file_picker,
    };

    #[test]
    fn dnd_overlay_and_notice_strings_localize_and_substitute_file_names() {
        let en_blocked = format_dnd_blocked_notice("en");
        let de_blocked = format_dnd_blocked_notice("de");
        let fr_blocked = format_dnd_blocked_notice("fr");
        assert_eq!(en_blocked, "Cannot drop files while a dialog is open. Close or finish the current dialog first.");
        assert_ne!(de_blocked, en_blocked);
        assert_ne!(fr_blocked, en_blocked);
        assert!(!de_blocked.is_empty() && !fr_blocked.is_empty());

        let en_default = format_dnd_hover_overlay_detail("en", &[]);
        let de_default = format_dnd_hover_overlay_detail("de-DE", &[]);
        assert_eq!(en_default, "Drop .curvebook, .cbtemplate, .pzfx, .prism, .xlsx, .csv, or .tsv files to open or import");
        assert_ne!(de_default, en_default);
        assert!(de_default.contains(".curvebook") && de_default.contains(".pzfx") && de_default.contains(".tsv"));

        let files = vec![String::from("assay.csv"), String::from("plate.xlsx")];
        let en_named = format_dnd_hover_overlay_detail("en", &files);
        let de_named = format_dnd_hover_overlay_detail("de", &files);
        let fr_named = format_dnd_hover_overlay_detail("fr", &files);
        assert_eq!(en_named, "Drop to open or import: assay.csv, plate.xlsx");
        assert_ne!(de_named, en_named);
        assert_ne!(fr_named, en_named);
        assert!(de_named.contains("assay.csv, plate.xlsx") && !de_named.contains("{files}"));
        assert!(fr_named.contains("assay.csv, plate.xlsx") && !fr_named.contains("{files}"));

        let en_skipped = format_dnd_skipped_notice("en", &files);
        let de_skipped = format_dnd_skipped_notice("de", &files);
        let fr_skipped = format_dnd_skipped_notice("fr", &files);
        assert_eq!(en_skipped, "Skipped assay.csv, plate.xlsx while an import dialog is open; finish the dialog before dropping additional files.");
        assert_ne!(de_skipped, en_skipped);
        assert_ne!(fr_skipped, en_skipped);
        assert!(de_skipped.contains("assay.csv, plate.xlsx") && !de_skipped.contains("{files}"));
        assert!(fr_skipped.contains("assay.csv, plate.xlsx") && !fr_skipped.contains("{files}"));
    }

    #[test]
    fn table_export_warning_banner_uses_plain_language_without_internal_codes() {
        let msg = format_table_export_warnings_banner(&[String::from(
            "results.csv: excluded_flags_dropped: 2 excluded cell(s) exported with excluded_mode `blank`; exclusion flags are not embedded in the output",
        )])
        .expect("banner");
        assert!(msg.starts_with("Table exported with 1 warning(s):"), "{msg}");
        assert!(!msg.contains("Figure exported with"), "{msg}");
        assert!(!msg.contains("excluded_flags_dropped"), "{msg}");
        assert!(!msg.contains("excluded_mode"), "{msg}");
        assert!(msg.contains("as blank fields"), "{msg}");
    }

    #[test]
    fn native_export_commands_including_ooxml_bypass_picker_when_path_present() {
        for cmd in [
            "export.svg",
            "file.export_svg",
            "export.pdf",
            "file.export_pdf",
            "export.png",
            "file.export_png",
            "export.tiff",
            "export.jpg",
            "graph.exportSvg",
            "graph.exportPdf",
            "graph.exportPng",
            "graph.exportEmf",
            "layout.exportEmf",
            "table.exportCsv",
            "analysis.exportJson",
            "analysis.exportCsv",
            "result.generateReport",
            "export.pptx",
            "export.docx",
        ] {
            assert!(should_bypass_native_file_picker(cmd, &json!({ "path": "/tmp/out.bin" })), "`{cmd}` must bypass picker when path is set");
            assert!(!should_bypass_native_file_picker(cmd, &json!({})), "`{cmd}` must open picker when path is omitted");
        }
    }

    #[test]
    fn pzfx_and_prism_export_bypass_picker_only_when_return_bytes_is_true_or_path_present() {
        for cmd in ["project.exportPzfx", "project.exportPrism"] {
            assert!(!should_bypass_native_file_picker(cmd, &json!({})), "`{cmd}` without path/return_bytes must open picker");
            assert!(
                !should_bypass_native_file_picker(cmd, &json!({ "return_bytes": false })),
                "`{cmd}` with return_bytes=false and no path must open picker"
            );
            assert!(should_bypass_native_file_picker(cmd, &json!({ "return_bytes": true })), "`{cmd}` with return_bytes=true must bypass picker");
            assert!(
                should_bypass_native_file_picker(cmd, &json!({ "path": "/tmp/out.pzfx", "return_bytes": false })),
                "`{cmd}` with explicit path must bypass picker"
            );
        }
    }
}

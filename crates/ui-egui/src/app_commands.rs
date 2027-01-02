//! [`UiApp`] construction, command execution, rollback snapshots, and session synchronization.

use curvebook_doc::{SheetId, SheetSection};
use curvebook_engine::{CommandOutcome, EngineError, Session};
use curvebook_palette::CanvasPreviewFilter;
use curvebook_tools::{Cursor, GridVisibleWindow};

use crate::control_io::{ControlLoopAction, handle_control_line_with_action};
use crate::dialogs_canvas::{CanvasDialogState, NoticeKey, NoticeSeverity, SplitWorkspaceState};
use crate::error::UiError;
use crate::grid_view::GridViewState;
use crate::headless_render::{HeadlessEguiCtxSlot, ScreenshotEguiSlot};
use crate::interaction::{InlineEditorState, InteractionControllerState, UiEventOutcome, UiInputEvent, ViewportMetrics};
use crate::shell_state::{
    BackgroundCommandCommit, BatchUndoTracker, EqIgnore, ImportWarningsState, MutationCounter, QuickStatsSyncKey, UiApp, UiAppRollbackSnapshot,
    UiShellState, UrlOpenerSlot, format_figure_export_warnings_banner, format_pzfx_export_status_summary, is_figure_export_command,
};
use crate::workspace_nav::WorkspaceNavState;
use crate::workspace_prefs::RecentItemsPreferences;
use crate::{dialogs_canvas, egui_shell, interaction, power_wizard};

impl UiApp {
    /// Construct a new UI application facade with an empty project session.
    #[must_use]
    pub fn new() -> Self {
        Self::from_session(Session::new())
    }

    /// Construct a UI application facade wrapping an existing [`Session`].
    #[must_use]
    pub fn from_session(session: Session) -> Self {
        curvebook_ui_kit::frame_meta::register_command_action_rank_resolver(crate::menus::default_command_action_rank);
        let mut app = Self {
            session,
            shell: Box::default(),
            url_opener: UrlOpenerSlot::default(),
            allow_live_os_print_dialog: false,
            headless_egui: HeadlessEguiCtxSlot::default(),
            screenshot_egui: ScreenshotEguiSlot::default(),
            batch_undo_log: None,
            recent_items: RecentItemsPreferences::default(),
            last_quick_stats_key: EqIgnore::default(),
            copied_graph_style: None,
            external_link_watch: crate::shell_state::EqIgnore(crate::shell_state::ExternalLinkWatchState::default()),
        };
        app.shell.grid.apply_locale_preset(&app.shell.locale_preset);
        app.sync_views();
        app
    }

    /// Saved user default [`curvebook_doc::DescriptiveSpec`] applied to new Descriptive Statistics
    /// analyses and persisted in `preferences.json` (`R19.1`).
    #[must_use]
    pub fn saved_descriptive_default(&self) -> Option<&curvebook_doc::DescriptiveSpec> {
        self.canvas_dialogs.saved_descriptive_default.as_ref()
    }

    /// Update (or clear with `None`) the user's persisted default [`curvebook_doc::DescriptiveSpec`],
    /// syncing the `Analyze Data...` dialog and `egui_shell` modal saved-default state cleanly.
    pub fn set_saved_descriptive_default(&mut self, spec: Option<curvebook_doc::DescriptiveSpec>) {
        let normalized = spec.filter(|s| !s.normality_only).map(|mut s| {
            s.save_as_default = false;
            if s.significant_digits.is_some_and(|d| !(1..=15).contains(&d)) {
                s.significant_digits = None;
            }
            s
        });
        if let Some(ref saved) = normalized {
            self.canvas_dialogs.analyze.apply_saved_descriptive_default(saved);
        }
        {
            self.egui_views
                .stats_modals
                .saved_defaults
                .retain(|existing| !matches!(existing.kind, curvebook_doc::AnalysisKind::DescriptiveStats(ref d) if !d.normality_only));
            if let Some(ref saved) = normalized
                && let Ok(tpl) = curvebook_doc::AnalysisSpec::new(
                    "default-descriptive",
                    "default-source",
                    curvebook_doc::AnalysisKind::DescriptiveStats(saved.clone()),
                )
            {
                self.egui_views.stats_modals.saved_defaults.push(tpl);
            }
        }
        self.canvas_dialogs.saved_descriptive_default = normalized;
    }

    /// Return the user's persisted default [`dialogs_canvas::ExportFigureState`], if saved (`R10.33`).
    #[must_use]
    pub fn saved_export_figure_default(&self) -> Option<&dialogs_canvas::ExportFigureState> {
        self.canvas_dialogs.saved_export_figure_default.as_ref()
    }

    /// Update (or clear with `None`) the user's persisted default [`dialogs_canvas::ExportFigureState`] (`R10.33`).
    pub fn set_saved_export_figure_default(&mut self, state: Option<dialogs_canvas::ExportFigureState>) {
        if let Some(ref saved) = state {
            self.canvas_dialogs.export_figure = saved.clone();
        }
        self.canvas_dialogs.saved_export_figure_default = state;
    }

    /// Return the user's persisted default [`dialogs_canvas::ImportWizardSavedPreset`], if saved (`R34.8`).
    #[must_use]
    pub fn saved_import_wizard_preset(&self) -> Option<&dialogs_canvas::ImportWizardSavedPreset> {
        self.canvas_dialogs.saved_import_wizard_preset.as_ref()
    }

    /// Update (or clear with `None`) the user's persisted default [`dialogs_canvas::ImportWizardSavedPreset`] (`R34.8`).
    pub fn set_saved_import_wizard_preset(&mut self, preset: Option<dialogs_canvas::ImportWizardSavedPreset>) {
        let sanitized = preset.map(|mut p| {
            if p.thousands_separator.conflicts_with_decimal(p.decimal_separator) {
                p.thousands_separator = dialogs_canvas::ImportThousandsSeparator::None;
            }
            p
        });
        self.egui_views.import_wizard.wizard.saved_preset.clone_from(&sanitized);
        self.canvas_dialogs.saved_import_wizard_preset = sanitized;
    }

    /// Clear both headless and offscreen screenshot `egui` caches so subsequent renders rebuild
    /// cleanly after rollback or session replacement (`CB-872`).
    pub(crate) fn clear_offscreen_caches(&self) {
        self.headless_egui.clear();
        self.screenshot_egui.clear();
    }

    /// Capture only the UI shell fields (excluding `Session` and its undo history) for lightweight rollback.
    pub(crate) fn snapshot_ui_shell(&self) -> Box<UiShellState> {
        self.shell.clone()
    }

    /// Capture a full rollback snapshot of [`UiApp`] (including [`Session`], undo/redo history,
    /// `mutation_seq`, `batch_undo_log`, `recent_items`, and all UI shell state) so a host-level
    /// commit + journal write can roll back atomically on failure (`R17.11`).
    #[must_use]
    pub fn snapshot_for_rollback(&self) -> UiAppRollbackSnapshot {
        UiAppRollbackSnapshot {
            session: self.session.clone(),
            shell: self.snapshot_ui_shell(),
            batch_undo_log: self.batch_undo_log.clone(),
            recent_items: self.recent_items.clone(),
        }
    }

    /// Restore [`UiApp`] to a previously captured [`UiAppRollbackSnapshot`], resetting offscreen
    /// egui caches and syncing views.
    pub fn restore_rollback_snapshot(&mut self, snap: UiAppRollbackSnapshot) {
        self.session = snap.session;
        self.batch_undo_log = snap.batch_undo_log;
        self.recent_items = snap.recent_items;
        self.restore_ui_shell(snap.shell);
    }

    /// Restore UI shell fields captured by [`Self::snapshot_ui_shell`] without disturbing `Session`.
    pub(crate) fn restore_ui_shell(&mut self, snap: Box<UiShellState>) {
        self.shell = snap;
        self.clear_offscreen_caches();
        self.sync_views();
    }

    /// Pre-execute hook shared by every `UiApp` engine entry point: commit buffered info-notes
    /// and valid open inline info-constant edits first, so saves, exports, sheet switches, undo
    /// and reads see what the user typed (`CB-1004`, `CB-1154`, `CB-1867`).
    fn flush_info_notes_before(&mut self, command_id: &str) {
        if command_id != "info.setNote" {
            interaction::flush_pending_info_notes(self, false);
        }
        if !matches!(
            command_id,
            "info.setConstant" | "project.new" | "file.new" | "project.open" | "project.restoreCheckpoint" | "edit.undo" | "edit.redo"
        ) {
            // Leaving the sheet closes the editor; any other command may arrive while the user is
            // still typing, so the editor stays open with what was typed so far.
            let leaves_sheet = command_id == "sheet.select";
            let doc = self.session.document();
            let views = &mut self.shell.egui_views;
            let take_params = |view: &mut egui_shell::info_view::InfoViewEguiState| {
                let params = view.take_valid_constant_commit_params(doc, &self.shell.locale_preset)?;
                if leaves_sheet {
                    view.clear_constant_edit_state()
                } else {
                    view.rebase_constant_draft()
                }
                Some(params)
            };
            let primary_params = take_params(&mut views.info_view);
            let secondary_params = take_params(&mut views.center_stage.secondary_info_view);
            for params in primary_params.into_iter().chain(secondary_params) {
                let _ = Self::record_session_cmd_on(
                    &mut self.session,
                    self.batch_undo_log.as_mut(),
                    &mut self.shell.mutation_seq,
                    "info.setConstant",
                    |session| session.execute_as_ui("info.setConstant", params),
                );
            }
        }
    }

    fn record_session_cmd_on(
        session: &mut Session,
        mut tracker: Option<&mut BatchUndoTracker>,
        mutation_seq: &mut MutationCounter,
        command_id: &str,
        op: impl FnOnce(&mut Session) -> Result<CommandOutcome, EngineError>,
    ) -> Result<CommandOutcome, EngineError> {
        let had_fallback_before = tracker.as_deref().map(|t| t.fallback_session.is_some());
        if let Some(t) = tracker.as_deref_mut() {
            let is_undo_or_redo = matches!(command_id, "edit.undo" | "edit.redo");
            let may_mutate = is_undo_or_redo
                || curvebook_engine::cmd::registry()
                    .get(command_id)
                    .is_some_and(|spec| spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT));
            let force_fallback = may_mutate
                || (t.baseline_dirty && command_id == "project.save")
                || (t.net_batch_depth < 0 && !is_undo_or_redo)
                || session.undo_depth() >= curvebook_engine::MAX_UNDO_ENTRIES;
            t.capture_fallback_baseline_before(session, force_fallback);
        }
        let outcome = match op(session) {
            Ok(outcome) => outcome,
            Err(err) => {
                if had_fallback_before == Some(false)
                    && let Some(t) = tracker
                {
                    t.fallback_session = None;
                }
                return Err(err);
            }
        };
        if outcome.mutated {
            mutation_seq.0 = mutation_seq.0.wrapping_add(1);
        }
        if let Some(t) = tracker
            && t.fallback_session.is_none()
        {
            if command_id == "edit.undo" {
                if outcome.mutated {
                    t.net_batch_depth -= 1;
                }
            } else if outcome.mutated {
                t.net_batch_depth += 1;
            }
        }
        Ok(outcome)
    }

    pub(crate) fn execute_atomic_group<T, E>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, E>) -> Result<T, E> {
        let baseline_session = self.session.clone();
        let mut baseline_tracker = self.batch_undo_log.clone();
        let baseline_seq = self.mutation_seq;
        match f(self) {
            Ok(val) => {
                let had_fallback_before = baseline_tracker.as_ref().map(|t| t.fallback_session.is_some());
                if let Some(t) = baseline_tracker.as_mut() {
                    t.capture_fallback_baseline_before(&baseline_session, true);
                }
                let mutated = self.session.collapse_atomic_group(baseline_session);
                self.batch_undo_log = baseline_tracker;
                if mutated {
                    self.mutation_seq.0 = baseline_seq.0.wrapping_add(1);
                    if let Some(t) = self.batch_undo_log.as_mut()
                        && t.fallback_session.is_none()
                    {
                        t.net_batch_depth += 1;
                    }
                } else {
                    if had_fallback_before == Some(false)
                        && let Some(t) = self.batch_undo_log.as_mut()
                    {
                        t.fallback_session = None;
                    }
                    self.mutation_seq = baseline_seq;
                }
                Ok(val)
            }
            Err(err) => {
                self.session = baseline_session;
                self.batch_undo_log = baseline_tracker;
                self.mutation_seq = baseline_seq;
                self.sync_views();
                Err(err)
            }
        }
    }

    pub(crate) fn execute_session_ui_cmd(&mut self, command_id: &str, params: serde_json::Value) -> Result<CommandOutcome, EngineError> {
        self.flush_info_notes_before(command_id);
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                session.execute_as_ui(command_id, params)
            })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, prev_rt_expanded, outcome))
    }

    pub(crate) fn execute_session_typed_cmd(&mut self, cmd: curvebook_engine::EngineCommand) -> Result<CommandOutcome, EngineError> {
        let command_id = cmd.command_id();
        self.flush_info_notes_before(command_id);
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                session.execute_typed(cmd)
            })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, prev_rt_expanded, outcome))
    }

    pub(crate) fn execute_power_wizard_create(&mut self) -> Result<power_wizard::PowerWizardCreatedSheets, EngineError> {
        interaction::flush_pending_info_notes(self, false);
        let res = self.execute_atomic_group(|app| {
            let wizard = &mut app.shell.canvas_dialogs.power_wizard;
            let session = &mut app.session;
            let tracker = &mut app.batch_undo_log;
            let mutation_seq = &mut app.shell.mutation_seq;
            wizard.execute_create_with(&mut |cmd_id, params| {
                Self::record_session_cmd_on(session, tracker.as_mut(), mutation_seq, cmd_id, |s| s.execute_as_ui(cmd_id, params))
            })
        });
        if res.is_err() {
            self.canvas_dialogs.power_wizard.created_sheets = None;
        }
        res
    }

    /// Execute an internal UI command (`Caller::Ui`) and refresh UI navigator and selection state.
    pub fn execute_command(&mut self, command_id: &str, params: serde_json::Value) -> Result<CommandOutcome, EngineError> {
        self.execute_command_with_journal::<curvebook_format::MemoryJournalBackend>(None, command_id, params)
    }

    /// Execute an internal UI command (`Caller::Ui`), persisting mutating outcomes to `journal`
    /// atomically via [`Session::execute_and_record`] so `mutation_seq`, `batch_undo_log`, recent
    /// files, and views only advance when the journal write succeeds (`R17.11`).
    pub fn execute_command_with_journal<B: curvebook_format::JournalBackend>(
        &mut self,
        journal: Option<&mut curvebook_format::CrashRecoveryJournal<B>>,
        command_id: &str,
        params: serde_json::Value,
    ) -> Result<CommandOutcome, EngineError> {
        self.flush_info_notes_before(command_id);
        let recorded_path = matches!(command_id, "project.open" | "project.save" | "project.instantiateTemplate")
            .then(|| params.get("path").and_then(serde_json::Value::as_str).map(str::to_owned))
            .flatten();
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                match journal {
                    Some(j) => session.execute_and_record(j, command_id, params),
                    None => session.execute_as_ui(command_id, params),
                }
            })?;
        Ok(self.finish_ui_command_execution(command_id, recorded_path.as_deref(), true, prev_active, prev_rt_expanded, outcome))
    }

    /// Execute a typed [`curvebook_engine::EngineCommand`] (`Caller::Ui`) through the same UI
    /// bookkeeping path as [`Self::execute_command`] (batch undo log, `mutation_seq`, recent files,
    /// export/analysis status banners, and `sync_views`).
    pub fn execute_typed(&mut self, cmd: curvebook_engine::EngineCommand) -> Result<CommandOutcome, EngineError> {
        self.execute_typed_with_journal::<curvebook_format::MemoryJournalBackend>(None, cmd)
    }

    /// Execute a typed [`curvebook_engine::EngineCommand`] (`Caller::Ui`), persisting mutating
    /// outcomes to `journal` atomically via [`Session::execute_typed_and_record`] so
    /// `mutation_seq`, `batch_undo_log`, recent files, and views only advance when the journal
    /// write succeeds (`R17.11`).
    pub fn execute_typed_with_journal<B: curvebook_format::JournalBackend>(
        &mut self,
        journal: Option<&mut curvebook_format::CrashRecoveryJournal<B>>,
        cmd: curvebook_engine::EngineCommand,
    ) -> Result<CommandOutcome, EngineError> {
        let command_id = cmd.command_id();
        self.flush_info_notes_before(command_id);
        let recorded_path = match &cmd {
            curvebook_engine::EngineCommand::ProjectOpen(p) => p.path.clone(),
            curvebook_engine::EngineCommand::ProjectSave(p) => p.path.clone(),
            curvebook_engine::EngineCommand::ProjectInstantiateTemplate(p) => p.path.clone(),
            _ => None,
        };
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                match journal {
                    Some(j) => session.execute_typed_and_record(j, cmd),
                    None => session.execute_typed(cmd),
                }
            })?;
        Ok(self.finish_ui_command_execution(command_id, recorded_path.as_deref(), true, prev_active, prev_rt_expanded, outcome))
    }

    /// Commit a [`Session`] and [`CommandOutcome`] produced by a background desktop worker thread.
    ///
    /// Verifies that the live session has not diverged (`expected_mutation_seq` and
    /// `expected_session_id`, `CB-1255`), persists the completed command to `journal` (when
    /// attached) **before** updating the live session so journal I/O failures leave the document,
    /// undo history, and `mutation_seq` untouched (`R17.11`), preserves prior undo history when the
    /// worker was cloned without history (`CB-1288`), and runs the same post-command UI
    /// bookkeeping and side effects as synchronous intent execution.
    pub fn commit_background_command_outcome<B: curvebook_format::JournalBackend>(
        &mut self,
        journal: Option<&mut curvebook_format::CrashRecoveryJournal<B>>,
        commit: BackgroundCommandCommit<'_>,
    ) -> Result<CommandOutcome, EngineError> {
        let BackgroundCommandCommit { updated_session, expected_mutation_seq, expected_session_id, command_id, params, outcome, prev_active } =
            commit;
        if self.shell.mutation_seq.0 != expected_mutation_seq
            || self.session.session_id() != expected_session_id
            || (!updated_session.is_detached_history() && self.session.clean_epoch() != updated_session.clean_epoch())
        {
            return Err(EngineError::with_code(
                curvebook_doc::ErrorCode::Conflict,
                "Document changed while background operation was running; discarding stale result.",
            )
            .with_remediation("Re-run the operation against the updated document if needed."));
        }
        let mutated = outcome.mutated;
        let materialized_params = curvebook_engine::Session::materialize_journal_params(command_id, params, &outcome);
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        self.session.commit_worker_session_with_journal(updated_session, journal, command_id, &materialized_params, mutated)?;
        if mutated {
            *self.shell.mutation_seq = self.shell.mutation_seq.saturating_add(1);
        }
        let outcome = self.finish_ui_command_execution(command_id, None, true, prev_active.clone(), prev_rt_expanded, outcome);
        egui_shell::intents::finish_engine_intent_side_effects(self, command_id, &outcome, prev_active.as_ref());
        Ok(outcome)
    }

    /// Synchronize split-pane assignment and focus after `sheet.select` (`I3.6`).
    pub(crate) fn sync_split_after_sheet_select(&mut self, prev_active: Option<&SheetId>) {
        let doc = self.session.document();
        if let Some(active_id) = doc.active_sheet_id.clone() {
            let last_sec = self.egui_views.center_stage.focused_split_pane == egui_shell::center_stage::SplitPaneSlot::Secondary;
            if let Some(next_sec) = self.shell.split.on_navigator_select(doc, prev_active, &active_id, last_sec) {
                self.egui_views.center_stage.focused_split_pane =
                    if next_sec { egui_shell::center_stage::SplitPaneSlot::Secondary } else { egui_shell::center_stage::SplitPaneSlot::Primary };
            }
        } else {
            self.shell.split.sync_pin_invariants(doc);
        }
    }

    /// Reconcile `focused_split_pane` with `doc.active_sheet_id` after destructive sheet
    /// removal, undo/redo, or project reload so the visually focused pane never diverges (`F30`).
    fn reconcile_focused_split_pane(&mut self) {
        use egui_shell::center_stage::SplitPaneSlot;
        if !self.split.enabled {
            self.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
            return;
        }
        let doc = self.session.document();
        let (primary, secondary) = self.shell.split.resolve_pane_sheets(doc);
        let active = doc.active_sheet_id.as_ref();
        if active.is_some() && active == secondary.as_ref() && primary != secondary {
            self.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
        } else if active.is_some() && active == primary.as_ref() && primary != secondary {
            self.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
        } else if active.is_none() || (active != primary.as_ref() && active != secondary.as_ref()) {
            self.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
            if let Some(primary_id) = primary {
                let _ = self.session.execute_as_ui("sheet.select", serde_json::json!({ "sheet_id": primary_id.as_str() }));
                self.shell.split.sync_pin_invariants(self.session.document());
            }
        }
    }

    /// Open the Command Palette modal through the single canonical path:
    /// activates `ActiveDialog::CommandPalette`, syncs shortcut labels, optionally seeds
    /// `query`, and arms initial query-input focus (`Pitfall #37`).
    pub(crate) fn open_command_palette(&mut self, query: Option<String>) {
        self.canvas_dialogs.open_command_palette();
        self.shell.canvas_dialogs.command_palette.sync_shortcuts(&self.shell.shortcuts);
        if let Some(q) = query {
            self.canvas_dialogs.command_palette.query = q;
        }
        self.egui_views.command_palette.just_opened = true;
    }

    /// Close the Command Palette modal if open and clear transient focus/hover state (`Pitfall #34`).
    pub(crate) fn close_command_palette(&mut self) {
        if matches!(self.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::CommandPalette) {
            self.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::None;
        }
        self.egui_views.command_palette.just_opened = false;
        self.egui_views.command_palette.hovered_index = None;
    }

    /// Reset transient editor/modal drafts and reconcile split-pane pin invariants after a
    /// project switch, checkpoint restore, or undo/redo history jump.
    pub(crate) fn reset_ephemeral_project_state(&mut self) {
        self.egui_views.command_palette.just_opened = false;
        self.egui_views.command_palette.hovered_index = None;
        self.egui_views.info_view.reset_project_drafts();
        self.egui_views.center_stage.secondary_info_view.reset_project_drafts();
        self.egui_views.column_grid.clear_ephemeral_state();
        self.egui_views.center_stage.secondary_column_grid.clear_ephemeral_state();
        crate::grid_view::cancel_formula_bar(self);
        self.interaction.text_field_buffers.remove("formula_bar.input");
        let clear_canvas = |cv: &mut egui_shell::canvas_view::CanvasViewEguiState| {
            cv.inline_text_session = None;
            cv.inline_symbol_popover_open = false;
            cv.editing_textbox = None;
            cv.graph_context_menu = None;
            cv.layout_context_menu = None;
            cv.image_gesture = None;
            cv.layout_drag = None;
            cv.direct_label_drag = None;
            cv.dragging_user_guide = None;
            cv.annotation_drag_preview = None;
            cv.active_nudge = None;
            // Clear index-based canvas selection on undo/redo/restore so reordering objects never
            // leaves a different object selected (`CB-1846`).
            cv.selected_panel_index = None;
            cv.selected_graph_annotation = None;
            for vp in cv.sheet_viewports.values_mut() {
                vp.selected_panel_index = None;
                vp.selected_graph_annotation = None;
            }
        };
        clear_canvas(&mut self.egui_views.canvas_view);
        clear_canvas(&mut self.egui_views.center_stage.secondary_canvas_view);
        self.inline_editor = InlineEditorState::default();
        self.grid.tool.editing_buffer = None;
        self.grid.row_titles_collapsed_override = None;
        egui_shell::fit_modal::reset_session_drafts(&mut self.egui_views.fit_modal);
        self.egui_views.trailing_studio.graph_inspector.clear_saved_toggle_memory();
        self.egui_views.trailing_studio.buffered = Default::default();
        self.egui_views.trailing_studio.study_design.discard_draft();
        self.egui_views.trailing_studio.graph_inspector.live_caption = Default::default();
        self.egui_views.trailing_studio.layout.panel_size_draft = None;
        self.egui_views.app_modals.decimal_format_popover = None;
        self.egui_views.app_modals.insert_col_rows_popover = None;
        self.egui_views.top_chrome.preflight_popover_open = false;
        self.egui_views.top_chrome.preflight_sheet_id = None;
        self.shell.split.sync_pin_invariants(self.session.document());
        self.reconcile_focused_split_pane();
    }

    /// Arm the quiet, dismissible project-wide reopen stale/change rollup banner (and record
    /// a concise summary in `#459` notice history) when reopening a project with stale results
    /// or linked-source updates (`R36.10`, `DP6`). Strictly ephemeral session state.
    pub fn arm_reopen_rollup_if_needed(&mut self) {
        let rollup = egui_shell::status_footer::links::collect_project_reopen_rollup(self);
        if rollup.is_empty() {
            self.egui_views.center_stage.reopen_rollup_armed = false;
            self.egui_views.center_stage.reopen_rollup_dismissed = false;
        } else {
            self.egui_views.center_stage.reopen_rollup_armed = true;
            self.egui_views.center_stage.reopen_rollup_dismissed = false;
            let summary = rollup.format_summary(self.locale.as_str());
            if !summary.is_empty() {
                self.shell.canvas_dialogs.push_status_notice(summary);
            }
        }
    }

    /// Clear the project reopen rollup flags (e.g., on `project.new` / `file.new`).
    pub(crate) fn clear_reopen_rollup(&mut self) {
        self.egui_views.center_stage.reopen_rollup_armed = false;
        self.egui_views.center_stage.reopen_rollup_dismissed = false;
    }

    fn finish_ui_command_execution(
        &mut self,
        command_id: &str,
        recorded_path: Option<&str>,
        sync_views: bool,
        prev_active: Option<SheetId>,
        prev_rt_expanded: Option<bool>,
        outcome: CommandOutcome,
    ) -> CommandOutcome {
        if let Some(path) = recorded_path {
            self.record_recent_file(path);
        }
        if matches!(
            command_id,
            "project.new"
                | "file.new"
                | "project.open"
                | "project.openExample"
                | "project.restoreCheckpoint"
                | "project.instantiateTemplate"
                | "edit.undo"
                | "edit.redo"
        ) {
            self.reset_ephemeral_project_state();
        }
        if matches!(command_id, "project.open" | "project.restoreCheckpoint") {
            self.shell.appended_cluster_columns.clear();
            self.external_link_watch.0 = crate::shell_state::ExternalLinkWatchState::default();
            self.sync_external_link_baselines();
            self.arm_reopen_rollup_if_needed();
        } else if matches!(command_id, "project.new" | "file.new" | "project.openExample" | "project.instantiateTemplate") {
            self.shell.appended_cluster_columns.clear();
            self.clear_reopen_rollup();
            self.external_link_watch.0 = crate::shell_state::ExternalLinkWatchState::default();
        } else if matches!(command_id, "project.recalculate" | "table.importCsv" | "table.importXlsx" | "table.pasteLink" | "table.relinkSource") {
            self.sync_external_link_baselines();
        }
        self.surface_figure_export_warnings(command_id, &outcome.warnings);
        self.surface_pzfx_export_status(command_id, &outcome);
        self.surface_analysis_failure_status(command_id, &outcome);
        if command_id == "sheet.select" {
            self.nav.gallery.open = false;
            self.nav.welcome.open = false;
            self.egui_views.launcher_open = false;
            let new_active = self.session.document().active_sheet_id.as_ref();
            let fb_targets_new = new_active.is_some() && self.grid.formula_bar.target_sheet_id.as_ref() == new_active;
            if new_active != prev_active.as_ref() && self.grid.formula_bar.active && !fb_targets_new {
                crate::grid_view::cancel_formula_bar(self);
                self.interaction.text_field_buffers.remove("formula_bar.input");
            }
            self.sync_split_after_sheet_select(prev_active.as_ref());
        } else if command_id == "sheet.delete" {
            if self.grid.formula_bar.active {
                crate::grid_view::cancel_formula_bar(self);
                self.interaction.text_field_buffers.remove("formula_bar.input");
            }
            self.shell.split.sync_pin_invariants(self.session.document());
            self.reconcile_focused_split_pane();
        }
        let active_changed = self.session.document().active_sheet_id != prev_active;
        let new_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        if active_changed {
            let had_override = self.grid.row_titles_collapsed_override.take().is_some();
            if had_override || new_rt_expanded == Some(true) {
                self.egui_views.column_grid.row_titles_collapsed = false;
            }
        } else if matches!(command_id, "edit.undo" | "edit.redo")
            && let Some(new_exp) = new_rt_expanded
            && prev_rt_expanded != Some(new_exp)
        {
            self.grid.row_titles_collapsed_override = None;
            self.egui_views.column_grid.row_titles_collapsed = !new_exp;
        }
        if command_id == "table.setRowTitlesExpanded"
            && let Some(expanded) = outcome.payload.get("expanded").and_then(serde_json::Value::as_bool)
            && outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str)
                == self.session.document().active_sheet_id.as_ref().map(SheetId::as_str)
        {
            self.grid.row_titles_collapsed_override = None;
            self.egui_views.column_grid.row_titles_collapsed = !expanded;
        } else if command_id == "table.setColumnDesignHint"
            && outcome.payload.get("row_titles_expanded").and_then(serde_json::Value::as_bool) == Some(true)
            && outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str)
                == self.session.document().active_sheet_id.as_ref().map(SheetId::as_str)
        {
            self.grid.row_titles_collapsed_override = None;
            self.egui_views.column_grid.row_titles_collapsed = false;
        }
        if sync_views {
            self.sync_views();
        }
        outcome
    }

    /// Surface non-fatal warnings emitted by figure export commands into the per-window notice
    /// (and `figure_export_warning` when no desktop host toast is active; `GAP-06-02`, `R10.58`).
    ///
    /// A later figure export without warnings clears only the prior figure-export notice.
    pub fn surface_figure_export_warnings(&mut self, command_id: &str, warnings: &[String]) {
        if !is_figure_export_command(command_id) {
            return;
        }
        if let Some(banner) = format_figure_export_warnings_banner(warnings) {
            self.shell.canvas_dialogs.publish_figure_export_warning(banner, !self.shell.host_draws_status_toast);
        } else {
            self.canvas_dialogs.figure_export_warning = None;
            self.canvas_dialogs.clear_notice_if_key(&NoticeKey::FigureExport);
        }
    }

    /// Record post-export `.pzfx` / `.prism` counts and warnings in the per-window notice (§4.2, §6.3, `R10.58`).
    pub fn surface_pzfx_export_status(&mut self, command_id: &str, outcome: &CommandOutcome) {
        if !matches!(command_id, "project.exportPzfx" | "project.exportPrism") {
            return;
        }
        let path_opt = outcome.payload.get("path").and_then(serde_json::Value::as_str).map(std::path::Path::new);
        let summary = format_pzfx_export_status_summary(path_opt, &outcome.payload, &outcome.warnings);
        let severity = if outcome.warnings.is_empty() { NoticeSeverity::Info } else { NoticeSeverity::Warning };
        self.canvas_dialogs.publish_notice(severity, summary, None, Some(NoticeKey::Operation(String::from("project.export_interchange"))));
    }

    /// Surface non-blocking analysis failure notices (e.g. non-converged nonlinear regressions
    /// committed with `allow_failed: true`) into the per-window notice, and clear any stale failure
    /// notice for the same result sheet once a later recalculation succeeds (`R10.58`).
    pub fn surface_analysis_failure_status(&mut self, command_id: &str, outcome: &CommandOutcome) {
        if outcome.payload.get("analysis_failed").and_then(serde_json::Value::as_bool) == Some(true)
            && let Some(notice) = outcome.payload.get("failure_notice").and_then(serde_json::Value::as_str)
        {
            let key = outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str).map(|sid| NoticeKey::AnalysisSheet(sid.to_owned()));
            self.canvas_dialogs.publish_notice(NoticeSeverity::Error, notice.to_owned(), None, key);
            return;
        }
        if let Some(failed) = outcome.payload.get("failed_result_sheets").and_then(serde_json::Value::as_array)
            && let Some(first) = failed.first()
            && let Some(sid) = first.get("sheet_id").and_then(serde_json::Value::as_str)
        {
            let title = first.get("title").and_then(serde_json::Value::as_str).unwrap_or(sid);
            let msg = first.get("message").and_then(serde_json::Value::as_str).filter(|m| !m.trim().is_empty()).unwrap_or("analysis failed");
            let summary =
                if failed.len() > 1 { format!("{title}: {msg} (+{} more failed analyses)", failed.len() - 1) } else { format!("{title}: {msg}") };
            self.canvas_dialogs.publish_notice(NoticeSeverity::Error, summary, None, Some(NoticeKey::AnalysisSheet(sid.to_owned())));
            return;
        }
        if matches!(
            command_id,
            "analysis.run" | "analysis.add" | "fit.run" | "stats.run" | "transform.run" | "analysis.updateParams" | "analysis.retargetData"
        ) && let Some(sheet_id) = outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str)
        {
            self.canvas_dialogs.clear_notice_if_key(&NoticeKey::AnalysisSheet(sheet_id.to_owned()));
        }
    }

    /// Execute an external control-protocol command (`Caller::Control`).
    pub fn execute_control_command(&mut self, command_id: &str, params: serde_json::Value) -> Result<CommandOutcome, EngineError> {
        self.flush_info_notes_before(command_id);
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                session.execute_with_caller(command_id, params, curvebook_engine::Caller::Control, &cancelled)
            })?;
        Ok(self.finish_ui_command_execution(command_id, None, true, prev_active, prev_rt_expanded, outcome))
    }

    /// Process a single JSON-lines control-protocol request line and serialize the JSON reply.
    #[must_use]
    pub fn dispatch_control_line(&mut self, line: &str) -> String {
        self.dispatch_control_line_with_action(line).0
    }

    /// Process a single JSON-lines control request and return `(json_reply, loop_action)`.
    #[must_use]
    pub fn dispatch_control_line_with_action(&mut self, line: &str) -> (String, ControlLoopAction) {
        handle_control_line_with_action(self, line)
    }

    /// Dispatch a HiDPI interactive [`UiInputEvent`] through the interaction controller (`G6`, `M7`).
    ///
    /// # Errors
    /// Returns [`UiError`] when a triggered engine or UI command fails.
    pub fn dispatch_ui_event(&mut self, event: UiInputEvent, metrics: ViewportMetrics) -> Result<UiEventOutcome, UiError> {
        interaction::dispatch_ui_event(self, event, metrics)
    }

    /// Save the active [`ProjectDocument`](curvebook_doc::ProjectDocument) into `self.virtual_workspace` (`QOL-10`, in-memory).
    ///
    /// # Errors
    /// Returns [`UiError`] if serialization fails.
    pub fn save_to_virtual_workspace(&mut self, file_name: &str) -> Result<usize, UiError> {
        self.shell.virtual_workspace.save_project_archive(file_name, self.session.document()).map_err(UiError::VirtualWorkspace)
    }

    /// Load a `.curvebook` archive from `self.virtual_workspace` into the active [`Session`] (`QOL-10`).
    ///
    /// # Errors
    /// Returns [`UiError`] if the entry is missing or fails validation.
    pub fn load_from_virtual_workspace(&mut self, file_name: &str) -> Result<(), UiError> {
        let doc = self.virtual_workspace.open_project_archive(file_name).map_err(UiError::VirtualWorkspace)?;
        if let Some(tracker) = self.batch_undo_log.as_mut() {
            tracker.capture_fallback_baseline_before(&self.session, true);
        }
        let saved_batch_undo_log = self.batch_undo_log.take();
        self.replace_session_preserving_policies(Session::from_document(doc));
        self.batch_undo_log = saved_batch_undo_log;
        Ok(())
    }

    /// Replace the active [`Session`] (e.g. when loading a dropped project into an existing
    /// window) while preserving host security policies (`path_policy`, `human_path_only`), OS
    /// adapters (`clipboard_adapter`, `url_opener`, `egui_dispatch_hook`), and user preferences
    /// (`theme`, `locale`, `shortcuts`, `host_draws_menu_bar`, `rulers_visible`, and the
    /// default-handler tip's open count and threshold).
    pub fn replace_session_preserving_policies(&mut self, mut session: Session) {
        session.set_path_policy(self.session.path_policy().clone());

        let rulers_visible = self.canvas_dialogs.rulers_visible;
        let layout_prefs = self.workspace_layout_preferences();
        let saved_descriptive_default = self.saved_descriptive_default().cloned();
        let saved_export_figure_default = self.saved_export_figure_default().cloned();
        let saved_import_wizard_preset = self.saved_import_wizard_preset().cloned();
        let saved_stats_defaults = std::mem::take(&mut self.egui_views.stats_modals.saved_defaults);
        let external_scientific_open_count = self.egui_views.center_stage.external_scientific_open_count;
        let external_default_handler_tip_at_open = self.egui_views.center_stage.external_default_handler_tip_at_open;
        self.session = session;
        self.nav = WorkspaceNavState::default();
        self.grid = GridViewState::default();
        self.shell.grid.apply_locale_preset(&self.shell.locale_preset);
        self.grid.import.path_policy = self.session.path_policy().clone();
        self.canvas_dialogs = CanvasDialogState { rulers_visible, ..CanvasDialogState::default() };
        self.import_warnings = ImportWarningsState::default();
        self.split = SplitWorkspaceState::default();
        self.brushed_cell = None;
        self.brushed_points.clear();
        self.preview_filter = CanvasPreviewFilter::default();
        self.inline_editor = InlineEditorState::default();
        self.interaction = InteractionControllerState::default();
        self.hover_command_id = None;
        self.focus_widget_id = None;
        self.power_wizards_by_sheet.clear();
        {
            self.egui_views = egui_shell::EguiShellViewState::default();
            self.egui_views.stats_modals.saved_defaults = saved_stats_defaults;
            self.egui_views.center_stage.external_scientific_open_count = external_scientific_open_count;
            self.egui_views.center_stage.external_default_handler_tip_at_open = external_default_handler_tip_at_open;
        }
        self.apply_workspace_layout_preferences(layout_prefs);
        self.set_saved_descriptive_default(saved_descriptive_default);
        self.set_saved_export_figure_default(saved_export_figure_default);
        self.set_saved_import_wizard_preset(saved_import_wizard_preset);
        self.clear_offscreen_caches();
        self.batch_undo_log = None;
        self.shell.mutation_seq.0 = self.shell.mutation_seq.0.wrapping_add(1);
        self.sync_views();
    }

    /// Synchronize navigator entries, family pane links, and status-bar statistics from `Session`.
    pub fn sync_views(&mut self) {
        self.grid.import.path_policy = self.session.path_policy().clone();
        let doc = self.session.document();
        self.shell.grid.formula_bar.sync_with_document(doc);
        if !self.shell.grid.formula_bar.active && self.shell.focus_widget_id.as_deref() == Some("formula_bar.input") {
            self.shell.focus_widget_id = None;
        }
        self.shell.nav.sync_from_document(doc);
        self.shell.split.sync_pin_invariants(doc);
        let qs_key: QuickStatsSyncKey = (
            self.shell.mutation_seq.0,
            doc.active_sheet_id.clone(),
            self.shell.grid.selection_sheet_id().cloned(),
            self.shell.grid.tool.anchor,
            self.shell.grid.tool.active,
            self.shell.grid.selected_coords.len(),
            self.shell.grid.selected_coords.first().copied(),
            self.shell.grid.selected_coords.last().copied(),
            self.shell.grid.selected_ranges.clone(),
        );
        if self.last_quick_stats_key.0.as_ref() != Some(&qs_key) {
            self.shell.grid.refresh_selection_stats(doc);
            self.last_quick_stats_key.0 = Some(qs_key);
        }
        self.shell.egui_views.sync_kind_mru_with_document(doc);
        if let Some(NoticeKey::AnalysisSheet(sid)) = self.canvas_dialogs.active_notice().and_then(|n| n.key.as_ref()).cloned() {
            let still_failed = self
                .session
                .document()
                .result_sheet(&SheetId::new(sid.as_str()))
                .is_some_and(|rs| matches!(rs.status, curvebook_doc::ResultStatus::Failed { .. }));
            if !still_failed {
                self.canvas_dialogs.clear_notice_if_key(&NoticeKey::AnalysisSheet(sid));
            }
        }
    }

    /// Visible row/column slice when the active sheet is a data table.
    #[must_use]
    pub fn visible_grid_window(&self) -> Option<GridVisibleWindow> {
        self.grid.visible_window(self.session.document())
    }

    /// Active logical cursor determined by the currently selected sheet section and tool mode.
    #[must_use]
    pub fn active_cursor(&self) -> Cursor {
        let doc = self.session.document();
        match doc.active_sheet_id.as_ref().and_then(|id| doc.sheet_section(id)) {
            Some(SheetSection::Data | SheetSection::Analyses) => self.grid.tool.cursor(),
            Some(SheetSection::Graphs | SheetSection::Layouts) => self.canvas_dialogs.canvas.cursor(),
            Some(SheetSection::Info) | None => Cursor::Select,
        }
    }

    /// Serialize the active [`ResultSheet`](curvebook_doc::ResultSheet) selection (or active tab)
    /// into TSV and update internal clipboard state (`R15-GUI-32`).
    pub fn copy_active_result_selection_tsv(&mut self) -> Option<String> {
        let rs_id = crate::interaction::resolve_result_sheet_for_shortcut(self, false)?;
        let outcome = dialogs_canvas::copy_result_table_to_clipboard(self, rs_id.as_str(), false);
        outcome
            .handled
            .then_some(outcome.command_result)
            .flatten()
            .and_then(|val| val.get("copied_text").and_then(serde_json::Value::as_str).map(ToOwned::to_owned))
            .filter(|s| !s.is_empty())
    }

    pub(crate) fn execute_session_ui_cmd_with_journal<B: curvebook_format::JournalBackend>(
        &mut self,
        journal: &mut curvebook_format::CrashRecoveryJournal<B>,
        command_id: &str,
        params: serde_json::Value,
    ) -> Result<CommandOutcome, EngineError> {
        self.flush_info_notes_before(command_id);
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                session.execute_and_record(journal, command_id, params)
            })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, prev_rt_expanded, outcome))
    }

    pub(crate) fn execute_session_typed_cmd_with_journal<B: curvebook_format::JournalBackend>(
        &mut self,
        journal: &mut curvebook_format::CrashRecoveryJournal<B>,
        cmd: curvebook_engine::EngineCommand,
    ) -> Result<CommandOutcome, EngineError> {
        let command_id = cmd.command_id();
        self.flush_info_notes_before(command_id);
        let prev_active = self.session.document().active_sheet_id.clone();
        let prev_rt_expanded = active_sheet_persisted_row_titles_expanded(self.session.document());
        let outcome =
            Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.shell.mutation_seq, command_id, |session| {
                session.execute_typed_and_record(journal, cmd)
            })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, prev_rt_expanded, outcome))
    }

    /// Take the next pending buffered trailing-studio command using disjoint field borrows,
    /// avoiding a full [`curvebook_doc::ProjectDocument`] clone (`CB-344`).
    pub fn take_buffered_studio_command(&mut self, queued_only: bool) -> Option<(&'static str, serde_json::Value)> {
        let doc = self.session.document();
        if queued_only {
            self.shell.egui_views.trailing_studio.take_next_queued_buffered_command(doc)
        } else {
            self.shell.egui_views.trailing_studio.take_pending_buffered_command(doc)
        }
    }

    /// Take the commands that commit arrow-key nudges still waiting for their pause, so an undo,
    /// save or close that arrives first acts on what the user sees.
    pub fn take_pending_nudge_commands(&mut self) -> Vec<(String, serde_json::Value)> {
        egui_shell::canvas_view::take_pending_nudge_commands(self)
    }

    /// Prepare the active data sheet's clipboard selection as TSV using disjoint field borrows,
    /// avoiding a full [`curvebook_doc::ProjectDocument`] clone (`CB-344`).
    ///
    /// Returns `Ok(None)` when the active sheet is not a data sheet.
    ///
    /// # Errors
    /// Returns [`UiError`] if serializing the selected cells to TSV fails.
    pub fn prepare_active_data_sheet_clipboard_tsv(&self) -> Result<Option<String>, UiError> {
        let doc = self.session.document();
        let Some(sheet_id) = doc.active_sheet_id.as_ref() else {
            return Ok(None);
        };
        let Some(ds) = doc.data_sheet(sheet_id) else {
            return Ok(None);
        };
        let dec = self.locale_preset.decimal_separator;
        self.grid.prepare_clipboard_selection(ds, dec).map(|sel| Some(sel.tsv)).map_err(UiError::Clipboard)
    }
}

fn active_sheet_persisted_row_titles_expanded(doc: &curvebook_doc::ProjectDocument) -> Option<bool> {
    let id = doc.active_sheet_id.as_ref()?;
    let ds = doc.data_sheet(id)?;
    match &ds.archetype {
        curvebook_doc::TableArchetype::Xy(t) => Some(t.row_titles_expanded),
        curvebook_doc::TableArchetype::Column(t) => Some(t.row_titles_expanded),
        curvebook_doc::TableArchetype::Survival(t) => Some(t.row_titles_expanded),
        curvebook_doc::TableArchetype::MultipleVariables(t) => Some(t.row_titles_expanded),
        curvebook_doc::TableArchetype::Nested(t) => Some(t.row_titles_expanded),
        curvebook_doc::TableArchetype::Grouped(_)
        | curvebook_doc::TableArchetype::Contingency(_)
        | curvebook_doc::TableArchetype::PartsOfWhole(_) => Some(true),
    }
}

#[cfg(test)]
mod round3_split_and_ephemeral_tests {
    use curvebook_doc::SheetId;
    use serde_json::json;

    use crate::UiApp;
    use crate::egui_shell::center_stage::SplitPaneSlot;

    #[test]
    fn f30_f31_f32_delete_undo_reconcile_split_focus_and_reset_formula_and_secondary_info_drafts() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-a", "kind": "column", "cols": 2, "rows": 3 })).expect("ds-a");
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-b", "kind": "column", "cols": 2, "rows": 3 })).expect("ds-b");
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-c", "kind": "column", "cols": 2, "rows": 3 })).expect("ds-c");
        app.execute_command("info.create", json!({ "sheet_id": "info-1", "title": "Info 1" })).expect("info-1");
        app.execute_command("sheet.select", json!({ "sheet_id": "ds-b" })).expect("select ds-b");

        // Configure Split View `ds-a` (Primary) | `ds-b` (Secondary) with Secondary focused.
        app.split.enabled = true;
        app.split.primary_sheet_id = Some(SheetId::new("ds-a"));
        app.split.secondary_sheet_id = Some(SheetId::new("ds-b"));
        app.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;

        // F30a: deleting focused Secondary `ds-b` shifts active_sheet_id to Primary `ds-a`;
        // focused_split_pane MUST reconcile to Primary (not stay stale on Secondary showing `ds-c`).
        app.execute_command("sheet.delete", json!({ "sheet_id": "ds-b" })).expect("delete ds-b");
        let sec_after_del = app.egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
        assert_eq!(
            app.split.focused_pane_sheet(app.document(), sec_after_del),
            app.document().active_sheet_id,
            "F30: sheet.delete must keep focused_split_pane aligned with doc.active_sheet_id"
        );

        // F31 + F32: seed an open formula bar AND dirty secondary_info_view draft/selection,
        // then simulate undo (which triggers reset_ephemeral_project_state).
        app.grid.formula_bar.active = true;
        app.grid.formula_bar.target_sheet_id = Some(SheetId::new("ds-a"));
        app.grid.formula_bar.input = String::from("= [A] + 1");
        app.focus_widget_id = Some(String::from("formula_bar.input"));
        app.egui_views.center_stage.secondary_info_view.notes_draft = Some((SheetId::new("info-1"), String::from("stale draft")));
        app.egui_views.center_stage.secondary_info_view.notes_dirty = true;
        app.egui_views.center_stage.secondary_info_view.editing_key = Some(String::from("Batch"));
        app.egui_views.center_stage.secondary_info_view.select_row_for_sheet(&SheetId::new("info-1"), 0);

        // Put focused_split_pane intentionally out of sync on Secondary before undo (`F30b`).
        app.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
        app.execute_command("edit.undo", json!({})).expect("undo");

        let sec_after_undo = app.egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary;
        assert_eq!(
            app.split.focused_pane_sheet(app.document(), sec_after_undo),
            app.document().active_sheet_id,
            "F30: edit.undo must reconcile focused_split_pane with doc.active_sheet_id"
        );
        assert!(!app.grid.formula_bar.active, "F31: reset_ephemeral_project_state must cancel formula_bar");
        assert_ne!(app.focus_widget_id.as_deref(), Some("formula_bar.input"), "F31: formula_bar focus must clear");
        let sec_info = &app.egui_views.center_stage.secondary_info_view;
        assert!(sec_info.notes_draft.is_none() && !sec_info.notes_dirty, "F32: secondary_info_view notes draft must reset on undo");
        assert!(sec_info.editing_key.is_none(), "F32: secondary_info_view inline constant edit must reset on undo");
        assert!(sec_info.selected_row.is_none() && sec_info.selected_sheet_id.is_none(), "F32: secondary_info_view selection must reset on undo");

        // F31: sheet.select to a different sheet AND sheet.delete must also cancel an active formula bar.
        app.grid.formula_bar.active = true;
        app.grid.formula_bar.target_sheet_id = Some(SheetId::new("ds-a"));
        app.focus_widget_id = Some(String::from("formula_bar.input"));
        app.execute_command("sheet.select", json!({ "sheet_id": "ds-c" })).expect("select ds-c");
        assert!(!app.grid.formula_bar.active, "F31: sheet.select to another sheet must cancel formula_bar");
        assert_ne!(app.focus_widget_id.as_deref(), Some("formula_bar.input"));

        app.grid.formula_bar.active = true;
        app.grid.formula_bar.target_sheet_id = Some(SheetId::new("ds-c"));
        app.focus_widget_id = Some(String::from("formula_bar.input"));
        app.execute_command("sheet.delete", json!({ "sheet_id": "ds-c" })).expect("delete ds-c");
        assert!(!app.grid.formula_bar.active, "F31: sheet.delete must cancel formula_bar");
        assert_ne!(app.focus_widget_id.as_deref(), Some("formula_bar.input"));
    }
}

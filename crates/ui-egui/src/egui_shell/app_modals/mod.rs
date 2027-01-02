//! Application-level modals in `egui 0.37` (`R15.4`, `gui-layout-spec.md` §8.14):
//! conditional `Export Figure / Layout`, `Print`, `Unsaved Changes`, `About`,
//! `Find & Replace`, and 4-category `Preferences` (with pure-Rust conflict-checked
//! staged `Keyboard Shortcuts` editor and strict Beta language selector).

mod about_cite;
mod checkpoints;
mod data_export_dialogs;
mod decimal_format;
mod export_figure;
mod export_figure_pub_controls;
mod export_office;
pub(crate) mod external_links;
mod fill_series;
mod help_modals;
mod helpers;
mod import_dialogs;
mod insert_popover;
mod preferences;
mod preferences_shortcuts;
mod print;
mod recovery_prompt;
mod shell_actions;
mod unsaved_find;

use curvebook_palette::CanvasPreviewFilter;
use curvebook_render::TiffCompression;
use egui::Context;

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::menus::shortcuts::ShortcutRegistry;
use crate::theme::UiThemeMode;
use crate::workspace_nav::NavigatorNestingMode;

use super::inspect_bridge::ModalCaptureReport;
use super::unit_spinners::{ScrubUnitFieldState, ScrubUnitKind};
use super::{FrameInspectMeta, PendingUiIntents, Tokens};

pub(crate) use about_cite::render_about_modal;
pub use decimal_format::{DecimalFormatPopoverKind, DecimalFormatPopoverState, build_decimal_format_popover, render_decimal_format_popover};
pub(crate) use export_figure::{build_export_figure_commands, gallery_selected_renderable_ids};
pub use external_links::{
    AuthorizeExternalLinksState, RelinkExternalSourceState, build_authorize_external_links_modal, build_relink_external_source_modal,
    collect_unauthorized_external_links, is_external_link_authorized, resolve_external_link_display_path,
};
pub use fill_series::{FillSeriesModalState, FillSeriesTargetChoice, build_fill_series_modal};
pub use insert_popover::{InsertColRowsPopoverState, build_insert_col_or_rows_popover, render_insert_col_rows_popover};
pub(crate) use print::commit_print_dialog_ok_action;
pub use recovery_prompt::{LeftBehindRecoveryItem, RecoveryPromptAction, RecoveryPromptState};
pub use shell_actions::{ShellActionModal, build_recode_levels_modal, build_rename_sheet_modal, build_reorder_sheets_modal};

use about_cite::render_cite_modal;
use checkpoints::render_checkpoints_modal;
use data_export_dialogs::{render_csv_export_options_modal, render_data_only_export_confirm_modal, render_export_all_tables_existing_files_modal};
use export_figure::render_export_modal;
use export_office::{render_export_docx_modal, render_export_pptx_modal};
use import_dialogs::{ImportProjectModeSpec, render_import_project_mode_modal, render_import_warnings_modal};
use preferences::render_preferences_modal;
use print::render_print_modal;
use recovery_prompt::render_recovery_prompt_modal;
use shell_actions::render_shell_action_modal;
use unsaved_find::{render_find_replace_modal, render_unsaved_modal, render_write_conflict_modal};

/// Four active categories in the `Preferences` sidebar (`gui-layout-spec.md` §8.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PreferencesCategory {
    #[default]
    General,
    Appearance,
    Language,
    KeyboardShortcuts,
}

impl PreferencesCategory {
    pub const ALL: [Self; 4] = [Self::General, Self::Appearance, Self::Language, Self::KeyboardShortcuts];

    /// Stable machine slug for layout and test assertions.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Appearance => "appearance",
            Self::Language => "language",
            Self::KeyboardShortcuts => "keyboard_shortcuts",
        }
    }

    #[must_use]
    pub(super) const fn label_key(self) -> &'static str {
        match self {
            Self::General => "prefs.cat.general",
            Self::Appearance => "prefs.cat.appearance",
            Self::Language => "prefs.cat.language",
            Self::KeyboardShortcuts => "prefs.cat.shortcuts",
        }
    }
}

/// Resolution action chosen in the `Unsaved Changes` close confirmation modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsavedCloseAction {
    Save,
    DontSave,
    Cancel,
}

/// Caller context that triggered the shared `Unsaved Changes` guard modal (`R10.38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UnsavedChangesPromptContext {
    #[default]
    WindowClose,
    ImportDataOpenAsNewProject,
    NewProject,
    InstantiateTemplate,
    OpenExample {
        id: curvebook_engine::ExampleProjectId,
        mode: curvebook_engine::ExampleOpenMode,
    },
    RecoveryLockLost,
}

/// Typed write-conflict category surfaced when saving a project file (`R30.1`, `CB-179`, `CB-181`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WriteConflictKind {
    /// Target file on disk changed externally since it was opened or last saved; offers Save As or Overwrite.
    ExternalModification,
    /// Target file is marked read-only; offers Save As only (never silent overwrite).
    ReadOnlyTarget,
}

/// Resolution action chosen in the `Write Conflict` modal (`R30.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WriteConflictAction {
    /// Dismiss the conflict prompt without saving.
    Cancel,
    /// Save to a different path via the Save As dialog.
    SaveAs,
    /// Explicitly confirm overwriting an externally modified file on disk.
    Overwrite,
}

/// Active `Write Conflict` modal state surfaced by the desktop host (`R30.1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteConflictPrompt {
    pub kind: WriteConflictKind,
    pub path: String,
    pub message: String,
}

/// Snapshot of live preferences captured on modal open so `Cancel` / `Escape` reverts live previews.
#[derive(Debug, Clone, PartialEq)]
pub struct PreferencesSnapshot {
    pub locale: String,
    pub theme_mode: UiThemeMode,
    pub ui_scale: f32,
    pub nesting_mode: NavigatorNestingMode,
    pub preview_filter: CanvasPreviewFilter,
    pub compact_toolbar: bool,
    pub alt_selects_menu_bar: bool,
}

/// User-facing filter scope in `Settings › Keyboard Shortcuts` (`DP1`, `V7.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShortcutFilterMode {
    #[default]
    All,
    Assigned,
    Modified,
}

impl ShortcutFilterMode {
    pub const ALL: [Self; 3] = [Self::All, Self::Assigned, Self::Modified];
}

/// Editable draft settings inside the 4-category `Preferences` modal.
#[derive(Debug, Clone, PartialEq)]
pub struct PreferencesModalState {
    pub active_category: PreferencesCategory,
    pub shortcut_search: String,
    pub selected_shortcut_command: Option<String>,
    pub shortcut_combo_draft: String,
    pub shortcut_conflict_error: Option<String>,
    pub ui_scale_spinner: ScrubUnitFieldState,
    pub shortcut_filter: ShortcutFilterMode,
    pub shortcut_capture_armed: bool,
    /// Focus `prefs.shortcuts.search` on open or tab switch to Keyboard Shortcuts (cleared when `!ctx.will_discard()`).
    pub shortcut_search_focus_requested: bool,
    /// Staged shortcut bindings edited inside the modal and committed to `app.shortcuts` only on OK.
    pub staged_shortcuts: Option<ShortcutRegistry>,
    /// Live preference values captured when `Preferences` opens so `Cancel` / `Escape` restores them.
    pub initial_snapshot: Option<PreferencesSnapshot>,
    /// Monotonic counter bumped on every `open_preferences` call to isolate scrub errors across zero-idle-frame reopens.
    pub open_session_seq: u64,
}

impl Default for PreferencesModalState {
    fn default() -> Self {
        Self {
            active_category: PreferencesCategory::General,
            shortcut_search: String::new(),
            selected_shortcut_command: None,
            shortcut_combo_draft: String::new(),
            shortcut_conflict_error: None,
            ui_scale_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Percent),
            shortcut_filter: ShortcutFilterMode::All,
            shortcut_capture_armed: false,
            shortcut_search_focus_requested: false,
            staged_shortcuts: None,
            initial_snapshot: None,
            open_session_seq: 0,
        }
    }
}

impl PreferencesModalState {
    /// Capture live preferences when opening Preferences so `Cancel` / `Escape` restores them.
    pub fn capture_live_snapshot(&mut self, snapshot: PreferencesSnapshot) {
        self.initial_snapshot = Some(snapshot);
    }

    /// Reset transient UI scale spinner state back to `ScrubUnitFieldState::new(Percent)`.
    pub fn reset_scale_spinner(&mut self) {
        self.ui_scale_spinner = ScrubUnitFieldState::new(ScrubUnitKind::Percent);
    }

    /// Snapshot `shortcuts` into the modal draft and clear transient editor fields when opening Preferences.
    pub fn begin_shortcut_session(&mut self, shortcuts: &ShortcutRegistry) {
        self.staged_shortcuts = Some(shortcuts.clone());
        self.selected_shortcut_command = None;
        self.shortcut_combo_draft.clear();
        self.shortcut_conflict_error = None;
        self.shortcut_filter = ShortcutFilterMode::All;
        self.shortcut_capture_armed = false;
    }

    /// Discard any uncommitted shortcut edits and reset transient shortcut editor fields.
    pub fn discard_shortcut_draft(&mut self) {
        self.staged_shortcuts = None;
        self.selected_shortcut_command = None;
        self.shortcut_combo_draft.clear();
        self.shortcut_conflict_error = None;
        self.shortcut_filter = ShortcutFilterMode::All;
        self.shortcut_capture_armed = false;
        self.shortcut_search_focus_requested = false;
    }

    /// Borrow the staged shortcut registry when active, falling back to `fallback`.
    #[must_use]
    pub fn effective_shortcuts<'a>(&'a self, fallback: &'a ShortcutRegistry) -> &'a ShortcutRegistry {
        self.staged_shortcuts.as_ref().unwrap_or(fallback)
    }
}

/// Persistent draft for `Find & Replace`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindReplaceModalState {
    pub find_query: String,
    pub replace_with: String,
    pub match_case: bool,
    pub match_entire_cell: bool,
    pub match_count: usize,
    pub status_message: Option<String>,
}

/// Persistent transient UI state for `app_modals`.
#[derive(Debug, Clone, PartialEq)]
pub struct AppModalsEguiState {
    pub preferences_open: bool,
    pub preferences: PreferencesModalState,
    pub unsaved_changes_open: bool,
    pub unsaved_changes_context: UnsavedChangesPromptContext,
    pub recovery_lock_lost_detail: Option<String>,
    pub pending_unsaved_action: Option<UnsavedCloseAction>,
    pub pending_unsaved_context: Option<UnsavedChangesPromptContext>,
    pub pending_template_params: Option<serde_json::Value>,
    pub write_conflict_prompt: Option<WriteConflictPrompt>,
    pub pending_write_conflict_action: Option<(WriteConflictAction, WriteConflictPrompt)>,
    pub recovery_prompt: Option<RecoveryPromptState>,
    pub pending_recovery_prompt_action: Option<RecoveryPromptAction>,
    pub find_replace_open: bool,
    pub find_replace: FindReplaceModalState,
    pub export_width_spinner: ScrubUnitFieldState,
    pub export_height_spinner: ScrubUnitFieldState,
    pub export_dpi_spinner: ScrubUnitFieldState,
    pub export_selected_gallery_scope: bool,
    export_more_options_open: Option<bool>,
    export_tiff_compression: TiffCompression,
    export_saved_transparent_bg: Option<bool>,
    pub export_session_seq: u64,
    last_export_open_seq: u64,
    pub print_copies_spinner: ScrubUnitFieldState,
    pub print_scale_spinner: ScrubUnitFieldState,
    pub print_bleed_spinner: ScrubUnitFieldState,
    print_saved_bleed_pt: Option<f64>,
    last_print_open_seq: u64,
    pub checkpoint_pending_restore_id: Option<String>,
    pub checkpoint_focus_requested: bool,
    pub(super) checkpoint_was_open: bool,
    pub export_docx_focus_requested: bool,
    pub(super) export_docx_was_open: bool,
    pub shell_action: Option<ShellActionModal>,
    pub decimal_format_popover: Option<DecimalFormatPopoverState>,
    pub insert_col_rows_popover: Option<InsertColRowsPopoverState>,
}

impl Default for AppModalsEguiState {
    fn default() -> Self {
        Self {
            preferences_open: false,
            preferences: PreferencesModalState::default(),
            unsaved_changes_open: false,
            unsaved_changes_context: UnsavedChangesPromptContext::WindowClose,
            recovery_lock_lost_detail: None,
            pending_unsaved_action: None,
            pending_unsaved_context: None,
            pending_template_params: None,
            write_conflict_prompt: None,
            pending_write_conflict_action: None,
            recovery_prompt: None,
            pending_recovery_prompt_action: None,
            find_replace_open: false,
            find_replace: FindReplaceModalState::default(),
            export_width_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            export_height_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            export_dpi_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            export_selected_gallery_scope: false,
            export_more_options_open: None,
            export_tiff_compression: TiffCompression::default(),
            export_saved_transparent_bg: None,
            export_session_seq: 0,
            last_export_open_seq: 0,
            print_copies_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Generic),
            print_scale_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Percent),
            print_bleed_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            print_saved_bleed_pt: None,
            last_print_open_seq: 0,
            checkpoint_pending_restore_id: None,
            checkpoint_focus_requested: false,
            checkpoint_was_open: false,
            export_docx_focus_requested: false,
            export_docx_was_open: false,
            shell_action: None,
            decimal_format_popover: None,
            insert_col_rows_popover: None,
        }
    }
}

fn reset_app_spinner(spinner: &mut ScrubUnitFieldState) {
    spinner.editing = false;
    spinner.dragging = false;
    spinner.stepping = false;
    spinner.draft_text.clear();
    spinner.opened_draft_text.clear();
    spinner.last_committed_value = None;
}

impl AppModalsEguiState {
    fn reset_export_figure_spinners_and_transient(&mut self) {
        self.export_more_options_open = None;
        self.export_tiff_compression = TiffCompression::default();
        self.export_saved_transparent_bg = None;
        reset_app_spinner(&mut self.export_width_spinner);
        reset_app_spinner(&mut self.export_height_spinner);
        reset_app_spinner(&mut self.export_dpi_spinner);
    }

    pub(crate) fn reset_export_figure(&mut self) {
        self.export_selected_gallery_scope = false;
        self.reset_export_figure_spinners_and_transient();
        self.export_session_seq = self.export_session_seq.wrapping_add(1);
    }

    pub(crate) fn reset_print_spinners(&mut self) {
        self.print_saved_bleed_pt = None;
        reset_app_spinner(&mut self.print_copies_spinner);
        reset_app_spinner(&mut self.print_scale_spinner);
        reset_app_spinner(&mut self.print_bleed_spinner);
        self.print_bleed_spinner.unit = ScrubUnitKind::Points;
    }

    /// Open the `Preferences` modal, snapshotting `shortcuts` into the staged draft.
    pub fn open_preferences(&mut self, shortcuts: &ShortcutRegistry, category: Option<PreferencesCategory>) {
        if let Some(cat) = category {
            self.preferences.active_category = cat;
        }
        self.preferences.open_session_seq = self.preferences.open_session_seq.wrapping_add(1);
        self.preferences.reset_scale_spinner();
        self.preferences.begin_shortcut_session(shortcuts);
        self.preferences.shortcut_search_focus_requested = self.preferences.active_category == PreferencesCategory::KeyboardShortcuts;
        self.preferences_open = true;
    }

    /// Open the `Write Conflict` modal with a typed conflict description (`R30.1`).
    pub fn open_write_conflict(&mut self, prompt: WriteConflictPrompt) {
        self.write_conflict_prompt = Some(prompt);
    }

    /// Open the recovery prompt modal listing left-behind unsaved items.
    pub fn open_recovery_prompt(&mut self, items: Vec<LeftBehindRecoveryItem>) {
        if items.is_empty() {
            self.recovery_prompt = None;
        } else {
            self.recovery_prompt = Some(RecoveryPromptState { items, pending_discard_id: None });
        }
    }

    /// Remove a single resolved item from the open recovery prompt, closing it when none remain.
    pub fn remove_recovery_prompt_item(&mut self, id: &str) {
        if let Some(prompt) = self.recovery_prompt.as_mut() {
            prompt.items.retain(|item| item.id != id);
            if prompt.pending_discard_id.as_deref() == Some(id) {
                prompt.pending_discard_id = None;
            }
            if prompt.items.is_empty() {
                self.recovery_prompt = None;
            }
        }
    }

    /// Return `true` when any shell-managed app modal flag (`Preferences`, `Unsaved`, `WriteConflict`, `RecoveryPrompt`, `Find`, or shell action) is active.
    #[must_use]
    pub const fn any_open(&self) -> bool {
        self.preferences_open
            || self.unsaved_changes_open
            || self.write_conflict_prompt.is_some()
            || self.recovery_prompt.is_some()
            || self.find_replace_open
            || self.shell_action.is_some()
    }

    /// Dismiss all shell-managed app modal flags cleanly and discard any staged preference drafts.
    pub fn close_all(&mut self) {
        self.preferences.discard_shortcut_draft();
        self.preferences.initial_snapshot = None;
        self.preferences.reset_scale_spinner();
        self.preferences_open = false;
        self.unsaved_changes_open = false;
        self.unsaved_changes_context = UnsavedChangesPromptContext::WindowClose;
        self.pending_template_params = None;
        self.write_conflict_prompt = None;
        self.pending_write_conflict_action = None;
        self.recovery_prompt = None;
        self.pending_recovery_prompt_action = None;
        self.find_replace_open = false;
        self.find_replace.match_count = 0;
        self.find_replace.status_message = None;
        self.reset_export_figure();
        self.reset_print_spinners();
        self.checkpoint_pending_restore_id = None;
        self.checkpoint_focus_requested = false;
        self.checkpoint_was_open = false;
        self.export_docx_focus_requested = false;
        self.export_docx_was_open = false;
        self.shell_action = None;
        self.decimal_format_popover = None;
        self.insert_col_rows_popover = None;
    }
}

fn intents_contain_modal_dismiss(intents: &PendingUiIntents) -> bool {
    intents.intents().iter().any(|intent| {
        matches!(
            intent,
            super::UiIntent::DialogButtonAction { action } if action == "cancel"
        ) || matches!(
            intent,
            super::UiIntent::ClosePreferences { .. }
                | super::UiIntent::CloseFindReplace
                | super::UiIntent::CloseShellActionModal
                | super::UiIntent::CloseAllModals
                | super::UiIntent::SetPaletteOpen { open: false }
        )
    })
}

/// Render whichever application-level modal (`UnsavedChanges`, `Preferences`,
/// `FindAndReplace`, `ExportFigure`, `Print`, or `About`) is currently active.
pub fn render_app_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    host_unsaved_close: bool,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let was_preferences_open = state.preferences_open;
    let was_unsaved_open = state.unsaved_changes_open;
    let was_find_open = state.find_replace_open;
    let was_shell_action_open = state.shell_action.is_some();
    let was_write_conflict_open = state.write_conflict_prompt.is_some();
    let was_recovery_prompt_open = state.recovery_prompt.is_some();

    let report = render_app_modal_inner(ctx, app, state, host_unsaved_close, tokens, meta, intents);

    let closed_locally = (was_preferences_open && !state.preferences_open)
        || (was_unsaved_open && !state.unsaved_changes_open)
        || (was_find_open && !state.find_replace_open)
        || (was_shell_action_open && state.shell_action.is_none())
        || (was_write_conflict_open && state.write_conflict_prompt.is_none())
        || (was_recovery_prompt_open && state.recovery_prompt.is_none());
    if closed_locally || intents_contain_modal_dismiss(intents) {
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    report
}

fn render_app_modal_inner(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    host_unsaved_close: bool,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    match UiApp::active_app_modal_kind(state, host_unsaved_close) {
        Some(crate::ActiveModalKind::WriteConflict) => {
            if let Some(prompt) = state.write_conflict_prompt.as_ref() {
                return render_write_conflict_modal(ctx, app, prompt, tokens, meta, intents);
            }
        }
        Some(crate::ActiveModalKind::UnsavedChanges) => {
            return render_unsaved_modal(ctx, app, state, tokens, meta, intents);
        }
        Some(crate::ActiveModalKind::RecoveryPrompt) => {
            if let Some(prompt) = state.recovery_prompt.as_ref() {
                return render_recovery_prompt_modal(ctx, app, prompt, tokens, meta, intents);
            }
        }
        Some(crate::ActiveModalKind::Preferences) => {
            return render_preferences_modal(ctx, app, state, tokens, meta, intents);
        }
        Some(crate::ActiveModalKind::FindReplace) => {
            return render_find_replace_modal(ctx, app, state, tokens, meta, intents);
        }
        Some(crate::ActiveModalKind::ShellAction) => {
            return render_shell_action_modal(ctx, app, state, tokens, meta, intents);
        }
        _ => {}
    }

    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::Checkpoints) {
        state.checkpoint_pending_restore_id = None;
        state.checkpoint_was_open = false;
        state.checkpoint_focus_requested = false;
    } else if !state.checkpoint_was_open {
        state.checkpoint_was_open = true;
        state.checkpoint_focus_requested = true;
    }
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExportDocx) {
        state.export_docx_was_open = false;
        state.export_docx_focus_requested = false;
    } else if !state.export_docx_was_open {
        state.export_docx_was_open = true;
        state.export_docx_focus_requested = true;
    }
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }) {
        state.reset_export_figure();
    } else {
        let cur_export_seq = app.canvas_dialogs.export_figure_open_seq;
        if state.last_export_open_seq != cur_export_seq {
            state.reset_export_figure_spinners_and_transient();
            state.last_export_open_seq = cur_export_seq;
        }
    }
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::Print { .. }) {
        state.reset_print_spinners();
    } else if state.last_print_open_seq != app.canvas_dialogs.print.open_session_seq {
        state.reset_print_spinners();
        state.last_print_open_seq = app.canvas_dialogs.print.open_session_seq;
    }

    match &app.canvas_dialogs.active_dialog {
        ActiveDialog::ExportFigure { sheet_id } => render_export_modal(ctx, app, state, sheet_id.clone(), tokens, meta, intents),
        ActiveDialog::ExportPptx => render_export_pptx_modal(ctx, app, tokens, meta, intents),
        ActiveDialog::ExportDocx => render_export_docx_modal(ctx, app, state, tokens, meta, intents),
        ActiveDialog::Print { .. } => render_print_modal(ctx, app, state, tokens, meta, intents),
        ActiveDialog::Checkpoints => render_checkpoints_modal(ctx, app, state, tokens, meta, intents),
        ActiveDialog::About => render_about_modal(ctx, app, state, tokens, meta, intents),
        ActiveDialog::Cite => render_cite_modal(ctx, app, state, tokens, meta, intents),
        ActiveDialog::ImportWarnings => render_import_warnings_modal(ctx, app, tokens, meta, intents),
        ActiveDialog::ImportProjectMode { command_id, path, has_unsaved_changes } => render_import_project_mode_modal(
            ctx,
            app,
            ImportProjectModeSpec { command_id, path, has_unsaved_changes: *has_unsaved_changes },
            tokens,
            meta,
            intents,
        ),
        ActiveDialog::CsvExportOptions(target) => render_csv_export_options_modal(ctx, app, target, tokens, meta, intents),
        ActiveDialog::ExportAllTablesExistingFiles { dir, existing_files } => {
            render_export_all_tables_existing_files_modal(ctx, app, dir, existing_files, tokens, meta, intents)
        }
        ActiveDialog::PzfxExportConfirm { preflight } => render_data_only_export_confirm_modal(ctx, app, preflight, false, tokens, meta, intents),
        ActiveDialog::ArchiveExportConfirm { preflight } => render_data_only_export_confirm_modal(ctx, app, preflight, true, tokens, meta, intents),
        _ => ModalCaptureReport::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::{AppModalsEguiState, PreferencesCategory};
    use crate::i18n::{BETA_ACTIVE_LOCALES, is_rtl_locale};

    #[test]
    fn beta_locale_list_is_strictly_non_rtl() {
        assert_eq!(BETA_ACTIVE_LOCALES.len(), 15);
        assert!(BETA_ACTIVE_LOCALES.iter().all(|loc| !is_rtl_locale(loc)));
        assert_eq!(PreferencesCategory::ALL.len(), 4);
        assert!(!AppModalsEguiState::default().any_open());
    }
}

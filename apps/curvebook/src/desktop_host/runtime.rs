#![forbid(unsafe_code)]

//! Multi-window desktop host runtime: adapter registration, native file command dispatch,
//! batch table export, preferences synchronization, and window accessors.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use curvebook_doc::SheetId;
use curvebook_format::is_unpacked_project_dir;
use curvebook_format::recovery::ActiveJournalLease;
use curvebook_platform::FileIdentity;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{ClipboardBundle, SystemPlatformClipboardAdapter, UiApp, normalize_beta_gui_locale, tr};
use serde_json::{Value, json};

use super::file_ops::{
    DEFAULT_TEMPLATE_FILE_NAME, IMPORT_BLOCKED_BY_DIALOG_MESSAGE, ImportModePrompt, InterchangeExportKind, NATIVE_IMAGE_FILE_EXTENSIONS,
    NATIVE_OPEN_FILE_EXTENSIONS, NATIVE_TEMPLATE_FILE_EXTENSIONS, NativeExportSpec, OPEN_BLOCKED_BY_DIALOG_MESSAGE, StartupImportWarnings,
    execute_native_import_at_path_with_params, export_entry_is_occupied_in_dir, file_dialog_req, has_unpacked_dir_suffix,
    menu_action_triggers_native_file_dialog, native_export_spec_for_command, open_document_from_files_with_warnings,
    open_import_mode_prompt_if_needed, plan_all_tables_export_names_in_dir, resolve_native_export_sheet_id_with_hint,
    write_staged_export_batch_in_dir,
};
use super::recovery::validate_path_with_policy;
use super::session::{DesktopWindowSession, PreferenceBaselineDropHook};
use super::types::{CloseDisposition, DesktopEventOutcome, DesktopHostConfig, DesktopWindowId, ExistingExportFilePolicy, PendingAllTablesExport};
use super::{DesktopHostError, NativeFileDialogAdapter, NativeFileDialogKind, OsClipboardAdapter};

macro_rules! define_debug_hook {
    ($name:ident, $inner:ty) => {
        pub(super) struct $name(pub(super) $inner);
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), "(..)"))
            }
        }
    };
}

define_debug_hook!(PreferencesPersistHook, Box<dyn FnMut(&UiApp)>);
define_debug_hook!(PreferencesInitHook, Box<dyn FnMut(&mut UiApp)>);
define_debug_hook!(WindowPreferencesPersistHook, Box<dyn FnMut(u64, &UiApp)>);
define_debug_hook!(WindowPreferencesInitHook, Box<dyn FnMut(u64, &mut UiApp)>);
define_debug_hook!(OpenFileDialogHook, Box<dyn FnMut(DesktopWindowId) -> Result<Option<PathBuf>, String>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DirStamp {
    pub(super) modified: Option<SystemTime>,
    #[cfg(unix)]
    pub(super) nlink: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LockFileStamp {
    pub(super) identity: Option<FileIdentity>,
    pub(super) len: u64,
    pub(super) modified: Option<SystemTime>,
}

#[derive(Debug, Clone)]
pub(super) struct CachedActiveLease {
    pub(super) lease: ActiveJournalLease,
    pub(super) lock_stamp: Option<LockFileStamp>,
    pub(super) dir_canonical: Option<PathBuf>,
    pub(super) doc_identity: Option<FileIdentity>,
    pub(super) doc_canonical: Option<PathBuf>,
}

#[derive(Debug)]
pub(super) struct CachedConcurrentLeaseScan {
    pub(super) root: PathBuf,
    pub(super) root_stamp: Option<DirStamp>,
    pub(super) primary_lock_stamp: Option<LockFileStamp>,
    pub(super) scanned_at: Instant,
    pub(super) active_leases: Vec<CachedActiveLease>,
}

/// Multi-window desktop host managing event loop dispatch, HiDPI scaling, IME composition,
/// inertial trackpad coasting, file drops, clipboard pasteboard sync, and crash recovery.
#[derive(Debug)]
pub struct DesktopHostRuntime {
    pub(super) config: DesktopHostConfig,
    pub(super) next_window_id: u64,
    pub(super) windows: BTreeMap<DesktopWindowId, DesktopWindowSession>,
    pub(super) focused_window: Option<DesktopWindowId>,
    pub(super) clipboard_text: Option<String>,
    pub(super) clipboard_bundle: Option<ClipboardBundle>,
    pub(super) clipboard_adapter: Arc<dyn OsClipboardAdapter>,
    pub(super) has_custom_clipboard_adapter: bool,
    pub(super) preferences_init_hook: Option<PreferencesInitHook>,
    pub(super) preferences_persist_hook: Option<PreferencesPersistHook>,
    pub(super) window_preferences_init_hook: Option<WindowPreferencesInitHook>,
    pub(super) window_preferences_persist_hook: Option<WindowPreferencesPersistHook>,
    pub(super) window_preferences_drop_hook: Option<PreferenceBaselineDropHook>,
    pub(super) open_file_dialog_hook: Option<OpenFileDialogHook>,
    pub(super) file_dialog_adapter: Option<Arc<dyn NativeFileDialogAdapter>>,
    pub(super) url_opener: Option<Arc<dyn curvebook_ui_egui::PlatformUrlOpener>>,
    pub(super) allow_live_os_print_dialog: bool,
    pub(super) concurrent_lease_scan_cache: Option<CachedConcurrentLeaseScan>,
    pub(super) concurrent_lease_scan_count: u64,
    pub(super) kept_recovery_work: Vec<super::kept_recovery::KeptRecoveryWorkEntry>,
    pub(super) lease_keepalive: Arc<super::recovery::LeaseKeepaliveRegistry>,
}

impl DesktopHostRuntime {
    /// Construct a new empty [`DesktopHostRuntime`] governed by `config`.
    #[must_use]
    pub fn new(config: DesktopHostConfig) -> Self {
        let has_custom_clipboard_adapter = config.clipboard_adapter.is_some();
        let clipboard_adapter: Arc<dyn OsClipboardAdapter> =
            config.clipboard_adapter.clone().unwrap_or_else(|| Arc::new(SystemPlatformClipboardAdapter));
        Self {
            config,
            next_window_id: 1,
            windows: BTreeMap::new(),
            focused_window: None,
            clipboard_text: None,
            clipboard_bundle: None,
            clipboard_adapter,
            has_custom_clipboard_adapter,
            preferences_init_hook: None,
            preferences_persist_hook: None,
            window_preferences_init_hook: None,
            window_preferences_persist_hook: None,
            window_preferences_drop_hook: None,
            open_file_dialog_hook: None,
            file_dialog_adapter: None,
            url_opener: None,
            allow_live_os_print_dialog: false,
            concurrent_lease_scan_cache: None,
            concurrent_lease_scan_count: 0,
            kept_recovery_work: Vec::new(),
            lease_keepalive: Arc::new(super::recovery::LeaseKeepaliveRegistry::new()),
        }
    }

    /// Access the shared registry of active recovery leases for background idle keepalive.
    #[must_use]
    pub fn lease_keepalive_registry(&self) -> Arc<super::recovery::LeaseKeepaliveRegistry> {
        Arc::clone(&self.lease_keepalive)
    }

    /// Returns `true` when `command_id` is handled by the unified native save-export descriptor
    /// table (`CB-370`), including `export.pptx` and `export.docx`.
    #[must_use]
    pub fn is_native_export_command(command_id: &str) -> bool {
        native_export_spec_for_command(command_id).is_some()
    }

    /// Replace the OS clipboard backend (used in deterministic tests to simulate
    /// external OS pasteboard changes or OS pasteboard failures).
    pub fn set_clipboard_adapter(&mut self, adapter: Box<dyn OsClipboardAdapter>) {
        self.clipboard_adapter = Arc::from(adapter);
        self.has_custom_clipboard_adapter = true;
    }

    pub(super) fn is_os_clipboard_isolated(&self, window_id: DesktopWindowId) -> bool {
        !self.has_custom_clipboard_adapter
            && (self.config.human_path_only || self.windows.get(&window_id).is_some_and(|w| w.app.is_human_path_only()))
    }

    fn effective_path_policy_for_window(&self, window_id: Option<DesktopWindowId>) -> &curvebook_engine::ExternalPathPolicy {
        window_id
            .and_then(|id| self.windows.get(&id))
            .map(|w| w.app.session().path_policy())
            .filter(|p| p.is_constrained())
            .unwrap_or(&self.config.path_policy)
    }

    pub(super) fn validate_host_path_for_window(&self, window_id: Option<DesktopWindowId>, path: &Path) -> Result<PathBuf, DesktopHostError> {
        validate_path_with_policy(self.effective_path_policy_for_window(window_id), path)
    }

    fn open_or_create_export_dir_for_window(
        &self,
        window_id: Option<DesktopWindowId>,
        path: &Path,
    ) -> Result<curvebook_platform::ConfinedDir, DesktopHostError> {
        let raw = path.to_string_lossy();
        if raw.trim().is_empty() {
            return Err(DesktopHostError::PathPolicy(format!("{}: path must not be empty", curvebook_doc::ErrorCode::BadInput.as_str())));
        }
        if raw.contains('\0') {
            return Err(DesktopHostError::PathPolicy(format!("{}: path must not contain NUL bytes", curvebook_doc::ErrorCode::BadInput.as_str())));
        }
        match self.effective_path_policy_for_window(window_id).guard_for_write(raw.as_ref()) {
            Ok(None) => curvebook_platform::ConfinedDir::create_ambient_dir_all_and_open(path)
                .map_err(|err| DesktopHostError::PathPolicy(format!("failed to prepare export folder `{}`: {err}", path.display()))),
            Ok(Some(guard)) => guard.create_dir_all_and_open(raw.as_ref()).map_err(|err| DesktopHostError::PathPolicy(err.to_string())),
            Err(err) => Err(DesktopHostError::PathPolicy(format!("{}: {err}", curvebook_doc::ErrorCode::PathEscape.as_str()))),
        }
    }

    /// Install a [`curvebook_ui_egui::PlatformUrlOpener`] across all current and future windows
    /// owned by this runtime.
    pub fn set_url_opener(&mut self, opener: Arc<dyn curvebook_ui_egui::PlatformUrlOpener>) {
        for win in self.windows.values_mut() {
            win.app.set_url_opener(Arc::clone(&opener));
        }
        self.url_opener = Some(opener);
    }

    /// Enable or disable live OS system print dialog launches across all current and future windows.
    pub fn set_live_os_print_dialog(&mut self, allow: bool) {
        for win in self.windows.values_mut() {
            win.app.set_live_os_print_dialog(allow);
        }
        self.allow_live_os_print_dialog = allow;
    }

    /// Install a callback invoked on every newly opened window to hydrate persisted preferences
    /// (locale, theme, UI scale, shortcuts) before applying explicit CLI/config overrides (`AUD-06-04`).
    pub fn set_preferences_init_hook<F>(&mut self, hook: F)
    where
        F: FnMut(&mut UiApp) + 'static,
    {
        self.preferences_init_hook = Some(PreferencesInitHook(Box::new(hook)));
    }

    /// Install a callback invoked on every newly opened window with its stable preference baseline ID (`CB-734`).
    pub fn set_window_preferences_init_hook<F>(&mut self, hook: F)
    where
        F: FnMut(u64, &mut UiApp) + 'static,
    {
        self.window_preferences_init_hook = Some(WindowPreferencesInitHook(Box::new(hook)));
    }

    /// Install a callback invoked before closing windows or when UI preference/shortcut state changes,
    /// receiving the window's stable preference baseline ID (`CB-734`).
    pub fn set_window_preferences_persist_hook<F>(&mut self, hook: F)
    where
        F: FnMut(u64, &UiApp) + 'static,
    {
        self.window_preferences_persist_hook = Some(WindowPreferencesPersistHook(Box::new(hook)));
    }

    /// Install a cleanup callback invoked when a [`DesktopWindowSession`] is dropped (`CB-734`).
    pub fn set_window_preferences_drop_hook<F>(&mut self, hook: F)
    where
        F: Fn(u64) + Send + Sync + 'static,
    {
        self.window_preferences_drop_hook = Some(PreferenceBaselineDropHook(Arc::new(hook)));
    }

    /// Install a callback invoked before closing windows or when UI preference/shortcut state changes.
    pub fn set_preferences_persist_hook<F>(&mut self, hook: F)
    where
        F: FnMut(&UiApp) + 'static,
    {
        self.preferences_persist_hook = Some(PreferencesPersistHook(Box::new(hook)));
    }

    /// Install a host file-picker callback invoked when the UI emits `"welcome.open_file_requested"`.
    pub fn set_open_file_dialog_hook<F>(&mut self, hook: F)
    where
        F: FnMut(DesktopWindowId) -> Result<Option<PathBuf>, String> + 'static,
    {
        self.open_file_dialog_hook = Some(OpenFileDialogHook(Box::new(hook)));
    }

    /// Return `true` when a [`NativeFileDialogAdapter`] is already installed.
    #[must_use]
    pub fn has_file_dialog_adapter(&self) -> bool {
        self.file_dialog_adapter.is_some()
    }

    /// Install a [`NativeFileDialogAdapter`] used by drawn File menu items, toolbar Open/Save/Export,
    /// Welcome Open, and native menu file actions.
    pub fn set_file_dialog_adapter(&mut self, adapter: Arc<dyn NativeFileDialogAdapter>) {
        self.file_dialog_adapter = Some(adapter);
    }

    /// Route a file-backed desktop command (`project.open`, `project.save`, `file.save_as`, `export.svg`,
    /// `export.pdf`, `export.png`, `graph.exportEmf`, `layout.exportEmf`, `table.importPzfx`, ...)
    /// through the installed [`NativeFileDialogAdapter`].
    ///
    /// Returns `Ok(None)` when no [`NativeFileDialogAdapter`] is installed or `command_id` does not
    /// trigger a native file dialog.
    ///
    /// # Errors
    /// Returns an error if the adapter fails, no export target sheet exists, or loading/saving/exporting fails.
    pub fn dispatch_native_file_command(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
    ) -> Result<Option<DesktopEventOutcome>, DesktopHostError> {
        self.dispatch_native_file_command_with_params(window_id, command_id, &json!({}))
    }

    /// Handle the single typed spreadsheet-import request (`R10.38`) shared across native menus,
    /// in-window menus, shortcut (`Cmd+I`), Command Palette, Welcome Hub, and desktop file drop.
    ///
    /// Supplies the native OS file chooser (`xlsx`, `csv`, `tsv`) only when `request.needs_file()`
    /// is true; once a path is known, validates it under the window's path policy and opens the
    /// unified spreadsheet import preview (`ActiveDialog::ImportDataPreview`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if another blocking modal dialog is open, the file chooser fails, the path
    /// is rejected by policy, or the file cannot be read or decoded.
    pub fn handle_spreadsheet_import_request(
        &mut self,
        window_id: DesktopWindowId,
        request: curvebook_ui_egui::SpreadsheetImportRequest,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        {
            let win = self.window(window_id)?;
            let replacing_own_preview =
                matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportDataPreview);
            if win.app().has_open_modal() && !replacing_own_preview {
                return Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
            }
        }

        let resolved_request = if request.needs_file() {
            if let Some(adapter) = self.file_dialog_adapter.as_ref().map(Arc::clone) {
                let req = file_dialog_req(
                    "ui.import.data.open",
                    NativeFileDialogKind::OpenFile,
                    "Spreadsheets (.xlsx, .csv, .tsv)",
                    &["xlsx", "csv", "tsv"],
                    None,
                );
                match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
                    Some(chosen) => {
                        let validated = self.validate_host_path_for_window(Some(window_id), &chosen)?;
                        curvebook_ui_egui::SpreadsheetImportRequest::for_path(validated.to_string_lossy().into_owned(), request.trigger)
                    }
                    None => return Ok(Self::cancelled_file_dialog_outcome(window_id, "ui.import.data.open")),
                }
            } else {
                request
            }
        } else if let Some(ref raw_path) = request.path {
            let validated = self.validate_host_path_for_window(Some(window_id), Path::new(raw_path))?;
            curvebook_ui_egui::SpreadsheetImportRequest::for_path(validated.to_string_lossy().into_owned(), request.trigger)
        } else {
            request
        };

        let win = self.window_mut(window_id)?;
        win.hovered_files.clear();
        win.app_mut().open_spreadsheet_import_request(&resolved_request)?;
        Ok(DesktopEventOutcome::command(
            window_id,
            "import.preview_opened",
            "ui.import.data.open",
            Some(json!({ "dialog": "ImportDataPreview", "path": resolved_request.path, "preview": true })),
        ))
    }

    /// Route a file-backed desktop command with explicit JSON `params` (such as `{"path": "..."}`
    /// from the Welcome Hub open pane or `{"sheet_id": "..."}` from the Export dialog) through the
    /// desktop host file/save flow (`R15-GUI-13`, `R15-GUI-23`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if the adapter fails, no export target sheet exists, or loading/saving/exporting fails.
    pub fn dispatch_native_file_command_with_params(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &Value,
    ) -> Result<Option<DesktopEventOutcome>, DesktopHostError> {
        let wants_new_window = params.get("new_window").and_then(Value::as_bool) == Some(true);
        let merge_param = params.get("merge").and_then(Value::as_bool);
        if command_id == "ui.import.data.open"
            || (matches!(command_id, "table.importCsv" | "table.importXlsx") && merge_param.is_none() && !wants_new_window)
        {
            let req =
                curvebook_ui_egui::SpreadsheetImportRequest::from_command_params(params, curvebook_ui_egui::SpreadsheetImportTrigger::MenuOrCommand);
            return self.handle_spreadsheet_import_request(window_id, req).map(Some);
        }
        let explicit_path = params.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        if let Some(explicit_path) = explicit_path
            && let Some(outcome) =
                self.dispatch_explicit_path_file_command(window_id, command_id, explicit_path, wants_new_window, merge_param, params)?
        {
            return Ok(Some(outcome));
        }
        if command_id == "project.open"
            && let Some(mut hook) = self.open_file_dialog_hook.take()
        {
            if self.window(window_id)?.app().has_open_modal() {
                self.open_file_dialog_hook = Some(hook);
                return Err(DesktopHostError::DialogBlocked(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
            }
            let picked = (hook.0)(window_id);
            self.open_file_dialog_hook = Some(hook);
            return match picked.map_err(DesktopHostError::InvalidInput)? {
                Some(path) => self.open_or_prompt_interchange_in_window(window_id, path).map(Some),
                None => Ok(Some(Self::cancelled_file_dialog_outcome(window_id, command_id))),
            };
        }
        if command_id == "ui.export.allTablesCsv"
            && let Some(choice) = params.get("on_existing").and_then(Value::as_str)
        {
            return self.resume_all_tables_export(window_id, choice).map(Some);
        }
        let Some(adapter) = self.file_dialog_adapter.as_ref().map(Arc::clone) else {
            return Ok(None);
        };
        if !menu_action_triggers_native_file_dialog(command_id) {
            return Ok(None);
        }
        let win_locale = self.window(window_id).map(|w| w.app().locale.clone()).unwrap_or_else(|_| String::from("en"));
        let outcome = match command_id {
            "project.open" | "file.open" | "project.merge" | "file.open_unpacked_dir" => {
                self.dispatch_native_open_or_merge_dialog(window_id, command_id, params, &win_locale, adapter.as_ref())?
            }
            "project.save" | "file.save" => self.execute_native_save_with_adapter(window_id, command_id, false, adapter.as_ref())?,
            "project.saveAs" | "file.save_as" => self.execute_native_save_with_adapter(window_id, command_id, true, adapter.as_ref())?,
            "project.saveTemplate" => self.dispatch_native_save_template_dialog(window_id, &win_locale, adapter.as_ref())?,
            "ui.export.pzfx.open" => self.dispatch_interchange_export_open(window_id, InterchangeExportKind::Pzfx, &win_locale, adapter.as_ref())?,
            "project.exportPzfx" => self.dispatch_interchange_export_direct(window_id, InterchangeExportKind::Pzfx, &win_locale, adapter.as_ref())?,
            "ui.export.archive.open" => {
                self.dispatch_interchange_export_open(window_id, InterchangeExportKind::Archive, &win_locale, adapter.as_ref())?
            }
            "project.exportPrism" => {
                self.dispatch_interchange_export_direct(window_id, InterchangeExportKind::Archive, &win_locale, adapter.as_ref())?
            }
            "project.instantiateTemplate" | "table.importCsv" | "table.importPrism" | "table.importPzfx" | "table.importXlsx" => {
                self.dispatch_native_import_dialog(window_id, command_id, merge_param, params, &win_locale, adapter.as_ref())?
            }
            "ui.export.allTablesCsv" => self.dispatch_native_export_all_tables_dialog(window_id, params, adapter.as_ref())?,
            "graph.insertImage" | "layout.insertImage" => {
                self.dispatch_native_insert_image_dialog(window_id, command_id, params, adapter.as_ref())?
            }
            _ => self.dispatch_native_export_spec_dialog(window_id, command_id, params, adapter.as_ref())?,
        };
        Ok(Some(outcome))
    }

    fn dispatch_explicit_path_file_command(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        explicit_path: &str,
        wants_new_window: bool,
        merge_param: Option<bool>,
        params: &Value,
    ) -> Result<Option<DesktopEventOutcome>, DesktopHostError> {
        if matches!(command_id, "project.open" | "file.open" | "project.instantiateTemplate" | "project.merge") {
            if wants_new_window {
                return self.open_interchange_in_new_window(window_id, command_id, PathBuf::from(explicit_path)).map(Some);
            }
            if command_id == "project.merge" {
                let path = PathBuf::from(explicit_path);
                let win = self.window_mut(window_id)?;
                let answering_import_prompt =
                    matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. });
                if win.app().has_open_modal() && !answering_import_prompt {
                    return Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
                }
                execute_native_import_at_path_with_params(win, "project.merge", &path, true, params)?;
                if answering_import_prompt {
                    win.app_mut().canvas_dialogs.close_dialog();
                }
                return Ok(Some(Self::completed_file_dialog_outcome(window_id, command_id, &path)));
            }
            if matches!(command_id, "project.open" | "file.open") {
                return self.open_or_prompt_interchange_in_window(window_id, PathBuf::from(explicit_path)).map(Some);
            }
            if command_id == "project.instantiateTemplate" && self.window(window_id)?.app().has_open_modal() {
                return Err(DesktopHostError::DialogBlocked(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
            }
        }
        if matches!(command_id, "table.importPrism" | "table.importPzfx" | "table.importXlsx") {
            if wants_new_window {
                return self.open_interchange_in_new_window(window_id, command_id, PathBuf::from(explicit_path)).map(Some);
            }
            if let Some(merge) = merge_param {
                let path = PathBuf::from(explicit_path);
                let win = self.window_mut(window_id)?;
                execute_native_import_at_path_with_params(win, command_id, &path, merge, params)?;
                if matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. }) {
                    win.app_mut().canvas_dialogs.close_dialog();
                }
                return Ok(Some(Self::completed_file_dialog_outcome(window_id, command_id, &path)));
            }
        }
        Ok(None)
    }

    fn dispatch_native_open_or_merge_dialog(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &Value,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        match command_id {
            "project.open" | "file.open" => {
                if self.window(window_id)?.app().has_open_modal() {
                    return Err(DesktopHostError::DialogBlocked(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
                }
                let initial_dir = params
                    .get("directory")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(PathBuf::from)
                    .map(|p| self.validate_host_path_for_window(Some(window_id), &p))
                    .transpose()?
                    .map(|p| p.to_string_lossy().into_owned());
                let mut req = file_dialog_req(
                    command_id,
                    NativeFileDialogKind::OpenFile,
                    "CurveBook, .pzfx, .prism & Data files",
                    NATIVE_OPEN_FILE_EXTENSIONS,
                    None,
                );
                req.initial_directory = initial_dir;
                match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
                    Some(path) => self.open_or_prompt_interchange_in_window(window_id, path),
                    None => Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
                }
            }
            "project.merge" => {
                if self.window(window_id)?.app().has_open_modal() {
                    return Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
                }
                let req = file_dialog_req(
                    "project.merge",
                    NativeFileDialogKind::OpenFile,
                    tr(win_locale, "w6.view.shell.filter_project"),
                    &["curvebook", "cbtemplate"],
                    None,
                );
                match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
                    Some(path) => {
                        let win = self.window_mut(window_id)?;
                        execute_native_import_at_path_with_params(win, "project.merge", &path, true, params)?;
                        Ok(Self::completed_file_dialog_outcome(window_id, "project.merge", &path))
                    }
                    None => Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
                }
            }
            _ => {
                if self.window(window_id)?.app().has_open_modal() {
                    return Err(DesktopHostError::DialogBlocked(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
                }
                let req = file_dialog_req(command_id, NativeFileDialogKind::PickFolder, "CurveBook Unpacked Project", &[], None);
                match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
                    Some(path) => self.open_path_in_window(window_id, path),
                    None => Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
                }
            }
        }
    }

    fn dispatch_native_save_template_dialog(
        &mut self,
        window_id: DesktopWindowId,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let req = file_dialog_req(
            "project.saveTemplate",
            NativeFileDialogKind::SaveFile,
            tr(win_locale, "w6.view.shell.filter_template"),
            NATIVE_TEMPLATE_FILE_EXTENSIONS,
            Some(String::from(DEFAULT_TEMPLATE_FILE_NAME)),
        );
        match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
            Some(path) => {
                let path_str = path.to_string_lossy().into_owned();
                self.window_mut(window_id)?.execute_typed_and_journal(curvebook_engine::EngineCommand::ProjectSaveTemplate(
                    curvebook_engine::cmd::project::SaveTemplateParams { path: Some(path_str), return_bytes: None },
                ))?;
                Ok(Self::completed_file_dialog_outcome(window_id, "project.saveTemplate", &path))
            }
            None => Ok(Self::cancelled_file_dialog_outcome(window_id, "project.saveTemplate")),
        }
    }

    fn dispatch_native_import_dialog(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        merge_param: Option<bool>,
        params: &Value,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        // Refuse before showing the picker: neither replace-or-merge prompts nor file
        // imports/templates may open behind an active modal dialog (`R0.36`).
        if merge_param.is_none() && self.window(window_id)?.app().has_open_modal() {
            return Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
        }
        let (filter_key, extensions): (&str, &[&str]) = match command_id {
            "project.instantiateTemplate" => ("w6.view.shell.filter_template", NATIVE_TEMPLATE_FILE_EXTENSIONS),
            "table.importCsv" => ("w6.view.shell.filter_delimited", &["csv", "tsv", "txt"]),
            "table.importPrism" => ("w6.view.shell.filter_archive", &["prism"]),
            "table.importXlsx" => ("cmd.table.importXlsx", &["xlsx"]),
            _ => ("w6.view.shell.filter_xml_project", &["pzfx"]),
        };
        let req = file_dialog_req(command_id, NativeFileDialogKind::OpenFile, tr(win_locale, filter_key), extensions, None);
        match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
            Some(path) => {
                let win = self.window_mut(window_id)?;
                if matches!(command_id, "table.importPrism" | "table.importPzfx" | "table.importXlsx") && merge_param.is_none() {
                    match open_import_mode_prompt_if_needed(win, command_id, &path) {
                        ImportModePrompt::Opened => Ok(DesktopEventOutcome::command(
                            window_id,
                            format!("native_file_dialog.confirm_import_mode:{command_id}"),
                            command_id,
                            Some(json!({ "path": path.to_string_lossy(), "prompted": true })),
                        )),
                        ImportModePrompt::Blocked => Err(DesktopHostError::DialogBlocked(IMPORT_BLOCKED_BY_DIALOG_MESSAGE)),
                        ImportModePrompt::NotNeeded => {
                            execute_native_import_at_path_with_params(win, command_id, &path, false, params)?;
                            Ok(Self::completed_file_dialog_outcome(window_id, command_id, &path))
                        }
                    }
                } else {
                    execute_native_import_at_path_with_params(win, command_id, &path, merge_param.unwrap_or(false), params)?;
                    Ok(Self::completed_file_dialog_outcome(window_id, command_id, &path))
                }
            }
            None => Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
        }
    }

    fn dispatch_native_export_all_tables_dialog(
        &mut self,
        window_id: DesktopWindowId,
        params: &Value,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        win.pending_all_tables_export = None;
        if win.app().document().data_sheets.is_empty() {
            return Err(DesktopHostError::InvalidInput(String::from("no data tables available to export")));
        }
        let req = file_dialog_req("ui.export.allTablesCsv", NativeFileDialogKind::PickFolder, "Export All Data Tables", &[], None);
        match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
            Some(dir) => {
                let default_decimal =
                    self.window(window_id).map(|w| w.app().locale_preset.decimal_separator.to_string()).unwrap_or_else(|_| String::from("."));
                let batch = PendingAllTablesExport::from_params(dir, params, default_decimal);
                self.export_all_tables_to_dir(window_id, batch, None)
            }
            None => Ok(Self::cancelled_file_dialog_outcome(window_id, "ui.export.allTablesCsv")),
        }
    }

    fn dispatch_native_insert_image_dialog(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &Value,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let sheet_hint = Self::extract_native_export_sheet_hint(params, false)?;
        let target_sheet_id = self.window(window_id)?.resolve_insert_image_target(command_id, sheet_hint)?;
        let req = file_dialog_req(command_id, NativeFileDialogKind::OpenFile, "Images (PNG, JPEG, TIFF)", NATIVE_IMAGE_FILE_EXTENSIONS, None);
        match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
            Some(path) => {
                let path_str = path.to_string_lossy().into_owned();
                let img_cmd = if command_id == "graph.insertImage" {
                    curvebook_engine::EngineCommand::GraphInsertImage(curvebook_engine::cmd::graph::GraphInsertImageParams {
                        sheet_id: target_sheet_id.as_str().to_owned(),
                        path: Some(path_str),
                        ..Default::default()
                    })
                } else {
                    curvebook_engine::EngineCommand::LayoutInsertImage(curvebook_engine::cmd::layout::LayoutInsertImageParams {
                        sheet_id: target_sheet_id.as_str().to_owned(),
                        path: Some(path_str),
                        ..Default::default()
                    })
                };
                self.window_mut(window_id)?.execute_typed_and_journal(img_cmd)?;
                Ok(Self::completed_file_dialog_outcome(window_id, command_id, &path))
            }
            None => Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
        }
    }

    fn dispatch_native_export_spec_dialog(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &Value,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let spec = native_export_spec_for_command(command_id)
            .ok_or_else(|| DesktopHostError::InvalidInput(format!("unhandled file command `{command_id}`")))?;
        let target_sheet_id = if let Some(kind) = spec.target_kind {
            let sheet_hint = Self::extract_native_export_sheet_hint(params, true)?;
            let win = self.window(window_id)?;
            Some(resolve_native_export_sheet_id_with_hint(win.app().document(), kind, sheet_hint, spec.command)?)
        } else {
            None
        };
        let default_file_name = {
            let win = self.window(window_id)?;
            super::file_names::suggest_export_file_name(win.app().document(), spec, target_sheet_id.as_ref(), params)
        };
        let req = file_dialog_req(spec.command, NativeFileDialogKind::SaveFile, spec.filter_label, spec.extensions, Some(default_file_name));
        match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
            Some(path) => {
                let path_str = path.to_string_lossy().into_owned();
                let export_params = Self::build_native_export_params(spec, target_sheet_id.as_ref(), &path, &path_str, params);
                let mut export_outcome = self.window_mut(window_id)?.execute_and_journal(spec.command, export_params)?;
                if spec.reveal_in_folder
                    && self.window(window_id)?.app().canvas_dialogs.export_figure.open_folder_after_export
                    && let Err(err) = curvebook_platform::reveal_in_file_manager(&path)
                {
                    export_outcome
                        .warnings
                        .push(format!("Exported `{}` successfully, but could not reveal it in the file manager: {err}", path.display()));
                }
                Ok(Self::completed_file_dialog_outcome_with_warnings(window_id, spec.command, &path, &export_outcome.warnings))
            }
            None => Ok(Self::cancelled_file_dialog_outcome(window_id, spec.command)),
        }
    }

    fn extract_native_export_sheet_hint(params: &Value, allow_result_sheet_id: bool) -> Result<Option<&str>, DesktopHostError> {
        let raw_val = params
            .get("sheet_id")
            .filter(|v| !v.is_null())
            .or_else(|| if allow_result_sheet_id { params.get("result_sheet_id").filter(|v| !v.is_null()) } else { None });
        match raw_val {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(other) => Err(DesktopHostError::InvalidInput(format!("invalid target sheet identifier `{other}`: expected string"))),
        }
    }

    fn copy_present_params(dst: &mut serde_json::Map<String, Value>, src: &Value, allowed_keys: &[&str]) {
        let Some(obj) = src.as_object() else {
            return;
        };
        for &key in allowed_keys {
            if let Some(val) = obj.get(key)
                && !val.is_null()
            {
                dst.insert(key.to_owned(), val.clone());
            }
        }
    }

    fn build_native_export_params(
        spec: &NativeExportSpec,
        target_sheet_id: Option<&curvebook_doc::SheetId>,
        path: &std::path::Path,
        path_str: &str,
        caller_params: &Value,
    ) -> Value {
        let mut map = serde_json::Map::new();
        if spec.command == "result.generateReport" {
            let ext_fmt = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("tex") => Some("latex"),
                Some("txt") => Some("plain"),
                Some("md" | "markdown") => Some("markdown"),
                _ => None,
            };
            let report_fmt = ext_fmt
                .or_else(|| {
                    caller_params.get("format").and_then(Value::as_str).map(str::trim).filter(|s| matches!(*s, "plain" | "markdown" | "latex"))
                })
                .unwrap_or("markdown");
            if let Some(sid) = target_sheet_id {
                map.insert(String::from("result_sheet_id"), Value::String(sid.as_str().to_owned()));
            }
            map.insert(String::from("format"), Value::String(report_fmt.to_owned()));
            if let Some(scope) = caller_params.get("scope").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                map.insert(String::from("scope"), Value::String(scope.to_owned()));
            }
            map.insert(String::from("path"), Value::String(path_str.to_owned()));
            return Value::Object(map);
        }

        Self::copy_present_params(&mut map, caller_params, spec.allowed_keys);
        if matches!(spec.command, "table.exportCsv" | "analysis.exportCsv")
            && path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("tsv"))
        {
            map.insert(String::from("delimiter"), Value::String(String::from("\t")));
        }
        let has_multi_pdf = matches!(spec.command, "export.pdf" | "graph.exportPdf")
            && map.get("sheet_ids").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty());
        if !has_multi_pdf && let Some(sid) = target_sheet_id {
            map.insert(String::from("sheet_id"), Value::String(sid.as_str().to_owned()));
        }
        map.insert(String::from("path"), Value::String(path_str.to_owned()));
        Value::Object(map)
    }

    /// Save the active window's project to `target_path` with explicit overwrite confirmation
    /// after the user resolves an external-modification conflict prompt (`R30.1`, `CB-179`).
    ///
    /// # Errors
    /// Returns an error if the window is unknown or saving/checkpointing fails.
    pub fn dispatch_native_save_overwrite(
        &mut self,
        window_id: DesktopWindowId,
        target_path: PathBuf,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        self.execute_native_save_at_path(window_id, "project.save", target_path, true)
    }

    pub(super) fn execute_native_save_with_adapter(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        force_dialog: bool,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let (existing_path, doc_title) = self
            .window(window_id)
            .ok()
            .map_or((None, String::new()), |win| (win.app().session().file_path().map(Path::to_path_buf), win.app().document().title.clone()));
        let target_path = if !force_dialog && let Some(path) = existing_path {
            path
        } else {
            let suggested = super::file_names::suggest_save_as_file_name(existing_path.as_deref(), &doc_title);
            let req = file_dialog_req(command_id, NativeFileDialogKind::SaveFile, "CurveBook Project", &["curvebook"], Some(suggested));
            match adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? {
                Some(path) => path,
                None => return Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
            }
        };
        self.execute_native_save_at_path(window_id, command_id, target_path, false)
    }

    pub(super) fn execute_native_save_at_path(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        target_path: PathBuf,
        allow_overwrite: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let is_unpacked = is_unpacked_project_dir(&target_path) || has_unpacked_dir_suffix(&target_path);
        let path_str = target_path.to_string_lossy().into_owned();
        let win = self.window_mut(window_id)?;
        let save_res =
            win.execute_typed_and_journal_engine(curvebook_engine::EngineCommand::ProjectSave(curvebook_engine::cmd::project::SaveProjectParams {
                path: Some(path_str.clone()),
                return_bytes: None,
                unpacked: Some(is_unpacked),
                overwrite: if allow_overwrite { Some(true) } else { None },
            }));
        let mut save_warnings = match save_res {
            Ok(outcome) => outcome.warnings,
            Err(err) => {
                if err.code == curvebook_doc::ErrorCode::Conflict {
                    let conflict_kind = err.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(Value::as_str);
                    let prompt_kind = match conflict_kind {
                        Some("external_modification") => Some(curvebook_ui_egui::egui_shell::app_modals::WriteConflictKind::ExternalModification),
                        Some("read_only_target") => Some(curvebook_ui_egui::egui_shell::app_modals::WriteConflictKind::ReadOnlyTarget),
                        _ => None,
                    };
                    if let (Some(kind), Some(kind_slug)) = (prompt_kind, conflict_kind) {
                        win.app_mut().egui_views.app_modals.open_write_conflict(curvebook_ui_egui::egui_shell::app_modals::WriteConflictPrompt {
                            kind,
                            path: path_str.clone(),
                            message: err.message().to_owned(),
                        });
                        return Ok(DesktopEventOutcome::command(
                            window_id,
                            format!("native_file_dialog.write_conflict:{kind_slug}"),
                            command_id,
                            Some(json!({ "conflict_kind": kind_slug, "path": path_str, "message": err.message() })),
                        ));
                    }
                }
                return Err(err.into());
            }
        };
        let final_path = win.app().session().file_path().map_or_else(|| target_path.clone(), Path::to_path_buf);
        let final_path_str = final_path.to_string_lossy().into_owned();
        // Clean post-save sessions already hold `file_path` + `file_fingerprint` and WAL checkpoint.
        let already_checkpointed = !win.app().session().is_dirty();
        if !(win.app().session().file_path() == Some(final_path.as_path()) && already_checkpointed) {
            win.app_mut().session_mut().set_file_path(Some(final_path.clone()), true);
        }
        win.refresh_cached_file_identity();
        win.app_mut().record_recent_file(&final_path_str);
        win.dirty_commands.clear();
        win.recovered_unsaved_checkpoint = false;
        if !already_checkpointed && let Err(err) = win.checkpoint_recovery_journal() {
            save_warnings.push(win.record_post_save_recovery_warning(&final_path, &err));
        }
        self.record_local_lease_update(window_id, false);
        self.notify_preferences_changed(window_id);
        Ok(Self::completed_file_dialog_outcome_with_warnings(window_id, command_id, &target_path, &save_warnings))
    }

    pub(super) fn completed_file_dialog_outcome(window_id: DesktopWindowId, command_id: &str, path: &Path) -> DesktopEventOutcome {
        Self::completed_file_dialog_outcome_with_warnings(window_id, command_id, path, &[])
    }

    pub(super) fn dispatch_interchange_export_open(
        &mut self,
        window_id: DesktopWindowId,
        kind: InterchangeExportKind,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        if self.window(window_id)?.app().has_open_modal() {
            return Err(DesktopHostError::DialogBlocked(kind.blocked_error()));
        }
        let preflight = {
            let doc = self.window(window_id)?.app().document();
            match kind {
                InterchangeExportKind::Pzfx => curvebook_format::preflight_pzfx_export(doc),
                InterchangeExportKind::Archive => curvebook_format::preflight_archive_export(doc),
            }
        };
        if preflight.total_dropped_count() > 0 {
            let total_dropped = preflight.total_dropped_count();
            let win = self.window_mut(window_id)?;
            match kind {
                InterchangeExportKind::Pzfx => win.app_mut().open_pzfx_export_confirm_dialog(preflight.clone()),
                InterchangeExportKind::Archive => win.app_mut().open_archive_export_confirm_dialog(preflight.clone()),
            }
            Ok(DesktopEventOutcome::command(
                window_id,
                kind.confirm_action(),
                kind.open_command(),
                Some(json!({ "prompted": true, "total_dropped_count": total_dropped, "preflight": preflight })),
            ))
        } else {
            self.execute_native_interchange_export_with_adapter(window_id, kind, win_locale, adapter)
        }
    }

    pub(super) fn dispatch_interchange_export_direct(
        &mut self,
        window_id: DesktopWindowId,
        kind: InterchangeExportKind,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win_app = self.window(window_id)?.app();
        if win_app.has_open_modal() && !kind.is_own_confirm_dialog(&win_app.canvas_dialogs.active_dialog) {
            return Err(DesktopHostError::DialogBlocked(kind.blocked_error()));
        }
        self.execute_native_interchange_export_with_adapter(window_id, kind, win_locale, adapter)
    }

    pub(super) fn execute_native_interchange_export_with_adapter(
        &mut self,
        window_id: DesktopWindowId,
        kind: InterchangeExportKind,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let cmd = kind.export_command();
        let req = file_dialog_req(
            cmd,
            NativeFileDialogKind::SaveFile,
            tr(win_locale, kind.filter_key()),
            &[kind.extension()],
            Some(String::from(kind.default_file_name())),
        );
        let Some(path) = adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? else {
            return Ok(Self::cancelled_file_dialog_outcome(window_id, cmd));
        };
        let path_str = path.to_string_lossy().into_owned();
        let win = self.window_mut(window_id)?;
        let export_cmd = match kind {
            InterchangeExportKind::Pzfx => curvebook_engine::EngineCommand::ProjectExportPzfx(curvebook_engine::cmd::project::ExportPzfxParams {
                path: Some(path_str),
                return_bytes: Some(false),
            }),
            InterchangeExportKind::Archive => {
                curvebook_engine::EngineCommand::ProjectExportPrism(curvebook_engine::cmd::project::ExportPrismParams {
                    path: Some(path_str),
                    return_bytes: Some(false),
                    experimental: None,
                })
            }
        };
        let export_outcome = win.execute_typed_and_journal(export_cmd)?;
        let status_summary = curvebook_ui_egui::format_pzfx_export_status_summary(Some(&path), &export_outcome.payload, &export_outcome.warnings);
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("path"), json!(path.to_string_lossy()));
        for key in ["data_sheet_count", "info_sheet_count", "total_dropped_count"] {
            if let Some(val) = export_outcome.payload.get(key) {
                payload.insert(key.to_owned(), val.clone());
            }
        }
        payload.insert(String::from("warnings_count"), json!(export_outcome.warnings.len()));
        if !export_outcome.warnings.is_empty() {
            payload.insert(String::from("warnings"), json!(export_outcome.warnings));
        }
        payload.insert(String::from("status_summary"), Value::String(status_summary));
        Ok(DesktopEventOutcome::command(window_id, format!("native_file_dialog.completed:{cmd}"), cmd, Some(Value::Object(payload))))
    }

    pub(super) fn completed_file_dialog_outcome_with_warnings(
        window_id: DesktopWindowId,
        command_id: &str,
        path: &Path,
        warnings: &[String],
    ) -> DesktopEventOutcome {
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("path"), json!(path.to_string_lossy()));
        if !warnings.is_empty() {
            payload.insert(String::from("warnings_count"), json!(warnings.len()));
            payload.insert(String::from("warnings"), json!(warnings));
        }
        DesktopEventOutcome::command(window_id, format!("native_file_dialog.completed:{command_id}"), command_id, Some(Value::Object(payload)))
    }

    pub(super) fn cancelled_file_dialog_outcome(window_id: DesktopWindowId, command_id: &str) -> DesktopEventOutcome {
        DesktopEventOutcome::command(window_id, format!("native_file_dialog.cancelled:{command_id}"), command_id, None)
    }

    /// Write one delimited file per data table into the batch folder (Export All Data Tables, `R10.29`).
    ///
    /// With no `policy`, nothing is written when any planned file already exists in the folder:
    /// the batch is held on the window and the existing-files prompt opens instead, so a repeat
    /// export never silently replaces earlier files.
    pub(super) fn export_all_tables_to_dir(
        &mut self,
        window_id: DesktopWindowId,
        mut batch: PendingAllTablesExport,
        policy: Option<ExistingExportFilePolicy>,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        const COMMAND_ID: &str = "ui.export.allTablesCsv";
        let _ = self.validate_host_path_for_window(Some(window_id), &batch.dir)?;
        let sheets: Vec<(SheetId, String)> = {
            let win = self.window(window_id)?;
            win.app().document().data_sheets.iter().map(|ds| (ds.id.clone(), ds.title.clone())).collect()
        };
        if sheets.is_empty() {
            return Err(DesktopHostError::InvalidInput(String::from("no data tables available to export")));
        }
        let confined_dir = self.open_or_create_export_dir_for_window(Some(window_id), &batch.dir)?;
        let dir = confined_dir.display_root().to_path_buf();
        batch.dir = dir.clone();
        let win = self.window_mut(window_id)?;
        let ext = if batch.delimiter == "\t" { "tsv" } else { "csv" };
        let planned = plan_all_tables_export_names_in_dir(&confined_dir, sheets, ext, policy == Some(ExistingExportFilePolicy::KeepBoth))?;

        if policy.is_none() {
            let mut existing_files: Vec<String> = Vec::new();
            for (_, file_name) in &planned {
                if export_entry_is_occupied_in_dir(&confined_dir, file_name)? {
                    existing_files.push(file_name.clone());
                }
            }
            if !existing_files.is_empty() {
                win.app_mut().open_export_all_tables_conflict_dialog(dir.to_string_lossy().into_owned(), existing_files.clone());
                win.pending_all_tables_export = Some(batch);
                return Ok(DesktopEventOutcome::command(
                    window_id,
                    format!("native_file_dialog.confirm_existing_files:{COMMAND_ID}"),
                    COMMAND_ID,
                    Some(json!({ "path": dir.to_string_lossy(), "existing_files": existing_files, "prompted": true })),
                ));
            }
        }

        // Render and validate every table before modifying any file on disk (`GAP-07-05`).
        let excluded_mode_param = batch.parse_excluded_mode().map_err(DesktopHostError::InvalidInput)?;
        let mut staged_entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(planned.len());
        let mut table_warnings: Vec<String> = Vec::new();
        for (sheet_id, file_name) in planned {
            let outcome =
                win.app_mut().execute_typed(curvebook_engine::EngineCommand::TableExportCsv(curvebook_engine::cmd::table::ExportCsvParams {
                    sheet_id: sheet_id.as_str().to_owned(),
                    path: None,
                    delimiter: Some(batch.delimiter.clone()),
                    decimal_separator: Some(batch.decimal_separator.clone()),
                    neutralize_formulas: None,
                    excluded_mode: excluded_mode_param,
                    include_column_titles: batch.include_column_titles,
                    return_bytes: None,
                }))?;
            for w in outcome.warnings {
                table_warnings.push(format!("{file_name}: {w}"));
            }
            let csv_text = outcome
                .payload
                .get("csv")
                .and_then(Value::as_str)
                .ok_or_else(|| DesktopHostError::InvalidInput(format!("table `{}` export did not produce CSV payload", sheet_id.as_str())))?;
            staged_entries.push((file_name, csv_text.as_bytes().to_vec()));
        }
        let report = write_staged_export_batch_in_dir(&confined_dir, &staged_entries)?;
        let count = report.exported_files.len();
        let mut payload = json!({
            "path": dir.to_string_lossy(),
            "exported_files": report.exported_files,
            "count": count,
            "leftover_files": report.leftover_files,
        });
        table_warnings.extend(report.leftover_files);
        if !table_warnings.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert(String::from("warnings"), json!(table_warnings));
        }
        Ok(DesktopEventOutcome::command(window_id, format!("native_file_dialog.completed:{COMMAND_ID}"), COMMAND_ID, Some(payload)))
    }

    /// Finish or drop the Export All Data Tables batch held at the existing-files prompt.
    ///
    /// `choice` is `replace`, `keep_both`, or `cancel`. The folder comes from the held batch, never
    /// from the caller, so this path cannot be used to write into a folder the user did not pick.
    pub(super) fn resume_all_tables_export(&mut self, window_id: DesktopWindowId, choice: &str) -> Result<DesktopEventOutcome, DesktopHostError> {
        const COMMAND_ID: &str = "ui.export.allTablesCsv";
        let policy = match choice {
            "replace" => Some(ExistingExportFilePolicy::Replace),
            "keep_both" => Some(ExistingExportFilePolicy::KeepBoth),
            "cancel" => None,
            other => {
                return Err(DesktopHostError::InvalidInput(format!(
                    "unknown `on_existing` choice `{other}`; expected `replace`, `keep_both`, or `cancel`"
                )));
            }
        };
        let pending = self.window_mut(window_id)?.pending_all_tables_export.take();
        let Some(policy) = policy else {
            return Ok(Self::cancelled_file_dialog_outcome(window_id, COMMAND_ID));
        };
        let Some(batch) = pending else {
            return Err(DesktopHostError::InvalidInput(String::from(
                "no Export All Data Tables batch is waiting for a decision about existing files",
            )));
        };
        self.export_all_tables_to_dir(window_id, batch, Some(policy))
    }

    pub(super) fn copy_window_preferences(dst: &mut UiApp, src: &UiApp) {
        if dst.locale != src.locale {
            let _ = dst.set_locale(normalize_beta_gui_locale(&src.locale));
        }
        if dst.theme.mode != src.theme.mode {
            dst.set_theme_mode(src.theme.mode);
        }
        if (dst.ui_scale() - src.ui_scale()).abs() > 0.001 {
            let _ = dst.set_ui_scale(src.ui_scale());
        }
        if dst.shortcuts != src.shortcuts {
            dst.shortcuts = src.shortcuts.clone();
        }
        if dst.saved_descriptive_default() != src.saved_descriptive_default() {
            dst.set_saved_descriptive_default(src.saved_descriptive_default().cloned());
        }
        if dst.saved_export_figure_default() != src.saved_export_figure_default() {
            dst.set_saved_export_figure_default(src.saved_export_figure_default().cloned());
        }
        if dst.saved_import_wizard_preset() != src.saved_import_wizard_preset() {
            dst.set_saved_import_wizard_preset(src.saved_import_wizard_preset().cloned());
        }
        if dst.workspace_layout_preferences().fingerprint() != src.workspace_layout_preferences().fingerprint() {
            dst.apply_workspace_layout_preferences(src.workspace_layout_preferences());
        }
        if dst.recent_items() != src.recent_items() {
            dst.set_recent_items(src.recent_items().clone());
        }
        for spec in curvebook_ui_egui::BOOL_PREF_SPECS {
            let val = (spec.get)(src);
            if (spec.get)(dst) != val {
                (spec.set)(dst, val);
            }
        }
    }

    pub(super) fn sync_preferences_from_window(&mut self, source_id: DesktopWindowId) {
        let Some(source) = self.windows.remove(&source_id) else {
            return;
        };
        for win in self.windows.values_mut() {
            Self::copy_window_preferences(&mut win.app, &source.app);
            win.app.sync_views();
        }
        self.windows.insert(source_id, source);
    }

    pub(super) fn persist_window_preferences(&mut self, window_id: DesktopWindowId) {
        if let Some(hook) = self.window_preferences_persist_hook.as_mut()
            && let Some(win) = self.windows.get(&window_id)
        {
            (hook.0)(win.pref_baseline_id, &win.app);
            return;
        }
        if let Some(hook) = self.preferences_persist_hook.as_mut()
            && let Some(win) = self.windows.get(&window_id)
        {
            (hook.0)(&win.app);
        }
    }

    /// Sync updated preferences across open windows and persist `preferences.json` when a persistence hook is attached.
    pub fn notify_preferences_changed(&mut self, window_id: DesktopWindowId) {
        self.sync_preferences_from_window(window_id);
        self.persist_window_preferences(window_id);
    }

    /// Borrow the active [`DesktopHostConfig`].
    #[must_use]
    pub const fn config(&self) -> &DesktopHostConfig {
        &self.config
    }

    /// Number of currently open windows.
    #[must_use]
    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    /// Ordered identifiers of currently open windows.
    #[must_use]
    pub fn window_ids(&self) -> Vec<DesktopWindowId> {
        self.windows.keys().copied().collect()
    }

    /// Identifier of the currently focused window, if any.
    #[must_use]
    pub const fn focused_window_id(&self) -> Option<DesktopWindowId> {
        self.focused_window
    }

    /// Focus an existing open window by `window_id` and return `true` when focus changed.
    ///
    /// # Errors
    /// Returns an error if `window_id` is not an open window.
    pub fn focus_window(&mut self, window_id: DesktopWindowId) -> Result<bool, DesktopHostError> {
        let changed = self.focused_window != Some(window_id);
        let _ = self.handle_window_focused(window_id)?;
        Ok(changed)
    }

    /// Close all clean windows or prompt on the first dirty window (`preferred_window` first if dirty).
    ///
    /// Returns [`CloseDisposition::Closed`] once every open window has closed cleanly.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if closing a window fails.
    pub fn request_app_quit(&mut self, preferred_window: Option<DesktopWindowId>, force: bool) -> Result<DesktopEventOutcome, DesktopHostError> {
        if force {
            for id in self.window_ids() {
                self.persist_window_preferences(id);
            }
            self.close_all_force()?;
            return Ok(DesktopEventOutcome {
                handled: true,
                action: String::from("app.quit"),
                window_id: None,
                close_disposition: Some(CloseDisposition::Closed),
                command_id: Some(String::from("app.quit")),
                ..Default::default()
            });
        }

        let mut ordered = Vec::with_capacity(self.windows.len());
        if let Some(pref) = preferred_window.or(self.focused_window)
            && self.windows.contains_key(&pref)
        {
            ordered.push(pref);
        }
        for id in self.window_ids() {
            if !ordered.contains(&id) {
                ordered.push(id);
            }
        }

        for id in &ordered {
            let is_dirty = self.windows.get(id).is_some_and(DesktopWindowSession::has_unsaved_changes);
            if is_dirty {
                let _ = self.focus_window(*id);
                let dirty_commands = self.windows.get(id).map_or_else(
                    || vec![String::from("unsaved.edits")],
                    |w| {
                        if w.dirty_commands.is_empty() { vec![String::from("unsaved.edits")] } else { w.dirty_commands.clone() }
                    },
                );
                return Ok(DesktopEventOutcome {
                    handled: true,
                    action: String::from("app.quit_prompt_unsaved"),
                    window_id: Some(*id),
                    close_disposition: Some(CloseDisposition::PromptUnsaved { window_id: *id, dirty_commands }),
                    command_id: Some(String::from("app.quit")),
                    ..Default::default()
                });
            }
        }

        for id in ordered {
            self.persist_window_preferences(id);
            let outcome = self.handle_window_close_requested(id, false)?;
            if matches!(outcome.close_disposition, Some(CloseDisposition::PromptUnsaved { .. })) {
                return Ok(outcome);
            }
        }

        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("app.quit"),
            window_id: None,
            close_disposition: Some(CloseDisposition::Closed),
            command_id: Some(String::from("app.quit")),
            ..Default::default()
        })
    }

    /// Immutable reference to an open window session.
    ///
    /// # Errors
    /// Returns an error if `window_id` is not open.
    pub fn window(&self, window_id: DesktopWindowId) -> Result<&DesktopWindowSession, DesktopHostError> {
        self.windows.get(&window_id).ok_or(DesktopHostError::UnknownWindow(window_id))
    }

    /// Mutable reference to an open window session.
    ///
    /// # Errors
    /// Returns [`DesktopHostError::UnknownWindow`] if `window_id` is not open.
    pub fn window_mut(&mut self, window_id: DesktopWindowId) -> Result<&mut DesktopWindowSession, DesktopHostError> {
        self.windows.get_mut(&window_id).ok_or(DesktopHostError::UnknownWindow(window_id))
    }

    /// Immutable reference to the currently focused window, if any.
    #[must_use]
    pub fn focused_window(&self) -> Option<&DesktopWindowSession> {
        self.focused_window.and_then(|id| self.windows.get(&id))
    }

    /// Last plain/TSV/SVG text copied via [`super::DesktopHostEvent::ClipboardCopy`].
    #[must_use]
    pub fn clipboard_text(&self) -> Option<&str> {
        self.clipboard_text.as_deref()
    }

    /// Last multi-flavor [`ClipboardBundle`] built from a graph/layout [`super::DesktopHostEvent::ClipboardCopy`].
    #[must_use]
    pub fn clipboard_bundle(&self) -> Option<&ClipboardBundle> {
        self.clipboard_bundle.as_ref()
    }

    /// Total number of full `scan_recovery_root` directory walks performed by
    /// concurrent-open lease checks on this runtime (`CB-347`).
    #[doc(hidden)]
    #[must_use]
    pub const fn concurrent_lease_scan_count(&self) -> u64 {
        self.concurrent_lease_scan_count
    }

    /// Return the ID of an already-open window whose active project path refers to the same file
    /// as `path`, if any (`R30.1`, `CB-179`, `CB-347`).
    ///
    /// Resolves `path`'s identity/canonical form at most once (`O(1)` syscalls) and compares
    /// against each window's cached `(FileIdentity, canonical_path)`, falling back to
    /// [`curvebook_platform::paths_refer_to_same_file`] if a window's `Session::file_path` was
    /// mutated directly outside host hooks.
    #[must_use]
    pub fn find_open_window_for_path(&self, path: &Path) -> Option<DesktopWindowId> {
        let mut target_resolved: Option<(Option<FileIdentity>, Option<PathBuf>)> = None;
        self.windows.iter().find_map(|(&id, win)| {
            let open_path = win.app().session().file_path()?;
            if open_path == path {
                return Some(id);
            }
            if win.cached_file_path.as_deref() != Some(open_path) {
                return curvebook_platform::paths_refer_to_same_file(open_path, path).then_some(id);
            }
            let (target_identity, target_canonical) = target_resolved.get_or_insert_with(|| super::session::resolve_path_identity(path));
            let same_identity = target_identity.is_some() && *target_identity == win.cached_file_identity;
            let same_canonical = target_canonical.is_some() && *target_canonical == win.cached_file_canonical;
            (same_identity || same_canonical).then_some(id)
        })
    }

    /// Open a new desktop window with an optional initial project/template/CSV file.
    ///
    /// If `initial_file` is already open in an existing window, focuses and returns that window
    /// instead of opening a duplicate editor on the same file (`R30.1`, `CB-179`).
    ///
    /// # Errors
    /// Returns an error if loading `initial_file` or initializing crash recovery fails.
    pub fn open_window(&mut self, initial_file: Option<PathBuf>, viewport: ViewportMetrics) -> Result<DesktopWindowId, DesktopHostError> {
        let files: Vec<PathBuf> = match initial_file {
            Some(path) => {
                let validated = validate_path_with_policy(&self.config.path_policy, &path)?;
                if let Some(existing_id) = self.find_open_window_for_path(&validated) {
                    let _ = self.focus_window(existing_id)?;
                    return Ok(existing_id);
                }
                vec![validated]
            }
            None => Vec::new(),
        };
        let (session, startup_warnings) = open_document_from_files_with_warnings(&files)?;
        let attach_recovery = self.config.recovery_root.is_some();
        let id = self.open_window_with_session_and_reuse(session, viewport, attach_recovery, startup_warnings.is_none())?;
        if let Some(sw) = startup_warnings {
            self.record_startup_import_warnings(id, &sw);
        }
        if let Some(first_file) = files.first() {
            if let Ok(win) = self.window_mut(id) {
                win.app_mut().record_recent_file(&first_file.to_string_lossy());
            }
            self.notify_preferences_changed(id);
        }
        Ok(id)
    }

    /// Record non-fatal import warnings emitted while loading startup interchange files into `window_id`.
    pub fn record_startup_import_warnings(&mut self, window_id: DesktopWindowId, startup_warnings: &StartupImportWarnings) {
        if let Ok(win) = self.window_mut(window_id) {
            Self::record_loaded_project_import_warnings(
                win.app_mut(),
                &startup_warnings.path,
                startup_warnings.command_id,
                &startup_warnings.warnings,
            );
        }
    }
}

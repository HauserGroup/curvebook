//! [`UiApp`] preferences, OS adapter helpers, modals, workspace layout, brushing, printing, and shortcuts.

use std::path::{Path, PathBuf};

use curvebook_chart::{PointPt, SourceCellId};
use curvebook_doc::{ProjectDocument, SheetId, TableKind};
use curvebook_engine::{CommandOutcome, Session};
use curvebook_math::SafeClamp;
use curvebook_platform::fs::FileFingerprint;
use curvebook_tools::GridCellCoord;

use crate::control_io::PrintSpoolOutput;
use crate::dialogs_canvas::{ActiveDialog, NoticeKey, NoticeSeverity};
use crate::egui_shell::app_modals::resolve_external_link_display_path;
use crate::error::UiError;
use crate::import_state::SpreadsheetImportRequest;
use crate::menus::ShortcutExecution;
use crate::os_integration::{
    ClipboardBundle, GITHUB_FEEDBACK_URL, OsAdapterStatus, PlatformClipboardAdapter, PlatformUrlOpener, validate_external_url,
};
use crate::shell_state::{
    ActiveModalKind, ClipboardAdapterInner, EqIgnore, ImportWarningItem, ImportWarningsState, UiApp, UrlOpenerInner, same_file_contents,
};
use crate::theme::{UiThemeMode, UiThemeSpec};
use crate::workspace_prefs::{
    DEFAULT_NAV_SPLIT_FRACTION, DEFAULT_UI_SCALE, RecentItemsPreferences, UI_SCALE_STEP, WorkspaceLayoutPreferences, WorkspacePreset, clamp_ui_scale,
};
use crate::{control_io, egui_shell, i18n, interaction, os_integration, workspace_nav};

impl UiApp {
    /// Return the active decoupled number/CSV formatting preference.
    #[must_use]
    pub const fn number_format(&self) -> crate::NumberFormatPreference {
        self.shell.number_format
    }

    /// Resolve the active [`LocalePreset`](i18n::LocalePreset) for numbers, grids, and CSV formatting.
    #[must_use]
    pub fn number_preset(&self) -> i18n::LocalePreset {
        self.shell.number_format.resolve_preset(&self.shell.locale)
    }

    /// Construct [`egui_shell::Tokens`] for the active theme, locale, and number format preference.
    #[must_use]
    pub fn ui_tokens(&self) -> egui_shell::Tokens {
        egui_shell::Tokens::from_theme_spec(&self.theme, &self.locale)
            .with_decimal_separator_override(self.number_format().decimal_separator_override())
    }

    /// Synchronize `locale_preset` and invalidate formatting caches derived from the active number preset.
    pub(crate) fn sync_number_preset(&mut self) {
        self.locale_preset = self.number_preset();
        self.shell.grid.apply_locale_preset(&self.shell.locale_preset);
        self.shell.egui_views.results_view.observed_numeric_widths = None;
        crate::egui_shell::sheet_find_bar::clear_find_caches();
    }

    /// Update the decoupled number/CSV formatting preference and invalidate formatting caches.
    pub fn set_number_format(&mut self, pref: crate::NumberFormatPreference) -> crate::NumberFormatPreference {
        self.number_format = pref;
        self.sync_number_preset();
        self.number_format
    }

    /// Update active UI locale and synchronize its regional numeric/CSV [`LocalePreset`](i18n::LocalePreset).
    pub fn set_locale(&mut self, locale: &str) -> &str {
        let normalized = i18n::normalize_locale(locale);
        self.locale = normalized.to_owned();
        self.sync_number_preset();
        &self.locale
    }

    /// Copy live desktop preferences (locale, number format, theme, scale, shortcuts, defaults,
    /// workspace layout, recent items, and boolean preferences) from `src` onto `self`.
    pub fn copy_preferences_from(&mut self, src: &Self) {
        if self.locale != src.locale {
            let _ = self.set_locale(i18n::normalize_beta_gui_locale(&src.locale));
        }
        if self.number_format() != src.number_format() {
            let _ = self.set_number_format(src.number_format());
        }
        if self.theme.mode != src.theme.mode {
            self.set_theme_mode(src.theme.mode);
        }
        if (self.ui_scale() - src.ui_scale()).abs() > 0.001 {
            let _ = self.set_ui_scale(src.ui_scale());
        }
        if self.shortcuts != src.shortcuts {
            self.shortcuts = src.shortcuts.clone();
        }
        if self.saved_descriptive_default() != src.saved_descriptive_default() {
            self.set_saved_descriptive_default(src.saved_descriptive_default().cloned());
        }
        if self.saved_export_figure_default() != src.saved_export_figure_default() {
            self.set_saved_export_figure_default(src.saved_export_figure_default().cloned());
        }
        if self.saved_import_wizard_preset() != src.saved_import_wizard_preset() {
            self.set_saved_import_wizard_preset(src.saved_import_wizard_preset().cloned());
        }
        if self.workspace_layout_preferences().fingerprint() != src.workspace_layout_preferences().fingerprint() {
            self.apply_workspace_layout_preferences(src.workspace_layout_preferences());
        }
        if self.recent_items() != src.recent_items() {
            self.set_recent_items(src.recent_items().clone());
        }
        for spec in crate::BOOL_PREF_SPECS {
            let val = (spec.get)(src);
            if (spec.get)(self) != val {
                (spec.set)(self, val);
            }
        }
    }

    /// Update active UI theme mode (`Light`, `Dark`, or `HighContrast`) while preserving `ui_scale`.
    pub fn set_theme_mode(&mut self, mode: UiThemeMode) {
        let preserved_scale = clamp_ui_scale(self.theme.ui_scale);
        self.theme = UiThemeSpec::for_mode(mode);
        self.theme.ui_scale = preserved_scale;
    }

    /// Return the current clamped user interface scale factor (`0.75..=3.0`, default `1.0`).
    #[must_use]
    pub fn ui_scale(&self) -> f32 {
        clamp_ui_scale(self.theme.ui_scale)
    }

    /// Set the user interface scale factor (`0.75..=3.0`) and return the clamped value.
    pub fn set_ui_scale(&mut self, scale: f32) -> f32 {
        let clamped = clamp_ui_scale(scale);
        self.theme.ui_scale = clamped;
        clamped
    }

    /// Increase user interface zoom scale by [`UI_SCALE_STEP`] (`Cmd/Ctrl +`).
    pub fn zoom_ui_scale_in(&mut self) -> f32 {
        self.set_ui_scale(self.ui_scale() + UI_SCALE_STEP)
    }

    /// Decrease user interface zoom scale by [`UI_SCALE_STEP`] (`Cmd/Ctrl -`).
    pub fn zoom_ui_scale_out(&mut self) -> f32 {
        self.set_ui_scale(self.ui_scale() - UI_SCALE_STEP)
    }

    /// Reset user interface zoom scale to [`DEFAULT_UI_SCALE`] (`1.0x`, `Cmd/Ctrl 0`).
    pub fn reset_ui_scale(&mut self) -> f32 {
        self.set_ui_scale(DEFAULT_UI_SCALE)
    }

    /// Return the optional user-calibrated physical display PPI override (`48.0..=600.0`).
    #[must_use]
    pub fn display_ppi_override(&self) -> Option<f64> {
        crate::sanitize_display_ppi_override(self.display_ppi_override)
    }

    /// Set or clear the user-calibrated physical display PPI override (`48.0..=600.0`).
    pub fn set_display_ppi_override(&mut self, ppi: Option<f64>) -> Option<f64> {
        let sanitized = crate::sanitize_display_ppi_override(ppi);
        self.display_ppi_override = sanitized;
        sanitized
    }

    /// Look up the localized UI string for `key` under the currently selected locale.
    #[must_use]
    pub fn tr(&self, key: &str) -> &'static str {
        i18n::tr(&self.locale, key)
    }

    /// Borrow the underlying headless [`Session`].
    #[must_use]
    pub const fn session(&self) -> &Session {
        &self.session
    }

    /// Record which authorized linked files the project has now read.
    ///
    /// A file seen for the first time becomes the baseline. A file that had changed on disk is
    /// accepted only when every region linked to it was last read from the current contents, so
    /// importing or relinking one file cannot hide that another one is out of date.
    pub fn sync_external_link_baselines(&mut self) {
        let paths: Vec<PathBuf> = self.session.authorized_external_link_paths().iter().cloned().collect();
        for path in paths {
            let current = self.external_link_watch.0.current_contents(&path);
            let known = self.external_link_watch.0.fingerprints.contains_key(&path);
            if !known || self.linked_regions_read_contents(&path, current.as_ref()) {
                let watch = &mut self.external_link_watch.0;
                watch.changed.remove(&path);
                watch.dismissed.remove(&path);
                watch.fingerprints.insert(path, current);
            }
        }
        self.external_link_watch.0.last_probe = None;
    }

    /// Whether every region linked to `path` was last read from `current`.
    fn linked_regions_read_contents(&self, path: &Path, current: Option<&FileFingerprint>) -> bool {
        let Some(current) = current else {
            return false;
        };
        let digest = curvebook_platform::sha256::digest_to_hex(&current.sha256);
        self.document().data_sheets.iter().flat_map(|ds| &ds.linked_regions).all(|region| {
            let linked_here = resolve_external_link_display_path(self, &region.spec.source)
                .is_some_and(|linked| curvebook_platform::fs::paths_refer_to_same_file(Path::new(&linked), path));
            !linked_here || region.source_digest.as_deref().is_some_and(|read| !read.is_empty() && digest.starts_with(read))
        })
    }

    /// Throttled (>= 5 s) focus-time check for external file modifications among *already-authorized*
    /// linked files. Never auto-overwrites data; records the files for a non-destructive banner.
    pub fn probe_authorized_external_links_on_focus(&mut self) -> bool {
        let now = std::time::Instant::now();
        if let Some(last) = self.external_link_watch.0.last_probe
            && now.duration_since(last) < std::time::Duration::from_secs(5)
        {
            return false;
        }
        self.external_link_watch.0.last_probe = Some(now);
        let authorized: Vec<PathBuf> = self.session.authorized_external_link_paths().iter().cloned().collect();
        let watch = &mut self.external_link_watch.0;
        watch.changed.retain(|path| authorized.contains(path));
        for path in authorized {
            let current = watch.current_contents(&path);
            let baseline = watch.fingerprints.entry(path.clone()).or_insert_with(|| current.clone());
            let unchanged = same_file_contents(baseline.as_ref(), current.as_ref());
            let dismissed = watch.dismissed.get(&path).is_some_and(|seen| same_file_contents(seen.as_ref(), current.as_ref()));
            if unchanged || dismissed {
                watch.changed.remove(&path);
            } else {
                watch.changed.insert(path);
            }
        }
        !watch.changed.is_empty()
    }

    /// Dismiss the non-destructive external file change banner until the next detected modification.
    pub fn dismiss_external_file_changed_banner(&mut self) {
        let watch = &mut self.external_link_watch.0;
        for path in std::mem::take(&mut watch.changed) {
            let seen = watch.last_seen.get(&path).cloned().flatten();
            watch.dismissed.insert(path, seen);
        }
    }

    /// Monotonic counter incremented on every mutating engine/workspace transition.
    #[must_use]
    pub const fn mutation_seq(&self) -> u64 {
        self.shell.mutation_seq.0
    }

    /// Mutably borrow the underlying headless [`Session`].
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// Borrow the active [`ProjectDocument`] stored in [`Session`].
    #[must_use]
    pub fn document(&self) -> &ProjectDocument {
        self.session.document()
    }

    /// Return whether `R10.2` human-path-only enforcement is active (`EguiHumanPathDriver` / parity tests).
    #[must_use]
    pub const fn is_human_path_only(&self) -> bool {
        self.shell.human_path_only
    }

    /// Enable or disable `R10.2` human-path-only enforcement rejecting synthetic semantic bypasses.
    pub fn set_human_path_only(&mut self, enabled: bool) {
        self.human_path_only = enabled;
    }

    /// Install a custom [`PlatformClipboardAdapter`] (such as `StubPlatformClipboardAdapter`)
    /// for deterministic clipboard capture without touching the host OS pasteboard.
    pub fn set_clipboard_adapter(&mut self, adapter: std::sync::Arc<dyn PlatformClipboardAdapter>) {
        self.clipboard_adapter = EqIgnore(ClipboardAdapterInner { adapter, is_custom: true });
    }

    /// Borrow the currently configured [`PlatformClipboardAdapter`].
    #[must_use]
    pub fn clipboard_adapter(&self) -> &dyn PlatformClipboardAdapter {
        self.clipboard_adapter.adapter.as_ref()
    }

    /// Return whether a caller explicitly installed a custom [`PlatformClipboardAdapter`].
    #[must_use]
    pub const fn has_custom_clipboard_adapter(&self) -> bool {
        self.shell.clipboard_adapter.0.is_custom
    }

    /// Install a custom [`PlatformUrlOpener`] (such as [`SystemPlatformUrlOpener::live`](os_integration::SystemPlatformUrlOpener::live) for
    /// interactive desktop windows or `StubPlatformUrlOpener` for deterministic tests).
    pub fn set_url_opener(&mut self, opener: std::sync::Arc<dyn PlatformUrlOpener>) {
        self.url_opener = EqIgnore(UrlOpenerInner { opener, is_custom: true });
    }

    /// Borrow the currently configured [`PlatformUrlOpener`].
    #[must_use]
    pub fn url_opener(&self) -> &dyn PlatformUrlOpener {
        self.url_opener.opener.as_ref()
    }

    /// Return whether a caller explicitly installed a custom [`PlatformUrlOpener`].
    #[must_use]
    pub const fn has_custom_url_opener(&self) -> bool {
        self.url_opener.0.is_custom
    }

    /// Open CurveBook's GitHub issue template chooser ([`GITHUB_FEEDBACK_URL`]) in the configured
    /// [`PlatformUrlOpener`].
    ///
    /// Leaves `canvas_dialogs.active_dialog` untouched (keeping `About CurveBook` open when invoked
    /// from its `Send Feedback` button), never writes to the clipboard, and records a concise
    /// fallback message in `canvas_dialogs.status_banner` when the URL opener reports unavailable.
    ///
    /// # Errors
    /// Returns [`UiError`] if URL validation fails or the configured opener returns an error.
    pub fn open_feedback_on_github(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(GITHUB_FEEDBACK_URL)
    }

    /// Open CurveBook's canonical software citation link (Zenodo concept DOI once minted, else
    /// the canonical repository URL) in the configured [`PlatformUrlOpener`] (`R14.7`).
    ///
    /// Leaves `canvas_dialogs.active_dialog` untouched (keeping `Cite CurveBook` open), never
    /// writes to the clipboard, and records a fallback message in `canvas_dialogs.status_banner`
    /// when the URL opener reports unavailable.
    ///
    /// # Errors
    /// Returns [`UiError`] if URL validation fails or the configured opener returns an error.
    pub fn open_citation_url(&mut self) -> Result<OsAdapterStatus, UiError> {
        let url = curvebook_doc::CURVEBOOK_CITATION.primary_citation_url();
        self.open_allowlisted_url(&url)
    }

    /// Open CurveBook's GitHub repository in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_repository_url(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(curvebook_doc::CURVEBOOK_CITATION.repository_url)
    }

    /// Open the CurveBook help `mailto:` address in the user's mail client (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_help_email(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(crate::os_integration::HELP_MAILTO_URL)
    }

    /// Open CurveBook's online manual in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_manual_website(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(crate::os_integration::MANUAL_WEBSITE_URL)
    }

    /// Open CurveBook's static releases page in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_releases_website(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(crate::os_integration::RELEASES_WEBSITE_URL)
    }

    /// Open CurveBook's GitHub issues page in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_github_issues(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(crate::os_integration::GITHUB_ISSUES_URL)
    }

    /// Open Windows Settings → Apps → Default apps (`ms-settings:defaultapps`, exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_windows_default_apps_settings(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url_with_fallback(
            crate::os_integration::WINDOWS_DEFAULT_APPS_URL,
            "Could not open Windows Default Apps. Open Windows Settings → Apps → Default apps and choose CurveBook.",
        )
    }

    /// Open any exact-match allowlisted CurveBook external URL (including [`ManualTopic`](crate::ManualTopic)
    /// deep-links) via the configured [`PlatformUrlOpener`], respecting `human_path_only` and test stubs.
    ///
    /// # Errors
    /// Returns [`UiError`] if `url` fails allowlist validation or the configured opener returns an error.
    pub fn open_allowlisted_url(&mut self, url: &str) -> Result<OsAdapterStatus, UiError> {
        let fallback = format!("Could not open browser. Visit {url}");
        self.open_allowlisted_url_with_fallback(url, &fallback)
    }

    fn open_allowlisted_url_with_fallback(&mut self, url: &str, fallback: &str) -> Result<OsAdapterStatus, UiError> {
        let status = if !self.url_opener.is_custom && self.is_human_path_only() {
            validate_external_url(url).map_err(UiError::InvalidParam)?;
            OsAdapterStatus::unavailable("os-browser", "browser launch disabled under human_path_only without custom URL opener")
        } else {
            self.url_opener.opener.open_external_url(url).map_err(UiError::InvalidParam)?
        };
        let url_key = NoticeKey::ExternalUrl(url.to_owned());
        if status.available {
            if !self.canvas_dialogs.clear_notice_if_key(&url_key) && self.canvas_dialogs.status_banner.as_deref() == Some(fallback) {
                self.canvas_dialogs.clear_notice();
            }
        } else {
            self.canvas_dialogs.publish_notice(NoticeSeverity::Error, fallback.to_owned(), None, Some(url_key));
        }
        Ok(status)
    }

    /// Record non-fatal warnings from an import command outcome, opening [`ActiveDialog::ImportWarnings`]
    /// when warnings are present or clearing stale warnings on a clean import (`R10.29`).
    ///
    /// Every completed file import ends here (open, drop, the replace-or-merge prompt, and the
    /// background worker), so this is also where a `.prism`/`.pzfx` open is counted towards the
    /// default-handler tip (`R30.9`). Call it exactly once per completed import.
    pub fn record_import_warnings(&mut self, command_id: &str, source_label: &str, outcome: &CommandOutcome) {
        self.egui_views.center_stage.record_external_scientific_open(command_id);
        self.record_import_warnings_with_modal(command_id, source_label, outcome, true);
    }

    /// Record non-fatal import warnings onto `self.import_warnings`, optionally opening
    /// [`ActiveDialog::ImportWarnings`] (`open_modal = false` is used by the unified spreadsheet
    /// import preview, which already displays warnings inline prior to commit).
    pub fn record_import_warnings_with_modal(&mut self, command_id: &str, source_label: &str, outcome: &CommandOutcome, open_modal: bool) {
        let mut items = Vec::new();
        if let Some(arr) = outcome.payload.get("warnings").and_then(serde_json::Value::as_array) {
            for entry in arr {
                if let Some(obj) = entry.as_object() {
                    let kind = obj.get("kind").and_then(serde_json::Value::as_str).unwrap_or("warning").trim().to_owned();
                    let source = obj.get("source").and_then(serde_json::Value::as_str).unwrap_or("").trim().to_owned();
                    let message = obj.get("message").and_then(serde_json::Value::as_str).unwrap_or("").trim().to_owned();
                    if !message.is_empty() {
                        items.push(ImportWarningItem { kind, source, message });
                    }
                } else if let Some(msg) = entry.as_str() {
                    let trimmed = msg.trim();
                    if !trimmed.is_empty() {
                        items.push(ImportWarningItem { kind: String::from("warning"), source: source_label.to_owned(), message: trimmed.to_owned() });
                    }
                }
            }
        }
        if items.is_empty() && !outcome.warnings.is_empty() {
            for msg in &outcome.warnings {
                let trimmed = msg.trim();
                if !trimmed.is_empty() {
                    items.push(ImportWarningItem { kind: String::from("warning"), source: source_label.to_owned(), message: trimmed.to_owned() });
                }
            }
        }
        if items.is_empty() {
            self.import_warnings = ImportWarningsState::default();
            if self.canvas_dialogs.active_dialog == ActiveDialog::ImportWarnings {
                self.canvas_dialogs.active_dialog = ActiveDialog::None;
            }
        } else {
            self.import_warnings = ImportWarningsState {
                source_label: source_label.to_owned(),
                command_id: command_id.to_owned(),
                warnings: items,
                panel_open: open_modal,
            };
            if open_modal {
                self.canvas_dialogs.active_dialog = ActiveDialog::ImportWarnings;
            }
        }
    }

    /// Open the unified desktop spreadsheet import preview (`ActiveDialog::ImportDataPreview`)
    /// from one typed [`SpreadsheetImportRequest`] (`R10.38`).
    ///
    /// Returns `Err` when another blocking modal dialog is already open or when `request.path`
    /// fails validation or file loading under `session.path_policy()`.
    pub fn open_spreadsheet_import_request(&mut self, request: &SpreadsheetImportRequest) -> Result<(), UiError> {
        if self.has_open_modal() && self.canvas_dialogs.active_dialog != ActiveDialog::ImportDataPreview {
            return Err(UiError::DialogBlocked(String::from(
                "cannot import files while another dialog is open; close or finish the current dialog first",
            )));
        }
        let policy = self.session.path_policy().clone();
        let project_has_content = self.document().total_sheet_count() > 0 || self.session.is_dirty();
        if let Some(ref path) = request.path {
            self.grid.import.load_from_path(path, &policy, project_has_content).map_err(UiError::InvalidParam)?;
        } else {
            self.grid.import.open_empty(&policy, project_has_content);
        }
        self.canvas_dialogs.open_import_data_preview();
        Ok(())
    }

    /// Single derived priority view of the highest-priority open modal dialog (`W3`).
    ///
    /// Stacked modal storage (for example `write_conflict_prompt` layered over `unsaved_changes_open`
    /// during Save & Close) stays intact, while `has_open_modal`, `HybridCoexistenceArbiter`, and
    /// `render_app_modal` all derive their active modal decision from this single function.
    #[must_use]
    pub fn active_modal_kind(&self) -> Option<ActiveModalKind> {
        self.active_modal_kind_with_views(&self.egui_views, false)
    }

    /// Derive the highest-priority open modal using explicit `views` and host close-dialog state (`W3`).
    #[must_use]
    pub fn active_modal_kind_with_views(&self, views: &egui_shell::EguiShellViewState, host_close_dialog_open: bool) -> Option<ActiveModalKind> {
        if let Some(app_modal) = Self::active_app_modal_kind(&views.app_modals, host_close_dialog_open) {
            return Some(app_modal);
        }
        if self.grid.variables_dialog.open {
            return Some(ActiveModalKind::ManageVariables);
        }
        if self.grid.import.open {
            return Some(ActiveModalKind::ImportWizard);
        }
        if views.transform_modals.open_kind.is_some() {
            return Some(ActiveModalKind::TransformModal);
        }
        if views.leading_dock.delete_confirm.is_some() {
            return Some(ActiveModalKind::NavDeleteConfirm);
        }
        if views.trailing_studio.mv.overwrite_confirm.is_some() {
            return Some(ActiveModalKind::FormulaOverwriteConfirm);
        }
        if views.progress_modal.is_some() {
            return Some(ActiveModalKind::ProgressModal);
        }
        if self.canvas_dialogs.active_dialog != ActiveDialog::None {
            return Some(ActiveModalKind::CanvasDialog);
        }
        None
    }

    /// Derive the highest-priority app-modal layer (`WriteConflict`, `UnsavedChanges`, `RecoveryPrompt`,
    /// `Preferences`, `FindReplace`, `ShellAction`) shared by [`Self::active_modal_kind_with_views`] and
    /// `app_modals::render_app_modal` (`W3`).
    #[must_use]
    pub fn active_app_modal_kind(app_modals: &egui_shell::app_modals::AppModalsEguiState, host_close_dialog_open: bool) -> Option<ActiveModalKind> {
        if app_modals.write_conflict_prompt.is_some() {
            Some(ActiveModalKind::WriteConflict)
        } else if host_close_dialog_open || app_modals.unsaved_changes_open {
            Some(ActiveModalKind::UnsavedChanges)
        } else if app_modals.recovery_prompt.is_some() {
            Some(ActiveModalKind::RecoveryPrompt)
        } else if app_modals.preferences_open {
            Some(ActiveModalKind::Preferences)
        } else if app_modals.find_replace_open {
            Some(ActiveModalKind::FindReplace)
        } else if app_modals.shell_action.is_some() {
            Some(ActiveModalKind::ShellAction)
        } else {
            None
        }
    }

    /// Return `true` when any modal dialog or blocking overlay is currently open (`GAP-07-04`, `W3`).
    #[must_use]
    pub fn has_open_modal(&self) -> bool {
        self.active_modal_kind().is_some()
    }

    /// Open the replace-or-merge confirmation modal before importing a multi-sheet file (`R10.29`).
    ///
    /// Returns `false` without altering UI state if another modal dialog is already open (`GAP-07-04`).
    pub fn open_import_project_mode_dialog(&mut self, command_id: impl Into<String>, path: impl Into<String>, has_unsaved_changes: bool) -> bool {
        if self.has_open_modal() {
            return false;
        }
        self.canvas_dialogs.active_dialog = ActiveDialog::ImportProjectMode { command_id: command_id.into(), path: path.into(), has_unsaved_changes };
        true
    }

    /// Open the existing-files prompt for Export All Data Tables before anything is written (`R10.29`).
    pub fn open_export_all_tables_conflict_dialog(&mut self, dir: impl Into<String>, existing_files: Vec<String>) {
        self.canvas_dialogs.active_dialog = ActiveDialog::ExportAllTablesExistingFiles { dir: dir.into(), existing_files };
    }

    /// Open the `.pzfx` pre-export confirmation modal summarizing non-tabular dropped items (§4.2).
    pub fn open_pzfx_export_confirm_dialog(&mut self, preflight: curvebook_format::PzfxExportPreflight) {
        if self.has_open_modal() {
            return;
        }
        self.canvas_dialogs.active_dialog = ActiveDialog::PzfxExportConfirm { preflight };
    }

    /// Open the `.prism` pre-export confirmation modal summarizing non-tabular dropped items (§6.3).
    pub fn open_archive_export_confirm_dialog(&mut self, preflight: curvebook_format::PzfxExportPreflight) {
        if self.has_open_modal() {
            return;
        }
        self.canvas_dialogs.active_dialog = ActiveDialog::ArchiveExportConfirm { preflight };
    }

    /// Copy all recorded import warnings to the configured [`PlatformClipboardAdapter`].
    ///
    /// # Errors
    /// Returns [`UiError`] if the clipboard adapter reports an error.
    pub fn copy_import_warnings_to_clipboard(&mut self) -> Result<(String, OsAdapterStatus), UiError> {
        let text = self.import_warnings.format_plain_text();
        let status = self.write_clipboard_text(&text)?;
        let (severity, msg) = if status.available {
            (NoticeSeverity::Info, String::from("Copied import warnings to clipboard."))
        } else {
            (NoticeSeverity::Warning, String::from("Prepared import warnings text (host clipboard unavailable in this session)."))
        };
        self.canvas_dialogs.publish_notice(severity, msg, None, Some(NoticeKey::Operation(String::from("import_warnings.copy"))));
        Ok((text, status))
    }

    pub(crate) fn write_clipboard_text(&self, text: &str) -> Result<OsAdapterStatus, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        Ok(self.clipboard_adapter.adapter.write_text(text)?)
    }

    pub(crate) fn write_clipboard_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        Ok(self.clipboard_adapter.adapter.write_bundle(bundle)?)
    }

    pub(crate) fn read_clipboard_text(&self) -> Result<OsAdapterStatus, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        Ok(self.clipboard_adapter.adapter.read_text()?)
    }

    /// Text to paste: the system clipboard, or the last text copied inside the app when the system
    /// clipboard is absent or empty.
    ///
    /// # Errors
    /// Returns the clipboard error when a clipboard exists but could not be read. The last internal
    /// copy may then be out of date, so it is not used.
    pub(crate) fn read_paste_text(&self) -> Result<Option<String>, UiError> {
        let status = self.read_clipboard_text()?;
        Ok(status
            .text
            .filter(|text| status.available && !text.is_empty())
            .or_else(|| self.interaction.last_clipboard_text.clone().filter(|text| !text.is_empty())))
    }

    pub(crate) fn read_clipboard_image(&self) -> Result<Option<Vec<u8>>, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(None);
        }
        Ok(self.clipboard_adapter.adapter.read_image_bytes()?)
    }

    /// Borrow the remembered recent files and folders list (`R10.32`).
    #[must_use]
    pub const fn recent_items(&self) -> &RecentItemsPreferences {
        &self.recent_items
    }

    /// Replace the remembered recent files and folders list (hydrated from `preferences.json`; `R10.32`).
    pub fn set_recent_items(&mut self, items: RecentItemsPreferences) {
        self.recent_items = items.normalized();
    }

    /// Record a recently opened or saved file path (and its parent folder; `R10.32`).
    pub fn record_recent_file(&mut self, path: &str) {
        self.recent_items.record_file(path);
    }

    /// Record a recently used folder path (`R10.32`).
    pub fn record_recent_folder(&mut self, path: &str) {
        self.recent_items.record_folder(path);
    }

    /// Clear all remembered recent files and folders (`R10.32`).
    pub fn clear_recent_items(&mut self) {
        self.recent_items.clear();
    }

    /// Capture the active workspace pane visibility, width, and split settings for `preferences.json` (`R10.41`).
    #[must_use]
    pub fn workspace_layout_preferences(&self) -> WorkspaceLayoutPreferences {
        let prefs = WorkspaceLayoutPreferences {
            navigator_open: self.nav.navigator_open,
            family_open: self.family_open,
            inspector_open: self.nav.inspector_open,
            leading_collapsed_rail: self.egui_views.leading_collapsed_rail,
            trailing_collapsed_rail: self.egui_views.trailing_collapsed_rail,
            leading_width_pt: self.egui_views.leading_width_pt,
            trailing_width_pt: self.egui_views.trailing_width_pt,
            nav_split_fraction: Some(self.egui_views.leading_dock.nav_split_fraction),
        };
        prefs.normalized()
    }

    /// Hydrate remembered pane visibility, width, and split settings from `preferences.json` (`R10.41`).
    pub fn apply_workspace_layout_preferences(&mut self, prefs: WorkspaceLayoutPreferences) {
        let norm = prefs.normalized();
        self.nav.navigator_open = norm.navigator_open;
        self.family_open = norm.family_open;
        self.nav.inspector_open = norm.inspector_open;
        {
            self.egui_views.leading_collapsed_rail = norm.leading_collapsed_rail;
            self.egui_views.trailing_collapsed_rail = norm.trailing_collapsed_rail;
            self.egui_views.leading_width_pt = norm.leading_width_pt;
            self.egui_views.trailing_width_pt = norm.trailing_width_pt;
            self.egui_views.leading_dock.nav_split_fraction = norm.nav_split_fraction.unwrap_or(DEFAULT_NAV_SPLIT_FRACTION);
        }
        self.reconcile_focus_after_pane_visibility_change();
    }

    /// Apply one of the named [`WorkspacePreset`] configurations to pane visibility, rail state,
    /// dock widths, and Navigator/Linked sheets split ratio (`R31.2`).
    pub fn apply_workspace_preset(&mut self, preset: WorkspacePreset) {
        self.apply_workspace_layout_preferences(preset.preferences());
        self.egui_views.leading_dock.nav_split_fraction = preset.nav_split_fraction();
        self.egui_views.leading_flyout_open = false;
        self.egui_views.trailing_flyout_open = false;
    }

    /// Return the [`WorkspacePreset`] matching the current layout preferences, if any.
    #[must_use]
    pub fn active_workspace_preset(&self) -> Option<WorkspacePreset> {
        WorkspacePreset::from_preferences(self.workspace_layout_preferences())
    }

    /// Return the next [`WorkspacePreset`] to apply when cycling presets without an explicit argument.
    #[must_use]
    pub fn next_workspace_preset(&self) -> WorkspacePreset {
        self.active_workspace_preset().map_or(WorkspacePreset::Default, WorkspacePreset::next)
    }

    /// Restore the default workspace layout (Navigator shown, Family open, Inspector collapsed to rail,
    /// default pane widths; `R10.41`, `R31.9`, `I4.6`).
    pub fn reset_workspace_layout(&mut self) {
        self.apply_workspace_preset(WorkspacePreset::Default);
    }

    pub(crate) fn reconcile_focus_after_pane_visibility_change(&mut self) {
        if !self.is_workspace_pane_visible(workspace_nav::ActiveWorkspacePane::Navigator) {
            if self.focus_widget_id.as_deref().is_some_and(|id| id.starts_with("nav.") || id.starts_with("navigator.") || id.starts_with("family.")) {
                self.focus_widget_id = None;
            }
            if matches!(self.nav.active_pane, workspace_nav::ActiveWorkspacePane::Navigator | workspace_nav::ActiveWorkspacePane::FamilyStrip) {
                self.nav.active_pane = workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
            }
        } else if !self.is_workspace_pane_visible(workspace_nav::ActiveWorkspacePane::FamilyStrip) {
            if self.focus_widget_id.as_deref().is_some_and(|id| id.starts_with("family.")) {
                self.focus_widget_id = None;
            }
            if self.nav.active_pane == workspace_nav::ActiveWorkspacePane::FamilyStrip {
                self.nav.active_pane = workspace_nav::ActiveWorkspacePane::Navigator;
            }
        }
        if !self.is_workspace_pane_visible(workspace_nav::ActiveWorkspacePane::Inspector) {
            if self.focus_widget_id.as_deref().is_some_and(|id| id.starts_with("inspector.")) {
                self.focus_widget_id = None;
            }
            if self.nav.active_pane == workspace_nav::ActiveWorkspacePane::Inspector {
                self.nav.active_pane = workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
            }
        }
    }

    pub(crate) fn toggle_navigator_pane(&mut self) -> bool {
        if self.nav.navigator_open && !self.egui_views.leading_collapsed_rail {
            self.nav.navigator_open = false;
            self.egui_views.leading_collapsed_rail = false;
        } else {
            self.nav.navigator_open = true;
            self.egui_views.leading_collapsed_rail = false;
        }
        self.reconcile_focus_after_pane_visibility_change();
        self.nav.navigator_open
    }

    pub(crate) fn toggle_inspector_pane(&mut self) -> bool {
        if self.nav.inspector_open && !self.egui_views.trailing_collapsed_rail {
            self.nav.inspector_open = false;
            self.egui_views.trailing_collapsed_rail = false;
        } else {
            self.nav.inspector_open = true;
            self.egui_views.trailing_collapsed_rail = false;
        }
        self.reconcile_focus_after_pane_visibility_change();
        self.nav.inspector_open
    }

    pub(crate) fn toggle_family_pane(&mut self) -> bool {
        self.family_open = !self.family_open;
        self.reconcile_focus_after_pane_visibility_change();
        self.family_open
    }

    /// Return whether `pane` is currently visible in the workspace layout.
    #[must_use]
    pub fn is_workspace_pane_visible(&self, pane: workspace_nav::ActiveWorkspacePane) -> bool {
        let (lead_expanded, trail_expanded) =
            (self.nav.navigator_open && !self.egui_views.leading_collapsed_rail, self.nav.inspector_open && !self.egui_views.trailing_collapsed_rail);

        match pane {
            workspace_nav::ActiveWorkspacePane::Navigator => lead_expanded,
            workspace_nav::ActiveWorkspacePane::FamilyStrip => lead_expanded && self.family_open,
            workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid => true,
            workspace_nav::ActiveWorkspacePane::Inspector => trail_expanded,
            workspace_nav::ActiveWorkspacePane::FloatingNotes => {
                !self.nav.gallery.open
                    && !self.nav.welcome.open
                    && self.document().total_sheet_count() > 0
                    && self.document().active_sheet_id.as_ref().is_some_and(|id| !workspace_nav::sheet_floating_notes(self.document(), id).is_empty())
            }
        }
    }

    /// Ordered list of currently visible workspace focus panes.
    #[must_use]
    pub fn visible_workspace_panes(&self) -> Vec<workspace_nav::ActiveWorkspacePane> {
        workspace_nav::ActiveWorkspacePane::CYCLE_ORDER.into_iter().filter(|&p| self.is_workspace_pane_visible(p)).collect()
    }

    /// Cycle keyboard focus across currently visible workspace panes (`F6` / `Shift+F6`).
    pub fn cycle_focus_pane(&mut self, reverse: bool) -> workspace_nav::ActiveWorkspacePane {
        let visible = self.visible_workspace_panes();
        if visible.is_empty() {
            self.nav.active_pane = workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
            return self.nav.active_pane;
        }
        let next = if let Some(pos) = visible.iter().position(|&p| p == self.nav.active_pane) {
            let idx = if reverse { (pos + visible.len() - 1) % visible.len() } else { (pos + 1) % visible.len() };
            visible[idx]
        } else if reverse {
            visible[visible.len() - 1]
        } else {
            visible[0]
        };
        self.nav.active_pane = next;
        self.focus_widget_id = None;
        next
    }

    /// Synchronize `self.brushed_cell` and `self.brushed_points` from a grid cell selection (`QOL-5`).
    pub fn brush_from_grid_cell(&mut self, data_sheet_id: &SheetId, coord: GridCellCoord) {
        let brushed = SourceCellId { sheet_id: data_sheet_id.clone(), row: coord.row, col: coord.col, subcol: coord.subcol };
        self.brushed_cell = Some(brushed.clone());
        self.brushed_points = vec![brushed];
    }

    /// Synchronize `self.brushed_cell` and `self.brushed_points` from all currently selected
    /// rows/cells on `data_sheet_id` (`WF-22`).
    pub fn sync_brush_from_grid_selection(&mut self, data_sheet_id: &SheetId) {
        let Some(sheet) = self.session.document().data_sheet(data_sheet_id) else {
            return;
        };
        let coords = self.grid.all_selected_coords(sheet);
        let points: Vec<SourceCellId> =
            coords.into_iter().map(|c| SourceCellId { sheet_id: data_sheet_id.clone(), row: c.row, col: c.col, subcol: c.subcol }).collect();
        self.brushed_cell = points.first().cloned();
        self.brushed_points = points;
    }

    /// Hit-test a graph/layout scene coordinate (`PointPt`) and mirror the matching data cell into
    /// `self.brushed_cell` and `self.brushed_points` (`QOL-5`).
    pub fn brush_point_from_graph_pt(&mut self, graph_sheet_id: &SheetId, scene_pt: PointPt, tolerance_pt: f64) -> Option<SourceCellId> {
        let scene = self.session.render_sheet_scene(graph_sheet_id).ok()?;
        let hit = scene.hit_test_point(scene_pt, tolerance_pt)?;
        let brushed = hit.source_cell.clone();
        if let Some(ds) = self.session.document().data_sheet(&brushed.sheet_id)
            && self.session.document().active_sheet_id.as_ref() == Some(&brushed.sheet_id)
        {
            let _ = ds;
            self.grid.select_single_for_sheet(&brushed.sheet_id, GridCellCoord::new(brushed.row, brushed.col, brushed.subcol));
        }
        self.brushed_cell = Some(brushed.clone());
        self.brushed_points = vec![brushed.clone()];
        Some(brushed)
    }

    /// Clear any active data/graph point brush highlight (`QOL-5`).
    pub fn clear_brush(&mut self) {
        self.brushed_cell = None;
        self.brushed_points.clear();
    }

    /// Open the interactive `Print...` dialog for the active (or first printable) sheet (`R5.4`).
    pub fn open_print_dialog(&mut self) {
        let active = self.session.document().active_sheet_id.clone();
        self.open_print_dialog_for(active.as_ref());
    }

    /// Open the interactive `Print...` dialog targeting `sheet_id` (`R5.4`).
    pub fn open_print_dialog_for(&mut self, sheet_id: Option<&SheetId>) {
        let printers = os_integration::discover_os_printers();
        self.shell.canvas_dialogs.open_print_dialog(self.session.document(), sheet_id, printers);
    }

    /// Update desired print copy count (`1..=999`) inside `canvas_dialogs.print`.
    pub fn update_print_dialog_copies(&mut self, copies: u16) -> u16 {
        self.canvas_dialogs.print.update_copies(copies)
    }

    /// Select an OS printer queue name (`None` for host default) inside `canvas_dialogs.print`.
    pub fn select_print_dialog_printer(&mut self, printer: Option<String>) {
        self.canvas_dialogs.print.select_printer(printer);
    }

    /// Update print scale percentage (`10.0..=400.0`) inside `canvas_dialogs.print`.
    pub fn update_print_dialog_scale(&mut self, scale_percent: f64) {
        self.canvas_dialogs.print.set_scale_percent(scale_percent);
    }

    /// Toggle publication crop marks and optional bleed margin on `canvas_dialogs.print`.
    pub fn update_print_dialog_crop_marks(&mut self, crop_marks: bool, bleed_pt: Option<f64>) {
        self.canvas_dialogs.print.job.crop_marks = crop_marks;
        if let Some(bleed) = bleed_pt
            && bleed.is_finite()
            && bleed >= 0.0
        {
            self.canvas_dialogs.print.job.bleed_pt = bleed;
        }
    }

    /// Spool the active `PrintDialogState` into a physical-scale PDF and optionally submit to the OS spooler.
    ///
    /// # Errors
    /// Returns [`UiError`] if no printable sheet exists, PDF generation fails, or OS spool submission fails.
    pub fn execute_print_dialog_spool(&mut self, submit_to_os: bool) -> Result<PrintSpoolOutput, UiError> {
        self.execute_print_dialog_spool_with_status(submit_to_os).map(|(spool, _)| spool)
    }

    pub(crate) fn execute_print_dialog_spool_with_status(
        &mut self,
        submit_to_os: bool,
    ) -> Result<(PrintSpoolOutput, Option<OsAdapterStatus>), UiError> {
        let spool = self.canvas_dialogs.print.job.spool_pdf(&self.session).map_err(UiError::InvalidParam)?;
        self.canvas_dialogs.print.last_spool_bytes = spool.pdf_bytes.len();
        let copies = self.canvas_dialogs.print.copies.clamp_or_lo(1, 999);
        if submit_to_os {
            let printer = self.canvas_dialogs.print.selected_printer.as_deref();
            let status = os_integration::submit_os_print_job_with_copies(&spool, printer, copies).map_err(UiError::InvalidParam)?;
            self.canvas_dialogs.print.last_status =
                Some(format!("{} ({copies} copy/copies, {} page(s), {} bytes)", status.detail, spool.page_count, spool.pdf_bytes.len()));
            Ok((spool, Some(status)))
        } else {
            self.canvas_dialogs.print.last_status = Some(format!(
                "Spooled {} bytes ({} page(s), {:.0}% scale, {copies} copy/copies)",
                spool.pdf_bytes.len(),
                spool.page_count,
                spool.scale_percent
            ));
            Ok((spool, None))
        }
    }

    /// Enable or disable live OS system print dialog launches for this [`UiApp`].
    ///
    /// Interactive desktop windows enable this at startup; headless and test sessions leave it
    /// `false` so OS print dialogs never spawn unless `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set.
    pub const fn set_live_os_print_dialog(&mut self, allow: bool) {
        self.allow_live_os_print_dialog = allow;
    }

    /// Returns whether live OS system print dialog launches are enabled for this [`UiApp`].
    #[must_use]
    pub const fn live_os_print_dialog(&self) -> bool {
        self.allow_live_os_print_dialog
    }

    /// Spool the active `PrintDialogState` and open the native OS system print dialog (falling back
    /// to OS PDF preview when a native print portal is unavailable).
    ///
    /// # Errors
    /// Returns [`UiError`] if spooling or staging fails.
    pub fn open_system_print_dialog(&mut self) -> Result<OsAdapterStatus, UiError> {
        let spool = self.execute_print_dialog_spool(false)?;
        let title = self.canvas_dialogs.print.job.title.as_deref().unwrap_or("curvebook-print");
        let status =
            os_integration::open_os_system_print_dialog_titled(&spool, title, self.allow_live_os_print_dialog).map_err(UiError::InvalidParam)?;
        self.canvas_dialogs.print.last_status = Some(status.detail.clone());
        Ok(status)
    }

    /// Spool the active `PrintDialogState` and stage a `<title>.pdf` preview via
    /// [`os_integration::open_os_print_preview_dialog_titled_with_launch`].
    ///
    /// # Errors
    /// Returns [`UiError`] if spooling or staging fails.
    pub fn preview_print_dialog_spool(&mut self) -> Result<OsAdapterStatus, UiError> {
        let spool = self.execute_print_dialog_spool(false)?;
        let title = self.canvas_dialogs.print.job.title.as_deref().unwrap_or("curvebook-print");
        let status = os_integration::open_os_print_preview_dialog_titled_with_launch(&spool, title, self.allow_live_os_print_dialog)
            .map_err(UiError::InvalidParam)?;
        self.canvas_dialogs.print.last_status = Some(status.detail.clone());
        Ok(status)
    }

    /// Preview a table archetype conversion cleanly via `table.convertArchetype` (`QOL-1`).
    ///
    /// # Errors
    /// Returns [`UiError`] when preview execution fails.
    pub fn preview_convert_archetype(&mut self, sheet_id: &SheetId, target_kind: TableKind) -> Result<(), UiError> {
        {
            let ds = self
                .session
                .document()
                .data_sheet(sheet_id)
                .ok_or_else(|| UiError::NotFound(format!("data sheet `{}` not found", sheet_id.as_str())))?;
            self.shell.canvas_dialogs.convert_archetype.open_for_sheet(ds);
        }
        self.canvas_dialogs.convert_archetype.set_target_kind(target_kind);
        let intent = self
            .canvas_dialogs
            .convert_archetype
            .preview_intent()
            .ok_or_else(|| UiError::NotFound(String::from("no data sheet bound for archetype conversion preview")))?;
        let outcome = self.execute_session_ui_cmd(&intent.command_id, intent.params)?;
        self.canvas_dialogs.convert_archetype.apply_preview_payload(&outcome.payload);
        self.canvas_dialogs.active_dialog = ActiveDialog::ConvertArchetype { sheet_id: sheet_id.clone() };
        Ok(())
    }

    /// Commit the active table archetype conversion after any required `allow_lossy` opt-in (`QOL-1`).
    ///
    /// # Errors
    /// Returns [`UiError`] if lossy conversion is unconfirmed or engine execution fails.
    pub fn commit_convert_archetype(&mut self) -> Result<CommandOutcome, UiError> {
        let intent = self.canvas_dialogs.convert_archetype.commit_intent().map_err(UiError::InvalidParam)?;
        let outcome = self.execute_command(&intent.command_id, intent.params)?;
        self.canvas_dialogs.close_dialog();
        Ok(outcome)
    }

    /// Dispatch a keyboard shortcut combination (such as `"F6"`, `"Shift+F6"`, or a customized
    /// binding) through `self.shortcuts`.
    ///
    /// Returns `Ok(None)` when no command is bound to the normalized key combination.
    ///
    /// # Errors
    /// Returns a descriptive error string if executing the matched UI or engine command fails.
    /// Return `true` when the active workspace sheet or focused split pane targets a ResultSheet (`RV-75`).
    #[must_use]
    pub fn is_result_sheet_shortcut_context(&self) -> bool {
        interaction::resolve_result_sheet_for_shortcut(self, true).is_some()
    }

    pub fn handle_key_combo(&mut self, combo: &str) -> Result<Option<ShortcutExecution>, UiError> {
        let on_result_sheet = self.is_result_sheet_shortcut_context();
        self.handle_key_combo_for_context(combo, on_result_sheet)
    }

    /// Resolve and execute `combo` within an explicit ResultSheet vs non-ResultSheet context (`RV-75`).
    ///
    /// # Errors
    /// Returns [`UiError`] if executing the matched UI or engine command fails.
    pub fn handle_key_combo_for_context(&mut self, combo: &str, on_result_sheet: bool) -> Result<Option<ShortcutExecution>, UiError> {
        let Some(matched) = self.shortcuts.handle_key_combo_for_context(combo, on_result_sheet) else {
            return Ok(None);
        };
        if let Some(ui_result) = control_io::dispatch_ui_command(self, &matched.command_id, &matched.params).map_err(UiError::InvalidParam)? {
            return Ok(Some(ShortcutExecution { command_id: matched.command_id, ui: true, result: ui_result }));
        }
        let outcome = self.execute_command(&matched.command_id, matched.params)?;
        let result = serde_json::to_value(outcome)?;
        Ok(Some(ShortcutExecution { command_id: matched.command_id, ui: false, result }))
    }
}

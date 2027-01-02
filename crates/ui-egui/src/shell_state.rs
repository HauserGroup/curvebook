//! Top-level [`UiApp`] and [`UiShellState`] definitions, rollback snapshots, and notice formatters.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use curvebook_chart::SourceCellId;
use curvebook_doc::SheetId;
use curvebook_engine::{CommandOutcome, EngineError, Session};
use curvebook_format::VirtualWorkspaceFolder;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_platform::fs::FileFingerprint;

use crate::control_io::ControlResponse;
use crate::dialogs_canvas::{CanvasDialogState, SplitWorkspaceState};
use crate::grid_view::GridViewState;
use crate::headless_render::{HeadlessEguiCtxSlot, ScreenshotEguiSlot};
use crate::interaction::{InlineEditorState, InteractionControllerState};
use crate::menus::ShortcutRegistry;
use crate::os_integration::{PlatformClipboardAdapter, PlatformUrlOpener};
use crate::power_wizard::PowerWizardState;
use crate::theme::UiThemeSpec;
use crate::workspace_nav::WorkspaceNavState;
use crate::workspace_prefs::RecentItemsPreferences;
use crate::{egui_shell, i18n, os_integration};

pub use curvebook_ui_state::{format_figure_export_warnings_banner, is_figure_export_command};

/// Format a concise post-export status summary for data-only `.pzfx` and `.prism` exports
/// repeating exported sheet, dropped item, and warning counts (§4.2, §6.3).
#[must_use]
pub fn format_pzfx_export_status_summary(path: Option<&std::path::Path>, payload: &serde_json::Value, warnings: &[String]) -> String {
    let data_count = payload.get("data_sheet_count").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let info_count = payload.get("info_sheet_count").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let dropped_count = payload.get("total_dropped_count").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let warning_count = warnings.len();
    let fallback_label = if payload.get("format").and_then(serde_json::Value::as_str) == Some("pzfx") { ".pzfx file" } else { ".prism file" };
    let target = path
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .map_or_else(|| String::from(fallback_label), |name| format!("'{name}'"));
    format!("Exported {target} ({data_count} data table(s), {info_count} info sheet(s); {dropped_count} dropped, {warning_count} warning(s)).")
}

/// Whether the UI crate was compiled with bundled interface/document fonts enabled.
#[must_use]
pub const fn bundled_fonts_enabled() -> bool {
    cfg!(feature = "bundled-fonts")
}

/// Single derived priority view of the highest-priority open modal across stacked modal storage (`W3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModalKind {
    WriteConflict,
    UnsavedChanges,
    RecoveryPrompt,
    Preferences,
    FindReplace,
    ShellAction,
    ManageVariables,
    ImportWizard,
    TransformModal,
    NavDeleteConfirm,
    FormulaOverwriteConfirm,
    ProgressModal,
    CanvasDialog,
}

/// Single non-fatal warning captured from a file import (`.pzfx`, `.prism`, `.xlsx`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportWarningItem {
    pub kind: String,
    pub source: String,
    pub message: String,
}

/// Persistent state for non-fatal import warnings surfaced in the status bar, modal panel, and `ui.inspect` (`R10.29`).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportWarningsState {
    pub source_label: String,
    pub command_id: String,
    pub warnings: Vec<ImportWarningItem>,
    pub panel_open: bool,
}

impl ImportWarningsState {
    /// Format all captured warnings as plain text suitable for clipboard copy.
    #[must_use]
    pub fn format_plain_text(&self) -> String {
        let mut lines = Vec::with_capacity(self.warnings.len() + 2);
        let format_label = match self.command_id.as_str() {
            "table.importPzfx" => ".pzfx files",
            "table.importPrism" => ".prism files",
            "table.importXlsx" => ".xlsx workbook",
            other => other,
        };
        if !self.source_label.is_empty() && !format_label.is_empty() {
            lines.push(format!("Import warnings ({} — {format_label}):", self.source_label));
        } else if !self.source_label.is_empty() {
            lines.push(format!("Import warnings ({}):", self.source_label));
        } else if !format_label.is_empty() {
            lines.push(format!("Import warnings ({format_label}):"));
        } else {
            lines.push(String::from("Import warnings:"));
        }
        for (idx, item) in self.warnings.iter().enumerate() {
            let mut prefix = format!("{}.", idx + 1);
            if !item.kind.trim().is_empty() {
                prefix.push_str(&format!(" [{}]", item.kind.trim()));
            }
            if !item.source.trim().is_empty() {
                prefix.push_str(&format!(" {}", item.source.trim()));
            }
            lines.push(format!("{prefix}: {}", item.message.trim()));
        }
        lines.join("\n")
    }
}

/// Full rollback snapshot of [`UiApp`] (both [`Session`] and UI shell state) for atomic
/// commit-and-journal scopes (`R17.11`).
#[derive(Debug, Clone)]
pub struct UiAppRollbackSnapshot {
    pub(crate) session: Session,
    pub(crate) shell: Box<UiShellState>,
    pub(crate) batch_undo_log: Option<BatchUndoTracker>,
    pub(crate) recent_items: RecentItemsPreferences,
}

/// UI shell state embedded inside [`UiApp`] and cloned/restored atomically as a unit.
#[derive(Debug, Clone, PartialEq)]
pub struct UiShellState {
    pub theme: UiThemeSpec,
    pub nav: WorkspaceNavState,
    pub grid: GridViewState,
    pub canvas_dialogs: CanvasDialogState,
    pub import_warnings: ImportWarningsState,
    pub shortcuts: ShortcutRegistry,
    pub family_open: bool,
    pub locale: String,
    pub number_format: crate::NumberFormatPreference,
    pub locale_preset: i18n::LocalePreset,
    pub split: SplitWorkspaceState,
    pub brushed_cell: Option<SourceCellId>,
    pub brushed_points: Vec<SourceCellId>,
    pub preview_filter: CanvasPreviewFilter,
    pub virtual_workspace: VirtualWorkspaceFolder,
    pub inline_editor: InlineEditorState,
    pub interaction: InteractionControllerState,
    pub hover_command_id: Option<String>,
    pub focus_widget_id: Option<String>,
    pub power_wizards_by_sheet: std::collections::BTreeMap<SheetId, PowerWizardState>,
    pub appended_cluster_columns: std::collections::BTreeMap<(SheetId, SheetId), String>,
    pub human_path_only: bool,
    pub host_draws_menu_bar: bool,
    pub host_draws_status_toast: bool,
    pub compact_toolbar: bool,
    pub alt_selects_menu_bar: bool,
    pub display_ppi_override: Option<f64>,
    pub egui_views: egui_shell::EguiShellViewState,
    pub(crate) clipboard_adapter: ClipboardAdapterSlot,
    pub(crate) mutation_seq: MutationCounter,
}

impl Default for UiShellState {
    fn default() -> Self {
        Self {
            theme: UiThemeSpec::default(),
            nav: WorkspaceNavState::default(),
            grid: GridViewState::default(),
            canvas_dialogs: CanvasDialogState::default(),
            import_warnings: ImportWarningsState::default(),
            shortcuts: ShortcutRegistry::new(),
            family_open: egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Family).default_open,
            locale: String::from("en"),
            number_format: crate::NumberFormatPreference::default(),
            locale_preset: i18n::LocalePreset::default(),
            split: SplitWorkspaceState::default(),
            brushed_cell: None,
            brushed_points: Vec::new(),
            preview_filter: CanvasPreviewFilter::default(),
            virtual_workspace: VirtualWorkspaceFolder::default(),
            inline_editor: InlineEditorState::default(),
            interaction: InteractionControllerState::default(),
            hover_command_id: None,
            focus_widget_id: None,
            power_wizards_by_sheet: std::collections::BTreeMap::new(),
            appended_cluster_columns: std::collections::BTreeMap::new(),
            human_path_only: false,
            host_draws_menu_bar: false,
            host_draws_status_toast: false,
            compact_toolbar: false,
            alt_selects_menu_bar: false,
            display_ppi_override: None,
            egui_views: egui_shell::EguiShellViewState::default(),
            clipboard_adapter: ClipboardAdapterSlot::default(),
            mutation_seq: EqIgnore(0),
        }
    }
}

/// Generic equality-transparent wrapper (`PartialEq` always returns `true`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EqIgnore<T>(pub T);

impl<T> PartialEq for EqIgnore<T> {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<T> std::ops::Deref for EqIgnore<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> std::ops::DerefMut for EqIgnore<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Equality-transparent monotonic mutation counter tracking UI/session mutations even across undo eviction.
pub(crate) type MutationCounter = EqIgnore<u64>;

/// Inner payload for [`UiApp`]'s active [`PlatformClipboardAdapter`].
#[derive(Debug, Clone)]
pub(crate) struct ClipboardAdapterInner {
    pub adapter: std::sync::Arc<dyn PlatformClipboardAdapter>,
    pub is_custom: bool,
}

impl Default for ClipboardAdapterInner {
    fn default() -> Self {
        Self { adapter: std::sync::Arc::new(os_integration::SystemPlatformClipboardAdapter), is_custom: false }
    }
}

/// Equality-transparent holder for [`UiApp`]'s active [`PlatformClipboardAdapter`].
pub(crate) type ClipboardAdapterSlot = EqIgnore<ClipboardAdapterInner>;

/// Inner payload for [`UiApp`]'s active [`PlatformUrlOpener`].
#[derive(Debug, Clone)]
pub(crate) struct UrlOpenerInner {
    pub opener: std::sync::Arc<dyn PlatformUrlOpener>,
    pub is_custom: bool,
}

impl Default for UrlOpenerInner {
    fn default() -> Self {
        Self { opener: std::sync::Arc::new(os_integration::SystemPlatformUrlOpener::guarded()), is_custom: false }
    }
}

/// Equality-transparent holder for [`UiApp`]'s active [`PlatformUrlOpener`].
pub(crate) type UrlOpenerSlot = EqIgnore<UrlOpenerInner>;

pub(crate) type QuickStatsSyncKey = (
    u64,
    Option<SheetId>,
    Option<SheetId>,
    Option<curvebook_tools::GridCellCoord>,
    Option<curvebook_tools::GridCellCoord>,
    usize,
    Option<curvebook_tools::GridCellCoord>,
    Option<curvebook_tools::GridCellCoord>,
    Vec<curvebook_doc::SheetCellRange>,
);

/// Incremental session rollback log captured for atomic `command.batch` execution.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BatchUndoTracker {
    pub net_batch_depth: isize,
    pub baseline_dirty: bool,
    pub baseline_file_path: Option<std::path::PathBuf>,
    pub fallback_session: Option<Session>,
}

impl BatchUndoTracker {
    pub(crate) fn for_session(session: &Session) -> Self {
        Self {
            net_batch_depth: 0,
            baseline_dirty: session.is_dirty(),
            baseline_file_path: session.file_path().map(std::path::Path::to_path_buf),
            fallback_session: None,
        }
    }

    pub(crate) fn capture_fallback_baseline_before(&mut self, session: &Session, force: bool) {
        if self.fallback_session.is_some() || !force {
            return;
        }
        let mut snap = session.clone();
        if self.net_batch_depth < 0 {
            for _ in 0..(-self.net_batch_depth) {
                if !matches!(snap.redo(), Ok(true)) {
                    return;
                }
            }
        } else if self.net_batch_depth > 0 {
            for _ in 0..self.net_batch_depth {
                if !matches!(snap.undo(), Ok(true)) {
                    return;
                }
            }
        }
        snap.set_file_path(self.baseline_file_path.clone(), !self.baseline_dirty);
        self.fallback_session = Some(snap);
    }

    pub(crate) fn merge_committed_child(&mut self, child: Self) {
        if self.fallback_session.is_none() {
            if let Some(child_fallback) = child.fallback_session {
                let mut snap = child_fallback;
                if self.net_batch_depth < 0 {
                    for _ in 0..(-self.net_batch_depth) {
                        let _ = snap.redo();
                    }
                } else if self.net_batch_depth > 0 {
                    for _ in 0..self.net_batch_depth {
                        let _ = snap.undo();
                    }
                }
                snap.set_file_path(self.baseline_file_path.clone(), !self.baseline_dirty);
                self.fallback_session = Some(snap);
            } else {
                self.net_batch_depth += child.net_batch_depth;
            }
        }
    }
}

/// Lightweight focus-time disk-change tracker for already-authorized external link files.
///
/// Never runs inside per-frame `egui` layout; probed only on desktop window-focus regain with a
/// 5-second monotonic throttle via `curvebook_platform::fs::FileFingerprint::capture`.
#[derive(Debug, Clone, Default)]
pub struct ExternalLinkWatchState {
    /// Contents each file had when the project last read it.
    pub fingerprints: HashMap<PathBuf, Option<FileFingerprint>>,
    /// Contents last seen on disk, so an untouched file is not hashed again.
    pub last_seen: HashMap<PathBuf, Option<FileFingerprint>>,
    /// Contents for which the user dismissed the banner.
    pub dismissed: HashMap<PathBuf, Option<FileFingerprint>>,
    /// Files that differ from [`Self::fingerprints`] in a way the user has not dismissed.
    pub changed: BTreeSet<PathBuf>,
    pub last_probe: Option<std::time::Instant>,
    /// Memo behind the per-frame link authorization checks.
    pub auth_cache: std::sync::Arc<curvebook_platform::sync::Mutex<crate::egui_shell::app_modals::external_links::LinkAuthCache>>,
}

impl ExternalLinkWatchState {
    /// Contents of `path` on disk, hashed only when its size or modification time moved.
    pub(crate) fn current_contents(&mut self, path: &Path) -> Option<FileFingerprint> {
        if let Some(Some(seen)) = self.last_seen.get(path)
            && seen.modified.is_some()
            && let Ok(meta) = std::fs::metadata(path)
            && meta.len() == seen.len
            && meta.modified().ok() == seen.modified
        {
            return Some(seen.clone());
        }
        let current = FileFingerprint::capture(path).ok().flatten();
        self.last_seen.insert(path.to_path_buf(), current.clone());
        current
    }

    /// File names to list in the "linked file changed" banner.
    pub(crate) fn changed_file_names(&self) -> Vec<String> {
        let names: BTreeSet<String> =
            self.changed.iter().map(|path| path.file_name().and_then(|n| n.to_str()).unwrap_or("linked file").to_owned()).collect();
        names.into_iter().collect()
    }
}

pub(crate) fn same_file_contents(a: Option<&FileFingerprint>, b: Option<&FileFingerprint>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.matches_on_disk(b),
        (None, None) => true,
        _ => false,
    }
}

/// Top-level application state driving the CurveBook native desktop UI.
#[derive(Debug, Clone, PartialEq)]
pub struct UiApp {
    pub(crate) session: Session,
    pub(crate) shell: Box<UiShellState>,
    pub(crate) url_opener: UrlOpenerSlot,
    pub(crate) allow_live_os_print_dialog: bool,
    pub(crate) headless_egui: HeadlessEguiCtxSlot,
    pub(crate) screenshot_egui: ScreenshotEguiSlot,
    pub(crate) batch_undo_log: Option<BatchUndoTracker>,
    pub(crate) recent_items: RecentItemsPreferences,
    pub(crate) last_quick_stats_key: EqIgnore<Option<QuickStatsSyncKey>>,
    /// Visual formatting snapshot stored by `edit.copyGraphStyle` and applied by `edit.pasteGraphStyle`.
    pub copied_graph_style: Option<curvebook_doc::GraphStyleSnapshot>,
    /// Throttled focus-time change detector for already-authorized external linked files.
    pub(crate) external_link_watch: EqIgnore<ExternalLinkWatchState>,
}

impl std::ops::Deref for UiApp {
    type Target = UiShellState;

    fn deref(&self) -> &Self::Target {
        &self.shell
    }
}

impl std::ops::DerefMut for UiApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.shell
    }
}

impl Default for UiApp {
    fn default() -> Self {
        Self::new()
    }
}

/// Result bundle produced by an off-thread desktop command worker for
/// [`UiApp::commit_background_command_outcome`].
pub struct BackgroundCommandCommit<'a> {
    pub updated_session: Session,
    pub expected_mutation_seq: u64,
    pub expected_session_id: u64,
    pub command_id: &'a str,
    pub params: &'a serde_json::Value,
    pub outcome: CommandOutcome,
    pub prev_active: Option<SheetId>,
}

/// Encode a `ControlResponse` preserving structured [`EngineError`] details cleanly.
#[must_use]
pub fn encode_egui_control_response(id: serde_json::Value, res: Result<serde_json::Value, EngineError>) -> ControlResponse {
    match res {
        Ok(value) => ControlResponse { id, ok: true, result: value, error: None, error_detail: None },
        Err(err) => {
            let detail = serde_json::to_value(&err).unwrap_or_else(|_| {
                serde_json::json!({
                    "code": err.code.as_str(),
                    "category": err.category,
                    "message": err.message(),
                    "retryable": err.retryable,
                    "remediation": err.remediation,
                    "details": err.details,
                })
            });
            ControlResponse { id, ok: false, result: serde_json::Value::Null, error: Some(err.to_string()), error_detail: Some(detail) }
        }
    }
}

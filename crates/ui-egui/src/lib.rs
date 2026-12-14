//! Thin desktop and browser UI shell for CurveBook: project navigator, typed data/results
//! spreadsheet grid, statistical parameter dialogs, graph/layout canvas, menus, localization and
//! local JSON-lines control channel.
//!
//! Layer L6 front-end crate: panels inspect engine state and mutate sessions solely by dispatching
//! commands. Governing spec: `docs/evidence/user-interface.md`, `docs/control-protocol.md`, and `docs/development.md`.
#![forbid(unsafe_code)]
#![allow(clippy::indexing_slicing)] // Legacy dense layout/UI/lexer indexing (FA-SEC23-03); string_slice remains denied and all 14 I/O/boundary/app crates enforce workspace indexing_slicing = "deny".

use curvebook_math::SafeClamp;
pub mod control_io;
pub mod dialogs_canvas;
pub mod egui_shell;
pub mod error;
pub mod font_book;
pub(crate) mod font_discovery;
pub mod grid_view;
mod headless_render;
pub mod i18n;
pub mod import_state;
pub mod inspect;
pub mod interaction;
pub mod menus;
pub mod modal_predicates;
pub mod os_integration;
pub mod power_wizard;
pub mod search_engine;
pub mod search_match;
pub mod text_bridge;
pub mod theme;
pub mod workspace_nav;
mod workspace_prefs;

pub use curvebook_chart::{ChartScene, PointPt, PreflightIssue, SourceCellId};
use curvebook_doc::{ProjectDocument, SheetId, SheetSection, TableKind};
use curvebook_engine::{CommandOutcome, EngineError, Session};
pub use curvebook_format::VirtualWorkspaceFolder;
pub use curvebook_palette::CanvasPreviewFilter;
pub use curvebook_render::{RasterImage, RenderError, RenderTargetSpec};
use curvebook_tools::{Cursor, GridCellCoord, GridVisibleWindow};
pub use serde_json;

pub use control_io::{
    CONTROL_AUTH_TOKEN_BYTES, CONTROL_HTTP_FORBIDDEN_RESPONSE, ControlAuth, ControlLoopAction, ControlPostRequestContext, ControlRecordedStep,
    ControlRequest, ControlResponse, MAX_CONTROL_LINE_BYTES, MAX_CONTROL_TOKEN_BYTES, PrintJobSpec, PrintSpoolOutput, dispatch_gui_action,
    dispatch_ui_command, handle_control_line, handle_control_line_with_action, is_http_request_line, parse_control_port, parse_control_request,
    serve_control_stream, serve_control_stream_with_quit, serve_control_stream_with_quit_and_hook, serve_control_stream_with_quit_and_token,
};
pub use control_io::{
    bind_control_tcp_listener, build_control_stream_evict_hook, run_control_tcp_server, serve_control_listener, serve_control_listener_with_hook,
    validate_loopback_addr,
};
pub use dialogs_canvas::{
    ActiveDialog, AssumptionDiagnosticBanner, CanvasDialogState, ConvertArchetypeDialogState, CsvExportOptionsState, CsvExportTargetKind,
    ExcludeWithReasonDialogState, InsertModelEquationDialogState, NoticeKey, NoticeSeverity, PrintDialogState, RandomSampleRowsDialogState,
    RandomizeGroupsDialogState, RemediationKind, SimulateDistributionsDialogState, SplitWorkspaceState, StatusNotice, notice_key_for_command,
};
pub use error::UiError;
pub use grid_view::GridViewState;
#[cfg(any(test, feature = "test-support"))]
pub use headless_render::{EguiSurfaceA11yEntry, EguiSurfaceCapture, EguiSurfaceScanner};
pub(crate) use headless_render::{HeadlessEguiCtxSlot, ScreenshotEguiSlot};
pub use i18n::{
    BETA_ACTIVE_LOCALES, LOCALES, LocalePreset, is_beta_active_locale, is_draft_translation_locale, locale_display_name, locale_picker_label,
    normalize_beta_gui_locale, normalize_locale, tr, tr_or_fallback,
};
pub use import_state::{
    ImportCommitMode, ImportOriginKind, ImportReshapeMode, ImportReshapeState, ImportState, ImportWizardStage, SpreadsheetFileKind,
    SpreadsheetImportDestination, SpreadsheetImportRequest, SpreadsheetImportTrigger, SpreadsheetPreviewSnapshot, SpreadsheetPreviewTable,
    SpreadsheetReshapeKind, SpreadsheetReshapeOptions, SpreadsheetRowFilterMode, SpreadsheetRowFilterOptions, SpreadsheetSourceLinkOptions,
    XlsxSheetInfo,
};
pub use inspect::{ImportWarningsSnapshot, ParityReport, ParityViolation, ScreenshotRegionTarget, UiTreeSnapshot, ZLayer};
pub use inspect::{inspect_ui_tree, inspect_ui_tree_for_metrics};
pub use interaction::{
    CanvasDragTarget, InlineEditorState, InlineEditorTarget, InteractionControllerState, KeyModifiers, LayoutResizeHandle, PointerButton,
    UiEventOutcome, UiInputEvent, ViewportMetrics, build_shortcut_candidates, dispatch_mouse_wheel, dispatch_ui_event,
};
pub use menus::{
    ActionRank, CommandTooltip, CuratedMenuNode, CuratedMenuSection, DESKTOP_HOST_ROUTED_COMMANDS, HeadlessReach, MenuSectionTooltips,
    ShortcutBinding, ShortcutExecution, ShortcutMatch, ShortcutRegistry, ShortcutScope, TOOLBAR_BUTTONS, ToolbarButtonSpec, ToolbarButtonTooltip,
    UI_COMMANDS, UiCommandSpec, command_tooltip, curated_menu_bar, default_command_action_rank, format_shortcut_for_os, format_shortcut_for_platform,
    is_desktop_host_routed_command, menu_bar_tooltips, normalize_shortcut_combo, toolbar_caption_command_id, toolbar_tooltips,
};
pub use modal_predicates::ControlEnablement;
pub use os_integration::{
    ClipboardBundle, FIGURE_CLIPBOARD_DPI, GITHUB_FEEDBACK_URL, OsAdapterAvailability, OsAdapterStatus, PlatformClipboardAdapter, PlatformUrlOpener,
    SystemPlatformClipboardAdapter, SystemPlatformUrlOpener, build_cf_html_payload, discover_os_printers, open_allowlisted_external_url,
    open_github_issue_url, open_os_print_preview_dialog, open_os_print_preview_dialog_titled, open_os_system_print_dialog_titled,
    read_os_clipboard_pdf_bytes, read_os_clipboard_text, validate_external_url, validate_github_issue_url,
};
#[cfg(any(test, feature = "test-support"))]
pub use os_integration::{StubPlatformClipboardAdapter, StubPlatformUrlOpener};
pub use os_integration::{
    read_os_pasteboard, submit_os_print_job, submit_os_print_job_with_copies, submit_os_print_pdf_bytes, submit_os_print_pdf_bytes_with_copies,
    write_os_clipboard_bundle, write_os_pasteboard,
};
pub use power_wizard::{PowerWizardStage, PowerWizardState};
#[cfg(any(test, feature = "test-support"))]
pub use text_bridge::DesktopTextMeasurer;
pub use text_bridge::{FontFamilyKind, MeasuredTextMetrics, ShapedGlyphRun, ShapedTextLine, TextMeasurer, UiTextStyle};
pub use theme::{DerivedUiPalette, FontBook, ThemeSeeds, UiThemeMode, UiThemeSpec};
pub use workspace_nav::{NavigatorEntry, WorkspaceNavState};
pub use workspace_prefs::{
    CURRENT_UI_PREFERENCES_VERSION, DEFAULT_INSPECTOR_WIDTH_PT, DEFAULT_NAVIGATOR_WIDTH_PT, DEFAULT_UI_SCALE, MAX_INSPECTOR_WIDTH_PT,
    MAX_NAVIGATOR_WIDTH_PT, MAX_RECENT_FILES, MAX_RECENT_FOLDERS, MAX_UI_SCALE, MIN_INSPECTOR_WIDTH_PT, MIN_NAVIGATOR_WIDTH_PT, MIN_UI_SCALE,
    RecentItemsPreferences, UI_SCALE_STEP, WorkspaceLayoutFingerprint, WorkspaceLayoutPreferences, WorkspacePreset, clamp_ui_scale,
    extract_compact_toolbar_from_preferences_extra, extract_descriptive_default_from_preferences_extra,
    extract_export_figure_default_from_preferences_extra, extract_recent_items_from_preferences_extra, extract_ui_scale_from_preferences_extra,
    extract_workspace_layout_from_preferences_extra, migrate_preferences_value_with_ui_scale, write_compact_toolbar_to_preferences_extra,
    write_descriptive_default_to_preferences_extra, write_export_figure_default_to_preferences_extra, write_recent_items_to_preferences_extra,
    write_ui_scale_to_preferences_extra, write_workspace_layout_to_preferences_extra,
};

/// Prefix used when surfacing non-fatal figure export warnings in the UI status banner (`GAP-06-02`).
pub const FIGURE_EXPORT_WARNING_PREFIX: &str = "Figure exported with ";

/// Returns `true` for engine figure-export commands whose [`CommandOutcome::warnings`] should be
/// surfaced to desktop and UI users (`GAP-06-02`).
#[must_use]
pub fn is_figure_export_command(command_id: &str) -> bool {
    matches!(
        command_id,
        "export.svg"
            | "export.pdf"
            | "export.png"
            | "export.tiff"
            | "export.jpg"
            | "export.pptx"
            | "export.docx"
            | "graph.exportSvg"
            | "graph.exportPdf"
            | "graph.exportPng"
            | "graph.exportEmf"
            | "layout.exportEmf"
    )
}

/// Format non-fatal figure export warnings for display in UI/desktop toast banners (`GAP-06-02`).
#[must_use]
pub fn format_figure_export_warnings_banner(warnings: &[String]) -> Option<String> {
    let cleaned: Vec<&str> = warnings.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if cleaned.is_empty() {
        return None;
    }
    Some(format!("{FIGURE_EXPORT_WARNING_PREFIX}{} warning(s): {}", cleaned.len(), cleaned.join("; ")))
}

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
    Preferences,
    FindReplace,
    ShellAction,
    ManageVariables,
    ImportWizard,
    TransformModal,
    NavDeleteConfirm,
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
    session: Session,
    shell: UiShellSnapshot,
    batch_undo_log: Option<BatchUndoTracker>,
    recent_items: RecentItemsPreferences,
}

/// Top-level application shell facade owning [`Session`] and panel/tool view state.
/// Compact rollback snapshot of UI shell state excluding `Session` and its undo history.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UiShellSnapshot {
    pub theme: UiThemeSpec,
    pub nav: WorkspaceNavState,
    pub grid: GridViewState,
    pub canvas_dialogs: CanvasDialogState,
    pub import_warnings: ImportWarningsState,
    pub shortcuts: ShortcutRegistry,
    pub family_open: bool,
    pub locale: String,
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
    pub human_path_only: bool,
    pub host_draws_menu_bar: bool,
    pub host_draws_status_toast: bool,
    pub compact_toolbar: bool,
    pub egui_views: egui_shell::EguiShellViewState,
    pub clipboard_adapter: ClipboardAdapterSlot,
    pub mutation_seq: MutationCounter,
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

/// Top-level application state driving the CurveBook native desktop UI.
#[derive(Debug, Clone, PartialEq)]
pub struct UiApp {
    pub(crate) session: Session,
    pub theme: UiThemeSpec,
    pub nav: WorkspaceNavState,
    pub grid: GridViewState,
    pub canvas_dialogs: CanvasDialogState,
    pub import_warnings: ImportWarningsState,
    pub shortcuts: ShortcutRegistry,
    pub family_open: bool,
    pub locale: String,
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
    pub human_path_only: bool,
    pub host_draws_menu_bar: bool,
    pub host_draws_status_toast: bool,
    pub compact_toolbar: bool,
    pub egui_views: egui_shell::EguiShellViewState,
    pub(crate) clipboard_adapter: ClipboardAdapterSlot,
    pub(crate) url_opener: UrlOpenerSlot,
    pub(crate) allow_live_os_print_dialog: bool,
    pub(crate) headless_egui: HeadlessEguiCtxSlot,
    pub(crate) screenshot_egui: ScreenshotEguiSlot,
    pub(crate) batch_undo_log: Option<BatchUndoTracker>,
    pub(crate) mutation_seq: MutationCounter,
    pub(crate) recent_items: RecentItemsPreferences,
}

impl Default for UiApp {
    fn default() -> Self {
        Self::new()
    }
}

impl UiApp {
    /// Construct a new UI application facade with an empty project session.
    #[must_use]
    pub fn new() -> Self {
        Self::from_session(Session::new())
    }

    /// Construct a UI application facade wrapping an existing [`Session`].
    #[must_use]
    pub fn from_session(session: Session) -> Self {
        let mut app = Self {
            session,
            theme: UiThemeSpec::default(),
            nav: WorkspaceNavState::default(),
            grid: GridViewState::default(),
            canvas_dialogs: CanvasDialogState::default(),
            import_warnings: ImportWarningsState::default(),
            shortcuts: ShortcutRegistry::new(),
            family_open: false,
            locale: String::from("en"),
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
            human_path_only: false,
            host_draws_menu_bar: false,
            host_draws_status_toast: false,
            compact_toolbar: false,
            egui_views: egui_shell::EguiShellViewState::default(),
            clipboard_adapter: ClipboardAdapterSlot::default(),
            url_opener: UrlOpenerSlot::default(),
            allow_live_os_print_dialog: false,
            headless_egui: HeadlessEguiCtxSlot::default(),
            screenshot_egui: ScreenshotEguiSlot::default(),
            batch_undo_log: None,
            mutation_seq: EqIgnore(0),
            recent_items: RecentItemsPreferences::default(),
        };
        app.grid.apply_locale_preset(&app.locale_preset);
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

    /// Capture only the UI shell fields (excluding `Session` and its undo history) for lightweight rollback.
    pub(crate) fn snapshot_ui_shell(&self) -> UiShellSnapshot {
        UiShellSnapshot {
            theme: self.theme.clone(),
            nav: self.nav.clone(),
            grid: self.grid.clone(),
            canvas_dialogs: self.canvas_dialogs.clone(),
            import_warnings: self.import_warnings.clone(),
            shortcuts: self.shortcuts.clone(),
            family_open: self.family_open,
            locale: self.locale.clone(),
            locale_preset: self.locale_preset.clone(),
            split: self.split.clone(),
            brushed_cell: self.brushed_cell.clone(),
            brushed_points: self.brushed_points.clone(),
            preview_filter: self.preview_filter,
            virtual_workspace: self.virtual_workspace.clone(),
            inline_editor: self.inline_editor.clone(),
            interaction: self.interaction.clone(),
            hover_command_id: self.hover_command_id.clone(),
            focus_widget_id: self.focus_widget_id.clone(),
            power_wizards_by_sheet: self.power_wizards_by_sheet.clone(),
            human_path_only: self.human_path_only,
            host_draws_menu_bar: self.host_draws_menu_bar,
            host_draws_status_toast: self.host_draws_status_toast,
            compact_toolbar: self.compact_toolbar,
            egui_views: self.egui_views.clone(),
            clipboard_adapter: self.clipboard_adapter.clone(),
            mutation_seq: self.mutation_seq,
        }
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

    /// Restore [`UiApp`] to a previously captured [`UiAppRollbackSnapshot`], resetting the
    /// headless egui cache and syncing views.
    pub fn restore_rollback_snapshot(&mut self, snap: UiAppRollbackSnapshot) {
        self.session = snap.session;
        self.batch_undo_log = snap.batch_undo_log;
        self.recent_items = snap.recent_items;
        self.restore_ui_shell(snap.shell);
    }

    /// Restore UI shell fields captured by [`Self::snapshot_ui_shell`] without disturbing `Session`.
    pub(crate) fn restore_ui_shell(&mut self, snap: UiShellSnapshot) {
        self.theme = snap.theme;
        self.nav = snap.nav;
        self.grid = snap.grid;
        self.canvas_dialogs = snap.canvas_dialogs;
        self.import_warnings = snap.import_warnings;
        self.shortcuts = snap.shortcuts;
        self.family_open = snap.family_open;
        self.locale = snap.locale;
        self.locale_preset = snap.locale_preset;
        self.split = snap.split;
        self.brushed_cell = snap.brushed_cell;
        self.brushed_points = snap.brushed_points;
        self.preview_filter = snap.preview_filter;
        self.virtual_workspace = snap.virtual_workspace;
        self.inline_editor = snap.inline_editor;
        self.interaction = snap.interaction;
        self.hover_command_id = snap.hover_command_id;
        self.focus_widget_id = snap.focus_widget_id;
        self.power_wizards_by_sheet = snap.power_wizards_by_sheet;
        self.human_path_only = snap.human_path_only;
        self.host_draws_menu_bar = snap.host_draws_menu_bar;
        self.host_draws_status_toast = snap.host_draws_status_toast;
        self.compact_toolbar = snap.compact_toolbar;
        {
            self.egui_views = snap.egui_views;
            if let Ok(mut guard) = self.headless_egui.inner.lock() {
                *guard = None;
            }
        }
        self.clipboard_adapter = snap.clipboard_adapter;
        self.mutation_seq = snap.mutation_seq;
        self.sync_views();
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
        let baseline_tracker = self.batch_undo_log.clone();
        let baseline_seq = self.mutation_seq;
        match f(self) {
            Ok(val) => {
                let mutated = self.session.collapse_atomic_group(baseline_session.clone());
                self.batch_undo_log = baseline_tracker;
                if mutated {
                    self.mutation_seq.0 = baseline_seq.0.wrapping_add(1);
                    if let Some(t) = self.batch_undo_log.as_mut() {
                        t.capture_fallback_baseline_before(&baseline_session, true);
                        if t.fallback_session.is_none() {
                            t.net_batch_depth += 1;
                        }
                    }
                } else {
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
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_as_ui(command_id, params)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, outcome))
    }

    pub(crate) fn execute_session_typed_cmd(&mut self, cmd: curvebook_engine::EngineCommand) -> Result<CommandOutcome, EngineError> {
        let command_id = cmd.command_id();
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_typed(cmd)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, outcome))
    }

    pub(crate) fn execute_power_wizard_create(&mut self) -> Result<power_wizard::PowerWizardCreatedSheets, EngineError> {
        let res = self.execute_atomic_group(|app| {
            let wizard = &mut app.canvas_dialogs.power_wizard;
            let session = &mut app.session;
            let tracker = &mut app.batch_undo_log;
            let mutation_seq = &mut app.mutation_seq;
            wizard.execute_create_with(&mut |cmd_id, params| {
                Self::record_session_cmd_on(session, tracker.as_mut(), mutation_seq, cmd_id, |s| s.execute_as_ui(cmd_id, params))
            })
        });
        if res.is_err() {
            self.canvas_dialogs.power_wizard.created_sheets = None;
        }
        res
    }

    /// Update active UI locale and synchronize its regional numeric/CSV [`LocalePreset`].
    pub fn set_locale(&mut self, locale: &str) -> &str {
        let normalized = i18n::normalize_locale(locale);
        self.locale = normalized.to_owned();
        self.locale_preset = i18n::LocalePreset::for_locale(normalized);
        self.grid.apply_locale_preset(&self.locale_preset);
        &self.locale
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

    /// Monotonic counter incremented on every mutating engine/workspace transition.
    #[must_use]
    pub const fn mutation_seq(&self) -> u64 {
        self.mutation_seq.0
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
        self.human_path_only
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
        self.clipboard_adapter.0.is_custom
    }

    /// Install a custom [`PlatformUrlOpener`] (such as [`SystemPlatformUrlOpener::live`] for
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

    /// Open CurveBook's GitHub issues page in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns [`UiError`] if the OS launcher fails.
    pub fn open_github_issues(&mut self) -> Result<OsAdapterStatus, UiError> {
        self.open_allowlisted_url(crate::os_integration::GITHUB_ISSUES_URL)
    }

    fn open_allowlisted_url(&mut self, url: &str) -> Result<OsAdapterStatus, UiError> {
        let status = if !self.url_opener.is_custom && self.is_human_path_only() {
            validate_external_url(url).map_err(UiError::InvalidParam)?;
            OsAdapterStatus::unavailable("os-browser", "browser launch disabled under human_path_only without custom URL opener")
        } else {
            self.url_opener.opener.open_external_url(url).map_err(UiError::InvalidParam)?
        };
        let fallback = format!("Could not open browser. Visit {url}");
        let url_key = NoticeKey::ExternalUrl(url.to_owned());
        if status.available {
            if !self.canvas_dialogs.clear_notice_if_key(&url_key) && self.canvas_dialogs.status_banner.as_deref() == Some(fallback.as_str()) {
                self.canvas_dialogs.clear_notice();
            }
        } else {
            self.canvas_dialogs.publish_notice(NoticeSeverity::Error, fallback, None, Some(url_key));
        }
        Ok(status)
    }

    /// Record non-fatal warnings from an import command outcome, opening [`ActiveDialog::ImportWarnings`]
    /// when warnings are present or clearing stale warnings on a clean import (`R10.29`).
    pub fn record_import_warnings(&mut self, command_id: &str, source_label: &str, outcome: &CommandOutcome) {
        self.record_import_warnings_with_modal(command_id, source_label, outcome, true);
    }

    /// Record non-fatal import warnings onto [`Self::import_warnings`], optionally opening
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
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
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
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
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
        if views.progress_modal.is_some() {
            return Some(ActiveModalKind::ProgressModal);
        }
        if self.canvas_dialogs.active_dialog != ActiveDialog::None {
            return Some(ActiveModalKind::CanvasDialog);
        }
        None
    }

    /// Derive the highest-priority app-modal layer (`WriteConflict`, `UnsavedChanges`, `Preferences`,
    /// `FindReplace`, `ShellAction`) shared by [`Self::active_modal_kind_with_views`] and
    /// `app_modals::render_app_modal` (`W3`).
    #[must_use]
    pub fn active_app_modal_kind(app_modals: &egui_shell::app_modals::AppModalsEguiState, host_close_dialog_open: bool) -> Option<ActiveModalKind> {
        if app_modals.write_conflict_prompt.is_some() {
            Some(ActiveModalKind::WriteConflict)
        } else if host_close_dialog_open || app_modals.unsaved_changes_open {
            Some(ActiveModalKind::UnsavedChanges)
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
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
        true
    }

    /// Open the existing-files prompt for Export All Data Tables before anything is written (`R10.29`).
    pub fn open_export_all_tables_conflict_dialog(&mut self, dir: impl Into<String>, existing_files: Vec<String>) {
        self.canvas_dialogs.active_dialog = ActiveDialog::ExportAllTablesExistingFiles { dir: dir.into(), existing_files };
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
    }

    /// Open the `.pzfx` pre-export confirmation modal summarizing non-tabular dropped items (§4.2).
    pub fn open_pzfx_export_confirm_dialog(&mut self, preflight: curvebook_format::PzfxExportPreflight) {
        if self.has_open_modal() {
            return;
        }
        self.canvas_dialogs.active_dialog = ActiveDialog::PzfxExportConfirm { preflight };
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
    }

    /// Open the `.prism` pre-export confirmation modal summarizing non-tabular dropped items (§6.3).
    pub fn open_archive_export_confirm_dialog(&mut self, preflight: curvebook_format::PzfxExportPreflight) {
        if self.has_open_modal() {
            return;
        }
        self.canvas_dialogs.active_dialog = ActiveDialog::ArchiveExportConfirm { preflight };
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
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
        self.clipboard_adapter.adapter.write_text(text)
    }

    pub(crate) fn write_clipboard_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        self.clipboard_adapter.adapter.write_bundle(bundle)
    }

    pub(crate) fn read_clipboard_text(&self) -> Result<OsAdapterStatus, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        self.clipboard_adapter.adapter.read_text()
    }

    pub(crate) fn read_clipboard_image(&self) -> Result<Option<Vec<u8>>, UiError> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(None);
        }
        self.clipboard_adapter.adapter.read_image_bytes()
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

    /// Capture the active workspace pane visibility and width settings for `preferences.json` (`R10.41`).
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
        };
        prefs.normalized()
    }

    /// Hydrate remembered pane visibility and width settings from `preferences.json` (`R10.41`).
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
        }
        self.reconcile_focus_after_pane_visibility_change();
    }

    /// Apply one of the named [`WorkspacePreset`] configurations to pane visibility, rail state,
    /// dock widths, and Navigator/Family split ratio (`R31.2`).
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

    /// Restore the default workspace layout (Navigator shown, Family collapsed, Inspector collapsed to rail,
    /// default pane widths; `R10.41`, `I4.6`).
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
        if command_id != "info.setNotes" {
            interaction::flush_pending_info_notes(self, false);
        }
        let recorded_path = matches!(command_id, "project.open" | "project.save" | "project.instantiateTemplate")
            .then(|| params.get("path").and_then(serde_json::Value::as_str).map(str::to_owned))
            .flatten();
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome =
            Self::record_session_cmd_on(
                &mut self.session,
                self.batch_undo_log.as_mut(),
                &mut self.mutation_seq,
                command_id,
                |session| match journal {
                    Some(j) => session.execute_and_record(j, command_id, params),
                    None => session.execute_as_ui(command_id, params),
                },
            )?;
        Ok(self.finish_ui_command_execution(command_id, recorded_path.as_deref(), true, prev_active, outcome))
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
        let recorded_path = match &cmd {
            curvebook_engine::EngineCommand::ProjectOpen(p) => p.path.clone(),
            curvebook_engine::EngineCommand::ProjectSave(p) => p.path.clone(),
            curvebook_engine::EngineCommand::ProjectInstantiateTemplate(p) => p.path.clone(),
            _ => None,
        };
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome =
            Self::record_session_cmd_on(
                &mut self.session,
                self.batch_undo_log.as_mut(),
                &mut self.mutation_seq,
                command_id,
                |session| match journal {
                    Some(j) => session.execute_typed_and_record(j, cmd),
                    None => session.execute_typed(cmd),
                },
            )?;
        Ok(self.finish_ui_command_execution(command_id, recorded_path.as_deref(), true, prev_active, outcome))
    }

    /// Synchronize split-pane assignment and focus after `sheet.select` (`I3.6`).
    pub(crate) fn sync_split_after_sheet_select(&mut self, prev_active: Option<&SheetId>) {
        let doc = self.session.document();
        if let Some(active_id) = doc.active_sheet_id.clone() {
            let last_sec = self.egui_views.center_stage.focused_split_pane == egui_shell::center_stage::SplitPaneSlot::Secondary;
            if let Some(next_sec) = self.split.on_navigator_select(doc, prev_active, &active_id, last_sec) {
                self.egui_views.center_stage.focused_split_pane =
                    if next_sec { egui_shell::center_stage::SplitPaneSlot::Secondary } else { egui_shell::center_stage::SplitPaneSlot::Primary };
            }
        } else {
            self.split.sync_pin_invariants(doc);
        }
    }

    /// Reset transient editor/modal drafts and reconcile split-pane pin invariants after a
    /// project switch, checkpoint restore, or undo/redo history jump.
    pub(crate) fn reset_ephemeral_project_state(&mut self) {
        self.egui_views.info_view.reset_project_drafts();
        self.inline_editor = InlineEditorState::default();
        self.grid.tool.editing_buffer = None;
        egui_shell::fit_modal::reset_session_drafts(&mut self.egui_views.fit_modal);
        self.split.sync_pin_invariants(self.session.document());
    }

    fn finish_ui_command_execution(
        &mut self,
        command_id: &str,
        recorded_path: Option<&str>,
        sync_views: bool,
        prev_active: Option<SheetId>,
        outcome: CommandOutcome,
    ) -> CommandOutcome {
        if let Some(path) = recorded_path {
            self.record_recent_file(path);
        }
        if matches!(command_id, "project.new" | "file.new" | "project.open" | "project.restoreCheckpoint" | "edit.undo" | "edit.redo") {
            self.reset_ephemeral_project_state();
        }
        self.surface_figure_export_warnings(command_id, &outcome.warnings);
        self.surface_pzfx_export_status(command_id, &outcome);
        self.surface_analysis_failure_status(command_id, &outcome);
        if command_id == "sheet.select" {
            self.sync_split_after_sheet_select(prev_active.as_ref());
        } else if command_id == "sheet.delete" {
            self.split.sync_pin_invariants(self.session.document());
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
            self.canvas_dialogs.publish_figure_export_warning(banner, !self.host_draws_status_toast);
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
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_with_caller(command_id, params, curvebook_engine::Caller::Control, &cancelled)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, true, prev_active, outcome))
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

    /// Synchronize [`Self::brushed_cell`] and [`Self::brushed_points`] from a grid cell selection (`QOL-5`).
    pub fn brush_from_grid_cell(&mut self, data_sheet_id: &SheetId, coord: GridCellCoord) {
        let brushed = SourceCellId { sheet_id: data_sheet_id.clone(), row: coord.row, col: coord.col, subcol: coord.subcol };
        self.brushed_cell = Some(brushed.clone());
        self.brushed_points = vec![brushed];
    }

    /// Synchronize [`Self::brushed_cell`] and [`Self::brushed_points`] from all currently selected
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
    /// [`Self::brushed_cell`] and [`Self::brushed_points`] (`QOL-5`).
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
        self.canvas_dialogs.open_print_dialog(self.session.document(), sheet_id, printers);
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
        let spool = self.canvas_dialogs.print.job.spool_pdf(&self.session).map_err(UiError::InvalidParam)?;
        self.canvas_dialogs.print.last_spool_bytes = spool.pdf_bytes.len();
        let copies = self.canvas_dialogs.print.copies.clamp_or_lo(1, 999);
        if submit_to_os {
            let printer = self.canvas_dialogs.print.selected_printer.as_deref();
            let status = os_integration::submit_os_print_job_with_copies(&spool, printer, copies).map_err(UiError::InvalidParam)?;
            self.canvas_dialogs.print.last_status =
                Some(format!("{} ({copies} copy/copies, {} page(s), {} bytes)", status.detail, spool.page_count, spool.pdf_bytes.len()));
        } else {
            self.canvas_dialogs.print.last_status = Some(format!(
                "Spooled {} bytes ({} page(s), {:.0}% scale, {copies} copy/copies)",
                spool.pdf_bytes.len(),
                spool.page_count,
                spool.scale_percent
            ));
        }
        Ok(spool)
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

    /// Spool the active `PrintDialogState` and stage a `<title>.pdf` preview via [`open_os_print_preview_dialog_titled`].
    ///
    /// # Errors
    /// Returns [`UiError`] if spooling or staging fails.
    pub fn preview_print_dialog_spool(&mut self) -> Result<OsAdapterStatus, UiError> {
        let spool = self.execute_print_dialog_spool(false)?;
        let title = self.canvas_dialogs.print.job.title.as_deref().unwrap_or("curvebook-print");
        let status = os_integration::open_os_print_preview_dialog_titled(&spool, title).map_err(UiError::InvalidParam)?;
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
            self.canvas_dialogs.convert_archetype.open_for_sheet(ds);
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

    /// Save the active [`ProjectDocument`] into [`Self::virtual_workspace`] (`QOL-10`, in-memory).
    ///
    /// # Errors
    /// Returns [`UiError`] if serialization fails.
    pub fn save_to_virtual_workspace(&mut self, file_name: &str) -> Result<usize, UiError> {
        self.virtual_workspace.save_project_archive(file_name, self.session.document()).map_err(UiError::VirtualWorkspace)
    }

    /// Load a `.curvebook` archive from [`Self::virtual_workspace`] into the active [`Session`] (`QOL-10`).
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
    /// (`theme`, `locale`, `shortcuts`, `host_draws_menu_bar`, `rulers_visible`).
    pub fn replace_session_preserving_policies(&mut self, mut session: Session) {
        session.set_path_policy(self.session.path_policy().clone());

        let rulers_visible = self.canvas_dialogs.rulers_visible;
        let layout_prefs = self.workspace_layout_preferences();
        let saved_descriptive_default = self.saved_descriptive_default().cloned();
        let saved_export_figure_default = self.saved_export_figure_default().cloned();
        let saved_stats_defaults = std::mem::take(&mut self.egui_views.stats_modals.saved_defaults);
        self.session = session;
        self.nav = WorkspaceNavState::default();
        self.grid = GridViewState::default();
        self.grid.apply_locale_preset(&self.locale_preset);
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
        }
        self.apply_workspace_layout_preferences(layout_prefs);
        self.set_saved_descriptive_default(saved_descriptive_default);
        self.set_saved_export_figure_default(saved_export_figure_default);
        self.batch_undo_log = None;
        self.mutation_seq.0 = self.mutation_seq.0.wrapping_add(1);
        self.sync_views();
    }

    /// Dispatch a keyboard shortcut combination (such as `"F6"`, `"Shift+F6"`, or a customized
    /// binding) through [`Self::shortcuts`].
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

    /// Synchronize navigator entries, family pane links, and status-bar statistics from `Session`.
    pub fn sync_views(&mut self) {
        self.grid.import.path_policy = self.session.path_policy().clone();
        self.nav.sync_from_document(self.session.document());
        self.split.sync_pin_invariants(self.session.document());
        self.grid.refresh_selection_stats(self.session.document());
        self.egui_views.sync_kind_mru_with_document(self.session.document());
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
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_and_record(journal, command_id, params)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, outcome))
    }

    pub(crate) fn execute_session_typed_cmd_with_journal<B: curvebook_format::JournalBackend>(
        &mut self,
        journal: &mut curvebook_format::CrashRecoveryJournal<B>,
        cmd: curvebook_engine::EngineCommand,
    ) -> Result<CommandOutcome, EngineError> {
        let command_id = cmd.command_id();
        let prev_active = self.session.document().active_sheet_id.clone();
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_typed_and_record(journal, cmd)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, prev_active, outcome))
    }

    /// Take the next pending buffered trailing-studio command using disjoint field borrows,
    /// avoiding a full [`curvebook_doc::ProjectDocument`] clone (`CB-344`).
    pub fn take_buffered_studio_command(&mut self, queued_only: bool) -> Option<(&'static str, serde_json::Value)> {
        let doc = self.session.document();
        if queued_only {
            self.egui_views.trailing_studio.take_next_queued_buffered_command(doc)
        } else {
            self.egui_views.trailing_studio.take_pending_buffered_command(doc)
        }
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

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};

    use curvebook_doc::{CellCoord, SheetCellRange};
    use serde_json::{Value, json};

    use super::menus::ui_commands::UI_COMMANDS;
    use super::{ClipboardBundle, ControlAuth, PrintJobSpec, UiApp, parse_control_port, serve_control_stream};

    #[test]
    fn ui_commands_table_covers_parity_surface() {
        assert_eq!(UI_COMMANDS.len(), 103);
        for required in [
            "ui.project.openExample",
            "ui.import.data.open",
            "ui.export.pzfx.open",
            "ui.export.archive.open",
            "ui.export.pptx.open",
            "ui.export.docx.open",
            "ui.navigator.toggle",
            "ui.inspector.toggle",
            "ui.inspector.open",
            "ui.family.toggle",
            "ui.palette.open",
            "ui.sheet.find",
            "ui.analyze.open",
            "ui.editParams.open",
            "ui.changeGraphType.open",
            "ui.clonePipeline.open",
            "ui.applyStyleFrom.open",
            "ui.graph.updateFigureStyle",
            "ui.graph.create.open",
            "ui.layout.equalizeScaling.open",
            "ui.view.rowTitles.toggle",
            "ui.gridOverlay.toggle",
            "ui.embeddedTable.format.open",
            "ui.image.format.open",
            "ui.zoom.in",
            "ui.zoom.out",
            "ui.zoom.fitSheet",
            "ui.gallery.toggle",
            "ui.rulers.toggle",
            "ui.pane.cycle",
            "ui.shortcut.set",
            "ui.shortcut.reset",
            "ui.locale.set",
            "ui.theme.set",
            "ui.screenshot",
            "ui.event.dispatch",
            "ui.split.toggle",
            "ui.brush.point",
            "ui.result.copyMethodsReport",
            "ui.result.applyRemediation",
            "ui.canvas.applyPreset",
            "ui.canvas.preflight",
            "ui.previewFilter.set",
            "ui.grid.excludeWithReason",
            "ui.table.convertArchetype.open",
            "ui.import.reshape.open",
            "app.about",
            "app.cite",
            "app.feedback",
            "app.manual",
            "ui.table.clear",
            "ui.sheet.reorder.open",
            "ui.sheet.rename.open",
            "ui.table.decimalFormat.open",
            "ui.table.recodeLevels.open",
            "ui.info.removeConstant",
            "ui.graph.compactLetterDisplay",
            "ui.layout.bringToFront",
            "ui.layout.bringForward",
            "ui.layout.sendBackward",
            "ui.layout.sendToBack",
            "ui.table.insertColumnOrRows.open",
            "ui.graph.goToSourceData",
            "ui.graph.linkConstant.open",
            "ui.text.setFont",
            "ui.text.setSize",
            "ui.text.larger",
            "ui.text.smaller",
            "ui.text.toggleBold",
            "ui.text.toggleItalic",
            "ui.text.toggleUnderline",
            "ui.text.setColor",
            "ui.text.setAlign",
            "ui.analyze.quick",
        ] {
            assert!(UI_COMMANDS.iter().any(|spec| spec.id == required), "missing UI command {required}");
        }
        let locale_doc = UI_COMMANDS.iter().find(|spec| spec.id == "ui.locale.set").map(|spec| spec.params_doc).unwrap_or("");
        for tag in ["it", "nl", "pl", "ru", "tr", "da", "ar", "he"] {
            assert!(locale_doc.contains(tag), "ui.locale.set params doc missing `{tag}`: {locale_doc}");
        }
    }

    #[test]
    fn ui_app_facade_and_control_line_smoke() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();
        let reply = app.dispatch_control_line("{\"id\":\"1\",\"method\":\"ui.navigator.toggle\"}");
        let v: Value = serde_json::from_str(&reply)?;
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["id"], json!("1"));
        assert!(!app.nav.navigator_open);

        let create = app.dispatch_control_line(
            "{\"id\":\"2\",\"method\":\"sheet.createData\",\"params\":{\"sheet_id\":\"data-1\",\"title\":\"Assay\",\"kind\":\"xy\",\"auto_graph\":true}}",
        );
        let c: Value = serde_json::from_str(&create)?;
        assert_eq!(c["ok"], json!(true));
        assert!(!app.nav.entries.is_empty());
        assert!(app.visible_grid_window().is_some());
        Ok(())
    }

    #[test]
    fn control_commands_ui_parity_clipboard_and_print_spool() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();

        // Populate data + graph
        let script = [
            json!({"id": 1, "op": "ping"}),
            json!({"id": 2, "op": "command.list"}),
            json!({"id": 3, "op": "command.run", "command": "sheet.createData", "params": {"sheet_id": "xy-1", "graph_sheet_id": "graph-xy-1", "title": "Dose", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": true}}),
            json!({"id": 4, "op": "table.setXCells", "params": {"sheet_id": "xy-1", "values": [1.0, 2.0, 3.0]}}),
            json!({"id": 5, "op": "table.setCell", "params": {"sheet_id": "xy-1", "row": 0, "col": 0, "subcol": 0, "value": 10.0}}),
            json!({"id": 6, "op": "table.setCell", "params": {"sheet_id": "xy-1", "row": 1, "col": 0, "subcol": 0, "value": 20.0}}),
            json!({"id": 7, "op": "table.setCell", "params": {"sheet_id": "xy-1", "row": 2, "col": 0, "subcol": 0, "value": 30.0}}),
            json!({"id": 8, "op": "ui.family.toggle"}),
            json!({"id": 9, "op": "ui.palette.open"}),
            json!({"id": 10, "op": "ui.analyze.open", "params": {"sheet_id": "xy-1"}}),
            json!({"id": 11, "op": "ui.changeGraphType.open", "params": {"sheet_id": "graph-xy-1"}}),
            json!({"id": 12, "op": "ui.clonePipeline.open", "params": {"sheet_id": "xy-1"}}),
            json!({"id": 13, "op": "ui.zoom.fitSheet"}),
            json!({"id": 14, "op": "ui.locale.set", "params": {"locale": "de"}}),
            json!({"id": 15, "op": "ui.theme.set", "params": {"mode": "dark"}}),
            json!({"id": 16, "op": "ui.screenshot", "params": {"width_px": 256, "height_px": 160, "dpi": 72}}),
            json!({"id": 17, "op": "render.svg", "sheetId": "graph-xy-1"}),
            json!({"id": 18, "op": "render.pdf", "sheetId": "graph-xy-1"}),
            json!({"id": 19, "op": "doc.inspect"}),
            json!({"id": 20, "op": "ui.state"}),
            json!({"id": 21, "op": "app.about"}),
            json!({"id": 22, "op": "app.quit"}),
        ];

        let auth = ControlAuth::from_token("sample-lib-parity-token")?;
        let mut input = format!("{{\"id\": 0, \"method\": \"auth\", \"params\": {{\"token\": \"{}\"}}}}\n", auth.as_str());
        for req in &script {
            input.push_str(&serde_json::to_string(req)?);
            input.push('\n');
        }
        input.push_str("{\"id\": 99, \"op\": \"ping\"}\n");

        let mut reader = BufReader::new(Cursor::new(input.as_bytes()));
        let mut output = Vec::new();
        serve_control_stream(&mut app, &mut reader, &mut output, &auth)?;

        let out_str = String::from_utf8(output)?;
        let lines: Vec<&str> = out_str.lines().collect();
        assert_eq!(lines.len(), script.len() + 1, "stream must stop immediately after app.quit");
        for line in &lines {
            let parsed: Value = serde_json::from_str(line)?;
            assert_eq!(parsed["ok"], json!(true), "unexpected error response: {parsed}");
        }

        let screenshot: Value = serde_json::from_str(lines[16])?;
        assert_eq!(screenshot["result"]["format"], json!("png"));
        assert_eq!(screenshot["result"]["width_px"], json!(256));
        assert!(screenshot["result"]["data_base64"].as_str().is_some_and(|b64| b64.starts_with("iVBORw0K")));

        let svg_resp: Value = serde_json::from_str(lines[17])?;
        assert!(svg_resp["result"]["svg"].as_str().is_some_and(|s| s.contains("<svg")));

        let ui_state: Value = serde_json::from_str(lines[20])?;
        assert_eq!(ui_state["result"]["locale"], json!("de"));
        assert_eq!(ui_state["result"]["theme_mode"], json!("dark"));
        assert_eq!(ui_state["result"]["family_open"], json!(true));

        // Hardware payloads
        let graph_id = app.document().graph_sheets.first().map(|g| g.id.clone()).ok_or("missing auto graph")?;
        let bundle = ClipboardBundle::from_sheet(app.session(), &graph_id, 144)?;
        assert!(bundle.pdf_bytes.starts_with(b"%PDF-"));
        assert!(bundle.svg.contains("<svg"));
        assert!(bundle.html.contains("<div class=\"curvebook-figure\""));
        assert!(bundle.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        let data_sheet = app.document().data_sheets.first().ok_or("missing data sheet")?;
        let tsv = ClipboardBundle::tsv_from_datasheet(data_sheet, ',')?;
        assert!(tsv.contains('\t'));

        // PR118-04: platform-aware parent derivation, Windows drive root, and significant whitespace.
        let mut recents = super::RecentItemsPreferences::default();
        recents.record_file(r"/lab/marker\set.curvebook");
        assert_eq!(recents.folders.first().map(String::as_str), Some("/lab"));
        recents.record_file(r"C:\assay.curvebook");
        assert_eq!(recents.folders.first().map(String::as_str), Some(r"C:\"));
        recents.record_file("/lab/ data /assay.curvebook");
        assert_eq!(recents.folders.first().map(String::as_str), Some("/lab/ data "));
        let block = ClipboardBundle::tsv_from_datasheet_range(data_sheet, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)), '.');
        assert!(block.contains("10"));

        let print_out = PrintJobSpec::publication_100_percent().with_crop_and_bleed(9.0).spool_pdf(app.session())?;
        assert!(print_out.pdf_bytes.starts_with(b"%PDF-"));
        assert_eq!(print_out.page_count, 1);
        assert!((print_out.scale_percent - 100.0).abs() < 1e-9);

        assert!(parse_control_port("0").is_err());
        assert_eq!(parse_control_port("9001").ok(), Some(9001));
        Ok(())
    }

    #[test]
    fn atomic_batch_rolls_back_state_on_failure() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();
        let req = json!({
            "id": "b1",
            "method": "command.batch",
            "params": {
                "atomic": true,
                "commands": [
                    {"command": "sheet.createData", "params": {"sheet_id": "temp-1", "title": "Temp"}},
                    {"command": "nonexistent.command", "params": {}}
                ]
            }
        });
        let reply = app.dispatch_control_line(&serde_json::to_string(&req)?);
        let v: Value = serde_json::from_str(&reply)?;
        assert_eq!(v["ok"], json!(false));
        assert_eq!(app.document().total_sheet_count(), 0);
        Ok(())
    }

    #[test]
    fn r16_22_ui_execute_typed_matches_wire_bookkeeping() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_engine::EngineCommand;
        use curvebook_engine::cmd::{project, sheet, table};

        let mut wire = UiApp::new();
        let mut typed = UiApp::new();

        wire.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "d1", "title": "Bookkeeping", "kind": "column", "rows": 3, "cols": 1, "auto_graph": false }),
        )?;
        typed.execute_typed(EngineCommand::SheetCreateData(sheet::CreateDataParams {
            sheet_id: Some(String::from("d1")),
            title: Some(String::from("Bookkeeping")),
            kind: Some(String::from("column")),
            rows: Some(3),
            cols: Some(1),
            auto_graph: Some(false),
            ..Default::default()
        }))?;

        wire.execute_command("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 7.5 }))?;
        typed.execute_typed(EngineCommand::TableSetCell(table::SetCellParams {
            sheet_id: String::from("d1"),
            coord: table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
            cell: table::CellPayloadFields { value: json!(7.5), decimal_separator: None, parse_asterisk_exclusion: None, excluded: None },
        }))?;

        wire.execute_command("project.exportPzfx", json!({}))?;
        typed.execute_typed(EngineCommand::ProjectExportPzfx(project::ExportPzfxParams { path: None, return_bytes: None }))?;

        assert_eq!(typed.mutation_seq(), wire.mutation_seq());
        assert_eq!(typed.document().total_sheet_count(), wire.document().total_sheet_count());
        assert_eq!(typed.document().active_sheet_id, wire.document().active_sheet_id);
        assert_eq!(typed.canvas_dialogs.status_banner, wire.canvas_dialogs.status_banner);
        assert!(typed.canvas_dialogs.status_banner.is_some(), "pzfx export status banner must be populated");

        let tmp_dir = std::env::temp_dir().join(format!("cb-ui-r16-22-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir)?;
        let p_wire = tmp_dir.join("wire.curvebook");
        let p_typed = tmp_dir.join("typed.curvebook");
        wire.execute_command("project.save", json!({ "path": p_wire.to_string_lossy() }))?;
        typed.execute_typed(EngineCommand::ProjectSave(project::SaveProjectParams {
            path: Some(p_typed.to_string_lossy().into_owned()),
            ..Default::default()
        }))?;
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert_eq!(typed.recent_items().files.len(), 1);
        assert_eq!(wire.recent_items().files.len(), 1);
        assert!(!typed.session().is_dirty());
        assert!(!wire.session().is_dirty());
        Ok(())
    }
}

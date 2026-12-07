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
pub mod dialogs_r9;
pub mod egui_shell;
pub mod grid_view;
pub mod i18n;
pub mod import_state;
pub use import_state as import_paste;
pub use import_state as import_preview_state;
pub mod inspect;
pub mod interaction;
pub mod menus;
pub mod modal_predicates;
pub mod os_integration;
pub mod power_wizard;
pub mod preferences;
pub mod search_engine;
pub mod text_bridge;
pub mod theme;
pub mod workspace_nav;

pub use curvebook_chart::{ChartScene, PointPt, PreflightIssue, SourceCellId};
use curvebook_doc::{ProjectDocument, SheetId, SheetSection, TableKind};
use curvebook_engine::{CommandOutcome, EngineError, Session};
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
    bind_control_tcp_listener, run_control_tcp_server, serve_control_listener, serve_control_listener_with_hook, validate_loopback_addr,
};
pub use dialogs_canvas::{
    ActiveDialog, AssumptionDiagnosticBanner, CanvasDialogState, ConvertArchetypeDialogState, CsvExportOptionsState, CsvExportTargetKind,
    ExcludeWithReasonDialogState, NoticeKey, NoticeSeverity, PrintDialogState, RemediationKind, SplitWorkspaceState, StatusNotice,
    notice_key_for_command,
};
pub use dialogs_r9::{InsertModelEquationDialogState, RandomSampleRowsDialogState, RandomizeGroupsDialogState, SimulateDistributionsDialogState};
pub use grid_view::GridViewState;
pub use i18n::{
    BETA_ACTIVE_LOCALES, LOCALES, LocalePreset, is_beta_active_locale, is_draft_translation_locale, locale_display_name, locale_picker_label,
    normalize_beta_gui_locale, normalize_locale, tr, tr_or_fallback,
};
pub use import_state::{
    ImportCommitMode, ImportOriginKind, ImportPasteWizardState, ImportReshapeMode, ImportReshapeState, ImportState, ImportWizardStage,
    PreviewXlsxSheetInfo, SpreadsheetFileKind, SpreadsheetImportDestination, SpreadsheetImportPreviewState, SpreadsheetImportRequest,
    SpreadsheetImportTrigger, SpreadsheetPreviewSnapshot, SpreadsheetPreviewTable, SpreadsheetReshapeKind, SpreadsheetReshapeOptions,
    SpreadsheetRowFilterMode, SpreadsheetRowFilterOptions, SpreadsheetSourceLinkOptions, XlsxSheetInfo, XlsxSheetSelection,
};
pub use inspect::{ImportWarningsSnapshot, ParityReport, ParityViolation, ScreenshotRegionTarget, UiTreeSnapshot, ZLayer};
pub use inspect::{inspect_ui_tree, inspect_ui_tree_for_metrics};
pub use interaction::{
    CanvasDragTarget, InlineEditorState, InlineEditorTarget, InteractionControllerState, KeyModifiers, LayoutResizeHandle, PointerButton,
    UiEventOutcome, UiInputEvent, ViewportMetrics, VirtualWorkspaceFolder, build_shortcut_candidates, dispatch_mouse_wheel, dispatch_ui_event,
};
pub use menus::{
    ActionRank, CommandTooltip, CuratedMenuNode, CuratedMenuSection, DESKTOP_HOST_ROUTED_COMMANDS, MenuSectionTooltips, ShortcutBinding,
    ShortcutExecution, ShortcutMatch, ShortcutRegistry, ShortcutScope, TOOLBAR_BUTTONS, ToolbarButtonSpec, ToolbarButtonTooltip, UI_COMMANDS,
    UiCommandSpec, command_tooltip, curated_menu_bar, default_command_action_rank, format_shortcut_for_os, format_shortcut_for_platform,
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
pub use preferences::{extract_compact_toolbar_from_preferences_extra, write_compact_toolbar_to_preferences_extra};
#[cfg(any(test, feature = "test-support"))]
pub use text_bridge::DesktopTextMeasurer;
pub use text_bridge::{FontFamilyKind, MeasuredTextMetrics, ShapedGlyphRun, ShapedTextLine, TextMeasurer, UiTextStyle};
pub use theme::{DerivedUiPalette, FontBook, ThemeSeeds, UiThemeMode, UiThemeSpec};
pub use workspace_nav::{NavigatorEntry, WorkspaceNavState};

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

/// Default interface zoom scale factor (`1.0x`).
pub const DEFAULT_UI_SCALE: f32 = 1.0;

/// Minimum allowed interface zoom scale factor (`75%`).
pub const MIN_UI_SCALE: f32 = 0.75;

/// Maximum allowed interface zoom scale factor (`300%`).
pub const MAX_UI_SCALE: f32 = 3.0;

/// Discrete step applied by `Cmd/Ctrl +` and `Cmd/Ctrl -` (`10%`).
pub const UI_SCALE_STEP: f32 = 0.1;

/// Current persisted `preferences.json` schema version supported for `ui_scale` migration.
pub const CURRENT_UI_PREFERENCES_VERSION: u32 = 1;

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

/// Clamp and quantize a requested `ui_scale` into `[MIN_UI_SCALE, MAX_UI_SCALE]` (2 decimal places).
#[must_use]
pub fn clamp_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() || scale <= 0.0 {
        return DEFAULT_UI_SCALE;
    }
    let clamped = scale.clamp_or_lo(MIN_UI_SCALE, MAX_UI_SCALE);
    (clamped * 100.0).round() / 100.0
}

/// Extract and migrate `ui_scale` (`"ui_scale"` or legacy v0 `"scale"`/`"uiScale"`) from a
/// `PreferencesFile.extra` map.
///
/// # Errors
/// Returns an error if a present `ui_scale` entry is not a finite positive JSON number.
pub fn extract_ui_scale_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>) -> Result<Option<f32>, String> {
    let raw_val = extra.get("ui_scale").or_else(|| extra.get("scale")).or_else(|| extra.get("uiScale"));
    let Some(val) = raw_val else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(num) = val.as_f64() else {
        return Err(String::from("`ui_scale` preference must be a finite positive number"));
    };
    if !num.is_finite() || num <= 0.0 {
        return Err(format!("`ui_scale` preference `{num}` must be finite and positive"));
    }
    #[allow(clippy::cast_possible_truncation)]
    let scale_f32 = num as f32;
    Ok(Some(clamp_ui_scale(scale_f32)))
}

/// Store migrated `ui_scale` cleanly inside a `PreferencesFile.extra` map, clearing legacy v0 keys.
pub fn write_ui_scale_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, scale: f32) {
    extra.remove("scale");
    extra.remove("uiScale");
    let clamped = clamp_ui_scale(scale);
    if (clamped - DEFAULT_UI_SCALE).abs() > 0.001 {
        let rounded_f64 = (f64::from(clamped) * 100.0).round() / 100.0;
        extra.insert(String::from("ui_scale"), serde_json::json!(rounded_f64));
    } else {
        extra.remove("ui_scale");
    }
}

/// Extract a persisted Descriptive Statistics default [`curvebook_doc::DescriptiveSpec`] from a
/// `PreferencesFile.extra` map.
///
/// # Errors
/// Returns an error if a present `"descriptive_stats_default"` entry is malformed or carries
/// invalid numeric bounds (`custom_upper_percentile`, `hypothetical_value`, or `significant_digits`).
pub fn extract_descriptive_default_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<curvebook_doc::DescriptiveSpec>, String> {
    let Some(val) = extra.get("descriptive_stats_default") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let mut spec: curvebook_doc::DescriptiveSpec =
        serde_json::from_value(val.clone()).map_err(|err| format!("`descriptive_stats_default` preference is invalid: {err}"))?;
    if let Some(p) = spec.custom_upper_percentile
        && (!p.is_finite() || !(50.0..100.0).contains(&p))
    {
        return Err(format!("`descriptive_stats_default.custom_upper_percentile` ({p}) must lie in [50, 100)"));
    }
    if let Some(mu) = spec.hypothetical_value
        && !mu.is_finite()
    {
        return Err(String::from("`descriptive_stats_default.hypothetical_value` must be finite"));
    }
    if let Some(d) = spec.significant_digits
        && !(1..=15).contains(&d)
    {
        return Err(format!("`descriptive_stats_default.significant_digits` ({d}) must lie in 1..=15"));
    }
    spec.save_as_default = false;
    Ok(Some(spec))
}

/// Default left Project Navigator dock width in logical points (`1.0x`).
pub const DEFAULT_NAVIGATOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator).default_w_pt;

/// Minimum left Project Navigator dock width in logical points (`1.0x`).
pub const MIN_NAVIGATOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator).min_w_pt;

/// Maximum left Project Navigator dock width in logical points (`1.0x`).
pub const MAX_NAVIGATOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator).max_w_pt;

/// Default right Format Inspector dock width in logical points (`1.0x`).
pub const DEFAULT_INSPECTOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector).default_w_pt;

/// Minimum right Format Inspector dock width in logical points (`1.0x`).
pub const MIN_INSPECTOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector).min_w_pt;

/// Maximum right Format Inspector dock width in logical points (`1.0x`).
pub const MAX_INSPECTOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector).max_w_pt;

const fn default_true() -> bool {
    true
}

/// Persisted desktop workspace pane visibility and width settings (`preferences.json`, `R10.41`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceLayoutPreferences {
    #[serde(default = "default_true")]
    pub navigator_open: bool,
    #[serde(default)]
    pub family_open: bool,
    #[serde(default = "default_true")]
    pub inspector_open: bool,
    #[serde(default)]
    pub leading_collapsed_rail: bool,
    #[serde(default)]
    pub trailing_collapsed_rail: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading_width_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing_width_pt: Option<f32>,
}

impl Default for WorkspaceLayoutPreferences {
    fn default() -> Self {
        let nav = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator);
        let family = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Family);
        let insp = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector);
        Self {
            navigator_open: nav.default_open,
            family_open: family.default_open,
            inspector_open: insp.default_open,
            leading_collapsed_rail: nav.default_collapsed_rail,
            trailing_collapsed_rail: insp.default_collapsed_rail,
            leading_width_pt: None,
            trailing_width_pt: None,
        }
    }
}

/// Bit-exact `Eq` snapshot of [`WorkspaceLayoutPreferences`] for host preference change detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceLayoutFingerprint {
    pub navigator_open: bool,
    pub family_open: bool,
    pub inspector_open: bool,
    pub leading_collapsed_rail: bool,
    pub trailing_collapsed_rail: bool,
    pub leading_width_bits: Option<u32>,
    pub trailing_width_bits: Option<u32>,
}

impl WorkspaceLayoutPreferences {
    /// Clamp finite widths to canonical bounds, quantize to `0.1 pt`, and clear near-default widths.
    #[must_use]
    pub fn normalized(self) -> Self {
        let nav = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator);
        let insp = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector);
        Self {
            navigator_open: self.navigator_open,
            family_open: self.family_open,
            inspector_open: self.inspector_open,
            leading_collapsed_rail: self.leading_collapsed_rail,
            trailing_collapsed_rail: self.trailing_collapsed_rail,
            leading_width_pt: nav.normalize_width_opt(self.leading_width_pt),
            trailing_width_pt: insp.normalize_width_opt(self.trailing_width_pt),
        }
    }

    /// Return a bit-exact `Eq` fingerprint after canonical normalization.
    #[must_use]
    pub fn fingerprint(self) -> WorkspaceLayoutFingerprint {
        let norm = self.normalized();
        WorkspaceLayoutFingerprint {
            navigator_open: norm.navigator_open,
            family_open: norm.family_open,
            inspector_open: norm.inspector_open,
            leading_collapsed_rail: norm.leading_collapsed_rail,
            trailing_collapsed_rail: norm.trailing_collapsed_rail,
            leading_width_bits: norm.leading_width_pt.map(f32::to_bits),
            trailing_width_bits: norm.trailing_width_pt.map(f32::to_bits),
        }
    }
}

/// Named desktop workspace layout presets exposed under `Window › Workspace Presets` (`R31.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspacePreset {
    Default,
    DataPrep,
    Modeling,
    Publication,
    Compact,
}

impl WorkspacePreset {
    /// Ordered list of all shipped workspace presets.
    pub const ALL: [Self; 5] = [Self::Default, Self::DataPrep, Self::Modeling, Self::Publication, Self::Compact];

    /// Parse a preset slug (`default`, `data_prep`, `modeling`, `publication`, `compact`).
    #[must_use]
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "default" => Some(Self::Default),
            "data_prep" | "dataprep" => Some(Self::DataPrep),
            "modeling" | "modelling" => Some(Self::Modeling),
            "publication" | "pub" => Some(Self::Publication),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }

    /// Canonical wire/parameter slug for this preset.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::DataPrep => "data_prep",
            Self::Modeling => "modeling",
            Self::Publication => "publication",
            Self::Compact => "compact",
        }
    }

    /// Pane visibility, collapsed-rail, and width settings for this preset.
    #[must_use]
    pub fn preferences(self) -> WorkspaceLayoutPreferences {
        match self {
            Self::Default => WorkspaceLayoutPreferences::default(),
            Self::DataPrep => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: false,
                inspector_open: true,
                leading_collapsed_rail: false,
                trailing_collapsed_rail: false,
                leading_width_pt: Some(220.0),
                trailing_width_pt: None,
            }
            .normalized(),
            Self::Modeling => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: true,
                inspector_open: true,
                leading_collapsed_rail: false,
                trailing_collapsed_rail: false,
                leading_width_pt: None,
                trailing_width_pt: Some(300.0),
            }
            .normalized(),
            Self::Publication => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: false,
                inspector_open: true,
                leading_collapsed_rail: true,
                trailing_collapsed_rail: false,
                leading_width_pt: None,
                trailing_width_pt: Some(320.0),
            }
            .normalized(),
            Self::Compact => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: false,
                inspector_open: true,
                leading_collapsed_rail: true,
                trailing_collapsed_rail: true,
                leading_width_pt: None,
                trailing_width_pt: None,
            }
            .normalized(),
        }
    }

    /// Default Navigator / Family vertical split fraction for this preset.
    #[must_use]
    pub const fn nav_split_fraction(self) -> f32 {
        match self {
            Self::DataPrep => 0.65,
            Self::Modeling => 0.60,
            Self::Default | Self::Publication | Self::Compact => 0.62,
        }
    }

    /// Identify which preset (if any) matches `prefs` exactly.
    #[must_use]
    pub fn from_preferences(prefs: WorkspaceLayoutPreferences) -> Option<Self> {
        let fp = prefs.fingerprint();
        Self::ALL.into_iter().find(|preset| preset.preferences().fingerprint() == fp)
    }

    /// Return the next preset in cyclic order (`Default -> DataPrep -> Modeling -> Publication -> Compact -> Default`).
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Default => Self::DataPrep,
            Self::DataPrep => Self::Modeling,
            Self::Modeling => Self::Publication,
            Self::Publication => Self::Compact,
            Self::Compact => Self::Default,
        }
    }
}

/// Extract persisted [`WorkspaceLayoutPreferences`] from a `PreferencesFile.extra` map (`R10.41`).
///
/// # Errors
/// Returns an error if a present `"workspace_layout"` entry is malformed or contains non-finite
/// or non-positive dock widths.
pub fn extract_workspace_layout_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<WorkspaceLayoutPreferences>, String> {
    let Some(val) = extra.get("workspace_layout") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(obj) = val.as_object() else {
        return Err(String::from("`workspace_layout` preference must be a JSON object"));
    };
    for key in ["leading_width_pt", "trailing_width_pt"] {
        if let Some(w_val) = obj.get(key)
            && !w_val.is_null()
        {
            let Some(num) = w_val.as_f64() else {
                return Err(format!("`workspace_layout.{key}` must be a finite positive number"));
            };
            if !num.is_finite() || num <= 0.0 {
                return Err(format!("`workspace_layout.{key}` ({num}) must be finite and positive"));
            }
        }
    }
    let parsed: WorkspaceLayoutPreferences =
        serde_json::from_value(val.clone()).map_err(|err| format!("`workspace_layout` preference is invalid: {err}"))?;
    Ok(Some(parsed.normalized()))
}

/// Store or clear the user's persisted [`WorkspaceLayoutPreferences`] inside a `PreferencesFile.extra` map.
pub fn write_workspace_layout_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, prefs: WorkspaceLayoutPreferences) {
    let normalized = prefs.normalized();
    if normalized == WorkspaceLayoutPreferences::default() {
        extra.remove("workspace_layout");
        return;
    }
    if let Ok(val) = serde_json::to_value(normalized) {
        extra.insert(String::from("workspace_layout"), val);
    }
}

/// Maximum number of recently used project/data files retained in `preferences.json` (`R10.32`).
pub const MAX_RECENT_FILES: usize = 10;

/// Maximum number of recently used folders retained in `preferences.json` (`R10.32`).
pub const MAX_RECENT_FOLDERS: usize = 6;

const MAX_RECENT_PATH_BYTES: usize = 4_096;

/// Persisted list of recently used files and folders shown in **Open a File** (`R10.32`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentItemsPreferences {
    /// Most-recently-used file paths (newest first, deduplicated, capped at [`MAX_RECENT_FILES`]).
    #[serde(default)]
    pub files: Vec<String>,
    /// Most-recently-used folder paths (newest first, deduplicated, capped at [`MAX_RECENT_FOLDERS`]).
    #[serde(default)]
    pub folders: Vec<String>,
}

fn sanitize_recent_path(raw: &str) -> Option<String> {
    if raw.trim().is_empty() || raw.len() > MAX_RECENT_PATH_BYTES || raw.contains('\0') {
        return None;
    }
    Some(raw.to_owned())
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn is_windows_unc_path(path: &str) -> bool {
    path.starts_with(r"\\")
}

fn extract_parent_folder(path: &str) -> Option<String> {
    if is_windows_drive_path(path) {
        let sep = path.as_bytes()[2] as char;
        let trimmed = path.trim_end_matches(['\\', '/']);
        if trimmed.len() <= 2 {
            // Already at drive root (`C:\`).
            return None;
        }
        let idx = trimmed.rfind(['\\', '/'])?;
        let parent = trimmed.get(..idx)?;
        if parent.len() == 2 && parent.as_bytes()[1] == b':' {
            return sanitize_recent_path(&format!("{parent}{sep}"));
        }
        return sanitize_recent_path(parent);
    }
    if is_windows_unc_path(path) {
        let trimmed = path.trim_end_matches(['\\', '/']);
        let idx = trimmed.rfind(['\\', '/'])?;
        if idx <= 1 {
            return None;
        }
        let parent = trimmed.get(..idx)?;
        // Avoid returning bare `\\server` when only `\\server\share` was given.
        if !parent.get(2..).is_some_and(|rest| rest.contains(['\\', '/'])) {
            return None;
        }
        return sanitize_recent_path(parent);
    }
    let parent = std::path::Path::new(path).parent()?;
    let parent_str = parent.to_str()?;
    if parent_str.is_empty() {
        return None;
    }
    sanitize_recent_path(parent_str)
}

fn push_mru(list: &mut Vec<String>, entry: String, cap: usize) {
    list.retain(|existing| existing != &entry);
    list.insert(0, entry);
    list.truncate(cap);
}

impl RecentItemsPreferences {
    /// Returns `true` when neither recent files nor recent folders have any entries.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty() && self.folders.is_empty()
    }

    /// Return a deduplicated, length-bounded copy of the recent files and folders lists.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut out = Self::default();
        for raw in &self.files {
            if let Some(clean) = sanitize_recent_path(raw)
                && !out.files.contains(&clean)
                && out.files.len() < MAX_RECENT_FILES
            {
                out.files.push(clean);
            }
        }
        for raw in &self.folders {
            if let Some(clean) = sanitize_recent_path(raw)
                && !out.folders.contains(&clean)
                && out.folders.len() < MAX_RECENT_FOLDERS
            {
                out.folders.push(clean);
            }
        }
        out
    }

    /// Record a recently opened or saved file path (and its parent folder, when present).
    pub fn record_file(&mut self, raw_path: &str) {
        let Some(clean) = sanitize_recent_path(raw_path) else {
            return;
        };
        if let Some(folder) = extract_parent_folder(&clean) {
            push_mru(&mut self.folders, folder, MAX_RECENT_FOLDERS);
        }
        push_mru(&mut self.files, clean, MAX_RECENT_FILES);
    }

    /// Record a recently used folder path.
    pub fn record_folder(&mut self, raw_path: &str) {
        let Some(clean) = sanitize_recent_path(raw_path) else {
            return;
        };
        push_mru(&mut self.folders, clean, MAX_RECENT_FOLDERS);
    }

    /// Clear all remembered recent files and folders.
    pub fn clear(&mut self) {
        self.files.clear();
        self.folders.clear();
    }
}

/// Extract persisted [`RecentItemsPreferences`] from a `PreferencesFile.extra` map (`R10.32`).
///
/// # Errors
/// Returns an error if a present `"recent_items"` entry is malformed.
pub fn extract_recent_items_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<RecentItemsPreferences>, String> {
    let Some(val) = extra.get("recent_items") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    if !val.is_object() {
        return Err(String::from("`recent_items` preference must be a JSON object"));
    }
    let parsed: RecentItemsPreferences = serde_json::from_value(val.clone()).map_err(|err| format!("`recent_items` preference is invalid: {err}"))?;
    Ok(Some(parsed.normalized()))
}

/// Store or clear the user's persisted [`RecentItemsPreferences`] inside a `PreferencesFile.extra` map (`R10.32`).
pub fn write_recent_items_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, prefs: &RecentItemsPreferences) {
    let normalized = prefs.normalized();
    if normalized.is_empty() {
        extra.remove("recent_items");
        return;
    }
    if let Ok(val) = serde_json::to_value(normalized) {
        extra.insert(String::from("recent_items"), val);
    }
}

/// Store or clear the user's persisted Descriptive Statistics default inside a `PreferencesFile.extra` map.
pub fn write_descriptive_default_to_preferences_extra(
    extra: &mut serde_json::Map<String, serde_json::Value>,
    spec: Option<&curvebook_doc::DescriptiveSpec>,
) {
    let Some(spec) = spec else {
        extra.remove("descriptive_stats_default");
        return;
    };
    let mut normalized = spec.clone();
    normalized.save_as_default = false;
    if normalized == curvebook_doc::DescriptiveSpec::default() {
        extra.remove("descriptive_stats_default");
        return;
    }
    if let Ok(val) = serde_json::to_value(&normalized) {
        extra.insert(String::from("descriptive_stats_default"), val);
    }
}

/// Extract persisted [`dialogs_canvas::ExportFigureState`] default from a `PreferencesFile.extra` map (`R10.33`).
///
/// # Errors
/// Returns an error if a present `"export_figure_default"` entry is malformed.
pub fn extract_export_figure_default_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<dialogs_canvas::ExportFigureState>, String> {
    let Some(val) = extra.get("export_figure_default") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let state: dialogs_canvas::ExportFigureState =
        serde_json::from_value(val.clone()).map_err(|err| format!("`export_figure_default` preference is invalid: {err}"))?;
    Ok(Some(state))
}

/// Store or clear the user's persisted Export Figure default inside a `PreferencesFile.extra` map (`R10.33`).
pub fn write_export_figure_default_to_preferences_extra(
    extra: &mut serde_json::Map<String, serde_json::Value>,
    state: Option<&dialogs_canvas::ExportFigureState>,
) {
    let Some(state) = state else {
        extra.remove("export_figure_default");
        return;
    };
    if *state == dialogs_canvas::ExportFigureState::default() {
        extra.remove("export_figure_default");
        return;
    }
    if let Ok(val) = serde_json::to_value(state) {
        extra.insert(String::from("export_figure_default"), val);
    }
}

/// Migrate a raw `preferences.json` JSON object (`v0` -> `v1`), extracting normalized `ui_scale`
/// while refusing any schema version newer than [`CURRENT_UI_PREFERENCES_VERSION`].
///
/// # Errors
/// Returns an error if the root value is not a JSON object, its `version` field is invalid,
/// `version > CURRENT_UI_PREFERENCES_VERSION`, or `ui_scale` is malformed.
pub fn migrate_preferences_value_with_ui_scale(raw: &serde_json::Value) -> Result<(serde_json::Value, f32), String> {
    let mut obj = raw.as_object().cloned().ok_or_else(|| String::from("preferences root must be a JSON object"))?;
    let version = match obj.get("version") {
        None => 0_u64,
        Some(v) => v.as_u64().ok_or_else(|| String::from("preferences `version` must be an unsigned integer"))?,
    };
    if version > u64::from(CURRENT_UI_PREFERENCES_VERSION) {
        return Err(format!(
            "preferences schema version {version} is newer than supported version {CURRENT_UI_PREFERENCES_VERSION}; refusing to migrate or overwrite"
        ));
    }
    let scale = extract_ui_scale_from_preferences_extra(&obj)?.unwrap_or(DEFAULT_UI_SCALE);
    obj.insert(String::from("version"), serde_json::json!(CURRENT_UI_PREFERENCES_VERSION));
    write_ui_scale_to_preferences_extra(&mut obj, scale);
    Ok((serde_json::Value::Object(obj), scale))
}

/// Equality-transparent holder for a persistent headless `egui::Context` and simulation clock.
///
/// Cloning produces a fresh empty slot so cloned `UiApp` instances stay strictly isolated (`F8`).
pub(crate) struct HeadlessEguiCtxSlot {
    pub inner: std::sync::Arc<curvebook_platform::sync::Mutex<Option<(egui::Context, f64)>>>,
}

impl Default for HeadlessEguiCtxSlot {
    fn default() -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::Mutex::new(None)) }
    }
}

impl Clone for HeadlessEguiCtxSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for HeadlessEguiCtxSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HeadlessEguiCtxSlot").finish()
    }
}

impl PartialEq for HeadlessEguiCtxSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

struct ScreenshotEguiCache {
    ctx: egui::Context,
    rasterizer: egui_shell::rasterizer::EguiSoftwareRasterizer,
    time_sec: f64,
    last_viewport: (u32, u32, u16, u32),
    last_effective_scale: f32,
    last_fit_scale: f32,
    secondary_effective_scale: f32,
    secondary_fit_scale: f32,
}

/// Equality-transparent holder for a reusable offscreen screenshot `egui::Context` and
/// software rasterizer. Keeps font atlas and icon textures warm across screenshots on the
/// same [`UiApp`]; cloning produces a fresh empty slot so cloned apps stay isolated.
pub(crate) struct ScreenshotEguiSlot {
    inner: std::sync::Arc<curvebook_platform::sync::Mutex<Option<ScreenshotEguiCache>>>,
}

impl Default for ScreenshotEguiSlot {
    fn default() -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::Mutex::new(None)) }
    }
}

impl Clone for ScreenshotEguiSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ScreenshotEguiSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ScreenshotEguiSlot").finish()
    }
}

impl PartialEq for ScreenshotEguiSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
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

/// Equality-transparent monotonic mutation counter tracking UI/session mutations even across undo eviction.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MutationCounter(pub u64);

impl PartialEq for MutationCounter {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Equality-transparent holder for [`UiApp`]'s active [`PlatformClipboardAdapter`].
#[derive(Debug, Clone)]
pub(crate) struct ClipboardAdapterSlot {
    pub adapter: std::sync::Arc<dyn PlatformClipboardAdapter>,
    pub is_custom: bool,
}

impl Default for ClipboardAdapterSlot {
    fn default() -> Self {
        Self { adapter: std::sync::Arc::new(os_integration::SystemPlatformClipboardAdapter), is_custom: false }
    }
}

impl PartialEq for ClipboardAdapterSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Equality-transparent holder for [`UiApp`]'s active [`PlatformUrlOpener`].
#[derive(Debug, Clone)]
pub(crate) struct UrlOpenerSlot {
    pub opener: std::sync::Arc<dyn PlatformUrlOpener>,
    pub is_custom: bool,
}

impl Default for UrlOpenerSlot {
    fn default() -> Self {
        Self { opener: std::sync::Arc::new(os_integration::SystemPlatformUrlOpener::guarded()), is_custom: false }
    }
}

impl PartialEq for UrlOpenerSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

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
            mutation_seq: MutationCounter(0),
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
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_as_ui(command_id, params)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, outcome))
    }

    pub(crate) fn execute_session_typed_cmd(&mut self, cmd: curvebook_engine::EngineCommand) -> Result<CommandOutcome, EngineError> {
        let command_id = cmd.command_id();
        let outcome = Self::record_session_cmd_on(&mut self.session, self.batch_undo_log.as_mut(), &mut self.mutation_seq, command_id, |session| {
            session.execute_typed(cmd)
        })?;
        Ok(self.finish_ui_command_execution(command_id, None, false, outcome))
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
        self.clipboard_adapter = ClipboardAdapterSlot { adapter, is_custom: true };
    }

    /// Borrow the currently configured [`PlatformClipboardAdapter`].
    #[must_use]
    pub fn clipboard_adapter(&self) -> &dyn PlatformClipboardAdapter {
        self.clipboard_adapter.adapter.as_ref()
    }

    /// Return whether a caller explicitly installed a custom [`PlatformClipboardAdapter`].
    #[must_use]
    pub const fn has_custom_clipboard_adapter(&self) -> bool {
        self.clipboard_adapter.is_custom
    }

    /// Install a custom [`PlatformUrlOpener`] (such as [`SystemPlatformUrlOpener::live`] for
    /// interactive desktop windows or `StubPlatformUrlOpener` for deterministic tests).
    pub fn set_url_opener(&mut self, opener: std::sync::Arc<dyn PlatformUrlOpener>) {
        self.url_opener = UrlOpenerSlot { opener, is_custom: true };
    }

    /// Borrow the currently configured [`PlatformUrlOpener`].
    #[must_use]
    pub fn url_opener(&self) -> &dyn PlatformUrlOpener {
        self.url_opener.opener.as_ref()
    }

    /// Return whether a caller explicitly installed a custom [`PlatformUrlOpener`].
    #[must_use]
    pub const fn has_custom_url_opener(&self) -> bool {
        self.url_opener.is_custom
    }

    /// Open CurveBook's GitHub issue template chooser ([`GITHUB_FEEDBACK_URL`]) in the configured
    /// [`PlatformUrlOpener`].
    ///
    /// Leaves `canvas_dialogs.active_dialog` untouched (keeping `About CurveBook` open when invoked
    /// from its `Send Feedback` button), never writes to the clipboard, and records a concise
    /// fallback message in `canvas_dialogs.status_banner` when the URL opener reports unavailable.
    ///
    /// # Errors
    /// Returns an error if URL validation fails or the configured opener returns an error.
    pub fn open_feedback_on_github(&mut self) -> Result<OsAdapterStatus, String> {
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
    /// Returns an error if URL validation fails or the configured opener returns an error.
    pub fn open_citation_url(&mut self) -> Result<OsAdapterStatus, String> {
        let url = curvebook_doc::CURVEBOOK_CITATION.primary_citation_url();
        self.open_allowlisted_url(&url)
    }

    /// Open CurveBook's GitHub repository in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns an error string if the OS launcher fails.
    pub fn open_repository_url(&mut self) -> Result<OsAdapterStatus, String> {
        self.open_allowlisted_url(curvebook_doc::CURVEBOOK_CITATION.repository_url)
    }

    /// Open the CurveBook help `mailto:` address in the user's mail client (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns an error string if the OS launcher fails.
    pub fn open_help_email(&mut self) -> Result<OsAdapterStatus, String> {
        self.open_allowlisted_url(crate::os_integration::HELP_MAILTO_URL)
    }

    /// Open CurveBook's online manual in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns an error string if the OS launcher fails.
    pub fn open_manual_website(&mut self) -> Result<OsAdapterStatus, String> {
        self.open_allowlisted_url(crate::os_integration::MANUAL_WEBSITE_URL)
    }

    /// Open CurveBook's GitHub issues page in the user's browser (exact-match allowlisted).
    ///
    /// # Errors
    /// Returns an error string if the OS launcher fails.
    pub fn open_github_issues(&mut self) -> Result<OsAdapterStatus, String> {
        self.open_allowlisted_url(crate::os_integration::GITHUB_ISSUES_URL)
    }

    fn open_allowlisted_url(&mut self, url: &str) -> Result<OsAdapterStatus, String> {
        let status = if !self.url_opener.is_custom && self.is_human_path_only() {
            validate_external_url(url)?;
            OsAdapterStatus::unavailable("os-browser", "browser launch disabled under human_path_only without custom URL opener")
        } else {
            self.url_opener.opener.open_external_url(url)?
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
    pub fn open_spreadsheet_import_request(&mut self, request: &SpreadsheetImportRequest) -> Result<(), String> {
        if self.has_open_modal() && self.canvas_dialogs.active_dialog != ActiveDialog::ImportDataPreview {
            return Err(String::from("cannot import files while another dialog is open; close or finish the current dialog first"));
        }
        let policy = self.session.path_policy().clone();
        let project_has_content = self.document().total_sheet_count() > 0 || self.session.is_dirty();
        if let Some(ref path) = request.path {
            self.grid.import.load_from_path(path, &policy, project_has_content)?;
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
    /// Returns an error if the clipboard adapter reports an error.
    pub fn copy_import_warnings_to_clipboard(&mut self) -> Result<(String, OsAdapterStatus), String> {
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

    pub(crate) fn write_clipboard_text(&self, text: &str) -> Result<OsAdapterStatus, String> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        self.clipboard_adapter.adapter.write_text(text)
    }

    pub(crate) fn write_clipboard_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, String> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        self.clipboard_adapter.adapter.write_bundle(bundle)
    }

    pub(crate) fn read_clipboard_text(&self) -> Result<OsAdapterStatus, String> {
        if !self.clipboard_adapter.is_custom && self.is_human_path_only() {
            return Ok(OsAdapterStatus::unavailable("os-pasteboard", "live OS pasteboard disabled under human_path_only without stub adapter"));
        }
        self.clipboard_adapter.adapter.read_text()
    }

    pub(crate) fn read_clipboard_image(&self) -> Result<Option<Vec<u8>>, String> {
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
        let recorded_path = matches!(command_id, "project.open" | "project.save" | "project.instantiateTemplate")
            .then(|| params.get("path").and_then(serde_json::Value::as_str).map(str::to_owned))
            .flatten();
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
        Ok(self.finish_ui_command_execution(command_id, recorded_path.as_deref(), true, outcome))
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
        Ok(self.finish_ui_command_execution(command_id, recorded_path.as_deref(), true, outcome))
    }

    /// Synchronize split-pane assignment and focus after `sheet.select` (`I3.6`).
    pub(crate) fn sync_split_after_sheet_select(&mut self, prev_active: Option<&SheetId>) {
        let doc = self.session.document().clone();
        if let Some(active_id) = doc.active_sheet_id.clone() {
            let last_sec = self.egui_views.center_stage.focused_split_pane == egui_shell::center_stage::SplitPaneSlot::Secondary;
            if let Some(next_sec) = self.split.on_navigator_select(&doc, prev_active, &active_id, last_sec) {
                self.egui_views.center_stage.focused_split_pane =
                    if next_sec { egui_shell::center_stage::SplitPaneSlot::Secondary } else { egui_shell::center_stage::SplitPaneSlot::Primary };
            }
        } else {
            self.split.sync_pin_invariants(&doc);
        }
    }

    fn finish_ui_command_execution(
        &mut self,
        command_id: &str,
        recorded_path: Option<&str>,
        sync_views: bool,
        outcome: CommandOutcome,
    ) -> CommandOutcome {
        if let Some(path) = recorded_path {
            self.record_recent_file(path);
        }
        self.surface_figure_export_warnings(command_id, &outcome.warnings);
        self.surface_pzfx_export_status(command_id, &outcome);
        self.surface_analysis_failure_status(command_id, &outcome);
        if command_id == "sheet.select" {
            self.sync_split_after_sheet_select(None);
        } else if command_id == "sheet.delete" {
            let doc = self.session.document().clone();
            self.split.sync_pin_invariants(&doc);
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
        if command_id == "sheet.select" {
            self.sync_split_after_sheet_select(prev_active.as_ref());
        } else if command_id == "sheet.delete" {
            let doc = self.session.document().clone();
            self.split.sync_pin_invariants(&doc);
        }
        self.sync_views();
        Ok(outcome)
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

    /// Drive an offscreen `egui` frame until `!ctx.will_discard()` settles, executing queued
    /// [`egui_shell::PendingUiIntents`] strictly once after settlement.
    ///
    /// # Errors
    /// Returns [`EngineError`] if the layout fails to settle within 8 passes or committing
    /// settled UI/engine intents fails.
    pub fn run_settled_egui_shell_frame(
        &mut self,
        logical_size_pt: [f32; 2],
        pixels_per_point: f32,
        rasterizer: Option<&mut egui_shell::rasterizer::EguiSoftwareRasterizer>,
        build_ui: impl FnMut(&mut egui::Ui, &mut Self, &mut egui_shell::FrameInspectMeta, &mut egui_shell::PendingUiIntents),
    ) -> Result<(egui::Context, egui::FullOutput, egui_shell::FrameInspectMeta, egui_shell::GeometryStamp), EngineError> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        let (output, meta, stamp) = run_settled_egui_on_ctx(&ctx, self, logical_size_pt, pixels_per_point, 0.0, rasterizer, build_ui)?;
        Ok((ctx, output, meta, stamp))
    }

    /// Build a settled `ui.inspect` [`UiTreeSnapshot`] through [`egui_shell::inspect_bridge`] on the
    /// minimal shell / `About` view.
    #[must_use]
    pub fn inspect_egui_shell_snapshot(&mut self, metrics: ViewportMetrics, scope: Option<&str>, include_bounds: bool) -> UiTreeSnapshot {
        self.sync_views();
        #[allow(clippy::cast_possible_truncation)]
        let w_pt = metrics.logical_width.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let h_pt = metrics.logical_height.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let ppp = metrics.clamped_scale_factor() as f32;
        if let Ok((_, mut output, meta, _stamp)) = self.run_settled_egui_shell_frame([w_pt, h_pt], ppp, None, |ui, app_ref, meta, intents| {
            let mut views = std::mem::take(&mut app_ref.egui_views);
            let _ = egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, meta, intents);
            app_ref.egui_views = views;
        }) {
            output.textures_delta.clear();
            egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui(
                self,
                &meta,
                output.platform_output.accesskit_update.as_ref(),
                scope,
                include_bounds,
                metrics,
            )
        } else {
            let empty_meta = egui_shell::FrameInspectMeta::default();
            egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui(self, &empty_meta, None, scope, include_bounds, metrics)
        }
    }

    fn with_screenshot_output<T>(
        &mut self,
        target: RenderTargetSpec,
        render_fn: impl FnOnce(
            &mut egui_shell::rasterizer::EguiSoftwareRasterizer,
            &egui::Context,
            &mut egui::FullOutput,
            egui_shell::rasterizer::EguiScreenshotRegions,
            egui::Color32,
        ) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        let has_env_fonts = std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty());
        let viewport_key = (target.width_px, target.height_px, target.dpi, self.ui_scale().to_bits());
        let cached = if has_env_fonts { None } else { self.screenshot_egui.inner.lock().ok().and_then(|mut g| g.take()) };
        let (is_warm, viewport_changed, mut cache) = match cached {
            Some(c) => {
                let changed = c.last_viewport != viewport_key;
                (true, changed, c)
            }
            None => {
                let ctx = egui::Context::default();
                egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
                (
                    false,
                    true,
                    ScreenshotEguiCache {
                        ctx,
                        rasterizer: egui_shell::rasterizer::EguiSoftwareRasterizer::new(),
                        time_sec: 0.0,
                        last_viewport: viewport_key,
                        last_effective_scale: self.egui_views.canvas_view.last_effective_scale,
                        last_fit_scale: self.egui_views.canvas_view.last_fit_scale,
                        secondary_effective_scale: self.egui_views.center_stage.secondary_canvas_view.last_effective_scale,
                        secondary_fit_scale: self.egui_views.center_stage.secondary_canvas_view.last_fit_scale,
                    },
                )
            }
        };

        let ppp = egui_shell::rasterizer::pixels_per_point_for_dpi(target.dpi);
        #[allow(clippy::cast_precision_loss)]
        let w_pt = (target.width_px.max(1) as f32) / ppp;
        #[allow(clippy::cast_precision_loss)]
        let h_pt = (target.height_px.max(1) as f32) / ppp;
        let mut regions = egui_shell::rasterizer::EguiScreenshotRegions::default();
        let saved_views = self.egui_views.clone();
        self.egui_views.canvas_view.synchronous_raster = true;
        self.egui_views.canvas_view.slot.cached_texture = None;
        self.egui_views.center_stage.secondary_canvas_view.synchronous_raster = true;
        self.egui_views.center_stage.secondary_canvas_view.slot.cached_texture = None;
        if is_warm {
            self.egui_views.canvas_view.last_effective_scale = cache.last_effective_scale;
            self.egui_views.canvas_view.last_fit_scale = cache.last_fit_scale;
            self.egui_views.center_stage.secondary_canvas_view.last_effective_scale = cache.secondary_effective_scale;
            self.egui_views.center_stage.secondary_canvas_view.last_fit_scale = cache.secondary_fit_scale;
        }
        let defer_first_pass = !is_warm || viewport_changed;
        let mut pass_idx = 0u32;
        let run_res = run_settled_egui_on_ctx(
            &cache.ctx,
            self,
            [w_pt, h_pt],
            ppp,
            cache.time_sec,
            Some(&mut cache.rasterizer),
            |ui, app_ref, meta, intents| {
                let mut views = std::mem::take(&mut app_ref.egui_views);
                let defer = defer_first_pass && pass_idx == 0;
                pass_idx = pass_idx.saturating_add(1);
                views.canvas_view.defer_synchronous_raster = defer;
                views.center_stage.secondary_canvas_view.defer_synchronous_raster = defer;
                let rep = egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, meta, intents);
                app_ref.egui_views = views;
                regions = rep.regions;
            },
        );
        cache.last_effective_scale = self.egui_views.canvas_view.last_effective_scale;
        cache.last_fit_scale = self.egui_views.canvas_view.last_fit_scale;
        cache.secondary_effective_scale = self.egui_views.center_stage.secondary_canvas_view.last_effective_scale;
        cache.secondary_fit_scale = self.egui_views.center_stage.secondary_canvas_view.last_fit_scale;
        self.egui_views = saved_views;
        let (mut output, _meta, stamp) = run_res.map_err(|err| RenderError::InvalidTarget { message: err.to_string() })?;
        let tokens = egui_shell::Tokens::from_theme_spec(&self.theme, &self.locale);
        let rendered = render_fn(&mut cache.rasterizer, &cache.ctx, &mut output, regions, tokens.surface_bg)?;
        if !has_env_fonts {
            #[allow(clippy::cast_precision_loss)]
            let delta_t = (stamp.frame_seq.max(1) as f64) * (1.0 / 60.0);
            cache.time_sec += delta_t;
            cache.last_viewport = viewport_key;
            if let Ok(mut guard) = self.screenshot_egui.inner.lock() {
                *guard = Some(cache);
            }
        }
        Ok(rendered)
    }

    /// Render a settled `egui` shell frame into a straight-RGBA [`RasterImage`] cropped to `region`.
    ///
    /// # Errors
    /// Returns [`RenderError`] when screenshot dimensions fail validation or the requested crop
    /// region (such as `Dialog` when no modal is open) is unavailable.
    pub fn render_egui_shell_rgba(&mut self, target: RenderTargetSpec, region: inspect::ScreenshotRegionTarget) -> Result<RasterImage, RenderError> {
        self.with_screenshot_output(target, |rasterizer, ctx, output, regions, clear_color| {
            rasterizer.render_egui_screenshot_rgba(ctx, output, target, region, regions, clear_color)
        })
    }

    /// Render a settled `ui.screenshot` PNG through [`egui_shell::rasterizer::EguiSoftwareRasterizer`].
    ///
    /// # Errors
    /// Returns [`RenderError`] when screenshot dimensions fail validation or the requested crop
    /// region (such as `Dialog` when no modal is open) is unavailable.
    pub fn render_egui_shell_screenshot_png(
        &mut self,
        target: RenderTargetSpec,
        region: inspect::ScreenshotRegionTarget,
    ) -> Result<(Vec<u8>, u32, u32), RenderError> {
        self.with_screenshot_output(target, |rasterizer, ctx, output, regions, clear_color| {
            rasterizer.render_egui_screenshot_png(ctx, output, target, region, regions, clear_color)
        })
    }

    /// Dispatch a HiDPI interactive [`UiInputEvent`] through the interaction controller (`G6`, `M7`).
    ///
    /// # Errors
    /// Returns a descriptive error string when a triggered engine or UI command fails.
    pub fn dispatch_ui_event(&mut self, event: UiInputEvent, metrics: ViewportMetrics) -> Result<UiEventOutcome, String> {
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
    /// Returns an error if no printable sheet exists, PDF generation fails, or OS spool submission fails.
    pub fn execute_print_dialog_spool(&mut self, submit_to_os: bool) -> Result<PrintSpoolOutput, String> {
        let spool = self.canvas_dialogs.print.job.spool_pdf(&self.session)?;
        self.canvas_dialogs.print.last_spool_bytes = spool.pdf_bytes.len();
        let copies = self.canvas_dialogs.print.copies.clamp_or_lo(1, 999);
        if submit_to_os {
            let printer = self.canvas_dialogs.print.selected_printer.as_deref();
            let status = os_integration::submit_os_print_job_with_copies(&spool, printer, copies)?;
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
    /// Returns an error if spooling or staging fails.
    pub fn open_system_print_dialog(&mut self) -> Result<OsAdapterStatus, String> {
        let spool = self.execute_print_dialog_spool(false)?;
        let title = self.canvas_dialogs.print.job.title.as_deref().unwrap_or("curvebook-print");
        let status = os_integration::open_os_system_print_dialog_titled(&spool, title, self.allow_live_os_print_dialog)?;
        self.canvas_dialogs.print.last_status = Some(status.detail.clone());
        Ok(status)
    }

    /// Spool the active `PrintDialogState` and stage a `<title>.pdf` preview via [`open_os_print_preview_dialog_titled`].
    ///
    /// # Errors
    /// Returns an error if spooling or staging fails.
    pub fn preview_print_dialog_spool(&mut self) -> Result<OsAdapterStatus, String> {
        let spool = self.execute_print_dialog_spool(false)?;
        let title = self.canvas_dialogs.print.job.title.as_deref().unwrap_or("curvebook-print");
        let status = os_integration::open_os_print_preview_dialog_titled(&spool, title)?;
        self.canvas_dialogs.print.last_status = Some(status.detail.clone());
        Ok(status)
    }

    /// Preview a table archetype conversion cleanly via `table.convertArchetype` (`QOL-1`).
    ///
    /// # Errors
    /// Returns a descriptive error string when preview execution fails.
    pub fn preview_convert_archetype(&mut self, sheet_id: &SheetId, target_kind: TableKind) -> Result<(), String> {
        {
            let ds = self.session.document().data_sheet(sheet_id).ok_or_else(|| format!("data sheet `{}` not found", sheet_id.as_str()))?;
            self.canvas_dialogs.convert_archetype.open_for_sheet(ds);
        }
        self.canvas_dialogs.convert_archetype.set_target_kind(target_kind);
        let intent = self
            .canvas_dialogs
            .convert_archetype
            .preview_intent()
            .ok_or_else(|| String::from("no data sheet bound for archetype conversion preview"))?;
        let outcome = self.execute_session_ui_cmd(&intent.command_id, intent.params).map_err(|err| err.to_string())?;
        self.canvas_dialogs.convert_archetype.apply_preview_payload(&outcome.payload);
        self.canvas_dialogs.active_dialog = ActiveDialog::ConvertArchetype { sheet_id: sheet_id.clone() };
        Ok(())
    }

    /// Commit the active table archetype conversion after any required `allow_lossy` opt-in (`QOL-1`).
    ///
    /// # Errors
    /// Returns an error if lossy conversion is unconfirmed or engine execution fails.
    pub fn commit_convert_archetype(&mut self) -> Result<CommandOutcome, String> {
        let intent = self.canvas_dialogs.convert_archetype.commit_intent()?;
        let outcome = self.execute_command(&intent.command_id, intent.params).map_err(|err| err.to_string())?;
        self.canvas_dialogs.close_dialog();
        Ok(outcome)
    }

    /// Save the active [`ProjectDocument`] into [`Self::virtual_workspace`] (`QOL-10`, in-memory).
    ///
    /// # Errors
    /// Returns an error string if serialization fails.
    pub fn save_to_virtual_workspace(&mut self, file_name: &str) -> Result<usize, String> {
        self.virtual_workspace.save_project_archive(file_name, self.session.document())
    }

    /// Load a `.curvebook` archive from [`Self::virtual_workspace`] into the active [`Session`] (`QOL-10`).
    ///
    /// # Errors
    /// Returns an error string if the entry is missing or fails validation.
    pub fn load_from_virtual_workspace(&mut self, file_name: &str) -> Result<(), String> {
        let doc = self.virtual_workspace.open_project_archive(file_name)?;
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

    pub fn handle_key_combo(&mut self, combo: &str) -> Result<Option<ShortcutExecution>, String> {
        let on_result_sheet = self.is_result_sheet_shortcut_context();
        self.handle_key_combo_for_context(combo, on_result_sheet)
    }

    /// Resolve and execute `combo` within an explicit ResultSheet vs non-ResultSheet context (`RV-75`).
    ///
    /// # Errors
    /// Returns a descriptive error string if executing the matched UI or engine command fails.
    pub fn handle_key_combo_for_context(&mut self, combo: &str, on_result_sheet: bool) -> Result<Option<ShortcutExecution>, String> {
        let Some(matched) = self.shortcuts.handle_key_combo_for_context(combo, on_result_sheet) else {
            return Ok(None);
        };
        if let Some(ui_result) = control_io::dispatch_ui_command(self, &matched.command_id, &matched.params)? {
            return Ok(Some(ShortcutExecution { command_id: matched.command_id, ui: true, result: ui_result }));
        }
        let outcome = self.execute_command(&matched.command_id, matched.params).map_err(|err| err.to_string())?;
        let result = serde_json::to_value(outcome).map_err(|err| format!("failed to serialize command outcome: {err}"))?;
        Ok(Some(ShortcutExecution { command_id: matched.command_id, ui: false, result }))
    }

    /// Synchronize navigator entries, family pane links, and status-bar statistics from `Session`.
    pub fn sync_views(&mut self) {
        self.grid.import.path_policy = self.session.path_policy().clone();
        self.nav.sync_from_document(self.session.document());
        self.grid.refresh_selection_stats(self.session.document());
        self.egui_views.sync_kind_mru_with_document(self.session.document());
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

/// Accessible label/value snapshot recorded for a single rendered `egui_shell` widget.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub struct EguiSurfaceA11yEntry {
    pub widget_id: String,
    pub label: String,
    pub value_text: Option<String>,
    pub command_id: Option<String>,
    pub disabled_reason: Option<String>,
    pub full_label: Option<String>,
}

/// Captured painted text runs and accessibility metadata from a settled `egui_shell` frame.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub struct EguiSurfaceCapture {
    pub text_runs: Vec<(String, String)>,
    pub a11y_entries: Vec<EguiSurfaceA11yEntry>,
    pub accesskit_labels: Vec<String>,
}

/// Reusable offscreen `egui_shell` surface scanner sharing cached fonts across multiple frames.
#[cfg(any(test, feature = "test-support"))]
pub struct EguiSurfaceScanner {
    ctx: egui::Context,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for EguiSurfaceScanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl EguiSurfaceScanner {
    /// Initialize a reusable offscreen `egui::Context` with AccessKit and cached UI fonts enabled.
    #[must_use]
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        Self { ctx }
    }

    /// Render `app` under `metrics` until settled and return all painted text runs,
    /// `FrameInspectNodeMeta` entries, and AccessKit node labels/values.
    #[must_use]
    pub fn scan(&self, app: &mut UiApp, metrics: ViewportMetrics) -> EguiSurfaceCapture {
        app.sync_views();
        #[allow(clippy::cast_possible_truncation)]
        let w_pt = metrics.logical_width.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let h_pt = metrics.logical_height.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let ppp = metrics.clamped_scale_factor() as f32;

        let Ok((output, meta, _stamp)) = run_settled_egui_on_ctx(&self.ctx, app, [w_pt, h_pt], ppp, 0.0, None, |ui, app_ref, meta, intents| {
            let mut views = std::mem::take(&mut app_ref.egui_views);
            let _ = egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, meta, intents);
            app_ref.egui_views = views;
        }) else {
            return EguiSurfaceCapture::default();
        };

        let text_runs = egui_shell::driver::extract_rendered_text_runs(&output.shapes)
            .into_iter()
            .map(|run| {
                let owner = meta.entries.iter().find(|e| e.clipped_rect.intersects(run.text_rect)).map(|e| e.widget_id.clone()).unwrap_or_default();
                (owner, run.full_text)
            })
            .collect();

        let a11y_entries = meta
            .entries
            .into_iter()
            .map(|e| EguiSurfaceA11yEntry {
                widget_id: e.widget_id,
                label: e.label,
                value_text: e.value.map(|v| match v {
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                }),
                command_id: e.command_id,
                disabled_reason: e.disabled_reason,
                full_label: e.full_label,
            })
            .collect();

        let mut accesskit_labels = Vec::new();
        if let Some(update) = &output.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if let Some(lbl) = node.label()
                    && !lbl.trim().is_empty()
                {
                    accesskit_labels.push(lbl.to_owned());
                }
                if let Some(val) = node.value()
                    && !val.trim().is_empty()
                {
                    accesskit_labels.push(val.to_owned());
                }
            }
        }

        EguiSurfaceCapture { text_runs, a11y_entries, accesskit_labels }
    }
}

fn run_settled_egui_on_ctx(
    ctx: &egui::Context,
    app: &mut UiApp,
    logical_size_pt: [f32; 2],
    pixels_per_point: f32,
    base_time_sec: f64,
    mut rasterizer: Option<&mut egui_shell::rasterizer::EguiSoftwareRasterizer>,
    mut build_ui: impl FnMut(&mut egui::Ui, &mut UiApp, &mut egui_shell::FrameInspectMeta, &mut egui_shell::PendingUiIntents),
) -> Result<(egui::FullOutput, egui_shell::FrameInspectMeta, egui_shell::GeometryStamp), EngineError> {
    let w_pt = if logical_size_pt[0].is_finite() && logical_size_pt[0] > 0.0 { logical_size_pt[0] } else { 1024.0 };
    let h_pt = if logical_size_pt[1].is_finite() && logical_size_pt[1] > 0.0 { logical_size_pt[1] } else { 640.0 };
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 { pixels_per_point } else { 1.0 };
    let zoom = app.ui_scale();
    // Pre-seed `zoom_factor` BEFORE calling `apply_theme_to_ctx` (never `set_zoom_factor` prior
    // to frame 0, which queues `new_zoom_factor` and makes `egui` overwrite pass-0 `screen_rect`
    // with its `10_000x10_000` default `content_rect`). Apply theme tokens before `ctx.run_ui`
    // so pass-0 `ui.style().visuals` reflects the target light/dark theme immediately.
    let native_ppp = (ppp / zoom).max(0.05);
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        o.zoom_factor = zoom;
    });
    egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale).apply_theme_to_ctx(ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (w_pt * ppp).round().clamp_or_lo(1.0, 16_384.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (h_pt * ppp).round().clamp_or_lo(1.0, 16_384.0) as u32;

    let mut meta = egui_shell::FrameInspectMeta::default();
    let mut carried_intents = egui_shell::PendingUiIntents::default();
    for pass in 0..8_u32 {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w_pt, h_pt))),
            time: Some(base_time_sec + f64::from(pass) * (1.0 / 60.0)),
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(native_ppp), ..Default::default() })]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let focused_before = ctx.memory(egui::Memory::focused);
        let mut not_discarded = false;
        let mut output = ctx.run_ui(raw_input, |ui| {
            let mut pass_intents = egui_shell::PendingUiIntents::default();
            build_ui(ui, app, &mut meta, &mut pass_intents);
            carried_intents.merge_pass(pass_intents);
            not_discarded = !ui.ctx().will_discard();
        });
        let focus_changed = ctx.memory(egui::Memory::focused) != focused_before;
        let wants_immediate_repaint =
            output.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == std::time::Duration::ZERO);
        let settled_in_pass =
            not_discarded && !output.platform_output.requested_discard() && (!focus_changed || pass >= 4) && (!wants_immediate_repaint || pass >= 4);
        let stamp = egui_shell::GeometryStamp::from_context(u64::from(pass) + 1, ctx, [width_px, height_px], settled_in_pass);
        if let Some(rast) = rasterizer.as_deref_mut() {
            rast.consume_textures_set(&mut output.textures_delta);
            if !settled_in_pass {
                rast.consume_textures_free(&mut output.textures_delta);
            }
        } else {
            output.textures_delta.clear();
        }
        if settled_in_pass {
            let commit_res = carried_intents.commit_if_settled(app, false);
            app.sync_views();
            commit_res?;
            return Ok((output, meta, stamp));
        }
    }
    Err(EngineError::with_code(curvebook_doc::ErrorCode::InternalError, "egui shell layout pass exceeded maximum discard retries without settling"))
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
        assert_eq!(UI_COMMANDS.len(), 100);
        for required in [
            "ui.project.openExample",
            "ui.import.data.open",
            "ui.export.pzfx.open",
            "ui.export.archive.open",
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

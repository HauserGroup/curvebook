#![forbid(unsafe_code)]

//! Public configuration, event, outcome, menu chrome, and control-frame types for the desktop host.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use curvebook_ui_egui::control_io::host_routing::{HostPrefFingerprint, capture_pref_fingerprint};
use curvebook_ui_egui::dialogs_canvas::{ExportFigureState, ImportWizardSavedPreset};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::menus::{CuratedMenuNode, curated_menu_bar};
use curvebook_ui_egui::theme::UiThemeMode;
use curvebook_ui_egui::{BOOL_PREF_SPECS, ControlAuth, UiApp, is_http_request_line};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::session::is_auth_handshake_line;

/// Snapshot of user-persisted desktop preferences used to detect mutations across UI and control commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopPrefFingerprint {
    pub host: HostPrefFingerprint,
    pub bool_prefs: Vec<(&'static str, bool)>,
    /// Sticky Export Figure default; control-plane exports update it without a GUI intent.
    pub export_figure_default: Option<ExportFigureState>,
    /// Saved Import Wizard default preset (`R34.8`).
    pub import_wizard_preset: Option<ImportWizardSavedPreset>,
    /// Number of `.prism`/`.pzfx` files opened in CurveBook (saturating).
    pub external_scientific_open_count: u32,
    /// Open count at which the default-handler tip may next appear (`None` = permanently dismissed).
    pub external_default_handler_tip_at_open: Option<u32>,
}

/// Capture the current desktop preference fingerprint for `app`.
#[must_use]
pub fn capture_desktop_pref_fingerprint(app: &UiApp) -> DesktopPrefFingerprint {
    DesktopPrefFingerprint {
        host: capture_pref_fingerprint(app),
        bool_prefs: BOOL_PREF_SPECS.iter().map(|spec| (spec.key, (spec.get)(app))).collect(),
        export_figure_default: app.saved_export_figure_default().cloned(),
        import_wizard_preset: app.saved_import_wizard_preset().cloned(),
        external_scientific_open_count: app.egui_views.center_stage.external_scientific_open_count,
        external_default_handler_tip_at_open: app.egui_views.center_stage.external_default_handler_tip_at_open,
    }
}

/// Record a `.prism`/`.pzfx` open in CurveBook (saturating counter) and arm the default-handler
/// tip banner on macOS and Windows once `external_scientific_open_count` reaches the configured
/// threshold (`Some(2)` initially, `+5` after "Remind me later", `None` after "Don't ask again").
pub(crate) fn record_external_scientific_open_for_platform(app: &mut UiApp, command: &str, is_macos_or_windows: bool) -> bool {
    if !matches!(command, "table.importPrism" | "table.importPzfx") {
        return false;
    }
    let cs = &mut app.egui_views.center_stage;
    cs.external_scientific_open_count = cs.external_scientific_open_count.saturating_add(1);
    let count = cs.external_scientific_open_count;
    if is_macos_or_windows && cs.external_default_handler_tip_at_open.is_some_and(|n| count >= n) {
        cs.external_default_handler_tip_armed = true;
    }
    true
}

pub(crate) fn record_external_scientific_open_if_applicable(app: &mut UiApp, command: &str) -> bool {
    record_external_scientific_open_for_platform(app, command, cfg!(any(target_os = "macos", target_os = "windows")))
}

pub(super) fn sync_external_default_handler_prefs(dst: &mut UiApp, src: &UiApp) {
    let src_cs = &src.egui_views.center_stage;
    let dst_cs = &mut dst.egui_views.center_stage;
    dst_cs.external_scientific_open_count = dst_cs.external_scientific_open_count.max(src_cs.external_scientific_open_count);
    if dst_cs.external_default_handler_tip_at_open != src_cs.external_default_handler_tip_at_open {
        dst_cs.external_default_handler_tip_at_open = src_cs.external_default_handler_tip_at_open;
        if dst_cs.external_default_handler_tip_at_open.is_none_or(|n| dst_cs.external_scientific_open_count < n) {
            dst_cs.external_default_handler_tip_armed = false;
        }
    }
}

pub(super) const BASE_LOGICAL_DPI: u16 = 72;
pub(super) const IN_WINDOW_MENU_BAR_HEIGHT_PT: f64 = 24.0;

/// Stable identifier of an open desktop window hosted by [`super::DesktopHostRuntime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DesktopWindowId(pub u64);

impl fmt::Display for DesktopWindowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "win-{}", self.0)
    }
}

/// Top-level window menu chrome placement mode (`--in-window-menus` vs macOS native menu bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MenuChromeMode {
    InWindowMenuBar,
    NativeMenuBar,
}

impl MenuChromeMode {
    /// Whether menus are rendered inside the desktop window frame rather than in a global native bar.
    #[must_use]
    pub const fn is_in_window(self) -> bool {
        matches!(self, Self::InWindowMenuBar)
    }
}

/// One localized desktop menu item exposed in window/native menu chrome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopMenuItem {
    pub command_id: String,
    pub localized_label: String,
    pub shortcut: String,
    pub menu_path: String,
    pub enabled: bool,
    pub summary: String,
    pub beginner: String,
}

/// Hierarchical menu node in a top-level [`DesktopMenuSection`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DesktopMenuNode {
    Action(DesktopMenuItem),
    SectionHeader { title: String },
    Separator,
    Submenu { id: String, title: String, children: Vec<Self> },
}

/// One localized top-level menu bar section (`File`, `Edit`, `View`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopMenuSection {
    pub menu_key: String,
    pub title: String,
    #[serde(default)]
    pub nodes: Vec<DesktopMenuNode>,
    pub items: Vec<DesktopMenuItem>,
}

fn default_chrome_locale() -> String {
    String::from("en")
}

/// Observed menu bar chrome state for a [`super::DesktopWindowSession`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopMenuChromeState {
    pub mode: MenuChromeMode,
    pub in_window_menus: bool,
    pub menu_bar_visible: bool,
    pub menu_bar_height_pt: f64,
    pub active_menu_key: Option<String>,
    #[serde(default = "default_chrome_locale")]
    pub locale: String,
    pub sections: Vec<DesktopMenuSection>,
    pub dispatched_actions: Vec<String>,
}

/// Host runtime configuration constructed from CLI flags (`--in-window-menus`, `--new-instance`, ...)
/// or embedded test harnesses.
#[derive(Clone, Serialize, Deserialize)]
pub struct DesktopHostConfig {
    pub in_window_menus: bool,
    pub new_instance: bool,
    pub locale_override: Option<String>,
    pub theme_override: Option<String>,
    pub recovery_root: Option<PathBuf>,
    pub initial_viewport: ViewportMetrics,
    #[serde(skip)]
    pub path_policy: curvebook_engine::ExternalPathPolicy,
    #[serde(default)]
    pub human_path_only: bool,
    #[serde(skip)]
    pub clipboard_adapter: Option<Arc<dyn curvebook_ui_egui::PlatformClipboardAdapter>>,
}

impl fmt::Debug for DesktopHostConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopHostConfig")
            .field("in_window_menus", &self.in_window_menus)
            .field("new_instance", &self.new_instance)
            .field("locale_override", &self.locale_override)
            .field("theme_override", &self.theme_override)
            .field("recovery_root", &self.recovery_root)
            .field("initial_viewport", &self.initial_viewport)
            .field("path_policy", &self.path_policy)
            .field("human_path_only", &self.human_path_only)
            .field("clipboard_adapter", &self.clipboard_adapter.is_some())
            .finish()
    }
}

impl PartialEq for DesktopHostConfig {
    fn eq(&self, other: &Self) -> bool {
        let clip_eq = match (&self.clipboard_adapter, &other.clipboard_adapter) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.in_window_menus == other.in_window_menus
            && self.new_instance == other.new_instance
            && self.locale_override == other.locale_override
            && self.theme_override == other.theme_override
            && self.recovery_root == other.recovery_root
            && self.initial_viewport == other.initial_viewport
            && self.path_policy == other.path_policy
            && self.human_path_only == other.human_path_only
            && clip_eq
    }
}

impl Default for DesktopHostConfig {
    fn default() -> Self {
        Self {
            in_window_menus: false,
            new_instance: false,
            locale_override: None,
            theme_override: None,
            recovery_root: None,
            initial_viewport: ViewportMetrics::new(1280.0, 800.0, 1.0),
            path_policy: curvebook_engine::ExternalPathPolicy::default(),
            human_path_only: false,
            clipboard_adapter: None,
        }
    }
}

/// Result returned when [`DesktopHostEvent::WindowCloseRequested`] is processed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseDisposition {
    Closed,
    PromptUnsaved { window_id: DesktopWindowId, dirty_commands: Vec<String> },
}

mod arc_bytes_serde {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Arc<[u8]>, serializer: S) -> Result<S::Ok, S::Error> {
        bytes.as_ref().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<[u8]>, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(Arc::from)
    }
}

/// Rendered software `egui` framebuffer output returned by [`DesktopHostEvent::RedrawRequested`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopFrameOutput {
    pub window_id: DesktopWindowId,
    pub width_px: u32,
    pub height_px: u32,
    pub scale_factor: f32,
    #[serde(with = "arc_bytes_serde")]
    pub rgba_bytes: Arc<[u8]>,
    pub frame_ms: f64,
    pub window_title: String,
}

/// Native windowing / OS input events processed by [`super::DesktopHostRuntime::dispatch`].
///
/// Most variants are driven by both the live `eframe` window loop and `--event-script` JSONL
/// playback. Four variants — [`Self::WindowOpened`], [`Self::WindowFocused`],
/// [`Self::AnimationTick`], and [`Self::RedrawRequested`] — are **script/test-only** in the live
/// `eframe` shell (window lifecycle, focus, frame pacing, and redraws are owned by `eframe`/`winit`
/// natively), and are preserved as deserializable variants for `--event-script` playback and host
/// integration tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DesktopHostEvent {
    /// Script/test-only in live `eframe`: opens a host window during `--event-script` playback or
    /// headless host tests.
    WindowOpened {
        #[serde(default)]
        initial_file: Option<PathBuf>,
        #[serde(default)]
        viewport: ViewportMetrics,
    },
    WindowCloseRequested {
        window_id: DesktopWindowId,
        #[serde(default)]
        force: bool,
    },
    /// Script/test-only in live `eframe`: updates focused-window routing during `--event-script`
    /// playback or headless host tests.
    WindowFocused {
        window_id: DesktopWindowId,
    },
    Resized {
        window_id: DesktopWindowId,
        width_px: u32,
        height_px: u32,
    },
    ScaleFactorChanged {
        window_id: DesktopWindowId,
        scale_factor: f32,
    },
    FileHovered {
        window_id: DesktopWindowId,
        paths: Vec<PathBuf>,
    },
    FileHoverCancelled {
        window_id: DesktopWindowId,
    },
    FileDropped {
        window_id: DesktopWindowId,
        path: PathBuf,
    },
    MenuAction {
        window_id: DesktopWindowId,
        command_id: String,
    },
    ClipboardCopy {
        window_id: DesktopWindowId,
    },
    ClipboardPaste {
        window_id: DesktopWindowId,
        #[serde(default)]
        text_override: Option<String>,
    },
    /// Script/test-only in live `eframe`: advances host timer/lease maintenance during
    /// `--event-script` playback or headless host tests (kept deserializable for `--event-script`).
    AnimationTick {
        dt_sec: f64,
    },
    /// Script/test-only in live `eframe`: triggers an explicit software frame render during
    /// `--event-script` playback or headless host tests.
    RedrawRequested {
        window_id: DesktopWindowId,
    },
}

/// Structured outcome emitted for every dispatched [`DesktopHostEvent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DesktopEventOutcome {
    pub handled: bool,
    pub action: String,
    pub window_id: Option<DesktopWindowId>,
    pub opened_window_id: Option<DesktopWindowId>,
    pub close_disposition: Option<CloseDisposition>,
    pub frame: Option<DesktopFrameOutput>,
    pub command_id: Option<String>,
    pub command_result: Option<Value>,
}

impl DesktopEventOutcome {
    pub(super) fn window_action(handled: bool, window_id: DesktopWindowId, action: impl Into<String>) -> Self {
        Self { handled, action: action.into(), window_id: Some(window_id), ..Default::default() }
    }

    pub(super) fn command(window_id: DesktopWindowId, action: impl Into<String>, command_id: impl Into<String>, result: Option<Value>) -> Self {
        Self {
            handled: true,
            action: action.into(),
            window_id: Some(window_id),
            command_id: Some(command_id.into()),
            command_result: result,
            ..Default::default()
        }
    }
}

/// Parse a CLI or configuration theme override into [`UiThemeMode`].
///
/// # Errors
/// Returns an error if `raw` does not match `"light"`, `"dark"`, `"high-contrast"`, or `"high_contrast"`.
pub fn parse_theme_mode(raw: &str) -> Result<UiThemeMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "light" | "default" => Ok(UiThemeMode::Light),
        "dark" => Ok(UiThemeMode::Dark),
        "high-contrast" | "high_contrast" | "highcontrast" => Ok(UiThemeMode::HighContrast),
        other => Err(format!("unsupported theme `{other}`; expected light, dark, or high-contrast")),
    }
}

fn build_desktop_menu_nodes(nodes: Vec<CuratedMenuNode>, flat_items: &mut Vec<DesktopMenuItem>) -> Vec<DesktopMenuNode> {
    nodes
        .into_iter()
        .map(|node| match node {
            CuratedMenuNode::Action(item) => {
                let desktop_item = DesktopMenuItem {
                    command_id: item.command_id.to_owned(),
                    localized_label: item.localized_label.into_owned(),
                    shortcut: item.shortcut,
                    menu_path: item.menu_path.to_owned(),
                    enabled: item.enabled,
                    summary: item.summary.to_owned(),
                    beginner: item.beginner.to_owned(),
                };
                flat_items.push(desktop_item.clone());
                DesktopMenuNode::Action(desktop_item)
            }
            CuratedMenuNode::SectionHeader(title) => DesktopMenuNode::SectionHeader { title: title.to_owned() },
            CuratedMenuNode::Separator => DesktopMenuNode::Separator,
            CuratedMenuNode::Submenu { id, title, children, .. } => {
                let child_nodes = build_desktop_menu_nodes(children, flat_items);
                DesktopMenuNode::Submenu { id: id.to_owned(), title, children: child_nodes }
            }
        })
        .collect()
}

pub(super) fn build_menu_sections(app: &UiApp) -> Vec<DesktopMenuSection> {
    curated_menu_bar(app)
        .into_iter()
        .map(|sec| {
            let mut items = Vec::new();
            let nodes = build_desktop_menu_nodes(sec.nodes, &mut items);
            DesktopMenuSection { menu_key: sec.menu_key.to_owned(), title: sec.title.to_owned(), nodes, items }
        })
        .collect()
}

/// Classification of one incoming control-protocol line before dispatching against [`super::DesktopWindowSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlFrameKind {
    Empty,
    InvalidUtf8,
    Http,
    Auth,
    Command,
}

/// Output produced by [`super::DesktopWindowSession::dispatch_live_control_frame_with_hook`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveControlFrameOutput {
    pub response_bytes: Vec<u8>,
    pub quit: bool,
    pub close_connection: bool,
    pub auth_succeeded: Option<bool>,
}

/// Classify a raw bounded control line (`Empty`, `InvalidUtf8`, `Http`, `Auth`, or `Command`).
#[must_use]
pub fn classify_control_frame(raw_bytes: &[u8]) -> ControlFrameKind {
    let Ok(text) = std::str::from_utf8(raw_bytes) else {
        return ControlFrameKind::InvalidUtf8;
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return ControlFrameKind::Empty;
    }
    if is_http_request_line(trimmed) {
        return ControlFrameKind::Http;
    }
    if is_auth_handshake_line(trimmed) {
        return ControlFrameKind::Auth;
    }
    ControlFrameKind::Command
}

/// Build an internal single-line `"auth"` handshake frame for preserving authenticated connection state.
///
/// # Errors
/// Returns an error if serializing the bearer token fails.
pub fn build_control_reauth_line(auth: &ControlAuth) -> Result<String, String> {
    let tok_json = serde_json::to_string(auth.as_str()).map_err(|err| format!("failed to serialize reauth token: {err}"))?;
    Ok(format!("{{\"id\":\"__reauth__\",\"method\":\"auth\",\"params\":{{\"token\":{tok_json}}}}}\n"))
}

/// Folder and options of an Export All Data Tables batch paused at the existing-files prompt.
#[derive(Debug, Clone)]
pub(super) struct PendingAllTablesExport {
    pub(super) dir: PathBuf,
    pub(super) delimiter: String,
    pub(super) decimal_separator: String,
    pub(super) excluded_mode: Option<String>,
    pub(super) include_column_titles: Option<bool>,
}

impl PendingAllTablesExport {
    pub(super) fn from_params(dir: PathBuf, params: &serde_json::Value, default_decimal: String) -> Self {
        Self {
            dir,
            delimiter: params.get("delimiter").and_then(serde_json::Value::as_str).unwrap_or(",").to_owned(),
            decimal_separator: params.get("decimal_separator").and_then(serde_json::Value::as_str).map_or(default_decimal, ToOwned::to_owned),
            excluded_mode: params.get("excluded_mode").and_then(serde_json::Value::as_str).map(ToOwned::to_owned),
            include_column_titles: params.get("include_column_titles").and_then(serde_json::Value::as_bool),
        }
    }

    pub(super) fn parse_excluded_mode(&self) -> Result<Option<curvebook_engine::cmd::table::CsvExcludedMode>, String> {
        match self.excluded_mode.as_deref() {
            None => Ok(None),
            Some("marked") => Ok(Some(curvebook_engine::cmd::table::CsvExcludedMode::Marked)),
            Some("blank") => Ok(Some(curvebook_engine::cmd::table::CsvExcludedMode::Blank)),
            Some("plain_value" | "plain") => Ok(Some(curvebook_engine::cmd::table::CsvExcludedMode::PlainValue)),
            Some(other) => Err(format!("unknown `excluded_mode` `{other}`; expected `marked`, `blank`, or `plain_value`")),
        }
    }

    pub(super) fn completed_payload(
        dir: &std::path::Path,
        exported_files: Vec<String>,
        leftover_files: Vec<String>,
        mut table_warnings: Vec<String>,
    ) -> serde_json::Value {
        let count = exported_files.len();
        table_warnings.extend(leftover_files.iter().cloned());
        let mut payload = serde_json::json!({
            "path": dir.to_string_lossy(),
            "exported_files": exported_files,
            "count": count,
            "leftover_files": leftover_files,
        });
        if !table_warnings.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert(String::from("warnings"), serde_json::json!(table_warnings));
        }
        payload
    }
}

/// How Export All Data Tables treats a planned file name that already exists in the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExistingExportFilePolicy {
    /// Overwrite the existing file.
    Replace,
    /// Leave the existing file untouched and write the table under the next free numbered name.
    KeepBoth,
}
